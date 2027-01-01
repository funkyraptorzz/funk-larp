//! `WeatherEvolved.schedule.txt`, beside the state file: the weather to come, what the phone's
//! Weather app was told and what then came, and the weather there was. For people to read.
//!
//! The weather that came is the one the game says it shows, not the one the mod meant it to show, so
//! the file can tell a forecast that was wrong.
//!
//! What goes into it and how it reads is here, without the game, so it is tested.

use std::fmt::Write;

use crate::brain::{Kind, PartOf, SpellKind, Weather, hash_name, mix_name};
use crate::fade::{Sky as State, share_of};
use crate::skip::LEAST_MIN;

/// A weather that came within this long (in-game minutes) of when it was told is still right.
pub const NEAR_MIN: i64 = 15;
/// The app asks again every six in-game minutes while it is open: within this long it is the same
/// look at it, and the newer answer takes the older one's place, as on its screen.
const SAME_LOOK_MIN: i64 = 10;
/// But an app left open is a new look every hour, so its answers come due.
const LONGEST_LOOK_MIN: i64 = 60;
/// The most kept, the oldest go first. An app left open for the whole day asks for fits.
const MOST_LOOKS: usize = 26;
const MOST_SKIES: usize = 60;

/// Whose weather the sky shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Whose {
    /// The mod's, and the spell it is from (`None` for the `force` setting's).
    Mod(Option<SpellKind>),
    /// A mission's own.
    Mission,
    /// The game's, or what a mission left behind.
    Game,
}

/// What the sky mostly shows at a tick.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Seen {
    pub weather: u32,
    /// In a mix of the mod's it is the stronger one.
    pub part_of: PartOf,
    pub whose: Whose,
}

/// A jump of the game's clock.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Jump {
    /// So many in-game minutes slept through, the weather going along.
    Skipped(i64),
    /// A loaded save, a mission: the weather didn't go along, so what was told is for another time.
    Set,
}

/// A weather the game showed, from and to these in-game minutes.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Sky {
    from: i64,
    to: i64,
    /// The stronger one of a mix.
    weather: u32,
    part_of: PartOf,
    whose: Whose,
    /// In a mix of the mod's: the other weather, and the least and most percent there was of this one.
    mix: Option<(u32, u8, u8)>,
    /// The jump of the clock right before it.
    after: Option<Jump>,
}

/// What came of a weather told.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Came {
    Right,
    /// It was there so many in-game minutes later, or (below 0) until so many before.
    Near(i64),
    /// The weather that came was told for a few minutes sooner or later: a change right around the
    /// hour the player woke up.
    Edge,
    /// Another weather. `mission`: a mission had the weather since it was told.
    Other { weather: u32, mission: bool },
    /// Its hour was slept through.
    Skipped,
    /// The clock jumped before its hour came.
    Jumped,
}

/// One answer to the app: the weather so many hours on.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Told {
    hours: f32,
    /// The in-game minute it is for.
    at: i64,
    weather: u32,
    degrees: f32,
    /// The weathers told for [`NEAR_MIN`] sooner and later.
    around: [u32; 2],
    came: Option<Came>,
}

/// One look at the app.
#[derive(Clone, Debug)]
struct AppLook {
    first: i64,
    last: i64,
    /// The weather the game showed then.
    sky: Option<u32>,
    told: Vec<Told>,
}

/// A weather to come, for [`Schedule::text`].
#[derive(Clone, Debug, PartialEq)]
pub struct Next {
    /// The in-game minute it comes.
    pub at: i64,
    /// How much play it is until then.
    pub play: String,
    /// The stronger one of a mix; the other one, and its share in percent.
    pub weather: u32,
    pub mix: Option<(u32, u8)>,
    pub spell: Option<SpellKind>,
}

/// The record the file is written from.
#[derive(Clone, Debug, Default)]
pub struct Schedule {
    now: Option<i64>,
    /// A jump of the clock and the minute it ended on, until the sky is seen again.
    jump: Option<(i64, Jump)>,
    /// Oldest first.
    skies: Vec<Sky>,
    looks: Vec<AppLook>,
    right: u32,
    near: u32,
    wrong: u32,
    missions: u32,
    /// Something to write that wasn't there when the file was last written.
    pub news: bool,
}

/// Whether two of the game's weathers are the same to a person (it has some per season too).
fn alike(a: u32, b: u32) -> bool {
    a == b || Kind::of_sky(a).is_some_and(|k| Kind::of_sky(b) == Some(k))
}

