//! What the launcher does with files and asks Windows for: the lines of settings.ini, bindings.ini and env.ini, the
//! documented switches, the player's own presets, this PC, the saves' copies, the caches, the logs in one zip, and the
//! runs. Everything here works on the package's and the player's own files and touches nothing else; no network.
//!
//! The launcher's own state (keys in presets, copies of the saves, the preset in use, what the program was made from) is
//! `launcher-data\state.ini`; the runs, their logs and the copies of the saves are under `launcher-data\` too. Each file of
//! somebody else is copied to `<file>.before-launcher` once, before the launcher first writes it.
//!
//! (Fidelity-Enhance's `more.rs`, from bandaid-enhance's; its keys are F10's here, and NVIDIA's shader heap is in `heap.rs`.)

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};

// ---- small file helpers ----------------------------------------------------------------------------------------

/// A string kept for the program's life (env.ini's names, which rows have as `&'static str`), once each.
pub fn intern(s: &str) -> &'static str {
    static SET: OnceLock<Mutex<HashSet<&'static str>>> = OnceLock::new();
    let mut set = SET.get_or_init(Default::default).lock().unwrap_or_else(|e| e.into_inner());
    if let Some(&k) = set.get(s) {
        return k;
    }
    let k: &'static str = Box::leak(s.to_owned().into_boxed_str());
    set.insert(k);
    k
}

/// The file's text without a byte-order mark, its line ends (CRLF or LF) and whether it had a mark of UTF-8. (A text of
/// UTF-16, as Windows' notepad once saved it, is read as well, and written in UTF-8 with its mark.)
pub fn read_text(path: &Path) -> Option<(String, &'static str, bool)> {
    let bytes = std::fs::read(path).ok()?;
    let wide = |from: fn([u8; 2]) -> u16| String::from_utf16_lossy(&bytes[2..].chunks_exact(2).map(|c| from([c[0], c[1]])).collect::<Vec<_>>());
    let (text, bom) = match &bytes[..] {
        [0xEF, 0xBB, 0xBF, rest @ ..] => (String::from_utf8_lossy(rest).into_owned(), true),
        [0xFF, 0xFE, ..] => (wide(u16::from_le_bytes), true),
        [0xFE, 0xFF, ..] => (wide(u16::from_be_bytes), true),
        all => (String::from_utf8_lossy(all).into_owned(), false),
    };
    let end = if text.contains("\r\n") { "\r\n" } else { "\n" };
    Some((text, end, bom))
}

/// The file is all of this, or as it was.
pub fn replace(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let mut new = path.as_os_str().to_owned();
    new.push(".new");
    let new = PathBuf::from(new);
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    std::fs::write(&new, bytes)?;
    std::fs::rename(&new, path).inspect_err(|_| {
        let _ = std::fs::remove_file(&new);
    })
}

/// `path` copied to `<path>.before-launcher`, once (never overwritten).
pub fn backup_once(path: &Path) {
    let mut name = path.as_os_str().to_owned();
    name.push(".before-launcher");
    let to = PathBuf::from(name);
    if path.is_file() && !to.exists() {
        let _ = std::fs::copy(path, &to);
    }
}

/// Writes `lines` with the file's own line end and byte-order mark.
fn write_lines(path: &Path, lines: &[String], end: &str, bom: bool) -> std::io::Result<()> {
    backup_once(path);
    let mut out = if bom { "\u{FEFF}".to_owned() } else { String::new() };
    for l in lines {
        out.push_str(l);
        out.push_str(end);
    }
    replace(path, out.as_bytes())
}

/// `key = value` lines of a file: set `key` (the first such line, else appended) or take every one away (`None`).
/// Comments and other lines stay.
pub fn set_line(path: &Path, key: &str, value: Option<&str>) -> std::io::Result<()> {
    let (text, end, bom) = match read_text(path) {
        Some(text) => text,
        // (Somebody holds it: what is in it would be lost.)
        None if path.exists() => return Err(std::io::Error::other("it cannot be read")),
        None => (String::new(), "\r\n", false),
    };
    let mut lines: Vec<String> = text.lines().map(str::to_owned).collect();
    let is_key = |l: &str| {
        let t = l.trim_start();
        !t.starts_with([';', '#']) && t.split_once('=').is_some_and(|(k, _)| k.trim().eq_ignore_ascii_case(key))
    };
    match value {
        Some(v) => {
            let new = format!("{key} = {v}");
            match lines.iter().position(|l| is_key(l)) {
                Some(i) => {
                    lines[i] = new;
                    // (only the first: a later one of the same name would win)
                    let mut n = 0;
                    lines.retain(|l| {
                        n += 1;
                        n - 1 <= i || !is_key(l)
                    });
                }
                None => lines.push(new),
            }
        }
        None if !lines.iter().any(|l| is_key(l)) => return Ok(()),
        None => lines.retain(|l| !is_key(l)),
    }
    write_lines(path, &lines, end, bom)
}

/// Every `key = value` line of a file (comments and blank lines left out), in order.
pub fn pairs(path: &Path) -> Vec<(String, String)> {
    let Some((text, _, _)) = read_text(path) else { return Vec::new() };
    text.lines()
        .filter_map(|l| {
            let t = l.trim();
            if t.is_empty() || t.starts_with([';', '#']) {
                return None;
            }
            let (k, v) = t.split_once('=')?;
            let v = v.split([';', '#']).next().unwrap_or("").trim();
            Some((k.trim().to_owned(), v.to_owned()))
        })
        .collect()
}

/// The same with all that is behind the `=`: only a whole line can be a comment.
pub fn whole_pairs(path: &Path) -> Vec<(String, String)> {
    let Some((text, _, _)) = read_text(path) else { return Vec::new() };
    let lines = text.lines().map(str::trim).filter(|line| !line.starts_with([';', '#']));
    lines.filter_map(|line| line.split_once('=')).map(|(key, value)| (key.trim().to_owned(), value.trim().to_owned())).collect()
}

/// The lines of bindings.ini, where only a `#` begins a comment.
pub fn key_lines(path: &Path) -> Vec<(String, String)> {
    let Some((text, _, _)) = read_text(path) else { return Vec::new() };
    text.lines().filter_map(|line| line.split('#').next()?.split_once('=')).map(|(key, value)| (key.trim().to_owned(), value.trim().to_owned())).collect()
}

/// The value of the last such line of a file.
pub fn value_in(path: &Path, key: &str) -> Option<String> {
    pairs(path).into_iter().rfind(|(k, _)| k.eq_ignore_ascii_case(key)).map(|(_, v)| v)
}

/// Year, month, day, hour, minute and second (local time) of a time since 1970 in seconds.
fn civil(secs: u64) -> [i64; 6] {
    let local = secs as i64 + local_offset_secs();
    let tod = local.rem_euclid(86_400);
    // Civil from days (Howard Hinnant's algorithm).
    let z = local.div_euclid(86_400) + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    [y, m, d, tod / 3600, (tod % 3600) / 60, tod % 60]
}

/// "17 Dec 2026 21:04" (local time) of a time since 1970 in seconds.
pub fn when_text(secs: u64) -> String {
    let [y, m, d, h, min, _] = civil(secs);
    const MONTHS: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
    format!("{d} {} {y} {h:02}:{min:02}", MONTHS[(m - 1) as usize])
}

