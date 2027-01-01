//! The game's sun, moved so that it rises and sets as in the season there is ([`crate::season::sun_times`]).
//!
//! The game works its sun out anew each frame, from two things ([`Day`]): the day of the year, which says how high
//! the sun goes and so how long it is up, and when it is noon, which it has in a list by the day of the year.
//! Nothing that comes out of that can be changed for longer than a frame, so the mod changes what goes in. The day
//! of the year comes from the part of the story's season that the game is in, so all parts get the mod's day, and
//! the list gets the mod's noon for that day ([`Sun::put`]). What was there is kept, and given back for missions.
//!
//! In a mission the parts all have the game's day that there is, not each its own: a script can put the game on another
//! part, and as it lets go of the weather the game takes that part's day, in plain sight. The same comes the other way
//! round when the season of the story is put back. So the day of another part waits until nobody sees it, too.
//!
//! This file works the same sun out as the game does. So it can find the day and the noon with which the sun is seen
//! to rise and set at two given times ([`Day::of`]), it knows when that is on the game's own days, and it can tell
//! whether the game's sun really stands where it should. Until it has once, nothing is written.
//!
//! Nobody is to see the sun jump: a new day comes at midnight, once each in-game day, when the sun is deep under the
//! ground, or behind a dark screen. The log tells all of it, and how far the sun ever went from one tick to the next.

use std::f32::consts::{PI, TAU};

use crate::game::{Image, SeasonDay, Site, patch, read, rip_target, verify, write};

const DAY: f32 = 24.0 * 60.0;

/// `Sky_SetDayOfYear(i32 day)`: `cmp [rip+X], eax` and `mov [rip+X], eax`, X = the day of the year (1 to 365), and
/// then `mov byte [rip+Y], 0`, Y = whether the sun's height has been worked out for it.
const SET_DAY: Site = Site {
    name: "Sky_SetDayOfYear",
    rva: 0x0337_C590,
    bytes: &[
        0xba, 0x6d, 0x01, 0x00, 0x00, 0x81, 0xf9, 0x6d, 0x01, 0x00, 0x00, 0xb8, 0x01, 0x00, 0x00, 0x00, 0x0f, 0x4c, 0xd1, 0x83, 0xfa, 0x02,
        0x0f, 0x4d, 0xc2, 0x39, 0x05, 0xe5, 0x9d, 0x79, 0x03, 0x75, 0x01, 0xc3, 0x89, 0x05, 0xdc, 0x9d, 0x79, 0x03, 0xc6, 0x05, 0x21, 0xba,
        0x29, 0x05, 0x00,
    ],
};

/// Where the sky's code looks up noon: before the day at `[rip+X]` it takes 13:00 for the summer's clock, else 12:00,
/// and adds the day's minutes (`u8`) of the list at `[rip+Y]`.
const NOON_READ: Site = Site {
    name: "sun's noon",
    rva: 0x0550_042B,
    bytes: &[
        0x3b, 0x3d, 0x8f, 0x60, 0x61, 0x01, 0xc4, 0xc1, 0x00, 0xc6, 0xcf, 0x55, 0xb8, 0x0c, 0x03, 0x00, 0x00, 0xb9, 0xd0, 0x02, 0x00, 0x00,
        0x48, 0x8d, 0x15, 0x18, 0xa0, 0xef, 0x00,
    ],
};

/// From which day on it is the summer's clock: `cmp edi, [rip+X]`.
const SUMMER_FROM: Site = Site { name: "summer's clock", rva: 0x0550_047F, bytes: &[0x3b, 0x3d, 0x37, 0x60, 0x61, 0x01] };

/// The sun is slower while it rises and sets: `cmp byte [rip+X], 1`, X = whether it is, and `vmovss xmm1, [rip+Y]`,
/// Y = how much.
const SLOW_READ: Site = Site { name: "sun's slowness", rva: 0x04EB_BA76, bytes: &[0x80, 0x3d, 0x73, 0xaa, 0xc5, 0x01, 0x01, 0x0f, 0x85, 0xa5] };
const SLOW_BY_READ: Site = Site { name: "sun's slowness by", rva: 0x04EB_BAE0, bytes: &[0xc5, 0xfa, 0x10, 0x0d, 0x0c, 0xaa, 0xc5, 0x01] };

/// What this build has at those: the days with the summer's clock, noon in it and in the winter's before the list's
/// minutes, and the slowness.
const SUMMER: [i32; 2] = [79, 298];
const NOONS: [i32; 2] = [13 * 60, 12 * 60];
const SLOW: f32 = 1.25;
/// The day in the list with the most and the most minutes there.
const LAST: i32 = 365;

/// East, north, up.
pub type Way = [f32; 3];

/// The degrees between two ways.
fn apart(a: Way, b: Way) -> f32 {
    let dot = |a: Way, b: Way| a[0] * b[0] + a[1] * b[1] + a[2] * b[2];
    (dot(a, b) / (dot(a, a) * dot(b, b)).sqrt()).clamp(-1.0, 1.0).acos().to_degrees()
}

/// How far north the map lies. The game goes by where the player is, from 24 to 27.6 degrees; this is Vice City.
const LATITUDE: f32 = 25.8;
const LATITUDES: [f32; 3] = [LATITUDE, 24.0, 27.6];

/// How far north the sun is on a day of the year, as the game has it. (Its shortest day is 355, its longest 172.)
fn north(of_year: i32) -> f32 {
    let year = TAU * ((of_year + 285) % 365) as f32 / 365.0;
    (23.44f32.to_radians().sin() * year.sin()).asin()
}

/// How many minutes after noon the sun goes down.
fn half_a_day(of_year: i32, latitude: f32) -> f32 {
    (-latitude.to_radians().tan() * north(of_year).tan()).clamp(-1.0, 1.0).acos() * DAY / TAU
}

/// The day between the shortest and the longest that has such a half, or the nearest: 355 to 365 and then 1 to 172.
fn with_half(minutes: f32) -> f32 {
    let north = (-(TAU * minutes / DAY).cos() / LATITUDE.to_radians().tan()).atan();
    let year = (north.sin() / 23.44f32.to_radians().sin()).clamp(-1.0, 1.0).asin();
    (year / TAU * 365.0 - 285.0).rem_euclid(365.0)
}

/// Where the sun is at a minute of its own even day.
fn even(of_year: i32, noon: i32, latitude: f32, min: f32) -> Way {
    let (round, north) = (TAU * (min - noon as f32) / DAY, north(of_year));
    let (sin, cos) = latitude.to_radians().sin_cos();
    [-north.cos() * round.sin(), cos * north.sin() - sin * north.cos() * round.cos(), sin * north.sin() + cos * north.cos() * round.cos()]
}

