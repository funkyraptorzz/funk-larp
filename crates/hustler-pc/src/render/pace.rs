//! When the engine's frames begin and its pictures may be shown (`docs/PC_RENDER.md`, "Pace").
//!
//! The engine tells its device how long a frame is to be and then waits for events: the beginning of the next frame, which it only looks at and
//! goes on without, and the turn of the screen's picture, for which it does wait before each present. That holds it to its rate. Here one clock
//! stands for all of them. It ticks once in the length of a frame, and an event happens once a tick, so no two waits for the same one end on one tick.
//!
//! The engine's own time goes on by the length of a frame at least, however short the frame was. So no frame may be shorter than that, also none after
//! one that took too long: a wait that comes late ends at once, and that event's ticks are counted from there on. (Kept on the old ones, the next frame
//! was as much shorter as the last one was longer, and the game ran ahead of the clock on the wall. After Fidelity's `frame.rs`, GPL-3.0-or-later; the
//! moved ticks are Vodka's, there from recompdev/tequila.)
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};

/// What a wait of the engine's is for: that one counts its frames.
const FRAME: u32 = 0;
/// The engine begins its frame although the wait's time was up.
const BEGINS_ANYWAY: u32 = 2;
/// The shortest frame the engine asks for.
const SIXTIETH: Duration = Duration::from_micros(16_667);
/// Windows wakes a thread somewhat late: the end of a wait is not slept.
const AWAKE: Duration = Duration::from_micros(1500);

/// How long a frame is when the engine asks for `asked` and the player wants at most `cap` of them a second. The engine's own settings end at 60,
/// so what is as short as that is as short as the player likes; what it wants longer (a film of 30 pictures a second) stays so. But after a change of
/// the cap it goes on asking for what it asked for before (`stale`): that is no wish of its own.
fn length(asked: Duration, cap: Option<u32>, stale: Option<Duration>) -> Duration {
    match cap.filter(|&c| c > 0).map(|c| Duration::from_secs(1) / c) {
        Some(least) if asked > SIXTIETH && stale != Some(asked) => asked.max(least),
        Some(least) => least,
        None => asked,
    }
}

/// The ticks of one event: since when they are counted, and the tick that was then.
#[derive(Clone, Copy)]
struct Ticks {
    since: Instant,
    first: u64,
}

struct Clock {
    asked: Duration,
    /// The player's cap when it was looked at last, and what the engine asked for when that changed.
    cap: Option<u32>,
    stale: Option<Duration>,
    /// The length of a frame now.
    every: Duration,
    /// Each event has its own; they begin together.
    ticks: [Ticks; 3],
    /// The tick the last wait for each event ended on.
    last: [u64; 3],
}

impl Clock {
    fn new(now: Instant, every: Duration) -> Clock {
        Clock { asked: SIXTIETH, cap: None, stale: None, every, ticks: [Ticks { since: now, first: 0 }; 3], last: [0; 3] }
    }

    /// Frames are `every` long from `now` on.
    fn set(&mut self, every: Duration, now: Instant) {
        // (Ticks only count up.)
        let first = self.last.into_iter().max().unwrap_or(0);
        self.every = every;
        self.ticks = [Ticks { since: now, first }; 3];
    }

    /// The engine asks for frames of this length.
    fn asks(&mut self, asked: Duration, cap: Option<u32>, now: Instant) {
        (self.asked, self.cap) = (asked, cap);
        self.stale = self.stale.filter(|&s| s == asked);
        self.set(length(asked, cap, self.stale), now);
    }

    /// The player's cap may have changed.
    fn capped(&mut self, cap: Option<u32>, now: Instant) {
        if cap != self.cap {
            (self.cap, self.stale) = (cap, Some(self.asked));
            self.set(length(self.asked, cap, self.stale), now);
        }
    }

    /// The tick a wait for `event` that begins `now` and lasts `limit` at the most is to end on, and how long that takes. (Longer than `limit`: its
    /// time is up first.)
    fn next(&mut self, event: usize, limit: Duration, now: Instant) -> (u64, Duration) {
        let Ticks { since, first } = self.ticks[event];
        let (gone, every) = (now.saturating_duration_since(since).as_nanos(), self.every.as_nanos().max(1));
        let last = self.last[event];
        let tick = (first + (gone / every) as u64 + 1).max(last + 1);
        let left = Duration::from_nanos((u128::from(tick - first) * every).saturating_sub(gone) as u64);
        // What has happened since the last wait for it ended is not waited for again: a frame that took longer than a tick goes on at once.
        if limit < left || tick == last + 1 {
            return (tick, left);
        }
        // The next one ends a whole frame after this. (Not for a wait that only looks: that begins no frame.)
        if limit >= self.every {
            self.ticks[event] = Ticks { since: now, first: tick - 1 };
        }
        (tick - 1, Duration::ZERO)
    }
}