/// The same as part of a file's name: "2026-12-17-2104".
pub fn stamp(secs: u64) -> String {
    let [y, m, d, h, min, _] = civil(secs);
    format!("{y}-{m:02}-{d:02}-{h:02}{min:02}")
}

fn local_offset_secs() -> i64 {
    #[cfg(windows)]
    {
        use windows::Win32::System::Time::{GetTimeZoneInformation, TIME_ZONE_INFORMATION};
        let mut tz = TIME_ZONE_INFORMATION::default();
        // SAFETY: a plain query into a struct of its size.
        let kind = unsafe { GetTimeZoneInformation(&mut tz) };
        let bias = tz.Bias + if kind == 2 { tz.DaylightBias } else { tz.StandardBias };
        -(i64::from(bias)) * 60
    }
    #[cfg(not(windows))]
    {
        0
    }
}

pub fn now_secs() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs())
}

/// "1 h 05 min" / "12 min" / "40 s".
pub fn duration_text(secs: u64) -> String {
    if secs >= 3600 {
        format!("{} h {:02} min", secs / 3600, (secs % 3600) / 60)
    } else if secs >= 60 {
        format!("{} min", secs / 60)
    } else {
        format!("{secs} s")
    }
}

/// How large a file is and when it was written, to see that it is another one.
pub fn mark_of(path: &Path) -> Option<String> {
    let about = std::fs::metadata(path).ok()?;
    let when = about.modified().ok()?.duration_since(std::time::UNIX_EPOCH).ok()?.as_secs();
    Some(format!("{}@{when}", about.len()))
}

/// Whether a file has these bytes somewhere.
pub fn says(path: &Path, what: &[u8]) -> bool {
    std::fs::read(path).is_ok_and(|bytes| bytes.windows(what.len()).any(|some| some[0] == what[0] && some == what))
}

/// Whether the game has this file open: then nobody else can (`crates\hustler-pc\src\system\alone.rs`). One that is only there was
/// left behind by a PC that went off in the middle of a game.
pub fn is_held(file: &Path) -> bool {
    std::fs::File::open(file).is_err_and(|e| e.raw_os_error() == Some(windows::Win32::Foundation::ERROR_SHARING_VIOLATION.0 as i32))
}

/// Has it open as the game does, until what this gives is dropped (for the checks).
pub fn hold(file: &Path) -> std::io::Result<std::fs::File> {
    use std::os::windows::fs::OpenOptionsExt as _;
    std::fs::File::options().write(true).create(true).truncate(true).share_mode(0).open(file)
}

/// The end of a text that somebody else may be writing: its last lines, as many as fit into `most` bytes.
pub fn end_of(path: &Path, most: u64) -> String {
    use std::io::{Read as _, Seek as _, SeekFrom};
    let read = || -> std::io::Result<String> {
        let mut file = std::fs::File::open(path)?;
        let size = file.metadata()?.len();
        file.seek(SeekFrom::Start(size.saturating_sub(most)))?;
        let mut bytes = Vec::new();
        file.take(most).read_to_end(&mut bytes)?;
        Ok(String::from_utf8_lossy(&bytes).into_owned())
    };
    read().unwrap_or_default()
}

// ---- the game's settings.ini -------------------------------------------------------------------------------------

/// A setting of the game's as its row has it.
#[derive(Clone)]
pub struct GameRow {
    pub key: &'static str,
    pub label: &'static str,
    pub about: &'static str,
    pub values: Vec<&'static str>,
    /// What settings.ini says, in the program's own words; `default`: nothing is chosen.
    pub value: String,
    /// What it is then, if that is known.
    pub usual: Option<&'static str>,
}

impl GameRow {
    /// What is in force: what is chosen, or what the setting is by itself.
    pub fn now(&self) -> &str {
        if self.is_default() { self.usual.unwrap_or("default") } else { &self.value }
    }

    /// Nothing is chosen, or just what it would be anyway.
    pub fn is_default(&self) -> bool {
        self.value.eq_ignore_ascii_case("default") || self.usual.is_some_and(|usual| self.value.eq_ignore_ascii_case(usual))
    }
}

/// What settings.ini at `path` says, each key once, by the program's own rules: an old key is read as the one of today, a
/// value it does not know counts as none, and of two lines the last one counts.
pub fn read_settings(path: &Path) -> Vec<(&'static str, String)> {
    let mut all: Vec<(&'static str, String)> = Vec::new();
    for (key, value) in pairs(path) {
        let key = crate::game::renamed_key(&key).unwrap_or(&key);
        let (Some(of), Some(value)) = (crate::game::setting(key), crate::game::words(key, &value)) else { continue };
        all.retain(|a| a.0 != of.key);
        all.push((of.key, value));
    }
    all
}

/// Writes settings into settings.ini at `path`: each takes the key's last line (its comment after the value stays), or a
/// new one at the end of its section; `reset`: every other setting of the file goes back to `default`. A file that is not
/// there is made with them alone: the game takes the rest as default.
pub fn write_settings(path: &Path, set: &[(&str, String)], reset: bool) -> std::io::Result<()> {
    const HEAD: &str = "; The game's settings, as its F10 menu keeps them. A setting left out is as the game has it by itself.\r\n[picture]\r\n";
    let (text, end, bom) = match read_text(path) {
        Some(text) => text,
        None if path.exists() => return Err(std::io::Error::other("it cannot be read")),
        None => (HEAD.to_owned(), "\r\n", false),
    };
    let mut lines: Vec<String> = text.lines().map(str::to_owned).collect();
    let key_of = |line: &str| -> Option<String> {
        let t = line.trim();
        if t.starts_with([';', '#', '[']) {
            return None;
        }
        let key = t.split_once('=')?.0.trim();
        Some(crate::game::renamed_key(key).unwrap_or(key).to_owned())
    };
    let put = |line: &mut String, key: &str, value: &str| {
        let after = line.split_once('=').map_or("", |(_, value)| value);
        let comment = after.find([';', '#']).map(|at| after[at..].trim_end().to_owned());
        *line = comment.map_or_else(|| format!("{key} = {value}"), |comment| format!("{key} = {value} {comment}"));
    };
    if reset {
        for line in &mut lines {
            if let Some(key) = key_of(line).filter(|key| crate::game::setting(key).is_some()) {
                put(line, &key, "default");
            }
        }
    }
    for (key, value) in set {
        if let Some(at) = lines.iter().rposition(|line| key_of(line).as_deref() == Some(key)) {
            put(&mut lines[at], key, value);
            continue;
        }
        let line = format!("{key} = {value}");
        let section = crate::game::section(key);
        match lines.iter().position(|line| line.trim() == section) {
            Some(start) => {
                let end = lines[start + 1..].iter().position(|line| line.trim().starts_with('[')).map_or(lines.len(), |n| start + 1 + n);
                let after = (start + 1..end).rev().find(|&i| key_of(&lines[i]).is_some()).unwrap_or(start);
                lines.insert(after + 1, line);
            }
            None => lines.extend([String::new(), section.to_owned(), line]),
        }
    }
    write_lines(path, &lines, end, bom)
}

// ---- env.ini ---------------------------------------------------------------------------------------------------

/// A switch as a row of its own.
#[derive(Clone)]
pub struct SwitchRow {
    pub name: &'static str,
    pub values: Vec<String>,
    pub about: String,
    /// For who plays, not for who looks for a fault.
    pub playing: bool,
}

/// The documented switches (the tables of `docs\SWITCHES.md`, built in), in its order. A row of a table may name more than
/// one.
pub fn documented() -> &'static [SwitchRow] {
    static DOCS: OnceLock<Vec<SwitchRow>> = OnceLock::new();
    DOCS.get_or_init(|| {
        let quoted = |cell: &str| cell.split('`').skip(1).step_by(2).map(|v| v.trim().to_owned()).filter(|v| !v.is_empty()).collect::<Vec<_>>();
        let mut playing = false;
        let mut out: Vec<SwitchRow> = Vec::new();
        for line in include_str!("../../docs/SWITCHES.md").lines() {
            if let Some(title) = line.strip_prefix("## ") {
                playing = title.trim() == "For playing";
            }
            let Some(row) = line.strip_prefix("| `LARP_") else { continue };
            let cells: Vec<&str> = row.trim_end().trim_end_matches('|').split(" | ").map(str::trim).collect();
            let [first, values @ .., about] = &cells[..] else { continue };
            let values: Vec<String> = values.first().map(|cell| quoted(cell)).unwrap_or_default().into_iter().filter(|v| v != "...").collect();
            for name in quoted(&format!("`LARP_{first}")).into_iter().filter(|name| !name.contains("...")) {
                if out.iter().all(|s| s.name != name) {
                    out.push(SwitchRow { name: intern(&name), values: values.clone(), about: plain(about), playing });
                }
            }
        }
        out
    })
}