fn weather_name(h: u32) -> String {
    match (Weather::from_hash(h), Kind::of_sky(h)) {
        (Some(w), _) => w.name(),
        (_, Some(k)) => format!("{} ({})", k.name(), hash_name(h)),
        _ => hash_name(h),
    }
}

/// A weather with the spell it is from, or whose it is: "Changeable: Clouds".
fn told_by(whose: Whose, weather: &str) -> String {
    let who = match whose {
        Whose::Mod(Some(SpellKind::Fair)) => "Fair: ",
        Whose::Mod(Some(SpellKind::Light)) => "Light: ",
        Whose::Mod(Some(SpellKind::Mixed)) => "Changeable: ",
        Whose::Mod(Some(SpellKind::StormSystem)) => "Storm system: ",
        Whose::Mod(Some(SpellKind::LongRainy)) => "Long rainy: ",
        Whose::Mod(Some(SpellKind::LongGrey)) => "Long grey: ",
        Whose::Mod(Some(SpellKind::LongSunny)) => "Long sunny: ",
        Whose::Mod(None) => "",
        Whose::Mission => "A mission's: ",
        Whose::Game => "The game's own: ",
    };
    format!("{who}{weather}")
}

impl Sky {
    fn name(&self) -> String {
        let name = weather_name(self.weather);
        match self.mix {
            None => name,
            Some((other, lo, hi)) if lo == hi => mix_name(&name, &weather_name(other), (100 - lo) as f32 / 100.0),
            Some((other, lo, hi)) => format!("{name} {lo} to {hi}% + {}", weather_name(other)),
        }
    }
}

impl Next {
    fn name(&self) -> String {
        let name = weather_name(self.weather);
        self.mix.map_or(name.clone(), |(other, share)| mix_name(&name, &weather_name(other), share as f32 / 100.0))
    }
}

/// An in-game minute as a time of day, with the day where it isn't today's.
fn time(min: i64, now: i64) -> String {
    let clock = format!("{:02}:{:02}", min.rem_euclid(1440) / 60, min.rem_euclid(60));
    match min.div_euclid(1440) - now.div_euclid(1440) {
        0 => clock,
        1 => format!("tomorrow {clock}"),
        -1 => format!("yesterday {clock}"),
        d if d > 0 => format!("in {d} days {clock}"),
        d => format!("{} days ago {clock}", -d),
    }
}

impl Told {
    fn came_text(&self) -> String {
        match self.came {
            None => "not yet".into(),
            Some(Came::Right) => "right".into(),
            Some(Came::Near(m)) => format!("right, {} min {}", m.abs(), if m > 0 { "late" } else { "early" }),
            Some(Came::Edge) => "right, but for a few min".into(),
            Some(Came::Other { weather, mission }) => {
                let why = if mission { "a mission changed it" } else { "WRONG" };
                format!("{why}: {} came", weather_name(weather))
            }
            Some(Came::Skipped) => "not seen (time skipped)".into(),
            Some(Came::Jumped) => "not checked (a save loaded, or the clock was set)".into(),
        }
    }
}

impl Schedule {
    /// A tick: the game's clock (in-game minutes), and the weather the game shows and whose it is
    /// (`None` behind a dark screen). With `skipped`, the time since the last tick was slept through
    /// and the weather went along.
    pub fn see(&mut self, now: i64, skipped: bool, sky: Option<Seen>) {
        let was = self.now.replace(now).unwrap_or(now);
        if skipped {
            self.jumped(was, now, Jump::Skipped(now - was));
        } else if (now - was).abs() > LEAST_MIN {
            self.jumped(was, now, Jump::Set);
        }
        if let Some(seen) = sky.filter(|s| s.weather != 0) {
            self.sky(now, seen);
        }
        self.check(now);
    }

    fn jumped(&mut self, was: i64, now: i64, jump: Jump) {
        self.news = true;
        self.jump = Some((
            now,
            match (self.jump, jump) {
                (Some((_, Jump::Skipped(a))), Jump::Skipped(b)) => Jump::Skipped(a + b),
                (Some((_, Jump::Set)), _) => Jump::Set,
                _ => jump,
            },
        ));
        for t in self.looks.iter_mut().flat_map(|l| &mut l.told).filter(|t| t.came.is_none()) {
            match jump {
                Jump::Set => t.came = Some(Came::Jumped),
                // (One a little late when the player lay down may have come in the night.)
                Jump::Skipped(_) if was < t.at + NEAR_MIN && t.at < now => t.came = Some(Came::Skipped),
                Jump::Skipped(_) => {}
            }
        }
    }

