//! The pipelines of the engine's pipeline objects ([`super::pipelines`] has them by description).
//!
//! The engine draws with an object of its device's; what it described when it created the object was written down then
//! ([`super::device::described`]). An object's address is used again when it is gone, so the description decides: another one at the same address
//! is another pipeline.
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::sync::{Arc, Mutex, OnceLock, RwLock};
use std::time::{Duration, Instant};

use super::ahead::{Drawn, Wanted};
use super::created;
use super::desc::Pipeline;
use super::fast::Map;
use super::parts;
use super::pipelines::{Made, Pipelines};
use super::rr::Behind;
use super::slow::{self, On};
use crate::panels::building;
use crate::wide::{self, Role};

/// After so many turns what was drawn with in them is written down ([`Drawn::lately`]).
const LATELY: u32 = 120;

/// What the engine's object stands for.
pub(crate) struct Program {
    of: Pipeline,
    /// The engine's words for it.
    words: Arc<[u8]>,
    /// As drawn as a rule, and the form that leaves out pixels of each four ([`super::engine::quad_pixels`]).
    whole: Arc<Made>,
    quad: OnceLock<Arc<Made>>,
    pub(crate) samples: u32,
    pub(crate) sample_mask: u32,
    /// What draws with it are, if that matters in an output wider than 16:9.
    pub(crate) role: Role,
    /// What Ray Reconstruction wants of it.
    pub(crate) behind: Option<Behind>,
    /// In how many parts its dispatches run whose numbers of groups the card reads ([`super::parts`]).
    pub(super) parts: u32,
    /// Where it stands in the list of those.
    pub(super) whose: u32,
}

/// The words the engine described an object with.
pub(crate) type Describe = Box<dyn Fn(usize) -> Option<Arc<[u8]>> + Send + Sync>;

type Known = (Arc<[u8]>, Option<Arc<Program>>);

pub(crate) struct Programs {
    pub(crate) pipelines: Pipelines,
    describe: Describe,
    by_object: RwLock<Map<usize, Known>>,
    /// Draws wait this long for a pipeline that is not made yet; then they are left out.
    wait: Duration,
    /// Skip 3D depth-tested world geometry draws for a frame while their PSO builds at NOW priority
    /// (compute dispatches and depthless atlas/UI draws still wait synchronously).
    skip_world_draws: bool,
    /// The list of what is drawn with, for the next start.
    drawn: Option<Drawn>,
    pub(crate) counts: Counts,
    failed: Mutex<Vec<String>>,
}

#[derive(Default)]
pub(crate) struct Counts {
    objects: AtomicU64,
    /// Objects nobody described, or whose description says something new.
    unknown: AtomicU64,
    /// Draws and dispatches left out because their pipeline was not there yet, and because there never will be one.
    pub(crate) late: AtomicU64,
    pub(crate) without: AtomicU64,
    waited_us: AtomicU64,
    /// Threads whose draw waits now.
    standing: AtomicU64,
    /// How often one did for longer than a moment since [`Programs::stood`].
    stood: AtomicU64,
}

impl Counts {
    /// Does something a draw waits for.
    fn while_it_stands<T>(&self, does: impl FnOnce() -> T) -> T {
        struct Stands<'a>(&'a Counts, Instant);
        impl Drop for Stands<'_> {
            fn drop(&mut self) {
                self.0.stood.fetch_add(u64::from(self.1.elapsed() >= Duration::from_millis(1)), Relaxed);
                self.0.standing.fetch_sub(1, Relaxed);
            }
        }
        self.standing.fetch_add(1, Relaxed);
        let _stands = Stands(self, Instant::now());
        does()
    }
}

impl Program {
    /// Its programs' hashes, for people.
    pub(crate) fn names(&self) -> String {
        let of = &self.of;
        let mut names: Vec<String> = Vec::new();
        for (stage, hash) in [("cs", of.compute), ("ms", of.mesh), ("vs", of.vertex), ("ps", of.pixel)] {
            names.extend(hash.map(|h| format!("{stage}={h:016x}")));
        }
        names.join(" ")
    }

