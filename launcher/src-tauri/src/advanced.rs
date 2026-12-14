//! The engine's own `settings.ini` table (`crates/larp-game/src/settings.rs`,
//! the one the F10 menu is built from), turned into launcher fields. It is
//! compiled in from the engine source, so a setting the engine gains shows up
//! here without a second list to keep in step.

use std::collections::HashMap;
use std::fs;
use std::path::Path;
use std::sync::Mutex;
use std::time::SystemTime;

use crate::config::{Field, FileKind};

#[allow(dead_code, clippy::all)]
#[path = "../../../crates/larp-game/src/settings.rs"]
mod engine;

/// The group of the engine's settings the launcher has no dedicated control for.
pub const GROUP_ENGINE: u8 = 5;
/// The group of the settings the engine marks as not yet tested.
pub const GROUP_UNTESTED: u8 = 6;

fn leak<T: ?Sized>(value: Box<T>) -> &'static T {
    Box::leak(value)
}

fn when_text(when: engine::When) -> &'static str {
    match when {
        engine::When::Now => "Live in F10",
        engine::When::Reset => "Live in F10 (frame reset)",
        engine::When::Start(_) => "Restart",
    }
}

/// Fields for every engine setting whose key is not in `taken`.
pub fn engine_fields(taken: &[&str]) -> Vec<Field> {
    engine::SETTINGS
        .iter()
        .filter(|s| !taken.contains(&s.key))
        .map(|s| {
            let mut values: Vec<&'static str> = vec!["default"];
            values.extend(s.choices.iter().map(|c| c.text));
            let mut note = s.about.to_owned();
            if let engine::When::Start(why) = s.when {
                note.push_str(&format!(" (Applies at start: {why}.)"));
            }
            if let Some(env) = s.env {
                note.push_str(&format!(" Overridden by {env} when that is set."));
            }
            let hint = match s.target.layer_default() {
                Some(d) => format!("Default: {d}"),
                None => "Default: the game's own".to_owned(),
            };
            Field {
                key: s.key,
                group: match s.page {
                    engine::Page::Picture => GROUP_ENGINE,
                    engine::Page::Untested => GROUP_UNTESTED,
                },
                name: s.label,
                note: leak(note.into_boxed_str()),
                hint: leak(hint.into_boxed_str()),
                values: leak(values.into_boxed_slice()),
                default: "default",
                file: FileKind::Settings,
                section: Some(match s.page {
                    engine::Page::Picture => "picture",
                    engine::Page::Untested => "untested",
                }),
                when: when_text(s.when),
                free: false,
            }
        })
        .collect()
}

/// The choice text an existing `settings.ini` value stands for, by name in any
/// case or by the number the engine stores (a file written by an older build).
pub fn normalize(key: &str, raw: &str) -> Option<&'static str> {
    let setting = engine::SETTINGS.iter().find(|s| s.key == key)?;
    let raw = raw.trim();
    if let Some(i) = setting.choice_named(raw) {
        return Some(setting.choices[i].text);
    }
    let number = raw.parse::<f64>().ok()?;
    setting.choice_of(number).map(|i| setting.choices[i].text)
}

#[cfg(test)]
/// The key a renamed engine option is read under today.
fn current_key(key: &str) -> &str {
    engine::renamed_key(key).unwrap_or(key)
}

/// Whether `larp.exe` knows a `settings.ini` key: its table is compiled into
/// the binary, so the key's name is in the file. Answers are remembered until
/// the file changes. `None` when the file cannot be read.
pub fn exe_knows_key(exe: &Path, key: &str) -> Option<bool> {
    type Known = (String, SystemTime, u64, HashMap<String, bool>);
    static CACHE: Mutex<Option<Known>> = Mutex::new(None);
    let meta = fs::metadata(exe).ok()?;
    let (name, when, len) = (exe.display().to_string(), meta.modified().ok()?, meta.len());
    let mut cache = CACHE.lock().ok()?;
    if let Some((n, t, l, answers)) = cache.as_ref()
        && *n == name
        && *t == when
        && *l == len
        && let Some(known) = answers.get(key)
    {
        return Some(*known);
    }
    let bytes = fs::read(exe).ok()?;
    let needle = key.as_bytes();
    let known = bytes.windows(needle.len()).any(|w| w == needle);
    match cache.as_mut() {
        Some((n, t, l, answers)) if *n == name && *t == when && *l == len => {
            answers.insert(key.to_owned(), known);
        }
        _ => *cache = Some((name, when, len, HashMap::from([(key.to_owned(), known)]))),
    }
    Some(known)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_engine_setting_not_taken_becomes_a_field() {
        let fields = engine_fields(&[]);
        assert_eq!(fields.len(), engine::SETTINGS.len());
        assert!(fields.iter().any(|f| f.group == GROUP_UNTESTED));
        assert!(fields.iter().any(|f| f.group == GROUP_ENGINE));
        assert!(fields.iter().all(|f| f.values[0] == "default"));
        let fewer = engine_fields(&["upscaler", "reflex"]);
        assert_eq!(fewer.len(), fields.len() - 2);
    }

    #[test]
    fn old_names_and_numbers_read_as_the_menu_shows_them() {
        assert_eq!(normalize("texture_detail", "1 LEVEL DOWN"), Some("1 level down"));
        assert_eq!(normalize("texture_detail", "1"), Some("1 level down"));
        assert_eq!(normalize("rt_local_shadows", "ultra"), Some("full"));
        assert_eq!(normalize("no_such_key", "1"), None);
        assert_eq!(current_key("lod_scale"), "object_detail_distance");
    }

    #[test]
    fn finds_a_key_in_a_binary_and_remembers_it() {
        let dir = crate::testutil::TempDir::new("exe-key");
        let exe = dir.path().join("larp.exe");
        fs::write(&exe, b"MZ....frame_warp....").unwrap();
        assert_eq!(exe_knows_key(&exe, "frame_warp"), Some(true));
        assert_eq!(exe_knows_key(&exe, "nope_key"), Some(false));
        assert_eq!(exe_knows_key(&exe, "frame_warp"), Some(true));
        assert_eq!(exe_knows_key(&dir.path().join("gone.exe"), "x"), None);
    }
}
