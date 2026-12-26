//! Whether a DualSense's Bluetooth link can carry the stream of its haptics
//! ([`crate::bt_haptics`]). From StuartVoid/dualsense-ps5-compatibility
//! (GPL-3.0-or-later), after VODKA's pull request 518 (swad231).
//!
//! On a good link a DualSense sends 250 input reports a second or more. One
//! far below that (some USB adapters: about 33 a second) has no room for the
//! stream either: it would crowd the pad's input out, and its buttons and
//! sticks would stop whenever it vibrates. So the input reports of the first
//! two seconds are counted before anything streams, and while it does, the
//! input is watched. A pad that is not streamed to keeps its own rumble, and
//! is counted again every ten seconds: other Bluetooth sound on the same
//! adapter slows a link only while it plays.

use std::sync::LazyLock;
use std::time::{Duration, Instant};

/// How long the reports are counted.
const SPAN: Duration = Duration::from_secs(2);
/// The input silent this long while the stream goes out: the link does not carry both.
const STALL: Duration = Duration::from_millis(150);
/// The link is then counted anew at once, since it drops out for other reasons too; from this many times on it waits first.
const STALLS: u32 = 3;
/// For how long, as one that is too slow does.
const AGAIN: Duration = Duration::from_secs(10);

/// `LARP_DS_BT_MIN_RATE`: the fewest input reports a second for a stream; 0: any link will do.
pub(super) fn min_rate() -> u32 {
    const USUAL: u32 = 100;
    static FROM_ENVIRONMENT: LazyLock<u32> =
        LazyLock::new(|| std::env::var("LARP_DS_BT_MIN_RATE").ok().and_then(|rate| rate.trim().parse().ok()).unwrap_or(USUAL));
    *FROM_ENVIRONMENT
}

enum State {
    /// Counts since the first report, of which there were `seen` before; `None`: none came yet.
    Counts { since: Option<Instant>, seen: u32 },
    /// Carries the stream; there were `seen` reports at the last look that found a new one.
    Carries { last: Instant, seen: u32 },
    /// Does not, and is counted again then.
    Waits { until: Instant },
}

/// What a look at the link found new.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Found {
    /// It can carry the stream, with this many reports a second.
    Fast(f64),
    /// It cannot: too few.
    Slow(f64),
    /// The input stopped under the stream; whether for the last time before a longer wait.
    Stalled(bool),
}

pub(super) struct Link {
    min_rate: u32,
    state: State,
    stalls: u32,
    /// It is known (and was said) that the link is slow.
    slow: bool,
}

impl Link {
    /// The link of a pad that has just connected.
    pub(super) fn new(min_rate: u32) -> Self {
        Self { min_rate, state: State::Counts { since: None, seen: 0 }, stalls: 0, slow: false }
    }

    /// Whether the stream may go out.
    pub(super) fn carries(&self) -> bool {
        self.min_rate == 0 || matches!(self.state, State::Carries { .. })
    }

