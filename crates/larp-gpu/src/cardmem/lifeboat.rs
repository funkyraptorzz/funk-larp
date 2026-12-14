//! Funk Lifeboat, phase 1: how close the card is to running out of its
//! memory, how fast it is getting there, and what disposable memory there is
//! to give up. It measures and says; it drops nothing and moves nothing.
//!
//! **The switch** `LARP_LIFEBOAT` ([`Mode`]), read once:
//! - unset or `observe`: telemetry only. No decision of the layer's changes.
//! - `8gb-sim`: the telemetry, and the card's budget is capped at
//!   [`SIM_BUDGET`] for the whole layer, as `--card-budget 8192` does
//!   (`super::Figures`), so a large card's run goes by a small card's budget.
//!   What goes by the adapter's physical size instead (`Host::adapter_memory`)
//!   is not simulated, and an 8 GiB card's real budget is under 8 GiB
//!   (`--card-budget` takes the simulation lower).
//! - `off`: nothing is sampled.
//!
//! `observe` is to become active relief and the switch its opt-out; `8gb-sim`
//! is a development aid.
//!
//! **What is sampled.** Every look at the card's figures
//! (`super::refresh_look`: each frame, and during loads as allocations ask)
//! goes to [`Monitor::observe`]: the peaks, the state and the burn rate
//! ([`History`]). Once a frame ([`tick`]) the disposable memory is read at
//! most every [`RECLAIM_EVERY_MS`] (`crate::hostmem::disposable`), the policy
//! is asked what it would give up ([`Policy::decide`]), and the lines are
//! written.
//!
//! **Lock order.** The monitor's lock is a leaf: it is taken under the look's
//! lock, so nothing else is taken and nothing is logged while it is held.

use std::collections::VecDeque;
use std::sync::{Mutex, OnceLock};
use std::time::Instant;

use crate::hostmem::Disposable;

const MIB: u64 = 1 << 20;

/// The budget `8gb-sim` caps the card's at.
pub(crate) const SIM_BUDGET: u64 = 8 << 30;

/// What `LARP_LIFEBOAT` asks for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Mode {
    Off,
    Observe,
    Sim8Gb,
}

impl Mode {
    pub(crate) fn name(self) -> &'static str {
        match self {
            Mode::Off => "off",
            Mode::Observe => "observe",
            Mode::Sim8Gb => "8gb-sim",
        }
    }

    /// The card's budget as the layer is to go by it: `budget`, capped in
    /// the simulation alone.
    pub(crate) fn budget(self, budget: u64) -> u64 {
        match self {
            Mode::Sim8Gb => budget.min(SIM_BUDGET),
            Mode::Off | Mode::Observe => budget,
        }
    }
}

/// The mode a value of `LARP_LIFEBOAT` names; `None`: not understood.
fn parse_mode(value: Option<&str>) -> Option<Mode> {
    let v = value.map_or("", str::trim).to_ascii_lowercase();
    match v.as_str() {
        "" | "observe" | "on" | "1" => Some(Mode::Observe),
        "8gb-sim" => Some(Mode::Sim8Gb),
        "off" | "0" | "false" | "no" => Some(Mode::Off),
        _ => None,
    }
}

/// The run's mode, read at the first call.
pub(crate) fn mode() -> Mode {
    static MODE: OnceLock<Mode> = OnceLock::new();
    *MODE.get_or_init(|| {
        let value = std::env::var("LARP_LIFEBOAT").ok();
        let mode = parse_mode(value.as_deref()).unwrap_or_else(|| {
            tracing::warn!("LARP_LIFEBOAT: {value:?} is not observe, 8gb-sim or off; observe");
            Mode::Observe
        });
        if mode == Mode::Sim8Gb {
            tracing::info!(
                budget_mib = SIM_BUDGET / MIB,
                "LARP_LIFEBOAT=8gb-sim: the card's budget is capped for the whole layer"
            );
        }
        mode
    })
}

