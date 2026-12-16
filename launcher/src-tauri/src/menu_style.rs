//! The console profile (Series X or Series S), kept in the one place the
//! engine reads it: `console = series-s` / `console = series-x` in
//! `menu_style.ini` beside `settings.ini` (`larp_hle::settings::chosen_console`,
//! which F10 also writes). The launcher used to keep its own copy in
//! `launcher.json`, so the two could disagree; that copy is now only migrated
//! here once, when the file has no `console` line yet.
//!
//! The engine reads the file as plain `key = value` lines (the last line of a
//! key wins, the whole trimmed value counts, no sections and no inline
//! comments), decoded as UTF-16 by its byte order mark, else UTF-8. The writer
//! below changes only the `console` line(s) and keeps every other line, its
//! line ending and a UTF-8 byte order mark, and replaces the file atomically
//! after a backup.

use std::fs;
use std::path::{Path, PathBuf};

pub const FILE: &str = "menu_style.ini";
pub const KEY: &str = "console";

/// `menu_style.ini` beside the given `settings.ini`.
pub fn path(settings: &Path) -> PathBuf {
    settings.with_file_name(FILE)
}

/// The file's text and whether it had a UTF-8 byte order mark, decoded as the
/// engine decodes it.
fn decode(bytes: &[u8]) -> (String, bool) {
    let utf16 = |be: bool| {
        let units: Vec<u16> = bytes[2..]
            .chunks_exact(2)
            .map(|c| if be { u16::from_be_bytes([c[0], c[1]]) } else { u16::from_le_bytes([c[0], c[1]]) })
            .collect();
        String::from_utf16_lossy(&units)
    };
    let text = match bytes {
        [0xFF, 0xFE, ..] => utf16(false),
        [0xFE, 0xFF, ..] => utf16(true),
        _ => String::from_utf8_lossy(bytes).into_owned(),
    };
    match text.strip_prefix('\u{FEFF}') {
        Some(rest) => (rest.to_owned(), bytes.starts_with(&[0xEF, 0xBB, 0xBF])),
        None => (text, false),
    }
}

/// The key of a line as the engine splits it (`menu_values`), if it is one.
fn key_of(line: &str) -> Option<&str> {
    let (k, _) = line.split_once('=')?;
    Some(k.trim())
}

/// The value of the file's last non-empty `console` line, as written; `None`
/// when the file or the line is missing.
pub fn raw_console(settings: &Path) -> Option<String> {
    let bytes = fs::read(path(settings)).ok()?;
    let (text, _) = decode(&bytes);
    text.lines()
        .filter_map(|l| l.split_once('='))
        .filter(|(k, v)| k.trim() == KEY && !v.trim().is_empty())
        .map(|(_, v)| v.trim().to_owned())
        .last()
}

/// A console profile the engine accepts, in the launcher's spelling.
pub fn parse(value: &str) -> Option<&'static str> {
    match value {
        "series-s" => Some("series-s"),
        "series-x" => Some("series-x"),
        _ => None,
    }
}

/// The console the next start uses: the file's choice, else Series X (as
/// the engine does when the line is missing or not one it knows).
pub fn console(settings: &Path) -> Option<&'static str> {
    raw_console(settings).as_deref().and_then(parse)
}

/// `text` with every `console` line set to `value` (or one added at the end),
/// every other line kept byte for byte.
fn with_console(text: &str, value: &str) -> String {
    let eol = if text.contains("\r\n") { "\r\n" } else { "\n" };
    let mut out = String::with_capacity(text.len() + 24);
    let mut found = false;
    for line in text.split_inclusive('\n') {
        let body = line.trim_end_matches(['\r', '\n']);
        if key_of(body) == Some(KEY) {
            found = true;
            out.push_str(&format!("{KEY} = {value}"));
            out.push_str(&line[body.len()..]);
        } else {
            out.push_str(line);
        }
    }
    if !found {
        if !out.is_empty() && !out.ends_with('\n') {
            out.push_str(eol);
        }
        out.push_str(&format!("{KEY} = {value}{eol}"));
    }
    out
}

/// Writes `console` into `menu_style.ini` beside `settings`, backing the old
/// file up into `backups` first. Writes nothing when it already says so.
pub fn write_console(settings: &Path, console: &str, backups: &Path) -> Result<(), String> {
    let value = parse(console).ok_or("Unknown console profile")?;
    let file = path(settings);
    let (text, bom) = match fs::read(&file) {
        Ok(bytes) => decode(&bytes),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => (String::new(), false),
        Err(e) => return Err(format!("Cannot read {}: {e}", file.display())),
    };
    let next = with_console(&text, value);
    if next == text {
        return Ok(());
    }
    crate::config::backup_file(&file, backups)?;
    let mut bytes = Vec::with_capacity(next.len() + 3);
    if bom {
        bytes.extend_from_slice(&[0xEF, 0xBB, 0xBF]);
    }
    bytes.extend_from_slice(next.as_bytes());
    crate::config::write_atomic(&file, &bytes)
}

