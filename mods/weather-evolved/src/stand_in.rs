//! Weathers that the phone has nothing for.
//!
//! What the phone shows for a weather (its icon by day and by night, the picture behind the Weather app, the words
//! and the temperature) is in a record of the weather's own, and a few types of the game have none, such as
//! `am_overcast_light`. The phone's home screen and Weather app would show no icon and 0 degrees in one of those.
//! So the scripts' calls of these look-ups are watched (PengVIn's native watch), and for such a weather the
//! game is asked for a near one instead: another version of the same kind.

use std::sync::RwLock;

use crate::brain::Weather;
use crate::game::id;

/// The look-ups, each `(u32 weather, ...)`. The first two are the icons.
pub const LOOKUPS: [u64; 5] = [
    id::GET_WEATHER_ICON,
    id::GET_WEATHER_NIGHT_ICON,
    id::GET_WEATHER_BACKGROUND,
    id::GET_WEATHER_WORDS,
    id::GET_WEATHER_TYPE_TEMPERATURE,
];

/// For this look-up of this weather, by the game's name for it, the game is asked for that one.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct StandIn {
    pub lookup: u64,
    pub weather: u32,
    pub by: u32,
}

static ALL: RwLock<Vec<StandIn>> = RwLock::new(Vec::new());

pub fn set(all: Vec<StandIn>) {
    *ALL.write().unwrap_or_else(|e| e.into_inner()) = all;
}

/// What stands in for `weather` in this look-up. `None` for one that needs nothing.
pub fn of(lookup: u64, weather: u32) -> Option<u32> {
    let all = ALL.read().unwrap_or_else(|e| e.into_inner());
    all.iter().find(|s| (s.lookup, s.weather) == (lookup, weather)).map(|s| s.by)
}

/// A weather with what the game has for it, by [`LOOKUPS`] (0: nothing).
pub type Known = (Weather, [u64; LOOKUPS.len()]);

/// Who stands in for `w` in look-up `i`: of the versions of its kind that have it one of the same season, else the
/// general one, else any.
pub fn find(w: Weather, i: usize, all: &[Known]) -> Option<Weather> {
    let have = || all.iter().filter(|(v, known)| v.kind == w.kind && known[i] != 0).map(|&(v, _)| v);
    let same_season = have().find(|v| w.season().is_some() && v.season() == w.season());
    same_season.or_else(|| have().find(|&v| v == w.kind.into())).or_else(|| have().next())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::brain::Kind;

    #[test]
    fn a_near_version_stands_in() {
        let of = |name: &str| Weather::parse(name).unwrap();
        let all: Vec<Known> = Weather::versions()
            .chain(Kind::ALL.map(Weather::from))
            .map(|w| (w, [1, 1, 1, 1, if w.name().contains("thi") || w == of("Rain") || w.kind == Kind::Hurricane { 0 } else { 1 }]))
            .collect();
        for (w, by) in [
            ("Shower (thick, summer)", Some("Shower (summer)")),
            ("Light overcast (thin)", Some("Light overcast")),
            ("Rain", Some("Rain (spring)")),
            ("Hurricane", None),
        ] {
            assert_eq!(find(of(w), 4, &all).map(Weather::name).as_deref(), by, "{w:?}");
        }
    }

    #[test]
    fn only_what_is_missing_is_asked_of_another() {
        let one = StandIn { lookup: LOOKUPS[0], weather: 1, by: 2 };
        set(vec![one]);
        assert_eq!((of(LOOKUPS[0], 1), of(LOOKUPS[1], 1), of(LOOKUPS[0], 2)), (Some(2), None, None));
    }
}
