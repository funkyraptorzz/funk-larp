//! Host pipelines are made by workers, from the start on: every pipeline
//! the list of an earlier run names ([`listed`], `super::created`) and
//! every one the title creates is queued at once. Startup workers continue
//! until the queue drains ([`startup_active`]), with the count
//! across the top of the picture ([`progress`]). Translating a shader and
//! the host driver's compile take from milliseconds to seconds each, and
//! the title draws with any of its 84,000 pipelines with no word before:
//! made at the first draw, each held the title's thread for its making
//! (one run: 1,050 first uses in 19 minutes of driving, 809 made by
//! title threads).
//!
//! A draw or dispatch whose pipeline is still not made (a first run has no
//! list, and the title creates its second batch 23 s before its world)
//! asks for it ahead of the queue and waits ([`ready`]).
//!
//! By default, a graphics pipeline made before any draw asked for it is released as
//! soon as it is made ([`Pending::make`]): what its making leaves is its
//! cached blob on disk (`super::blobs`), compiled if the host had none or
//! refused the one it had, and the first draw with it makes it again from
//! that blob, in milliseconds, on the thread that asks ([`claim`]). Kept
//! alive, each of the 95,000 held its own cache of the driver's code and
//! its SPIR-V in the host's memory for the whole run (11.7 GB resident in
//! one run, the size of the blobs on disk), for the few thousand a
//! session draws with. Set `keep_graphics_pipelines = on` or
//! `LARP_KEEP_GRAPHICS_PIPELINES=1` to retain those pipelines through first use.
//!
//! A compute pipeline is kept from its making on, as the title holds its
//! own: it creates each of its few thousand before its world. They are the
//! slowest to make again from a blob, a thread that dispatches with one not
//! made makes it itself, and a dispatch dropped meanwhile loses what later
//! passes and frames read ([`Pending::lasting`]).

use std::collections::{BTreeSet, HashMap, HashSet, VecDeque};
use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU32, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex, OnceLock};
use std::time::{Duration, Instant};

use super::Shader;
use super::drivercomp::Demand;
use super::host::{GraphicsState, HostPipeline};

/// Startup preload priority tiers for graphics pipelines kept resident in RAM.
const TIER_NONE: u8 = 0;
/// Previously drawn in an earlier session (`drawn-pipelines.txt`), bake, or cull.
const TIER_DRAWN: u8 = 1;
/// Depth-only shadow casters (`graphics_no_depth` with `NumRenderTargets == 0`).
const TIER_NO_DEPTH_SHADOW: u8 = 2;
/// Remaining non-depth-tested graphics pipelines (lighting, post-FX, UI, decals).
const TIER_NO_DEPTH_OTHER: u8 = 3;
/// Gameplay hot-set pipelines (`hot-pipelines.txt`), queued in creation-cost
/// order (most expensive first) so the costliest gameplay creates are resident
/// before the cheaper ones while the menu holds.
const TIER_HOT: u8 = 4;

/// `LARP_PRELOAD_NO_DEPTH` policy for keeping non-async graphics pipelines
/// resident in RAM during startup to eliminate mid-gameplay draw stalls.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum PreloadNoDepthMode {
    /// Preload previously drawn/bake/cull pipelines plus all `rts == 0`
    /// depth-only shadow-caster `graphics_no_depth` PSOs.
    Auto,
    /// Preload `drawn` + all `graphics_no_depth` guarded by the unified RAM floor.
    All,
    /// Preload `drawn` + all `graphics_no_depth` down to an emergency 1.5 GiB floor.
    Force,
    /// Preload only previously drawn, bake, and cull pipelines (the default
    /// on every platform).
    Drawn,
    /// Disable `graphics_no_depth` startup preloading.
    Off,
}

fn parse_preload_no_depth_mode(val: Option<&str>) -> PreloadNoDepthMode {
    let default = PreloadNoDepthMode::Drawn;
    let Some(raw) = val else {
        return default;
    };
    let s = raw.trim().to_ascii_lowercase();
    if s.is_empty() {
        return default;
    }
    match s.as_str() {
        "auto" | "1" | "on" | "true" | "yes" | "shadows" | "shadow" | "rts0" => {
            PreloadNoDepthMode::Auto
        }
        "all" => PreloadNoDepthMode::All,
        "force" => PreloadNoDepthMode::Force,
        "drawn" | "used" => PreloadNoDepthMode::Drawn,
        "0" | "off" | "false" | "no" => PreloadNoDepthMode::Off,
        _ => {
            tracing::warn!(
                value = raw,
                "LARP_PRELOAD_NO_DEPTH: unrecognized value (expected auto, shadows, all, force, drawn, or off); using default"
            );
            default
        }
    }
}

fn preload_no_depth_mode() -> PreloadNoDepthMode {
    static MODE: OnceLock<PreloadNoDepthMode> = OnceLock::new();
    *MODE.get_or_init(|| {
        let env = std::env::var("LARP_PRELOAD_NO_DEPTH").ok();
        let mode = parse_preload_no_depth_mode(env.as_deref());
        tracing::info!(?mode, "pipelines: graphics_no_depth startup preload mode");
        mode
    })
}

/// Whether a startup preload tier is eligible at all under the current
/// `LARP_PRELOAD_NO_DEPTH` mode, before the unified optional-residency memory
/// guard ([`OPTIONAL_RETENTION_LOW`]) is applied.
fn preload_eligible(mode: PreloadNoDepthMode, tier: u8) -> bool {
    match (mode, tier) {
        (PreloadNoDepthMode::Off, _) | (_, TIER_NONE) => false,
        (PreloadNoDepthMode::Drawn, TIER_DRAWN) => true,
        (PreloadNoDepthMode::Drawn, _) => false,
        (PreloadNoDepthMode::Auto, TIER_DRAWN | TIER_NO_DEPTH_SHADOW) => true,
        (PreloadNoDepthMode::Auto, _) => false,
        (PreloadNoDepthMode::All, TIER_DRAWN | TIER_NO_DEPTH_SHADOW | TIER_NO_DEPTH_OTHER) => true,
        (PreloadNoDepthMode::Force, TIER_DRAWN | TIER_NO_DEPTH_SHADOW | TIER_NO_DEPTH_OTHER) => true,
        _ => false,
    }
}

static PRELOAD_RAM_SKIPPED: AtomicU64 = AtomicU64::new(0);

/// Whether the preload tier may keep a pipeline of `tier` resident: its mode
/// preloads that tier, the drawn-retention decision is not overridden, and the
/// unified optional-residency guard has not paused retention.
fn preload_allowed_for(tier: u8) -> bool {
    let mode = preload_no_depth_mode();
    if !preload_eligible(mode, tier) {
        return false;
    }
    // A previously drawn pipeline's retention is the drawn-pipeline decision
    // (`LARP_KEEP_DRAWN_PIPELINES`): the preload tier must not keep it anyway.
    if tier == TIER_DRAWN && !keep_drawn_pipelines_enabled() {
        return false;
    }
    if OPTIONAL_RETENTION_LOW.load(Ordering::Relaxed) {
        PRELOAD_RAM_SKIPPED.fetch_add(1, Ordering::Relaxed);
        return false;
    }
    true
}

/// Whether `g` (whose canonical [`GraphicsState::describe`] text is `described`)
/// draws depth-tested color world geometry (`DepthEnable && depth_format != 0 && NumRenderTargets > 0`).
/// Depth-only passes (`NumRenderTargets == 0`, e.g. shadow casters) return `false`
/// so they classify into [`TIER_NO_DEPTH_SHADOW`].
fn is_depth_tested_geometry(g: &GraphicsState, described: &str) -> bool {
    if g.targets.NumRenderTargets == 0 || !described.contains("DepthEnable: BOOL(1)") {
        return false;
    }
    // `GraphicsState::describe` writes `... {:?} {} {:?}` for `(targets, depth_format.0, samples)`.
    let Some(before_samples) = described.rsplit_once(" DXGI_SAMPLE_DESC").map(|(prefix, _)| prefix) else {
        return false;
    };
    let Some(depth_fmt) = before_samples.rsplit(' ').next().and_then(|s| s.parse::<i32>().ok()) else {
        return false;
    };
    depth_fmt != 0
}

/// What a host pipeline is made from, and the host pipeline once made.
pub(crate) struct Pending {
    shaders: Vec<Arc<Shader>>,
    pub(crate) graphics: Option<Arc<GraphicsState>>,
    queue_state: AtomicU8,
    /// Startup preload tier ([`TIER_NONE`]..=[`TIER_HOT`]).
    preload_tier: AtomicU8,
    /// The worker making it now, as its index plus one; 0 while no worker
    /// is ([`Queue::pop`] sets it, the worker clears it when done): whose
    /// priority a thread that waits for it raises ([`boost_maker`]).
    maker: AtomicU32,
    made: OnceLock<Option<HostPipeline>>,
    /// What identifies it across runs (shader containers and state).
    key: String,
    /// The frame a draw or dispatch first asked for it in ([`first_ask`]).
    asked: AtomicU64,
    /// It was made with nothing asking for it and released
    /// ([`Pending::make`]): the title's creation of it queues it no more
    /// ([`queue`]), the first draw or dispatch with it does.
    warmed: AtomicBool,
    /// Re-queued by [`created`] after startup hold ended (revive-on-recreate)
    /// so a worker reloads its blob before the first draw arrives.
    revived: AtomicBool,
    /// Created by the title during its world's load (after the menu's hold,
    /// before the render phases): made and kept, since the world draws it
    /// within seconds ([`created`]).
    world: AtomicBool,
    /// Draws and dispatches dropped while it was being made: how many, the
    /// first and the last frame ([`note_dropped`]).
    #[cfg(feature = "diagnostics")]
    dropped: Mutex<Option<(u64, u64, u64)>>,
    /// The quad mask variant of this one's pipeline ([`Pending::quad_of`]),
    /// made with its graphics state.
    base: Option<Arc<Pending>>,
}

// SAFETY: D3D12 objects are free-threaded; the graphics state (whose input
// elements point into its own names) is only read after creation.
unsafe impl Send for Pending {}
// SAFETY: as above.
unsafe impl Sync for Pending {}

impl Pending {
    pub(crate) fn new(shaders: Vec<Arc<Shader>>, graphics: Option<Arc<GraphicsState>>) -> Pending {
        let described = graphics.as_deref().map(GraphicsState::describe);
        Self::new_described(shaders, graphics, described.as_deref().unwrap_or(""))
    }

    pub(crate) fn new_described(
        shaders: Vec<Arc<Shader>>,
        graphics: Option<Arc<GraphicsState>>,
        described: &str,
    ) -> Pending {
        let key = key_of_described(shaders.iter().map(|s| (s.stage, s.hash.as_str())), described);
        let is_compute = matches!(shaders.as_slice(), [only] if only.stage == "compute");
        let tier = if is_compute {
            TIER_NONE
        } else if shaders
            .iter()
            .any(|s| s.cull || crate::draw::BAKE_PIXEL_SHADERS.contains(&s.hash.as_str()))
        {
            TIER_DRAWN
        } else if let Some(g) = graphics.as_deref() {
            if is_depth_tested_geometry(g, described) {
                TIER_NONE
            } else if g.targets.NumRenderTargets == 0 {
                TIER_NO_DEPTH_SHADOW
            } else {
                TIER_NO_DEPTH_OTHER
            }
        } else {
            TIER_NONE
        };
        Pending {
            shaders,
            graphics,
            queue_state: AtomicU8::new(NOT_QUEUED),
            preload_tier: AtomicU8::new(tier),
            maker: AtomicU32::new(0),
            made: OnceLock::new(),
            key,
            asked: AtomicU64::new(u64::MAX),
            warmed: AtomicBool::new(false),
            revived: AtomicBool::new(false),
            world: AtomicBool::new(false),
            #[cfg(feature = "diagnostics")]
            dropped: Mutex::new(None),
            base: None,
        }
    }

    /// What the quad mask variant of `base`'s host pipeline is made from
    /// (`super::quad_pipeline`): the same shaders and graphics state, and a key
    /// of its own.
    pub(crate) fn quad_of(base: &Arc<Pending>) -> Pending {
        Pending {
            shaders: base.shaders.clone(),
            graphics: None,
            queue_state: AtomicU8::new(NOT_QUEUED),
            preload_tier: AtomicU8::new(TIER_NONE),
            maker: AtomicU32::new(0),
            made: OnceLock::new(),
            key: quad_key(&base.key),
            asked: AtomicU64::new(u64::MAX),
            warmed: AtomicBool::new(false),
            revived: AtomicBool::new(false),
            world: AtomicBool::new(false),
            #[cfg(feature = "diagnostics")]
            dropped: Mutex::new(None),
            base: Some(base.clone()),
        }
    }

    fn preload_tier(&self) -> u8 {
        self.preload_tier.load(Ordering::Relaxed)
    }

    fn mark_preload_drawn(&self) {
        if !self.computes() {
            self.preload_tier.store(TIER_DRAWN, Ordering::Relaxed);
        }
    }

    fn mark_preload_hot(&self) {
        if !self.computes() {
            self.preload_tier.store(TIER_HOT, Ordering::Relaxed);
        }
    }

    fn should_preload_keep(&self) -> bool {
        if self.computes() {
            return false;
        }
        let tier = self.preload_tier();
        tier != TIER_NONE && preload_allowed_for(tier)
    }

    /// Whether a draw or dispatch asked for it, as the driver's admission
    /// gate takes it (`super::drivercomp::admit`).
    fn demand(&self) -> Demand<'_> {
        Demand(&self.asked)
    }

    /// What identifies it across runs ([`key_of`]).
    pub(crate) fn key(&self) -> &str {
        &self.key
    }

    /// Why it is never made, if it is not: the driver's compiler crashed on
    /// it before, with the guard on ([`is_bad_key`]), or [`left_out`].
    fn left_out_why(&self) -> Option<&'static str> {
        if is_bad_key(&self.key) {
            SKIPPED_BAD.fetch_add(1, Ordering::Relaxed);
            return Some("the driver's compiler (amdxc64.dll) crashed on it before (warm-bad.txt, LARP_COMPILER_GUARD=0: made)");
        }
        left_out(&self.shaders)
    }

    /// Makes the host pipeline, and keeps it if it is a compute pipeline,
    /// if a draw has asked for it or if it cannot be made (which is kept
    /// as the answer); a graphics pipeline nothing has asked for is
    /// released, its blob on disk, and stands as not queued again. That
    /// choice is made under the queue's lock, where a first ask queues it
    /// ([`start`]): an ask before the choice is seen by it, and one after
    /// finds the pipeline not queued.
    pub(super) fn make(&self) {
        struct ReviveGuard(bool);
        impl Drop for ReviveGuard {
            fn drop(&mut self) {
                if self.0 {
                    REVIVE_IN_FLIGHT.fetch_sub(1, Ordering::Relaxed);
                }
            }
        }
        let revived = self.revived.swap(false, Ordering::Relaxed);
        let _revive_guard = ReviveGuard(revived);
        if self.made.get().is_some() {
            return;
        }
        // The catalog can already be queued when the guard trips. Let the
        // worker finish its queue accounting without entering the driver.
        if self.defer_after_faults(GUARD_CAUGHT.load(Ordering::Relaxed)) {
            DEFERRED.fetch_add(1, Ordering::Relaxed);
            return;
        }
        if let Some(why) = self.left_out_why() {
            tracing::info!(pipeline = %self.key, reason = why, "pipeline: left out");
            let _ = self.made.set(None);
            let (lock, done) = &DONE;
            let _held = lock.lock().unwrap_or_else(|e| e.into_inner());
            done.notify_all();
            return;
        }
        let host = || match &self.base {
            None => HostPipeline::new(&self.shaders, self.graphics.as_deref(), false, self.demand()),
            Some(base) => {
                let made = HostPipeline::new(&self.shaders, base.graphics.as_deref(), true, self.demand());
                if let Some(p) = &made {
                    tracing::debug!(shaders = ?self.shaders, pixel_stage_added = p.quad_stage, "quad mask variant: made");
                    #[cfg(feature = "diagnostics")]
                    crate::draw::quad_variant_made(p.quad_stage);
                }
                made
            }
        };
        // A graphics pipeline nothing has asked for is made only for its
        // blob (released below), so not at all when its blob is there
        // already (`super::blobs::unless_on_disk`): at a start after the
        // first, the listed ones were all read and created from their blobs
        // and released again, 102,687 in 43 to 47 s of the menu's hold
        // (two runs: 17 GB of blobs read). A draw asking for it
        // since makes it now; one asking later finds it released.
        // Keep pipelines resident besides compute/already-asked when:
        // 1. Resident mode, or previously drawn (`drawn-pipelines.txt`), the
        //    gameplay hot set (`hot-pipelines.txt`, cost-aware: once the
        //    unified optional-residency memory guard pauses, only the
        //    high-cost ones are kept), quad mask variants and the preload
        //    tiers, all under that same guard.
        // 2. Dynamic pipelines the title creates during gameplay after startup
        //    has settled (`late` — Claude's S2 fix).
        let compute = self.computes();
        let late = !HOLD.load(Ordering::Relaxed)
            && LISTED_QUEUED.load(Ordering::Relaxed)
            && !AT_PHASES.load(Ordering::Relaxed)
            && WAITING.load(Ordering::Relaxed) < 256;
        let retention_low = OPTIONAL_RETENTION_LOW.load(Ordering::Relaxed);
        let hot = !compute
            && (keep_hot_pipeline(&self.key, retention_low) || late || revived);
        let keep_drawn = !compute && keep_drawn_pipeline(&self.key);
        // A quad mask variant is kept once made, under the same guard as the
        // drawn ones: the runs list a few hundred (`super::created::note_quad`)
        // and make them while the title is held; released there, each was made
        // again at its first draw, and drawn whole with its base pipeline until
        // then ([`ready`]), which shows (dithered clouds flickering).
        let keep_quad = !compute && keeps_quad_variant(self.base.is_some(), retention_low);
        // One the title created during its world's load (`LARP_KEEP_WORLD_LOAD`)
        // is made and kept too, as if a draw had asked for it, under the same
        // guard as the drawn ones and the quad mask variants.
        let world = !compute && kept_under_commit_guard(self.world.load(Ordering::Relaxed), retention_low);
        let keep_preload = self.should_preload_keep();
        let keep_resident = compute || keep_quad || keep_graphics_pipelines() || keep_drawn || hot || world || keep_preload;
        // With the driver's own cache cold, one drawn in an earlier run is
        // made now too, though its blob is on disk, and released as the
        // others are: the driver keeps what it compiled, so its first draw
        // in play does not wait on that compile ([`warms_driver`]).
        let for_driver = !keep_resident && warms_driver(compute, &self.key);
        let warming = self.needs_blob_only(keep_resident) && !for_driver;
        // A pipeline made only for its blob, whose blob the warm manifest
        // names and is on disk, is passed over without being described
        // (`super::manifest`): no translation, no root signature.
        let expected = if warming { super::manifest::expected(&self.key) } else { None };
        let decision = super::manifest::warm_decision(
            super::manifest::mode(),
            warming,
            expected.is_some(),
            expected.as_deref().is_some_and(super::blobs::on_disk),
        );
        let skip = decision == super::manifest::Warm::Skip;
        let warmed = warm_or_make(
            skip,
            || {
                forget_described();
                let (made, passed) = super::blobs::unless_on_disk(warming, host);
                let name = super::blobs::take_last_name();
                let checked = match (decision, expected.as_deref()) {
                    (super::manifest::Warm::Verify, Some(expected)) => {
                        super::manifest::verified(&self.key, expected, name.as_deref())
                    }
                    _ => true,
                };
                if made.is_some() || passed {
                    super::manifest::note(&self.key, name, super::samplers::take_run_own());
                } else if !checked {
                    super::manifest::forget(&self.key);
                }
                (made, passed)
            },
            || self.release_if_unasked(keep_resident),
            || {
                forget_described();
                let made = host();
                if made.is_some() {
                    let name = super::blobs::take_last_name();
                    super::manifest::note(&self.key, name, super::samplers::take_run_own());
                }
                made
            },
        );
        // Passed over and released: only now is it not made.
        let (passed_over, skipped) = passed_over_counted(skip, warmed.is_none());
        if passed_over {
            super::blobs::PASSED_OVER.fetch_add(1, Ordering::Relaxed);
        }
        if skipped {
            super::manifest::SKIPPED.fetch_add(1, Ordering::Relaxed);
        }
        let Some(made) = warmed else {
            let (lock, done) = &DONE;
            let _held = lock.lock().unwrap_or_else(|e| e.into_inner());
            done.notify_all();
            return;
        };
        if made.is_none() || !self.release_if_unasked(keep_resident) {
            if world && made.is_some() {
                WORLD_LOAD_KEPT.fetch_add(1, Ordering::Relaxed);
            }
            let kept = if compute {
                &KEPT_COMPUTE
            } else if hot && self.asked.load(Ordering::Relaxed) == u64::MAX {
                &KEPT_HOT
            } else if keep_preload && self.asked.load(Ordering::Relaxed) == u64::MAX {
                &KEPT_PRELOADED
            } else {
                &KEPT_FOR_DRAWS
            };
            let prev = kept.fetch_add(u64::from(made.is_some()), Ordering::Relaxed);
            if (keep_drawn || keep_quad || world || hot || keep_preload)
                && made.is_some()
                && (prev + 1).is_multiple_of(OPTIONAL_RETENTION_CHECK_STRIDE)
            {
                refresh_optional_retention_guard();
            }
            let _ = self.made.set(made);
        } else {
            RELEASED.fetch_add(1, Ordering::Relaxed);
            if for_driver && made.is_some() {
                MADE_FOR_DRIVER.fetch_add(1, Ordering::Relaxed);
            }
            drop(made);
        }
        {
            let (lock, done) = &DONE;
            let _held = lock.lock().unwrap_or_else(|e| e.into_inner());
            done.notify_all();
        }
        #[cfg(feature = "diagnostics")]
        if let Some((count, first, last)) = self.dropped.lock().unwrap_or_else(|e| e.into_inner()).take() {
            tracing::debug!(
                count,
                first,
                last,
                shaders = %self.named(),
                "pipeline: made after draws or dispatches with it were dropped while it was being made"
            );
        }
    }

    fn defer_after_faults(&self, caught: u64) -> bool {
        if caught < GUARD_PAUSE_AT {
            return false;
        }
        // Serialize with start(REQUESTED). A racing draw either owns this
        // compile or queues it again. No blob was made, so leave warmed alone.
        let _queue = QUEUE.lock().unwrap_or_else(|e| e.into_inner());
        if self.asked.load(Ordering::Relaxed) != u64::MAX {
            return false;
        }
        self.queue_state.store(NOT_QUEUED, Ordering::Relaxed);
        true
    }

    /// Leaves a disk-warmed pipeline available to be queued by its first
    /// draw. An ask racing the warmup observes this change under QUEUE.
    pub(super) fn release_if_unasked(&self, keep_resident: bool) -> bool {
        if keep_resident {
            return false;
        }
        let _queue = QUEUE.lock().unwrap_or_else(|e| e.into_inner());
        if self.asked.load(Ordering::Relaxed) != u64::MAX {
            return false;
        }
        self.warmed.store(true, Ordering::Relaxed);
        self.queue_state.store(NOT_QUEUED, Ordering::Relaxed);
        true
    }

    pub(super) fn needs_blob_only(&self, keep_resident: bool) -> bool {
        !keep_resident && self.asked.load(Ordering::Relaxed) == u64::MAX
    }

    /// Makes a previously `warmed` (blob-on-disk) pipeline on a low-priority
    /// background pre-warm worker and keeps it in `self.made`, waking any
    /// draw that raced in to wait for it. Does not touch `WAITING`.
    fn make_bg(&self) -> Option<u64> {
        if self.revived.swap(false, Ordering::Relaxed) {
            REVIVE_IN_FLIGHT.fetch_sub(1, Ordering::Relaxed);
        }
        if self.made.get().is_some() {
            return None;
        }
        if let Some(why) = self.left_out_why() {
            tracing::info!(pipeline = %self.key, reason = why, "pipeline: left out");
            let _ = self.made.set(None);
            let (lock, done) = &DONE;
            let _held = lock.lock().unwrap_or_else(|e| e.into_inner());
            done.notify_all();
            return None;
        }
        let made = match &self.base {
            None => HostPipeline::new(&self.shaders, self.graphics.as_deref(), false, self.demand()),
            Some(base) => HostPipeline::new(&self.shaders, base.graphics.as_deref(), true, self.demand()),
        };
        let count = made.is_some().then(|| KEPT_BG.fetch_add(1, Ordering::Relaxed) + 1);
        let _ = self.made.set(made);
        let (lock, done) = &DONE;
        let _held = lock.lock().unwrap_or_else(|e| e.into_inner());
        done.notify_all();
        count
    }

    /// Whether it is a compute pipeline.
    pub(super) fn computes(&self) -> bool {
        matches!(self.shaders.as_slice(), [only] if only.stage == "compute")
    }

    /// Whether it uses a mesh or amplification stage (world materials/geometry,
    /// which account for ~92% of gameplay `PipelineMake` stall time).
    fn has_mesh(&self) -> bool {
        self.shaders.iter().any(|s| matches!(s.stage, "mesh" | "amplification"))
    }

    /// Telemetry kind index: 0 = graphics (VS+PS/VS), 1 = mesh, 2 = quad variant, 3 = compute.
    fn kind_index(&self) -> usize {
        if self.computes() {
            3
        } else if self.base.is_some() {
            2
        } else if self.has_mesh() {
            1
        } else {
            0
        }
    }

    /// What the host driver compiles for it, one key per shader ([`Queue::pop`]):
    /// the shared container (never freed), and the low bit for a quad mask
    /// variant's pixel stage, which is a program of its own.
    fn stage_keys(&self) -> impl Iterator<Item = usize> + '_ {
        let quad = self.base.is_some();
        self.shaders
            .iter()
            .map(move |s| Arc::as_ptr(s) as usize | usize::from(quad && s.stage == "pixel"))
    }

    /// Whether what a draw or dispatch with it would have written can be
    /// lost for good if it did not run (said in the log): a dispatch's
    /// results are read by later passes and frames, and the title's
    /// decoration bake draws its characters' skin once, while it loads.
    fn lasting(&self) -> bool {
        self.computes()
            || self.shaders.iter().any(|s| crate::draw::BAKE_PIXEL_SHADERS.contains(&s.hash.as_str()))
            || (self.shaders.iter().any(|s| s.shadow) && crate::cullfirst::shadow_wait())
    }

    /// Its shaders with the title's names for them, from their containers
    /// (diagnostics).
    #[cfg(feature = "diagnostics")]
    fn named(&self) -> String {
        let named: Vec<String> = self
            .shaders
            .iter()
            .map(|s| {
                let name = s.container_bytes().and_then(|b| entry_name(&b).map(str::to_owned));
                format!("{} {} {}", s.stage, s.hash, name.as_deref().unwrap_or("?"))
            })
            .collect();
        named.join(", ")
    }
}

/// What identifies a title pipeline across runs: its shaders, by stage and
/// container hash, and a preformatted `GraphicsState::describe()` string.
pub(crate) fn key_of_described<'a>(
    shaders: impl Iterator<Item = (&'a str, &'a str)>,
    described: &str,
) -> String {
    let mut key = blake3::Hasher::new();
    for (stage, hash) in shaders {
        key.update(stage.as_bytes());
        key.update(hash.as_bytes());
    }
    key.update(described.as_bytes());
    key.finalize().to_hex()[..32].to_owned()
}

/// What identifies a title pipeline across runs: its shaders, by stage and
/// container hash, and all its graphics state holds.
#[cfg_attr(not(test), allow(dead_code))]
pub(crate) fn key_of<'a>(shaders: impl Iterator<Item = (&'a str, &'a str)>, graphics: Option<&GraphicsState>) -> String {
    let described = graphics.map(GraphicsState::describe);
    key_of_described(shaders, described.as_deref().unwrap_or(""))
}

/// The title's name of a shader (`PS_<name>_<hash>_Wrapped`), as its
/// container holds it (diagnostics).
#[cfg(feature = "diagnostics")]
fn entry_name(container: &[u8]) -> Option<&str> {
    const END: &[u8] = b"_Wrapped";
    let end = container.windows(END.len()).position(|w| w == END)? + END.len();
    let start = container[..end]
        .iter()
        .rposition(|b| !(b.is_ascii_alphanumeric() || *b == b'_'))
        .map_or(0, |i| i + 1);
    std::str::from_utf8(&container[start..end]).ok()
}

/// A draw or dispatch with `p` was dropped while it was being made
/// (diagnostics): its first such drop is said at once, with the shaders'
/// names; how many there were, and in which frames, when it is made. (The
/// frame lines' counts of drops by reason cover one second in five.)
#[cfg(feature = "diagnostics")]
pub(crate) fn note_dropped(p: &Pending) {
    let frame = crate::frame::current();
    let mut dropped = p.dropped.lock().unwrap_or_else(|e| e.into_inner());
    if let Some((count, _, last)) = dropped.as_mut() {
        *count += 1;
        *last = frame;
        return;
    }
    *dropped = Some((1, frame, frame));
    drop(dropped);
    tracing::debug!(
        frame,
        lasting = p.lasting(),
        shaders = %p.named(),
        "pipeline: a draw or dispatch dropped while it is being made (the first with this pipeline)"
    );
}

/// Why a pipeline has no host pipeline (diagnostics): its shaders that do
/// not translate, else "refused" or "being made"; `None` if it has one.
#[cfg(feature = "diagnostics")]
pub(crate) fn missing(p: &Pending) -> Option<String> {
    match p.made.get() {
        Some(Some(_)) => None,
        None => Some("being made".into()),
        Some(None) => {
            let failed: Vec<String> = p
                .shaders
                .iter()
                .filter(|s| matches!(s.translated.get(), Some(None)))
                .map(|s| format!("{} {}", s.stage, s.hash))
                .collect();
            Some(if failed.is_empty() {
                format!("refused {:?}", p.shaders)
            } else {
                failed.join(" + ")
            })
        }
    }
}

static KEEP_GRAPHICS_PIPELINES: OnceLock<bool> = OnceLock::new();

// The resident gameplay run reached about 65 GiB of process private commit.
// Warn about comparable workloads at startup without imposing a hard limit.
const STARTUP_COMMIT_HEADROOM_BYTES: u64 = 64 << 30;
const LOW_COMMIT_HEADROOM_BYTES: u64 = 8 << 30;
/// Stop retaining optional graphics pipelines (previously drawn, the gameplay
/// hot set, quad mask variants, and the preload tiers) once free physical RAM
/// or Windows commit headroom falls below 4 GiB so 16-32 GiB PCs cannot OOM,
/// and resume once both recover above 6 GiB (hysteresis).
const OPTIONAL_LOW_PHYS_BYTES: u64 = 4 << 30;
const OPTIONAL_LOW_COMMIT_BYTES: u64 = 4 << 30;
const OPTIONAL_RESUME_PHYS_BYTES: u64 = 6 << 30;
const OPTIONAL_RESUME_COMMIT_BYTES: u64 = 6 << 30;
/// Every this many optional keeps, the memory guard is sampled again.
const OPTIONAL_RETENTION_CHECK_STRIDE: u64 = 64;
const COMMIT_SAMPLE_INTERVAL: Duration = Duration::from_secs(30);

static OPTIONAL_RETENTION_LOW: AtomicBool = AtomicBool::new(false);

fn parse_keep_drawn_pipelines(value: Option<&str>) -> bool {
    !value.is_some_and(|v| {
        matches!(v.trim().to_ascii_lowercase().as_str(), "0" | "off" | "false" | "no")
    })
}

fn keep_drawn_pipelines_enabled() -> bool {
    static ENABLED: OnceLock<bool> = OnceLock::new();
    *ENABLED.get_or_init(|| {
        // The same reading as the preload run's own check (`preload_asked`),
        // so `LARP_PRELOAD=0 ` (cmd keeps the space) is a normal run here too.
        let preload = preload_asked(std::env::var("LARP_PRELOAD").ok().as_deref());
        !preload && parse_keep_drawn_pipelines(std::env::var("LARP_KEEP_DRAWN_PIPELINES").ok().as_deref())
    })
}

fn optional_retention_low(commit: u64, phys: u64) -> bool {
    commit < OPTIONAL_LOW_COMMIT_BYTES || phys < OPTIONAL_LOW_PHYS_BYTES
}

fn next_optional_retention_low(was_low: bool, commit: u64, phys: u64) -> bool {
    if was_low {
        !(commit >= OPTIONAL_RESUME_COMMIT_BYTES && phys >= OPTIONAL_RESUME_PHYS_BYTES)
    } else {
        optional_retention_low(commit, phys)
    }
}

fn refresh_optional_retention_guard_with(commit: u64, phys: u64) {
    let was_low = OPTIONAL_RETENTION_LOW.load(Ordering::Relaxed);
    let now_low = next_optional_retention_low(was_low, commit, phys);
    if now_low == was_low {
        return;
    }
    OPTIONAL_RETENTION_LOW.store(now_low, Ordering::Relaxed);
    if now_low {
        tracing::warn!(
            avail_commit_mb = commit >> 20,
            avail_phys_mb = phys >> 20,
            "pipelines: memory headroom fell below 4 GiB; pausing optional graphics pipeline retention \
             (drawn, hot, quad mask variants and preload) to avoid OOM"
        );
    } else {
        tracing::info!(
            avail_commit_mb = commit >> 20,
            avail_phys_mb = phys >> 20,
            "pipelines: memory headroom recovered above 6 GiB; resuming optional graphics pipeline retention"
        );
    }
}

fn refresh_optional_retention_guard() {
    if let Some((commit, phys)) = avail_memory_headroom() {
        refresh_optional_retention_guard_with(commit, phys);
    }
}

/// What a start does when the host driver's own pipeline cache is measured
/// cold (`super::blobs::driver_cache_cold`), `LARP_PRELOAD_COLD`: the
/// pipelines whose blobs are on disk are passed over at the start as when it
/// is warm, but each then compiles at its first draw in play, about a second
/// each on AMD's driver ("Preparing shaders" in the world, 2026-12-09). An
/// as-yet unmeasured cache (too few compute loads judged yet) is not cold, so
/// a warm/upgrading user is not made to re-create drawn pipelines at startup.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ColdDriver {
    /// `off`, the default: passed over as when warm.
    Off,
    /// `drawn`: every graphics pipeline drawn in an earlier run
    /// (`drawn-pipelines.txt`, not only the [`keep_drawn_pipelines_limit`]
    /// kept resident) is made at the start and released, which leaves the
    /// driver's cache warm for play and the process's memory as it was.
    Drawn,
    /// `all`: every one, about 85,000 more (on the order of an hour on
    /// 24 workers): to measure, not to play with.
    All,
}

