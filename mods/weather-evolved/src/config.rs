//! `WeatherEvolved.ini`, beside the DLL: read at start, written with the defaults when missing.

use crate::brain::{Fades, Kind, LongSpells, MOST_SPELL_MINUTES, Partner, SunnyBreaks, Variance, Weather};
use crate::season;

/// Which alerts the phone shows of the weather to come (PengVIn), and how.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Alerts {
    /// Any at all.
    pub on: bool,
    pub hurricanes: bool,
    pub storms: bool,
    pub heavy_rain: bool,
    pub rain: bool,
    pub light_rain: bool,
    pub heat: bool,
    /// The heat that is told of, in degrees Celsius.
    pub heat_from: i32,
    pub fog: bool,
    /// The day in a line.
    pub morning: bool,
    /// The best moments of the day: a sunset, stars, the beach.
    pub moments: bool,
    pub full_moon: bool,
    /// Sudden changes of temperature.
    pub temperature: bool,
    pub rain_ending: bool,
    pub clearing: bool,
    pub long_spells: bool,
    /// Tomorrow in a line, in the evening.
    pub tomorrow: bool,
    /// Storms that have become likely on a day to come, and days that aren't what they were.
    pub storm_ahead: bool,
    pub changed: bool,
    /// A season of the mod's own that begins.
    pub season: bool,
    /// The game's card instead of its phone's notification.
    pub cards: bool,
}

