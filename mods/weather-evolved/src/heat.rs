//! How warm a weather is by the time of the day, as the game reckons it. Its command tells that only for
//! now, and its forecasts go by its own calendar, so what a later hour has is worked out here.
//!
//! A weather has one of the game's eight temperature modifiers (`W_MOD_temperature_*` of its timecycle
//! files), each a curve over the day. They go by a clock of their own, which the season moves against the
//! one the player sees; how far is found from what some weathers have now ([`clock`]).

use crate::brain::{hash_name, joaat};
use crate::season::Season;

const DAY: i64 = 24 * 60;

/// A modifier: at which parts of the day it has these degrees Celsius, straight on in between.
#[derive(Debug, PartialEq)]
struct Curve([(f32, f32); 6]);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Class {
    Cool,
    MidCool,
    Mid,
    MidWarm,
    Warm,
    Hot,
    VeryHot,
}

impl Class {
    const fn curve(self) -> &'static Curve {
        match self {
            Class::Cool => &Curve([(0.0, 17.0), (0.274725, 16.0), (0.491559, 18.0), (0.658949, 22.0), (0.775335, 18.0), (1.0, 17.0)]),
            Class::MidCool => &Curve([(0.0, 20.0), (0.227926, 18.0), (0.475985, 25.0), (0.683909, 22.0), (0.779325, 21.0), (1.0, 20.0)]),
            Class::Mid => &Curve([(0.0, 22.0), (0.228197, 21.0), (0.482234, 25.0), (0.654027, 24.0), (0.77591, 23.0), (1.0, 22.0)]),
            Class::MidWarm => &Curve([(0.0, 23.0), (0.230183, 22.0), (0.491958, 28.0), (0.653443, 27.0), (0.763909, 25.0), (1.0, 23.0)]),
            Class::Warm => &Curve([(0.0, 26.0), (0.232178, 23.0), (0.481985, 29.0), (0.649454, 28.0), (0.763909, 27.0), (1.0, 26.0)]),
            Class::Hot => &Curve([(0.0, 27.0), (0.232178, 25.0), (0.434176, 30.0), (0.6, 32.0), (0.763909, 30.0), (1.0, 27.0)]),
            Class::VeryHot => &Curve([(0.0, 28.0), (0.231515, 26.0), (0.489586, 32.0), (0.636358, 34.0), (0.763372, 33.0), (1.0, 28.0)]),
        }
    }

    /// At this minute of the curves' own day.
    fn at(self, min: i64) -> f32 {
        let part = min.rem_euclid(DAY) as f32 / DAY as f32;
        let points = &self.curve().0;
        let next = points.iter().position(|p| p.0 > part).unwrap_or(points.len() - 1);
        let ((from, a), (to, b)) = (points[next - 1], points[next]);
        a + (b - a) * (part - from) / (to - from)
    }

    /// The one the game's weather files give a type. `None` for a type the mod has no name for.
    fn of(weather: u32) -> Option<Class> {
        let name = hash_name(weather);
        Some(match name.strip_prefix("am_").unwrap_or(&name) {
            "drizzle_w" | "highpressure_cooln_w" | "highpressure_cooln_sp" | "clear_cooln_w" => Class::Cool,
            "highpressure_cool" | "clear_cool" | "highpressure_w" | "overcast_bright_w" | "scattered_clouds_w" => Class::MidCool,
            "sunny" | "misty" | "haze_cool" | "thunder_storm" | "thunderstorm" | "sunny_w" | "clear_sp" | "scattered_clouds_sp"
            | "overcast_bright_sp" | "clear_cool_su" | "haze_cool_su" | "mixed_cool_su" | "overcast_bright_cool_su" | "rain_su"
            | "heavyrain_su" | "clouds_au" | "mixed_heavy_au" | "seafog" => Class::MidWarm,
            "thunder_lightning" | "hurricane" | "sunny_sp" | "mixed_sp" | "mixed_su" | "mixed_heavy_su" | "overcast_su" | "shower_su"
            | "shower_clear_su" | "shower_mixed_su" | "shower_thin_su" | "shower_thick_su" | "drizzle_su" | "tropical_storm_su"
            | "highpressure_au" | "clear_au" | "scattered_clouds_au" | "mixed_au" | "haze_au" | "overcast_bright_au" | "overcast_au"
            | "shower_au" | "shower_clear_au" | "shower_mixed_au" | "shower_thin_au" | "shower_thick_au" | "drizzle_au" | "thunder_au"
            | "thunder_thick_au" | "thunder_lightning_au" | "thunder_storm_au" | "tropical_storm_au" | "hurricane_au"
            | "scattered_cool_clouds_su" | "heavyshowera_su" | "heavyshowera_au" | "heavyshowerb_su" | "heavyshowerb_au"
            | "shower_mixedh_su" | "shower_mixedh_au" => Class::Warm,
            // (The game's file has no temperature for the sandstorm: as warm as the haze it comes in place of.)
            "sandstorm" | "haze" | "tropical_storm" | "highpressure_su" | "clear_su" | "scattered_clouds_su" | "clouds_su" | "haze_su"
            | "overcast_bright_su" | "thunder_su" | "thunder_thick_su" | "thunder_lightning_su" | "thunder_storm_su" | "sunny_au" => Class::Hot,
            "sunny_su" | "veryhaze" | "veryhaze_su" => Class::VeryHot,
            "highpressure" | "clear" | "fog" | "scattered_clouds" | "clouds" | "mixed" | "mixed_heavy" | "overcast_bright" | "overcast"
            // (The game has none for the light one: as warm as the one that stands in for it.)
            | "overcast_light"
            | "overcastdark" | "heavyrain" | "rain" | "shower" | "drizzle" | "thunder" | "mixed_w" | "clear_w" | "misty_w" | "fog_w"
            | "shower_w" | "highpressure_sp" | "clouds_sp" | "drizzle_sp" | "rain_sp" | "heavyrain_sp" | "shower_sp" | "shower_clear_sp"
            | "shower_mixed_sp" | "shower_thin_sp" | "shower_thick_sp" | "misty_sp" | "fog_sp" | "clear_cool_au"
            | "scattered_clouds_cool_au" | "rain_au" | "heavyrain_au" | "misty_au" | "fog_au"
            | "patchymist" | "patchymist_w" | "patchymist_sp" | "patchymist_au" | "veryfoggy" | "veryfoggy_w" | "veryfoggy_sp"
            | "veryfoggy_au" | "seafog_w" | "seafog_sp" | "seafog_au" | "convection" | "convection_w" | "convection_sp"
            | "convection_su" | "convection_au" | "heavyshowera" | "heavyshowerb" | "shower_mixedh_sp" => Class::Mid,
            _ => return None,
        })
    }
}