fn parse_cold_driver(value: Option<&str>) -> ColdDriver {
    match value.map(|v| v.trim().to_ascii_lowercase()).as_deref() {
        Some("0" | "off" | "false" | "no" | "") | None => ColdDriver::Off,
        Some("all") => ColdDriver::All,
        Some("drawn" | "used") => ColdDriver::Drawn,
        Some(other) => {
            tracing::warn!(
                value = other,
                "LARP_PRELOAD_COLD: unrecognized value (expected off, drawn, or all); using off"
            );
            ColdDriver::Off
        }
    }
}

fn cold_driver_mode() -> ColdDriver {
    static MODE: OnceLock<ColdDriver> = OnceLock::new();
    *MODE.get_or_init(|| parse_cold_driver(std::env::var("LARP_PRELOAD_COLD").ok().as_deref()))
}

/// Whether a pipeline made only for its blob ([`Pending::needs_blob_only`])
/// is made all the same, to warm the driver's own cache ([`ColdDriver`]):
/// a graphics one, while that cache is measured cold, drawn in an earlier run
/// (or any, with `all`). Compute pipelines are made at the start anyway.
fn warms_driver(compute: bool, key: &str) -> bool {
    let mode = cold_driver_mode();
    warms_driver_for(mode, compute, mode != ColdDriver::Off && super::blobs::driver_cache_cold(), || {
        drawn_ever(key)
    })
}

fn warms_driver_for(mode: ColdDriver, compute: bool, cold: bool, drawn: impl FnOnce() -> bool) -> bool {
    !compute
        && cold
        && match mode {
            ColdDriver::Off => false,
            ColdDriver::All => true,
            ColdDriver::Drawn => drawn(),
        }
}

/// Whether draws asked for this graphics pipeline in an earlier run: the
/// whole list, uncapped ([`drawn_before`] is the part kept resident).
fn drawn_ever(key: &str) -> bool {
    prior_draws().contains(key)
}

fn drawn_before(key: &str) -> bool {
    prior_draws().contains(key)
}

/// The host pipeline [`Pending::make`] ends with for a pipeline, or `None`
/// if it was passed over for its blob and released ([`Pending::release_if_unasked`]).
///
/// `skip`: the warm manifest passes it over (`super::manifest::Warm::Skip`)
/// without describing it; otherwise `describe` makes it, loads it or passes
/// it over for its blob on disk (`super::blobs::unless_on_disk`), returning
/// what it made and whether it passed it over. Passed over either way, it is
/// released only if nothing asked for it meanwhile: the warming decision was
/// taken before (`Pending::needs_blob_only`), and a draw that asked since
/// then, under the queue's lock, makes `release` refuse, so the pipeline is
/// made here (`host`) rather than left unmade for a draw waiting for it.
fn warm_or_make<T>(
    skip: bool,
    describe: impl FnOnce() -> (Option<T>, bool),
    release: impl FnOnce() -> bool,
    host: impl FnOnce() -> Option<T>,
) -> Option<Option<T>> {
    let (made, passed) = if skip { (None, true) } else { describe() };
    if !passed {
        return Some(made);
    }
    if release() {
        return None;
    }
    Some(host())
}

/// Which counters a pipeline [`warm_or_make`] passed over adds to:
/// `super::blobs::PASSED_OVER`, and `super::manifest::SKIPPED` when the warm
/// manifest passed it over (`skip`). Neither unless it was `released`: one a
/// draw asked for meanwhile is made after all, and is counted as made.
fn passed_over_counted(skip: bool, released: bool) -> (bool, bool) {
    (released, released && skip)
}

/// Forgets what this thread's last description left for the warm manifest
/// (`super::blobs::take_last_name`, `super::samplers::take_run_own`), before
/// [`Pending::make`] describes a pipeline: what it notes is that pipeline's.
fn forget_described() {
    let _ = super::blobs::take_last_name();
    let _ = super::samplers::take_run_own();
}

/// Whether a quad mask variant is kept resident once made: yes, unless the
/// unified optional-residency guard ([`refresh_optional_retention_guard`]) is
/// low, which pauses this retention as it does the drawn, hot and preload ones.
fn keeps_quad_variant(is_quad_variant: bool, retention_low: bool) -> bool {
    kept_under_commit_guard(is_quad_variant, retention_low)
}

/// Whether a pipeline `wanted` resident is kept: not while the unified
/// optional-residency guard ([`refresh_optional_retention_guard`]) is low.
/// The one guard of the quad mask variants ([`keeps_quad_variant`]) and of
/// the world's load (`LARP_KEEP_WORLD_LOAD`, [`world_load_may_mark`]).
fn kept_under_commit_guard(wanted: bool, retention_low: bool) -> bool {
    wanted && !retention_low
}

fn keep_drawn_pipeline(key: &str) -> bool {
    keep_drawn_pipelines_enabled() && !OPTIONAL_RETENTION_LOW.load(Ordering::Relaxed) && drawn_before(key)
}

/// Sets the startup policy before any host pipelines are created.
pub fn configure_graphics_pipeline_residency(keep: bool) {
    if KEEP_GRAPHICS_PIPELINES.set(keep).is_ok() {
        tracing::info!(keep_graphics_pipelines = keep, "pipelines: graphics pipeline residency");
        if keep {
            if let Some(commit) = SystemCommit::sample() {
                commit.report(STARTUP_COMMIT_HEADROOM_BYTES, "startup");
            } else {
                tracing::warn!("resident graphics pipelines: could not read Windows system commit");
            }
        }
    }
}

fn keep_graphics_pipelines() -> bool {
    KEEP_GRAPHICS_PIPELINES.get().copied().unwrap_or(false)
}

struct SystemCommit {
    used: u64,
    limit: u64,
}

/// The process's peak committed private memory and peak working set, for
/// the startup phase line: two counters, no walk of the working set. `None`
/// where the system does not report them.
fn peak_memory() -> Option<(u64, u64)> {
    use windows_sys::Win32::System::ProcessStatus::{K32GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS};
    use windows_sys::Win32::System::Threading::GetCurrentProcess;
    let mut c = PROCESS_MEMORY_COUNTERS {
        cb: size_of::<PROCESS_MEMORY_COUNTERS>() as u32,
        ..Default::default()
    };
    // SAFETY: our own process and a sized structure.
    let filled = unsafe { K32GetProcessMemoryInfo(GetCurrentProcess(), &mut c, c.cb) } != 0;
    filled.then_some((c.PeakPagefileUsage as u64, c.PeakWorkingSetSize as u64))
}

impl SystemCommit {
    fn sample() -> Option<Self> {
        use windows_sys::Win32::System::ProcessStatus::{K32GetPerformanceInfo, PERFORMANCE_INFORMATION};
        let size = size_of::<PERFORMANCE_INFORMATION>() as u32;
        let mut info = PERFORMANCE_INFORMATION {
            cb: size,
            ..Default::default()
        };
        // SAFETY: the buffer and its size describe a writable PERFORMANCE_INFORMATION.
        if unsafe { K32GetPerformanceInfo(&mut info, size) } == 0 || info.PageSize == 0 || info.CommitLimit == 0 {
            return None;
        }
        Some(Self {
            used: (info.CommitTotal as u64).saturating_mul(info.PageSize as u64),
            limit: (info.CommitLimit as u64).saturating_mul(info.PageSize as u64),
        })
    }

    fn headroom(&self) -> u64 {
        self.limit.saturating_sub(self.used)
    }

    fn report(&self, threshold: u64, phase: &str) {
        let used_mib = self.used >> 20;
        let limit_mib = self.limit >> 20;
        let headroom_mib = self.headroom() >> 20;
        if self.headroom() < threshold {
            tracing::warn!(
                phase, used_mib, limit_mib, headroom_mib,
                warning_below_mib = threshold >> 20,
                "resident graphics pipelines: Windows commit headroom is low. Close other apps, check the Windows page file, or disable pipeline retention and restart."
            );
        } else {
            tracing::info!(phase, used_mib, limit_mib, headroom_mib, "resident graphics pipelines: Windows system commit");
        }
    }
}

/// Graphics pipelines kept for draws (including those retained at warmup), hot-set
/// graphics/mesh pipelines pre-warmed and kept at startup, background E-core
/// pre-warmed pipelines, compute pipelines (all kept), and the graphics pipelines
/// released as soon as made because nothing had asked ([`Pending::make`]).
static KEPT_FOR_DRAWS: AtomicU64 = AtomicU64::new(0);
static KEPT_PRELOADED: AtomicU64 = AtomicU64::new(0);
static KEPT_HOT: AtomicU64 = AtomicU64::new(0);
static KEPT_BG: AtomicU64 = AtomicU64::new(0);
static KEPT_COMPUTE: AtomicU64 = AtomicU64::new(0);
static RELEASED: AtomicU64 = AtomicU64::new(0);
/// Of [`RELEASED`], those made only to warm the driver's own cache
/// ([`warms_driver`]): their blobs were on disk.
static MADE_FOR_DRIVER: AtomicU64 = AtomicU64::new(0);

/// Mode for post-menu low-priority background pre-warming (`LARP_BG_PREWARM`).
/// Defaults to `Off` on every platform: the startup hot set (`hot_keys`)
/// already makes the pipelines gameplay draws, and the 2026-12-11 warm run
/// measured the `Mesh` pass (28k candidates, 100% shader-cache hits) pinning
/// NVIDIA's `D3D Background Thread` pool at 261-458% CPU right as gameplay
/// began (ss-prologue 58.2 -> 55.6 FPS, sx-prologue 1% low 26.0 -> 21.6 FPS).
/// `mesh` / `all` stay opt-in and are paced (`bg_pace_due`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum BgPrewarmMode {
    Off,
    Mesh,
    All,
}

fn parse_bg_prewarm_mode(raw: Option<&str>) -> BgPrewarmMode {
    let default = BgPrewarmMode::Off;
    let Some(raw) = raw.map(str::trim).filter(|s| !s.is_empty()) else {
        return default;
    };
    match raw.to_ascii_lowercase().as_str() {
        "0" | "off" | "false" | "none" => BgPrewarmMode::Off,
        "1" | "on" | "mesh" | "default" => BgPrewarmMode::Mesh,
        "all" | "full" => BgPrewarmMode::All,
        other => {
            tracing::warn!(value = other, "LARP_BG_PREWARM: expected off/mesh/all, using default");
            default
        }
    }
}

fn bg_prewarm_mode() -> BgPrewarmMode {
    static MODE: OnceLock<BgPrewarmMode> = OnceLock::new();
    *MODE.get_or_init(|| {
        parse_bg_prewarm_mode(std::env::var("LARP_BG_PREWARM").ok().as_deref())
    })
}

/// Opted-in background pre-warm workers sleep `BG_PACE_SLEEP` after every
/// `BG_PACE_EVERY` pipelines they actually make (`CreatePipelineState`), so
/// the driver's compile threads get idle gaps instead of being pinned for
/// the whole pass.
const BG_PACE_EVERY: u64 = 4;
const BG_PACE_SLEEP: Duration = Duration::from_millis(2);

/// Whether a worker that has made `made` pipelines should pause now.
fn bg_pace_due(made: u64) -> bool {
    made != 0 && made.is_multiple_of(BG_PACE_EVERY)
}

fn parse_bg_prewarm_threads(raw: Option<&str>) -> usize {
    const DEFAULT: usize = 2;
    let Some(raw) = raw.map(str::trim).filter(|s| !s.is_empty()) else {
        return DEFAULT;
    };
    match raw.parse::<usize>() {
        Ok(0) => 0,
        Ok(n) => n.clamp(1, 8),
        Err(_) => DEFAULT,
    }
}

fn bg_prewarm_threads() -> usize {
    static THREADS: OnceLock<usize> = OnceLock::new();
    *THREADS.get_or_init(|| {
        parse_bg_prewarm_threads(std::env::var("LARP_BG_PREWARM_THREADS").ok().as_deref())
    })
}

/// Candidate pipelines queued for post-menu background pre-warming (priority order:
/// quad-mask variants first, then mesh/amplification pipelines, then graphics if `All`).
static BG_QUEUE: OnceLock<Vec<Arc<Pending>>> = OnceLock::new();
static BG_CURSOR: AtomicUsize = AtomicUsize::new(0);
static BG_STOPPED: AtomicBool = AtomicBool::new(false);

/// Claims `p` exclusively for a background pre-warm worker if and only if
/// it finished startup warming (blob verified on disk), is not made yet,
/// and no draw or foreground worker has queued or claimed it.
fn claim_bg(p: &Pending) -> bool {
    if BG_STOPPED.load(Ordering::Relaxed) || p.made.get().is_some() || !p.warmed.load(Ordering::Relaxed) {
        return false;
    }
    let _queue = QUEUE.lock().unwrap_or_else(|e| e.into_inner());
    if p.made.get().is_some() || p.queue_state.load(Ordering::Relaxed) != NOT_QUEUED {
        return false;
    }
    p.queue_state.store(MAKING, Ordering::Relaxed);
    true
}

/// Checks VRAM headroom and process private resident RAM (throttled to every 250 ms)
/// so background pre-warming never causes VRAM pressure, shared-RAM spill, or high commit.
fn bg_memory_ok() -> Result<(), &'static str> {
    const MIN_VRAM_FREE_BYTES: u64 = 1536 << 20; // Keep >= 1.5 GiB free local VRAM headroom
    const MAX_SHARED_VRAM_BYTES: u64 = 2560 << 20; // Stop if shared system VRAM >= 2.5 GiB
    const MAX_PRIVATE_BYTES: u64 = 18 << 30; // Stop if private resident RAM >= 18 GiB
    // Stop if Windows commit (RAM + page file) has under 6 GiB left or the PC
    // under 4 GiB of RAM available: kept pipelines are charged to commit, not
    // to the working set, and the 17:32 run grew this process to 32.7 GB of
    // commit (16 GB resident) until the PC had 1.9 GB of RAM left.
    const MIN_COMMIT_HEADROOM_BYTES: u64 = 6 << 30;
    const MIN_AVAILABLE_RAM_BYTES: u64 = 4 << 30;

    static LAST_CHECK: AtomicU64 = AtomicU64::new(0);
    static LAST_REASON: AtomicU8 = AtomicU8::new(0);
    let now = crate::host::now_ms();
    let prev = LAST_CHECK.load(Ordering::Relaxed);
    if now.saturating_sub(prev) < 250 {
        return match LAST_REASON.load(Ordering::Relaxed) {
            0 => Ok(()),
            1 => Err("local VRAM headroom < 1.5 GiB"),
            2 => Err("shared VRAM >= 2.5 GiB"),
            4 => Err("Windows commit headroom < 6 GiB"),
            5 => Err("available RAM < 4 GiB"),
            _ => Err("private resident RAM >= 18 GiB"),
        };
    }
    LAST_CHECK.store(now, Ordering::Relaxed);
    if let Some([budget, used, _, shared_used]) = crate::host::host().and_then(|h| h.video_memory()) {
        if budget > 0 && used.saturating_add(MIN_VRAM_FREE_BYTES) >= budget {
            LAST_REASON.store(1, Ordering::Relaxed);
            return Err("local VRAM headroom < 1.5 GiB");
        }
        if shared_used >= MAX_SHARED_VRAM_BYTES {
            LAST_REASON.store(2, Ordering::Relaxed);
            return Err("shared VRAM >= 2.5 GiB");
        }
    }
    if crate::host::private_resident() >= MAX_PRIVATE_BYTES {
        LAST_REASON.store(3, Ordering::Relaxed);
        return Err("private resident RAM >= 18 GiB");
    }
    if SystemCommit::sample().is_some_and(|c| c.headroom() < MIN_COMMIT_HEADROOM_BYTES) {
        LAST_REASON.store(4, Ordering::Relaxed);
        return Err("Windows commit headroom < 6 GiB");
    }
    if crate::host::available_physical_ram().is_some_and(|a| a < MIN_AVAILABLE_RAM_BYTES) {
        LAST_REASON.store(5, Ordering::Relaxed);
        return Err("available RAM < 4 GiB");
    }
    LAST_REASON.store(0, Ordering::Relaxed);
    Ok(())
}

/// Spawns low-priority E-core background pre-warm workers after startup menu hold ends.
fn start_bg_prewarm() {
    static STARTED: std::sync::Once = std::sync::Once::new();
    STARTED.call_once(|| {
        let mode = bg_prewarm_mode();
        let workers = bg_prewarm_threads();
        if mode == BgPrewarmMode::Off || workers == 0 || BG_STOPPED.load(Ordering::Relaxed) {
            return;
        }
        let Some(queue) = BG_QUEUE.get() else {
            return;
        };
        let total = queue.len();
        if total == 0 {
            return;
        }
        tracing::info!(
            workers,
            mode = ?mode,
            candidates = total,
            "pipelines: background pre-warm started on E-cores (lowest priority, VRAM-guarded)"
        );
        for i in 0..workers {
            let mut builder = std::thread::Builder::new().name(format!("larp-prewarm-{i}"));
            if let Some(stack) = worker_stack() {
                builder = builder.stack_size(stack);
            }
            let _ = builder.spawn(move || {
                crate::host::background_thread();
                register_bg_worker_thread();
                // Lowest normal priority so title threads, recording, dstorage, and audio always preempt.
                // Boosted transiently to NORMAL by `set_bg_workers_boost(true)` if a foreground draw
                // enters a wait (preventing NVIDIA driver PSO-lock priority inversion).
                // SAFETY: plain priority call on our own thread.
                unsafe {
                    use windows_sys::Win32::System::Threading::*;
                    let prio = if FG_WAITERS.load(Ordering::Acquire) > 0 {
                        THREAD_PRIORITY_NORMAL
                    } else {
                        THREAD_PRIORITY_LOWEST
                    };
                    SetThreadPriority(GetCurrentThread(), prio);
                }
                let started = Instant::now();
                let mut made_here = 0u64;
                loop {
                    if BG_STOPPED.load(Ordering::Relaxed) {
                        break;
                    }
                    // Yield whenever a foreground title thread is actively waiting on or compiling a pipeline.
                    if FG_WAITERS.load(Ordering::Acquire) > 0
                        || IN_WAIT.load(Ordering::Relaxed) > 0
                        || HERE_NOW.load(Ordering::Relaxed) > 0
                    {
                        std::thread::sleep(Duration::from_millis(10));
                        continue;
                    }
                    if let Err(reason) = bg_memory_ok() {
                        if !BG_STOPPED.swap(true, Ordering::Relaxed) {
                            tracing::info!(
                                loaded = KEPT_BG.load(Ordering::Relaxed),
                                scanned = BG_CURSOR.load(Ordering::Relaxed).min(total),
                                total,
                                s = format_args!("{:.1}", started.elapsed().as_secs_f64()),
                                reason,
                                "pipelines: background pre-warm paused (memory headroom)"
                            );
                        }
                        break;
                    }
                    let idx = BG_CURSOR.fetch_add(1, Ordering::Relaxed);
                    if idx >= total {
                        if idx == total {
                            tracing::info!(
                                loaded = KEPT_BG.load(Ordering::Relaxed),
                                total,
                                s = format_args!("{:.1}", started.elapsed().as_secs_f64()),
                                "pipelines: background pre-warm finished"
                            );
                        }
                        break;
                    }
                    let p = &queue[idx];
                    if !claim_bg(p) {
                        continue;
                    }
                    let made = p.make_bg();
                    if let Some(loaded) = made
                        && loaded.is_multiple_of(2500)
                    {
                        tracing::info!(
                            loaded,
                            total,
                            s = format_args!("{:.1}", started.elapsed().as_secs_f64()),
                            "pipelines: background pre-warm progress"
                        );
                    }
                    // Each claim made a pipeline (`CreatePipelineState`):
                    // leave the driver's compile threads a gap every few.
                    made_here += 1;
                    if bg_pace_due(made_here) {
                        std::thread::sleep(BG_PACE_SLEEP);
                    }
                }
            });
        }
    });
}

/// Non-compute pipeline keys drawn in earlier runs (`super::created::hot`),
/// each with its creation cost (ms), pre-warmed and kept in parallel at
/// startup so gameplay draws do not stall on serial blob loads. Loaded once
/// on first check (~200 KB file, <2 ms).
fn hot_keys() -> &'static HashMap<String, u64> {
    static HOT: OnceLock<HashMap<String, u64>> = OnceLock::new();
    HOT.get_or_init(|| {
        let keys = super::created::hot();
        if !keys.is_empty() {
            tracing::info!(
                count = keys.len(),
                limit = super::created::hot_limit(),
                "pipelines: loaded gameplay hot set for startup pre-warm"
            );
        }
        keys.into_iter().collect()
    })
}

fn is_hot(key: &str) -> bool {
    hot_keys().contains_key(key)
}

/// The recorded creation cost (ms) of the hot-set pipeline `key`, or 0 if it
/// is not in the hot set.
fn hot_cost(key: &str) -> u64 {
    hot_keys().get(key).copied().unwrap_or(0)
}

/// Creation cost (ms) at or above which a hot-set pipeline stays resident
/// even while the unified optional-residency memory guard has paused retention
/// ([`OPTIONAL_RETENTION_LOW`]): the hot set exists to skip the serial
/// foreground create, so the expensive ones are kept and the cheap ones fall
/// back to the synchronous on-demand path in [`ready`]. Equal to
/// `created::DEFAULT_HOT_COST_MS`, so a key saved before costs were recorded
/// (unknown cost) is still kept under pressure.
const HOT_KEEP_UNDER_PRESSURE_MS: u64 = 100;

/// Whether a hot pipeline of `cost_ms` is kept resident under the unified
/// optional-residency memory guard: always while it holds, else only the
/// high-cost ones.
fn keep_hot_cost(cost_ms: u64, retention_low: bool) -> bool {
    !retention_low || cost_ms >= HOT_KEEP_UNDER_PRESSURE_MS
}

/// Whether the hot-set pipeline `key` is kept resident once made, honoring
/// the unified optional-residency memory guard ([`OPTIONAL_RETENTION_LOW`])
/// with cost priority.
fn keep_hot_pipeline(key: &str, retention_low: bool) -> bool {
    hot_keys().get(key).is_some_and(|&cost| keep_hot_cost(cost, retention_low))
}

/// Active foreground draw/dispatch pipeline waits. When > 0 (and menu hold is over),
/// regular workers stop popping low-priority `queued` items and active `larp-prewarm-*`
/// workers are transiently boosted to `THREAD_PRIORITY_NORMAL` so any worker holding
/// NVIDIA's internal `CreatePipelineState` process-heap lock releases it immediately.
static FG_WAITERS: AtomicUsize = AtomicUsize::new(0);
static BG_THREAD_HANDLES: Mutex<Vec<usize>> = Mutex::new(Vec::new());

/// In-flight count and total count of warmed pipelines revived when the title re-creates them.
const MAX_REVIVE_IN_FLIGHT: usize = 64;
static REVIVE_IN_FLIGHT: AtomicUsize = AtomicUsize::new(0);
static WINDOW_REVIVED: AtomicU64 = AtomicU64::new(0);

fn register_bg_worker_thread() {
    use windows_sys::Win32::Foundation::{DUPLICATE_SAME_ACCESS, DuplicateHandle};
    use windows_sys::Win32::System::Threading::{GetCurrentProcess, GetCurrentThread};
    let mut dup = std::ptr::null_mut();
    // SAFETY: duplicates the calling thread's pseudo-handle into a real handle for priority boosting.
    let ok = unsafe {
        let proc = GetCurrentProcess();
        DuplicateHandle(proc, GetCurrentThread(), proc, &mut dup, 0, 0, DUPLICATE_SAME_ACCESS)
    };
    if ok != 0 && !dup.is_null() {
        BG_THREAD_HANDLES
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .push(dup as usize);
    }
}

fn set_bg_workers_boost(boost: bool) {
    use windows_sys::Win32::System::Threading::{SetThreadPriority, THREAD_PRIORITY_LOWEST, THREAD_PRIORITY_NORMAL};
    let prio = if boost { THREAD_PRIORITY_NORMAL } else { THREAD_PRIORITY_LOWEST };
    let handles = BG_THREAD_HANDLES.lock().unwrap_or_else(|e| e.into_inner());
    for &h in handles.iter() {
        // SAFETY: duplicated thread handle owned for the life of the background pre-warm thread.
        unsafe { SetThreadPriority(h as _, prio) };
    }
}

struct FgWaitGuard;

impl FgWaitGuard {
    fn enter() -> Self {
        if FG_WAITERS.fetch_add(1, Ordering::AcqRel) == 0 {
            set_bg_workers_boost(true);
        }
        Self
    }
}

impl Drop for FgWaitGuard {
    fn drop(&mut self) {
        if FG_WAITERS.fetch_sub(1, Ordering::AcqRel) == 1 {
            set_bg_workers_boost(false);
            AVAILABLE.notify_all();
        }
    }
}

/// Split per-window pipeline wait telemetry reported on the 5 s release perf line.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct WindowWaits {
    pub(crate) made_here: u64,
    pub(crate) made_here_us: u64,
    pub(crate) waits: u64,
    pub(crate) wait_us: u64,
    /// Waits by pipeline kind: `[gfx, mesh, quad, compute]`.
    pub(crate) by_kind: [u64; 4],
    pub(crate) longest_us: u64,
    pub(crate) longest_kind: usize,
    pub(crate) from_blob: u64,
    pub(crate) compiled: u64,
    pub(crate) revived: u64,
    /// Draws and dispatches dropped for a pipeline still being made (only with `LARP_WAIT_PIPELINES=0`).
    pub(crate) dropped: u64,
}

impl WindowWaits {
    pub(crate) fn kind_name(idx: usize) -> &'static str {
        ["gfx", "mesh", "quad", "comp"][idx.min(3)]
    }
}

/// Title-thread pipeline waits since the last perf-line read:
/// `[0]` made_here count, `[1]` made_here_us, `[2]` total waits, `[3]` total wait_us,
/// `[4..8]` waits by kind (`gfx`, `mesh`, `quad`, `comp`), `[8]` from_blob, `[9]` compiled, `[10]` draws dropped.
static WINDOW_WAITS: [AtomicU64; 11] = [const { AtomicU64::new(0) }; 11];
static WINDOW_LONGEST: Mutex<(u64, usize)> = Mutex::new((0, 0));

fn record_window_wait(kind: usize, us: u64) {
    WINDOW_WAITS[2].fetch_add(1, Ordering::Relaxed);
    WINDOW_WAITS[3].fetch_add(us, Ordering::Relaxed);
    WINDOW_WAITS[4 + kind.min(3)].fetch_add(1, Ordering::Relaxed);
    let mut longest = WINDOW_LONGEST.lock().unwrap_or_else(|e| e.into_inner());
    if us > longest.0 {
        *longest = (us, kind.min(3));
    }
}

pub(crate) fn take_window_waits() -> WindowWaits {
    let raw = [0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10].map(|i| WINDOW_WAITS[i].swap(0, Ordering::Relaxed));
    let (longest_us, longest_kind) = {
        let mut l = WINDOW_LONGEST.lock().unwrap_or_else(|e| e.into_inner());
        let prev = *l;
        *l = (0, 0);
        prev
    };
    WindowWaits {
        made_here: raw[0],
        made_here_us: raw[1],
        waits: raw[2],
        wait_us: raw[3],
        by_kind: [raw[4], raw[5], raw[6], raw[7]],
        longest_us,
        longest_kind,
        from_blob: raw[8],
        compiled: raw[9],
        revived: WINDOW_REVIVED.swap(0, Ordering::Relaxed),
        dropped: raw[10],
    }
}

/// Signalled whenever a worker has made a pipeline.
static DONE: (Mutex<()>, Condvar) = (Mutex::new(()), Condvar::new());

/// Pipelines queued and not made yet.
static WAITING: AtomicU64 = AtomicU64::new(0);

/// Pipelines queued and not made yet (for the frame line).
pub(crate) fn waiting() -> u64 {
    WAITING.load(Ordering::Relaxed)
}

/// The host pipeline, once it is made: queued on first use, and waited for
/// however long it takes, whatever it is (graphics, mesh, compute, quad mask
/// variant), so no draw or dispatch is dropped for a pipeline being made.
/// `None` only for one that cannot be made, or, with `LARP_WAIT_PIPELINES=0`,
/// while it is being made.
///
/// Waiting does not depend on the title's watchdog being fed: it is fed
/// meanwhile where its heartbeat is known ([`feeder`]).
pub(crate) fn ready(p: &Arc<Pending>) -> Option<&HostPipeline> {
    ready_with(p, pipeline_waits())
}

/// [`ready`], waiting or not as `waits` says. A pipeline with a culling
/// shader is waited for either way, as is one that draws the title's
/// shadows (`LARP_SHADOW_WAIT`, on; `crate::cullfirst::shadow_wait`).
fn ready_with(p: &Arc<Pending>, waits: bool) -> Option<&HostPipeline> {
    let frame = crate::frame::current();
    if p.asked.load(Ordering::Relaxed) == u64::MAX
        && p.asked.compare_exchange(u64::MAX, frame, Ordering::Relaxed, Ordering::Relaxed).is_ok()
    {
        if let Some(base) = &p.base {
            // The next start makes the variant with its pipeline ([`listed`]).
            super::created::note_quad(&base.key);
        }
        if !p.computes() {
            // The next start keeps it resident once made ([`drawn_before`]).
            super::created::note_drawn(&p.key);
            if !is_hot(&p.key) {
                super::created::note_hot(&p.key);
            }
        }
    }
    if p.made.get().is_none() {
        start(p, REQUESTED);
        if waits
            || p.shaders.iter().any(|shader| shader.cull)
            || (p.shaders.iter().any(|shader| shader.shadow) && crate::cullfirst::shadow_wait())
        {
            wait_for(p, frame);
        } else {
            WINDOW_WAITS[10].fetch_add(1, Ordering::Relaxed);
        }
    }
    p.made.get()?.as_ref()
}

/// `LARP_WAIT_PIPELINES`: on unless an off word.
fn parse_wait_pipelines(value: Option<&str>) -> bool {
    !value.is_some_and(|v| {
        matches!(v.trim().to_ascii_lowercase().as_str(), "0" | "off" | "false" | "no")
    })
}

/// Whether draws and dispatches wait for their pipelines (the default).
/// `LARP_WAIT_PIPELINES=0` drops them until the workers have made it.
///
/// Dropping them is not harmless: two cold runs dropped the first frames of
/// work the title sets up once and then carries from frame to frame (hair
/// strands, the sky's and the lights' caches), and stayed wrong minutes after
/// every pipeline was made (hair broken, the scene darker).
fn pipeline_waits() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = parse_wait_pipelines(std::env::var("LARP_WAIT_PIPELINES").ok().as_deref());
        if !on {
            tracing::warn!("pipelines: draws and dispatches are dropped while their pipeline is made (LARP_WAIT_PIPELINES)");
        }
        on
    })
}

/// The title's watchdog heartbeat (0: not known for this build).
static HEARTBEAT: AtomicUsize = AtomicUsize::new(0);

/// The title's watchdog heartbeat is at `at` (`larp_loader::watchdog_heartbeat`).
pub(crate) fn feed_watchdog_at(at: usize) {
    HEARTBEAT.store(at, Ordering::Relaxed);
    feeder();
}

/// Whether the watchdog is fed for the whole run and not only while a title
/// thread waits for a pipeline: with GPU-based validation on
/// (`LARP_D3D12_GBV` with the debug layer; [`crate::host::d3d12_gbv_on`]). Validation
/// patches every shader, a pipeline's first use then takes a third of a
/// second to a second with no title thread in [`wait_for`], and the
/// world's first frame outlasts the watchdog's 30 seconds (one run
/// was ended by the watchdog). A frame's time under validation
/// says nothing the watchdog should judge.
fn feeds_always() -> bool {
    crate::host::d3d12_gbv_on()
}

/// Title threads waiting in [`wait_for`] now.
static IN_WAIT: AtomicU64 = AtomicU64::new(0);

/// A stretch of time in which title threads waited for pipelines
/// ([`wait_for`]), from the first wait to the last one's end with less
/// than a second between waits.
struct Episode {
    began: Instant,
    frame: u64,
    /// Library loads and compiles so far when it began, and those made by
    /// title threads ([`MADE_HERE`]).
    made: u64,
    here: u64,
    waits: u64,
    longest: Duration,
    /// When the last wait ended (`None` while one is under way).
    ended: Option<Instant>,
    /// When it was last said while under way ([`tell_episode`]).
    told: Option<Instant>,
}

static EPISODE: Mutex<Option<Episode>> = Mutex::new(None);

/// Library loads and compiles so far.
fn made_so_far() -> u64 {
    super::blobs::MADE.load(Ordering::Relaxed) + super::blobs::LOADED.load(Ordering::Relaxed)
}

/// Episodes under a second, and their milliseconds (said in the
/// "host pipelines: all made" line).
static SHORT: [AtomicU64; 2] = [const { AtomicU64::new(0) }; 2];

/// Every microsecond a title thread spent in a pipeline wait scope, sampled
/// or not, including time in a compile on this thread. Sequential
/// waits for one draw add up; the scopes do not nest.
static BLOCKED_US: AtomicU64 = AtomicU64::new(0);

/// [`BLOCKED_US`] in ms, for the log.
fn blocked_ms() -> f64 {
    BLOCKED_US.load(Ordering::Relaxed) as f64 / 1e3
}