    fn sky(&mut self, now: i64, Seen { weather, part_of, whose }: Seen) {
        // What a mission left behind is still its own, until the mod takes over.
        let missions = |s: &Sky| match whose {
            Whose::Mission => s.whose == Whose::Mission,
            Whose::Mod(_) => s.whose != Whose::Mission,
            Whose::Game => true,
        };
        // A mix is another weather than the stronger one of it alone. What a row of the mod's is part of
        // may only be known once the change to it is halfway.
        let same_sky = |s: &Sky| match (s.part_of, part_of) {
            (_, PartOf::Unknown) => true,
            (PartOf::Unknown, PartOf::MixWith(_)) => s.whose != Whose::Game,
            (PartOf::Unknown, PartOf::Itself) => true,
            (was, is) => was == is,
        };
        let goes_on = |s: &mut Sky| {
            let on = s.weather == weather && missions(s) && same_sky(s);
            if on && part_of != PartOf::Unknown {
                s.part_of = part_of;
            }
            on
        };
        let jump = self.jump.take();
        if jump.is_none() {
            if let Some(s) = self.skies.last_mut() {
                s.to = s.to.max(now);
                if goes_on(s) {
                    return;
                }
            }
        }
        self.news = true;
        let (mut from, mut after) = jump.map_or((now, None), |(at, j)| (at, Some(j)));
        // One there for less than a minute was only on the way (the mod taking over, say).
        if after.is_none() {
            if let Some(s) = self.skies.pop_if(|s| s.from == s.to) {
                (from, after) = (s.from, s.after);
                if let Some(before) = self.skies.last_mut()
                    && after.is_none()
                    && goes_on(before)
                {
                    before.to = now;
                    return;
                }
            }
        }
        self.skies.push(Sky { from, to: now, weather, part_of, whose, mix: None, after });
        if self.skies.len() > MOST_SKIES {
            self.skies.remove(0);
        }
    }

    /// After [`Schedule::see`]: the sky is a mix of these two of the mod's.
    pub fn mixed(&mut self, state: State, two: [u32; 2]) {
        let Some(s) = self.skies.last_mut().filter(|s| two.contains(&s.weather)) else { return };
        let other = if two[0] == s.weather { two[1] } else { two[0] };
        let share = (share_of(state, s.weather) * 100.0).round() as u8;
        s.mix = Some(s.mix.filter(|m| m.0 == other).map_or((other, share, share), |(_, lo, hi)| (other, lo.min(share), hi.max(share))));
    }

    /// The app was told `weather` and its temperature for `hours` in-game hours from `now`; the
    /// weathers to come [`NEAR_MIN`] sooner and later are `around`.
    pub fn told(&mut self, now: i64, hours: f32, weather: u32, degrees: f32, around: [u32; 2]) {
        let sky = self.skies.last().map(|s| s.weather);
        let same_look =
            |l: &AppLook| (0..=SAME_LOOK_MIN).contains(&(now - l.last)) && now - l.first < LONGEST_LOOK_MIN;
        if !self.looks.last().is_some_and(same_look) {
            self.looks.push(AppLook { first: now, last: now, sky, told: Vec::new() });
            if self.looks.len() > MOST_LOOKS {
                self.looks.remove(0);
            }
        }
        let Some(look) = self.looks.last_mut() else { return };
        (look.last, look.sky) = (now, sky);
        let new = Told { hours, at: now + (hours * 60.0).round() as i64, weather, degrees, around, came: None };
        match look.told.iter_mut().find(|t| t.hours == hours) {
            Some(t) if (t.at, t.weather) == (new.at, weather) => return,
            Some(t) => *t = new,
            None => {
                look.told.push(new);
                look.told.sort_by(|a, b| a.hours.total_cmp(&b.hours));
            }
        }
        self.news = true;
    }

    /// Holds what was told against what came, once its time has come.
    fn check(&mut self, now: i64) {
        // Before the clock was set it went by other hours.
        let since = self.skies.iter().rposition(|s| s.after == Some(Jump::Set)).unwrap_or(0);
        let skies = &self.skies[since..];
        for look in &mut self.looks {
            for t in look.told.iter_mut().filter(|t| t.came.is_none() && t.at <= now) {
                let Some(came) = came(skies, look.first, t, now) else { continue };
                t.came = Some(came);
                match came {
                    Came::Right => self.right += 1,
                    Came::Near(_) | Came::Edge => self.near += 1,
                    Came::Other { mission: false, .. } => self.wrong += 1,
                    Came::Other { mission: true, .. } => self.missions += 1,
                    Came::Skipped | Came::Jumped => {}
                }
                self.news = true;
            }
        }
    }

