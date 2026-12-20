// SPDX-License-Identifier: GPL-3.0-or-later
//! Playtime: the total time the game has run, kept in a small JSON file
//! (`playtime.json`) in the launcher's data folder (`%LOCALAPPDATA%\funk-larp`).
//! It survives a launcher update and a close-on-play exit, so the Play page
//! can show the total.

use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

/// The file in the launcher's data folder.
pub const FILE: &str = "playtime.json";

/// The largest file `load` accepts; anything bigger is damaged (or not ours)
/// and is read as none.
pub const MAX_FILE: u64 = 4096;

/// The tracked playtime.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq)]
#[serde(default)]
pub struct Tracker {
    pub total_seconds: u64,
    pub session_count: u64,
    pub last_played_unix: u64,
}

impl Tracker {
    /// Adds one played session of `seconds`. Zero and negative sessions are
    /// ignored; the total and the count add saturating, and the last-played
    /// stamp becomes now.
    pub fn record_session(&mut self, seconds: i64) {
        self.record_at(seconds, unix_now());
    }

    fn record_at(&mut self, seconds: i64, now: u64) {
        if seconds <= 0 {
            return;
        }
        self.total_seconds = self.total_seconds.saturating_add(seconds as u64);
        self.session_count = self.session_count.saturating_add(1);
        self.last_played_unix = now;
    }
}

fn unix_now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

/// Records a finished session that began at `started`: its wall-clock length
/// (clamped to `i64::MAX` seconds) adds to the total, the session count grows
/// by one and "last played" becomes now. Zero-length sessions are ignored, and
/// a clock that moved backwards records nothing.
pub fn record_session(dir: &Path, started: SystemTime) {
    let Ok(elapsed) = SystemTime::now().duration_since(started) else {
        return;
    };
    let seconds = elapsed.as_secs().min(i64::MAX as u64) as i64;
    if seconds <= 0 {
        return;
    }
    let mut tracker = load(dir);
    tracker.record_session(seconds);
    let _ = save(dir, &tracker);
}

fn path(dir: &Path) -> PathBuf {
    dir.join(FILE)
}

/// Reads the tracker; a missing, damaged or oversized file is a fresh one.
pub fn load(dir: &Path) -> Tracker {
    let file = path(dir);
    let Ok(meta) = std::fs::metadata(&file) else {
        return Tracker::default();
    };
    if !meta.is_file() || meta.len() > MAX_FILE {
        return Tracker::default();
    }
    std::fs::read(&file)
        .ok()
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        .unwrap_or_default()
}

/// Writes the tracker atomically (never half written).
pub fn save(dir: &Path, tracker: &Tracker) -> Result<(), String> {
    let text = serde_json::to_vec(tracker).map_err(|e| e.to_string())?;
    std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    crate::config::write_atomic(&path(dir), &text)
}