/// Waits for `p` until it is made: on this thread if no worker has taken
/// it, else until the worker is done. The watchdog is fed meanwhile
/// ([`feeder`]).
///
/// A compute pipeline is made here too, not put at the front of the queue
/// for a worker: in one cold run a thread that waited hid the title's next
/// dispatch, so one pipeline was made at a time (240 compute
/// pipelines, one or two in flight, 7 of the 8 workers idle). With every
/// pipeline queued at creation ([`created`]) the workers are all busy, and
/// a pipeline put at the front waited for one of them to come free; made
/// here, the title's next need is a compiler of its own beside the
/// workers.
fn wait_for(p: &Arc<Pending>, frame: u64) {
    let _zone = larp_tracy::zone!("pipeline: wait until made");
    let _fg = FgWaitGuard::enter();
    feeder();
    if IN_WAIT.fetch_add(1, Ordering::Relaxed) == 0 {
        let mut episode = EPISODE.lock().unwrap_or_else(|e| e.into_inner());
        match episode.as_mut() {
            Some(e) => e.ended = None,
            None => {
                *episode = Some(Episode {
                    began: Instant::now(),
                    frame,
                    made: made_so_far(),
                    here: MADE_HERE.load(Ordering::Relaxed),
                    waits: 0,
                    longest: Duration::ZERO,
                    ended: None,
                    told: None,
                })
            }
        }
    }
    let started = Instant::now();
    let here = claim(p, guarded_title_wait());
    if here {
        let _noted = crate::stall::doing(crate::stall::Doing::PipelineMake, frame);
        make_here(p);
    } else {
        let _noted = crate::stall::doing(crate::stall::Doing::PipelineWait, frame);
        // Boost the maker if a worker has already taken the request.
        boost_maker(p);
        let (lock, done) = &DONE;
        let mut said = Duration::from_secs(5);
        while p.made.get().is_none() {
            // Recheck publication under the lock, then log outside it so
            // diagnostics cannot stall other workers publishing completion.
            let held = lock.lock().unwrap_or_else(|e| e.into_inner());
            if p.made.get().is_some() {
                break;
            }
            drop(done.wait_timeout(held, Duration::from_secs(1)).unwrap_or_else(|e| e.into_inner()));
            if started.elapsed() >= said && p.made.get().is_none() {
                said *= 2;
                tracing::warn!(
                    pipeline = %p.key, frame,
                    s = started.elapsed().as_secs(),
                    being_made = waiting(),
                    shaders = ?p.shaders,
                    "pipeline: a draw or dispatch is still waiting for it"
                );
            }
        }
    }
    let waited = started.elapsed();
    BLOCKED_US.fetch_add(waited.as_micros() as u64, Ordering::Relaxed);
    record_window_wait(p.kind_index(), waited.as_micros() as u64);
    #[cfg(feature = "diagnostics")]
    crate::copystat::add(crate::copystat::C::PipelineWaitUs, waited.as_micros() as u64);
    if long_in_play(waited, startup_active()) {
        // Said for the first 16 and then at each power of two: which pipeline
        // a frame of the world stood for, and whether this thread made it.
        static SAID: AtomicU64 = AtomicU64::new(0);
        let nth = SAID.fetch_add(1, Ordering::Relaxed) + 1;
        if nth <= 16 || nth.is_power_of_two() {
            let (from_blob, compiled) = super::blobs::in_play_counts();
            tracing::info!(
                ms = waited.as_millis() as u64,
                made_by_this_thread = here,
                compute = p.computes(),
                lasting = p.lasting(),
                shaders = ?p.shaders,
                nth,
                frame,
                pso = %p.key(),
                quad = p.base.is_some(),
                base_pso = p.base.as_ref().map(|base| base.key()),
                created_in_play = from_blob.n + compiled.n,
                created_in_play_from_blob = from_blob.n,
                from_blob_driver_ms = format_args!("{:.1}", from_blob.total_ms),
                from_blob_longest_ms = format_args!("{:.1}", from_blob.longest_ms),
                created_in_play_compiled = compiled.n,
                compiled_driver_ms = format_args!("{:.1}", compiled.total_ms),
                compiled_longest_ms = format_args!("{:.1}", compiled.longest_ms),
                blocked_ms_total = format_args!("{:.3}", blocked_ms()),
                "pipeline: a draw or dispatch waited for its pipeline in play"
            );
        }
    }
    let mut episode = EPISODE.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(e) = episode.as_mut() {
        e.waits += 1;
        e.longest = e.longest.max(waited);
        if IN_WAIT.fetch_sub(1, Ordering::Relaxed) == 1 {
            e.ended = Some(Instant::now());
        }
    } else {
        IN_WAIT.fetch_sub(1, Ordering::Relaxed);
    }
}

/// A wait for a pipeline long enough to be seen as a hitch.
const LONG_WAIT: Duration = Duration::from_millis(250);

/// Whether a wait of `waited` is said in the log ([`wait_for`]): a long one
/// once the title has its input (while it is held at its menu every draw
/// waits for the pipelines being made, and the count across the top says so).
fn long_in_play(waited: Duration, holding: bool) -> bool {
    !holding && waited >= LONG_WAIT
}

/// Ends the episode if no wait is under way and the last ended a second
/// ago or more: said in a line if it took a second or more.
fn end_episode() {
    let mut episode = EPISODE.lock().unwrap_or_else(|e| e.into_inner());
    let Some(e) = episode.as_ref() else { return };
    let Some(ended) = e.ended else { return };
    if IN_WAIT.load(Ordering::Relaxed) != 0 || ended.elapsed() < Duration::from_secs(1) {
        return;
    }
    let took = ended.duration_since(e.began);
    if took >= Duration::from_secs(1) {
        let (from_blob, compiled) = super::blobs::in_play_counts();
        tracing::debug!(
            frames_begun_meanwhile = crate::frame::current().saturating_sub(e.frame),
            first_frame = e.frame,
            s = format_args!("{:.1}", took.as_secs_f64()),
            pipelines_made_meanwhile = made_so_far().saturating_sub(e.made),
            made_by_title_threads = MADE_HERE.load(Ordering::Relaxed).saturating_sub(e.here),
            created_in_play = from_blob.n + compiled.n,
            created_in_play_from_blob = from_blob.n,
            from_blob_driver_ms = format_args!("{:.1}", from_blob.total_ms),
            from_blob_longest_ms = format_args!("{:.1}", from_blob.longest_ms),
            created_in_play_compiled = compiled.n,
            compiled_driver_ms = format_args!("{:.1}", compiled.total_ms),
            compiled_longest_ms = format_args!("{:.1}", compiled.longest_ms),
            blocked_ms_total = format_args!("{:.3}", blocked_ms()),
            waits = e.waits,
            longest_s = format_args!("{:.1}", e.longest.as_secs_f64()),
            still_being_made = waiting(),
            "pipelines: title threads waited for pipelines being made"
        );
    } else {
        SHORT[0].fetch_add(1, Ordering::Relaxed);
        SHORT[1].fetch_add(took.as_millis() as u64, Ordering::Relaxed);
    }
    *episode = None;
}

/// Says an episode under way every 30 s (its end is said by
/// [`end_episode`]; in one run it never ended, and no single wait reached
/// the minute that [`wait_for`] warns at): how long so far, the pipelines
/// made meanwhile (by anyone: loaded or compiled), and who is making what.
fn tell_episode() {
    const EVERY: Duration = Duration::from_secs(30);
    let mut episode = EPISODE.lock().unwrap_or_else(|e| e.into_inner());
    let Some(e) = episode.as_mut() else { return };
    if e.told.unwrap_or(e.began).elapsed() < EVERY {
        return;
    }
    e.told = Some(Instant::now());
    let workers = WORKERS.load(Ordering::Relaxed);
    let busy = BUSY.load(Ordering::Relaxed);
    tracing::debug!(
        s = e.began.elapsed().as_secs(),
        first_frame = e.frame,
        frames_begun_meanwhile = crate::frame::current().saturating_sub(e.frame),
        pipelines_made_meanwhile = made_so_far().saturating_sub(e.made),
        made_by_title_threads = MADE_HERE.load(Ordering::Relaxed).saturating_sub(e.here),
        waits_ended = e.waits,
        title_threads_waiting = IN_WAIT.load(Ordering::Relaxed),
        title_threads_making = HERE_NOW.load(Ordering::Relaxed),
        workers_making = busy,
        workers_idle = workers.saturating_sub(busy),
        being_made = waiting(),
        "pipelines: title threads are waiting for pipelines being made (every 30 s while it lasts)"
    );
}

/// Starts, once, the thread that feeds the title's watchdog twice a second
/// while pipelines are queued or being made ([`WAITING`]) or a title thread
/// waits for one, or all the time ([`feeds_always`]) (its heartbeat changes,
/// as when the title advances: the watchdog ends the title after 30 seconds
/// without a change), and ends the wait episodes ([`end_episode`]).
///
/// While the queue is not empty, and not only while a title thread waits
/// in here: at its start the title maps its memory pool for some hundred
/// frames' worth of time without ending a frame, in no call of ours, and
/// that stretch grows with what the workers compile beside it (2.3 s with
/// every pipeline loaded from its blob in one run; with the blobs refused
/// and compiled anew, 88 s in another, and three more were ended by
/// the watchdog 30 s into it with no wait of ours under way).
fn feeder() {
    static STARTED: std::sync::Once = std::sync::Once::new();
    STARTED.call_once(|| {
        let spawned = std::thread::Builder::new().name("larp-watchdog-feed".into()).spawn(|| {
            crate::host::background_thread();
            let mut fed = false;
            loop {
                std::thread::sleep(Duration::from_millis(500));
                let at = HEARTBEAT.load(Ordering::Relaxed);
                if at != 0
                    && (WAITING.load(Ordering::Relaxed) != 0
                        || IN_WAIT.load(Ordering::Relaxed) != 0
                        || AT_PHASES.load(Ordering::Relaxed)
                        || feeds_always())
                {
                    // SAFETY: the heartbeat of this build of the title
                    // (`larp_loader::watchdog_heartbeat`), an aligned
                    // 8-byte value in its mapped data; the title only
                    // stores times there and compares them.
                    unsafe { (*(at as *const AtomicU64)).fetch_add(1, Ordering::Relaxed) };
                    FEEDS.fetch_add(1, Ordering::Relaxed);
                    if !fed {
                        fed = true;
                        if feeds_always() {
                            tracing::info!("title's watchdog: fed for the whole run (GPU-based validation is on)");
                        } else {
                            tracing::info!("title's watchdog: fed while pipelines are being made");
                        }
                    }
                }
                end_episode();
                tell_episode();
            }
        });
        if let Err(e) = spawned {
            tracing::warn!(error = %e, "title's watchdog: no thread to feed it");
        }
    });
}

/// Times the watchdog was fed ([`feeder`]).
static FEEDS: AtomicU64 = AtomicU64::new(0);

/// A graphics or compute pipeline no worker has taken yet is made by the
/// title's thread that waits for it, not behind the queued ones. In one run
/// the workers were at the compute programs a change had made new (1,757
/// queued), and the decoration bake's first draw (`PS_BakeDecorations`)
/// waited 500 ms for one of them to come free, though its pipeline took the
/// driver 11 ms.
///
/// Takes `p` from the queue for the calling thread to make, if it is queued
/// and no worker has taken it ([`Queue::pop`] passes it over then); whether
/// it did.
fn claim(p: &Pending, guarded: bool) -> bool {
    // Both compute and graphics PSOs can fault in amdxc64.dll on the
    // calling thread. Only workers register a guard slot.
    if guarded {
        return false;
    }
    let _queue = QUEUE.lock().unwrap_or_else(|e| e.into_inner());
    let state = p.queue_state.load(Ordering::Relaxed);
    if state != QUEUED && state != REQUESTED {
        return false;
    }
    p.queue_state.store(MAKING, Ordering::Relaxed);
    true
}

/// Whether a title thread leaves the pipeline's compile to a worker
/// ([`claim`] refuses) so the driver's compiler guard covers it.
fn guarded_title_wait() -> bool {
    is_windows_amd() && GUARD_ACTIVE.load(Ordering::Acquire)
}

/// Whether the host is a native Windows AMD device (any generation).
fn is_windows_amd() -> bool {
    static IS_WINDOWS_AMD: OnceLock<bool> = OnceLock::new();
    *IS_WINDOWS_AMD.get_or_init(|| {
        !crate::host::on_wine() && crate::host::host().is_some_and(|h| h.is_amd())
    })
}

/// Makes `p` on this thread ([`claim`]ed): counted as a worker counts it,
/// and the last one made says the queue ran out as a worker would (in one run
/// title threads made the last ones of world entry, and the "all
/// made" line after it never came).
///
/// Its creation is counted towards the in-play split
/// ([`super::blobs::in_play`]).
fn make_here(p: &Pending) {
    let began = Instant::now();
    let loaded_before = super::blobs::LOADED.load(Ordering::Relaxed);
    let made_before = super::blobs::MADE.load(Ordering::Relaxed);
    HERE_NOW.fetch_add(1, Ordering::Relaxed);
    super::blobs::in_play(|| p.make());
    HERE_NOW.fetch_sub(1, Ordering::Relaxed);
    // The foreground creation cost is the hitch the gameplay hot set exists
    // to skip: record it so the next start pre-warms the expensive creates
    // first (a key not in the hot set is ignored).
    if !p.computes() {
        super::created::note_hot_cost(p.key(), began.elapsed().as_millis() as u64);
    }
    let loaded_delta = super::blobs::LOADED.load(Ordering::Relaxed).saturating_sub(loaded_before);
    let made_delta = super::blobs::MADE.load(Ordering::Relaxed).saturating_sub(made_before);
    if loaded_delta > 0 {
        WINDOW_WAITS[8].fetch_add(1, Ordering::Relaxed);
    } else if made_delta > 0 {
        WINDOW_WAITS[9].fetch_add(1, Ordering::Relaxed);
    }
    MADE_HERE.fetch_add(1, Ordering::Relaxed);
    WINDOW_WAITS[0].fetch_add(1, Ordering::Relaxed);
    WINDOW_WAITS[1].fetch_add(began.elapsed().as_micros() as u64, Ordering::Relaxed);
    finished();
}

/// Pipelines made by the title's threads that waited for them ([`claim`]).
static MADE_HERE: AtomicU64 = AtomicU64::new(0);
/// Title threads making a pipeline now ([`make_here`]), workers making one
/// now, and workers started ([`workers`]).
static HERE_NOW: AtomicU64 = AtomicU64::new(0);
static BUSY: AtomicU64 = AtomicU64::new(0);
static WORKERS: AtomicU64 = AtomicU64::new(0);

/// Pipelines being made now, by workers and by title threads.
pub(crate) fn making_now() -> u64 {
    BUSY.load(Ordering::Relaxed) + HERE_NOW.load(Ordering::Relaxed)
}

/// The key of the quad mask variant of the pipeline with `key`.
fn quad_key(key: &str) -> String {
    blake3::hash(format!("{key} quad mask").as_bytes()).to_hex()[..32].to_owned()
}

/// Title pipelines by key: the title's creation of one the list named
/// gets the one queued or made already, and so does a second creation of
/// the same.
static SHARED: Mutex<Option<HashMap<String, Arc<Pending>>>> = Mutex::new(None);

/// The one pipeline with `p`'s key.
pub(crate) fn shared(p: Pending) -> Arc<Pending> {
    let mut shared = SHARED.lock().unwrap_or_else(|e| e.into_inner());
    shared.get_or_insert_with(HashMap::new).entry(p.key.clone()).or_insert_with(|| Arc::new(p)).clone()
}

/// Hands `p` to the workers unless it is queued or made, one of its
/// shaders is skipped (`LARP_SKIP_PIPELINES`), or startup admission
/// ([`startup_admits`]) defers it to its first draw. Says which, so the
/// catalog's line counts what was queued apart from what was deferred.
fn queue(p: &Arc<Pending>) -> Admission {
    let warmed = p.warmed.load(Ordering::Relaxed);
    let world = p.world.load(Ordering::Relaxed);
    let makeable = super::skipped_shader(&p.shaders).is_none() && !p.shaders.is_empty();
    // Admission is only asked of one that would be queued otherwise.
    let admitted = || GUARD_CAUGHT.load(Ordering::Relaxed) < GUARD_PAUSE_AT && startup_admits(p);
    let admission = admission_of(warmed, world, makeable, admitted);
    match admission {
        Admission::Queued => start(p, QUEUED),
        // Deferred pipelines stay `NOT_QUEUED` and are not marked `warmed`:
        // their first draw queues them (`ready` -> `start(p, REQUESTED)`),
        // and catalog recording and `SHARED` registration are untouched.
        Admission::Deferred => {
            DEFERRED.fetch_add(1, Ordering::Relaxed);
        }
        Admission::NotQueued => {}
    }
    admission
}

/// What [`queue`] did with a pipeline.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Admission {
    /// Handed to the workers (or already queued, made or being made).
    Queued,
    /// Left to its first draw by startup admission (`LARP_WARM=selective`).
    Deferred,
    /// Not queued: warmed from its blob and released (its first draw makes
    /// it from that blob), or not makeable (no shader, or one skipped).
    NotQueued,
}

/// [`queue`]'s decision: one warmed from its blob and released stays to its
/// first draw unless kept for the world's load ([`queue_skips_warmed`]);
/// one without makeable shaders is never queued; otherwise startup
/// admission (`admitted`, only asked then) queues or defers it.
fn admission_of(warmed: bool, world: bool, makeable: bool, admitted: impl FnOnce() -> bool) -> Admission {
    if queue_skips_warmed(warmed, world) || !makeable {
        Admission::NotQueued
    } else if admitted() {
        Admission::Queued
    } else {
        Admission::Deferred
    }
}

/// Pipelines startup admission left to their first draw ([`Admission::Deferred`]).
static DEFERRED: AtomicU64 = AtomicU64::new(0);

/// How [`listed`] admitted the catalog's entries ([`Admission`]).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Tally {
    queued: u64,
    deferred: u64,
    not_queued: u64,
}

impl Tally {
    fn add(&mut self, admission: Admission) {
        match admission {
            Admission::Queued => self.queued += 1,
            Admission::Deferred => self.deferred += 1,
            Admission::NotQueued => self.not_queued += 1,
        }
    }

    fn total(&self) -> u64 {
        self.queued + self.deferred + self.not_queued
    }
}

/// Whether [`queue`] leaves a pipeline to its first draw: one warmed from
/// its blob and released, unless it is kept for the world's load.
fn queue_skips_warmed(warmed: bool, world: bool) -> bool {
    warmed && !world
}

/// `LARP_WARM`: whether startup queues only the pipelines a draw is known to
/// need (`selective`) or the whole catalog (`all`, the default).
///
/// `all` (the default, matching v1.4) queues every listed pipeline at startup.
/// A cold or incomplete catalog compiles each one without a blob to its blob
/// while the title is held, instead of at its first draw in play (1.3 s
/// freezes driving through the city when ~83,000 of ~88,500 were deferred).
/// A warm start loses nothing by it: the warm manifest passes over each one
/// whose validated blob is on disk without describing it ([`Pending::make`],
/// `super::manifest::warm_decision`), and the drawn, hot, world-load and
/// quad sets are made and kept under the same memory guards as before.
///
/// `selective` queues the compute, culling, bake, revived, world-load,
/// previously drawn, hot and known quad sets (~5,500 of ~90,000), so a first
/// launch is held for a minute or two rather than for the full catalog; the
/// rest are made at their first draw. A `LARP_PRELOAD=1` (Prepare Shaders) run
/// still admits the full catalog.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum WarmMode {
    Selective,
    All,
}

fn parse_warm_mode(value: Option<&str>) -> WarmMode {
    match value.map(|v| v.trim().to_ascii_lowercase()).as_deref() {
        Some("all" | "everything" | "full" | "default" | "") | None => WarmMode::All,
        Some("selective" | "used" | "drawn") => WarmMode::Selective,
        Some(other) => {
            tracing::warn!(
                value = other,
                "LARP_WARM: unrecognized value (expected all or selective); using all"
            );
            WarmMode::All
        }
    }
}

fn warm_mode() -> WarmMode {
    static MODE: OnceLock<WarmMode> = OnceLock::new();
    *MODE.get_or_init(|| {
        let mode = parse_warm_mode(std::env::var("LARP_WARM").ok().as_deref());
        tracing::info!(?mode, "pipelines: startup warm mode");
        mode
    })
}

/// Whether this run is an explicit `LARP_PRELOAD=1` run, which compiles and
/// persists the whole catalog before leaving.
fn preload_run() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| preload_asked(std::env::var("LARP_PRELOAD").ok().as_deref()))
}

/// Whether startup (the loading period, before the render phases are built)
/// should compile `p` now, rather than leave it to its first draw.
fn startup_admits(p: &Pending) -> bool {
    startup_admits_in(
        warm_mode(),
        PHASES_DONE.load(Ordering::Relaxed),
        keep_graphics_pipelines(),
        preload_run(),
        p,
    )
}

/// [`startup_admits`] for a warm mode and run. `LARP_WARM=all` (the default),
/// a preload run, resident mode, and every creation once the world is in play
/// admit all. `selective` admits compute,
/// culling-critical, lasting bake, revived, world-load, previously drawn,
/// hot and known quad mask pipelines, and defers an unseen ordinary
/// graphics or mesh pipeline.
fn startup_admits_in(mode: WarmMode, phases_done: bool, keep_all: bool, preload: bool, p: &Pending) -> bool {
    if mode == WarmMode::All || phases_done || preload || keep_all || p.computes() {
        return true;
    }
    if p.revived.load(Ordering::Relaxed) || p.world.load(Ordering::Relaxed) {
        return true;
    }
    if p.shaders.iter().any(|s| s.cull || crate::draw::BAKE_PIXEL_SHADERS.contains(&s.hash.as_str())) {
        return true;
    }
    let key = p.key();
    if prior_draws().contains(key) || is_hot(key) {
        return true;
    }
    p.base.as_ref().is_some_and(|base| quad_prewarm() || prior_quads().contains(&base.key))
}

/// The keys draws asked for in earlier runs (`super::created::drawn`), one
/// snapshot shared by the list reader ([`listed`]), the title's own
/// creations ([`created`]) and the residency decisions (vodka 3db3d95).
fn prior_draws() -> &'static HashSet<String> {
    static DRAWN: OnceLock<HashSet<String>> = OnceLock::new();
    DRAWN.get_or_init(|| {
        refresh_optional_retention_guard();
        super::created::drawn()
    })
}

/// The base pipelines whose quad mask variant a draw of some run asked for
/// (`super::created::quads`), one snapshot shared by the list reader and the
/// startup admission predicate.
fn prior_quads() -> &'static HashSet<String> {
    static QUADS: OnceLock<HashSet<String>> = OnceLock::new();
    QUADS.get_or_init(super::created::quads)
}

/// Whether a creation is marked as drawn in an earlier run before it is
/// queued ([`Pending::mark_preload_drawn`]): a graphics pipeline whose key
/// [`prior_draws`] names.
fn marks_prior_draw(compute: bool, drawn_before: bool) -> bool {
    !compute && drawn_before
}

/// At the title's creation of a pipeline: the one with its key, queued for
/// the workers. The first creation starts the listed ones ([`listed`]).
///
/// [`listed`] reads the list on a thread of its own, so a title creation
/// can win the race and queue a pipeline first, in the plain lane: a
/// pipeline drawn in an earlier run is marked here too, before either path
/// queues it, so it goes in the first graphics lane and is kept once made
/// ([`Pending::should_preload_keep`]) rather than warmed and released, to
/// be made again at its first in-world draw (a stutter).
pub(crate) fn created(p: Pending) -> Arc<Pending> {
    static LISTED: std::sync::Once = std::sync::Once::new();
    LISTED.call_once(listed);
    CREATED[usize::from(p.computes())].fetch_add(1, Ordering::Relaxed);
    let p = shared(p);
    if !p.computes() && is_hot(p.key()) {
        p.mark_preload_hot();
    } else if marks_prior_draw(p.computes(), prior_draws().contains(p.key())) {
        p.mark_preload_drawn();
    }
    // Revive-on-recreate: after startup menu hold ends, if the title re-creates
    // a pipeline that was previously warmed and released, queue a capped async
    // blob reload so workers finish it before the first draw arrives.
    if !HOLD.load(Ordering::Relaxed)
        && LISTED_QUEUED.load(Ordering::Relaxed)
        && !AT_PHASES.load(Ordering::Relaxed)
        && !p.computes()
        && p.made.get().is_none()
        && REVIVE_IN_FLIGHT.load(Ordering::Relaxed) < MAX_REVIVE_IN_FLIGHT
        && GUARD_CAUGHT.load(Ordering::Relaxed) < GUARD_PAUSE_AT
        && bg_memory_ok().is_ok()
        && p.warmed.compare_exchange(true, false, Ordering::AcqRel, Ordering::Relaxed).is_ok()
    {
        REVIVE_IN_FLIGHT.fetch_add(1, Ordering::Relaxed);
        p.revived.store(true, Ordering::Relaxed);
        WINDOW_REVIVED.fetch_add(1, Ordering::Relaxed);
    }
    // The world's load (after the menu's hold, before the render phases):
    // kept once made (`LARP_KEEP_WORLD_LOAD=1`, opt-in).
    if keep_world_load()
        && !p.computes()
        && in_world_load(
            PHASES_HOOKED.load(Ordering::Relaxed),
            HOLD.load(Ordering::Relaxed),
            PHASES_DONE.load(Ordering::Relaxed),
            HOLD_ENDED_MS.load(Ordering::Relaxed),
            crate::host::now_ms(),
        )
        && world_load_admits(&p)
    {
        p.world.store(true, Ordering::Relaxed);
    }
    if first_draw()
        && GUARD_CAUGHT.load(Ordering::Relaxed) < GUARD_PAUSE_AT
        && crate::cpus::WARM_OVER.load(Ordering::Relaxed)
        && p.made.get().is_none()
        && !p.shaders.is_empty()
        && super::skipped_shader(&p.shaders).is_none()
    {
        // Kept when made, as a used one is, so its first draw finds it.
        let _ = p.asked.compare_exchange(u64::MAX, 0, Ordering::Relaxed, Ordering::Relaxed);
        start(&p, REQUESTED);
    } else {
        queue(&p);
    }
    // `LARP_QUAD_PREWARM`: a creation before the render phases has its quad
    // mask variant queued with it so the hold and the load make both.
    if quad_prewarm()
        && !PHASES_DONE.load(Ordering::Relaxed)
        && let Some(g) = p.graphics.as_deref()
        && g.takes_quad_mask()
    {
        let q = shared(Pending::quad_of(&p));
        if q.made.get().is_none() {
            queue(&q);
            QUAD_AT_CREATION.fetch_add(1, Ordering::Relaxed);
        }
    }
    p
}

/// `LARP_FIRST_DRAW=verify` (or `1`; from GIMZZY's larp fork v3.0.0, off
/// unless set): a pipeline the title creates in play (after the menu's warm)
/// is asked for at once, ahead of the queue, and kept when made, so its
/// first draw finds it made instead of being skipped (`LARP_COMPILE_ASYNC`)
/// or waiting while it is made.
fn first_draw() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = std::env::var("LARP_FIRST_DRAW").is_ok_and(|v| matches!(v.trim(), "verify" | "1"));
        if on {
            tracing::info!("pipelines: creations in play are made at once and kept (LARP_FIRST_DRAW)");
        }
        on
    })
}

/// Pipelines made and kept because the title created them during its
/// world's load ([`Pending::world`]).
static WORLD_LOAD_KEPT: AtomicU64 = AtomicU64::new(0);

/// The most creations the world's load marks to keep: the world's first
/// second made 139 at their draws in one run, so this covers the entry burst
/// while bounding what an 8-12 GB card or a 16-32 GB PC holds extra.
const WORLD_LOAD_MAX: u64 = 256;

/// Creations the world's load has marked ([`world_load_admits`]).
static WORLD_LOAD_MARKED: AtomicU64 = AtomicU64::new(0);

/// Whether one more creation in the world's load may be marked to keep: not
/// past [`WORLD_LOAD_MAX`], and not once the unified optional-residency guard
/// is low.
fn world_load_admits(p: &Pending) -> bool {
    if p.world.load(Ordering::Relaxed) {
        return true;
    }
    let marked = WORLD_LOAD_MARKED.load(Ordering::Relaxed);
    if marked.is_multiple_of(OPTIONAL_RETENTION_CHECK_STRIDE) {
        refresh_optional_retention_guard();
    }
    if !world_load_may_mark(marked, OPTIONAL_RETENTION_LOW.load(Ordering::Relaxed)) {
        return false;
    }
    WORLD_LOAD_MARKED.fetch_add(1, Ordering::Relaxed) < WORLD_LOAD_MAX
}

/// [`world_load_admits`] for `marked` creations so far and the retention guard.
fn world_load_may_mark(marked: u64, retention_low: bool) -> bool {
    kept_under_commit_guard(marked < WORLD_LOAD_MAX, retention_low)
}

/// Whether `LARP_KEEP_WORLD_LOAD` keeps the pipelines made for the world's
/// load: opt-in, only when it is `1`.
fn parse_keep_world_load(value: Option<&str>) -> bool {
    value.is_some_and(|v| v.trim() == "1")
}

fn keep_world_load() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| parse_keep_world_load(std::env::var("LARP_KEEP_WORLD_LOAD").ok().as_deref()))
}

/// The detour of the title's render-phase build is placed
/// ([`render_phases_hooked`]): only then does [`wait_until_all_made`] run,
/// so only then can [`PHASES_DONE`] close the world-load window.
static PHASES_HOOKED: AtomicBool = AtomicBool::new(false);

/// When (host ms) the menu's hold ended; 0 while it has not.
static HOLD_ENDED_MS: AtomicU64 = AtomicU64::new(0);

/// The longest the world-load window stays open after the hold, in case the
/// render phases are never built (a title left at its menu).
const WORLD_LOAD_WINDOW_MS: u64 = 600_000;

/// The menu's hold ended: opens the world-load window ([`in_world_load`]).
/// The clock is read only with `LARP_KEEP_WORLD_LOAD=1`.
fn note_hold_ended() {
    if keep_world_load() {
        HOLD_ENDED_MS.store(crate::host::now_ms().max(1), Ordering::Relaxed);
    }
}

/// Called when the detour of the title's render-phase build is placed.
pub(crate) fn render_phases_hooked() {
    PHASES_HOOKED.store(true, Ordering::Release);
}

/// Whether a creation now falls in the world's load: the render-phase
/// detour is placed, the hold is over, the phases are not built yet, and
/// the hold ended less than [`WORLD_LOAD_WINDOW_MS`] ago. Without the
/// detour nothing would close the window, so it never opens.
fn in_world_load(hooked: bool, hold: bool, phases_done: bool, hold_ended_ms: u64, now_ms: u64) -> bool {
    hooked && !hold && !phases_done && hold_ended_ms != 0 && now_ms.saturating_sub(hold_ended_ms) < WORLD_LOAD_WINDOW_MS
}

/// Queues every pipeline the list of earlier runs names
/// (`super::created`), on a thread of its own, and starts the progress
/// ([`progress`]). The title creates its first pipelines in its first
/// seconds, before its menu; from then the workers have the whole set, the
/// second batch included, which the title itself creates only when its
/// world loads.
///
/// Prewarm quad mask variants ([`Pending::quad_of`]) only for pipeline
/// keys a previous draw requested. Many pipelines share render targets
/// with fading draws but never use the mask. A first request for a new
/// variant is handled by [`ready`], including its usual cache lookup.
/// `LARP_QUAD_PREWARM=1` ([`quad_prewarm`]) adds the variant of every
/// pipeline that can take the mask.
fn listed() {
    HOLD.store(true, Ordering::Relaxed);
    let spawned = std::thread::Builder::new().name("larp-pipelines-listed".into()).spawn(|| {
        crate::host::background_thread();
        let began = Instant::now();
        // Before any listed pipeline is queued: those it names are then
        // passed over undescribed (`Pending::make`).
        super::manifest::load();
        let with_variant = prior_quads();
        let drawn_keys = prior_draws();
        let bg_mode = bg_prewarm_mode();
        let mut bg_quads = Vec::new();
        let mut bg_mesh = Vec::new();
        let mut bg_graphics = Vec::new();
        let mut drawn_marked = 0u64;
        // How the catalog was admitted ([`Admission`]): queued for the
        // workers, deferred to a first draw, or not queued at all; the
        // quad mask variants apart.
        let (mut catalog, mut variants) = (Tally::default(), Tally::default());
        // Hot-set pipelines are queued after the read, most expensive
        // creation first, so the costliest gameplay creates are made before
        // the cheaper ones while the menu holds.
        let mut hot_pending: Vec<Arc<Pending>> = Vec::new();
        // What is read here is also what the first save of the list needs
        // of the files (`super::created::seed`), so that the blobs' writer
        // does not read and key them again; only when both read whole.
        let read = super::blobs::dir().map(|dir| super::created::read_listed(dir, |pending| {
            let p = shared(pending);
            let hot = !p.computes() && is_hot(p.key());
            if hot {
                p.mark_preload_hot();
                hot_pending.push(p.clone());
            } else if drawn_keys.contains(p.key()) {
                p.mark_preload_drawn();
                drawn_marked += 1;
            }
            // A hot one is queued (and counted) after the read.
            if !hot {
                catalog.add(queue(&p));
            }
            if bg_mode != BgPrewarmMode::Off && !p.computes() && !is_hot(p.key()) {
                if p.has_mesh() {
                    bg_mesh.push(p.clone());
                } else if bg_mode == BgPrewarmMode::All {
                    bg_graphics.push(p.clone());
                }
            }
            if let Some(g) = p.graphics.as_deref()
                && (with_variant.contains(p.key()) || (quad_prewarm() && g.takes_quad_mask()))
            {
                let q = shared(Pending::quad_of(&p));
                if drawn_keys.contains(q.key()) {
                    q.mark_preload_drawn();
                    drawn_marked += 1;
                }
                variants.add(queue(&q));
                if bg_mode != BgPrewarmMode::Off && !is_hot(q.key()) {
                    bg_quads.push(q);
                }
            }
            p
        }));
        if bg_mode != BgPrewarmMode::Off {
            let mut candidates = Vec::with_capacity(bg_quads.len() + bg_mesh.len() + bg_graphics.len());
            candidates.extend(bg_quads);
            candidates.extend(bg_mesh);
            candidates.extend(bg_graphics);
            let _ = BG_QUEUE.set(candidates);
        }
        let (without_shader, catalog_bytes, catalog_mapped) = match read {
            Some(Ok(read)) => {
                let n = read.without_shader;
                let bytes = read.catalog_bytes;
                let mapped = read.catalog_mapped;
                super::created::seed(read);
                (n, bytes, mapped)
            }
            Some(Err(e)) => {
                tracing::warn!(error = %e, "pipelines: the listed creations could not be read");
                (0, 0, false)
            }
            None => (0, 0, false),
        };
        // Queue the hot set, most expensive creation first, ahead of the
        // drawn and queued lanes ([`Queue::pop`]).
        hot_pending.sort_by(|a, b| {
            let (ca, cb) = (hot_cost(a.key()), hot_cost(b.key()));
            cb.cmp(&ca).then_with(|| a.key().cmp(b.key()))
        });
        for p in hot_pending {
            catalog.add(queue(&p));
        }
        let (peak_private, peak_working) = peak_memory().unwrap_or((0, 0));
        tracing::info!(
            catalog_bytes,
            catalog_mmap = catalog_mapped,
            listed = catalog.total() + without_shader,
            queued = catalog.queued,
            deferred = catalog.deferred,
            not_queued = catalog.not_queued,
            quad_mask_variants = variants.total(),
            quad_mask_variants_queued = variants.queued,
            quad_mask_variants_deferred = variants.deferred,
            warm_mode = ?warm_mode(),
            drawn_preloads = drawn_marked,
            without_a_stored_shader = without_shader,
            ms = began.elapsed().as_millis() as u64,
            peak_private_mib = peak_private >> 20,
            peak_working_mib = peak_working >> 20,
            "pipelines: the title's creations in earlier runs are admitted: queued for the workers, deferred to their \
             first draw (LARP_WARM=selective), or not queued (warmed from their blob, or without a makeable shader)"
        );
        LISTED_QUEUED.store(true, Ordering::Relaxed);
    });
    if let Err(e) = spawned {
        tracing::warn!(error = %e, "pipelines: no thread to queue the listed ones");
        LISTED_QUEUED.store(true, Ordering::Relaxed);
    }
    progress();
}