    /// Whether it is the compute program `hash`.
    pub(crate) fn computes(&self, hash: u64) -> bool {
        self.of.compute == Some(hash)
    }

    /// Whether `hash` is its program for pixels.
    pub(crate) fn shades(&self, hash: u64) -> bool {
        self.of.pixel == Some(hash)
    }
}

impl Programs {
    pub(crate) fn new(pipelines: Pipelines, describe: Describe, wait: Duration) -> Programs {
        Programs {
            pipelines,
            describe,
            by_object: RwLock::default(),
            wait,
            skip_world_draws: false,
            drawn: None,
            counts: Counts::default(),
            failed: Mutex::default(),
        }
    }

    /// Whether 3D depth-tested world geometry draws skip for a frame instead of blocking on PSO creation.
    pub(crate) fn skip_world_draws(self, skip: bool) -> Programs {
        Programs { skip_world_draws: skip, ..self }
    }

    /// Writes down from now on what is drawn with.
    pub(crate) fn noted_in(self, drawn: Option<Drawn>) -> Programs {
        Programs { drawn, ..self }
    }

    /// Makes what was drawn with in earlier runs, the first of `before` first, and leaves room for what is new. (Behind what a draw waits for.) Returns
    /// those that have to wait for one of Fidelity's programs: [`Self::later`].
    pub(crate) fn ahead<'a>(&self, before: &'a [Wanted]) -> Vec<&'a Wanted> {
        let (wait, now): (Vec<_>, Vec<_>) = before.iter().take(self.pipelines.most() * 3 / 4).partition(|(of, _)| self.pipelines.awaits(of));
        now.into_iter().for_each(|(of, quad)| drop(self.pipelines.prepare(of, *quad)));
        wait
    }

    /// Pre-warms Tier-1 pipelines (combinations whose shaders were all seen in `before`) into any remaining
    /// headroom of the live PSO cache (`most * 3 / 4`), so entering new areas hits already-warm states.
    pub(crate) fn ahead_extra(&self, already: usize, lists: &[std::path::PathBuf], before: &[Wanted]) -> usize {
        let budget = (self.pipelines.most() * 3 / 4).saturating_sub(already);
        if budget == 0 || before.is_empty() {
            return 0;
        }
        let all: Vec<Pipeline> = lists.iter().filter_map(|p| created::pipelines(p).ok()).flatten().collect();
        if all.is_empty() {
            return 0;
        }
        let mut queued = 0;
        for (tier, (of, quad)) in super::ahead::in_order(all, before.to_vec()) {
            if tier != 1 {
                continue;
            }
            if self.pipelines.awaits(&of) {
                continue;
            }
            drop(self.pipelines.prepare(&of, quad));
            queued += 1;
            if queued >= budget {
                break;
            }
        }
        queued
    }

    /// Makes those too, as their programs come, for as long as `most`: some the engine may not make in this run at all.
    pub(crate) fn later(&self, mut wait: Vec<&Wanted>, most: Duration) {
        let began = Instant::now();
        while !wait.is_empty() && began.elapsed() < most {
            std::thread::sleep(Duration::from_millis(500));
            wait.retain(|(of, quad)| {
                let waits = self.pipelines.awaits(of);
                if !waits {
                    drop(self.pipelines.prepare(of, *quad));
                }
                waits
            });
        }
    }

    /// Has the driver compile what is in this PC's own list ([`super::met`]) and not kept yet: some pipelines more after each run. How many that were.
    pub(crate) fn keep(&self, list: &Path) -> usize {
        let all = created::pipelines(list).unwrap_or_default();
        all.iter().filter(|of| self.pipelines.keep(of, false, true) == Ok(true)).count()
    }

    /// A turn of the pipelines is over ([`Pipelines::turn`]). Now and then it is written down what was drawn with lately.
    ///
    /// # Safety
    /// As there.
    pub(crate) unsafe fn turn(&self, through: &dyn Fn(Instant) -> bool) {
        // SAFETY: the caller's.
        let now = unsafe { self.pipelines.turn(through) };
        if now.is_multiple_of(LATELY)
            && let Some(d) = &self.drawn
        {
            d.lately(&self.pipelines.wanted_since(now - LATELY));
        }
    }

    fn note(&self, of: &Pipeline, quad: bool, words: &[u8]) {
        if let Some(d) = &self.drawn {
            d.note(of, quad, words);
        }
    }

    /// What an API object of the engine's draws with. `None`: nobody knows it.
    pub(crate) fn of(&self, object: usize) -> Option<Arc<Program>> {
        let words = (self.describe)(object)?;
        if let Some((w, p)) = self.by_object.read().unwrap_or_else(|e| e.into_inner()).get(&object)
            && Arc::ptr_eq(w, &words)
        {
            return p.clone();
        }
        let program = match created::pipeline(&words) {
            Ok(of) => {
                // (A program of Fidelity's may be translated only now.)
                let whole = self.counts.while_it_stands(|| self.pipelines.get(&of, false));
                self.note(&of, false, &words);
                let (samples, sample_mask) = of.graphics.as_ref().map_or((1, 1), |g| (g.samples.Count.max(1), g.sample_mask));
                self.counts.objects.fetch_add(1, Relaxed);
                let (role, behind) = (wide::role(of.vertex, of.pixel), Behind::of(of.compute, of.pixel));
                let (parts, whose) = (parts::of(of.compute, crate::settings::output_of_run().map(|(w, h)| [w, h])), parts::whose(of.compute));
                Some(Arc::new(Program { of, words: words.clone(), whole, quad: OnceLock::new(), samples, sample_mask, role, behind, parts, whose }))
            }
            Err(why) => {
                self.counts.unknown.fetch_add(1, Relaxed);
                self.say(&format!("a pipeline's description: {why}"));
                None
            }
        };
        self.by_object.write().unwrap_or_else(|e| e.into_inner()).insert(object, (words, program.clone()));
        program
    }

    /// The pipeline to draw with now. `None`: not yet, or never (counted).
    pub(crate) fn ready<'a>(&self, p: &'a Program, quad: bool) -> Option<&'a Arc<Made>> {
        let with_mask = || {
            self.note(&p.of, true, &p.words);
            self.pipelines.get(&p.of, true)
        };
        let made = if quad { p.quad.get_or_init(with_mask) } else { &p.whole };
        let made = made.instead().unwrap_or(made);
        if self.pipelines.want(made) {
            return Some(made);
        }
        if let Some(why) = made.failed() {
            self.counts.without.fetch_add(1, Relaxed);
            self.say(why);
            return None;
        }
        // (It may only have been asked for ahead of its time, or its state went because nobody wanted it for long: now it is wanted.)
        if self.skip_world_draws && is_world_geometry(&p.of) {
            let _ = self.pipelines.get(&p.of, quad);
            self.counts.late.fetch_add(1, Relaxed);
            return None;
        }
        let began = Instant::now();
        let there = self.counts.while_it_stands(|| {
            let _ = self.pipelines.get(&p.of, quad);
            !self.wait.is_zero() && made.wait(self.wait).is_some()
        });
        self.counts.waited_us.fetch_add(began.elapsed().as_micros() as u64, Relaxed);
        slow::spent(On::Programs, began.elapsed());
        // (The card may just have refused it with a program of Fidelity's.)
        if !there && let Some(other) = made.instead().filter(|other| self.pipelines.want(other)) {
            return Some(other);
        }
        if !there {
            self.counts.late.fetch_add(1, Relaxed);
        }
        there.then_some(made)
    }

    fn say(&self, why: &str) {
        let mut f = self.failed.lock().unwrap_or_else(|e| e.into_inner());
        if f.len() < 40 && !f.iter().any(|w| w == why) {
            tracing::warn!(why, "PC renderer: a pipeline that will not draw");
            f.push(why.to_owned());
        }
    }

    pub(crate) fn waiting(&self) -> u64 {
        self.pipelines.stats().waiting
    }

    /// Whether some draw waits for its pipeline, now or since somebody asked last. (For one: [`super::ends`].)
    pub(super) fn stood(&self) -> bool {
        self.counts.stood.swap(0, Relaxed) > 0 || self.counts.standing.load(Relaxed) > 0
    }

    /// How draws wait, for the player ([`building`]).
    pub(super) fn waits(&self) -> building::Counts {
        let s = self.pipelines.stats();
        let [standing, waited] = [&self.counts.standing, &self.counts.waited_us].map(|n| n.load(Relaxed));
        building::Counts { standing, waited, compiled: s.made.saturating_sub(s.from_disk), loaded: s.from_disk }
    }

    pub(crate) fn line(&self) -> String {
        let (c, s) = (&self.counts, self.pipelines.stats());
        let n = |v: &AtomicU64| v.load(Relaxed);
        format!(
            "pipelines: {} objects of the engine's ({} not understood), {} made in {:.0} ms of threads (longest {:.0} ms), {} of them from disk in {:.0} ms, {} gone again ({} \
             may stay), {} waiting, {} failed; \
             {} draws left out until theirs is there, {} for good; waited {} ms; {} root signatures; {}; {} drawn with so far, in all runs",
            n(&c.objects),
            n(&c.unknown),
            s.made,
            s.milliseconds,
            s.longest_milliseconds,
            s.from_disk,
            s.from_disk_milliseconds,
            s.gone,
            self.pipelines.most(),
            s.waiting,
            s.failed,
            n(&c.late),
            n(&c.without),
            n(&c.waited_us) / 1000,
            s.signatures,
            self.pipelines.kept(),
            self.drawn.as_ref().map_or(0, Drawn::len)
        )
    }
}