    /// The file. `coming` is the weather to come, in order (`None`: the mod can't say now);
    /// `mission`: a mission has the weather; `app`: the phone's app gets the mod's forecast.
    pub fn text(&self, coming: Option<&[Next]>, mission: bool, app: bool) -> String {
        let now = self.now.unwrap_or(0);
        let mut out = format!(
            "Weather Evolved: the weather schedule\n\
             Written at {} on the game's clock, and again as you play. All times here are the game's.\n\
             A weather's time is when it is halfway faded in. In a mix of two the stronger one comes first:\n\
             the phone and the game know only that one. To turn this file off: schedule = 0 in\n\
             WeatherEvolved.ini.\n\nNOW\n",
            time(now, now)
        );
        // (Writing to a String can't fail.)
        if let Some(s) = self.skies.last() {
            let until = match coming.and_then(|c| c.first()) {
                Some(n) if !mission => format!(", until {} (in {} of play)", time(n.at, now), n.play),
                _ => String::new(),
            };
            let _ = writeln!(out, "  {:<18} {}{until}", time(now, now), told_by(s.whose, &s.name()));
        }
        out.push_str(if mission { "\nCOMING UP, if the mission ended now\n" } else { "\nCOMING UP, unless a mission or a loaded save changes it\n" });
        match coming {
            None => out.push_str("  Not known: the mod is switched off or on its tour.\n"),
            Some([]) => out.push_str("  No change in the next 24 hours.\n"),
            Some(list) => {
                let names: Vec<String> = list.iter().map(|n| told_by(Whose::Mod(n.spell), &n.name())).collect();
                let width = names.iter().map(String::len).max().unwrap_or(0).max(36);
                for (n, name) in list.iter().zip(names) {
                    let _ = writeln!(out, "  {:<18} {name:<width$} in {} of play", time(n.at, now), n.play);
                }
            }
        }
        self.app_text(&mut out, now, app);
        out.push_str("\nEARLIER: the weather the game showed, newest first\n");
        for s in self.skies.iter().rev() {
            let after = match s.after {
                Some(Jump::Skipped(m)) => format!("  (after {}h{:02} skipped)", m / 60, m % 60),
                Some(Jump::Set) => "  (a save loaded, or the clock was set)".into(),
                None => String::new(),
            };
            let _ = writeln!(out, "  {:<18} {}{after}", time(s.from, now), told_by(s.whose, &s.name()));
        }
        out
    }

    fn app_text(&self, out: &mut String, now: i64, app: bool) {
        out.push_str("\nTHE PHONE'S WEATHER APP: what it was told, and what then came\n");
        if !app {
            out.push_str("  Nothing: it shows the game's own forecast (phone_forecast = 0, or the mod can't answer it here).\n");
            return;
        }
        if self.looks.is_empty() {
            out.push_str("  It hasn't asked for a forecast yet: open the app.\n");
            return;
        }
        if self.right + self.near + self.wrong + self.missions > 0 {
            let _ = writeln!(
                out,
                "  So far: {} right, {} right but up to {NEAR_MIN} min early or late, {} wrong, {} changed by a mission.",
                self.right, self.near, self.wrong, self.missions
            );
        }
        for l in self.looks.iter().rev() {
            let sky = l.sky.map_or(String::new(), |h| format!(", weather then: {}", weather_name(h)));
            let _ = writeln!(out, "  Asked {}{sky}", time(l.last, now));
            for t in &l.told {
                // (Cut to a whole degree, as the phone writes it.)
                let what = format!("{}, {}°", weather_name(t.weather), t.degrees as i32);
                let _ = writeln!(out, "    in {:<4} {:<18} {what:<28} {}", format!("{} h", t.hours), time(t.at, now), t.came_text());
            }
        }
    }
}