/// Weathers that tell the time of the curves: one of each sort that is common, by the game's names.
pub fn tellers() -> [u32; 5] {
    ["am_clear", "am_sunny", "am_shower_su", "am_haze", "am_sunny_su"].map(joaat)
}

/// The minute it is on the curves' own clock, from what weathers have now (in Celsius). `None` where it
/// doesn't add up: then the game isn't the one these curves are from.
pub fn clock(now: &[(u32, f32)]) -> Option<i64> {
    /// How far off a weather may be, as a rule.
    const OFF: f32 = 0.2;
    // (The game has 0 for a weather it knows no temperature of.)
    let known: Vec<(Class, f32)> = now.iter().filter(|(_, t)| *t > 1.0).filter_map(|&(w, t)| Some((Class::of(w)?, t))).collect();
    if known.len() < 3 {
        return None;
    }
    let off = |min: i64| known.iter().map(|(c, t)| (c.at(min) - t).powi(2)).sum::<f32>() / known.len() as f32;
    let best = (0..DAY).min_by(|&a, &b| off(a).total_cmp(&off(b)))?;
    (off(best) <= OFF * OFF).then_some(best)
}

/// How far the curves' clock is ahead of the player's, in minutes, by the time on both: `kept` while it
/// is all but the same, or what is told of an hour would go back and forth.
pub fn ahead(kept: Option<i64>, curves: i64, players: i64) -> i64 {
    const SAME: i64 = 5;
    let apart = |a: i64, b: i64| (a - b + DAY / 2).rem_euclid(DAY) - DAY / 2;
    let ahead = apart(curves, players);
    kept.filter(|&k| apart(k, ahead).abs() <= SAME).unwrap_or(ahead)
}

/// How warm a weather, or a mix of two, is at any time.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ByHour {
    main: Class,
    /// The other one of a mix, and its share in percent.
    other: Option<(Class, u8)>,
    ahead: i64,
    fahrenheit: bool,
}

impl ByHour {
    /// `ahead`: see [`ahead`]. `None` for a weather that the mod doesn't know the curve of.
    pub fn new(weather: u32, mix: Option<(u32, u8)>, ahead: i64, fahrenheit: bool) -> Option<ByHour> {
        let other = match mix {
            Some((w, share)) => Some((Class::of(w)?, share)),
            None => None,
        };
        Some(ByHour { main: Class::of(weather)?, other, ahead, fahrenheit })
    }

    /// At this in-game minute.
    pub fn at(&self, min: i64) -> f32 {
        let min = min + self.ahead;
        let main = self.main.at(min);
        let t = self.other.map_or(main, |(c, share)| main + (c.at(min) - main) * share as f32 / 100.0);
        if self.fahrenheit { t * 1.8 + 32.0 } else { t }
    }
}

