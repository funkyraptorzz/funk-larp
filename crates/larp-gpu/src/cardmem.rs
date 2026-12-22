//! The card's memory as one budget for the whole layer: what the system
//! allows, what the layer aims to stay under, and what each pool may be
//! asked to give up for it.
//!
//! The system accounts a budget of the card's own memory to the process and
//! does not refuse what goes past it: it moves the excess to the PC's
//! memory, the card then reads it from there, and frames take seconds until
//! the device is removed (two release runs on a card with a budget of
//! 7.1 GB, as a Series S: 11.8 and 13.6 GB in use at the removal). Nothing
//! of the title's sizes itself by the host's card (its budgets are constants
//! by console), so the bound is the layer's to keep. `crate::hostmem` is
//! the account of what each pool holds; this module is what is done with it.
//!
//! **The figures.** The system's budget and use ([`figures`]) are asked once
//! a frame and held: every reader in a frame goes by the same figures, and
//! a copy made on a title thread costs no call into the system. The launch
//! may name a lower budget (`larp run --card-budget`, [`ask`]): for a
//! card other programs share, and for a run on a large card that is to
//! behave as a small one.
//!
//! **The target** is the budget less a margin ([`Figures::target`]): the
//! system's budget moves by hundreds of MB while a title runs, and what no
//! pool names (the runtime's and the driver's own) grows with it. The layer
//! aims to keep the use at or under the target.
//!
//! **The classes.** A pool is of one class ([`Class`]), which says what is
//! done with it when the use nears the target, in this order:
//! - a cache is dropped (the kept mip textures, `crate::mips` `Store::trim`;
//!   free space of the layer's heaps);
//! - what can be placed in the PC's memory instead is placed there
//!   ([`may_place`], asked when a copy is made);
//! - the title's own demand is left to the title, which bounds it by its
//!   stream budget: that budget stepped down while the world ran had the
//!   title retry refused loads tens of thousands of times a frame and shed
//!   slowly, so nothing here moves it; the player can ask for coarser
//!   streamed textures (the texture detail, [`ask_texture_drop`]), and the
//!   streaming pressure ([`Pressure`]) thins far textures first while the
//!   pool refuses or the card is past its target, which the title then
//!   streams by its own level choice;
//! - the rest is required and is never refused.
//!
//! What was given up is counted in every build and said with the account's
//! line ([`line`]).
//!
//! **Lifeboat** ([`lifeboat`], `LARP_LIFEBOAT`) watches how near the use is
//! to the budget and how fast it closes, and says what it would give up.

use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::time::{Duration, Instant};

use crate::hostmem::Pool;

pub(crate) mod lifeboat;
pub(crate) mod placeline;
pub(crate) mod reserve;
pub(crate) mod trim;

/// What may be done with a pool's memory when the use nears the target
/// (module comment), in the order it is done.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(usize)]
pub(crate) enum Class {
    /// Held to save work, made again from what the title or the layer still
    /// has: dropped first.
    Cache = 0,
    /// On the card for speed, with a variant in the PC's memory.
    Placeable,
    /// What the title streams, bounded by its own stream budget.
    TitleDemand,
    /// What the title's frame cannot do without.
    Required,
}

/// Every class, in [`Class`]'s order, with its name in the line.
pub(crate) const CLASSES: [(Class, &str); 4] = [
    (Class::Cache, "cache"),
    (Class::Placeable, "placeable"),
    (Class::TitleDemand, "the title's streaming"),
    (Class::Required, "required"),
];

/// The class of `pool`'s memory on the card. The streamed textures are two
/// classes in one pool: the kept ones are a cache, counted apart by the
/// caller (`crate::mips::kept_bytes`).
pub(crate) fn class(pool: Pool) -> Class {
    match pool {
        Pool::Streamed | Pool::Geometry => Class::TitleDemand,
        Pool::Copies | Pool::Bind => Class::Placeable,
        Pool::Textures
        | Pool::FedHeap
        | Pool::RayTracing
        | Pool::FrameGen
        | Pool::Sharpen
        | Pool::RayReconstruction
        | Pool::Upload
        | Pool::ReadBack
        | Pool::Diagnostics
        | Pool::AliasPool => Class::Required,
    }
}

/// The budget the launch asked for, in bytes; 0: the system's.
static ASKED: AtomicU64 = AtomicU64::new(0);

/// The launch names a budget of the card's memory (`larp run
/// --card-budget`), in bytes: it takes the place of the system's where it
/// is lower. Call before the title runs.
pub fn ask(budget: Option<u64>) {
    ASKED.store(budget.unwrap_or(0), Relaxed);
    if let Some(b) = budget {
        tracing::info!("card memory: budget {} MB (--card-budget); the lower of it and the system's holds", b >> 20);
    }
}

/// The budget the layer goes by, of the system's: the lowest of it, the
/// launch's where one is named, and the simulation's (`LARP_LIFEBOAT=8gb-sim`).
fn budget_of(system: u64) -> u64 {
    budget_under(system, ASKED.load(Relaxed), lifeboat::mode())
}

fn budget_under(system: u64, asked: u64, mode: lifeboat::Mode) -> u64 {
    mode.budget(if asked == 0 { system } else { system.min(asked) })
}

/// The card's memory as the layer goes by it, in bytes.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Figures {
    /// The budget: the system's, or the launch's or the simulation's where
    /// that is lower ([`budget_of`]).
    pub(crate) budget: u64,
    /// The system's own budget.
    pub(crate) system: u64,
    /// The card's own memory in use, by the system's count.
    pub(crate) used: u64,
}

impl Figures {
    /// What the layer aims to stay under: the budget less a sixteenth of
    /// it, at least [`MARGIN_LEAST`] (restored from v1.4 so 8 GB cards keep
    /// ~214 MiB more headroom before hitting WDDM shared-RAM spill).
    pub(crate) fn target(&self) -> u64 {
        self.budget.saturating_sub((self.budget / 16).max(MARGIN_LEAST))
    }

    /// Respect a lower launch budget. A zero DXGI budget gives no usable limit.
    pub(crate) fn over_budget(&self) -> bool {
        self.budget != 0 && self.used > self.budget
    }

    /// Cap card-only pressure at [`CARD_OVER_MOST`] (level 2) so normal play
    /// never degrades nearest band-3 textures (roads, sidewalks, cars right
    /// in front of the camera).
    pub(crate) fn pressure_floor(&self) -> u32 {
        if self.budget != 0 && self.used > self.target() {
            CARD_OVER_MOST
        } else {
            0
        }
    }

    /// The free space the streamed textures' heaps are held at while the
    /// use is near the target (`crate::mips` `Store::trim`): what the
    /// textures of the next frames take with no heap made. A sixteenth of
    /// the budget, between [`RESERVE_LEAST`] and [`RESERVE_MOST`]; `LARP_CARD_RESERVE_MB`
    /// in its place where set ([`reserve_switch`]).
    pub(crate) fn reserve(&self) -> u64 {
        reserve_switch().unwrap_or_else(|| (self.budget / 16).clamp(RESERVE_LEAST, RESERVE_MOST))
    }
}