/// What came of `t`, told at `asked`, by the weathers there were; `None` while it may still come.
fn came(skies: &[Sky], asked: i64, t: &Told, now: i64) -> Option<Came> {
    let there = skies.iter().rev().find(|s| s.from <= t.at);
    if there.is_some_and(|s| alike(s.weather, t.weather)) {
        return Some(Came::Right);
    }
    if now < t.at + NEAR_MIN {
        return None;
    }
    let off = skies
        .iter()
        .filter(|s| alike(s.weather, t.weather))
        .map(|s| if s.from > t.at { s.from - t.at } else { s.to - t.at })
        .min_by_key(|m| m.abs())
        .filter(|m| m.abs() <= NEAR_MIN);
    Some(match (off, there) {
        (Some(0), _) => Came::Right,
        (Some(m), _) => Came::Near(m),
        (None, Some(s)) if t.around.iter().any(|&a| alike(s.weather, a)) => Came::Edge,
        (None, Some(s)) => {
            let mission = skies.iter().any(|s| s.whose == Whose::Mission && s.from <= t.at && s.to >= asked);
            Came::Other { weather: s.weather, mission }
        }
        (None, None) => Came::Skipped,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn seen(weather: u32, whose: Whose) -> Option<Seen> {
        Some(Seen { weather, part_of: PartOf::Unknown, whose })
    }

    const RAINY: Whose = Whose::Mod(Some(SpellKind::Mixed));
    /// 14:00 one day.
    const TWO: i64 = 800 * 1440 + 14 * 60;

    /// Plays from `from` up to and with `to`, minute by minute, under one weather.
    fn play(s: &mut Schedule, from: i64, to: i64, k: Kind) {
        for m in from..=to {
            s.see(m, false, seen(k.hash(), RAINY));
        }
    }

    fn came_of(s: &Schedule) -> Vec<Option<Came>> {
        s.looks.iter().flat_map(|l| &l.told).map(|t| t.came).collect()
    }

    #[test]
    fn what_was_told_is_held_against_what_came() {
        let mut s = Schedule::default();
        play(&mut s, TWO, TWO, Kind::Clouds);
        for (h, k) in [(1.0, Kind::Rain), (2.0, Kind::Sunny), (3.0, Kind::Sunny), (4.0, Kind::Fog), (24.0, Kind::Clear)] {
            s.told(TWO, h, k.hash(), 20.0, [k.hash(); 2]);
        }
        play(&mut s, TWO + 1, TWO + 50, Kind::Clouds);
        assert!(came_of(&s).iter().all(Option::is_none));
        play(&mut s, TWO + 51, TWO + 127, Kind::Rain);
        assert_eq!(came_of(&s)[..2], [Some(Came::Right), None]);
        play(&mut s, TWO + 128, TWO + 173, Kind::Sunny);
        play(&mut s, TWO + 174, TWO + 255, Kind::Clouds);
        assert_eq!(
            came_of(&s),
            [
                Some(Came::Right),
                Some(Came::Near(8)),
                Some(Came::Near(-6)),
                Some(Came::Other { weather: Kind::Clouds.hash(), mission: false }),
                None
            ]
        );
        assert_eq!((s.right, s.near, s.wrong), (1, 2, 1));
    }

    #[test]
    fn a_weather_is_only_wrong_once_it_can_no_longer_be_late() {
        let mut s = Schedule::default();
        play(&mut s, TWO, TWO, Kind::Clouds);
        s.told(TWO, 1.0, Kind::Rain.hash(), 20.0, [Kind::Rain.hash(); 2]);
        play(&mut s, TWO + 1, TWO + 60 + NEAR_MIN - 1, Kind::Clouds);
        assert_eq!(came_of(&s), [None]);
        play(&mut s, TWO + 60 + NEAR_MIN, TWO + 60 + NEAR_MIN, Kind::Clouds);
        assert_eq!(came_of(&s), [Some(Came::Other { weather: Kind::Clouds.hash(), mission: false })]);
    }

    #[test]
    fn the_games_weathers_per_season_are_the_same_weather() {
        let mut s = Schedule::default();
        play(&mut s, TWO, TWO, Kind::Clouds);
        s.told(TWO, 1.0, Kind::Rain.hash(), 20.0, [Kind::Rain.hash(); 2]);
        for m in TWO + 1..=TWO + 60 {
            s.see(m, false, seen(crate::brain::joaat("am_rain_su"), Whose::Game));
        }
        assert_eq!(came_of(&s), [Some(Came::Right)]);
        assert!(s.text(None, false, true).contains("The game's own: Rain (summer)"));
    }

    #[test]
    fn a_missions_weather_is_named_as_the_reason() {
        let mut s = Schedule::default();
        play(&mut s, TWO, TWO + 5, Kind::Clouds);
        s.told(TWO + 5, 1.0, Kind::Rain.hash(), 20.0, [Kind::Rain.hash(); 2]);
        for m in TWO + 6..=TWO + 30 {
            s.see(m, false, seen(Kind::Clouds.hash(), Whose::Mission));
        }
        for m in TWO + 31..=TWO + 90 {
            s.see(m, false, seen(Kind::Clouds.hash(), Whose::Game));
        }
        assert_eq!(came_of(&s), [Some(Came::Other { weather: Kind::Clouds.hash(), mission: true })]);
        // The mission's is told apart from the same weather before it, what it left behind isn't.
        assert_eq!(s.skies.len(), 2);
        assert!(s.text(None, false, true).contains("a mission changed it: Clouds came"));
    }

    #[test]
    fn a_mission_is_over_once_the_mod_has_the_weather_again() {
        let mut s = Schedule::default();
        let sunny = Kind::Sunny.hash();
        for m in TWO..=TWO + 200 {
            let whose = match m - TWO {
                0..=30 => Whose::Mission,
                31..=40 => Whose::Game,
                _ => Whose::Mod(Some(SpellKind::Fair)),
            };
            s.see(m, false, seen(sunny, whose));
            if m == TWO + 100 {
                s.told(m, 1.0, Kind::Clouds.hash(), 20.0, [Kind::Clouds.hash(); 2]);
            }
        }
        // The same weather all along, and first a mission's, then the mod's.
        assert_eq!(s.skies.iter().map(|s| (s.from - TWO, s.whose)).collect::<Vec<_>>(), [
            (0, Whose::Mission),
            (41, Whose::Mod(Some(SpellKind::Fair)))
        ]);
        assert!(s.text(None, false, true).contains("Fair: Sunny"));
        // Told after the mission: not its doing.
        assert_eq!(came_of(&s), [Some(Came::Other { weather: sunny, mission: false })]);
        assert_eq!((s.wrong, s.missions), (1, 0));
    }

    #[test]
    fn a_weather_late_when_the_player_lies_down_is_not_wrong() {
        let mut s = Schedule::default();
        play(&mut s, TWO, TWO, Kind::Clouds);
        s.told(TWO, 1.0, Kind::Rain.hash(), 20.0, [Kind::Rain.hash(); 2]);
        play(&mut s, TWO + 1, TWO + 63, Kind::Clouds);
        s.see(TWO + 63 + 480, true, None);
        play(&mut s, TWO + 63 + 480, TWO + 63 + 520, Kind::Sunny);
        assert_eq!((came_of(&s), s.wrong), (vec![Some(Came::Skipped)], 0));
    }

    #[test]
    fn hours_slept_through_are_not_seen_and_the_one_woken_up_in_is() {
        let mut s = Schedule::default();
        play(&mut s, TWO, TWO, Kind::Clouds);
        for h in [3.0, 8.0, 9.0] {
            s.told(TWO, h, Kind::Rain.hash(), 20.0, [Kind::Rain.hash(); 2]);
        }
        // The screen is still dark when the time is skipped, and for a while after.
        s.see(TWO + 480, true, None);
        s.see(TWO + 482, false, None);
        assert_eq!(came_of(&s), [Some(Came::Skipped), None, None]);
        play(&mut s, TWO + 483, TWO + 540, Kind::Rain);
        assert_eq!(came_of(&s), [Some(Came::Skipped), Some(Came::Right), Some(Came::Right)]);
        let text = s.text(None, false, true);
        assert!(text.contains("  22:00              Changeable: Rain  (after 8h00 skipped)\n"), "{text}");
    }

    #[test]
    fn waking_up_on_the_edge_of_a_change_is_not_wrong() {
        let mut s = Schedule::default();
        play(&mut s, TWO, TWO, Kind::Clouds);
        // Rain until just after 19:00, then fog; it is fog already.
        s.told(TWO, 5.0, Kind::Rain.hash(), 20.0, [Kind::Rain.hash(), Kind::Fog.hash()]);
        s.told(TWO, 5.5, Kind::Rain.hash(), 20.0, [Kind::Rain.hash(); 2]);
        s.see(TWO + 300, true, None);
        play(&mut s, TWO + 300, TWO + 360, Kind::Fog);
        assert_eq!(came_of(&s), [Some(Came::Edge), Some(Came::Other { weather: Kind::Fog.hash(), mission: false })]);
        assert_eq!((s.right, s.near, s.wrong), (0, 1, 1));
    }

    #[test]
    fn a_loaded_save_ends_what_was_told() {
        for to in [TWO - 300, TWO + 300] {
            let mut s = Schedule::default();
            play(&mut s, TWO - 20, TWO, Kind::Rain);
            s.told(TWO, 1.0, Kind::Rain.hash(), 20.0, [Kind::Rain.hash(); 2]);
            play(&mut s, to, to + 1, Kind::Clouds);
            assert_eq!(came_of(&s), [Some(Came::Jumped)]);
            // Nor do the weathers from before it count for what is told now.
            s.told(to + 1, 1.0, Kind::Rain.hash(), 20.0, [Kind::Rain.hash(); 2]);
            play(&mut s, to + 2, to + 80, Kind::Clouds);
            assert_eq!(came_of(&s)[1], Some(Came::Other { weather: Kind::Clouds.hash(), mission: false }));
            assert_eq!((s.right, s.near, s.wrong), (0, 0, 1));
        }
    }

    #[test]
    fn a_weather_on_the_way_for_a_moment_is_left_out() {
        let mut s = Schedule::default();
        s.see(TWO, false, seen(Kind::Sunny.hash(), Whose::Game));
        s.see(TWO, false, seen(Kind::Rain.hash(), RAINY));
        play(&mut s, TWO, TWO + 9, Kind::Rain);
        s.see(TWO + 10, false, seen(Kind::Fog.hash(), RAINY));
        play(&mut s, TWO + 10, TWO + 20, Kind::Rain);
        assert_eq!(s.skies, [Sky { from: TWO, to: TWO + 20, weather: Kind::Rain.hash(), part_of: PartOf::Unknown, whose: RAINY, mix: None, after: None }]);
    }

    #[test]
    fn an_app_that_stays_open_is_one_look_an_hour_and_opened_again_another() {
        let mut s = Schedule::default();
        for m in (0..=120).step_by(6) {
            s.told(TWO + m, 1.0, Kind::Rain.hash(), 20.0, [Kind::Rain.hash(); 2]);
        }
        assert_eq!(s.looks.iter().map(|l| (l.first - TWO, l.last - TWO)).collect::<Vec<_>>(), [(0, 54), (60, 114), (120, 120)]);
        s.told(TWO + 131, 1.0, Kind::Rain.hash(), 20.0, [Kind::Rain.hash(); 2]);
        assert_eq!(s.looks.len(), 4);
        // The answers already there are no news, so an app asking all the time is no writing all the time.
        s.news = false;
        s.told(TWO + 131, 1.0, Kind::Rain.hash(), 20.0, [Kind::Rain.hash(); 2]);
        assert!(!s.news);
        for d in 1..100 {
            s.told(TWO + d * 1000, 1.0, Kind::Rain.hash(), 20.0, [Kind::Rain.hash(); 2]);
        }
        assert_eq!(s.looks.len(), MOST_LOOKS);
    }

    #[test]
    fn the_file_reads_like_this() {
        let mut s = Schedule::default();
        play(&mut s, TWO - 15 * 60, TWO - 1, Kind::Clouds);
        play(&mut s, TWO, TWO + 5, Kind::Shower);
        s.told(TWO + 5, 24.0, Kind::Sunny.hash(), 25.4, [Kind::Sunny.hash(); 2]);
        s.told(TWO + 5, 1.0, Kind::ThunderLightning.hash(), 18.6, [Kind::ThunderLightning.hash(); 2]);
        play(&mut s, TWO + 6, TWO + 66, Kind::ThunderLightning);
        let next = |at, play: &str, k: Kind, spell| Next { at, play: play.into(), weather: k.hash(), mix: None, spell: Some(spell) };
        let coming = [
            next(TWO + 100, "4 min", Kind::Rain, SpellKind::Mixed),
            next(TWO + 640, "1h07", Kind::Sunny, SpellKind::Fair),
        ];
        assert_eq!(
            s.text(Some(&coming), false, true),
            "\
Weather Evolved: the weather schedule
Written at 15:06 on the game's clock, and again as you play. All times here are the game's.
A weather's time is when it is halfway faded in. In a mix of two the stronger one comes first:
the phone and the game know only that one. To turn this file off: schedule = 0 in
WeatherEvolved.ini.

NOW
  15:06              Changeable: Thunder and lightning, until 15:40 (in 4 min of play)

COMING UP, unless a mission or a loaded save changes it
  15:40              Changeable: Rain                     in 4 min of play
  tomorrow 00:40     Fair: Sunny                          in 1h07 of play

THE PHONE'S WEATHER APP: what it was told, and what then came
  So far: 1 right, 0 right but up to 15 min early or late, 0 wrong, 0 changed by a mission.
  Asked 14:05, weather then: Shower
    in 1 h  15:05              Thunder and lightning, 18°   right
    in 24 h tomorrow 14:05     Sunny, 25°                   not yet

EARLIER: the weather the game showed, newest first
  14:06              Changeable: Thunder and lightning
  14:00              Changeable: Shower
  yesterday 23:00    Changeable: Clouds
"
        );
    }

    #[test]
    fn a_mix_is_told_with_its_shares() {
        let two = [Kind::Clouds.hash(), Kind::Overcast.hash()];
        let mut s = Schedule::default();
        // From 70% clouds to 40%: overcast is the stronger one from the middle on.
        for m in 0..=30 {
            let state = (two[0], two[1], 0.3 + m as f32 / 100.0);
            s.see(TWO + m, false, seen(crate::fade::shown(state), RAINY));
            s.mixed(state, two);
        }
        let mut coming = [Next { at: TWO + 60, play: "9 min".into(), weather: Kind::Rain.hash(), mix: Some((Kind::Drizzle.hash(), 38)), spell: Some(SpellKind::Mixed) }];
        let text = s.text(Some(&coming), false, true);
        for line in [
            "  14:30              Changeable: Overcast 50 to 60% + Clouds, until 15:00",
            "  15:00              Changeable: Rain 62% + Drizzle 38%   in 9 min of play",
            "  14:00              Changeable: Clouds 51 to 70% + Overcast\n",
        ] {
            assert!(text.contains(line), "{line}\n{text}");
        }
        // One that stays as it is, and a line longer than the others.
        coming[0].mix = Some((Weather::parse("Thunder and lightning (summer)").unwrap().hash, 5));
        let mut s = Schedule::default();
        s.see(TWO, false, seen(two[1], RAINY));
        s.mixed((two[1], two[0], 0.4), two);
        let text = s.text(Some(&coming), false, true);
        assert!(text.contains("Changeable: Overcast 60% + Clouds 40%, until") && text.contains("+ Thunder and lightning (summer) 5% in 9 min"), "{text}");
    }

    #[test]
    fn a_mix_and_its_stronger_weather_alone_are_two_weathers() {
        let (clouds, overcast, mist) = (Kind::Clouds.hash(), Kind::Overcast.hash(), Kind::Misty.hash());
        let mut s = Schedule::default();
        let mut see = |from: i64, whose, part_of, share: Option<f32>| {
            for m in from..from + 10 {
                s.see(TWO + m, false, Some(Seen { weather: clouds, part_of, whose }));
                if let (PartOf::MixWith(other), Some(share)) = (part_of, share) {
                    s.mixed((clouds, other, share), [clouds, other]);
                }
            }
        };
        see(0, Whose::Game, PartOf::Unknown, None);
        see(10, RAINY, PartOf::MixWith(overcast), None); // on the way to it
        see(20, RAINY, PartOf::MixWith(overcast), Some(0.3));
        see(30, RAINY, PartOf::Unknown, None); // on the way out
        see(40, RAINY, PartOf::Itself, None);
        see(50, RAINY, PartOf::MixWith(mist), Some(0.2));
        let text = s.text(None, false, true);
        let rows: Vec<&str> = text.split("newest first\n").nth(1).unwrap().lines().map(str::trim).collect();
        assert_eq!(
            rows,
            [
                "14:50              Changeable: Clouds 80% + Misty 20%",
                "14:40              Changeable: Clouds",
                "14:10              Changeable: Clouds 70% + Overcast 30%",
                "14:00              The game's own: Clouds",
            ]
        );
    }

    #[test]
    fn it_says_so_when_there_is_nothing_to_tell() {
        let mut s = Schedule::default();
        play(&mut s, TWO, TWO, Kind::Clouds);
        let text = s.text(Some(&[]), false, true);
        assert!(text.contains("No change in the next 24 hours.") && text.contains("hasn't asked for a forecast yet"), "{text}");
        let text = s.text(None, true, false);
        assert!(text.contains("if the mission ended now") && text.contains("the game's own forecast"), "{text}");
    }
}
