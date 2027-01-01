//! The settings that the player changes on the phone (`crate::app`), and how they go back into the
//! settings file: only what was changed, with every note and every other line as it is.

use std::io;
use std::path::Path;

use crate::config::{self, Config, DEFAULT_INI};

/// One that can be changed on the phone.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Setting {
    Seasons,
    SeasonDays,
    FirstSeason,
    SunTimes,
    FairShare,
    LightShare,
    SunnyBreaks,
    LongSpells,
    Hurricanes,
    Variance,
    Mixes,
    Fades,
    Seasonal,
    Sleep,
    /// Any alerts at all, and how they look.
    Alerts,
    Look,
    /// One kind of them each.
    TellHurricanes,
    TellStorms,
    TellHeavyRain,
    TellRain,
    TellLightRain,
    TellHeat,
    HeatFrom,
    TellFog,
    TellMorning,
    TellMoments,
    TellFullMoon,
    TellClearing,
    TellRainEnding,
    TellTemperature,
    TellLongSpells,
    TellTomorrow,
    TellStormAhead,
    TellChanged,
    TellSeason,
}

/// What a press goes through where any percentage can be had: 33 is what the file comes with.
const MIXES: [u64; 7] = [0, 10, 20, 33, 50, 75, 100];
/// The same for the length of a season (in-game days).
const SEASON_DAYS: [u32; 8] = [4, 7, 10, 14, 21, 28, 60, 120];
const SHARES: usize = 5;
/// The same for the heat (degrees Celsius).
const HEATS: std::ops::RangeInclusive<i32> = 20..=42;

impl Setting {
    /// Those of the weather and those of the alerts, in the order the phone has them.
    pub const WEATHER: [Setting; 14] = [
        Setting::Seasons,
        Setting::SeasonDays,
        Setting::FirstSeason,
        Setting::SunTimes,
        Setting::FairShare,
        Setting::LightShare,
        Setting::SunnyBreaks,
        Setting::LongSpells,
        Setting::Hurricanes,
        Setting::Variance,
        Setting::Mixes,
        Setting::Fades,
        Setting::Seasonal,
        Setting::Sleep,
    ];
    pub const ALERTS: [Setting; 21] = [
        Setting::Alerts,
        Setting::Look,
        Setting::TellHurricanes,
        Setting::TellStorms,
        Setting::TellHeavyRain,
        Setting::TellRain,
        Setting::TellLightRain,
        Setting::TellFog,
        Setting::TellHeat,
        Setting::HeatFrom,
        Setting::TellMoments,
        Setting::TellFullMoon,
        Setting::TellClearing,
        Setting::TellRainEnding,
        Setting::TellMorning,
        Setting::TellTomorrow,
        Setting::TellStormAhead,
        Setting::TellChanged,
        Setting::TellSeason,
        Setting::TellLongSpells,
        Setting::TellTemperature,
    ];

    pub fn all() -> impl Iterator<Item = Setting> {
        Setting::WEATHER.into_iter().chain(Setting::ALERTS)
    }

