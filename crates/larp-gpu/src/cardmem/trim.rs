//! Proactive progressive age-based VRAM trim policy: 5-tier pressure curve
//! (`Calm` < 70%, `Steady` 70% / 60 s, `Warm` 80% / 20 s, `Critical` 88% / 5 s,
//! `Over` 100% or past target / 2 s), 4% downward hysteresis, and thrash
//! backoff (`stretch`: 1x -> 2x -> 4x).
//!
//! Adapted from `larp-more-better` (`cardmem/trim.rs` + `cardmem/trim/rules.rs`,
//! GPL-3.0-or-later). In `Tier::Calm` (`< 70%` of budget and under target),
//! returns a zero-work decision so >= 12-16 GB GPUs with headroom incur zero
//! age-based evictions and keep their full working-set texture cache resident.
//!
//! Controlled by `LARP_VRAM_TRIM` (default ON; `0`/`off`/`false`/`no` disables).

use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::sync::{Mutex, OnceLock};

/// 5-tier VRAM pressure curve over card VRAM usage vs effective OS budget.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
#[repr(u8)]
pub(crate) enum Tier {
    /// `< 70%` of budget (and under target): zero age-based eviction work.
    Calm = 0,
    /// `>= 70%` of budget: trim items untouched for `60 s`.
    Steady,
    /// `>= 80%` of budget: trim items untouched for `20 s`.
    Warm,
    /// `>= 88%` of budget: trim items untouched for `5 s`.
    Critical,
    /// `>= 100%` of budget (or past target): trim items untouched for `2 s`,
    /// bypassing thrash backoff and re-ask protection.
    Over,
}

impl Tier {
    pub(crate) fn name(self) -> &'static str {
        match self {
            Tier::Calm => "calm",
            Tier::Steady => "steady",
            Tier::Warm => "warm",
            Tier::Critical => "critical",
            Tier::Over => "over-budget",
        }
    }

    /// Entry percentage threshold of effective budget.
    pub(crate) const fn entry(self) -> u64 {
        match self {
            Tier::Calm => 0,
            Tier::Steady => 70,
            Tier::Warm => 80,
            Tier::Critical => 88,
            Tier::Over => 100,
        }
    }

    /// Per-pass idle age cutoff (ms) and per-pass eviction caps.
    pub(crate) const fn pass(self) -> Pass {
        const MB: u64 = 1 << 20;
        match self {
            Tier::Calm => Pass { idle_ms: 300_000, most: 0, most_bytes: 0 },
            Tier::Steady => Pass { idle_ms: 60_000, most: 8, most_bytes: 64 * MB },
            Tier::Warm => Pass { idle_ms: 20_000, most: 16, most_bytes: 128 * MB },
            Tier::Critical => Pass { idle_ms: 5_000, most: 256, most_bytes: 256 * MB },
            Tier::Over => Pass { idle_ms: 2_000, most: 512, most_bytes: 512 * MB },
        }
    }
}

/// Per-tier pass parameters.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Pass {
    pub(crate) idle_ms: u64,
    pub(crate) most: usize,
    pub(crate) most_bytes: u64,
}

/// Downward hysteresis margin in percentage points so boundary noise never
/// chatters between adjacent tiers.
pub(crate) const GAP: u64 = 4;

/// Maximum thrash-backoff idle multiplier (`1x -> 2x -> 4x`).
pub(crate) const STRETCH_MOST: u64 = 4;
/// Quiet seconds without `back_soon` events before `stretch` decays by half.
pub(crate) const EASE_S: u64 = 30;
/// Rolling window (in seconds) over which `let_go` vs `back_soon` is evaluated.
const WINDOW_S: usize = 10;

/// One frame's trim decision returned to `crate::mips` `Store::trim`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Decision {
    pub(crate) tier: Tier,
    /// Effective idle cutoff in milliseconds (`pass.idle_ms * stretch`, or raw
    /// `2_000 ms` at `Tier::Over`).
    pub(crate) idle_ms: u64,
    /// Byte goal to reclaim in this pass (`0` in `Tier::Calm` or when disabled).
    pub(crate) goal_bytes: u64,
    /// Max kept objects to evict in this pass.
    pub(crate) max_objects: usize,
    /// Max kept bytes to evict in this pass.
    pub(crate) max_bytes: u64,
    /// Whether `keptagain` protection should be bypassed (`Tier::Over`).
    pub(crate) bypass_protect: bool,
}