    /// A look at `now`: `inputs` reports came since the pad connected (a count that may run over), and whether the stream goes out.
    pub(super) fn look(&mut self, inputs: u32, streams: bool, now: Instant) -> Option<Found> {
        if self.min_rate == 0 {
            return None;
        }
        match &mut self.state {
            State::Counts { since: since @ None, seen } => {
                if inputs != *seen {
                    (*since, *seen) = (Some(now), inputs);
                }
                None
            }
            State::Counts { since: Some(since), seen } => {
                let span = now.saturating_duration_since(*since);
                if span < SPAN {
                    return None;
                }
                let rate = f64::from(inputs.wrapping_sub(*seen)) / span.as_secs_f64();
                if rate >= f64::from(self.min_rate) {
                    self.slow = false;
                    self.state = State::Carries { last: now, seen: inputs };
                    return Some(Found::Fast(rate));
                }
                self.state = State::Waits { until: now + AGAIN };
                (!std::mem::replace(&mut self.slow, true)).then_some(Found::Slow(rate))
            }
            State::Carries { last, seen } => {
                if inputs != *seen || !streams {
                    (*last, *seen) = (now, inputs);
                } else if now.saturating_duration_since(*last) >= STALL {
                    self.stalls += 1;
                    let waits = self.stalls >= STALLS;
                    self.state = if waits { State::Waits { until: now + AGAIN } } else { State::Counts { since: None, seen: inputs } };
                    return Some(Found::Stalled(waits));
                }
                None
            }
            State::Waits { until } => {
                if now >= *until {
                    self.stalls = 0;
                    self.state = State::Counts { since: None, seen: inputs };
                }
                None
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A pad whose reports come `every` so often until `silent`, looked at every 10 ms for `seconds` from `clock` on: what was found, and when.
    fn run(link: &mut Link, clock: &mut Instant, every: Duration, silent: Duration, seconds: u64) -> Vec<(u64, Found)> {
        let start = *clock;
        *clock += Duration::from_secs(seconds);
        (0..seconds * 100)
            .filter_map(|look| {
                let at = Duration::from_millis(look * 10);
                let inputs = (at.min(silent).as_micros() / every.as_micros()) as u32;
                let streams = link.carries();
                link.look(inputs, streams, start + at).map(|found| (look * 10, found))
            })
            .collect()
    }

    const NEVER: Duration = Duration::from_secs(3600);

    #[test]
    fn a_fast_link_carries_the_stream_after_two_seconds() {
        let (mut link, mut clock) = (Link::new(100), Instant::now());
        assert!(!link.carries());
        let found = run(&mut link, &mut clock, Duration::from_millis(4), NEVER, 60);
        assert!(matches!(found[..], [(2000..=2020, Found::Fast(rate))] if (rate - 250.0).abs() < 2.0), "{found:?}");
        assert!(link.carries());
    }

    #[test]
    fn a_slow_link_does_not_and_is_said_once() {
        let (mut link, mut clock) = (Link::new(100), Instant::now());
        let found = run(&mut link, &mut clock, Duration::from_millis(30), NEVER, 60);
        assert!(matches!(found[..], [(2000..=2050, Found::Slow(rate))] if (rate - 33.3).abs() < 1.0), "{found:?}");
        assert!(!link.carries());
        // Once it is fast enough, it does: counted again within ten seconds and two.
        let found = run(&mut link, &mut clock, Duration::from_millis(4), NEVER, 13);
        assert!(matches!(found[..], [(_, Found::Fast(_))]), "{found:?}");
        assert!(link.carries());
    }

    #[test]
    fn the_stream_stops_when_the_input_does() {
        let (mut link, mut clock) = (Link::new(100), Instant::now());
        let found = run(&mut link, &mut clock, Duration::from_millis(4), Duration::from_secs(5), 60);
        assert!(matches!(found[..], [(_, Found::Fast(_)), (5150..=5160, Found::Stalled(false))]), "{found:?}");
        assert!(!link.carries(), "a silent pad is not counted either");
        // Twice more, and it waits.
        for waits in [false, true] {
            let found = run(&mut link, &mut clock, Duration::from_millis(4), Duration::from_secs(5), 6);
            assert!(matches!(found[..], [(_, Found::Fast(_)), (_, Found::Stalled(last))] if last == waits), "{found:?}");
        }
        let found = run(&mut link, &mut clock, Duration::from_millis(4), NEVER, 13);
        assert!(matches!(found[..], [(9_000.., Found::Fast(_))]), "{found:?}");
    }

    #[test]
    fn an_input_that_stops_without_a_stream_is_nothing_to_it() {
        let (mut link, start) = (Link::new(100), Instant::now());
        for look in 0..=300 {
            link.look(look * 3, false, start + Duration::from_millis(u64::from(look) * 10));
        }
        assert!(link.carries());
        assert_eq!(link.look(900, false, start + Duration::from_secs(60)), None);
        assert_eq!(link.look(900, true, start + Duration::from_secs(60) + STALL / 2), None);
        assert_eq!(link.look(900, true, start + Duration::from_secs(60) + STALL), Some(Found::Stalled(false)));
    }

    #[test]
    fn without_a_least_rate_any_link_will_do() {
        let (mut link, mut clock) = (Link::new(0), Instant::now());
        assert!(link.carries());
        assert_eq!(run(&mut link, &mut clock, Duration::from_secs(1), Duration::from_secs(2), 30), []);
        assert!(link.carries());
    }
}