/// `LARP_QUAD_PREWARM=1`: [`listed`] and [`created`] also prewarm the quad
/// mask variant of every pipeline that can take the mask
/// (`GraphicsState::takes_quad_mask`), not only those a draw asked for in an
/// earlier run. Opt-in: upstream's #109 narrowed the startup prewarm to
/// previously used variants because guessing caused real creations on warm
/// starts. Since v1.2.1 every quad mask variant made is kept resident while
/// the commit headroom holds (`keeps_quad_variant`), so the guessed ones cost
/// memory too; the drawn-pipeline commit guard pauses that.
fn quad_prewarm() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = parse_quad_prewarm(std::env::var("LARP_QUAD_PREWARM").ok().as_deref());
        if on {
            tracing::info!("pipelines (LARP_QUAD_PREWARM): quad mask variants of every depth-tested triangle pipeline are prewarmed");
        }
        on
    })
}

/// The value of `LARP_QUAD_PREWARM`: on only for `1`.
fn parse_quad_prewarm(value: Option<&str>) -> bool {
    value.is_some_and(|v| v.trim() == "1")
}

/// Quad mask variants queued with their pipeline's creation before the
/// render phases (`LARP_QUAD_PREWARM`).
static QUAD_AT_CREATION: AtomicU64 = AtomicU64::new(0);

/// Whether [`listed`] has queued all it had.
static LISTED_QUEUED: AtomicBool = AtomicBool::new(false);

/// Whether the title is kept at its menu ([`holding_input`]).
static HOLD: AtomicBool = AtomicBool::new(false);

/// Whether startup compilation is still in its initial burst phase
/// ([`HOLD`]).
pub(super) fn startup_active() -> bool {
    HOLD.load(Ordering::Relaxed)
}

fn gate_menu_input(startup: bool, phase_wait_installed: bool) -> bool {
    startup && !phase_wait_installed
}

/// Whether the title gets no input yet: only when startup compilation is
/// active and no render-phase loading barrier ([`PHASES_HOOKED`]) was
/// installed. With the barrier in place, keyboard, mouse and controller work
/// on the first menu while shaders compile, and loading still waits in
/// [`wait_until_all_made`].
pub fn holding_input() -> bool {
    gate_menu_input(startup_active(), PHASES_HOOKED.load(Ordering::Acquire))
}

const HOLD_EMPTY: Duration = Duration::from_secs(3);

/// The title's render phases are built ([`wait_until_all_made`] returned):
/// its creations from then are in play.
static PHASES_DONE: AtomicBool = AtomicBool::new(false);

/// Whether the title stands in [`wait_until_all_made`] (its watchdog is
/// fed meanwhile, [`feeder`]).
static AT_PHASES: AtomicBool = AtomicBool::new(false);

/// Returns when no pipeline is queued or being made: called on the
/// title's thread where the title itself waits for all its pipeline jobs,
/// at the end of the routine that builds its render phases
/// (`frame_render_phases_create`).
/// That routine's constructors create the
/// title's second batch, some 23,500 pipelines, after the start is
/// pressed, and then wait with no limit for the console's compiles; here
/// a creation returns at once, so that wait is over at once and the world
/// started 23 s later with the batch still being made. In a run whose
/// list named the batch ([`listed`]) the queue is empty by then, and this
/// returns at once; in a first run the title stands on its loading screen
/// until the batch is made, the count at the top ([`progress`]).
pub fn wait_until_all_made() {
    let began = Instant::now();
    let waiting = WAITING.load(Ordering::Relaxed);
    feeder();
    AT_PHASES.store(true, Ordering::Relaxed);
    // A bulk build: the driver's compiler threads at normal priority
    // (`LARP_THROTTLE_NV_COMPILER`).
    super::drivercomp::sync(true);
    while WAITING.load(Ordering::Relaxed) > 0 {
        std::thread::sleep(Duration::from_millis(50));
    }
    AT_PHASES.store(false, Ordering::Relaxed);
    // The render phases are built, but startup compilation (the menu hold)
    // may still be going: the driver's compiler threads go below normal
    // only once the hold is over, never while it compiles.
    super::drivercomp::sync(startup_active());
    PHASES_DONE.store(true, Ordering::Relaxed);
    tracing::info!(
        queued_at_its_start = waiting,
        ms = began.elapsed().as_millis() as u64,
        "pipelines: the title's render phases are built, it was held until every queued pipeline was made"
    );
    if keep_world_load() {
        tracing::info!(
            world_load_kept = WORLD_LOAD_KEPT.load(Ordering::Relaxed),
            world_load_marked = WORLD_LOAD_MARKED.load(Ordering::Relaxed),
            "pipelines (LARP_KEEP_WORLD_LOAD): the world's load is over"
        );
    }
    // The render phases are built: persist the catalog and the warm manifest
    // made during the loading period.
    super::blobs::checkpoint();
}

/// Pipelines made of those ever queued (by workers and by title threads).
static FINISHED: AtomicU64 = AtomicU64::new(0);

/// One left the queue made.
fn finished() {
    FINISHED.fetch_add(1, Ordering::Relaxed);
    if WAITING.fetch_sub(1, Ordering::Relaxed) == 1 {
        say_drained();
    }
}

/// `LARP_HIDE_PIPELINE_BANNER`: hides the top-of-screen pipeline warm-up
/// progress banner while keeping startup holding and background compilation intact.
fn hide_pipeline_banner() -> bool {
    static HIDE: OnceLock<bool> = OnceLock::new();
    *HIDE.get_or_init(|| {
        std::env::var("LARP_HIDE_PIPELINE_BANNER").ok().is_some_and(|v| {
            matches!(v.trim().to_ascii_lowercase().as_str(), "1" | "on" | "true" | "yes")
        })
    })
}

fn parse_pipeline_banner_flags(hide_env: bool, banner_env: Option<&str>) -> (bool, bool) {
    let banner = banner_env.unwrap_or_default().trim().to_ascii_lowercase();
    let hide = hide_env || matches!(banner.as_str(), "off" | "0" | "false" | "no");
    let startup_only = banner == "startup";
    (hide, startup_only)
}

fn progress_banner_visible(
    hide_banner: bool,
    startup_only: bool,
    hold: bool,
    of: u64,
    shown_from: u64,
) -> bool {
    !hide_banner && (hold || (!startup_only && of >= shown_from))
}

/// Starts the thread that shows the queue's progress across the top of
/// the picture while pipelines are being made, a bar and "made / of" for
/// the batch since the queue was last empty (while the title is held, and
/// later for a batch of [`SHOWN_FROM`] or more), and that ends the hold.
fn progress() {
    /// A batch smaller than this after the hold is not shown: a handful
    /// made in play would flash the bar.
    const SHOWN_FROM: u64 = 10;
    let banner_env = std::env::var("LARP_PIPELINE_BANNER").ok();
    let (hide_banner, startup_only) = parse_pipeline_banner_flags(hide_pipeline_banner(), banner_env.as_deref());
    let spawned = std::thread::Builder::new().name("larp-pipelines-progress".into()).spawn(move || {
        crate::host::background_thread();
        let started_at = Instant::now();
        // The listing worker can already have finished work when this thread starts.
        let mut batch_from = 0;
        let mut previous = CacheCounts::default();
        let mut empty_since: Option<Instant> = None;
        let mut shown: Option<(u64, u64, CacheCounts)> = None;
        let mut last_commit_sample = Instant::now();
        let mut commit_warning_active = false;
        loop {
            std::thread::sleep(Duration::from_millis(250));
            if last_commit_sample.elapsed() >= COMMIT_SAMPLE_INTERVAL {
                last_commit_sample = Instant::now();
                refresh_optional_retention_guard();
                if keep_graphics_pipelines()
                    && let Some(commit) = SystemCommit::sample()
                {
                    let low = commit.headroom() < LOW_COMMIT_HEADROOM_BYTES;
                    if low && !commit_warning_active {
                        commit.report(LOW_COMMIT_HEADROOM_BYTES, "running");
                    }
                    commit_warning_active = low;
                }
            }
            let waiting = WAITING.load(Ordering::Relaxed);
            let finished = FINISHED.load(Ordering::Relaxed);
            let made = finished.saturating_sub(batch_from);
            let of = made + waiting;
            let totals = CacheCounts::read();
            let counts = totals.since(previous);
            let hold = HOLD.load(Ordering::Relaxed);
            if waiting == 0 {
                let since = *empty_since.get_or_insert_with(Instant::now);
                if hold && LISTED_QUEUED.load(Ordering::Relaxed) && since.elapsed() >= HOLD_EMPTY {
                    note_hold_ended();
                    HOLD.store(false, Ordering::Relaxed);
                    super::drivercomp::sync(false);
                    crate::cpus::WARM_OVER.store(true, Ordering::Relaxed);
                    // (before the collection, so the allocator returns the DXIL's pages)
                    super::shed_dxil();
                    larp_core::allocator::collect_force();
                    let (shader_cache_hits, shader_cache_misses) = crate::shader_cache::counts();
                    // The `_s` times are thread-seconds summed over every
                    // thread since the start, as in the "host pipelines: all
                    // made" line: they run past the wall time with workers
                    // side by side.
                    let secs = |ns: &AtomicU64| ns.load(Ordering::Relaxed) as f64 / 1e9;
                    tracing::info!(
                        made,
                        resident_graphics = KEPT_FOR_DRAWS.load(Ordering::Relaxed),
                        kept_preloaded = KEPT_PRELOADED.load(Ordering::Relaxed),
                        preload_ram_skipped = PRELOAD_RAM_SKIPPED.load(Ordering::Relaxed),
                        loaded_with_blob = super::blobs::LOADED.load(Ordering::Relaxed),
                        skipped_with_blob = super::blobs::PASSED_OVER.load(Ordering::Relaxed),
                        made_for_cold_driver = MADE_FOR_DRIVER.load(Ordering::Relaxed),
                        created_without_blob = super::blobs::MADE.load(Ordering::Relaxed),
                        hot_prewarmed = KEPT_HOT.load(Ordering::Relaxed),
                        manifest_skipped = super::manifest::SKIPPED.load(Ordering::Relaxed),
                        catalog_deferred = DEFERRED.load(Ordering::Relaxed),
                        translating_s = format_args!("{:.1}", secs(&super::TRANSLATION_NS[0])),
                        waiting_for_translations_s = format_args!("{:.1}", secs(&super::TRANSLATION_NS[1])),
                        workers_making_s = format_args!("{:.1}", secs(&WORKER_NS[1])),
                        pipeline_queue_peak = HOLD_PEAK.load(Ordering::Relaxed),
                        blob_writer_queue_peak = super::blobs::queue_peak(),
                        shader_cache_hits,
                        shader_cache_misses,
                        worker_priority_boosts = BOOSTS.load(Ordering::Relaxed),
                        "pipelines: startup queue drained, switching to steady workers"
                    );
                    if quad_prewarm() {
                        tracing::info!(
                            quad_variants_at_creation = QUAD_AT_CREATION.load(Ordering::Relaxed),
                            "pipelines (LARP_QUAD_PREWARM): quad mask variants queued with their pipeline's creation"
                        );
                    }
                    // The startup burst has settled: persist the catalog and
                    // the warm manifest now, so a crash soon after does not
                    // lose them.
                    super::blobs::checkpoint();
                    let hold_elapsed = started_at.elapsed();
                    if preload_asked(std::env::var("LARP_PRELOAD").ok().as_deref()) {
                        preload_done(made, hold_elapsed);
                    } else {
                        if should_play_ready_chime(made, hold_elapsed, false) {
                            play_ready_chime(false);
                        }
                        start_bg_prewarm();
                    }
                }
                if !HOLD.load(Ordering::Relaxed) {
                    batch_from = finished;
                    previous = totals;
                    if shown.take().is_some() {
                        crate::overlay::hide_top();
                    }
                    continue;
                }
            } else {
                empty_since = None;
            }
            let visible = progress_banner_visible(hide_banner, startup_only, hold, of, SHOWN_FROM);
            if visible && shown != Some((made, of, counts)) {
                shown = Some((made, of, counts));
                crate::overlay::show_at_top(progress_panel(made, of, counts));
            } else if !visible && shown.take().is_some() {
                crate::overlay::hide_top();
            }
        }
    });
    if let Err(e) = spawned {
        tracing::warn!(error = %e, "pipelines: no thread for their progress, the title is not held at its menu");
        note_hold_ended();
        HOLD.store(false, Ordering::Relaxed);
    }
}

// These are cache operations, sampled independently of queue completion.
// A warm graphics entry can be skipped without loading or creating a PSO.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct CacheCounts {
    loaded: u64,
    skipped: u64,
    new: u64,
}

impl CacheCounts {
    fn read() -> Self {
        Self {
            loaded: super::blobs::LOADED.load(Ordering::Relaxed),
            skipped: super::blobs::PASSED_OVER.load(Ordering::Relaxed),
            new: super::blobs::MADE.load(Ordering::Relaxed),
        }
    }

    fn since(self, previous: Self) -> Self {
        Self {
            loaded: self.loaded.saturating_sub(previous.loaded),
            skipped: self.skipped.saturating_sub(previous.skipped),
            new: self.new.saturating_sub(previous.new),
        }
    }
}

/// The progress panel: the count, cache outcome breakdown (`Loaded / Skipped / New`),
/// and a bar under it, widened for labels longer than English ([`crate::overlay::Panel::fit`]).
fn progress_panel(made: u64, of: u64, counts: CacheCounts) -> crate::overlay::Panel {
    use crate::overlay::{Band, Panel, Row, Span, Tone};
    use larp_core::i18n::{display_width, lookup};
    let title = lookup("overlay.preparing_pipelines").unwrap_or("Preparing pipelines");
    let lbl_loaded = lookup("overlay.pipelines_loaded").unwrap_or("Loaded");
    let lbl_skipped = lookup("overlay.pipelines_skipped").unwrap_or("Skipped");
    let lbl_new = lookup("overlay.pipelines_new").unwrap_or("New");
    let percent = made.saturating_mul(100).checked_div(of).unwrap_or(100).min(100);
    let count = format!("{percent}%  {made} / {of}");
    let detail = format!(
        "{lbl_loaded} {}  {lbl_skipped} {}  {lbl_new} {}",
        counts.loaded, counts.skipped, counts.new,
    );
    let count_w = display_width(&count) as u16;
    let columns = 40
        .max(display_width(&detail) as u16)
        .max(display_width(title) as u16 + 2 + count_w);
    let filled = if of == 0 { u16::MAX } else { (made * u64::from(u16::MAX) / of) as u16 };
    Panel {
        columns,
        rows: vec![
            Row {
                band: Band::Title,
                spans: vec![
                    Span { column: 0, text: title.into(), tone: Tone::Text },
                    Span { column: columns - count_w, text: count, tone: Tone::Heading },
                ],
            },
            Row {
                band: Band::Plain,
                spans: vec![Span { column: 0, text: detail, tone: Tone::Dim }],
            },
            Row { band: Band::Meter { parts: vec![(filled, crate::overlay::ACCENT)], mark: None, thick: 7 }, spans: Vec::new() },
        ],
    }
    .fit(columns)
}

/// Title pipelines created (with shaders): graphics and mesh, compute.
static CREATED: [AtomicU64; 2] = [const { AtomicU64::new(0) }; 2];

/// Where a pipeline stands with the makers.
const NOT_QUEUED: u8 = 0;
/// Listed, or created by the title, and asked for by nothing yet.
const QUEUED: u8 = 1;
/// A draw or dispatch asks for it now ([`ready`]): ahead of the queued.
const REQUESTED: u8 = 2;
const MAKING: u8 = 3;

/// How far into the graphics lane [`Queue::pop`] looks for a pipeline
/// whose new shaders no other worker is compiling: a material's variants
/// run to more than 64 in the world's load (a model of the queue over its
/// 22,882 pipelines left 441 such starts at 64, 4 at 256).
const GRAPHICS_SCAN: usize = 256;

struct Queue {
    /// Compute pipelines, made ahead of the graphics variants: the slowest
    /// to make start with every worker free, not as the last few. (Each
    /// lane in the order queued: largest shaders first took a quarter
    /// longer, 2,164 s against 1,731 s for the whole set made anew.)
    compute_queued: VecDeque<Arc<Pending>>,
    /// Gameplay hot-set pipelines (`hot-pipelines.txt`), queued in
    /// creation-cost order (most expensive first).
    preload_hot: VecDeque<Arc<Pending>>,
    /// Previously drawn, bake, and cull graphics pipelines (highest graphics
    /// preload priority).
    preload_drawn: VecDeque<Arc<Pending>>,
    /// Depth-only shadow casters (`graphics_no_depth`, `rts == 0`).
    preload_shadows: VecDeque<Arc<Pending>>,
    /// Remaining non-depth-tested graphics pipelines (`graphics_no_depth`).
    preload_other: VecDeque<Arc<Pending>>,
    queued: VecDeque<Arc<Pending>>,
    requested: VecDeque<Arc<Pending>>,
    /// Every shader a popped pipeline had ([`Pending::stage_keys`]): the
    /// first pipeline with one has the driver compile it.
    started: BTreeSet<usize>,
    /// Of those, the ones the first pipeline is still being made with, and
    /// by which worker: until that worker pops again ([`Queue::done`]).
    compiling: Vec<(usize, usize)>,
}

impl Queue {
    const fn new() -> Self {
        Self {
            compute_queued: VecDeque::new(),
            preload_hot: VecDeque::new(),
            preload_drawn: VecDeque::new(),
            preload_shadows: VecDeque::new(),
            preload_other: VecDeque::new(),
            queued: VecDeque::new(),
            requested: VecDeque::new(),
            started: BTreeSet::new(),
            compiling: Vec::new(),
        }
    }

    /// Worker `worker` made what it popped last (or leaves).
    fn done(&mut self, worker: usize) {
        self.compiling.retain(|&(w, _)| w != worker);
    }

    /// Queues a pipeline, or puts a queued one among those asked for.
    /// Returns whether it is new to the queue, or `None` if nothing changed.
    fn push(&mut self, p: &Arc<Pending>, priority: u8) -> Option<bool> {
        let prev = p.queue_state.load(Ordering::Relaxed);
        if prev >= priority {
            return None;
        }
        p.queue_state.store(priority, Ordering::Relaxed);
        if priority == REQUESTED {
            self.requested.push_back(p.clone());
        } else if p.computes() {
            self.compute_queued.push_back(p.clone());
        } else {
            match p.preload_tier() {
                TIER_HOT => self.preload_hot.push_back(p.clone()),
                TIER_DRAWN => self.preload_drawn.push_back(p.clone()),
                TIER_NO_DEPTH_SHADOW => self.preload_shadows.push_back(p.clone()),
                TIER_NO_DEPTH_OTHER => self.preload_other.push_back(p.clone()),
                _ => self.queued.push_back(p.clone()),
            }
        }
        Some(prev == NOT_QUEUED)
    }

    /// The next pipeline for worker `worker` to make, marked as being made
    /// by it ([`Pending::maker`]) under the queue's lock.
    fn pop(&mut self, worker: usize) -> Option<Arc<Pending>> {
        if let Some(p) = self.pop_requested(worker) {
            return Some(p);
        }
        // A queued entry can have been asked for since, and claimed.
        // If a foreground draw is actively waiting during gameplay, do not start
        // low-priority background `queued` compiles that could contend on NVIDIA's
        // driver PSO process-heap lock until foreground waits clear.
        if !HOLD.load(Ordering::Relaxed) && FG_WAITERS.load(Ordering::Acquire) > 0 {
            return None;
        }
        let p = std::iter::from_fn(|| self.compute_queued.pop_front())
            .find(|p| p.queue_state.load(Ordering::Relaxed) == QUEUED)
            .or_else(|| self.pop_graphics())?;
        Some(self.take(worker, p))
    }

    /// The next pipeline a draw or dispatch asked for, as [`Queue::pop`].
    fn pop_requested(&mut self, worker: usize) -> Option<Arc<Pending>> {
        self.done(worker);
        // A requested entry can have been claimed by a title thread ([`claim`]).
        let p = std::iter::from_fn(|| self.requested.pop_front())
            .find(|p| p.queue_state.load(Ordering::Relaxed) == REQUESTED)?;
        Some(self.take(worker, p))
    }

    /// Marks `p` as being made by `worker`.
    fn take(&mut self, worker: usize, p: Arc<Pending>) -> Arc<Pending> {
        for key in p.stage_keys() {
            if self.started.insert(key) {
                self.compiling.push((worker, key));
            }
        }
        p.queue_state.store(MAKING, Ordering::Relaxed);
        p.maker.store(worker_id(worker), Ordering::Release);
        p
    }

    /// The first queued graphics pipeline, lane by lane, none of whose shaders
    /// another worker is compiling for the first time, within
    /// [`GRAPHICS_SCAN`] of each lane's front: a worker that took one of those
    /// would stand waiting for that shader's translation while a later lane
    /// has work for it. With none, the front of the first lane that has any.
    fn pop_graphics(&mut self) -> Option<Arc<Pending>> {
        let compiling = &self.compiling;
        let mut lanes = [
            &mut self.preload_hot,
            &mut self.preload_drawn,
            &mut self.preload_shadows,
            &mut self.preload_other,
            &mut self.queued,
        ];
        for lane in &mut lanes {
            // A queued entry can have been asked for since, and claimed.
            while lane.front().is_some_and(|p| p.queue_state.load(Ordering::Relaxed) != QUEUED) {
                lane.pop_front();
            }
            let free = lane.iter().take(GRAPHICS_SCAN).position(|p| {
                p.queue_state.load(Ordering::Relaxed) == QUEUED
                    && !p.stage_keys().any(|k| compiling.iter().any(|&(_, c)| c == k))
            });
            if let Some(at) = free {
                return lane.remove(at);
            }
        }
        lanes.into_iter().find_map(VecDeque::pop_front)
    }
}
static QUEUE: Mutex<Queue> = Mutex::new(Queue::new());
static AVAILABLE: Condvar = Condvar::new();
/// Signalled, with [`QUEUE`], when one is asked for: wakes a worker that
/// takes only those ([`wait_for_writer_backlog`]).
static REQUESTED_QUEUED: Condvar = Condvar::new();

/// Queues `p`, or puts it ahead of the queued for a draw that asks. Queue
/// changes and worker claims happen under the same lock.
fn start(p: &Arc<Pending>, priority: u8) {
    // An ask looks under the lock ([`Queue::push`]): a worker may be about
    // to release the pipeline it is making ([`Pending::make`]).
    if priority != REQUESTED && p.queue_state.load(Ordering::Relaxed) >= priority {
        return;
    }
    if !workers() {
        if p.queue_state.swap(MAKING, Ordering::Relaxed) == NOT_QUEUED {
            p.make();
        }
        return;
    }
    let mut queue = QUEUE.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(new) = queue.push(p, priority) {
        if new {
            let waiting = WAITING.fetch_add(1, Ordering::Relaxed) + 1;
            PEAK.fetch_max(waiting, Ordering::Relaxed);
            HOLD_PEAK.fetch_max(waiting, Ordering::Relaxed);
        }
        AVAILABLE.notify_one();
        if priority == REQUESTED {
            REQUESTED_QUEUED.notify_one();
        }
    }
    drop(queue);
    if priority == REQUESTED {
        // A worker may have it already, waiting for the driver behind bulk
        // ones: both callers mark it asked for before they come here.
        super::drivercomp::promote(p.demand());
    }
}

fn next(worker: usize) -> Arc<Pending> {
    let mut queue = QUEUE.lock().unwrap_or_else(|e| e.into_inner());
    loop {
        if let Some(p) = queue.pop(worker) {
            return p;
        }
        queue = AVAILABLE.wait(queue).unwrap_or_else(|e| e.into_inner());
    }
}

/// How many workers make pipelines: three quarters of the logical
/// processors, 2 to 24. A worker is busy for the whole of a compile (the
/// driver's compiler runs on the calling thread), and the whole set is
/// made while the title stands at its menu ([`holding_input`]), where it
/// has little to do itself. On a 32-thread PC (16 cores) the
/// driver's compiles run side by side, at a cost each: the 176 compute
/// pipelines over 0.2 s that one run made one or two at a time took 344 s
/// there, 427 s with eight in flight (1.24 times as long each)
/// and 710 s with 24 (an offline warm of that time on an empty cache, our
/// translation on the same threads, 2.06 times): 8 / 1.24 = 6.5 and
/// 24 / 2.06 = 11.7 compiles' worth at once. Offline, 32 threads made the
/// 83,579 listed pipelines anew in 253 s.
///
/// Fewer on a PC with less memory ([`default_workers_for`]), and more
/// while the title is held at its menu ([`hold_workers_for`]): the second
/// count, of which those past the first leave when the hold ends.
/// `LARP_PRELOAD_THREADS` (or `LARP_PRELOAD_CPU`) sets one count for both:
/// `low`, `medium`, `high`, `max` or a number.
fn worker_count() -> (usize, usize) {
    let logical = std::thread::available_parallelism().map_or(4, |n| n.get());
    let ram_gib = total_ram_gib();
    let env_val = std::env::var("LARP_PRELOAD_THREADS")
        .or_else(|_| std::env::var("LARP_PRELOAD_CPU"))
        .ok();
    let asked = match env_val.as_deref().map(|s| s.trim().to_ascii_lowercase()).as_deref() {
        Some("low") => Some((logical / 4).max(1)),
        Some("medium" | "med") => Some((logical / 2).max(2)),
        Some("high") => Some((logical * 3 / 4).clamp(2, 24)),
        Some("max" | "full") => Some(logical.clamp(2, 32)),
        Some(n) => n.parse::<usize>().ok().map(|v| v.clamp(1, 32)),
        None => None,
    };
    let windows_amd_non_rdna4 = is_windows_amd_non_rdna4();
    let (workers, while_held) = match asked {
        Some(n) => (n, n),
        None => {
            // Match san-amd: RDNA 2/3 (non-RDNA 4 AMD) caps at 8 to avoid
            // amdxc64 multi-thread crashes (larp #208), while RDNA 4 (RX 9000)
            // and NVIDIA/Intel use the full headroom-based startup cap (12-14).
            let mut cap = startup_memory_cap(logical, ram_gib, avail_memory_headroom());
            if windows_amd_non_rdna4 {
                cap = cap.min(WIN_AMD_NON_RDNA4_CAP);
            }
            (default_workers_for(logical, cap), hold_workers_for(logical, cap))
        }
    };
    tracing::info!(
        workers,
        while_held,
        logical,
        ram_gib = ?ram_gib,
        windows_amd_non_rdna4,
        "host pipeline workers: started"
    );
    (workers, while_held)
}

/// Maximum default warmup workers & driver concurrency on native Windows
/// non-RDNA 4 AMD (RX 6000/7000). Lowered from 8 -> 4 (1 did not eliminate the
/// deterministic `amdxc64.dll+0xd5ae70` 0x2000000c shader fault, which is now
/// handled via `AMD_RDNA2_FAULTING_SHADERS`); RDNA 4 (RX 9000) keeps full
/// headroom concurrency.
const WIN_AMD_NON_RDNA4_CAP: usize = 4;

fn is_windows_amd_non_rdna4() -> bool {
    static IS_WINDOWS_AMD_NON_RDNA4: OnceLock<bool> = OnceLock::new();
    *IS_WINDOWS_AMD_NON_RDNA4.get_or_init(|| {
        !crate::host::on_wine()
            && crate::host::host().is_some_and(|h| h.is_amd() && !h.is_amd_rdna4())
    })
}

/// Windows system memory status (`GlobalMemoryStatusEx`).
fn memory_status() -> Option<windows_sys::Win32::System::SystemInformation::MEMORYSTATUSEX> {
    use windows_sys::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};
    let mut mem = MEMORYSTATUSEX {
        dwLength: size_of::<MEMORYSTATUSEX>() as u32,
        ..unsafe { std::mem::zeroed() }
    };
    // SAFETY: `dwLength` is initialized to the struct's exact size.
    (unsafe { GlobalMemoryStatusEx(&mut mem) } != 0).then_some(mem)
}

/// Installed physical RAM in GiB (rounded down), or `None` if unavailable.
pub(super) fn total_ram_gib() -> Option<u64> {
    memory_status().filter(|m| m.ullTotalPhys > 0).map(|m| m.ullTotalPhys >> 30)
}

/// Tightest of Windows virtual commit headroom (`ullAvailPageFile`) and
/// physical free RAM (`ullAvailPhys`): monitoring both prevents high-core
/// compile bursts from exhausting physical RAM and disk-thrashing a System
/// Managed pagefile while virtual commit still looks healthy (#239).
fn avail_memory_headroom() -> Option<(u64, u64)> {
    memory_status().map(|m| (m.ullAvailPageFile, m.ullAvailPhys))
}

/// Dynamic bulk-compile worker limit based on Windows virtual commit headroom
/// and free physical RAM. Physical RAM dips often just reflect Windows standby
/// caching of written pipeline blobs when commit headroom is still huge, so we
/// only drop aggressively when virtual commit itself is genuinely running out.
fn dynamic_compile_limit(max_workers: usize, commit: u64, phys: u64) -> usize {
    const GIB: u64 = 1 << 30;
    const HALF_GIB: u64 = 512 << 20;
    if commit < GIB {
        2.min(max_workers)
    } else if commit < 2 * GIB {
        4.min(max_workers)
    } else if commit < 4 * GIB || phys < GIB + HALF_GIB {
        (max_workers / 2).max(4.min(max_workers))
    } else {
        max_workers
    }
}

/// Configured steady/bulk max worker count so [`wait_for_commit_headroom`] can
/// step down dynamically instead of slamming straight to 2 workers.
static BULK_MAX_WORKERS: AtomicUsize = AtomicUsize::new(8);

/// Whether bulk startup/loading pipeline compilation is active (menu hold or
/// render-phase wait, before gameplay).
pub(super) fn bulk_building() -> bool {
    HOLD.load(Ordering::Relaxed) || AT_PHASES.load(Ordering::Relaxed)
}

/// During bulk first-time pipeline compilation, dynamically step extra workers
/// down using [`dynamic_compile_limit`] instead of slamming all workers down to
/// 2 whenever free physical RAM dips while commit headroom is still healthy.
fn wait_for_commit_headroom(worker: usize) {
    const SAMPLE_STRIDE: u64 = 8;

    static CHECKS: AtomicU64 = AtomicU64::new(0);
    static THROTTLED: AtomicUsize = AtomicUsize::new(0);
    static BEGAN: Mutex<Option<Instant>> = Mutex::new(None);

    if worker < 2 {
        return;
    }
    let max_workers = BULK_MAX_WORKERS.load(Ordering::Relaxed).max(2);
    let active_throttle = THROTTLED.load(Ordering::Relaxed);
    if active_throttle == 0 && !CHECKS.fetch_add(1, Ordering::Relaxed).is_multiple_of(SAMPLE_STRIDE) {
        return;
    }
    let Some((mut commit, mut phys)) = avail_memory_headroom() else {
        return;
    };
    let mut limit = dynamic_compile_limit(max_workers, commit, phys);
    if limit >= max_workers && active_throttle == 0 {
        return;
    }
    if worker < limit {
        return;
    }
    {
        let mut began = BEGAN.lock().unwrap_or_else(|e| e.into_inner());
        let prev = THROTTLED.swap(limit, Ordering::Relaxed);
        if prev == 0 || prev != limit {
            tracing::warn!(
                limit,
                max_workers,
                avail_commit_mb = commit >> 20,
                avail_phys_mb = phys >> 20,
                "host pipeline workers: adjusting bulk compile limit dynamically for memory headroom"
            );
            if began.is_none() {
                *began = Some(Instant::now());
            }
        }
    }
    while worker >= limit && limit < max_workers && bulk_building() {
        std::thread::sleep(Duration::from_millis(100));
        match avail_memory_headroom() {
            Some((c, p)) => {
                commit = c;
                phys = p;
                limit = dynamic_compile_limit(max_workers, commit, phys);
                THROTTLED.store(if limit < max_workers { limit } else { 0 }, Ordering::Relaxed);
            }
            None => break,
        }
    }
    if limit >= max_workers || !bulk_building() {
        let mut began = BEGAN.lock().unwrap_or_else(|e| e.into_inner());
        THROTTLED.store(0, Ordering::Relaxed);
        if let Some(held) = began.take() {
            tracing::info!(
                held_ms = held.elapsed().as_millis() as u64,
                avail_commit_mb = commit >> 20,
                avail_phys_mb = phys >> 20,
                "host pipeline workers: memory headroom recovered; resuming full bulk compile"
            );
        }
    }
}

/// Default pipeline compiler worker count: aggressive `logical - 2` (leaves 2
/// cores free so the PC stays responsive) capped by `cap`.
fn default_workers_for(logical: usize, cap: usize) -> usize {
    let cpu_target = logical.saturating_sub(2).clamp(2, 32);
    cpu_target.min(cap).max(2)
}

/// The disk-backed writer's pending blob bytes beyond which a bulk worker
/// pauses before taking another pipeline, so compilation cannot outpace the
/// single below-normal writer enough to exhaust memory: 256 MiB on 16 GiB
/// systems, 512 MiB on larger ones, resuming below half.
pub(super) fn writer_backlog_limit() -> u64 {
    writer_backlog_limit_for(total_ram_gib())
}

/// [`writer_backlog_limit`] for an installed RAM report, `None` when unknown.
fn writer_backlog_limit_for(ram_gib: Option<u64>) -> u64 {
    if ram_gib.is_some_and(|gb| gb <= 16) {
        256 << 20
    } else {
        512 << 20
    }
}

/// Waits while the disk-backed writer's pending blobs exceed the bulk-worker
/// backlog limit; resumes once the writer drains it below half. Blobs are
/// never discarded: the writer simply catches up. A pipeline a draw asks for
/// meanwhile does not wait for the writer: it is returned, taken for
/// `worker` to make now.
fn wait_for_writer_backlog(worker: usize) -> Option<Arc<Pending>> {
    let limit = writer_backlog_limit();
    if super::blobs::queued_bytes() <= limit {
        return None;
    }
    requested_while(&QUEUE, &REQUESTED_QUEUED, worker, || super::blobs::queued_bytes() > limit / 2)
}

/// The next pipeline asked for, taken for `worker`, or `None` once `held`
/// is over. Looked at every 20 ms, and at each ask (`asked`).
fn requested_while(
    queue: &Mutex<Queue>,
    asked: &Condvar,
    worker: usize,
    held: impl Fn() -> bool,
) -> Option<Arc<Pending>> {
    let mut queue = queue.lock().unwrap_or_else(|e| e.into_inner());
    while held() {
        if let Some(p) = queue.pop_requested(worker) {
            return Some(p);
        }
        queue = asked.wait_timeout(queue, Duration::from_millis(20)).unwrap_or_else(|e| e.into_inner()).0;
    }
    None
}