/// True for 3D depth-tested world geometry draws (G-buffer, depth prepass, shadow cascades, transparent world),
/// which are redrawn every frame while visible. False for compute dispatches (one-shot lighting tables) and
/// depthless or depth-disabled draws (atlases, LUTs, UI, UAV bakes).
fn is_world_geometry(of: &Pipeline) -> bool {
    of.compute.is_none()
        && of.graphics.as_ref().is_some_and(|g| g.depth_format.0 != 0 && g.depth.DepthEnable.as_bool())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::render::desc::Graphics;
    use windows::Win32::Graphics::Direct3D12::*;
    use windows::Win32::Graphics::Dxgi::Common::{DXGI_FORMAT, DXGI_SAMPLE_DESC};

    fn gfx(depth_format: i32, depth_enable: bool) -> Graphics {
        Graphics {
            blend: D3D12_BLEND_DESC::default(),
            sample_mask: u32::MAX,
            rasterizer: D3D12_RASTERIZER_DESC::default(),
            depth: D3D12_DEPTH_STENCIL_DESC1 { DepthEnable: depth_enable.into(), ..Default::default() },
            inputs: Vec::new(),
            strip_cut: D3D12_INDEX_BUFFER_STRIP_CUT_VALUE_DISABLED,
            topology: 0,
            targets: D3D12_RT_FORMAT_ARRAY::default(),
            depth_format: DXGI_FORMAT(depth_format),
            samples: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
        }
    }

    #[test]
    fn world_geometry_skips_only_depth_tested_graphics() {
        let compute = Pipeline { compute: Some(1), mesh: None, vertex: None, pixel: None, graphics: None };
        assert!(!is_world_geometry(&compute));

        let depthless = Pipeline { compute: None, mesh: None, vertex: Some(1), pixel: Some(2), graphics: Some(gfx(0, false)) };
        assert!(!is_world_geometry(&depthless));

        let depth_disabled = Pipeline { compute: None, mesh: Some(1), vertex: None, pixel: Some(2), graphics: Some(gfx(20, false)) };
        assert!(!is_world_geometry(&depth_disabled));

        let world = Pipeline { compute: None, mesh: Some(1), vertex: None, pixel: Some(2), graphics: Some(gfx(20, true)) };
        assert!(is_world_geometry(&world));
    }
}