/// `LARP_CARD_RESERVE_MB=<n>` (dev, from GIMZZY's larp fork v3.0.0; MB, 1 to 4096): the
/// texture heaps' reserve near the target is n MB, no clamp, in place of a sixteenth of the
/// budget. Unset, `0` or anything else: today's. Read once. (GIMZZY's `report` line needs its
/// texture heap counts, which this tree does not have; not ported.)
fn reserve_switch() -> Option<u64> {
    static SET: std::sync::OnceLock<Option<u64>> = std::sync::OnceLock::new();
    *SET.get_or_init(|| {
        let v = std::env::var("LARP_CARD_RESERVE_MB").unwrap_or_default();
        let mb = parse_reserve_mb(&v);
        match mb {
            Some(mb) => tracing::info!("LARP_CARD_RESERVE_MB={mb}: the texture heaps' reserve near the target is {mb} MB"),
            None if !matches!(v.trim(), "" | "0" | "off") => {
                tracing::warn!("LARP_CARD_RESERVE_MB: {v:?} is not 1-4096 MB; off");
            }
            None => {}
        }
        mb.map(|mb| mb << 20)
    })
}

fn parse_reserve_mb(v: &str) -> Option<u64> {
    v.trim().parse::<u64>().ok().filter(|mb| (1..=4096).contains(mb))
}

#[cfg(test)]
#[test]
fn reserve_mb_parses_in_range_only() {
    assert_eq!(parse_reserve_mb(" 512 "), Some(512));
    assert_eq!(parse_reserve_mb("4096"), Some(4096));
    assert_eq!(parse_reserve_mb("0"), None);
    assert_eq!(parse_reserve_mb("4097"), None);
    assert_eq!(parse_reserve_mb("report"), None);
}

/// The least margin between the budget and the target (v1.4 default: 256 MiB).
const MARGIN_LEAST: u64 = 256 << 20;
/// The bounds of [`Figures::reserve`].
const RESERVE_LEAST: u64 = 256 << 20;
const RESERVE_MOST: u64 = 1 << 30;

/// How long figures are held when no frame begins (a load).
const HELD: Duration = Duration::from_millis(50);

/// The last look at the system: the frame and the time of it, what it
/// gave, and the bytes of the streamed textures' heaps then.
struct Look {
    frame: u64,
    at: Option<Instant>,
    figures: Option<Figures>,
    heaps: u64,
    placed: u64,
}

static LOOK: Mutex<Look> = Mutex::new(Look { frame: 0, at: None, figures: None, heaps: 0, placed: 0 });

/// The card's room under the target at the last look, in bytes: the target
/// less the use, 0 past it; `u64::MAX` before a look or where the system
/// reports no figures ([`room`]).
static ROOM: AtomicU64 = AtomicU64::new(u64::MAX);

/// The card's room under the target as of the last look ([`ROOM`]), without a
/// look: for a caller under a lock of the title's, which a look (this
/// module's lock, the system's figures, the heaps' count) must not be taken
/// under (`crate::pager`'s `#2203` streaming-pause loan).
pub(crate) fn room() -> u64 {
    ROOM.load(Relaxed)
}

/// The figures of this frame and the streamed textures' heaps' bytes at the
/// look that gave them; the system is asked at the first call of a frame
/// (and after [`HELD`] where none begins). `None`: the system reports none,
/// or no host is made yet (the frame line's telemetry asks too, and must
/// not make one).
fn look() -> (Option<Figures>, u64) {
    let (figures, heaps, reserve_update) = {
        let mut l = LOOK.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let reserve_update = refresh_look(&mut l);
        (l.figures, l.heaps, reserve_update)
    };
    if let Some((host, system, target)) = reserve_update {
        // Call DXGI SetVideoMemoryReservation outside the LOOK lock so other
        // cardmem callers never block behind the driver call.
        reserve::looked(host, system, target);
    }
    (figures, heaps)
}

fn refresh_look(l: &mut Look) -> Option<(&'static crate::host::Host, u64, u64)> {
    // Before the look is kept: a later caller with a host gets its own.
    let host = crate::host::host_if_initialized()?;
    let frame = crate::frame::current();
    if l.at.is_some_and(|at| l.frame == frame && at.elapsed() < HELD) {
        return None;
    }
    l.figures = host.video_memory().map(|[system, used, ..]| Figures { budget: budget_of(system), system, used });
    let mut reserve_update = None;
    if let Some(f) = l.figures {
        lifeboat::observe(f.budget, f.used);
        reserve_update = Some((host, f.system, f.target()));
    }
    l.heaps = crate::texheap::bytes().map_or(0, |[heaps, _]| heaps);
    ROOM.store(pressure_figures(l.figures).map_or(u64::MAX, |f| f.target().saturating_sub(f.used)), Relaxed);
    l.placed = 0;
    (l.frame, l.at) = (frame, Some(Instant::now()));
    add(LOOKS, 1);
    if pressure_figures(l.figures).is_some_and(|f| f.used > f.target()) {
        add(LOOKS_OVER, 1);
    }
    reserve_update
}

/// The figures where they give a limit: a zero DXGI budget (seen under
/// Wine/Proton and on some drivers early on) gives none, and is taken as no
/// figures for pressure, room and growth (target 0 would read as always
/// over). The raw sample stays for accounting (19c68e65).
fn pressure_figures(card: Option<Figures>) -> Option<Figures> {
    card.filter(|f| f.budget != 0)
}

/// Sample after a large allocation without resetting this frame's placement accounting.
pub(crate) fn fresh_figures() -> Option<Figures> {
    let host = crate::host::host_if_initialized()?;
    host.video_memory().map(|[system, used, ..]| Figures { budget: budget_of(system), system, used })
}

/// The card's memory as the layer goes by it this frame; `None`: the
/// system reports no figures.
pub(crate) fn figures() -> Option<Figures> {
    look().0
}

/// The texture detail the player asked for (`larp_game` `settings.rs`
/// `Target::TextureDetail`): how many levels below the title's choice every
/// streamed texture is asked for, 0 to 2. The title's own band choice is
/// replaced whole by one that takes this many bands off its answer
/// (`apps/larp` `hooks.rs` `stream_band`); the title then drops the
/// levels through its own jobs and sets its own views. Textures loaded
/// whole with their resource have no bands and keep every level.
static TEXTURE_DROP: AtomicU64 = AtomicU64::new(0);

/// Whether the title's band choice is the layer's (`stream_band` placed).
static TEXTURE_DROP_PLACED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// The player's texture detail: `levels` below the title's choice.
pub fn ask_texture_drop(levels: u32) {
    let levels = levels.min(MOST_TEXTURE_DROP);
    if TEXTURE_DROP.swap(u64::from(levels), Relaxed) != u64::from(levels) {
        tracing::info!("card memory: streamed textures {levels} levels below the title's choice");
    }
}

/// The most levels [`ask_texture_drop`] takes: the bands are four, and the
/// coarsest stays.
const MOST_TEXTURE_DROP: u32 = 2;

/// The levels below the title's choice; read at every band the title
/// chooses.
pub fn texture_drop() -> u32 {
    TEXTURE_DROP.load(Relaxed) as u32
}

/// Opt-in automatic streaming-pressure mip thinning (`LARP_STREAM_PRESSURE=1`).
/// Off by default (restores v1.4 behavior so 8 GB GPUs never get automatic
/// blurry roads/cars; manual F10 Texture Detail still applies).
fn stream_pressure_on() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| {
        let on = std::env::var("LARP_STREAM_PRESSURE")
            .ok()
            .is_some_and(|v| matches!(v.trim().to_ascii_lowercase().as_str(), "1" | "on" | "true"));
        tracing::info!(
            on,
            "card memory: automatic streaming-pressure mip thinning (LARP_STREAM_PRESSURE, opt-in)"
        );
        on
    })
}