    /// What the file calls it.
    pub const fn key(self) -> &'static str {
        match self {
            Setting::Seasons => "seasons",
            Setting::SeasonDays => "season_days",
            Setting::FirstSeason => "first_season",
            Setting::SunTimes => "sun_times",
            Setting::FairShare => "fair_share",
            Setting::LightShare => "light_share",
            Setting::SunnyBreaks => "sunny_breaks",
            Setting::LongSpells => "long_spells",
            Setting::Hurricanes => "hurricanes",
            Setting::Variance => "variance",
            Setting::Mixes => "mixes",
            Setting::Fades => "fades",
            Setting::Seasonal => "seasonal",
            Setting::Sleep => "sleep",
            Setting::Alerts => "alerts",
            Setting::Look => "alert_look",
            Setting::TellHurricanes => "alert_hurricanes",
            Setting::TellStorms => "alert_storms",
            Setting::TellHeavyRain => "alert_heavy_rain",
            Setting::TellRain => "alert_rain",
            Setting::TellLightRain => "alert_light_rain",
            Setting::TellHeat => "alert_heat",
            Setting::HeatFrom => "alert_heat_from",
            Setting::TellFog => "alert_fog",
            Setting::TellMorning => "alert_morning",
            Setting::TellMoments => "alert_moments",
            Setting::TellFullMoon => "alert_full_moon",
            Setting::TellClearing => "alert_clearing",
            Setting::TellRainEnding => "alert_rain_ending",
            Setting::TellTemperature => "alert_temperature",
            Setting::TellLongSpells => "alert_long_spells",
            Setting::TellTomorrow => "alert_tomorrow",
            Setting::TellStormAhead => "alert_storm_ahead",
            Setting::TellChanged => "alert_forecast_changed",
            Setting::TellSeason => "alert_season",
        }
    }

    /// Whether it is on, if it is a switch.
    pub const fn switch(self, c: &Config) -> Option<bool> {
        let a = &c.alerts;
        Some(match self {
            Setting::Hurricanes => c.hurricanes,
            Setting::Seasons => c.seasons,
            Setting::SunTimes => c.sun_times,
            Setting::Seasonal => c.seasonal,
            Setting::Sleep => c.sleep,
            Setting::Alerts => a.on,
            Setting::TellHurricanes => a.hurricanes,
            Setting::TellStorms => a.storms,
            Setting::TellHeavyRain => a.heavy_rain,
            Setting::TellRain => a.rain,
            Setting::TellLightRain => a.light_rain,
            Setting::TellHeat => a.heat,
            Setting::TellFog => a.fog,
            Setting::TellMorning => a.morning,
            Setting::TellMoments => a.moments,
            Setting::TellFullMoon => a.full_moon,
            Setting::TellClearing => a.clearing,
            Setting::TellRainEnding => a.rain_ending,
            Setting::TellTemperature => a.temperature,
            Setting::TellLongSpells => a.long_spells,
            Setting::TellTomorrow => a.tomorrow,
            Setting::TellStormAhead => a.storm_ahead,
            Setting::TellChanged => a.changed,
            Setting::TellSeason => a.season,
            _ => return None,
        })
    }

    /// Its value as the file has it.
    pub fn value(self, c: &Config) -> String {
        if let Some(on) = self.switch(c) {
            return (on as u8).to_string();
        }
        match self {
            Setting::FairShare => c.fair_share.to_string(),
            Setting::LightShare => c.light_share.to_string(),
            Setting::SunnyBreaks => c.sunny_breaks.name().into(),
            Setting::LongSpells => c.long_spells.name().into(),
            Setting::Variance => c.variance.name().into(),
            Setting::SeasonDays => c.season_days.to_string(),
            Setting::FirstSeason => c.first_season.name().into(),
            Setting::Mixes => c.mixes.to_string(),
            Setting::Fades => c.fades.name().into(),
            Setting::HeatFrom => c.alerts.heat_from.to_string(),
            _ => if c.alerts.cards { "card" } else { "phone" }.into(),
        }
    }

    /// The values the player chooses from, in order.
    pub fn choices(self, c: &Config) -> Vec<String> {
        let words = |all: &[&str]| all.iter().map(|v| v.to_string()).collect();
        // (Both together come to no more than all of the time.)
        let shares = |other: u64| (0..=100 - other.min(100)).step_by(SHARES).map(|v| v.to_string()).collect();
        match self {
            Setting::FairShare => shares(c.light_share),
            Setting::LightShare => shares(c.fair_share),
            Setting::SunnyBreaks => words(&["off", "few", "normal", "many"]),
            Setting::LongSpells => words(&["off", "rare", "sometimes"]),
            Setting::Variance => words(&["low", "medium", "high", "extreme"]),
            Setting::SeasonDays => SEASON_DAYS.map(|v| v.to_string()).into(),
            Setting::FirstSeason => words(&["chapter", "winter", "spring", "summer", "autumn", "random"]),
            Setting::Mixes => MIXES.map(|v| v.to_string()).into(),
            Setting::Fades => words(&["even", "varied"]),
            Setting::HeatFrom => HEATS.map(|v| v.to_string()).collect(),
            Setting::Look => words(&["phone", "card"]),
            _ => words(&["0", "1"]),
        }
    }

    /// The value before the one it has (`by` = -1) or after it (1). `None` at the end, but for `round`,
    /// which goes on from there at the other one.
    pub fn next(self, c: &Config, by: isize, round: bool) -> Option<String> {
        let (now, all) = (self.value(c), self.choices(c));
        let to = match all.iter().position(|v| *v == now) {
            Some(at) => at.checked_add_signed(by),
            // The file has a number between two of them, or beyond.
            None => {
                let is = |i: &usize| all[*i].parse::<i64>().ok().zip(now.parse::<i64>().ok());
                let mut at = 0..all.len();
                if by > 0 { at.find(|i| is(i).is_some_and(|(v, now)| v > now)) } else { at.rfind(|i| is(i).is_some_and(|(v, now)| v < now)) }
            }
        };
        let other_end = || if by > 0 { all.first() } else { all.last() };
        to.and_then(|i| all.get(i)).or_else(|| if round { other_end() } else { None }).cloned()
    }

    /// Goes on to that value. Whether there was one.
    pub fn change(self, c: &mut Config, by: isize, round: bool) -> bool {
        self.next(c, by, round).is_some_and(|v| config::set(c, self.key(), &v) == Some(true))
    }
}