impl Decision {
    const CALM: Decision = Decision {
        tier: Tier::Calm,
        idle_ms: 300_000,
        goal_bytes: 0,
        max_objects: 0,
        max_bytes: 0,
        bypass_protect: false,
    };
}

/// `LARP_VRAM_TRIM` (default ON unless `0`/`off`/`false`/`no`).
pub(crate) fn on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = !std::env::var("LARP_VRAM_TRIM").ok().is_some_and(|v| {
            let v = v.trim();
            v == "0" || ["off", "false", "no"].iter().any(|w| v.eq_ignore_ascii_case(w))
        });
        tracing::info!(
            on,
            "card memory: progressive age-based VRAM trim (LARP_VRAM_TRIM, 60/20/5/2 s at 70/80/88/100%)"
        );
        on
    })
}

fn pct_bytes(budget: u64, pct: u64) -> u64 {
    (u128::from(budget).saturating_mul(u128::from(pct)) / 100) as u64
}

fn used_pct(used: u64, budget: u64) -> u64 {
    if budget == 0 {
        return 0;
    }
    (u128::from(used).saturating_mul(100) / u128::from(budget)) as u64
}

/// Computes the next pressure tier with downward hysteresis of [`GAP`] percentage
/// points. `used > target` or `used >= budget` enters `Tier::Over` immediately.
pub(crate) fn next_tier(was: Tier, used: u64, budget: u64, target: u64) -> Tier {
    if budget == 0 {
        return Tier::Calm;
    }
    if used >= budget || (target > 0 && used > target) {
        return Tier::Over;
    }
    let pct = used_pct(used, budget);
    let reached = [Tier::Critical, Tier::Warm, Tier::Steady]
        .into_iter()
        .find(|t| pct >= t.entry())
        .unwrap_or(Tier::Calm);
    let held = was.min(Tier::Critical);
    if reached < held && pct.saturating_add(GAP) >= held.entry() {
        held
    } else {
        reached
    }
}

/// Computes how many bytes a trim pass should reclaim to bring usage back to
/// the tier's hysteresis target line. Returns `0` in `Tier::Calm` below target.
pub(crate) fn goal(used: u64, budget: u64, target: u64, tier: Tier) -> u64 {
    if budget == 0 {
        return 0;
    }
    let line = |pct: u64| used.saturating_sub(pct_bytes(budget, pct));
    match tier {
        Tier::Calm => 0,
        Tier::Steady | Tier::Warm | Tier::Critical => line(tier.entry().saturating_sub(GAP)),
        Tier::Over => used.saturating_sub(target).max(line(Tier::Critical.entry().saturating_sub(GAP))),
    }
}

/// Updates the thrash-backoff multiplier (`1x -> 2x -> 4x`) from rolling
/// window counts and quiet seconds. Returns `(next_stretch, eased_down)`.
pub(crate) fn next_stretch(was: u64, let_go: u64, back: u64, quiet_s: u64) -> (u64, bool) {
    let was = was.clamp(1, STRETCH_MOST);
    if back >= 4 && back.saturating_mul(4) >= let_go {
        ((was.saturating_mul(2)).min(STRETCH_MOST), false)
    } else if quiet_s >= EASE_S && was > 1 {
        ((was / 2).max(1), true)
    } else {
        (was, false)
    }
}

struct State {
    tier: Tier,
    stretch: u64,
    last_sec: u64,
    quiet_s: u64,
    slot: usize,
    let_go_win: [u64; WINDOW_S],
    back_win: [u64; WINDOW_S],
}

impl State {
    const NEW: State = State {
        tier: Tier::Calm,
        stretch: 1,
        last_sec: 0,
        quiet_s: 0,
        slot: 0,
        let_go_win: [0; WINDOW_S],
        back_win: [0; WINDOW_S],
    };

