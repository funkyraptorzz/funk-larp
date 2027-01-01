//! Time the player skips: a night's sleep, mostly.
//!
//! The mod's weather doesn't go along when the game's clock jumps ([`crate::clock`]), so when the
//! player sleeps it has to be told. The clock jumps for other reasons too: a loaded save brings its own, and missions set it.
//! What tells them apart is who moves it. The scripts move it with a few commands
//! (`game::id::MOVE_THE_CLOCK`), a load doesn't. Those calls are watched (PengVIn's native watch),
//! and each one's own move is noted here, so a jump that comes from anything else never counts.
//! A mission's doesn't either, nor one behind a loading screen. A mission can set the clock on a dark
//! screen before anything shows that it is one, so what a move was is told only once it is light.
//!
//! What was moved and whether it counts is here, without the game, so it is tested.

use std::sync::Mutex;

/// The clock at rest for this long (game timer ms) ends a skip. Scripts set the day and the hour
/// one after the other, or wind the clock on over a few seconds.
const SETTLED_MS: u64 = 500;
/// And so long in plain sight: a mission that sets the clock may be known as one only a little later.
/// On a dark screen that is known by the time it is light again.
const IN_SIGHT_MS: u64 = 3_000;
/// Less than this (in-game minutes) is no skip: scripts nudge the clock too, or keep it still.
pub const LEAST_MIN: i64 = 5;
/// More than this (in-game minutes) is no sleep: the story moves on by days.
pub const MOST_MIN: i64 = 48 * 60;

/// What the scripts have moved the clock by (in-game minutes) since the last tick, if they have.
static NOTED: Mutex<Option<i64>> = Mutex::new(None);

/// A script's command has just moved the clock by `minutes`.
pub fn note(minutes: i64) {
    if minutes != 0 {
        *NOTED.lock().unwrap_or_else(|e| e.into_inner()).get_or_insert(0) += minutes;
    }
}

/// What was noted since this was last asked.
pub fn noted() -> Option<i64> {
    NOTED.lock().unwrap_or_else(|e| e.into_inner()).take()
}

/// What a move of the clock was.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Moved {
    /// So many in-game minutes went by: the weather goes along.
    Skipped(i64),
    /// Not the player's doing: the weather stays.
    Mission(i64),
    Loading(i64),
    /// Back, or further than anyone sleeps.
    Set(i64),
}

/// Follows the scripts' moves of the clock, from the first to where it rests.
#[derive(Clone, Copy, Debug, Default)]
pub struct Skips {
    /// Moved so far (in-game minutes), and when last (game timer ms); `None` at rest.
    moving: Option<(i64, u64)>,
    mission: bool,
    loading: bool,
    dark: bool,
}

impl Skips {
    /// A tick at `now_ms`, with what was [`noted`] since the last one. In a mission, or behind a
    /// loading screen, at any time from the first move on: not a skip. What it was is told once the
    /// clock rests and the screen isn't `dark`.
    pub fn tick(&mut self, noted: Option<i64>, now_ms: u64, mission: bool, loading: bool, dark: bool) -> Option<Moved> {
        if let Some(minutes) = noted {
            self.moving = Some((self.ahead() + minutes, now_ms));
        }
        let (minutes, last) = self.moving?;
        self.mission |= mission;
        self.dark |= dark;
        // Only a load sets the timer back.
        self.loading |= loading || now_ms < last;
        let rest = if self.dark { SETTLED_MS } else { IN_SIGHT_MS };
        if dark || now_ms >= last && now_ms - last < rest {
            return None;
        }
        let was = std::mem::take(self);
        Some(match minutes {
            m if was.loading => Moved::Loading(m),
            m if was.mission => Moved::Mission(m),
            m @ LEAST_MIN..=MOST_MIN => Moved::Skipped(m),
            m => Moved::Set(m),
        })
    }

    /// Whether the clock is on the move.
    pub fn moving(&self) -> bool {
        self.moving.is_some()
    }