/// A sentence of a document without its marks: `x` and [text](address).
fn plain(text: &str) -> String {
    let mut out = String::new();
    let mut rest = text;
    while let Some(at) = rest.find("](") {
        out += &rest[..at];
        rest = rest[at..].find(')').map_or("", |end| &rest[at + end + 1..]);
    }
    (out + rest).replace(['`', '['], "")
}

/// env.ini's switches (name, value) as the program reads them: a name that begins with LARP_, and all that is behind the
/// `=` (a `;` there is part of it).
pub fn env_values(env: &Path) -> Vec<(String, String)> {
    let Some((text, _, _)) = read_text(env) else { return Vec::new() };
    text.lines()
        .filter_map(|line| {
            let (name, value) = line.split_once('=')?;
            let name = name.trim().to_ascii_uppercase();
            let ours = name.strip_prefix("LARP_")?;
            let plain = !ours.is_empty() && ours.bytes().all(|b| b.is_ascii_uppercase() || b.is_ascii_digit() || b == b'_');
            plain.then(|| (name, value.trim().to_owned()))
        })
        .collect()
}

// ---- the player's own presets ------------------------------------------------------------------------------------

pub fn profile_names(dir: &Path) -> Vec<String> {
    let mut v: Vec<String> = std::fs::read_dir(dir)
        .map(|rd| {
            rd.filter_map(Result::ok)
                .filter_map(|e| {
                    let p = e.path();
                    if !p.extension().is_some_and(|x| x.eq_ignore_ascii_case("ini")) {
                        return None;
                    }
                    Some(p.file_stem()?.to_string_lossy().into_owned())
                })
                .collect()
        })
        .unwrap_or_default();
    v.sort_by_key(|n| n.to_lowercase());
    v
}