/// The most workers a PC's memory lets compile at once (32 GiB capped at 8 so
/// PCs with background apps open do not exhaust physical RAM and thrash the
/// pagefile, Vodka #239).
fn memory_cap(ram_gib: Option<u64>) -> usize {
    // (A PC sold with n GiB reports a little under it: 31 for 32.)
    match ram_gib {
        Some(gb) if gb <= 16 => 4,
        Some(gb) if gb <= 24 => 6,
        Some(gb) if gb <= 32 => 8,
        Some(gb) if gb <= 64 => 16,
        Some(_) => 24,
        None => 8,
    }
}

/// A PC sold with at least this much RAM reports it (32 GiB reports ~31):
/// only from here does the startup worker cap raise past [`memory_cap`].
const STARTUP_RAISE_TOTAL_GIB: u64 = 30;
/// Free physical RAM and commit headroom the startup raise needs (a compile
/// worker's working set is ~400–600 MB); below them [`memory_cap`] stands and
/// the low-memory throttle ([`wait_for_commit_headroom`]) stays the safety net.
const STARTUP_RAISE_PHYS_BYTES: u64 = 8 << 30;
const STARTUP_RAISE_COMMIT_BYTES: u64 = 8 << 30;
/// Logical processors from which, with comfortable commit headroom, the raise
/// goes to 14 workers rather than 12.
const STARTUP_RAISE_HIGH_LOGICAL: usize = 16;
const STARTUP_RAISE_COMFORT_COMMIT_BYTES: u64 = 16 << 30;
/// A 24 GiB PC reports ~23: from there the startup cap raises 6 -> 8 with
/// healthy headroom.
const STARTUP_RAISE_24_TOTAL_GIB: u64 = 23;
const STARTUP_RAISE_24_PHYS_BYTES: u64 = 8 << 30;
const STARTUP_RAISE_24_COMMIT_BYTES: u64 = 10 << 30;
const STARTUP_RAISE_24_LOGICAL: usize = 8;
/// A 16 GiB PC reports ~15: from there the startup cap raises 4 -> 6 with
/// healthy headroom (a candidate requiring hardware validation).
const STARTUP_RAISE_16_TOTAL_GIB: u64 = 15;
const STARTUP_RAISE_16_PHYS_BYTES: u64 = 6 << 30;
const STARTUP_RAISE_16_COMMIT_BYTES: u64 = 8 << 30;
const STARTUP_RAISE_16_LOGICAL: usize = 8;

/// The startup worker cap: [`memory_cap`], raised on a non-RDNA4 PC with
/// healthy headroom ([`startup_raise`]). The low-memory throttle
/// ([`wait_for_commit_headroom`]) still pulls the workers down if headroom
/// runs out mid-compile.
fn startup_memory_cap(logical: usize, ram_gib: Option<u64>, headroom: Option<(u64, u64)>) -> usize {
    memory_cap(ram_gib).max(startup_raise(logical, ram_gib, headroom))
}

/// Extra startup workers over [`memory_cap`]: 12 on a 32 GiB PC (reported
/// >= [`STARTUP_RAISE_TOTAL_GIB`] GiB) with free RAM and commit, 14 on
/// 16+ logical-core PCs when commit headroom is comfortable; 6 on a 16 GiB PC
/// and 8 on a 24 GiB PC when their headroom floors hold. `None` headroom
/// (or total RAM) leaves the base cap, as does any headroom short of the
/// floors.
fn startup_raise(logical: usize, ram_gib: Option<u64>, headroom: Option<(u64, u64)>) -> usize {
    let Some(gb) = ram_gib else { return 0 };
    let Some((commit, phys)) = headroom else { return 0 };
    if gb >= STARTUP_RAISE_TOTAL_GIB {
        if phys < STARTUP_RAISE_PHYS_BYTES || commit < STARTUP_RAISE_COMMIT_BYTES {
            return 0;
        }
        return if logical >= STARTUP_RAISE_HIGH_LOGICAL && commit >= STARTUP_RAISE_COMFORT_COMMIT_BYTES {
            logical.saturating_sub(2).clamp(14, 32)
        } else {
            12
        };
    }
    if gb >= STARTUP_RAISE_24_TOTAL_GIB {
        if logical < STARTUP_RAISE_24_LOGICAL
            || phys < STARTUP_RAISE_24_PHYS_BYTES
            || commit < STARTUP_RAISE_24_COMMIT_BYTES
        {
            return 0;
        }
        return 8;
    }
    if gb >= STARTUP_RAISE_16_TOTAL_GIB {
        if logical < STARTUP_RAISE_16_LOGICAL
            || phys < STARTUP_RAISE_16_PHYS_BYTES
            || commit < STARTUP_RAISE_16_COMMIT_BYTES
        {
            return 0;
        }
        return 6;
    }
    0
}

/// How many workers make pipelines while the title is held at its menu
/// ([`holding_input`]): one for each logical processor but two, up to 24 and to
/// `cap` ([`memory_cap`] or the startup [`startup_memory_cap`]). The title draws
/// its menu and nothing else then, and the workers stay below its threads'
/// priority; the two processors left free keep the desktop (Explorer, the
/// driver's own compile threads) responsive during `preparing pipeline`.
fn hold_workers_for(logical: usize, cap: usize) -> usize {
    logical.saturating_sub(2).clamp(2, 24).min(cap).max(default_workers_for(logical, cap))
}

/// Whether worker `index` leaves: one of those only the hold has
/// ([`hold_workers_for`]), once the hold is over.
fn leaves(index: usize, steady: usize, holding: bool) -> bool {
    index >= steady && !holding
}

/// The pipeline workers' stack size, if not the default (2 MiB).
///
/// The host driver compiles on these threads: reserve 8 MiB by default on
/// native Windows (#905) and 64 MiB under Wine (where vkd3d-proton's DXIL
/// to SPIR-V translation recurses deep enough to pass 2 MiB, taken from
/// the Darner fork, `0a7cc751e`). `LARP_WORKER_STACK_MB=<n>` sets it
/// (`0`: Rust's default). Reserved, not committed: it costs address space,
/// not memory.
fn worker_stack() -> Option<usize> {
    let mb = worker_stack_mb(
        crate::host::on_wine(),
        std::env::var("LARP_WORKER_STACK_MB").ok().as_deref(),
    );
    (mb != 0).then_some(mb << 20)
}

fn worker_stack_mb(wine: bool, asked: Option<&str>) -> usize {
    asked
        .and_then(|s| s.trim().parse().ok())
        .unwrap_or(if wine { 64 } else { 8 })
        .min(1024)
}

/// Whether pipeline worker `index` should offload onto overflow cores
/// (Intel E-cores / secondary Ryzen CCD): only in-world workers (`0..in_world_cap`)
/// outside `LARP_PRELOAD=1` runs, and only after startup/menu bulk compilation
/// finishes (`should_offload_now`), so first-run and menu warmup bursts keep
/// full multi-core throughput across all P + E cores.
fn offload_worker(index: usize, in_world_cap: usize, preload: bool) -> bool {
    !preload && index < in_world_cap
}

/// Defers E-core/overflow-core offloading until startup/menu compilation is over.
fn should_offload_now(index: usize, in_world_cap: usize, preload: bool, warm_done: bool, bulk: bool) -> bool {
    offload_worker(index, in_world_cap, preload) && warm_done && !bulk
}

/// Starts the workers ([`worker_count`]) on first use.
fn workers() -> bool {
    static RUNNING: OnceLock<bool> = OnceLock::new();
    *RUNNING.get_or_init(|| {
        let mut running = false;
        let preload = preload_asked(std::env::var("LARP_PRELOAD").ok().as_deref());
        let (steady, while_held) = worker_count();
        BULK_MAX_WORKERS.store(while_held, Ordering::Relaxed);
        let _ = WORKER_SETUP.set((steady, preload));
        crate::cpus::bulk_pool("pipeline makers", while_held);
        super::drivercomp::configure(while_held, is_windows_amd_non_rdna4().then_some(WIN_AMD_NON_RDNA4_CAP));
        // Before the first worker compiles: a crash in the driver's compiler
        // on a worker is caught on Windows AMD ([`guard_start`]).
        guard_start();
        for i in 0..while_held {
            running |= spawn_worker(i, steady, preload);
        }
        running
    })
}

/// The workers' `steady` count and `preload`, for a worker started in place
/// of one the driver's compiler crashed under ([`lost`]).
static WORKER_SETUP: OnceLock<(usize, bool)> = OnceLock::new();

/// Starts worker `i` ([`workers`]). Whether it started.
fn spawn_worker(i: usize, steady: usize, preload: bool) -> bool {
    let mut builder = std::thread::Builder::new().name(format!("larp-pipelines-{i}"));
    if let Some(stack) = worker_stack() {
        builder = builder.stack_size(stack);
    }
    let spawned = builder.spawn(move || {
            register_worker(i);
            let mut offloaded = false;
            // Its lock and mark ([`PRIORITY_LOCKS`], [`BOOSTED`]); a
            // worker past them has its own, which no waiter raises by.
            let spare = (Mutex::new(()), AtomicU8::new(BOOST_NONE));
            let (lock, mark) = match (PRIORITY_LOCKS.get(i), BOOSTED.get(i)) {
                (Some(lock), Some(mark)) => (lock, mark),
                _ => (&spare.0, &spare.1),
            };
            let mut raised: Option<bool> = None;
            // `LARP_BULK_CORES`: off a hybrid PC's fast cores.
            crate::cpus::bulk_thread("pipeline makers");
            loop {
                if leaves(i, steady, startup_active()) {
                    QUEUE.lock().unwrap_or_else(|e| e.into_inner()).done(i);
                    WORKERS.fetch_sub(1, Ordering::Relaxed);
                    return;
                }
                let mut requested = None;
                if bulk_building() {
                    wait_for_commit_headroom(i);
                    requested = wait_for_writer_backlog(i);
                }
                let asked = Instant::now();
                let p = requested.unwrap_or_else(|| next(i));
                // A draw asked for it before this worker took it: a
                // title thread may be waiting for it since it was
                // queued, and found no maker to raise then
                // ([`wait_for`] raises its maker, and the next
                // wake may be this pipeline made). Raised from the
                // start, and set back after it ([`after_made`]).
                if boost_on_pop(lock, mark, &p, || set_own_thread_priority(true)) {
                    BOOSTS.fetch_add(1, Ordering::Relaxed);
                    super::drivercomp::waited();
                } else if !startup_active() && !AT_PHASES.load(Ordering::Relaxed) {
                    // In the world: the driver's compiler threads below
                    // normal (`LARP_THROTTLE_NV_COMPILER`, re-looked at every 5 s).
                    super::drivercomp::sync(false);
                }
                // Below the title's own threads (loading, recording),
                // but not while it is held at its menu, where it has
                // little to do ([`raise_in_hold`]); not over a raise
                // a waiter made meanwhile ([`set_own_priority`]).
                let want = raised_now(startup_active(), raise_in_hold());
                raised = set_own_priority(lock, mark, raised, want, |normal| {
                    set_own_thread_priority(normal);
                });
                crate::cpus::bulk_thread("pipeline makers");
                if !offloaded && i > 0 {
                    // Always keep worker 0 on fast cores so late REQUESTED
                    // gameplay pipelines don't stall behind E-core compiles.
                    let warm_done = crate::cpus::WARM_OVER.load(Ordering::Relaxed)
                        || PHASES_DONE.load(Ordering::Relaxed);
                    if should_offload_now(i, steady, preload, warm_done, bulk_building()) {
                        crate::host::background_thread();
                        offloaded = true;
                    }
                }
                let began = Instant::now();
                BUSY.fetch_add(1, Ordering::Relaxed);
                {
                    // Cleared however `make` ends: no stale maker
                    // for a waiter to raise.
                    let _making = Making::new(&p.maker, worker_id(i));
                    // Marks this worker as in the driver's compiler for
                    // the guard ([`compiler_crashed`], [`lost`]).
                    let _compile = Compile::begin(i, &p);
                    p.make();
                }
                BUSY.fetch_sub(1, Ordering::Relaxed);
                // Raised by a waiter: only the worker sets itself
                // back, at its next pipeline ([`after_made`]).
                raised = after_made(lock, mark, raised);
                let ns = |d: Duration| u64::try_from(d.as_nanos()).unwrap_or(u64::MAX);
                WORKER_NS[0].fetch_add(ns(began - asked), Ordering::Relaxed);
                WORKER_NS[1].fetch_add(ns(began.elapsed()), Ordering::Relaxed);
                finished();
            }
        });
    if let Err(e) = spawned {
        tracing::warn!(error = %e, "host pipeline workers: one not started");
        false
    } else {
        WORKERS.fetch_add(1, Ordering::Relaxed);
        true
    }
}

// The driver's compiler guard (`LARP_COMPILER_GUARD`, ported from SAN-AMD,
// larp #208). AMD's `amdxc64.dll` dereferences a null pointer while it
// compiles some pipelines (`0xC0000005`, `exit -1073741819`), on RDNA 2, 3
// and 4 alike (RX 6800, 6900 XT, 7900 GRE, 9060 XT, 9070, 9070 XT), with or
// without `LARP_DXC_OPT`: the crash is in the driver's own backend, on the
// worker that calls `Create*PipelineState`, after our DXIL is final. With the
// guard, a first-chance handler catches such a fault only on a worker that is
// making a pipeline, only with the faulting instruction inside `amdxc64.dll`
// and only at a null-page address; that worker is parked for good, the
// pipeline is left out (its waiters get none, as for one the driver refused),
// a new worker takes its place, and the pipeline's key is struck in
// `warm-bad.txt` beside the blobs. Struck in two runs with the same build and
// driver, it is never made again. Nothing changes off Windows AMD.

/// `warm-bad.txt`: keys of pipelines whose making crashed `amdxc64.dll`.
const WARM_BAD_FILE: &str = "warm-bad.txt";
/// Slots of workers the guard knows ([`ACTIVE_JOBS`]); worker indices past
/// it are not guarded (at most 32 are started, [`worker_count`]).
const MAX_SLOTS: usize = 64;
/// Crashes caught in one run before it ends anyway. Raised from 4 to 24 so
/// AMD `amdxc64.dll` compiler skips are recorded to `warm-bad.txt` without
/// aborting startup after 5 hits (issue #14).
const MAX_GUARD_REPLACEMENTS: u64 = 24;
const GUARD_PAUSE_AT: u64 = 3;
/// How long after a caught crash with pipelines in the making and none
/// made the run is taken as stuck where the crash left the driver.
const STUCK_AFTER_CRASH: Duration = Duration::from_secs(120);

/// The guard is installed and catching ([`guard_start`]).
static GUARD_ACTIVE: AtomicBool = AtomicBool::new(false);
static GUARD_CAUGHT: AtomicU64 = AtomicU64::new(0);
static SKIPPED_BAD: AtomicU64 = AtomicU64::new(0);
static CRASHED: [AtomicBool; MAX_SLOTS] = [const { AtomicBool::new(false) }; MAX_SLOTS];
static FAULT_ADDR: [AtomicU64; MAX_SLOTS] = [const { AtomicU64::new(0) }; MAX_SLOTS];
static FAULT_RIP: [AtomicU64; MAX_SLOTS] = [const { AtomicU64::new(0) }; MAX_SLOTS];
static CRASH_EVENT: AtomicUsize = AtomicUsize::new(0);
static AMDXC_BASE: AtomicU64 = AtomicU64::new(0);
static AMDXC_END: AtomicU64 = AtomicU64::new(0);
/// The pipeline each guarded worker is making ([`Compile`]).
static ACTIVE_JOBS: Mutex<Vec<Option<Arc<Pending>>>> = Mutex::new(Vec::new());
static BAD_KEYS: Mutex<Option<HashSet<String>>> = Mutex::new(None);
static HAS_BAD_KEYS: AtomicBool = AtomicBool::new(false);

thread_local! {
    /// The worker index of this thread while it is making a pipeline under
    /// the guard; `usize::MAX` otherwise (title threads, background warmers).
    static COMPILING: std::cell::Cell<usize> = const { std::cell::Cell::new(usize::MAX) };
}

/// `LARP_COMPILER_GUARD`: `0`/`off`/`false`/`no` turns it off, any other
/// value on; unset, on for native Windows AMD only.
fn compiler_guard_enabled(env_val: Option<&str>, windows_amd: bool) -> bool {
    match env_val.map(|v| v.trim().to_ascii_lowercase()).as_deref() {
        Some("0" | "off" | "false" | "no") => false,
        Some(v) if !v.is_empty() => true,
        _ => windows_amd,
    }
}

/// Marks worker `slot` as making `p` while it lives.
struct Compile {
    slot: usize,
}

impl Compile {
    fn begin(slot: usize, p: &Arc<Pending>) -> Compile {
        if slot < MAX_SLOTS && GUARD_ACTIVE.load(Ordering::Acquire) {
            let mut jobs = ACTIVE_JOBS.lock().unwrap_or_else(|e| e.into_inner());
            if jobs.len() < MAX_SLOTS {
                jobs.resize(MAX_SLOTS, None);
            }
            jobs[slot] = Some(p.clone());
            drop(jobs);
            COMPILING.set(slot);
        }
        Compile { slot }
    }
}

impl Drop for Compile {
    fn drop(&mut self) {
        if COMPILING.replace(usize::MAX) != usize::MAX {
            let mut jobs = ACTIVE_JOBS.lock().unwrap_or_else(|e| e.into_inner());
            if let Some(job) = jobs.get_mut(self.slot) {
                *job = None;
            }
        }
    }
}

/// Installs the guard once, before the first worker compiles, if it is on
/// ([`compiler_guard_enabled`]) and `amdxc64.dll` is loaded.
fn guard_start() {
    use windows_sys::Win32::System::Diagnostics::Debug::AddVectoredExceptionHandler;
    use windows_sys::Win32::System::Threading::CreateEventW;
    let windows_amd = !crate::host::on_wine() && crate::host::host().is_some_and(|h| h.is_amd());
    let env_val = std::env::var("LARP_COMPILER_GUARD").ok();
    if !compiler_guard_enabled(env_val.as_deref(), windows_amd) {
        if windows_amd {
            tracing::info!("the driver's compiler guard is off (LARP_COMPILER_GUARD=0): an amdxc64.dll crash ends the run");
        }
        return;
    }
    let Some((base, end)) = amdxc_range() else {
        tracing::info!("the driver's compiler guard is not installed: amdxc64.dll is not loaded (not an AMD D3D12 driver)");
        return;
    };
    AMDXC_BASE.store(base, Ordering::Relaxed);
    AMDXC_END.store(end, Ordering::Release);
    // SAFETY: an unnamed auto-reset event, no security attributes.
    let event = unsafe { CreateEventW(std::ptr::null(), 0, 0, std::ptr::null()) };
    if event.is_null() {
        tracing::warn!("no event for the driver's compiler crashes: they are not caught");
        return;
    }
    CRASH_EVENT.store(event as usize, Ordering::Release);
    let spawned = std::thread::Builder::new().name("larp-pipeline-guard".into()).spawn(watch);
    if let Err(e) = spawned {
        tracing::warn!(error = %e, "no thread for the driver's compiler crashes: they are not caught");
        return;
    }
    // SAFETY: a handler that lives as long as the process.
    unsafe {
        AddVectoredExceptionHandler(1, Some(compiler_crashed));
    }
    GUARD_ACTIVE.store(true, Ordering::Release);
    tracing::info!("the driver's compiler crashing on a pipeline worker is caught (LARP_COMPILER_GUARD=0: not)");
}

/// Where `amdxc64.dll` is loaded: its first byte and the one past its image.
fn amdxc_range() -> Option<(u64, u64)> {
    use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows_sys::Win32::System::ProcessStatus::{K32GetModuleInformation, MODULEINFO};
    use windows_sys::Win32::System::Threading::GetCurrentProcess;
    let name: Vec<u16> = "amdxc64.dll".encode_utf16().chain([0]).collect();
    // SAFETY: NUL-terminated name; the module stays loaded with the device.
    unsafe {
        let module = GetModuleHandleW(name.as_ptr());
        if module.is_null() {
            return None;
        }
        let mut info: MODULEINFO = std::mem::zeroed();
        if K32GetModuleInformation(GetCurrentProcess(), module, &mut info, std::mem::size_of::<MODULEINFO>() as u32) == 0 {
            return None;
        }
        let base = info.lpBaseOfDll as u64;
        Some((base, base + u64::from(info.SizeOfImage)))
    }
}

/// Whether a fault is the driver's compiler crash the guard takes: an access
/// violation whose faulting instruction is inside `amdxc64.dll`, on a guarded
/// worker making a pipeline. (Not restricted to `< 0x10000`: RDNA2 `amdxc64.dll`
/// also faults on indexed writes off a null pointer such as `0x2000000c`.)
fn is_guarded_fault(access_violation: bool, _address: u64, rip: u64, amdxc: (u64, u64), slot: usize) -> bool {
    access_violation && rip >= amdxc.0 && rip < amdxc.1 && slot < MAX_SLOTS
}

/// First-chance handler: any fault but [`is_guarded_fault`] goes on to the
/// next handler. A guarded one parks its worker for good, after telling
/// [`watch`]; the pipeline is then left out and the worker replaced ([`lost`]).
unsafe extern "system" fn compiler_crashed(
    info: *mut windows_sys::Win32::System::Diagnostics::Debug::EXCEPTION_POINTERS,
) -> i32 {
    use windows_sys::Win32::Foundation::{EXCEPTION_ACCESS_VIOLATION, HANDLE};
    use windows_sys::Win32::System::Diagnostics::Debug::EXCEPTION_CONTINUE_SEARCH;
    use windows_sys::Win32::System::Threading::{SetEvent, Sleep};
    let slot = COMPILING.try_with(std::cell::Cell::get).unwrap_or(usize::MAX);
    if slot == usize::MAX {
        return EXCEPTION_CONTINUE_SEARCH;
    }
    // SAFETY: the system passes a live record and context.
    unsafe {
        let record = &*(*info).ExceptionRecord;
        #[cfg(target_arch = "x86_64")]
        let rip = (*(*info).ContextRecord).Rip;
        #[cfg(not(target_arch = "x86_64"))]
        let rip = 0u64;
        let address = if record.NumberParameters >= 2 { record.ExceptionInformation[1] as u64 } else { u64::MAX };
        let amdxc = (AMDXC_BASE.load(Ordering::Relaxed), AMDXC_END.load(Ordering::Acquire));
        if !is_guarded_fault(record.ExceptionCode == EXCEPTION_ACCESS_VIOLATION, address, rip, amdxc, slot) {
            return EXCEPTION_CONTINUE_SEARCH;
        }
        let _ = COMPILING.try_with(|c| c.set(usize::MAX));
        FAULT_ADDR[slot].store(address, Ordering::Relaxed);
        FAULT_RIP[slot].store(rip, Ordering::Relaxed);
        CRASHED[slot].store(true, Ordering::Release);
        let event = CRASH_EVENT.load(Ordering::Acquire);
        if event != 0 {
            SetEvent(event as HANDLE);
        }
        loop {
            Sleep(u32::MAX - 1);
        }
    }
}

/// The guard's thread: hands each caught crash to [`lost`], and ends the
/// run if no pipeline is made for [`STUCK_AFTER_CRASH`] after one while
/// some are in the making (the driver stuck where the crash left it).
fn watch() {
    use windows_sys::Win32::Foundation::HANDLE;
    use windows_sys::Win32::System::Threading::{INFINITE, WaitForSingleObject};
    let created = || super::blobs::MADE.load(Ordering::Relaxed) + super::blobs::LOADED.load(Ordering::Relaxed);
    let mut since: Option<(Instant, u64)> = None;
    loop {
        let event = CRASH_EVENT.load(Ordering::Acquire);
        let wait = if since.is_some() { 5_000 } else { INFINITE };
        // SAFETY: the event lives as long as the process.
        unsafe { WaitForSingleObject(event as HANDLE, wait) };
        for slot in 0..MAX_SLOTS {
            if CRASHED[slot].swap(false, Ordering::AcqRel) {
                lost(slot);
                since = Some((Instant::now(), created()));
            }
        }
        if let Some((at, then)) = since {
            if created() != then {
                since = None;
            } else if making_now() == 0 {
                since = Some((Instant::now(), then));
            } else if at.elapsed() >= STUCK_AFTER_CRASH {
                guard_failed(format_args!(
                    "pipelines: none created in {} s since the driver's compiler crashed, with {} in the making: \
                     the driver is stuck where the crash left it. The pipeline it crashed on is in {WARM_BAD_FILE}, \
                     and is left out from the next run on if it crashes again (LARP_COMPILER_GUARD=0: not caught)",
                    STUCK_AFTER_CRASH.as_secs(),
                    making_now()
                ));
            }
        }
    }
}

fn guard_failed(reason: std::fmt::Arguments<'_>) -> ! {
    if preload_run() {
        tracing::error!("{reason}");
        larp_core::logging::flush();
        std::process::exit(PRELOAD_FAILED);
    }
    crate::host::fail(reason)
}

/// Worker `slot` crashed in the driver's compiler: its pipeline is left out
/// and struck in [`WARM_BAD_FILE`], its waiters woken, and a worker started
/// in its place (the run ends after [`MAX_GUARD_REPLACEMENTS`]).
fn lost(slot: usize) {
    let job = ACTIVE_JOBS.lock().unwrap_or_else(|e| e.into_inner()).get_mut(slot).and_then(Option::take);
    let Some(p) = job else {
        return;
    };
    let caught = GUARD_CAUGHT.fetch_add(1, Ordering::Relaxed) + 1;
    if caught == GUARD_PAUSE_AT {
        BG_STOPPED.store(true, Ordering::Relaxed);
        tracing::warn!(caught, "pipelines: background warm-up paused due to amdxc64.dll guard faults");
    }
    let hashes = p.shaders.iter().map(|s| s.hash.as_str()).collect::<Vec<_>>().join(",");
    tracing::error!(
        pipeline = %p.key,
        shaders = %hashes,
        caught,
        rip = format_args!("{:#x}", FAULT_RIP[slot].load(Ordering::Relaxed)),
        rip_in_amdxc64 = format_args!(
            "+{:#x}",
            FAULT_RIP[slot].load(Ordering::Relaxed).wrapping_sub(AMDXC_BASE.load(Ordering::Relaxed))
        ),
        address = format_args!("{:#x}", FAULT_ADDR[slot].load(Ordering::Relaxed)),
        "pipelines: amdxc64.dll guard caught a compiler crash, skipping pipeline"
    );
    let known = bad_keys(|keys| !keys.insert(p.key.clone()));
    if !known && let Some(dir) = super::blobs::dir() {
        use std::io::Write;
        let path = dir.join(WARM_BAD_FILE);
        let listed = std::fs::read_to_string(&path).unwrap_or_default();
        let line = next_bad_line(&listed, &p.key, warm_fingerprint(), &format!("{:?}", p.shaders));
        if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(&path) {
            let _ = writeln!(f, "{line}");
        }
    }
    // The parked thread never leaves the driver's admission gate itself.
    super::drivercomp::abandon(p.demand());
    // As for a pipeline the driver refused: made as none, waiters woken.
    let _ = p.made.set(None);
    let _ = p.maker.compare_exchange(worker_id(slot), 0, Ordering::SeqCst, Ordering::SeqCst);
    {
        let (lock, done) = &DONE;
        let _held = lock.lock().unwrap_or_else(|e| e.into_inner());
        done.notify_all();
    }
    QUEUE.lock().unwrap_or_else(|e| e.into_inner()).done(slot);
    BUSY.fetch_sub(1, Ordering::Relaxed);
    WORKERS.fetch_sub(1, Ordering::Relaxed);
    finished();
    if caught > MAX_GUARD_REPLACEMENTS {
        guard_failed(format_args!(
            "pipelines: the driver's compiler (amdxc64.dll) crashed {caught} times in this run; each pipeline it \
             crashed on is noted in {WARM_BAD_FILE} and is left out from the next run on if it crashes again \
             (LARP_COMPILER_GUARD=0: not caught)"
        ));
    }
    let (steady, preload) = WORKER_SETUP.get().copied().unwrap_or((1, false));
    if !spawn_worker(slot, steady, preload) {
        tracing::warn!("no worker to take the place of the one the driver's compiler crashed under");
    }
}

/// What a crash on `key` adds to [`WARM_BAD_FILE`]: a strike the first time
/// with this build and driver (`fingerprint`), or the entry that leaves the
/// pipeline out from then on if it was struck before.
fn next_bad_line(listed: &str, key: &str, fingerprint: &str, shaders: &str) -> String {
    if has_strike(listed, key, fingerprint) {
        format!("{key} fp={fingerprint} ended the compiler in two runs: {shaders}")
    } else {
        format!("# strike {key} fp={fingerprint} ended the compiler once: {shaders}")
    }
}

fn has_strike(listed: &str, key: &str, fingerprint: &str) -> bool {
    let tag = format!("fp={fingerprint}");
    listed.lines().any(|line| {
        let mut parts = line.trim_start().strip_prefix("# strike ").into_iter().flat_map(str::split_whitespace);
        parts.next() == Some(key) && parts.next() == Some(tag.as_str())
    })
}

/// The keys [`WARM_BAD_FILE`] leaves out for `fingerprint`: each line
/// `<key> fp=<fingerprint> [why]`; strikes (`#` lines) and other
/// fingerprints' entries are not.
fn parse_bad_keys(text: &str, fingerprint: &str) -> HashSet<String> {
    let tag = format!("fp={fingerprint}");
    text.lines()
        .map(str::trim_start)
        .filter(|line| !line.is_empty() && !line.starts_with('#'))
        .filter_map(|line| {
            let mut parts = line.split_whitespace();
            let key = parts.next()?;
            (parts.next() == Some(tag.as_str())).then(|| key.to_owned())
        })
        .collect()
}

/// This build's translator and version and this run's blob scope (adapter
/// and driver, `super::blobs::entries_dir`): a new driver or build starts
/// [`WARM_BAD_FILE`] over.
fn warm_fingerprint() -> &'static str {
    static FP: OnceLock<String> = OnceLock::new();
    FP.get_or_init(|| {
        let mut h = blake3::Hasher::new();
        for source in larp_shader::sources() {
            h.update(source.as_bytes());
        }
        h.update(env!("CARGO_PKG_VERSION").as_bytes());
        if let Some(scope) = super::blobs::entries_dir() {
            h.update(scope.to_string_lossy().as_bytes());
        }
        h.finalize().to_hex()[..16].to_owned()
    })
}

fn bad_keys<R>(f: impl FnOnce(&mut HashSet<String>) -> R) -> R {
    let mut keys = BAD_KEYS.lock().unwrap_or_else(|e| e.into_inner());
    let keys = keys.get_or_insert_with(|| {
        super::blobs::dir()
            .and_then(|d| std::fs::read_to_string(d.join(WARM_BAD_FILE)).ok())
            .map(|listed| parse_bad_keys(&listed, warm_fingerprint()))
            .unwrap_or_default()
    });
    let out = f(keys);
    HAS_BAD_KEYS.store(!keys.is_empty(), Ordering::Release);
    out
}

/// Whether the driver's compiler crashed on `key` in two runs (or once in
/// this one): only with the guard on.
fn is_bad_key(key: &str) -> bool {
    static LOADED: OnceLock<()> = OnceLock::new();
    if !GUARD_ACTIVE.load(Ordering::Acquire) {
        return false;
    }
    LOADED.get_or_init(|| bad_keys(|_| {}));
    HAS_BAD_KEYS.load(Ordering::Acquire) && bad_keys(|keys| keys.contains(key))
}

/// Whether the workers run at normal priority while the title is held at
/// its menu ([`holding_input`]), and below normal only from then on.
/// `LARP_PIPELINE_HOLD_PRIORITY=normal|below`.
fn raise_in_hold() -> bool {
    static RAISE: OnceLock<bool> = OnceLock::new();
    *RAISE.get_or_init(|| parse_raise_in_hold(std::env::var("LARP_PIPELINE_HOLD_PRIORITY").ok().as_deref()))
}

fn parse_raise_in_hold(value: Option<&str>) -> bool {
    match value.map(|v| v.trim().to_ascii_lowercase()).as_deref() {
        Some("normal" | "1") => true,
        Some("below" | "below_normal" | "0") => false,
        _ => RAISE_IN_HOLD_DEFAULT,
    }
}

const RAISE_IN_HOLD_DEFAULT: bool = false;

/// Whether a worker runs at normal priority for the pipeline it makes next.
fn raised_now(holding: bool, raise_in_hold: bool) -> bool {
    holding && raise_in_hold
}

/// Workers a waiting thread can raise ([`boost_maker`]); any past these
/// keep their own priority throughout.
const BOOSTABLE: usize = 64;

/// Each worker's thread, duplicated with only the rights to set and read
/// its priority ([`register_worker`]); 0 before it starts or if that
/// failed. Never closed: a waiter may hold one it just read, and a closed
/// handle's value can be reused for another object; a thread that left
/// keeps a valid handle its priority calls fail on.
static WORKER_HANDLES: [AtomicUsize; BOOSTABLE] = [const { AtomicUsize::new(0) }; BOOSTABLE];

/// Boost state per worker in [`BOOSTED`]: unboosted, provisionally
/// checking ownership under [`PRIORITY_LOCKS`], or raised to normal priority.
/// Separating `BOOST_CHECKING` from `BOOST_RAISED` keeps `after_made`
/// lock-free when unboosted without letting a stale waiter's provisional
/// check make a live waiter (or `boost_on_pop`) skip raising on its
/// lock-free fast path.
const BOOST_NONE: u8 = 0;
const BOOST_CHECKING: u8 = 1;
const BOOST_RAISED: u8 = 2;

/// Workers raised to normal priority by a thread waiting for the pipeline
/// they make ([`boost_maker`]), until they set themselves back
/// ([`after_made`]). Set and cleared only under the worker's lock
/// ([`PRIORITY_LOCKS`]); read without it only to skip taking it.
static BOOSTED: [AtomicU8; BOOSTABLE] = [const { AtomicU8::new(BOOST_NONE) }; BOOSTABLE];

/// Taken around each change of worker `i`'s priority and of its mark in
/// [`BOOSTED`], by the worker and by the threads that raise it: every
/// priority call on one worker is ordered by it, so a worker never sets
/// itself back over a raise it has not seen, and a raise never lands after
/// the worker is done with the pipeline it was for. Not taken by a worker
/// whose priority stays as it knows it, nor by a waiter that finds it marked.
static PRIORITY_LOCKS: [Mutex<()>; BOOSTABLE] = [const { Mutex::new(()) }; BOOSTABLE];