/// Between which quarters of an hour the game has its day: the first and the last at which the sun, seen from the
/// south, is close to the ground.
fn quarters(of_year: i32, noon: i32, latitude: f32) -> Option<(i32, i32)> {
    const CLOSE: f32 = 0.05;
    let close = |min: &i32| {
        let [east, _, up] = even(of_year, noon, latitude, *min as f32);
        let high = (east / east.hypot(up)).acos();
        high < CLOSE || PI - high < CLOSE
    };
    let all: Vec<i32> = (0..96).map(|i| i * 15).filter(close).collect();
    Some((*all.first()?, *all.last()?)).filter(|(first, last)| first < last)
}

/// The stretch between two of those that a minute of the day is in, a day's or a night's: from when, and half of it.
fn stretch((rise, set): (i32, i32), min: f32) -> (f32, f32) {
    let (rise, set) = (rise as f32, set as f32);
    let (from, to) = if min < rise { (set - DAY, rise) } else if min <= set { (rise, set) } else { (set, rise + DAY) };
    (from, (to - from) / 2.0)
}

/// The minute of the sun's own day at a minute of the game's clock: at the ends of such a stretch it is slower than in
/// the middle. With one over `by` the way back.
fn slowed(marks: (i32, i32), min: f32, by: f32) -> f32 {
    let (from, half) = stretch(marks, min);
    let gone = min - from;
    from + if gone < half { half * (gone / half).powf(by) } else { 2.0 * half - half * ((2.0 * half - gone) / half).max(0.0).powf(by) }
}

/// A day of the game's sun.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Day {
    /// 1 to 365.
    pub of_year: i32,
    /// The minute of the day.
    pub noon: i32,
    /// The game's sunrise and sunset, by the quarter of an hour: its light goes by them.
    pub quarters: (i32, i32),
}

impl Day {
    pub fn new(of_year: i32, noon: i32) -> Option<Day> {
        Some(Day { of_year, noon, quarters: quarters(of_year, noon, LATITUDE)? })
    }

    /// The day on which the sun is seen to rise and set closest to these two minutes of the day.
    pub fn of((rise, set): (i64, i64)) -> Option<Day> {
        /// So many minutes worse is one whose quarters aren't the same in all of the map.
        const ELSEWHERE: f32 = 6.0;
        let near = |min: i64| {
            let first = (min as i32 - 30).div_euclid(15) * 15;
            (0..5).map(move |i| first + 15 * i)
        };
        let mut best: Option<(f32, Day)> = None;
        for quarters_ in near(rise).flat_map(|r| near(set).map(move |s| (r, s))) {
            // Where the sun would have to be at the two, by its own clock, if the game's day had these ends.
            let [from, to] = [rise, set].map(|min| slowed(quarters_, min as f32, SLOW));
            let (of_year, noon) = (with_half((to - from) / 2.0), (from + to) / 2.0);
            for of_year in [of_year.floor(), of_year.floor() + 1.0].map(|d| (d as i32 - 1).rem_euclid(LAST) + 1) {
                let least = first_noon(of_year);
                for noon in [noon.floor() as i32, noon.floor() as i32 + 1].map(|n| n.clamp(least, least + u8::MAX as i32)) {
                    let Some(day) = Day::new(of_year, noon).filter(|day| day.quarters == quarters_) else { continue };
                    let everywhere = LATITUDES.iter().all(|&l| quarters(of_year, noon, l) == Some(quarters_));
                    let (up, down) = day.up();
                    let off = (up - rise as f32).abs() + (down - set as f32).abs() + if everywhere { 0.0 } else { ELSEWHERE };
                    if best.is_none_or(|(least, _)| off < least) {
                        best = Some((off, day));
                    }
                }
            }
        }
        best.map(|(_, day)| day)
    }

    /// When the sun is seen to rise and set.
    fn up(&self) -> (f32, f32) {
        let half = half_a_day(self.of_year, LATITUDE);
        let at = |min: f32| slowed(self.quarters, min, 1.0 / SLOW);
        (at(self.noon as f32 - half), at(self.noon as f32 + half))
    }

    /// The same in whole minutes of the day.
    pub fn seen(&self) -> (i64, i64) {
        let (up, down) = self.up();
        (up.round() as i64, down.round() as i64)
    }

    /// Where the sun is at an in-game minute.
    pub fn way(&self, min: i64) -> Way {
        let min = slowed(self.quarters, min.rem_euclid(DAY as i64) as f32, SLOW);
        even(self.of_year, self.noon, LATITUDE, min)
    }

    /// What the sky's clock shows at an in-game minute: 0 at midnight, a quarter at sunrise, a half at noon, three
    /// quarters at sunset, and even in between. The game's light goes by it.
    fn sky(&self, min: i64) -> f32 {
        let min = slowed(self.quarters, min.rem_euclid(DAY as i64) as f32, SLOW).rem_euclid(DAY);
        let marks = [0.0, self.quarters.0 as f32, self.noon as f32, self.quarters.1 as f32, DAY];
        let on = (0..3).find(|&i| min < marks[i + 1]).unwrap_or(3);
        0.25 * (on as f32 + (min - marks[on]) / (marks[on + 1] - marks[on]))
    }

    fn told(&self) -> String {
        let (up, down) = self.seen();
        format!("day {} of the year with noon at {}, sunrise {} and sunset {}", self.of_year, clock(self.noon as i64), clock(up), clock(down))
    }
}

/// Noon on a day of the year before the list's minutes.
fn first_noon(of_year: i32) -> i32 {
    NOONS[!(SUMMER[0]..SUMMER[1]).contains(&of_year) as usize]
}

/// Minutes of the day as a clock has them.
fn clock(min: i64) -> String {
    let min = min.rem_euclid(DAY as i64);
    format!("{}:{:02}", min / 60, min % 60)
}

/// Where the game keeps all that.
#[derive(Clone, Copy, Debug)]
struct At {
    of_year: usize,
    worked_out: usize,
    noons: usize,
    summer: [usize; 2],
    slow: usize,
    slow_by: usize,
    /// The sky's clock, and then sunrise, noon and sunset as parts of a day.
    sky: usize,
    way: usize,
}

impl At {
    /// `lit`: where the game keeps how much of the moon is lit (a checked site): in 1.0.2.1 what comes out for the
    /// sun is in the same place, 64 bytes further on.
    fn find(img: &Image, lit: usize) -> Option<At> {
        let to = |s: &Site, disp, end| img.base + rip_target(s.rva, s.bytes, disp, end) as usize;
        let all = [&SET_DAY, &NOON_READ, &SUMMER_FROM, &SLOW_READ, &SLOW_BY_READ];
        // (Each is checked, for the log to name all that don't match.)
        (all.map(|s| verify(img, s)) == [true; 5]).then(|| At {
            of_year: to(&SET_DAY, 27, 31),
            worked_out: to(&SET_DAY, 42, 47),
            noons: to(&NOON_READ, 25, 29),
            summer: [to(&SUMMER_FROM, 2, 6), to(&NOON_READ, 2, 6)],
            slow: to(&SLOW_READ, 2, 7),
            slow_by: to(&SLOW_BY_READ, 4, 8),
            sky: lit + 0x40,
            way: lit + 0x50,
        })
    }