/// `total_seconds` as the Play page shows it: `12h 3m`, `5m 12s` or `45s`.
/// The page formats its own copy today; kept as the tested reference.
#[allow(dead_code)]
pub fn format_duration(total_seconds: u64) -> String {
    let h = total_seconds / 3600;
    let m = (total_seconds % 3600) / 60;
    let s = total_seconds % 60;
    match (h, m, s) {
        (0, 0, s) => format!("{s}s"),
        (0, m, s) => format!("{m}m {s}s"),
        (h, m, _) => format!("{h}h {m}m"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::TempDir;

    #[test]
    fn durations_format_as_the_play_page_shows_them() {
        assert_eq!(format_duration(0), "0s");
        assert_eq!(format_duration(45), "45s");
        assert_eq!(format_duration(59), "59s");
        assert_eq!(format_duration(60), "1m 0s");
        assert_eq!(format_duration(312), "5m 12s");
        assert_eq!(format_duration(3599), "59m 59s");
        assert_eq!(format_duration(3600), "1h 0m");
        assert_eq!(format_duration(3661), "1h 1m");
        assert_eq!(format_duration(72_000), "20h 0m");
    }

    #[test]
    fn a_session_adds_seconds_and_count_and_stamps_last_played() {
        let mut t = Tracker::default();
        t.record_at(3600, 100);
        assert_eq!(
            t,
            Tracker {
                total_seconds: 3600,
                session_count: 1,
                last_played_unix: 100,
            }
        );
        t.record_at(61, 200);
        assert_eq!((t.total_seconds, t.session_count, t.last_played_unix), (3661, 2, 200));
    }

    #[test]
    fn zero_and_negative_sessions_are_ignored() {
        let mut t = Tracker::default();
        t.record_at(0, 100);
        t.record_at(-5, 100);
        t.record_at(i64::MIN, 100);
        assert_eq!(t, Tracker::default());
    }

    #[test]
    fn the_total_and_the_count_add_saturating() {
        let mut t = Tracker {
            total_seconds: u64::MAX - 1,
            session_count: 5,
            last_played_unix: 7,
        };
        t.record_at(2, 9);
        assert_eq!(t.total_seconds, u64::MAX, "saturating add");
        assert_eq!(t.session_count, 6);
        assert_eq!(t.last_played_unix, 9);

        let mut c = Tracker {
            total_seconds: 0,
            session_count: u64::MAX,
            last_played_unix: 0,
        };
        c.record_at(1, 5);
        assert_eq!(c.session_count, u64::MAX, "saturating count");
        assert_eq!(c.total_seconds, 1);
        assert_eq!(c.last_played_unix, 5);
    }

    #[test]
    fn record_session_uses_now() {
        let mut t = Tracker::default();
        let before = unix_now();
        t.record_session(60);
        let after = unix_now();
        assert_eq!(t.total_seconds, 60);
        assert_eq!(t.session_count, 1);
        assert!(t.last_played_unix >= before && t.last_played_unix <= after);
    }

    #[test]
    fn record_session_adds_the_elapsed_wall_time_and_persists() {
        let dir = TempDir::new("playtime-record");
        let started = SystemTime::now() - std::time::Duration::from_secs(120);
        record_session(dir.path(), started);
        let t = load(dir.path());
        assert!(t.total_seconds >= 120, "at least the two minutes that passed: {t:?}");
        assert_eq!(t.session_count, 1);
        assert!(t.last_played_unix > 0);

        // A session that has not started yet (clock went backwards) is ignored.
        let before = load(dir.path());
        record_session(dir.path(), SystemTime::now() + std::time::Duration::from_secs(10));
        assert_eq!(load(dir.path()), before);
    }

    #[test]
    fn a_tracker_round_trips_through_the_file() {
        let dir = TempDir::new("playtime");
        assert_eq!(load(dir.path()), Tracker::default());
        let mut t = Tracker::default();
        t.record_at(3661, 123_456);
        save(dir.path(), &t).unwrap();
        assert_eq!(load(dir.path()), t);
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 1, "no temporary file left");
    }

    #[test]
    fn a_missing_damaged_or_odd_file_is_a_fresh_tracker() {
        let dir = TempDir::new("playtime-bad");
        assert_eq!(load(dir.path()), Tracker::default());
        for bad in [
            "{ not json".to_string(),
            r#"{"total_seconds":"x"}"#.to_string(),
            r#"{"total_seconds":-1}"#.to_string(),
            "x".repeat(MAX_FILE as usize + 1),
        ] {
            std::fs::write(dir.path().join(FILE), &bad).unwrap();
            assert_eq!(load(dir.path()), Tracker::default(), "{bad}");
        }
        std::fs::remove_file(dir.path().join(FILE)).unwrap();
        std::fs::create_dir(dir.path().join(FILE)).unwrap();
        assert_eq!(load(dir.path()), Tracker::default(), "a folder in its place");
    }
}