/// Worker `i`'s id in [`Pending::maker`]: its index plus one.
fn worker_id(i: usize) -> u32 {
    u32::try_from(i + 1).unwrap_or(u32::MAX)
}

/// Sets the calling worker's own priority: normal, or below normal.
/// Whether it was set.
fn set_own_thread_priority(normal: bool) -> bool {
    use windows_sys::Win32::System::Threading::{
        GetCurrentThread, SetThreadPriority, THREAD_PRIORITY_BELOW_NORMAL, THREAD_PRIORITY_NORMAL,
    };
    let priority = if normal { THREAD_PRIORITY_NORMAL } else { THREAD_PRIORITY_BELOW_NORMAL };
    // SAFETY: a plain call on our own thread's pseudo handle.
    unsafe { SetThreadPriority(GetCurrentThread(), priority) != 0 }
}

/// Keeps worker `i`'s thread handle for [`boost_maker`] (on the worker's own thread).
fn register_worker(i: usize) {
    use windows_sys::Win32::Foundation::{DuplicateHandle, HANDLE};
    use windows_sys::Win32::System::Threading::{
        GetCurrentProcess, GetCurrentThread, THREAD_QUERY_LIMITED_INFORMATION, THREAD_SET_LIMITED_INFORMATION,
    };
    let Some(slot) = WORKER_HANDLES.get(i) else { return };
    let mut handle: HANDLE = std::ptr::null_mut();
    // SAFETY: duplicates this thread's pseudo handle into a real one, for
    // this process, with no options.
    let duplicated = unsafe {
        DuplicateHandle(
            GetCurrentProcess(),
            GetCurrentThread(),
            GetCurrentProcess(),
            &mut handle,
            THREAD_SET_LIMITED_INFORMATION | THREAD_QUERY_LIMITED_INFORMATION,
            0,
            0,
        )
    } != 0;
    if duplicated {
        slot.store(handle as usize, Ordering::Release);
    } else {
        tracing::debug!(worker = i, "host pipeline workers: no handle to raise one by, waits on it are not boosted");
    }
}

/// The worker a thread waiting for a pipeline raises: the one making it
/// (`maker`, its index plus one, [`Pending::maker`]), unless it is made or
/// past [`BOOSTABLE`].
fn boost_target(maker: u32, made: bool) -> Option<usize> {
    let i = usize::try_from(maker).ok()?.checked_sub(1)?;
    (!made && i < BOOSTABLE).then_some(i)
}

/// Raises a worker (`raise`) and marks it raised (`mark`), under its lock
/// (`lock`), if it is not marked yet and still makes the pipeline the raise
/// is for (`still_making`): whether it raised it. A `raise` that fails
/// (false) leaves it unmarked. Once at most, never retried: the worker
/// clears the mark and sets itself back only under the same lock
/// ([`after_made`], [`set_own_priority`]), so no raise lands unmarked after
/// it set itself back, and none outlasts the pipeline it was for.
///
/// `BOOST_CHECKING` is stored before `still_making` looks, as the worker
/// gives the pipeline up ([`Making`]) before it looks at the mark
/// ([`after_made`]), all sequentially consistent: either the worker sees
/// `!= BOOST_NONE` and waits for the lock to clear it, or `still_making`
/// sees the pipeline given up and the mark returns to `BOOST_NONE` with no
/// raise. Because the lock-free fast path only skips on `BOOST_RAISED`, a
/// stale waiter checking an already-finished pipeline never causes a
/// concurrent live waiter or `boost_on_pop` to skip raising.
fn raise_marked(
    lock: &Mutex<()>,
    mark: &AtomicU8,
    still_making: impl FnOnce() -> bool,
    raise: impl FnOnce() -> bool,
) -> bool {
    if mark.load(Ordering::Acquire) == BOOST_RAISED {
        return false;
    }
    let _held = lock.lock().unwrap_or_else(|e| e.into_inner());
    if mark.load(Ordering::Relaxed) == BOOST_RAISED {
        return false;
    }
    mark.store(BOOST_CHECKING, Ordering::SeqCst);
    if still_making() && raise() {
        mark.store(BOOST_RAISED, Ordering::SeqCst);
        return true;
    }
    mark.store(BOOST_NONE, Ordering::SeqCst);
    false
}

/// A worker's priority as it knows it (`raised`, [`raised_now`]) after a
/// pipeline: forgotten if a waiter raised it meanwhile (`mark`), so the
/// worker sets it again before its next pipeline. Waiters only raise; only
/// the worker lowers itself. Its lock (`lock`) is taken only when
/// `mark != BOOST_NONE`.
fn after_made(lock: &Mutex<()>, mark: &AtomicU8, raised: Option<bool>) -> Option<bool> {
    if mark.load(Ordering::SeqCst) == BOOST_NONE {
        return raised;
    }
    let _held = lock.lock().unwrap_or_else(|e| e.into_inner());
    if mark.swap(BOOST_NONE, Ordering::SeqCst) == BOOST_RAISED { None } else { raised }
}

/// Sets a worker's own priority (`set`, normal if true) to `want` for its
/// next pipeline, unless it has it already as it knows it (`raised`), or a
/// waiter raised it (`mark`): raised, it stays so until [`after_made`].
/// The priority it knows then. Under its lock (`lock`) only to change it,
/// so no waiter's raise falls between the look at the mark and the change.
fn set_own_priority(
    lock: &Mutex<()>,
    mark: &AtomicU8,
    raised: Option<bool>,
    want: bool,
    set: impl FnOnce(bool),
) -> Option<bool> {
    if raised == Some(want) {
        return raised;
    }
    let _held = lock.lock().unwrap_or_else(|e| e.into_inner());
    if mark.load(Ordering::Relaxed) == BOOST_RAISED {
        return raised;
    }
    set(want);
    Some(want)
}

/// Raises a worker that just took `p` ([`Queue::pop`]) itself (`raise`), if
/// a draw asked for `p` before ([`ready`] marks the ask before it queues it,
/// under the queue's lock): whether it did ([`raise_marked`]). A thread that
/// waits for `p` and looks at its maker later ([`boost_maker`]) finds it
/// marked and leaves it.
fn boost_on_pop(lock: &Mutex<()>, mark: &AtomicU8, p: &Pending, raise: impl FnOnce() -> bool) -> bool {
    p.asked.load(Ordering::Relaxed) != u64::MAX && raise_marked(lock, mark, || true, raise)
}

/// Raises the worker making `p` (`raise`, given its index), through its
/// lock and mark in `locks` and `marks` ([`raise_marked`]): whether it did.
/// Its maker is looked at again under the lock, so a worker that finished
/// `p` or gave it up to another meanwhile is left as it is.
fn boost_maker_in(p: &Pending, locks: &[Mutex<()>], marks: &[AtomicU8], raise: impl FnOnce(usize) -> bool) -> bool {
    let target = || boost_target(p.maker.load(Ordering::SeqCst), p.made.get().is_some());
    let Some(i) = target() else { return false };
    let (Some(lock), Some(mark)) = (locks.get(i), marks.get(i)) else { return false };
    raise_marked(lock, mark, || target() == Some(i), || raise(i))
}

/// Raises the worker making `p` to normal priority, for a thread that waits
/// for it: a below-normal worker is otherwise preempted by the title's own
/// threads while the title's render thread waits on it (priority
/// inversion). Once per worker until it sets itself back ([`after_made`]);
/// never one that is done with `p` ([`boost_maker_in`]).
fn boost_maker(p: &Pending) {
    // `LARP_THROTTLE_NV_COMPILER`: the driver threads that may be doing
    // this compile go back to normal priority too.
    super::drivercomp::waited();
    let raised = boost_maker_in(p, &PRIORITY_LOCKS, &BOOSTED, |i| {
        let handle = WORKER_HANDLES[i].load(Ordering::Acquire);
        // SAFETY: a handle of ours with the right to set the priority, never closed.
        handle != 0
            && unsafe {
                use windows_sys::Win32::System::Threading::{SetThreadPriority, THREAD_PRIORITY_NORMAL};
                SetThreadPriority(handle as windows_sys::Win32::Foundation::HANDLE, THREAD_PRIORITY_NORMAL) != 0
            }
    });
    if raised {
        BOOSTS.fetch_add(1, Ordering::Relaxed);
    }
}

/// Workers raised by a waiting thread ([`boost_maker`]), since the start.
static BOOSTS: AtomicU64 = AtomicU64::new(0);

/// Gives up a pipeline's maker (`slot`, [`Pending::maker`]) when the worker
/// whose id it holds (`id`, [`worker_id`]) is done with it, however
/// [`Pending::make`] ends. Left to another worker that took it since: one
/// released unasked ([`Pending::release_if_unasked`]) can be asked for,
/// queued and taken again before the worker that released it gets here.
struct Making<'a> {
    slot: &'a AtomicU32,
    id: u32,
}

impl<'a> Making<'a> {
    fn new(slot: &'a AtomicU32, id: u32) -> Self {
        Self { slot, id }
    }
}

impl Drop for Making<'_> {
    fn drop(&mut self) {
        // Sequentially consistent, before the worker looks at its mark
        // ([`raise_marked`]).
        let _ = self.slot.compare_exchange(self.id, 0, Ordering::SeqCst, Ordering::SeqCst);
    }
}

/// The workers' time since the start, in ns: waiting for a pipeline to
/// make, and making them (of which the translations' and the host's are
/// `TRANSLATION_NS` and the blobs' counts). Read by [`say_drained`].
static WORKER_NS: [AtomicU64; 2] = [const { AtomicU64::new(0) }; 2];

/// The most pipelines waiting at once since the workers last ran out.
static PEAK: AtomicU64 = AtomicU64::new(0);

/// The most pipelines waiting at once since the start: never reset, unlike
/// [`PEAK`] ([`say_drained`]); said when the hold ends ([`progress`]).
static HOLD_PEAK: AtomicU64 = AtomicU64::new(0);

/// The workers ran out of work: the "host pipelines: all made" line, after
/// a batch of 10 or more.
fn say_drained() {
    use super::blobs::{LOADED, MADE};
    if PEAK.swap(0, Ordering::Relaxed) >= 10 {
        let (from_blob, compiled) = super::blobs::in_play_counts();
        let (bulk_gated, bulk_gated_ms) = super::drivercomp::gate_waits(false);
        let (demanded_gated, demanded_gated_ms) = super::drivercomp::gate_waits(true);
        tracing::debug!(
            made = MADE.load(Ordering::Relaxed),
            loaded = LOADED.load(Ordering::Relaxed),
            made_by_title_threads = MADE_HERE.load(Ordering::Relaxed),
            created_in_play = from_blob.n + compiled.n,
            created_in_play_from_blob = from_blob.n,
            from_blob_driver_ms = format_args!("{:.1}", from_blob.total_ms),
            from_blob_longest_ms = format_args!("{:.1}", from_blob.longest_ms),
            created_in_play_compiled = compiled.n,
            compiled_driver_ms = format_args!("{:.1}", compiled.total_ms),
            compiled_longest_ms = format_args!("{:.1}", compiled.longest_ms),
            blocked_ms_total = format_args!("{:.3}", blocked_ms()),
            kept_for_draws = KEPT_FOR_DRAWS.load(Ordering::Relaxed),
            kept_preloaded = KEPT_PRELOADED.load(Ordering::Relaxed),
            preload_ram_skipped = PRELOAD_RAM_SKIPPED.load(Ordering::Relaxed),
            kept_hot = KEPT_HOT.load(Ordering::Relaxed),
            kept_bg = KEPT_BG.load(Ordering::Relaxed),
            kept_compute = KEPT_COMPUTE.load(Ordering::Relaxed),
            released_unasked = RELEASED.load(Ordering::Relaxed),
            not_made_blob_on_disk = super::blobs::PASSED_OVER.load(Ordering::Relaxed),
            compiler_crashes_caught = GUARD_CAUGHT.load(Ordering::Relaxed),
            not_made_compiler_crashed_before = SKIPPED_BAD.load(Ordering::Relaxed),
            created_graphics = CREATED[0].load(Ordering::Relaxed),
            created_compute = CREATED[1].load(Ordering::Relaxed),
            short_wait_episodes = SHORT[0].load(Ordering::Relaxed),
            short_wait_episode_ms = SHORT[1].load(Ordering::Relaxed),
            watchdog_feeds = FEEDS.load(Ordering::Relaxed),
            resident_gb = format_args!("{:.1}", crate::host::private_resident() as f64 / 1e9),
            workers_waiting_s = WORKER_NS[0].load(Ordering::Relaxed) / 1_000_000_000,
            workers_making_s = WORKER_NS[1].load(Ordering::Relaxed) / 1_000_000_000,
            translating_s = super::TRANSLATION_NS[0].load(Ordering::Relaxed) / 1_000_000_000,
            waiting_for_translations_s =
                super::TRANSLATION_NS[1].load(Ordering::Relaxed) / 1_000_000_000,
            bulk_waited_for_driver_slot = bulk_gated,
            bulk_waited_for_driver_slot_ms = bulk_gated_ms,
            demanded_waited_for_driver_slot = demanded_gated,
            demanded_waited_for_driver_slot_ms = demanded_gated_ms,
            "host pipelines: all made"
        );
    }
}

/// Breakable-glass alpha prepass pixel shader that faults inside AMD's
/// `amdxc64` shader compiler on RX 6000 (RDNA 2, stalling startup precompile)
/// and on RX 9060 XT / 9070 XT (RDNA 4). Skipped automatically on AMD GPUs
/// outside the RDNA 3 (RX 7000) allowlist unless `LARP_AMD_GLASS_PREPASS=1`.
const AMD_GLASS_PREPASS: &str = "cad3ecfdcdcf2a7d";

/// Whether the device is an RDNA 3 Radeon RX display id (vendor `0x1002`) for
/// which the breakable-glass prepass is safe. RDNA 2 (Navi 21-24) and RDNA 4
/// fault in `amdxc64` on `cad3ecfdcdcf2a7d`. The RX 7600M XT (`0x73F0`,
/// Navi 33) is an RDNA 3 exception inside the older Navi id range.
fn glass_safe_device(device: u32) -> bool {
    matches!(
        device,
        0x744C // Navi 31
        | 0x747E // Navi 32
        | 0x73F0 | 0x7480 | 0x7483 | 0x7499 | 0x749F // Navi 33
    )
}

/// Parses `LARP_LEAVE_OUT` hashes (with an optional `0x` prefix) and invalid entries.
fn parse_leave_out(value: Option<&str>) -> (Vec<String>, Vec<String>) {
    let mut hashes = Vec::new();
    let mut invalid = Vec::new();
    for raw in value.unwrap_or_default().split(',') {
        let token = raw.trim();
        if token.is_empty() {
            continue;
        }
        let hash = token
            .strip_prefix("0x")
            .or_else(|| token.strip_prefix("0X"))
            .unwrap_or(token)
            .to_ascii_lowercase();
        if hash.len() == 16 && hash.bytes().all(|b| b.is_ascii_hexdigit()) {
            if !hashes.contains(&hash) {
                hashes.push(hash);
            }
        } else {
            invalid.push(token.to_owned());
        }
    }
    (hashes, invalid)
}

/// Shader hashes whose pipelines are skipped via `LARP_LEAVE_OUT=<hash>[,...]`.
fn leave_out() -> &'static [String] {
    static HASHES: OnceLock<Vec<String>> = OnceLock::new();
    HASHES.get_or_init(|| {
        let value = std::env::var("LARP_LEAVE_OUT").ok();
        let (hashes, invalid) = parse_leave_out(value.as_deref());
        if !invalid.is_empty() {
            tracing::warn!(
                invalid = ?invalid,
                valid = hashes.len(),
                "LARP_LEAVE_OUT ignored invalid shader hash entries"
            );
        }
        hashes
    })
}

/// `amdxc64.dll+0xd5ae70` (`write 0x2000000c`, reserved/never committed) shader
/// hashes confirmed deterministically faulting on RDNA 2 (RX 6700 XT / 6750 XT
/// / 6800 XT, issue #14) even under single-threaded compilation (`cap = 1`).
/// Skipped automatically on native Windows AMD outside the RDNA 3 allowlist
/// unless `LARP_AMD_GLASS_PREPASS=1`.
const AMD_RDNA2_FAULTING_SHADERS: &[&str] = &[
    "7f05ddab771799a9",
    "05ba183058112919",
    "46539424133f9b74",
    "0aed4662a44cdf61",
    "49f2638c5dde0b23",
    "f8858586452e1ae7",
    "98b28a028bb1ab2a",
    "706c4f9cb0f4cbfd",
    // Additional deterministic amdxc64.dll+0xd5ae70 faults from issue #14 v2.0.2 log (RX 6700 XT).
    "2007e47e566d5ca3",
    "72ffc690df101ebb",
    "365a74ae25a02341",
    "f606667fe7c6b893",
    "228e926c4faac818",
];

/// Explosion mesh shader that triggers AMD Windows driver TDR (`0x887A0005` /
/// `0x887A0006`) on RDNA 3/4 GPUs (ported from larp-more-better v0.8.1).
/// Skipped on native Windows AMD unless `LARP_AMD_LEAVE_OUT=off`.
const AMD_EXPLOSION_MESH: &str = "06a8af4c912176a2";

fn amd_explosion_mesh_left_out(shaders: &[Arc<Shader>]) -> bool {
    static OFF: OnceLock<bool> = OnceLock::new();
    if *OFF.get_or_init(|| {
        matches!(
            std::env::var("LARP_AMD_LEAVE_OUT")
                .ok()
                .as_deref()
                .map(|s| s.trim().to_ascii_lowercase())
                .as_deref(),
            Some("0" | "off" | "none" | "false" | "no")
        )
    }) {
        return false;
    }
    if crate::host::on_wine() || !crate::host::host().is_some_and(|h| h.is_amd()) {
        return false;
    }
    shaders.iter().any(|s| s.hash.eq_ignore_ascii_case(AMD_EXPLOSION_MESH))
}

fn amd_glass_left_out(shaders: &[Arc<Shader>]) -> bool {
    static KEEP: OnceLock<bool> = OnceLock::new();
    if *KEEP.get_or_init(|| std::env::var_os("LARP_AMD_GLASS_PREPASS").is_some_and(|v| v == "1")) {
        return false;
    }
    let matches_amd_bad = shaders.iter().any(|s| {
        s.hash.eq_ignore_ascii_case(AMD_GLASS_PREPASS)
            || AMD_RDNA2_FAULTING_SHADERS
                .iter()
                .any(|h| s.hash.eq_ignore_ascii_case(h))
    });
    if !matches_amd_bad {
        return false;
    }
    let Some(host) = crate::host::host() else {
        return false;
    };
    if !host.is_amd() {
        return false;
    }
    !glass_safe_device(host.device_id())
}

fn left_out(shaders: &[Arc<Shader>]) -> Option<&'static str> {
    if !leave_out().is_empty() && shaders.iter().any(|s| leave_out().contains(&s.hash)) {
        return Some("named in LARP_LEAVE_OUT");
    }
    if amd_glass_left_out(shaders) {
        return Some("AMD amdxc64 breakable-glass prepass crash workaround (LARP_AMD_GLASS_PREPASS=1 keeps it)");
    }
    if amd_explosion_mesh_left_out(shaders) {
        return Some("AMD Windows RDNA 3/4 explosion mesh TDR workaround (LARP_AMD_LEAVE_OUT=off keeps it)");
    }
    None
}

/// `LARP_PRELOAD=1` (off unless set): the run makes every pipeline the
/// list of earlier runs names (startup admission defers none of them,
/// [`startup_admits`]), then leaves before any input once the list, the
/// warm manifest and the blobs are on disk; the next start finds them all
/// and its hold at the menu is short. `LARP_PRELOAD_FLUSH_S` (default 120):
/// how long it waits at most for the blob writer to acknowledge a
/// checkpoint behind every blob it was handed. It leaves with 0 only when
/// it was acknowledged with nothing left, nothing failed and nothing
/// deferred; otherwise it says what is missing and leaves with
/// [`PRELOAD_PARTIAL`] or [`PRELOAD_FAILED`], so a launcher's
/// "Prepare Shaders" does not report a cache it did not finish.
fn preload_done(made: u64, elapsed: Duration) {
    let limit = Duration::from_secs(flush_limit_s(std::env::var("LARP_PRELOAD_FLUSH_S").ok().as_deref()));
    let began = Instant::now();
    let checkpoint = super::blobs::checkpoint_acknowledged(limit);
    let deferred = DEFERRED.load(Ordering::Relaxed);
    let guard_faults = GUARD_CAUGHT.load(Ordering::Relaxed);
    let outcome = preload_outcome(&checkpoint, deferred, guard_faults);
    let waited_ms = began.elapsed().as_millis() as u64;
    match outcome {
        PreloadOutcome::Complete => tracing::info!(
            made,
            blobs_written = checkpoint.written,
            waited_ms,
            "pipelines: preload done, every blob acknowledged on disk, leaving"
        ),
        PreloadOutcome::Partial | PreloadOutcome::Failed => tracing::error!(
            ?outcome,
            made,
            acknowledged = checkpoint.acknowledged,
            list_and_manifest_saved = checkpoint.saved,
            blobs_written = checkpoint.written,
            blobs_not_written = checkpoint.queued,
            blob_writes_failed = checkpoint.write_failed,
            guard_faults,
            deferred,
            waited_ms,
            limit_s = limit.as_secs(),
            "pipelines: preload NOT complete, check compiler faults and blob writer status"
        ),
    }
    if should_play_ready_chime(made, elapsed, true) {
        play_ready_chime(true);
    }
    larp_core::logging::flush();
    std::process::exit(preload_exit_code(outcome));
}

fn compile_sound_enabled_for(raw: Option<&str>) -> bool {
    !matches!(
        raw.unwrap_or_default().trim().to_ascii_lowercase().as_str(),
        "0" | "off" | "false" | "no"
    )
}

fn should_play_ready_chime(made: u64, elapsed: Duration, preload: bool) -> bool {
    preload || (made > 0 && elapsed >= Duration::from_secs(5))
}

/// Synthesizes a soft two-note ascending chime (E5 -> B5) as an in-memory
/// 16-bit mono 22050 Hz PCM WAV so compilation completion can alert the user
/// without shipping external audio assets.
fn build_ready_chime_wav() -> Vec<u8> {
    const SAMPLE_RATE: u32 = 22_050;
    const TOTAL_SAMPLES: usize = 14_332; // ~0.65 s
    const DATA_BYTES: u32 = (TOTAL_SAMPLES * 2) as u32;
    let mut out = Vec::with_capacity(44 + DATA_BYTES as usize);
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&(36 + DATA_BYTES).to_le_bytes());
    out.extend_from_slice(b"WAVEfmt ");
    out.extend_from_slice(&16u32.to_le_bytes()); // PCM chunk size
    out.extend_from_slice(&1u16.to_le_bytes()); // PCM format
    out.extend_from_slice(&1u16.to_le_bytes()); // mono
    out.extend_from_slice(&SAMPLE_RATE.to_le_bytes());
    out.extend_from_slice(&(SAMPLE_RATE * 2).to_le_bytes()); // byte rate
    out.extend_from_slice(&2u16.to_le_bytes()); // block align
    out.extend_from_slice(&16u16.to_le_bytes()); // bits per sample
    out.extend_from_slice(b"data");
    out.extend_from_slice(&DATA_BYTES.to_le_bytes());

    let tau = std::f32::consts::TAU;
    let note = |t: f32, freq: f32, decay: f32| -> f32 {
        if t < 0.0 {
            return 0.0;
        }
        let attack = (t / 0.008).min(1.0);
        let env = attack * (-t * decay).exp();
        let wave = (tau * freq * t).sin() + 0.18 * (tau * freq * 2.0 * t).sin();
        env * wave
    };

    for i in 0..TOTAL_SAMPLES {
        let t = i as f32 / SAMPLE_RATE as f32;
        let sample = note(t, 659.25, 9.0) + note(t - 0.13, 987.77, 7.5);
        let pcm = (sample * 0.22 * i16::MAX as f32).clamp(i16::MIN as f32, i16::MAX as f32) as i16;
        out.extend_from_slice(&pcm.to_le_bytes());
    }
    out
}

fn play_ready_chime(sync: bool) {
    if !compile_sound_enabled_for(std::env::var("LARP_COMPILE_SOUND").ok().as_deref()) {
        return;
    }
    #[cfg(windows)]
    {
        let play = || {
            use windows_sys::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryA};
            const SND_SYNC: u32 = 0x0000;
            const SND_MEMORY: u32 = 0x0004;
            const SND_NODEFAULT: u32 = 0x0002;
            type PlaySoundWFn = unsafe extern "system" fn(*const u16, isize, u32) -> i32;
            let wav = build_ready_chime_wav();
            unsafe {
                let hmod = LoadLibraryA(b"winmm.dll\0".as_ptr());
                if hmod.is_null() {
                    return;
                }
                let Some(proc) = GetProcAddress(hmod, b"PlaySoundW\0".as_ptr()) else {
                    return;
                };
                let play_sound_w: PlaySoundWFn = std::mem::transmute(proc);
                let _ = play_sound_w(wav.as_ptr().cast(), 0, SND_MEMORY | SND_NODEFAULT | SND_SYNC);
            }
        };
        if sync {
            play();
        } else {
            let _ = std::thread::Builder::new().name("larp-ready-chime".into()).spawn(play);
        }
    }
    #[cfg(not(windows))]
    let _ = sync;
}

/// How a preload run ended ([`preload_outcome`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum PreloadOutcome {
    /// Every blob and the list are on disk.
    Complete,
    /// Nothing failed, but the writer did not answer in time, blobs are
    /// still with it, or pipelines were deferred rather than made.
    Partial,
    /// The compiler crashed or a blob, list or warm manifest write failed.
    Failed,
}

/// A preload run's exit code when it is not complete.
const PRELOAD_PARTIAL: i32 = 3;
const PRELOAD_FAILED: i32 = 2;

fn preload_outcome(checkpoint: &super::blobs::Checkpointed, deferred: u64, guard_faults: u64) -> PreloadOutcome {
    if guard_faults > 0 || checkpoint.write_failed > 0 || (checkpoint.acknowledged && !checkpoint.saved) {
        PreloadOutcome::Failed
    } else if !checkpoint.acknowledged || checkpoint.queued > 0 || deferred > 0 {
        PreloadOutcome::Partial
    } else {
        PreloadOutcome::Complete
    }
}

fn preload_exit_code(outcome: PreloadOutcome) -> i32 {
    match outcome {
        PreloadOutcome::Complete => 0,
        PreloadOutcome::Partial => PRELOAD_PARTIAL,
        PreloadOutcome::Failed => PRELOAD_FAILED,
    }
}

const PRELOAD_FLUSH_S: u64 = 120;

/// Whether `LARP_PRELOAD`'s value asks for a preload run, which leaves
/// before any input: only `1` (or `on`, `true`, `yes`), case and
/// surrounding whitespace ignored. Anything else, empty and `0 ` (cmd
/// keeps the space in `set LARP_PRELOAD=0 && ...`) among them, is a
/// normal run.
fn preload_asked(value: Option<&str>) -> bool {
    value.is_some_and(|v| matches!(v.trim().to_ascii_lowercase().as_str(), "1" | "on" | "true" | "yes"))
}