    /// The game's rules are those that this file goes by.
    fn as_known(&self) -> bool {
        self.summer.map(read::<i32>) == SUMMER.map(Some) && read::<u8>(self.slow) == Some(1) && read::<f32>(self.slow_by) == Some(SLOW)
    }

    /// The day of the year there is, and its noon by the list.
    fn day(&self) -> Option<(i32, i32)> {
        let of_year = read::<i32>(self.of_year).filter(|d| (1..=LAST).contains(d))?;
        Some((of_year, first_noon(of_year) + read::<u8>(self.noons + of_year as usize)? as i32))
    }

    /// What the game made of it in its last frame: where the sun is, the sky's clock, sunrise, noon and sunset.
    fn made(&self) -> Option<(Way, [f32; 4])> {
        let (way, sky) = (read::<Way>(self.way)?, read::<[f32; 4]>(self.sky)?);
        let long = way.iter().map(|v| v * v).sum::<f32>();
        ((long - 1.0).abs() < 0.05 && sky.iter().all(|v| (0.0..=1.0).contains(v)) && sky[3] > sky[1]).then_some((way, sky))
    }
}

/// What a tick knows.
#[derive(Clone, Copy, Debug)]
pub struct Now {
    /// The game's timer.
    pub ms: u64,
    /// The game's clock.
    pub game_min: i64,
    /// The screen is dark, or a loading screen is up.
    pub unseen: bool,
}

/// What sun there should be.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Want {
    /// The mod's, with this sunrise and sunset (minutes of the day).
    Times((i64, i64)),
    /// The game's, in a mission, which leaves the day alone while a weather is held.
    Mission { held: bool },
    /// The game's, with nothing left of the mod's.
    Own,
}

/// So deep under the ground, and with so little of a jump of the sky's clock, a new day isn't seen.
const DEEP: f32 = -0.4;
const JUMP: f32 = 0.006;
/// How far the game's sun may be from where it is worked out, in degrees: the player may be up to two degrees from
/// Vice City, and the game's clock is known by the minute.
const OFF: f32 = 5.0;
/// How far its sunrise and sunset may be from the quarters worked out, in minutes, and its noon.
const OFF_QUARTERS: f32 = 15.5;
const OFF_NOON: f32 = 1.0;
/// So often in sight, a second apart, the game's sun may be another one than worked out: then it isn't known.
const MOST_OTHERS: u32 = 30;
/// So many looks in a row it may be elsewhere with the mod's day there: then the game doesn't go by it.
const MOST_ASTRAY: u32 = 3;
/// The game has put its own day back so often within so many ms, in sight: then the mod leaves it.
const TAKEN: [(usize, u64); 2] = [(6, 60_000), (12, 1_800_000)];
/// So often a write may fail.
const MOST_FAILED: u32 = 3;
/// After a change, the log says how it stands this much later, and then once an in-game hour. After so many lines it
/// does so once a day, in the afternoon.
const LOOKS_MS: [u64; 2] = [1_000, 60_000];
const HOURLY: u32 = 40;
/// After so many lines the log gets no more than one in so many ms.
const MANY_LINES: u32 = 60;
const LINES_MS: u64 = 60_000;
/// So long after a change the game's sky has it for sure.
const SETTLED_MS: u64 = 1_000;
/// So long after the clock has skipped time, as missions make it do, the sky has followed it for sure.
const FOLLOWS_MS: u64 = 3_000;
/// So often the parts of the seasons are looked at in a mission.
const PARTS_MS: u64 = 1_000;
/// Further than this (degrees) from one tick to the next is no way of the sun's by the clock. It is a jump, unless the
/// clock skips time (sleep) within [`SETTLED_MS`] before or after it: the game may set the two on different ticks.
const LEAP: f32 = 2.0;

/// See the top of the file.
#[derive(Debug, Default)]
pub struct Sun {
    /// `None`: nothing is known of the game's sun, and nothing is done.
    at: Option<At>,
    /// The game's sun has been where it is worked out.
    known: bool,
    /// This is the build of the game that all here was read in and seen right.
    checked: bool,
    /// How often it wasn't, and when that was looked at last.
    others: (u32, u64),
    astray: u32,
    /// The day that is there, as last read.
    there: Option<Day>,
    /// The mod's day that is there and the sunrise and sunset it is for.
    ours: Option<(Day, (i64, i64))>,
    /// When the day last changed.
    since: u64,
    /// The days that the parts of the game's seasons have by themselves, while the mod's is there, and that one.
    own: Vec<((u32, u32), i32)>,
    wrote: i32,
    /// In a mission: the day that all of the parts have, and when that was last looked at.
    evened: Option<(i32, u64)>,
    /// What the game's list of noons has itself on the days that the mod has written.
    noons: Vec<(i32, u8)>,
    /// The last day that was looked for, by sunrise and sunset.
    found: Option<((i64, i64), Option<Day>)>,
    /// When the game put its own day in the place of the mod's, in sight, and how often unseen since the last line.
    taken: Vec<u64>,
    unseen: u32,
    failed: u32,
    /// The game doesn't let it be moved.
    given_up: bool,
    /// The change that the log says it waits for.
    waits: Option<Day>,
    /// Where the sun was at the last tick in sight, by the game's clock, and the furthest it went since the last line
    /// from one tick to the next beyond the clock's way.
    last: Option<(Way, i64)>,
    furthest: f32,
    /// When the clock last skipped time, or the sun came in sight again, and a leap that may still belong to a skip.
    skipped: Option<u64>,
    leapt: Option<(u64, f32)>,
    /// How many of [`LOOKS_MS`] the log has since the last change, and the in-game hour it last had.
    looks: usize,
    hour: Option<i64>,
    stands: u32,
    /// How many lines the log has, and when it got the last.
    lines: (u32, u64),
    said: Vec<String>,
}

impl Sun {
    /// `lit`: where the game keeps how much of the moon is lit ([`crate::moon::Watch::lit_at`]).
    pub fn find(img: &Image, lit: Option<usize>) -> Sun {
        Sun { at: lit.and_then(|lit| At::find(img, lit)), checked: img.build == crate::game::KNOWN_BUILD, ..Sun::default() }
    }

    /// The days to come have the mod's times.
    pub fn holds(&self) -> bool {
        self.at.is_some() && self.known && !self.given_up
    }

    /// The day that the game's sky goes by now, if it is known. (`None` too for a moment after a change.)
    pub fn day(&self, ms: u64) -> Option<Day> {
        self.there.filter(|_| self.at.is_some() && self.known && ms.wrapping_sub(self.since) >= SETTLED_MS)
    }

    /// When the sun is seen to rise and set today, in minutes of the day.
    pub fn times(&self) -> Option<(i64, i64)> {
        self.at.filter(|_| self.known)?;
        self.ours.map(|(_, times)| times).or(self.there.map(|day| day.seen()))
    }

