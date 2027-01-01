//! What the weather should do next: pure logic, no game calls, so every rule is tested on the host.
//!
//! The weather comes in **spells**, timed on the game's clock:
//!
//! * **Fair spells** (`fair_share` of the time, 25% by default): settled weather. Long sunny or
//!   clear stretches with few changes: scattered clouds, a few clouds, midday haze or an early
//!   morning mist passing through.
//! * **Light spells** (`light_share`, 20% by default): the light end, on the move: sun, clear skies
//!   and clouds by turns, sometimes a light overcast.
//! * **Unsettled spells** (the rest): a wider range. A *changeable* spell ([`SpellKind::Mixed`])
//!   wanders over everything from sunny breaks (`sunny_breaks`) to thunderstorms; a *storm system*
//!   stays on the stormy end, with sun only beside a storm, and can last for days.
//! * **Long spells** (`long_spells`, rare by default): now and then rainy, grey or sunny weather
//!   settles in for half a day of the game's to two. It still changes, but within its own few
//!   weathers, with a storm once in a while ([`Engine::draw_long`]).
//!
//! All of it is the mod's: the game's own weather for the chapter never plays in free roam.
//!
//! Within a spell each next weather is drawn, nearby ones likelier, and a change mostly develops
//! ([`develops`]): sun goes to clouds or overcast, a storm builds from clouds or rain, and the sun comes
//! back out of clouds or a passing shower. Now and then it doesn't: a storm grows straight out of the sun.
//! After a mix the next sky mostly keeps one of its two weathers. The odds of all that are in [`crate::flow`].
//!
//! The game has most kinds of weather in several versions, a general one, seasonal ones, cooler, thinner and
//! thicker ones ([`Weather`]): each time a kind comes, it is one of them at random. The mod has seasons of its own
//! ([`crate::season`]): they shift the odds of all of this a little, and a version that is for a season comes only
//! in that one.
//!
//! About one weather in three (`mixes`) is a **mix** of two ([`Partner`]): mostly of two that are
//! close, storms mostly with the sun, and any two can come together ([`joins`], [`partner_weight`]). A mix
//! isn't still: its shares wander for as long as it lasts, a little or a lot, so that sometimes the
//! other weather becomes the stronger one. What comes next can come out of either of the two.
//!
//! The weathers are drawn days of the game's ahead, as a **plan** ([`Engine::plan_days`]), and the
//! engine follows it. The phone's forecast, the schedule file and a night's sleep all go by the plan,
//! so what they tell is what comes. A mission can hold it up: afterwards the weather goes back to
//! the plan, by way of another weather if the mission's sky asks for it. Today and tomorrow are sure. The
//! six days behind them are a draft: at each midnight some of it may be drawn anew ([`Engine::new_day`]), the
//! way the rest was drawn, so that the weather is the same sort with it as without.
//!
//! Everything is planned on the **weather clock** ([`crate::clock`]): it goes with the game's own, two and
//! a half weather minutes to each in-game minute. With the game's clock at its usual speed that is
//! [`WEATHER_MINUTES_PER_REAL_MINUTE`] weather minutes per real minute of play (a weather "hour" is two
//! real minutes). It mostly runs at others, so what should last minutes of play is drawn in weather minutes
//! at that speed ("weather minutes of play") and gets as many of the clock's as [`Engine::hours`] has for
//! them. Loading a save, a mission setting the time or a restart of the game (the clock is saved) don't
//! start the weather over.
//!
//! Spells last 20 to 180 real minutes by default (all but the long ones drawn alike, so the time share
//! follows the odds). Within a spell each weather lasts some ten or twenty minutes, sometimes an hour.
//!
//! During story missions (and loading / faded screens) nothing is changed; in a mission the mod
//! lets go, so the mission plays with its own weather, and takes over again a little after.
//! Coming in (the game started, a save loaded) the mod's weather is there at once, not blended.
//!
//! The weather kinds, their hashes and the mission handling follow the VIper community Weather
//! Fix (GPL-3.0-or-later); its chapter 1 season pair is the one the game's own season script uses
//! (found by the authors of a PS5 "Weather fix" patch: ZiZc3, TaPiOn-, idarius).

use std::collections::VecDeque;
use std::sync::LazyLock;

use crate::clock::{DAY, FASTEST, Hours};
use crate::fade::{Goal, Route, Sky, share_of, shown};
use crate::flow;
use crate::season::{self, Air, Climate, Cycle, First, Lean, shifted};

/// Weather type name hashes (joaat), as the game's data names them.
pub mod hash {
    pub const SUNNY: u32 = 0x614A_1F91;
    pub const CLEAR: u32 = 0x36A8_3D84;
    /// `highpressure`: the settled open sky of an anticyclone.
    pub const HIGH_PRESSURE: u32 = 0xF5A8_7B65;
    pub const MISTY: u32 = 0x5974_E8E5;
    pub const FOG: u32 = 0xD61B_DE01;
    /// `am_haze`: the thick hot air of a still afternoon.
    pub const HAZE: u32 = 0x1FE6_D881;
    /// `am_overcast_bright`: a thin overcast, the most a light spell clouds over. The other thin one,
    /// `am_overcast_light`, is a version of it: the phone has no icon, no words and no temperature for that
    /// ([`crate::stand_in`]).
    pub const LIGHT_OVERCAST: u32 = 0xBCA2_F75C;
    pub const CLOUDS: u32 = 0x30FD_AF5C;
    pub const SCATTERED_CLOUDS: u32 = 0x4C62_4F34; // am_scattered_clouds
    /// `am_mixed`: clouds and open sky by halves.
    pub const MIXED_SKY: u32 = 0xE606_165B;
    /// `am_mixed_heavy`: the same with heavy clouds.
    pub const MIXED_HEAVY: u32 = 0xA3B4_9346;
    pub const OVERCAST: u32 = 0xBB89_8D2D;
    pub const DARK_OVERCAST: u32 = 0x19D4_F1D9;
    pub const DRIZZLE: u32 = 0x995C_7F44;
    pub const SHOWER: u32 = 0xE726_79D5;
    /// `am_shower_clear_sp` and `am_shower_mixed_sp`: showers with open sky around them. The game
    /// has them for spring, summer and autumn only, with no generic or winter one: spring's stand in
    /// for that.
    pub const SHOWER_CLEAR: u32 = 0x8A19_0DDB;
    pub const SHOWER_MIXED: u32 = 0x36B0_AE4D;
    pub const RAIN: u32 = 0x54A6_9840;
    /// `am_heavyrain`: rain coming down in sheets.
    pub const HEAVY_RAIN: u32 = 0xC989_B7CA;
    pub const THUNDER: u32 = 0xB677_829F;
    /// `am_thunder_lightning`: thunder with lightning flashes, short of a full thunderstorm.
    pub const THUNDER_LIGHTNING: u32 = 0xD321_9601;
    pub const THUNDERSTORM: u32 = 0x7C1C_4A13;
    pub const HURRICANE: u32 = 0x320D_0951;
    /// `am_tropical_storm`: the game's own type, no generic name maps to it. In the tour it put
    /// the most rain on the player (1.0, like the hurricane).
    pub const TROPICAL_STORM: u32 = 0x0669_5AA4;
    pub const HAIL: u32 = 0x75A9_E268;
    pub const SANDSTORM: u32 = 0xB17F_6111;
}

/// The weathers the mod uses.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Kind {
    Sunny,
    Clear,
    HighPressure,
    Misty,
    Fog,
    Haze,
    ScatteredClouds,
    Clouds,
    MixedSky,
    LightOvercast,
    Overcast,
    MixedHeavy,
    DarkOvercast,
    Drizzle,
    ShowerClear,
    ShowerMixed,
    Shower,
    Rain,
    HeavyRain,
    Thunder,
    ThunderLightning,
    Thunderstorm,
    TropicalStorm,
    Hurricane,
}

impl Kind {
    pub const ALL: [Kind; 24] = [
        Kind::Sunny,
        Kind::Clear,
        Kind::HighPressure,
        Kind::Misty,
        Kind::Fog,
        Kind::Haze,
        Kind::ScatteredClouds,
        Kind::Clouds,
        Kind::MixedSky,
        Kind::LightOvercast,
        Kind::Overcast,
        Kind::MixedHeavy,
        Kind::DarkOvercast,
        Kind::Drizzle,
        Kind::ShowerClear,
        Kind::ShowerMixed,
        Kind::Shower,
        Kind::Rain,
        Kind::HeavyRain,
        Kind::Thunder,
        Kind::ThunderLightning,
        Kind::Thunderstorm,
        Kind::TropicalStorm,
        Kind::Hurricane,
    ];

    pub const fn hash(self) -> u32 {
        match self {
            Kind::Sunny => hash::SUNNY,
            Kind::Clear => hash::CLEAR,
            Kind::HighPressure => hash::HIGH_PRESSURE,
            Kind::Misty => hash::MISTY,
            Kind::Fog => hash::FOG,
            Kind::Haze => hash::HAZE,
            Kind::ScatteredClouds => hash::SCATTERED_CLOUDS,
            Kind::Clouds => hash::CLOUDS,
            Kind::MixedSky => hash::MIXED_SKY,
            Kind::LightOvercast => hash::LIGHT_OVERCAST,
            Kind::Overcast => hash::OVERCAST,
            Kind::MixedHeavy => hash::MIXED_HEAVY,
            Kind::DarkOvercast => hash::DARK_OVERCAST,
            Kind::Drizzle => hash::DRIZZLE,
            Kind::ShowerClear => hash::SHOWER_CLEAR,
            Kind::ShowerMixed => hash::SHOWER_MIXED,
            Kind::Shower => hash::SHOWER,
            Kind::Rain => hash::RAIN,
            Kind::HeavyRain => hash::HEAVY_RAIN,
            Kind::Thunder => hash::THUNDER,
            Kind::ThunderLightning => hash::THUNDER_LIGHTNING,
            Kind::Thunderstorm => hash::THUNDERSTORM,
            Kind::TropicalStorm => hash::TROPICAL_STORM,
            Kind::Hurricane => hash::HURRICANE,
        }
    }

    pub fn from_hash(h: u32) -> Option<Kind> {
        Kind::ALL.iter().copied().find(|k| k.hash() == h)
    }

    /// The weather a sky of the game's looks like: ours, or one of the game's own types (the ones
    /// its cycle and its missions use, also per season).
    pub fn of_sky(h: u32) -> Option<Kind> {
        Kind::from_hash(h).or_else(|| {
            Some(match taken_apart(type_name(h)?).0 {
                "sunny" => Kind::Sunny,
                "clear" => Kind::Clear,
                "highpressure" => Kind::HighPressure,
                "misty" => Kind::Misty,
                "fog" => Kind::Fog,
                "haze" => Kind::Haze,
                "scattered_clouds" => Kind::ScatteredClouds,
                "clouds" => Kind::Clouds,
                "mixed" => Kind::MixedSky,
                "overcast_bright" => Kind::LightOvercast,
                "overcast" => Kind::Overcast,
                "mixed_heavy" => Kind::MixedHeavy,
                "overcastdark" => Kind::DarkOvercast,
                "drizzle" => Kind::Drizzle,
                "shower_clear" => Kind::ShowerClear,
                "shower_mixed" => Kind::ShowerMixed,
                "shower" => Kind::Shower,
                "rain" | "hail" => Kind::Rain,
                "heavyrain" => Kind::HeavyRain,
                "thunder" => Kind::Thunder,
                "thunder_lightning" => Kind::ThunderLightning,
                "thunder_storm" | "thunderstorm" => Kind::Thunderstorm,
                "tropical_storm" => Kind::TropicalStorm,
                "hurricane" => Kind::Hurricane,
                _ => return None,
            })
        })
    }

    pub const fn name(self) -> &'static str {
        match self {
            Kind::Sunny => "Sunny",
            Kind::Clear => "Clear",
            Kind::HighPressure => "High pressure",
            Kind::Misty => "Misty",
            Kind::Fog => "Fog",
            Kind::Haze => "Heat haze",
            Kind::ScatteredClouds => "Scattered clouds",
            Kind::Clouds => "Clouds",
            Kind::MixedSky => "Mixed sky",
            Kind::LightOvercast => "Light overcast",
            Kind::Overcast => "Overcast",
            Kind::MixedHeavy => "Heavy mixed sky",
            Kind::DarkOvercast => "Dark overcast",
            Kind::Drizzle => "Drizzle",
            Kind::ShowerClear => "Clear-sky shower",
            Kind::ShowerMixed => "Mixed-sky shower",
            Kind::Shower => "Shower",
            Kind::Rain => "Rain",
            Kind::HeavyRain => "Heavy rain",
            Kind::Thunder => "Thunder",
            Kind::ThunderLightning => "Thunder and lightning",
            Kind::Thunderstorm => "Thunderstorm",
            Kind::TropicalStorm => "Tropical storm",
            Kind::Hurricane => "Hurricane",
        }
    }

    pub fn parse(s: &str) -> Option<Kind> {
        let t = plain(s);
        Kind::ALL.iter().copied().find(|k| plain(k.name()) == t)
    }

    /// An open sky: sun by day, stars by night.
    pub const fn is_fair(self) -> bool {
        matches!(self, Kind::Sunny | Kind::Clear | Kind::HighPressure)
    }

    /// A shower with open sky around it.
    pub const fn is_sun_shower(self) -> bool {
        matches!(self, Kind::ShowerClear | Kind::ShowerMixed)
    }

    /// Open sky, all of it or in the gaps between the clouds.
    pub const fn has_open_sky(self) -> bool {
        self.is_fair() || self.is_sun_shower() || matches!(self, Kind::ScatteredClouds | Kind::MixedSky)
    }

    pub const fn is_wet(self) -> bool {
        matches!(
            self,
            Kind::Drizzle
                | Kind::ShowerClear
                | Kind::ShowerMixed
                | Kind::Shower
                | Kind::Rain
                | Kind::HeavyRain
                | Kind::Thunder
                | Kind::ThunderLightning
                | Kind::Thunderstorm
                | Kind::TropicalStorm
                | Kind::Hurricane
        )
    }

    pub const fn is_stormy(self) -> bool {
        matches!(
            self,
            Kind::Thunder | Kind::ThunderLightning | Kind::Thunderstorm | Kind::TropicalStorm | Kind::Hurricane
        )
    }

    /// How rough it is, 0 (fair) to 9 (hurricane): nearby levels are likelier next. Cousins share
    /// a level: high pressure with sunny and clear, heat haze, scattered clouds and a mixed sky with
    /// mist and clouds, light overcast and a heavy mixed sky with overcast, showers with open sky with
    /// drizzle, heavy rain with rain, thunder and lightning with thunder.
    pub const fn level(self) -> i32 {
        match self {
            Kind::Sunny | Kind::Clear | Kind::HighPressure => 0,
            Kind::Misty | Kind::Fog | Kind::Haze | Kind::ScatteredClouds | Kind::Clouds | Kind::MixedSky => 1,
            Kind::LightOvercast | Kind::Overcast | Kind::MixedHeavy => 2,
            Kind::DarkOvercast | Kind::Drizzle | Kind::ShowerClear | Kind::ShowerMixed => 3,
            Kind::Shower => 4,
            Kind::Rain | Kind::HeavyRain => 5,
            Kind::Thunder | Kind::ThunderLightning => 6,
            Kind::Thunderstorm => 7,
            Kind::TropicalStorm => 8,
            Kind::Hurricane => 9,
        }
    }
}

/// Letters and digits only, in lower case: how names are compared.
fn plain(s: &str) -> String {
    s.chars().filter(|c| c.is_ascii_alphanumeric()).collect::<String>().to_ascii_lowercase()
}

/// The versions of a weather the game has beside the general one: how their type names end, and what that
/// says. Their season comes last, before it what else they are ([`Sort`]). The type table holds them all at once, so
/// each can be held in any chapter.
const OF_SEASON: [(&str, &str); 4] = [("_sp", "spring"), ("_su", "summer"), ("_au", "autumn"), ("_w", "winter")];
const OF_SORT: [(&str, Sort); 4] =
    [("_cool", Sort::Cool), ("_cooln", Sort::CoolNights), ("_thin", Sort::Thin), ("_thick", Sort::Thick)];
/// Those the game has a name of their own for, and what they are a version of.
const BY_ANOTHER_NAME: [(&str, &str, Sort); 11] = [
    ("overcast_light", "overcast_bright", Sort::Thin),
    ("scattered_cool_clouds", "scattered_clouds", Sort::Cool),
    ("patchymist", "misty", Sort::Patchy),
    ("veryfoggy", "fog", Sort::Dense),
    ("seafog", "fog", Sort::Sea),
    ("veryhaze", "haze", Sort::Strong),
    ("convection", "scattered_clouds", Sort::Building),
    // (The game's showers have scattered clouds around them, as the first of these does. The second has a mixed sky.)
    ("heavyshowera", "shower", Sort::Heavy),
    ("heavyshowerb", "shower_mixed", Sort::Heavy),
    ("shower_mixedh", "shower_mixed", Sort::BigClouds),
    ("sandstorm", "haze", Sort::Dust),
];

/// What a version of a weather is beside its season.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Sort {
    Cool,
    /// Cool from the evening to the morning.
    CoolNights,
    /// Under a thin or a thick layer of clouds.
    Thin,
    Thick,
    /// Mist in places.
    Patchy,
    /// Fog that leaves little to see.
    Dense,
    /// Fog off the sea.
    Sea,
    /// Haze in the greatest heat.
    Strong,
    /// Clouds that grow in the warmth of the day.
    Building,
    /// Showers as heavy as heavy rain.
    Heavy,
    /// Showers under big, broken clouds.
    BigClouds,
    /// A sandstorm: dust that the heat's wind brings, in place of a haze now and then ([`Engine::as_sandstorm`]).
    Dust,
}

impl Sort {
    pub const ALL: [Sort; 12] = [
        Sort::Cool, Sort::CoolNights, Sort::Thin, Sort::Thick, Sort::Patchy, Sort::Dense, Sort::Sea, Sort::Strong,
        Sort::Building, Sort::Heavy, Sort::BigClouds, Sort::Dust,
    ];

    pub const fn name(self) -> &'static str {
        match self {
            Sort::Cool => "cool",
            Sort::CoolNights => "cool nights",
            Sort::Thin => "thin",
            Sort::Thick => "thick",
            Sort::Patchy => "patchy",
            Sort::Dense => "dense",
            Sort::Sea => "sea",
            Sort::Strong => "strong",
            Sort::Building => "building",
            Sort::Heavy => "heavy",
            Sort::BigClouds => "big clouds",
            Sort::Dust => "dust",
        }
    }

    /// How often it comes, in percent of a usual version of its weather: about as the game's own plan has them, which
    /// has very dense fog and very strong haze for a few hours in half a year.
    const fn percent(self) -> u64 {
        match self {
            Sort::Cool | Sort::CoolNights | Sort::Thin | Sort::Thick | Sort::Patchy => 100,
            Sort::Building => 90,
            Sort::BigClouds => 55,
            Sort::Sea => 60,
            Sort::Dense => 35,
            Sort::Heavy => 20,
            Sort::Strong => 7,
            // (Of the hazes that can be one.)
            Sort::Dust => 30,
        }
    }

    /// How the hour it comes at weighs it against the other versions, in percent. (As in [`hour_percent`], the hour
    /// after it counts.) Again as the game has them: clouds build by day, heavy showers come in the afternoon.
    const fn hour_percent(self, hour: u32) -> u64 {
        let hour = (hour + 1) % 24;
        match self {
            Sort::Building => match hour {
                9..=17 => 100,
                7..=8 | 18..=19 => 40,
                _ => OUT_OF_HOURS,
            },
            Sort::CoolNights => match hour {
                19..=23 | 0..=5 => 100,
                6..=7 | 18 => 40,
                _ => OUT_OF_HOURS,
            },
            Sort::Heavy => match hour {
                13..=19 => 200,
                0..=8 => 50,
                _ => 100,
            },
            Sort::Strong => match hour {
                12..=17 => 200,
                _ => 50,
            },
            // (More by night than the game has it, so that a night in thick fog isn't one in 500 days.)
            Sort::Dense => match hour {
                21..=23 | 0..=3 => 300,
                4..=8 => 150,
                _ => 75,
            },
            // (It is never drawn as the others are, and one doesn't go on in the next sky.)
            Sort::Dust => 0,
            Sort::Cool | Sort::Thin | Sort::Thick | Sort::Patchy | Sort::Sea | Sort::BigClouds => 100,
        }
    }
}

/// What a version gets at hours that aren't its own: it hardly ever comes then, and one that is there doesn't stay.
const OUT_OF_HOURS: u64 = 5;

/// The name of a type of the game's in its parts: what it is, then what sort of that and its season, if it
/// says so.
pub(crate) fn taken_apart(name: &str) -> (&str, Option<Sort>, Option<&'static str>) {
    fn end<'a, T: Copy>(name: &'a str, ends: &[(&str, T)]) -> (&'a str, Option<T>) {
        ends.iter().find_map(|&(end, says)| Some((name.strip_suffix(end)?, Some(says)))).unwrap_or((name, None))
    }
    let name = name.strip_prefix("am_").unwrap_or(name);
    let (name, season) = end(name, &OF_SEASON);
    if let Some(&(_, of, sort)) = BY_ANOTHER_NAME.iter().find(|(own, ..)| *own == name) {
        return (of, Some(sort), season);
    }
    let (name, sort) = end(name, &OF_SORT);
    (name, sort, season)
}

/// A weather as the game shows it: a kind, in its general version or another one. The spells are
/// drawn in kinds; which version comes makes no difference to them.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Weather {
    pub kind: Kind,
    /// The game's type: [`Kind::hash`] for the general version.
    pub hash: u32,
}

impl From<Kind> for Weather {
    fn from(kind: Kind) -> Weather {
        Weather { kind, hash: kind.hash() }
    }
}

/// Every version but the general ones, with what it says beside the kind: "summer", "cool, summer". No two
/// kinds have the same ones, and dark overcast has none.
static VERSIONS: LazyLock<Vec<(Weather, String)>> = LazyLock::new(|| {
    let version = |name: &&str| {
        let (_, sort, season) = taken_apart(name);
        let says: Vec<&str> = sort.map(Sort::name).into_iter().chain(season).collect();
        let hash = joaat(name);
        // Spring's showers under an open sky are the general ones.
        let kind = Kind::of_sky(hash).filter(|k| k.hash() != hash && !says.is_empty())?;
        Some((Weather { kind, hash }, says.join(", ")))
    };
    GAME_TYPE_NAMES.iter().filter_map(version).collect()
});

impl Weather {
    /// All versions of all kinds but the general ones: those of the seasons, and those of some [`Sort`].
    pub fn versions() -> impl Iterator<Item = Weather> {
        VERSIONS.iter().map(|&(w, _)| w)
    }

    /// The weather of a type of the game's that the mod uses.
    pub fn from_hash(h: u32) -> Option<Weather> {
        Kind::from_hash(h).map(Weather::from).or_else(|| Weather::versions().find(|w| w.hash == h))
    }

    /// "Rain", "Rain (summer)" or "Shower (thin, summer)". A sandstorm has a name of its own.
    pub fn name(self) -> String {
        if self.is_sandstorm() {
            return "Sandstorm".into();
        }
        match VERSIONS.iter().find(|(w, _)| *w == self) {
            Some((_, says)) => format!("{} ({says})", self.kind.name()),
            None => self.kind.name().into(),
        }
    }

    /// The season it is a version for, if it is for one.
    pub fn season(self) -> Option<&'static str> {
        type_name(self.hash).and_then(|name| taken_apart(name).2)
    }

    /// What it is beside its season, if it is something.
    pub fn sort(self) -> Option<Sort> {
        type_name(self.hash).and_then(|name| taken_apart(name).1)
    }

    pub const fn is_sandstorm(self) -> bool {
        self.hash == hash::SANDSTORM
    }

    /// How the hour weighs it against the other versions of its kind, in percent.
    fn hour_percent(self, hour: u32) -> u64 {
        self.sort().map_or(100, |sort| sort.hour_percent(hour))
    }

    pub fn parse(s: &str) -> Option<Weather> {
        let t = plain(s);
        Kind::parse(s).map(Weather::from).or_else(|| Weather::versions().find(|w| plain(&w.name()) == t))
    }
}

/// joaat, the game's name hash.
pub fn joaat(s: &str) -> u32 {
    let mut h: u32 = 0;
    for b in s.to_ascii_lowercase().bytes() {
        h = h.wrapping_add(b as u32);
        h = h.wrapping_add(h << 10);
        h ^= h >> 6;
    }
    h = h.wrapping_add(h << 3);
    h ^= h >> 11;
    h.wrapping_add(h << 15)
}

/// The game's own weather type names on 1.0.2.1 (found by hashing candidate names against its
/// type table): the `am_` types (the generic names map onto these: [`crate::names`]), most of them also per
/// season. The winter ones (`_w`), the cool, thin and thick ones and `am_overcast_light` came late to the mod, and
/// last those from `am_patchymist` on. With them it has every one there is: the game's `weather.xml` has 168 types,
/// these, `calibration`, and 13 for certain missions (`am_mission_...`).
pub const GAME_TYPE_NAMES: &[&str] = &[
    "highpressure", "sunny", "misty", "fog", "clouds", "overcast", "overcastdark", "drizzle", "rain", "thunder",
    "thunderstorm", "hurricane", "shower", "hail", "sandstorm", "clear",
    "am_overcast_bright", "am_highpressure", "am_clear", "am_sunny", "am_misty", "am_fog", "am_scattered_clouds",
    "am_clouds", "am_mixed", "am_mixed_heavy", "am_overcast", "am_haze", "am_heavyrain", "am_rain", "am_shower",
    "am_drizzle", "am_thunder", "am_thunder_lightning", "am_thunder_storm", "am_tropical_storm", "am_hurricane",
    "am_highpressure_sp", "am_clear_sp", "am_sunny_sp", "am_scattered_clouds_sp", "am_mixed_sp", "am_clouds_sp",
    "am_drizzle_sp", "am_rain_sp", "am_heavyrain_sp", "am_shower_sp", "am_shower_clear_sp", "am_shower_mixed_sp",
    "am_misty_sp", "am_fog_sp", "am_highpressure_su", "am_clear_su", "am_sunny_su", "am_scattered_clouds_su",
    "am_clouds_su", "am_haze_su", "am_mixed_su", "am_overcast_su", "am_rain_su", "am_heavyrain_su", "am_shower_su",
    "am_shower_clear_su", "am_shower_mixed_su", "am_drizzle_su", "am_thunder_su", "am_thunder_lightning_su",
    "am_thunder_storm_su", "am_tropical_storm_su", "am_highpressure_au", "am_clear_au", "am_sunny_au",
    "am_scattered_clouds_au", "am_clouds_au", "am_mixed_au", "am_haze_au", "am_overcast_au", "am_rain_au",
    "am_heavyrain_au", "am_shower_au", "am_shower_clear_au", "am_shower_mixed_au", "am_drizzle_au", "am_thunder_au",
    "am_thunder_lightning_au", "am_thunder_storm_au", "am_tropical_storm_au", "am_hurricane_au", "am_misty_au",
    "am_fog_au", "am_overcast_bright_sp", "am_overcast_bright_su", "am_overcast_bright_au",
    "am_overcast_light", "am_overcast_bright_w", "am_overcast_bright_cool_su", "am_mixed_heavy_su", "am_mixed_heavy_au",
    "am_mixed_cool_su", "am_highpressure_cool", "am_clear_cool", "am_clear_cool_su", "am_clear_cool_au",
    "am_scattered_clouds_cool_au", "am_haze_cool", "am_haze_cool_su", "am_shower_thin_sp", "am_shower_thick_sp",
    "am_shower_thin_su", "am_shower_thick_su", "am_shower_thin_au", "am_shower_thick_au", "am_thunder_thick_su",
    "am_thunder_thick_au", "am_highpressure_w", "am_clear_w", "am_sunny_w", "am_misty_w", "am_fog_w",
    "am_scattered_clouds_w", "am_mixed_w", "am_shower_w", "am_drizzle_w",
    "am_patchymist", "am_patchymist_w", "am_patchymist_sp", "am_patchymist_au", "am_veryfoggy", "am_veryfoggy_w",
    "am_veryfoggy_sp", "am_veryfoggy_au", "am_seafog", "am_seafog_w", "am_seafog_sp", "am_seafog_au", "am_veryhaze",
    "am_veryhaze_su", "am_convection", "am_convection_w", "am_convection_sp", "am_convection_su", "am_convection_au",
    "am_scattered_cool_clouds_su", "am_heavyshowera", "am_heavyshowera_su", "am_heavyshowera_au", "am_heavyshowerb",
    "am_heavyshowerb_su", "am_heavyshowerb_au", "am_shower_mixedh_sp", "am_shower_mixedh_su", "am_shower_mixedh_au",
    "am_highpressure_cooln_w", "am_highpressure_cooln_sp", "am_clear_cooln_w",
];

fn type_name(h: u32) -> Option<&'static str> {
    GAME_TYPE_NAMES.iter().copied().find(|n| joaat(n) == h)
}

/// A name for any weather hash the game reports (its own type name when known).
pub fn hash_name(h: u32) -> String {
    if h == 0 {
        return "none".into();
    }
    type_name(h).map_or_else(|| format!("{h:#010x}"), Into::into)
}

/// How restless the weather is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Variance {
    /// Weathers last 6 to 16 real minutes; storm systems are rare.
    Low,
    /// 5 to 14 minutes; a storm system now and then.
    Medium,
    /// 4 to 12 minutes; storm systems often.
    High,
    /// 3 to 8 minutes; storm systems half the time.
    Extreme,
}

impl Variance {
    pub fn parse(s: &str) -> Option<Variance> {
        match s.trim().to_ascii_lowercase().as_str() {
            "low" | "1" => Some(Variance::Low),
            "medium" | "normal" | "2" => Some(Variance::Medium),
            "high" | "3" => Some(Variance::High),
            "extreme" | "chaos" | "4" => Some(Variance::Extreme),
            _ => None,
        }
    }

    pub const fn name(self) -> &'static str {
        match self {
            Variance::Low => "low",
            Variance::Medium => "medium",
            Variance::High => "high",
            Variance::Extreme => "extreme",
        }
    }

    /// Weather minutes a weather usually lasts (min, max): 30 a real minute.
    pub const fn usual_minutes(self) -> (u64, u64) {
        match self {
            // The clouds of a new weather take as long as the fade to spread over the map, so a
            // weather lasts a few real minutes at least.
            Variance::Low => (360, 960),
            Variance::Medium => (300, 840),
            Variance::High => (240, 720),
            Variance::Extreme => (180, 480),
        }
    }

    /// Percent of unsettled spells that are storm systems.
    pub const fn storm_system_percent(self) -> u64 {
        match self {
            Variance::Low => 15,
            Variance::Medium => 25,
            Variance::High => 35,
            Variance::Extreme => 50,
        }
    }
}

/// How much sun a changeable spell gets: breaks in the clouds, some ten minutes each.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SunnyBreaks {
    /// None: clouds at the lightest.
    Off,
    /// Half as likely as normal.
    Few,
    Normal,
    /// Twice as likely as normal.
    Many,
}

impl SunnyBreaks {
    pub fn parse(s: &str) -> Option<SunnyBreaks> {
        match s.trim().to_ascii_lowercase().as_str() {
            "0" | "off" | "none" | "no" => Some(SunnyBreaks::Off),
            "few" => Some(SunnyBreaks::Few),
            "1" | "on" | "normal" | "yes" => Some(SunnyBreaks::Normal),
            "many" => Some(SunnyBreaks::Many),
            _ => None,
        }
    }

    pub const fn name(self) -> &'static str {
        match self {
            SunnyBreaks::Off => "off",
            SunnyBreaks::Few => "few",
            SunnyBreaks::Normal => "normal",
            SunnyBreaks::Many => "many",
        }
    }

    /// Percent of the sun's table weight in a changeable spell.
    const fn percent(self) -> u64 {
        match self {
            SunnyBreaks::Off => 0,
            SunnyBreaks::Few => 50,
            SunnyBreaks::Normal => 100,
            SunnyBreaks::Many => 200,
        }
    }
}

/// How long the changes from one weather to the next take.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fades {
    /// Each its own length, whatever the weathers: mostly two minutes or three, now and then a little
    /// over one or up to five, and at most half of the time the new weather lasts. One in five or so is
    /// a slow one, up to twelve minutes and two thirds of that time. Only for a weather that is over
    /// within two minutes it is quicker, down to half a minute.
    Varied,
    /// All much alike: 45 to 90 seconds.
    Even,
}

impl Fades {
    pub fn parse(s: &str) -> Option<Fades> {
        match s.trim().to_ascii_lowercase().as_str() {
            "varied" => Some(Fades::Varied),
            "even" => Some(Fades::Even),
            _ => None,
        }
    }

    pub const fn name(self) -> &'static str {
        match self {
            Fades::Varied => "varied",
            Fades::Even => "even",
        }
    }
}

/// How often a long spell comes: rainy, grey or sunny weather for half a day of the game's to two.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LongSpells {
    Off,
    /// One in about ten in-game days.
    Rare,
    /// One in about four.
    Sometimes,
}

impl LongSpells {
    pub fn parse(s: &str) -> Option<LongSpells> {
        match s.trim().to_ascii_lowercase().as_str() {
            "0" | "off" | "none" | "no" => Some(LongSpells::Off),
            "1" | "on" | "rare" | "yes" => Some(LongSpells::Rare),
            "sometimes" => Some(LongSpells::Sometimes),
            _ => None,
        }
    }

    pub const fn name(self) -> &'static str {
        match self {
            LongSpells::Off => "off",
            LongSpells::Rare => "rare",
            LongSpells::Sometimes => "sometimes",
        }
    }

    /// In-game days of other weather between two of them, on average (`None`: they never come).
    const fn days_apart(self) -> Option<f64> {
        match self {
            LongSpells::Off => None,
            LongSpells::Rare => Some(10.0),
            LongSpells::Sometimes => Some(4.0),
        }
    }
}

/// `SplitMix64`: small, seedable, good enough for weather.
#[derive(Clone, Copy, Debug)]
pub struct Rng(u64);

impl Rng {
    pub const fn new(seed: u64) -> Self {
        Rng(seed ^ 0x9E37_79B9_7F4A_7C15)
    }

    /// Its state, to carry on later with [`Rng::resume`].
    pub const fn state(&self) -> u64 {
        self.0
    }

    pub const fn resume(state: u64) -> Self {
        Rng(state)
    }

    pub fn next_u64(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    /// 0 to `bound - 1` (0 for a bound of 0 or 1).
    pub fn below(&mut self, bound: u64) -> u64 {
        if bound <= 1 { 0 } else { self.next_u64() % bound }
    }

    /// `lo` to `hi`, both included.
    pub fn between(&mut self, lo: u64, hi: u64) -> u64 {
        if hi <= lo { lo } else { lo + self.below(hi - lo + 1) }
    }

    /// True `pct` percent of the time.
    pub fn chance(&mut self, pct: u64) -> bool {
        self.below(100) < pct
    }

    /// A weighted pick (`None` if every weight is 0).
    pub fn pick<T: Copy>(&mut self, items: &[(T, u64)]) -> Option<T> {
        let total: u64 = items.iter().map(|&(_, w)| w).sum();
        if total == 0 {
            return None;
        }
        let mut roll = self.below(total);
        for &(t, w) in items {
            if roll < w {
                return Some(t);
            }
            roll -= w;
        }
        None
    }
}

/// Night and dawn (22:00 to 07:59): mist and fog can form.
pub const fn foggy_hour(hour: u32) -> bool {
    hour >= 22 || hour <= 7
}

/// Early morning (04:00 to 08:59): the only time mist forms in a fair spell.
pub const fn early_morning(hour: u32) -> bool {
    hour >= 4 && hour <= 8
}

/// The sun has burnt the fog off (10:00 on): fog held into the morning ends.
pub const fn fog_burns(hour: u32) -> bool {
    hour >= 10 && hour <= 21
}

/// How often lightning flashes in a thundery weather (real ms): the least wait, then the spread
/// of the random part. A plain thunder rumbles every half minute or so; a thunderstorm keeps it
/// up, and a tropical storm or a hurricane is close behind.
pub const fn flash_gap(k: Kind) -> (u64, u64) {
    match k {
        Kind::Thunder => (18_000, 40_000),
        Kind::ThunderLightning => (10_000, 24_000),
        Kind::Thunderstorm => (5_000, 14_000),
        Kind::TropicalStorm => (7_000, 20_000),
        Kind::Hurricane => (5_000, 16_000),
        _ => (8_000, 32_000),
    }
}

/// How the hour of the day weighs a weather, in percent of its table weight: the shape of a hot
/// day on the coast. Mist gathers towards dawn and thins by day, fog burns off after sunrise,
/// heat haze hangs over the midday hours, thunderstorms build through the afternoon and fade
/// overnight, showers favour the morning and the afternoon. `hour` is when the weather comes: what
/// counts is the hour after it, when it is well under way. Mist and fog go by the hour itself, because
/// the sun burns them off.
fn hour_percent(k: Kind, hour: u32) -> u64 {
    use Kind::*;
    let hour = if matches!(k, Misty | Fog) { hour } else { (hour + 1) % 24 };
    match k {
        Misty => match hour {
            4..=8 => 160,
            9..=21 => 30,
            _ => 110,
        },
        Fog => match hour {
            4..=7 => 180,
            _ if foggy_hour(hour) => 100,
            _ => 0,
        },
        Haze => match hour {
            10..=17 => 180,
            7..=9 => 80,
            _ => 30,
        },
        Clouds | ScatteredClouds | MixedSky => {
            if (5..=10).contains(&hour) {
                120
            } else {
                100
            }
        }
        Drizzle | ShowerClear | ShowerMixed | Shower => match hour {
            5..=9 => 140,
            13..=18 => 120,
            0..=4 | 22..=23 => 80,
            _ => 100,
        },
        HeavyRain => {
            if (13..=18).contains(&hour) {
                130
            } else {
                100
            }
        }
        Thunder | ThunderLightning | Thunderstorm => match hour {
            13..=18 => 300,
            11..=12 | 19..=21 => 160,
            6..=10 => 60,
            _ => 30,
        },
        // The same open sky: sunny by day, clear by night.
        Sunny => if (6..=19).contains(&hour) { 120 } else { 40 },
        Clear => if (6..=19).contains(&hour) { 70 } else { 170 },
        HighPressure | Rain | LightOvercast | Overcast | MixedHeavy | DarkOvercast | TropicalStorm | Hurricane => 100,
    }
}

/// The kind of spell.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum SpellKind {
    /// Settled: long sunny or clear stretches, few changes, no rain.
    Fair,
    /// The light end, on the move: sun, clear skies, clouds, a light overcast.
    Light,
    /// The whole range, sunny breaks included: a changeable spell.
    Mixed,
    /// The stormy end: rain, thunder, storms.
    StormSystem,
    /// Long: drizzle, showers and rain by turns, with short overcast breaks.
    LongRainy,
    /// Long: overcast, clouds and mist, dry.
    LongGrey,
    /// Long: sunny, clear and high pressure skies, with a few clouds.
    LongSunny,
}

impl SpellKind {
    pub const fn name(self) -> &'static str {
        match self {
            SpellKind::Fair => "fair",
            SpellKind::Light => "light",
            SpellKind::Mixed => "changeable",
            SpellKind::StormSystem => "storm system",
            SpellKind::LongRainy => "long rainy",
            SpellKind::LongGrey => "long grey",
            SpellKind::LongSunny => "long sunny",
        }
    }

    /// Fair, light or long and sunny: the sunny side, which an unsettled spell follows (see
    /// [`Engine::draw_spell_kind`]).
    pub const fn is_bright(self) -> bool {
        matches!(self, SpellKind::Fair | SpellKind::Light | SpellKind::LongSunny)
    }

    /// One that lasts in-game days, not minutes of play.
    pub const fn is_long(self) -> bool {
        matches!(self, SpellKind::LongRainy | SpellKind::LongGrey | SpellKind::LongSunny)
    }
}

/// What is let into the spells.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Mix {
    /// A rare hurricane in storm systems.
    pub hurricanes: bool,
    /// Sun in changeable spells.
    pub sunny: SunnyBreaks,
    /// Percent of the weathers that are mixes: the more, the more the odds are put right for that
    /// ([`flow::fitted`]). 0 in the settings, [`Engine::let_in`] fills it in.
    pub mixes: u64,
    /// Fog also around midday, for once ([`flow::fog_lasts`]).
    pub fog_lasts: bool,
    /// How common each weather is at that time of the year ([`crate::season`]).
    pub lean: Lean,
}

impl Mix {
    /// Whether it is an hour at which the sun burns `k` off, or doesn't let it form.
    fn burns(self, k: Kind, spell: SpellKind, hour: u32) -> bool {
        !self.fog_lasts && burns_off(k, spell) && (fog_burns(hour) || k == Kind::Misty && !early_morning(hour))
    }
}

/// Whether the settings keep `k` out of a spell, as the weather or as part of a mix.
fn turned_off(k: Kind, spell: SpellKind, mix: Mix) -> bool {
    match k {
        Kind::Hurricane => !mix.hurricanes,
        Kind::Sunny | Kind::Clear | Kind::HighPressure => spell == SpellKind::Mixed && mix.sunny == SunnyBreaks::Off,
        _ => false,
    }
}

/// How likely each weather is in a spell, in percent of a table weight and before the hour of the
/// day and the step from the current one. (Fair and light spells have no rain of their own: there it is only ever
/// part of a mix.)
const fn base_weight(spell: SpellKind, k: Kind, mix: Mix) -> u64 {
    100 * match spell {
        SpellKind::Fair => match k {
            Kind::Sunny => 40,
            Kind::Clear => 32,
            Kind::HighPressure => 40,
            Kind::ScatteredClouds => 24,
            Kind::Clouds => 10,
            Kind::Haze => 6,
            Kind::Misty => 8,
            _ => 0,
        },
        SpellKind::Light => match k {
            Kind::Sunny => 32,
            Kind::Clear => 26,
            Kind::ScatteredClouds => 8,
            Kind::Clouds => 6,
            Kind::LightOvercast => 4,
            Kind::Haze => 1,
            Kind::Misty => 1,
            _ => 0,
        },
        SpellKind::Mixed => match k {
            Kind::Sunny => return 16 * mix.sunny.percent(),
            Kind::Clear => return 12 * mix.sunny.percent(),
            // Settled weather: fair spells only.
            Kind::HighPressure => 0,
            Kind::ScatteredClouds => 5,
            Kind::Clouds => 9,
            Kind::MixedSky => 6,
            Kind::LightOvercast => 5,
            Kind::Overcast => 12,
            // Storm systems only.
            Kind::MixedHeavy => 0,
            Kind::DarkOvercast => 12,
            Kind::Misty => 8,
            Kind::Fog => 6,
            Kind::Haze => 4,
            Kind::Drizzle => 10,
            Kind::ShowerClear => 5,
            Kind::ShowerMixed => 5,
            Kind::Shower => 10,
            Kind::Rain => 14,
            Kind::HeavyRain => 5,
            Kind::Thunder => 10,
            Kind::ThunderLightning => 6,
            Kind::Thunderstorm => 11,
            Kind::TropicalStorm => 4,
            Kind::Hurricane => 0,
        },
        SpellKind::StormSystem => match k {
            Kind::Overcast => 4,
            Kind::MixedHeavy => 4,
            Kind::DarkOvercast => 10,
            Kind::Drizzle => 4,
            Kind::Shower => 10,
            Kind::Rain => 22,
            Kind::HeavyRain => 18,
            Kind::Thunder => 14,
            Kind::ThunderLightning => 12,
            Kind::Thunderstorm => 22,
            Kind::TropicalStorm => 16,
            Kind::Hurricane => if mix.hurricanes { 3 } else { 0 },
            _ => 0,
        },
        SpellKind::LongRainy => match k {
            Kind::Drizzle => 24,
            Kind::Shower => 28,
            Kind::Rain => 40,
            Kind::Overcast => 8,
            Kind::DarkOvercast => 8,
            Kind::HeavyRain | Kind::Thunder | Kind::Thunderstorm => 2,
            Kind::ThunderLightning => 1,
            _ => 0,
        },
        SpellKind::LongGrey => match k {
            Kind::Overcast => 34,
            Kind::Clouds => 26,
            Kind::LightOvercast => 18,
            Kind::DarkOvercast => 10,
            Kind::Misty => 14,
            Kind::HeavyRain | Kind::Thunder | Kind::ThunderLightning | Kind::Thunderstorm => return 40,
            _ => 0,
        },
        SpellKind::LongSunny => match k {
            Kind::Sunny => 40,
            Kind::Clear => 32,
            Kind::HighPressure => 30,
            Kind::ScatteredClouds => 24,
            Kind::Clouds => 8,
            Kind::HeavyRain | Kind::Thunder | Kind::ThunderLightning | Kind::Thunderstorm => return 10,
            _ => 0,
        },
    }
}

/// How likely each weather is in a spell, before the step from the current one, in thousandths of a table weight.
fn spell_weight(spell: SpellKind, k: Kind, hour: u32, mix: Mix) -> u64 {
    // In light spells mist only comes from the evening to the early morning, haze only by day.
    let out_of_hours = spell == SpellKind::Light && matches!(k, Kind::Misty | Kind::Haze) && hour_percent(k, hour) < 50;
    if mix.burns(k, spell, hour) || out_of_hours {
        return 0;
    }
    base_weight(spell, k, mix) * hour_weight(k, hour, mix) * flow::fitted(spell, k, mix.mixes) / 10_000 * mix.lean.of(k) / 100
}

/// [`hour_percent`], but for the fog that lasts.
fn hour_weight(k: Kind, hour: u32, mix: Mix) -> u64 {
    if mix.fog_lasts && k == Kind::Fog { hour_percent(k, hour).max(60) } else { hour_percent(k, hour) }
}

/// How the step from one weather to another weighs: close levels likelier, but any can happen.
fn step_weight(from: Kind, to: Kind) -> u64 {
    match (from.level() - to.level()).abs() {
        0 => 3,
        1 => 6,
        2 => 4,
        3 => 2,
        _ => 1,
    }
}

/// Whether one weather can come straight out of another. (Coming in partway, [`pick_any`], can
/// still land on any weather.)
///
/// * A storm builds: out of a light sky (fair, mist, haze, clouds, overcast, a shower with open sky
///   around it) thunder and worse never come straight away. Clouds thicken or rain starts first,
///   and the storm follows.
/// * The sun goes in behind clouds, mist or an overcast: no rain straight out of a sunny sky.
/// * Open sky, all of it or between scattered clouds and passing showers, and the sun in a heat
///   haze come out of a light sky or a passing shower. Steady rain, a dark overcast or a storm has
///   to ease off first.
///
/// Now and then a weather comes all the same, without all that ([`flow::straight`]).
const fn develops(from: Kind, to: Kind) -> bool {
    if from.is_fair() {
        return to.level() <= 2;
    }
    if to.has_open_sky() || matches!(to, Kind::Haze) {
        return from.level() <= 2 || from.is_sun_shower() || matches!(from, Kind::Drizzle | Kind::Shower);
    }
    !((from.level() <= 2 || from.is_sun_shower()) && to.level() >= 6)
}

/// Whether the sky a mission left is too light for rain straight away: a clear or cloudy one (mist,
/// fog and haze too). In a spell clouds may turn to rain, but right after a mission that would be
/// the rain from before it dropping back in.
const fn no_rain_yet(sky: Kind) -> bool {
    sky.level() <= 1
}

/// Rain or worse: what counts towards a stormy stretch.
pub const fn is_stormy_stretch(k: Kind) -> bool {
    matches!(
        k,
        Kind::Rain
            | Kind::HeavyRain
            | Kind::Thunder
            | Kind::ThunderLightning
            | Kind::Thunderstorm
            | Kind::TropicalStorm
            | Kind::Hurricane
    )
}

/// The next weather in a spell, never the same as `from`, only from `available`.
pub fn pick_next(spell: SpellKind, from: Kind, hour: u32, mix: Mix, available: &[Kind], rng: &mut Rng) -> Option<Kind> {
    pick_next_calm(spell, from, hour, mix, available, false, rng)
}

/// As [`pick_next`]; with `calm`, no rain or storms (a stormy stretch has lasted long enough).
pub fn pick_next_calm(
    spell: SpellKind,
    from: Kind,
    hour: u32,
    mix: Mix,
    available: &[Kind],
    calm: bool,
    rng: &mut Rng,
) -> Option<Kind> {
    let table: Vec<(Kind, u64)> = available
        .iter()
        .copied()
        .filter(|&k| k != from && !(calm && is_stormy_stretch(k)))
        .map(|k| {
            let straight = if develops(from, k) { 100 } else { flow::straight(k) };
            (k, spell_weight(spell, k, hour, mix) * step_weight(from, k) * straight)
        })
        .collect();
    rng.pick(&table).or_else(|| {
        // A storm system has nothing calm enough: overcast is.
        let calmer = [Kind::DarkOvercast, Kind::Overcast, Kind::Clouds].into_iter();
        calm.then(|| calmer.filter(|&k| k != from && develops(from, k)).find(|k| available.contains(k))).flatten()
    })
}

/// A weather from anywhere in a spell's range (no step from a current one): coming in partway.
pub fn pick_any(spell: SpellKind, hour: u32, mix: Mix, available: &[Kind], rng: &mut Rng) -> Option<Kind> {
    let table: Vec<(Kind, u64)> = available.iter().map(|&k| (k, spell_weight(spell, k, hour, mix))).collect();
    rng.pick(&table)
}

/// The other weather of a mix. The weather itself is the stronger one on average, but the shares
/// wander ([`Partner::share_at`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Partner {
    pub weather: Weather,
    /// Its share on average, in percent, and how far that wanders to either side.
    pub percent: u8,
    pub swing: u8,
    /// What its wandering is drawn from.
    pub seed: u32,
}

impl Partner {
    /// Its share (0 to 1) at a minute of the weather clock: three slow waves of its own, the longest
    /// over forty minutes of play or more. It goes by the clock alone, so it is known ahead
    /// and carries on after a restart.
    pub fn share_at(&self, clock_min: i64) -> f32 {
        self.waves().share_at(clock_min)
    }

    fn waves(&self) -> Waves {
        let mut rng = Rng::new(self.seed as u64);
        // Weather minutes a wave lasts, and how much of the whole it is (30 minutes: one of play).
        let waves = [((1_200, 4_800), (50, 100)), ((600, 1_440), (5, 40)), ((240, 600), (0, 10))].map(|(lasts, high)| {
            let period = rng.between(lasts.0, lasts.1);
            let (high, phase) = (rng.between(high.0, high.1) as f64, rng.below(period) as i64);
            (period as i64, high, phase)
        });
        Waves { percent: self.percent as f64, swing: self.swing as f64, waves }
    }
}

/// How the share of a [`Partner`] wanders, drawn.
struct Waves {
    percent: f64,
    swing: f64,
    /// How long each lasts, how high it is, and where it is at minute 0.
    waves: [(i64, f64, i64); 3],
}

impl Waves {
    fn share_at(&self, clock_min: i64) -> f32 {
        let (mut sum, mut most) = (0.0, 0.0);
        for (period, high, phase) in self.waves {
            sum += high * ((clock_min + phase).rem_euclid(period) as f64 / period as f64 * std::f64::consts::TAU).sin();
            most += high;
        }
        ((self.percent + self.swing * sum / most) / 100.0).clamp(LEAST_SHARE, 1.0 - LEAST_SHARE) as f32
    }

    /// The first minute after `min`, `next` at the latest, by when the other one is the stronger, if it
    /// is at `next`.
    fn turn(&self, mut min: i64, mut next: i64) -> i64 {
        let was = self.share_at(min) < 0.5;
        while next - min > 1 {
            let mid = min + (next - min) / 2;
            if (self.share_at(mid) < 0.5) == was { min = mid } else { next = mid }
        }
        next
    }
}

/// A mix never gets closer to one of its two weathers alone.
const LEAST_SHARE: f64 = 0.02;

/// A mix by name, the stronger one first: "Clouds 60% + Overcast 40%". `share`: of `b`.
pub fn mix_name(a: &str, b: &str, share: f32) -> String {
    let b_has = (share * 100.0).round() as i32;
    if b_has > 50 { format!("{b} {b_has}% + {a} {}%", 100 - b_has) } else { format!("{a} {}% + {b} {b_has}%", 100 - b_has) }
}

/// How likely `k` is the other weather in a mix with `main`. No two are ruled out, but the further
/// apart they are, the rarer: most mixes are of two neighbours ([`Kind::level`]), some of two a step
/// further apart, and sun with rain or with thunder is a rare sight. It goes with the hour, and
/// weathers that the spell doesn't have by themselves come less.
///
/// What stays out is what the settings turn off, fog and early mist the sun would burn off at once, and rain
/// or storms when a stretch of them has lasted too long (`calm`).
fn partner_weight(main: Kind, k: Kind, spell: SpellKind, hour: u32, mix: Mix, calm: bool) -> u64 {
    if k == main || !fits_in(k, spell, hour, mix, calm) {
        return 0;
    }
    let apart = (main.level() - k.level()).unsigned_abs() as usize;
    let close = flow::CLOSE[apart];
    let odds = match apart {
        // The same open sky twice is hardly a mix.
        0 if k.is_fair() => close / 5,
        // Far apart, the brighter one is mostly the stronger.
        3.. if k.level() < main.level() => close / 3 + 1,
        _ => close,
    };
    // (Rarely a storm in a long spell.)
    let fits = if base_weight(spell, k, mix) >= 100 { 4 } else { 1 };
    odds * fits * hour_weight(k, hour, mix) * mix.lean.of(k) / 100
}

/// Whether `k` can be in a spell's sky at that hour, as the weather or as part of a mix: not what the settings turn
/// off or the sun burns off, and with `calm` no rain to speak of.
fn fits_in(k: Kind, spell: SpellKind, hour: u32, mix: Mix, calm: bool) -> bool {
    !(turned_off(k, spell, mix) || mix.burns(k, spell, hour) || calm && is_stormy_stretch(k))
}

/// How likely `k` joins `kept`, of the sky before, in a mix: by how close they are ([`flow::close`]), and by how
/// common it is in the spell. Those that the spell doesn't have come now and then too.
fn joins(kept: Kind, k: Kind, spell: SpellKind, hour: u32, mix: Mix) -> u64 {
    let storm = [kept, k].into_iter().find(|&k| flow::storms(k)).filter(|_| kept.is_fair() || k.is_fair());
    // Sun beside a storm: at the storm's hours, and in a storm system as in a changeable spell.
    let of = if storm.is_some() && k.is_fair() && spell == SpellKind::StormSystem { SpellKind::Mixed } else { spell };
    let own = base_weight(of, k, mix);
    let hour = storm.map_or_else(|| hour_weight(k, hour, mix), |storm| hour_percent(storm, hour));
    let strange = if spell == SpellKind::LongSunny { 2 } else { 30 };
    let common = own * flow::fitted(spell, k, mix.mixes) / 1_000 + strange;
    flow::close(kept, k) * common * hour * mix.lean.of(k) / 100
}

/// The weathers a sky is made of, as what the next one comes out of: one, or the two of a mix.
#[derive(Clone, Copy, Debug)]
struct Parts {
    main: Weather,
    /// The other one, and its share.
    with: Option<(Weather, f32)>,
}

impl From<Kind> for Parts {
    fn from(kind: Kind) -> Parts {
        Parts { main: kind.into(), with: None }
    }
}

impl Parts {
    /// A weather and its partner, as they are at a minute of the weather clock.
    fn at(main: Weather, partner: Option<Partner>, min: i64) -> Parts {
        Parts { main, with: partner.map(|p| (p.weather, p.share_at(min))) }
    }

    fn sky(self) -> Sky {
        self.with.map_or((self.main.hash, self.main.hash, 0.0), |(w, share)| (self.main.hash, w.hash, share))
    }

    /// The way from them to a weather of the plan.
    fn way_to(self, p: &Planned) -> Route {
        let from = way_out(self.main, self.with, p.weather, p.partner).hash;
        way(self.sky(), from, p.weather, p.partner.map(|x| (x.weather, x.share_at(p.start_min))))
    }

    /// Whether `to` can come: it is there already, or can come straight out of one of them.
    fn lead_to(self, to: Kind) -> bool {
        let leads = |k| k == to || develops(k, to);
        leads(self.main.kind) || self.with.is_some_and(|(w, _)| leads(w.kind))
    }

    /// Each of them and its share.
    fn each(self) -> impl Iterator<Item = (Weather, f32)> + Clone {
        let share = self.with.map_or(0.0, |w| w.1);
        std::iter::once((self.main, 1.0 - share)).chain(self.with)
    }

    /// The one the next weather comes out of: either, by their shares.
    fn draw(self, rng: &mut Rng) -> Kind {
        match self.with {
            Some((w, share)) if (rng.below(1_000) as f32) < share * 1_000.0 => w.kind,
            _ => self.main.kind,
        }
    }
}

/// The weather by which a change to `to` (a mix with `partner`) leaves `main`, or the mix of it with
/// `with` (and its share). Of the two that is one that is part of what comes too, whatever it is (a storm
/// grows beside a clear sky that is there already), else one that this can come out of, else the stronger one.
fn way_out(main: Weather, with: Option<(Weather, f32)>, to: Weather, partner: Option<Partner>) -> Weather {
    let Some((with, share)) = with else { return main };
    let two = if share < 0.5 { [main, with] } else { [with, main] };
    let leads = |w: &Weather| develops(w.kind, to.kind);
    let stays = |w: &Weather| *w == to || partner.is_some_and(|p| p.weather == *w);
    two.into_iter().find(stays).or_else(|| two.into_iter().find(leads)).unwrap_or(two[0])
}

/// One weather of the plan as the player is told of it ([`Engine::ahead`]), coming in by `turns` (when
/// another weather gets the stronger one, and which), or by `half` if there are none; wholly there at
/// `there`, until `end`.
fn told(w: Weather, partner: Option<Partner>, turns: &[(i64, u32)], half: i64, there: i64, end: i64) -> Vec<Coming> {
    let coming = |from_min: i64, h: u32| Coming { from_min, weather: Some(h), mix: None, spell: None };
    let mut out: Vec<Coming> = turns.iter().map(|&(at, h)| coming(at, h)).collect();
    // The stretches of a mix with the same one the stronger, and the other's share in each.
    let mut stretches: Vec<(Coming, f32, f32)> = Vec::new();
    if let Some(p) = partner {
        let waves = p.waves();
        let end = end.max(there + 1);
        // (At the same minutes whenever it is told, so that it is told the same.)
        let next = (there.div_euclid(TOLD_EVERY_MIN) + 1) * TOLD_EVERY_MIN;
        let mut before = there;
        for min in std::iter::once(there).chain((next..end).step_by(TOLD_EVERY_MIN as usize)) {
            let share = waves.share_at(min);
            let (strong, weak, share) = if share < 0.5 { (w, p.weather, share) } else { (p.weather, w, 1.0 - share) };
            match stretches.last_mut() {
                Some((c, sum, n)) if c.weather == Some(strong.hash) => (*sum, *n) = (*sum + share, *n + 1.0),
                last => {
                    let from = if last.is_some() { waves.turn(before, min) } else { min };
                    stretches.push((Coming { mix: Some((weak.hash, 0)), ..coming(from, strong.hash) }, share, 1.0));
                }
            }
            before = min;
        }
    } else {
        stretches.push((coming(there, w.hash), 0.0, 1.0));
    }
    // The first one is there from when the sky turned to it.
    let first = &mut stretches[0].0;
    first.from_min = match out.last() {
        Some(c) if c.weather == first.weather => out.pop().map_or(there, |c| c.from_min),
        Some(_) => there,
        None => half,
    };
    out.extend(stretches.into_iter().map(|(c, sum, n)| Coming { mix: c.mix.map(|m| (m.0, (sum / n * 100.0).round() as u8)), ..c }));
    out
}

/// Settings the engine needs.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Tuning {
    pub variance: Variance,
    pub mix: Mix,
    /// Percent of the time in fair spells.
    pub fair_share: u64,
    /// Percent of the time in light spells (what `fair_share` leaves at most).
    pub light_share: u64,
    /// Weather minutes a spell lasts (min, max).
    pub spell_min: (u64, u64),
    pub long: LongSpells,
    pub fades: Fades,
    /// Percent of the weathers that are a mix of two.
    pub mixes: u64,
    /// How many in-game days a season has, and which one comes first. `None`: no seasons.
    pub seasons: Option<(u32, First)>,
    /// Development: the weather clock runs twice as fast, and changes blend faster with it.
    pub fast: bool,
}

impl Tuning {
    /// With no light spells and no sunny breaks ([`Tuning::with_sun`] adds them), no long spells
    /// ([`Tuning::with_long`]), even fades ([`Tuning::with_fades`]), no mixes ([`Tuning::with_mixes`]) and no
    /// seasons ([`Tuning::with_seasons`]).
    pub fn new(variance: Variance, hurricanes: bool, fair_share: u64, spell_min: (u64, u64), fast: bool) -> Self {
        Tuning {
            variance,
            mix: Mix { hurricanes, sunny: SunnyBreaks::Off, mixes: 0, fog_lasts: false, lean: Lean::EVEN },
            fair_share: fair_share.min(100),
            light_share: 0,
            spell_min,
            long: LongSpells::Off,
            fades: Fades::Even,
            mixes: 0,
            seasons: None,
            fast,
        }
    }

    /// With light spells for `light_share` percent of the time, and sunny breaks in the changeable
    /// ones.
    pub fn with_sun(mut self, light_share: u64, sunny: SunnyBreaks) -> Self {
        self.light_share = light_share.min(100 - self.fair_share);
        self.mix.sunny = sunny;
        self
    }

    pub fn with_long(mut self, long: LongSpells) -> Self {
        self.long = long;
        self
    }

    pub fn with_fades(mut self, fades: Fades) -> Self {
        self.fades = fades;
        self
    }

    /// With `percent` of the weathers a mix of two.
    pub fn with_mixes(mut self, percent: u64) -> Self {
        self.mixes = percent.min(100);
        self
    }

    /// With seasons of so many in-game days, from `first` on.
    pub fn with_seasons(mut self, days: u32, first: First) -> Self {
        self.seasons = Some((days.clamp(*season::DAYS.start(), *season::DAYS.end()), first));
        self
    }

    /// Real ms a change blends over (min, max), but for the slow ones, before [`Tuning::fade_ms`]
    /// fits it to the weather.
    pub const fn blend_ms(&self) -> (u64, u64) {
        match (self.fades, self.fast) {
            (Fades::Varied, false) => (150_000, 600_000),
            (Fades::Varied, true) => (75_000, 300_000),
            (Fades::Even, false) => (45_000, 90_000),
            (Fades::Even, true) => (20_000, 30_000),
        }
    }

    /// Real ms the change to a weather blends over, when that weather has `left_min` weather
    /// minutes from the start of the change to its end.
    pub fn fade_ms(&self, left_min: u64, rng: &mut Rng) -> u64 {
        let (lo, hi) = self.blend_ms();
        if self.fades == Fades::Even {
            return rng.between(lo, hi);
        }
        // A slow one, where the weather lasts long enough for it.
        let (usual, slow) = self.most_ms(left_min);
        let (lo, hi) = if rng.chance(SLOW_FADES) && slow > hi { (hi, slow) } else { (lo.min(usual), usual) };
        // The larger of two draws, on a scale of ratios: rather a long one, as in the game's own cycle, and a
        // quick one now and then. Fitted to the weathers half of them take more than about 6 minutes.
        let x = (rng.below(1_001).max(rng.below(1_001)) as f64 / 1_000.0).powf(0.6);
        (lo as f64 * (hi as f64 / lo as f64).powf(x)).round() as u64
    }

    /// A fade drawn before, for a weather with only `left_min` weather minutes left after all.
    fn fade_within(&self, fade_ms: u64, left_min: u64) -> u64 {
        match self.fades {
            Fades::Even => fade_ms,
            Fades::Varied => {
                // (A slow one that is cut short is an ordinary one.)
                let (usual, slow) = self.most_ms(left_min);
                if fade_ms.min(slow) > self.blend_ms().1 { fade_ms.min(slow) } else { fade_ms.min(usual) }
            }
        }
    }

    /// Real ms an ordinary varied fade and a slow one take at most, to a weather with `left_min`
    /// weather minutes: half of its time and two thirds, so that the rest shows the weather itself.
    fn most_ms(&self, left_min: u64) -> (u64, u64) {
        let (lo, hi) = self.blend_ms();
        let left_ms = left_min.saturating_mul(self.minute_ms());
        // (The quickest there is can take two thirds too. A weather that is over at once still takes
        // a little while.)
        let two_thirds = (left_ms / 3 * 2).max(lo / 5 * 2);
        (hi.min(left_ms / 2).max(lo).min(two_thirds), self.slowest_ms().min(two_thirds))
    }

    /// Real ms the change after a mission blends over (min, max) where the game has dropped the mission's sky:
    /// 6 to 8 minutes, or the longest even one.
    pub const fn after_mission_ms(&self) -> (u64, u64) {
        let (_, hi) = self.blend_ms();
        match self.fades {
            Fades::Varied => (hi / 5 * 3, hi / 5 * 4),
            Fades::Even => (hi, hi),
        }
    }

    /// Real ms the slowest change blends over.
    const fn slowest_ms(&self) -> u64 {
        match self.fades {
            Fades::Varied => self.blend_ms().1 / 5 * 12,
            Fades::Even => self.blend_ms().1,
        }
    }

    /// Real ms a change takes at least along `route`, to a weather with `left_min` weather minutes: one
    /// that has a longer way to go, out of a mix or into one, isn't faster for it than the shortest there
    /// is, where that weather lasts long enough.
    fn least_ms(&self, left_min: u64, route: &Route) -> u64 {
        self.fade_within((self.blend_ms().0 as f32 * route.len()) as u64, left_min)
    }

    /// Real ms a weather minute lasts, with the game's clock at its usual speed ([`crate::clock::MINUTE_MS`]).
    pub const fn minute_ms(&self) -> u64 {
        60_000 / WEATHER_MINUTES_PER_REAL_MINUTE / if self.fast { 2 } else { 1 }
    }

    /// How many weathers of storm systems there are by these settings, against the default ones: 1 is as many.
    fn storms_against_the_usual(&self) -> f64 {
        let of = |bright: u64, variance: Variance| {
            let (percent, (least, most)) = (variance.storm_system_percent() as f64, variance.usual_minutes());
            // (One system is never followed by another.)
            (100 - bright.min(99)) as f64 * percent / (100.0 + percent) / (least + most) as f64
        };
        of(self.fair_share + self.light_share, self.variance) / of(45, Variance::High)
    }

    /// The settings in words (see [`Engine::settings`]).
    fn words(&self) -> String {
        let Tuning { variance, mix, fair_share, light_share, spell_min: (least, most), long, fades: _, mixes, seasons, fast } = self;
        // (With the times of the fades and the weathers, and with the odds, which a new version may change.)
        let (short, long_one) = variance.usual_minutes();
        let seasons = seasons.map_or("off".into(), |(days, first)| format!("{days} {}", first.name()));
        format!(
            "{} {short} {long_one} {} {} {fair_share} {light_share} {least} {most} {}{}{mixes} {} {} {seasons}",
            variance.name(),
            mix.hurricanes as u8,
            mix.sunny.name(),
            long.name(),
            self.fade_words(),
            *fast as u8,
            flow::ODDS
        )
    }

    /// Those that the fades go by, as part of [`Tuning::words`].
    fn fade_words(&self) -> String {
        let (quickest, usual) = self.blend_ms();
        format!(" {} {quickest} {usual} ", self.fades.name())
    }

    /// Weather minutes a spell lasts: anything from the minimum to the maximum, the shorter end
    /// likelier (about 73 real minutes on average with 20 to 180).
    pub fn spell_minutes(&self, rng: &mut Rng) -> u64 {
        let (lo, hi) = self.spell_range();
        // The smaller of two draws: skewed short, the long end still reachable.
        let a = rng.between(lo, hi);
        let b = rng.between(lo, hi);
        a.min(b)
    }

    /// The least and most [`Tuning::spell_minutes`] gives.
    fn spell_range(&self) -> (u64, u64) {
        let lo = self.spell_min.0.max(60);
        (lo, self.spell_min.1.max(lo))
    }

    /// The odds that the next spell is a long one, with an in-game day of `day_min` weather minutes:
    /// what puts [`LongSpells::days_apart`] days of other spells between two.
    fn long_odds(&self, day_min: i64) -> f64 {
        let (lo, hi) = self.spell_range();
        let usual = lo as f64 + (hi - lo) as f64 / 3.0; // of the smaller of two draws
        self.long.days_apart().map_or(0.0, |days| (usual / (days * day_min as f64)).min(1.0))
    }

    /// Weather minutes one weather lasts inside a spell.
    pub fn weather_minutes(&self, k: Kind, spell: SpellKind, rng: &mut Rng) -> u64 {
        let (lo, hi) = self.variance.usual_minutes();
        match (spell, k.is_fair()) {
            // Settled: the open sky stays, and what drifts through it is soon gone.
            (SpellKind::Fair | SpellKind::LongSunny, true) => return rng.between(hi, hi * 5 / 2),
            // A sunny break is a short one, and so is one in a long rain.
            (SpellKind::Fair | SpellKind::LongSunny, false) | (SpellKind::Mixed, true) => return rng.between(lo, (lo + hi) / 2),
            (SpellKind::LongRainy, _) if !k.is_wet() => return rng.between(lo, (lo + hi) / 2),
            _ => {}
        }
        let long_pct = match (spell, is_stormy_stretch(k)) {
            (SpellKind::StormSystem, true) => 15,
            (_, true) => 8,
            _ => 5,
        };
        if rng.chance(long_pct) {
            rng.between(24 * 60, 48 * 60) // a long one: 48 to 96 real minutes
        } else if rng.chance(25) {
            rng.between(hi, 24 * 60) // a longer one
        } else {
            rng.between(lo, hi)
        }
    }
}

/// Who holds the game's weather now.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Holder {
    /// Nothing: the game's own cycle runs.
    Nobody,
    /// The weather this engine held.
    Us,
    /// Another weather (a mission's, or one the save brought back).
    Other,
    /// Can't be told.
    Unknown,
}

/// The game's mission flag (`SET_MISSION_FLAG`), which missions set while they run, also the
/// ones without the story mission controller. Only scripts clear it, so it counts once it has
/// been seen off this session, and not for longer than [`MissionFlag::STUCK_MS`] on end.
#[derive(Clone, Copy, Debug, Default)]
pub struct MissionFlag {
    seen_off: bool,
    on_since: Option<u64>,
    /// On for too long: taken as left on by a script.
    pub stuck: bool,
}

/// Who holds the weather, from the game's held type index (`persisting`: `None` unreadable, -1
/// none), the index of the weather the engine holds, and the one it last let go of. Letting go
/// with the game's command, the game may keep that hold while it blends back to its cycle: it is
/// nobody's then, not another script's.
pub fn holder_of(persisting: Option<i32>, held: Option<i32>, released: Option<i32>) -> Holder {
    match persisting {
        None => Holder::Unknown,
        Some(p) if p < 0 => Holder::Nobody,
        Some(p) if Some(p) == held => Holder::Us,
        Some(p) if Some(p) == released => Holder::Nobody,
        Some(_) => Holder::Other,
    }
}

/// What says that a mission runs.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Mission {
    #[default]
    No,
    /// Only the story mission controller script is loaded. In free roam the game has it loaded too.
    Maybe,
    /// The game's mission flag is on.
    Yes,
}

/// Whether a running mission has the weather. A mission that leaves the weather alone (a side
/// job) doesn't stop the spells; one that sets its own weather, or clears the engine's, keeps the
/// weather until it ends. Where it may be no mission at all, it has the weather for as long as
/// something holds one, and a little after: until the game's clock runs as it does in free roam. Missions
/// hold it or slow it down, also in the part after their flag has gone off, and set the weather again and
/// again. Our hold being gone is no sign of one by itself (a loaded save clears it too), but it is where the
/// clock stands still.
#[derive(Clone, Copy, Debug, Default)]
pub struct MissionWeather {
    took: bool,
    /// The flag was on in a mission before: where it is off, there likely is none.
    flagged: bool,
    /// Since when (ms, and [`GameClock::ran`]) it is only maybe one with this weather held (the game's index,
    /// -1 none).
    since: Option<(i32, u64, i64)>,
    /// The weather held now was left behind (its index): it is no mission's.
    left: Option<i32>,
}

/// What the game's clock does, as far as it tells a mission.
#[derive(Clone, Copy, Debug, Default)]
pub struct GameClock {
    /// In-game minutes it has run by itself so far: not those that it was set on by.
    pub ran: i64,
    /// It stands still.
    pub stands: bool,
}

impl MissionWeather {
    /// Maybe a mission, and nothing holds a weather, or the flag has told a mission before: after this
    /// long it hasn't the weather (any more), if the game's clock has run for `FREE_MIN` in-game minutes.
    pub const FREE_MS: u64 = 60_000;
    pub const FREE_MIN: i64 = 5;
    /// Maybe a mission, a weather is held, and the flag hasn't told one yet: taken as left behind after
    /// this long. After as long a clock that still doesn't run says nothing either.
    pub const LEFT_MS: u64 = 20 * 60_000;

    /// `holder`: who holds the weather now, and `held`, which one (the game's index, -1 none); `ours`:
    /// whether the engine holds one ([`Engine::holding`]).
    /// `true`: the mission has the weather (the engine steps aside).
    pub fn update(&mut self, mission: Mission, (holder, held): (Holder, i32), ours: bool, clock: GameClock, now_ms: u64) -> bool {
        self.flagged |= mission == Mission::Yes;
        let over = |left| MissionWeather { flagged: self.flagged, left, ..MissionWeather::default() };
        if mission == Mission::No {
            *self = over(None);
            return false;
        }
        let held = matches!(holder, Holder::Other | Holder::Unknown).then_some(held);
        self.left = self.left.filter(|_| self.left == held);
        self.took |= match holder {
            Holder::Us => false,
            Holder::Nobody => ours && (mission == Mission::Yes || clock.stands),
            Holder::Other | Holder::Unknown => self.left.is_none() || mission == Mission::Yes,
        };
        if !self.took || mission == Mission::Yes {
            self.since = None;
            return self.took;
        }
        let which = held.unwrap_or(-1);
        let (_, since, ran) = *self.since.insert(self.since.filter(|s| s.0 == which && s.1 <= now_ms).unwrap_or((which, now_ms, clock.ran)));
        let free = (held.is_none() || self.flagged) && now_ms - since >= Self::FREE_MS && clock.ran - ran >= Self::FREE_MIN;
        if free || now_ms - since >= Self::LEFT_MS {
            *self = over(held);
        }
        self.took
    }
}

impl MissionFlag {
    /// An hour of game time.
    pub const STUCK_MS: u64 = 60 * 60_000;

    /// `on`: the flag now (`None`: it can't be read). `true`: a mission is running.
    pub fn update(&mut self, on: Option<bool>, now_ms: u64) -> bool {
        match on {
            None => false,
            Some(false) => {
                self.seen_off = true;
                self.on_since = None;
                self.stuck = false;
                false
            }
            Some(true) if !self.seen_off => false,
            Some(true) => {
                let since = *self.on_since.get_or_insert(now_ms);
                self.stuck = now_ms.saturating_sub(since) >= Self::STUCK_MS;
                !self.stuck
            }
        }
    }
}

/// One look at the game, each tick.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Look {
    /// Real ms (the game timer: stops while the game is paused). Times blends.
    pub now_ms: u64,
    /// The weather clock (weather minutes; it goes back only with a save loaded). Times spells and weathers.
    pub clock_min: i64,
    /// A story mission runs: the mission owns the weather.
    pub busy: bool,
    /// The screen is loading, faded out or switching characters: wait without changing anything.
    pub quiet: bool,
    /// The weather the game shows: from, to, how far (0 to 1).
    pub from: u32,
    pub to: u32,
    pub blend: f32,
    pub holder: Holder,
    pub hour: u32,
}

impl Look {
    /// The weather mostly shown.
    pub fn shown(&self) -> u32 {
        shown(self.sky())
    }

    /// All of it.
    pub fn sky(&self) -> Sky {
        (self.from, self.to, self.blend)
    }
}

/// What to do now.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Act {
    Nothing,
    /// A blend from `from` to `to` over `len_ms`, `t` of the way (0 when it starts). `with`: to a mix
    /// of `to` with this one, which has this share (0 to 1).
    Step { from: u32, to: Weather, with: Option<(Weather, f32)>, t: f32, len_ms: u64 },
    /// The blend reached `to`: hold it.
    Hold(Weather),
    /// The mix of `main` with `with`, now with this share of it. `began`: it is up just now, after a
    /// blend to it or at once.
    Mix { main: Weather, with: Weather, share: f32, began: bool },
    /// Let go: the mission's weather (or the game's own, with the mod off) again.
    Release,
}

/// A blend the engine drives.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Blend {
    pub from: u32,
    pub to: Weather,
    /// To a mix with this one, and its share then.
    pub with: Option<(Weather, f32)>,
    pub start_ms: u64,
    pub len_ms: u64,
    /// So far was it at this time (real ms), and the rest takes so long from then on.
    timed: (f32, u64, u64),
    /// Where the plan has it, if it is from there.
    due: Option<Due>,
    /// What the game showed when it began (from, to), and the way there from that sky.
    pub over: (u32, u32),
    pub route: Route,
    /// The one out of a mission's weather ([`Engine::after_mission`]).
    pub after_mission: bool,
    /// The game has been seen on its way to `to` (see [`Engine::watch_blend`]).
    pub seen: bool,
    /// The step given to the game last and when, and how long the game hasn't shown them as given.
    given: Sky,
    at_ms: u64,
    astray_ms: u64,
}

/// A change as planned: on the weather clock, so at the same time of day whatever the speed of the
/// game's clock.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Due {
    from_min: i64,
    /// How long it takes there ([`Planned::fade_ms`]), and of that a weather minute.
    len_ms: u64,
    minute_ms: u64,
    /// The least and most real ms all of it may take.
    least_ms: u64,
    most_ms: u64,
    /// The weather minute at which it was last fitted to the clock's speed.
    fitted: i64,
}

impl Due {
    /// How much of it is left at a minute of the weather clock.
    fn left_ms(&self, min: i64) -> u64 {
        (self.len_ms as i64 - (min - self.from_min) * self.minute_ms as i64).max(0) as u64
    }

    /// The minute of the weather clock by which it is `t` (0 to 1) of the way.
    fn min_at(&self, t: f32) -> i64 {
        self.from_min + ((self.len_ms as f64 * t as f64) as u64).div_ceil(self.minute_ms) as i64
    }
}

impl Blend {
    /// A blend from now on, over what the game shows.
    fn new(l: &Look, from: u32, to: Weather, with: Option<(Weather, f32)>, len_ms: u64) -> Blend {
        let route = way(l.sky(), from, to, with);
        let (over, given) = ((l.from, l.to), route.at(0.0));
        let (start_ms, timed) = (l.now_ms, (0.0, l.now_ms, len_ms));
        Blend { from, to, with, start_ms, len_ms, timed, due: None, over, route, after_mission: false, seen: false, given, at_ms: start_ms, astray_ms: 0 }
    }

    /// How far it is (0 to 1).
    fn t(&self, now_ms: u64) -> f32 {
        let (t, since, rest_ms) = self.timed;
        (t + (1.0 - t) * (now_ms.saturating_sub(since) as f32 / rest_ms as f32)).clamp(0.0, 1.0)
    }

    /// When it is `t` of the way (real ms).
    fn ms_at(&self, t: f32) -> u64 {
        let (was, since, rest_ms) = self.timed;
        since + (rest_ms as f64 * ((t - was) as f64 / (1.0 - was) as f64).max(0.0)) as u64
    }

    /// When it is done.
    fn end_ms(&self) -> u64 {
        self.timed.1 + self.timed.2
    }

    /// Goes on at the speed that has it done when the plan does, with weather minutes lasting
    /// `minute_ms` now. It goes on from where it is, neither rushed nor drawn out for it.
    fn keep_time(&mut self, l: &Look, minute_ms: u64) {
        let t = self.t(l.now_ms);
        let Some(due) = self.due.as_mut().filter(|due| due.fitted != l.clock_min && t < 1.0) else { return };
        due.fitted = l.clock_min;
        let left_ms = due.left_ms(l.clock_min);
        let rest = |ms: u64| ((ms as f64 * (1.0 - t) as f64) as u64).max(1);
        self.timed = (t, l.now_ms, (left_ms * minute_ms / due.minute_ms).clamp(rest(due.least_ms), rest(due.most_ms)));
    }

    fn step(&mut self, now_ms: u64) -> Act {
        (self.given, self.at_ms) = (self.route.at(self.t(now_ms)), now_ms);
        Act::Step { from: self.from, to: self.to, with: self.with, t: self.t(now_ms), len_ms: self.len_ms }
    }
}

/// The way from a sky by `from` to a weather, or a mix.
fn way(sky: Sky, from: u32, to: Weather, with: Option<(Weather, f32)>) -> Route {
    Route::new(sky, from, Goal { main: to.hash, with: with.map(|(w, share)| (w.hash, share)) })
}

/// What the weather shown is part of ([`Engine::part_of`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PartOf {
    /// A change under way, or a weather that isn't the mod's.
    Unknown,
    Itself,
    MixWith(u32),
}

/// A mix that is up.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Mixing {
    pub main: Weather,
    pub with: Weather,
    /// The share of `with` as given to the game last (0 to 1), and when.
    pub share: f32,
    at_ms: u64,
    /// When it came up, and how long the game hasn't shown it as given by now.
    since_ms: u64,
    astray_ms: u64,
    /// The game has been seen on it.
    seen: bool,
}

impl Mixing {
    /// The sky it gives.
    fn sky(&self) -> Sky {
        (self.main.hash, self.with.hash, self.share)
    }

    /// Moves its share on towards `target`, smoothly: the weather clock goes in steps of a few
    /// seconds, and after a dark screen or a restart the share it should have is another.
    fn move_to(&mut self, target: f32, now_ms: u64) {
        let ms = now_ms.saturating_sub(std::mem::replace(&mut self.at_ms, now_ms)).min(MIX_CATCHES_UP_MS) as f32;
        let most = MIX_MOVES_A_SECOND * ms / 1_000.0;
        self.share += ((target - self.share) * ms / MIX_CATCHES_UP_MS as f32).clamp(-most, most);
    }
}

/// A spell and when it ends.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Spell {
    pub kind: SpellKind,
    pub start_min: i64,
    pub end_min: i64,
}

/// A weather of the plan: all that was drawn for it. Times are on the weather clock.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Planned {
    pub spell: Spell,
    pub weather: Weather,
    /// It is a mix with this one.
    pub partner: Option<Partner>,
    /// When the change to it starts, and when the one after it does.
    pub start_min: i64,
    pub end_min: i64,
    /// How long the change to it takes, in ms of the weather clock at its usual speed. So that is a
    /// fixed part of the game's day too, and real ms only while the clock runs at that speed.
    pub fade_ms: u64,
}

/// A weather drawn for the plan, but for its times ([`Engine::put`]).
#[derive(Clone, Copy, Debug)]
struct Drawn {
    weather: Weather,
    partner: Option<Partner>,
    /// How long it lasts, in percent of the usual: shorter if it was there before.
    lasts: u64,
    /// The partner's share grows (or shrinks, below 0) while it lasts: the more, the more surely.
    grows: i32,
    /// The change to it is a slow one.
    slow: bool,
    /// A short one, on the way back to the plan.
    passing: bool,
}

impl From<Weather> for Drawn {
    fn from(weather: Weather) -> Drawn {
        Drawn { weather, partner: None, lasts: 100, grows: 0, slow: false, passing: false }
    }
}

/// When a weather is drawn for: the weather clock, and the hour of the day it is then.
#[derive(Clone, Copy, Debug)]
struct At {
    min: i64,
    hour: u32,
}

/// The same in a spell, with what can come in it then ([`Engine::here`]).
#[derive(Clone, Copy, Debug)]
struct Here {
    min: i64,
    hour: u32,
    /// What is let in: by the settings, the time of the year and what is special about the day.
    mix: Mix,
    air: Air,
    /// How often storms come straight out of the sun, against the usual.
    sudden: f64,
}

/// What a weather comes after.
#[derive(Clone, Copy, Debug)]
enum After {
    /// One of the plan's, that was to last until then: the one planned to follow it does.
    Ours(i64),
    /// A sky that something else left. With `dry`, rain has to wait.
    Theirs { dry: bool },
}

/// How a weather is drawn.
#[derive(Clone, Copy, Debug)]
enum Draw {
    /// Now and then it is a surprise.
    Any,
    /// Only what develops out of the sky before, as something else left that; if one can, one that leads to this
    /// weather, back to the plan.
    Orderly(Option<Kind>),
}

/// When a change starts that was planned for `min`: then, where the weather clock is only just past it
/// (it goes on by an in-game minute at a time).
fn on_time(min: i64, now: i64) -> i64 {
    if (0..=ONE_LOOK_MIN).contains(&(now - min)) { min } else { now }
}

/// Fog, and the early morning mist of a fair spell: the sun burns them off ([`fog_burns`]).
fn burns_off(k: Kind, spell: SpellKind) -> bool {
    k == Kind::Fog || (k == Kind::Misty && spell == SpellKind::Fair)
}

/// As [`burns_off`], also as part of a mix.
fn any_burns_off(k: Kind, partner: Option<Partner>, spell: SpellKind) -> bool {
    burns_off(k, spell) || partner.is_some_and(|p| burns_off(p.weather.kind, spell))
}

/// [`fog_burns`], but for the days on which it doesn't ([`flow::fog_lasts`]).
fn sun_burns(at: At) -> bool {
    fog_burns(at.hour) && !flow::fog_lasts(at.min)
}

/// When the stretch of rain and storms began that `k`, coming at `min`, is part of; `since` is what
/// it was before.
fn stormy_since(since: Option<i64>, k: Kind, min: i64) -> Option<i64> {
    is_stormy_stretch(k).then(|| since.unwrap_or(min))
}

/// `spell`, begun by `min`: where its first weather comes sooner than planned, so does the spell,
/// for all of its weathers in `rest`.
fn starting_by(spell: Spell, min: i64, rest: &mut VecDeque<Planned>) -> Spell {
    let early = Spell { start_min: spell.start_min.min(min), ..spell };
    for p in rest.iter_mut().take_while(|p| p.spell.start_min == spell.start_min) {
        p.spell.start_min = early.start_min;
    }
    early
}

/// A stretch of rain and storms has run as long as it may (or close): the next weather is calmer.
fn too_stormy(since: Option<i64>, min: i64) -> bool {
    since.is_some_and(|since| min - since >= flow::longest_rain(since) - MIN_TAIL_MIN)
}

/// Why the engine is not changing the weather.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Idle {
    Running,
    /// A mission owns the weather.
    Busy,
    /// Waiting a moment after one ended.
    Settling,
    /// Switched off (the development key).
    Off,
}

/// A weather to come, from this minute of the weather clock on: its hash, or `None` while the sky
/// is not the mod's yet (just after a mission).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Coming {
    pub from_min: i64,
    /// The stronger one of a mix: the phone's app and the game's own state tell only that.
    pub weather: Option<u32>,
    /// The other one of a mix, and its share in percent (on average, until the next one of these).
    pub mix: Option<(u32, u8)>,
    /// The spell it is from ([`Engine::spell_kind`]).
    pub spell: Option<SpellKind>,
}

/// Weather minutes per real minute of play: a weather "hour" is two real minutes.
pub const WEATHER_MINUTES_PER_REAL_MINUTE: u64 = 30;
/// An in-game day of the usual length (5 real seconds a minute), in weather minutes.
const USUAL_DAY_MIN: i64 = 3_600;
/// The shortest and longest in-game day long spells go by, in weather minutes (48 real minutes to 4
/// hours): with a clock slowed down to real time, two days of rain would be two days of play.
const LONG_SPELL_DAY: (i64, i64) = (1_440, 7_200);
/// The most real minutes of play the settings let a spell last, and in weather minutes (long spells are
/// shorter): a saved number beyond that can't be right.
pub const MOST_SPELL_MINUTES: u64 = 600;
const LONGEST_SPELL_MIN: i64 = (MOST_SPELL_MINUTES * WEATHER_MINUTES_PER_REAL_MINUTE) as i64;
/// The longest one stretch of rain and storms lasts, but for a few ([`flow::longest_rain`]), in weather minutes (192
/// real minutes, with the clock at its usual speed).
pub const MAX_STORMY_MIN: i64 = 96 * 60;
/// A weather that would end this close to its spell's end runs to the end instead (weather minutes).
pub const MIN_TAIL_MIN: i64 = 120;
/// The most weathers planned at once. A day of the game's has 5 to 25.
pub const MOST_PLANNED: usize = 300;

/// The days of the game's whose plan is sure: today and tomorrow.
pub const SURE_DAYS: i64 = 2;
/// The days behind them, whose plan may still change.
pub const DRAFT_DAYS: i64 = 6;
/// How likely it is, in percent, that a midnight changes a day of the draft: the first one, which is sure
/// from then on, the second and so on. What changes a day changes those behind it as well, because each
/// weather comes out of the one before it. So 90% of the days after tomorrow stay as they are planned, and
/// then day by day 74%, 55%, 36%, 21% and, a week on, 10%. That is at the usual [`Unrest`].
const REDRAWN: [u64; DRAFT_DAYS as usize] = [10, 18, 26, 34, 42, 50];
/// The odds of [`Unrest`] are parts of this.
const ALL_ODDS: u64 = 100_000;
/// How many days it goes towards the same: at least and at most.
const PERIOD_DAYS: (u64, u64) = (4, 12);
/// The most it goes up or down by itself from one day to the next.
const WAVERS: u64 = 60;

/// How well the days ahead can be told just now. There are steady periods, in which the draft hardly ever
/// changes, and restless ones, in which it does at nearly every midnight, with all there is between them: no
/// two periods are as steady or as long, and one goes over into the next within days. It is drawn without a
/// look at the weather, so it makes none likelier or rarer.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Unrest {
    /// 0 (steady) to [`Unrest::MOST`]. Halfway is the usual one.
    pub now: u64,
    /// Where it is going, half of the way a day, and for how many days more. (The time of the year moves that.)
    pub to: u64,
    pub days: u64,
}

impl Unrest {
    pub const MOST: u64 = 1_000;

    /// Somewhere in a period.
    fn new(mut rng: Rng) -> Unrest {
        let mut u = Unrest { now: Unrest::MOST / 2, to: 0, days: 0 };
        (0..5 * PERIOD_DAYS.1).for_each(|_| u.next_day(&mut rng, 0.0));
        u
    }

    /// As a state file has it. `None` if it can't be.
    pub fn read(now: u64, to: u64, days: u64) -> Option<Unrest> {
        (now.max(to) <= Unrest::MOST && days < PERIOD_DAYS.1).then_some(Unrest { now, to, days })
    }

    /// `by`: how much more unsettled the time of the year is than others ([`Climate::unrest`]). Any period can
    /// come in any season, some are likelier.
    fn next_day(&mut self, rng: &mut Rng, by: f64) {
        if self.days == 0 {
            (self.to, self.days) = (rng.below(Unrest::MOST + 1), rng.between(PERIOD_DAYS.0, PERIOD_DAYS.1));
        }
        self.days -= 1;
        let most = Unrest::MOST as f64;
        let to = if by == 0.0 { self.to } else { ((self.to as f64 / most).powf((-by).exp()) * most).round() as u64 };
        self.now = ((self.now + to) / 2 + rng.below(2 * WAVERS + 1)).saturating_sub(WAVERS).min(Unrest::MOST);
    }

    /// How likely a midnight changes each day of the draft, in parts of [`ALL_ODDS`]: the odds of [`REDRAWN`]
    /// times 0.05 (steady) to 1.95. So the days further on are less sure in any period.
    fn odds(self) -> [u64; DRAFT_DAYS as usize] {
        let of_most = self.curve();
        REDRAWN.map(|percent| percent * (50 + of_most * 19 / 10))
    }

    /// How unsettled the days are, 0 to [`Unrest::MOST`].
    fn curve(self) -> u64 {
        // (Slow to leave either end: about a quarter of the time each, it is much steadier or much less so.)
        self.now * self.now * (3 * Unrest::MOST - 2 * self.now) / Unrest::MOST.pow(2)
    }

    /// The same, 0 to 1.
    fn of_most(self) -> f64 {
        self.curve() as f64 / Unrest::MOST as f64
    }

    /// How often a midnight changes something of the draft just now (percent).
    pub fn percent(self) -> u64 {
        self.odds()[DRAFT_DAYS as usize - 1] * 100 / ALL_ODDS
    }
}

/// How long the change to a storm takes that comes straight out of the sun in one go (real ms).
const OUT_OF_THE_SUN_MS: (u64, u64) = (8 * 60_000, 20 * 60_000);
/// A mix is told by its share every so many weather minutes ([`told`]): the quickest it wanders is up
/// and down again in 240.
const TOLD_EVERY_MIN: i64 = 10;
/// Percent of the varied fades that are slow ones.
const SLOW_FADES: u64 = 20;
/// The share of a mix that is up moves at most this much a second, and gets to where it should be in
/// about this long (real ms).
const MIX_MOVES_A_SECOND: f32 = 0.01;
const MIX_CATCHES_UP_MS: u64 = 4_000;
/// The game shows a mix, or a step of a change, as given when its share is this close.
const MIX_FOLLOWED: f32 = 0.05;
/// A game that strays from a mix or a slow change for this long (real ms) doesn't hold it. Nor does one
/// in which mixes are broken off so many times in a row, none of them up for that long: what breaks off
/// one that was is something else, a script mostly, and would break off any weather.
const MIX_ASTRAY_MS: u64 = 10_000;
const MIX_BREAKS: u32 = 3;

/// A forced weather blends in over this long (real ms).
pub const FORCED_BLEND_MS: u64 = 15_000;

/// After a mission, this long (real ms) before the engine takes the weather again.
pub const SETTLE_MS: u64 = 20_000;
/// After time was skipped in plain sight, the weather of then blends in over this long (real ms).
pub const SKIP_BLEND_MS: u64 = 15_000;
/// A blend that is done waits at most this long (real ms) for a timed change of something else's.
pub const MOST_WAIT_MS: u64 = 5 * 60_000;
/// The weather clock goes on by this much from one look to the next: a few in-game minutes at most.
const ONE_LOOK_MIN: i64 = 10;
/// A clock this far behind the last look: a save was loaded (or the clock was set back).
pub const CLOCK_BACK_MIN: i64 = 30;

/// The weather engine. It plans the weather ahead ([`Engine::plan`]) and then follows the plan, so
/// what the phone was told is what comes. Whatever holds it up (a mission, a dark screen, a load)
/// it goes back to the plan afterwards.
#[derive(Clone, Debug)]
pub struct Engine {
    pub tuning: Tuning,
    pub rng: Rng,
    pub available: Vec<Kind>,
    /// The versions that come beside the general ones, seasonal and others, in any season (none: only the
    /// general ones).
    pub seasonal: Vec<Weather>,
    /// The kinds that come in their seasonal versions alone.
    pub seasonal_only: Vec<Kind>,
    /// All that the game has, the general versions first, also what the settings leave out: what is sure
    /// comes nevertheless.
    pub in_game: Vec<Weather>,
    /// The time of day at each minute of the weather clock, and how much play there is in it: what is
    /// drawn lasts minutes of play, by what is known of the clock's speed then.
    pub hours: Hours,
    /// Real ms a weather minute lasts just now, for the changes under way (not known: by `hours`).
    pub minute_ms: Option<u64>,
    /// How long a day of the game's is, in weather minutes of play: long spells last by it.
    pub day_min: i64,
    pub on: bool,
    pub idle: Idle,
    pub spell: Option<Spell>,
    /// The spell's weather (with a partner, a mix), when (weather clock) it changes, and how long the
    /// change to it takes.
    pub current: Option<Weather>,
    pub partner: Option<Partner>,
    pub current_end_min: i64,
    /// When the change to it was planned, and how long that takes ([`Planned::fade_ms`]).
    start_min: i64,
    fade_ms: u64,
    /// The weathers after it, in order. They follow on from each other, but for the first after a
    /// change that wasn't planned: [`Engine::plan`] mends that.
    pub planned: VecDeque<Planned>,
    /// The minute of the weather clock up to which the plan is sure ([`Engine::plan_days`]); `None`: not
    /// planned by days yet.
    pub sure_min: Option<i64>,
    /// What the last midnight drew anew: from this minute on.
    pub redrawn: Option<i64>,
    /// How likely the midnights are to do that.
    pub unrest: Unrest,
    /// Where the seasons are, on the weather clock, and the season of the chapter that the story has reached.
    /// (It goes on while the settings have none.)
    pub cycle: Option<Cycle>,
    pub chapter: Option<season::Season>,
    /// The chapter's season that the seasons were begun with, as long as it may turn out to be another one
    /// ([`Engine::chapter_is`]).
    pub begun_by: Option<season::Season>,
    /// How often the draft behind that was drawn, or some of it: it goes up by one each time.
    pub drafts: u32,
    /// How often that was for other settings, and not at a midnight.
    pub retuned: u32,
    /// The weather it holds now (after a blend finished).
    pub held: Option<Weather>,
    /// The mix of that weather that is up instead of it alone.
    pub mixing: Option<Mixing>,
    pub blend: Option<Blend>,
    settle_until: Option<u64>,
    last_clock: Option<i64>,
    /// When the current stretch of rain and storms began (weather clock).
    stormy_since: Option<i64>,
    pub changes: u32,
    pub spells: u32,
    /// Blends of ours that something else broke off (a menu or a script changed the weather).
    pub blends_broken: u32,
    /// Mixes that were up and that something else broke off.
    pub mixes_broken: u32,
    /// The game doesn't hold mixes (or something keeps breaking them off): none come any more.
    pub mixes_given_up: bool,
    /// Mixes broken off in a row as soon as they were up, and whether one was just now, outside a mission
    /// as far as is known.
    mix_breaks: u32,
    mix_broken: bool,
    /// Something else has a timed change of the weather running (a mission's script): holding ours
    /// would end it, so a blend that is done waits for it (see [`Engine::is_done`]). It lies over all that
    /// the engine shows, so none begins under it either: at its end the sky would drop to ours at once.
    pub others_change: bool,
    /// The sky after a mission is the mission's own, not one the game has jumped to from it
    /// ([`crate::left_sky`]): the change from it is one like any other, and no slow one.
    pub theirs_left: bool,
    /// Since when (real ms) the engine waits for that one to take the weather.
    waits_since: Option<u64>,
    /// One weather held all the time instead of spells (the `force` setting), or a mix.
    pub forced: Option<Weather>,
    pub forced_partner: Option<Partner>,
    /// The next take-over is at once, not blended (the game just started, or a load ended).
    snap: bool,
    /// A mission had the weather, and the engine has not taken it again since.
    after_mission: bool,
}

/// What carries the weather over a restart of the game (with the weather clock it was on).
#[derive(Clone, Debug, PartialEq)]
pub struct Saved {
    pub spell: Option<Spell>,
    pub current: Option<Weather>,
    pub partner: Option<Partner>,
    pub current_end_min: i64,
    pub stormy_since: Option<i64>,
    pub rng: u64,
    pub planned: Vec<Planned>,
    /// Up to when that is sure ([`Engine::sure_min`]). Versions up to 1.1.0 planned a day, all of it sure.
    pub sure_min: Option<i64>,
    /// Versions up to 1.1.0 had none.
    pub unrest: Option<Unrest>,
    pub cycle: Option<Cycle>,
    /// The settings then ([`Engine::settings`]). The plan can be older than those.
    pub settings: String,
}

impl Engine {
    pub fn new(tuning: Tuning, seed: u64, available: Vec<Kind>) -> Self {
        Engine {
            tuning,
            rng: Rng::new(seed),
            in_game: available.iter().map(|&k| k.into()).collect(),
            available,
            seasonal: Vec::new(),
            seasonal_only: Vec::new(),
            hours: Hours::default(),
            minute_ms: None,
            day_min: USUAL_DAY_MIN,
            on: true,
            idle: Idle::Running,
            spell: None,
            current: None,
            partner: None,
            current_end_min: 0,
            start_min: 0,
            fade_ms: 0,
            planned: VecDeque::new(),
            sure_min: None,
            redrawn: None,
            unrest: Unrest::new(Rng::new(!seed)),
            cycle: None,
            chapter: None,
            begun_by: None,
            drafts: 0,
            retuned: 0,
            held: None,
            mixing: None,
            blend: None,
            settle_until: None,
            last_clock: None,
            stormy_since: None,
            changes: 0,
            spells: 0,
            blends_broken: 0,
            mixes_broken: 0,
            mixes_given_up: false,
            mix_breaks: 0,
            mix_broken: false,
            others_change: false,
            theirs_left: false,
            waits_since: None,
            forced: None,
            forced_partner: None,
            snap: false,
            after_mission: false,
        }
    }

    /// The next take-over of the weather is at once (the game just started).
    pub fn snap_next(&mut self) {
        self.snap = true;
    }

    /// It isn't after all: the sky there is has been seen for a while, and the weather comes out of that one.
    pub fn comes_late(&mut self) {
        self.snap = false;
    }

    /// Whether it is: the game just started, or the screen was dark.
    pub fn comes_in(&self) -> bool {
        self.snap
    }

    /// Where the weather is, to carry on after a restart.
    pub fn saved(&self) -> Saved {
        Saved {
            spell: self.spell,
            current: self.current,
            partner: self.partner,
            current_end_min: self.current_end_min,
            stormy_since: self.stormy_since,
            rng: self.rng.state(),
            planned: self.planned.iter().copied().collect(),
            sure_min: self.sure_min,
            unrest: Some(self.unrest),
            cycle: self.cycle,
            settings: self.settings(),
        }
    }

    /// The settings in words, to tell whether they have changed since the weather was saved.
    pub fn settings(&self) -> String {
        format!("{} {}", self.tuning.words(), !self.seasonal.is_empty() as u8)
    }

    /// Whether the settings let there be spells of `kind`.
    fn lets(&self, kind: SpellKind) -> bool {
        let Tuning { fair_share, light_share, long, .. } = self.tuning;
        let bright = fair_share + light_share;
        !(kind.is_long() && long == LongSpells::Off)
            && match kind {
                SpellKind::Fair => fair_share > 0,
                SpellKind::Light => light_share > 0,
                SpellKind::LongSunny => bright > 0,
                _ => bright < 100,
            }
    }

    /// The versions of `k` that come: the general one and the seasonal ones. (Showers under an open sky have no
    /// general one, spring's stands in for it. With seasons that one is for winter and spring alone, so those of
    /// the seasons come always, but no other sorts of them.)
    fn versions(&self, k: Kind) -> impl Iterator<Item = Weather> {
        let general = Some(Weather::from(k)).filter(|_| !self.seasonal_only.contains(&k));
        let lacks = self.tuning.seasons.is_some() && general.is_some_and(|w| w.season().is_some());
        let others = if lacks { &self.in_game } else { &self.seasonal };
        let comes = move |w: Weather| !lacks || w.sort().is_none() || self.seasonal.contains(&w);
        general.into_iter().chain(others.iter().copied().filter(move |&w| w.kind == k && Some(w) != general && comes(w)))
    }

    /// A saved weather as the game has it: in another version if it lacks this one, `None` if it has none.
    fn as_there(&self, w: Weather) -> Option<Weather> {
        let there = |is: &dyn Fn(&Weather) -> bool| self.in_game.iter().copied().find(|v| is(v));
        there(&|v| *v == w).or_else(|| there(&|v| v.kind == w.kind))
    }

    /// The saved partner of `main`, if the game has it.
    fn partner_there(&self, partner: Option<Partner>, main: Weather) -> Option<Partner> {
        let p = partner?;
        self.as_there(p.weather).filter(|&w| w != main).map(|weather| Partner { weather, ..p })
    }

    /// The saved length of a fade to a weather there from `from` to `end`; another one is drawn if the
    /// settings have none that long or that short.
    fn fade_now(&mut self, fade_ms: u64, from: i64, end: i64) -> u64 {
        let (left_min, play_ms) = (self.hours.play_min(from, end), self.hours.play_ms(from, fade_ms));
        let shortest = self.tuning.fade_within(self.tuning.blend_ms().0, left_min);
        // (To the nearest second: it was converted there and back.)
        if (shortest.saturating_sub(1_000)..=self.tuning.slowest_ms() + 1_000).contains(&play_ms) {
            self.fade_cut(fade_ms, from, end)
        } else {
            let play_ms = self.tuning.fade_ms(left_min, &mut self.rng);
            self.hours.clock_ms(from, play_ms)
        }
    }

    /// A planned fade to a weather that is there from `from` to `end` after all: shorter if need be.
    fn fade_cut(&self, fade_ms: u64, from: i64, end: i64) -> u64 {
        let play_ms = self.hours.play_ms(from, fade_ms);
        let within = self.tuning.fade_within(play_ms, self.hours.play_min(from, end));
        if within < play_ms { self.hours.clock_ms(from, within) } else { fade_ms }
    }

    /// Carries on from `s` (saved on the same weather clock, now at `clock_min`), with the plan as it
    /// was. What of it is sure stays with other settings, or another version of the mod, also what they turn
    /// off: those count from the draft on ([`Engine::cut_draft`]). Only what this game lacks doesn't come: the
    /// plan ends there and is drawn on from there, and if it is the weather now, a new spell starts. A spell
    /// that has run out (a long mission held it up) carries on with what the plan has next. `true` if the
    /// weather carries on. The seasons do in any case, and so does how well the days can be told.
    pub fn restore(&mut self, s: Saved, clock_min: i64) -> bool {
        self.rng = Rng::resume(s.rng);
        // (Those go on without the weather, too.)
        self.unrest = s.unrest.unwrap_or(self.unrest);
        self.cycle = s.cycle.or(self.cycle);
        let Some(mut spell) = s.spell else { return false };
        // (No weather: a fair spell saved by a version that left those to the game.)
        let Some(now) = s.current.and_then(|w| self.as_there(w)) else { return false };
        let longest = LONGEST_SPELL_MIN * FASTEST as i64 + MIN_TAIL_MIN;
        // (The plan goes further than that. One that doesn't was changed by hand.)
        let planned_to = s.planned.last().map_or(clock_min, |p| p.end_min);
        let sure_min = s.sure_min.filter(|min| (clock_min + 1..=planned_to).contains(min));
        let mut plan = Vec::new();
        let mut from = s.current_end_min.min(spell.end_min);
        for p in s.planned.into_iter().take(MOST_PLANNED) {
            let too_long = p.end_min.max(p.spell.end_min) > from.saturating_add(longest);
            let Some(weather) = self.as_there(p.weather).filter(|_| p.end_min > from && !too_long) else { break };
            let partner = self.partner_there(p.partner, weather);
            // (Its fade as well, with other settings for those: a weather is told to come for when the sky turns to it.)
            let most_ms = (p.end_min - from) as u64 * self.tuning.minute_ms();
            let fits = from == p.start_min && (1..=most_ms).contains(&p.fade_ms);
            let fade_ms = if fits { p.fade_ms } else { self.fade_now(p.fade_ms, from, p.end_min) };
            plan.push(Planned { weather, partner, start_min: from, fade_ms, ..p });
            from = p.end_min;
        }
        let over = spell.end_min <= clock_min && plan.last().is_none_or(|p| p.end_min <= clock_min);
        if over || spell.start_min > clock_min {
            return false;
        }
        spell.end_min = spell.end_min.min(clock_min + longest);
        self.spell = Some(spell);
        self.current = Some(now);
        self.partner = self.partner_there(s.partner, now);
        self.current_end_min = s.current_end_min.min(spell.end_min);
        self.stormy_since = s.stormy_since.filter(|&t| t <= clock_min).map(|t| t.max(clock_min - flow::LONGEST_RAIN_MIN));
        self.last_clock = Some(clock_min);
        self.planned = plan.into();
        self.sure_min = sure_min;
        self.drafts += 1;
        if s.settings != self.settings() {
            self.cut_draft();
        }
        true
    }

    /// The settings aren't those that the draft was drawn with: it goes, and all that is sure stays (all there
    /// is, of a plan from before there were drafts). A spell that they turn off is over then ([`Engine::next_after`]).
    fn cut_draft(&mut self) {
        let sure = self.sure_min.unwrap_or(i64::MAX);
        self.planned.retain(|p| p.start_min < sure);
        self.drafts += 1;
        self.retuned += 1;
    }

    /// Other settings, while the game runs: as after a restart with them ([`Engine::restore`]). The weather now
    /// and all that is sure stay as they were told, also what the settings turn off.
    pub fn retune(&mut self, tuning: Tuning, seasonal: Vec<Weather>, seasonal_only: Vec<Kind>) {
        // (Others than the weather's: the draft stays as well.)
        if (self.tuning, &self.seasonal, &self.seasonal_only) == (tuning, &seasonal, &seasonal_only) {
            return;
        }
        (self.tuning, self.seasonal, self.seasonal_only) = (tuning, seasonal, seasonal_only);
        self.cut_draft();
    }

    /// All that comes after the weather now is to be drawn anew ([`Engine::plan_days`] does it), what was sure
    /// too, with a new spell.
    pub fn redraw(&mut self) {
        self.planned.clear();
        self.sure_min = None;
        self.spell = self.spell.map(|s| Spell { end_min: self.current_end_min.max(s.start_min), ..s });
    }

    /// Takes over a plan restored from a version up to 1.0.0. The weather clock went by the time each
    /// in-game minute took then: with that in `hours`, everything after `now` comes at the time of day
    /// that version had for it.
    pub fn from_minutes_of_play(&mut self, now: i64) {
        let hours = self.hours;
        let then = |min: i64| if min > now { now + hours.lasting(now, (min - now) as u64) } else { min };
        let mut before = Parts::at(self.current.unwrap_or(Kind::Clouds.into()), self.partner, self.current_end_min);
        self.fade_ms = hours.clock_ms(now, self.fade_ms);
        self.current_end_min = then(self.current_end_min);
        for s in self.spell.iter_mut().chain(self.planned.iter_mut().map(|p| &mut p.spell)) {
            (s.start_min, s.end_min) = (then(s.start_min), then(s.end_min));
        }
        let mut plan = std::mem::take(&mut self.planned);
        for p in &mut plan {
            let way = before.way_to(p);
            let play_ms = p.fade_ms.max(self.tuning.least_ms((p.end_min - p.start_min).max(0) as u64, &way));
            before = Parts::at(p.weather, p.partner, p.end_min);
            (p.start_min, p.end_min) = (then(p.start_min), then(p.end_min));
            // (It is told to come for when the sky turns to it, so that is what has to stay.)
            let turn = way.turns().last().map_or(0.5, |(t, _)| t.max(0.1)) as f64;
            p.fade_ms = (hours.clock_ms(p.start_min, (play_ms as f64 * turn) as u64) as f64 / turn) as u64;
        }
        self.planned = plan;
    }

    /// The weather clock was set back to `min`: a save from a little earlier was loaded. The plan stays
    /// at its hours, so the weather there is lasts so much longer.
    pub fn wait_from(&mut self, min: i64) {
        self.last_clock = self.last_clock.map(|last| last.min(min));
        self.stormy_since = self.stormy_since.map(|since| since.min(min));
        self.spell = self.spell.map(|spell| starting_by(spell, min, &mut self.planned));
    }

    /// The game is back at about where it was before its clock jumped (a save from then was loaded, or a
    /// mission is tried again), and the plan with it: `s`, with the weather clock at `min`, and at
    /// `l.clock_min` now. `false`: it can't go back and stays as it is.
    ///
    /// `over`: to hours that a jump on went over since then. The plan there is goes on after them, so that nothing that is
    /// sure moves. `false` too where it isn't the one of then any more. (Not `over`, it goes on in the same way if more is
    /// sure than then, as far as it is the one of then.)
    pub fn go_back(&mut self, s: Saved, min: i64, l: &Look, over: bool) -> bool {
        let mut then = self.clone();
        if self.forced.is_some() || !then.restore(s, min) {
            return false;
        }
        if over || self.sure_min > then.sure_min {
            // It goes on from the weather now or one of the next two, the first that the plan of then has too, by when it
            // ends. (In a mission the one now is still that of its beginning, and after a jump there may be one that wasn't
            // planned, which leaves less of the next.)
            let all = |e: &Engine| -> Vec<Option<(Weather, Option<Partner>, i64)>> {
                let now = e.current.map(|w| (w, e.partner, e.current_end_min));
                std::iter::once(now).chain(e.planned.iter().map(|p| Some((p.weather, p.partner, p.end_min)))).collect()
            };
            let theirs = all(&then);
            let joint = |(m, one): (usize, &Option<_>)| Some((m, theirs.iter().position(|t| one.is_some() && t == one)?));
            match all(self).iter().take(3).enumerate().find_map(joint) {
                Some((m, n)) => {
                    then.planned.truncate(n);
                    then.planned.extend(self.planned.iter().skip(m).copied());
                    (then.rng, then.unrest, then.sure_min, then.cycle) = (self.rng.clone(), self.unrest, self.sure_min, self.cycle);
                }
                None if over => return false,
                None => (),
            }
        }
        then.wait_from(l.clock_min);
        then.catch_up(l.clock_min);
        // (How long the change to it was to take isn't known.)
        (then.start_min, then.fade_ms) = (0, 0);
        if then.mixes_given_up {
            then.give_up_mixes();
        }
        *self = then;
        if self.is_shown() {
            return true;
        }
        if let Some(k) = self.current.filter(|_| self.held.is_some() && !self.snap) {
            let with = self.partner.map(|p| (p.weather, p.share_at(l.clock_min)));
            let len_ms = self.tuning.blend_ms().0;
            self.blend_from(l, l.shown(), k, with, len_ms);
        } else {
            self.drop_hold();
        }
        true
    }

    /// The spell the weather is from. None with one weather held all the time.
    pub fn spell_kind(&self) -> Option<SpellKind> {
        self.spell.filter(|_| self.forced.is_none()).map(|s| s.kind)
    }

    /// Weather minutes until the spell ends.
    pub fn spell_left(&self, l: &Look) -> Option<i64> {
        self.spell.map(|s| s.end_min - l.clock_min)
    }

    /// Weather minutes until the weather changes.
    pub fn weather_left(&self, l: &Look) -> Option<i64> {
        self.current.map(|_| self.current_end_min - l.clock_min)
    }

    /// Watches our blend: the game is on its way to our weather, or still on the change the blend
    /// began over. Anything else, or back to that once it was on its way, is not ours: something else
    /// changed the weather (a menu, a script). A blend broken off is dropped with our hold, so ours is
    /// blended to again from what the game shows; held when our time was up, it would snap there at
    /// once. `true`: broken off just now.
    fn watch_blend(&mut self, l: &Look) -> bool {
        let Some(b) = self.blend.as_mut() else { return false };
        let to = b.to.hash;
        let ours = l.from == to || l.to == to || b.route.has(l.from, l.to);
        let broken = !ours && (b.seen || (l.from, l.to) != b.over);
        b.seen |= ours;
        if broken {
            // (Whatever broke it off: as slow again.)
            self.after_mission |= b.after_mission;
            self.drop_hold();
            self.blends_broken += 1;
        } else if !self.mixes_given_up {
            self.watch_steps(l);
        }
        broken
    }

    /// A game that is on the way of our blend but doesn't show the steps as given doesn't hold a sky
    /// between two weathers: no slow changes then, and no mixes. This one goes on from what the game
    /// shows, no slower than an ordinary one, so that nothing jumps at its end.
    fn watch_steps(&mut self, l: &Look) {
        let Some(b) = self.blend.as_mut().filter(|b| (b.given.0, b.given.1) == (l.from, l.to)) else { return };
        if (l.blend - b.given.2).abs() <= MIX_FOLLOWED {
            b.astray_ms = 0;
            return;
        }
        b.astray_ms += l.now_ms.saturating_sub(b.at_ms).min(MIX_ASTRAY_MS / 10);
        if b.astray_ms >= MIX_ASTRAY_MS {
            let (to, len_ms) = (b.to, b.len_ms.min(self.tuning.blend_ms().1));
            self.give_up_mixes();
            // (As fast as an ordinary one: what is left of the way takes that much less.)
            let way = way(l.sky(), l.shown(), to, None);
            let len_ms = (len_ms as f32 * way.len().min(1.0)).max(1_000.0) as u64;
            self.blend = Some(Blend::new(l, l.shown(), to, None, len_ms));
        }
    }

    /// Whether a blend is done and can be held. It waits for a timed change of something else's: a
    /// mission's ends in a hold of its own, and then the weather is the mission's.
    fn is_done(&self, b: &Blend, l: &Look) -> bool {
        let waits = self.others_change && l.now_ms < b.end_ms() + MOST_WAIT_MS;
        l.now_ms >= b.end_ms() && !waits
    }

    /// As [`Engine::watch_blend`] for a mix that is up: the game has left its two weathers. A game that
    /// doesn't show the shares it is given doesn't hold mixes: then they are given up.
    fn watch_mix(&mut self, l: &Look) -> bool {
        let Some(m) = self.mixing.as_mut() else { return false };
        if l.from == 0 || l.to == 0 {
            return false; // can't be read
        }
        let two = [m.main.hash, m.with.hash];
        let ours = l.from != l.to && two.contains(&l.from) && two.contains(&l.to);
        let broken = m.seen && !ours;
        m.seen |= ours;
        let held = l.now_ms.saturating_sub(m.since_ms) >= MIX_ASTRAY_MS;
        if ours && (share_of(l.sky(), m.with.hash) - m.share).abs() <= MIX_FOLLOWED {
            m.astray_ms = 0;
            if held {
                self.mix_breaks = 0;
            }
        } else if !broken {
            m.astray_ms += l.now_ms.saturating_sub(m.at_ms).min(MIX_ASTRAY_MS / 10);
        }
        let astray = m.astray_ms >= MIX_ASTRAY_MS;
        if broken || astray {
            self.drop_hold();
            self.mixes_broken += broken as u32;
            self.mix_broken = broken && !held;
        }
        if astray {
            self.give_up_mixes();
        }
        broken
    }

    /// From now on every weather is one alone, the one now too, and no change is a slow one: that is a
    /// sky between two weathers for minutes as well.
    fn give_up_mixes(&mut self) {
        self.mixes_given_up = true;
        (self.partner, self.forced_partner) = (None, None);
        let most = self.tuning.blend_ms().1;
        let mut plan = std::mem::take(&mut self.planned);
        for p in &mut plan {
            p.partner = None;
            p.fade_ms = self.fade_cut(p.fade_ms.min(self.hours.clock_ms(p.start_min, most)), p.start_min, p.end_min);
        }
        self.planned = plan;
    }

    /// Draws how long the change to a weather takes that is there from `from` to `end`.
    fn draw_fade(&mut self, from: i64, end: i64) -> u64 {
        let left_min = self.hours.play_min(from, end);
        let mut ms = self.tuning.fade_ms(left_min, &mut self.rng).max(1);
        if self.mixes_given_up {
            ms = self.tuning.fade_within(ms.min(self.tuning.blend_ms().1), left_min);
        }
        self.hours.clock_ms(from, ms)
    }

    /// Nothing of the mod's is up any more.
    fn drop_hold(&mut self) {
        (self.held, self.mixing, self.blend) = (None, None, None);
    }

    /// Whether `shown`, the weather the sky mostly shows, is one alone or one of a mix of the mod's.
    /// On the way it is what it is on the way to, from halfway on.
    pub fn part_of(&self, shown: u32, now_ms: u64) -> PartOf {
        let (main, with) = match (self.blend, self.mixing) {
            (Some(b), _) if b.t(now_ms) < 0.5 => return PartOf::Unknown,
            (Some(b), _) => (b.to.hash, b.with.map(|w| w.0.hash)),
            (None, Some(m)) => (m.main.hash, Some(m.with.hash)),
            (None, None) => (self.held.map_or(0, |w| w.hash), None),
        };
        match with {
            None if shown == main => PartOf::Itself,
            Some(with) if shown == main => PartOf::MixWith(with),
            Some(with) if shown == with => PartOf::MixWith(main),
            _ => PartOf::Unknown,
        }
    }

    /// Whether a weather of the mod's is up, or on its way.
    pub fn is_up(&self) -> bool {
        self.held.is_some() || self.blend.is_some()
    }

    /// The sky as the mod has it now: a change under way, a mix or the weather it holds. `None` while
    /// nothing of the mod's is up.
    pub fn sky(&self, now_ms: u64) -> Option<Sky> {
        match (self.blend, self.mixing) {
            (Some(b), _) => Some(b.route.at(b.t(now_ms))),
            (None, Some(m)) => Some(m.sky()),
            (None, None) => self.held.map(|w| (w.hash, w.hash, 0.0)),
        }
    }

    /// The thundery weather of ours in the sky, for the lightning, and how much of the sky it is (0 to
    /// 1). A change has it from halfway on (or until then), a mix also with less.
    pub fn thunder(&self, now_ms: u64) -> Option<(Kind, f32)> {
        let (from, to, blend) = self.sky(now_ms)?;
        let mixed = self.mixing.is_some() || self.blend.is_some_and(|b| b.with.is_some() || b.route.finishes_another());
        let least = if mixed { 0.1 } else { 0.5 };
        let part = |h: u32, share: f32| Weather::from_hash(h).map(|w| (w.kind, share)).filter(|(k, _)| k.is_stormy());
        let (a, b) = if from == to { (part(from, 1.0), None) } else { (part(from, 1.0 - blend), part(to, blend)) };
        // Two of them: the lightning of the stronger one, all the time.
        let both = match (a, b) {
            (Some(a), Some(b)) => Some((if a.1 > b.1 { a.0 } else { b.0 }, 1.0)),
            (a, b) => a.or(b),
        };
        both.filter(|&(_, share)| share >= least)
    }

    /// The weather now by name, with the shares of a mix at a minute of the weather clock.
    pub fn name(&self, clock_min: i64) -> Option<String> {
        let mix = |w: Weather, p: Partner| mix_name(&w.name(), &p.weather.name(), p.share_at(clock_min));
        self.current.map(|w| self.partner.map_or_else(|| w.name(), |p| mix(w, p)))
    }

    /// Keeps the seasons as the settings have them: begun, as long, and with the game's midnights. A new length
    /// counts from the day there is on, which is as far into its season as it was.
    fn keep_seasons(&mut self, now: i64) {
        let Some((days, first)) = self.tuning.seasons else { return };
        let hours = self.hours;
        let (day, midnight) = (hours.minutes(24.0), hours.min_of(hours.game_min(now).div_euclid(DAY) * DAY));
        let cycle = self.cycle.filter(|c| c.first == first).unwrap_or_else(|| {
            let any = self.rng.next_u64();
            let season = match first {
                First::Of(season) => season,
                // (Before the first chapter it is winter, as in it.)
                First::Chapter => self.chapter.unwrap_or(season::Season::Winter),
                First::Random => season::Season::ALL[(any % 4) as usize],
            };
            self.begun_by = (first == First::Chapter).then_some(season);
            Cycle::new(season, any >> 2, midnight, days, first)
        });
        self.cycle = Some(cycle.aligned(midnight, day).lasting(days, midnight, day));
    }

    /// The story turns out to be in a chapter of this season. While a save comes in it may not be known yet: if
    /// the seasons have just begun with another one, they begin anew with this. Whether they did.
    pub fn chapter_is(&mut self, season: season::Season, now: i64) -> bool {
        self.chapter = Some(season);
        if self.begun_by.is_none_or(|by| by == season) || self.tuning.seasons.is_none_or(|(_, first)| first != First::Chapter) {
            return false;
        }
        self.cycle = None;
        self.keep_seasons(now);
        self.cut_draft();
        true
    }

    /// The seasons, if the settings have any.
    fn seasons(&self) -> Option<Cycle> {
        self.cycle.filter(|_| self.tuning.seasons.is_some())
    }

    /// What the time of the year does to the odds at `min`.
    pub fn climate(&self, min: i64) -> Climate {
        let Some(cycle) = self.seasons() else { return Climate::EVEN };
        cycle.climate(min, self.hours.minutes(24.0)).with_tropics(self.tuning.storms_against_the_usual())
    }

    /// The seasons by the game's clock, with days of [`DAY`] minutes.
    pub fn seasons_by_the_clock(&self) -> Option<Cycle> {
        self.seasons().map(|c| Cycle { start: (self.hours.game_min(c.start) + DAY / 2).div_euclid(DAY) * DAY, ..c })
    }

    /// Plans the days ahead: [`SURE_DAYS`] that are sure, today among them, and [`DRAFT_DAYS`] that aren't. A
    /// midnight that went by since the last time makes one more of them sure ([`Engine::new_day`]).
    pub fn plan_days(&mut self, l: &Look) {
        self.keep_seasons(l.clock_min);
        let hours = self.hours;
        let day = hours.minutes(24.0);
        let sure = hours.min_of((hours.game_min(l.clock_min).div_euclid(DAY) + SURE_DAYS) * DAY);
        let plan_to = |e: &mut Engine, min: i64| e.plan(l, min - l.clock_min, |m| hours.hour(l.clock_min + m));
        let was = self.sure_min.unwrap_or(sure);
        // (A clock set back over midnight: what was sure stays so.)
        let new_days = (sure - was + day / 2).div_euclid(day).max(0);
        for n in 0..new_days.min(SURE_DAYS + DRAFT_DAYS) {
            let start = was + n * day;
            plan_to(self, start + DRAFT_DAYS * day);
            self.new_day(start, day);
        }
        // (With the game's clock held up, its midnights move on: whole days are counted then, and once it runs
        // again they are where they were.)
        let to = was + new_days * day;
        self.sure_min = Some(if new_days > 0 && (sure - to).abs() <= hours.minutes(1.0) { sure } else { to });
        let last = |e: &Engine| e.planned.back().map(|p| p.end_min);
        let before = last(self);
        plan_to(self, sure + DRAFT_DAYS * day);
        self.drafts += (last(self) != before) as u32;
    }

    /// The in-game minute up to which the plan is sure: a midnight.
    pub fn sure_to(&self) -> Option<i64> {
        self.sure_min.map(|min| (self.hours.game_min(min) + DAY / 2).div_euclid(DAY) * DAY)
    }

    /// A new day of the game's: the plan is sure for one day more, the one that begins at `start`. With the
    /// odds of its [`Unrest`] the draft first changes, from the start of one of its days (of `day` weather
    /// minutes) on. The weather that goes on over that midnight stays, and so does the spell. What comes
    /// instead is drawn as any weather is ([`Engine::plan`]), whatever was there: so changes make no weather
    /// likelier or rarer than it is.
    fn new_day(&mut self, start: i64, day: i64) {
        let by = self.climate(start).unrest;
        self.unrest.next_day(&mut self.rng, by);
        let roll = self.rng.below(ALL_ODDS);
        let from = self.unrest.odds().iter().position(|&odds| roll < odds).map(|n| start + n as i64 * day);
        self.redrawn = from;
        if let Some(min) = from {
            self.planned.retain(|p| p.start_min < min);
        }
    }

    /// The engine as it may be once the midnights that make all of the draft sure are over, but for the time:
    /// with what they change drawn from `seed`, and how steady the days to come are. What this one will draw
    /// isn't known by it.
    pub fn future(&self, l: &Look, seed: u64) -> Engine {
        let mut e = Engine { rng: Rng::new(seed), ..self.clone() };
        let Some(sure) = e.sure_min else { return e };
        let (hours, day) = (e.hours, e.hours.minutes(24.0));
        for n in 0..DRAFT_DAYS {
            e.new_day(sure + n * day, day);
            e.plan(l, sure + DRAFT_DAYS * day - l.clock_min, |m| hours.hour(l.clock_min + m));
        }
        e
    }

    /// Plans on to `minutes` of the weather clock from now, at least: every weather after the one
    /// now, each drawn out of the one before it for the hour of day it comes at (`hour_after` gives
    /// the hour so many minutes from now). What is planned stays; only weathers that can't come any
    /// more give way (see [`Engine::next_after`]).
    pub fn plan(&mut self, l: &Look, minutes: i64, hour_after: impl Fn(i64) -> u32) {
        let (Some(mut spell), Some(now)) = (self.spell, self.current) else { return };
        if !self.on || self.forced.is_some() {
            return self.planned.clear();
        }
        let hour_at = |min: i64| hour_after((min - l.clock_min).max(0));
        // The sun burns the fog off before its time is up.
        let burnt = |k, partner, spell, start: i64, end: i64| {
            let ends = any_burns_off(k, partner, spell).then(|| (start.max(l.clock_min)..end).find(|&min| sun_burns(At { min, hour: hour_at(min) })));
            ends.flatten().map_or(end, |m| m.max(start + 1))
        };
        self.current_end_min = burnt(now.kind, self.partner, spell.kind, l.clock_min, self.current_end_min);
        let (mut end, mut since) = (self.current_end_min, self.stormy_since);
        let mut from = Parts::at(now, self.partner, end);
        let mut rest = std::mem::take(&mut self.planned);
        let mut plan = VecDeque::with_capacity(rest.len() + 1);
        while plan.len() < MOST_PLANNED && (!rest.is_empty() || end <= l.clock_min + minutes) {
            let at = At { min: end, hour: hour_at(end) };
            let Some(mut p) = self.next_after(Some(spell), from, After::Ours(end), since, at, &mut rest) else { break };
            let burnt_min = burnt(p.weather.kind, p.partner, p.spell.kind, p.start_min, p.end_min);
            if burnt_min != p.end_min {
                (p.end_min, p.fade_ms) = (burnt_min, self.fade_cut(p.fade_ms, p.start_min, burnt_min));
            }
            plan.push_back(p);
            (spell, end, since) = (p.spell, p.end_min, stormy_since(since, p.weather.kind, p.start_min));
            from = Parts::at(p.weather, p.partner, end);
        }
        self.planned = plan;
    }

    /// The weather that comes at `at`, out of `from`. `rest` is the plan from there on; what comes of it leaves it.
    ///
    /// It is the plan's weather for then. If that one can't come out of `from` (a mission left another sky), or
    /// not at that hour (a loaded save has another), a short one leads back to the plan, so that the rest of the
    /// plan still comes when it was told. Beyond the plan, it is drawn.
    fn next_after(
        &mut self,
        mut spell: Option<Spell>,
        from: Parts,
        after: After,
        mut since: Option<i64>,
        at: At,
        rest: &mut VecDeque<Planned>,
    ) -> Option<Planned> {
        let (until, dry) = match after {
            After::Ours(until) => (Some(until), false),
            After::Theirs { dry } => (None, dry),
        };
        let (_, most) = self.tuning.variance.usual_minutes();
        let quickest = self.tuning.blend_ms().0 / self.tuning.minute_ms();
        // Gone by meanwhile, or as good as, with no time left for a change to it: then the next one comes a
        // little sooner.
        while let Some(&p) = rest.front() {
            let nearly = p.end_min - at.min < at.min - p.start_min && self.hours.play_min(at.min, p.end_min) < quickest && rest.len() > 1;
            if p.end_min > at.min && !nearly {
                break;
            }
            (spell, since) = (Some(p.spell), stormy_since(since, p.weather.kind, p.start_min));
            rest.pop_front();
        }
        let calm = too_stormy(since, at.min);
        let running = spell.filter(|s| at.min < s.end_min);
        let Some(&p) = rest.front() else {
            let out = from.draw(&mut self.rng);
            let (spell, first) = match running.filter(|s| self.lets(s.kind)) {
                Some(s) => (s, None),
                None => {
                    let kind = self.draw_spell_kind(spell.map(|s| s.kind), at.min);
                    let s = self.draw_spell(kind, at.min, false);
                    (s, self.clouds_first(kind, out, at.hour))
                }
            };
            let at = self.here(spell, at);
            if until.is_none() {
                let k = first.or_else(|| self.draw_out_of(from, out, spell.kind, at, calm, dry, Draw::Orderly(None)))?;
                return Some(self.draw_weather(spell, k, from, at, since, false, dry));
            }
            return self.draw_on(spell, first, from, out, at, since);
        };
        let k = p.weather.kind;
        // (What is told ahead stays as long as it can: only rain beyond all bounds goes.)
        let endless = since.is_some_and(|since| at.min - since >= flow::LONGEST_RAIN_MIN - MIN_TAIL_MIN);
        let stays_out = |k: Kind| dry && k.is_wet() || endless && is_stormy_stretch(k) || burns_off(k, p.spell.kind) && sun_burns(at);
        let can_come = (until == Some(p.start_min) || from.lead_to(k)) && !stays_out(k);
        if !can_come {
            let later = at.min + self.hours.lasting(at.min, most);
            let goal = rest.iter().find(|q| q.end_min > later).unwrap_or(&p).weather.kind;
            let spell = running.unwrap_or_else(|| starting_by(p.spell, at.min, rest));
            let out = from.draw(&mut self.rng);
            let at = self.here(spell, at);
            let k = self.draw_out_of(from, out, spell.kind, at, calm, dry, Draw::Orderly(Some(goal)))?;
            return Some(self.draw_weather(spell, k, from, at, since, true, dry));
        }
        rest.pop_front();
        let was = p;
        let mut p = Planned { spell: starting_by(p.spell, at.min, rest), start_min: at.min, ..p };
        if let Some(since) = stormy_since(since, k, at.min) {
            p.end_min = p.end_min.min(since + flow::LONGEST_RAIN_MIN);
        }
        // (As it was planned, it is told ahead.)
        if (p.start_min, p.end_min) != (was.start_min, was.end_min) {
            p.fade_ms = self.fade_cut(p.fade_ms, at.min, p.end_min);
        }
        // A mix whose other weather can't come now: without it.
        p.partner = p.partner.filter(|x| !stays_out(x.weather.kind));
        Some(p)
    }

    /// Moves on to the weather that comes at `at`. Whether there is one.
    fn move_on(&mut self, from: impl Into<Parts>, after: After, at: At) -> bool {
        let mut rest = std::mem::take(&mut self.planned);
        let next = self.next_after(self.spell, from.into(), after, self.stormy_since, at, &mut rest);
        self.planned = rest;
        if let Some(p) = next {
            self.turn_to(p);
        }
        next.is_some()
    }

    /// Goes on to the plan's weather for `min`, past the ones before it.
    fn catch_up(&mut self, min: i64) {
        while min >= self.current_end_min
            && let Some(p) = self.planned.pop_front()
        {
            self.turn_to(p);
        }
    }

    /// Makes `p` the weather now. Showing it is for the caller.
    fn turn_to(&mut self, p: Planned) {
        let of = |s: Spell| (s.kind, s.start_min);
        self.spells += (self.spell.map(of) != Some(of(p.spell))) as u32;
        self.spell = Some(p.spell);
        (self.current, self.partner) = (Some(p.weather), p.partner);
        self.current_end_min = p.end_min;
        (self.start_min, self.fade_ms) = (p.start_min, p.fade_ms);
        self.stormy_since = stormy_since(self.stormy_since, p.weather.kind, p.start_min);
    }

    /// The weathers of the next `minutes` of the weather clock, in order, the first one from now on,
    /// each from halfway through the change to it: the plan. A mix is told by the stronger of its two
    /// weathers, again each time that is the other one. In a mission it is as if that ended now.
    /// `minute_ms` is how long a minute of the weather clock lasts at its usual speed (real ms),
    /// `hour_after` gives the hour of day so many minutes from now. Nothing here changes.
    pub fn ahead(&self, l: &Look, minutes: i64, minute_ms: u64, hour_after: impl Fn(i64) -> u32) -> Vec<Coming> {
        let mut e = self.clone();
        let mut out: Vec<Coming> = Vec::new();
        let last = l.clock_min + minutes;
        let mut tell = |c: Coming| {
            // (In order: with the clock set on during a change, the plan is ahead of what is left of it.)
            let c = Coming { from_min: out.last().map_or(c.from_min, |b| c.from_min.max(b.from_min)), ..c };
            let same = |b: &Coming| (b.weather, b.mix.map(|m| m.0)) == (c.weather, c.mix.map(|m| m.0));
            if c.from_min <= last && !out.last().is_some_and(same) {
                out.push(c);
            }
        };
        let unknown = |from_min| Coming { from_min, weather: None, mix: None, spell: None };
        let mut at = Look { busy: false, quiet: false, ..*l };
        if !e.is_up() {
            e.others_change = false;
            e.tick(&at);
            if let Some(until) = e.settle_until {
                tell(unknown(at.clock_min));
                at.clock_min += self.hours.clock_ms(at.clock_min, until.saturating_sub(l.now_ms)).div_ceil(minute_ms) as i64;
                (at.now_ms, at.hour) = (until, hour_after(at.clock_min - l.clock_min));
                e.tick(&at);
            }
        }
        let gone = at.clock_min - l.clock_min;
        e.plan(&at, minutes - gone, |m| hour_after(gone + m));
        let mut tell_all = |list: Vec<Coming>, spell| list.into_iter().for_each(|c| tell(Coming { spell, ..c }));
        // The weather now, with what is left of the change to it.
        if let (Some(w), Some(now)) = (e.current, e.sky(at.now_ms)) {
            let end = if e.forced.is_some() { last } else { e.current_end_min.min(last) };
            let (mut turns, mut there) = (Vec::new(), at.clock_min);
            if let Some(b) = e.blend {
                let after = |t: f32| match b.due {
                    Some(due) => due.min_at(t).max(at.clock_min + 1),
                    None => at.clock_min + self.hours.clock_ms(at.clock_min, b.ms_at(t).saturating_sub(at.now_ms)).div_ceil(minute_ms) as i64,
                };
                turns.extend(b.route.turns().filter(|&(t, _)| t > b.t(at.now_ms)).map(|(t, h)| (after(t), h)));
                there = after(1.0);
                if !turns.is_empty() {
                    turns.insert(0, (at.clock_min, shown(now)));
                }
            }
            tell_all(told(w, e.partner, &turns, at.clock_min, there, end), e.spell_kind());
        }
        let mut before = e.current.zip(Some(e.partner));
        for p in e.planned.iter().take_while(|p| p.start_min <= last) {
            let (w, x) = before.replace((p.weather, p.partner)).unwrap_or((p.weather, None));
            let now = Parts::at(w, x, p.start_min);
            let from = way_out(w, now.with, p.weather, p.partner).hash;
            let (_, route, due) = e.change(now.sky(), from, p);
            let after = |t: f32| due.min_at(t);
            let turns: Vec<(i64, u32)> = route.turns().map(|(t, h)| (after(t), h)).collect();
            // (Where the same weather stays the stronger one, what changes beside it does from the start.)
            tell_all(told(p.weather, p.partner, &turns, p.start_min, after(1.0), p.end_min.min(last)), Some(p.spell.kind));
        }
        if e.forced.is_none() {
            // Further than it plans.
            tell(unknown(e.planned.back().map_or(e.current_end_min, |p| p.end_min)));
        }
        out
    }

    /// A change to `p` from a sky, by way of weather `from`: the partner of a mix with its share when it
    /// is there, the way of the change, and when it is due.
    fn change(&self, sky: Sky, from: u32, p: &Planned) -> (Option<(Weather, f32)>, Route, Due) {
        let with = |min: i64| p.partner.map(|x| (x.weather, x.share_at(min)));
        let minute_ms = self.tuning.minute_ms();
        let least_ms = self.tuning.least_ms(self.hours.play_min(p.start_min, p.end_min), &way(sky, from, p.weather, with(p.start_min)));
        let most_ms = self.tuning.slowest_ms().max(least_ms);
        let due = Due { from_min: p.start_min, len_ms: p.fade_ms, minute_ms, least_ms, most_ms, fitted: p.start_min };
        let with = with(p.start_min + (p.fade_ms / minute_ms) as i64);
        (with, way(sky, from, p.weather, with), due)
    }

    /// Time was skipped (the player slept): the weather goes on by `minutes` of its clock, to where
    /// the plan has it then. That weather is there at once while the screen is dark, else blended to
    /// quickly. For an engine that is running; the weather clock has to go on by as much before the
    /// next tick.
    pub fn skip(&mut self, l: &Look, minutes: i64, hour_after: impl Fn(i64) -> u32) -> Act {
        if self.forced.is_some() {
            return Act::Nothing;
        }
        // The dark screen is the skip's own: no spell starts partway through for it.
        self.snap = false;
        let to = l.clock_min + minutes;
        while to >= self.current_end_min {
            self.plan(l, minutes, &hour_after);
            if self.planned.is_empty() {
                break;
            }
            self.catch_up(to);
        }
        let Some(k) = self.current else { return Act::Nothing };
        let with = self.partner.map(|p| p.weather);
        let coming = |b: Blend| b.to == k && b.with.map(|w| w.0) == with;
        if self.is_shown() {
            // The same one still. A mix has gone on, too.
            let (Some(m), Some(p)) = (self.mixing.as_mut().filter(|_| l.quiet), self.partner) else { return Act::Nothing };
            m.share = p.share_at(to);
            return Act::Mix { main: m.main, with: m.with, share: m.share, began: false };
        }
        if self.blend.is_some_and(coming) && !l.quiet {
            return Act::Nothing;
        }
        if l.quiet {
            return self.snap_in(&Look { clock_min: to, ..*l });
        }
        // From what the game still shows and holds.
        self.blend_from(l, l.shown(), k, self.partner.map(|p| (p.weather, p.share_at(to))), SKIP_BLEND_MS)
    }

    /// Whether the weather now is up, the mix if it is one.
    fn is_shown(&self) -> bool {
        self.blend.is_none() && self.held.is_some() && self.held == self.current && self.mixing.map(|m| m.with) == self.partner.map(|p| p.weather)
    }

    /// Starts a blend from what the game shows by `from`.
    fn blend_from(&mut self, l: &Look, from: u32, to: Weather, with: Option<(Weather, f32)>, len_ms: u64) -> Act {
        // A mix whose time is up was held.
        if self.mixing.take().is_some_and(|m| m.seen) {
            self.mix_breaks = 0;
        }
        self.blend.insert(Blend::new(l, from, to, with, len_ms)).step(l.now_ms)
    }

    /// The blend under way: a step, or, at its end, the weather it leads to held (the mix kept up).
    fn blend_on(&mut self, l: &Look, mut b: Blend) -> Act {
        if let Some(minute_ms) = self.minute_ms {
            b.keep_time(l, minute_ms);
        }
        if !self.is_done(&b, l) {
            let step = b.step(l.now_ms);
            self.blend = Some(b);
            return step;
        }
        self.be_on(l, b.to, b.with)
    }

    /// A weather or a mix is up from now on.
    fn be_on(&mut self, l: &Look, main: Weather, with: Option<(Weather, f32)>) -> Act {
        (self.held, self.blend, self.mixing) = (Some(main), None, None);
        self.changes += 1;
        let Some((with, share)) = with else { return Act::Hold(main) };
        let now_ms = l.now_ms;
        self.mixing = Some(Mixing { main, with, share, at_ms: now_ms, since_ms: now_ms, astray_ms: 0, seen: false });
        Act::Mix { main, with, share, began: true }
    }

    /// The weather that is up stays: nothing to do, but for the shares of a mix.
    fn stay(&mut self, l: &Look) -> Act {
        let (Some(m), Some(p)) = (self.mixing.as_mut(), self.partner) else { return Act::Nothing };
        m.move_to(p.share_at(l.clock_min), l.now_ms);
        Act::Mix { main: m.main, with: m.with, share: m.share, began: false }
    }

    /// Whether the engine holds a weather (one blending in from the cycle is not held yet: then
    /// nobody holds the weather, and that is the engine's own doing).
    pub fn holding(&self) -> bool {
        self.held.is_some()
    }

    /// Lets go of the weather; whether a hold of ours has to be released.
    fn let_go(&mut self, l: &Look) -> bool {
        let ours = self.is_up();
        self.drop_hold();
        ours && matches!(l.holder, Holder::Us | Holder::Unknown)
    }

    /// Picks the next spell kind. Bright (fair or light) and unsettled spells are drawn alike in
    /// length, so the time share follows how often each comes: up to a 50% share `s` of bright
    /// ones, a bright spell is always followed by an unsettled one (so sun never outlasts one
    /// spell) and an unsettled one by a bright one with odds `s / (1 - s)`; above 50%, every
    /// unsettled spell is followed by a bright one and a bright one by another with odds
    /// `2 - 1/s`. A storm system is never followed by another, and doesn't follow a long rain. The
    /// shares are of the time outside the long spells ([`Engine::draw_long`]), which come first. The time of the
    /// year at `min` shifts all of them.
    fn draw_spell_kind(&mut self, previous: Option<SpellKind>, min: i64) -> SpellKind {
        let climate = self.climate(min);
        if let Some(long) = previous.and_then(|p| self.draw_long(p, &climate)) {
            return long;
        }
        let s = shifted((self.tuning.fair_share + self.tuning.light_share) as f64 / 100.0, climate.sun);
        let bright_odds = match previous {
            Some(p) if p.is_bright() && s <= 0.5 => 0.0,
            Some(p) if p.is_bright() => (2.0 - 1.0 / s).clamp(0.0, 1.0),
            Some(_) if s >= 0.5 => 1.0,
            Some(_) => s / (1.0 - s),
            None => s,
        };
        if s >= 1.0 || (self.rng.below(1_000_000) as f64) < bright_odds * 1_000_000.0 {
            return self.draw_bright(climate.fair);
        }
        let after_rain = matches!(previous, Some(SpellKind::StormSystem | SpellKind::LongRainy));
        if !after_rain && self.draw_system(climate.storms) { SpellKind::StormSystem } else { SpellKind::Mixed }
    }

    /// Whether an unsettled spell is a storm system.
    fn draw_system(&mut self, by: f64) -> bool {
        let percent = self.tuning.variance.storm_system_percent();
        if by == 0.0 {
            return self.rng.chance(percent);
        }
        (self.rng.below(1_000_000) as f64) < shifted(percent as f64 / 100.0, by) * 1_000_000.0
    }

    /// Now and then the next spell is a long one ([`LongSpells`]): never straight after another, a
    /// rainy one not after a storm system, and a sunny one not after a bright spell (so sun and rain
    /// don't add up). Rain comes most. The sunny one only comes where there are bright spells,
    /// the other two where there are unsettled ones. Behind a cold front, a winter's storm system, it is mostly sunny
    /// for longer.
    fn draw_long(&mut self, previous: SpellKind, climate: &Climate) -> Option<SpellKind> {
        let day = self.long_day();
        if self.tuning.long == LongSpells::Off || previous.is_long() {
            return None;
        }
        let clears = if previous == SpellKind::StormSystem { climate.clears } else { 0.0 };
        if self.rng.below(1_000_000) as f64 >= shifted(self.tuning.long_odds(day), climate.long + clears) * 1_000_000.0 {
            return None;
        }
        let bright = self.tuning.fair_share + self.tuning.light_share;
        let rainy = bright < 100 && previous != SpellKind::StormSystem;
        let sunny = bright >= 100 || bright > 0 && !previous.is_bright();
        let table = [
            (SpellKind::LongRainy, if rainy { 4 } else { 0 }),
            (SpellKind::LongGrey, if bright < 100 { 2 } else { 0 }),
            (SpellKind::LongSunny, if sunny { 5 } else { 0 }),
        ];
        if self.seasons().is_none() {
            return self.rng.pick(&table);
        }
        let [rainy, grey, sunny] = climate.long_kinds;
        let by = [rainy, grey, sunny + clears];
        self.rng.pick(&std::array::from_fn::<_, 3, _>(|i| (table[i].0, (table[i].1 as f64 * by[i].exp() * 1_000.0) as u64)))
    }

    /// The day of the game's that long spells go by, in weather minutes.
    fn long_day(&self) -> i64 {
        self.day_min.clamp(LONG_SPELL_DAY.0, LONG_SPELL_DAY.1)
    }

    /// Weather minutes a long spell lasts: mostly half a day of the game's to a day, now and then up
    /// to two.
    fn long_minutes(&mut self) -> u64 {
        let day = self.long_day() as u64;
        if self.rng.chance(15) { self.rng.between(day, 2 * day) } else { self.rng.between(day / 2, day) }
    }

    /// Fair or light, by their shares (fair when neither has one: a development key).
    fn draw_bright(&mut self, by: f64) -> SpellKind {
        let (fair, light) = (self.tuning.fair_share, self.tuning.light_share);
        if by != 0.0 && fair > 0 && light > 0 {
            let odds = shifted(fair as f64 / (fair + light) as f64, by);
            return if (self.rng.below(1_000_000) as f64) < odds * 1_000_000.0 { SpellKind::Fair } else { SpellKind::Light };
        }
        if light > 0 && self.rng.below(fair + light) >= fair { SpellKind::Light } else { SpellKind::Fair }
    }

    /// Percent of the weathers that are mixes.
    fn mixes(&self) -> u64 {
        if self.mixes_given_up { 0 } else { self.tuning.mixes }
    }

    /// What can come at `at` in `spell`: by the settings, the time of the year and what is special about the day.
    fn here(&self, spell: Spell, at: At) -> Here {
        let At { min, hour } = at;
        let mix = Mix { mixes: self.mixes(), fog_lasts: flow::fog_lasts(min), ..self.tuning.mix };
        let Some(cycle) = self.seasons() else { return Here { min, hour, mix, air: Air::ANY, sudden: 1.0 } };
        let (day, climate) = (self.hours.minutes(24.0), self.climate(min));
        // (The air is that of the whole spell.)
        let air = cycle.air(spell.start_min, day, spell.kind.is_bright());
        Here { min, hour, mix: Mix { lean: climate.lean(), ..mix }, air, sudden: climate.sudden.exp() }
    }

    /// The weathers that can come in this air: some are only for other seasons.
    fn kinds(&self, air: Air) -> Vec<Kind> {
        let comes = |k: Kind| self.versions(k).any(|w| air.weight(w) > 0);
        self.available.iter().copied().filter(|&k| air.season.is_none() || comes(k)).collect()
    }

    /// The next weather in a `spell`, out of `from`; with `calm`, no rain or storms to speak
    /// of, with `dry`, none at all. With a `goal`, one that this can come out of, if there is any.
    fn draw_next(&mut self, spell: SpellKind, from: Kind, at: Here, calm: bool, dry: bool, draw: Draw) -> Option<Kind> {
        let comes = |k: Kind| !(dry && k.is_wet()) && (matches!(draw, Draw::Any) || develops(from, k));
        let leads = |k: Kind| !matches!(draw, Draw::Orderly(Some(goal)) if !develops(k, goal));
        let all: Vec<Kind> = self.kinds(at.air).into_iter().filter(|&k| comes(k)).collect();
        let there: Vec<Kind> = all.iter().copied().filter(|&k| leads(k)).collect();
        let mut pick = |of: &[Kind]| pick_next_calm(spell, from, at.hour, at.mix, of, calm || dry, &mut self.rng);
        pick(&there).or_else(|| pick(&all))
    }

    /// As [`Engine::draw_next`], out of `out`, one of a mix. The mix's own weather isn't the next one.
    fn draw_out_of(&mut self, mix: Parts, out: Kind, spell: SpellKind, at: Here, calm: bool, dry: bool, draw: Draw) -> Option<Kind> {
        let k = self.draw_next(spell, out, at, calm, dry, draw).filter(|&k| k != mix.main.kind);
        k.or_else(|| self.draw_next(spell, mix.main.kind, at, calm, dry, draw))
    }

    /// A spell of `kind` from `min` on; `partway`: some of it is gone already.
    fn draw_spell(&mut self, kind: SpellKind, min: i64, partway: bool) -> Spell {
        let len = if kind.is_long() { self.long_minutes() } else { self.tuning.spell_minutes(&mut self.rng) };
        let into = if partway { self.rng.below(len * 2 / 3) } else { 0 };
        let start_min = min - self.hours.lasting(min, into);
        Spell { kind, start_min, end_min: min + self.hours.lasting(min, len - into) }
    }

    /// Going unsettled out of fair weather, clouds usually build first.
    fn clouds_first(&mut self, kind: SpellKind, from: Kind, hour: u32) -> Option<Kind> {
        if kind.is_bright() || !from.is_fair() || self.rng.chance(30) {
            return None;
        }
        let night = foggy_hour(hour);
        let build: Vec<(Kind, u64)> = [
            (Kind::ScatteredClouds, 2),
            (Kind::Clouds, 4),
            (Kind::MixedSky, 2),
            (Kind::LightOvercast, 2),
            (Kind::Overcast, 4),
            (Kind::MixedHeavy, 4),
            (Kind::Misty, if night { 2 } else { 0 }),
            (Kind::Haze, if night { 0 } else { 1 }),
        ]
        .into_iter()
        .filter(|&(k, _)| self.available.contains(&k) && spell_weight(kind, k, hour, self.tuning.mix) > 0)
        .collect();
        self.rng.pick(&build)
    }

    /// The version of `k` that comes: the general one or another one. Each is as likely, but for those that are
    /// rarer in the game or belong to some hours of the day ([`Sort`]), and with seasons for what fits the air and
    /// the season's mood.
    fn draw_version(&mut self, k: Kind, at: Here) -> Weather {
        let weight = |w: Weather| {
            let sort = w.sort().map_or(100 * 100, |s| s.percent() * at.mix.lean.of_sort(s));
            // (In hundredths, so that a rare one isn't rounded off.)
            at.air.weight(w) * sort * w.hour_percent(at.hour) / 10_000
        };
        let table: Vec<(Weather, u64)> = self.versions(k).map(|w| (w, weight(w))).collect();
        self.rng.pick(&table).unwrap_or(k.into())
    }

    /// A weather that stays on, in another version if the settings, the season or the hour leave this one out by now.
    fn as_let_in(&mut self, w: Weather, at: Here) -> Weather {
        let stays = at.air.has(w) && w.hour_percent(at.hour) > OUT_OF_HOURS && self.versions(w.kind).any(|v| v == w);
        if stays { w } else { self.draw_version(w.kind, at) }
    }

    /// Whether the next weather is a mix, coming out of (or being) such weathers.
    fn draw_mixed(&mut self, of: impl Iterator<Item = (Weather, f32)>) -> bool {
        // (Of two, by their shares.)
        let willing: f64 = of.map(|(w, share)| flow::willing(w.kind).powf(share as f64)).product();
        self.rng.below(1_000) < flow::mixed(self.mixes(), willing)
    }

    /// The other weather of a mix with `main`, for one that comes at `at` in a `spell` and has nothing to do with
    /// the sky before; with `calm` and `dry` as in [`Engine::draw_next`].
    fn draw_partner(&mut self, main: Weather, spell: SpellKind, at: Here, calm: bool, dry: bool) -> Option<Partner> {
        let weight = |k: Kind| if dry && k.is_wet() { 0 } else { partner_weight(main.kind, k, spell, at.hour, at.mix, calm) };
        let table: Vec<(Kind, u64)> = self.kinds(at.air).into_iter().map(|k| (k, weight(k))).collect();
        let k = self.rng.pick(&table)?;
        let weather = self.draw_version(k, at);
        Some(self.draw_shares(main.kind, weather))
    }

    /// How a mix of `main` with `weather` is made up.
    fn draw_shares(&mut self, main: Kind, weather: Weather) -> Partner {
        let percent = match main.level().abs_diff(weather.kind.level()) {
            0..=2 => self.rng.between(12, 50),
            // Of one far off, mostly a little.
            _ => self.rng.between(8, 45).min(self.rng.between(8, 45)),
        };
        // Mostly it wanders a little, now and then hardly at all, or so far that the other one gets
        // the stronger.
        let swing = match self.rng.below(100) {
            0..15 => self.rng.between(0, 4),
            15..70 => self.rng.between(5, 18),
            _ => self.rng.between(18, 45),
        };
        Partner { weather, percent: percent as u8, swing: swing as u8, seed: self.rng.next_u64() as u32 }
    }

    /// The weather that comes at `at` beyond the plan, out of `from` (and of `out`, one of the two if that is a
    /// mix). `first`: what a new spell begins with, if that is to be clouds. Now and then it is a sandstorm.
    #[allow(clippy::too_many_arguments)]
    fn draw_on(&mut self, spell: Spell, first: Option<Kind>, from: Parts, out: Kind, at: Here, since: Option<i64>) -> Option<Planned> {
        let mut p = self.draw_flowing(spell, first, from, out, at, since)?;
        if !from.main.is_sandstorm() {
            return Some(if self.is_to_be_sandstorm(&p, from, at) { self.as_sandstorm(p) } else { p });
        }
        // Rain doesn't come straight after one.
        let wet = |p: &Planned| p.weather.kind.is_wet() || p.partner.is_some_and(|x| x.weather.kind.is_wet());
        for _ in 0..20 {
            if !wet(&p) {
                return Some(p);
            }
            p = self.draw_flowing(spell, first, from, out, at, since)?;
        }
        if wet(&p) {
            let haze = self.draw_version(Kind::Haze, at);
            p = self.put(spell, haze.into(), from, at, since);
        }
        Some(p)
    }

    /// Whether a haze that was drawn for `at` is to be a sandstorm: by day, by itself, out of a dry sky. The time of the
    /// year and what is special about it say how often. (The strong haze is rare enough as it is.) That goes by a number that belongs to the minute, so all other
    /// weathers are drawn as they are without any sandstorms, and none is rarer for them but the haze.
    fn is_to_be_sandstorm(&self, p: &Planned, from: Parts, at: Here) -> bool {
        const HOURS: std::ops::RangeInclusive<u32> = 7..=16;
        /// Nor for much longer than half an hour of play.
        const MOST_MIN: u64 = 32 * WEATHER_MINUTES_PER_REAL_MINUTE;
        let odds = Sort::Dust.percent() * at.mix.lean.of_sort(Sort::Dust) / 100;
        p.weather.kind == Kind::Haze
            && p.weather.sort() != Some(Sort::Strong)
            && p.partner.is_none()
            && HOURS.contains(&at.hour)
            && self.hours.play_min(p.start_min, p.end_min) <= MOST_MIN
            && from.each().all(|(w, _)| !w.kind.is_wet())
            && flow::brings_dust(at.min, odds)
            && self.versions(Kind::Haze).any(Weather::is_sandstorm)
    }

    /// The haze `p` as a sandstorm, for 18 to 24 minutes of play at least.
    fn as_sandstorm(&self, mut p: Planned) -> Planned {
        let least = (18 + flow::dust_lasts(p.start_min) * 6 / 99) * WEATHER_MINUTES_PER_REAL_MINUTE;
        p.end_min = p.end_min.max(p.start_min + self.hours.lasting(p.start_min, least));
        p.spell.end_min = p.spell.end_min.max(p.end_min);
        p.weather = Weather { kind: Kind::Haze, hash: hash::SANDSTORM };
        p
    }

    /// As [`Engine::draw_on`], but for the sandstorms: mostly the sky before goes over into it ([`crate::flow`]).
    #[allow(clippy::too_many_arguments)]
    fn draw_flowing(&mut self, spell: Spell, first: Option<Kind>, from: Parts, out: Kind, at: Here, since: Option<i64>) -> Option<Planned> {
        let calm = too_stormy(since, at.min);
        if let Some(drawn) = self.draw_storm(spell.kind, from, out, at, calm) {
            return Some(self.put(spell, drawn, from, at, since));
        }
        let mixed = self.draw_mixed(from.each());
        // (With one weather before it and one now there is nothing to pass on.)
        let alone = from.with.is_none() && !mixed;
        let flows = self.rng.chance(flow::strength(spell.start_min));
        if flows && !alone && self.mixes() > 0 {
            if let Some(drawn) = self.draw_linked(spell.kind, first, from, at, mixed, calm) {
                return Some(self.put(spell, drawn, from, at, since));
            }
        }
        let k = first.or_else(|| self.draw_out_of(from, out, spell.kind, at, calm, false, Draw::Any))?;
        let weather = self.draw_version(k, at);
        if flows && !mixed {
            // One that mixes more than others comes with what was there beside it, a storm with clouds say.
            let (kept, mix) = (self.as_let_in(from.main, at), at.mix);
            let beside = self.rng.below(1_000) < flow::more_mixed(mix.mixes, k)
                && kept.kind != k
                && at.air.has(kept)
                && fits_in(kept.kind, spell.kind, at.hour, mix, calm);
            let drawn = if beside { self.join(kept, weather, true) } else { weather.into() };
            return Some(self.put(spell, drawn, from, at, since));
        }
        let mixed = if flows { mixed } else { self.draw_mixed([(weather, 1.0)].into_iter()) };
        let partner = if mixed { self.draw_partner(weather, spell.kind, at, calm, false) } else { None };
        Some(self.put(spell, Drawn { partner, ..weather.into() }, from, at, since))
    }

    /// Now and then a storm or heavy rain builds up straight out of a sunny sky: it shows beside the sun and grows,
    /// and mostly takes over then. Sometimes it is there in one go, slowly.
    fn draw_storm(&mut self, spell: SpellKind, from: Parts, out: Kind, at: Here, calm: bool) -> Option<Drawn> {
        let sun: f32 = from.each().filter(|(w, _)| w.kind.is_fair()).map(|(_, share)| share).sum();
        if !out.is_fair() || sun < 0.5 || calm {
            return None;
        }
        let odds = flow::out_of_the_sun(spell, self.unrest.of_most()) * hour_percent(Kind::Thunderstorm, at.hour) / 100;
        let odds = if at.sudden == 1.0 { odds } else { (odds as f64 * at.sudden) as u64 };
        if self.rng.below(10_000) >= odds {
            return None;
        }
        let mix = at.mix;
        // (As in a changeable spell, where this one has none to speak of.)
        let of = if spell == SpellKind::StormSystem { spell } else { SpellKind::Mixed };
        let weight = |k: Kind| if flow::storms(k) { spell_weight(of, k, at.hour, mix) } else { 0 };
        let table: Vec<(Kind, u64)> = self.available.iter().map(|&k| (k, weight(k))).collect();
        let k = self.rng.pick(&table)?;
        let weather = self.draw_version(k, at);
        if mix.mixes == 0 || turned_off(out, spell, mix) || self.rng.chance(25) {
            return Some(Drawn { slow: true, ..weather.into() });
        }
        let main = self.as_let_in(from.each().find(|(w, _)| w.kind == out)?.0, at);
        let (percent, swing) = (self.rng.between(42, 52) as u8, self.rng.between(34, 46) as u8);
        Some(Drawn { partner: Some(Partner { weather, percent, swing, seed: 0 }), grows: 40, ..main.into() })
    }

    /// A sky that has a weather of the one before (`from`): one of a mix alone, or, if it is to be `mixed`, one
    /// that was there with a new one. `None` if none of those there can stay.
    #[allow(clippy::too_many_arguments)]
    fn draw_linked(&mut self, kind: SpellKind, first: Option<Kind>, from: Parts, at: Here, mixed: bool, calm: bool) -> Option<Drawn> {
        let (mix, comes) = (at.mix, self.kinds(at.air));
        let own = |k: Kind| base_weight(kind, k, mix) > 0;
        // How well one that is there goes with the spell (percent).
        let stays = |k: Kind| match () {
            // (Nor fog that the sun burns off soon, nor one that is only for another season.)
            _ if !comes.contains(&k) || !fits_in(k, kind, at.hour, mix, calm) || mix.burns(k, kind, at.hour + 2) => 0,
            _ if base_weight(kind, k, mix) >= 100 => 100,
            _ if k.is_wet() && (kind.is_bright() || kind == SpellKind::LongGrey) => 20,
            _ => 70,
        };
        let by_share = |share: f32, percent: u64| (share * 1_000.0) as u64 * percent;
        if from.with.is_some() && !mixed {
            // The more a weather keeps to itself, the likelier it is that one.
            let alone = |k: Kind| if own(k) { (stays(k) as f64 / flow::willing(k)) as u64 } else { 0 };
            let table: Vec<(Weather, u64)> = from.each().map(|(w, share)| (w, by_share(share, alone(w.kind)))).collect();
            if let Some(w) = self.rng.pick(&table) {
                return Some(Drawn { lasts: 50, ..self.as_let_in(w, at).into() });
            }
        }
        let table: Vec<(Weather, u64)> = from.each().map(|(w, share)| (w, by_share(share, stays(w.kind)))).collect();
        let kept = self.rng.pick(&table)?;
        let kept = self.as_let_in(kept, at);
        if !self.rng.chance(stays(kept.kind)) {
            return None;
        }
        // (One of the two is the spell's own: no rain by itself in a fair one.)
        let there = |k: Kind| from.each().any(|(w, _)| w.kind == k) || !own(k) && !own(kept.kind);
        let weight = |k: Kind| if there(k) || !fits_in(k, kind, at.hour, mix, calm) { 0 } else { joins(kept.kind, k, kind, at.hour, mix) };
        let table: Vec<(Kind, u64)> = comes.iter().map(|&k| (k, weight(k))).collect();
        let k = first.filter(|&k| kept.kind.is_fair() && !there(k)).or_else(|| self.rng.pick(&table))?;
        let new = self.draw_version(k, at);
        // The stronger one is one that the spell has, and of two far apart mostly the brighter.
        let new_leads = match () {
            _ if !own(k) => false,
            _ if !own(kept.kind) => true,
            _ if kept.kind.level().abs_diff(k.level()) < 3 => self.rng.chance(55),
            _ => self.rng.chance(if k.level() < kept.kind.level() { 80 } else { 20 }),
        };
        Some(self.join(kept, new, new_leads))
    }

    /// A mix of a weather that was there with a `new` one, which mostly grows a little.
    fn join(&mut self, kept: Weather, new: Weather, new_leads: bool) -> Drawn {
        let (main, with) = if new_leads { (new, kept) } else { (kept, new) };
        let partner = self.draw_shares(main.kind, with);
        // (Of what goes on in the next sky, each has less time. The sun and a storm keep to theirs.)
        let lasts = if flow::storms(kept.kind) && new.kind.is_fair() || kept.kind.is_fair() && flow::storms(new.kind) { 100 } else { 70 };
        Drawn { partner: Some(partner), lasts, grows: if new_leads { -3 } else { 3 }, ..main.into() }
    }

    /// `k` as the spell's weather from `at` on, out of `from`, as a mix now and then. `passing`: a short one, on
    /// the way back to the plan.
    fn draw_weather(&mut self, spell: Spell, k: Kind, from: Parts, at: Here, since: Option<i64>, passing: bool, dry: bool) -> Planned {
        let weather = self.draw_version(k, at);
        let mixed = !passing && self.draw_mixed([(weather, 1.0)].into_iter());
        let partner = if mixed { self.draw_partner(weather, spell.kind, at, too_stormy(since, at.min), dry) } else { None };
        self.put(spell, Drawn { partner, passing, ..weather.into() }, from, at, since)
    }

    /// A weather as drawn for `at`, for a time drawn now, with a fade that fits it and the way there from `from`.
    fn put(&mut self, mut spell: Spell, drawn: Drawn, from: Parts, at: Here, since: Option<i64>) -> Planned {
        let Drawn { weather, partner, lasts, grows, slow, passing } = drawn;
        let (min, hours, k) = (at.min, self.hours, weather.kind);
        let (lo, hi) = self.tuning.variance.usual_minutes();
        let mut end = min;
        if passing {
            end += hours.lasting(min, self.rng.between(lo, (lo + hi) / 2));
            spell.end_min = spell.end_min.max(end);
        } else {
            let minutes = self.tuning.weather_minutes(k, spell.kind, &mut self.rng);
            end += hours.lasting(min, (minutes * lasts / 100).max(lo.min(minutes)));
            // No scrap of a weather at the end of a spell: one ending within the last two hours
            // runs to the end; with less than two hours left, the spell runs on for two.
            let tail = |min: i64| hours.lasting(min, MIN_TAIL_MIN as u64);
            spell.end_min = spell.end_min.max(min + tail(min));
            if spell.end_min - end < tail(end) {
                end = spell.end_min;
            }
        }
        // Rain and storms: hardly ever one stretch without an end.
        if let Some(since) = stormy_since(since, k, min) {
            end = end.min(since + flow::longest_rain(since));
        }
        let end_min = end.max(min + 1);
        let partner = partner.map(|p| if grows == 0 { p } else {
            // Of so many ways to wander, the one that takes the other weather up (or down) the most by then.
            let up = |p: &Partner| (p.share_at(end_min) - p.share_at(min)) * grows.signum() as f32;
            let ways = (0..grows.abs()).map(|_| Partner { seed: self.rng.next_u64() as u32, ..p });
            ways.max_by(|a, b| up(a).total_cmp(&up(b))).unwrap_or(p)
        });
        let left_min = hours.play_min(min, end_min);
        let (_, most_ms) = self.tuning.most_ms(left_min);
        let mut fade_ms = self.draw_fade(min, end_min);
        if slow && !self.mixes_given_up {
            fade_ms = fade_ms.max(hours.clock_ms(min, most_ms.min(self.rng.between(OUT_OF_THE_SUN_MS.0, OUT_OF_THE_SUN_MS.1))));
        }
        let p = Planned { spell, weather, partner, start_min: min, end_min, fade_ms };
        // A longer way takes longer, so that the sky doesn't rush.
        let way = from.way_to(&p);
        let longer = ((fade_ms as f64 * way.len() as f64) as u64).min(hours.clock_ms(min, most_ms));
        let least = hours.clock_ms(min, self.tuning.least_ms(left_min, &way));
        Planned { fade_ms: fade_ms.max(longer).max(least), ..p }
    }

    /// Changes to `k` now, out of turn (a development key): what comes after is planned afresh.
    fn change_to(&mut self, spell: Spell, k: Kind, l: &Look) -> Act {
        self.planned.clear();
        let at = At { min: l.clock_min, hour: l.hour };
        let from = Parts::at(self.current.unwrap_or(k.into()), self.partner, l.clock_min);
        let at = self.here(spell, at);
        let p = self.draw_weather(spell, k, from, at, self.stormy_since, false, false);
        self.turn_to(p);
        self.blend_in(l)
    }

    /// Out of the sky a mission left (`sky`), to the plan: to the weather that it has by the time the change is
    /// done, so that all after that comes when it was told. The change takes as long as any other. Only where
    /// the mission's own sky is gone already, and the sky has jumped, is it always a slow one. A weather that
    /// can't come straight out of that sky (a storm over a clear one; with `dry`, any rain) doesn't: another
    /// leads to it.
    fn after_mission(&mut self, l: &Look, sky: Kind, dry: bool) -> Act {
        let now = l.clock_min;
        let (play_ms, least_ms, most_ms) = if self.theirs_left {
            // As long as any other, to a weather with all the time for it.
            let most_ms = if self.mixes_given_up { self.tuning.blend_ms().1 } else { self.tuning.slowest_ms() };
            (self.tuning.fade_ms(u64::MAX, &mut self.rng).min(most_ms), self.tuning.blend_ms().0, most_ms)
        } else {
            let (least_ms, most_ms) = self.tuning.after_mission_ms();
            (self.rng.between(least_ms, most_ms), least_ms, most_ms)
        };
        let fade_ms = self.hours.clock_ms(now, play_ms);
        let there = now + (fade_ms / self.tuning.minute_ms()) as i64;
        self.catch_up(there);
        self.spell = self.spell.map(|spell| starting_by(spell, now, &mut self.planned));
        let there_is = self.spell.zip(self.current).filter(|_| now < self.current_end_min);
        let comes = there_is.is_some_and(|(_, w)| sky == w.kind || develops(sky, w.kind) && !(dry && w.kind.is_wet()));
        if comes {
            self.partner = self.partner.filter(|p| !(dry && p.weather.kind.is_wet()));
        } else {
            if let Some((spell, weather)) = there_is {
                let (start_min, end_min, partner) = (now - 1, self.current_end_min, self.partner);
                self.planned.push_front(Planned { spell, weather, partner, start_min, end_min, fade_ms: self.fade_ms.max(1) });
            }
            if !self.move_on(sky, After::Theirs { dry }, At { min: now, hour: l.hour }) {
                return Act::Nothing;
            }
            // As with any slow change, the weather itself is there for half as long again.
            self.current_end_min = self.current_end_min.max(now + (there - now) / 2 * 3);
            self.spell = self.spell.map(|s| Spell { end_min: s.end_min.max(self.current_end_min), ..s });
        }
        (self.start_min, self.fade_ms) = (now, fade_ms);
        let act = self.blend_in_over(l, Some((least_ms, most_ms)));
        if let Some(b) = &mut self.blend {
            b.after_mission = true;
        }
        act
    }

    /// Starts the blend to the weather now, unless it is up already.
    fn blend_in(&mut self, l: &Look) -> Act {
        self.blend_in_over(l, None)
    }

    /// The same over so many real ms at least and at most, however fast the game's clock runs.
    fn blend_in_over(&mut self, l: &Look, takes_ms: Option<(u64, u64)>) -> Act {
        let (Some(spell), Some(k)) = (self.spell, self.current) else { return Act::Nothing };
        if self.is_shown() {
            return Act::Nothing;
        }
        // (Out of a blend under way, from what the sky mostly shows.)
        let from = match (self.held.filter(|_| self.blend.is_none()), self.mixing) {
            (Some(_), Some(m)) => way_out(m.main, Some((m.with, m.share)), k, self.partner).hash,
            (Some(w), None) => w.hash,
            _ => l.shown(),
        };
        let (start_min, end_min) = (on_time(self.start_min, l.clock_min), self.current_end_min);
        let now = Planned { spell, weather: k, partner: self.partner, start_min, end_min, fade_ms: self.fade_ms };
        let (with, _, mut due) = self.change(l.sky(), from, &now);
        if let Some((least_ms, most_ms)) = takes_ms {
            due.least_ms = due.least_ms.max(least_ms);
            due.most_ms = most_ms.max(due.least_ms);
        }
        // As fast as has it done when the plan does, at the speed the clock has.
        let fade_ms = self.minute_ms.map_or_else(|| self.hours.play_ms(start_min, due.len_ms), |ms| due.len_ms * ms / due.minute_ms);
        self.blend_from(l, from, k, with, fade_ms.clamp(due.least_ms, due.most_ms));
        let b = self.blend.as_mut().expect("just begun");
        b.due = Some(due);
        b.step(l.now_ms)
    }

    /// Holds the weather now at once.
    fn snap_in(&mut self, l: &Look) -> Act {
        let Some(k) = self.current else { return Act::Nothing };
        self.be_on(l, k, self.partner.map(|p| (p.weather, p.share_at(l.clock_min))))
    }

    /// Switches the engine off (it lets go) or on again.
    pub fn set_on(&mut self, on: bool, l: &Look) -> Act {
        self.on = on;
        if on {
            self.idle = Idle::Running;
            self.spell = None; // a fresh spell at the next tick
            self.planned.clear();
            Act::Nothing
        } else {
            self.idle = Idle::Off;
            if self.let_go(l) { Act::Release } else { Act::Nothing }
        }
    }

    /// Development: the next weather now.
    pub fn next_now(&mut self, l: &Look) -> Act {
        if !self.on || l.busy || l.quiet {
            return Act::Nothing;
        }
        self.settle_until = None;
        let spell = self.spell.unwrap_or_else(|| self.draw_spell(SpellKind::Mixed, l.clock_min, false));
        let from = self.current.map_or(Kind::Clouds, |w| w.kind);
        let calm = too_stormy(self.stormy_since, l.clock_min);
        let at = self.here(spell, At { min: l.clock_min, hour: l.hour });
        match self.draw_next(spell.kind, from, at, calm, false, Draw::Any) {
            Some(k) => self.change_to(spell, k, l),
            None => Act::Nothing,
        }
    }

    /// Development: a storm system now, starting with `k`.
    pub fn storm_now(&mut self, l: &Look, k: Kind) -> Act {
        if !self.on || l.busy || l.quiet || !self.available.contains(&k) {
            return Act::Nothing;
        }
        self.settle_until = None;
        let spell = self.draw_spell(SpellKind::StormSystem, l.clock_min, false);
        self.change_to(spell, k, l)
    }

    /// Development: end the spell now; the next is of the other sort (fair or light <-> unsettled).
    pub fn new_spell_now(&mut self, l: &Look) -> Act {
        if !self.on || l.busy || l.quiet {
            return Act::Nothing;
        }
        let climate = self.climate(l.clock_min);
        let kind = match self.spell.map(|s| s.kind) {
            Some(k) if k.is_bright() => if self.draw_system(climate.storms) { SpellKind::StormSystem } else { SpellKind::Mixed },
            _ => self.draw_bright(climate.fair),
        };
        let spell = self.draw_spell(kind, l.clock_min, false);
        let from = self.held.map(|w| w.kind).or_else(|| Kind::of_sky(l.shown())).unwrap_or(Kind::Sunny);
        let calm = too_stormy(self.stormy_since, l.clock_min);
        let at = self.here(spell, At { min: l.clock_min, hour: l.hour });
        let first = self.clouds_first(kind, from, l.hour).or_else(|| self.draw_next(kind, from, at, calm, false, Draw::Any));
        match first {
            Some(k) => self.change_to(spell, k, l),
            None => Act::Nothing,
        }
    }

    /// One tick.
    pub fn tick(&mut self, l: &Look) -> Act {
        if !self.on {
            self.idle = Idle::Off;
            return Act::Nothing;
        }
        // A save loaded (the clock went back): start afresh.
        if let Some(last) = self.last_clock {
            if l.clock_min < last - CLOCK_BACK_MIN {
                self.spell = None;
                (self.current, self.partner) = (None, None);
                self.drop_hold();
                self.stormy_since = None;
                self.planned.clear();
            }
        }
        self.last_clock = Some(l.clock_min);
        self.keep_seasons(l.clock_min);

        if l.busy {
            self.idle = Idle::Busy;
            self.settle_until = None;
            self.waits_since = None;
            // The mission's sky is what the weather goes on from, so nothing is there at once
            // afterwards (missions usually start on a fade).
            self.snap = false;
            self.after_mission = true;
            // It was the mission that broke it off.
            self.mix_broken = false;
            return if self.let_go(l) { Act::Release } else { Act::Nothing };
        }
        if self.idle == Idle::Busy {
            self.idle = Idle::Settling;
            self.settle_until = Some(l.now_ms + SETTLE_MS);
        }
        if let Some(until) = self.settle_until {
            if l.now_ms < until {
                self.idle = Idle::Settling;
                return Act::Nothing;
            }
            self.settle_until = None;
        }
        if l.quiet {
            // A load or a fade: whatever is gone afterwards comes back at once. Not after a
            // mission, which often ends on a fade: its sky changes as any other does.
            self.snap = !self.after_mission;
            return Act::Nothing;
        }
        if self.watch_blend(l) || self.watch_mix(l) {
            // Ours comes back from the next tick on. Before that one it is looked up whether a mission
            // runs (`crate::runtime`), so a mission's weather is not written over.
            return Act::Nothing;
        }
        let up = self.blend.is_some() || self.held.is_some() && !matches!(l.holder, Holder::Nobody | Holder::Other);
        if self.others_change && !up && !self.snap && self.forced.is_none() {
            let since = *self.waits_since.get_or_insert(l.now_ms);
            if l.now_ms.saturating_sub(since) < MOST_WAIT_MS {
                self.idle = Idle::Settling;
                return Act::Nothing;
            }
        } else {
            self.waits_since = None;
        }
        let after_mission = std::mem::take(&mut self.after_mission);
        self.idle = Idle::Running;
        let snap = std::mem::take(&mut self.snap);
        // (A load breaks one off too, behind its dark screen. And where something else holds a weather
        // now, a menu or a script, that did it, not the game.)
        if std::mem::take(&mut self.mix_broken) && !snap && l.holder != Holder::Other {
            self.mix_breaks += 1;
            if self.mix_breaks >= MIX_BREAKS {
                self.give_up_mixes();
            }
        }

        // A forced weather: blend to it once (quickly), then keep holding it.
        if let Some(k) = self.forced {
            if let Some(b) = self.blend {
                return self.blend_on(l, b);
            }
            (self.current, self.partner) = (Some(k), self.forced_partner);
            if self.is_shown() && !matches!(l.holder, Holder::Nobody | Holder::Other) {
                return self.stay(l);
            }
            self.drop_hold();
            self.current_end_min = i64::MAX;
            if snap {
                return self.snap_in(l);
            }
            let with = self.partner.map(|p| (p.weather, p.share_at(l.clock_min)));
            return self.blend_from(l, l.shown(), k, with, FORCED_BLEND_MS);
        }

        let at = At { min: l.clock_min, hour: l.hour };
        // The sky there is, where none of our weathers is up, and whether rain has to wait: right after
        // a mission it does, over a clear or cloudy sky the mission left (see [`no_rain_yet`]).
        let sky = Kind::of_sky(l.shown()).unwrap_or(Kind::Sunny);
        let dry = after_mission && no_rain_yet(sky);
        // The first spell. Coming in, it is there at once, somewhere in its course.
        let Some(spell) = self.spell else {
            self.planned.clear();
            if snap {
                let kind = self.draw_spell_kind(None, l.clock_min);
                let spell = self.draw_spell(kind, l.clock_min, true);
                let here = self.here(spell, at);
                if let Some(k) = pick_any(kind, l.hour, here.mix, &self.kinds(here.air), &mut self.rng) {
                    let p = self.draw_weather(spell, k, k.into(), here, None, false, false);
                    self.turn_to(p);
                    return self.snap_in(l);
                }
            }
            if after_mission {
                return self.after_mission(l, sky, dry);
            }
            let from = self.held.map_or(sky, |w| w.kind);
            return if self.move_on(from, After::Theirs { dry: dry && self.held.is_none() }, at) { self.blend_in(l) } else { Act::Nothing };
        };
        // A blend in progress: a step, or done and held.
        if let Some(b) = self.blend {
            return self.blend_on(l, b);
        }

        // Our hold is gone (a load, a mission's weather): back to the spell's weather.
        if self.held.is_some() && matches!(l.holder, Holder::Nobody | Holder::Other) {
            self.drop_hold();
        }
        let weather = self.current.unwrap_or(Kind::Clouds.into());
        let k = weather.kind;
        // Fog still hanging about at 10 o'clock is done.
        if any_burns_off(k, self.partner, spell.kind) && sun_burns(at) {
            self.current_end_min = self.current_end_min.min(l.clock_min);
        }
        // The weather's time is up: the next.
        let over = l.clock_min >= self.current_end_min;
        if self.held.is_some() {
            let parts = Parts { main: weather, with: self.mixing.map(|m| (m.with, m.share)) };
            let at = At { min: on_time(self.current_end_min, l.clock_min), ..at };
            // Not over a timed change of something else's: a mission's ends in a hold of its own (see
            // [`Engine::is_done`]).
            let waited = l.clock_min.saturating_sub(self.current_end_min);
            let over = over && !(self.others_change && waited < (MOST_WAIT_MS / self.tuning.minute_ms()) as i64);
            return if over && self.move_on(parts, After::Ours(self.current_end_min), at) { self.blend_in(l) } else { self.stay(l) };
        }
        if snap {
            // Coming in on the weather already running (a save loaded): it is there at once.
            // Nobody saw the weather before it, so it needn't come out of that one.
            self.catch_up(l.clock_min);
            let (spell, w) = (self.spell.unwrap_or(spell), self.current.unwrap_or(weather));
            if l.clock_min >= self.current_end_min || any_burns_off(w.kind, self.partner, spell.kind) && sun_burns(at) {
                self.move_on(Parts::at(w, self.partner, l.clock_min), After::Ours(self.current_end_min), at);
            }
            return self.snap_in(l);
        }
        if after_mission {
            return self.after_mission(l, sky, dry);
        }
        // The sky is someone else's now (a menu's or a script's). A weather that can't come straight out
        // of it (a storm over a clear sky) doesn't: another leads back to it.
        if !over {
            self.fade_ms = match self.fade_ms {
                0 => self.draw_fade(l.clock_min, self.current_end_min), // not known: from before a restart
                ms => self.fade_cut(ms, l.clock_min, self.current_end_min),
            };
            if sky == k || develops(sky, k) && !(dry && k.is_wet()) {
                self.partner = self.partner.filter(|p| !(dry && p.weather.kind.is_wet()));
                return self.blend_in(l);
            }
            let (start_min, end_min, partner) = (l.clock_min - 1, self.current_end_min, self.partner);
            self.planned.push_front(Planned { spell, weather, partner, start_min, end_min, fade_ms: self.fade_ms });
        }
        self.move_on(sky, After::Theirs { dry }, at);
        self.blend_in(l)
    }
}

// ------------------------------------------------------------------------------------------------
// Seasons
// ------------------------------------------------------------------------------------------------

pub const WINTER: u32 = 0x3EAC_282A; // joaat("winter")
pub const SPRING: u32 = 0x6A4F_DBC9; // joaat("spring")
pub const SUMMER: u32 = 0x91F6_D955; // joaat("summer")
pub const AUTUMN: u32 = 0x6C51_F409; // joaat("autumn")

/// A season and one of its weather cycles, as the game's season script sets them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Season {
    pub season: u32,
    pub cycle: u32,
    pub name: &'static str,
}

/// The game's own (season, cycle) pairs for chapters 1 to 5.
pub const SEASONS: [Season; 5] = [
    Season { season: WINTER, cycle: 0xD74C_17E3, name: "Winter (chapter 1)" },
    Season { season: SPRING, cycle: 0x011C_FBC6, name: "Spring (chapter 2)" },
    Season { season: SPRING, cycle: 0x6F9D_6D8A, name: "Spring (chapter 3)" },
    Season { season: SUMMER, cycle: 0xE402_EEEA, name: "Summer (chapter 4)" },
    Season { season: AUTUMN, cycle: 0xB0F3_4E0C, name: "Autumn (chapter 5)" },
];

/// Chapter 1's season.
pub const CHAPTER_ONE: Season = SEASONS[0];

/// The story flag set when each chapter is reached (latest first), and that chapter's season:
/// the table the game's own season script uses (as VIper's Weather Fix found it).
pub const CHAPTER_FLAGS: [(u32, u8, Season); 5] = [
    (0x9817_5B29, 5, SEASONS[4]),
    (0x47B0_3A5C, 4, SEASONS[3]),
    (0x35C1_167E, 3, SEASONS[2]),
    (0x63F7_F2EB, 2, SEASONS[1]),
    (0x0161_2DBB, 1, SEASONS[0]),
];

/// The chapter reached and its season: the furthest chapter whose flag `is_set` says is set,
/// else the chapter whose season the game is on, else `None` (before chapter 1, or a season of
/// a mission's own).
pub fn chapter_season(mut is_set: impl FnMut(u32) -> bool, season: u32, cycle: u32) -> Option<(u8, Season)> {
    CHAPTER_FLAGS
        .iter()
        .find(|(flag, _, _)| is_set(*flag))
        .or_else(|| CHAPTER_FLAGS.iter().find(|(_, _, s)| s.season == season && s.cycle == cycle))
        .map(|&(_, n, s)| (n, s))
}

pub fn season_name(season: u32, cycle: u32) -> &'static str {
    if let Some(s) = SEASONS.iter().find(|s| s.season == season && s.cycle == cycle) {
        return s.name;
    }
    match season {
        WINTER => "Winter (start-up cycle)",
        SPRING => "Spring (other cycle)",
        SUMMER => "Summer (other cycle)",
        AUTUMN => "Autumn (other cycle)",
        0 => "not loaded",
        _ => "unknown",
    }
}

/// In-game minutes from the game's date (its months count from 0) and clock.
pub fn clock_minutes(year: u32, month: u32, day: u32, hour: u32, minute: u32) -> i64 {
    // Days in the calendar, with the year taken from March on: a leap day then comes last.
    let (y, m) = if month < 2 { (year as i64 - 1, month as i64 + 10) } else { (year as i64, month as i64 - 2) };
    let days = y * 365 + y.div_euclid(4) - y.div_euclid(100) + y.div_euclid(400) + (153 * m + 2) / 5 + day as i64;
    days * 1440 + hour as i64 * 60 + minute as i64
}

/// The day of these minutes: its month (from 0), its day, and which day of the week it is (0 = Monday).
pub fn calendar(minutes: i64) -> (usize, i64, usize) {
    let days = minutes.div_euclid(1440);
    // Counted from a 1 March on, in rounds of 400 years.
    let since = (days - 1).rem_euclid(146_097);
    let year = (since - since / 1_460 + since / 36_524 - since / 146_096) / 365;
    let of_year = since - (365 * year + year / 4 - year / 100);
    let m = (5 * of_year + 2) / 153;
    ((m as usize + 2) % 12, of_year - (153 * m + 2) / 5 + 1, (days + 1).rem_euclid(7) as usize)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    /// Hurricanes allowed, no sunny breaks.
    const PLAIN: Mix = Mix { hurricanes: true, sunny: SunnyBreaks::Off, mixes: 0, fog_lasts: false, lean: Lean::EVEN };
    const SUNNY: Mix = Mix { sunny: SunnyBreaks::Normal, ..PLAIN };

    fn tuning(v: Variance) -> Tuning {
        Tuning::new(v, true, 40, (480, 5760), false)
    }

    fn look(now: u64, min: i64, busy: bool, holder: Holder) -> Look {
        Look { now_ms: now, clock_min: min, busy, quiet: false, from: hash::SUNNY, to: hash::SUNNY, blend: 0.0, holder, hour: 12 }
    }

    #[test]
    fn the_calendar_gives_the_day_back() {
        // A Tuesday, and every day of eight years after it.
        assert_eq!(calendar(1_062_150_358), (7, 27, 1));
        assert_eq!(calendar(clock_minutes(2024, 1, 29, 23, 59)), (1, 29, 3));
        let mut weekday = 1;
        for year in 2020..2028 {
            for month in 0..12u32 {
                for day in 1..=28 {
                    let minutes = clock_minutes(year, month, day, 13, 5);
                    let (m, d, w) = calendar(minutes);
                    assert_eq!((m, d), (month as usize, day as i64), "{year}");
                    if day > 1 {
                        assert_eq!(w, (weekday + 1) % 7);
                    }
                    weekday = w;
                }
            }
        }
    }

    #[test]
    fn hashes_are_the_joaat_of_the_names() {
        fn joaat(s: &str) -> u32 {
            let mut h: u32 = 0;
            for b in s.to_ascii_lowercase().bytes() {
                h = h.wrapping_add(b as u32);
                h = h.wrapping_add(h << 10);
                h ^= h >> 6;
            }
            h = h.wrapping_add(h << 3);
            h ^= h >> 11;
            h.wrapping_add(h << 15)
        }
        assert_eq!(joaat("winter"), WINTER);
        assert_eq!(joaat("spring"), SPRING);
        assert_eq!(joaat("summer"), SUMMER);
        assert_eq!(joaat("autumn"), AUTUMN);
        assert_eq!(joaat("sunny"), hash::SUNNY);
        assert_eq!(joaat("thunderstorm"), hash::THUNDERSTORM);
        assert_eq!(joaat("hurricane"), hash::HURRICANE);
        assert_eq!(joaat("rain"), hash::RAIN);
        assert_eq!(joaat("am_haze"), hash::HAZE);
        assert_eq!(joaat("highpressure"), hash::HIGH_PRESSURE);
        assert_eq!(joaat("am_scattered_clouds"), hash::SCATTERED_CLOUDS);
        assert_eq!(joaat("am_mixed"), hash::MIXED_SKY);
        assert_eq!(joaat("am_mixed_heavy"), hash::MIXED_HEAVY);
        assert_eq!(joaat("am_shower_clear_sp"), hash::SHOWER_CLEAR);
        assert_eq!(joaat("am_shower_mixed_sp"), hash::SHOWER_MIXED);
        // These are types the game has.
        for k in [Kind::HighPressure, Kind::ScatteredClouds, Kind::MixedSky, Kind::MixedHeavy, Kind::ShowerClear, Kind::ShowerMixed] {
            assert!(GAME_TYPE_NAMES.iter().any(|n| joaat(n) == k.hash()), "{k:?}");
        }
        assert_eq!(joaat("am_heavyrain"), hash::HEAVY_RAIN);
        assert_eq!(joaat("am_thunder_lightning"), hash::THUNDER_LIGHTNING);
        assert_eq!(hash_name(hash::HAZE), "am_haze");
        assert_eq!(hash_name(hash::LIGHT_OVERCAST), "am_overcast_bright");
        assert_eq!(hash_name(hash::HEAVY_RAIN), "am_heavyrain");
        assert_eq!(hash_name(hash::THUNDER_LIGHTNING), "am_thunder_lightning");
    }

    #[test]
    fn the_games_own_skies_are_told_apart() {
        for n in GAME_TYPE_NAMES {
            assert!(Kind::of_sky(joaat(n)).is_some(), "{n}");
        }
        assert_eq!(Kind::of_sky(joaat("am_highpressure_su")), Some(Kind::HighPressure));
        assert_eq!(Kind::of_sky(joaat("am_scattered_clouds_sp")), Some(Kind::ScatteredClouds));
        assert_eq!(Kind::of_sky(joaat("am_mixed_heavy")), Some(Kind::MixedHeavy));
        assert_eq!(Kind::of_sky(joaat("am_shower_clear_su")), Some(Kind::ShowerClear));
        assert_eq!(Kind::of_sky(joaat("am_shower_mixed_au")), Some(Kind::ShowerMixed));
        assert_eq!(Kind::of_sky(joaat("am_shower_au")), Some(Kind::Shower));
        assert_eq!(Kind::of_sky(joaat("am_thunder_storm_au")), Some(Kind::Thunderstorm));
        // Seen in the game, and once unknown to the mod.
        assert_eq!((hash_name(0x7CA2_3E01).as_str(), Kind::of_sky(0x7CA2_3E01)), ("am_mixed_heavy_su", Some(Kind::MixedHeavy)));
        assert_eq!(Kind::of_sky(joaat("am_clear_cool_au")), Some(Kind::Clear));
        assert_eq!(Kind::of_sky(joaat("am_drizzle_w")), Some(Kind::Drizzle));
        assert_eq!(Kind::of_sky(0), None);
        for k in Kind::ALL {
            assert_eq!(Kind::of_sky(k.hash()), Some(k));
        }
    }

    #[test]
    fn game_type_names() {
        assert_eq!(hash_name(joaat("am_thunder_storm")), "am_thunder_storm");
        assert_eq!(joaat("am_rain"), 0x2F55_E2BE);
        assert_eq!(joaat("am_thunder_storm"), 0xFA4D_667F);
        assert_eq!(hash_name(0x1234_5678), "0x12345678");
    }

    #[test]
    fn every_kind_round_trips() {
        for k in Kind::ALL {
            assert_eq!(Kind::from_hash(k.hash()), Some(k));
            assert_eq!(Kind::parse(k.name()), Some(k));
        }
        assert_eq!(Kind::parse("dark_overcast"), Some(Kind::DarkOvercast));
    }

    #[test]
    fn every_version_round_trips() {
        // All the game has but spring's showers under an open sky, which stand for the general ones.
        let named = |n: &&&str| taken_apart(n).1.is_some() || taken_apart(n).2.is_some();
        assert_eq!((GAME_TYPE_NAMES.iter().filter(named).count(), Weather::versions().count()), (119, 117));
        // (Beside these the game has 13 types for its missions and one to measure colours by.)
        let all: std::collections::HashSet<u32> = GAME_TYPE_NAMES.iter().map(|n| joaat(n)).collect();
        assert_eq!((all.len(), GAME_TYPE_NAMES.iter().filter(|n| n.starts_with("am_")).count()), (155, 139));
        for w in Weather::versions().chain(Kind::ALL.map(Weather::from)) {
            assert_eq!((Weather::from_hash(w.hash), Weather::parse(&w.name())), (Some(w), Some(w)), "{}", w.name());
            assert!(Kind::of_sky(w.hash) == Some(w.kind));
        }
        // The sandstorm has its own name, though the plan has it as a haze.
        let dust = Weather::parse("Sandstorm").unwrap();
        assert_eq!((dust.kind, dust.hash, dust.sort(), dust.name().as_str()), (Kind::Haze, hash::SANDSTORM, Some(Sort::Dust), "Sandstorm"));
        let rain = Weather::parse("rain_summer").unwrap();
        assert_eq!((rain.kind, rain.hash, rain.name().as_str()), (Kind::Rain, joaat("am_rain_su"), "Rain (summer)"));
        assert_eq!(Weather::from_hash(joaat("am_thunder_storm_au")).unwrap().name(), "Thunderstorm (autumn)");
        assert_eq!(Weather::from_hash(hash::SHOWER_CLEAR), Some(Kind::ShowerClear.into()));
        for none in ["Hail (summer)", "Dark overcast (spring)", "Rain (winter)", "summer"] {
            assert_eq!(Weather::parse(none), None, "{none}");
        }
        assert_eq!(Weather::from_hash(joaat("am_rain")), None);
        for (theirs, ours) in [
            ("am_shower_thin_su", "Shower (thin, summer)"),
            ("am_thunder_thick_au", "Thunder (thick, autumn)"),
            ("am_haze_cool_su", "Heat haze (cool, summer)"),
            ("am_highpressure_cool", "High pressure (cool)"),
            ("am_clear_w", "Clear (winter)"),
            ("am_mixed_heavy_su", "Heavy mixed sky (summer)"),
            ("am_overcast_light", "Light overcast (thin)"),
            ("am_patchymist_w", "Misty (patchy, winter)"),
            ("am_veryfoggy", "Fog (dense)"),
            ("am_seafog_sp", "Fog (sea, spring)"),
            ("am_veryhaze_su", "Heat haze (strong, summer)"),
            ("am_convection_su", "Scattered clouds (building, summer)"),
            ("am_scattered_cool_clouds_su", "Scattered clouds (cool, summer)"),
            ("am_heavyshowera", "Shower (heavy)"),
            ("am_heavyshowerb_au", "Mixed-sky shower (heavy, autumn)"),
            ("am_shower_mixedh_sp", "Mixed-sky shower (big clouds, spring)"),
            ("am_highpressure_cooln_w", "High pressure (cool nights, winter)"),
            ("am_clear_cooln_w", "Clear (cool nights, winter)"),
        ] {
            assert_eq!(Weather::from_hash(joaat(theirs)).map(Weather::name).as_deref(), Some(ours));
        }
    }

    /// Runs the engine over `days` in-game days, a tick every 5 in-game minutes (blends finish at
    /// once). Returns the minutes per spell kind, and each weather shown in turn with its minutes
    /// (`None` = a fair spell).
    fn simulate(v: Variance, seed: u64, days: i64) -> (HashMap<SpellKind, i64>, Vec<(Option<Kind>, i64)>) {
        let mut by_spell = HashMap::new();
        let mut runs: Vec<(Option<Kind>, i64)> = Vec::new();
        for (spell, k, m) in simulate_spells(tuning(v), seed, days) {
            *by_spell.entry(spell).or_insert(0) += m;
            let shown = (spell != SpellKind::Fair).then_some(k);
            match runs.last_mut() {
                Some((k, n)) if *k == shown => *n += m,
                _ => runs.push((shown, m)),
            }
        }
        (by_spell, runs)
    }

    /// As [`simulate`], with these settings: each weather in turn, with the spell it was in.
    fn simulate_spells(tuning: Tuning, seed: u64, days: i64) -> Vec<(SpellKind, Kind, i64)> {
        let mut e = Engine::new(tuning, seed, Kind::ALL.to_vec());
        let mut runs: Vec<(SpellKind, Kind, i64)> = Vec::new();
        let (mut now, mut min) = (0u64, 1_000_000i64);
        let end = min + days * 1440;
        while min < end {
            let holder = if e.held.is_some() { Holder::Us } else { Holder::Nobody };
            let mut l = look(now, min, false, holder);
            l.hour = ((min / 60) % 24) as u32;
            let _ = e.tick(&l);
            if e.blend.is_some() {
                now += 600_000;
                let mut l2 = l;
                l2.now_ms = now;
                let _ = e.tick(&l2);
            }
            let spell = e.spell.unwrap().kind;
            let shown = e.current.unwrap().kind;
            match runs.last_mut() {
                Some((s, k, m)) if (*s, *k) == (spell, shown) => *m += 5,
                _ => runs.push((spell, shown, 5)),
            }
            min += 5;
            now += 1_000;
        }
        runs
    }

    /// The settings as shipped.
    fn shipped() -> Tuning {
        Tuning { fair_share: 25, ..tuning(Variance::High) }.with_sun(20, SunnyBreaks::Normal).with_long(LongSpells::Rare).with_fades(Fades::Varied).with_mixes(33)
    }

    /// Puts `e` in a long spell from now on.
    fn settle_in(e: &mut Engine, kind: SpellKind, l: &Look) {
        let spell = e.draw_spell(kind, l.clock_min, false);
        let k = pick_any(kind, l.hour, e.tuning.mix, &Kind::ALL, &mut e.rng).unwrap();
        e.change_to(spell, k, l);
    }

    const LONG: [SpellKind; 3] = [SpellKind::LongRainy, SpellKind::LongGrey, SpellKind::LongSunny];

    /// The spells `t` gives over `days` in-game days of `day_min` weather minutes, in order.
    fn spells_of(t: Tuning, seed: u64, day_min: i64, days: i64) -> Vec<Spell> {
        let mut e = Engine { day_min, ..Engine::new(t, seed, Kind::ALL.to_vec()) };
        let (mut min, mut kind) = (0, None);
        let mut out = Vec::new();
        while min < days * day_min {
            let next = e.draw_spell_kind(kind, 0);
            let spell = e.draw_spell(next, min, false);
            out.push(spell);
            (min, kind) = (spell.end_min, Some(next));
        }
        out
    }

    #[test]
    fn a_long_spell_comes_as_often_as_set_and_lasts_half_a_day_to_two() {
        for (long, apart) in [(LongSpells::Rare, 10.0), (LongSpells::Sometimes, 4.0)] {
            for (day_min, spell_min) in [(3_600, (300, 2_700)), (5_400, (450, 2_250)), (5_400, (300, 2_700))] {
                let t = Tuning { spell_min, ..shipped() }.with_long(long);
                let spells = spells_of(t, 3, day_min, 40_000);
                let lens: Vec<f64> =
                    spells.iter().filter(|s| s.kind.is_long()).map(|s| (s.end_min - s.start_min) as f64 / day_min as f64).collect();
                let got = (40_000.0 - lens.iter().sum::<f64>()) / lens.len() as f64;
                assert!((got / apart - 1.0).abs() < 0.08, "{long:?}, {day_min}, {spell_min:?}: {got:.1} days apart");
                assert!(lens.iter().all(|d| (0.499..=2.0).contains(d)), "{lens:?}");
                let over = lens.iter().filter(|&&d| d > 1.0).count() as f64 / lens.len() as f64;
                assert!((0.10..=0.20).contains(&over), "over a day: {over:.2}");
                // Rain comes most, and none is left out.
                let count = |k: SpellKind| spells.iter().filter(|s| s.kind == k).count() as f64 / lens.len() as f64;
                let [rainy, grey, sunny] = LONG.map(count);
                assert!(rainy > sunny && rainy > grey && rainy < 0.55 && grey > 0.18 && sunny > 0.18, "{rainy:.2} {grey:.2} {sunny:.2}");
            }
        }
    }

    #[test]
    fn a_long_spell_stands_alone() {
        for (fair, light) in [(25, 20), (30, 25), (60, 20), (0, 20), (0, 0), (60, 40), (0, 100)] {
            let bright = fair + light;
            let t = Tuning { fair_share: fair, ..shipped() }.with_sun(light, SunnyBreaks::Normal).with_long(LongSpells::Sometimes);
            let kinds: Vec<SpellKind> = spells_of(t, bright + 1, 3_600, 8_000).iter().map(|s| s.kind).collect();
            for w in kinds.windows(2) {
                assert!(!(w[0].is_long() && w[1].is_long()), "{bright}: {w:?}");
                let rain_with_storms = [[SpellKind::LongRainy, SpellKind::StormSystem], [SpellKind::StormSystem, SpellKind::LongRainy]];
                assert!(!rain_with_storms.iter().any(|p| p == w), "{bright}: {w:?}");
                assert!(bright >= 100 || !(w[0].is_bright() && w[1] == SpellKind::LongSunny), "{bright}: {w:?}");
            }
            // The sort of weather the shares leave out doesn't come as a long spell either.
            assert_eq!(LONG.map(|k| kinds.contains(&k)), [bright < 100, bright < 100, bright > 0], "{fair} {light}");
        }
    }

    #[test]
    fn the_shares_hold_outside_the_long_spells() {
        for (fair, light) in [(25, 20), (30, 25), (10, 60)] {
            let t = Tuning { fair_share: fair, ..shipped() }.with_sun(light, SunnyBreaks::Normal).with_long(LongSpells::Sometimes);
            let mut by: HashMap<SpellKind, i64> = HashMap::new();
            for s in spells_of(t, 8, 5_400, 20_000) {
                *by.entry(s.kind).or_default() += s.end_min - s.start_min;
            }
            let usual: i64 = by.iter().filter(|(k, _)| !k.is_long()).map(|(_, m)| m).sum();
            for (kind, share) in [(SpellKind::Fair, fair), (SpellKind::Light, light)] {
                let got = by[&kind] as f64 * 100.0 / usual as f64;
                assert!((got - share as f64).abs() < 3.0, "{fair} {light}: {kind:?} {got:.1}%");
            }
        }
    }

    #[test]
    fn no_long_spells_when_they_are_off() {
        let off = shipped().with_long(LongSpells::Off);
        assert!(spells_of(off, 1, 3_600, 5_000).iter().all(|s| !s.kind.is_long()));
        // One under way when they are turned off lasts as long as it is planned, and no longer.
        for kind in LONG {
            let (mut e, l) = midway(1);
            settle_in(&mut e, kind, &l);
            e.spell.as_mut().unwrap().end_min += 20_000;
            e.plan(&l, PLANNED, |m| hour_at(l.clock_min + m));
            let mut new = versioned(e.tuning.with_long(LongSpells::Off), 1);
            assert!(new.restore(e.saved(), l.clock_min), "{kind:?}");
            let told = e.planned.len();
            assert!(new.planned.len() == told && new.planned.iter().zip(&e.planned).all(|(a, b)| (a.weather, a.start_min, a.end_min) == (b.weather, b.start_min, b.end_min)));
            new.plan(&l, 3 * PLANNED, |m| hour_at(l.clock_min + m));
            assert!(new.planned.len() > told && new.planned.iter().enumerate().all(|(i, p)| (p.spell.kind == kind) == (i < told)), "{:?}", new.planned);
            sound(&new, &l, hour_at, "long spells off");
            // Else it carries on, however long it is.
            for day_min in [1_000, 5_400, 1_000_000] {
                e.day_min = day_min;
                settle_in(&mut e, kind, &l);
                e.plan(&l, PLANNED, |m| hour_at(l.clock_min + m));
                let mut new = versioned(e.tuning, 1);
                assert!(new.restore(e.saved(), l.clock_min), "{kind:?}");
                assert_eq!((new.spell, &new.planned), (e.spell, &e.planned), "{kind:?}");
            }
        }
    }

    #[test]
    fn other_settings_leave_the_plan_as_it_is() {
        for seed in 0..60 {
            let (mut e, l) = midway(seed);
            e.plan(&l, PLANNED, |m| hour_at(l.clock_min + m));
            let was = e.clone();
            let (seasonal, only) = (e.seasonal.clone(), e.seasonal_only.clone());
            let same = |e: &Engine| (e.spell, e.current, e.partner, e.current_end_min, e.held, e.mixing.is_some()) == (was.spell, was.current, was.partner, was.current_end_min, was.held, was.mixing.is_some()) && e.planned == was.planned;
            e.retune(Tuning { fair_share: 60, ..e.tuning }.with_mixes(90).with_fades(Fades::Even), seasonal.clone(), only.clone());
            assert!(same(&e) && e.tuning.mixes == 90);
            // No mixes and no seasonal versions any more: those that are told come, and none after them.
            e.retune(e.tuning.with_mixes(0), Vec::new(), only);
            assert!(same(&e));
            e.plan(&l, PLANNED + 3_000, |m| hour_at(l.clock_min + m));
            let (told, new) = (was.planned.len(), e.planned.len());
            assert!(e.planned.iter().zip(&was.planned).all(|(p, w)| p == w) && new > told);
            assert!(e.planned.iter().skip(told).all(|p| p.partner.is_none() && p.weather == p.weather.kind.into()));
        }
    }

    #[test]
    fn a_weather_that_is_turned_off_lasts_until_its_time_is_up() {
        let (mut e, mut l) = midway(3);
        let spell = Spell { kind: SpellKind::StormSystem, start_min: l.clock_min - 50, end_min: l.clock_min + 900 };
        (e.spell, e.current, e.partner, e.current_end_min) = (Some(spell), Some(Kind::Hurricane.into()), None, l.clock_min + 300);
        (e.held, e.mixing, e.blend) = (e.current, None, None);
        (l.from, l.to, l.blend, l.holder) = (e.current.unwrap().hash, e.current.unwrap().hash, 0.0, Holder::Us);
        e.planned.clear();
        let mix = Mix { hurricanes: false, ..e.tuning.mix };
        e.retune(Tuning { mix, ..e.tuning }, e.seasonal.clone(), Vec::new());
        assert!(matches!(e.tick(&l), Act::Nothing) && e.blend.is_none() && e.current == Some(Kind::Hurricane.into()));
        e.plan(&l, PLANNED, |m| hour_at(l.clock_min + m));
        assert!((e.spell, e.current_end_min) == (Some(spell), l.clock_min + 300) && e.planned.iter().all(|p| p.weather.kind != Kind::Hurricane));
        // Then another one comes in, with a change like any other.
        (l.clock_min, l.now_ms) = (l.clock_min + 300, l.now_ms + 600_000);
        e.tick(&l);
        assert!(e.blend.is_some() && e.current.is_some_and(|w| w.kind != Kind::Hurricane));
    }

    #[test]
    fn a_new_forecast_begins_after_the_weather_now() {
        let mut others = 0;
        for seed in 0..30 {
            let (mut e, l) = midway(seed);
            e.plan(&l, PLANNED, |m| hour_at(l.clock_min + m));
            let was = e.clone();
            e.redraw();
            e.plan(&l, PLANNED, |m| hour_at(l.clock_min + m));
            assert_eq!((e.current, e.partner, e.current_end_min), (was.current, was.partner, was.current_end_min));
            let first = e.planned[0];
            assert!((first.start_min, first.spell.start_min) == (e.current_end_min, e.current_end_min));
            assert!(e.planned.back().unwrap().end_min > l.clock_min + PLANNED);
            others += (e.planned != was.planned) as usize;
        }
        assert_eq!(others, 30);
    }

    #[test]
    fn a_long_spell_keeps_to_its_weathers_and_keeps_changing() {
        for (kind, storms) in LONG.into_iter().zip([0.02..0.12, 0.003..0.04, 0.0002..0.03]) {
            let mut e = versioned(shipped(), 9);
            // Weather minutes in all, of rain, and of storms.
            let (mut all, mut wet, mut stormy) = (0, 0, 0);
            // Out of a storm and out of the sun, day and night.
            for (seed, from) in [Kind::Thunderstorm, Kind::Hurricane, Kind::Sunny, Kind::Fog, Kind::Clouds].into_iter().cycle().take(100).enumerate() {
                e.rng = Rng::new(seed as u64);
                let l = Look { hour: hour_at(500_000), ..look(1_000, 500_000, false, Holder::Us) };
                (e.held, e.current, e.partner) = (Some(from.into()), Some(from.into()), None);
                (e.stormy_since, e.current_end_min) = (stormy_since(None, from, l.clock_min - 100), l.clock_min);
                e.planned.clear();
                // As long as they get.
                e.spell = Some(Spell { kind, start_min: l.clock_min, end_min: l.clock_min + 2 * LONG_SPELL_DAY.1 });
                e.plan(&l, 2 * LONG_SPELL_DAY.1 - 60, |m| hour_at(l.clock_min + m));
                let weathers: Vec<Planned> = e.planned.iter().filter(|p| p.spell.kind == kind).copied().collect();
                let end = weathers.last().unwrap().end_min;
                assert!(end >= l.clock_min + 2 * LONG_SPELL_DAY.1 && weathers.len() > 10, "{kind:?}: cut short, {weathers:?}");
                let mut last = (from.into(), None);
                for p in &weathers {
                    let (k, minutes) = (p.weather.kind, p.end_min - p.start_min);
                    // Something changes each time.
                    let is = (p.weather, p.partner.map(|x| x.weather));
                    assert_ne!(is, std::mem::replace(&mut last, is), "{kind:?}");
                    // A storm now and then, else what each is about.
                    assert!(k.is_wet() <= (kind == SpellKind::LongRainy || flow::storms(k)) && k.is_fair() <= (kind == SpellKind::LongSunny), "{kind:?}: {k:?}");
                    (all, wet, stormy) = (all + minutes, wet + minutes * k.is_wet() as i64, stormy + minutes * flow::storms(k) as i64);
                }
                if kind == SpellKind::LongRainy {
                    // A break is over in minutes (the one at the very end can run on with the spell).
                    let breaks = weathers.iter().rev().skip(1).filter(|p| !p.weather.kind.is_wet());
                    assert!(breaks.into_iter().all(|p| p.end_min - p.start_min <= 480), "{weathers:?}");
                }
            }
            let share = |of: i64| of as f64 / all as f64;
            println!("{kind:?}: raining {:.3} of the time, storms {:.3}", share(wet), share(stormy));
            assert!(storms.contains(&share(stormy)) && (kind != SpellKind::LongRainy || share(wet) > 0.75), "{kind:?}: {} {}", share(wet), share(stormy));
        }
    }

    #[test]
    fn a_long_rain_comes_in_every_version() {
        let mut e = versioned(shipped(), 4);
        let spell = e.draw_spell(SpellKind::LongRainy, 0, false);
        for (k, versions) in [(Kind::Drizzle, 5), (Kind::Shower, 14), (Kind::Rain, 4)] {
            let at = e.here(spell, At { min: 0, hour: 12 });
            let mut drawn = |_| e.draw_weather(spell, k, k.into(), at, None, false, false).weather;
            assert_eq!((0..400).map(&mut drawn).collect::<std::collections::HashSet<_>>().len(), versions, "{k:?}");
        }
    }

    /// An engine that brings all the versions, as shipped.
    fn versioned(t: Tuning, seed: u64) -> Engine {
        let mut e = Engine::new(t, seed, Kind::ALL.to_vec());
        e.seasonal = Weather::versions().collect();
        e.in_game.extend(&e.seasonal);
        e
    }

    #[test]
    fn about_forty_percent_fair() {
        for seed in [1, 2, 3] {
            let (by, _) = simulate(Variance::High, seed, 2000);
            let total: i64 = by.values().sum();
            let fair = *by.get(&SpellKind::Fair).unwrap_or(&0) as f64 / total as f64;
            assert!((0.34..=0.46).contains(&fair), "seed {seed}: fair share {fair}");
        }
    }

    #[test]
    fn spells_last_up_to_their_most_and_no_longer() {
        let t = tuning(Variance::High);
        let mut rng = Rng::new(9);
        let (mut longest, mut shortest) = (0, u64::MAX);
        for _ in 0..5000 {
            let m = t.spell_minutes(&mut rng);
            longest = longest.max(m);
            shortest = shortest.min(m);
        }
        assert!(longest <= 5_760 && longest > 4_800, "{longest}");
        assert!(shortest >= 480, "{shortest}");
    }

    #[test]
    fn never_sunny_in_unsettled_spells_without_sunny_breaks() {
        let (_, runs) = simulate(Variance::Extreme, 4, 1000);
        for k in runs.into_iter().filter_map(|(k, _)| k) {
            assert!(!k.is_fair(), "{k:?}");
        }
    }

    #[test]
    fn the_weather_wanders_back_and_forth() {
        let (_, runs) = simulate(Variance::High, 5, 1500);
        let seq: Vec<Kind> = runs.iter().filter_map(|(k, _)| *k).collect();
        assert!(seq.windows(2).any(|w| (w[0].level() - w[1].level()).abs() >= 3), "no big jumps");
        assert!(seq.windows(3).any(|w| w[0].is_stormy() && w[1] == Kind::Rain && w[2].is_stormy()), "no storm-rain-storm");
        let ups = seq.windows(2).filter(|w| w[1].level() > w[0].level()).count();
        let downs = seq.windows(2).filter(|w| w[1].level() < w[0].level()).count();
        assert!(ups > 50 && downs > 50, "{ups} up, {downs} down");
        for k in Kind::ALL.iter().filter(|k| !k.is_fair()) {
            assert!(seq.contains(k), "{k:?} never");
        }
    }

    /// Lengths of consecutive runs matching `f`.
    fn stretches(runs: &[(Option<Kind>, i64)], f: impl Fn(Option<Kind>) -> bool) -> Vec<i64> {
        let mut out = Vec::new();
        let mut cur = 0;
        for (k, m) in runs {
            if f(*k) {
                cur += m;
            } else if cur > 0 {
                out.push(cur);
                cur = 0;
            }
        }
        out
    }

    #[test]
    fn storms_and_sun_can_last_a_long_time() {
        let (_, runs) = simulate(Variance::High, 6, 3000);
        let storms = stretches(&runs, |k| k.is_some_and(|k| k.is_stormy() || k == Kind::Rain));
        let longest_storm = *storms.iter().max().unwrap();
        assert!(longest_storm >= 48 * 60, "the longest storm stretch is only {} h", longest_storm / 60);
        assert!(longest_storm <= flow::LONGEST_RAIN_MIN, "a storm stretch of {} h", longest_storm / 60);
        let fair = stretches(&runs, |k| k.is_none());
        // Beyond the usual most only once in a long while.
        let long = storms.iter().filter(|&&m| m > MAX_STORMY_MIN).count();
        assert!(long * 200 < storms.len(), "{long} of {}", storms.len());
        let longest_fair = *fair.iter().max().unwrap();
        assert!(longest_fair >= 48 * 60, "the longest fair stretch is only {} h", longest_fair / 60);
        assert!(longest_fair <= 96 * 60 + MIN_TAIL_MIN, "a fair stretch of {} h", longest_fair / 60);
        // A single weather lasts half of that at most.
        for (k, m) in &runs {
            if k.is_some() {
                assert!(*m <= 48 * 60 + MIN_TAIL_MIN, "{k:?} for {} h", m / 60);
            }
        }
    }

    #[test]
    fn no_scraps_of_weather() {
        for seed in [7, 8, 9] {
            let (_, runs) = simulate(Variance::High, seed, 1000);
            // Each weather lasts at least most of an hour (the first and last runs aside).
            for (k, m) in &runs[1..runs.len() - 1] {
                assert!(*m >= 30, "seed {seed}: {k:?} for {m} min");
            }
        }
    }

    #[test]
    fn the_share_holds_for_other_settings() {
        for share in [0u64, 20, 40, 60, 80] {
            let mut e = Engine::new(Tuning::new(Variance::High, true, share, (480, 5760), false), share + 1, Kind::ALL.to_vec());
            let (mut fair, mut total) = (0i64, 0i64);
            let (mut now, mut min) = (0u64, 0i64);
            while min < 2000 * 1440 {
                let holder = if e.held.is_some() { Holder::Us } else { Holder::Nobody };
                let l = look(now, min, false, holder);
                e.tick(&l);
                if e.blend.is_some() {
                    now += 600_000;
                    e.tick(&look(now, min, false, holder));
                }
                if e.spell.unwrap().kind == SpellKind::Fair {
                    fair += 10;
                }
                total += 10;
                min += 10;
                now += 1_000;
            }
            let got = fair as f64 * 100.0 / total as f64;
            assert!((got - share as f64).abs() <= 6.0, "fair_share {share}: got {got:.1}%");
        }
    }

    #[test]
    fn weathers_inside_a_spell_usually_last_hours() {
        let (_, runs) = simulate(Variance::High, 7, 1000);
        let mut lens: Vec<i64> = runs.iter().filter(|(k, _)| k.is_some()).map(|(_, m)| *m).collect();
        lens.sort();
        let median = lens[lens.len() / 2];
        assert!((120..=10 * 60).contains(&median), "median {median} min");
    }

    #[test]
    fn storm_systems_stay_stormy() {
        let mut rng = Rng::new(11);
        let mut from = Kind::Rain;
        for _ in 0..2000 {
            from = pick_next(SpellKind::StormSystem, from, 12, PLAIN, &Kind::ALL, &mut rng).unwrap();
            assert!(from.level() >= 2, "{from:?}");
        }
    }

    #[test]
    fn hurricanes_only_when_allowed() {
        let mut rng = Rng::new(12);
        let mut from = Kind::Thunderstorm;
        for _ in 0..5000 {
            from = pick_next(SpellKind::StormSystem, from, 12, Mix { hurricanes: false, ..PLAIN }, &Kind::ALL, &mut rng).unwrap();
            assert_ne!(from, Kind::Hurricane);
        }
    }

    #[test]
    fn only_available_weathers() {
        let avail = [Kind::Sunny, Kind::Clouds, Kind::Rain, Kind::Thunder];
        let mut rng = Rng::new(13);
        let mut from = Kind::Clouds;
        for _ in 0..1000 {
            from = pick_next(SpellKind::Mixed, from, 12, PLAIN, &avail, &mut rng).unwrap();
            assert!(avail.contains(&from) && !from.is_fair());
        }
    }

    #[test]
    fn no_fog_by_day() {
        let mut rng = Rng::new(14);
        for _ in 0..3000 {
            let k = pick_next(SpellKind::Mixed, Kind::Clouds, 13, PLAIN, &Kind::ALL, &mut rng).unwrap();
            assert_ne!(k, Kind::Fog);
        }
    }

    #[test]
    fn the_day_weighs_the_weather() {
        let w = |k, h| spell_weight(SpellKind::Mixed, k, h, PLAIN);
        let thunder = |h: u32| [Kind::Thunder, Kind::ThunderLightning, Kind::Thunderstorm].iter().map(|&k| w(k, h)).sum::<u64>();
        // Thunderstorms build in the afternoon and all but die away overnight.
        assert!(thunder(16) >= 4 * thunder(4), "16h {} against 4h {}", thunder(16), thunder(4));
        assert!(thunder(14) > thunder(10) && thunder(10) >= thunder(2));
        // By night an open sky is a clear one, by day a sunny one.
        let sun = |k, h| spell_weight(SpellKind::Mixed, k, h, SUNNY);
        assert!(sun(Kind::Sunny, 12) > sun(Kind::Clear, 12) && sun(Kind::Clear, 1) > sun(Kind::Sunny, 1));
        // Fog only forms at night and dawn, heaviest just before sunrise; mist thins by day.
        for h in 10..=21 {
            assert_eq!(w(Kind::Fog, h), 0, "fog at {h}h");
            assert!(w(Kind::Misty, h) < w(Kind::Misty, 6));
        }
        assert!(w(Kind::Fog, 6) > w(Kind::Fog, 23));
        // Heat haze hangs about at midday, hardly at all overnight.
        assert!(w(Kind::Haze, 14) >= 4 * w(Kind::Haze, 2));
        // Showers favour the morning and the afternoon over the small hours; heavy rain the afternoon.
        assert!(w(Kind::Shower, 7) > w(Kind::Shower, 2));
        assert!(w(Kind::Shower, 16) > w(Kind::Shower, 2));
        assert!(w(Kind::HeavyRain, 16) > w(Kind::HeavyRain, 2));
    }

    #[test]
    fn a_light_spell_is_sun_and_clouds_by_turns() {
        let runs = simulate_spells(shipped(), 31, 2000);
        let light: Vec<(Kind, i64)> = runs.iter().filter(|r| r.0 == SpellKind::Light).map(|r| (r.1, r.2)).collect();
        let total: i64 = light.iter().map(|r| r.1).sum();
        let share = |f: fn(Kind) -> bool| light.iter().filter(|r| f(r.0)).map(|r| r.1).sum::<i64>() as f64 / total as f64;
        // Out of rain or a storm it opens with clouds; from then on nothing but these.
        for (k, _) in &light {
            use Kind::*;
            assert!(matches!(k, Sunny | Clear | ScatteredClouds | Clouds | LightOvercast | Haze | Misty), "{k:?}");
        }
        assert!((0.45..0.65).contains(&share(Kind::is_fair)), "sun and clear {}", share(Kind::is_fair));
        let hazy = share(|k| matches!(k, Kind::Haze | Kind::Misty));
        assert!((0.01..0.08).contains(&hazy), "haze and mist {hazy}");
        let overcast = share(|k| k == Kind::LightOvercast);
        assert!((0.03..0.25).contains(&overcast), "light overcast {overcast}");
        // It goes back and forth: sun, clouds, sun again in one spell.
        assert!(light.windows(3).any(|w| w[0].0.is_fair() && !w[1].0.is_fair() && w[2].0.is_fair()));
    }

    #[test]
    fn changeable_spells_have_short_sunny_breaks_and_storm_systems_none() {
        let sun = |breaks| {
            let runs = simulate_spells(shipped().with_sun(20, breaks), 32, 4000);
            assert!(runs.iter().all(|r| r.0 != SpellKind::StormSystem || !r.1.has_open_sky()));
            let mixed: Vec<_> = runs.iter().filter(|r| r.0 == SpellKind::Mixed).collect();
            let sunny: Vec<i64> = mixed.iter().filter(|r| r.1.is_fair()).map(|r| r.2).collect();
            // A few minutes each (the spell's end or a second kind of clear sky can add to it).
            if !sunny.is_empty() {
                let mean = sunny.iter().sum::<i64>() / sunny.len() as i64;
                assert!((240..=480).contains(&mean), "{breaks:?}: a break of {mean} min on average");
            }
            sunny.iter().sum::<i64>() as f64 / mixed.iter().map(|r| r.2).sum::<i64>() as f64
        };
        let shares = [SunnyBreaks::Off, SunnyBreaks::Few, SunnyBreaks::Normal, SunnyBreaks::Many].map(sun);
        assert_eq!(shares[0], 0.0);
        assert!(shares[0] < shares[1] && shares[1] < shares[2] && shares[2] < shares[3], "{shares:?}");
        // Uncommon as shipped.
        assert!((0.05..0.15).contains(&shares[2]), "{shares:?}");
    }

    #[test]
    fn the_sun_mostly_comes_and_goes_by_way_of_clouds() {
        // Every change inside a spell, and from one spell into the next.
        let runs = simulate_spells(shipped().with_sun(20, SunnyBreaks::Many), 33, 4000);
        let changes = || runs.windows(2).map(|w| (w[0].1, w[1].1)).filter(|(from, to)| from.is_fair() != to.is_fair());
        let shower = |k: Kind| matches!(k, Kind::Drizzle | Kind::Shower | Kind::ShowerClear | Kind::ShowerMixed);
        let sudden = changes().filter(|&(from, to)| if from.is_fair() { to.level() > 2 } else { from.level() > 2 && !shower(from) }).count();
        let share = sudden as f64 / changes().count() as f64;
        println!("{share:.3} of the changes to or from the sun are sudden");
        assert!((0.02..0.12).contains(&share), "{share}");
        // Both ways do happen.
        let seq: Vec<Kind> = runs.iter().filter(|r| r.0 == SpellKind::Mixed).map(|r| r.1).collect();
        assert!(seq.windows(2).any(|w| w[0].is_fair() && w[1] == Kind::Overcast));
        assert!(seq.windows(2).any(|w| w[0] == Kind::Shower && w[1].is_fair()));
        assert!(seq.windows(2).any(|w| w[0].is_sun_shower() && w[1].is_fair()));
    }

    #[test]
    fn a_fair_spell_is_settled() {
        let runs = simulate_spells(shipped(), 36, 4000);
        let fair: Vec<(Kind, i64)> = runs.iter().filter(|r| r.0 == SpellKind::Fair).map(|r| (r.1, r.2)).collect();
        let share = |runs: &[(Kind, i64)], f: fn(Kind) -> bool| {
            runs.iter().filter(|r| f(r.0)).map(|r| r.1).sum::<i64>() as f64 / runs.iter().map(|r| r.1).sum::<i64>() as f64
        };
        for k in [Kind::Sunny, Kind::Clear, Kind::HighPressure, Kind::ScatteredClouds, Kind::Clouds, Kind::Haze, Kind::Misty] {
            assert!(fair.iter().any(|r| r.0 == k), "{k:?} never");
        }
        assert!(fair.iter().all(|r| r.0.level() <= 1 && r.0 != Kind::Fog && r.0 != Kind::MixedSky), "{fair:?}");
        // Sunnier than a light spell, and calmer: the open sky lasts, and what passes through it doesn't.
        let light: Vec<(Kind, i64)> = runs.iter().filter(|r| r.0 == SpellKind::Light).map(|r| (r.1, r.2)).collect();
        assert!((0.72..0.88).contains(&share(&fair, Kind::is_fair)), "{}", share(&fair, Kind::is_fair));
        assert!(share(&fair, Kind::is_fair) > share(&light, Kind::is_fair) + 0.15);
        let mean = |runs: &[(Kind, i64)], fair: bool| {
            let v: Vec<i64> = runs.iter().filter(|r| r.0.is_fair() == fair).map(|r| r.1).collect();
            v.iter().sum::<i64>() / v.len() as i64
        };
        assert!(mean(&fair, true) > mean(&light, true) * 3 / 2, "{} against {}", mean(&fair, true), mean(&light, true));
        assert!(mean(&fair, true) >= 24 * 30 && mean(&fair, false) <= 16 * 30, "{} and {}", mean(&fair, true), mean(&fair, false));
    }

    #[test]
    fn mist_in_a_fair_spell_forms_early_and_mostly_burns_off() {
        for hour in 0..24 {
            let w = spell_weight(SpellKind::Fair, Kind::Misty, hour, SUNNY);
            assert_eq!(w > 0, (4..=8).contains(&hour), "{hour}h");
        }
        let at_ten = |kind, min| {
            let mut e = versioned(shipped(), 16);
            e.spell = Some(Spell { kind, start_min: min - 100, end_min: min + 4_400 });
            (e.current, e.held, e.current_end_min) = (Some(Kind::Misty.into()), Some(Kind::Misty.into()), min + 3_400);
            e.tick(&Look { hour: 10, ..look(0, min, false, Holder::Us) })
        };
        let (burnt, lasting) = foggy_days();
        assert!(matches!(at_ten(SpellKind::Fair, burnt), Act::Step { to, .. } if to.kind != Kind::Misty));
        assert_eq!(at_ten(SpellKind::Mixed, burnt), Act::Nothing);
        // For once, on some days.
        assert_eq!(at_ten(SpellKind::Fair, lasting), Act::Nothing);
    }

    #[test]
    fn every_weather_has_its_spells() {
        use SpellKind::*;
        let spells = |k| [Fair, Light, Mixed, StormSystem].into_iter().filter(|&s| base_weight(s, k, SUNNY) > 0).collect::<Vec<_>>();
        assert_eq!(spells(Kind::HighPressure), [Fair]);
        assert_eq!(spells(Kind::ScatteredClouds), [Fair, Light, Mixed]);
        assert_eq!(spells(Kind::LightOvercast), [Light, Mixed]);
        assert_eq!(spells(Kind::MixedSky), [Mixed]);
        assert_eq!(spells(Kind::ShowerClear), [Mixed]);
        assert_eq!(spells(Kind::ShowerMixed), [Mixed]);
        assert_eq!(spells(Kind::MixedHeavy), [StormSystem]);
        for k in Kind::ALL {
            assert!(!spells(k).is_empty(), "{k:?}");
        }
    }

    #[test]
    fn a_shower_with_open_sky_comes_and_goes_by_way_of_a_light_sky() {
        for shower in [Kind::ShowerClear, Kind::ShowerMixed] {
            for from in [Kind::Sunny, Kind::Clear, Kind::HighPressure, Kind::DarkOvercast, Kind::Rain, Kind::Thunderstorm] {
                assert!(!develops(from, shower), "{from:?} straight to {shower:?}");
            }
            for from in [Kind::ScatteredClouds, Kind::Clouds, Kind::MixedSky, Kind::Overcast, Kind::Shower] {
                assert!(develops(from, shower), "{from:?} to {shower:?}");
            }
            assert!(develops(shower, Kind::Sunny) && develops(shower, Kind::Rain));
            assert!(!develops(shower, Kind::Thunder) && !develops(shower, Kind::Thunderstorm));
        }
    }

    #[test]
    fn the_shares_of_fair_and_light_spells_hold() {
        for (fair, light) in [(25u64, 20u64), (0, 30), (40, 0), (30, 40), (60, 40), (0, 100)] {
            let runs = simulate_spells(Tuning { fair_share: fair, ..tuning(Variance::High) }.with_sun(light, SunnyBreaks::Normal), fair + light, 3000);
            let total: i64 = runs.iter().map(|r| r.2).sum();
            for (kind, want) in [(SpellKind::Fair, fair), (SpellKind::Light, light)] {
                let got = runs.iter().filter(|r| r.0 == kind).map(|r| r.2).sum::<i64>() as f64 * 100.0 / total as f64;
                assert!((got - want as f64).abs() <= 5.0, "{fair}/{light}: {kind:?} {got:.1}%");
            }
        }
    }

    #[test]
    fn a_bright_spell_is_followed_by_an_unsettled_one() {
        let runs = simulate_spells(shipped(), 34, 2000);
        for w in runs.windows(2).filter(|w| w[0].0 != w[1].0) {
            assert!(!(w[0].0.is_bright() && w[1].0.is_bright()), "{:?} then {:?}", w[0].0, w[1].0);
        }
    }

    #[test]
    fn varied_fades_are_mostly_medium_now_and_then_quick_or_slow() {
        let t = shipped();
        let mut rng = Rng::new(41);
        let secs: Vec<u64> = (0..20_000).map(|_| t.fade_ms(48 * 60, &mut rng) / 1_000).collect();
        let share = |lo: u64, hi: u64| secs.iter().filter(|s| (lo..hi).contains(*s)).count() as f64 / secs.len() as f64;
        assert!(secs.iter().all(|s| (150..=1_440).contains(s)));
        assert!((0.55..0.7).contains(&share(330, 600)), "medium {}", share(330, 600));
        assert!((0.015..0.06).contains(&share(150, 240)), "quick {}", share(150, 240));
        assert!((0.18..0.22).contains(&share(600, 1_441)), "slow {}", share(600, 1_441));
        assert!(share(1_160, 1_441) > 0.02, "slowest {}", share(1_160, 1_441));
    }

    #[test]
    fn a_varied_fade_takes_half_of_the_weathers_time_at_most_and_a_slow_one_two_thirds() {
        let mut rng = Rng::new(42);
        for (fast, minute_ms) in [(false, 2_000), (true, 1_000)] {
            let t = Tuning { fast, ..shipped() };
            let (lo, hi) = t.blend_ms();
            for left in [0u64, 40, 120, 180, 240, 400, 1_200] {
                let what = format!("{left} min, fast {fast}");
                // (A little while for a weather that is over at once.)
                let two_thirds = (left * minute_ms / 3 * 2).max(60_000 / if fast { 2 } else { 1 });
                let (least, half) = (lo.min(two_thirds), (left * minute_ms / 2).clamp(lo, hi).min(two_thirds));
                let lens: Vec<u64> = (0..2_000).map(|_| t.fade_ms(left, &mut rng)).collect();
                assert!(lens.iter().all(|&len| t.fade_within(len, left) == len), "{what}");
                assert!(lens.iter().all(|&len| t.fade_within(len, left / 2) <= two_thirds), "{what}");
                let (usual, slow): (Vec<u64>, Vec<u64>) = lens.into_iter().partition(|&len| len <= hi);
                assert!(usual.iter().all(|len| (least..=half).contains(len)), "{what}");
                // Still varied in what time there is.
                let longest = *usual.iter().max().unwrap();
                assert!(longest >= half * 85 / 100, "{what}: {longest}");
                let slowest = two_thirds.min(t.slowest_ms());
                assert!(slow.is_empty() == (slowest <= hi) && slow.iter().all(|&len| len <= slowest), "{what}: {slow:?}");
            }
        }
    }

    #[test]
    fn even_fades_are_45_to_90_seconds_whatever_the_time() {
        let t = shipped().with_fades(Fades::Even);
        let mut rng = Rng::new(43);
        for left in [1, 60, 1440] {
            let lens: Vec<u64> = (0..2_000).map(|_| t.fade_ms(left, &mut rng)).collect();
            assert!(lens.iter().all(|len| (45_000..=90_000).contains(len)));
            assert!(lens.iter().any(|&len| len < 50_000) && lens.iter().any(|&len| len > 85_000));
        }
    }

    #[test]
    fn every_varied_fade_is_over_well_before_the_next_change() {
        // Played through in real time, a tick every 2 seconds (a weather minute), 300 hours each.
        for v in [Variance::Low, Variance::Medium, Variance::High, Variance::Extreme] {
            let mut e = Engine::new(Tuning { variance: v, ..shipped() }, 44, Kind::ALL.to_vec());
            let mut fading: Option<(Blend, i64)> = None;
            let mut fades = 0;
            let mut l = look(0, 0, false, Holder::Nobody);
            for min in 0..300 * 60 * 30 {
                shown_by(&e, &mut l);
                l = Look { now_ms: min as u64 * 2_000, clock_min: min, hour: ((min / 60) % 24) as u32, ..l };
                match (e.tick(&l), fading) {
                    (Act::Step { t: 0.0, .. }, was) => {
                        assert!(was.is_none(), "{v:?}: a change while {was:?} still blends");
                        fading = Some((e.blend.unwrap(), e.current_end_min - min));
                    }
                    (Act::Hold(k) | Act::Mix { main: k, began: true, .. }, Some((b, lasts))) => {
                        assert_eq!(k, b.to);
                        // Held for at least as long as it took to come, after a slow one, a long way, to a storm
                        // or in a weather that is over within five minutes half as long.
                        let short = b.len_ms > 600_000 || lasts < 150 || b.route.len() > 1.01 || flow::storms(k.kind);
                        let most = if short { lasts as u64 * 4_000 / 3 } else { lasts as u64 * 1_000 };
                        assert!(b.len_ms <= most, "{v:?}: {k:?} fades in over {} ms of {lasts} min", b.len_ms);
                        fading = None;
                        fades += 1;
                    }
                    _ => {}
                }
            }
            assert!(fades > 400, "{v:?}: {fades} fades");
        }
    }

    #[test]
    fn the_change_after_a_mission_that_had_the_weather_is_a_slow_one() {
        let slow = 360_000..=480_000;
        let (mut on, mut skipped) = (0, 0);
        for seed in 1..=300u64 {
            let (mut e, l) = midway(seed);
            e.plan(&l, PLANNED, |m| hour_at(l.clock_min + m));
            let plan = whole_plan(&e, &l);
            let sky = Kind::ALL[seed as usize % Kind::ALL.len()];
            let l = Look { busy: true, holder: Holder::Other, from: sky.hash(), to: sky.hash(), ..l };
            e.tick(&l);
            let l = Look { busy: false, holder: Holder::Nobody, ..l };
            assert_eq!(e.tick(&l), Act::Nothing);
            let mut l = Look { now_ms: l.now_ms + SETTLE_MS, clock_min: l.clock_min + 10, ..l };
            l.hour = hour_at(l.clock_min);
            assert!(matches!(e.tick(&l), Act::Step { t: 0.0, .. }), "{e:?}");
            let b = e.blend.unwrap();
            assert!(slow.contains(&b.len_ms), "{b:?}");
            // To what the plan has once it is done, and on from there at the hours told; or to a weather
            // that leads there from that sky.
            let there = l.clock_min + b.len_ms as i64 / 2_000;
            let then = plan.iter().find(|p| p.end_min > there).unwrap();
            if (e.current, e.partner) == (Some(then.weather), then.partner) {
                on += 1;
                skipped += (then.start_min > l.clock_min) as u32;
                assert_eq!(e.current_end_min, then.end_min);
                assert!(e.planned.iter().zip(plan.iter().skip_while(|p| p.start_min < then.end_min)).all(|(a, b)| a.start_min == b.start_min && a.weather == b.weather));
            } else {
                assert!(e.current_end_min >= there + (there - l.clock_min) / 2 - 1, "{e:?}");
            }
            // A script breaks it off halfway: as slow again.
            shown_by(&e, &mut l);
            l.now_ms += 2_000;
            e.tick(&l);
            shown_by(&e, &mut l);
            let other = Kind::ALL.into_iter().find(|k| *k != sky && k.hash() != b.to.hash && !b.route.has(k.hash(), k.hash())).unwrap();
            let mut l = Look { now_ms: l.now_ms + b.len_ms / 2, from: other.hash(), to: other.hash(), blend: 0.0, ..l };
            let before = e.clone();
            assert_eq!(e.tick(&l), Act::Nothing);
            assert!(matches!(e.tick(&l), Act::Step { t: 0.0, .. }), "{e:?}");
            assert!(slow.contains(&e.blend.unwrap().len_ms) && e.blend.unwrap().after_mission, "{:?}", e.blend);
            // But a save loaded meanwhile has its weather at once.
            e = before;
            l.quiet = true;
            assert_eq!(e.tick(&l), Act::Nothing);
            l.quiet = false;
            assert_eq!(e.tick(&l), Act::Nothing);
            assert!(matches!(e.tick(&l), Act::Hold(_) | Act::Mix { .. }), "{e:?}");
        }
        assert!(on > 120 && skipped > 40, "{on} to the plan at once, {skipped} of them past a weather");
    }

    #[test]
    fn lightning_comes_and_goes_with_the_sky_halfway_through_a_fade() {
        let mut e = versioned(shipped(), 1);
        let l = look(1_000, 0, false, Holder::Us);
        fn from(e: &Engine, l: &Look, to: Kind) -> Option<Blend> {
            Some(Blend::new(l, e.held.map_or(1, |w| w.hash), to.into(), None, 200_000))
        }
        assert_eq!(e.thunder(0), None);
        e.held = Some(Kind::Thunderstorm.into());
        assert_eq!(e.thunder(0), Some((Kind::Thunderstorm, 1.0)));
        e.blend = from(&e, &l, Kind::Overcast);
        let kinds = |e: &Engine| [100_990, 101_010].map(|now| e.thunder(now).map(|(k, _)| k));
        assert_eq!(kinds(&e), [Some(Kind::Thunderstorm), None]);
        e.held = Some(Kind::Rain.into());
        e.blend = from(&e, &l, Kind::Overcast);
        assert_eq!(kinds(&e), [None, None]);
        e.blend = from(&e, &l, Kind::Thunder);
        assert_eq!(kinds(&e), [None, Some(Kind::Thunder)]);
    }

    #[test]
    fn a_storm_mostly_builds_from_clouds_not_out_of_a_light_sky() {
        let mut rng = Rng::new(15);
        let (mut all, mut sudden) = (0, 0);
        for spell in [SpellKind::Mixed, SpellKind::StormSystem] {
            for from in [Kind::Sunny, Kind::LightOvercast, Kind::Clear, Kind::Misty, Kind::Fog, Kind::Haze, Kind::Clouds, Kind::Overcast] {
                for hour in 0..24 {
                    for _ in 0..50 {
                        let k = pick_next(spell, from, hour, PLAIN, &Kind::ALL, &mut rng).unwrap();
                        (all, sudden) = (all + 1, sudden + k.is_stormy() as u32);
                    }
                }
            }
        }
        assert!((all / 100..all / 7).contains(&sudden), "{sudden} of {all}");
        // Once it has clouded over, thunder is back on the table.
        let mut thundered = false;
        for _ in 0..500 {
            let k = pick_next(SpellKind::StormSystem, Kind::DarkOvercast, 16, PLAIN, &Kind::ALL, &mut rng).unwrap();
            if k.is_stormy() {
                thundered = true;
            }
        }
        assert!(thundered, "no thunder from a dark overcast");
    }

    #[test]
    fn fog_burns_off_by_mid_morning_on_most_days() {
        let (burnt, lasting) = foggy_days();
        for ten in [burnt, lasting] {
            let mut e = Engine::new(Tuning::new(Variance::High, true, 0, (2880, 2880), false), 16, Kind::ALL.to_vec());
            e.spell = Some(Spell { kind: SpellKind::Mixed, start_min: ten - 100, end_min: ten + 4_400 });
            e.current = Some(Kind::Fog.into());
            e.current_end_min = ten + 3_400;
            e.held = Some(Kind::Fog.into());
            let mut l = look(0, ten - 10, false, Holder::Us);
            l.hour = 9;
            assert_eq!(e.tick(&l), Act::Nothing);
            assert_eq!(e.current, Some(Kind::Fog.into()));
            l = Look { now_ms: 1_000, clock_min: ten, hour: 10, ..l };
            match e.tick(&l) {
                Act::Step { from, to, .. } if ten == burnt => {
                    assert_eq!(from, Kind::Fog.hash());
                    assert_ne!(to.kind, Kind::Fog);
                }
                a => assert!(ten == lasting && a == Act::Nothing, "{a:?}"),
            }
        }
        // About one day in seven.
        let days = (0..10_000).filter(|day| flow::fog_lasts(day * USUAL_DAY_MIN)).count();
        assert!((1_300..1_700).contains(&days), "{days}");
    }

    /// Ten in the morning of a day on which the sun burns the fog off, and of one on which it doesn't.
    fn foggy_days() -> (i64, i64) {
        let day = |lasts| (1..).map(|day| day * USUAL_DAY_MIN + 1_500).find(|&min| flow::fog_lasts(min) == lasts).unwrap();
        (day(false), day(true))
    }

    #[test]
    fn lightning_keeps_pace_with_the_storm() {
        let pace = |k| {
            let (least, spread) = flash_gap(k);
            least + spread / 2
        };
        assert!(pace(Kind::Thunder) > pace(Kind::ThunderLightning));
        assert!(pace(Kind::ThunderLightning) > pace(Kind::Thunderstorm));
        assert!(pace(Kind::ThunderLightning) > pace(Kind::TropicalStorm));
        assert!(pace(Kind::TropicalStorm) > pace(Kind::Thunderstorm));
        assert!(pace(Kind::Hurricane) >= pace(Kind::Thunderstorm) && pace(Kind::Hurricane) < pace(Kind::TropicalStorm));
    }

    #[test]
    fn a_fair_spell_is_held_as_any_other_and_a_new_spell_follows_when_it_ends() {
        let mut e = Engine::new(Tuning::new(Variance::High, true, 100, (240, 240), false), 1, Kind::ALL.to_vec());
        let to = match e.tick(&look(0, 0, false, Holder::Nobody)) {
            Act::Step { from, to, t, .. } => {
                assert_eq!((from, t), (hash::SUNNY, 0.0));
                to
            }
            a => panic!("{a:?}"),
        };
        assert_eq!(e.spell.unwrap().kind, SpellKind::Fair);
        assert!(base_weight(SpellKind::Fair, to.kind, PLAIN) > 0, "{to:?}");
        let len = e.blend.unwrap().len_ms;
        assert_eq!(e.tick(&look(len, 100, false, Holder::Nobody)), Act::Hold(to));
        assert_eq!(e.tick(&look(len + 1, e.current_end_min - 1, false, Holder::Us)), Act::Nothing);
        let first = e.spell.unwrap();
        assert!(matches!(e.tick(&look(len + 2, first.end_min, false, Holder::Us)), Act::Step { t: 0.0, .. }));
        assert_eq!(e.spell.unwrap().start_min, first.end_min);
    }

    #[test]
    fn an_unsettled_spell_blends_holds_and_changes_on_the_clock() {
        let mut e = Engine::new(Tuning::new(Variance::High, true, 0, (2880, 2880), false), 2, Kind::ALL.to_vec());
        let to = match e.tick(&look(0, 0, false, Holder::Nobody)) {
            Act::Step { from, to, t, .. } => {
                assert_eq!((from, t), (hash::SUNNY, 0.0));
                assert!(!to.kind.is_fair());
                to
            }
            a => panic!("{a:?}"),
        };
        let len = e.blend.unwrap().len_ms;
        assert!(matches!(e.tick(&look(len / 2, 1, false, Holder::Nobody)), Act::Step { .. }));
        assert_eq!(e.tick(&look(len, 2, false, Holder::Nobody)), Act::Hold(to));
        let end = e.current_end_min;
        assert_eq!(e.tick(&look(len + 10, end - 1, false, Holder::Us)), Act::Nothing);
        match e.tick(&look(len + 20, end, false, Holder::Us)) {
            Act::Step { from, to: next, .. } => {
                assert_eq!(from, to.hash);
                assert_ne!(next, to);
            }
            a => panic!("{a:?}"),
        }
    }

    #[test]
    fn a_mission_takes_the_weather_and_gives_it_back() {
        let mut e = Engine::new(Tuning::new(Variance::High, true, 0, (2880, 2880), false), 3, Kind::ALL.to_vec());
        e.tick(&look(0, 0, false, Holder::Nobody));
        let len = e.blend.unwrap().len_ms;
        let held = match e.tick(&look(len, 1, false, Holder::Nobody)) {
            Act::Hold(k) => k,
            a => panic!("{a:?}"),
        };
        assert_eq!(e.tick(&look(len + 10, 2, true, Holder::Us)), Act::Release);
        assert_eq!(e.idle, Idle::Busy);
        assert_eq!(e.tick(&look(len + 20, 3, true, Holder::Other)), Act::Nothing);
        let end = len + 100_000;
        assert_eq!(e.tick(&look(end, 60, false, Holder::Other)), Act::Nothing);
        assert_eq!(e.idle, Idle::Settling);
        match e.tick(&look(end + SETTLE_MS, 61, false, Holder::Other)) {
            Act::Step { to, .. } => assert_eq!(to, held),
            a => panic!("{a:?}"),
        }
    }

    /// An engine with this storm held in a spell of `kind` until `end`, then a mission from minute 10
    /// to 60 that puts its own `sky` on (starting on a fade, as missions do), up to the moment the
    /// engine takes over again. Returns the engine and that moment's look.
    fn after_a_mission(kind: SpellKind, seed: u64, end: i64, sky: u32) -> (Engine, Look) {
        let mut e = versioned(shipped(), seed);
        e.spell = Some(Spell { kind, start_min: 0, end_min: end });
        (e.current, e.held, e.current_end_min) = (Some(Kind::Thunderstorm.into()), Some(Kind::Thunderstorm.into()), end);
        let at = |now, min, busy, holder| Look { from: sky, to: sky, hour: 15, ..look(now, min, busy, holder) };
        assert_eq!(e.tick(&Look { quiet: true, ..at(0, 10, false, Holder::Us) }), Act::Nothing);
        assert_eq!(e.tick(&at(10, 10, true, Holder::Other)), Act::Nothing);
        assert_eq!(e.tick(&at(500_000, 59, true, Holder::Other)), Act::Nothing);
        assert_eq!(e.tick(&at(500_010, 60, false, Holder::Other)), Act::Nothing);
        (e, at(500_010 + SETTLE_MS, 61, false, Holder::Nobody))
    }

    #[test]
    fn no_storm_straight_out_of_a_missions_clear_sky() {
        for sky in ["am_sunny", "am_clear_sp", "sunny", "am_clouds"].map(joaat) {
            for seed in 0..200 {
                // The spell ended during the mission, or it is still running.
                for (kind, end) in [(SpellKind::Mixed, 50), (SpellKind::Mixed, 900), (SpellKind::StormSystem, 900)] {
                    let (mut e, l) = after_a_mission(kind, seed, end, sky);
                    match e.tick(&l) {
                        Act::Step { from, to, .. } => {
                            assert_eq!(from, sky);
                            assert!(!to.kind.is_stormy(), "{kind:?} until {end}: {to:?} at once");
                            assert_eq!(e.spell.unwrap().kind == kind && e.spell.unwrap().end_min == end, end == 900);
                        }
                        a => panic!("{a:?}"),
                    }
                }
            }
        }
    }

    #[test]
    fn no_rain_straight_out_of_a_missions_clear_or_cloudy_sky() {
        for sky in ["am_sunny", "am_clear", "am_scattered_clouds", "am_clouds_sp", "am_mixed", "am_misty", "am_fog"].map(joaat) {
            for seed in 0..100 {
                for old in Kind::ALL.into_iter().filter(|k| k.is_wet()) {
                    // The spell ended during the mission, or it is still running.
                    for (kind, end) in [(SpellKind::Mixed, 50), (SpellKind::Mixed, 900), (SpellKind::StormSystem, 50), (SpellKind::StormSystem, 900)] {
                        let (mut e, l) = after_a_mission(kind, seed, end, sky);
                        e.current = Some(old.into());
                        match e.tick(&l) {
                            Act::Step { to, .. } => {
                                assert!(!to.kind.is_wet(), "{kind:?} until {end}, {old:?} before: {to:?} at once");
                                assert!(end == 50 || base_weight(kind, to.kind, e.tuning.mix) > 0, "{to:?} in {kind:?}");
                            }
                            a => panic!("{a:?}"),
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn the_rain_goes_on_after_a_mission_with_an_overcast_or_a_wet_sky() {
        for sky in ["am_overcast", "overcastdark", "am_drizzle", "am_shower_su"].map(joaat) {
            let (mut e, l) = after_a_mission(SpellKind::StormSystem, 1, 900, sky);
            e.current = Some(Kind::Rain.into());
            assert!(matches!(e.tick(&l), Act::Step { to: Weather { kind: Kind::Rain, .. }, .. }));
            assert_eq!(e.current_end_min, 900);
        }
    }

    #[test]
    fn clouds_still_turn_to_rain_when_no_mission_left_them() {
        // Rain broken off by a menu's clouds is blended to again, as before.
        let mut e = versioned(shipped(), 1);
        e.spell = Some(Spell { kind: SpellKind::Mixed, start_min: 0, end_min: 900 });
        (e.current, e.held, e.current_end_min) = (Some(Kind::Rain.into()), Some(Kind::Rain.into()), 900);
        let l = Look { from: hash::CLOUDS, to: hash::CLOUDS, ..look(10, 10, false, Holder::Other) };
        assert!(matches!(e.tick(&l), Act::Step { to: Weather { kind: Kind::Rain, .. }, .. }));
        // And a changeable spell's own clouds may still turn to rain.
        assert!((0..200).any(|seed| pick_next(SpellKind::Mixed, Kind::Clouds, 12, SUNNY, &Kind::ALL, &mut Rng::new(seed)) == Some(Kind::Rain)));
    }

    #[test]
    fn a_mission_ending_on_a_fade_doesnt_snap_the_storm_back() {
        let (mut e, l) = after_a_mission(SpellKind::StormSystem, 1, 900, hash::SUNNY);
        // The screen is still faded when the engine would take over.
        assert_eq!(e.tick(&Look { quiet: true, ..l }), Act::Nothing);
        let Act::Step { to, .. } = e.tick(&Look { now_ms: l.now_ms + 10, ..l }) else { panic!("{e:?}") };
        assert!(!to.kind.is_wet(), "{to:?}");
        // A load later on is there at once again.
        let len = e.blend.unwrap().len_ms;
        assert_eq!(e.tick(&Look { now_ms: l.now_ms + 10 + len, ..l }), Act::Hold(to));
        assert_eq!(e.tick(&Look { now_ms: l.now_ms + 20 + len, quiet: true, ..l }), Act::Nothing);
        assert_eq!(e.tick(&Look { now_ms: l.now_ms + 30 + len, ..l }), Act::Hold(to));
    }

    #[test]
    fn the_storm_goes_on_after_a_mission_with_rain_of_its_own() {
        for sky in ["am_rain", "am_thunder_su", "am_thunder_storm"].map(joaat) {
            let (mut e, l) = after_a_mission(SpellKind::StormSystem, 1, 900, sky);
            assert!(matches!(e.tick(&l), Act::Step { to: Weather { kind: Kind::Thunderstorm, .. }, .. }));
            assert_eq!(e.current_end_min, 900);
        }
    }

    #[test]
    fn no_sun_straight_out_of_a_missions_storm() {
        for seed in 0..200 {
            let (mut e, l) = after_a_mission(SpellKind::Light, seed, 900, joaat("am_thunder_storm"));
            e.current = Some(Kind::Sunny.into());
            match e.tick(&l) {
                Act::Step { to, .. } => assert!(matches!(to.kind, Kind::Clouds | Kind::LightOvercast), "{to:?}"),
                a => panic!("{a:?}"),
            }
        }
    }

    /// Look of a game heading to (or showing) `k`, as during our blend to it.
    fn heading(now: u64, min: i64, k: impl Into<Weather>) -> Look {
        let k = k.into().hash;
        Look { from: k, to: k, blend: 0.02, ..look(now, min, false, Holder::Other) }
    }

    #[test]
    fn a_blend_someone_else_breaks_off_is_blended_again_not_snapped() {
        let mut e = Engine::new(Tuning::new(Variance::High, true, 0, (2880, 2880), false), 3, Kind::ALL.to_vec());
        let k = match e.tick(&look(0, 0, false, Holder::Nobody)) {
            Act::Step { to, .. } => to,
            a => panic!("{a:?}"),
        };
        assert_ne!(k.hash, hash::SUNNY);
        let len = e.blend.unwrap().len_ms;
        // The game is on its way to ours.
        assert!(matches!(e.tick(&heading(len / 2, 1, k)), Act::Step { .. }));
        // A menu puts the sun on before our blend is done: blend again from the sun, no snap to ours.
        // (A tick later: a mission's would be known by then.)
        assert_eq!(e.tick(&look(len, 2, false, Holder::Other)), Act::Nothing);
        match e.tick(&look(len, 2, false, Holder::Other)) {
            Act::Step { from, to, t, .. } => assert_eq!((from, to, t), (hash::SUNNY, k, 0.0)),
            a => panic!("{a:?}"),
        }
        // The new blend runs its length, then ours is held.
        let len2 = e.blend.unwrap().len_ms;
        assert!(matches!(e.tick(&heading(len + len2 / 2, 3, k)), Act::Step { .. }));
        assert_eq!(e.tick(&heading(len + len2, 4, k)), Act::Hold(k));
    }

    #[test]
    fn a_weather_set_while_a_fade_still_finishes_another_change_breaks_it_off() {
        let mut e = in_a_fair_spell();
        let sky = |from, to, now| Look { from, to, blend: 0.7, ..look(now, 3, false, Holder::Us) };
        // A fade out of a change under way: the game goes on with that one first.
        e.blend = Some(Blend::new(&sky(hash::MISTY, hash::SUNNY, 1_000), hash::SUNNY, Kind::Clouds.into(), None, 60_000));
        e.current = Some(Kind::Clouds.into());
        assert!(matches!(e.tick(&sky(hash::MISTY, hash::SUNNY, 2_000)), Act::Step { .. }));
        // Rain from somewhere else, before our clouds were ever on their way.
        assert_eq!(e.tick(&sky(hash::RAIN, hash::RAIN, 3_000)), Act::Nothing);
        assert_eq!((e.blends_broken, e.blend), (1, None));
    }

    #[test]
    fn a_fade_that_is_done_waits_for_a_missions_timed_change() {
        let mut e = Engine::new(Tuning::new(Variance::High, true, 0, (2880, 2880), false), 3, Kind::ALL.to_vec());
        let Act::Step { to: k, len_ms, .. } = e.tick(&look(0, 0, false, Holder::Nobody)) else { panic!() };
        e.others_change = true;
        assert!(matches!(e.tick(&heading(len_ms + 1_000, 1, k)), Act::Step { t: 1.0, .. }));
        // Its change is over and held: broken off, not held over.
        let theirs = Look { from: hash::FOG, to: hash::FOG, ..look(len_ms + 2_000, 1, false, Holder::Other) };
        assert_eq!(e.clone().tick(&theirs), Act::Nothing);
        // One that ends without a hold: ours is held then. And one that never ends is waited for only so long.
        let mut stuck = e.clone();
        assert_eq!(stuck.tick(&heading(len_ms + MOST_WAIT_MS, 1, k)), Act::Hold(k));
        e.others_change = false;
        assert_eq!(e.tick(&heading(len_ms + 2_000, 1, k)), Act::Hold(k));
    }

    #[test]
    fn no_change_begins_over_a_missions_timed_one() {
        for seed in 1..=20 {
            let (mut e, mut l) = midway(seed);
            while e.held.is_none() || l.clock_min < e.current_end_min {
                l = Look { now_ms: l.now_ms + 2_000, clock_min: l.clock_min + 1, ..l };
                l.hour = hour_at(l.clock_min);
                if l.clock_min == e.current_end_min && e.held.is_some() {
                    break;
                }
                e.tick(&l);
                shown_by(&e, &mut l);
            }
            e.others_change = true;
            let current = e.current;
            for _ in 0..30 {
                assert!(matches!(e.tick(&l), Act::Nothing | Act::Mix { began: false, .. }), "seed {seed}");
                l.now_ms += 1_000;
            }
            // One that never ends is waited for only so long.
            let mut stuck = e.clone();
            let late = Look { clock_min: l.clock_min + 150, now_ms: l.now_ms + 1_000, ..l };
            assert!(matches!(stuck.tick(&late), Act::Step { .. }));
            // It is over, and it was no mission's: ours comes now.
            e.others_change = false;
            assert!(e.current == current && matches!(e.tick(&l), Act::Step { .. }), "seed {seed}");
        }
    }

    #[test]
    fn a_missions_next_timed_change_is_waited_for_anew() {
        let (mut e, l) = after_a_mission(SpellKind::Mixed, 1, 900, hash::SUNNY);
        e.others_change = true;
        assert_eq!(e.tick(&l), Act::Nothing);
        // It ends in a hold: the mission has the weather again, for ten minutes. Then comes another one.
        let busy = Look { busy: true, holder: Holder::Other, now_ms: l.now_ms + 30_000, ..l };
        e.tick(&busy);
        e.tick(&Look { now_ms: busy.now_ms + 600_000, ..busy });
        let free = Look { busy: false, holder: Holder::Nobody, now_ms: busy.now_ms + 600_100, ..busy };
        e.tick(&free);
        assert_eq!(e.tick(&Look { now_ms: free.now_ms + SETTLE_MS, ..free }), Act::Nothing);
        assert!(matches!(e.tick(&Look { now_ms: free.now_ms + SETTLE_MS + MOST_WAIT_MS, ..free }), Act::Step { .. }));
    }

    #[test]
    fn going_back_doesnt_bring_back_mixes_that_were_given_up() {
        let mut found = 0;
        for seed in 1..=60u64 {
            let (mut e, l) = midway(seed);
            e.plan(&l, PLANNED, |m| hour_at(l.clock_min + m));
            let mixes = |e: &Engine| e.partner.is_some() as usize + e.planned.iter().filter(|p| p.partner.is_some()).count();
            found += mixes(&e);
            let left = e.saved();
            e.give_up_mixes();
            assert!(e.go_back(left, l.clock_min, &l, false));
            let slow = |p: &Planned| e.hours.play_ms(p.start_min, p.fade_ms) > e.tuning.blend_ms().1;
            assert!(mixes(&e) == 0 && !e.planned.iter().any(slow), "seed {seed}");
        }
        assert!(found > 50);
    }

    #[test]
    fn the_weather_isnt_taken_back_under_a_missions_timed_change() {
        // It still runs once the mission is over: it lies over whatever ours would show meanwhile.
        let (mut e, mut l) = after_a_mission(SpellKind::Mixed, 1, 900, hash::SUNNY);
        e.others_change = true;
        let start_ms = l.now_ms;
        while l.now_ms < start_ms + MOST_WAIT_MS {
            assert_eq!(e.tick(&l), Act::Nothing);
            l.now_ms += 1_000;
        }
        // One that never ends is waited for only so long.
        assert!(matches!(e.clone().tick(&l), Act::Step { .. }));
        // Then ours comes, slowly, out of what it left.
        e.others_change = false;
        l = Look { from: hash::CLOUDS, to: hash::CLOUDS, ..l };
        assert!(matches!(e.tick(&l), Act::Step { from: hash::CLOUDS, t: 0.0, .. }));
        assert!(e.blend.unwrap().after_mission);
    }

    #[test]
    fn a_missions_weather_set_during_a_fade_is_not_written_over() {
        let mut e = Engine::new(Tuning::new(Variance::High, true, 0, (2880, 2880), false), 3, Kind::ALL.to_vec());
        let Act::Step { to: k, .. } = e.tick(&look(0, 0, false, Holder::Nobody)) else { panic!() };
        assert!(matches!(e.tick(&heading(1_000, 1, k)), Act::Step { .. }));
        // The tick it shows, and from the next on it is known to be a mission's.
        assert_eq!(e.tick(&look(2_000, 2, false, Holder::Other)), Act::Nothing);
        assert_eq!(e.tick(&look(2_100, 2, true, Holder::Other)), Act::Nothing);
        assert!(!e.is_up());
    }

    #[test]
    fn a_change_during_a_fade_starts_from_what_the_sky_mostly_shows() {
        let mut e = in_a_fair_spell();
        let storm = Weather::from(Kind::Thunderstorm);
        e.storm_now(&look(1_000, 2, false, Holder::Us), storm.kind);
        assert_eq!(e.blend.unwrap().from, hash::SUNNY);
        let halfway = |blend| Look { from: hash::SUNNY, to: hash::CLOUDS, blend, ..look(2_000, 3, false, Holder::Us) };
        for (blend, from) in [(0.4, hash::SUNNY), (0.6, hash::CLOUDS)] {
            e.storm_now(&halfway(blend), storm.kind);
            assert_eq!(e.blend.unwrap().from, from);
        }
    }

    #[test]
    fn a_forced_blend_someone_else_breaks_off_is_blended_again_not_snapped() {
        let mut e = Engine::new(Tuning::new(Variance::High, true, 0, (2880, 2880), false), 4, Kind::ALL.to_vec());
        e.forced = Some(Kind::Thunder.into());
        assert!(matches!(e.tick(&look(0, 0, false, Holder::Nobody)), Act::Step { to: Weather { kind: Kind::Thunder, .. }, .. }));
        assert!(matches!(e.tick(&heading(FORCED_BLEND_MS / 2, 1, Kind::Thunder)), Act::Step { .. }));
        assert_eq!(e.tick(&look(FORCED_BLEND_MS, 2, false, Holder::Other)), Act::Nothing);
        match e.tick(&look(FORCED_BLEND_MS, 2, false, Holder::Other)) {
            Act::Step { from, to, t, .. } => assert_eq!((from, to, t), (hash::SUNNY, Kind::Thunder.into(), 0.0)),
            a => panic!("{a:?}"),
        }
        assert_eq!(e.tick(&heading(2 * FORCED_BLEND_MS, 3, Kind::Thunder)), Act::Hold(Kind::Thunder.into()));
    }

    /// An engine holding the sun in a fair spell until minute 2880.
    fn in_a_fair_spell() -> Engine {
        let mut e = versioned(shipped(), 1);
        e.spell = Some(Spell { kind: SpellKind::Fair, start_min: 0, end_min: 2880 });
        (e.current, e.held, e.current_end_min) = (Some(Kind::Sunny.into()), Some(Kind::Sunny.into()), 2000);
        assert_eq!(e.tick(&look(0, 1, false, Holder::Us)), Act::Nothing);
        e
    }

    #[test]
    fn a_weather_left_held_in_a_fair_spell_is_taken_back() {
        let mut e = in_a_fair_spell();
        // Clouds something else holds: the sun fades back in from there.
        let clouds = Look { from: hash::CLOUDS, to: hash::CLOUDS, ..look(10, 2, false, Holder::Other) };
        assert!(matches!(e.tick(&clouds), Act::Step { from: hash::CLOUDS, to: Weather { kind: Kind::Sunny, .. }, t: 0.0, .. }));
        // Rain a mission left: clouds first, the sun later.
        let mut e = in_a_fair_spell();
        let rain = |now, min, busy| Look { from: hash::RAIN, to: hash::RAIN, ..look(now, min, busy, Holder::Other) };
        assert_eq!(e.tick(&rain(10, 2, true)), Act::Nothing);
        assert_eq!(e.tick(&rain(500_000, 300, true)), Act::Nothing);
        assert_eq!(e.tick(&rain(500_010, 301, false)), Act::Nothing);
        assert!(matches!(e.tick(&rain(500_010 + SETTLE_MS, 311, false)), Act::Step { from: hash::RAIN, to: Weather { kind: Kind::Clouds, .. }, .. }));
        assert_eq!(e.spell.unwrap().kind, SpellKind::Fair);
    }

    #[test]
    fn a_missions_hold_is_never_released() {
        let mut e = Engine::new(Tuning::new(Variance::High, true, 0, (2880, 2880), false), 5, Kind::ALL.to_vec());
        e.tick(&look(0, 0, false, Holder::Nobody));
        let len = e.blend.unwrap().len_ms;
        e.tick(&look(len, 1, false, Holder::Nobody));
        assert_eq!(e.tick(&look(len + 5, 2, true, Holder::Other)), Act::Nothing);
    }

    #[test]
    fn a_storm_mostly_gives_way_to_clouds_before_the_sun_of_a_fair_spell() {
        let (mut all, mut clouds) = (0, 0);
        for seed in 0..100 {
            for storm in [Kind::Rain, Kind::HeavyRain, Kind::Thunder, Kind::Thunderstorm, Kind::TropicalStorm, Kind::Hurricane] {
                let mut e = Engine::new(Tuning::new(Variance::High, true, 100, (2880, 2880), false), seed, Kind::ALL.to_vec());
                e.spell = Some(Spell { kind: SpellKind::StormSystem, start_min: 0, end_min: 240 });
                (e.current, e.held, e.current_end_min) = (Some(storm.into()), Some(storm.into()), 240);
                // Straight from ours: the game's own weather doesn't come in between.
                match e.tick(&look(0, 240, false, Holder::Us)) {
                    Act::Step { from, .. } => assert_eq!(from, storm.hash()),
                    a => panic!("{a:?}"),
                }
                assert_eq!(e.spell.unwrap().kind, SpellKind::Fair);
                let k = e.current.unwrap().kind;
                assert!(!k.is_wet(), "{storm:?} to {k:?}");
                all += 1;
                if !k.is_fair() {
                    clouds += 1;
                    // For a few minutes only.
                    assert!(e.current_end_min - 240 <= 480, "{} min", e.current_end_min - 240);
                }
            }
        }
        assert!(clouds < all && clouds * 100 > all * 60, "{clouds} of {all}");
    }

    #[test]
    fn a_load_starts_afresh() {
        let mut e = Engine::new(Tuning::new(Variance::High, true, 0, (2880, 2880), false), 7, Kind::ALL.to_vec());
        e.tick(&look(0, 10_000, false, Holder::Nobody));
        let first = e.spell.unwrap();
        let a = e.tick(&look(1_000, 5_000, false, Holder::Nobody));
        assert!(matches!(a, Act::Step { .. }));
        assert_ne!(e.spell.unwrap().start_min, first.start_min);
    }

    #[test]
    fn a_fade_or_load_waits_without_letting_go() {
        let mut e = Engine::new(Tuning::new(Variance::High, true, 0, (2880, 2880), false), 8, Kind::ALL.to_vec());
        e.tick(&look(0, 0, false, Holder::Nobody));
        let mut q = look(5_000, 1, false, Holder::Nobody);
        q.quiet = true;
        assert_eq!(e.tick(&q), Act::Nothing);
        assert!(e.blend.is_some());
        assert!(matches!(e.tick(&look(6_000, 2, false, Holder::Nobody)), Act::Step { .. }));
    }

    #[test]
    fn development_keys() {
        let mut e = Engine::new(Tuning::new(Variance::High, true, 100, (480, 5760), true), 9, Kind::ALL.to_vec());
        assert!(matches!(e.tick(&look(0, 0, false, Holder::Nobody)), Act::Step { .. }));
        let first = e.current;
        assert!(matches!(e.next_now(&look(10, 1, false, Holder::Nobody)), Act::Step { .. }));
        assert_ne!(e.current, first);
        assert_eq!(e.spell.unwrap().kind, SpellKind::Fair);
        match e.storm_now(&look(20, 2, false, Holder::Nobody), Kind::Thunderstorm) {
            Act::Step { to, .. } => assert_eq!(to.kind, Kind::Thunderstorm),
            a => panic!("{a:?}"),
        }
        assert_eq!(e.spell.unwrap().kind, SpellKind::StormSystem);
        assert!(matches!(e.new_spell_now(&look(30, 3, false, Holder::Us)), Act::Step { .. }));
        assert_eq!(e.spell.unwrap().kind, SpellKind::Fair);
        assert_eq!(e.next_now(&look(40, 4, true, Holder::Nobody)), Act::Nothing);
        e.storm_now(&look(50, 5, false, Holder::Nobody), Kind::Rain);
        assert_eq!(e.set_on(false, &look(60, 6, false, Holder::Us)), Act::Release);
        assert_eq!(e.set_on(true, &look(70, 7, false, Holder::Nobody)), Act::Nothing);
        assert!(e.spell.is_none());
    }

    #[test]
    fn a_forced_weather_is_held_and_comes_back() {
        let mut e = Engine::new(tuning(Variance::High), 1, Kind::ALL.to_vec());
        e.forced = Some(Kind::Hurricane.into());
        match e.tick(&look(0, 0, false, Holder::Nobody)) {
            Act::Step { to, len_ms, .. } => assert_eq!((to, len_ms), (Kind::Hurricane.into(), FORCED_BLEND_MS)),
            a => panic!("{a:?}"),
        }
        assert_eq!(e.tick(&look(FORCED_BLEND_MS, 10_000, false, Holder::Nobody)), Act::Hold(Kind::Hurricane.into()));
        // Days later it is still the hurricane.
        assert_eq!(e.tick(&look(FORCED_BLEND_MS + 10, 100_000, false, Holder::Us)), Act::Nothing);
        // A mission lets go; afterwards the hurricane comes back.
        assert_eq!(e.tick(&look(FORCED_BLEND_MS + 20, 100_001, true, Holder::Us)), Act::Release);
        let t = FORCED_BLEND_MS + 100_000;
        e.tick(&look(t, 100_100, false, Holder::Other));
        match e.tick(&look(t + SETTLE_MS, 100_200, false, Holder::Other)) {
            Act::Step { to, .. } => assert_eq!(to.kind, Kind::Hurricane),
            a => panic!("{a:?}"),
        }
    }

    #[test]
    fn the_chapter_decides_the_season() {
        // Chapter 3 reached (flags of 1 to 3 set), the save stuck on chapter 1's winter: spring.
        let set = [0x0161_2DBB, 0x63F7_F2EB, 0x35C1_167E];
        let (n, s) = chapter_season(|f| set.contains(&f), WINTER, 0xD74C_17E3).unwrap();
        assert_eq!((n, s.season, s.cycle), (3, SPRING, 0x6F9D_6D8A));
        // No flags readable: the chapter whose season it is on.
        let (n, _) = chapter_season(|_| false, SUMMER, 0xE402_EEEA).unwrap();
        assert_eq!(n, 4);
        // Before chapter 1 (start-up winter cycle): nothing to set.
        assert_eq!(chapter_season(|_| false, WINTER, 0xB0DC_B669), None);
    }

    #[test]
    fn fast_blends_are_short() {
        let fast = Tuning::new(Variance::Low, true, 40, (480, 5760), true);
        assert!(fast.blend_ms().1 <= 30_000);
        // Varied ones: half as long as on the usual clock.
        let varied = fast.with_fades(Fades::Varied);
        let (lo, hi) = Tuning { fast: false, ..varied }.blend_ms();
        assert_eq!(varied.blend_ms(), (lo / 2, hi / 2));
    }

    #[test]
    fn coming_in_the_weather_is_there_at_once_partway_through_a_spell() {
        let mut partway = 0;
        for seed in 0..40 {
            let mut e = Engine::new(Tuning::new(Variance::High, true, 0, (2880, 2880), false), seed, Kind::ALL.to_vec());
            e.snap_next();
            match e.tick(&look(0, 10_000, false, Holder::Nobody)) {
                Act::Hold(k) => {
                    assert!(!k.kind.is_fair());
                    assert_eq!((e.held, e.blend), (Some(k), None));
                }
                a => panic!("{a:?}"),
            }
            let s = e.spell.unwrap();
            assert!(s.start_min <= 10_000 && s.end_min > 10_000);
            if s.start_min < 10_000 {
                partway += 1;
            }
            // Later changes blend as usual.
            let end = e.current_end_min;
            assert!(matches!(e.tick(&look(1_000, end, false, Holder::Us)), Act::Step { .. }));
        }
        assert!(partway > 30, "{partway}");
    }

    #[test]
    fn after_a_load_the_weather_is_back_at_once_but_not_after_a_mission() {
        let mut e = Engine::new(Tuning::new(Variance::High, true, 0, (2880, 2880), false), 21, Kind::ALL.to_vec());
        e.tick(&look(0, 0, false, Holder::Nobody));
        let len = e.blend.unwrap().len_ms;
        let held = match e.tick(&look(len, 1, false, Holder::Nobody)) {
            Act::Hold(k) => k,
            a => panic!("{a:?}"),
        };
        // A save loads: the screen goes quiet and the game's weather comes back with it.
        let mut q = look(len + 10, 2, false, Holder::Nobody);
        q.quiet = true;
        assert_eq!(e.tick(&q), Act::Nothing);
        assert_eq!(e.tick(&look(len + 20, 3, false, Holder::Nobody)), Act::Hold(held));
        // A mission: given back, then blended back in.
        assert_eq!(e.tick(&look(len + 30, 4, true, Holder::Us)), Act::Release);
        e.tick(&look(len + 40, 5, false, Holder::Other));
        match e.tick(&look(len + 40 + SETTLE_MS, 6, false, Holder::Other)) {
            Act::Step { to, .. } => assert_eq!(to, held),
            a => panic!("{a:?}"),
        }
    }

    #[test]
    fn a_weather_that_comes_late_fades_in() {
        for seed in 1..=20 {
            let (mut e, l) = midway(seed);
            let (l, saved) = (Look { holder: Holder::Nobody, ..l }, e.saved());
            let mut there = versioned(e.tuning, seed);
            assert!(there.restore(saved.clone(), l.clock_min));
            there.snap_next();
            e = there.clone();
            assert!(matches!(there.tick(&l), Act::Hold(_) | Act::Mix { .. }), "seed {seed}");
            e.comes_late();
            match e.tick(&l) {
                Act::Step { t, .. } => assert_eq!(t, 0.0, "seed {seed}"),
                // (It is the sky there is already.)
                a => assert!(e.held.is_some_and(|w| w.hash == l.shown()), "seed {seed}: {a:?}"),
            }
        }
    }

    #[test]
    fn a_forced_weather_is_there_at_once_when_coming_in() {
        let mut e = Engine::new(tuning(Variance::High), 1, Kind::ALL.to_vec());
        e.forced = Some(Kind::Hurricane.into());
        e.snap_next();
        assert_eq!(e.tick(&look(0, 0, false, Holder::Nobody)), Act::Hold(Kind::Hurricane.into()));
        assert_eq!(e.tick(&look(10, 1, false, Holder::Us)), Act::Nothing);
    }

    #[test]
    fn the_weather_carries_on_after_a_restart() {
        let mut e = Engine::new(Tuning::new(Variance::High, true, 0, (2880, 2880), false), 22, Kind::ALL.to_vec());
        e.tick(&look(0, 500, false, Holder::Nobody));
        let len = e.blend.unwrap().len_ms;
        e.tick(&look(len, 501, false, Holder::Nobody));
        let saved = e.saved();
        // The game restarts: a new engine carries on from the saved weather at once.
        let mut f = Engine::new(Tuning::new(Variance::High, true, 0, (2880, 2880), false), 99, Kind::ALL.to_vec());
        assert!(f.restore(saved.clone(), 600));
        f.snap_next();
        assert_eq!(f.tick(&look(0, 600, false, Holder::Nobody)), Act::Hold(saved.current.unwrap()));
        assert_eq!(f.spell, saved.spell);
        assert_eq!(f.current_end_min, saved.current_end_min);
        // Same choices from then on as the old engine would have made.
        let end = saved.current_end_min;
        let a = e.tick(&look(len + 10, end, false, Holder::Us));
        let b = f.tick(&look(10, end, false, Holder::Us));
        match (a, b) {
            (Act::Step { to: x, .. }, Act::Step { to: y, .. }) => assert_eq!(x, y),
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn a_saved_spell_carries_on_with_other_settings() {
        let spell = |kind| Some(Spell { kind, start_min: 0, end_min: 1_000 });
        let saved = |kind, current| Saved {
            partner: None,
            spell: spell(kind),
            current,
            current_end_min: 500,
            stormy_since: None,
            rng: 5,
            planned: Vec::new(),
            sure_min: None,
            unrest: None,
            cycle: None,
            settings: String::new(),
        };
        let engine = |share| Engine::new(Tuning::new(Variance::High, true, share, (240, 480), false), 1, Kind::ALL.to_vec());
        assert!(engine(0).restore(saved(SpellKind::Fair, Some(Kind::Sunny.into())), 100));
        // A fair spell without a weather, from before those were the mod's own.
        assert!(!engine(40).restore(saved(SpellKind::Fair, None), 100));
        // A kind of spell or a weather that they turn off lasts until its time is up.
        for (share, kind, weather) in [(100, SpellKind::Mixed, Kind::Rain), (40, SpellKind::Mixed, Kind::Sunny), (40, SpellKind::Light, Kind::Clear)] {
            let mut e = engine(share);
            assert!(e.restore(saved(kind, Some(weather.into())), 100));
            assert_eq!((e.current, e.current_end_min), (Some(weather.into()), 500));
        }
        assert!(!engine(40).restore(saved(SpellKind::Mixed, None), 100));
        assert!(!engine(40).restore(saved(SpellKind::Mixed, Some(Kind::Rain.into())), 1_000));
        // One that this game doesn't have.
        let mut only_rain = Engine::new(Tuning::new(Variance::High, true, 40, (240, 480), false), 1, vec![Kind::Rain, Kind::Clouds, Kind::Thunder]);
        assert!(!only_rain.restore(saved(SpellKind::Mixed, Some(Kind::Hurricane.into())), 100));
        // Longer than the settings draw them now: it stays as it was.
        let mut e = engine(40);
        assert!(e.restore(saved(SpellKind::Mixed, Some(Kind::Rain.into())), 100));
        assert_eq!(e.spell, spell(SpellKind::Mixed));
        let mut f = engine(40);
        assert!(f.restore(saved(SpellKind::Fair, Some(Kind::HighPressure.into())), 100));
        f.snap_next();
        assert_eq!(f.tick(&look(0, 101, false, Holder::Nobody)), Act::Hold(Kind::HighPressure.into()));
    }

    #[test]
    fn the_mission_flag_counts_once_it_has_been_seen_off() {
        let mut f = MissionFlag::default();
        // On from the start (a script that never let go of it): not taken as a mission.
        assert!(!f.update(Some(true), 0));
        assert!(!f.update(Some(false), 1_000));
        assert!(f.update(Some(true), 2_000));
        assert!(!f.update(Some(false), 3_000));
        assert!(!f.update(None, 4_000));
    }

    #[test]
    fn a_mission_flag_left_on_for_an_hour_stops_counting_until_it_goes_off() {
        let mut f = MissionFlag::default();
        f.update(Some(false), 0);
        assert!(f.update(Some(true), 10));
        assert!(f.update(Some(true), 10 + MissionFlag::STUCK_MS - 1));
        assert!(!f.stuck);
        assert!(!f.update(Some(true), 10 + MissionFlag::STUCK_MS));
        assert!(f.stuck);
        assert!(!f.update(Some(true), 10 + 2 * MissionFlag::STUCK_MS));
        assert!(!f.update(Some(false), 20 + 2 * MissionFlag::STUCK_MS));
        assert!(!f.stuck);
        assert!(f.update(Some(true), 30 + 2 * MissionFlag::STUCK_MS));
    }

    /// Who holds the weather, and which.
    const US: (Holder, i32) = (Holder::Us, 3);
    const NOBODY: (Holder, i32) = (Holder::Nobody, -1);
    const OTHER: (Holder, i32) = (Holder::Other, 5);
    const UNKNOWN: (Holder, i32) = (Holder::Unknown, -1);

    #[test]
    fn a_mission_that_leaves_the_weather_alone_does_not_stop_the_spells() {
        for mission in [Mission::Maybe, Mission::Yes] {
            let mut m = MissionWeather::default();
            assert!(!seen(&mut m, Mission::No, OTHER, true, 0));
            // A side job: the engine's hold stays.
            assert!(!seen(&mut m, mission, US, true, 0));
            // Ours is still blending in, so nothing is held yet: the cycle running is no mission's doing.
            assert!(!seen(&mut m, mission, NOBODY, false, 0));
        }
    }

    /// As it goes on with the game's clock running as usual.
    fn seen(m: &mut MissionWeather, mission: Mission, who: (Holder, i32), ours: bool, now_ms: u64) -> bool {
        m.update(mission, who, ours, GameClock { ran: now_ms as i64 / 5_000, stands: false }, now_ms)
    }

    #[test]
    fn a_mission_goes_on_for_as_long_as_the_games_clock_doesnt_run() {
        const S: u64 = 1_000;
        let clock = |ran, stands| GameClock { ran, stands };
        // As in the game: the flag goes off, nothing holds a weather any more, and a last part follows with
        // the clock slowed down (24 s a minute), then standing still for a quarter of an hour.
        let mut m = MissionWeather::default();
        assert!(m.update(Mission::Yes, OTHER, true, clock(0, false), 0));
        assert!((1..96).all(|s| m.update(Mission::Maybe, NOBODY, false, clock(s as i64 / 24, false), s * S)));
        assert!((96..1_000).all(|s| m.update(Mission::Maybe, NOBODY, false, clock(4, true), s * S)));
        // It runs again: free roam.
        assert!((1_000..1_005).all(|s| m.update(Mission::Maybe, NOBODY, false, clock(4 + (s as i64 - 1_000) / 5, false), s * S)));
        assert!(!m.update(Mission::Maybe, NOBODY, false, clock(9, false), 1_025 * S));
        // Ours is taken off again and again, by nothing that holds: only where the clock stands still is that
        // a mission. One that is held all the time doesn't keep the weather away for ever.
        assert!(!m.update(Mission::Maybe, NOBODY, true, clock(20, false), 2_000 * S));
        assert!(m.update(Mission::Maybe, NOBODY, true, clock(20, true), 2_001 * S));
        assert!((2_002..3_201).all(|s| m.update(Mission::Maybe, NOBODY, false, clock(20, true), s * S)));
        assert!(!m.update(Mission::Maybe, NOBODY, false, clock(20, true), 3_201 * S));
        assert!(!m.update(Mission::No, NOBODY, true, clock(20, true), 3_202 * S));
    }

    #[test]
    fn a_mission_that_sets_or_clears_the_weather_keeps_it_until_it_ends() {
        let mut m = MissionWeather::default();
        assert!(seen(&mut m, Mission::Yes, OTHER, true, 0));
        // The engine let go meanwhile: still the mission's, however long it lasts.
        assert!(seen(&mut m, Mission::Yes, NOBODY, false, 0));
        assert!(seen(&mut m, Mission::Yes, NOBODY, false, 3 * 60 * 60_000));
        assert!(seen(&mut m, Mission::Yes, US, false, 3 * 60 * 60_000));
        assert!(!seen(&mut m, Mission::No, OTHER, false, 3 * 60 * 60_000));
        assert!(!seen(&mut m, Mission::Yes, US, true, 3 * 60 * 60_000));
        // Clearing the engine's hold counts too.
        assert!(seen(&mut m, Mission::Yes, NOBODY, true, 3 * 60 * 60_000));
        let mut u = MissionWeather::default();
        assert!(seen(&mut u, Mission::Yes, UNKNOWN, true, 0));
    }

    #[test]
    fn what_is_maybe_no_mission_has_the_weather_only_while_it_holds_one() {
        const S: u64 = 1_000;
        let mut m = MissionWeather::default();
        // Ours is cleared (a load does that), and a little later something holds its own for ten minutes.
        assert!((0..50).all(|s| !seen(&mut m, Mission::Maybe, NOBODY, s < 5, s * S)));
        assert!((50..650).all(|s| seen(&mut m, Mission::Maybe, OTHER, false, s * S)));
        // It lets go: the weather is free a minute later, and stays so.
        assert!((650..710).all(|s| seen(&mut m, Mission::Maybe, NOBODY, false, s * S)));
        assert!((710..9_000).all(|s| !seen(&mut m, Mission::Maybe, NOBODY, false, s * S)));
        // The game's timer goes back (a load): counted anew.
        assert!(seen(&mut m, Mission::Maybe, OTHER, true, 9_000 * S));
        assert!((0..60).all(|s| seen(&mut m, Mission::Maybe, NOBODY, false, s * S)));
        assert!(!seen(&mut m, Mission::Maybe, NOBODY, false, 60 * S));
    }

    #[test]
    fn a_weather_left_behind_is_not_a_missions_for_ever() {
        const MIN: u64 = 60_000;
        let mut m = MissionWeather::default();
        assert!((0..20).all(|t| seen(&mut m, Mission::Maybe, OTHER, false, t * MIN)));
        assert!((20..25).all(|t| !seen(&mut m, Mission::Maybe, OTHER, false, t * MIN)));
        // Another one held meanwhile is news, and so is any once ours is up again.
        let mut b = m;
        assert!(seen(&mut b, Mission::Maybe, (Holder::Other, 8), false, 25 * MIN));
        assert!(!seen(&mut m, Mission::Maybe, US, true, 25 * MIN));
        assert!(seen(&mut m, Mission::Maybe, OTHER, true, 26 * MIN));
        // Once the flag has told a mission, a minute is enough.
        let mut m = MissionWeather::default();
        assert!(seen(&mut m, Mission::Yes, OTHER, true, 0));
        assert!(seen(&mut m, Mission::Maybe, OTHER, false, 30 * MIN));
        assert!(!seen(&mut m, Mission::Maybe, OTHER, false, 31 * MIN));
        // And if a mission starts then, what is held is its own.
        assert!(seen(&mut m, Mission::Yes, OTHER, false, 32 * MIN));
        assert!(!seen(&mut m, Mission::No, OTHER, false, 60 * MIN));
        assert!(seen(&mut m, Mission::Maybe, OTHER, false, 70 * MIN));
        assert!(!seen(&mut m, Mission::Maybe, OTHER, false, 71 * MIN));
    }

    #[test]
    fn the_engines_own_blend_from_the_cycle_is_not_a_mission_clearing_its_hold() {
        let mut e = Engine::new(Tuning::new(Variance::High, true, 0, (240, 240), false), 6, Kind::ALL.to_vec());
        // A blend from the cycle: nothing is held yet, so nobody holds the weather.
        assert!(matches!(e.tick(&look(0, 0, false, Holder::Nobody)), Act::Step { .. }));
        assert!(!e.holding());
        let mut m = MissionWeather::default();
        assert!(!seen(&mut m, Mission::Yes, NOBODY, e.holding(), 0));
        // Once held, a mission clearing the hold does count.
        let len = e.blend.unwrap().len_ms;
        assert!(matches!(e.tick(&look(len, 1, false, Holder::Nobody)), Act::Hold(_)));
        assert!(e.holding());
        assert!(seen(&mut m, Mission::Yes, NOBODY, e.holding(), len));
    }

    #[test]
    fn who_holds_the_weather_from_the_games_hold_and_ours() {
        assert_eq!(holder_of(None, Some(3), None), Holder::Unknown);
        assert_eq!(holder_of(Some(-1), Some(3), None), Holder::Nobody);
        assert_eq!(holder_of(Some(3), Some(3), None), Holder::Us);
        assert_eq!(holder_of(Some(5), Some(3), None), Holder::Other);
        assert_eq!(holder_of(Some(5), None, None), Holder::Other);
        // The game may keep the hold of a weather the engine let go of while it blends back to
        // its cycle: that one is nobody's.
        assert_eq!(holder_of(Some(3), None, Some(3)), Holder::Nobody);
        assert_eq!(holder_of(Some(5), None, Some(3)), Holder::Other);
    }

    /// How far ahead the tests plan: a day of the game's and a little more.
    const PLANNED: i64 = 3_750;

    /// The weathers `e` shows from `l` on, minute by minute, played with a tick every `step` ms.
    fn play_finely(e: &mut Engine, l: &Look, minutes: i64, step: u64) -> Vec<Option<Sky>> {
        const MINUTE_MS: u64 = 2_000;
        let mut out = Vec::new();
        let (mut from, mut to, mut blend) = l.sky();
        for ms in (step..=minutes as u64 * MINUTE_MS + step).step_by(step as usize) {
            let clock_min = l.clock_min + (ms / MINUTE_MS) as i64;
            let holder = if e.held.is_some() { Holder::Us } else { Holder::Nobody };
            let at = Look { now_ms: l.now_ms + ms, clock_min, from, to, blend, holder, hour: hour_at(clock_min), busy: false, ..*l };
            e.tick(&at);
            e.plan(&at, PLANNED, |m| hour_at(clock_min + m));
            (from, to, blend) = e.sky(at.now_ms).unwrap_or((from, to, blend));
            if out.len() <= (clock_min - l.clock_min) as usize {
                out.push(e.sky(at.now_ms));
            }
        }
        out
    }

    /// The in-game hour at a minute of the weather clock: two and a half weather minutes to one of
    /// the game's.
    fn hour_at(clock_min: i64) -> u32 {
        ((clock_min * 2 / 5 / 60) % 24) as u32
    }

    /// Checks the weathers told ahead against the ones then played: at each minute the same, or within
    /// two minutes of a change, but for a mix by halves (its share gets where it should be a little
    /// later). How many changes were told.
    fn told_right(e: &Engine, l: &Look, minutes: i64, what: &str) -> usize {
        let told = e.ahead(l, minutes, 2_000, |m| hour_at(l.clock_min + m));
        let played = play_finely(&mut e.clone(), l, minutes, 400);
        for (m, sky) in played.iter().enumerate() {
            let min = l.clock_min + m as i64;
            let then = |min: i64| told[told.partition_point(|c| c.from_min <= min).max(1) - 1];
            let by_halves = then(min).mix.is_some() && sky.is_some_and(|s| (s.2 - 0.5).abs() < 0.03);
            let right = by_halves || (-2..=2).any(|off| then(min + off).weather == sky.map(shown));
            assert!(right, "{what}: {sky:?} at {min}, but told {:?} in {told:?}", then(min));
        }
        told.len()
    }

    /// An engine somewhere in its play, now and then in the middle of a change, and a look then.
    fn midway(seed: u64) -> (Engine, Look) {
        let v = [Variance::High, Variance::Extreme, Variance::Low][seed as usize % 3];
        let t = Tuning { variance: v, spell_min: (600, 5_400), ..shipped() };
        let mut e = versioned(t, seed);
        e.snap_next();
        let start = 1_000_000 + seed as i64 * 977;
        let mut l = Look { hour: hour_at(start), ..look(50_000, start, false, Holder::Nobody) };
        e.tick(&l);
        // Some in a long spell.
        if seed % 4 == 3 {
            settle_in(&mut e, LONG[seed as usize / 4 % 3], &l);
        }
        let into = (seed as i64 * 131) % 900;
        play_finely(&mut e, &l, into, 400);
        l = Look { now_ms: l.now_ms + (into as u64 * 2_000 + 400) / 400 * 400, clock_min: start + into, ..l };
        (l.from, l.to, l.blend) = e.sky(l.now_ms).unwrap();
        l.hour = hour_at(l.clock_min);
        l.holder = if e.held.is_some() { Holder::Us } else { Holder::Nobody };
        (e, l)
    }

    #[test]
    fn the_weathers_told_ahead_are_the_ones_that_come() {
        let mut changes = 0;
        for seed in 1..=40 {
            let (e, l) = midway(seed);
            changes += told_right(&e, &l, 3_600, &format!("seed {seed}"));
        }
        assert!(changes > 200, "only {changes} weathers");
    }

    /// The game's clock as it was timed in the game: 7 seconds a minute in the evening, 2 at night, and now
    /// and then quite another speed, which the mod doesn't know yet (`now`).
    struct Clock {
        rng: Rng,
        hours: Hours,
        now: u64,
        /// The minute of the weather clock, and real ms of play since it began.
        min: i64,
        ms: u64,
    }

    const SPEEDS: [u32; 24] = [
        2_500, 2_800, 2_700, 3_000, 3_300, 3_600, 3_900, 4_200, 4_700, 4_700, 5_500, 5_200, 4_300, 4_200, 3_800, 4_700, 6_200, 7_000,
        7_100, 7_100, 6_800, 5_500, 2_800, 2_000,
    ];

    impl Clock {
        fn new(seed: u64, min: i64) -> Clock {
            Clock { rng: Rng::new(seed), hours: Hours::new(0, 0, 30, SPEEDS), now: 2_000, min, ms: 0 }
        }

        /// So many ms of play later.
        fn tick(&mut self, e: &mut Engine, ms: u64) {
            self.ms += ms;
            while self.ms >= self.now {
                self.ms -= self.now;
                self.min += 1;
                if self.min % 97 == 0 {
                    let hour = self.hours.hour(self.min) as usize;
                    self.now = SPEEDS[hour] as u64 * 2 / 5 * self.rng.between(60, 170) / 100;
                }
                if self.min % 400 == 0 {
                    // What it is taken to last changes, for all that is still to be drawn.
                    let by = self.rng.between(70, 140) as u32;
                    self.hours = self.hours.with_pace(SPEEDS.map(|ms| ms * by / 100));
                }
            }
            (e.hours, e.minute_ms) = (self.hours, Some(self.now));
        }
    }

    #[test]
    fn the_hours_told_stay_whatever_the_speed_of_the_games_clock() {
        let (mut told_n, mut moved, mut late) = (0, 0, Vec::new());
        for seed in 1..=6 {
            let mut e = versioned(shipped(), seed);
            let mut clock = Clock::new(seed, 500_000 + seed as i64 * 777);
            let mut l = look(50_000, clock.min, false, Holder::Nobody);
            e.snap_next();
            let mut told: Vec<Coming> = Vec::new();
            let mut plan: Vec<Planned> = Vec::new();
            let mut due: Vec<Coming> = Vec::new();
            let end = clock.min + 3 * 3_600;
            while clock.min < end {
                clock.tick(&mut e, 250);
                let before = l;
                l = Look { now_ms: l.now_ms + 250, clock_min: clock.min, hour: clock.hours.hour(clock.min), ..l };
                e.tick(&l);
                shown_by(&e, &mut l);
                e.plan(&l, PLANNED, |m| clock.hours.hour(l.clock_min + m));
                // Halfway to a weather that was told, or to the other one of a mix.
                if l.shown() != before.shown() {
                    let i = due.iter().position(|c| c.weather == Some(l.shown()) && (c.from_min - l.clock_min).abs() < 150);
                    late.extend(i.map(|i| (l.clock_min - due.remove(i).from_min).abs()));
                }
                if l.clock_min == before.clock_min || l.clock_min % 5 != 0 {
                    continue;
                }
                // The plan as it was, all of it, but for what has come.
                let still: Vec<_> = plan.iter().skip_while(|p| e.planned.front().is_none_or(|f| f.start_min != p.start_min)).copied().collect();
                assert!(plan.len() - still.len() <= 1 && e.planned.iter().zip(&still).all(|(a, b)| a == b), "seed {seed} at {}", l.clock_min);
                assert!(e.planned.len() >= still.len());
                plan = e.planned.iter().copied().collect();
                let now: Vec<Coming> = e.ahead(&l, 3_600, 2_000, |m| clock.hours.hour(l.clock_min + m));
                // (A minute of the game's is two and a half of these.)
                let there = |c: &Coming| now.iter().any(|n| n.weather == c.weather && (n.from_min - c.from_min).abs() <= 2);
                for c in told.iter().filter(|c| c.weather.is_some() && c.from_min > l.clock_min + 15) {
                    told_n += 1;
                    moved += !there(c) as usize;
                }
                due.retain(|c| c.from_min > l.clock_min - 300);
                due.extend(now.iter().filter(|c| c.weather.is_some() && c.from_min > l.clock_min && !told.contains(c)));
                told = now;
            }
        }
        assert!(told_n > 50_000 && moved * 10_000 < told_n, "{moved} of {told_n} moved");
        late.sort();
        let at = |percent: usize| late[late.len() * percent / 100];
        println!("{} changes came {} weather minutes off at most in half of them, {} in nine of ten, {} in all", late.len(), at(50), at(90), late[late.len() - 1]);
        assert!(late.len() > 60 && at(50) <= 5 && at(90) <= 25, "{late:?}");
    }

    #[test]
    fn changes_and_weathers_last_minutes_of_play_by_day_and_by_night() {
        let mut lasted: [Vec<(u64, u64)>; 2] = [Vec::new(), Vec::new()]; // (a weather, the change to it), in s of play
        for seed in 1..=12 {
            let mut e = versioned(shipped().with_long(LongSpells::Off), seed);
            e.hours = Hours::new(0, 0, 30, SPEEDS);
            let hours = e.hours;
            let l = Look { hour: hours.hour(9_000), ..look(0, 9_000, false, Holder::Nobody) };
            e.tick(&l);
            e.plan(&l, 100_000, |m| hours.hour(9_000 + m));
            for p in &e.planned {
                let night = !(6..22).contains(&hours.hour(p.start_min)) as usize;
                lasted[night].push((hours.play_min(p.start_min, p.end_min) * 2, hours.play_ms(p.start_min, p.fade_ms) / 1_000));
            }
        }
        let middle = |of: &[u64]| {
            let mut of = of.to_vec();
            of.sort();
            of[of.len() / 2]
        };
        for of in &lasted {
            let (weathers, fades): (Vec<u64>, Vec<u64>) = of.iter().copied().unzip();
            // High: 8 to 24 minutes, now and then longer. (Less for one that goes on in the next sky.)
            assert!(of.len() > 300 && (780..1_300).contains(&middle(&weathers)) && (290..410).contains(&middle(&fades)), "{} {}", middle(&weathers), middle(&fades));
            // None quicker than two and a half minutes, but where the sun burns the fog off soon.
            let quick = of.iter().filter(|&&(w, f)| f < 149 && w > 225).count();
            assert_eq!(quick, 0);
            assert!(of.iter().all(|&(w, f)| f <= w * 2 / 3 + 2 || w < 100), "{:?}", of.iter().find(|&&(w, f)| f > w * 2 / 3 + 2));
        }
    }

    #[test]
    fn a_change_keeps_to_its_hour_without_getting_quicker_than_it_may() {
        // The clock runs at another speed than when it was planned: as fast, half as fast, three times.
        for (minute_ms, takes) in [(2_000, 300), (4_000, 600), (667, 150)] {
            let mut s = Sim::in_a_mix();
            let spell = s.e.spell.unwrap();
            let p = Planned { spell, weather: Kind::DarkOvercast.into(), partner: None, start_min: 0, end_min: 4_000, fade_ms: 300_000 };
            (s.e.partner, s.e.mixing, s.e.held) = (None, None, Some(Kind::Clouds.into()));
            (s.l.from, s.l.to, s.l.blend) = (Kind::Clouds.hash(), Kind::Clouds.hash(), 0.0);
            let from = s.l.clock_min;
            s.e.planned = [Planned { start_min: from, end_min: from + 4_000, ..p }].into();
            (s.e.current_end_min, s.e.minute_ms) = (from, Some(minute_ms));
            let start = s.l.now_ms;
            let mut steps: Vec<f32> = Vec::new();
            let mut half = None;
            while s.e.held != Some(Kind::DarkOvercast.into()) || s.e.blend.is_some() {
                s.l.now_ms += 100;
                s.l.clock_min = from + ((s.l.now_ms - start) / minute_ms) as i64;
                s.l.holder = Holder::Us;
                if let Act::Step { t, .. } = s.e.tick(&s.l) {
                    steps.push(t);
                    half = half.or((t >= 0.5).then_some(s.l.clock_min));
                }
                (s.l.from, s.l.to, s.l.blend) = s.e.sky(s.l.now_ms).unwrap();
                assert!(s.l.now_ms - start < 2_000_000);
            }
            let took = (s.l.now_ms - start) / 1_000;
            assert!(took.abs_diff(takes) <= 5, "{minute_ms}: {took} s");
            assert!(steps.windows(2).all(|w| (0.0..0.002).contains(&(w[1] - w[0]))));
            // Halfway at its hour, 75 weather minutes on, unless that would be too quick.
            assert!((half.unwrap() - from - 75).abs() <= if minute_ms < 1_000 { 40 } else { 2 }, "{minute_ms}: {half:?} from {from}");
        }
    }

    #[test]
    fn a_change_under_way_goes_along_when_the_clock_changes_speed() {
        let mut s = Sim::in_a_mix();
        let spell = s.e.spell.unwrap();
        (s.e.partner, s.e.mixing, s.e.held) = (None, None, Some(Kind::Clouds.into()));
        (s.l.from, s.l.to, s.l.blend) = (Kind::Clouds.hash(), Kind::Clouds.hash(), 0.0);
        let from = s.l.clock_min;
        s.e.planned = [Planned { spell, weather: Kind::DarkOvercast.into(), partner: None, start_min: from, end_min: from + 4_000, fade_ms: 600_000 }].into();
        s.e.current_end_min = from;
        // 300 weather minutes: a hundred at 3.3 s, then the rest at 1.2 s, then at 2.5.
        let (mut clock, mut into, mut last) = (from, 0, 0.0);
        while s.e.held != Some(Kind::DarkOvercast.into()) || s.e.blend.is_some() {
            let minute_ms = if clock < from + 100 { 3_300 } else if clock < from + 200 { 1_200 } else { 2_500 };
            (s.l.now_ms, into) = (s.l.now_ms + 100, into + 100);
            if into >= minute_ms {
                (into, clock) = (0, clock + 1);
            }
            (s.l.clock_min, s.l.holder, s.e.minute_ms) = (clock, Holder::Us, Some(minute_ms));
            if let Act::Step { t, .. } = s.e.tick(&s.l) {
                assert!((0.0..0.001).contains(&(t - last)), "{last} to {t}");
                // (Near where it is due, all along.)
                assert!((t - (clock - from) as f32 / 300.0).abs() < 0.02, "{t} at {}", clock - from);
                last = t;
            }
            (s.l.from, s.l.to, s.l.blend) = s.e.sky(s.l.now_ms).unwrap();
        }
        assert!((clock - from - 300).abs() <= 2, "{}", clock - from);
    }

    #[test]
    fn a_plan_in_minutes_of_play_keeps_the_hours_it_had() {
        // As versions up to 1.0.0 told it: so many real ms on, by how long they took each hour to last.
        let took: [u32; 24] = std::array::from_fn(|h| [8_133, 3_037, 6_309, 5_000, 1_999][h % 5]);
        for (seed, game_min) in [(3, 525), (4, 1_321), (5, 77_777)] {
            let (mut e, l) = midway(seed);
            e.plan(&l, 7_200, |m| hour_at(l.clock_min + m));
            let told_then = |min: i64| {
                let (mut ms, mut at) = ((min - l.clock_min) * 2_000, game_min);
                loop {
                    let minute_ms = took[(at / 60 % 24) as usize] as i64;
                    if ms < minute_ms {
                        return at;
                    }
                    (ms, at) = (ms - minute_ms, at + 1);
                }
            };
            let words = |c: &Coming| (c.weather, c.mix.map(|m| m.0));
            let mut old = e.ahead(&l, 6_000, 2_000, |_| 12);
            old.retain(|c| c.from_min > l.clock_min);
            let hours = Hours::new(game_min, l.clock_min as u64 * 60_000, 30, took);
            let left = e.planned.len();
            // A state file is read with nothing under way.
            (e.blend, e.hours) = (None, hours);
            e.from_minutes_of_play(l.clock_min);
            assert_eq!(e.planned.len(), left);
            let mut before = e.current_end_min;
            for p in &e.planned {
                assert!(p.start_min == before && p.end_min > p.start_min && p.spell.end_min > p.spell.start_min, "{p:?}");
                before = p.end_min;
            }
            let mut new = e.ahead(&l, 18_000, 2_000, |_| 12);
            new.retain(|c| c.from_min > l.clock_min);
            let mut same = 0;
            for c in old.iter().filter(|c| c.weather.is_some() && c.from_min > e.planned[0].start_min) {
                let then = told_then(c.from_min);
                // (Where a mix turns from one to the other goes by its own waves.)
                same += new.iter().any(|n| words(n) == words(c) && (hours.game_min(n.from_min) - then).abs() <= 1) as usize;
            }
            assert!(same >= 5 && same * 10 >= old.len() * 7, "{same} of {old:?}");
            for p in &e.planned {
                assert!(e.hours.play_ms(p.start_min, p.fade_ms) <= 2 * 1_440_000, "{p:?}");
            }
        }
    }

    #[test]
    fn the_hours_told_stay_after_a_restart_with_other_speeds_timed_since() {
        for seed in 1..=20 {
            let (mut e, l) = midway(seed);
            e.plan(&l, 3_600, |m| hour_at(l.clock_min + m));
            let hours = Hours::new(500, l.clock_min as u64 * 60_000, 30, std::array::from_fn(|h| [1_200, 13_000, 2_400, 8_133][h % 4]));
            // Also with other settings, but for those of the fades.
            for tuning in [e.tuning, Tuning { variance: Variance::Medium, mixes: 5, ..e.tuning }] {
                let mut new = versioned(tuning, 1);
                new.hours = hours;
                assert!(new.restore(e.saved(), l.clock_min));
                assert_eq!(new.planned, e.planned, "seed {seed}");
            }
        }
    }

    #[test]
    fn a_save_from_a_little_earlier_lets_the_plan_wait() {
        let (mut e, mut l) = midway(6);
        let (plan, end, current) = (e.planned.clone(), e.current_end_min, e.current);
        l.clock_min -= 400;
        l.now_ms += 3_000;
        e.wait_from(l.clock_min);
        assert!(e.spell.unwrap().start_min <= l.clock_min);
        assert!(!matches!(e.tick(&l), Act::Release));
        let times = |plan: &VecDeque<Planned>| plan.iter().map(|p| (p.weather, p.start_min, p.end_min, p.fade_ms)).collect::<Vec<_>>();
        assert_eq!((times(&e.planned), e.current_end_min, e.current), (times(&plan), end, current));
        // And after a restart just then, too.
        let s = e.saved();
        let mut new = versioned(e.tuning, 1);
        assert!(new.restore(s, l.clock_min));
        assert_eq!((times(&new.planned), new.current_end_min), (times(&plan), end));
    }

    #[test]
    fn back_before_a_jump_the_plan_is_what_it_was_then() {
        let words = |e: &Engine| (e.current, e.partner, e.current_end_min, e.planned.iter().map(|p| (p.weather, p.start_min, p.end_min, p.fade_ms)).collect::<Vec<_>>());
        for seed in 1..=20 {
            let (mut e, mut l) = midway(seed);
            e.plan(&l, 3_600, |m| hour_at(l.clock_min + m));
            let (min, then, saved) = (l.clock_min, words(&e), e.saved());
            // On by ten hours, and played there for a while.
            l.clock_min += 1_500;
            for i in 0..4_000 {
                (l.now_ms, l.clock_min) = (l.now_ms + 100, l.clock_min + (i % 20 == 0) as i64);
                e.plan(&l, 3_600, |m| hour_at(l.clock_min + m));
                if !matches!(e.tick(&l), Act::Nothing) {
                    l.holder = if e.holding() { Holder::Us } else { Holder::Nobody };
                }
                if let Some(sky) = e.sky(l.now_ms) {
                    (l.from, l.to, l.blend) = sky;
                }
            }
            assert_ne!(words(&e), then);
            // In plain sight, the weather of then blends in.
            let back = Look { clock_min: min, ..l };
            let mut sight = e.clone();
            let shown = sight.held;
            assert!(sight.go_back(saved.clone(), min, &back, false));
            assert_eq!(words(&sight), then, "seed {seed}");
            match sight.tick(&back) {
                Act::Step { t, .. } => assert_eq!((t, sight.blend.unwrap().to), (0.0, then.0.unwrap()), "seed {seed}"),
                act => assert!(shown == then.0 && matches!(act, Act::Nothing | Act::Mix { .. }), "seed {seed}: {act:?}"),
            }
            // Behind a dark screen, it is there at once.
            let mut dark = e.clone();
            dark.tick(&Look { quiet: true, ..l });
            assert!(dark.go_back(saved.clone(), min, &back, false));
            dark.tick(&back);
            assert_eq!((dark.held, dark.blend.is_none(), words(&dark)), (then.0, true, then.clone()), "seed {seed}");
            // An hour before it the plan waits, some hours after it, it is on by as much.
            for (on, same) in [(-150, true), (450, false)] {
                let mut e = e.clone();
                assert!(e.go_back(saved.clone(), min, &Look { clock_min: min + on, ..l }, false));
                assert_eq!(words(&e).3.last(), then.3.last());
                assert!(e.current_end_min > min + on && (!same || words(&e) == then), "seed {seed}");
                e.tick(&Look { clock_min: min + on, ..l });
                assert_eq!(words(&e).3.last(), then.3.last());
            }
        }
        // Not with one weather all the time.
        let (mut e, l) = midway(6);
        e.forced = Some(Kind::Rain.into());
        assert!(!e.go_back(e.saved(), l.clock_min, &l, false));
    }

    #[test]
    fn back_to_hours_that_were_jumped_over_no_sure_day_moves() {
        // A mission's clock goes on by a day but for some hours, runs on, and is then set back to that day's morning. The
        // plan goes back there out of the one from before the first jump ([`Engine::go_back`]).
        let hours = |h: i64| h * DAY_MIN / 24;
        let words = |p: &Planned| (p.weather, p.partner, p.start_min, p.end_min, p.fade_ms);
        let (mut new_days, mut longer, mut refused, mut alike) = (0, 0, 0, 0);
        for seed in 1..=60 {
            let (mut e, mut l) = midway(seed);
            play_days(&mut e, &mut l, DAY_MIN + hours(seed as i64 % 24), |_, _| ());
            e.plan_days(&l);
            let (min, saved, sure) = (l.clock_min, e.saved(), e.sure_min);
            l.clock_min += hours(20);
            e.tick(&l);
            e.plan_days(&l);
            shown_by(&e, &mut l);
            play_days(&mut e, &mut l, hours(3), |_, _| ());
            e.plan_days(&l);
            let plan = Vec::from_iter(e.planned.iter().map(words));
            let back = Look { clock_min: min + hours(16), ..l };
            let mut there = e.clone();
            if !there.go_back(saved.clone(), min, &back, true) {
                refused += 1; // (The sun burnt a fog off meanwhile, say.)
                continue;
            }
            there.tick(&back);
            there.plan_days(&back);
            assert_eq!((there.cycle, there.sure_min), (e.cycle, e.sure_min));
            new_days += (e.sure_min != sure) as u32;
            // All that was planned is there, and before it what was planned for the hours jumped over.
            let now = Vec::from_iter(there.planned.iter().map(words));
            // (But for a weather that came in between after the jump, and what that left of the next one.)
            let plan = &plan[(0..=2.min(plan.len())).find(|&n| now.ends_with(&plan[n..])).unwrap_or_else(|| panic!("seed {seed}"))..];
            longer += (now.len() > plan.len()) as u32;
            let mut then = versioned(e.tuning, 1);
            assert!(then.restore(saved.clone(), min));
            let of_then = |p: &&Planned| then.planned.iter().any(|q| (q.weather, q.start_min) == (p.weather, p.start_min));
            assert_eq!(there.planned.iter().take(now.len() - plan.len()).filter(of_then).count(), now.len() - plan.len(), "seed {seed}");
            // A plan drawn anew since then has nothing to do with it.
            let mut other = Engine { planned: versioned(e.tuning, 99).planned, ..e.clone() };
            other.plan(&l, PLANNED, |m| hour_at(l.clock_min + m));
            other.current_end_min += 1;
            other.planned[0].start_min += 1;
            // (Unless a weather happens to end with its spell in both.)
            alike += other.go_back(saved, min, &back, true) as u32;
        }
        assert!(new_days > 30 && longer > 30 && refused == 0 && alike <= 3, "{new_days} {longer} {refused} {alike}");
    }

    #[test]
    fn back_over_a_midnight_the_day_that_became_sure_stays() {
        // 22:30, on to 15:30 (one more day is sure then), and back to 0:30: the plan is the one of 22:30, and that day in it.
        let hours = |h: i64| h * DAY_MIN / 48;
        for (seed, busy) in (1..=60).flat_map(|seed| [(seed, false), (seed, true)]) {
            let (mut e, mut l) = midway(seed);
            play_days(&mut e, &mut l, DAY_MIN, |_, _| ());
            let to = (l.clock_min.div_euclid(DAY_MIN) + 1) * DAY_MIN + hours(45) - l.clock_min;
            play_days(&mut e, &mut l, to, |_, _| ());
            if busy {
                (l.busy, l.holder) = (true, Holder::Other);
            }
            e.tick(&l);
            e.plan_days(&l);
            let (min, saved, before) = (l.clock_min, e.saved(), e.sure_min.unwrap());
            l.clock_min += hours(34);
            e.tick(&l);
            e.plan_days(&l);
            let sure = e.sure_min.unwrap();
            let new_day = |e: &Engine| Vec::from_iter(e.planned.iter().filter(|p| (before..sure).contains(&p.start_min)).copied());
            let told = new_day(&e);
            let back = Look { clock_min: min + hours(4), ..l };
            assert!(sure > before && !told.is_empty() && e.go_back(saved, min, &back, false));
            e.tick(&back);
            e.plan_days(&back);
            assert_eq!((e.sure_min, new_day(&e)), (Some(sure), told), "seed {seed}, {busy}");
        }
    }

    #[test]
    fn a_mission_that_has_the_weather_goes_back_over_a_jump_too() {
        // As on 29 December 2026: the engine waits all along, with the weather that there was as the mission began.
        let hours = |h: i64| h * DAY_MIN / 24;
        for seed in 1..=60 {
            let (mut e, mut l) = midway(seed);
            play_days(&mut e, &mut l, DAY_MIN + hours(seed as i64 % 24), |_, _| ());
            (l.busy, l.holder) = (true, Holder::Other);
            e.tick(&l);
            e.plan_days(&l);
            let (min, saved) = (l.clock_min, e.saved());
            for on in [hours(20), hours(9)] {
                l.clock_min += on;
                e.tick(&l);
                e.plan_days(&l);
            }
            let then = (e.current, e.planned.clone(), e.cycle, e.sure_min);
            let back = Look { clock_min: min + hours(16), ..l };
            assert!(e.go_back(saved, min, &back, true), "seed {seed}");
            e.tick(&back);
            e.plan_days(&back);
            assert_eq!((e.cycle, e.sure_min), (then.2, then.3), "seed {seed}");
            let to_come = |p: &&Planned| p.start_min > back.clock_min;
            assert!(e.planned.iter().filter(to_come).eq(then.1.iter().filter(to_come)), "seed {seed}");
        }
    }

    #[test]
    fn telling_ahead_changes_nothing() {
        let mut e = versioned(shipped(), 8);
        e.snap_next();
        let l = look(0, 1_000, false, Holder::Nobody);
        e.tick(&l);
        let before = format!("{e:?}");
        let told = e.ahead(&l, 3_600, 2_000, |_| 12);
        assert_eq!(format!("{e:?}"), before);
        assert_eq!(told[0], Coming { from_min: 1_000, weather: e.current.map(|w| w.hash), mix: None, spell: e.spell_kind() });
        let words = |c: &Coming| (c.weather, c.mix.map(|m| m.0));
        assert!(told.windows(2).all(|w| w[0].from_min < w[1].from_min && words(&w[0]) != words(&w[1])));
        assert_eq!(told, e.ahead(&l, 3_600, 2_000, |_| 12));
    }

    /// The skies of so many in-game days as the plan has them, one out of the other, and the engine's in between.
    fn skies(t: Tuning, seed: u64, days: i64) -> Vec<Planned> {
        skies_and_seasons(t, seed, days).0
    }

    fn skies_and_seasons(t: Tuning, seed: u64, days: i64) -> (Vec<Planned>, Option<Cycle>) {
        let mut e = versioned(t, seed);
        let mut l = look(0, 0, false, Holder::Nobody);
        e.tick(&l);
        let mut out = Vec::new();
        while l.clock_min < days * DAY_MIN {
            let before = l.clock_min / DAY_MIN;
            e.plan(&l, PLANNED, |m| hour_at(l.clock_min + m));
            let p = e.planned.pop_front().unwrap();
            e.turn_to(p);
            (l.clock_min, l.hour) = (p.start_min, hour_at(p.start_min));
            (before..l.clock_min / DAY_MIN).for_each(|_| e.unrest.next_day(&mut e.rng, 0.0));
            out.push(p);
        }
        (out, e.cycle)
    }

    fn kinds(p: &Planned) -> impl Iterator<Item = Kind> + Clone {
        std::iter::once(p.weather.kind).chain(p.partner.map(|x| x.weather.kind))
    }

    /// Weather minutes of those that are so.
    fn minutes(of: &[Planned], is: impl Fn(&Planned) -> bool) -> f64 {
        of.iter().filter(|p| is(p)).map(|p| (p.end_min - p.start_min) as f64).sum()
    }

    #[test]
    fn a_sky_grows_out_of_the_one_before() {
        let all = skies(shipped(), 5, 1_000);
        // With a mix before or after, mostly a weather stays.
        let with_a_mix = || all.windows(2).filter(|w| w.iter().any(|p| p.partner.is_some()));
        let stays = with_a_mix().filter(|w| kinds(&w[1]).any(|k| kinds(&w[0]).any(|o| o == k))).count() as f64 / with_a_mix().count() as f64;
        assert!((0.78..0.95).contains(&stays), "{stays:.2}");
        // So the way to the next sky is seldom longer than one whole change.
        let ways: Vec<f32> = all.windows(2).map(|w| Parts::at(w[0].weather, w[0].partner, w[0].end_min).way_to(&w[1]).len()).collect();
        let long = ways.iter().filter(|&&way| way > 1.01).count() as f64 / ways.len() as f64;
        assert!(long < 0.25, "{long:.2}");
    }

    #[test]
    fn each_weather_is_as_common_as_without_all_that() {
        // Percent of the time, in the order of Kind::ALL, by the tables alone (1.1.0 played for 16,000 days).
        #[rustfmt::skip]
        const BEFORE: [f64; 24] = [
            12.1, 12.7, 6.7, 2.8, 0.9, 2.3, 7.2, 10.0, 2.3, 4.7, 7.3, 2.1,
            4.5, 3.9, 1.1, 1.1, 4.6, 4.9, 2.9, 1.9, 1.5, 1.9, 0.8, 0.1,
        ];
        let all: Vec<Planned> = (1..=4).flat_map(|seed| skies(shipped(), seed, 1_000)).collect();
        let time = minutes(&all, |_| true);
        for (k, before) in Kind::ALL.into_iter().zip(BEFORE) {
            let share = |p: &Planned| p.partner.map_or(0.0, |x| x.percent as f64 / 100.0);
            let of = |p: &Planned| if p.weather.kind == k { 1.0 - share(p) } else if kinds(p).any(|o| o == k) { share(p) } else { 0.0 };
            let is = all.iter().map(|p| of(p) * (p.end_min - p.start_min) as f64).sum::<f64>() / time * 100.0;
            assert!((is - before).abs() < 0.35 + before * 0.08, "{k:?}: {is:.2}, not {before}");
        }
    }

    #[test]
    fn storms_are_seen_with_the_sun_more_than_without() {
        let all: Vec<Planned> = (1..=4).flat_map(|seed| skies(shipped(), seed, 1_000)).collect();
        let sun = |p: &Planned| kinds(p).any(Kind::is_fair);
        let storm = |k: Kind| matches!(k, Kind::Thunder | Kind::ThunderLightning | Kind::Thunderstorm);
        let mixed = |p: &Planned| sun(p) && kinds(p).any(storm);
        let whole = |p: &Planned| kinds(p).all(storm);
        assert!(minutes(&all, mixed) > 1.3 * minutes(&all, whole), "{} {}", minutes(&all, mixed), minutes(&all, whole));
        // Straight out of the sun, one builds up about every nine days: some weeks none, some weeks several.
        let only_sun = |p: &Planned| kinds(p).all(Kind::is_fair);
        let sudden: Vec<i64> = all.windows(2).filter(|w| only_sun(&w[0]) && kinds(&w[1]).any(flow::storms)).map(|w| w[1].start_min / DAY_MIN).collect();
        let weeks: Vec<usize> = (0..1_000 / 7).map(|week| sudden.iter().filter(|&&day| day / 7 == week).count()).collect();
        println!("{} of them; by week {weeks:?}", sudden.len());
        assert!((4_000 / 12..4_000 / 5).contains(&sudden.len()), "{}", sudden.len());
    }

    #[test]
    fn a_sunny_sky_is_whole_as_often_as_ever() {
        for (mixes, whole) in [(33, 0.69), (70, 0.33), (90, 0.11)] {
            let all: Vec<Planned> = (1..=4).flat_map(|seed| skies(shipped().with_mixes(mixes), seed, 500)).collect();
            let sunny = |p: &Planned| p.weather.kind.is_fair();
            let share = minutes(&all, |p| sunny(p) && kinds(p).all(Kind::is_fair)) / minutes(&all, sunny);
            assert!((share - whole).abs() < 0.08, "{mixes}: {share:.2}, not {whole}");
        }
    }

    #[test]
    fn fair_and_light_spells_have_no_rain_of_their_own() {
        let all = skies(shipped(), 8, 2_000);
        let bright: Vec<Planned> = all.into_iter().filter(|p| matches!(p.spell.kind, SpellKind::Fair | SpellKind::Light)).collect();
        assert!(bright.iter().all(|p| !p.weather.kind.is_wet()));
        // Beside something else now and then.
        let beside = bright.iter().filter(|p| kinds(p).any(Kind::is_wet)).count() as f64 / bright.len() as f64;
        assert!((0.002..0.06).contains(&beside), "{beside:.3}");
    }

    /// Mixes as spells get them in the afternoon, each with its weather and how long that lasts.
    fn mixes(e: &mut Engine) -> Vec<(Kind, SpellKind, Partner, i64)> {
        let mix = e.tuning.mix;
        let mut out = Vec::new();
        for _ in 0..200 {
            for spell in [SpellKind::Fair, SpellKind::Light, SpellKind::Mixed, SpellKind::StormSystem] {
                let at = e.here(Spell { kind: spell, start_min: 0, end_min: 1 }, At { min: 0, hour: 14 });
                for k in Kind::ALL.into_iter().filter(|&k| base_weight(spell, k, mix) > 0) {
                    let lasts = e.tuning.weather_minutes(k, spell, &mut e.rng) as i64;
                    out.extend(e.draw_partner(k.into(), spell, at, false, false).map(|p| (k, spell, p, lasts)));
                }
            }
        }
        out
    }

    #[test]
    fn any_two_weathers_can_mix_and_close_ones_mostly_do() {
        let mut e = versioned(shipped(), 3);
        let drawn = mixes(&mut e);
        let apart = |least: i32| drawn.iter().filter(|(k, _, p, _)| (k.level() - p.weather.kind.level()).abs() >= least).count() as f64 / drawn.len() as f64;
        println!("two steps apart or more: {:.2}, three: {:.2}, five: {:.3}", apart(2), apart(3), apart(5));
        assert!((0.15..0.35).contains(&apart(2)) && (0.05..0.15).contains(&apart(3)) && (0.002..0.03).contains(&apart(5)));
        // None ruled out: at some hour, in some spell.
        for a in Kind::ALL {
            for b in Kind::ALL.into_iter().filter(|&b| b != a) {
                let ever = |spell| (0..24).any(|hour| partner_weight(a, b, spell, hour, SUNNY, false) > 0);
                assert!(ever(SpellKind::Mixed) && ever(SpellKind::StormSystem), "{a:?} never with {b:?}");
            }
        }
        // But where it was asked for.
        for k in Kind::ALL {
            for hour in 0..24 {
                assert!(!is_stormy_stretch(k) || partner_weight(Kind::Overcast, k, SpellKind::Mixed, hour, SUNNY, true) == 0);
                assert!(!k.is_fair() || partner_weight(Kind::Overcast, k, SpellKind::Mixed, hour, PLAIN, false) == 0);
            }
            let calm = Mix { hurricanes: false, ..SUNNY };
            assert!(partner_weight(Kind::TropicalStorm, Kind::Hurricane, SpellKind::StormSystem, 14, calm, false) == 0);
            assert!(partner_weight(k, Kind::Fog, SpellKind::Mixed, 14, SUNNY, false) == 0, "fog in the afternoon");
        }
    }

    #[test]
    fn about_one_weather_in_three_is_a_mix() {
        for (percent, wanted) in [(0, 0.0), (33, 0.33), (80, 0.8), (100, 1.0)] {
            let (mut mixed, mut all) = (0, 0);
            for seed in 1..=30 {
                let mut e = versioned(shipped().with_mixes(percent), seed);
                let l = look(0, 0, false, Holder::Nobody);
                e.tick(&l);
                e.plan(&l, 20_000, hour_at);
                all += e.planned.len();
                mixed += e.planned.iter().filter(|p| p.partner.is_some()).count();
                assert!(e.planned.iter().all(|p| p.partner.is_none_or(|x| x.weather.kind != p.weather.kind)));
            }
            let share = mixed as f64 / all as f64;
            assert!((share - wanted).abs() < 0.03, "mixes = {percent}: {share:.2} of {all}");
        }
    }

    #[test]
    fn a_mix_wanders_slowly_some_far_some_hardly() {
        let mut e = versioned(shipped(), 3);
        let (mut ranges, mut stronger) = (Vec::new(), 0);
        for (i, (_, _, p, lasts)) in mixes(&mut e).into_iter().enumerate() {
            let start = 1_000_000 + i as i64 * 977;
            let shares: Vec<f32> = (start..start + lasts).map(|m| p.share_at(m)).collect();
            let (lo, hi) = shares.iter().fold((1f32, 0f32), |(lo, hi), &s| (lo.min(s), hi.max(s)));
            assert!(lo >= 0.02 && hi <= 0.98);
            // Never as fast as a change: a real minute (30 of these) moves it by a fifth at most.
            assert!(shares.windows(31).all(|w| (w[30] - w[0]).abs() < 0.2), "{p:?}");
            ranges.push(hi - lo);
            stronger += (hi > 0.5) as usize;
        }
        ranges.sort_by(f32::total_cmp);
        let at = |percent: usize| ranges[ranges.len() * percent / 100];
        println!("while it lasts a share moves by {:.2} ({:.2} to {:.2}); the other one gets the stronger in {stronger} of {}", at(50), at(10), at(90), ranges.len());
        assert!(at(10) < 0.03 && (0.05..0.12).contains(&at(50)) && at(90) > 0.2);
        assert!((0.1..0.35).contains(&(stronger as f64 / ranges.len() as f64)));
    }

    /// A game that takes each step of the sky as given, and what it was given.
    struct Sim {
        e: Engine,
        l: Look,
        acts: Vec<Act>,
    }

    impl Sim {
        /// In a mix of clouds with 40% overcast that is up for 70 minutes of play yet.
        fn in_a_mix() -> Sim {
            let mut e = versioned(shipped(), 7);
            e.spell = Some(Spell { kind: SpellKind::Mixed, start_min: 0, end_min: 6_000 });
            let partner = Partner { weather: Kind::Overcast.into(), percent: 40, swing: 20, seed: 5 };
            (e.current, e.partner, e.current_end_min) = (Some(Kind::Clouds.into()), Some(partner), 2_600);
            let mut s = Sim { e, l: look(50_000, 100, false, Holder::Nobody), acts: Vec::new() };
            s.l.from = Kind::MixedSky.hash();
            s.l.to = s.l.from;
            s.play(600);
            assert!(s.e.mixing.is_some() && s.e.blend.is_none(), "{:?}", s.e);
            s
        }

        /// One tick after 100 ms; the game shows what the engine gave it.
        fn tick(&mut self) -> Act {
            self.l.now_ms += 100;
            self.l.clock_min = 100 + (self.l.now_ms as i64 - 50_000) / 2_000;
            self.l.holder = if self.e.held.is_some() { Holder::Us } else { Holder::Nobody };
            let act = self.e.tick(&self.l);
            (self.l.from, self.l.to, self.l.blend) = self.e.sky(self.l.now_ms).unwrap_or(self.l.sky());
            self.acts.push(act);
            act
        }

        fn play(&mut self, secs: u64) {
            (0..secs * 10).for_each(|_| _ = self.tick());
        }
    }

    #[test]
    fn a_game_that_doesnt_keep_a_slow_change_gets_no_more_of_them() {
        let mut s = Sim::in_a_mix();
        // A slow change to rain, of which the game shows only 80% of each step.
        let spell = s.e.spell.unwrap();
        let slow = Planned { spell, weather: Kind::Rain.into(), partner: None, start_min: 0, end_min: 4_000, fade_ms: 1_200_000 };
        (s.e.partner, s.e.mixing, s.e.held) = (None, None, Some(Kind::Clouds.into()));
        (s.l.from, s.l.to, s.l.blend) = (Kind::Clouds.hash(), Kind::Clouds.hash(), 0.0);
        s.e.planned = [slow, Planned { start_min: 4_000, end_min: 5_800, ..slow }].into();
        s.e.current_end_min = 0;
        assert!(matches!(s.tick(), Act::Step { t: 0.0, len_ms: 1_200_000, .. }));
        for _ in 0..6_000 {
            s.tick();
            assert!(s.e.mixes_given_up || s.l.blend < 0.35);
            if s.e.mixes_given_up {
                break;
            }
            s.l.blend *= 0.8;
        }
        // It goes on from what the game shows, as an ordinary one, and so do those to come.
        let b = s.e.blend.unwrap();
        assert!(s.e.mixes_given_up && s.e.blends_broken == 0);
        assert!((s.l.sky().0, s.l.sky().1) == (Kind::Clouds.hash(), Kind::Rain.hash()) && s.l.blend > 0.1, "{:?}", s.l);
        let usual = s.e.tuning.blend_ms().1;
        assert!(b.to.kind == Kind::Rain && (usual * 5 / 8..usual * 11 / 12).contains(&b.len_ms), "{b:?}");
        assert!(s.e.planned.iter().all(|p| p.fade_ms <= usual));
        s.play(usual / 1_000 + 10);
        assert_eq!(s.e.held, Some(Kind::Rain.into()));
        s.e.plan(&s.l, 100_000, hour_at);
        assert!(s.e.planned.len() > 100 && s.e.planned.iter().all(|p| p.fade_ms <= usual && p.partner.is_none()));
        // One that shows the steps as given keeps them.
        let mut e = Sim::in_a_mix();
        e.play(2_000);
        assert!(!e.e.mixes_given_up);
    }

    #[test]
    fn a_menu_that_breaks_mixes_off_doesnt_turn_them_off_but_the_game_does() {
        for (by_menu, given_up) in [(true, false), (false, true)] {
            // (The first one was up for a while: the next three are broken off within a second or so.)
            let mut s = Sim::in_a_mix();
            for _ in 0..4 {
                assert!(s.e.mixing.is_some());
                let sunny = Kind::Sunny.hash();
                (s.l.from, s.l.to, s.l.blend) = (sunny, sunny, 0.0);
                s.l.now_ms += 100;
                let holder = if by_menu { Holder::Other } else { Holder::Nobody };
                s.l.holder = holder;
                assert_eq!(s.e.tick(&s.l), Act::Nothing);
                s.l.now_ms += 100;
                s.e.tick(&Look { holder, ..s.l });
                (s.l.from, s.l.to, s.l.blend) = s.e.sky(s.l.now_ms).unwrap();
                while s.e.blend.is_some() {
                    s.tick();
                }
                s.play(1);
            }
            assert_eq!((s.e.mixes_given_up, s.e.mixes_broken, s.e.blends_broken), (given_up, 4, 0), "by a menu: {by_menu}");
        }
    }

    #[test]
    fn a_weather_isnt_mixed_with_itself() {
        let mut e = versioned(shipped(), 7);
        let l = look(50_000, 100, false, Holder::Nobody);
        e.snap_next();
        e.tick(&l);
        e.plan(&l, 3_000, hour_at);
        let mut s = e.saved();
        let with = |weather| Some(Partner { weather, percent: 40, swing: 10, seed: 1 });
        let other = if s.planned[1].weather.kind == Kind::Clouds { Kind::Overcast } else { Kind::Clouds };
        (s.planned[0].partner, s.planned[1].partner) = (with(s.planned[0].weather), with(other.into()));
        let planned = s.planned.len();
        let mut back = versioned(shipped(), 7);
        assert!(back.restore(s, 100));
        assert_eq!((back.planned[0].partner, back.planned[1].partner.map(|p| p.weather.kind)), (None, Some(other)));
        assert_eq!(back.planned.len(), planned);
    }

    #[test]
    fn what_is_shown_is_known_as_part_of_a_mix_from_halfway_on() {
        let s = Sim::in_a_mix();
        let (clouds, overcast, rain) = (Kind::Clouds.hash(), Kind::Overcast.hash(), Kind::Rain.hash());
        let mut e = s.e;
        let parts = |e: &Engine, now| [clouds, overcast, rain].map(|h| e.part_of(h, now));
        assert_eq!(parts(&e, 0), [PartOf::MixWith(overcast), PartOf::MixWith(clouds), PartOf::Unknown]);
        e.blend = Some(Blend::new(&s.l, clouds, Kind::Rain.into(), Some((Kind::Clouds.into(), 0.3)), 60_000));
        assert_eq!(parts(&e, s.l.now_ms + 29_000), [PartOf::Unknown; 3]);
        assert_eq!(parts(&e, s.l.now_ms + 31_000), [PartOf::MixWith(rain), PartOf::Unknown, PartOf::MixWith(clouds)]);
        (e.blend, e.mixing, e.held) = (None, None, Some(Kind::Rain.into()));
        assert_eq!(parts(&e, 0), [PartOf::Unknown, PartOf::Unknown, PartOf::Itself]);
    }

    #[test]
    fn a_mix_blends_in_wanders_and_goes_out_by_one_of_its_two() {
        let mut s = Sim::in_a_mix();
        let Act::Step { to, with, t: 0.0, .. } = s.acts[0] else { panic!("{:?}", s.acts[0]) };
        assert_eq!((to, with.map(|w| w.0)), (Kind::Clouds.into(), Some(Kind::Overcast.into())));
        let began = s.acts.iter().filter(|a| matches!(a, Act::Mix { began: true, .. })).count();
        assert_eq!(began, 1);
        // Its share goes where it should, in small steps, from the last step of the change on.
        let mut last = with.unwrap().1;
        let mut most: f32 = 0.0;
        for act in &s.acts {
            if let Act::Mix { share, .. } = *act {
                assert!((share - last).abs() <= 0.0011, "from {last} to {share}");
                last = share;
            }
        }
        for _ in 0..12_000 {
            let was = s.e.mixing.unwrap().share;
            s.tick();
            let is = s.e.mixing.unwrap().share;
            most = most.max((is - s.e.partner.unwrap().share_at(s.l.clock_min)).abs());
            assert!((is - was).abs() <= 0.0011);
        }
        assert!(most < 0.01, "{most} off");
        // The next: overcast is part of it, so the change to it leaves by that.
        s.e.planned.clear();
        let spell = s.e.spell.unwrap();
        let next = Planned { spell, weather: Kind::DarkOvercast.into(), partner: None, start_min: 0, end_min: 2_000, fade_ms: 60_000 };
        for (weather, partner, by) in [
            (Kind::Overcast, None, Kind::Overcast),
            (Kind::Sunny, None, Kind::Clouds),
            (Kind::DarkOvercast, Some(Kind::Overcast), Kind::Overcast),
            (Kind::MixedSky, Some(Kind::Overcast), Kind::Overcast),
        ] {
            let mut s = Sim { e: s.e.clone(), acts: Vec::new(), ..s };
            let partner = partner.map(|k: Kind| Partner { weather: k.into(), percent: 30, swing: 0, seed: 1 });
            s.e.planned.push_back(Planned { weather: weather.into(), partner, ..next });
            s.e.current_end_min = 0;
            let before = s.l.sky();
            let Act::Step { from, t: 0.0, len_ms, .. } = s.tick() else { panic!("{weather:?}") };
            assert_eq!(from, by.hash(), "{weather:?} with {partner:?}");
            assert!(len_ms >= 60_000);
            // And the sky goes on from where the mix is.
            let after = s.l.sky();
            assert_eq!((before.0, before.1), (after.0, after.1));
            assert!((before.2 - after.2).abs() < 0.01, "{before:?} {after:?}");
        }
    }

    #[test]
    fn a_mix_carries_on_after_a_dark_screen_and_a_restart() {
        let mut s = Sim::in_a_mix();
        s.l.quiet = true;
        assert_eq!((s.tick(), s.tick()), (Act::Nothing, Act::Nothing));
        s.l.quiet = false;
        assert!(matches!(s.tick(), Act::Mix { began: false, .. }));
        // A save loaded: the game shows something else and holds nothing. It is there at once.
        s.l.quiet = true;
        s.tick();
        (s.l.quiet, s.l.from, s.l.to) = (false, hash::SUNNY, hash::SUNNY);
        assert_eq!(s.tick(), Act::Nothing);
        assert!(matches!(s.tick(), Act::Mix { main: Weather { kind: Kind::Clouds, .. }, began: true, .. }));
        assert!(s.e.mix_breaks == 0);
        // Another run of the game.
        let mut new = versioned(s.e.tuning, 1);
        assert!(new.restore(s.e.saved(), s.l.clock_min));
        assert_eq!((new.partner, new.name(s.l.clock_min)), (s.e.partner, s.e.name(s.l.clock_min)));
        new.snap_next();
        let share = s.e.partner.unwrap().share_at(s.l.clock_min);
        let l = Look { now_ms: 5, from: hash::SUNNY, to: hash::SUNNY, holder: Holder::Nobody, ..s.l };
        assert_eq!(new.tick(&l), Act::Mix { main: Kind::Clouds.into(), with: Kind::Overcast.into(), share, began: true });
        // Without mixes as well, until its time is up. A version that the game doesn't have is the general one.
        let mut saved = s.e.saved();
        saved.partner = Some(Partner { weather: Weather::parse("Overcast (summer)").unwrap(), ..saved.partner.unwrap() });
        for tuning in [s.e.tuning.with_mixes(0), s.e.tuning] {
            let mut new = Engine::new(tuning, 1, Kind::ALL.to_vec());
            assert!(new.restore(saved.clone(), s.l.clock_min));
            assert_eq!(new.partner, s.e.partner);
        }
    }

    #[test]
    fn a_mission_takes_a_mix_and_it_comes_back() {
        let mut s = Sim::in_a_mix();
        // It sets its own weather: the tick that sees it does nothing.
        (s.l.from, s.l.to, s.l.blend) = (hash::OVERCAST, hash::OVERCAST, 0.0);
        s.l.now_ms += 100;
        assert_eq!(s.e.tick(&Look { holder: Holder::Other, ..s.l }), Act::Nothing);
        assert!(!s.e.is_up());
        s.l.busy = true;
        for _ in 0..100 {
            assert_eq!(s.e.tick(&Look { holder: Holder::Other, ..s.l }), Act::Nothing);
        }
        s.l.busy = false;
        s.play(SETTLE_MS / 1_000 + 1);
        assert!(s.acts.iter().rev().any(|a| matches!(a, Act::Step { from: hash::OVERCAST, with: Some(_), t: 0.0, .. })));
        assert!(s.e.mix_breaks == 0 && !s.e.mixes_given_up);
        // One that only sets its flag lets the mix run; one that leaves the sky and takes the hold has it.
        let mut s = Sim::in_a_mix();
        s.l.busy = true;
        assert_eq!(s.e.tick(&s.l), Act::Release);
        assert!(!s.e.is_up());
    }

    #[test]
    fn a_game_that_doesnt_hold_a_mix_gets_no_more_of_them() {
        // It drifts off by itself: 30% further on than it was given, tick after tick.
        let mut s = Sim::in_a_mix();
        s.e.plan(&s.l, PLANNED, hour_at);
        assert!(s.e.planned.iter().any(|p| p.partner.is_some()));
        for i in 0..200 {
            s.l.blend = (s.l.blend + 0.3).min(1.0);
            s.tick();
            assert_eq!(s.e.mixes_given_up, i >= 99, "tick {i}");
        }
        assert!(s.e.planned.iter().all(|p| p.partner.is_none()) && s.e.partner.is_none());
        s.play(600);
        assert_eq!((s.e.held, s.e.mixing), (Some(Kind::Clouds.into()), None));
        s.e.plan(&s.l, 3 * PLANNED, hour_at);
        assert!(s.e.planned.iter().all(|p| p.partner.is_none()));
        // Broken off as soon as they are up, again and again, outside missions. Not so where they were up
        // for a while: the game does hold them, and a script or a menu sets the weather.
        for (up_s, given_up) in [(1, true), (12, false), (300, false)] {
            let mut s = Sim::in_a_mix();
            for _ in 0..=MIX_BREAKS {
                (s.l.from, s.l.to) = (hash::SUNNY, hash::SUNNY);
                s.tick();
                while s.e.mixing.is_none() && !s.e.mixes_given_up {
                    s.tick();
                }
                s.play(up_s);
                s.e.current_end_min = s.l.clock_min + 1_000;
                s.e.spell.as_mut().unwrap().end_min = s.l.clock_min + 2_000;
            }
            assert_eq!(s.e.mixes_given_up, given_up, "{up_s}");
        }
    }

    #[test]
    fn a_forced_mix_is_held_still() {
        let mut e = versioned(shipped(), 1);
        e.forced = Some(Kind::Sunny.into());
        e.forced_partner = Some(Partner { weather: Kind::Thunderstorm.into(), percent: 30, swing: 0, seed: 0 });
        let mut s = Sim { e, l: look(50_000, 100, false, Holder::Nobody), acts: Vec::new() };
        s.play(600);
        let up: Vec<f32> = s.acts.iter().filter_map(|a| if let Act::Mix { share, .. } = a { Some(*share) } else { None }).collect();
        assert!(up.len() > 5_000 && up.iter().all(|&share| (share - 0.3).abs() < 1e-3));
        assert_eq!(s.e.thunder(s.l.now_ms), Some((Kind::Thunderstorm, up[up.len() - 1])));
        let told = s.e.ahead(&s.l, 3_600, 2_000, hour_at);
        assert_eq!((told.len(), told[0].weather, told[0].mix), (1, Some(hash::SUNNY), Some((hash::THUNDERSTORM, 30))));
    }

    #[test]
    fn a_change_is_no_faster_for_going_by_way_of_a_mix() {
        let t = shipped();
        let route = way((hash::CLOUDS, hash::OVERCAST, 0.4), hash::CLOUDS, Kind::Sunny.into(), None);
        assert_eq!(t.least_ms(1_200, &route), 210_000);
        // But for a weather that is soon over.
        assert_eq!((t.least_ms(120, &route), t.least_ms(180, &route)), (150_000, 180_000));
    }

    #[test]
    fn in_a_mission_the_weathers_told_ahead_are_as_if_it_ended_now() {
        let mut off = 0;
        for seed in 1..=100 {
            let mut e = versioned(shipped(), seed);
            e.snap_next();
            e.tick(&look(0, 1_000, false, Holder::Nobody));
            e.plan(&look(0, 1_000, false, Holder::Us), PLANNED, |m| hour_at(1_000 + m));
            let l = Look { hour: hour_at(1_001), ..look(2_000, 1_001, true, Holder::Us) };
            e.tick(&l);
            let l = Look { holder: Holder::Nobody, ..l };
            let told = e.ahead(&l, 600, 2_000, |m| hour_at(l.clock_min + m));
            // Nothing of ours while the mission's sky settles, then the spell's.
            assert_eq!(told[0].weather, None);
            assert!(told[1].from_min - l.clock_min <= SETTLE_MS as i64 / 2_000 + 1, "{told:?}");
            off += std::panic::catch_unwind(|| told_right(&e, &l, 600, &format!("seed {seed}"))).is_err() as u32;
        }
        // (The first change out of the mission's sky can be a few minutes off.)
        assert!(off <= 4, "{off}");
    }

    #[test]
    fn a_forced_weather_is_told_all_along() {
        let mut e = versioned(shipped(), 3);
        e.forced = Some(Kind::Hurricane.into());
        e.snap_next();
        let l = look(0, 1_000, false, Holder::Nobody);
        e.tick(&l);
        assert_eq!(e.ahead(&l, 3_600, 2_000, |_| 3), [Coming { from_min: 1_000, weather: Some(hash::HURRICANE), mix: None, spell: None }]);
    }

    #[test]
    fn after_a_sleep_comes_the_weather_the_forecast_had() {
        let (mut others, mut fades, mut astray) = (0, 0, 0);
        for seed in 1..=300 {
            let (e, l) = midway(seed);
            fades += e.blend.is_some() as u32;
            let hour = |m| hour_at(l.clock_min + m);
            // Asleep for 4 to 12 in-game hours, in the dark or in plain sight.
            let minutes = 600 + (seed as i64 * 37) % 1_200;
            let told = e.ahead(&l, 3_600, 2_000, hour);
            for quiet in [true, false] {
                let mut slept = e.clone();
                let act = slept.skip(&Look { quiet, ..l }, minutes, hour);
                let after = slept.blend.map_or(slept.held, |b| Some(b.to)).unwrap();
                // What the forecast had for then, or the weather it was just changing to (told from when it is
                // the stronger one, two thirds of the way at most).
                let then = told.iter().position(|c| c.from_min > l.clock_min + minutes).unwrap_or(told.len());
                let near = [told.get(then - 1), told.get(then).filter(|c| c.from_min - l.clock_min - minutes <= 480)];
                let is_it = |c: &&Coming| [c.weather, c.mix.map(|m| m.0)].contains(&Some(after.hash));
                assert!(near.iter().flatten().any(is_it), "seed {seed}: {after:?} {near:?}");
                let up = e.held.filter(|_| e.blend.is_none() && e.mixing.map(|m| m.with) == slept.partner.map(|p| p.weather));
                match act {
                    Act::Nothing => assert!(up == Some(after) || (!quiet && slept.blend == e.blend)),
                    Act::Hold(k) => assert!(quiet && k == after && slept.blend.is_none()),
                    Act::Mix { main, began, .. } => assert!(quiet && main == after && (began || up == Some(after))),
                    Act::Step { from, to, t, len_ms, .. } => {
                        assert!(!quiet && up != Some(after));
                        assert_eq!((from, to, t, len_ms), (l.shown(), after, 0.0, SKIP_BLEND_MS));
                    }
                    Act::Release => panic!("let go of the weather"),
                }
                others += (act != Act::Nothing) as u32;
                // Awake: what the forecast had for later still comes.
                let now = Look { clock_min: l.clock_min + minutes, now_ms: l.now_ms + 30, holder: Holder::Us, ..l };
                let (from, to, blend) = slept.sky(now.now_ms).unwrap();
                let now = Look { from, to, blend, ..now };
                let on = slept.ahead(&now, 3_600 - minutes, 2_000, |m| hour(minutes + m));
                let right = told
                    .iter()
                    .filter(|c| c.from_min > slept.current_end_min.max(now.clock_min + 60))
                    .all(|c| on.iter().any(|o| o.weather == c.weather && (o.from_min - c.from_min).abs() <= 60));
                astray += !right as u32;
            }
        }
        assert_eq!(astray, 0);
        assert!(others > 300 && fades > 20, "{others} {fades}");
    }

    #[test]
    fn the_weather_slept_through_carries_on_without_a_hitch() {
        for seed in 1..=100 {
            let (mut e, l) = midway(seed);
            let spells = e.spells;
            e.skip(&Look { quiet: true, ..l }, 900, |m| hour_at(l.clock_min + m));
            let (k, broken) = (e.held.unwrap(), e.blends_broken);
            // Still dark for a while, then awake: the same weather, held, with no spell of its own.
            for i in 1..=100 {
                let (from, to, blend) = e.sky(l.now_ms).unwrap();
                let l = Look {
                    now_ms: l.now_ms + i * 30,
                    clock_min: l.clock_min + 900,
                    hour: hour_at(l.clock_min + 900),
                    quiet: i < 50,
                    from,
                    to,
                    blend,
                    ..l
                };
                let due = l.clock_min >= e.current_end_min;
                let share = e.mixing.map(|m| m.share);
                match e.tick(&l) {
                    Act::Nothing => {}
                    Act::Mix { main, share: now, began, .. } => assert!(main == k && !began && (now - share.unwrap()).abs() < 0.001),
                    act => assert!(due, "seed {seed}: {act:?}"),
                }
                if due {
                    break;
                }
            }
            assert!(e.spells - spells <= 4 && e.blends_broken == broken);
        }
    }

    /// What the engine shows by now, as the game would have it at the next look.
    fn shown_by(e: &Engine, l: &mut Look) {
        l.holder = if e.held.is_some() { Holder::Us } else { Holder::Nobody };
        (l.from, l.to, l.blend) = e.sky(l.now_ms).unwrap_or(l.sky());
    }

    /// What the plan has at a minute of the weather clock.
    fn planned_at(plan: &[Planned], min: i64) -> Option<Weather> {
        plan.iter().find(|p| (p.start_min..p.end_min).contains(&min)).map(|p| p.weather)
    }

    /// The weather now as the plan has it, and the plan.
    fn whole_plan(e: &Engine, l: &Look) -> Vec<Planned> {
        let (spell, weather) = (e.spell.unwrap(), e.current.unwrap());
        let now = Planned { spell, weather, partner: e.partner, start_min: l.clock_min, end_min: e.current_end_min, fade_ms: e.fade_ms };
        std::iter::once(now).chain(e.planned.iter().copied()).collect()
    }

    #[test]
    fn what_is_planned_comes_as_planned() {
        for seed in 1..=30 {
            let (mut e, mut l) = midway(seed);
            e.plan(&l, PLANNED, |m| hour_at(l.clock_min + m));
            let plan = whole_plan(&e, &l);
            assert!(plan.last().unwrap().end_min > l.clock_min + PLANNED);
            let mut seen = 0;
            while l.clock_min < plan[0].start_min + 3_600 {
                let spells = e.spells;
                for _ in 0..5 {
                    l.now_ms += 400;
                    e.tick(&l);
                    e.plan(&l, PLANNED, |m| hour_at(l.clock_min + m));
                    shown_by(&e, &mut l);
                }
                assert_eq!(e.current, planned_at(&plan, l.clock_min), "seed {seed}, minute {}", l.clock_min);
                seen += e.spells - spells;
                l.clock_min += 1;
                l.hour = hour_at(l.clock_min);
            }
            assert!(seen > 0 || plan[0].spell.end_min > l.clock_min, "seed {seed}: no spell of the plan came");
        }
    }

    #[test]
    fn a_clock_that_goes_in_steps_leaves_nothing_of_the_plan_out() {
        // An in-game minute holds two and a half weather minutes to four and more.
        for step in [3, 4, 7] {
            let mut short = 0;
            for seed in 1..=60 {
                let (mut e, mut l) = midway(seed);
                e.plan(&l, 3 * PLANNED, |m| hour_at(l.clock_min + m));
                let plan = whole_plan(&e, &l);
                short += plan[1..].iter().filter(|p| p.end_min - p.start_min < 200).count();
                let mut came = vec![e.current.unwrap()];
                while l.clock_min + step < plan.last().unwrap().start_min {
                    l.now_ms += 60_000;
                    l.clock_min += step;
                    l.hour = hour_at(l.clock_min);
                    for _ in 0..2 {
                        e.tick(&l);
                        e.plan(&l, PLANNED, |m| hour_at(l.clock_min + m));
                        shown_by(&e, &mut l);
                        l.now_ms += 240_000;
                    }
                    if e.current != came.last().copied() {
                        came.push(e.current.unwrap());
                    }
                }
                let mut told: Vec<Weather> = plan.iter().map(|p| p.weather).collect();
                told.dedup();
                assert_eq!(came[..], told[..came.len()], "seed {seed}, {step} minutes a step");
                assert!(told.len() - came.len() <= 1);
            }
            assert!(short > 0, "no short weather was planned");
        }
    }

    #[test]
    fn the_plan_grows_at_its_end_only() {
        for seed in 1..=30 {
            let (mut e, l) = midway(seed);
            e.plan(&l, PLANNED, |m| hour_at(l.clock_min + m));
            let before = whole_plan(&e, &l);
            e.plan(&l, 2 * PLANNED, |m| hour_at(l.clock_min + m));
            assert_eq!(whole_plan(&e, &l)[..before.len()], before);
            assert!(e.planned.len() + 1 > before.len());
        }
    }

    /// What must hold of a plan whatever happened: no gap, no fog under a high sun, no rain of their own in the
    /// fair and light spells, and no rain without end.
    fn sound(e: &Engine, l: &Look, hour: impl Fn(i64) -> u32, what: &str) {
        let plan = whole_plan(e, l);
        let mut since = e.stormy_since;
        for w in plan.windows(2) {
            assert_eq!(w[0].end_min, w[1].start_min, "{what}: a gap in {plan:?}");
        }
        for p in &plan[1..] {
            assert!(p.end_min > p.start_min && p.fade_ms > 0, "{what}: {p:?}");
            assert!(p.spell.start_min <= p.start_min && p.end_min - p.spell.end_min <= MIN_TAIL_MIN, "{what}: {p:?}");
            let foggy = any_burns_off(p.weather.kind, p.partner, p.spell.kind);
            let burns = |min| sun_burns(At { min, hour: hour(min) });
            assert!(!foggy || !(p.start_min..p.end_min).any(burns) || p.end_min == p.start_min + 1, "{what}: {p:?}");
            assert!(!(p.weather.kind.is_wet() && matches!(p.spell.kind, SpellKind::Fair | SpellKind::Light)), "{what}: {p:?}");
            since = stormy_since(since, p.weather.kind, p.start_min);
            assert!(since.is_none_or(|s| p.end_min - s <= flow::LONGEST_RAIN_MIN), "{what}: rain without end, {p:?}");
        }
        assert!(plan.last().unwrap().end_min > l.clock_min + PLANNED, "{what}: a short plan");
    }

    #[test]
    fn after_a_mission_the_weather_goes_back_to_the_plan() {
        let (mut missions, mut hours) = (0, Vec::new());
        for seed in 1..=400u64 {
            let (mut e, l) = midway(seed);
            let mut rng = Rng::new(seed);
            let hour = |min: i64| hour_at(min);
            e.plan(&l, PLANNED, |m| hour(l.clock_min + m));
            let plan = whole_plan(&e, &l);
            // Ten minutes to two hours of play on a mission, that ends with a sky of its own.
            let sky = Kind::ALL[rng.below(Kind::ALL.len() as u64) as usize];
            let over = l.clock_min + rng.between(300, 3_600) as i64 / 4;
            let on = Look { busy: true, holder: Holder::Other, from: sky.hash(), to: sky.hash(), ..l };
            for min in (l.clock_min..over).step_by(10) {
                e.tick(&Look { clock_min: min, now_ms: l.now_ms + (min - l.clock_min) as u64 * 2_000, hour: hour(min), ..on });
            }
            // Play goes on: minute by minute, a change at a time.
            let mut l = Look { now_ms: l.now_ms + (over - l.clock_min) as u64 * 2_000, busy: false, holder: Holder::Nobody, ..on };
            let (mut back, mut last) = (None, Parts::from(sky));
            for min in over..over + 1_800 {
                (l.clock_min, l.hour) = (min, hour(min));
                for _ in 0..4 {
                    l.now_ms += 500;
                    e.tick(&l);
                    e.plan(&l, PLANNED, |m| hour(min + m));
                    shown_by(&e, &mut l);
                    if e.is_up() {
                        sound(&e, &l, hour, &format!("seed {seed}, {sky:?}"));
                        let k = e.current.unwrap().kind;
                        // (As told, or in order.)
                        assert!(e.current == planned_at(&plan, min) || last.lead_to(k), "seed {seed}: {last:?} -> {k:?}");
                        last = Parts::at(e.current.unwrap(), e.partner, min);
                    }
                }
                let same = e.is_up() && e.current == planned_at(&plan, min);
                back = if same { back.or(Some(min - over)) } else { None };
            }
            missions += 1;
            hours.push(back.unwrap_or(9_999));
        }
        hours.sort_unstable();
        let within = |min: i64| hours.iter().filter(|&&h| h <= min).count() * 100 / missions;
        // In-game hours: 150 weather minutes each.
        println!("back on the plan: {}% within an hour, {}% within 4, {}% within 8", within(150), within(600), within(1_200));
        assert!(within(600) > 85 && within(1_200) > 97, "{hours:?}");
    }

    #[test]
    fn the_plan_stays_sound_whatever_happens() {
        let mut long = 0;
        for seed in 1..=60u64 {
            let mut rng = Rng::new(seed ^ 0xF00D);
            let v = [Variance::Low, Variance::High, Variance::Extreme][seed as usize % 3];
            let mut t = Tuning { variance: v, ..shipped() };
            if seed % 4 == 0 {
                t = t.with_fades(Fades::Even);
            }
            // With many long spells, in short days.
            t = t.with_long(LongSpells::Sometimes);
            let engine = |rng: u64| Engine { day_min: 1_440, ..versioned(t, rng) };
            let mut e = engine(seed);
            e.snap_next();
            // The hour of day the game's clock is off by, against the weather clock's.
            let mut off = 0;
            let mut l = Look { hour: 12, ..look(10_000, 1_000_000, false, Holder::Nobody) };
            for step in 0..120 {
                let what = format!("seed {seed}, step {step}");
                let mission = rng.chance(15);
                match rng.below(12) {
                    0 => off = rng.below(24) as i64, // a save from another time of day
                    1 if e.is_up() => {
                        let minutes = rng.between(100, 3_000) as i64;
                        l.quiet = rng.chance(50);
                        let hour = |min: i64| ((min / 150 + off) % 24) as u32;
                        e.skip(&l, minutes, |m| hour(l.clock_min + m));
                        l.clock_min += minutes;
                    }
                    2 => {
                        // A restart of the game.
                        let mut new = engine(77);
                        new.snap_next();
                        if new.restore(e.saved(), l.clock_min) {
                            assert_eq!(new.planned, e.planned, "{what}");
                        }
                        (e, l.from, l.to) = (new, hash::SUNNY, hash::SUNNY);
                    }
                    3 => l.quiet = true,
                    _ => l.quiet = false,
                }
                let hour = |min: i64| ((min / 150 + off) % 24) as u32;
                if mission {
                    let sky = Kind::ALL[rng.below(Kind::ALL.len() as u64) as usize].hash();
                    (l.from, l.to) = (sky, sky);
                }
                for _ in 0..rng.between(1, 200) {
                    l.now_ms += 1_000;
                    l.clock_min += (l.now_ms % 2_000 == 0) as i64;
                    l.hour = hour(l.clock_min);
                    l.busy = mission;
                    l.holder = if mission { Holder::Other } else if e.held.is_some() { Holder::Us } else { Holder::Nobody };
                    e.tick(&l);
                    if mission || l.quiet {
                        continue;
                    }
                    e.plan(&l, PLANNED, |m| hour(l.clock_min + m));
                    shown_by(&e, &mut l);
                    if e.is_up() {
                        sound(&e, &l, hour, &what);
                        long += e.spell_kind().is_some_and(SpellKind::is_long) as u32;
                    }
                }
            }
        }
        assert!(long > 20_000, "in a long spell for {long} s only");
    }

    #[test]
    fn quitting_in_a_mission_that_outlasted_the_spell_keeps_the_plan() {
        for seed in 1..=40 {
            let (mut e, l) = midway(seed);
            e.plan(&l, PLANNED, |m| hour_at(l.clock_min + m));
            let plan = whole_plan(&e, &l);
            let min = e.spell.unwrap().end_min + 200;
            if plan.last().unwrap().end_min <= min {
                continue; // a long spell, longer than the plan
            }
            e.tick(&Look { busy: true, holder: Holder::Other, clock_min: min, ..l });
            let mut new = versioned(e.tuning, 5);
            assert!(new.restore(e.saved(), min), "seed {seed}");
            new.snap_next();
            let l = Look { now_ms: 0, clock_min: min, hour: hour_at(min), holder: Holder::Nobody, ..l };
            let told = new.ahead(&l, 600, 2_000, |m| hour_at(min + m));
            let up = planned_at(&plan, min).unwrap();
            assert!([told[0].weather, told[0].mix.map(|m| m.0)].contains(&Some(up.hash)), "seed {seed}");
            assert!(matches!(new.tick(&l), Act::Hold(w) | Act::Mix { main: w, .. } if w == up), "seed {seed}");
            // Without a plan there is nothing to carry on.
            assert!(!versioned(e.tuning, 5).restore(Saved { planned: Vec::new(), ..e.saved() }, min));
        }
    }

    #[test]
    fn numbers_that_cant_be_right_end_the_saved_plan_there() {
        let (mut e, l) = midway(4);
        e.plan(&l, PLANNED, |m| hour_at(l.clock_min + m));
        let far = 90_000_000_000_000;
        let damaged = |i: usize, harm: &dyn Fn(&mut Planned)| {
            let mut s = e.saved();
            harm(&mut s.planned[i]);
            let mut new = versioned(e.tuning, 5);
            assert!(new.restore(s, l.clock_min));
            new.plan(&l, PLANNED, |m| {
                assert!(m < 100_000, "looked {m} minutes ahead");
                hour_at(l.clock_min + m)
            });
            sound(&new, &l, |min| hour_at(min), "a damaged plan");
            new.saved().planned
        };
        let right = e.saved().planned;
        for harm in [&|p: &mut Planned| p.end_min = far, &|p: &mut Planned| p.end_min = i64::MIN, &|p: &mut Planned| p.spell.end_min = i64::MAX]
            as [&dyn Fn(&mut Planned); 3]
        {
            assert_eq!(damaged(3, harm)[..3], right[..3]);
            damaged(0, harm);
        }
        for ms in [0, u64::MAX] {
            let plan = damaged(2, &move |p: &mut Planned| p.fade_ms = ms);
            assert!((1..=e.tuning.slowest_ms()).contains(&plan[2].fade_ms) && plan.len() == right.len());
        }
        // The same for the weather now, and for when it began to rain.
        for since in [i64::MIN, i64::MIN + 1, -far, 0] {
            for (weather, kind) in [(Kind::Thunderstorm, SpellKind::StormSystem), (Kind::Rain, SpellKind::Mixed)] {
                let mut s = e.saved();
                (s.current, s.stormy_since, s.spell.as_mut().unwrap().kind) = (Some(weather.into()), Some(since), kind);
                let mut new = versioned(e.tuning, 5);
                assert!(new.restore(s, l.clock_min));
                new.plan(&l, PLANNED, |m| {
                    assert!(m < 100_000, "looked {m} minutes ahead");
                    hour_at(l.clock_min + m)
                });
                assert!(new.planned.iter().all(|p| p.start_min < p.end_min && p.start_min >= l.clock_min), "{:?}", new.planned);
            }
        }
        let mut s = e.saved();
        (s.current_end_min, s.spell.as_mut().unwrap().end_min) = (i64::MAX, i64::MAX);
        let mut new = versioned(e.tuning, 5);
        assert!(new.restore(s, l.clock_min) && new.current_end_min - l.clock_min <= LONGEST_SPELL_MIN * FASTEST as i64 + MIN_TAIL_MIN);
    }

    /// A plan but for its fades.
    fn unfaded<'a>(plan: impl IntoIterator<Item = &'a Planned>) -> Vec<Planned> {
        plan.into_iter().map(|p| Planned { fade_ms: 0, ..*p }).collect()
    }

    #[test]
    fn the_plan_stays_when_the_settings_change() {
        for seed in 1..=20 {
            let (mut e, l) = midway(seed);
            e.plan(&l, PLANNED, |m| hour_at(l.clock_min + m));
            let mut same = versioned(e.tuning, 1);
            assert!(same.restore(e.saved(), l.clock_min));
            assert_eq!((&same.planned, same.current, same.current_end_min), (&e.planned, e.current, e.current_end_min));
            let t = e.tuning;
            let others = [
                Tuning { fair_share: 60, light_share: 5, ..t },
                Tuning { variance: Variance::Medium, spell_min: (60, 90), ..t },
                Tuning { long: LongSpells::Sometimes, mixes: 80, ..t }.with_sun(20, SunnyBreaks::Many),
                Tuning { spell_min: (9_000, 18_000), ..t.with_fades(Fades::Even) },
            ];
            // One after the other: a plan older than the settings before is as good. (The fades stay as well: a
            // weather is told to come for halfway through its own.)
            let (mut before, plan) = (e.clone(), Vec::from(e.planned.clone()));
            for other in others {
                let mut new = versioned(other, 1);
                assert!(new.restore(before.saved(), l.clock_min) && new.settings() != before.settings());
                assert_eq!((new.spell, new.current, new.partner, new.current_end_min), (e.spell, e.current, e.partner, e.current_end_min));
                assert_eq!(new.planned.make_contiguous()[..plan.len()], plan, "seed {seed}: {other:?}");
                // Planned further than before, it goes on from there, with the new ones.
                new.plan(&l, PLANNED + 9_000, |m| hour_at(l.clock_min + m));
                assert_eq!(new.planned.make_contiguous()[..plan.len()], plan, "seed {seed}: {other:?}");
                assert!(new.planned.iter().skip(before.planned.len()).all(|p| p.fade_ms <= other.slowest_ms()));
                sound(&new, &l, hour_at, "with other settings");
                before = new;
            }
            assert!(before.planned.len() > plan.len());
            // (With the clock twice as fast, for development, there may be too little time for a fade.)
            let mut fast = versioned(Tuning { fast: true, ..t }, 1);
            assert!(fast.restore(e.saved(), l.clock_min) && unfaded(&fast.planned) == unfaded(&plan));
        }
    }

    #[test]
    fn what_the_settings_turn_off_comes_as_long_as_it_is_sure() {
        let mut there = [0; 8];
        for seed in 1..=60 {
            let (mut e, mut l) = midway(seed);
            play_days(&mut e, &mut l, DAY_MIN, |_, _| ());
            let sure = e.sure_min.unwrap();
            // (Hurricanes are too rare to wait for.)
            if let Some(p) = e.planned.iter_mut().find(|p| p.spell.kind == SpellKind::StormSystem && p.weather.kind == Kind::Thunderstorm && p.start_min < sure) {
                p.weather = Kind::Hurricane.into();
            }
            let (t, plan) = (e.tuning, planned_until(&e, &l, sure));
            let general = |p: &Planned| p.weather == p.weather.kind.into();
            let off: [(Tuning, &dyn Fn(&Planned) -> bool); 8] = [
                (Tuning { mix: Mix { hurricanes: false, ..t.mix }, ..t }, &|p| p.weather.kind == Kind::Hurricane),
                (t.with_sun(t.light_share, SunnyBreaks::Off), &|p| turned_off(p.weather.kind, p.spell.kind, Mix { sunny: SunnyBreaks::Off, ..t.mix })),
                (Tuning { light_share: 0, ..t }, &|p| p.spell.kind == SpellKind::Light),
                (Tuning { fair_share: 0, ..t }, &|p| p.spell.kind == SpellKind::Fair),
                (t.with_long(LongSpells::Off), &|p| p.spell.kind.is_long()),
                (Tuning { fair_share: 100, light_share: 0, ..t }, &|p| !matches!(p.spell.kind, SpellKind::Fair | SpellKind::LongSunny)),
                (t.with_mixes(0), &|p| p.partner.is_some()),
                (t, &|p| !general(p)),
            ];
            for (i, (other, is_off)) in off.into_iter().enumerate() {
                let seasonal = if i == 7 { Vec::new() } else { e.seasonal.clone() };
                // Restarted, or while it runs; and then put back as it was, which brings nothing else either.
                let mut again = Engine { seasonal: seasonal.clone(), ..versioned(other, 1) };
                assert!(again.restore(e.saved(), l.clock_min));
                let mut on = e.clone();
                on.retune(other, seasonal, Vec::new());
                let mut back = on.clone();
                back.retune(t, e.seasonal.clone(), Vec::new());
                there[i] += plan.iter().any(is_off) as u32;
                for (mut new, what) in [(again, "again"), (on, "on"), (back, "back")] {
                    new.plan_days(&l);
                    let is = planned_until(&new, &l, sure);
                    let bare = |p: &Planned| (p.weather, p.partner, p.start_min, p.end_min, p.fade_ms, p.spell.kind);
                    assert!(is.iter().map(bare).eq(plan.iter().map(bare)), "seed {seed}, {i}, {what}:\n{plan:?}\n{is:?}");
                    assert_eq!((new.current, new.partner, new.current_end_min, new.sure_min), (e.current, e.partner, e.current_end_min, Some(sure)));
                    let draft: Vec<&Planned> = new.planned.iter().filter(|p| p.start_min >= sure).collect();
                    assert!(draft.len() > 3 && (what == "back" || !draft.into_iter().any(is_off)), "seed {seed}, {i}, {what}: {:?}", new.planned);
                    sound(&new, &l, hour_at, what);
                }
            }
        }
        assert!(there.iter().all(|&n| n > 0), "{there:?}");
    }

    /// What can come at this hour in that air, by the defaults.
    fn here_at(hour: u32, air: Air) -> Here {
        Here { min: 0, hour, mix: PLAIN, air, sudden: 1.0 }
    }

    #[test]
    fn each_version_of_a_weather_is_as_likely() {
        let mut e = versioned(shipped(), 5);
        let counts = [(Kind::Rain, 4), (Kind::Overcast, 3), (Kind::Hurricane, 2), (Kind::DarkOvercast, 1), (Kind::LightOvercast, 7), (Kind::Shower, 11), (Kind::Misty, 8)];
        for (k, versions) in counts {
            let mut came: HashMap<Weather, u32> = HashMap::new();
            for _ in 0..12_000 {
                *came.entry(e.draw_version(k, here_at(9, Air::ANY))).or_default() += 1;
            }
            assert!(came.contains_key(&k.into()) && came.keys().all(|w| w.kind == k));
            // But for heavy showers: see the next test.
            came.retain(|w, _| w.sort() != Some(Sort::Heavy));
            assert_eq!(came.len(), versions, "{k:?}: {came:?}");
            let share = came.values().sum::<u32>() / versions as u32;
            assert!(came.values().all(|n| n.abs_diff(share) < share / 5), "{k:?}: {came:?}");
        }
    }

    #[test]
    fn some_versions_are_rarer_or_have_their_hours() {
        let mut e = versioned(shipped(), 5);
        // How often this one comes, against the general one of its kind, in percent.
        let mut share = |name: &str, hour: u32| {
            let w = Weather::parse(name).unwrap();
            let (mut its, mut general) = (0, 0);
            for _ in 0..60_000 {
                let came = e.draw_version(w.kind, here_at(hour, Air::ANY));
                its += (came == w) as u32;
                general += (came == w.kind.into()) as u32;
            }
            its * 100 / general
        };
        for (name, hour, least, most) in [
            ("Misty (patchy)", 6, 85, 115),
            ("Fog (dense)", 5, 45, 60),
            ("Fog (dense)", 23, 90, 120),
            ("Fog (sea)", 5, 52, 68),
            ("Heat haze (strong)", 13, 11, 17),
            ("Heat haze (strong, summer)", 9, 2, 6),
            ("Scattered clouds (building)", 12, 78, 102),
            ("Scattered clouds (building, summer)", 0, 2, 7),
            ("Shower (heavy)", 15, 34, 46),
            ("Shower (heavy)", 3, 7, 13),
            ("Mixed-sky shower (heavy, autumn)", 10, 16, 24),
            ("Mixed-sky shower (big clouds, summer)", 10, 48, 62),
            ("Clear (cool nights, winter)", 22, 85, 115),
            ("High pressure (cool nights, spring)", 12, 2, 8),
        ] {
            let is = share(name, hour);
            assert!((least..=most).contains(&is), "{name} at {hour}: {is}%");
        }
        // One that is there doesn't stay beyond its hours, and any other does.
        let mut stays = |name: &str, hour: u32| {
            let w = Weather::parse(name).unwrap();
            (0..40).filter(|_| e.as_let_in(w, here_at(hour, Air::ANY)) == w).count() > 30
        };
        assert_eq!([12, 16, 23].map(|hour| stays("Scattered clouds (building)", hour)), [true, true, false]);
        assert_eq!([23, 3, 12].map(|hour| stays("Clear (cool nights, winter)", hour)), [true, true, false]);
        assert!([3, 12, 16].into_iter().all(|hour| stays("Fog (dense)", hour) && stays("Shower (heavy)", hour)));
    }

    #[test]
    fn every_version_comes_alone_and_in_mixes_but_never_with_its_own_kind() {
        // Those that came to the mod last.
        const LAST: [&str; 62] = [
            "am_patchymist", "am_patchymist_w", "am_patchymist_sp", "am_patchymist_au", "am_veryfoggy", "am_veryfoggy_w",
            "am_veryfoggy_sp", "am_veryfoggy_au", "am_seafog", "am_seafog_w", "am_seafog_sp", "am_seafog_au", "am_veryhaze",
            "am_veryhaze_su", "am_convection", "am_convection_w", "am_convection_sp", "am_convection_su", "am_convection_au",
            "am_scattered_cool_clouds_su", "am_heavyshowera", "am_heavyshowera_su", "am_heavyshowera_au", "am_heavyshowerb",
            "am_heavyshowerb_su", "am_heavyshowerb_au", "am_shower_mixedh_sp", "am_shower_mixedh_su", "am_shower_mixedh_au",
            "am_highpressure_cooln_w", "am_highpressure_cooln_sp", "am_clear_cooln_w",
            "am_overcast_light", "am_overcast_bright_w", "am_overcast_bright_cool_su", "am_mixed_heavy_su", "am_mixed_heavy_au",
            "am_mixed_cool_su", "am_highpressure_cool", "am_clear_cool", "am_clear_cool_su", "am_clear_cool_au",
            "am_scattered_clouds_cool_au", "am_haze_cool", "am_haze_cool_su", "am_shower_thin_sp", "am_shower_thick_sp",
            "am_shower_thin_su", "am_shower_thick_su", "am_shower_thin_au", "am_shower_thick_au", "am_thunder_thick_su",
            "am_thunder_thick_au", "am_highpressure_w", "am_clear_w", "am_sunny_w", "am_misty_w", "am_fog_w",
            "am_scattered_clouds_w", "am_mixed_w", "am_shower_w", "am_drizzle_w",
        ];
        let mut e = versioned(shipped(), 3);
        let mut l = look(0, 1_000_000, false, Holder::Nobody);
        // By version: how often it came alone, as the most of a mix, and as the rest of one, with which kinds.
        let mut came: HashMap<Weather, ([u32; 3], std::collections::HashSet<Kind>)> = HashMap::new();
        e.tick(&l);
        for _ in 0..6_000 {
            e.plan(&l, 10_000, |m| hour_at(l.clock_min + m));
            for p in std::mem::take(&mut e.planned) {
                let with = p.partner.map(|w| w.weather);
                assert!(with.is_none_or(|w| w.kind != p.weather.kind), "{p:?}");
                let of = came.entry(p.weather).or_default();
                of.0[with.is_some() as usize] += 1;
                of.1.extend(with.map(|w| w.kind));
                if let Some(w) = with {
                    let of = came.entry(w).or_default();
                    of.0[2] += 1;
                    of.1.insert(p.weather.kind);
                }
                e.turn_to(p);
                l.clock_min = p.start_min;
            }
        }
        for name in LAST {
            let w = Weather::from_hash(joaat(name)).unwrap();
            let (n, kinds) = came.get(&w).cloned().unwrap_or_default();
            // (Very dense fog and very strong haze are rare on purpose.)
            let rare = w.sort().is_some_and(|s| matches!(s, Sort::Dense | Sort::Strong));
            let enough = if rare { kinds.len() >= 2 } else { n.iter().all(|&n| n > 0) && kinds.len() >= 5 };
            assert!(enough, "{}: {n:?} {kinds:?}", w.name());
        }
        assert!(Weather::versions().chain(Kind::ALL.map(Weather::from)).all(|w| came.contains_key(&w)));
    }

    #[test]
    fn a_general_version_that_is_left_out_never_comes() {
        let k = Kind::LightOvercast;
        let mut e = Engine { seasonal_only: vec![k, Kind::DarkOvercast], ..versioned(shipped(), 5) };
        let summer = Weather::parse("Light overcast (summer)").unwrap();
        e.seasonal.retain(|w| w.kind != k || *w == summer);
        assert!((0..100).all(|_| e.draw_version(k, here_at(12, Air::ANY)) == summer));
        // Saved with the general one, or with a version that this game doesn't have.
        e.in_game = [Kind::Rain.into(), summer].into();
        assert_eq!(e.as_there(k.into()), Some(summer));
        assert_eq!(e.as_there(Weather::parse("Light overcast (autumn)").unwrap()), Some(summer));
        assert_eq!((e.as_there(Kind::Rain.into()), e.as_there(Kind::Fog.into())), (Some(Kind::Rain.into()), None));
        // (With no version at all the kind isn't there to be drawn: the runtime sees to that.)
        assert_eq!(e.draw_version(Kind::DarkOvercast, here_at(12, Air::ANY)), Kind::DarkOvercast.into());
    }

    #[test]
    fn the_versions_leave_the_spells_and_the_kinds_as_they_were() {
        // Shares of the planned time by spell and kind, in tenths of a percent.
        let shares = |mut e: Engine| {
            let (mut of, mut all, mut versions) = (HashMap::new(), 0, 0);
            let mut l = look(0, 1_000_000, false, Holder::Nobody);
            e.tick(&l);
            for _ in 0..1_500 {
                e.plan(&l, 10_000, |m| hour_at(l.clock_min + m));
                for p in std::mem::take(&mut e.planned) {
                    let m = p.end_min - p.start_min;
                    *of.entry((p.spell.kind, p.weather.kind)).or_insert(0) += m;
                    (all, versions) = (all + m, versions + if p.weather == p.weather.kind.into() { 0 } else { m });
                    e.turn_to(p);
                    l.clock_min = p.start_min;
                }
            }
            (of.into_iter().map(|(k, m)| (k, m * 1_000 / all)).collect::<HashMap<_, _>>(), versions * 100 / all)
        };
        let (with, without) = (shares(versioned(shipped(), 9)), shares(Engine::new(shipped(), 9, Kind::ALL.to_vec())));
        assert_eq!(without.1, 0);
        assert!((70..90).contains(&with.1), "{}%", with.1);
        for (what, share) in &without.0 {
            let now = with.0.get(what).copied().unwrap_or(0);
            assert!((now - share).abs() <= 4 + share / 10, "{what:?}: {share} -> {now}");
        }
    }

    #[test]
    fn a_version_that_the_game_doesnt_have_gives_way_to_the_general_one() {
        let summer = Weather::parse("Rain (summer)").unwrap();
        let mut e = versioned(shipped(), 4);
        e.spell = Some(Spell { kind: SpellKind::Mixed, start_min: 0, end_min: 900 });
        (e.current, e.current_end_min) = (Some(summer), 500);
        e.plan(&look(0, 100, false, Holder::Nobody), PLANNED, hour_at);
        // The setting is as it was, or off now, or the game has none of them.
        let off = Engine { seasonal: Vec::new(), ..versioned(shipped(), 1) };
        for (mut new, on) in [(versioned(shipped(), 1), true), (off, true), (Engine::new(shipped(), 1, Kind::ALL.to_vec()), false)] {
            let as_now = |w: Weather| if on { w } else { w.kind.into() };
            assert!(new.restore(e.saved(), 100));
            assert_eq!((new.current, new.current_end_min), (Some(as_now(summer)), 500));
            let partner = |p: Partner| Partner { weather: as_now(p.weather), ..p };
            let plan: Vec<Planned> = e.planned.iter().map(|p| Planned { weather: as_now(p.weather), partner: p.partner.map(partner), ..*p }).collect();
            assert!(on || e.planned != plan);
            assert_eq!(new.planned, plan);
        }
    }

    #[test]
    fn the_games_date_counts_real_days() {
        let day = |y, m, d| clock_minutes(y, m, d, 0, 0) / 1_440;
        assert_eq!(clock_minutes(2026, 3, 30, 22, 15) + 9 * 60, clock_minutes(2026, 4, 1, 7, 15));
        assert_eq!(day(2027, 0, 1) - day(2026, 11, 31), 1);
        assert_eq!(day(2026, 2, 1) - day(2026, 1, 28), 1);
        assert_eq!(day(2028, 2, 1) - day(2028, 1, 28), 2);
        assert_eq!(day(2027, 5, 15) - day(2026, 5, 15), 365);
        assert_eq!(clock_minutes(2026, 5, 15, 13, 5).rem_euclid(1_440), 13 * 60 + 5);
    }

    // --- The days ahead ---------------------------------------------------------------------------

    /// A day of the game's on the weather clock.
    const DAY_MIN: i64 = 3_600;

    /// Plays so many minutes of the weather clock with the days planned, a look every ten of the game's.
    /// `each` sees every one.
    fn play_days(e: &mut Engine, l: &mut Look, minutes: i64, mut each: impl FnMut(&Engine, &Look)) {
        for _ in 0..minutes / 25 {
            e.tick(l);
            e.plan_days(l);
            each(e, l);
            // (What it gave the game now is what the next look finds.)
            shown_by(e, l);
            (l.clock_min, l.now_ms) = (l.clock_min + 25, l.now_ms + 50_000);
            l.hour = hour_at(l.clock_min);
        }
        assert!(!e.mixes_given_up);
        e.tick(l);
        e.plan_days(l);
    }

    /// What is planned from now on up to a minute.
    fn planned_until(e: &Engine, l: &Look, min: i64) -> Vec<Planned> {
        whole_plan(e, l).into_iter().filter(|p| p.start_min < min && p.end_min > l.clock_min).skip(1).collect()
    }

    #[test]
    fn today_and_tomorrow_are_sure() {
        const DAYS: usize = DRAFT_DAYS as usize;
        // From which day of the draft on it was drawn anew (the last: none), and how often it should be.
        let (mut days, mut redrawn, mut odds) = (0, [0; DAYS + 1], [0.0; DAYS + 1]);
        for seed in 1..=30 {
            let (mut e, mut l) = midway(seed);
            let mut told: Vec<Planned> = Vec::new();
            let mut sure = None;
            play_days(&mut e, &mut l, 40 * DAY_MIN, |e, l| {
                sound(e, l, hour_at, "days ahead");
                let until = e.sure_min.unwrap();
                // To the end of tomorrow, and six days more.
                assert_eq!((until % DAY_MIN, until / DAY_MIN - l.clock_min / DAY_MIN), (0, SURE_DAYS));
                assert!(e.planned.back().unwrap().end_min > until + DRAFT_DAYS * DAY_MIN && e.planned.len() < MOST_PLANNED, "{}", e.planned.len());
                // All that was sure still is.
                let now = planned_until(e, l, i64::MAX);
                told.retain(|p| p.start_min > l.clock_min);
                let from = now.iter().position(|p| p.start_min > l.clock_min).unwrap();
                for (now, told) in now[from..].iter().zip(&told) {
                    assert_eq!(now, told, "seed {seed}, at {}", l.clock_min);
                }
                told = now[from..].iter().take_while(|p| p.start_min < until).copied().collect();
                if sure.replace(until).is_some_and(|before| before != until) {
                    let of = e.redrawn.map_or(DAYS, |min| ((min - until + DAY_MIN) / DAY_MIN) as usize);
                    redrawn[of] += 1;
                    let mut before = 0;
                    for (sum, to) in odds.iter_mut().zip(e.unrest.odds().into_iter().chain([ALL_ODDS])) {
                        *sum += (to - before) as f64 / ALL_ODDS as f64;
                        before = to;
                    }
                    days += 1;
                }
            });
        }
        assert!(redrawn.iter().zip(odds).all(|(&is, of)| (is as f64 - of).abs() < 3.5 * of.sqrt()), "{redrawn:?}, {odds:?} of {days}");
    }

    #[test]
    fn there_are_steady_periods_and_restless_ones() {
        const DAYS: usize = 100_000;
        let mut rng = Rng::new(3);
        let mut u = Unrest::new(Rng::new(4));
        let all: Vec<Unrest> = (0..DAYS).map(|_| (u.next_day(&mut rng, 0.0), u).1).collect();
        // The further on a day is, the less sure, in all of them. None is certain, and none hopeless.
        assert!(all.iter().all(|u| u.odds()[0] > 0 && u.odds().is_sorted_by(|a, b| a < b) && u.odds()[DRAFT_DAYS as usize - 1] < ALL_ODDS));
        assert!(all.iter().all(|&u| Unrest::read(u.now, u.to, u.days) == Some(u)));
        // As many changes as before there were periods: half of the midnights make one.
        let mean = |v: &[f64]| v.iter().sum::<f64>() / v.len() as f64;
        let changes: Vec<f64> = all.iter().map(|u| u.percent() as f64).collect();
        assert!((mean(&changes) - 50.0).abs() < 2.0, "{}", mean(&changes));
        // About a quarter of the time either is far from the usual.
        let part = |of: fn(u64) -> bool| all.iter().filter(|u| of(u.now)).count() as f64 / DAYS as f64;
        let (steady, restless) = (part(|now| now < 280), part(|now| now > 720));
        assert!([steady, restless].iter().all(|p| (0.22..0.28).contains(p)), "{steady} {restless}");
        // No two alike: some last two days and some ten, and some are far steadier than others.
        let periods: Vec<&[Unrest]> = all.chunk_by(|a, b| (a.now < 280) == (b.now < 280)).filter(|p| p[0].now < 280).collect();
        let parts = |of: &dyn Fn(&[Unrest]) -> bool| periods.iter().filter(|p| of(p)).count() as f64 / periods.len() as f64;
        let long = [parts(&|p| p.len() <= 3), parts(&|p| (4..=8).contains(&p.len())), parts(&|p| p.len() > 8)];
        let least = |p: &[Unrest]| p.iter().map(|u| u.now).min().unwrap();
        let deep = [parts(&|p| least(p) < 60), parts(&|p| (60..160).contains(&least(p))), parts(&|p| least(p) >= 160)];
        assert!(long.iter().chain(&deep).all(|p| *p > 0.15), "{long:?} {deep:?}");
        // And from one day to the next it goes at most a bit over half of the way.
        assert!(all.windows(2).all(|w| w[0].now.abs_diff(w[1].now) <= Unrest::MOST / 2 + WAVERS));
    }

    #[test]
    fn a_period_goes_on_after_a_restart() {
        for seed in 1..=20 {
            let (mut e, mut l) = midway(seed);
            play_days(&mut e, &mut l, 2 * DAY_MIN, |_, _| ());
            let mut again = versioned(e.tuning, 1);
            assert!(again.restore(e.saved(), l.clock_min));
            assert_eq!((again.unrest, &again.planned), (e.unrest, &e.planned));
            // A file of 1.1.0 has none: one is drawn, and all that is planned stays.
            let mut old = versioned(e.tuning, seed);
            let own = old.unrest;
            assert!(old.restore(Saved { unrest: None, sure_min: None, ..e.saved() }, l.clock_min));
            assert_eq!((old.unrest, &old.planned), (own, &e.planned));
        }
        let drawn: Vec<u64> = (0..200).map(|seed| versioned(shipped(), seed).unrest.now).collect();
        assert!((30..70).contains(&drawn.iter().filter(|now| **now < 280).count()), "{drawn:?}");
    }

    #[test]
    fn the_draft_changes_no_odds() {
        // In percent of the time: each weather, each spell; and how many there are in a hundred days.
        let play = |seed: u64, days_ahead: bool| {
            const DAYS: i64 = 400;
            let mut e = versioned(shipped(), seed);
            let mut l = look(0, 1_000 * DAY_MIN, false, Holder::Nobody);
            let mut came: HashMap<String, f64> = HashMap::new();
            for _ in 0..DAYS * 24 {
                e.tick(&l);
                if days_ahead {
                    e.plan_days(&l);
                } else {
                    e.plan(&l, PLANNED, |m| hour_at(l.clock_min + m));
                }
                for name in [e.current.unwrap().kind.name(), e.spell_kind().unwrap().name()] {
                    *came.entry(name.into()).or_default() += 100.0 / (DAYS * 24) as f64;
                }
                shown_by(&e, &mut l);
                (l.clock_min, l.now_ms) = (l.clock_min + 150, l.now_ms + 300_000);
                l.hour = hour_at(l.clock_min);
            }
            assert!(!e.mixes_given_up);
            came.insert("weathers".into(), e.changes as f64 * 100.0 / DAYS as f64);
            came.insert("spells".into(), e.spells as f64 * 100.0 / DAYS as f64);
            came
        };
        let [without, with] = [false, true].map(|days_ahead| (1..=16).map(|seed| play(seed + 100 * days_ahead as u64, days_ahead)).collect::<Vec<_>>());
        let mut off = Vec::new();
        let names = Kind::ALL.map(Kind::name).into_iter().chain(["weathers", "spells"]).chain(LONG.map(SpellKind::name));
        for name in names.chain([SpellKind::Fair, SpellKind::Light, SpellKind::Mixed, SpellKind::StormSystem].map(SpellKind::name)) {
            let of = |runs: &[HashMap<String, f64>]| {
                let all: Vec<f64> = runs.iter().map(|r| r.get(name).copied().unwrap_or(0.0)).collect();
                let mean = all.iter().sum::<f64>() / all.len() as f64;
                (mean, all.iter().map(|v| (v - mean).powi(2)).sum::<f64>() / (all.len() * (all.len() - 1)) as f64)
            };
            let ((a, va), (b, vb)) = (of(&without), of(&with));
            off.push(((b - a) / (va + vb).sqrt().max(0.01), a, b, name));
        }
        // (By chance, one in ten thousand is out by four.)
        assert!(off.iter().all(|o| o.0.abs() < 4.0), "{off:?}");
        let usual = (off.iter().map(|o| o.0 * o.0).sum::<f64>() / off.len() as f64).sqrt();
        assert!(usual < 1.5, "{usual}: {off:?}");
    }

    #[test]
    fn a_plan_of_a_day_is_taken_over_whole() {
        // As versions up to 1.1.0 saved it.
        for seed in 1..=20 {
            let (mut e, l) = midway(seed);
            e.plan(&l, PLANNED, |m| hour_at(l.clock_min + m));
            let plan = whole_plan(&e, &l);
            let mut new = versioned(Tuning { fair_share: 60, ..e.tuning }, 1);
            assert!(new.restore(Saved { settings: "another version's".into(), ..e.saved() }, l.clock_min));
            new.plan_days(&l);
            assert_eq!(unfaded(&whole_plan(&new, &l))[..plan.len()], unfaded(&plan), "seed {seed}");
            sound(&new, &l, hour_at, "taken over");
        }
    }

    #[test]
    fn other_settings_count_from_the_draft_on() {
        for seed in 1..=40 {
            let (mut e, mut l) = midway(seed);
            play_days(&mut e, &mut l, 3 * DAY_MIN, |_, _| ());
            let sure = e.sure_min.unwrap();
            let (now, plan) = (e.current, unfaded(&planned_until(&e, &l, sure)));
            let t = e.tuning;
            // Restarted with others, or while it runs.
            let mut again = versioned(Tuning { fair_share: 45, light_share: 5, ..t }, 1);
            assert!(again.restore(e.saved(), l.clock_min));
            let mut on = e.clone();
            on.retune(again.tuning, e.seasonal.clone(), Vec::new());
            for (new, what) in [(&mut again, "again"), (&mut on, "on")] {
                assert_eq!(unfaded(&new.planned), plan, "seed {seed}, {what}");
                assert_eq!((new.current, new.partner, new.current_end_min, new.sure_min), (now, e.partner, e.current_end_min, Some(sure)));
                let drafts = new.drafts;
                new.plan_days(&l);
                assert_eq!(unfaded(&planned_until(new, &l, sure)), plan, "seed {seed}, {what}");
                assert!(new.drafts > drafts);
                sound(new, &l, hour_at, what);
            }
            // The same ones change nothing.
            let mut same = e.clone();
            same.retune(t, e.seasonal.clone(), Vec::new());
            assert_eq!((&same.planned, same.current, same.partner, same.drafts), (&e.planned, e.current, e.partner, e.drafts));
            // It goes on with the change or the mix under way.
            assert_eq!((same.blend.is_some(), same.held, same.mixing.is_some()), (e.blend.is_some(), e.held, e.mixing.is_some()));
        }
    }

    #[test]
    fn a_new_forecast_leaves_the_weather_there_is() {
        let mut others = 0;
        for seed in 1..=30 {
            let (mut e, l) = midway(seed);
            e.plan_days(&l);
            let old = e.clone();
            e.redraw();
            assert_eq!((e.current, e.partner, e.current_end_min, e.held, e.blend.is_some()), (old.current, old.partner, old.current_end_min, old.held, old.blend.is_some()));
            e.plan_days(&l);
            sound(&e, &l, hour_at, "a new forecast");
            others += (e.planned[0].weather != old.planned[0].weather && e.planned[0].spell != old.planned[0].spell) as u32;
            assert!(e.sure_min == old.sure_min && e.drafts > old.drafts);
            told_right(&e, &l, 600, "a new forecast");
        }
        assert!(others > 20, "{others}");
    }

    #[test]
    fn a_clock_that_stands_still_draws_nothing_sure_anew() {
        let mut new_days = 0;
        for seed in 1..=60 {
            let (mut e, mut l) = midway(seed);
            play_days(&mut e, &mut l, DAY_MIN, |_, _| ());
            let (sure, hours) = (e.sure_min.unwrap(), e.hours);
            // Its hour stays and the weather goes on by play time: every midnight to come moves on.
            let game_min = hours.game_min(l.clock_min);
            for _ in 0..240 {
                (l.clock_min, l.now_ms) = (l.clock_min + 25, l.now_ms + 50_000);
                e.hours = Hours::new(game_min, l.clock_min as u64 * 60_000, 30, [5_000; 24]);
                l.hour = e.hours.hour(l.clock_min);
                shown_by(&e, &mut l);
                e.tick(&l);
                let was = e.sure_min.unwrap();
                e.plan_days(&l);
                let on = e.sure_min.unwrap() - was;
                assert!(on == 0 || on == DAY_MIN && e.redrawn.is_none_or(|min| min >= was), "seed {seed}: {on}, {:?} of {was}", e.redrawn);
                new_days += (on > 0) as u32;
            }
            // It runs again: the hours are the ones from before.
            let days = (e.sure_min.unwrap() - sure) / DAY_MIN;
            e.hours = hours;
            assert_eq!(e.sure_to(), Some(hours.game_min(sure) + days * DAY));
            let was = e.sure_min;
            e.plan_days(&l);
            assert_eq!(e.sure_min, was);
        }
        // (An in-game day and two thirds of it.)
        assert_eq!(new_days, 60 * 2);
    }

    #[test]
    fn a_sure_line_that_cant_be_right_is_left_out() {
        for seed in 1..=10 {
            let (mut e, mut l) = midway(seed);
            play_days(&mut e, &mut l, DAY_MIN, |_, _| ());
            for min in [i64::MIN, -1, 0, l.clock_min, l.clock_min + 100 * DAY_MIN, i64::MAX] {
                for settings in [e.settings(), "others".into()] {
                    let mut new = versioned(e.tuning, 1);
                    assert!(new.restore(Saved { sure_min: Some(min), settings, ..e.saved() }, l.clock_min));
                    assert_eq!((new.sure_min, &new.planned), (None, &e.planned), "{min}");
                    new.plan_days(&l);
                    assert_eq!((new.sure_min, &new.planned), (e.sure_min, &e.planned), "{min}");
                }
            }
        }
    }

    #[test]
    fn jumps_of_the_clock_keep_what_is_sure() {
        for seed in 1..=20 {
            let (mut e, mut l) = midway(seed);
            play_days(&mut e, &mut l, 2 * DAY_MIN + 1_000, |_, _| ());
            let weathers = |plan: &[Planned]| plan.iter().map(|p| (p.weather, p.partner, p.start_min, p.end_min)).collect::<Vec<_>>();
            let (sure, plan) = (e.sure_min.unwrap(), planned_until(&e, &l, i64::MAX));
            // Back over midnight, by what a save from a little earlier may be: the day that was sure stays so.
            let midnight = l.clock_min / DAY_MIN * DAY_MIN;
            let mut back = e.clone();
            let before = Look { clock_min: midnight - 100, hour: 23, ..l };
            back.wait_from(before.clock_min);
            back.plan_days(&before);
            assert_eq!((back.sure_min, weathers(back.planned.make_contiguous())), (Some(sure), weathers(&plan)), "seed {seed}");
            // A day on (slept, or set on): what was sure for then is what there is.
            let on = Look { clock_min: l.clock_min + DAY_MIN, ..l };
            e.skip(&l, DAY_MIN, |m| hour_at(l.clock_min + m));
            e.plan_days(&on);
            assert_eq!(e.sure_min, Some(sure + DAY_MIN));
            let there = planned_at(&plan, on.clock_min).unwrap();
            assert_eq!(e.current, Some(there), "seed {seed}");
            let until: Vec<Planned> = plan.iter().filter(|p| p.start_min > on.clock_min && p.start_min < sure).copied().collect();
            assert_eq!(weathers(&planned_until(&e, &on, i64::MAX))[..until.len()], weathers(&until), "seed {seed}");
            sound(&e, &on, hour_at, "a day on");
        }
    }

    #[test]
    fn a_day_more_that_was_told_as_sure_stays_sure() {
        // As a version that had three of them saved it.
        for seed in 1..=30 {
            let (mut e, mut l) = midway(seed);
            play_days(&mut e, &mut l, DAY_MIN, |_, _| ());
            let sure = e.sure_min.unwrap() + DAY_MIN;
            let plan = planned_until(&e, &l, sure);
            for settings in [e.settings(), "others".into()] {
                let mut new = versioned(e.tuning, 1);
                assert!(new.restore(Saved { sure_min: Some(sure), settings, ..e.saved() }, l.clock_min));
                let mut on = l;
                // Over the midnight to come, and until the one after that.
                play_days(&mut new, &mut on, DAY_MIN * 3 / 2, |e, l| {
                    let at_most = (sure).max((l.clock_min / DAY_MIN + SURE_DAYS) * DAY_MIN);
                    assert_eq!(e.sure_min, Some(at_most), "seed {seed}");
                    let is = planned_until(e, l, sure);
                    let was: Vec<&Planned> = plan.iter().filter(|p| p.start_min > l.clock_min).collect();
                    assert!(is[is.len() - was.len()..].iter().eq(was.iter().copied()), "seed {seed}, at {}: {:?} {is:?} {was:?}", l.clock_min, (e.current, e.current_end_min));
                });
            }
        }
    }

    fn seasoned(days: u32, first: season::Season) -> Tuning {
        shipped().with_seasons(days, First::Of(first))
    }

    #[test]
    fn a_season_has_no_weather_that_is_only_for_another_one() {
        use season::Season;
        let mut own = [0; 4];
        for (seed, first) in (1..=12).zip(Season::ALL.into_iter().cycle()) {
            // (A season as long as the test: no other one is near.)
            let plan = skies(seasoned(120, first), seed, 80);
            let from = plan.iter().position(|p| p.start_min > 40 * DAY_MIN).unwrap();
            for w in plan[from..].iter().flat_map(|p| [Some(p.weather), p.partner.map(|p| p.weather)]).flatten() {
                // (Winter has spring's showers under an open sky.)
                let lent = first == Season::Winter && [Kind::ShowerClear, Kind::ShowerMixed].map(Weather::from).contains(&w);
                assert!(lent || w.season().is_none_or(|s| s == first.name()), "{} in {first:?}", w.name());
                own[first as usize] += w.season().is_some() as usize;
            }
            assert!(plan[from..].iter().any(|p| p.weather.season().is_none()));
        }
        assert!(own.iter().all(|&n| n > 100), "{own:?}");
    }

    #[test]
    fn sandstorms_are_rare_and_stay_dry() {
        use season::Season;
        const DAYS: i64 = 224;
        let (mut came, mut hurricanes) = ([0; 4], 0);
        for seed in 1..=150 {
            let plan = skies(seasoned(14, Season::Winter), seed, DAYS);
            hurricanes += plan.windows(2).filter(|p| kinds(&p[1]).any(|k| k == Kind::Hurricane) && !kinds(&p[0]).any(|k| k == Kind::Hurricane)).count();
            for around in plan.windows(3).filter(|p| p[1].weather.is_sandstorm()) {
                let [before, p, after] = around else { unreachable!() };
                came[(p.start_min / DAY_MIN / 14 % 4) as usize] += 1;
                assert!(p.partner.is_none() && kinds(before).chain(kinds(after)).all(|k| !k.is_wet()), "seed {seed}: {around:?}");
                assert!(!after.weather.is_sandstorm());
                // By day, for about 20 minutes of play.
                let (hour, long) = (p.start_min % DAY_MIN / 150, (p.end_min - p.start_min) / 30);
                assert!((7..=16).contains(&hour) && (17..=33).contains(&long), "seed {seed}: at {hour}, {long} minutes");
            }
            assert!(!plan.iter().any(|p| p.partner.is_some_and(|x| x.weather.is_sandstorm())));
        }
        let all: usize = came.iter().sum();
        // (An in-game day is two hours of play.)
        let every = 150.0 * DAYS as f64 * 2.0 / all as f64;
        assert!((80.0..110.0).contains(&every) && all < hurricanes, "every {every:.1} h of play, {came:?}, {hurricanes} hurricanes");
        let [winter, spring, summer, autumn] = came;
        assert!(winter * 2 < autumn && autumn < spring && spring < summer && all < summer * 2, "{came:?}");
    }

    #[test]
    fn without_the_versions_there_is_no_sandstorm() {
        let mut e = Engine::new(shipped(), 1, Kind::ALL.to_vec());
        let at = Here { sudden: 1.0, ..here_at(12, Air { season: None, near: None, cool: false }) };
        let spell = Spell { kind: SpellKind::Mixed, start_min: 0, end_min: 9_000 };
        let count = |e: &mut Engine| {
            let one = |min: i64| {
                let at = Here { min, ..at };
                let haze = e.put(spell, Weather::from(Kind::Haze).into(), Kind::Sunny.into(), at, None);
                e.is_to_be_sandstorm(&haze, Kind::Sunny.into(), at)
            };
            (0..1_000).map(one).filter(|&is| is).count()
        };
        assert_eq!(count(&mut e), 0);
        e.seasonal = Weather::versions().collect();
        let many = count(&mut e);
        assert!((150..300).contains(&many), "{many}");
    }

    #[test]
    fn each_season_has_its_own_mind() {
        use season::Season;
        // Four short years each: how much of the time there is sun, and a storm; how often one comes out of the sun.
        let (mut sun, mut storms, mut all, mut sudden) = ([0.0; 4], [0.0; 4], [0.0; 4], [0; 4]);
        // And how much rain and thunder there is, and how much the phone's page of the season says.
        let (mut wet, mut thunder, mut said) = ([0.0; 4], [0.0; 4], [(0.0, 0.0); 4]);
        for seed in 1..=72 {
            let (plan, cycle) = skies_and_seasons(seasoned(14, Season::Winter), seed, 224);
            for day in (7..224).step_by(14) {
                let (rain, storms) = cycle.unwrap().against_the_year(day * DAY_MIN, DAY_MIN);
                let said = &mut said[(day / 14 % 4) as usize];
                (said.0, said.1) = (said.0 + rain / 288.0, said.1 + storms / 288.0);
            }
            for (i, p) in plan.iter().enumerate() {
                let season = (p.start_min / DAY_MIN / 14 % 4) as usize;
                let part = |is: fn(Kind) -> bool| {
                    let share = p.partner.map_or(0.0, |x| x.percent as f64 / 100.0);
                    let of = |k: Kind, share: f64| if is(k) { share } else { 0.0 };
                    (p.end_min - p.start_min) as f64 * (of(p.weather.kind, 1.0 - share) + p.partner.map_or(0.0, |x| of(x.weather.kind, share)))
                };
                sun[season] += part(Kind::is_fair);
                storms[season] += part(|k| k.is_stormy() || k == Kind::HeavyRain);
                wet[season] += part(|k| k.is_wet() && !k.is_stormy());
                thunder[season] += part(Kind::is_stormy);
                all[season] += part(|_| true);
                let light = |p: &Planned| kinds(p).all(Kind::is_fair);
                sudden[season] += (i > 0 && light(&plan[i - 1]) && kinds(p).any(|k| k.is_stormy() || k == Kind::HeavyRain)) as usize;
            }
        }
        let [winter, spring, summer, autumn] = std::array::from_fn(|i| (sun[i] / all[i], storms[i] / all[i], sudden[i]));
        let told = format!("{winter:?} {spring:?} {summer:?} {autumn:?}");
        assert!(winter.0 > summer.0 && summer.0 > autumn.0 + 0.06 && spring.0 > autumn.0 + 0.06, "sun: {told}");
        assert!(winter.1 < spring.1 && spring.1 < autumn.1 && spring.1 * 1.7 < summer.1 && winter.1 > 0.01, "storms: {told}");
        // They come in all of them, and most in summer.
        assert!([winter, spring, autumn].iter().all(|s| s.2 > 120 && s.2 * 4 < summer.2 * 3), "out of the sun: {told}");
        // The autumn is the wettest, storms and all.
        let rain = std::array::from_fn::<f64, 4, _>(|i| (wet[i] + thunder[i]) / all[i]);
        assert!(rain[..3].iter().all(|&r| r + 0.03 < rain[3]), "{rain:?}");
        let usual = |of: [f64; 4]| std::array::from_fn::<f64, 4, _>(|i| of[i] / all[i] * all.iter().sum::<f64>() / of.iter().sum::<f64>());
        let near = |is: f64, said: f64| (is / said).ln().abs() < 0.25;
        let (wet, thunder) = (usual(wet), usual(thunder));
        assert!((0..4).all(|i| near(wet[i], said[i].0) && near(thunder[i], said[i].1)), "{wet:?} {thunder:?}, {said:?}");
    }

    #[test]
    fn hurricanes_and_tropical_storms_come_about_as_often_whatever_the_settings() {
        use season::{Hurricanes, Season};
        let calmer = Tuning { variance: Variance::Medium, fair_share: 30, ..seasoned(14, Season::Winter) }.with_sun(25, SunnyBreaks::Normal);
        assert_eq!(shipped().storms_against_the_usual(), 1.0);
        assert!((0.5..0.6).contains(&calmer.storms_against_the_usual()));
        for t in [seasoned(14, Season::Winter), calmer] {
            // By the season they come in. (One that is back within six in-game hours is the same.)
            let mut came = [[0; 4]; 2];
            // The years that the phone calls usual and busy: how many there were, and how many hurricanes.
            let mut years = [(0, 0); 2];
            for seed in 1..=150 {
                let mut last = [-DAY_MIN; 2];
                let (plan, cycle) = skies_and_seasons(t, seed, 224);
                let year_of = |min: i64| match cycle.unwrap().hurricanes((min.div_euclid(56 * DAY_MIN) * 56 + 42) * DAY_MIN, DAY_MIN) {
                    Hurricanes::Likelier => Some(0),
                    Hurricanes::Many => Some(1),
                    _ => None,
                };
                (0..4).filter_map(|year| year_of(year * 56 * DAY_MIN)).for_each(|i| years[i].0 += 1);
                for p in plan {
                    let is = |k: Kind| p.weather.kind == k || p.partner.is_some_and(|x| x.weather.kind == k && x.percent >= 35);
                    for (i, _) in [Kind::TropicalStorm, Kind::Hurricane].into_iter().enumerate().filter(|&(_, k)| is(k)) {
                        let new = (p.start_min > last[i] + DAY_MIN / 4) as usize;
                        came[i][(p.start_min / DAY_MIN / 14 % 4) as usize] += new;
                        year_of(p.start_min).filter(|_| i == 1).into_iter().for_each(|year| years[year].1 += new);
                        last[i] = p.end_min;
                    }
                }
            }
            // An in-game day is two hours of play.
            let [storms, hurricanes] = came.map(|n| 150 * 224 * 2 / n.iter().sum::<usize>());
            assert!((36..56).contains(&storms) && (70..108).contains(&hurricanes), "{storms} {hurricanes} {came:?}");
            // A busy year has a good many more than a usual one.
            let [usual, busy] = years.map(|(years, came)| came as f64 / years as f64);
            assert!(years[1].0 > 30 && busy > usual * 1.25, "{years:?}");
            // Most in summer and autumn, and in the others too.
            assert!(came.iter().all(|n| n[..2].iter().all(|&few| few > 0 && n[2..].iter().all(|&many| few * 2 < many + 5))), "{came:?}");
        }
    }

    #[test]
    fn sunny_days_come_behind_a_winters_storms() {
        use season::Season;
        let behind = |first| {
            let (mut systems, mut sunny) = (0, 0);
            for seed in 1..=30 {
                let mut e = versioned(seasoned(120, first), seed);
                e.tick(&look(0, 0, false, Holder::Nobody));
                for min in (0..100).map(|i| (30 + i % 60) * DAY_MIN) {
                    systems += 1;
                    sunny += (e.draw_spell_kind(Some(SpellKind::StormSystem), min) == SpellKind::LongSunny) as usize;
                }
            }
            sunny * 100 / systems
        };
        let (winter, summer) = (behind(Season::Winter), behind(Season::Summer));
        assert!((25..75).contains(&winter) && summer < 12, "{winter}% {summer}%");
    }

    #[test]
    fn the_year_goes_on_where_the_weather_cannot() {
        use season::Season;
        let (_, mut l) = midway(3);
        let mut e = versioned(seasoned(14, Season::Autumn), 3);
        play_days(&mut e, &mut l, 20 * DAY_MIN, |_, _| ());
        let s = || e.saved();
        let over = e.spell.map(|spell| Spell { end_min: l.clock_min - 5, ..spell });
        for saved in [Saved { spell: None, ..s() }, Saved { current: None, ..s() }, Saved { spell: over, planned: Vec::new(), ..s() }] {
            let mut again = versioned(seasoned(14, Season::Autumn), 9);
            assert!(!again.restore(saved, l.clock_min));
            again.tick(&l);
            again.plan_days(&l);
            assert_eq!((again.cycle, again.unrest), (e.cycle, e.unrest));
        }
    }

    #[test]
    fn a_chapter_that_is_known_late_still_begins_the_year() {
        use season::Season;
        let begun = |chapter| {
            let (_, l) = midway(4);
            let mut e = versioned(shipped().with_seasons(14, First::Chapter), 4);
            e.chapter = chapter;
            e.tick(&l);
            e.plan_days(&l);
            (e, l)
        };
        let now = |e: &Engine, l: &Look| e.cycle.unwrap().at(l.clock_min, DAY_MIN);
        // Not known at first, or taken for the one that the game is on before the save is there.
        for chapter in [None, Some(Season::Winter), Some(Season::Spring)] {
            let (mut e, l) = begun(chapter);
            let sure = planned_until(&e, &l, e.sure_min.unwrap());
            assert!(e.chapter_is(Season::Summer, l.clock_min));
            assert_eq!((now(&e, &l).season(), now(&e, &l).day()), (Season::Summer, 1));
            assert_eq!(planned_until(&e, &l, e.sure_min.unwrap()), sure);
            assert!(!e.chapter_is(Season::Summer, l.clock_min));
            e.plan_days(&l);
            assert_eq!(planned_until(&e, &l, e.sure_min.unwrap()), sure);
        }
        // It was right, or the seasons went on from the last time: another chapter begins nothing anew.
        let (mut e, l) = begun(None);
        let was = e.cycle;
        assert!(!e.chapter_is(Season::Winter, l.clock_min));
        let mut again = versioned(e.tuning, 5);
        assert!(again.restore(e.saved(), l.clock_min));
        again.plan_days(&l);
        assert!(!again.chapter_is(Season::Summer, l.clock_min));
        assert_eq!((e.cycle, again.cycle), (was, was));
    }

    #[test]
    fn showers_under_an_open_sky_come_in_all_seasons() {
        use season::Season;
        let open = |t: Tuning, all: bool| {
            let mut e = versioned(t, 5);
            if !all {
                e.seasonal.clear();
            }
            let of: std::collections::HashSet<_> = [Kind::ShowerClear, Kind::ShowerMixed].into_iter().flat_map(|k| e.versions(k).collect::<Vec<_>>()).filter(|w| all || w.sort().is_none()).map(|w| w.season()).collect();
            let air = |season| Air { season: Some(season), near: None, cool: false };
            (of.len(), Season::ALL.map(|season| e.kinds(air(season)).iter().filter(|k| matches!(k, Kind::ShowerClear | Kind::ShowerMixed)).count()))
        };
        // With the general versions alone as well. (The game has none for the winter: spring's come.)
        // (Heavy ones are for no season, too.)
        assert_eq!(open(seasoned(14, Season::Winter), true), (4, [2; 4]));
        assert_eq!(open(seasoned(14, Season::Winter), false), (3, [2; 4]));
        // Without seasons spring's stand in for general ones.
        assert_eq!(open(Tuning { seasons: None, ..shipped() }, false).0, 1);
    }

    #[test]
    fn the_seasons_count_from_the_draft_on() {
        use season::Season;
        let sets = [None, Some((14, First::Chapter)), Some((40, First::Chapter)), Some((14, First::Of(Season::Autumn))), Some((14, First::Random))];
        for (seed, (old, new)) in (1..).zip(sets.into_iter().flat_map(|a| sets.map(|b| (a, b)))) {
            let t = Tuning { seasons: old, ..shipped() };
            let (_, mut l) = midway(seed);
            let mut e = versioned(t, seed);
            e.chapter = Some(Season::Summer);
            play_days(&mut e, &mut l, 3 * DAY_MIN, |_, _| ());
            assert_eq!(e.cycle.is_some(), old.is_some());
            let sure = e.sure_min.unwrap();
            let (now, plan) = (e.current, planned_until(&e, &l, sure));
            let mut again = versioned(Tuning { seasons: new, ..t }, 1);
            // (Another chapter by now begins nothing anew.)
            again.chapter = Some(Season::Autumn);
            assert!(again.restore(e.saved(), l.clock_min));
            let mut on = e.clone();
            on.retune(again.tuning, e.seasonal.clone(), Vec::new());
            for (e, was) in [(&mut again, &e), (&mut on, &e)] {
                e.plan_days(&l);
                assert_eq!((e.current, planned_until(e, &l, sure)), (now, plan.clone()), "{old:?} to {new:?}");
                assert_eq!(e.planned == was.planned, old == new, "{old:?} to {new:?}");
                sound(e, &l, hour_at, "seasons");
                let Some((days, first)) = new else { continue };
                let c = e.cycle.unwrap();
                assert_eq!((c.days, c.first), (days, first));
                match old {
                    Some((_, before)) if before == first => {
                        let spots = [was.cycle.unwrap(), c].map(|c| c.at(l.clock_min / DAY_MIN * DAY_MIN, DAY_MIN));
                        assert!(spots[0].number == spots[1].number && (spots[0].gone / spots[0].days as f64 - spots[1].gone / days as f64).abs() < 0.05);
                    }
                    // A new year begins today.
                    _ => assert_eq!(c.at(l.clock_min, DAY_MIN).day(), 1),
                }
            }
            // Off, they wait for when they are wanted again.
            assert_eq!(on.cycle.is_some(), old.or(new).is_some());
            assert_eq!(on.seasons_by_the_clock().is_some(), new.is_some());
        }
        let mut e = versioned(seasoned(14, Season::Spring), 1);
        e.plan_days(&look(0, 5 * DAY_MIN + 100, false, Holder::Nobody));
        assert!(!e.chapter_is(Season::Summer, 5 * DAY_MIN + 100));
        let c = e.seasons_by_the_clock().unwrap();
        assert_eq!((c.start.rem_euclid(DAY), c.at(e.hours.game_min(5 * DAY_MIN + 100), DAY).season()), (0, Season::Spring));
    }
}