/// See the module.
pub(super) struct Pace {
    clock: Mutex<Clock>,
    /// The most frames a second the player wants.
    cap: fn() -> Option<u32>,
    /// Is told that a frame begins, with the length it should have, and says its number.
    begins: fn(Duration) -> u64,
    /// Waits that ended with their event, of them at once, and with their time; microseconds slept.
    counts: [AtomicU64; 4],
}

impl Pace {
    pub(super) fn new(cap: fn() -> Option<u32>, begins: fn(Duration) -> u64) -> Pace {
        Pace { clock: Mutex::new(Clock::new(Instant::now(), SIXTIETH)), cap, begins, counts: Default::default() }
    }

    fn clock(&self) -> std::sync::MutexGuard<'_, Clock> {
        self.clock.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The engine wants frames of so many microseconds (0: as it likes).
    pub(super) fn set(&self, microseconds: u32) {
        let asked = if microseconds == 0 { SIXTIETH } else { Duration::from_micros(microseconds.into()) };
        let every = {
            let mut c = self.clock();
            c.asks(asked, (self.cap)(), Instant::now());
            c.every
        };
        tracing::info!("PC renderer: the engine wants a frame every {microseconds} microseconds; it gets one every {every:?}");
    }

    /// Waits for an event, `milliseconds` at the most. Whether it came, and the number of the frame that begins with it.
    pub(super) fn wait(&self, event: u32, milliseconds: u32, how: u32) -> (bool, Option<u64>) {
        let place = (event as usize).min(2);
        let limit = Duration::from_millis(milliseconds.into());
        let (tick, left, every) = {
            let mut c = self.clock();
            let now = Instant::now();
            c.capped((self.cap)(), now);
            let (tick, left) = c.next(place, limit, now);
            (tick, left, c.every)
        };
        let came = left <= limit;
        let slept = left.min(limit);
        sleep(slept);
        if came {
            let mut c = self.clock();
            c.last[place] = c.last[place].max(tick);
        }
        let [with, at_once, without, time] = &self.counts;
        if came { with } else { without }.fetch_add(1, Relaxed);
        at_once.fetch_add((came && left.is_zero()).into(), Relaxed);
        time.fetch_add(slept.as_micros() as u64, Relaxed);
        let begins = event == FRAME && (came || how & BEGINS_ANYWAY != 0);
        (came, begins.then(|| (self.begins)(every)))
    }

    pub(super) fn line(&self) -> String {
        let (asked, every) = {
            let c = self.clock();
            (c.asked, c.every)
        };
        let [with, at_once, without, time] = self.counts.each_ref().map(|c| c.load(Relaxed));
        format!("pace: a frame every {every:?} (the engine asks for {asked:?}); {with} waits for an event, {at_once} of them over at once, {without} that only looked; slept {} ms in all", time / 1000)
    }
}