    /// One tick: the game's day is made the one that there should be (`want`). `days`: the parts of the game's seasons; `story`: the one it is in. Gives lines for the log.
    pub fn tick(&mut self, now: Now, want: Want, days: impl Fn() -> Vec<SeasonDay>, story: impl FnOnce() -> (u32, u32)) -> Vec<String> {
        let Some(at) = self.at else { return Vec::new() };
        // (While a save loads there may be nothing sensible.)
        let Some((of_year, noon)) = at.day() else { return Vec::new() };
        if self.there.is_none_or(|d| (d.of_year, d.noon) != (of_year, noon)) {
            self.there = Day::new(of_year, noon);
        }
        if self.there.is_some() && (self.known || self.get_to_know(at, now) || self.trust(at, now, &days)) {
            self.follow(at, now, want, days, story);
            self.look(at, now, want);
        }
        std::mem::take(&mut self.said)
    }

    fn say(&mut self, now: Now, text: String) {
        if self.lines.0 < MANY_LINES || now.ms.wrapping_sub(self.lines.1) >= LINES_MS {
            self.lines = (self.lines.0 + 1, now.ms);
            self.said.push(format!("the sun: {text}"));
        }
    }

    /// Whether the game's sun is where it is worked out here.
    fn get_to_know(&mut self, at: At, now: Now) -> bool {
        let (Some((way, sky)), Some(there)) = (at.made(), self.there) else { return false };
        let quarters = (there.quarters.0 as f32, there.quarters.1 as f32);
        let off = apart(way, there.way(now.game_min));
        let as_worked_out = at.as_known()
            && off <= OFF
            && (sky[1] * DAY - quarters.0).abs() <= OFF_QUARTERS
            && (sky[2] * DAY - there.noon as f32).abs() <= OFF_NOON
            && (sky[3] * DAY - quarters.1).abs() <= OFF_QUARTERS;
        let state = |there: Day| {
            let [rise, noon, set] = [1, 2, 3].map(|i| clock((sky[i] * DAY).round() as i64));
            format!("{}; its light has {rise}, {noon} and {set}; at {} it stands {off:.1}° from where it is worked out", there.told(), clock(now.game_min))
        };
        if as_worked_out {
            self.known = true;
            self.say(now, format!("the game's own is {}", state(there)));
            return true;
        }
        if !now.unseen && (self.others.0 == 0 || now.ms.wrapping_sub(self.others.1) >= 1_000) {
            self.others = (self.others.0 + 1, now.ms);
            if self.others.0 >= MOST_OTHERS {
                self.at = None;
                self.say(now, format!("it isn't as this build has it, so it stays the game's: {}", state(there)));
            }
        }
        false
    }

    /// Behind a loading screen the game's sky may stand still, and only go with the clock once it is seen, when a new day
    /// would be a jump. So in the build that all here was made for the day may be written before the sun was looked at,
    /// once the game has its seasons. ([`Sun::look`] still finds out if it doesn't go by that.)
    fn trust(&mut self, at: At, now: Now, days: impl Fn() -> Vec<SeasonDay>) -> bool {
        let Some(there) = self.there else { return false };
        self.known = now.unseen && self.checked && at.as_known() && days().iter().any(|day| day.of_year == there.of_year);
        if self.known {
            self.say(now, format!("the game's own is {}; its sky doesn't show it yet, behind a dark screen", there.told()));
        }
        self.known
    }

    /// The day for this sunrise and sunset.
    fn find_day(&mut self, times: (i64, i64)) -> Option<Day> {
        if self.found.is_none_or(|(of, _)| of != times) {
            self.found = Some((times, Day::of(times)));
        }
        self.found.and_then(|(_, day)| day)
    }

    /// Sees who wrote what is there, and writes what should be.
    fn follow(&mut self, at: At, now: Now, want: Want, days: impl Fn() -> Vec<SeasonDay>, story: impl FnOnce() -> (u32, u32)) {
        let Some(there) = self.there else { return };
        let gone = self.ours.is_some_and(|(day, _)| day != there);
        if gone {
            self.see_the_games(now, there);
        }
        if self.unseen > 0 && !now.unseen {
            let times = std::mem::take(&mut self.unseen);
            self.say(now, format!("while the screen was dark, the game put its own day back {times} times"));
        }
        let mission = match want {
            Want::Mission { held } if !self.given_up => Some(held),
            _ => None,
        };
        let want = match want {
            Want::Times(times) if !self.given_up => self.find_day(times).map(|day| (day, times)),
            _ => None,
        };
        if mission.is_none() {
            self.evened = None;
        }
        if mission.is_none() && (want.is_none() && self.own.is_empty() || want.is_some() && self.ours == want) {
            self.waits = None;
            return;
        }
        let looked = |(day, ms): (i32, u64)| day == there.of_year && now.ms.wrapping_sub(ms) < PARTS_MS;
        if mission.is_some() && !now.unseen && self.evened.is_some_and(looked) {
            return;
        }
        let all = days;
        let days = all();
        if days.is_empty() {
            return; // (while a save loads)
        }
        let to = match want {
            Some((day, _)) => day,
            // (Not the mod's any more: with a weather held, the game leaves the day as it is.)
            None if mission == Some(true) && self.ours.is_none() => there,
            None => {
                let Some(own) = self.own_day(at, &days, story()) else { return };
                own
            }
        };
        if mission.is_some() {
            self.evened = Some((there.of_year, now.ms));
            let even = days.iter().all(|day| day.of_year == there.of_year);
            if !even && self.ours.is_none() && !self.put(at, there, &days, false) {
                self.failed += 1;
                self.given_up |= self.failed >= MOST_FAILED;
                return;
            }
            if to == there && self.ours.is_none() {
                self.waits = None;
                return;
            }
        }
        let gone = gone && mission.is_none();
        let deep = |day: Day| day.way(now.game_min)[2] <= DEEP;
        // (Around midnight that clock goes from one to zero.)
        let jump = (there.sky(now.game_min) - to.sky(now.game_min)).abs();
        let hidden = deep(there) && deep(to) && jump.min(1.0 - jump) <= JUMP;
        // (Put back at once, nobody sees that it was gone.)
        if !(now.unseen || gone || hidden || to == there) {
            if self.waits.replace(to) != Some(to) {
                self.say(now, format!("{} to come, once the screen is dark or the day has its midnight", to.told()));
            }
            return;
        }
        self.waits = None;
        // (What was just written into the parts is read anew.)
        if !self.put(at, to, &all(), want.is_none() && mission.is_none()) {
            self.failed += 1;
            self.given_up |= self.failed >= MOST_FAILED;
            self.say(now, format!("its day could not be written{}", if self.given_up { ": it stays the game's" } else { "" }));
            return;
        }
        (self.there, self.ours, self.since) = (Some(to), want, now.ms);
        (self.looks, self.hour, self.last) = (0, None, None);
        if !(gone && now.unseen) {
            let how = if now.unseen { ", unseen" } else { "" };
            let whose = if want.is_none() { ", the game's own" } else { "" };
            self.say(now, format!("{} set at {}{how}{whose} (it was {})", to.told(), clock(now.game_min), there.told()));
        }
    }