/// `LARP_PRELOAD_FLUSH_S`'s value in seconds, [`PRELOAD_FLUSH_S`] when unset or not a number.
fn flush_limit_s(value: Option<&str>) -> u64 {
    value.and_then(|s| s.trim().parse().ok()).unwrap_or(PRELOAD_FLUSH_S)
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_cold_driver_makes_only_the_opted_in_pipelines() {
        use super::{ColdDriver, parse_cold_driver, warms_driver_for};
        // Off is the default; `drawn` and `all` are explicit opt-ins.
        assert_eq!(parse_cold_driver(None), ColdDriver::Off);
        assert_eq!(parse_cold_driver(Some("")), ColdDriver::Off);
        assert_eq!(parse_cold_driver(Some(" OFF ")), ColdDriver::Off);
        assert_eq!(parse_cold_driver(Some("0")), ColdDriver::Off);
        assert_eq!(parse_cold_driver(Some("all")), ColdDriver::All);
        assert_eq!(parse_cold_driver(Some(" drawn ")), ColdDriver::Drawn);
        assert_eq!(parse_cold_driver(Some("used")), ColdDriver::Drawn);
        // Drawn: only one drawn before, only while the cache may be cold.
        assert!(warms_driver_for(ColdDriver::Drawn, false, true, || true));
        assert!(!warms_driver_for(ColdDriver::Drawn, false, true, || false));
        assert!(!warms_driver_for(ColdDriver::Drawn, false, false, || true));
        // Never a compute pipeline (made at the start anyway), never with off.
        assert!(!warms_driver_for(ColdDriver::Drawn, true, true, || true));
        assert!(!warms_driver_for(ColdDriver::Off, false, true, || true));
        // All: every graphics one, drawn or not, the list not even read.
        assert!(warms_driver_for(ColdDriver::All, false, true, || panic!("not read")));
        assert!(!warms_driver_for(ColdDriver::All, false, false, || true));
    }

    use super::*;

    #[test]
    fn glass_prepass_defaults_to_known_rdna3_devices_only() {
        for id in [0x73F0, 0x744C, 0x747E, 0x7480, 0x7483, 0x7499, 0x749F] {
            assert!(glass_safe_device(id), "{id:#06x}");
        }
        // Unset, APU, RDNA 1, RDNA 2 (RX 6000), USB, Instinct, unknown, RX 9070 and RX 9060.
        for id in [0, 0x164E, 0x731F, 0x73A4, 0x73BF, 0x73DF, 0x73EF, 0x7408, 0x743F, 0x74A1, 0x74FF, 0x7550, 0x7590] {
            assert!(!glass_safe_device(id), "{id:#06x}");
        }
    }

    #[test]
    fn the_world_load_marks_at_most_its_cap_and_none_when_commit_is_low() {
        assert!(world_load_may_mark(0, false));
        assert!(world_load_may_mark(WORLD_LOAD_MAX - 1, false));
        assert!(!world_load_may_mark(WORLD_LOAD_MAX, false));
        assert!(!world_load_may_mark(0, true));
    }

    #[test]
    fn a_warmed_pipeline_is_queued_again_only_for_the_world_load() {
        assert!(!queue_skips_warmed(false, false));
        assert!(!queue_skips_warmed(false, true));
        assert!(queue_skips_warmed(true, false));
        assert!(!queue_skips_warmed(true, true));
    }

    #[test]
    fn startup_admission_is_all_by_default_and_defers_unseen_under_selective() {
        // `all` is the default (unset, empty, `default`, or an unrecognized
        // value); `selective` opts into deferring unseen ordinary pipelines.
        assert_eq!(parse_warm_mode(None), WarmMode::All);
        assert_eq!(parse_warm_mode(Some("")), WarmMode::All);
        assert_eq!(parse_warm_mode(Some(" default ")), WarmMode::All);
        assert_eq!(parse_warm_mode(Some("bogus")), WarmMode::All);
        assert_eq!(parse_warm_mode(Some("all")), WarmMode::All);
        assert_eq!(parse_warm_mode(Some(" ALL ")), WarmMode::All);
        assert_eq!(parse_warm_mode(Some(" full ")), WarmMode::All);
        assert_eq!(parse_warm_mode(Some("everything")), WarmMode::All);
        assert_eq!(parse_warm_mode(Some(" Selective ")), WarmMode::Selective);
        assert_eq!(parse_warm_mode(Some(" used ")), WarmMode::Selective);
        assert_eq!(parse_warm_mode(Some("drawn")), WarmMode::Selective);

        use WarmMode::{All, Selective};
        let unseen = [pending("vertex", "v0"), pending("pixel", "p0"), pending("mesh", "m0"), pending("amplification", "a0")];
        let base = pending("vertex", "v1");
        let quad = Arc::new(Pending::quad_of(&base));

        // Broad cold catalog admission: with `all`, every unseen ordinary
        // graphics, mesh and quad pipeline is queued at startup, not deferred.
        for p in unseen.iter().chain([&quad]) {
            assert!(startup_admits_in(All, false, false, false, p), "{}", p.key());
        }
        // A preload run and resident mode admit all whatever the mode.
        for p in unseen.iter().chain([&quad]) {
            assert!(startup_admits_in(Selective, false, false, true, p));
            assert!(startup_admits_in(Selective, false, true, false, p));
            // In play every creation is queued.
            assert!(startup_admits_in(Selective, true, false, false, p));
        }

        // `selective`: compute and a lasting bake pixel shader are admitted.
        assert!(startup_admits_in(Selective, false, false, false, &pending("compute", "c0")));
        let bake = shader("pixel", crate::draw::BAKE_PIXEL_SHADERS[0]);
        assert!(startup_admits_in(Selective, false, false, false, &Pending::new(vec![bake], None)));
        // An unseen ordinary graphics or mesh pipeline is deferred, and so
        // is a quad mask variant no draw asked for (the quads list is empty
        // with no blobs directory in tests).
        for p in unseen.iter().chain([&quad]) {
            assert!(!startup_admits_in(Selective, false, false, false, p), "{}", p.key());
        }
    }

    #[test]
    fn unseen_catalog_entries_are_queued_and_counted_apart_from_deferred() {
        // Queued only when admitted, makeable and not warmed-and-released.
        assert_eq!(admission_of(false, false, true, || true), Admission::Queued);
        assert_eq!(admission_of(false, false, true, || false), Admission::Deferred);
        // Warmed from its blob: its first draw makes it; admission is not asked.
        assert_eq!(admission_of(true, false, true, || panic!("not asked")), Admission::NotQueued);
        // Unless kept for the world's load.
        assert_eq!(admission_of(true, true, true, || true), Admission::Queued);
        // No makeable shader: never queued, admission not asked.
        assert_eq!(admission_of(false, false, false, || panic!("not asked")), Admission::NotQueued);

        // A catalog of 88,555 with 5,531 known (drawn/hot/compute) entries:
        // `selective` queues only the known ones and says the rest are
        // deferred (v1.6 logged `queued=88555`); `all` queues every one.
        let tally = |mode: WarmMode| {
            let mut t = Tally::default();
            for i in 0..88_555u64 {
                let known = i < 5_531;
                t.add(admission_of(false, false, true, || mode == WarmMode::All || known));
            }
            t
        };
        let selective = tally(WarmMode::Selective);
        assert_eq!(selective, Tally { queued: 5_531, deferred: 83_024, not_queued: 0 });
        assert_eq!(selective.total(), 88_555);
        assert_eq!(tally(WarmMode::All), Tally { queued: 88_555, deferred: 0, not_queued: 0 });
        let mut mixed = Tally::default();
        for a in [Admission::Queued, Admission::Deferred, Admission::NotQueued, Admission::Queued] {
            mixed.add(a);
        }
        assert_eq!(mixed, Tally { queued: 2, deferred: 1, not_queued: 1 });
        assert_eq!(mixed.total(), 4);
    }

    #[test]
    fn a_warm_start_passes_over_queued_entries_with_a_validated_blob() {
        use super::super::manifest::{Mode, Warm, warm_decision};
        // Queued at startup under `all` and asked by no draw: made for its
        // blob only.
        let p = pending("pixel", "catalog entry");
        assert_eq!(admission_of(false, false, true, || startup_admits_in(WarmMode::All, false, false, false, &p)), Admission::Queued);
        let warming = p.needs_blob_only(false);
        assert!(warming);
        // Warm: the manifest names it and its blob is on disk, so it is
        // passed over undescribed.
        assert_eq!(warm_decision(Mode::On, warming, true, true), Warm::Skip);
        // Cold or incomplete (no manifest entry, or its blob is gone): it is
        // described and compiled to its blob now, not at its first draw.
        assert_eq!(warm_decision(Mode::On, warming, false, false), Warm::Normal);
        assert_eq!(warm_decision(Mode::On, warming, true, false), Warm::Normal);
        // Kept resident (drawn, hot, quad, world load): always made.
        assert_eq!(warm_decision(Mode::On, p.needs_blob_only(true), true, true), Warm::Normal);
        // Passed over and released: it stands as not queued, and a second
        // creation leaves it to its first draw (made from its blob).
        assert!(p.release_if_unasked(false));
        assert_eq!(admission_of(p.warmed.load(Ordering::Relaxed), false, true, || true), Admission::NotQueued);
    }

    #[test]
    fn world_load_window_needs_the_detour_and_closes() {
        let ended = 10_000;
        // Open: detour placed, hold over, phases not built, within the window.
        assert!(in_world_load(true, false, false, ended, ended + 5_000));
        // No detour (no hook for this build, or not placed): never opens.
        assert!(!in_world_load(false, false, false, ended, ended + 5_000));
        // Still at the menu's hold, or the hold never ended.
        assert!(!in_world_load(true, true, false, ended, ended + 5_000));
        assert!(!in_world_load(true, false, false, 0, 5_000));
        // The render phases are built: closed.
        assert!(!in_world_load(true, false, true, ended, ended + 5_000));
        // Past the time limit: closed.
        assert!(in_world_load(true, false, false, ended, ended + WORLD_LOAD_WINDOW_MS - 1));
        assert!(!in_world_load(true, false, false, ended, ended + WORLD_LOAD_WINDOW_MS));
    }

    #[test]
    fn keep_world_load_is_off_unless_one() {
        assert!(!parse_keep_world_load(None));
        assert!(parse_keep_world_load(Some("1")));
        assert!(parse_keep_world_load(Some(" 1 ")));
        assert!(!parse_keep_world_load(Some("")));
        assert!(!parse_keep_world_load(Some("junk")));
        assert!(!parse_keep_world_load(Some("0")));
        assert!(!parse_keep_world_load(Some(" 0 ")));
    }

    #[test]
    fn commit_headroom_saturates_at_zero() {
        let commit = SystemCommit { used: 60 << 30, limit: 64 << 30 };
        assert_eq!(commit.headroom(), 4 << 30);
        let over_limit = SystemCommit { used: 65 << 30, ..commit };
        assert_eq!(over_limit.headroom(), 0);
    }

    #[test]
    fn the_optional_retention_guard_uses_hysteresis_and_recovers() {
        const GIB: u64 = 1 << 30;
        // Trips below 4 GiB of commit or physical RAM.
        assert!(!optional_retention_low(4 * GIB, 4 * GIB));
        assert!(optional_retention_low((4 * GIB) - 1, 8 * GIB));
        assert!(optional_retention_low(8 * GIB, (4 * GIB) - 1));
        assert!(!next_optional_retention_low(false, 4 * GIB, 4 * GIB));
        assert!(next_optional_retention_low(false, 3 * GIB, 8 * GIB));
        assert!(next_optional_retention_low(false, 8 * GIB, 3 * GIB));
        // Stays low between 4 GiB and 6 GiB, then recovers only once both
        // reach 6 GiB.
        assert!(next_optional_retention_low(true, 4 * GIB, 8 * GIB));
        assert!(next_optional_retention_low(true, 5 * GIB, 5 * GIB));
        assert!(next_optional_retention_low(true, 6 * GIB, 5 * GIB));
        assert!(!next_optional_retention_low(true, 6 * GIB, 6 * GIB));
        assert!(!next_optional_retention_low(true, 7 * GIB, 6 * GIB));
    }

    #[test]
    fn only_disk_warmed_unasked_pipelines_become_eligible_for_recreation() {
        let base = Arc::new(Pending::new(Vec::new(), None));
        let quad = Pending::quad_of(&base);
        for pipeline in [&*base, &quad] {
            pipeline.queue_state.store(MAKING, Ordering::Relaxed);
            assert!(!pipeline.release_if_unasked(true));
            assert!(!pipeline.warmed.load(Ordering::Relaxed));
            assert_eq!(pipeline.queue_state.load(Ordering::Relaxed), MAKING);

            pipeline.asked.store(0, Ordering::Relaxed);
            assert!(!pipeline.release_if_unasked(false));
            assert_eq!(pipeline.queue_state.load(Ordering::Relaxed), MAKING);

            pipeline.asked.store(u64::MAX, Ordering::Relaxed);
            assert!(pipeline.release_if_unasked(false));
            assert!(pipeline.warmed.load(Ordering::Relaxed));
            assert_eq!(pipeline.queue_state.load(Ordering::Relaxed), NOT_QUEUED);
        }
    }

    #[test]
    fn preload_runs_only_when_asked_for() {
        assert!(!preload_asked(None));
        // `set LARP_PRELOAD=0 && larp ...` in cmd keeps the space before `&&`.
        for off in ["0", "0 ", " 0", "", " ", "off", "OFF", "false", "no"] {
            assert!(!preload_asked(Some(off)), "{off:?}");
        }
        for on in ["1", " 1 ", "on", "True", "yes"] {
            assert!(preload_asked(Some(on)), "{on:?}");
        }
    }

    #[test]
    fn flush_limit_reads_a_padded_number() {
        assert_eq!(flush_limit_s(None), PRELOAD_FLUSH_S);
        assert_eq!(flush_limit_s(Some("30")), 30);
        assert_eq!(flush_limit_s(Some("30 ")), 30);
        assert_eq!(flush_limit_s(Some("soon")), PRELOAD_FLUSH_S);
    }

    #[test]
    fn pipelines_are_waited_for_unless_turned_off() {
        for on in [None, Some(""), Some("1"), Some("on"), Some("yes"), Some("other")] {
            assert!(parse_wait_pipelines(on), "{on:?}");
        }
        for off in ["0", "off", "FALSE", " no "] {
            assert!(!parse_wait_pipelines(Some(off)), "{off:?}");
        }
    }

    /// A pipeline a "worker" holds for longer than the old 500 ms frame
    /// budget is waited for in full, and nothing is dropped: graphics,
    /// compute and the quad mask variant alike.
    #[test]
    fn a_draw_waits_unbounded_for_its_pipeline_and_drops_nothing() {
        const MAKE: Duration = Duration::from_millis(700);
        let base = pending("pixel", "waited base");
        let quad = Arc::new(Pending::quad_of(&base));
        let compute = pending("compute", "waited compute");
        let _ = take_window_waits();
        for p in [pending("pixel", "waited graphics"), compute, quad] {
            p.queue_state.store(MAKING, Ordering::Relaxed);
            let maker = p.clone();
            let worker = std::thread::spawn(move || {
                std::thread::sleep(MAKE);
                let _ = maker.made.set(None);
                let (lock, done) = &DONE;
                let _held = lock.lock().unwrap_or_else(|e| e.into_inner());
                done.notify_all();
            });
            let asked = Instant::now();
            assert!(ready_with(&p, true).is_none(), "it could not be made");
            assert!(p.made.get().is_some(), "returned before it was made");
            assert!(asked.elapsed() >= MAKE - Duration::from_millis(100));
            worker.join().unwrap();
        }
        let waits = take_window_waits();
        assert_eq!(waits.dropped, 0);
        assert!(waits.waits >= 3);
    }

    #[test]
    fn parse_quad_prewarm_is_on_only_for_one() {
        assert!(!parse_quad_prewarm(None));
        assert!(!parse_quad_prewarm(Some("")));
        assert!(!parse_quad_prewarm(Some("0")));
        assert!(!parse_quad_prewarm(Some("true")));
        assert!(!parse_quad_prewarm(Some("11")));
        assert!(parse_quad_prewarm(Some("1")));
        assert!(parse_quad_prewarm(Some(" 1 ")));
    }

    #[test]
    fn default_workers_are_capped_by_memory_and_never_exceed_the_processors_share() {
        // The base cap from installed RAM (a PC sold with n GiB reports
        // n - 1; 32 GiB caps at 8 so background apps do not exhaust it, #239).
        assert_eq!(memory_cap(Some(31)), 8);
        assert_eq!(memory_cap(Some(32)), 8);
        assert_eq!(memory_cap(Some(15)), 4);
        assert_eq!(memory_cap(Some(23)), 6);
        assert_eq!(memory_cap(Some(63)), 16);
        assert_eq!(memory_cap(Some(127)), 24);
        assert_eq!(memory_cap(None), 8);
        // Logical processors minus 2 (aggressive, keeps 2 cores free), never
        // past the cap, never below 2.
        assert_eq!(default_workers_for(12, 8), 8);
        assert_eq!(default_workers_for(12, 4), 4);
        assert_eq!(default_workers_for(12, 6), 6);
        assert_eq!(default_workers_for(12, 12), 10);
        assert_eq!(default_workers_for(12, 24), 10);
        assert_eq!(default_workers_for(32, 16), 16);
        assert_eq!(default_workers_for(32, 24), 24);
        assert_eq!(default_workers_for(64, 24), 24);
        assert_eq!(default_workers_for(1, 24), 2);
        assert_eq!(default_workers_for(4, 24), 2);
    }

    #[test]
    fn the_startup_cap_raises_with_headroom_and_leaves_the_base_cap_elsewhere() {
        let gib = |n: u64| (n << 30, n << 30);
        // No headroom (or total RAM) read: the base cap stands.
        assert_eq!(startup_memory_cap(12, Some(31), None), 8);
        assert_eq!(startup_memory_cap(12, None, Some(gib(16))), 8);
        // 32 GiB reported with free RAM and commit raises to 12.
        assert_eq!(startup_memory_cap(12, Some(31), Some(gib(8))), 12);
        assert_eq!(startup_memory_cap(24, Some(31), Some(gib(8))), 12);
        // 16+ logical cores with comfortable commit headroom raise to logical - 2 (min 14, max 32).
        assert_eq!(startup_memory_cap(16, Some(31), Some(gib(16))), 14);
        assert_eq!(startup_memory_cap(20, Some(31), Some((16 << 30, 8 << 30))), 18);
        // Short of the commit/phys floors no raise.
        assert_eq!(startup_memory_cap(20, Some(31), Some(gib(7))), 8);
        assert_eq!(startup_memory_cap(20, Some(31), Some((7 << 30, 8 << 30))), 8);
        assert_eq!(startup_memory_cap(20, Some(31), Some((8 << 30, 7 << 30))), 8);
        // 24 GiB reported (base 6) raises to 8 with healthy headroom.
        assert_eq!(startup_memory_cap(20, Some(23), Some(gib(16))), 8);
        assert_eq!(startup_memory_cap(8, Some(23), Some(gib(16))), 8);
        assert_eq!(startup_memory_cap(7, Some(23), Some(gib(16))), 6);
        assert_eq!(startup_memory_cap(20, Some(23), Some(gib(7))), 6);
        assert_eq!(startup_memory_cap(20, Some(23), Some((9 << 30, 9 << 30))), 6);
        // 16 GiB reported (base 4) raises to 6 with healthy headroom.
        assert_eq!(startup_memory_cap(12, Some(15), Some(gib(8))), 6);
        assert_eq!(startup_memory_cap(8, Some(15), Some(gib(8))), 6);
        assert_eq!(startup_memory_cap(7, Some(15), Some(gib(8))), 4);
        assert_eq!(startup_memory_cap(12, Some(15), Some(gib(5))), 4);
        // A 64 GiB / 20-thread PC raises to logical - 2 (18).
        assert_eq!(startup_memory_cap(20, Some(63), Some(gib(16))), 18);
    }

    #[test]
    fn the_writer_backlog_limit_is_larger_on_bigger_pcs() {
        assert_eq!(writer_backlog_limit_for(Some(15)), 256 << 20);
        assert_eq!(writer_backlog_limit_for(Some(16)), 256 << 20);
        assert_eq!(writer_backlog_limit_for(Some(17)), 512 << 20);
        assert_eq!(writer_backlog_limit_for(Some(32)), 512 << 20);
        assert_eq!(writer_backlog_limit_for(None), 512 << 20);
    }

    fn pending(stage: &'static str, name: &str) -> Arc<Pending> {
        let shader = Arc::new(Shader {
            stage,
            hash: name.to_owned(),
            container: Default::default(),
            translated: OnceLock::new(),
            quad: OnceLock::new(),
            cull: false,
            shadow: false,
        });
        Arc::new(Pending::new(vec![shader], None))
    }

    fn drained(queue: &mut Queue) -> Vec<String> {
        std::iter::from_fn(|| queue.pop(0)).map(|p| p.shaders[0].hash.clone()).collect()
    }

    #[test]
    fn queue_makes_asked_first_then_compute_then_graphics() {
        let mut queue = Queue::new();
        let [v1, c1, v2, c2] =
            [pending("vertex", "v1"), pending("compute", "c1"), pending("vertex", "v2"), pending("compute", "c2")];
        for p in [&v1, &c1, &v2, &c2] {
            assert_eq!(queue.push(p, QUEUED), Some(true));
        }
        // Queued again changes nothing; asked for, it goes ahead of all.
        assert_eq!(queue.push(&v1, QUEUED), None);
        assert_eq!(queue.push(&v2, REQUESTED), Some(false));
        assert_eq!(drained(&mut queue), ["v2", "c1", "c2", "v1"]);
        assert_eq!(v1.queue_state.load(Ordering::Relaxed), MAKING);
    }

    #[test]
    fn hot_pipelines_prewarm_in_cost_order_ahead_of_drawn_and_queued() {
        let mut queue = Queue::new();
        let hot_expensive = pending("mesh", "hot_expensive");
        hot_expensive.mark_preload_hot();
        let hot_cheap = pending("mesh", "hot_cheap");
        hot_cheap.mark_preload_hot();
        let drawn = pending("vertex", "drawn");
        drawn.mark_preload_drawn();
        let plain = pending("vertex", "plain");
        // `listed` queues the hot set most expensive first; the hot lane pops
        // ahead of the drawn lane and the plain queued lane.
        for p in [&hot_expensive, &hot_cheap, &drawn, &plain] {
            assert_eq!(queue.push(p, QUEUED), Some(true));
        }
        assert_eq!(drained(&mut queue), ["hot_expensive", "hot_cheap", "drawn", "plain"]);
        // A compute pipeline is never marked hot.
        let compute = pending("compute", "c");
        compute.mark_preload_hot();
        assert_eq!(compute.preload_tier(), TIER_NONE);
    }

    #[test]
    fn hot_pipelines_are_kept_only_if_expensive_when_commit_is_low() {
        // With commit headroom, every hot pipeline is kept.
        assert!(keep_hot_cost(0, false));
        assert!(keep_hot_cost(HOT_KEEP_UNDER_PRESSURE_MS, false));
        // With commit headroom low, only the expensive ones are kept: their
        // foreground creation is the hitch the hot set exists to skip.
        assert!(!keep_hot_cost(HOT_KEEP_UNDER_PRESSURE_MS - 1, true));
        assert!(!keep_hot_cost(0, true));
        assert!(keep_hot_cost(HOT_KEEP_UNDER_PRESSURE_MS, true));
        assert!(keep_hot_cost(u64::MAX, true));
    }

    fn shader(stage: &'static str, name: &str) -> Arc<Shader> {
        Arc::new(Shader {
            stage,
            hash: name.to_owned(),
            container: Default::default(),
            translated: OnceLock::new(),
            quad: OnceLock::new(),
            cull: false,
            shadow: false,
        })
    }

    /// What worker `worker` pops, by its shaders' names.
    fn took(queue: &mut Queue, worker: usize) -> String {
        let p = queue.pop(worker).expect("a pipeline queued");
        p.shaders.iter().map(|s| s.hash.as_str()).collect::<Vec<_>>().join("+")
    }

    #[test]
    fn graphics_lane_passes_over_a_shader_another_worker_compiles_first() {
        let [m1, m2, m3, m4] = ["m1", "m2", "m3", "m4"].map(|n| shader("mesh", n));
        let [pa, pb, pc, pd, pe, pf, pg] = ["pa", "pb", "pc", "pd", "pe", "pf", "pg"].map(|n| shader("pixel", n));
        let of = |m: &Arc<Shader>, p: &Arc<Shader>| Arc::new(Pending::new(vec![m.clone(), p.clone()], None));
        let mut queue = Queue::new();
        let [a1, a2, b1, c1] = [of(&m1, &pa), of(&m1, &pb), of(&m2, &pc), of(&m3, &pd)];
        for p in [&a1, &a2, &b1, &c1] {
            queue.push(p, QUEUED);
        }
        assert_eq!(took(&mut queue, 0), "m1+pa");
        // m1 is being compiled by worker 0: a2 waits, not compiled twice.
        assert_eq!(took(&mut queue, 1), "m2+pc");
        // One asked for by a draw goes first all the same.
        let asked = of(&m1, &pe);
        queue.push(&asked, REQUESTED);
        assert_eq!(took(&mut queue, 2), "m1+pe");
        // Worker 0 made a1: m1 is compiled, a2 is next again, in order.
        assert_eq!(took(&mut queue, 0), "m1+pb");
        assert_eq!(took(&mut queue, 1), "m3+pd");
        // With none to pass to, the front one is made anyway.
        let [e1, e2] = [of(&m4, &pf), of(&m4, &pg)];
        queue.push(&e1, QUEUED);
        queue.push(&e2, QUEUED);
        assert_eq!(took(&mut queue, 0), "m4+pf");
        assert_eq!(took(&mut queue, 1), "m4+pg");
        assert!(queue.pop(2).is_none());
        // A quad mask variant shares its base's mesh program, not its pixel one.
        let quad = Pending::quad_of(&a1);
        let [base, variant] = [a1.stage_keys().collect::<Vec<_>>(), quad.stage_keys().collect::<Vec<_>>()];
        assert_eq!(base[0], variant[0]);
        assert_ne!(base[1], variant[1]);
    }

    #[test]
    fn a_worker_takes_a_later_lane_rather_than_wait_for_a_shader_in_the_making() {
        let [m1, m2] = ["m1", "m2"].map(|n| shader("mesh", n));
        let [pa, pb, pc] = ["pa", "pb", "pc"].map(|n| shader("pixel", n));
        let of = |m: &Arc<Shader>, p: &Arc<Shader>| Arc::new(Pending::new(vec![m.clone(), p.clone()], None));
        let [hot1, hot2, plain] = [of(&m1, &pa), of(&m1, &pb), of(&m2, &pc)];
        hot1.mark_preload_hot();
        hot2.mark_preload_hot();
        let mut queue = Queue::new();
        for p in [&hot1, &hot2, &plain] {
            queue.push(p, QUEUED);
        }
        assert_eq!(took(&mut queue, 0), "m1+pa");
        // The next hot one needs m1, which worker 0 is translating.
        assert_eq!(took(&mut queue, 1), "m2+pc");
        // With no other work it is made all the same: none is left behind.
        assert_eq!(took(&mut queue, 2), "m1+pb");
        assert!(queue.pop(3).is_none());
    }

    #[test]
    fn a_worker_held_by_the_writer_backlog_takes_only_requested_pipelines() {
        let (queue, asked) = (Mutex::new(Queue::new()), Condvar::new());
        let [bulk, wanted] = [pending("compute", "bulk"), pending("vertex", "wanted")];
        queue.lock().unwrap().push(&bulk, QUEUED);
        std::thread::scope(|s| {
            let held = s.spawn(|| requested_while(&queue, &asked, 3, || true));
            queue.lock().unwrap().push(&wanted, REQUESTED);
            asked.notify_one();
            let got = held.join().unwrap().expect("the one asked for");
            assert!(Arc::ptr_eq(&got, &wanted));
        });
        assert_eq!(wanted.maker.load(Ordering::Acquire), worker_id(3));
        // The bulk one is left for after the backlog.
        let looks = std::cell::Cell::new(0);
        let none = requested_while(&queue, &asked, 3, || looks.replace(looks.get() + 1) < 2);
        assert!(none.is_none());
        assert_eq!(bulk.queue_state.load(Ordering::Relaxed), QUEUED);
        assert_eq!(drained(&mut queue.lock().unwrap()), ["bulk"]);
    }

    #[test]
    fn guarded_title_leaves_compute_and_graphics_requests_for_workers() {
        for stage in ["compute", "vertex"] {
            let mut queue = Queue::new();
            let p = pending(stage, "requested");
            queue.push(&p, REQUESTED);
            assert!(!claim(&p, true));
            assert!(Arc::ptr_eq(&queue.pop(0).unwrap(), &p));

            let other = pending(stage, "inline");
            queue.push(&other, REQUESTED);
            assert!(claim(&other, false));
            assert!(queue.pop(0).is_none());
        }
    }

    #[test]
    fn queue_passes_over_one_a_title_thread_claimed() {
        let mut queue = Queue::new();
        let [a, b] = [pending("compute", "a"), pending("compute", "b")];
        queue.push(&a, QUEUED);
        queue.push(&b, QUEUED);
        a.queue_state.store(MAKING, Ordering::Relaxed);
        assert_eq!(drained(&mut queue), ["b"]);
    }

    #[test]
    fn hold_priority_switch_parses() {
        assert!(parse_raise_in_hold(Some("normal")));
        assert!(parse_raise_in_hold(Some(" 1 ")));
        assert!(!parse_raise_in_hold(Some("Below")));
        assert!(!parse_raise_in_hold(Some(" 0 ")));
        // The default is below normal on every host: `normal` is opt-in only.
        // Literals, not `RAISE_IN_HOLD_DEFAULT`, so flipping the default fails.
        assert!(!parse_raise_in_hold(None));
        assert!(!parse_raise_in_hold(Some("")));
        assert!(!parse_raise_in_hold(Some("other")));
        assert!(!raised_now(true, parse_raise_in_hold(None)));
    }

    #[test]
    fn the_hold_leaves_two_processors_free_within_the_memory_and_the_extra_leave_after() {
        assert_eq!(hold_workers_for(12, 8), 8);
        assert_eq!(hold_workers_for(12, 4), 4);
        assert_eq!(hold_workers_for(12, 6), 6);
        assert_eq!(hold_workers_for(16, 8), 8);
        // Two logical processors stay free for the desktop and the driver's threads.
        assert_eq!(hold_workers_for(12, 24), 10);
        assert_eq!(hold_workers_for(16, 16), 14);
        assert_eq!(hold_workers_for(24, 24), 22);
        assert_eq!(hold_workers_for(32, 16), 16);
        assert_eq!(hold_workers_for(32, 24), 24);
        assert_eq!(hold_workers_for(64, 24), 24);
        assert_eq!(hold_workers_for(1, 24), 2);
        assert_eq!(hold_workers_for(2, 24), 2);
        // Never below the steady count (logical - 2, min 2).
        assert_eq!(hold_workers_for(4, 24), 2);
        for (logical, cap) in [(1, 24), (4, 24), (12, 8), (32, 24), (128, 4), (16, 14)] {
            assert!(hold_workers_for(logical, cap) >= default_workers_for(logical, cap), "{logical} {cap}");
        }
        // Workers 0..12 stay on 64 GiB/16T; 12..16 leave once the hold is over, not before.
        assert!(!leaves(11, 12, false));
        assert!(!leaves(12, 12, true));
        assert!(leaves(12, 12, false));
        assert!(leaves(15, 12, false));
    }

    #[test]
    fn dynamic_compile_limit_steps_down_smoothly_without_slamming_to_two() {
        let gib = |n: u64| n << 30;
        // High commit (41 GiB) with low physical standby (2 GiB): full speed!
        assert_eq!(dynamic_compile_limit(18, gib(41), gib(2)), 18);
        // Very low physical RAM (<1.5 GiB) with healthy commit: step down to half, never 2.
        assert_eq!(dynamic_compile_limit(18, gib(41), gib(1)), 9);
        // Commit 2-4 GiB: half.
        assert_eq!(dynamic_compile_limit(18, gib(3), gib(8)), 9);
        // Commit 1-2 GiB: 4 workers.
        assert_eq!(dynamic_compile_limit(18, gib(1) + (512 << 20), gib(8)), 4);
        // Commit <1 GiB (genuine OOM risk): emergency floor 2.
        assert_eq!(dynamic_compile_limit(18, 512 << 20, gib(8)), 2);
    }

    #[test]
    fn only_a_working_render_phase_barrier_allows_input_during_startup() {
        assert!(gate_menu_input(true, false));
        assert!(!gate_menu_input(true, true));
        for installed in [false, true] {
            assert!(!gate_menu_input(false, installed));
        }
    }

    #[test]
    fn worker_stack_defaults_for_native_and_wine() {
        for asked in [None, Some(""), Some("invalid"), Some("-1")] {
            assert_eq!(worker_stack_mb(false, asked), 8);
            assert_eq!(worker_stack_mb(true, asked), 64);
        }
    }

    #[test]
    fn worker_stack_override_preserves_zero_and_caps_large_requests() {
        for wine in [false, true] {
            assert_eq!(worker_stack_mb(wine, Some("0")), 0);
            assert_eq!(worker_stack_mb(wine, Some("1")), 1);
            assert_eq!(worker_stack_mb(wine, Some(" 32 ")), 32);
            assert_eq!(worker_stack_mb(wine, Some("4096")), 1024);
        }
    }

    #[test]
    fn progress_distinguishes_cache_skips_from_new_creations() {
        use larp_core::i18n::{display_width, lookup};
        let title = lookup("overlay.preparing_pipelines").unwrap_or("Preparing pipelines");
        let lbl_loaded = lookup("overlay.pipelines_loaded").unwrap_or("Loaded");
        let lbl_skipped = lookup("overlay.pipelines_skipped").unwrap_or("Skipped");
        let lbl_new = lookup("overlay.pipelines_new").unwrap_or("New");
        let warm = CacheCounts { loaded: 2000, skipped: 80000, new: 0 };
        for counts in [
            CacheCounts::default(),
            CacheCounts { skipped: 100, ..Default::default() },
            warm,
            CacheCounts { loaded: 100, skipped: 1900, new: 58000 },
        ] {
            let panel = progress_panel(51000, 82000, counts);
            assert_eq!(panel.rows[0].spans[0].text, title);
            assert_eq!(panel.rows[0].spans[1].text, "62%  51000 / 82000");
            let detail = &panel.rows[1].spans[0].text;
            assert!(detail.contains(&format!("{lbl_loaded} {}", counts.loaded)));
            assert!(detail.contains(&format!("{lbl_skipped} {}", counts.skipped)));
            assert!(detail.ends_with(&format!("{lbl_new} {}", counts.new)));
            assert!(display_width(detail) <= usize::from(panel.columns));
        }
        assert_eq!(warm.since(warm), CacheCounts::default());
        let next = CacheCounts { new: 3, ..warm };
        assert_eq!(next.since(warm), CacheCounts { new: 3, ..Default::default() });
    }

    #[test]
    fn pipeline_banner_visibility_honors_hide_and_startup_modes() {
        assert_eq!(parse_pipeline_banner_flags(false, None), (false, false));
        assert_eq!(parse_pipeline_banner_flags(true, None), (true, false));
        assert_eq!(parse_pipeline_banner_flags(false, Some("0")), (true, false));
        assert_eq!(parse_pipeline_banner_flags(false, Some("OFF")), (true, false));
        assert_eq!(parse_pipeline_banner_flags(false, Some("startup")), (false, true));
        assert_eq!(parse_pipeline_banner_flags(true, Some("startup")), (true, true));

        assert!(progress_banner_visible(false, false, true, 1, 10));
        assert!(progress_banner_visible(false, false, false, 10, 10));
        assert!(!progress_banner_visible(false, false, false, 9, 10));
        assert!(progress_banner_visible(false, true, true, 1, 10));
        assert!(!progress_banner_visible(false, true, false, 100, 10));
        assert!(!progress_banner_visible(true, false, true, 100, 10));
    }

    #[test]
    fn preload_no_depth_mode_parsing_and_eligibility() {
        assert_eq!(parse_preload_no_depth_mode(None), PreloadNoDepthMode::Drawn);
        assert_eq!(parse_preload_no_depth_mode(Some("")), PreloadNoDepthMode::Drawn);
        assert_eq!(parse_preload_no_depth_mode(Some("all")), PreloadNoDepthMode::All);
        assert_eq!(parse_preload_no_depth_mode(Some("force")), PreloadNoDepthMode::Force);
        assert_eq!(parse_preload_no_depth_mode(Some("shadows")), PreloadNoDepthMode::Auto);
        assert_eq!(parse_preload_no_depth_mode(Some("drawn")), PreloadNoDepthMode::Drawn);
        assert_eq!(parse_preload_no_depth_mode(Some("0")), PreloadNoDepthMode::Off);
        assert_eq!(parse_preload_no_depth_mode(Some("off")), PreloadNoDepthMode::Off);

        assert!(!preload_eligible(PreloadNoDepthMode::Auto, TIER_NONE));
        assert!(preload_eligible(PreloadNoDepthMode::Auto, TIER_DRAWN));
        assert!(preload_eligible(PreloadNoDepthMode::Auto, TIER_NO_DEPTH_SHADOW));
        assert!(!preload_eligible(PreloadNoDepthMode::Auto, TIER_NO_DEPTH_OTHER));
        assert!(preload_eligible(PreloadNoDepthMode::All, TIER_NO_DEPTH_OTHER));
        assert!(preload_eligible(PreloadNoDepthMode::Force, TIER_NO_DEPTH_OTHER));
        assert!(!preload_eligible(PreloadNoDepthMode::Drawn, TIER_NO_DEPTH_SHADOW));
        assert!(preload_eligible(PreloadNoDepthMode::Drawn, TIER_DRAWN));
        assert!(!preload_eligible(PreloadNoDepthMode::Off, TIER_DRAWN));
    }

    #[test]
    fn depth_tested_geometry_detection_distinguishes_shadow_casters_and_color_geometry() {
        use windows::Win32::Graphics::Direct3D12::{D3D12_DEPTH_STENCIL_DESC, D3D12_RT_FORMAT_ARRAY};
        use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_R8G8B8A8_UNORM;

        fn set_subobject<T: Copy>(g: &mut GraphicsState, kind: u32, val: T) {
            let mut buf = vec![0u8; 4 + size_of::<T>()];
            buf[..4].copy_from_slice(&kind.to_le_bytes());
            // SAFETY: writing a plain Copy D3D12 subobject payload at +4.
            unsafe { buf.as_mut_ptr().add(4).cast::<T>().write_unaligned(val) };
            // SAFETY: `buf` holds a full subobject of `kind`.
            assert!(unsafe { g.read(kind, buf.as_ptr()) });
        }

        // Depth-only shadow caster (rts == 0, DepthEnable == true, D32_FLOAT = 40) -> NOT depth-tested color geometry.
        let mut shadow = GraphicsState::default();
        set_subobject(&mut shadow, 16, 40u32);
        assert_eq!(shadow.targets.NumRenderTargets, 0);
        assert!(!is_depth_tested_geometry(&shadow, &shadow.describe()));
        let shadow_p = Pending::new(vec![shader("vertex", "vs_sh")], Some(Arc::new(shadow)));
        assert_eq!(shadow_p.preload_tier(), TIER_NO_DEPTH_SHADOW);

        // Depth-tested color world geometry (rts == 1, DepthEnable == true, D32_FLOAT = 40) -> TIER_NONE.
        let mut geom = GraphicsState::default();
        let mut rts = D3D12_RT_FORMAT_ARRAY { NumRenderTargets: 1, ..Default::default() };
        rts.RTFormats[0] = DXGI_FORMAT_R8G8B8A8_UNORM;
        set_subobject(&mut geom, 15, rts);
        set_subobject(&mut geom, 16, 40u32);
        assert!(is_depth_tested_geometry(&geom, &geom.describe()));
        let geom_p = Pending::new(vec![shader("vertex", "vs_geo")], Some(Arc::new(geom)));
        assert_eq!(geom_p.preload_tier(), TIER_NONE);

        // Fullscreen post-fx / UI (rts == 1, DepthEnable == false) -> TIER_NO_DEPTH_OTHER.
        let mut ui = GraphicsState::default();
        set_subobject(&mut ui, 15, rts);
        set_subobject(&mut ui, 16, 40u32);
        set_subobject(&mut ui, 11, D3D12_DEPTH_STENCIL_DESC { DepthEnable: false.into(), ..Default::default() });
        assert!(!is_depth_tested_geometry(&ui, &ui.describe()));
        let ui_p = Pending::new(vec![shader("vertex", "vs_ui")], Some(Arc::new(ui)));
        assert_eq!(ui_p.preload_tier(), TIER_NO_DEPTH_OTHER);
    }

    #[test]
    fn in_world_workers_only_offload_outside_preload() {
        assert!(offload_worker(0, 3, false));
        assert!(offload_worker(2, 3, false));
        assert!(!offload_worker(3, 3, false));
        assert!(!offload_worker(15, 3, false));
        assert!(!offload_worker(0, 3, true));
        assert!(!offload_worker(2, 3, true));
        // Startup/menu bulk compile keeps all workers across P + E cores;
        // offloading begins only after warm-up finishes and bulk is over.
        assert!(!should_offload_now(0, 8, false, false, true));
        assert!(!should_offload_now(0, 8, false, false, false));
        assert!(!should_offload_now(0, 8, false, true, true));
        assert!(should_offload_now(0, 8, false, true, false));
        assert!(!should_offload_now(0, 8, true, true, false));
    }

    #[test]
    fn third_guard_fault_defers_queued_work_but_a_draw_can_request_it_again() {
        let p = pending("pixel", "guard pause");
        let mut queue = Queue::new();
        assert_eq!(queue.push(&p, QUEUED), Some(true));
        let job = queue.pop(0).unwrap();
        assert!(!job.defer_after_faults(2));
        assert!(job.defer_after_faults(3));
        assert!(!p.warmed.load(Ordering::Relaxed));
        assert!(p.made.get().is_none());
        p.asked.store(42, Ordering::Relaxed);
        assert_eq!(queue.push(&p, REQUESTED), Some(true));
        assert!(!queue.pop_requested(0).unwrap().defer_after_faults(4));
    }

    #[test]
    fn a_preload_run_leaves_with_zero_only_when_every_blob_is_acknowledged() {
        use super::super::blobs::Checkpointed;
        let done = Checkpointed { acknowledged: true, saved: true, queued: 0, written: 74_632, write_failed: 0 };
        assert_eq!(preload_outcome(&done, 0, 0), PreloadOutcome::Complete);
        assert_eq!(preload_exit_code(PreloadOutcome::Complete), 0);
        for faults in [1, GUARD_PAUSE_AT, MAX_GUARD_REPLACEMENTS + 1] {
            assert_eq!(preload_exit_code(preload_outcome(&done, 0, faults)), 2);
        }

        // The writer did not answer in time, or blobs are still queued.
        let timed_out = Checkpointed { acknowledged: false, saved: false, queued: 5_722, ..done };
        assert_eq!(preload_outcome(&timed_out, 0, 0), PreloadOutcome::Partial);
        assert_eq!(preload_outcome(&Checkpointed { queued: 1, ..done }, 0, 0), PreloadOutcome::Partial);
        // Pipelines deferred rather than made.
        assert_eq!(preload_outcome(&done, 3, 0), PreloadOutcome::Partial);
        assert_ne!(preload_exit_code(PreloadOutcome::Partial), 0);

        // A failed blob write, or a list/manifest that was not saved.
        assert_eq!(preload_outcome(&Checkpointed { write_failed: 1, ..done }, 0, 0), PreloadOutcome::Failed);
        assert_eq!(preload_outcome(&Checkpointed { write_failed: 1, ..timed_out }, 0, 0), PreloadOutcome::Failed);
        assert_eq!(preload_outcome(&Checkpointed { saved: false, ..done }, 0, 0), PreloadOutcome::Failed);
        assert_ne!(preload_exit_code(PreloadOutcome::Failed), 0);
        assert_ne!(preload_exit_code(PreloadOutcome::Failed), preload_exit_code(PreloadOutcome::Partial));
    }

    #[test]
    fn a_wait_is_said_only_when_long_and_in_play() {
        assert!(long_in_play(LONG_WAIT, false));
        assert!(long_in_play(Duration::from_secs(5), false));
        assert!(!long_in_play(LONG_WAIT - Duration::from_millis(1), false));
        assert!(!long_in_play(Duration::from_secs(5), true));
    }

    #[test]
    fn workers_are_raised_only_while_the_title_is_held_and_only_if_asked() {
        assert!(raised_now(true, true));
        assert!(!raised_now(false, true));
        assert!(!raised_now(true, false));
        assert!(!raised_now(false, false));
    }

    #[test]
    fn drawn_pipeline_residency_defaults_on_with_opt_out_and_commit_guard() {
        assert!(parse_keep_drawn_pipelines(None));
        assert!(parse_keep_drawn_pipelines(Some("")));
        assert!(parse_keep_drawn_pipelines(Some("1")));
        assert!(parse_keep_drawn_pipelines(Some("on")));
        assert!(!parse_keep_drawn_pipelines(Some("0")));
        assert!(!parse_keep_drawn_pipelines(Some("off")));
        assert!(!parse_keep_drawn_pipelines(Some("FALSE")));
        assert!(!parse_keep_drawn_pipelines(Some(" no ")));

        assert!(optional_retention_low(OPTIONAL_LOW_COMMIT_BYTES - 1, 16 << 30));
        assert!(optional_retention_low(16 << 30, OPTIONAL_LOW_PHYS_BYTES - 1));
        assert!(!optional_retention_low(OPTIONAL_LOW_COMMIT_BYTES, OPTIONAL_LOW_PHYS_BYTES));
        assert!(!optional_retention_low(16 << 30, 16 << 30));
    }

    #[test]
    fn quad_mask_variants_stay_resident_only_while_commit_headroom_holds() {
        assert!(keeps_quad_variant(true, false));
        // Low Windows commit headroom pauses their retention, as the drawn pipelines'.
        assert!(!keeps_quad_variant(true, true));
        assert!(!keeps_quad_variant(false, false));
        assert!(!keeps_quad_variant(false, true));
    }

    #[test]
    fn boost_targets_only_a_worker_making_a_pipeline_not_yet_made() {
        // No worker (queued, or a title thread makes it).
        assert_eq!(boost_target(0, false), None);
        assert_eq!(boost_target(1, false), Some(0));
        assert_eq!(boost_target(BOOSTABLE as u32, false), Some(BOOSTABLE - 1));
        // Made already: nothing to wait for.
        assert_eq!(boost_target(3, true), None);
        // Past the handles kept: left at its own priority.
        assert_eq!(boost_target(BOOSTABLE as u32 + 1, false), None);
        assert_eq!(boost_target(u32::MAX, false), None);
    }

    /// One worker's lock and mark ([`PRIORITY_LOCKS`], [`BOOSTED`]).
    fn priority_slot() -> (Mutex<()>, AtomicU8) {
        (Mutex::new(()), AtomicU8::new(BOOST_NONE))
    }

    /// Runs `f` on another thread while `lock` is held here: what it
    /// returned, or `None` if it waited for the lock (5 s).
    fn without_lock<T: Send>(lock: &Mutex<()>, f: impl FnOnce() -> T + Send) -> Option<T> {
        let held = lock.lock().unwrap();
        std::thread::scope(|s| {
            let (sent, got) = std::sync::mpsc::channel();
            s.spawn(move || {
                let _ = sent.send(f());
            });
            let got = got.recv_timeout(Duration::from_secs(5)).ok();
            drop(held);
            got
        })
    }

    #[test]
    fn boost_is_raised_once_and_only_the_worker_sets_itself_back() {
        let (lock, mark) = priority_slot();
        // Not raised, and at the priority it knows: the worker keeps it,
        // without taking its lock.
        assert_eq!(without_lock(&lock, || after_made(&lock, &mark, Some(false))), Some(Some(false)));
        let kept = without_lock(&lock, || set_own_priority(&lock, &mark, Some(false), false, |_| panic!("kept")));
        assert_eq!(kept, Some(Some(false)));
        // The first waiter raises it; later ones find it marked, and leave
        // it without taking the lock.
        let mut raises = 0;
        assert!(raise_marked(&lock, &mark, || true, || {
            raises += 1;
            true
        }));
        assert_eq!(raises, 1);
        let later = without_lock(&lock, || raise_marked(&lock, &mark, || true, || panic!("raised already")));
        assert_eq!(later, Some(false));
        // Raised: the worker does not set itself back over it...
        assert_eq!(set_own_priority(&lock, &mark, None, false, |_| panic!("raised by a waiter")), None);
        // ...until done with the pipeline: forgotten, so set again before
        // the next, and only once.
        assert_eq!(after_made(&lock, &mark, Some(false)), None);
        assert_eq!(mark.load(Ordering::SeqCst), BOOST_NONE);
        assert_eq!(after_made(&lock, &mark, Some(false)), Some(false));
        let mut set = Vec::new();
        assert_eq!(set_own_priority(&lock, &mark, None, false, |normal| set.push(normal)), Some(false));
        assert_eq!(set, [false]);
        // A raise that fails (the thread is gone) leaves it unmarked.
        assert!(!raise_marked(&lock, &mark, || true, || false));
        assert_eq!(mark.load(Ordering::SeqCst), BOOST_NONE);
    }

    /// Each place the worker's finishing can fall around a waiter's raise:
    /// the raise is made at most once (`raise` is `FnOnce`), never retried,
    /// and never left on a worker that no longer knows it is raised.
    #[test]
    fn a_raise_never_retries_or_outlasts_the_pipeline_it_was_for() {
        let id = worker_id(0);
        let still = |maker: &AtomicU32| boost_target(maker.load(Ordering::SeqCst), false) == Some(0);

        // Finished before the waiter took the lock: no raise, no mark.
        let (lock, mark) = priority_slot();
        let maker = AtomicU32::new(id);
        drop(Making::new(&maker, id));
        assert!(!raise_marked(&lock, &mark, || still(&maker), || panic!("no raise for a pipeline given up")));
        assert_eq!(mark.load(Ordering::SeqCst), BOOST_NONE);

        // Finished between the waiter's mark and its look: the worker sees
        // the mark and waits for the lock; the look sees the pipeline given
        // up, so no raise, and the mark is taken back before the worker
        // gets the lock. The worker keeps the priority it knows.
        let (lock, mark) = priority_slot();
        let maker = AtomicU32::new(id);
        let (did, after) = std::thread::scope(|s| {
            let mut worker = None;
            let did = raise_marked(
                &lock,
                &mark,
                || {
                    assert_eq!(mark.load(Ordering::SeqCst), BOOST_CHECKING, "checking before the look");
                    assert!(lock.try_lock().is_err(), "looked at under the lock");
                    drop(Making::new(&maker, id));
                    worker = Some(s.spawn(|| after_made(&lock, &mark, Some(false))));
                    still(&maker)
                },
                || panic!("no raise for a pipeline given up"),
            );
            (did, worker.unwrap().join().unwrap())
        });
        assert_eq!((did, after), (false, Some(false)));
        assert_eq!(mark.load(Ordering::SeqCst), BOOST_NONE);

        // Finished during the raise: the worker waits for the lock, then
        // clears the mark and forgets its priority, so it sets itself back
        // before its next pipeline. Raised once.
        let (lock, mark) = priority_slot();
        let maker = AtomicU32::new(id);
        let mut raises = 0;
        let (did, after) = std::thread::scope(|s| {
            let mut worker = None;
            let did = raise_marked(&lock, &mark, || still(&maker), || {
                raises += 1;
                drop(Making::new(&maker, id));
                worker = Some(s.spawn(|| after_made(&lock, &mark, Some(false))));
                true
            });
            (did, worker.unwrap().join().unwrap())
        });
        assert_eq!((did, after, raises), (true, None, 1));
        assert_eq!(mark.load(Ordering::SeqCst), BOOST_NONE);

        // The worker setting itself below normal for a pipeline while a
        // waiter raises it for that pipeline: whichever takes the lock
        // first, it ends raised and marked.
        for worker_first in [true, false] {
            let (lock, mark) = priority_slot();
            let normal = AtomicBool::new(true);
            let set = |n: bool| normal.store(n, Ordering::SeqCst);
            let raise = || {
                normal.store(true, Ordering::SeqCst);
                true
            };
            let raised = if worker_first {
                let raised = set_own_priority(&lock, &mark, None, false, set);
                assert!(raise_marked(&lock, &mark, || true, raise));
                raised
            } else {
                assert!(raise_marked(&lock, &mark, || true, raise));
                set_own_priority(&lock, &mark, None, false, set)
            };
            assert!(
                normal.load(Ordering::SeqCst) && mark.load(Ordering::SeqCst) == BOOST_RAISED,
                "worker_first={worker_first}"
            );
            // Set back after that pipeline.
            assert_eq!(after_made(&lock, &mark, raised), None);
            assert_eq!(set_own_priority(&lock, &mark, None, false, set), Some(false));
            assert!(!normal.load(Ordering::SeqCst));
        }
    }

    /// A stale waiter provisionally checking a finished pipeline must not make
    /// a concurrent live waiter (or `boost_on_pop`) skip raising the worker for
    /// its new pipeline on the lock-free fast path.
    #[test]
    fn a_stale_waiter_checking_does_not_skip_a_live_waiter() {
        let (lock, mark) = priority_slot();
        let raises = AtomicU64::new(0);
        let (in_check_tx, in_check_rx) = std::sync::mpsc::channel();
        let (live_entered_tx, live_entered_rx) = std::sync::mpsc::channel();
        let (live_done_tx, live_done_rx) = std::sync::mpsc::channel();
        let (release_tx, release_rx) = std::sync::mpsc::channel();
        let (stale_did, live_did) = std::thread::scope(|s| {
            let (lock, mark, raises) = (&lock, &mark, &raises);
            let stale = s.spawn(move || {
                raise_marked(
                    lock,
                    mark,
                    || {
                        in_check_tx.send(()).unwrap();
                        let _ = release_rx.recv_timeout(Duration::from_secs(5));
                        false
                    },
                    || panic!("stale waiter must not raise"),
                )
            });
            in_check_rx.recv_timeout(Duration::from_secs(5)).unwrap();
            assert_eq!(mark.load(Ordering::SeqCst), BOOST_CHECKING);
            let live = s.spawn(move || {
                live_entered_tx.send(()).unwrap();
                let did = raise_marked(
                    lock,
                    mark,
                    || true,
                    || {
                        raises.fetch_add(1, Ordering::SeqCst);
                        true
                    },
                );
                let _ = live_done_tx.send(did);
                did
            });
            live_entered_rx.recv_timeout(Duration::from_secs(5)).unwrap();
            // While `stale` holds `lock` with `mark == BOOST_CHECKING`, `live` must wait on
            // `lock` rather than returning `false` on the lock-free fast path.
            assert_eq!(
                live_done_rx.recv_timeout(Duration::from_millis(30)),
                Err(std::sync::mpsc::RecvTimeoutError::Timeout),
                "live waiter returned early while stale waiter held BOOST_CHECKING"
            );
            release_tx.send(()).unwrap();
            let live_did = live_done_rx.recv_timeout(Duration::from_secs(5)).unwrap();
            assert_eq!(live.join().unwrap(), live_did);
            (stale.join().unwrap(), live_did)
        });
        assert!(!stale_did);
        assert!(live_did, "live waiter must raise once stale waiter rolls back");
        assert_eq!(raises.load(Ordering::SeqCst), 1);
    }

    /// A worker making pipelines one after another against a waiter that
    /// raises it all the time: while it makes one, it is marked or at the
    /// priority it knows (a raise it does not know of would be kept for
    /// good); and once nothing raises it, it is back below normal.
    #[test]
    fn raises_and_set_backs_on_one_worker_never_leave_it_raised() {
        let (lock, mark) = priority_slot();
        let maker = AtomicU32::new(0);
        let normal = AtomicBool::new(false);
        let stop = AtomicBool::new(false);
        let raises = AtomicU64::new(0);
        let started = std::sync::Barrier::new(2);
        let id = worker_id(0);
        let raised = std::thread::scope(|s| {
            let waiter = s.spawn(|| {
                started.wait();
                while !stop.load(Ordering::SeqCst) {
                    let target = || boost_target(maker.load(Ordering::SeqCst), false);
                    if target() == Some(0)
                        && raise_marked(&lock, &mark, || target() == Some(0), || {
                            normal.store(true, Ordering::SeqCst);
                            true
                        })
                    {
                        raises.fetch_add(1, Ordering::Relaxed);
                    }
                }
            });
            started.wait();
            let mut raised = None;
            let deadline = Instant::now() + Duration::from_secs(5);
            let mut iter = 0u32;
            while iter < 20_000 || (raises.load(Ordering::Relaxed) == 0 && Instant::now() < deadline) {
                maker.store(id, Ordering::Release);
                raised = set_own_priority(&lock, &mark, raised, false, |n| normal.store(n, Ordering::SeqCst));
                {
                    let _making = Making::new(&maker, id);
                    if iter >= 20_000 && raises.load(Ordering::Relaxed) == 0 {
                        std::thread::yield_now();
                    }
                    let _held = lock.lock().unwrap();
                    assert!(
                        mark.load(Ordering::SeqCst) == BOOST_RAISED || raised == Some(normal.load(Ordering::SeqCst)),
                        "raised without the worker knowing it"
                    );
                }
                raised = after_made(&lock, &mark, raised);
                iter += 1;
            }
            stop.store(true, Ordering::SeqCst);
            waiter.join().unwrap();
            assert!(raises.load(Ordering::Relaxed) > 0, "the waiter raised it at least once");
            raised
        });
        assert_eq!(mark.load(Ordering::SeqCst), BOOST_NONE, "no mark outlasts the last pipeline");
        set_own_priority(&lock, &mark, raised, false, |n| normal.store(n, Ordering::SeqCst));
        assert!(!normal.load(Ordering::SeqCst), "back below normal");
    }

    /// A waiter that looked at the maker of the pipeline it waits for, but
    /// takes the worker's lock only after that worker finished it or gave
    /// it up to another: it leaves the worker as it is.
    #[test]
    fn a_waiter_leaves_a_worker_that_finished_or_gave_up_its_pipeline() {
        let locks = [const { Mutex::new(()) }; 4];
        let marks = [const { AtomicU8::new(BOOST_NONE) }; 4];
        for switched in [false, true] {
            let p = pending("pixel", "awaited");
            p.maker.store(worker_id(2), Ordering::Release);
            let raised = Mutex::new(Vec::new());
            let did = std::thread::scope(|s| {
                let held = locks[2].lock().unwrap();
                let waiter = s.spawn(|| {
                    boost_maker_in(&p, &locks, &marks, |i| {
                        raised.lock().unwrap().push(i);
                        true
                    })
                });
                // Time for the waiter to look and wait for the lock; one that
                // looks later finds the same and leaves worker 2 as well.
                std::thread::sleep(Duration::from_millis(20));
                if switched {
                    // Released unasked, asked for and taken by worker 3
                    // before worker 2's guard drops.
                    let _making = Making::new(&p.maker, worker_id(2));
                    p.maker.store(worker_id(3), Ordering::Release);
                } else {
                    let _ = p.made.set(None);
                    drop(Making::new(&p.maker, worker_id(2)));
                }
                drop(held);
                waiter.join().unwrap()
            });
            let raised = raised.into_inner().unwrap();
            assert_eq!(marks[2].load(Ordering::SeqCst), BOOST_NONE, "switched={switched}: worker 2 not raised");
            // A waiter that looked after the switch raises worker 3, which makes `p` now.
            assert!(raised.iter().all(|&i| switched && i == 3), "switched={switched}: {raised:?}");
            assert_eq!(did, !raised.is_empty());
            assert_eq!(p.maker.load(Ordering::Acquire), if switched { worker_id(3) } else { 0 });
            marks.iter().for_each(|m| m.store(BOOST_NONE, Ordering::SeqCst));
        }
        // Made before the first look: nothing to raise.
        let p = pending("pixel", "made");
        p.maker.store(worker_id(1), Ordering::Release);
        let _ = p.made.set(None);
        assert!(!boost_maker_in(&p, &locks, &marks, |_| panic!("made already")));
        // Past the slots: never raised.
        let past = pending("pixel", "past the slots");
        past.maker.store(worker_id(9), Ordering::Release);
        assert!(!boost_maker_in(&past, &locks, &marks, |_| panic!("no slot, no raise")));
    }

    /// A pipeline a draw asked for while it was still queued: a thread that
    /// waited for it from then (a `ready` call) found no
    /// maker to raise, and might not wake again before it is made. The
    /// worker that takes it raises itself, once; the waiter then leaves it.
    #[test]
    fn a_worker_raises_itself_for_a_pipeline_asked_for_before_it_took_it() {
        let locks = [const { Mutex::new(()) }; 4];
        let boosted = [const { AtomicU8::new(BOOST_NONE) }; 4];
        let mut queue = Queue::new();
        let [asked, unasked] = [pending("pixel", "asked"), pending("vertex", "unasked")];
        // As `ready` does: the ask is marked, then the pipeline queued.
        asked.asked.store(7, Ordering::Relaxed);
        assert_eq!(queue.push(&unasked, QUEUED), Some(true));
        assert_eq!(queue.push(&asked, REQUESTED), Some(true));
        // A waiter now finds no maker.
        assert_eq!(boost_target(asked.maker.load(Ordering::Acquire), false), None);

        let first = queue.pop(2).unwrap();
        assert!(Arc::ptr_eq(&first, &asked));
        let mut raises = 0;
        assert!(
            boost_on_pop(&locks[2], &boosted[2], &first, || {
                raises += 1;
                true
            }),
            "raised at the pop"
        );
        assert_eq!(raises, 1);
        assert_eq!(boosted[2].load(Ordering::SeqCst), BOOST_RAISED);
        // The waiter's next look finds it raised already, and leaves it.
        assert_eq!(boost_target(first.maker.load(Ordering::Acquire), false), Some(2));
        assert!(!boost_maker_in(&first, &locks, &boosted, |_| panic!("raised already")));
        // Set back after it, as after a waiter's raise.
        assert_eq!(after_made(&locks[2], &boosted[2], Some(false)), None);
        assert_eq!(boosted[2].load(Ordering::SeqCst), BOOST_NONE);

        // One nothing asked for keeps the worker where it is.
        let second = queue.pop(1).unwrap();
        assert!(Arc::ptr_eq(&second, &unasked));
        assert!(!boost_on_pop(&locks[1], &boosted[1], &second, || panic!("not asked for")));
        assert_eq!(boosted[1].load(Ordering::SeqCst), BOOST_NONE);
    }

    /// The warm manifest passes a pipeline over for its blob (`warming`
    /// decided while nothing had asked for it); a draw that asks before it is
    /// released makes the release refuse, and the pipeline is made, not left
    /// unmade for the draw waiting for it.
    #[test]
    fn a_pipeline_the_manifest_passes_over_is_made_if_a_draw_asks_meanwhile() {
        let p = pending("pixel", "warm");
        let warming = p.needs_blob_only(false);
        assert!(warming);
        let skip = super::super::manifest::warm_decision(super::super::manifest::Mode::On, warming, true, true)
            == super::super::manifest::Warm::Skip;
        assert!(skip);
        // A draw asks after the decision ([`ready`]).
        p.asked.store(3, Ordering::Relaxed);
        let made = warm_or_make(
            skip,
            || panic!("passed over undescribed"),
            || p.release_if_unasked(false),
            || Some("host pipeline"),
        );
        assert_eq!(made, Some(Some("host pipeline")));
        assert!(!p.warmed.load(Ordering::Relaxed), "not released");

        // Nothing asked: released, nothing made.
        let q = pending("pixel", "warm unasked");
        let made = warm_or_make(true, || panic!("undescribed"), || q.release_if_unasked(false), || -> Option<&str> {
            panic!("not made")
        });
        assert_eq!(made, None);
        assert!(q.warmed.load(Ordering::Relaxed));
        assert_eq!(q.queue_state.load(Ordering::Relaxed), NOT_QUEUED);

        // Passed over for its blob on disk without the manifest: the same.
        let r = pending("pixel", "on disk");
        let made = warm_or_make(
            false,
            || {
                r.asked.store(4, Ordering::Relaxed);
                (None, true)
            },
            || r.release_if_unasked(false),
            || Some("host pipeline"),
        );
        assert_eq!(made, Some(Some("host pipeline")));
        // Made or refused without being passed over: as described.
        assert_eq!(warm_or_make(false, || (Some(1), false), || panic!("no release"), || panic!("no remake")), Some(Some(1)));
        assert_eq!(warm_or_make(false, || (None::<u8>, false), || panic!("no release"), || panic!("no remake")), Some(None));
    }

    /// A pipeline passed over counts as passed over (and as skipped by the
    /// manifest, if it was) only once released: refused because a draw asked
    /// meanwhile, it is made after all and counted by neither.
    #[test]
    fn a_pipeline_passed_over_is_counted_only_once_released() {
        for (skip, released, expected) in [
            (true, true, (true, true)),
            (false, true, (true, false)),
            (true, false, (false, false)),
            (false, false, (false, false)),
        ] {
            assert_eq!(passed_over_counted(skip, released), expected, "skip={skip} released={released}");
        }
        // Refused, then made: `warm_or_make` returns what it made, so
        // `Pending::make` never reaches the count.
        let p = pending("pixel", "refused then made");
        p.asked.store(1, Ordering::Relaxed);
        assert_eq!(warm_or_make(true, || panic!("undescribed"), || p.release_if_unasked(false), || Some(1)), Some(Some(1)));
    }

    /// One kept resident (the world's load, `LARP_KEEP_WORLD_LOAD`, or any
    /// other reason) is not made only for its blob, so the manifest never
    /// passes it over unless the commit guard clears retention.
    #[test]
    fn a_kept_pipeline_is_never_passed_over_by_the_manifest() {
        use super::super::manifest::{Mode, Warm, warm_decision};
        let p = pending("pixel", "world load");
        p.world.store(true, Ordering::Relaxed);
        let kept = kept_under_commit_guard(p.world.load(Ordering::Relaxed), false);
        assert!(!p.needs_blob_only(kept));
        for mode in [Mode::Off, Mode::On, Mode::Verify] {
            assert_eq!(warm_decision(mode, p.needs_blob_only(kept), true, true), Warm::Normal, "{mode:?}");
        }
        let under_pressure = kept_under_commit_guard(p.world.load(Ordering::Relaxed), true);
        assert!(p.needs_blob_only(under_pressure));
        assert_eq!(warm_decision(Mode::On, p.needs_blob_only(under_pressure), true, true), Warm::Skip);
    }

    #[test]
    fn a_popped_pipeline_names_its_worker_until_it_is_done() {
        let mut queue = Queue::new();
        let [v, c] = [pending("vertex", "v"), pending("compute", "c")];
        for p in [&v, &c] {
            assert_eq!(queue.push(p, QUEUED), Some(true));
        }
        assert_eq!(v.maker.load(Ordering::Acquire), 0);
        let first = queue.pop(3).unwrap();
        assert!(Arc::ptr_eq(&first, &c));
        assert_eq!(c.maker.load(Ordering::Acquire), 4);
        assert_eq!(boost_target(c.maker.load(Ordering::Acquire), false), Some(3));
        {
            let _making = Making::new(&c.maker, worker_id(3));
        }
        assert_eq!(c.maker.load(Ordering::Acquire), 0);
        // Cleared on a panic out of `make` too.
        let second = queue.pop(0).unwrap();
        assert_eq!(second.maker.load(Ordering::Acquire), worker_id(0));
        let unwound = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let _making = Making::new(&second.maker, worker_id(0));
            panic!("make failed");
        }));
        assert!(unwound.is_err());
        assert_eq!(v.maker.load(Ordering::Acquire), 0);
    }

    /// A worker that released its pipeline unasked ([`Pending::release_if_unasked`])
    /// can see it asked for, queued and taken by another worker before its
    /// own guard drops: the guard leaves the new worker's id, so a thread
    /// waiting for the pipeline raises the worker that makes it.
    #[test]
    fn a_departing_worker_clears_only_its_own_maker() {
        let mut queue = Queue::new();
        let p = pending("pixel", "released and taken again");
        assert_eq!(queue.push(&p, QUEUED), Some(true));
        let taken = queue.pop(2).unwrap();
        {
            let _making = Making::new(&taken.maker, worker_id(2));
            assert!(taken.release_if_unasked(false));
            taken.asked.store(5, Ordering::Relaxed);
            assert_eq!(queue.push(&taken, REQUESTED), Some(true));
            let again = queue.pop(5).unwrap();
            assert!(Arc::ptr_eq(&again, &taken));
        }
        assert_eq!(taken.maker.load(Ordering::Acquire), worker_id(5), "the successor's id is kept");
        assert_eq!(boost_target(taken.maker.load(Ordering::Acquire), false), Some(5));
        // The successor's own guard clears it.
        drop(Making::new(&taken.maker, worker_id(5)));
        assert_eq!(taken.maker.load(Ordering::Acquire), 0);
    }
}