/// A name made safe for a file name.
pub fn clean_name(name: &str) -> String {
    let n: String = name.chars().map(|c| if r#"<>:"/\|?*"#.contains(c) || c.is_control() { '_' } else { c }).collect();
    n.trim().trim_matches('.').to_owned()
}

// ---- bindings.ini ------------------------------------------------------------------------------------------------

/// An option of bindings.ini: its name there, the row's label and line, the values with what is shown for them, and what
/// it is without a line.
pub struct KeyOption {
    pub name: &'static str,
    pub label: &'static str,
    pub about: &'static str,
    pub values: &'static [(&'static str, &'static str)],
    pub usual: &'static str,
}

const NO_YES: &[(&str, &str)] = &[("0", "Off"), ("1", "On")];

const fn key(name: &'static str, label: &'static str, about: &'static str, values: &'static [(&'static str, &'static str)], usual: &'static str) -> KeyOption {
    KeyOption { name, label, about, values, usual }
}

/// The options of the mouse and the keyboard (`crates\hustler-input\src\mnk.rs`, `extras.rs`). The keys themselves are set
/// in the game: F10, Controls.
pub const KEY_OPTIONS: &[KeyOption] = &[
    key("Enabled", "Mouse and keyboard", "Off: the game takes its controls from a pad alone.", NO_YES, "1"),
    key("Prompts", "Button prompts", "The button pictures the game shows.", &[("auto", "Auto"), ("keys", "Key caps"), ("playstation", "PlayStation"), ("xbox", "Xbox")], "auto"),
    // (0.0015 is 1.0 of Fidelity's.)
    key(
        "AimSensitivity",
        "Look sensitivity",
        "How far the camera turns with the mouse.",
        &[
            ("0.000375", "0.25"),
            ("0.00075", "0.5"),
            ("0.001125", "0.75"),
            ("0.0015", "1.0"),
            ("0.001875", "1.25"),
            ("0.00225", "1.5"),
            ("0.002625", "1.75"),
            ("0.003", "2.0"),
            ("0.00375", "2.5"),
            ("0.0045", "3.0"),
        ],
        "0.0015",
    ),
    key("AimFactor", "Sensitivity while aiming", "The same while aiming, as a part of it.", &[("0.5", "0.5"), ("0.75", "0.75"), ("1", "1.0"), ("1.25", "1.25"), ("1.5", "1.5")], "1"),
    key("InvertY", "Invert mouse up and down", "Mouse up looks down.", NO_YES, "0"),
    key("WheelReversed", "Invert the mouse wheel", "Wheel up scrolls down.", NO_YES, "0"),
    key("NativeAim", "Mouse camera", "The mouse turns the camera itself, or as a stick would.", &[("1", "Direct"), ("0", "As a stick")], "1"),
    key("MapMouse", "Mouse on the map", "Click, drag and wheel on the world map.", &[("1", "On"), ("wheel", "Wheel only"), ("0", "Off")], "1"),
    key("ClickPunches", "Left mouse button punches", "Punches with the left button when unarmed.", NO_YES, "0"),
    key("KeyboardDriving", "Keyboard driving", "Steering, throttle and brake by keys.", NO_YES, "1"),
    key("VehicleAutoCenter", "Vehicle camera centres", "The camera turns back behind the vehicle.", &[("on", "On"), ("auto", "Auto"), ("off", "Off")], "auto"),
    key("MouseFlies", "The mouse flies aircraft", "The mouse steers planes and helicopters.", NO_YES, "0"),
];

/// A value of `of` as it stands in the list, if somebody wrote the same in another way (`1.0`, `on`).
pub fn key_value(of: &KeyOption, value: &str) -> String {
    let same = |listed: &str| match (listed.parse::<f64>(), value.parse::<f64>()) {
        (Ok(a), Ok(b)) => (a - b).abs() < 1e-6,
        _ => listed.eq_ignore_ascii_case(value),
    };
    if let Some(listed) = of.values.iter().find(|v| same(v.0)) {
        return listed.0.to_owned();
    }
    let word = match &*value.to_ascii_lowercase() {
        "on" | "true" | "yes" | "1" => ["1", "on"],
        "off" | "false" | "no" | "0" => ["0", "off"],
        _ => return value.to_owned(),
    };
    of.values.iter().find(|v| word.contains(&v.0)).map_or(value, |v| v.0).to_owned()
}

// ---- THIS PC ---------------------------------------------------------------------------------------------------

#[derive(Clone, Default)]
pub struct Pc {
    pub card: String,
    pub vram_mb: u64,
    /// The memory (bytes) of the card that the game draws with, if that is one of NVIDIA's (see heap.rs).
    pub nvidia: Option<u64>,
    pub ram_mb: u64,
    /// The memory and the page file together: the most Windows can give out.
    pub commit_mb: u64,
    pub cpu: String,
    /// The processor has the instructions of the AVX2 build, and those of the Zen 4 one.
    pub avx2: bool,
    pub avx512: bool,
    pub disk_free_gb: f64,
    pub windows: String,
    /// The number of its build (0: not known).
    pub build: u32,
    /// Hardware-accelerated GPU scheduling: Some(on) where the registry says.
    pub hags: Option<bool>,
    /// Microsoft's Visual C++ runtime, which the program's library is loaded with.
    pub runtime: bool,
    /// Windows' Developer Mode, in which versions up to Fidelity-Hustler 2 switched Windows' store of compiled programs off.
    pub developer: bool,
}

/// `cache`: the folder that takes most of the disk.
pub fn pc(cache: &Path) -> Pc {
    let mut p = Pc::default();
    #[cfg(target_arch = "x86_64")]
    {
        p.avx2 = std::is_x86_feature_detected!("avx2") && std::is_x86_feature_detected!("fma") && std::is_x86_feature_detected!("bmi2");
        p.avx512 = std::is_x86_feature_detected!("avx512f") && std::is_x86_feature_detected!("avx512vbmi2") && std::is_x86_feature_detected!("avx512bf16");
    }
    #[cfg(windows)]
    // SAFETY: plain queries into structs of their sizes; COM objects released by their wrappers.
    unsafe {
        use windows::Win32::Graphics::Dxgi::{
            CreateDXGIFactory1, DXGI_ADAPTER_DESC1, DXGI_ADAPTER_FLAG_SOFTWARE, DXGI_GPU_PREFERENCE_HIGH_PERFORMANCE, IDXGIAdapter1, IDXGIFactory1, IDXGIFactory6,
        };
        use windows::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};
        let software = |d: &DXGI_ADAPTER_DESC1| d.Flags & DXGI_ADAPTER_FLAG_SOFTWARE.0 as u32 != 0;
        if let Ok(f) = CreateDXGIFactory1::<IDXGIFactory1>() {
            let mut best: Option<(u64, String)> = None;
            let mut i = 0;
            while let Ok(a) = f.EnumAdapters1(i) {
                i += 1;
                if let Ok(d) = a.GetDesc1() {
                    if software(&d) {
                        continue;
                    }
                    // (What is behind its end is no name.)
                    let name = d.Description.split(|c| *c == 0).next().map(String::from_utf16_lossy).unwrap_or_default();
                    let mem = d.DedicatedVideoMemory as u64;
                    if best.as_ref().is_none_or(|b| mem > b.0) {
                        best = Some((mem, name));
                    }
                }
            }
            if let Some((mem, name)) = best {
                p.card = name;
                p.vram_mb = mem >> 20;
            }
        }
        // (In a PC with two of them the game takes the one that Windows puts first for games, whichever has more memory: `cards`
        // in `crates\hustler-pc\src\render\card.rs`.)
        if let Ok(f) = CreateDXGIFactory1::<IDXGIFactory6>() {
            let mut all = (0..).map_while(|i| f.EnumAdapterByGpuPreference::<IDXGIAdapter1>(i, DXGI_GPU_PREFERENCE_HIGH_PERFORMANCE).ok());
            let first = all.find_map(|a| a.GetDesc1().ok().filter(|d| !software(d)));
            p.nvidia = first.filter(|d| d.VendorId == crate::heap::MAKER).map(|d| d.DedicatedVideoMemory as u64);
        }
        let mut m = MEMORYSTATUSEX { dwLength: std::mem::size_of::<MEMORYSTATUSEX>() as u32, ..Default::default() };
        if GlobalMemoryStatusEx(&mut m).is_ok() {
            p.ram_mb = m.ullTotalPhys >> 20;
            p.commit_mb = m.ullTotalPageFile >> 20;
        }
        p.cpu = reg_string(r"HARDWARE\DESCRIPTION\System\CentralProcessor\0", "ProcessorNameString").unwrap_or_default().trim().to_owned();
        let product = reg_string(r"SOFTWARE\Microsoft\Windows NT\CurrentVersion", "ProductName").unwrap_or_default();
        let build = reg_string(r"SOFTWARE\Microsoft\Windows NT\CurrentVersion", "CurrentBuild").unwrap_or_default();
        // (Windows 11 still names itself "Windows 10" there: its builds are 22000 and later)
        let product = if build.parse::<u32>().is_ok_and(|b| b >= 22_000) { product.replacen("Windows 10", "Windows 11", 1) } else { product };
        p.windows = format!("{product} (build {build})").trim().to_owned();
        p.build = build.parse().unwrap_or(0);
        p.hags = reg_dword(r"SYSTEM\CurrentControlSet\Control\GraphicsDrivers", "HwSchMode").map(|v| v == 2);
        p.developer = reg_dword(r"SOFTWARE\Microsoft\Windows\CurrentVersion\AppModelUnlock", "AllowDevelopmentWithoutDevLicense") == Some(1);
        let system = PathBuf::from(std::env::var_os("SystemRoot").unwrap_or_else(|| r"C:\Windows".into())).join("System32");
        p.runtime = ["vcruntime140.dll", "vcruntime140_1.dll"].iter().all(|name| system.join(name).is_file());
        // (The folder may not be there yet: its drive is what counts.)
        p.disk_free_gb = cache.ancestors().find(|dir| dir.is_dir()).and_then(disk_free).unwrap_or(0.0);
    }
    #[cfg(not(windows))]
    let _ = cache;
    p
}

#[cfg(windows)]
fn reg_string(path: &str, value: &str) -> Option<String> {
    use windows::Win32::System::Registry::{HKEY_LOCAL_MACHINE, RRF_RT_REG_SZ, RegGetValueW};
    use windows::core::HSTRING;
    let mut buf = [0u16; 512];
    let mut len = (buf.len() * 2) as u32;
    // SAFETY: a buffer of `len` bytes.
    let r = unsafe {
        RegGetValueW(HKEY_LOCAL_MACHINE, &HSTRING::from(path), &HSTRING::from(value), RRF_RT_REG_SZ, None, Some(buf.as_mut_ptr().cast()), Some(&mut len))
    };
    r.is_ok().then(|| String::from_utf16_lossy(&buf[..(len as usize / 2)]).trim_end_matches('\0').to_owned())
}