    fn step(&mut self, used: u64, budget: u64, target: u64, now_s: u64, let_go_delta: u64, back_delta: u64) -> Decision {
        if now_s > self.last_sec {
            let elapsed = now_s - self.last_sec;
            self.last_sec = now_s;
            let steps = elapsed.min(WINDOW_S as u64) as usize;
            for _ in 0..steps {
                self.slot = (self.slot + 1) % WINDOW_S;
                self.let_go_win[self.slot] = 0;
                self.back_win[self.slot] = 0;
            }
            if back_delta > 0 {
                self.quiet_s = 0;
            } else {
                self.quiet_s = self.quiet_s.saturating_add(elapsed);
            }
            self.let_go_win[self.slot] = self.let_go_win[self.slot].saturating_add(let_go_delta);
            self.back_win[self.slot] = self.back_win[self.slot].saturating_add(back_delta);
            let lg: u64 = self.let_go_win.iter().sum();
            let bk: u64 = self.back_win.iter().sum();
            let (s, eased) = next_stretch(self.stretch, lg, bk, self.quiet_s);
            self.stretch = s;
            if eased {
                self.quiet_s = 0;
            }
        } else {
            self.let_go_win[self.slot] = self.let_go_win[self.slot].saturating_add(let_go_delta);
            self.back_win[self.slot] = self.back_win[self.slot].saturating_add(back_delta);
            if back_delta > 0 {
                self.quiet_s = 0;
            }
        }

        let was = self.tier;
        let tier = next_tier(was, used, budget, target);
        self.tier = tier;
        let goal_bytes = goal(used, budget, target, tier);
        let pass = tier.pass();
        let over = tier == Tier::Over;
        let eff_stretch = if over { 1 } else { self.stretch };
        Decision {
            tier,
            idle_ms: pass.idle_ms.saturating_mul(eff_stretch),
            goal_bytes,
            max_objects: pass.most,
            max_bytes: pass.most_bytes,
            bypass_protect: over,
        }
    }
}

static STATE: Mutex<State> = Mutex::new(State::NEW);
static PENDING_LET_GO: AtomicU64 = AtomicU64::new(0);
static PENDING_BACK: AtomicU64 = AtomicU64::new(0);
static TOTAL_PASSES: AtomicU64 = AtomicU64::new(0);
static TOTAL_EVICTED_OBJECTS: AtomicU64 = AtomicU64::new(0);
static TOTAL_EVICTED_BYTES: AtomicU64 = AtomicU64::new(0);
static LAST_TIER: AtomicU64 = AtomicU64::new(0);
static LAST_STRETCH: AtomicU64 = AtomicU64::new(1);

/// Evaluates the progressive VRAM trim policy for the current frame.
pub(crate) fn evaluate(used: u64, budget: u64, target: u64) -> Decision {
    if !on() || budget == 0 {
        return Decision::CALM;
    }
    let now_s = crate::keptagain::now_ms() / 1000;
    let let_go = PENDING_LET_GO.swap(0, Relaxed);
    let back = PENDING_BACK.swap(0, Relaxed);
    let mut state = STATE.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    let was = state.tier;
    let decision = state.step(used, budget, target, now_s, let_go, back);
    let stretch = state.stretch;
    drop(state);

    LAST_TIER.store(decision.tier as u64, Relaxed);
    LAST_STRETCH.store(stretch, Relaxed);
    if decision.tier != was {
        tracing::info!(
            tier = decision.tier.name(),
            was = was.name(),
            used_pct = used_pct(used, budget),
            used_mb = used >> 20,
            budget_mb = budget >> 20,
            idle_s = decision.idle_ms / 1000,
            stretch,
            "vram trim: pressure tier changed"
        );
    }
    decision
}

/// Records kept-mip objects evicted by a progressive trim pass.
pub(crate) fn record_eviction(objects: u64, bytes: u64) {
    if objects > 0 {
        TOTAL_PASSES.fetch_add(1, Relaxed);
        TOTAL_EVICTED_OBJECTS.fetch_add(objects, Relaxed);
        TOTAL_EVICTED_BYTES.fetch_add(bytes, Relaxed);
        PENDING_LET_GO.fetch_add(objects, Relaxed);
    }
}

/// Records a texture re-ask soon after its drop so thrash backoff (`stretch`)
/// widens the idle cutoff when evictions cause immediate re-reads.
pub(crate) fn note_reask_soon() {
    PENDING_BACK.fetch_add(1, Relaxed);
}