/// The levels below the title's choice for a texture the title put in
/// `band` (0 the coarsest, 3 the finest and nearest): the player's texture
/// detail, or the streaming pressure's where `LARP_STREAM_PRESSURE=1` asks
/// for more ([`Pressure`]).
pub fn band_drop(band: u32) -> u32 {
    BAND_CALLS.fetch_add(1, Relaxed);
    let auto = if stream_pressure_on() {
        adaptive_drop(PRESSURE_LEVEL.load(Relaxed) as u32, band)
    } else {
        0
    };
    texture_drop().max(auto)
}

/// Bands chosen since the start, for the pressure's periodic line.
static BAND_CALLS: AtomicU64 = AtomicU64::new(0);

/// The levels the streaming pressure `level` takes off a texture in `band`:
/// the farthest bands first, the nearest last, so what is in front of the
/// camera keeps its detail longest (the nearest stays whole through level 3
/// and drops one level at most).
///
/// | level | bands 0-1 (far) | band 2 | band 3 (near) |
/// |-------|-----------------|--------|---------------|
/// | 0     | 0               | 0      | 0             |
/// | 1     | 1               | 0      | 0             |
/// | 2     | 1               | 1      | 0             |
/// | 3     | 2               | 1      | 0             |
/// | 4     | 2               | 2      | 1             |
pub(crate) fn adaptive_drop(level: u32, band: u32) -> u32 {
    let far = band <= 1;
    match level {
        0 => 0,
        1 => u32::from(far),
        2 => u32::from(band <= 2),
        3 => {
            if far {
                2
            } else {
                u32::from(band == 2)
            }
        }
        _ => {
            if band <= 2 {
                MOST_TEXTURE_DROP
            } else {
                1
            }
        }
    }
}

/// The streaming pressure: how far the streamed textures are thinned below
/// the title's choice, by distance ([`adaptive_drop`]), so the title's
/// streamed pool and the card hold what is near and needed now.
///
/// The title's streaming is sized for a console's memory. On a small card
/// its pool fills, and the title then retries the loads refused at the
/// pool's budget without end: tens of millions of refusals a minute, each
/// under its pager's lock, the CPU spent on them and the refused models
/// (roads, faces) and their lighting left out (#3080). Thinning far textures
/// gives that room back to what is near, which the title then streams by its
/// own jobs; its own priorities and prefetch by motion stay its own.
///
/// Stepped once a frame: up one level after [`RAISE_FRAMES`] frames in a row
/// with refusals at the pool's budget or the card's use past its target;
/// down one after a calm of [`LOWER_FRAMES`] frames (no refusals, the pool
/// under nine tenths of its budget, the card under its target), the calm
/// asked for doubling each time a lowering is undone soon after
/// ([`BOUNCE_FRAMES`]), up to [`MOST_BOUNCES`] doublings. The levels above
/// [`CARD_OVER_MOST`], which only refusals reach, come down one after each
/// [`LOWER_EMERGENCY_FRAMES`] frames without any, however full the pool: a
/// pool lowered for a small card stays nearly full, and would otherwise keep
/// the textures thinned for good. A card with room
/// stays at level 0: nothing changes there.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Pressure {
    pub(crate) level: u32,
    /// Frames in a row under pressure, and calm.
    hot: u32,
    calm: u32,
    /// Lowerings undone soon after, which lengthen the calm asked for.
    bounces: u32,
    /// Frames since the last lowering (saturating).
    since_lower: u32,
}

/// One frame's figures for [`Pressure::step`].
#[derive(Debug, Clone, Copy)]
pub(crate) struct Sample {
    /// Hand-outs refused at the pool's budget or for room since the last step.
    pub(crate) refused: u64,
    /// The pool's use in thousandths of its budget.
    pub(crate) pool_milli: u64,
    /// The level the card alone asks for ([`Figures::pressure_floor`]), or
    /// zero without a usable budget.
    pub(crate) card_floor: u32,
}

pub(crate) const MOST_PRESSURE: u32 = 4;
/// The most the card past its target raises the pressure to (far and middle
/// bands thinned, the nearest whole).
const CARD_OVER_MOST: u32 = 2;
const RAISE_FRAMES: u32 = 8;
const LOWER_FRAMES: u32 = 450;
/// The calm asked for above [`CARD_OVER_MOST`] ([`Pressure`]).
const LOWER_EMERGENCY_FRAMES: u32 = 120;
const BOUNCE_FRAMES: u32 = 300;
const MOST_BOUNCES: u32 = 3;

impl Default for Pressure {
    fn default() -> Self {
        Self::NEW
    }
}

impl Pressure {
    /// At level 0, with no lowering behind it.
    const NEW: Pressure = Pressure { level: 0, hot: 0, calm: 0, bounces: 0, since_lower: u32::MAX };

    /// Steps by one frame's figures; the new level if it changed.
    pub(crate) fn step(&mut self, s: Sample) -> Option<u32> {
        self.since_lower = self.since_lower.saturating_add(1);
        // Cap refusal-driven pressure at CARD_OVER_MOST (level 2) so normal
        // streaming refusals never degrade nearest band-3 roads/cars.
        let floor = if s.refused > 0 { s.card_floor.max(CARD_OVER_MOST) } else { s.card_floor };
        if self.level < floor {
            self.calm = 0;
            self.hot += 1;
            if self.hot >= RAISE_FRAMES {
                self.hot = 0;
                if self.since_lower <= BOUNCE_FRAMES {
                    self.bounces = (self.bounces + 1).min(MOST_BOUNCES);
                }
                self.level += 1;
                return Some(self.level);
            }
            return None;
        }
        self.hot = 0;
        if self.level == floor {
            // Still at what the card asks for: hold, and restart the calm.
            self.calm = 0;
            return None;
        }
        if self.level > CARD_OVER_MOST {
            self.calm += 1;
            if self.calm >= LOWER_EMERGENCY_FRAMES {
                self.calm = 0;
                self.level -= 1;
                self.since_lower = 0;
                return Some(self.level);
            }
            return None;
        }
        if s.pool_milli >= 900 {
            // Full but taking what it asks: hold.
            self.calm = 0;
            return None;
        }
        self.calm += 1;
        if self.level > 0 && self.calm >= LOWER_FRAMES << self.bounces {
            self.calm = 0;
            self.level -= 1;
            self.since_lower = 0;
            if self.level == 0 {
                self.bounces = self.bounces.saturating_sub(1);
            }
            return Some(self.level);
        }
        None
    }
}

/// [`Pressure::level`], read at every band.
static PRESSURE_LEVEL: AtomicU64 = AtomicU64::new(0);
/// The frame the pressure was last stepped in.
static PRESSURE_FRAME: AtomicU64 = AtomicU64::new(u64::MAX);
/// The pressure and the refusal count at its last step.
static PRESSURE: Mutex<(Pressure, u64)> = Mutex::new((Pressure::NEW, 0));

