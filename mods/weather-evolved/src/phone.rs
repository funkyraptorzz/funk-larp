//! The phone's Weather app.
//!
//! What the app shows as the weather now is the weather the game runs, the mod's included. Its
//! next five hours and its tomorrow come from `GET_WEATHER_FORECAST`, which knows only the game's
//! own calendar. The scripts' calls of that command are watched (PengVIn's native watch), and
//! once the game has answered, the mod's coming weather goes over the answer.
//!
//! What was asked and where the answer goes is here, without the game, so it is tested.

/// How far ahead the mod answers, in in-game hours (the app's tomorrow is 24).
pub const MOST_HOURS: f32 = 24.0;

/// One call of `GET_WEATHER_FORECAST`: (f32 hours, u32* from, u32* to, f32* how far, f32* the
/// temperature of each, bool in the player's unit).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Question {
    pub hours: f32,
    /// Where the answer goes, in the command's order.
    out: [usize; 5],
    /// Temperatures in the unit the player set, not in Celsius.
    pub players_unit: bool,
}

impl Question {
    /// The call with these argument cells. `None` for one the mod leaves to the game: about now
    /// (the characters' feeling hot or cold asks that), or further ahead than [`MOST_HOURS`].
    pub fn read(args: &[u64]) -> Option<Question> {
        let &[hours, from, to, blend, warm_from, warm_to, unit, ..] = args else { return None };
        let hours = f32::from_bits(hours as u32);
        (hours > 0.0 && hours <= MOST_HOURS).then_some(Question {
            hours,
            out: [from, to, blend, warm_from, warm_to].map(|p| p as usize),
            players_unit: unit & 0xFF != 0,
        })
    }

    /// A call about now, which the game answers itself: where that has a weather each and its temperature.
    pub fn about_now(args: &[u64]) -> Option<(Question, [(usize, usize); 2])> {
        let &[hours, from, to, _, warm_from, warm_to, unit, ..] = args else { return None };
        let q = Question { hours: f32::from_bits(hours as u32), out: [0; 5], players_unit: unit & 0xFF != 0 };
        (q.hours == 0.0).then_some((q, [(from as usize, warm_from as usize), (to as usize, warm_to as usize)]))
    }

    /// The game's own answer: a weather and its temperature, through `read` (four bytes at an address).
    pub fn theirs(&self, mut read: impl FnMut(usize) -> Option<[u8; 4]>) -> Option<(u32, f32)> {
        let mut value = |at: usize| if at == 0 { None } else { read(at).map(u32::from_le_bytes) };
        Some((value(self.out[0])?, f32::from_bits(value(self.out[3])?)))
    }

    /// Answers with one weather and its temperature, through `write` (an address and four bytes).
    pub fn answer(&self, weather: u32, temperature: f32, mut write: impl FnMut(usize, [u8; 4]) -> bool) -> bool {
        let t = temperature.to_bits();
        let values = [weather, weather, 0f32.to_bits(), t, t];
        self.out.iter().zip(values).filter(|&(&at, _)| at != 0).all(|(&at, v)| write(at, v.to_le_bytes()))
    }
}

/// How long an in-game minute lasts by hour of the day where that wasn't timed yet (real ms): as timed in
/// the game over some days. The evening goes slowly and the night quickly.
const TYPICAL_MS: [u32; 24] = [
    2_500, 2_800, 2_700, 3_000, 3_300, 3_600, 3_900, 4_200, 4_700, 4_700, 5_500, 5_200, 4_300, 4_200, 3_800, 4_700, 6_200, 7_000, 7_100,
    7_100, 6_800, 5_500, 2_800, 2_000,
];
/// The shortest and longest it is taken to last: beyond that a script plays with the clock.
const LEAST_MINUTE_MS: u32 = 250;
const MOST_MINUTE_MS: u32 = 120_000;
/// An hour of day is timed once this many of its minutes were.
const ENOUGH_MINUTES: u32 = 10;
/// A clock running at quite another speed than just before is believed after so many minutes in a row.
const ENOUGH_ODD: u32 = 5;