    /// How far the game's clock is ahead of the weather for now (in-game minutes): until it rests,
    /// the weather goes on by the time of day it was.
    pub fn ahead(&self) -> i64 {
        self.moving.map_or(0, |(minutes, _)| minutes)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Ticks every 30 ms from `from` in plain sight until the move is told (or five seconds have
    /// gone by).
    fn rest(s: &mut Skips, from: u64) -> Option<(Moved, u64)> {
        (1..=170).map(|i| from + i * 30).find_map(|at| s.tick(None, at, false, false, false).map(|m| (m, at)))
    }

    #[test]
    fn a_nights_sleep_is_told_as_soon_as_it_is_light() {
        let mut s = Skips::default();
        assert_eq!(s.tick(None, 10_000, false, false, true), None);
        assert_eq!(s.tick(Some(8 * 60), 10_030, false, false, true), None);
        for at in (10_060..20_000).step_by(30) {
            assert_eq!(s.tick(None, at, false, false, true), None);
        }
        assert_eq!((s.moving(), s.ahead()), (true, 480));
        assert_eq!(s.tick(None, 20_010, false, false, false), Some(Moved::Skipped(480)));
        assert_eq!((s.moving(), s.ahead()), (false, 0));
        assert_eq!(rest(&mut s, 20_010), None);
        // Set just before it is light: once it rests.
        s.tick(Some(8 * 60), 30_000, false, false, true);
        let (moved, at) = rest(&mut s, 30_000).unwrap();
        assert_eq!(moved, Moved::Skipped(480));
        assert!((500..=530).contains(&(at - 30_000)), "{at}");
    }

    #[test]
    fn in_plain_sight_it_is_told_a_little_later() {
        let mut s = Skips::default();
        s.tick(Some(8 * 60), 10_000, false, false, false);
        let (moved, at) = rest(&mut s, 10_000).unwrap();
        assert_eq!(moved, Moved::Skipped(480));
        assert!((3_000..=3_030).contains(&(at - 10_000)), "{at}");
    }

    #[test]
    fn the_day_and_the_hour_set_one_after_the_other_are_one_move() {
        // From 22:00 to 7:00: first the hour, 15 hours back, then the next day. Or the other way.
        for (first, then) in [(-900, 1_440), (1_440, -900)] {
            let mut s = Skips::default();
            assert_eq!(s.tick(Some(first), 1_000, false, false, false), None);
            assert_eq!(s.tick(Some(then), 1_060, false, false, false), None);
            assert_eq!(rest(&mut s, 1_060).unwrap().0, Moved::Skipped(540));
        }
    }

    #[test]
    fn a_clock_wound_on_for_seconds_is_one_move() {
        let mut s = Skips::default();
        for i in 0..100 {
            assert_eq!(s.tick(Some(6), 1_000 + i * 35, false, false, i % 2 == 0), None);
        }
        assert_eq!(rest(&mut s, 1_000 + 99 * 35).unwrap().0, Moved::Skipped(600));
    }

    #[test]
    fn missions_loads_and_a_clock_set_are_no_sleep() {
        // A mission or a loading screen seen at any time of it, on a dark screen or not.
        for dark in [true, false] {
            for when in 0..4 {
                for (mission, loading, want) in
                    [(true, false, Moved::Mission(300)), (false, true, Moved::Loading(300)), (true, true, Moved::Loading(300))]
                {
                    let mut s = Skips::default();
                    let mut told = None;
                    for (i, at) in [1_000, 2_500, 3_900, 4_000].into_iter().enumerate() {
                        assert_eq!(told, None);
                        let noted = (i == 0).then_some(300);
                        told = s.tick(noted, at, mission && i == when, loading && i == when, dark && i < 3);
                    }
                    assert_eq!(told, Some(want));
                    // Only that one move.
                    s.tick(Some(300), 5_000, false, false, false);
                    assert_eq!(rest(&mut s, 5_000).unwrap().0, Moved::Skipped(300));
                }
            }
        }
        for m in [-600, -1, 1, LEAST_MIN - 1, MOST_MIN + 1, 60 * 1_440] {
            let mut s = Skips::default();
            s.tick(Some(m), 1_000, false, false, false);
            assert_eq!(rest(&mut s, 1_000).unwrap().0, Moved::Set(m), "{m}");
        }
    }

    #[test]
    fn a_timer_set_back_is_a_load() {
        let mut s = Skips::default();
        s.tick(Some(300), 900_000, false, false, true);
        assert_eq!(s.tick(None, 2_000, false, false, true), None);
        assert_eq!(s.tick(None, 2_030, false, false, false), Some(Moved::Loading(300)));
        assert!(!s.moving());
    }

    #[test]
    fn moves_noted_add_up_until_asked() {
        assert_eq!(noted(), None);
        note(0);
        assert_eq!(noted(), None);
        note(-900);
        note(1_440);
        assert_eq!(noted(), Some(540));
        assert_eq!(noted(), None);
    }
}