/// Steps the pressure once for the title's frame `frame`; called as the
/// frame begins (`crate::frame`). A second call for the same frame does
/// nothing.
pub(crate) fn pressure_tick(frame: u64) {
    let last = PRESSURE_FRAME.load(Relaxed);
    if last == frame || PRESSURE_FRAME.compare_exchange(last, frame, Relaxed, Relaxed).is_err() {
        return;
    }
    // An idle spare heap of placed buffers goes back while the card is at
    // its target (`crate::heaps`; VODKA v0.6.1), whatever the card's size.
    crate::heaps::trim_idle_card_spare();
    spill_guard();
    repromote_after_spill();
    // Before the pager's sample: there is none until the title's pool is known.
    lifeboat::tick();
    let Some((refused_total, used, budget)) = crate::pager::pressure_sample() else { return };
    let Ok(mut g) = PRESSURE.try_lock() else { return };
    let (p, seen) = &mut *g;
    let refused = refused_total.saturating_sub(*seen);
    *seen = refused_total;
    let card_floor = figures().as_ref().map_or(0, Figures::pressure_floor);
    let card_over = card_floor != 0;
    let pool_milli = if budget == 0 { 0 } else { (u128::from(used) * 1000 / u128::from(budget)) as u64 };
    if frame % 600 == 0 {
        tracing::debug!(
            level = p.level,
            pool_mb = used >> 20,
            budget_mb = budget >> 20,
            refused,
            card_over,
            bands = BAND_CALLS.load(Relaxed),
            "streaming pressure"
        );
    }
    if let Some(level) = p.step(Sample { refused, pool_milli, card_floor }) {
        PRESSURE_LEVEL.store(u64::from(level), Relaxed);
        tracing::info!(
            level,
            pool_mb = used >> 20,
            budget_mb = budget >> 20,
            refused,
            card_over,
            card_over_budget = card_floor == MOST_PRESSURE,
            "streaming pressure: far streamed textures thinned to level {level} of {MOST_PRESSURE} (0: as the title \
             chooses); the nearest keep their detail longest"
        );
    }
    drop(g);
    // The pool's budget follows a new scene's demand while the card has room
    // under its target (`crate::pager`, "The elastic budget").
    // A zero budget keeps the pool's size (no shrink to a target of 0).
    if let Some(f) = pressure_figures(figures()) {
        crate::pager::elastic_tick(f.used, f.target());
    }
}

// ---------------------------------------------------------------------------
// The sustained WDDM spill guard (after larp-more-better v0.6.3, GPL-3.0,
// `cardmem.rs` `WddmSpillGuard`).
//
// On an 8-16 GB card a use past the system's own budget for frame after frame
// is WDDM demoting the frame's resources over PCIe: p99 hitches. Past
// [`SPILL_SUSTAINED_FRAMES`] frames in a row it is said once, and the layer's
// disposable card memory goes at once (idle placed-buffer heaps, idle GPU
// detile scratch), at most every [`SPILL_TRIM_COOLDOWN_FRAMES`] frames while
// it lasts. Nothing a resource of the title's or the GPU uses goes: only
// heaps and arenas no live resource is in. The per-frame trims (one heap a
// frame after a second over budget) stay as they are. `LARP_SPILL_GUARD=0`:
// off.
// ---------------------------------------------------------------------------

/// The guard's cards: from 7 through 17 GiB of dedicated memory (smaller
/// cards are always tight and are handled by the tight-budget paths; larger
/// ones do not spill from the layer's spares).
const SPILL_GUARD_MIN_DEDICATED: u64 = 7 << 30;
const SPILL_GUARD_MAX_DEDICATED: u64 = 17 << 30;
/// Frames in a row past the system's budget before the guard acts.
const SPILL_SUSTAINED_FRAMES: u32 = 12;
/// Frames between two of its trims while the spill lasts.
const SPILL_TRIM_COOLDOWN_FRAMES: u32 = 30;

const fn spill_guard_eligible(dedicated: u64) -> bool {
    dedicated >= SPILL_GUARD_MIN_DEDICATED && dedicated <= SPILL_GUARD_MAX_DEDICATED
}

/// What one frame's look asks of the guard.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
struct SpillAction {
    /// Say the sustained spill (once a run).
    warn: bool,
    /// Trim now.
    trim: bool,
    /// Frames in a row past the budget.
    sustained: u32,
}

#[derive(Debug, Default)]
struct SpillGuard {
    over_streak: u32,
    cooldown: u32,
    warned: bool,
}

impl SpillGuard {
    const NEW: SpillGuard = SpillGuard { over_streak: 0, cooldown: 0, warned: false };

    /// One frame's look: `used` against the system's own budget `system`
    /// (not a launch-lowered one: past it WDDM demotes) on a card of
    /// `dedicated` bytes.
    fn observe(&mut self, dedicated: u64, system: u64, used: u64) -> SpillAction {
        if !spill_guard_eligible(dedicated) {
            self.over_streak = 0;
            return SpillAction::default();
        }
        if system == 0 || used <= system {
            self.over_streak = 0;
            self.cooldown = self.cooldown.saturating_sub(1);
            return SpillAction::default();
        }
        self.over_streak = self.over_streak.saturating_add(1);
        if self.over_streak < SPILL_SUSTAINED_FRAMES {
            return SpillAction { sustained: self.over_streak, ..SpillAction::default() };
        }
        let warn = !std::mem::replace(&mut self.warned, true);
        let trim = self.cooldown == 0;
        if trim {
            self.cooldown = SPILL_TRIM_COOLDOWN_FRAMES;
        } else {
            self.cooldown -= 1;
        }
        SpillAction { warn, trim, sustained: self.over_streak }
    }
}

#[cfg(test)]
mod spill_guard_tests {
    use super::*;

    const GIB: u64 = 1 << 30;

    #[test]
    fn only_8_to_16_gb_class_cards_are_guarded() {
        assert!(!spill_guard_eligible(6 * GIB));
        assert!(spill_guard_eligible(7 * GIB));
        assert!(spill_guard_eligible(12 * GIB));
        assert!(spill_guard_eligible(16_376 << 20));
        assert!(!spill_guard_eligible(24 * GIB));
        let mut g = SpillGuard::NEW;
        for _ in 0..100 {
            assert_eq!(g.observe(24 * GIB, 20 * GIB, 23 * GIB), SpillAction::default());
        }
    }

    #[test]
    fn a_sustained_spill_warns_once_and_trims_with_a_cooldown() {
        let (card, budget, over) = (8 * GIB, 7 * GIB, 7 * GIB + (300 << 20));
        let mut g = SpillGuard::NEW;
        for frame in 1..SPILL_SUSTAINED_FRAMES {
            let a = g.observe(card, budget, over);
            assert!(!a.warn && !a.trim, "frame {frame}");
            assert_eq!(a.sustained, frame);
        }
        let a = g.observe(card, budget, over);
        assert!(a.warn && a.trim);
        // The cooldown: no trim for SPILL_TRIM_COOLDOWN_FRAMES frames, no warning again.
        for _ in 0..SPILL_TRIM_COOLDOWN_FRAMES {
            let a = g.observe(card, budget, over);
            assert!(!a.warn && !a.trim);
        }
        let a = g.observe(card, budget, over);
        assert!(a.trim && !a.warn);
    }

    #[test]
    fn a_frame_back_under_the_budget_restarts_the_count() {
        let (card, budget) = (12 * GIB, 11 * GIB);
        let mut g = SpillGuard::NEW;
        for _ in 0..SPILL_SUSTAINED_FRAMES - 1 {
            g.observe(card, budget, budget + 1);
        }
        assert_eq!(g.observe(card, budget, budget), SpillAction::default());
        for _ in 0..SPILL_SUSTAINED_FRAMES - 1 {
            assert!(!g.observe(card, budget, budget + 1).trim);
        }
        assert!(g.observe(card, budget, budget + 1).trim);
        // No budget reported: never over.
        let mut g = SpillGuard::NEW;
        for _ in 0..100 {
            assert!(!g.observe(card, 0, budget).trim);
        }
    }
}

/// `LARP_SPILL_GUARD` (default on): whether [`spill_guard`] acts.
fn spill_guard_on() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    crate::perf_flags::env_bool(&ON, "LARP_SPILL_GUARD", "sustained WDDM VRAM spill guard")
}