/// How long an in-game minute lasts at each hour of the day. The weather goes by the game's clock, and
/// this says how much play an in-game hour holds, so that a weather is drawn to last minutes of play.
/// `GET_MILLISECONDS_PER_GAME_MINUTE` is no help: it told 2.5 seconds while the clock was timed in the
/// game at 4.2 and 5.9, and at other times at anything from 1.2 to 8.1. It goes mostly by the hour, but
/// the same hour can be half or twice as fast the next day. So it is timed as it goes.
///
/// Nothing that is planned moves for it ([`crate::clock::Hours`]), however odd the clock runs. It is only
/// about how much play that is.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Pace {
    /// What an in-game minute lasts at each hour of the day (real ms), 0 where not timed yet.
    hours: [u32; 24],
    /// How long they last just now, if that was timed.
    now: Option<u32>,
    /// The in-game minute of the last look, and when it began (play time in ms), if seen.
    last: Option<i64>,
    began: Option<u64>,
    /// The minutes timed in this hour, and those in a row at quite another speed: how many, and how
    /// long they lasted together.
    timed: (u32, u64),
    odd: (u32, u64),
}

impl Default for Pace {
    fn default() -> Pace {
        Pace::known([0; 24])
    }
}

impl Pace {
    /// One with these hours timed (0 for one that wasn't).
    pub fn known(hours: [u32; 24]) -> Pace {
        let sane = |ms: u32| if ms == 0 { 0 } else { ms.clamp(LEAST_MINUTE_MS, MOST_MINUTE_MS) };
        Pace { hours: hours.map(sane), now: None, last: None, began: None, timed: (0, 0), odd: (0, 0) }
    }

    /// What [`Pace::known`] takes.
    pub fn figures(&self) -> [u32; 24] {
        self.hours
    }

    /// One look at the game's clock (`game_min`, in in-game minutes) at `play_ms` of play, `counting` or
    /// not: missions hold the clock and slow it down. Only whole minutes seen from their start to their
    /// end count.
    pub fn watch(&mut self, game_min: i64, play_ms: u64, counting: bool) {
        let Some(last) = self.last.replace(game_min) else { return };
        if !counting {
            self.odd = (0, 0);
        }
        if game_min == last {
            if !counting {
                self.began = None;
            }
            return;
        }
        let hour = hour_of(last);
        let on = game_min == last + 1;
        let began = std::mem::replace(&mut self.began, (on && counting).then_some(play_ms));
        if let Some(began) = began.filter(|_| on && counting) {
            self.timed_minute(hour, play_ms.saturating_sub(began));
        }
        if !(0..60).contains(&(game_min - last)) {
            self.now = None; // another time of day
        }
        if hour_of(game_min) != hour || !(0..60).contains(&(game_min - last)) {
            let (n, ms) = std::mem::take(&mut self.timed);
            if n >= ENOUGH_MINUTES {
                let ms = (ms / n as u64) as u32;
                // It differs from day to day: the middle of what it was and is.
                let known = self.minute_ms(hour) as u32;
                self.hours[hour] = ((known + ms) / 2).clamp(LEAST_MINUTE_MS, MOST_MINUTE_MS);
            }
        }
    }

    fn timed_minute(&mut self, hour: usize, ms: u64) {
        if ms > MOST_MINUTE_MS as u64 {
            self.odd = (0, 0); // the clock was stopped
            return;
        }
        let known = self.now_ms(hour);
        let add = |sum: &mut (u32, u64), (n, ms): (u32, u64)| *sum = (sum.0 + n, sum.1 + ms);
        let now = if ms <= known * 2 && ms * 2 >= known {
            self.odd = (0, 0);
            add(&mut self.timed, (1, ms));
            (known * 3 + ms) / 4
        } else {
            // Once: the clock was stopped or set, or the game hung. Time and again: it is the speed now.
            let (n, sum) = self.odd;
            if (sum > known * n as u64) != (ms > known) {
                self.odd = (0, 0);
            }
            add(&mut self.odd, (1, ms));
            if self.odd.0 < ENOUGH_ODD {
                return;
            }
            let (n, sum) = std::mem::take(&mut self.odd);
            add(&mut self.timed, (n, sum));
            sum / n as u64
        };
        self.now = Some(now.clamp(LEAST_MINUTE_MS as u64, MOST_MINUTE_MS as u64) as u32);
    }

    /// Real ms an in-game minute lasts just now, at `hour`.
    pub fn now_ms(&self, hour: usize) -> u64 {
        self.now.map_or_else(|| self.minute_ms(hour), |ms| ms as u64)
    }

    /// Real ms an in-game minute lasts at `hour` as a rule.
    pub fn minute_ms(&self, hour: usize) -> u64 {
        match self.hours[hour] {
            0 => TYPICAL_MS[hour] as u64,
            ms => ms as u64,
        }
    }

    /// As [`Pace::minute_ms`], for each hour.
    pub fn by_hour(&self) -> [u32; 24] {
        std::array::from_fn(|hour| self.minute_ms(hour) as u32)
    }
}