#[cfg(windows)]
fn reg_dword(path: &str, value: &str) -> Option<u32> {
    use windows::Win32::System::Registry::{HKEY_LOCAL_MACHINE, RRF_RT_REG_DWORD, RegGetValueW};
    use windows::core::HSTRING;
    let mut v = 0u32;
    let mut len = 4u32;
    // SAFETY: a u32 of 4 bytes.
    let r = unsafe {
        RegGetValueW(HKEY_LOCAL_MACHINE, &HSTRING::from(path), &HSTRING::from(value), RRF_RT_REG_DWORD, None, Some((&raw mut v).cast()), Some(&mut len))
    };
    r.is_ok().then_some(v)
}

#[cfg(windows)]
fn disk_free(root: &Path) -> Option<f64> {
    use windows::Win32::Storage::FileSystem::GetDiskFreeSpaceExW;
    use windows::core::HSTRING;
    let mut free = 0u64;
    // SAFETY: an out value.
    unsafe { GetDiskFreeSpaceExW(&HSTRING::from(root.as_os_str()), Some(&mut free), None, None).ok()? };
    Some(free as f64 / 1_073_741_824.0)
}

// ---- the saves and the caches -------------------------------------------------------------------------------------

fn copy_dir(from: &Path, to: &Path) -> std::io::Result<u64> {
    std::fs::create_dir_all(to)?;
    let mut n = 0;
    for e in std::fs::read_dir(from)? {
        let e = e?;
        let p = e.path();
        if p.is_dir() {
            n += copy_dir(&p, &to.join(e.file_name()))?;
        } else {
            std::fs::copy(&p, to.join(e.file_name()))?;
            n += 1;
        }
    }
    Ok(n)
}

/// What the game keeps of the player's in `data` (saves and storage, which belong together) copied into
/// `<backups>\<time>`; the newest `keep` copies stay. Files copied.
pub fn back_up_saves(data: &Path, backups: &Path, keep: usize) -> std::io::Result<u64> {
    if !data.join("saves").is_dir() {
        return Err(std::io::Error::other("no saves folder yet"));
    }
    let to = backups.join(now_secs().to_string());
    let mut n = 0;
    for name in ["saves", "storage"] {
        if data.join(name).is_dir() {
            n += copy_dir(&data.join(name), &to.join(name))?;
        }
    }
    // (By their time. A folder with another name is the player's.)
    let made = |p: &PathBuf| p.file_name().and_then(|name| name.to_str()?.parse::<u64>().ok());
    let mut all: Vec<PathBuf> = std::fs::read_dir(backups)?.filter_map(Result::ok).map(|e| e.path()).filter(|p| p.is_dir() && made(p).is_some()).collect();
    all.sort_by_key(made);
    while all.len() > keep {
        let _ = std::fs::remove_dir_all(all.remove(0));
    }
    Ok(n)
}

/// What the game keeps of the player's in `from` is in `to` as well, if there is nothing yet; all of it or nothing. Files
/// copied.
pub fn copy_data(from: &Path, to: &Path) -> std::io::Result<u64> {
    if !from.is_dir() || to.exists() {
        return Ok(0);
    }
    if to.starts_with(from) {
        return Err(std::io::Error::other("it would be inside the old one"));
    }
    let coming = to.with_extension("coming");
    if coming.is_dir() {
        std::fs::remove_dir_all(&coming)?;
    }
    std::fs::create_dir_all(&coming)?;
    let mut n = 0;
    for e in std::fs::read_dir(from)? {
        let e = e?;
        let (p, name) = (e.path(), e.file_name());
        let text = name.to_string_lossy().to_ascii_lowercase();
        // (Only of use while the game runs, or not finished.)
        if text == "temp" || text == "playing" || text.ends_with(".coming") {
            continue;
        }
        if p.is_dir() {
            n += copy_dir(&p, &coming.join(name))?;
        } else {
            std::fs::copy(&p, coming.join(name))?;
            n += 1;
        }
    }
    std::fs::rename(&coming, to)?;
    Ok(n)
}

/// The folders that the game makes in the one for what can be made again (`crates\hustler-pc\src\start.rs`, `made`).
const MADE_AGAIN: [&str; 3] = ["pipelines", "images", "dstorage"];
/// The files in `images` begin so: the game's libraries as they are mapped (`crates\larp-loader\src\prepare.rs`, `file_name`).
const IMAGE: &str = "larp-image-";

/// Where the cache goes if the player chooses `dir` for it: there if it is empty or has the game's in it already, else into a
/// folder of its own in there. (The folders that the game makes have common names, and clearing the cache deletes them.)
pub fn cache_in(dir: &Path) -> PathBuf {
    let empty = std::fs::read_dir(dir).map_or(true, |mut all| all.next().is_none());
    if empty || dir.join(MADE_AGAIN[0]).join("pc").is_dir() { dir.to_owned() } else { dir.join("Hustler cache") }
}

/// Those of `dir` deleted, and nothing else in there: env.ini may name a folder with other things in it, and a folder of
/// pictures may be called `images` as well. How many there were.
pub fn clear_cache(dir: &Path) -> std::io::Result<usize> {
    let mut n = 0;
    for name in MADE_AGAIN {
        let folder = dir.join(name);
        if !folder.is_dir() {
            continue;
        }
        if name != "images" {
            std::fs::remove_dir_all(folder)?;
            n += 1;
            continue;
        }
        let ours = std::fs::read_dir(&folder)?.flatten().filter(|file| file.file_name().to_string_lossy().starts_with(IMAGE));
        let mut some = false;
        for file in ours {
            std::fs::remove_file(file.path())?;
            some = true;
        }
        // (It stays if there is anything else in it.)
        let _ = std::fs::remove_dir(&folder);
        n += usize::from(some);
    }
    Ok(n)
}

// ---- the logs in one file ------------------------------------------------------------------------------------------

/// Every `what` of a text (in any case) made `with`.
fn hidden(text: &str, what: &str, with: &str) -> String {
    let what = what.to_lowercase();
    let lower = text.to_lowercase();
    // (Letters that have another length in small ones would shift the places: then it is left as it is where it does not fit.)
    if what.is_empty() || lower.len() != text.len() {
        return text.replace(&what, with);
    }
    let mut out = String::with_capacity(text.len());
    let mut from = 0;
    while let Some(at) = lower[from..].find(&what) {
        out += &text[from..from + at];
        out += with;
        from += at + what.len();
    }
    out + &text[from..]
}