/// Proactive tight-VRAM trim threshold: percentage of the OS budget (`92%`) at
/// which idle card spares are released before WDDM starts PCIe demotion (e.g.
/// `~13.2 GiB` of `14.4 GiB` on a 16 GB card running FG + Frame Warp).
const SPILL_TIGHT_PCT: u64 = 92;
/// Cooldown (frames) between proactive tight-VRAM spare trims (`~4 s` at 30 fps).
const SPILL_TIGHT_COOLDOWN_FRAMES: u32 = 120;

#[derive(Debug, Default)]
struct TightTrimGuard {
    streak: u32,
    cooldown: u32,
}

impl TightTrimGuard {
    const NEW: TightTrimGuard = TightTrimGuard { streak: 0, cooldown: 0 };

    fn observe(&mut self, dedicated: u64, system: u64, used: u64) -> bool {
        if !spill_guard_eligible(dedicated) || system == 0 {
            self.streak = 0;
            return false;
        }
        let threshold = system.saturating_mul(SPILL_TIGHT_PCT) / 100;
        if used < threshold {
            self.streak = 0;
            self.cooldown = self.cooldown.saturating_sub(1);
            return false;
        }
        self.streak = self.streak.saturating_add(1);
        if self.streak < SPILL_SUSTAINED_FRAMES {
            return false;
        }
        if self.cooldown == 0 {
            self.cooldown = SPILL_TIGHT_COOLDOWN_FRAMES;
            true
        } else {
            self.cooldown -= 1;
            false
        }
    }
}

/// Once a frame ([`pressure_tick`], outside every lock of this module): the
/// guard's look, and its trim when it asks.
fn spill_guard() {
    static GUARD: Mutex<SpillGuard> = Mutex::new(SpillGuard::NEW);
    static TIGHT: Mutex<TightTrimGuard> = Mutex::new(TightTrimGuard::NEW);
    if !spill_guard_on() {
        return;
    }
    let Some(host) = crate::host::host_if_initialized() else { return };
    let Some(f) = figures() else { return };
    let dedicated = host.adapter_memory();
    let action = GUARD.lock().unwrap_or_else(std::sync::PoisonError::into_inner).observe(dedicated, f.system, f.used);
    let tight_trim = !action.trim
        && TIGHT
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .observe(dedicated, f.system, f.used);
    if action.warn {
        tracing::warn!(
            used_mb = f.used >> 20,
            budget_mb = f.system >> 20,
            dedicated_mb = dedicated >> 20,
            frames = action.sustained,
            "card memory: past the system's budget frame after frame (WDDM moves resources to system memory: \
             hitches); the layer's idle card memory is given back, and lower ray tracing / texture settings help \
             (said once)"
        );
    }
    if action.trim || tight_trim {
        let heaps = crate::heaps::trim_card_spares_now();
        crate::detile_gpu::trim_idle();
        if action.trim || heaps > 0 {
            tracing::info!(
                used_mb = f.used >> 20,
                budget_mb = f.system >> 20,
                heaps_mb = heaps >> 20,
                proactive = tight_trim,
                "card memory: sustained spill: idle card heaps and detile scratch given back"
            );
        }
    }
}

/// How far under the budget the use must come back before the card heaps are
/// raised again ([`Spill`]).
const SPILL_CLEAR: u64 = 128 << 20;

/// Whether the card's use went over its budget and has not yet come back.
#[derive(Debug, Default)]
struct Spill(bool);

impl Spill {
    /// One look: true once, when a use that was over `budget` is back at
    /// least [`SPILL_CLEAR`] under it.
    fn step(&mut self, used: u64, budget: u64) -> bool {
        if used > budget {
            self.0 = true;
        } else if used.saturating_add(SPILL_CLEAR) <= budget {
            return std::mem::take(&mut self.0);
        }
        false
    }
}

/// What went over the budget may have been demoted to the PC's memory and
/// left there: once there is room again, the card heaps are asked for at the
/// top residency priority again.
fn repromote_after_spill() {
    static SPILL: Mutex<Spill> = Mutex::new(Spill(false));
    let Some(f) = figures() else { return };
    let back = SPILL.lock().unwrap_or_else(std::sync::PoisonError::into_inner).step(f.used, f.budget);
    if back && let Some(host) = crate::host::host_if_initialized() {
        crate::heaps::repromote_card_heaps(&host.device);
        tracing::info!(
            card_mb = f.used >> 20,
            budget_mb = f.budget >> 20,
            "card memory: back under the budget; card heaps asked for at high residency priority again"
        );
    }
}

/// The streaming pressure's level now, for the menu and the panel.
pub fn pressure_level() -> u32 {
    PRESSURE_LEVEL.load(Relaxed) as u32
}

/// The title's band choice is the layer's: [`ask_texture_drop`] reaches it.
pub fn texture_drop_placed() {
    TEXTURE_DROP_PLACED.store(true, Relaxed);
}

/// The texture detail's line for the menu: empty when it takes effect.
pub fn texture_drop_status() -> String {
    if TEXTURE_DROP_PLACED.load(Relaxed) {
        String::new()
    } else {
        larp_core::i18n::text("status.texture_drop_inactive").to_owned()
    }
}

/// Whether the streamed textures' heaps may grow by `bytes`: the use, with
/// what those heaps grew by since the frame's look, stays at or under the
/// target. With no figures (or a zero budget), they may.
pub(crate) fn may_grow(bytes: u64) -> bool {
    may_grow_after(look(), crate::texheap::bytes().map(|[heaps, _]| heaps), bytes)
}

/// [`may_grow`] given the look (figures, heaps' bytes at it) and the heaps'
/// bytes now; summed wide so no figure can wrap.
fn may_grow_after((figures, at_look): (Option<Figures>, u64), heaps: Option<u64>, bytes: u64) -> bool {
    let Some(f) = pressure_figures(figures) else { return true };
    let grown = heaps.map_or(0, |heaps| heaps.saturating_sub(at_look));
    u128::from(f.used) + u128::from(grown) + u128::from(bytes) <= u128::from(f.target())
}

/// Card budget threshold under which [`may_place`] tightens card copy
/// placement so streamed textures and RT structures keep VRAM room.
const PLACE_TIGHT_UNDER: u64 = 9 << 30;
/// Card budget threshold under which active hardware RT tightens
/// [`may_place`] to `68%` (`9..12 GiB` cards).
const PLACE_RT_TIGHT_UNDER: u64 = 12 << 30;
/// Output pixel count above which `< 9 GiB` GPUs reserve extra VRAM headroom
/// for high-resolution render targets (`1440p`/`4K`) when placing optional
/// `Pool::Copies` buffers on the card.
const HIGH_RES_PIXELS: u64 = 2_500_000;
const BASE_1080P_PIXELS: u64 = 1920 * 1080;

/// Maximum card-memory ceiling for [`may_place`] given live `budget` and
/// whether hardware ray tracing is active:
/// - `< 9 GiB` + RT ON: `64%`
/// - `< 9 GiB` + RT OFF: `72%`
/// - `9..12 GiB` + RT ON: `68%`
/// - `>= 9 GiB` + RT OFF (or `>= 12 GiB`): `80%`
pub(crate) fn may_place_cap_with_rt(budget: u64, hw_rt: bool) -> u64 {
    if budget > 0 && budget < PLACE_TIGHT_UNDER {
        let pct = if hw_rt { 64 } else { 72 };
        ((u128::from(budget) * pct) / 100) as u64
    } else if hw_rt && budget > 0 && budget < PLACE_RT_TIGHT_UNDER {
        ((u128::from(budget) * 68) / 100) as u64
    } else {
        (budget / 10) * 8
    }
}