/// How near the card is to running out, in rising order.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum State {
    #[default]
    Calm,
    Warm,
    Tight,
    Critical,
}

impl State {
    fn lower(self) -> State {
        match self {
            State::Critical => State::Tight,
            State::Tight => State::Warm,
            State::Warm | State::Calm => State::Calm,
        }
    }
}

/// The headroom (budget less use) under which each state is entered, and
/// the margin past it that leaving takes. In bytes, by the budget: at 8 GiB
/// 1024, 512, 170 and 128 MiB. A use held at the layer's target
/// (`super::Figures::target`, a thirty-second under) is Tight, not Critical.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Thresholds {
    pub(crate) warm: u64,
    pub(crate) tight: u64,
    pub(crate) critical: u64,
    pub(crate) margin: u64,
}

impl Thresholds {
    pub(crate) fn of(budget: u64) -> Thresholds {
        Thresholds {
            warm: (budget / 8).clamp(768 * MIB, 2048 * MIB),
            tight: (budget / 16).clamp(384 * MIB, 1024 * MIB),
            critical: (budget / 48).clamp(128 * MIB, 384 * MIB),
            margin: (budget / 64).clamp(128 * MIB, 256 * MIB),
        }
    }
}

/// A use growing at this or more (bytes a second) is looked ahead by.
const BURN_LEAST: i64 = 32 << 20;
/// Exhaustion this near (ms) at the present rate is Tight, and Critical.
const TIGHT_WITHIN_MS: u64 = 10_000;
const CRITICAL_WITHIN_MS: u64 = 3_000;

/// The time until the budget is reached at `slope` bytes a second, where the
/// use is growing.
pub(crate) fn exhaustion_ms(headroom: u64, slope: i64) -> Option<u64> {
    let slope = u64::try_from(slope).ok().filter(|&s| s > 0)?;
    Some((u128::from(headroom) * 1000 / u128::from(slope)).min(u128::from(u64::MAX)) as u64)
}

/// The state that `headroom` and `slope` alone ask for. The look ahead counts
/// only within two Warm thresholds of the budget: a load into an empty card
/// is fast and no danger.
fn classify(t: Thresholds, headroom: u64, slope: i64) -> State {
    let by_room = if headroom < t.critical {
        State::Critical
    } else if headroom < t.tight {
        State::Tight
    } else if headroom < t.warm {
        State::Warm
    } else {
        State::Calm
    };
    if slope < BURN_LEAST || headroom >= 2 * t.warm {
        return by_room;
    }
    let ahead = match exhaustion_ms(headroom, slope) {
        Some(ms) if ms <= CRITICAL_WITHIN_MS => State::Critical,
        Some(ms) if ms <= TIGHT_WITHIN_MS => State::Tight,
        _ => State::Calm,
    };
    by_room.max(ahead)
}

/// The spacing, age and least reach of the burn rate's samples.
const SPACING_MS: u64 = 250;
const WINDOW_MS: u64 = 8_000;
const SPAN_LEAST_MS: u64 = 1_000;
const SAMPLES_LEAST: usize = 4;

/// The card's use over the last seconds.
#[derive(Debug, Default)]
pub(crate) struct History(VecDeque<(u64, u64)>);

impl History {
    /// Takes the use at `now` (ms), at most one each [`SPACING_MS`].
    pub(crate) fn push(&mut self, now: u64, used: u64) {
        while self
            .0
            .front()
            .is_some_and(|&(at, _)| now.saturating_sub(at) > WINDOW_MS)
        {
            self.0.pop_front();
        }
        if self
            .0
            .back()
            .is_none_or(|&(at, _)| now.saturating_sub(at) >= SPACING_MS)
        {
            self.0.push_back((now, used));
        }
    }