    /// The day that the game would have without the mod.
    fn own_day(&self, at: At, days: &[SeasonDay], story: (u32, u32)) -> Option<Day> {
        let of_year = match days.iter().find(|d| d.part == story) {
            Some(day) => self.own_of(day),
            None => self.own.first()?.1,
        };
        let minutes = match self.noons.iter().find(|(day, _)| *day == of_year) {
            Some(&(_, minutes)) => minutes,
            None => read::<u8>(at.noons + of_year as usize)?,
        };
        Day::new(of_year, first_noon(of_year) + minutes as i32)
    }

    /// The day that a part of a season has by itself. (Where another one is than the mod wrote, the game has loaded
    /// its seasons anew.)
    fn own_of(&self, day: &SeasonDay) -> i32 {
        self.own.iter().find(|(part, _)| *part == day.part && day.of_year == self.wrote).map_or(day.of_year, |own| own.1)
    }

    /// Writes a day of the mod's, or the game's own again (`back`).
    fn put(&mut self, at: At, to: Day, days: &[SeasonDay], back: bool) -> bool {
        // Its noon first: as long as the day isn't there, nothing reads that.
        let (place, minutes) = (at.noons + to.of_year as usize, (to.noon - first_noon(to.of_year)) as u8);
        let Some(has) = read::<u8>(place) else { return false };
        if has != minutes && !patch(place, &[has], &[minutes]) {
            return false;
        }
        if has != minutes && self.noons.iter().all(|(day, _)| *day != to.of_year) {
            self.noons.push((to.of_year, has));
        }
        // Then all parts of the seasons, for the game takes the day from the one that it is in whenever no weather is
        // held, and then the day itself, as the game does it.
        let own: Vec<_> = days.iter().map(|day| (day.part, self.own_of(day))).collect();
        for (day, (_, own)) in days.iter().zip(&own) {
            let of_year = if back { *own } else { to.of_year };
            if of_year != day.of_year && !write(day.at, &of_year) {
                return false;
            }
        }
        (self.own, self.wrote) = (if back { Vec::new() } else { own }, to.of_year);
        if !write(at.of_year, &to.of_year) || !write(at.worked_out, &0u8) {
            return false;
        }
        // The noons of other days get what they had.
        let noons = std::mem::take(&mut self.noons);
        for (day, own) in noons {
            let place = at.noons + day as usize;
            let left = day == to.of_year && !back || read::<u8>(place).is_none_or(|has| has != own && !patch(place, &[has], &[own]));
            if left {
                self.noons.push((day, own));
            }
        }
        at.day() == Some((to.of_year, to.noon))
    }

    /// The game has its own day there instead of the mod's.
    fn see_the_games(&mut self, now: Now, there: Day) {
        self.ours = None;
        if now.unseen {
            self.unseen += 1;
            return;
        }
        let lasted = now.ms.wrapping_sub(self.since) as f32 / 1_000.0;
        self.say(now, format!("the game put its own day back at {}, {lasted:.1} s after the mod's came: {}", clock(now.game_min), there.told()));
        self.taken.push(now.ms);
        let within = |ms: u64| self.taken.iter().filter(|&&at| now.ms.wrapping_sub(at) <= ms).count();
        if TAKEN.iter().any(|&(times, ms)| within(ms) >= times) {
            self.given_up = true;
            self.say(now, "the game keeps putting its own day back: it stays the game's until it is restarted".into());
        }
    }

    /// How far the sun went since the last tick. A skip of time is no jump of the sun's.
    fn went(&mut self, way: Way, now: Now) {
        let recent = |ms: u64| now.ms.wrapping_sub(ms) <= SETTLED_MS;
        if let Some((_, far)) = self.leapt.take_if(|(ms, _)| !recent(*ms)) {
            self.furthest = self.furthest.max(far);
        }
        let last = self.last.replace((way, now.game_min));
        let Some((last, _)) = last.filter(|(_, min)| (now.game_min - min).abs() <= 2) else {
            (self.skipped, self.leapt) = (Some(now.ms), None);
            return;
        };
        let far = apart(last, way);
        if far <= LEAP {
            self.furthest = self.furthest.max(far);
        } else if !self.skipped.is_some_and(recent) {
            self.leapt = Some((now.ms, self.leapt.map_or(far, |(_, other)| other.max(far))));
        }
    }