/// Maximum card-memory ceiling for [`may_place`] given live `budget`,
/// whether hardware ray tracing is active, and output `pixels`:
/// reserves `180 MiB` per extra megapixel above 1080p (up to `1200 MiB`,
/// floored at `budget / 3`) on `< 9 GiB` GPUs driving `> 2.5 MP`.
pub(crate) fn may_place_cap_with_rt_res(budget: u64, hw_rt: bool, pixels: u64) -> u64 {
    let base = may_place_cap_with_rt(budget, hw_rt);
    if budget > 0 && budget < PLACE_TIGHT_UNDER && pixels > HIGH_RES_PIXELS {
        let extra_px = pixels.saturating_sub(BASE_1080P_PIXELS);
        let rt_reserve = ((u128::from(extra_px) * (180u128 << 20)) / 1_000_000)
            .min(1200u128 << 20) as u64;
        let floor = (budget / 3).min(base);
        base.saturating_sub(rt_reserve).max(floor)
    } else {
        base
    }
}

pub(crate) fn may_place_cap(budget: u64) -> u64 {
    let cap = may_place_cap_with_rt_res(budget, crate::bvh::hooked(), crate::pager::resolved_output_pixels());
    if budget < SHARE_UNDER && crate::rr::ready() {
        reserve_ray_reconstruction(budget, cap)
    } else {
        cap
    }
}

/// Leave another 512 MiB for NGX and the guide textures, as in VODKA, while
/// keeping the existing placement floor on smaller cards.
fn reserve_ray_reconstruction(budget: u64, cap: u64) -> u64 {
    cap.saturating_sub(512 << 20).max((budget / 3).min(cap))
}

/// Whether a copy of title memory of `bytes` may be made in the card's
/// memory instead of the PC's (`crate::shadow`): with it the use stays
/// under [`may_place_cap`] (`64%` on `< 9 GiB` with RT, `72%` on `< 9 GiB`
/// without RT, `68%` on `9..12 GiB` with RT, `80%` otherwise). Copies are
/// made as the world loads, before its textures and targets are on the card.
/// With no figures, it may. What was allowed since the frame's look is
/// counted with the use: a load makes many copies between two looks.
pub(crate) fn may_place(bytes: u64) -> bool {
    let mut look = LOOK.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    refresh_look(&mut look);
    let Some(f) = look.figures else { return true };
    if bytes > placement_room_since(f, look.placed) {
        return false;
    }
    look.placed += bytes;
    true
}

fn placement_room_since(f: Figures, placed: u64) -> u64 {
    may_place_cap(f.budget).saturating_sub(f.used.saturating_add(placed))
}

fn placement_room() -> u64 {
    let mut look = LOOK.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    refresh_look(&mut look);
    look.figures.map_or(0, |f| placement_room_since(f, look.placed))
}

/// Where card memory counts as pressed for optional pools (the GPU detile
/// scratch arenas): 256 MiB under the target, or the live copy placement
/// cap ([`may_place_cap`]) if that is lower. Adapted from VODKA v0.7.3.
pub(crate) fn compaction_threshold(f: Figures) -> u64 {
    f.target().saturating_sub(256 << 20).min(may_place_cap(f.budget))
}

/// [`compaction_threshold`] without the live RT/resolution inputs: the
/// placement cap with RT off at 1080p, less the Ray Reconstruction reserve
/// when `upscaler` is on a card under [`SHARE_UNDER`].
#[cfg(test)]
pub(crate) fn compaction_threshold_for(f: Figures, upscaler: bool) -> u64 {
    let cap = may_place_cap_with_rt(f.budget, false);
    let cap = if upscaler && f.budget < SHARE_UNDER { reserve_ray_reconstruction(f.budget, cap) } else { cap };
    f.target().saturating_sub(256 << 20).min(cap)
}

/// Whether the card's budget is under [`SHARE_UNDER`] (e.g. 8 GB GPUs),
/// independent of `LARP_ALIAS_SHARE`, fixed by the first figures there are.
pub(crate) fn tight_budget() -> bool {
    static TIGHT: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    match TIGHT.get() {
        Some(&tight) => tight,
        // (Not fixed by a zero budget: that says nothing of the card.)
        None => pressure_figures(figures()).is_some_and(|f| *TIGHT.get_or_init(|| f.budget < SHARE_UNDER)),
    }
}

/// Whether the host copies of the title's alias pool share memory as the
/// title's resources share pages (`crate::poolheap`): on a card whose
/// budget is under [`SHARE_UNDER`]. Sharing saves memory and nothing else,
/// so a card with room keeps a host copy of its own for each resource.
/// Beer RR needs private copies on cards with room, even with an explicit
/// sharing request. A tight card keeps its normal policy and a shared
/// pool prevents the title patches from arming.
pub fn share_pool() -> bool {
    if crate::rrraw::armed() || (crate::rrraw::requested() && crate::rr::ready() && !tight_budget()) {
        return false;
    }
    static ASKED: std::sync::LazyLock<Option<bool>> =
        std::sync::LazyLock::new(|| match std::env::var("LARP_ALIAS_SHARE").as_deref() {
            Ok("1") => Some(true),
            Ok("0") => Some(false),
            _ => None,
        });
    // By the first figures there are, and then for the run: the budget
    // moves while the title runs, and a pool laid out is not taken apart.
    static BY_BUDGET: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    ASKED.unwrap_or_else(|| match BY_BUDGET.get() {
        Some(&share) => share,
        None => figures().is_some_and(|f| *BY_BUDGET.get_or_init(|| f.budget < SHARE_UNDER)),
    })
}

/// The budget under which the alias pool's host copies share memory
/// ([`share_pool`]): as a Series S, with a host copy each, the layer held
/// 9.4 to 9.7 GB on the card. (The system's budget is under the card's
/// size: a card of 10 GB has about 9.)
const SHARE_UNDER: u64 = 10 << 30;

// What was given up and what went past the target, since the last line.
const LOOKS: usize = 0;
const LOOKS_OVER: usize = 1;
/// Kept textures dropped for the target, and their bytes.
pub(crate) const KEPT_DROPPED: usize = 2;
pub(crate) const KEPT_DROPPED_BYTES: usize = 3;
/// Textures placed in a heap made past the target (no room in the heaps
/// there were), and textures larger than a heap, given one of their own.
pub(crate) const PAST_TARGET: usize = 4;
pub(crate) const OWN_HEAP: usize = 5;
/// Streamed textures placed; those of them placed on 4 KiB, and the bytes
/// that took less than the default alignment would have
/// (`crate::texheap`).
pub(crate) const PLACED: usize = 6;
pub(crate) const PLACED_SMALL: usize = 7;
pub(crate) const PLACED_SMALL_SAVED: usize = 8;
const COUNTS: usize = 9;

static COUNT: [AtomicU64; COUNTS] = [const { AtomicU64::new(0) }; COUNTS];

/// Counts `n` of `what` (one of the constants above).
pub(crate) fn add(what: usize, n: u64) {
    COUNT[what].fetch_add(n, Relaxed);
}