    /// The burn rate: the least-squares slope of the use, bytes a second,
    /// negative while memory is given back; 0 until there is enough to go by.
    pub(crate) fn slope(&self) -> i64 {
        let (Some(&(first, base)), Some(&(last, _))) = (self.0.front(), self.0.back()) else {
            return 0;
        };
        if self.0.len() < SAMPLES_LEAST || last - first < SPAN_LEAST_MS {
            return 0;
        }
        let n = self.0.len() as f64;
        let points = || {
            self.0
                .iter()
                .map(|&(at, used)| ((at - first) as f64 / 1000.0, used as f64 - base as f64))
        };
        let (sx, sy) = points().fold((0.0, 0.0), |(x, y), p| (x + p.0, y + p.1));
        let (mx, my) = (sx / n, sy / n);
        let (above, below) = points().fold((0.0, 0.0), |(a, b), (x, y)| {
            (a + (x - mx) * (y - my), b + (x - mx) * (x - mx))
        });
        if below == 0.0 {
            0
        } else {
            (above / below) as i64
        }
    }
}

/// How long a calmer reading holds before the state steps down one.
const CALMER_MS: u64 = 5_000;
/// The least time between two rescues, Tight and Critical: longer than a
/// dropped texture is still counted (`crate::mips`, `GOING_FRAMES`).
const COOLDOWN_TIGHT_MS: u64 = 3_000;
const COOLDOWN_CRITICAL_MS: u64 = 750;
/// A rescue smaller than this is not worth its churn.
const RESCUE_LEAST: u64 = 32 * MIB;
/// How far ahead of a growing use a rescue asks for room.
const AHEAD_MS: u64 = 2_000;

/// Why nothing is to be given up.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum HoldReason {
    /// Calm or Warm, or the room wanted is there.
    NotNeeded,
    /// A rescue was asked for too recently.
    Cooldown,
    /// No disposable memory.
    Empty,
    /// Less than [`RESCUE_LEAST`] would be freed.
    TooSmall,
}

/// What the policy says to do about the card's memory. Phase 1 counts it and
/// does nothing with it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum LifeboatDecision {
    Hold(HoldReason),
    /// Give up `bytes` of disposable caches, of `wanted`.
    Rescue {
        state: State,
        bytes: u64,
        wanted: u64,
    },
}

/// The relief policy: its thresholds are [`Thresholds`], its own state the
/// time of the last rescue.
#[derive(Debug, Default)]
pub(crate) struct Policy {
    last: Option<u64>,
}

impl Policy {
    /// What to do at `now` in `p`, with `reclaimable` bytes of disposable
    /// caches. A rescue starts the cooldown.
    pub(crate) fn decide(&mut self, now: u64, p: Pressure, reclaimable: u64) -> LifeboatDecision {
        use LifeboatDecision::{Hold, Rescue};
        if p.state < State::Tight {
            return Hold(HoldReason::NotNeeded);
        }
        let t = Thresholds::of(p.budget);
        let burn = u64::try_from(p.slope).unwrap_or(0).saturating_mul(AHEAD_MS) / 1000;
        let wanted = (t.tight + t.margin)
            .saturating_add(burn)
            .saturating_sub(p.headroom());
        if wanted == 0 {
            return Hold(HoldReason::NotNeeded);
        }
        if reclaimable == 0 {
            return Hold(HoldReason::Empty);
        }
        let bytes = wanted.min(reclaimable);
        if bytes < RESCUE_LEAST {
            return Hold(HoldReason::TooSmall);
        }
        let cooldown = if p.state == State::Critical {
            COOLDOWN_CRITICAL_MS
        } else {
            COOLDOWN_TIGHT_MS
        };
        if self
            .last
            .is_some_and(|at| now.saturating_sub(at) < cooldown)
        {
            return Hold(HoldReason::Cooldown);
        }
        self.last = Some(now);
        Rescue {
            state: p.state,
            bytes,
            wanted,
        }
    }
}

/// The card's memory as last observed.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct Pressure {
    pub(crate) state: State,
    pub(crate) budget: u64,
    pub(crate) used: u64,
    /// Bytes a second.
    pub(crate) slope: i64,
}

impl Pressure {
    pub(crate) fn headroom(&self) -> u64 {
        self.budget.saturating_sub(self.used)
    }
}