    /// Whether the game's sun is where it should be, and how it goes, for the log.
    fn look(&mut self, at: At, now: Now, want: Want) {
        let (Some((way, sky)), Some(day)) = (at.made().filter(|_| !now.unseen), self.day(now.ms)) else {
            (self.last, self.leapt) = (None, None);
            return;
        };
        self.went(way, now);
        if self.ours.is_none() || self.skipped.is_some_and(|ms| now.ms.wrapping_sub(ms) < FOLLOWS_MS) {
            return;
        }
        let hour = now.game_min.div_euclid(60);
        let due = match LOOKS_MS.get(self.looks) {
            _ if self.stands >= HOURLY => self.hour != Some(hour) && hour.rem_euclid(24) == 15,
            Some(&ms) => now.ms.wrapping_sub(self.since) >= ms,
            None => self.hour != Some(hour),
        };
        if !due {
            return;
        }
        (self.looks, self.hour, self.stands) = (self.looks + 1, Some(hour), self.stands + 1);
        let (should, off) = (day.way(now.game_min), apart(way, day.way(now.game_min)));
        let high = |way: Way| way[2].clamp(-1.0, 1.0).asin().to_degrees();
        let furthest = std::mem::take(&mut self.furthest);
        self.say(
            now,
            format!(
                "at {} it stands {:.1}° high, {:.1}° worked out ({off:.1}° apart); the sky's clock is at {:.3}, {:.3} worked out; from one tick to the next it went {furthest:.2}° at most",
                clock(now.game_min),
                high(way),
                high(should),
                sky[0],
                day.sky(now.game_min)
            ),
        );
        // (Scenes of missions have skies of their own.)
        self.astray = if off <= OFF { 0 } else { self.astray + matches!(want, Want::Times(_)) as u32 };
        if self.astray >= MOST_ASTRAY && !self.given_up {
            self.given_up = true;
            self.say(now, "the game's sun doesn't go by the mod's day: it gets its own back".into());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The game's own in its fourth chapter.
    const OWN: Day = Day { of_year: 119, noon: 797, quarters: (405, 1_185) };
    const WINTER: (i64, i64) = (7 * 60 + 10, 17 * 60 + 45);
    const PARTS: [((u32, u32), i32); 4] = [((1, 10), 349), ((1, 11), 38), ((2, 20), 119), ((2, 21), 180)];
    const STORY: (u32, u32) = (2, 20);

    /// What the game has of it all, one after the other.
    #[repr(C)]
    struct Memory {
        of_year: i32,
        worked_out: u8,
        noons: [u8; 368],
        summer: [i32; 2],
        slow: u8,
        slow_by: f32,
        sky: [f32; 4],
        way: Way,
        parts: [i32; 4],
    }

    /// A game with a sky of its own, which it works out each frame.
    struct Game {
        memory: Box<Memory>,
        sun: Sun,
        ms: u64,
        min: i64,
        /// Which part of the seasons it is on.
        part: usize,
        /// A weather is held: the game leaves the day of the year alone.
        held: bool,
        /// Its sky goes by something else.
        other: bool,
        /// Its sky stands at this minute.
        other_min: Option<i64>,
        log: Vec<String>,
    }

    impl Game {
        fn at(hour: i64) -> Game {
            let mut noons = [17u8; 368];
            (noons[349], noons[38], noons[180]) = (15, 34, 24);
            let memory = Memory { of_year: 119, worked_out: 0, noons, summer: SUMMER, slow: 1, slow_by: SLOW, sky: [0.0; 4], way: [0.0; 3], parts: PARTS.map(|p| p.1) };
            let mut memory = Box::new(memory);
            let m = &raw mut *memory;
            // SAFETY: only the places are taken.
            let at = unsafe {
                At {
                    of_year: (&raw mut (*m).of_year) as usize,
                    worked_out: (&raw mut (*m).worked_out) as usize,
                    noons: (&raw mut (*m).noons) as usize,
                    summer: [0, 4].map(|o| (&raw mut (*m).summer) as usize + o),
                    slow: (&raw mut (*m).slow) as usize,
                    slow_by: (&raw mut (*m).slow_by) as usize,
                    sky: (&raw mut (*m).sky) as usize,
                    way: (&raw mut (*m).way) as usize,
                }
            };
            let sun = Sun { at: Some(at), ..Sun::default() };
            Game { memory, sun, ms: 1_000, min: 750_000 * 1_440 + hour * 60, part: 2, held: true, other: false, other_min: None, log: Vec::new() }
        }

        /// What the game's sky goes by.
        fn day(&self) -> Day {
            let of_year = self.memory.of_year;
            Day::new(of_year, first_noon(of_year) + self.memory.noons[of_year as usize] as i32).unwrap()
        }

        /// A frame of the game's, somewhere north of Vice City.
        fn frame(&mut self) {
            if !self.held {
                self.memory.of_year = self.memory.parts[self.part];
            }
            self.memory.worked_out = 1;
            let day = if self.other { OWN } else { self.day() };
            let now = self.other_min.unwrap_or(self.min);
            let min = slowed(day.quarters, now.rem_euclid(1_440) as f32, SLOW);
            self.memory.way = even(day.of_year, day.noon, LATITUDE + 1.0, min);
            self.memory.sky = [day.sky(now), day.quarters.0 as f32 / DAY, day.noon as f32 / DAY, day.quarters.1 as f32 / DAY];
        }

        /// One frame and one tick; the lines it brings.
        fn tick(&mut self, unseen: bool, want: Option<(i64, i64)>) -> Vec<String> {
            self.tick_for(unseen, want.map_or(Want::Own, Want::Times))
        }

        fn tick_for(&mut self, unseen: bool, want: Want) -> Vec<String> {
            self.frame();
            let place = (&raw mut self.memory.parts) as usize;
            let parts = self.memory.parts;
            let days = || (0..4).map(|i| SeasonDay { part: PARTS[i].0, at: place + 4 * i, of_year: parts[i] }).collect();
            let lines = self.sun.tick(Now { ms: self.ms, game_min: self.min, unseen }, want, days, || PARTS[self.part].0);
            self.log.extend(lines.iter().cloned());
            self.ms += 100;
            lines
        }

        /// So many minutes on the game's clock, five seconds each.
        fn go(&mut self, minutes: i64, want: Option<(i64, i64)>) {
            for _ in 0..minutes {
                self.tick(false, want);
                (self.ms, self.min) = (self.ms + 4_900, self.min + 1);
            }
        }

        fn has(&self, (rise, set): (i64, i64)) -> bool {
            let (up, down) = self.day().seen();
            (up - rise).abs() <= 2 && (down - set).abs() <= 3
        }

        /// All is as the game has it by itself.
        fn is_the_games(&self) -> bool {
            self.day() == OWN && self.memory.parts == PARTS.map(|p| p.1) && self.memory.noons.iter().filter(|n| **n != 17).count() == 3 && self.memory.noons[119] == 17
        }
    }

    #[test]
    fn it_is_worked_out_as_the_game_does() {
        assert_eq!(Day::new(119, 797), Some(OWN));
        // By the log of 28 December 2026, whose clock is known by the minute: 0.3541 at 9:59 and 0.3611 at 10:09.
        for (min, sky) in [(599, 0.3541), (609, 0.3611)] {
            assert!((OWN.sky(min) - sky).abs() < 0.001, "{} at {min}", OWN.sky(min));
        }
        for (min, sky) in [(0, 0.0), (405, 0.25), (797, 0.5), (1_185, 0.75)] {
            let off = (OWN.sky(min) - sky).abs();
            assert!(off.min(1.0 - off) < 0.02, "{min}");
        }
        // There and back.
        for min in (0..1_440).step_by(7) {
            let there = slowed(OWN.quarters, min as f32, SLOW);
            let off = (slowed(OWN.quarters, there, 1.0 / SLOW) - min as f32).abs();
            assert!(off.min(DAY - off) < 0.5, "{min}");
        }
        // It is on the ground when it is seen to rise and set, from the east over the south to the west.
        let (up, down) = OWN.seen();
        assert!(OWN.way(up)[2].abs() < 0.01 && OWN.way(down)[2].abs() < 0.01 && OWN.way(up)[0] > 0.9 && OWN.way(down)[0] < -0.9);
        assert!(OWN.way(797)[2] > 0.9 && OWN.way(797)[1] < 0.0 && OWN.way(77)[2] < -0.7);
        assert!((OWN.way(700).iter().map(|v| v * v).sum::<f32>() - 1.0).abs() < 1e-3);
    }

    #[test]
    fn each_day_of_the_seasons_has_one() {
        for i in 0..=400 {
            let (rise, set) = crate::season::sun_at(i as f64 / 100.0);
            let times = (rise.round() as i64, set.round() as i64);
            let day = Day::of(times).unwrap();
            let (up, down) = day.seen();
            assert!((up - times.0).abs() <= 3 && (down - times.1).abs() <= 3 && (1..=LAST).contains(&day.of_year), "{times:?} {day:?} {up} {down}");
            assert!((0..=u8::MAX as i32).contains(&(day.noon - first_noon(day.of_year))));
            // The light's sunrise and sunset, by the quarter of an hour, are close to it.
            assert!((up - day.quarters.0 as i64).abs() <= 24 && (down - day.quarters.1 as i64).abs() <= 24, "{day:?} {up} {down}");
        }
        // What the game can't have comes as close as it can.
        assert!(Day::of((5 * 60, 21 * 60)).is_none_or(|day| day.of_year > 0));
    }

    #[test]
    fn a_change_waits_until_nobody_sees_it() {
        let mut g = Game::at(16);
        g.go(5, Some(WINTER));
        assert!(g.is_the_games());
        assert_eq!(g.log.len(), 2, "{:?}", g.log);
        assert!(g.log[0].contains("the game's own is day 119 of the year with noon at 13:17") && g.log[1].contains("to come"), "{:?}", g.log);
        // About midnight the sun is deep under the ground.
        while !g.has(WINTER) {
            g.go(1, Some(WINTER));
            assert!(g.min.rem_euclid(1_440) >= 960 || g.min.rem_euclid(1_440) < 180);
        }
        assert_eq!((g.sun.taken.len(), g.sun.times()), (0, Some(WINTER)));

        // Behind a dark screen it comes at once, also before anything was ever in sight.
        let mut g = Game::at(16);
        g.tick(true, Some(WINTER));
        assert!(g.has(WINTER) && g.sun.holds() && g.sun.day(g.ms).is_none() && g.sun.day(g.ms + 1_000) == Some(g.day()));
        // A mission gets the game's own the same way.
        g.tick(false, None);
        assert!(g.has(WINTER));
        g.tick(true, None);
        assert!(g.is_the_games());
        g.go(3, None);
        assert!(g.is_the_games() && g.sun.times() == Some(OWN.seen()));
        // The game sets the day anew while no weather is held: from the season, which has the mod's.
        g.held = false;
        g.tick(true, Some(WINTER));
        g.go(100, Some(WINTER));
        assert!(g.has(WINTER) && g.sun.taken.is_empty());
        g.tick(true, None);
        g.go(3, None);
        assert!(g.is_the_games());
    }

    #[test]
    fn a_mission_that_changes_the_season_makes_no_jump() {
        // As on 29 December 2026: the script puts the game on the other part of the summer, and lets go of the weather.
        let mut g = Game::at(16);
        g.tick(true, Some(WINTER));
        let mission = |g: &mut Game, unseen: bool| {
            let want = Want::Mission { held: g.held };
            for _ in 0..20 {
                g.tick_for(unseen, want);
            }
            (g.memory.of_year, g.memory.parts.iter().all(|&day| day == g.memory.of_year))
        };
        let ours = g.memory.of_year;
        assert_eq!(mission(&mut g, false), (ours, true));
        assert_eq!(mission(&mut g, true), (119, true));
        g.part = 3;
        assert_eq!((mission(&mut g, false), mission(&mut g, true)), ((119, true), (119, true)));
        g.held = false;
        assert_eq!(mission(&mut g, false), (119, true));
        assert!(g.log.last().unwrap().contains("day 180") && g.log.last().unwrap().contains("to come"), "{:?}", g.log);
        // It is over, and the mod puts the game on the story's part again.
        let over = |g: &mut Game| {
            for part in [3, 2, 2] {
                g.part = part;
                g.tick(false, Some(WINTER));
                assert_eq!(g.memory.of_year, 119);
            }
            g.tick(true, Some(WINTER));
            assert!(g.has(WINTER) && g.sun.taken.is_empty() && !g.sun.given_up);
        };
        over(&mut g);
        // Where nobody sees it, the mission gets the day of its part; also one that the mod's day was never there before.
        for mut g in [g, Game::at(16)] {
            g.held = true;
            assert!(mission(&mut g, true).1);
            (g.part, g.held) = (3, false);
            assert_eq!((mission(&mut g, false), mission(&mut g, true)), ((119, true), (180, true)));
            assert_eq!(g.day().noon, 804);
            g.part = 2;
            assert_eq!((mission(&mut g, false), mission(&mut g, true)), ((180, true), (119, true)));
            // A load in the mission has the parts anew.
            g.memory.parts = PARTS.map(|p| p.1);
            assert_eq!(mission(&mut g, false), (119, true));
            // And with the mod off, all is the game's again.
            g.tick(true, None);
            assert!(g.is_the_games(), "{:?}", g.memory.parts);
        }
    }

    #[test]
    fn a_sky_that_follows_the_clock_later_is_no_other_one() {
        // Missions set the clock again and again, and the sky is there a second later.
        let mut g = Game::at(10);
        g.tick(true, Some(WINTER));
        g.go(5, Some(WINTER));
        for i in 0..40 {
            let (from, to) = (g.min, g.min + if i % 2 == 0 { 300 } else { -240 });
            for tick in 0..60 {
                g.min = if tick < 10 { from } else { to };
                g.frame();
                g.min = to;
                g.log.extend(g.sun.tick(Now { ms: g.ms, game_min: to, unseen: false }, Want::Times(WINTER), Vec::new, || STORY));
                g.ms += 100;
            }
        }
        assert!(g.sun.holds() && g.sun.astray == 0, "{:?}", g.log);
        assert!(g.log.iter().filter(|l| l.contains("worked out (0.")).count() > 5, "{:?}", g.log);
    }

    #[test]
    fn it_never_jumps_in_sight() {
        // A year of 20 days, each with up to 14 minutes more or less of the sun than the one before.
        let mut g = Game::at(9);
        let want = |min: i64| {
            let (rise, set) = crate::season::sun_at((min / 1_440) as f64 / 5.0);
            (rise.round() as i64, set.round() as i64)
        };
        g.tick(true, Some(want(g.min)));
        let (mut days, mut last) = (0, g.day());
        for _ in 0..41 * 1_440 {
            g.go(1, Some(want(g.min)));
            let (min, day) = (g.min - 1, g.day());
            if day != last {
                // Nobody sees how the sun goes under the ground.
                assert!(last.way(min)[2] < DEEP && day.way(min)[2] < DEEP, "{min}");
                let jump = (last.sky(min) - day.sky(min)).abs();
                assert!(jump.min(1.0 - jump) <= JUMP && [23, 0, 1, 2].contains(&min.div_euclid(60).rem_euclid(24)));
                days += 1;
            }
            last = day;
        }
        // At most once a day.
        assert!((36..=41).contains(&days), "{days}");
        assert!(g.has(want(g.min - 1)) && !g.sun.given_up);
        // How it stands is told by the hour at first, and then once a day.
        let stands: Vec<&String> = g.log.iter().filter(|l| l.contains("worked out")).collect();
        assert!(stands[HOURLY as usize + 1..].iter().all(|l| l.contains("at 15:")), "{stands:?}");
        assert!(stands.len() > HOURLY as usize + 30);
        // A minute of the sun's way at most from one tick to the next, but for the nights of the changes.
        assert!(stands.iter().filter(|l| l.contains("at 15:")).all(|l| l.contains(" 0.") || l.contains(" 1.") || l.contains(" 2.")), "{stands:?}");
        // The list of noons has only the last one of the mod's.
        assert!(g.memory.noons.iter().filter(|n| ![17, 15, 34, 24].contains(n)).count() <= 1);
        g.tick(true, None);
        assert!(g.is_the_games());
    }

    #[test]
    fn a_night_slept_through_is_no_jump_of_the_sun() {
        // From 22:13 to 6:30: the sun with the clock, some ticks after it, and before it.
        for (sun, clock) in [(0, 0), (3, 0), (0, 3)] {
            let mut g = Game::at(22);
            g.tick(true, Some(WINTER));
            g.go(13, Some(WINTER));
            let (from, to) = (g.min, g.min + 497);
            for i in 0..100 {
                g.min = if i >= sun { to } else { from };
                g.frame();
                let min = if i >= clock { to } else { from };
                g.sun.tick(Now { ms: g.ms, game_min: min, unseen: false }, Want::Times(WINTER), Vec::new, || STORY);
                g.ms += 100;
            }
            assert!(g.sun.furthest < 1.0 && g.sun.leapt.is_none(), "{sun} {clock}: {}", g.sun.furthest);
            // A jump that no skip of time explains is told.
            g.sun.went(OWN.way(797), Now { ms: g.ms, game_min: to, unseen: false });
            g.ms += 1_100;
            g.sun.went(OWN.way(797), Now { ms: g.ms, game_min: to, unseen: false });
            assert!(g.sun.furthest > 30.0, "{}", g.sun.furthest);
        }
    }

    #[test]
    fn a_load_brings_the_games_own_back_and_the_mod_puts_its_there_again() {
        let mut g = Game::at(1);
        g.tick(true, Some(WINTER));
        let lines = g.log.len();
        // While the save loads, the game sets it again and again, and loads its seasons anew.
        for _ in 0..500 {
            (g.memory.of_year, g.memory.parts) = (119, PARTS.map(|p| p.1));
            g.tick(true, Some(WINTER));
            assert!(g.has(WINTER));
        }
        assert_eq!((g.log.len(), g.sun.taken.len()), (lines, 0));
        g.tick(false, Some(WINTER));
        assert!(g.log.last().unwrap().contains("put its own day back 500 times"), "{:?}", g.log);
        // In sight, it is there again before anyone sees it.
        g.memory.of_year = 119;
        g.min += 600;
        g.tick(false, Some(WINTER));
        assert!(g.has(WINTER) && g.sun.taken.len() == 1);
        // What the parts had is still known.
        g.tick(true, None);
        assert!(g.is_the_games());
        // The log goes on after many lines, but not with all.
        for _ in 0..2_000 {
            g.sun.say(Now { ms: g.ms, game_min: 0, unseen: false }, "?".into());
            g.ms += 100;
        }
        assert!((MANY_LINES as usize..MANY_LINES as usize + 6).contains(&(g.sun.lines.0 as usize)), "{}", g.sun.lines.0);
    }

    #[test]
    fn a_game_that_keeps_its_own_is_left_alone() {
        let mut g = Game::at(0);
        g.tick(true, Some(WINTER));
        for _ in 0..200 {
            g.memory.of_year = 119;
            g.tick(false, Some(WINTER));
        }
        g.go(1_440, Some(WINTER));
        assert!(!g.sun.holds() && g.is_the_games(), "{:?}", g.log);
        assert!(g.log.len() < 24 && g.log.iter().any(|l| l.contains("keeps putting its own")), "{:?}", g.log);
        // Now and then is not that: a load of a save every ten minutes.
        let mut g = Game::at(0);
        g.tick(true, Some(WINTER));
        for _ in 0..40 {
            g.go(200, Some(WINTER));
            g.memory.of_year = 119;
        }
        g.tick(false, Some(WINTER));
        assert!(g.sun.holds() && g.has(WINTER));
        // A sky that doesn't go by the day gets the game's own back.
        let mut g = Game::at(10);
        g.tick(true, Some(WINTER));
        g.other = true;
        g.go(3 * 1_440, Some(WINTER));
        assert!(!g.sun.holds() && g.memory.of_year == 119, "{:?}", g.log);
    }

    #[test]
    fn behind_a_loading_screen_it_doesnt_wait_for_the_sky() {
        // As on 29 December 2026: the sky only went with the clock once it was seen.
        for checked in [false, true] {
            let mut g = Game::at(8);
            (g.other_min, g.sun.checked) = (Some(200), checked);
            for _ in 0..20 {
                g.tick(true, Some(WINTER));
            }
            assert_eq!((g.has(WINTER), g.is_the_games()), (checked, !checked), "{:?}", g.log);
            g.other_min = None;
            let there = g.memory.of_year;
            g.go(90, Some(WINTER));
            assert!(g.memory.of_year == there && !g.sun.given_up && g.sun.holds(), "{:?}", g.log);
        }
        // In sight it is looked at first, and where it goes by something else, the game gets its own back.
        let mut g = Game::at(8);
        (g.other, g.sun.checked) = (true, true);
        g.memory.of_year = 180;
        g.go(5, Some(WINTER));
        assert_eq!((g.memory.of_year, g.sun.known), (180, false));
        g.tick(true, Some(WINTER));
        assert!(g.has(WINTER));
        g.go(300, Some(WINTER));
        assert!(g.sun.given_up, "{:?}", g.log);
    }

    #[test]
    fn nothing_is_written_where_the_sky_is_another_one() {
        // The sun is elsewhere, as in a game that works it out in another way.
        let mut g = Game::at(10);
        g.memory.parts[2] = 119;
        for _ in 0..100 {
            g.frame();
            g.memory.of_year = 180;
            g.other = true;
            g.tick(false, Some(WINTER));
            assert_eq!((g.memory.of_year, g.memory.parts), (180, PARTS.map(|p| p.1)));
            g.ms += 1_000;
        }
        assert!(g.sun.at.is_none() && !g.sun.holds() && g.sun.times().is_none() && g.log.len() == 1, "{:?}", g.log);
        // Another slowness, or another summer's clock.
        let mut g = Game::at(10);
        g.memory.slow_by = 1.5;
        g.go(3, Some(WINTER));
        assert!(g.is_the_games() && !g.sun.known && g.sun.day(g.ms + 9_000).is_none());
        // Nothing sensible, as before the game has loaded.
        let mut g = Game::at(10);
        g.memory.of_year = 0;
        g.go(100, Some(WINTER));
        assert_eq!((g.memory.of_year, g.log.len()), (0, 0));
        assert_eq!(Sun::default().tick(Now { ms: 0, game_min: 0, unseen: true }, Want::Times(WINTER), Vec::new, || STORY), [""; 0]);
    }

    #[test]
    fn the_sites_point_at_the_values() {
        let to = |s: &Site, disp, end| rip_target(s.rva, s.bytes, disp, end);
        assert_eq!((to(&SET_DAY, 27, 31), to(&SET_DAY, 36, 40), to(&SET_DAY, 42, 47)), (0x06B1_6394, 0x06B1_6394, 0x0861_7FE0));
        assert_eq!((to(&NOON_READ, 2, 6), to(&NOON_READ, 25, 29), to(&SUMMER_FROM, 2, 6)), (0x06B1_64C0, 0x063F_A460, 0x06B1_64BC));
        assert_eq!((to(&SLOW_READ, 2, 7), to(&SLOW_BY_READ, 4, 8)), (0x06B1_64F0, 0x06B1_64F4));
        // The two noons are in the code that looks it up.
        assert_eq!([13, 18].map(|at| i32::from_le_bytes(NOON_READ.bytes[at..at + 4].try_into().unwrap())), NOONS);
    }
}