/// The budget's part of the account's line (`crate::hostmem` `line`), with
/// `kept` bytes of kept textures and the account `a`; the counts are since
/// the last call.
pub(crate) fn line(a: &crate::hostmem::Account, kept: u64) -> String {
    let c: [u64; COUNTS] = std::array::from_fn(|i| COUNT[i].swap(0, Relaxed));
    let mb = |b: u64| b >> 20;
    let Some(f) = figures() else {
        return "; the card's budget: the system reports no figures, so nothing is bounded".to_owned();
    };
    let mut by = [0u64; CLASSES.len()];
    for (pool, bytes) in a.largest(crate::hostmem::Place::Card) {
        by[class(pool) as usize] += bytes;
    }
    // The kept textures are the streamed pool's cache; the heaps' free
    // space is nobody's.
    let kept = kept.min(by[Class::TitleDemand as usize]);
    by[Class::TitleDemand as usize] -= kept;
    by[Class::Cache as usize] += kept + a.free[crate::hostmem::Place::Card as usize];
    let named: u64 = by.iter().sum();
    by[Class::Required as usize] += f.used.saturating_sub(named);
    let classes = CLASSES.iter().map(|&(class, name)| format!("{name} {}", mb(by[class as usize]))).collect::<Vec<_>>().join(", ");
    let heaps = crate::texheap::blocks().map_or(String::new(), |[blocks, pooled, all]| {
        let [moved, moved_bytes, dropped, no_room] = crate::mips::compacted();
        format!(
            "; the streamed textures' heaps: {blocks} of {} MB, {} MB in heaps of one texture; compacted since the \
             start: {moved} textures moved ({} MB), {dropped} kept ones dropped from sparse heaps, {no_room} moves \
             with no room",
            mb(crate::texheap::block()),
            mb(all.saturating_sub(pooled)),
            mb(moved_bytes)
        )
    });
    let trim_summary = trim::summary_line();
    format!(
        "; the card's budget: target {} of a budget of {}{}, the use {} it by {}; by class: {classes} (what no pool names \
         is with the required){heaps}; since the last line: {} of {} looks over the target, {} kept textures dropped for \
         it ({} MB), {} textures placed in a heap made past it, {} given a heap of their own; of {} streamed textures \
         placed {} on 4 KiB, {} MB less than at 64 KiB{trim_summary}",
        mb(f.target()),
        mb(f.budget),
        match (f.budget < f.system, lifeboat::mode()) {
            (false, _) => "",
            (true, lifeboat::Mode::Sim8Gb) => " (capped: LARP_LIFEBOAT=8gb-sim or --card-budget)",
            (true, _) => " (--card-budget)",
        },
        if f.used > f.target() { "over" } else { "under" },
        mb(f.used.abs_diff(f.target())),
        c[LOOKS_OVER],
        c[LOOKS],
        c[KEPT_DROPPED],
        mb(c[KEPT_DROPPED_BYTES]),
        c[PAST_TARGET],
        c[OWN_HEAP],
        c[PLACED],
        c[PLACED_SMALL],
        mb(c[PLACED_SMALL_SAVED]),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    const PRESSED: Sample = Sample { refused: 1000, pool_milli: 1000, card_floor: 0 };
    const CALM: Sample = Sample { refused: 0, pool_milli: 700, card_floor: 0 };
    const OVER_TARGET: Sample = Sample { card_floor: CARD_OVER_MOST, ..CALM };
    const GIB_T: u64 = 1 << 30;

    #[test]
    fn zero_budget_gives_no_pressure_figures() {
        let invalid = Figures { budget: 0, system: 0, used: 4 * GIB_T };
        assert!(pressure_figures(Some(invalid)).is_none());
        assert!(!invalid.over_budget());
        assert_eq!(invalid.pressure_floor(), 0);
        let valid = Figures { budget: 3 * GIB_T, system: 3 * GIB_T, ..invalid };
        assert!(pressure_figures(Some(valid)).is_some_and(|f| f.used > f.target()));
        assert!(pressure_figures(None).is_none());
    }

    #[test]
    fn heap_growth_allowed_on_zero_budget_and_never_wraps() {
        let f = Figures { budget: 8 * GIB_T, system: 8 * GIB_T, used: 6 * GIB_T };
        let room = f.target() - f.used;
        let grown = 64 << 20;
        let at_look = GIB_T;
        let heaps = Some(at_look + grown);
        assert!(may_grow_after((Some(f), at_look), heaps, room - grown));
        assert!(!may_grow_after((Some(f), at_look), heaps, room - grown + 1));
        // A zero budget (target 0) used to refuse every growth.
        let zero = Figures { budget: 0, system: 0, used: 6 * GIB_T };
        assert!(may_grow_after((Some(zero), at_look), heaps, GIB_T));
        // No figures: the system reports none, so growth is allowed.
        assert!(may_grow_after((None, at_look), heaps, u64::MAX));
        // Huge figures do not wrap into a pass.
        let huge = Figures { budget: u64::MAX, system: u64::MAX, used: u64::MAX - 1 };
        assert!(!may_grow_after((Some(huge), 0), Some(u64::MAX), u64::MAX));
    }

    fn run(p: &mut Pressure, s: Sample, frames: u32) -> Vec<u32> {
        (0..frames).filter_map(|_| p.step(s)).collect()
    }

    #[test]
    fn far_bands_are_thinned_first_and_the_nearest_last() {
        for level in 0..=MOST_PRESSURE {
            for band in 0..3 {
                assert!(adaptive_drop(level, band) >= adaptive_drop(level, band + 1), "level {level} band {band}");
            }
            if level < MOST_PRESSURE {
                for band in 0..=3 {
                    assert!(adaptive_drop(level, band) <= adaptive_drop(level + 1, band));
                }
            }
        }
        assert_eq!((0..=3).map(|b| adaptive_drop(0, b)).collect::<Vec<_>>(), [0, 0, 0, 0]);
        assert_eq!((0..=3).map(|b| adaptive_drop(1, b)).collect::<Vec<_>>(), [1, 1, 0, 0]);
        assert_eq!((0..=3).map(|b| adaptive_drop(3, b)).collect::<Vec<_>>(), [2, 2, 1, 0]);
        assert_eq!((0..=3).map(|b| adaptive_drop(MOST_PRESSURE, b)).collect::<Vec<_>>(), [2, 2, 2, 1]);
    }

    #[test]
    fn a_card_with_room_is_never_thinned() {
        let mut p = Pressure::default();
        assert!(run(&mut p, CALM, 10_000).is_empty());
        assert!(run(&mut p, Sample { pool_milli: 950, ..CALM }, 10_000).is_empty());
        assert_eq!(p.level, 0);
    }

    #[test]
    fn refusals_raise_fast_and_calm_lowers_slowly() {
        let mut p = Pressure::default();
        // Refusals cap at CARD_OVER_MOST (level 2) so nearest band-3 textures stay whole.
        assert_eq!(run(&mut p, PRESSED, RAISE_FRAMES * CARD_OVER_MOST), [1, 2]);
        // Held at CARD_OVER_MOST.
        assert!(run(&mut p, PRESSED, 1000).is_empty());
        // A full pool that takes what it asks for holds the level.
        assert!(run(&mut p, Sample { pool_milli: 990, ..CALM }, 10_000).is_empty());
        assert_eq!(run(&mut p, CALM, LOWER_FRAMES - 1), Vec::<u32>::new());
        assert_eq!(run(&mut p, CALM, 1), [1]);
        // The card past its target presses as refusals do.
        let mut q = Pressure::default();
        assert_eq!(run(&mut q, OVER_TARGET, RAISE_FRAMES), [1]);
    }

    #[test]
    fn the_budget_is_the_lowest_of_the_systems_the_launchs_and_the_simulations() {
        use lifeboat::Mode;
        const GIB: u64 = 1 << 30;
        assert_eq!(budget_under(15 * GIB, 0, Mode::Observe), 15 * GIB);
        assert_eq!(budget_under(15 * GIB, 0, Mode::Off), 15 * GIB);
        assert_eq!(budget_under(15 * GIB, 0, Mode::Sim8Gb), 8 * GIB);
        assert_eq!(budget_under(15 * GIB, 7 * GIB, Mode::Sim8Gb), 7 * GIB);
        assert_eq!(budget_under(15 * GIB, 10 * GIB, Mode::Sim8Gb), 8 * GIB);
        assert_eq!(budget_under(6 * GIB, 7 * GIB, Mode::Observe), 6 * GIB);
    }

    #[test]
    fn a_small_cards_target_leaves_a_sixteenth_of_its_budget() {
        let f = |budget: u64| Figures { budget, system: budget, used: 0 };
        // A 6 GB laptop's budget: 5226 MB, the target 326 MB under it.
        assert_eq!(f(5226 << 20).target() >> 20, 5226 - 5226 / 16 - 1);
        // A small budget keeps the least margin (256 MiB, restored from v1.4).
        assert_eq!(f(4096 << 20).target(), (4096 - 256) << 20);
        // A large one a sixteenth.
        assert_eq!(f(16 << 30).target(), (16 << 30) - (1024 << 20));
    }

    #[test]
    fn the_card_past_its_target_thins_far_bands_only_and_holds() {
        let mut p = Pressure::default();
        // Raised to the card's most and held there, however long.
        assert_eq!(run(&mut p, OVER_TARGET, 100_000), (1..=CARD_OVER_MOST).collect::<Vec<_>>());
        // Refusals also cap at CARD_OVER_MOST so nearest band-3 stays whole.
        let hot = Sample { refused: 5, pool_milli: 1000, ..OVER_TARGET };
        assert!(run(&mut p, hot, RAISE_FRAMES * 4).is_empty());
        assert_eq!(p.level, CARD_OVER_MOST);
    }

    #[test]
    fn card_only_pressure_never_thins_near_bands() {
        for budget in [7 * GIB_T, 16 * GIB_T] {
            let f = Figures { budget, system: budget, used: 0 };
            for (used, floor) in [(0, 0), (f.target(), 0), (f.target() + 1, 2), (budget, 2), (budget + 1, 2)] {
                assert_eq!(Figures { used, ..f }.pressure_floor(), floor);
            }
        }
        assert_eq!(Figures { budget: 0, system: 0, used: GIB_T }.pressure_floor(), 0);
        assert!(!Figures { budget: 0, system: 0, used: GIB_T }.over_budget());
    }

    #[test]
    fn sustained_card_overruns_cap_at_two_then_recover_on_calm() {
        for (budget, used) in [(6629_u64, 6813_u64), (5800, 6377)] {
            let f = Figures { budget: budget << 20, system: 6629 << 20, used: used << 20 };
            let over = Sample { card_floor: f.pressure_floor(), ..CALM };
            let mut p = Pressure::default();
            for level in 1..=CARD_OVER_MOST {
                assert!(run(&mut p, over, RAISE_FRAMES - 1).is_empty());
                assert_eq!(p.step(over), Some(level));
            }
            // Held at CARD_OVER_MOST for as long as the card stays past its budget.
            assert!(run(&mut p, over, 10_000).is_empty());
            // Back to calm: unwinds to 0.
            assert_eq!(run(&mut p, CALM, LOWER_FRAMES * 2), [1, 0]);
        }
    }

    #[test]
    fn brief_budget_crossings_reset_the_recovery_timer() {
        let mut p = Pressure::default();
        assert_eq!(run(&mut p, OVER_TARGET, RAISE_FRAMES * 2), [1, 2]);
        let over = Sample { card_floor: MOST_PRESSURE, ..CALM };
        assert_eq!(run(&mut p, over, RAISE_FRAMES * 2), [3, 4]);
        // Each return past the budget restarts the emergency calm.
        for _ in 0..10 {
            assert!(run(&mut p, OVER_TARGET, LOWER_EMERGENCY_FRAMES - 1).is_empty());
            assert_eq!(p.step(over), None);
        }
        assert!(run(&mut p, OVER_TARGET, LOWER_EMERGENCY_FRAMES - 1).is_empty());
        assert_eq!(p.step(OVER_TARGET), Some(3));
    }

    #[test]
    fn a_lowering_undone_soon_after_asks_for_a_longer_calm() {
        let mut p = Pressure::default();
        run(&mut p, PRESSED, RAISE_FRAMES * 2);
        assert_eq!(p.level, 2);
        assert_eq!(run(&mut p, CALM, LOWER_FRAMES), [1]);
        // Pressed again at once: a bounce.
        assert_eq!(run(&mut p, PRESSED, RAISE_FRAMES), [2]);
        assert_eq!(p.bounces, 1);
        assert!(run(&mut p, CALM, LOWER_FRAMES * 2 - 1).is_empty());
        assert_eq!(run(&mut p, CALM, 1), [1]);
        // Bounces are bounded.
        for _ in 0..10 {
            run(&mut p, PRESSED, RAISE_FRAMES);
            run(&mut p, CALM, LOWER_FRAMES << MOST_BOUNCES);
        }
        assert!(p.bounces <= MOST_BOUNCES);
    }

    #[test]
    fn heaps_are_raised_again_once_after_a_spill_clears() {
        const GIB: u64 = 1 << 30;
        let mut s = Spill::default();
        assert!(!s.step(6 * GIB, 7 * GIB), "never over");
        assert!(!s.step(7 * GIB + 1, 7 * GIB));
        assert!(!s.step(7 * GIB - 1, 7 * GIB), "not clear of the budget yet");
        assert!(s.step(7 * GIB - SPILL_CLEAR, 7 * GIB));
        assert!(!s.step(6 * GIB, 7 * GIB), "once per spill");
    }

    #[test]
    fn may_place_cap_scales_by_vram_rt_and_resolution() {
        const GIB: u64 = 1 << 30;
        const FHD: u64 = 1920 * 1080;
        const UHD: u64 = 3840 * 2160;
        // < 9 GiB at 1080p: 64% RT-on, 72% RT-off.
        assert_eq!(may_place_cap_with_rt(8 * GIB, true), ((u128::from(8 * GIB) * 64) / 100) as u64);
        assert_eq!(may_place_cap_with_rt(8 * GIB, false), ((u128::from(8 * GIB) * 72) / 100) as u64);
        // 9..12 GiB: 68% RT-on, 80% RT-off.
        assert_eq!(may_place_cap_with_rt(10 * GIB, true), ((u128::from(10 * GIB) * 68) / 100) as u64);
        assert_eq!(may_place_cap_with_rt(10 * GIB, false), (10 * GIB / 10) * 8);
        // >= 12 GiB: 80% regardless of RT.
        assert_eq!(may_place_cap_with_rt(12 * GIB, true), (12 * GIB / 10) * 8);
        assert_eq!(may_place_cap_with_rt(16 * GIB, true), (16 * GIB / 10) * 8);
        // < 9 GiB at 4K reserves extra RT/target headroom below the 1080p cap, staying >= budget/3.
        let cap_8g_1080 = may_place_cap_with_rt_res(8 * GIB, true, FHD);
        let cap_8g_4k = may_place_cap_with_rt_res(8 * GIB, true, UHD);
        assert!(cap_8g_4k < cap_8g_1080);
        assert!(cap_8g_4k >= (8 * GIB) / 3);
        // >= 9 GiB ignores high-res extra reserve.
        assert_eq!(may_place_cap_with_rt_res(10 * GIB, true, UHD), may_place_cap_with_rt(10 * GIB, true));
    }

    #[test]
    fn ray_reconstruction_reserves_room_above_the_placement_floor() {
        let budget = 8 << 30;
        let cap = may_place_cap_with_rt_res(budget, true, 3840 * 2160);
        assert_eq!(reserve_ray_reconstruction(budget, cap), cap - (512 << 20));
        assert_eq!(reserve_ray_reconstruction(budget, budget / 3 + 1), budget / 3);
    }
}