/// A change of state.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Event {
    pub(crate) at: u64,
    pub(crate) from: State,
    pub(crate) to: Pressure,
    /// Raised by the burn rate, the headroom alone not asking for it.
    pub(crate) predicted: bool,
}

/// The most changes of state held until [`tick`] says them.
const EVENTS_MOST: usize = 16;

/// The run's peaks and counts.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct Peaks {
    /// The most use and the least headroom seen.
    pub(crate) used: u64,
    pub(crate) least_headroom: Option<u64>,
    /// The fastest burn, bytes a second.
    pub(crate) slope: i64,
    /// Times Tight and Critical were entered from below, and the use passed
    /// the budget.
    pub(crate) tight: u64,
    pub(crate) critical: u64,
    pub(crate) over_budget: u64,
}

/// What rescues would have been asked for.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct WouldRescue {
    pub(crate) times: u64,
    /// The largest one. Their sum would count the same caches again and
    /// again, as nothing is dropped.
    pub(crate) largest: u64,
}

/// The telemetry's whole state; [`Monitor::observe`] and [`Monitor::decide`]
/// take the time, so tests drive it.
#[derive(Debug, Default)]
pub(crate) struct Monitor {
    history: History,
    now: Pressure,
    /// Since when readings have been calmer than the state.
    calmer_since: Option<u64>,
    over: bool,
    peaks: Peaks,
    /// The worst state and use since the last periodic line.
    worst: State,
    most_used: u64,
    events: VecDeque<Event>,
    policy: Policy,
    would: WouldRescue,
    disposable: Disposable,
    disposable_at: Option<u64>,
    said_at: u64,
}

impl Monitor {
    /// Takes a look at the card: `used` of `budget` bytes at `now` (ms). The
    /// state rises at once and steps down one at a time, each after
    /// [`CALMER_MS`] of readings that stay calmer with the margin taken off
    /// the headroom.
    pub(crate) fn observe(&mut self, now: u64, budget: u64, used: u64) {
        if budget == 0 {
            return;
        }
        self.history.push(now, used);
        let slope = self.history.slope();
        let t = Thresholds::of(budget);
        let headroom = budget.saturating_sub(used);
        let asked = classify(t, headroom, slope);
        let held = self.now.state;
        let mut state = held;
        if asked > held {
            state = asked;
            self.calmer_since = None;
        } else if classify(t, headroom.saturating_sub(t.margin), slope) < held {
            let since = *self.calmer_since.get_or_insert(now);
            if now.saturating_sub(since) >= CALMER_MS {
                state = held.lower();
                self.calmer_since = Some(now);
            }
        } else {
            self.calmer_since = None;
        }
        self.now = Pressure {
            state,
            budget,
            used,
            slope,
        };

        let over = used > budget;
        if over && !self.over {
            self.peaks.over_budget += 1;
        }
        self.over = over;
        self.peaks.used = self.peaks.used.max(used);
        self.peaks.slope = self.peaks.slope.max(slope);
        self.peaks.least_headroom = Some(
            self.peaks
                .least_headroom
                .map_or(headroom, |l| l.min(headroom)),
        );
        self.worst = self.worst.max(state);
        self.most_used = self.most_used.max(used);

        if state == held {
            return;
        }
        if state > held {
            if held < State::Tight && state >= State::Tight {
                self.peaks.tight += 1;
            }
            if state == State::Critical {
                self.peaks.critical += 1;
            }
        }
        if self.events.len() == EVENTS_MOST {
            self.events.pop_front();
        }
        let predicted = state > held && classify(t, headroom, 0) < state;
        self.events.push_back(Event {
            at: now,
            from: held,
            to: self.now,
            predicted,
        });
    }

    /// Asks the policy what it would give up now, and counts it.
    pub(crate) fn decide(&mut self, now: u64) -> LifeboatDecision {
        let decision = self
            .policy
            .decide(now, self.now, self.disposable.reclaimable());
        if let LifeboatDecision::Rescue { bytes, .. } = decision {
            self.would.times += 1;
            self.would.largest = self.would.largest.max(bytes);
        }
        decision
    }
}