/// What the file needs to have changed for `new` instead of `old`: the keys and their values.
pub fn differences(old: &Config, new: &Config) -> Vec<(&'static str, String)> {
    let shares = (old.fair_share, old.light_share) != (new.fair_share, new.light_share);
    // (The file may have the two shares coming to too much: then both are put right.)
    let changed = |s: &Setting| s.value(old) != s.value(new) || shares && matches!(s, Setting::FairShare | Setting::LightShare);
    Setting::all().filter(changed).map(|s| (s.key(), s.value(new))).collect()
}

/// Puts `changes` into the settings file at `path`.
pub fn save(path: &Path, changes: &[(&str, String)]) -> io::Result<()> {
    let old = match std::fs::read(path) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => DEFAULT_INI.into(),
        read => read?,
    };
    // (Notes in another encoding stay as they are too: byte by byte. What the mod writes is ASCII.)
    let new = match String::from_utf8(old) {
        Ok(text) => with(&text, changes).into_bytes(),
        Err(e) => with(&e.as_bytes().iter().map(|&b| b as char).collect::<String>(), changes).chars().map(|c| c as u8).collect(),
    };
    // In one go: there is never half a file.
    let tmp = path.with_added_extension("tmp");
    std::fs::write(&tmp, new)?;
    std::fs::rename(&tmp, path).inspect_err(|_| drop(std::fs::remove_file(&tmp)))
}

/// `file` with these settings changed.
pub fn with(file: &str, changes: &[(&str, String)]) -> String {
    let eol = if file.contains("\r\n") { "\r\n" } else { "\n" };
    let mut lines: Vec<String> = file.split_inclusive('\n').map(String::from).collect();
    for (key, value) in changes {
        // The last one counts.
        if let Some(at) = lines.iter().rposition(|l| key_of(l).as_deref() == Some(*key)) {
            lines[at] = with_value(&lines[at], value);
        } else {
            add(&mut lines, key, value, eol);
        }
    }
    lines.concat()
}

/// The setting that a line is for.
fn key_of(line: &str) -> Option<String> {
    let line = line.trim().trim_start_matches('\u{feff}').trim_start_matches("\u{ef}\u{bb}\u{bf}");
    let is_note = line.starts_with([';', '#', '[']);
    line.split_once('=').filter(|_| !is_note).map(|(key, _)| key.trim().to_ascii_lowercase())
}

/// The section that a line begins.
fn section_of(line: &str) -> Option<String> {
    let name = line.trim().strip_prefix('[')?.split(']').next()?;
    Some(name.trim().to_ascii_lowercase())
}

/// A setting's line with another value, and the note after it, if it has one.
fn with_value(line: &str, value: &str) -> String {
    let (key, rest) = line.split_once('=').unwrap_or((line, ""));
    let (old, note) = rest.split_at(rest.find(';').unwrap_or(rest.trim_end_matches(['\r', '\n']).len()));
    let (before, after) = match old.trim() {
        "" => (" ", if note.starts_with(';') { " " } else { "" }),
        was => old.split_once(was).unwrap_or_default(),
    };
    format!("{key}={before}{value}{after}{note}")
}