/// How warm the warmest hour of a clear day is, and that of a sunny one, in Celsius: with the versions of that
/// season, or the general ones.
pub fn warmest(season: Option<Season>) -> (f32, f32) {
    let version = season.map_or("", |season| match season {
        Season::Winter => "_w",
        Season::Spring => "_sp",
        Season::Summer => "_su",
        Season::Autumn => "_au",
    });
    let top = |name: &str| Class::of(joaat(&format!("{name}{version}"))).map_or(0.0, |c| c.curve().0.iter().fold(0.0, |top: f32, p| top.max(p.1)));
    (top("am_clear"), top("am_sunny"))
}

/// How warm the app says it is.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Heat {
    /// This, at any time: as the game says it is now.
    Now(i32),
    ByHour(ByHour),
}

impl Heat {
    /// In whole degrees, cut as the game cuts them.
    pub fn at(&self, min: i64) -> i32 {
        self.exact(min) as i32
    }

    pub fn exact(&self, min: i64) -> f32 {
        match self {
            Heat::Now(t) => *t as f32,
            Heat::ByHour(h) => h.at(min),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::brain::GAME_TYPE_NAMES;

    /// Andrea's game, one summer morning at 08:42, by its own log: what it had now, and its own forecast.
    #[test]
    fn the_curves_give_what_the_game_forecast() {
        let now = [("am_haze_su", 26.7), ("am_shower_thin_su", 24.7), ("am_haze_cool_su", 23.7)].map(|(n, t)| (joaat(n), t));
        let clock = clock(&now).unwrap();
        assert!((clock - (7 * 60 + 14)).abs() <= 5, "{clock}");
        let ahead = ahead(None, clock, 8 * 60 + 42);
        for (hours, name, t) in
            [(24, "am_haze_cool_su", 23.7), (1, "am_haze_su", 27.7), (2, "am_shower_thin_su", 26.6), (3, "am_haze_su", 29.7), (4, "am_haze_su", 30.4), (5, "am_haze_su", 31.0)]
        {
            let ours = ByHour::new(joaat(name), None, ahead, false).unwrap().at(8 * 60 + 42 + hours * 60);
            assert!((ours - t).abs() < 0.15, "{name} in {hours} h: {ours}, not {t}");
        }
    }

    #[test]
    fn the_clock_is_found_at_any_time_of_the_day() {
        for min in 0..DAY {
            // (As the game writes them: to a tenth or better.)
            let now = tellers().map(|w| (w, (Class::of(w).unwrap().at(min) * 20.0).round() / 20.0));
            let found = clock(&now).unwrap();
            let off = (found - min + DAY / 2).rem_euclid(DAY) - DAY / 2;
            assert!(off.abs() <= 5, "{min}: {found}");
        }
        // Temperatures of another game, or too few of them.
        assert_eq!(clock(&tellers().map(|w| (w, 20.0))), None);
        assert_eq!(clock(&tellers().map(|w| (w, 0.0))), None);
        assert_eq!(clock(&[(joaat("am_haze"), 26.7)]), None);
    }

    #[test]
    fn summer_has_the_warmest_hours() {
        assert_eq!(warmest(None), (25.0, 28.0));
        assert_eq!(Season::ALL.map(|season| warmest(Some(season))), [(25.0, 28.0), (28.0, 29.0), (32.0, 34.0), (29.0, 32.0)]);
    }

    #[test]
    fn a_small_step_of_the_clock_changes_nothing() {
        assert_eq!(ahead(None, 434, 522), -88);
        assert_eq!(ahead(Some(-88), 436, 522), -88);
        assert_eq!(ahead(Some(-88), 444, 522), -78);
        // Over midnight.
        assert_eq!(ahead(None, 1_430, 80), -90);
        assert_eq!(ahead(Some(-90), 2, 90), -90);
    }

    #[test]
    fn every_weather_the_mod_brings_has_a_curve() {
        for name in GAME_TYPE_NAMES.iter().filter(|n| **n != "hail") {
            assert!(Class::of(joaat(name)).is_some(), "{name}");
        }
        assert_eq!(Class::of(0x1234), None);
    }

    #[test]
    fn a_mix_is_between_its_two_and_the_unit_is_the_players() {
        let of = |mix, f| ByHour::new(joaat("am_haze_su"), mix, 0, f).unwrap().at(0);
        assert_eq!(of(None, false), 27.0);
        assert_eq!(of(Some((joaat("am_clear"), 40)), false), 25.0);
        assert_eq!(of(None, true), 27.0 * 1.8 + 32.0);
        assert_eq!((Heat::Now(12).at(700), Heat::ByHour(ByHour::new(joaat("am_haze_su"), None, 0, false).unwrap()).at(0)), (12, 27));
    }
}