/// The hour of day of an in-game minute.
pub fn hour_of(game_min: i64) -> usize {
    game_min.div_euclid(60).rem_euclid(24) as usize
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    fn cells(hours: f32) -> [u64; 7] {
        [hours.to_bits() as u64, 0x100, 0x108, 0x110, 0x118, 0x120, 1]
    }

    #[test]
    fn the_apps_calls_are_answered_and_others_left_to_the_game() {
        for h in [1.0, 5.0, 24.0] {
            let q = Question::read(&cells(h)).unwrap();
            assert_eq!((q.hours, q.players_unit), (h, true));
        }
        for h in [0.0, -1.0, 24.5, f32::NAN, f32::INFINITY] {
            assert_eq!(Question::read(&cells(h)), None, "{h}");
        }
        assert_eq!(Question::read(&cells(1.0)[..6]), None);
    }

    #[test]
    fn an_answer_goes_where_the_command_puts_its_own() {
        let mut mem = HashMap::new();
        let q = Question::read(&cells(3.0)).unwrap();
        assert!(q.answer(0x54A6_9840, 71.5, |at, v| {
            mem.insert(at, u32::from_le_bytes(v));
            true
        }));
        let t = 71.5f32.to_bits();
        assert_eq!(mem, HashMap::from([(0x100, 0x54A6_9840), (0x108, 0x54A6_9840), (0x110, 0), (0x118, t), (0x120, t)]));
        // The game's own answer is read from the same places.
        assert_eq!(q.theirs(|at| mem.get(&at).map(|v| v.to_le_bytes())), Some((0x54A6_9840, 71.5)));
        assert_eq!(q.theirs(|_| None), None);
        // A place not given is passed over; one that can't be written ends it.
        let mut some = cells(3.0);
        some[2] = 0;
        let mut n = 0;
        assert!(Question::read(&some).unwrap().answer(1, 1.0, |at, _| {
            n += 1;
            at != 0
        }));
        assert_eq!(n, 4);
        assert!(!q.answer(1, 1.0, |_, _| false));
    }

    /// The game's clock at 22:30 one evening.
    const EVENING: i64 = 100 * 1440 + 22 * 60 + 30;

    /// The game's clock running on from `from` for `minutes`, `ms(hour)` real ms a minute, looked
    /// at every 30 ms.
    fn run(p: &mut Pace, from: i64, minutes: i64, ms: impl Fn(usize) -> f64) {
        let (mut min, mut into, mut play) = (from, 0.0, p.began.unwrap_or(77_777));
        while min < from + minutes {
            p.watch(min, play, true);
            play += 30;
            into += 30.0 / ms(hour_of(min));
            if into >= 1.0 {
                into -= 1.0;
                min += 1;
            }
        }
        p.watch(min, play, true);
    }

    fn near(is: u64, ms: f64) -> bool {
        (is as f64 - ms).abs() < 40.0
    }

    #[test]
    fn the_clock_is_timed_by_the_hour() {
        let ms = |h: usize| if (6..20).contains(&h) { 7_500.0 } else { 2_000.0 };
        let mut p = Pace::default();
        run(&mut p, EVENING, 1_500, ms);
        for h in (0..24).filter(|&h| h != 22) {
            // (Twice at 22:30.) The middle of what it mostly is and what it was. (Up to five minutes of another speed are
            // taken for something else.)
            let middle = (TYPICAL_MS[h] as f64 + ms(h)) / 2.0;
            assert!((p.minute_ms(h) as f64 / middle - 1.0).abs() < 0.03, "hour {h}: {}", p.minute_ms(h));
        }
        assert!(near(p.now_ms(12), 2_000.0), "{}", p.now_ms(12));
        assert_eq!(Pace::known(p.figures()).by_hour(), p.by_hour());
        // Another day, twice as fast at noon: the middle again.
        run(&mut p, EVENING + 1_440, 1_440, |h| if h == 12 { 3_750.0 } else { ms(h) });
        assert!((p.minute_ms(12) as f64 / 4_825.0 - 1.0).abs() < 0.05, "{:?}", p.by_hour());
    }

    #[test]
    fn an_hour_not_timed_yet_is_as_it_mostly_is() {
        assert_eq!(Pace::default().by_hour(), TYPICAL_MS);
        // Timed ones are what they are.
        let p = Pace::known(std::array::from_fn(|h| if h == 3 { 4_321 } else { 0 }));
        assert_eq!((p.minute_ms(3), p.minute_ms(18)), (4_321, 7_100));
        // A few minutes of an hour are not enough.
        let mut p = Pace::default();
        run(&mut p, EVENING + 25, 7, |_| 3_000.0);
        assert_eq!(p.by_hour(), TYPICAL_MS);
        let mut p = Pace::default();
        run(&mut p, EVENING, 32, |_| 3_000.0);
        assert!(near(p.minute_ms(22), 2_900.0) && (0..24).all(|h| h == 22 || p.minute_ms(h) == TYPICAL_MS[h] as u64));
    }

    #[test]
    fn a_clock_stopped_or_set_is_not_timed() {
        let mut p = Pace::default();
        // Not seen from its start, stopped for a minute, set to another time, not counting.
        p.watch(10, 0, true);
        p.watch(11, 3_000, true);
        p.watch(12, 63_000, true);
        p.watch(500, 64_000, true);
        p.watch(501, 65_000, true);
        p.watch(501, 66_000, false);
        p.watch(502, 68_000, true);
        assert_eq!((p.timed, p.by_hour(), p.now), ((0, 0), TYPICAL_MS, None));
        // Then two whole ones, the hour's first.
        p.watch(503, 72_500, true);
        p.watch(504, 77_000, true);
        assert_eq!(p.timed, (2, 9_000));
    }

    #[test]
    fn a_clock_at_quite_another_speed_is_soon_believed() {
        // As timed in the game: 8.1 s a minute, then 3 from one minute to the next, and 6.3 later on.
        let mut p = Pace::known(std::array::from_fn(|h| if h == 8 { 8_133 } else { 0 }));
        let at = |h: i64, m: i64| 100 * 1440 + h * 60 + m;
        run(&mut p, at(8, 0), 20, |_| 8_133.0);
        assert!(near(p.now_ms(8), 8_133.0));
        run(&mut p, at(8, 20), 4, |_| 3_037.0);
        assert!(near(p.now_ms(8), 8_133.0));
        run(&mut p, at(8, 24), 4, |_| 3_037.0);
        assert!(near(p.now_ms(8), 3_037.0), "{}", p.now_ms(8));
        // No other hour is taken to be as fast.
        assert_eq!(p.minute_ms(18), TYPICAL_MS[18] as u64);
        run(&mut p, at(8, 28), 45, |_| 6_309.0);
        assert!((p.now_ms(9) as f64 / 6_309.0 - 1.0).abs() < 0.05, "{}", p.now_ms(9));
        assert!((5_500..8_133).contains(&p.minute_ms(8)), "{}", p.minute_ms(8));
        // After a jump it is anybody's guess again.
        p.watch(at(20, 0), 1, true);
        assert_eq!(p.now_ms(20), TYPICAL_MS[20] as u64);
    }

    #[test]
    fn a_missions_clock_is_not_timed() {
        // As in the game: 9 s a minute, stopped for five minutes, then 15 to 30 s a minute.
        let mission = |p: &mut Pace, counting: bool| {
            let (mut play, at) = (1_000, 100 * 1440 + 20 * 60 + 40);
            for m in 0..40 {
                p.watch(at + m, play, counting);
                play += match m {
                    0..20 => 9_000,
                    20 => 290_000,
                    m => 15_000 + (m as u64 * 7_919) % 15_000,
                };
            }
        };
        let mut p = Pace::default();
        mission(&mut p, false);
        assert_eq!((p.by_hour(), p.now), (TYPICAL_MS, None));
        // Where it isn't known to be one, it is only taken for hours that were slow that day.
        mission(&mut p, true);
        for h in 0..24 {
            let most = if (20..22).contains(&h) { TYPICAL_MS[h] * 3 } else { TYPICAL_MS[h] };
            assert!((TYPICAL_MS[h]..=most).contains(&p.by_hour()[h]), "{:?}", p.by_hour());
        }
    }

    #[test]
    fn a_clock_in_real_time_is_known_in_time() {
        let mut p = Pace::default();
        run(&mut p, EVENING, 3 * 1_440, |_| 60_000.0);
        assert!(p.by_hour().iter().all(|ms| (45_000..=60_500).contains(ms)), "{:?}", p.by_hour());
        assert!(near(p.now_ms(22), 60_000.0));
    }

    #[test]
    fn what_a_file_or_a_script_says_stays_sane() {
        let p = Pace::known([0, u32::MAX, 3].repeat(8).try_into().unwrap());
        let sane = [TYPICAL_MS[0], MOST_MINUTE_MS, LEAST_MINUTE_MS];
        assert_eq!(p.by_hour()[..3], sane);
    }
}