/// Compact summary appended to `cardmem::line()`.
pub(crate) fn summary_line() -> String {
    if !on() {
        return "; vram trim (LARP_VRAM_TRIM): off".to_owned();
    }
    let tier = match LAST_TIER.load(Relaxed) {
        1 => Tier::Steady,
        2 => Tier::Warm,
        3 => Tier::Critical,
        4 => Tier::Over,
        _ => Tier::Calm,
    };
    format!(
        "; vram trim (LARP_VRAM_TRIM): tier {}, stretch x{}, {} passes, evicted {} kept-mips ({} MB)",
        tier.name(),
        LAST_STRETCH.load(Relaxed),
        TOTAL_PASSES.load(Relaxed),
        TOTAL_EVICTED_OBJECTS.load(Relaxed),
        TOTAL_EVICTED_BYTES.load(Relaxed) >> 20,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    const GIB: u64 = 1 << 30;

    #[test]
    fn pressure_tiers_and_cutoffs_match_60_20_5_2s_at_70_80_88_100_pct() {
        assert_eq!(Tier::Steady.entry(), 70);
        assert_eq!(Tier::Warm.entry(), 80);
        assert_eq!(Tier::Critical.entry(), 88);
        assert_eq!(Tier::Over.entry(), 100);

        assert_eq!(Tier::Steady.pass().idle_ms, 60_000);
        assert_eq!(Tier::Warm.pass().idle_ms, 20_000);
        assert_eq!(Tier::Critical.pass().idle_ms, 5_000);
        assert_eq!(Tier::Over.pass().idle_ms, 2_000);
    }

    #[test]
    fn calm_tier_does_zero_work_on_headroom_gpus() {
        // 16 GB RTX 5070 Ti: 15.2 GiB budget, ~14.25 GiB target, 10.0 GiB used (~65.8%)
        let budget = 15_565 << 20;
        let target = budget - (budget / 16);
        let used = 10_240 << 20;
        let mut s = State::NEW;
        let d = s.step(used, budget, target, 10, 0, 0);
        assert_eq!(d.tier, Tier::Calm);
        assert_eq!(d.goal_bytes, 0);
        assert_eq!(d.max_objects, 0);
        assert!(!d.bypass_protect);
    }

    #[test]
    fn hysteresis_prevents_boundary_chatter_and_over_bypasses_stretch() {
        let budget = 10 * GIB;
        let target = budget - (budget / 16); // 93.75%
        // Enter Warm at 80%
        let t = next_tier(Tier::Calm, 8 * GIB, budget, target);
        assert_eq!(t, Tier::Warm);
        // Stay Warm at 77% (within 4% GAP of 80%)
        assert_eq!(next_tier(t, pct_bytes(budget, 77), budget, target), Tier::Warm);
        // Drop to Steady at 75% (below 80% - 4%)
        assert_eq!(next_tier(t, pct_bytes(budget, 75), budget, target), Tier::Steady);
        // Over target enters Over immediately
        assert_eq!(next_tier(Tier::Calm, target + 1, budget, target), Tier::Over);

        // Thrash backoff doubles idle_ms in Steady/Warm/Critical, but Over always uses 2s.
        let mut s = State::NEW;
        s.stretch = 4;
        let warm = s.step(pct_bytes(budget, 82), budget, target, 5, 0, 0);
        assert_eq!(warm.tier, Tier::Warm);
        assert_eq!(warm.idle_ms, 80_000);
        assert!(!warm.bypass_protect);

        let over = s.step(target + (1 << 20), budget, target, 6, 0, 0);
        assert_eq!(over.tier, Tier::Over);
        assert_eq!(over.idle_ms, 2_000);
        assert!(over.bypass_protect);
        assert!(over.goal_bytes > 0);
    }

    #[test]
    fn stretch_backs_off_on_thrash_and_eases_after_quiet() {
        assert_eq!(next_stretch(1, 10, 4, 0), (2, false));
        assert_eq!(next_stretch(2, 16, 4, 0), (4, false));
        assert_eq!(next_stretch(4, 16, 4, 0), (4, false));
        assert_eq!(next_stretch(4, 10, 0, EASE_S - 1), (4, false));
        assert_eq!(next_stretch(4, 10, 0, EASE_S), (2, true));
        assert_eq!(next_stretch(2, 10, 0, EASE_S), (1, true));
    }
}