#[cfg(test)]
mod leave_out_tests {
    use super::*;

    #[test]
    fn parses_prefixed_and_unprefixed_hashes_case_insensitively() {
        let (hashes, invalid) = parse_leave_out(Some(
            " 0xC10E7D95D8266D2A, 0X43FC2AF1F70920F1, c10e7d95d8266d2a, ",
        ));
        assert_eq!(hashes, [
            "c10e7d95d8266d2a",
            "43fc2af1f70920f1",
        ]);
        assert!(invalid.is_empty());
    }

    #[test]
    fn reports_non_hash_tokens_and_ignores_empty_entries() {
        let (hashes, invalid) = parse_leave_out(Some(" , all,not-a-hash,0x,1234, "));
        assert!(hashes.is_empty());
        assert_eq!(invalid, ["all", "not-a-hash", "0x", "1234"]);
        assert_eq!(parse_leave_out(None), (Vec::new(), Vec::new()));
        assert_eq!(parse_leave_out(Some(" , ")), (Vec::new(), Vec::new()));
    }

    #[test]
    fn parse_bg_prewarm_settings() {
        // Off by default on every platform, native Windows included.
        assert_eq!(parse_bg_prewarm_mode(None), BgPrewarmMode::Off);
        assert_eq!(parse_bg_prewarm_mode(Some("")), BgPrewarmMode::Off);
        assert_eq!(parse_bg_prewarm_mode(Some("bogus")), BgPrewarmMode::Off);
        assert_eq!(parse_bg_prewarm_mode(Some("off")), BgPrewarmMode::Off);
        assert_eq!(parse_bg_prewarm_mode(Some("0")), BgPrewarmMode::Off);
        // Explicit opt-ins still work.
        assert_eq!(parse_bg_prewarm_mode(Some("mesh")), BgPrewarmMode::Mesh);
        assert_eq!(parse_bg_prewarm_mode(Some(" MESH ")), BgPrewarmMode::Mesh);
        assert_eq!(parse_bg_prewarm_mode(Some("1")), BgPrewarmMode::Mesh);
        assert_eq!(parse_bg_prewarm_mode(Some("on")), BgPrewarmMode::Mesh);
        assert_eq!(parse_bg_prewarm_mode(Some("all")), BgPrewarmMode::All);
        assert_eq!(parse_bg_prewarm_mode(Some("full")), BgPrewarmMode::All);
        // Opted-in workers pause after every few pipelines they make.
        assert!(!bg_pace_due(0));
        assert!(!bg_pace_due(BG_PACE_EVERY - 1));
        assert!(bg_pace_due(BG_PACE_EVERY));
        assert!(bg_pace_due(BG_PACE_EVERY * 3));
        assert_eq!(parse_bg_prewarm_threads(None), 2);
        assert_eq!(parse_bg_prewarm_threads(Some("0")), 0);
        assert_eq!(parse_bg_prewarm_threads(Some("4")), 4);
        assert_eq!(parse_bg_prewarm_threads(Some("99")), 8);
    }
}

#[cfg(test)]
mod compiler_guard_tests {
    use super::{compiler_guard_enabled, has_strike, is_guarded_fault, marks_prior_draw, next_bad_line, parse_bad_keys};

    const FP: &str = "0123456789abcdef";
    const OTHER_FP: &str = "fedcba9876543210";
    const KEY: &str = "00112233445566778899aabbccddeeff";
    const AMDXC: (u64, u64) = (0x7ff8_0000_0000, 0x7ff8_0200_0000);

    #[test]
    fn the_guard_is_on_for_windows_amd_by_default_and_honours_explicit_overrides() {
        assert!(compiler_guard_enabled(None, true));
        assert!(compiler_guard_enabled(Some(""), true));
        assert!(!compiler_guard_enabled(None, false)); // NVIDIA, Intel, Wine: untouched
        assert!(!compiler_guard_enabled(Some("  "), false));
        for off in ["0", "off", " OFF ", "false", "No"] {
            assert!(!compiler_guard_enabled(Some(off), true), "{off:?}");
        }
        for on in ["1", "on", "true", "yes"] {
            assert!(compiler_guard_enabled(Some(on), false), "{on:?}");
        }
    }

    #[test]
    fn only_an_access_violation_inside_amdxc64_on_a_guarded_worker_is_caught() {
        let rip = AMDXC.0 + 0x861b9f;
        assert!(is_guarded_fault(true, 0x8, rip, AMDXC, 0));
        assert!(is_guarded_fault(true, 0xfff8, AMDXC.1 - 1, AMDXC, 63));
        // Indexed write off a null pointer (e.g. RDNA2 amdxc64.dll+0xd5aab0 writing 0x2000000c).
        assert!(is_guarded_fault(true, 0x2000_000c, AMDXC.0 + 0xd5aab0, AMDXC, 0));
        // not an access violation, outside the module, no slot
        assert!(!is_guarded_fault(false, 0x8, rip, AMDXC, 0));
        assert!(!is_guarded_fault(true, 0x8, AMDXC.0 - 1, AMDXC, 0));
        assert!(!is_guarded_fault(true, 0x8, AMDXC.1, AMDXC, 0));
        assert!(!is_guarded_fault(true, 0x8, rip, AMDXC, 64));
        // not installed (no module range): nothing is caught
        assert!(!is_guarded_fault(true, 0x8, rip, (0, 0), 0));
    }

    #[test]
    fn a_first_crash_is_a_strike_and_a_second_with_the_same_build_and_driver_leaves_it_out() {
        let first = next_bad_line("", KEY, FP, "[a]");
        assert!(first.starts_with("# strike "));
        assert!(has_strike(&first, KEY, FP));
        assert!(parse_bad_keys(&first, FP).is_empty(), "a strike alone leaves nothing out");
        let second = next_bad_line(&first, KEY, FP, "[a]");
        let listed = format!("{first}\n{second}\n");
        assert!(parse_bad_keys(&listed, FP).contains(KEY));
    }

    #[test]
    fn a_new_build_or_driver_starts_the_list_over() {
        let first = next_bad_line("", KEY, OTHER_FP, "[a]");
        assert!(!has_strike(&first, KEY, FP));
        assert!(next_bad_line(&first, KEY, FP, "[a]").starts_with("# strike "));
        let listed = format!("{KEY} fp={OTHER_FP} ended the compiler in two runs: [a]\n");
        assert!(parse_bad_keys(&listed, OTHER_FP).contains(KEY));
        assert!(parse_bad_keys(&listed, FP).is_empty());
    }

    #[test]
    fn comments_blank_lines_and_lines_without_a_fingerprint_leave_nothing_out() {
        let listed = format!("\n# a note\n   \n{KEY}\n{KEY} not-a-fingerprint\n");
        assert!(parse_bad_keys(&listed, FP).is_empty());
    }

    #[test]
    fn a_creation_drawn_in_an_earlier_run_is_marked_before_it_is_queued() {
        assert!(marks_prior_draw(false, true));
        assert!(!marks_prior_draw(false, false));
        assert!(!marks_prior_draw(true, true), "compute pipelines are always kept");
    }

    #[test]
    fn ready_chime_policy_and_wav_header() {
        use std::time::Duration;
        assert!(super::compile_sound_enabled_for(None));
        assert!(super::compile_sound_enabled_for(Some("1")));
        assert!(!super::compile_sound_enabled_for(Some("0")));
        assert!(!super::compile_sound_enabled_for(Some("off")));
        assert!(super::should_play_ready_chime(0, Duration::from_secs(1), true));
        assert!(!super::should_play_ready_chime(0, Duration::from_secs(20), false));
        assert!(!super::should_play_ready_chime(50, Duration::from_secs(2), false));
        assert!(super::should_play_ready_chime(50, Duration::from_secs(6), false));
        let wav = super::build_ready_chime_wav();
        assert_eq!(&wav[0..4], b"RIFF");
        assert_eq!(&wav[8..16], b"WAVEfmt ");
        assert_eq!(&wav[36..40], b"data");
        assert!(wav.len() > 20_000);
    }
}