/// The files' texts in one zip (stored, not packed), without the player's own folder's name in them. Those that are there;
/// of a long one the end. How many.
pub fn zip_texts(files: &[(&str, PathBuf)], home: Option<&str>, out: &Path) -> std::io::Result<usize> {
    const MOST: u64 = 16 << 20;
    let mut data: Vec<u8> = Vec::new();
    let mut list: Vec<u8> = Vec::new();
    let mut count = 0u16;
    let [y, m, d, h, min, s] = civil(now_secs());
    let time = ((h << 11) | (min << 5) | (s / 2)) as u16;
    let date = (((y - 1980).clamp(0, 127) << 9) | (m << 5) | d) as u16;
    for (name, path) in files.iter().filter(|(_, path)| path.is_file()) {
        let text = match read_text(path) {
            Some((text, ..)) if text.len() as u64 <= MOST => text,
            _ => end_of(path, MOST),
        };
        let text = home.map_or_else(|| text.clone(), |home| hidden(&hidden(&text, home, "%USERPROFILE%"), &home.replace('\\', "/"), "%USERPROFILE%"));
        let (bytes, at) = (text.as_bytes(), data.len() as u32);
        // (What both heads of a file have alike: version 2.0, names in UTF-8, stored, the time, the sum, the sizes.)
        let mut same: Vec<u8> = Vec::new();
        for word in [20u16, 1 << 11, 0, time, date] {
            same.extend(word.to_le_bytes());
        }
        for word in [crate::png::crc32(bytes), bytes.len() as u32, bytes.len() as u32] {
            same.extend(word.to_le_bytes());
        }
        same.extend((name.len() as u16).to_le_bytes());
        same.extend(0u16.to_le_bytes());
        data.extend(*b"PK\x03\x04");
        data.extend(&same);
        data.extend(name.as_bytes());
        data.extend(bytes);
        list.extend(*b"PK\x01\x02");
        list.extend(20u16.to_le_bytes());
        list.extend(&same);
        // (No comment, the first disk, a text, nothing of a system's.)
        list.extend([0; 10]);
        list.extend(at.to_le_bytes());
        list.extend(name.as_bytes());
        count += 1;
    }
    let (at, size) = (data.len() as u32, list.len() as u32);
    data.extend(list);
    data.extend(*b"PK\x05\x06");
    data.extend([0; 4]);
    data.extend(count.to_le_bytes());
    data.extend(count.to_le_bytes());
    data.extend(size.to_le_bytes());
    data.extend(at.to_le_bytes());
    data.extend([0; 2]);
    replace(out, &data)?;
    Ok(usize::from(count))
}

// ---- RUNS ------------------------------------------------------------------------------------------------------

pub struct Run {
    pub start: u64,
    pub secs: u64,
    pub code: u32,
    pub log: String,
}

pub fn runs(file: &Path) -> Vec<Run> {
    let Some((text, _, _)) = read_text(file) else { return Vec::new() };
    let mut v: Vec<Run> = text
        .lines()
        .filter_map(|l| {
            let mut c = l.split('\t');
            Some(Run { start: c.next()?.parse().ok()?, secs: c.next()?.parse().ok()?, code: c.next()?.parse().ok()?, log: c.next().unwrap_or("").to_owned() })
        })
        .collect();
    v.sort_by(|a, b| b.start.cmp(&a.start));
    v.truncate(50);
    v
}

/// A run added (the newest 50 kept, their logs too).
pub fn add_run(dir: &Path, start: u64, code: u32, play_log: &Path) {
    let _ = std::fs::create_dir_all(dir.join("logs"));
    let log = format!("{start}.log");
    let _ = std::fs::copy(play_log, dir.join("logs").join(&log));
    let secs = now_secs().saturating_sub(start);
    let file = dir.join("runs.txt");
    let mut all = runs(&file);
    all.insert(0, Run { start, secs, code, log });
    all.truncate(50);
    let keep: HashSet<String> = all.iter().map(|r| r.log.clone()).collect();
    if let Ok(rd) = std::fs::read_dir(dir.join("logs")) {
        for e in rd.filter_map(Result::ok) {
            if !keep.contains(&e.file_name().to_string_lossy().into_owned()) {
                let _ = std::fs::remove_file(e.path());
            }
        }
    }
    let text: String = all.iter().map(|r| format!("{}\t{}\t{}\t{}\r\n", r.start, r.secs, r.code, r.log)).collect();
    let _ = std::fs::write(file, text);
}

/// What the end of a run means, and what to do about it: nothing, if it was an ordinary one. `log`: the end of its log.
pub fn end_said(code: u32, log: &str) -> Option<String> {
    let said = |what: &str| log.lines().rev().find_map(|line| Some(line[line.find(what)? + what.len()..].trim().to_owned())).filter(|why| !why.is_empty());
    let lost = log.contains("host GPU device removed");
    // (Short enough for the window's one line. A run from the list has no log here: whatever was to be done after it is long done.)
    let card = || match log {
        "" => "The graphics card stopped answering.",
        // (The second stands in every whole record, also in one that has no address.)
        _ if log.contains("a list of the PC renderer stopped at") || log.contains("it could not read") => {
            "The graphics card stopped answering. Send logs\\play.log before you play again."
        }
        _ => "The graphics card stopped answering. The next start has a question about it.",
    };
    Some(match code {
        0 => return None,
        1 => match said("the game cannot start:") {
            Some(why) if why.contains("low addresses") => format!("The game cannot start: {why}. README.md has the command against it."),
            Some(why) => format!("The game cannot start: {why}"),
            None => "The game could not start: the log says why.".into(),
        },
        0x887A_0005 | 0x887A_0006 | 0x887A_0007 | 0x887A_0020 => card().into(),
        3 if lost => card().into(),
        3 => "The game gave up: the log's last lines say at what.".into(),
        0xC000_0135 | 0xC000_007B => "Windows could not load a file of the program: is Microsoft's Visual C++ runtime there (THIS PC)?".into(),
        0xC000_001D => "The processor does not have what this version was made for: take the one for AVX2.".into(),
        0xC000_012D | 0xC000_0017 => "Windows had no memory left to give: let it manage the page file (PLAY, Memory and page file).".into(),
        // (Where the game looks a picture up that the file has.)
        0x8000_0003 if log.contains("3e42541") => format!("The copy of the game is not a whole one: {} is missing.", crate::launcher::OFTEN_MISSING),
        0xC000_0005 | 0xC000_0374 | 0xC000_0409 | 0x8000_0003 => "The game crashed: crashes.log in the data folder and the log say where.".into(),
        0xC000_013A => "The game was closed from outside.".into(),
        code => format!("The game ended with the code 0x{code:08X}: the log's last lines say more."),
    })
}