impl Default for Alerts {
    fn default() -> Self {
        Alerts {
            on: true,
            hurricanes: true,
            storms: true,
            heavy_rain: true,
            rain: true,
            light_rain: true,
            heat: true,
            heat_from: 32,
            fog: true,
            morning: true,
            moments: true,
            full_moon: true,
            temperature: true,
            rain_ending: true,
            clearing: true,
            long_spells: true,
            tomorrow: true,
            storm_ahead: true,
            changed: true,
            season: true,
            cards: false,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Config {
    /// The whole mod.
    pub enabled: bool,
    /// Percent of the time in fair spells (settled, mostly sun).
    pub fair_share: u64,
    /// Percent of the time in light spells (sun, clear skies and clouds by turns).
    pub light_share: u64,
    /// Sun in changeable spells.
    pub sunny_breaks: SunnyBreaks,
    /// Real minutes of play a spell lasts (min, max).
    pub spell_minutes_min: u64,
    pub spell_minutes_max: u64,
    /// How often rainy, grey or sunny weather settles in for an in-game day or so.
    pub long_spells: LongSpells,
    pub variance: Variance,
    /// How long the changes from one weather to the next take.
    pub fades: Fades,
    /// Percent of the weathers that are a mix of two.
    pub mixes: u64,
    pub hurricanes: bool,
    /// The mod's own seasons: the odds and the versions of the weathers go by the time of the year.
    pub seasons: bool,
    /// In-game days that each of them lasts.
    pub season_days: u32,
    pub first_season: season::First,
    /// Sunrise and sunset go by them too.
    pub sun_times: bool,
    /// The game's other versions of the weathers (seasonal, cool, thin and thick ones) come too.
    pub seasonal: bool,
    /// Rainy weathers whose precipitation preset is dry get the game's own rainy one.
    pub rain_fix: bool,
    /// The phone's Weather app forecasts the mod's weather (PengVIn).
    pub phone_forecast: bool,
    /// The mod's own weather app on the phone (PengVIn).
    pub phone_app: bool,
    pub alerts: Alerts,
    /// Time skipped by sleeping goes by for the mod's weather too (PengVIn).
    pub sleep: bool,
    /// A file with the weather to come and what the phone was told, for people to read.
    pub schedule: bool,
    /// One weather all the time instead of spells, or a mix of two.
    pub force: Option<(Weather, Option<Partner>)>,
    /// Development: fast clock, hotkeys, a detailed log.
    pub dev: bool,
    /// With `dev`: the mod's timing runs twice as fast.
    pub dev_fast: bool,
    /// With `dev`: first a tour of some of the weathers, measuring the rain at the camera.
    pub dev_tour: Option<Tour>,
    /// Development keys (virtual-key codes).
    pub key_next: u32,
    pub key_storm: u32,
    pub key_spell: u32,
    pub key_toggle: u32,
    pub key_status: u32,
    pub key_alert: u32,
    /// What `key_storm` starts with.
    pub storm_kind: Kind,
}

/// Which weathers the development tour shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tour {
    /// Those with rain and storms.
    Rain,
    /// The versions that came to the mod last.
    New,
    /// The cool, thin, thick and winter versions.
    Versions,
}

impl Tour {
    /// `Some(None)`: no tour.
    fn parse(s: &str) -> Option<Option<Tour>> {
        match s.to_ascii_lowercase().as_str() {
            "rain" => Some(Some(Tour::Rain)),
            "new" => Some(Some(Tour::New)),
            "versions" => Some(Some(Tour::Versions)),
            _ => flag(s).map(|on| on.then_some(Tour::Rain)),
        }
    }
}

impl Default for Config {
    fn default() -> Self {
        Config {
            enabled: true,
            fair_share: 25,
            light_share: 20,
            sunny_breaks: SunnyBreaks::Normal,
            spell_minutes_min: 20,
            spell_minutes_max: 180,
            long_spells: LongSpells::Rare,
            variance: Variance::High,
            fades: Fades::Varied,
            mixes: 33,
            hurricanes: true,
            seasons: true,
            season_days: 14,
            first_season: season::First::Chapter,
            sun_times: true,
            seasonal: true,
            rain_fix: false,
            phone_forecast: true,
            phone_app: true,
            alerts: Alerts::default(),
            sleep: true,
            schedule: true,
            force: None,
            dev: false,
            dev_fast: true,
            dev_tour: None,
            key_next: 0x21,   // Page Up
            key_storm: 0x22,  // Page Down
            key_spell: 0x24,  // Home
            key_toggle: 0x23, // End
            key_status: 0x2E, // Delete
            key_alert: 0x2D,  // Insert
            storm_kind: Kind::TropicalStorm,
        }
    }
}

pub const DEFAULT_INI: &str = "\
; Weather Evolved
; Lines starting with ; are notes. Change a value, save, and restart the game. Many of them can be changed
; on the phone too, in the settings of Weather+: the mod then changes the value here and nothing else.
;
; The weather comes in spells, timed in minutes of play:
;   fair spells       settled: long sunny or clear stretches, now and then some clouds or haze
;   light spells      sunny, clear and cloudy by turns, sometimes a light overcast
;   changeable spells anything from sunny breaks to thunderstorms, moving back and forth freely
;   storm systems     overcast, rain, thunder and storms, with no sun but beside a storm
;   long spells       rare: rainy, grey or sunny weather that settles in for half a day of the game's
;                     to a day, now and then two; it keeps changing a little, with a rare storm
; All of it is the mod's: the game's own weather for your chapter no longer plays in free roam.
; Each next weather is drawn, so no two spells are the same; similar weathers are likelier, and after
; a mix the next sky mostly keeps one of its two weathers.
; About one weather in three is a mix of two, such as clouds and overcast, whose shares wander while
; it lasts.
; A spell lasts from spell_minutes_min to spell_minutes_max (about 75 minutes on average).
; The time of day shapes the weather: mist and fog gather before dawn and fog is mostly gone by
; mid-morning, heat haze hangs over midday, thunderstorms build in the afternoon and fade overnight.
; The year goes round too, with seasons of the mod's own: they only shift the odds (see seasons below).
; Storms mostly build up slowly, by way of clouds and rain. Now and then a storm or heavy rain grows
; straight out of the sun, over a part of the sky: about every four in-game days in summer, every
; twelve in winter, and always at random. Fair and light spells have no rain or storm of their own,
; only in a mix.
; The weather carries on where it was after a save loads, a mission or a restart of the game
; (WeatherEvolved.state remembers it; delete that file to start afresh).
; Today and tomorrow are planned for sure, and six more days as a draft that may still change at
; midnight. What is sure is kept, also when you change the settings below or install a new version:
; those count for the days after it, also what you turn off. To have all of it drawn anew at once,
; choose New forecast in the settings of Weather+, or delete WeatherEvolved.state while the game is closed.

[weather]
; 1 = on, 0 = the whole mod off.
enabled = 1

; Percent of the time in fair spells, and in light spells. The rest is changeable spells and
; storm systems. light_share = 0: no light spells. (The time in long spells, below, is extra.)
fair_share = 25
light_share = 20

; Sunny and clear skies in changeable spells, 8 to 16 minutes at a time: off, few, normal or many.
; Storm systems never have any.
sunny_breaks = normal

; How long a spell lasts, in real minutes of play. (10 and 90, which this file had up to 1.0.0, when
; weathers were half as long, count as 20 and 180.)
spell_minutes_min = 20
spell_minutes_max = 180

; Long spells, on top of those: rainy (drizzle, showers and rain, with short breaks), grey (overcast,
; clouds and mist) or sunny (open skies and a few clouds), for half a day of the game's to a day, now
; and then up to two. Storms are rare in them, and there are never two in a row.
;   off       = none
;   rare      = one in about 10 in-game days
;   sometimes = one in about 4
long_spells = rare

; How restless the weather is:
;   low     = each weather lasts 12 to 32 minutes, storm systems rare
;   medium  = 10 to 28 minutes, a storm system now and then
;   high    = 8 to 24 minutes, storm systems often
;   extreme = 6 to 16 minutes, storm systems half the time
; Now and then one weather lasts longer (up to about an hour and a half), storms most of all. In a
; fair spell the sun stays longer (with high, 24 to 60 minutes) and the clouds pass sooner.
variance = high

; How long the change from one weather to the next takes, whatever the two weathers are:
;   varied = each its own: a typical one takes about 6 minutes, the quickest 2.5, and one in nine
;            is a slow one of 10 to 24 minutes (at most about two thirds of the time the new
;            weather lasts)
;   even   = always 45 to 90 seconds
fades = varied

; Percent of the weathers that are a mix of two instead of one alone: 60% clouds and 40% overcast,
; say. Mostly of two that are close to each other, storms mostly with the sun, and now and then of any
; two. The shares wander while the mix lasts, some hardly at all, some so far that the other weather
; gets the stronger one. 0 = no mixes. The more mixes, the less often a sunny sky is all sunny: with 33
; for 70% of the time, with 70 for 30%, with 90 for 13%.
; The phone's own app and the game know only one weather at a time: they show the stronger one.
mixes = 33

; 1 = now and then a hurricane in a storm system: with the seasons about one in 85 hours of play.
hurricanes = 1

; 1 = the mod's own seasons: winter, spring, summer and autumn follow each other. Every weather stays
; possible in all of them, only the odds shift:
;   winter = the most sun and few storms, now and then a cold front: a band of rain or thunder, then
;            clear, cool days
;   spring = showers and sun by turns
;   summer = sun, and a storm about every second day, often a sudden one. Now and then a heat wave
;   autumn = grey, wet and the hardest to predict. Now and then some warm, sunny days in the middle
; Hurricanes and tropical storms are likeliest from late summer to the middle of autumn, and rare in
; the rest of the year.
; No two years are alike: each season has a mood of its own, such as stormy, foggy, hazy or early, or
; two of them at once (Weather+ tells which), and one goes over into the next in a few days. It has
; nothing to do with your chapter's season, which missions keep.
; 0 = the same odds all year.
seasons = 1

; How many in-game days each season lasts (4 to 120). A new length keeps you as far into the season
; as you are.
season_days = 14

; The one it begins with: chapter (that of the chapter you are in), winter, spring, summer, autumn or
; random. Changing this begins the year anew.
first_season = chapter

; 1 = sunrise and sunset go by the seasons too: from about 7:10 and 17:45 in the middle of winter to
; 6:40 and 20:10 in the middle of summer, a few minutes more or less each day. Missions have the game's
; own times. 0 = the game's own times always.
sun_times = 1

; 1 = the weathers also come in the other versions the game has of them: for spring, summer, autumn and
; winter, and cool, thin and thick ones. Each time it is one that fits the season, or the general one,
; at random (with seasons = 0 one of all of them). How likely each weather is stays the same.
; 0 = the general versions only. (Showers out of a clear or a mixed sky have none: with seasons = 1
; those of the season come.)
seasonal = 1

; 1 = for a game where rain weathers bring the clouds but no rain. Most of their precipitation
; presets are dry: this gives each one the game's own rainy preset of its kind, as
; VODKA's Rain Fix and the Larp Universal Rain Fix do (either can stay on alongside). Story
; missions keep the game's presets. 0 = leave the presets alone. It can rain all the same: under
; PengVIn it does. The log tells how much it rained under each rain weather, after it.
rain_fix = 0

; 1 = the phone's Weather app forecasts the mod's weather: its next hours and tomorrow. Under
; PengVIn only. 0 = the game's own forecast, which knows nothing of the mod.
phone_forecast = 1

; 1 = the phone has the mod's own app too, Weather+ (Meteo+ in Italian): the weather now and what
; it is a mix of, the hours to come, when it rains and how much, the next seven days, and a warning
; before a hurricane. Under PengVIn 0.3.2 or newer only. 0 = no such app.
phone_app = 1

; 1 = the weather moves on while you sleep: you wake up in the weather that was coming for that
; hour. The same for anything else that skips time outside a mission. Under PengVIn only.
; 0 = the weather waits for you, as it was when you went to bed.
sleep = 1

; 1 = keep WeatherEvolved.schedule.txt up to date as you play: the weather now and to come, what
; the phone's Weather app was told and what then came, and the weather there was. It is beside
; WeatherEvolved.state (under PengVIn: .pengvin/data/WeatherEvolved in the mods folder).
; 0 = no such file.
schedule = 1

; One weather all the time instead of the spells, e.g. force = Hurricane (or Tropical storm,
; Thunderstorm, Sandstorm, Rain (summer), Shower (thin, autumn)...). WeatherEvolved.log lists the names of
; all versions. It is there as soon as you load in. A mix of two works too, any two, with the shares
; you give it: force = Clouds 60% + Overcast 40%
; Story missions still get their own weather. none = the spells as usual, from where they were.
force = none

[alerts]
; Alerts of the weather to come, on the phone: a small notification at the bottom right, in the game's
; language, and a red dot on Weather+ until you open it. They need phone_app = 1. Missions have none.
; 1 = on, 0 = none at all.
alerts = 1

; Which ones there are. 1 = on, 0 = off.
; Hurricanes, tropical storms and sandstorms, hours before and again just before:
alert_hurricanes = 1
; Thunderstorms, heavy rain, rain and showers, and light rain, about an hour of the game's before:
alert_storms = 1
alert_heavy_rain = 1
alert_rain = 1
alert_light_rain = 1
; Heat, on days that get as hot as alert_heat_from, in degrees Celsius (32 is 90 Fahrenheit):
alert_heat = 1
alert_heat_from = 32
; Fog:
alert_fog = 1
; The day's weather in a line, when you wake up or in the morning:
alert_morning = 1
; The best moments, as on their page of Weather+: a clear sunset, a perfect day, the calm before a storm.
; The two most special ones of a day at most:
alert_moments = 1
; A full moon in a clear sky:
alert_full_moon = 1
; Sudden changes of temperature, rain that stops, the sun after half a day without, and long spells:
alert_temperature = 1
alert_rain_ending = 1
alert_clearing = 1
alert_long_spells = 1
; Tomorrow's weather in a line, in the evening:
alert_tomorrow = 1
; A storm or a hurricane that has become likely on one of the days that aren't sure yet:
alert_storm_ahead = 1
; One of the next four days that was fine and is rainy now, or the other way round:
alert_forecast_changed = 1
; A new season, in the morning of its first day, how the last one was, later that day, and a winter's first
; cold front (with seasons = 1):
alert_season = 1

; How they look:
;   phone = as the game's phone shows a message, if your PengVIn lets mods do that. With any other
;           PengVIn they are cards.
;   card  = a card on the right, as the game has them for its tips
alert_look = phone

[dev]
; 1 = development mode: the keys below work, WeatherEvolved.log says everything the mod sees
; and does, and (with fast = 1) the mod's timing runs on a fast clock. Turn it off for normal play.
dev = 0

; In development mode: the mod's timing runs twice as fast (1), or as usual (0).
fast = 1

; In development mode: first a tour of some of the game's weathers, one after the other, each with its
; name on the screen and in the log (stay outside in free roam). rain = the rain and storm types, 45 s
; each, while the log measures how much rain reaches the camera (about 21 minutes). new = the newest in the
; mod (patchy mist, dense fog, sea fog, building clouds, heavy showers and so on, a sandstorm at the end),
; 20 s each (about 14 minutes). versions = the cool, thin, thick and winter
; versions, 20 s each (about 13 minutes). 0 = no tour. The keys for the next weather and for a storm go on to
; the next one and back to the one before.
tour = 0

; Keys (development mode only). Names: PageUp, PageDown, Home, End, Delete, Insert,
; F1 to F12 (larp uses F5, F6, F8, F9 and F10), NumPad0 to NumPad9, or a hex code like 0x21.
; next weather: the next weather now
; storm:        a storm system now
; new spell:    end the spell now (fair or light <-> changeable or a storm system)
; toggle:       the mod off / on
; status:       a status line in the log
; alert:        each kind of alert in turn
key_next_weather = PageUp
key_storm = PageDown
key_new_spell = Home
key_toggle = End
key_status = Delete
key_alert = Insert

; What the storm key starts with: Scattered clouds, Clouds, Mixed sky, Light overcast, Overcast,
; Heavy mixed sky, Dark overcast, Drizzle, Clear-sky shower, Mixed-sky shower, Shower, Rain,
; Heavy rain, Thunder, Thunder and lightning, Thunderstorm, Tropical storm, Hurricane, Misty, Fog,
; Heat haze. (force above takes these too, and Sunny, Clear and High pressure.)
storm = Tropical storm
";

/// A key by name or hex code.
pub fn key_code(s: &str) -> Option<u32> {
    let t = s.trim().to_ascii_lowercase().replace([' ', '_'], "");
    if let Some(h) = t.strip_prefix("0x") {
        return u32::from_str_radix(h, 16).ok().filter(|&v| (1..255).contains(&v));
    }
    let named = match t.as_str() {
        "pageup" | "pgup" | "prior" => Some(0x21),
        "pagedown" | "pgdn" | "next" => Some(0x22),
        "end" => Some(0x23),
        "home" => Some(0x24),
        "insert" | "ins" => Some(0x2D),
        "delete" | "del" => Some(0x2E),
        "pause" => Some(0x13),
        "scrolllock" => Some(0x91),
        _ => None,
    };
    if named.is_some() {
        return named;
    }
    if let Some(n) = t.strip_prefix("numpad").or_else(|| t.strip_prefix("num")) {
        return n.parse::<u32>().ok().filter(|&d| d <= 9).map(|d| 0x60 + d);
    }
    if let Some(n) = t.strip_prefix('f') {
        return n.parse::<u32>().ok().filter(|&d| (1..=24).contains(&d)).map(|d| 0x6F + d);
    }
    None
}

fn flag(v: &str) -> Option<bool> {
    match v.trim().to_ascii_lowercase().as_str() {
        "1" | "on" | "true" | "yes" => Some(true),
        "0" | "off" | "false" | "no" => Some(false),
        _ => None,
    }
}

/// A weather, or two and how much of each: "Clouds 60% + Overcast 40%", with either share or both left
/// out ("Clouds + Overcast": by halves). The stronger one is the weather, the other its partner, still.
fn weather_or_mix(v: &str) -> Option<(Weather, Option<Partner>)> {
    let Some((a, b)) = v.split_once('+') else { return Weather::parse(v).map(|w| (w, None)) };
    let part = |s: &str| {
        let s = s.trim().trim_end_matches('%').trim_end();
        let name = s.trim_end_matches(|c: char| c.is_ascii_digit());
        let percent = if name.len() < s.len() { Some(s[name.len()..].parse::<u64>().ok().filter(|&p| p <= 100)?) } else { None };
        Some((Weather::parse(name)?, percent))
    };
    let ((a, a_has), (b, b_has)) = (part(a)?, part(b)?);
    let b_has = match (a_has, b_has) {
        (Some(x), Some(y)) if x + y > 0 => (y * 100 + (x + y) / 2) / (x + y),
        (Some(x), None) => 100 - x,
        (None, Some(y)) => y,
        (None, None) => 50,
        _ => return None,
    };
    let (weather, other, percent) = if b_has > 50 { (b, a, 100 - b_has) } else { (a, b, b_has) };
    (weather != other).then_some((weather, Some(Partner { weather: other, percent: percent as u8, swing: 0, seed: 0 })))
}

/// How long spells were, least and most, in the settings file up to 1.0.0.
const OLD_SPELL_MINUTES: (u64, u64) = (10, 90);

/// Sets one of them to what the file has for it. `Some(false)`: it doesn't take that, and stays as it is;
/// `None`: there is no such setting.
pub fn set(c: &mut Config, key: &str, v: &str) -> Option<bool> {
    let ok = match key {
        "enabled" => flag(v).map(|b| c.enabled = b).is_some(),
        "fair_share" => v.parse::<u64>().ok().filter(|&p| p <= 100).map(|p| c.fair_share = p).is_some(),
        "light_share" => v.parse::<u64>().ok().filter(|&p| p <= 100).map(|p| c.light_share = p).is_some(),
        "sunny_breaks" => SunnyBreaks::parse(v).map(|x| c.sunny_breaks = x).is_some(),
        "spell_minutes_min" => v.parse::<u64>().ok().filter(|&m| (2..=MOST_SPELL_MINUTES).contains(&m)).map(|m| c.spell_minutes_min = m).is_some(),
        "spell_minutes_max" => v.parse::<u64>().ok().filter(|&m| (2..=MOST_SPELL_MINUTES).contains(&m)).map(|m| c.spell_minutes_max = m).is_some(),
        // Before 0.2: in-game hours, about two real minutes each on the mod's clock now.
        "spell_hours_min" => v.parse::<u64>().ok().filter(|&h| (1..=240).contains(&h)).map(|h| c.spell_minutes_min = (h * 2).min(MOST_SPELL_MINUTES)).is_some(),
        "spell_hours_max" => v.parse::<u64>().ok().filter(|&h| (1..=240).contains(&h)).map(|h| c.spell_minutes_max = (h * 2).min(MOST_SPELL_MINUTES)).is_some(),
        "long_spells" => LongSpells::parse(v).map(|x| c.long_spells = x).is_some(),
        "variance" => Variance::parse(v).map(|x| c.variance = x).is_some(),
        "fades" => Fades::parse(v).map(|x| c.fades = x).is_some(),
        "mixes" => match flag(v).filter(|_| v.parse::<u64>().is_err()) {
            Some(on) => {
                c.mixes = if on { Config::default().mixes } else { 0 };
                true
            }
            None => v.trim_end_matches('%').trim().parse::<u64>().ok().filter(|&p| p <= 100).map(|p| c.mixes = p).is_some(),
        },
        "hurricanes" => flag(v).map(|b| c.hurricanes = b).is_some(),
        "seasons" => flag(v).map(|b| c.seasons = b).is_some(),
        "season_days" => v.parse::<u32>().ok().filter(|d| season::DAYS.contains(d)).map(|d| c.season_days = d).is_some(),
        "first_season" => season::First::parse(v).map(|x| c.first_season = x).is_some(),
        "sun_times" => flag(v).map(|b| c.sun_times = b).is_some(),
        "seasonal" => flag(v).map(|b| c.seasonal = b).is_some(),
        "rain_fix" => flag(v).map(|b| c.rain_fix = b).is_some(),
        "phone_forecast" => flag(v).map(|b| c.phone_forecast = b).is_some(),
        "phone_app" => flag(v).map(|b| c.phone_app = b).is_some(),
        "alerts" => flag(v).map(|b| c.alerts.on = b).is_some(),
        "alert_hurricanes" => flag(v).map(|b| c.alerts.hurricanes = b).is_some(),
        "alert_storms" => flag(v).map(|b| c.alerts.storms = b).is_some(),
        "alert_heavy_rain" => flag(v).map(|b| c.alerts.heavy_rain = b).is_some(),
        "alert_rain" => flag(v).map(|b| c.alerts.rain = b).is_some(),
        "alert_light_rain" => flag(v).map(|b| c.alerts.light_rain = b).is_some(),
        "alert_heat" => flag(v).map(|b| c.alerts.heat = b).is_some(),
        "alert_heat_from" => v.parse::<i32>().ok().filter(|t| (15..=50).contains(t)).map(|t| c.alerts.heat_from = t).is_some(),
        "alert_fog" => flag(v).map(|b| c.alerts.fog = b).is_some(),
        "alert_morning" => flag(v).map(|b| c.alerts.morning = b).is_some(),
        "alert_moments" => flag(v).map(|b| c.alerts.moments = b).is_some(),
        "alert_full_moon" => flag(v).map(|b| c.alerts.full_moon = b).is_some(),
        "alert_temperature" => flag(v).map(|b| c.alerts.temperature = b).is_some(),
        "alert_rain_ending" => flag(v).map(|b| c.alerts.rain_ending = b).is_some(),
        "alert_clearing" => flag(v).map(|b| c.alerts.clearing = b).is_some(),
        "alert_long_spells" => flag(v).map(|b| c.alerts.long_spells = b).is_some(),
        "alert_tomorrow" => flag(v).map(|b| c.alerts.tomorrow = b).is_some(),
        "alert_storm_ahead" => flag(v).map(|b| c.alerts.storm_ahead = b).is_some(),
        "alert_forecast_changed" => flag(v).map(|b| c.alerts.changed = b).is_some(),
        "alert_season" => flag(v).map(|b| c.alerts.season = b).is_some(),
        "alert_look" => match v.to_ascii_lowercase().as_str() {
            "phone" => Some(false),
            "card" => Some(true),
            _ => None,
        }
        .map(|b| c.alerts.cards = b)
        .is_some(),
        "sleep" => flag(v).map(|b| c.sleep = b).is_some(),
        "schedule" => flag(v).map(|b| c.schedule = b).is_some(),
        "force" => {
            if v.eq_ignore_ascii_case("none") || v.is_empty() || v == "0" {
                c.force = None;
                true
            } else {
                weather_or_mix(v).map(|w| c.force = Some(w)).is_some()
            }
        }
        "dev" => flag(v).map(|b| c.dev = b).is_some(),
        "fast" => flag(v).map(|b| c.dev_fast = b).is_some(),
        "tour" => Tour::parse(v).map(|t| c.dev_tour = t).is_some(),
        "key_next_weather" => key_code(v).map(|x| c.key_next = x).is_some(),
        "key_storm" => key_code(v).map(|x| c.key_storm = x).is_some(),
        "key_new_spell" => key_code(v).map(|x| c.key_spell = x).is_some(),
        "key_toggle" => key_code(v).map(|x| c.key_toggle = x).is_some(),
        "key_status" => key_code(v).map(|x| c.key_status = x).is_some(),
        "key_alert" => key_code(v).map(|x| c.key_alert = x).is_some(),
        "storm" => Kind::parse(v).filter(|k| !k.is_fair()).map(|x| c.storm_kind = x).is_some(),
        _ => return None,
    };
    Some(ok)
}

/// Reads the settings; each line it could not use is reported in `problems`.
pub fn parse(text: &str, problems: &mut Vec<String>) -> Config {
    let mut c = Config::default();
    for (n, raw) in text.lines().enumerate() {
        let line = raw.trim().trim_start_matches('\u{feff}');
        if line.is_empty() || line.starts_with(';') || line.starts_with('#') || line.starts_with('[') {
            continue;
        }
        let Some((k, v)) = line.split_once('=') else {
            problems.push(format!("line {}: no '=' in \"{line}\"", n + 1));
            continue;
        };
        let (k, v) = (k.trim().to_ascii_lowercase(), v.split(';').next().unwrap_or("").trim());
        match set(&mut c, &k, v) {
            Some(true) => {}
            Some(false) => problems.push(format!("line {}: \"{v}\" is not a value {k} takes; kept the default", n + 1)),
            None => problems.push(format!("line {}: unknown setting \"{k}\"", n + 1)),
        }
    }
    // A settings file from before 1.1, with the lengths it came with: weathers last twice as long now, and a
    // spell of the old length would have room for two of them only.
    if (c.spell_minutes_min, c.spell_minutes_max) == OLD_SPELL_MINUTES {
        let new = Config::default();
        (c.spell_minutes_min, c.spell_minutes_max) = (new.spell_minutes_min, new.spell_minutes_max);
    }
    if c.spell_minutes_max < c.spell_minutes_min {
        problems.push(format!(
            "spell_minutes_max ({}) is below spell_minutes_min ({}): using {} for both",
            c.spell_minutes_max, c.spell_minutes_min, c.spell_minutes_min
        ));
        c.spell_minutes_max = c.spell_minutes_min;
    }
    if c.fair_share + c.light_share > 100 {
        let left = 100 - c.fair_share;
        problems.push(format!(
            "fair_share ({}) and light_share ({}) come to more than 100: using {left} for light_share",
            c.fair_share, c.light_share
        ));
        c.light_share = left;
    }
    c
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_shipped_file_is_the_defaults() {
        let mut p = Vec::new();
        assert_eq!(parse(DEFAULT_INI, &mut p), Config::default());
        assert!(p.is_empty(), "{p:?}");
    }

    #[test]
    fn the_ini_beside_the_dll_matches_the_defaults() {
        let file = include_str!("../WeatherEvolved.ini").replace("\r\n", "\n");
        assert_eq!(file, DEFAULT_INI, "WeatherEvolved.ini and DEFAULT_INI differ");
    }

    #[test]
    fn a_mix_can_be_forced() {
        let forced = |v: &str| {
            let mut p = Vec::new();
            let f = parse(&format!("force = {v}\n"), &mut p).force;
            assert_eq!(f.is_none(), !p.is_empty(), "{v}: {p:?}");
            f.map(|(w, p)| (w.name(), p.map(|p| (p.weather.name(), p.percent, p.swing))))
        };
        let mix = |a: &str, b: &str, share| Some((a.to_string(), Some((b.to_string(), share, 0))));
        for v in ["Clouds 60% + Overcast 40%", "clouds 60 + overcast", "Clouds+Overcast 40 %", "Overcast 40% + Clouds 60%", "Clouds 30 + Overcast 20 ; to look at"] {
            assert_eq!(forced(v), mix("Clouds", "Overcast", 40), "{v}");
        }
        assert_eq!(forced("Sunny + Rain (summer)"), mix("Sunny", "Rain (summer)", 50));
        assert_eq!(forced("Rain (summer) 90 + Sunny"), mix("Rain (summer)", "Sunny", 10));
        assert_eq!(forced("Hurricane"), Some(("Hurricane".into(), None)));
        for v in ["Clouds + Clouds", "Clouds +", "Clouds 120 + Rain", "Clouds + Banana", "Clouds + Rain + Fog", "Clouds 0 + Rain 0", "Clouds 60"] {
            assert_eq!(forced(v), None, "{v}");
        }
    }

    #[test]
    fn mixes_are_a_percentage() {
        for (v, percent) in [("0", 0), ("off", 0), ("on", 33), ("1", 1), ("50%", 50), ("100", 100)] {
            assert_eq!(parse(&format!("mixes = {v}\n"), &mut Vec::new()).mixes, percent, "{v}");
        }
        let mut p = Vec::new();
        assert_eq!((parse("mixes = 101\nmixes = some\n", &mut p).mixes, p.len()), (33, 2));
    }

    #[test]
    fn a_version_can_be_forced() {
        let mut p = Vec::new();
        let c = parse("seasonal = 0\nforce = Rain (summer) ; to look at it\n", &mut p);
        assert_eq!((c.seasonal, c.force.map(|f| f.0.name())), (false, Some("Rain (summer)".into())));
        // Each by the name the log has for it, alone and in a mix.
        for w in Weather::versions() {
            let name = w.name();
            assert_eq!(parse(&format!("force = {name}\n"), &mut p).force, Some((w, None)));
            let other = if w.kind == Kind::Clouds { Kind::Rain } else { Kind::Clouds };
            let (main, with) = parse(&format!("force = {name} 60% + {} 40%\n", other.name()), &mut p).force.unwrap();
            assert_eq!((main, with.map(|p| (p.weather, p.percent))), (w, Some((other.into(), 40))));
        }
        assert!(p.is_empty(), "{p:?}");
    }

    #[test]
    fn there_are_three_tours() {
        let mut p = Vec::new();
        for (v, tour) in [("0", None), ("1", Some(Tour::Rain)), ("Rain", Some(Tour::Rain)), ("New", Some(Tour::New)), ("versions", Some(Tour::Versions)), ("off", None)] {
            assert_eq!(parse(&format!("tour = {v}\n"), &mut p).dev_tour, tour);
        }
        assert!(p.is_empty(), "{p:?}");
        assert_eq!((parse("tour = both\n", &mut p).dev_tour, p.len()), (None, 1));
    }

    #[test]
    fn values_are_read() {
        let mut p = Vec::new();
        let c = parse(
            "[weather]\nvariance = Extreme ; storms\nfair_share=35\nlight_share = 15\nsunny_breaks = Many\nfades = Even\nspell_minutes_max = 72\nlong_spells = Sometimes\nschedule = 0\n[dev]\ndev = 1\nkey_storm = F7\nstorm = rain\nkey_next_weather=0x6B\n",
            &mut p,
        );
        assert!(p.is_empty(), "{p:?}");
        assert_eq!(c.variance, Variance::Extreme);
        assert_eq!((c.fair_share, c.light_share), (35, 15));
        assert_eq!(c.sunny_breaks, SunnyBreaks::Many);
        assert_eq!(c.fades, Fades::Even);
        assert_eq!(c.spell_minutes_max, 72);
        assert_eq!(c.long_spells, LongSpells::Sometimes);
        assert!(!c.schedule);
        assert!(c.dev);
        assert_eq!(c.key_storm, 0x76);
        assert_eq!(c.storm_kind, Kind::Rain);
        assert_eq!(c.key_next, 0x6B);
    }

    #[test]
    fn the_seasons_are_read() {
        use season::{First, Season};
        let mut p = Vec::new();
        let c = parse("seasons = 0\nseason_days = 30 ; a month\nfirst_season = Autumn\nsun_times = off\n", &mut p);
        assert_eq!((c.seasons, c.season_days, c.first_season, c.sun_times), (false, 30, First::Of(Season::Autumn), false));
        assert_eq!(parse("first_season = random\n", &mut p).first_season, First::Random);
        assert!(p.is_empty(), "{p:?}");
        let c = parse("season_days = 3\nseason_days = 400\nfirst_season = rainy\n", &mut p);
        assert_eq!((c, p.len()), (Config::default(), 3), "{p:?}");
    }

    #[test]
    fn each_alert_has_its_switch() {
        let off = "alert_hurricanes = 0\nalert_storms = 0\nalert_heavy_rain = 0\nalert_rain = 0\nalert_light_rain = 0\nalert_heat = 0\nalert_fog = 0\nalert_morning = 0\nalert_moments = 0\nalert_full_moon = 0\nalert_temperature = 0\nalert_rain_ending = 0\nalert_clearing = 0\nalert_long_spells = 0\nalert_tomorrow = 0\nalert_storm_ahead = 0\nalert_forecast_changed = 0\nalert_season = 0\n";
        let on = "alert_look = Card\nalert_heat_from = 29\n";
        let mut p = Vec::new();
        let c = parse(&format!("[alerts]\nalerts = 0\n{off}{on}"), &mut p).alerts;
        let want = Alerts {
            on: false,
            hurricanes: false,
            storms: false,
            heavy_rain: false,
            rain: false,
            light_rain: false,
            heat: false,
            heat_from: 29,
            fog: false,
            morning: false,
            moments: false,
            full_moon: false,
            temperature: false,
            rain_ending: false,
            clearing: false,
            long_spells: false,
            tomorrow: false,
            storm_ahead: false,
            changed: false,
            season: false,
            cards: true,
        };
        assert_eq!((c, p.len()), (want, 0), "{p:?}");
        assert_eq!(parse("alert_heat_from = 88\nalert_look = big\n", &mut p).alerts, Alerts::default());
        assert_eq!(p.len(), 2, "{p:?}");
    }

    #[test]
    fn bad_values_keep_defaults_and_say_so() {
        let mut p = Vec::new();
        let c = parse("variance = wild\nfair_share = 140\nsunny_breaks = 7\nlong_spells = 9\nfades = slow\nfoo = 1\nnonsense\nstorm = sunny\n", &mut p);
        assert_eq!(c.variance, Variance::High);
        assert_eq!(c.fair_share, 25);
        assert_eq!(c.sunny_breaks, SunnyBreaks::Normal);
        assert_eq!(c.long_spells, LongSpells::Rare);
        assert_eq!(c.fades, Fades::Varied);
        assert_eq!(c.storm_kind, Kind::TropicalStorm);
        assert_eq!(p.len(), 8, "{p:?}");
        let mut p = Vec::new();
        let c = parse("spell_minutes_min = 10\nspell_minutes_max = 5\n", &mut p);
        assert_eq!((c.spell_minutes_min, c.spell_minutes_max), (10, 10));
        assert_eq!(p.len(), 1);
        // The lengths every settings file came with up to 1.0.0 are the new ones; any others are kept.
        let old = "spell_minutes_min = 10\nspell_minutes_max = 90\n";
        let spells = |text: &str| Some(parse(text, &mut Vec::new())).map(|c| (c.spell_minutes_min, c.spell_minutes_max));
        assert_eq!([spells(old), spells("")], [Some((20, 180)); 2]);
        assert_eq!([spells(&old.replace("90", "91")), spells(&old.replace("10", "15"))], [Some((10, 91)), Some((15, 90))]);
        // The old setting, in in-game hours.
        let mut p = Vec::new();
        let c = parse("spell_hours_min = 4\nspell_hours_max = 48\n", &mut p);
        assert_eq!((c.spell_minutes_min, c.spell_minutes_max, p.len()), (8, 96, 0));
    }

    #[test]
    fn the_two_shares_never_come_to_more_than_everything() {
        let mut p = Vec::new();
        let c = parse("fair_share = 90\n", &mut p);
        assert_eq!((c.fair_share, c.light_share, p.len()), (90, 10, 1));
        let mut p = Vec::new();
        let c = parse("fair_share = 0\nlight_share = 100\nsunny_breaks = off\n", &mut p);
        assert_eq!((c.fair_share, c.light_share, p.len()), (0, 100, 0));
        assert_eq!(c.sunny_breaks, SunnyBreaks::Off);
    }

    #[test]
    fn key_names() {
        assert_eq!(key_code("PageUp"), Some(0x21));
        assert_eq!(key_code("page_down"), Some(0x22));
        assert_eq!(key_code("NumPad5"), Some(0x65));
        assert_eq!(key_code("F12"), Some(0x7B));
        assert_eq!(key_code("f0"), None);
        assert_eq!(key_code("0x2E"), Some(0x2E));
        assert_eq!(key_code("banana"), None);
    }
}