/// Adds a setting that an older file doesn't have, with its notes, at the end of its section. A section
/// that isn't there comes whole.
fn add(lines: &mut Vec<String>, key: &str, value: &str, eol: &str) {
    let ours: Vec<&str> = DEFAULT_INI.lines().collect();
    let Some(at) = ours.iter().position(|l| key_of(l).as_deref() == Some(key)) else { return };
    let head = ours[..at].iter().rposition(|l| section_of(l).is_some()).unwrap_or(0);
    let section = section_of(ours[head]);
    if let Some(last) = lines.last_mut().filter(|l| !l.ends_with('\n')) {
        last.push_str(eol);
    }
    let line = |l: &str| format!("{l}{eol}");
    let end = |from: usize, lines: &[String]| lines[from..].iter().position(|l| section_of(l).is_some()).map_or(lines.len(), |n| from + n);
    let notes = ours[..at].iter().rposition(|l| !l.starts_with(';')).map_or(0, |i| i + 1);
    let new = [&[""][..], &ours[notes..at]].concat().into_iter().map(line).chain([line(&format!("{key} = {value}"))]);
    if let Some(theirs) = lines.iter().position(|l| section_of(l).is_some() && section_of(l) == section) {
        let mut to = end(theirs + 1, lines);
        while lines[to - 1].trim().is_empty() {
            to -= 1;
        }
        lines.splice(to..to, new);
        return;
    }
    let whole = &ours[head..ours[head + 1..].iter().position(|l| section_of(l).is_some()).map_or(ours.len(), |n| head + 1 + n)];
    let has = |l: &str| key_of(l).is_some_and(|key| lines.iter().any(|l| key_of(l).as_ref() == Some(&key)));
    if whole.iter().any(|l| has(l)) {
        // (The file has some of them, without the section: a second one of those would count instead.)
        lines.extend(new);
        return;
    }
    let of_key = |l: &&str| if key_of(l).as_deref() == Some(key) { with_value(l, value) } else { l.to_string() };
    let whole: Vec<String> = whole.iter().map(of_key).collect();
    let used = whole.iter().rposition(|l| !l.trim().is_empty()).map_or(0, |i| i + 1);
    lines.push(eol.into());
    lines.extend(whole[..used].iter().map(|l| line(l)));
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(text: &str) -> Config {
        let mut problems = Vec::new();
        let c = config::parse(text, &mut problems);
        assert!(problems.is_empty(), "{problems:?}");
        c
    }

    fn one(key: &'static str, value: &str) -> Vec<(&'static str, String)> {
        vec![(key, value.into())]
    }

    #[test]
    fn every_setting_takes_all_of_its_values_and_the_file_has_them() {
        for s in Setting::all() {
            let mut c = Config::default();
            assert!(DEFAULT_INI.contains(&format!("\n{} = {}\n", s.key(), s.value(&c))), "{s:?}");
            let all = s.choices(&c);
            assert!(all.len() > 1 && all.contains(&s.value(&c)), "{s:?}: {all:?}");
            assert_eq!(s.switch(&c).is_some(), all == ["0", "1"], "{s:?}");
            // To the left as far as it goes, then to the right through all of them, and round.
            while s.change(&mut c, -1, false) {}
            let mut seen = vec![s.value(&c)];
            while s.change(&mut c, 1, false) {
                seen.push(s.value(&c));
                let file = with(DEFAULT_INI, &differences(&Config::default(), &c));
                assert_eq!(read(&file), c, "{s:?}");
                assert_eq!(file.lines().count(), DEFAULT_INI.lines().count());
            }
            assert_eq!(seen, all, "{s:?}");
            assert!(s.change(&mut c, 1, true) && s.value(&c) == all[0], "{s:?}");
        }
        let mut keys: Vec<_> = Setting::all().map(Setting::key).collect();
        keys.sort();
        keys.dedup();
        assert_eq!(keys.len(), 35);
    }

    #[test]
    fn a_number_of_the_players_own_goes_on_to_the_next_one() {
        let c = Config { mixes: 40, fair_share: 62, light_share: 20, ..Config::default() };
        let to = |s: Setting, by| s.next(&c, by, false);
        assert_eq!([to(Setting::Mixes, 1), to(Setting::Mixes, -1)], [Some("50".into()), Some("33".into())]);
        assert_eq!([to(Setting::FairShare, 1), to(Setting::FairShare, -1)], [Some("65".into()), Some("60".into())]);
        // No more than what the other one leaves.
        assert_eq!(Setting::LightShare.choices(&c).last().unwrap(), "35");
        let c = Config { fair_share: 98, light_share: 2, ..c };
        assert_eq!([Setting::LightShare.next(&c, 1, false), Setting::LightShare.next(&c, -1, false)], [None, Some("0".into())]);
        let mut hot = Config::default();
        hot.alerts.heat_from = 47;
        assert_eq!([Setting::HeatFrom.next(&hot, 1, false), Setting::HeatFrom.next(&hot, 1, true)], [None, Some("20".into())]);
        assert_eq!(Setting::HeatFrom.next(&hot, -1, false), Some("42".into()));
    }

    #[test]
    fn everything_else_in_the_file_stays() {
        let file = "\u{feff}; mine: caff\u{e8}\r\n[Weather]\r\n  Mixes=40;half\r\nmixes  =  10  ; or so\r\n\r\nfoo = 1\r\n; mixes = 7\r\nhurricanes =\r\nfades = ; which?\r\nseasonal = 1";
        let new = with(file, &[("mixes", "50".into()), ("hurricanes", "0".into()), ("fades", "even".into()), ("seasonal", "0".into())]);
        assert_eq!(
            new,
            "\u{feff}; mine: caff\u{e8}\r\n[Weather]\r\n  Mixes=40;half\r\nmixes  =  50  ; or so\r\n\r\nfoo = 1\r\n; mixes = 7\r\nhurricanes = 0\r\nfades = even ; which?\r\nseasonal = 0"
        );
        assert_eq!(with(file, &[]), file);
        // The first line of a file from Windows' Notepad.
        assert_eq!(with("\u{feff}mixes = 40\r\n", &one("mixes", "0")), "\u{feff}mixes = 0\r\n");
    }

    #[test]
    fn what_an_older_file_lacks_is_added_where_it_belongs() {
        let old = "; mine\n[weather]\nfair_share = 30\nvariance = low\n\n\n[dev]\ndev = 0\n";
        let new = with(old, &one("sunny_breaks", "many"));
        let notes = "; Sunny and clear skies in changeable spells, 8 to 16 minutes at a time: off, few, normal or many.\n; Storm systems never have any.\n";
        assert_eq!(new, format!("; mine\n[weather]\nfair_share = 30\nvariance = low\n\n{notes}sunny_breaks = many\n\n\n[dev]\ndev = 0\n"));
        // A whole section, and another of its settings once it is there.
        let new = with(old.trim_end(), &[("alert_rain", "0".into()), ("alert_look", "card".into())]);
        assert!(new.starts_with(old) && new.contains("\n\n[alerts]\n; Alerts of the weather to come") && new.ends_with("\nalert_look = card\n"), "{new}");
        let c = read(&new);
        assert_eq!((c.fair_share, c.alerts), (30, config::Alerts { rain: false, cards: true, ..config::Alerts::default() }));
        // Settings of the section without it: those stay the only ones.
        let new = with("alert_fog = 0\r\n", &one("alert_rain", "0"));
        assert!(new.starts_with("alert_fog = 0\r\n\r\n") && new.ends_with("alert_rain = 0\r\n") && new.matches("alert_fog").count() == 1, "{new}");
        assert!(!read(&new).alerts.fog);
        // Nothing at all.
        assert_eq!(read(&with("", &one("mixes", "0"))).mixes, 0);
    }

    #[test]
    fn the_file_is_written_in_place() {
        let folder = std::env::temp_dir().join(format!("weather-settings-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let path = folder.join("WeatherEvolved.ini");
        // Missing: with the defaults.
        save(&path, &one("mixes", "0")).unwrap();
        assert_eq!(std::fs::read_to_string(&path).unwrap(), DEFAULT_INI.replace("\nmixes = 33\n", "\nmixes = 0\n"));
        // Notes that aren't UTF-8.
        std::fs::write(&path, b"; pi\xf9 pioggia\r\nmixes = 10\r\n").unwrap();
        save(&path, &one("mixes", "20")).unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), b"; pi\xf9 pioggia\r\nmixes = 20\r\n");
        assert_eq!(std::fs::read_dir(&folder).unwrap().count(), 1);
        std::fs::remove_dir_all(&folder).unwrap();
        assert!(save(&path, &one("mixes", "20")).is_err());
        assert!(DEFAULT_INI.is_ascii());
    }

    #[test]
    fn only_what_changed_is_written() {
        let (old, mut new) = (Config::default(), Config::default());
        assert_eq!(differences(&old, &new), []);
        new.alerts.rain = false;
        new.light_share = 30;
        assert_eq!(differences(&old, &new), [("fair_share", "25".into()), ("light_share", "30".into()), ("alert_rain", "0".into())]);
    }
}