fn sleep(time: Duration) {
    if time.is_zero() {
        return;
    }
    let until = Instant::now() + time;
    if let Some(most) = time.checked_sub(AWAKE) {
        std::thread::sleep(most);
    }
    while Instant::now() < until {
        std::hint::spin_loop();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MS: Duration = Duration::from_millis(1);

    #[test]
    fn a_frame_is_as_long_as_the_engine_and_the_player_want() {
        let of = |us, cap| length(Duration::from_micros(us), cap, None).as_micros();
        assert_eq!([None, Some(0), Some(60), Some(240), Some(40), Some(30)].map(|cap| of(16_667, cap)), [16_667, 16_667, 16_666, 4_166, 25_000, 33_333]);
        // Shorter than its shortest is no shorter than the player's.
        assert_eq!((of(8_333, None), of(8_333, Some(60))), (8_333, 16_666));
        // What it wants longer stays; a player who wants fewer gets fewer.
        assert_eq!([None, Some(240), Some(20)].map(|cap| of(33_333, cap)), [33_333, 33_333, 50_000]);
    }

    #[test]
    fn a_new_cap_counts_although_the_engine_asks_as_before() {
        let start = Instant::now();
        let mut c = Clock::new(start, SIXTIETH);
        let us = Duration::from_micros;
        c.asks(us(33_333), Some(30), start);
        assert_eq!(c.every, Duration::from_secs(1) / 30);
        // From 30 to 120: it goes on asking for a thirtieth, and may.
        c.capped(Some(120), start);
        assert_eq!(c.every, Duration::from_secs(1) / 120);
        c.asks(us(33_333), Some(120), start);
        assert_eq!(c.every, Duration::from_secs(1) / 120);
        // It asked for something else since: a thirtieth is its own wish then (a film).
        c.asks(us(16_667), Some(120), start);
        c.asks(us(33_333), Some(120), start);
        assert_eq!(c.every, us(33_333));
    }

    #[test]
    fn an_event_happens_once_a_tick_and_the_next_one_a_whole_frame_later() {
        let start = Instant::now();
        let mut c = Clock::new(start, 10 * MS);
        let ever = 1000 * MS;
        assert_eq!(c.next(2, ever, start + 3 * MS), (1, 7 * MS));
        c.last[2] = 1;
        // Woken a little early: the next one is a tick later all the same. Another event has its own.
        assert_eq!(c.next(2, ever, start + 9 * MS), (2, 11 * MS));
        assert_eq!(c.next(0, ever, start + 9 * MS), (1, MS));
        // A little late: the wait is shorter by that.
        assert_eq!(c.next(2, ever, start + 12 * MS), (2, 8 * MS));
        // Late by more than a tick: over at once, on the tick that passed; and the next one a whole frame after that.
        assert_eq!(c.next(2, ever, start + 34 * MS), (3, Duration::ZERO));
        c.last[2] = 3;
        assert_eq!(c.next(2, ever, start + 36 * MS), (4, 8 * MS));
        // One that only looks finds nothing unless the tick is that near, and moves none: the other event's are where they were.
        assert_eq!(c.next(0, Duration::ZERO, start + 34 * MS), (4, 6 * MS));
        assert_eq!(c.next(0, 6 * MS, start + 34 * MS), (3, Duration::ZERO));
        assert_eq!(c.next(0, 6 * MS, start + 34 * MS), (3, Duration::ZERO));
        // Frames of another length count on from the last tick.
        c.set(20 * MS, start + 50 * MS);
        assert_eq!(c.next(2, ever, start + 55 * MS), (4, 15 * MS));
        assert_eq!(c.next(0, ever, start + 55 * MS), (3, Duration::ZERO));
    }

    /// The engine's time goes on by the length of a frame at least; each frame here is work of so many milliseconds and the wait at its end.
    #[test]
    fn the_game_never_runs_ahead_of_the_clock_on_the_wall() {
        for every in [Duration::from_secs(1) / 30, 25 * MS, SIXTIETH, Duration::from_secs(1) / 120, MS] {
            for work in [&[45, 10, 45, 10, 20, 90, 5, 5, 5][..], &[34, 32, 34, 32, 34, 32], &[5; 20], &[60; 20], &[9, 8, 9, 7, 9, 1, 1], &[17, 15, 40, 1, 1, 1, 1]] {
                let start = Instant::now();
                let mut c = Clock::new(start, every);
                let (mut now, mut game) = (start, Duration::ZERO);
                for &w in work {
                    let began = now;
                    now += w * MS;
                    let (tick, left) = c.next(2, 1000 * MS, now);
                    assert!(tick > c.last[2]);
                    c.last[2] = tick;
                    now += left;
                    game += (now - began).max(every);
                }
                assert_eq!(game, now - start, "{work:?} with frames of {every:?}");
            }
        }
    }

    #[test]
    fn a_frame_is_counted_where_it_begins() {
        static BEGAN: AtomicU64 = AtomicU64::new(0);
        let p = Pace::new(|| Some(200), |every| {
            assert_eq!(every, 5 * MS);
            BEGAN.fetch_add(1, Relaxed) + 1
        });
        p.set(16_667);
        // The engine's loop: it looks whether its frame may begin and begins it, and waits for the turn of the picture.
        let began = Instant::now();
        for n in 1..=10 {
            assert_eq!(p.wait(FRAME, 0, BEGINS_ANYWAY).1, Some(n));
            assert_eq!(p.wait(2, u32::MAX, 0), (true, None));
        }
        let took = began.elapsed();
        assert!(took >= 49 * MS && took < 90 * MS, "{took:?}");
        // One that only looks, and does not begin it.
        assert_eq!(p.wait(FRAME, 0, 0), (false, None));
        assert_eq!(BEGAN.load(Relaxed), 10);
        // And one that waits for it.
        assert_eq!(p.wait(FRAME, u32::MAX, 0), (true, Some(11)));
    }
}