/// Puts an older launcher's `launcher.json` choice into the file, only when
/// the file has no `console` line at all. Returns whether it wrote.
pub fn migrate(settings: &Path, remembered: Option<&str>, backups: &Path) -> Result<bool, String> {
    let Some(value) = remembered.and_then(parse) else {
        return Ok(false);
    };
    if raw_console(settings).is_some() {
        return Ok(false);
    }
    write_console(settings, value, backups).map(|()| true)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::TempDir;

    #[test]
    fn the_console_line_changes_and_every_other_line_stays() {
        assert_eq!(with_console("", "series-s"), "console = series-s\n");
        assert_eq!(
            with_console("style = new\r\nsee = 20", "series-s"),
            "style = new\r\nsee = 20\r\nconsole = series-s\r\n"
        );
        assert_eq!(
            with_console("; mine\nconsole = series-x\nstyle = new\n", "series-s"),
            "; mine\nconsole = series-s\nstyle = new\n"
        );
        // The engine takes the last line; every console line agrees afterwards.
        assert_eq!(
            with_console("console=series-s\r\nconsole = series-x\r\n", "series-s"),
            "console = series-s\r\nconsole = series-s\r\n"
        );
    }

    #[test]
    fn reads_as_the_engine_does() {
        let dir = TempDir::new("menu-read");
        let settings = dir.path().join("settings.ini");
        assert_eq!(console(&settings), None);
        fs::write(path(&settings), "console = series-s\nconsole = series-x\n").unwrap();
        assert_eq!(console(&settings), Some("series-x"));
        // UTF-16 with a byte order mark, as Notepad's "Unicode" saves it.
        let mut utf16 = vec![0xFF, 0xFE];
        utf16.extend("style = new\r\nconsole = series-s\r\n".encode_utf16().flat_map(u16::to_le_bytes));
        fs::write(path(&settings), utf16).unwrap();
        assert_eq!(console(&settings), Some("series-s"));
        // A value the engine does not know is present but means Series X.
        fs::write(path(&settings), "console = Series S\n").unwrap();
        assert_eq!(raw_console(&settings).as_deref(), Some("Series S"));
        assert_eq!(console(&settings), None);
    }

    #[test]
    fn writes_atomically_with_a_backup_in_a_folder_with_a_leading_space() {
        // `D:\ AceCombat\...`: a folder name that starts with a space.
        let dir = TempDir::new("menu-write");
        let data = dir.path().join(" AceCombat").join("data").join("7952987A");
        fs::create_dir_all(&data).unwrap();
        let settings = data.join("settings.ini");
        let backups = dir.path().join(" AceCombat").join("backups");
        fs::write(path(&settings), "\u{FEFF}style = new\r\nsee = 30\r\n").unwrap();

        write_console(&settings, "series-s", &backups).unwrap();
        assert_eq!(
            fs::read_to_string(path(&settings)).unwrap(),
            "\u{FEFF}style = new\r\nsee = 30\r\nconsole = series-s\r\n"
        );
        assert_eq!(console(&settings), Some("series-s"));
        assert_eq!(fs::read_dir(&backups).unwrap().count(), 1);

        // Unchanged: no write and no second backup.
        write_console(&settings, "series-s", &backups).unwrap();
        assert_eq!(fs::read_dir(&backups).unwrap().count(), 1);
        assert!(write_console(&settings, "series-z", &backups).is_err());
        // No temporary file is left beside it.
        let names: Vec<_> = fs::read_dir(&data).unwrap().flatten().map(|e| e.file_name()).collect();
        assert_eq!(names, [std::ffi::OsString::from(FILE)]);
    }

    #[test]
    fn launcher_json_is_migrated_only_without_a_console_line() {
        let dir = TempDir::new("menu-migrate");
        let settings = dir.path().join("settings.ini");
        let backups = dir.path().join("b");
        assert!(!migrate(&settings, None, &backups).unwrap());
        assert!(!migrate(&settings, Some("bogus"), &backups).unwrap());
        assert!(migrate(&settings, Some("series-s"), &backups).unwrap());
        assert_eq!(console(&settings), Some("series-s"));
        // F10 changed it since: the old launcher.json value never wins.
        fs::write(path(&settings), "console = series-x\n").unwrap();
        assert!(!migrate(&settings, Some("series-s"), &backups).unwrap());
        assert_eq!(console(&settings), Some("series-x"));
        // Even a line the engine does not understand is the user's.
        fs::write(path(&settings), "console = ?\n").unwrap();
        assert!(!migrate(&settings, Some("series-s"), &backups).unwrap());
    }
}