/// How often the disposable memory is read, and the periodic line written.
const RECLAIM_EVERY_MS: u64 = 1_000;
const LINE_EVERY_MS: u64 = 30_000;

static MONITOR: OnceLock<Mutex<Monitor>> = OnceLock::new();

fn monitor() -> std::sync::MutexGuard<'static, Monitor> {
    MONITOR
        .get_or_init(Mutex::default)
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

fn now_ms() -> u64 {
    static START: OnceLock<Instant> = OnceLock::new();
    START.get_or_init(Instant::now).elapsed().as_millis() as u64
}

/// A look at the card's figures (`super::refresh_look`, under its lock).
pub(crate) fn observe(budget: u64, used: u64) {
    if mode() == Mode::Off {
        return;
    }
    let now = now_ms();
    monitor().observe(now, budget, used);
}

/// Once a frame (`super::pressure_tick`), with no lock held.
pub(crate) fn tick() {
    let mode = mode();
    if mode == Mode::Off {
        return;
    }
    let now = now_ms();
    let stale = monitor()
        .disposable_at
        .is_none_or(|at| now.saturating_sub(at) >= RECLAIM_EVERY_MS);
    if stale {
        let last = monitor().disposable;
        // Read with the monitor's lock not held: it takes the mip handles'.
        let read = crate::hostmem::disposable(last);
        let mut m = monitor();
        (m.disposable, m.disposable_at) = (read, Some(now));
    }
    let (decision, events, line) = {
        let mut m = monitor();
        let decision = m.decide(now);
        let events = std::mem::take(&mut m.events);
        let line = (now.saturating_sub(m.said_at) >= LINE_EVERY_MS).then(|| {
            m.said_at = now;
            let line = (m.now, m.worst, m.most_used, m.peaks, m.would, m.disposable);
            (m.worst, m.most_used) = (m.now.state, m.now.used);
            line
        });
        (decision, events, line)
    };
    for e in events {
        tracing::info!(
            from = ?e.from,
            to = ?e.to.state,
            predicted = e.predicted,
            used_mib = e.to.used / MIB,
            budget_mib = e.to.budget / MIB,
            burn_mib_s = e.to.slope / MIB as i64,
            at_s = e.at / 1000,
            "lifeboat: card memory pressure changed"
        );
    }
    if let LifeboatDecision::Rescue {
        state,
        bytes,
        wanted,
    } = decision
    {
        tracing::debug!(
            ?state,
            would_free_mib = bytes / MIB,
            wanted_mib = wanted / MIB,
            "lifeboat: would rescue disposable caches (nothing dropped)"
        );
    }
    let Some((p, worst, most_used, peaks, would, d)) = line else {
        return;
    };
    let text = format!(
        "lifeboat ({}): {:?}, {} of {} MiB, burn {} MiB/s; since the last line: worst {worst:?}, peak {} MiB; run: peak \
         {} MiB, least headroom {} MiB, fastest burn {} MiB/s, Tight {} times, Critical {} times, over the budget {} \
         times; disposable now: {} MiB in {} kept textures (free in heaps, not counted: streamed {} MiB, other {} \
         MiB); would have rescued {} times, at most {} MiB at once",
        mode.name(),
        p.state,
        p.used / MIB,
        p.budget / MIB,
        p.slope / MIB as i64,
        most_used / MIB,
        peaks.used / MIB,
        peaks.least_headroom.unwrap_or(0) / MIB,
        peaks.slope / MIB as i64,
        peaks.tight,
        peaks.critical,
        peaks.over_budget,
        d.kept / MIB,
        d.kept_textures,
        d.streamed_free / MIB,
        d.other_free / MIB,
        would.times,
        would.largest / MIB,
    );
    // A card with room, not simulating a small one, says it quietly.
    if worst == State::Calm && mode == Mode::Observe {
        tracing::debug!("{text}");
    } else {
        tracing::info!("{text}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const GIB: u64 = 1 << 30;
    const BUDGET: u64 = 8 * GIB;

    /// The use that leaves `mib` of an 8 GiB budget.
    fn leaving(mib: u64) -> u64 {
        BUDGET - mib * MIB
    }

    fn at(state: State, headroom_mib: u64, slope: i64) -> Pressure {
        Pressure {
            state,
            budget: BUDGET,
            used: leaving(headroom_mib),
            slope,
        }
    }

    #[test]
    fn the_switch_parses_and_only_the_simulation_touches_the_budget() {
        for v in [
            None,
            Some(""),
            Some("observe"),
            Some(" OBSERVE "),
            Some("1"),
            Some("on"),
        ] {
            assert_eq!(parse_mode(v), Some(Mode::Observe), "{v:?}");
        }
        assert_eq!(parse_mode(Some(" 8GB-Sim ")), Some(Mode::Sim8Gb));
        for v in ["off", "0", "false", "No"] {
            assert_eq!(parse_mode(Some(v)), Some(Mode::Off), "{v}");
        }
        assert_eq!(parse_mode(Some("8gb")), None);
        assert_eq!(parse_mode(Some("rescue")), None);
        for budget in [0, 4 * GIB, 8 * GIB, 15 * GIB, u64::MAX] {
            assert_eq!(Mode::Observe.budget(budget), budget);
            assert_eq!(Mode::Off.budget(budget), budget);
        }
        assert_eq!(Mode::Sim8Gb.budget(15 * GIB), 8 * GIB);
        assert_eq!(
            Mode::Sim8Gb.budget(6 * GIB),
            6 * GIB,
            "a lower budget stands"
        );
    }

    #[test]
    fn thresholds_follow_the_budget_within_bounds() {
        let t = Thresholds::of(BUDGET);
        assert_eq!(
            (
                t.warm / MIB,
                t.tight / MIB,
                t.critical / MIB,
                t.margin / MIB
            ),
            (1024, 512, 170, 128)
        );
        let small = Thresholds::of(4 * GIB);
        assert_eq!(
            (small.warm, small.tight, small.critical),
            (768 * MIB, 384 * MIB, 128 * MIB)
        );
        let large = Thresholds::of(32 * GIB);
        assert_eq!(
            (large.warm, large.tight, large.critical),
            (2048 * MIB, 1024 * MIB, 384 * MIB)
        );
        for budget in [2, 6, 8, 12, 16, 24] {
            let t = Thresholds::of(budget * GIB);
            assert!(t.critical < t.tight && t.tight < t.warm, "{budget} GiB");
        }
    }

    #[test]
    fn the_burn_rate_is_the_slope_of_the_window() {
        let mut h = History::default();
        assert_eq!(h.slope(), 0);
        // 100 MiB a second, sampled far more often than it is kept.
        for ms in (0..=900).step_by(50) {
            h.push(ms, GIB + ms * 100 * MIB / 1000);
        }
        assert_eq!(h.slope(), 0, "under a second is no rate");
        for ms in (950..=4_000).step_by(50) {
            h.push(ms, GIB + ms * 100 * MIB / 1000);
        }
        assert!(h.slope().abs_diff(100 * MIB as i64) < MIB, "{}", h.slope());
        // Falling use, and the rise long past the window forgotten.
        for ms in (20_000..=24_000).step_by(250) {
            h.push(ms, 4 * GIB - (ms - 20_000) * 50 * MIB / 1000);
        }
        assert!(h.slope().abs_diff(-50 * MIB as i64) < MIB, "{}", h.slope());
        assert!(h.0.len() <= (WINDOW_MS / SPACING_MS) as usize + 1);
        // Noise about a level is a small rate.
        let mut flat = History::default();
        for i in 0..32 {
            flat.push(i * 250, 5 * GIB + if i % 2 == 0 { 8 * MIB } else { 0 });
        }
        assert!(flat.slope().unsigned_abs() < MIB, "{}", flat.slope());
    }

    #[test]
    fn states_rise_at_once_and_step_down_one_at_a_time() {
        let mut m = Monitor::default();
        m.observe(0, BUDGET, leaving(3000));
        assert_eq!(m.now.state, State::Calm);
        // Straight to Critical, long after the last sample: no rate.
        m.observe(60_000, BUDGET, leaving(100));
        assert_eq!(m.now.state, State::Critical);
        assert_eq!((m.peaks.tight, m.peaks.critical), (1, 1));
        // Past the threshold but not by the margin: held, however long.
        for ms in (70_000..=100_000).step_by(1_000) {
            m.observe(ms, BUDGET, leaving(200));
        }
        assert_eq!(m.now.state, State::Critical);
        // Calm for good: one step each CALMER_MS.
        let mut seen = vec![];
        for ms in (120_000..=140_000).step_by(500) {
            m.observe(ms, BUDGET, leaving(3000));
            if seen.last() != Some(&(m.now.state)) {
                seen.push(m.now.state);
            }
        }
        assert_eq!(
            seen,
            [State::Critical, State::Tight, State::Warm, State::Calm]
        );
        assert_eq!(
            m.events.back().map(|e| (e.from, e.to.state)),
            Some((State::Warm, State::Calm))
        );
    }

    #[test]
    fn a_reading_that_flickers_at_a_threshold_does_not_flicker_the_state() {
        let mut m = Monitor::default();
        for i in 0..200u64 {
            m.observe(
                i * 10_000,
                BUDGET,
                leaving(if i % 2 == 0 { 500 } else { 540 }),
            );
        }
        assert_eq!(m.now.state, State::Tight);
        assert_eq!((m.peaks.tight, m.events.len()), (1, 1));
        // A calm spell shorter than CALMER_MS starts over.
        let mut m = Monitor::default();
        m.observe(0, BUDGET, leaving(300));
        m.observe(10_000, BUDGET, leaving(3000));
        m.observe(14_000, BUDGET, leaving(300));
        m.observe(16_000, BUDGET, leaving(3000));
        m.observe(20_000, BUDGET, leaving(3000));
        assert_eq!(m.now.state, State::Tight);
        m.observe(21_000, BUDGET, leaving(3000));
        assert_eq!(m.now.state, State::Warm);
    }

    #[test]
    fn a_fast_burn_near_the_budget_is_seen_ahead() {
        let t = Thresholds::of(BUDGET);
        let rate = |mib: u64| (mib * MIB) as i64;
        // Warm by its room, 1000 MiB at 400 MiB/s is 2.5 s away.
        assert_eq!(classify(t, 1000 * MIB, rate(400)), State::Critical);
        assert_eq!(classify(t, 1000 * MIB, rate(150)), State::Tight);
        assert_eq!(classify(t, 1000 * MIB, rate(20)), State::Warm);
        assert_eq!(classify(t, 1000 * MIB, rate(0) - rate(400)), State::Warm);
        // A load into an empty card is no danger.
        assert_eq!(classify(t, 6000 * MIB, rate(2000)), State::Calm);
        assert_eq!(exhaustion_ms(1000 * MIB, rate(500)), Some(2_000));
        assert_eq!(exhaustion_ms(1000 * MIB, 0), None);
        // Through the monitor: Tight while the room still says Warm.
        let mut m = Monitor::default();
        for i in 0..=8u64 {
            m.observe(i * 250, BUDGET, leaving(1800) + i * 50 * MIB);
        }
        assert!(m.now.headroom() > t.tight);
        assert_eq!(m.now.state, State::Tight);
        assert!(m.events.back().is_some_and(|e| e.predicted));
    }

    #[test]
    fn peaks_count_each_crossing_once() {
        let mut m = Monitor::default();
        for (ms, used) in [
            (0, BUDGET + MIB),
            (10_000, BUDGET + 2 * MIB),
            (20_000, leaving(9)),
            (30_000, BUDGET + MIB),
        ] {
            m.observe(ms, BUDGET, used);
        }
        assert_eq!(m.peaks.over_budget, 2);
        assert_eq!(m.peaks.critical, 1);
        assert_eq!(m.peaks.used, BUDGET + 2 * MIB);
        assert_eq!(m.peaks.least_headroom, Some(0));
        m.observe(40_000, 0, GIB);
        assert_eq!(m.now.budget, BUDGET, "no budget, no reading");
        // The unsaid changes are bounded.
        for i in 0..100u64 {
            for j in 0..20 {
                m.observe(100_000 + i * 100_000 + j * 2_000, BUDGET, leaving(3000));
            }
            m.observe(190_000 + i * 100_000, BUDGET, leaving(9));
        }
        assert!(m.events.len() <= EVENTS_MOST);
    }

    #[test]
    fn the_policy_rescues_only_when_tight_with_room_wanted_and_something_to_give() {
        use LifeboatDecision::{Hold, Rescue};
        let mut p = Policy::default();
        let cache = 400 * MIB;
        assert_eq!(
            p.decide(0, at(State::Warm, 700, 0), cache),
            Hold(HoldReason::NotNeeded)
        );
        assert_eq!(
            p.decide(0, at(State::Tight, 900, 0), cache),
            Hold(HoldReason::NotNeeded)
        );
        assert_eq!(
            p.decide(0, at(State::Tight, 300, 0), 0),
            Hold(HoldReason::Empty)
        );
        assert_eq!(
            p.decide(0, at(State::Tight, 300, 0), MIB),
            Hold(HoldReason::TooSmall)
        );
        // Back to 512 + 128 MiB of room.
        assert_eq!(
            p.decide(0, at(State::Tight, 300, 0), cache),
            Rescue {
                state: State::Tight,
                bytes: 340 * MIB,
                wanted: 340 * MIB
            }
        );
        // A burn asks for what it takes in two seconds, the cache caps it.
        let mut q = Policy::default();
        assert_eq!(
            q.decide(0, at(State::Tight, 300, 100 << 20), cache),
            Rescue {
                state: State::Tight,
                bytes: cache,
                wanted: 540 * MIB
            }
        );
    }

    #[test]
    fn rescues_keep_their_distance() {
        let mut p = Policy::default();
        let tight = at(State::Tight, 300, 0);
        let critical = at(State::Critical, 50, 0);
        let rescued = |d| matches!(d, LifeboatDecision::Rescue { .. });
        assert!(rescued(p.decide(1_000, tight, GIB)));
        assert_eq!(
            p.decide(3_999, tight, GIB),
            LifeboatDecision::Hold(HoldReason::Cooldown)
        );
        assert!(rescued(p.decide(4_000, tight, GIB)));
        // Critical waits less.
        assert_eq!(
            p.decide(4_749, critical, GIB),
            LifeboatDecision::Hold(HoldReason::Cooldown)
        );
        assert!(rescued(p.decide(4_750, critical, GIB)));
    }

    #[test]
    fn observing_changes_nothing_but_its_own_counts() {
        let kept = crate::mips::kept_bytes();
        let mut m = Monitor {
            disposable: Disposable {
                kept: 300 * MIB,
                ..Disposable::default()
            },
            ..Monitor::default()
        };
        m.observe(0, Mode::Observe.budget(BUDGET), leaving(100));
        let first = m.decide(0);
        assert!(matches!(first, LifeboatDecision::Rescue { bytes, .. } if bytes == 300 * MIB));
        m.decide(10_000);
        // Counted, never taken: the cache and the figures are as they were.
        assert_eq!(
            m.would,
            WouldRescue {
                times: 2,
                largest: 300 * MIB
            }
        );
        assert_eq!(m.disposable.reclaimable(), 300 * MIB);
        assert_eq!(m.now.budget, BUDGET);
        assert_eq!(crate::mips::kept_bytes(), kept);
    }
}