// ---- tests -----------------------------------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;

    fn folder(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("hustler-launcher-more-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn settings_are_read_and_written_as_the_program_does() {
        let dir = folder("settings");
        let f = dir.join("settings.ini");
        let text = "\u{FEFF}; The settings\r\n[picture]\r\n\r\n; HDR10. About.\r\n; Values: default, off, on.\r\nhdr = on ; mine\r\nupscaler = fsr\r\nframe_rate=60\r\nframe_rate = 73\r\nreflex = boost # fast\r\n\r\n[untested]\r\nlod_scale = 2\r\ntexture_quality = ultra\r\n";
        std::fs::write(&f, text).unwrap();
        let said: Vec<_> = read_settings(&f);
        let said: Vec<_> = said.iter().map(|(key, value)| (*key, &**value)).collect();
        assert_eq!(said, [("hdr", "on"), ("upscaler", "fsr"), ("frame_rate", "73"), ("reflex", "boost"), ("object_detail_distance", "2")]);
        let set = [("hdr", "off".to_owned()), ("frame_rate", "141".into()), ("ds_haptics", "off".into()), ("vignette", "off".into()), ("tree_quality", "ultra".into()), ("object_detail_distance", "4".into())];
        write_settings(&f, &set, false).unwrap();
        assert_eq!(
            std::fs::read_to_string(&f).unwrap(),
            "\u{FEFF}; The settings\r\n[picture]\r\n\r\n; HDR10. About.\r\n; Values: default, off, on.\r\nhdr = off ; mine\r\nupscaler = fsr\r\nframe_rate=60\r\nframe_rate = 141\r\nreflex = boost # fast\r\nvignette = off\r\n\r\n[untested]\r\nobject_detail_distance = 4\r\ntexture_quality = ultra\r\ntree_quality = ultra\r\n\r\n[controller]\r\nds_haptics = off\r\n"
        );
        // Everything back, but for what is given with it.
        write_settings(&f, &[("reflex", "on".to_owned())], true).unwrap();
        assert_eq!(read_settings(&f).into_iter().filter(|(_, value)| value != "default").collect::<Vec<_>>(), [("reflex", "on".to_owned())]);
        assert!(std::fs::read_to_string(&f).unwrap().contains("hdr = default ; mine\r\n"));
        // The first time a copy of it was made; and a file nobody has made yet is made with what is chosen alone.
        assert_eq!(std::fs::read_to_string(dir.join("settings.ini.before-launcher")).unwrap(), text);
        let new = dir.join("a").join("b").join("settings.ini");
        write_settings(&new, &[("hdr", "on".to_owned())], true).unwrap();
        assert_eq!(read_settings(&new), [("hdr", "on".to_owned())]);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_text_of_notepads_is_read() {
        let dir = folder("utf16");
        let f = dir.join("env.ini");
        let bytes: Vec<u8> = "\u{feff}LARP_REFLEX = on\r\nLARP_HDR = 1\r\n".encode_utf16().flat_map(u16::to_le_bytes).collect();
        std::fs::write(&f, bytes).unwrap();
        assert_eq!(env_values(&f), [("LARP_REFLEX".to_owned(), "on".to_owned()), ("LARP_HDR".to_owned(), "1".to_owned())]);
        set_line(&f, "LARP_HDR", None).unwrap();
        assert_eq!(std::fs::read_to_string(&f).unwrap(), "\u{feff}LARP_REFLEX = on\r\n");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_line_is_set_once_and_taken_away() {
        let dir = folder("line");
        let f = dir.join("env.ini");
        std::fs::write(&f, "; mine\nLARP_LOG=info,x=debug ; all\nlarp_reflex=on\nLARP_REFLEX = boost\nPATH=C:\\\n").unwrap();
        assert_eq!(env_values(&f)[0], ("LARP_LOG".to_owned(), "info,x=debug ; all".to_owned()));
        set_line(&f, "LARP_REFLEX", Some("off")).unwrap();
        assert_eq!(std::fs::read_to_string(&f).unwrap(), "; mine\nLARP_LOG=info,x=debug ; all\nLARP_REFLEX = off\nPATH=C:\\\n");
        set_line(&f, "LARP_REFLEX", None).unwrap();
        set_line(&f, "LARP_NOTHING", None).unwrap();
        assert_eq!(std::fs::read_to_string(&f).unwrap(), "; mine\nLARP_LOG=info,x=debug ; all\nPATH=C:\\\n");
        // Nothing to take away makes no file.
        set_line(&dir.join("none.ini"), "LARP_LOG", None).unwrap();
        assert!(!dir.join("none.ini").exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_documented_switches_are_read() {
        let d = documented();
        assert!(d.len() > 25, "only {} switches read", d.len());
        let of = |name: &str| d.iter().find(|s| s.name == name).unwrap_or_else(|| panic!("{name}"));
        assert_eq!(of("LARP_PRIORITY").values, ["normal", "above", "high"]);
        assert_eq!(of("LARP_WATER_DISTURBER_ORDER").values, ["0", "probe"]);
        assert!(of("LARP_ANISO").values.is_empty());
        // Two in one row, and one with the name of a document in it.
        assert_eq!((&of("LARP_MNK").values, of("LARP_MNK").about.as_str()), (&of("LARP_DUALSENSE").values, of("LARP_DUALSENSE").about.as_str()));
        assert!(of("LARP_FAST_MULTIPLY").about.contains("(FIDELITY.md)"), "{}", of("LARP_FAST_MULTIPLY").about);
        assert!(of("LARP_VSYNC").playing && !of("LARP_D3D12_DEBUG").playing);
        assert!(d.iter().all(|s| s.name.starts_with("LARP_") && !s.name.contains([' ', '.', '`']) && !s.about.contains('`') && !s.about.is_empty()));
    }

    #[test]
    fn the_keys_options_are_those_of_the_program() {
        let sources = [include_str!("../../crates/hustler-input/src/mnk.rs"), include_str!("../../crates/hustler-input/src/extras.rs")];
        for of in KEY_OPTIONS {
            assert!(sources.iter().any(|s| s.contains(&format!("\"{}\"", of.name))), "{}", of.name);
            assert!(of.values.iter().any(|v| v.0 == of.usual), "{}", of.name);
            assert!(of.values.iter().all(|v| key_value(of, v.0) == v.0), "{}", of.name);
        }
        let of = |name: &str| KEY_OPTIONS.iter().find(|o| o.name == name).unwrap();
        assert_eq!(key_value(of("AimSensitivity"), "0.00150"), "0.0015");
        assert_eq!(key_value(of("AimSensitivity"), "0.0017"), "0.0017");
        assert_eq!(key_value(of("InvertY"), "true"), "1");
        assert_eq!(key_value(of("VehicleAutoCenter"), "1"), "on");
        assert_eq!(key_value(of("AimFactor"), "1.0"), "1");
    }

    #[test]
    fn a_zip_has_the_texts_without_the_players_folder() {
        let dir = folder("zip");
        std::fs::write(dir.join("play.log"), "the player's: C:\\Users\\Somebody\\AppData and c:/users/somebody/x\n").unwrap();
        std::fs::write(dir.join("options.ini"), "priority = high\n").unwrap();
        let files = [("play.log", dir.join("play.log")), ("none.log", dir.join("none.log")), ("options.ini", dir.join("options.ini"))];
        let out = dir.join("logs").join("all.zip");
        assert_eq!(zip_texts(&files, Some("C:\\Users\\Somebody"), &out).unwrap(), 2);
        let bytes = std::fs::read(&out).unwrap();
        let has = |what: &str| bytes.windows(what.len()).any(|w| w == what.as_bytes());
        assert!(has("the player's: %USERPROFILE%\\AppData and %USERPROFILE%/x\n") && has("priority = high\n"));
        assert!(!has("omebody") && !has("none.log"));
        // The end names the list's place, the list the files', and there each name is again.
        let end = bytes.len() - 22;
        let word = |at: usize| u32::from_le_bytes(bytes[at..at + 4].try_into().unwrap()) as usize;
        assert_eq!((&bytes[end..end + 4], bytes[end + 10]), (&b"PK\x05\x06"[..], 2));
        let list = word(end + 16);
        assert_eq!(&bytes[list..list + 4], b"PK\x01\x02");
        assert_eq!(&bytes[list + 46..list + 46 + 8], b"play.log");
        assert_eq!(word(list + 42), 0);
        let second = list + 46 + 8;
        assert_eq!(&bytes[second + 46..second + 46 + 11], b"options.ini");
        let file = word(second + 42);
        assert_eq!(&bytes[file + 30..file + 30 + 11 + 16], b"options.inipriority = high\n");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn an_end_says_what_it_means() {
        assert_eq!(end_said(0, "whatever"), None);
        let log = "2026-12-24 ERROR the game cannot start: the program was made from another build of the game (12ab)\n";
        assert_eq!(end_said(1, log).unwrap(), "The game cannot start: the program was made from another build of the game (12ab)");
        assert!(end_said(1, "").unwrap().contains("the log says why"));
        assert!(end_said(1, "ERROR the game cannot start: no low addresses are to be had\n").unwrap().ends_with("to be had. README.md has the command against it."));
        assert!(end_said(0x887A_0005, "").unwrap().contains("graphics card"));
        assert!(end_said(3, "host GPU device removed: x").unwrap().contains("graphics card"));
        assert!(end_said(0x887A_0005, "host GPU device removed: x").unwrap().contains("has a question"));
        assert!(end_said(0x887A_0005, "the card's device is gone; a list of the PC renderer stopped at command 3 of 9: x").unwrap().contains("Send logs"));
        assert!(end_said(0x887A_0005, "the card's device is gone: x; no address it could not read").unwrap().contains("Send logs"));
        assert!(end_said(3, "").unwrap().contains("gave up"));
        assert!(end_said(0xC000_0135, "").unwrap().contains("Visual C++"));
        assert!(end_said(0x8000_0003, "").unwrap().contains("crashed"));
        assert!(end_said(0x8000_0003, "CRASH at +3e42541").unwrap().contains("ttdb_graphics.ttpf is missing"));
        assert!(end_said(77, "").unwrap().contains("0x0000004D"));
    }

    #[test]
    fn the_cache_gets_a_folder_of_its_own_beside_other_things() {
        let dir = folder("cache-in");
        assert_eq!((cache_in(&dir), cache_in(&dir.join("new"))), (dir.clone(), dir.join("new")));
        std::fs::create_dir_all(dir.join("images")).unwrap();
        assert_eq!(cache_in(&dir), dir.join("Hustler cache"));
        // One that the game has used already stays.
        std::fs::create_dir_all(dir.join("pipelines/pc")).unwrap();
        assert_eq!(cache_in(&dir), dir);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn only_what_the_game_made_goes_from_the_cache() {
        let dir = folder("cache");
        let write = |file: &str| {
            let at = dir.join(file);
            std::fs::create_dir_all(at.parent().unwrap()).unwrap();
            std::fs::write(at, "").unwrap();
        };
        ["pipelines/pc/some", "images/larp-image-0123456789abcdef.dll", "dstorage/a", "mine/b", "c"].iter().for_each(|file| write(file));
        assert_eq!((clear_cache(&dir).unwrap(), clear_cache(&dir).unwrap()), (3, 0));
        assert!(dir.join("mine/b").is_file() && dir.join("c").is_file() && MADE_AGAIN.iter().all(|name| !dir.join(name).exists()));
        // The player's pictures are in a folder of the same name.
        ["images/larp-image-0123456789abcdef.dll", "images/holidays/1.png", "images/2.png"].iter().for_each(|file| write(file));
        assert_eq!(clear_cache(&dir).unwrap(), 1);
        assert!(dir.join("images/holidays/1.png").is_file() && dir.join("images/2.png").is_file() && !dir.join("images/larp-image-0123456789abcdef.dll").exists());
        let source = include_str!("../../crates/larp-loader/src/prepare.rs");
        assert!(source.contains(&format!("format!(\"{IMAGE}{{}}.dll\"")));
        // It makes no other ones there.
        let source = include_str!("../../crates/hustler-pc/src/start.rs");
        let made: Vec<_> = source.split("at.made(\"").skip(1).filter_map(|rest| rest.split('"').next()).collect();
        assert!(made.len() == MADE_AGAIN.len() && made.iter().all(|name| MADE_AGAIN.contains(name)), "{made:?}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn copies_of_the_saves_are_whole_and_not_too_many() {
        let dir = folder("saves");
        let data = dir.join("data");
        assert!(back_up_saves(&data, &dir.join("copies"), 2).is_err());
        std::fs::create_dir_all(data.join("saves").join("a")).unwrap();
        std::fs::create_dir_all(data.join("storage")).unwrap();
        std::fs::write(data.join("saves").join("a").join("slot"), "1").unwrap();
        std::fs::write(data.join("storage").join("b"), "2").unwrap();
        for old in ["1", "2", "3", "mine"] {
            std::fs::create_dir_all(dir.join("copies").join(old)).unwrap();
        }
        assert_eq!(back_up_saves(&data, &dir.join("copies"), 2).unwrap(), 2);
        let mut left: Vec<_> = std::fs::read_dir(dir.join("copies")).unwrap().map(|e| e.unwrap().path()).collect();
        left.sort();
        assert_eq!(left.len(), 3, "{left:?}");
        assert!(dir.join("copies").join("3").is_dir() && dir.join("copies").join("mine").is_dir());
        assert_eq!(std::fs::read_to_string(left.iter().find(|p| p.join("saves").is_dir()).unwrap().join("saves").join("a").join("slot")).unwrap(), "1");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_players_things_go_along_to_another_folder() {
        let dir = folder("copy");
        let (from, to) = (dir.join("old").join("7952987A"), dir.join("new").join("7952987A"));
        assert_eq!(copy_data(&from, &to).unwrap(), 0);
        std::fs::create_dir_all(from.join("saves").join("a")).unwrap();
        std::fs::create_dir_all(from.join("temp")).unwrap();
        for (name, text) in [("saves/a/slot", "1"), ("settings.ini", "2"), ("playing", ""), ("temp/x", "3")] {
            std::fs::write(from.join(name), text).unwrap();
        }
        assert_eq!(copy_data(&from, &to).unwrap(), 2);
        assert_eq!(std::fs::read_to_string(to.join("saves").join("a").join("slot")).unwrap(), "1");
        assert!(!to.join("playing").exists() && !to.join("temp").exists() && from.join("settings.ini").exists());
        // What is there already stays, and nothing is put into itself.
        std::fs::write(to.join("settings.ini"), "mine").unwrap();
        assert_eq!(copy_data(&from, &to).unwrap(), 0);
        assert_eq!(std::fs::read_to_string(to.join("settings.ini")).unwrap(), "mine");
        assert!(copy_data(&from, &from.join("saves").join("7952987A")).is_err());
        assert!(says(&to.join("settings.ini"), b"in") && !says(&to.join("settings.ini"), b"im"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn times_and_durations_read_well() {
        assert_eq!(duration_text(3900), "1 h 05 min");
        assert_eq!(duration_text(125), "2 min");
        assert!(when_text(1_797_600_000).contains("2026"));
        assert!(stamp(1_797_600_000).starts_with("2026-12-1"));
        assert_eq!(clean_name(r#"My: "best"/one"#), "My_ _best__one");
    }
}
