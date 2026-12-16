//! The Mouse & Keyboard layout: `controls.ini`, read by the engine at start
//! (and edited live in its F10 → Controls). The launcher edits the same file
//! with the line-preserving writer, so comments and keys it does not know stay.

use std::path::{Path, PathBuf};

use serde::Serialize;

use crate::config::{self, Ini};

pub struct Control {
    pub key: &'static str,
    /// Older names the engine still reads, first to read first.
    pub aliases: &'static [&'static str],
    pub label: &'static str,
    pub about: &'static str,
    /// What the Modern PC layout binds.
    pub modern: &'static str,
    /// What the Classic PC layout binds (`docs/controls.example.ini`).
    pub classic: &'static str,
    pub section: &'static str,
}

const fn c(
    section: &'static str,
    key: &'static str,
    aliases: &'static [&'static str],
    label: &'static str,
    about: &'static str,
    modern: &'static str,
    classic: &'static str,
) -> Control {
    Control {
        key,
        aliases,
        label,
        about,
        modern,
        classic,
        section,
    }
}

#[rustfmt::skip]
pub const CONTROLS: &[Control] = &[
    c("Movement", "move_up", &["moveup"], "Move forward / Gas", "On foot; gas at the wheel with Keyboard driving.", "W", "W"),
    c("Movement", "move_down", &["movedown"], "Move backward / Brake", "On foot; brake and reverse at the wheel with Keyboard driving.", "S", "S"),
    c("Movement", "move_left", &["moveleft"], "Move left / Steer left", "Strafe left, or steer left in a vehicle.", "A", "A"),
    c("Movement", "move_right", &["moveright"], "Move right / Steer right", "Strafe right, or steer right in a vehicle.", "D", "D"),
    c("Movement", "walk", &[], "Walk (hold)", "Hold to shorten the left stick (walk_scale).", "none", "G"),
    c("Actions", "sprint", &["a"], "Jump / Confirm (A)", "The game's A button.", "Shift", "Space"),
    c("Actions", "confirm", &[], "Confirm (A)", "A second key for A in menus.", "Enter", "Enter"),
    c("Actions", "jump", &["x"], "Melee (X)", "The game's X button.", "Space", "B"),
    c("Actions", "reload", &["b"], "Crouch / Back (B)", "The game's B button.", "R", "Ctrl"),
    c("Actions", "cancel", &[], "Cancel (B)", "A second key for B in menus.", "Backspace", "Backspace"),
    c("Actions", "enter_vehicle", &["y"], "Enter / Hijack (Y)", "Xbox Y: enter, hijack or exit vehicles.", "F", "F, E"),
    c("Actions", "interact", &[], "Interact (D-pad Right)", "Context interact action.", "E", "none"),
    c("Actions", "weapon_wheel", &["lb"], "Weapon wheel (LB)", "Hold to open the weapon and item wheel.", "Tab", "Tab"),
    c("Actions", "cover", &["rb"], "Cover / Next panel (RB)", "Take cover; switch inventory panels with the wheel held.", "Q", "Q, Mouse3"),
    c("Actions", "crouch", &["ls"], "Sprint / Horn (LS)", "Left stick click.", "Ctrl", "Shift"),
    c("Actions", "look_behind", &["rs"], "Look behind (RS)", "Right stick click.", "C", "C"),
    c("Actions", "focus", &[], "Focus / Special (LS+RS)", "Presses both stick clicks at once.", "CapsLock", "CapsLock"),
    c("Actions", "right_stick_mouse", &["rightstickmouse"], "Mouse → Right stick", "Hold to steer the right stick with the mouse (carjacking, lockpicking).", "Alt", "Alt"),
    c("Menus", "menu", &["start"], "Pause / Menu (Start)", "Open the pause menu.", "Esc", "Esc"),
    c("Menus", "pause", &[], "Pause", "A second key for the pause menu.", "P", "P"),
    c("Menus", "view", &["back", "select"], "Camera / View (Back)", "Change camera, open the map view.", "V", "V, M"),
    c("Menus", "map", &[], "Map", "A second key for the map.", "M", "none"),
    c("D-pad and triggers", "dpad_up", &["dpadup"], "D-pad Up (Phone)", "", "Up", "Up, T"),
    c("D-pad and triggers", "dpad_down", &["dpaddown"], "D-pad Down", "", "Down", "Down"),
    c("D-pad and triggers", "dpad_left", &["dpadleft"], "D-pad Left", "", "Left", "Left"),
    c("D-pad and triggers", "dpad_right", &["dpadright"], "D-pad Right", "", "Right", "Right"),
    c("D-pad and triggers", "shoot_key", &["rt"], "Shoot fallback (RT)", "A key for RT besides the left mouse button.", "X", "X"),
    c("D-pad and triggers", "aim_key", &["lt"], "Aim fallback (LT)", "A key for LT besides the right mouse button.", "Z", "Z"),
    c("Vehicles", "handbrake", &[], "Driving handbrake (A)", "With Keyboard driving on.", "Space", "Space"),
    c("Vehicles", "horn", &[], "Horn (in vehicle)", "Held at the wheel with Keyboard driving.", "none", "G"),
    c("Vehicles", "radio_wheel", &[], "Radio / vehicle menu", "Held at the wheel with Keyboard driving.", "none", "Q"),
    c("Vehicles", "headlights", &[], "Headlights", "Held at the wheel with Keyboard driving.", "none", "H"),
    c("Puzzles", "left_stick_drag", &[], "Puzzle drag: left stick (hold)", "Hold and move the mouse to place the left stick.", "none", "Mouse4"),
    c("Puzzles", "right_stick_drag", &[], "Puzzle drag: right stick (hold)", "Hold and move the mouse when a puzzle shows the R stick icon.", "none", "R, Mouse5"),
    c("Aircraft", "flight_throttle_up", &["flightthrottleup"], "Throttle up / climb", "Pilot seat only.", "none", "W, NumAdd"),
    c("Aircraft", "flight_throttle_down", &["flightthrottledown"], "Throttle down / descend", "Pilot seat only.", "none", "S, NumSubtract"),
    c("Aircraft", "flight_yaw_left", &["flightyawleft"], "Yaw left", "Pilot seat only.", "none", "A, Num7"),
    c("Aircraft", "flight_yaw_right", &["flightyawright"], "Yaw right", "Pilot seat only.", "none", "D, Num9"),
    c("Aircraft", "flight_pitch_down", &["flightpitchdown"], "Pitch forward (nose down)", "Pilot seat only.", "none", "Num8, I"),
    c("Aircraft", "flight_pitch_up", &["flightpitchup"], "Pitch back (nose up)", "Pilot seat only.", "none", "Num5, K"),
    c("Aircraft", "flight_roll_left", &["flightrollleft"], "Roll left", "Pilot seat only.", "none", "Num4, J"),
    c("Aircraft", "flight_roll_right", &["flightrollright"], "Roll right", "Pilot seat only.", "none", "Num6, L"),
    c("Aircraft", "flight_fire", &["flightfire"], "Fire (aircraft weapons)", "Pilot seat only.", "none", "Space, Num0"),
    c("Aircraft", "flight_gear", &["flightgear"], "Landing gear", "Pilot seat only.", "none", "G"),
];

pub struct Opt {
    pub key: &'static str,
    pub label: &'static str,
    pub about: &'static str,
    /// `toggle` writes 0 or 1; `number` a value within the range.
    pub number: Option<(f32, f32)>,
    pub default: &'static str,
}

#[rustfmt::skip]
pub const OPTIONS: &[Opt] = &[
    Opt { key: "sensitivity", label: "Mouse sensitivity", about: "Look speed. 1.0 is the default.", number: Some((0.05, 10.0)), default: "1.0" },
    Opt { key: "ads_sensitivity", label: "Aim sensitivity", about: "Look speed multiplier while aiming (0.1 to 2.0).", number: Some((0.1, 2.0)), default: "1.0" },
    Opt { key: "invert_y", label: "Invert Y axis", about: "Mouse up looks down.", number: None, default: "0" },
    Opt { key: "wheel_invert", label: "Invert scroll wheel", about: "Swap the wheel's cycle direction.", number: None, default: "0" },
    Opt { key: "keyboard_driving", label: "Keyboard driving", about: "At the wheel the movement keys are gas, brake and steering.", number: None, default: "1" },
    Opt { key: "vehicle_auto_center", label: "Vehicle camera auto-center", about: "Off keeps the camera where you left it.", number: None, default: "1" },
    Opt { key: "lmb_melee", label: "Left click punches", about: "Unarmed on foot, the left mouse button also punches.", number: None, default: "0" },
    Opt { key: "flight_mouse", label: "Mouse flies aircraft", about: "With flight keys bound, the mouse sets pitch and roll in the pilot seat.", number: None, default: "0" },
    Opt { key: "walk_scale", label: "Walk speed", about: "How far the walk key shortens the stick (0.1 to 0.95).", number: Some((0.1, 0.95)), default: "0.4" },
    Opt { key: "stick_drag_range", label: "Puzzle drag range", about: "Mouse counts from the centre to a full stick (50 to 5000).", number: Some((50.0, 5000.0)), default: "400" },
];

const NAMED: &[(&str, &[&str])] = &[
    ("Mouse1", &["LMB", "LEFTMOUSE"]),
    ("Mouse2", &["RMB", "RIGHTMOUSE"]),
    ("Mouse3", &["MMB"]),
    ("Mouse4", &["XBUTTON1"]),
    ("Mouse5", &["XBUTTON2"]),
    ("Space", &["SPACEBAR"]),
    ("Shift", &[]),
    ("LShift", &["LEFT_SHIFT", "LEFTSHIFT"]),
    ("RShift", &["RIGHT_SHIFT", "RIGHTSHIFT"]),
    ("Ctrl", &["CONTROL"]),
    ("LCtrl", &["LCONTROL", "LEFT_CTRL", "LEFTCTRL"]),
    ("RCtrl", &["RCONTROL", "RIGHT_CTRL", "RIGHTCTRL"]),
    ("Alt", &["MENU"]),
    ("LAlt", &["LMENU", "LEFT_ALT", "LEFTALT"]),
    ("RAlt", &["RMENU", "RIGHT_ALT", "RIGHTALT"]),
    ("Tab", &[]),
    ("Enter", &["RETURN"]),
    ("Esc", &["ESCAPE"]),
    ("Backspace", &["BACK"]),
    ("Up", &["ARROW_UP"]),
    ("Down", &["ARROW_DOWN"]),
    ("Left", &["ARROW_LEFT"]),
    ("Right", &["ARROW_RIGHT"]),
    ("CapsLock", &["CAPS"]),
    ("Insert", &["INS"]),
    ("Delete", &["DEL"]),
    ("Home", &[]),
    ("End", &[]),
    ("PageUp", &["PGUP"]),
    ("PageDown", &["PGDN"]),
    ("NumMultiply", &["NUMPADMULTIPLY", "NUM*"]),
    ("NumAdd", &["NUMPADADD", "NUMPLUS", "NUM+"]),
    ("NumSubtract", &["NUMPADSUBTRACT", "NUMMINUS", "NUM-"]),
    ("NumDecimal", &["NUMPADDECIMAL", "NUM."]),
    ("NumDivide", &["NUMPADDIVIDE", "NUM/"]),
    ("Minus", &["-"]),
    ("Equals", &["PLUS", "="]),
    ("Comma", &[","]),
    ("Period", &["DOT", "."]),
    ("Slash", &["/"]),
    ("Semicolon", &[";"]),
    ("LBracket", &["["]),
    ("RBracket", &["]"]),
    ("Backslash", &["\\"]),
    ("Grave", &["TILDE", "`"]),
    ("Quote", &["'"]),
];

/// One key or button name as the engine reads it, in its usual spelling.
pub fn normalize_token(token: &str) -> Option<String> {
    let t = token.trim();
    let upper = t.to_ascii_uppercase();
    if upper.len() == 1 && upper.as_bytes()[0].is_ascii_alphanumeric() {
        return Some(upper);
    }
    if let Some(hex) = upper.strip_prefix("0X") {
        return u8::from_str_radix(hex, 16)
            .ok()
            .filter(|n| (1..255).contains(n))
            .map(|n| format!("0x{n:02X}"));
    }
    if let Some(n) = upper.strip_prefix('F').and_then(|r| r.parse::<u8>().ok())
        && (1..=12).contains(&n)
        && upper.len() <= 3
    {
        return Some(format!("F{n}"));
    }
    if let Some(d) = upper
        .strip_prefix("NUMPAD")
        .or_else(|| upper.strip_prefix("NUM"))
        && d.len() == 1
        && d.as_bytes()[0].is_ascii_digit()
    {
        return Some(format!("Num{d}"));
    }
    NAMED
        .iter()
        .find(|(name, aliases)| name.eq_ignore_ascii_case(&upper) || aliases.contains(&upper.as_str()))
        .map(|(name, _)| (*name).to_owned())
}

/// A list such as `F, E` as normalised names, or an empty list for `none`.
pub fn normalize_list(text: &str) -> Result<Vec<String>, String> {
    let t = text.trim();
    if t.is_empty() || t.eq_ignore_ascii_case("none") || t.eq_ignore_ascii_case("unbound") {
        return Ok(Vec::new());
    }
    let mut out: Vec<String> = Vec::new();
    for part in t.split(',') {
        let name = normalize_token(part).ok_or_else(|| format!("{} is not a key name", part.trim()))?;
        if !out.contains(&name) {
            out.push(name);
        }
    }
    if out.len() > 4 {
        return Err("Bind at most four keys to one action".into());
    }
    Ok(out)
}

#[derive(Serialize)]
pub struct Bind {
    pub key: &'static str,
    pub section: &'static str,
    pub label: &'static str,
    pub about: &'static str,
    pub value: String,
    pub modern: &'static str,
    pub classic: &'static str,
    /// The file has a line for it.
    pub set: bool,
}

#[derive(Serialize)]
pub struct OptValue {
    pub key: &'static str,
    pub label: &'static str,
    pub about: &'static str,
    pub value: String,
    pub default: &'static str,
    pub min: Option<f32>,
    pub max: Option<f32>,
}

#[derive(Serialize)]
pub struct State {
    pub path: PathBuf,
    pub exists: bool,
    pub profile: String,
    pub binds: Vec<Bind>,
    pub options: Vec<OptValue>,
    /// Keys given to more than one action.
    pub conflicts: Vec<String>,
}

fn names(c: &Control) -> Vec<&'static str> {
    // The engine reads legacy names first, except for these.
    let canonical_first = matches!(c.key, "menu" | "view") || c.key.starts_with("flight_");
    let mut out = Vec::new();
    if canonical_first {
        out.push(c.key);
    }
    out.extend(c.aliases);
    if !canonical_first {
        out.push(c.key);
    }
    out
}

/// The name of the line that decides the control: the first the file has.
fn effective_name(ini: &Ini, c: &Control) -> Option<&'static str> {
    names(c).into_iter().find(|n| ini.get(n).is_some())
}

/// Where the engine finds `controls.ini`, first to last.
pub fn candidates(root: &Path, saves: &Path) -> Vec<PathBuf> {
    vec![
        root.join("controls.ini"),
        root.join("data").join(crate::paths::TITLE_ID).join("controls.ini"),
        root.join("bin").join("controls.ini"),
        saves.join("controls.ini"),
    ]
}

pub fn find(root: &Path, saves: &Path) -> (PathBuf, bool) {
    let list = candidates(root, saves);
    match list.iter().find(|p| p.is_file()) {
        Some(p) => (p.clone(), true),
        None => (list[0].clone(), false),
    }
}

pub fn decode(bytes: &[u8]) -> String {
    let utf16 = |rest: &[u8], word: fn([u8; 2]) -> u16| {
        char::decode_utf16(rest.as_chunks::<2>().0.iter().map(|c| word(*c)))
            .map(|c| c.unwrap_or('\u{FFFD}'))
            .collect()
    };
    match bytes {
        [0xFF, 0xFE, rest @ ..] => utf16(rest, u16::from_le_bytes),
        [0xFE, 0xFF, rest @ ..] => utf16(rest, u16::from_be_bytes),
        _ => String::from_utf8_lossy(bytes).into_owned(),
    }
}

fn load_ini(path: &Path) -> Result<Ini, String> {
    match std::fs::read(path) {
        Ok(bytes) => Ok(Ini::parse(&decode(&bytes))),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Ini::default()),
        Err(e) => Err(format!("Cannot read {}: {e}", path.display())),
    }
}

pub fn state(path: &Path) -> Result<State, String> {
    let ini = load_ini(path)?;
    let binds: Vec<Bind> = CONTROLS
        .iter()
        .map(|c| {
            let name = effective_name(&ini, c);
            let value = match name.and_then(|n| ini.get(n)) {
                Some(v) => normalize_list(v).map_or_else(|_| v.to_owned(), |l| join(&l)),
                None => c.modern.to_owned(),
            };
            Bind {
                key: c.key,
                section: c.section,
                label: c.label,
                about: c.about,
                value,
                modern: c.modern,
                classic: c.classic,
                set: name.is_some(),
            }
        })
        .collect();
    let options = OPTIONS
        .iter()
        .map(|o| OptValue {
            key: o.key,
            label: o.label,
            about: o.about,
            value: ini
                .get(o.key)
                .map_or_else(|| o.default.to_owned(), |v| option_text(o, v)),
            default: o.default,
            min: o.number.map(|n| n.0),
            max: o.number.map(|n| n.1),
        })
        .collect();
    Ok(State {
        path: path.to_path_buf(),
        exists: path.is_file(),
        profile: ini.get("profile").unwrap_or("").to_ascii_lowercase(),
        conflicts: conflicts(&binds),
        binds,
        options,
    })
}

fn option_text(o: &Opt, raw: &str) -> String {
    if o.number.is_some() {
        return raw.trim().to_owned();
    }
    match raw.trim().to_ascii_lowercase().as_str() {
        "1" | "true" | "on" | "yes" => "1".into(),
        "0" | "false" | "off" | "no" => "0".into(),
        other => other.to_owned(),
    }
}

fn join(list: &[String]) -> String {
    if list.is_empty() {
        "none".into()
    } else {
        list.join(", ")
    }
}

/// Keys that two actions share. The engine lets some pairs coexist (a
/// vehicle key and an on-foot key), so this only warns.
fn conflicts(binds: &[Bind]) -> Vec<String> {
    let mut seen: Vec<(String, &'static str)> = Vec::new();
    let mut out = Vec::new();
    for b in binds {
        // Aircraft and vehicle keys replace the on-foot action while in use.
        if matches!(b.section, "Aircraft" | "Vehicles" | "Puzzles") {
            continue;
        }
        for k in normalize_list(&b.value).unwrap_or_default() {
            if let Some((_, other)) = seen.iter().find(|(n, _)| *n == k) {
                let line = format!("{k} is bound to both {other} and {}", b.label);
                if !out.contains(&line) {
                    out.push(line);
                }
            } else {
                seen.push((k, b.label));
            }
        }
    }
    out
}

/// Sets bindings and options (`key`, new text) in the file, keeping every
/// other line. Nothing is written when any value is invalid.
pub fn apply(
    path: &Path,
    backups: &Path,
    changes: &[(String, String)],
    profile: Option<&str>,
) -> Result<(), String> {
    let mut ini = load_ini(path)?;
    let before = ini.text();
    let mut binding_changed = false;
    for (key, value) in changes {
        if let Some(c) = CONTROLS.iter().find(|c| c.key == key) {
            let list = normalize_list(value)?;
            let name = effective_name(&ini, c).unwrap_or(c.key);
            let new = join(&list);
            if ini.get(name).is_none_or(|old| join(&normalize_list(old).unwrap_or_default()) != new) {
                binding_changed = true;
            }
            ini.set(name, &new, None);
        } else if let Some(o) = OPTIONS.iter().find(|o| o.key == key) {
            let text = match o.number {
                Some((lo, hi)) => {
                    let n: f32 = value.trim().parse().map_err(|_| format!("{} needs a number", o.label))?;
                    if !n.is_finite() || n < lo || n > hi {
                        return Err(format!("{} must be between {lo} and {hi}", o.label));
                    }
                    format!("{}", (n * 10000.0).round() / 10000.0)
                }
                None => match value.as_str() {
                    "0" | "1" => value.clone(),
                    _ => return Err(format!("{} is on or off", o.label)),
                },
            };
            ini.set(key, &text, None);
        } else {
            return Err(format!("Unknown control {key}"));
        }
    }
    match profile {
        Some(p) if matches!(p, "classic" | "modern" | "custom") => ini.set("profile", p, None),
        Some(_) => return Err("Unknown profile".into()),
        None if binding_changed => ini.set("profile", "custom", None),
        None => {}
    }
    if ini.text() == before {
        return Ok(());
    }
    config::backup_file(path, backups)?;
    config::write_atomic(path, ini.text().as_bytes())
}

/// The changes that make one of the two built-in layouts.
pub fn preset(id: &str) -> Result<Vec<(String, String)>, String> {
    let pick = |c: &Control| match id {
        "classic" => Ok(c.classic),
        "modern" => Ok(c.modern),
        _ => Err("Unknown layout".to_owned()),
    };
    CONTROLS
        .iter()
        .map(|c| pick(c).map(|v| (c.key.to_owned(), v.to_owned())))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::TempDir;
    use std::fs;

    #[test]
    fn key_names_are_normalised_the_way_the_engine_reads_them() {
        assert_eq!(normalize_token(" w ").as_deref(), Some("W"));
        assert_eq!(normalize_token("lmb").as_deref(), Some("Mouse1"));
        assert_eq!(normalize_token("numpad5").as_deref(), Some("Num5"));
        assert_eq!(normalize_token("NUM+").as_deref(), Some("NumAdd"));
        assert_eq!(normalize_token("f12").as_deref(), Some("F12"));
        assert_eq!(normalize_token("0xc0").as_deref(), Some("0xC0"));
        assert!(normalize_token("F13").is_none());
        assert!(normalize_token("0x00").is_none());
        assert!(normalize_token("banana").is_none());
        assert_eq!(normalize_list("F, e ,f").unwrap(), ["F", "E"]);
        assert!(normalize_list("none").unwrap().is_empty());
        assert!(normalize_list("A, B, C, D, E").is_err());
        assert!(normalize_list("A, nonsense").is_err());
    }

    #[test]
    fn every_built_in_layout_value_is_valid() {
        for c in CONTROLS {
            for v in [c.modern, c.classic] {
                assert!(normalize_list(v).is_ok(), "{}: {v}", c.key);
            }
        }
        let keys: Vec<_> = CONTROLS.iter().map(|c| c.key).collect();
        let mut sorted = keys.clone();
        sorted.sort();
        sorted.dedup();
        assert_eq!(keys.len(), sorted.len());
    }

    #[test]
    fn classic_layout_matches_the_shipped_example_file() {
        let example = include_str!("../../../docs/controls.example.ini");
        let ini = Ini::parse(example);
        for c in CONTROLS {
            // The example leaves out `confirm`-like duplicates it does not bind and
            // keeps the aircraft keys commented; the rest must agree.
            if let Some(v) = ini.get(c.key) {
                let a = normalize_list(v).unwrap();
                let b = normalize_list(c.classic).unwrap();
                assert_eq!(a, b, "{}", c.key);
            }
        }
    }

    #[test]
    fn saving_changes_one_line_and_keeps_the_rest() {
        let dir = TempDir::new("controls");
        let path = dir.path().join("controls.ini");
        let original = "; mine\r\nprofile = classic\r\nsensitivity = 1.0\r\nmove_up = W\r\nodd_key = 7\r\nA = Shift\r\n";
        fs::write(&path, original).unwrap();
        apply(
            &path,
            &dir.path().join("b"),
            &[
                ("move_up".into(), "w, up".into()),
                ("sprint".into(), "Space".into()),
                ("invert_y".into(), "1".into()),
                ("sensitivity".into(), "2.5".into()),
            ],
            None,
        )
        .unwrap();
        let text = fs::read_to_string(&path).unwrap();
        assert!(text.contains("; mine\r\n"));
        assert!(text.contains("move_up = W, Up\r\n"));
        // `sprint` is also called `a`, and that line is the one the engine reads.
        assert!(text.contains("A = Space\r\n"), "{text}");
        assert!(!text.contains("sprint ="));
        assert!(text.contains("odd_key = 7"));
        assert!(text.contains("invert_y = 1"));
        assert!(text.contains("sensitivity = 2.5"));
        assert!(text.contains("profile = custom"));
        assert_eq!(fs::read_dir(dir.path().join("b")).unwrap().count(), 1);
        let s = state(&path).unwrap();
        assert_eq!(s.binds.iter().find(|b| b.key == "sprint").unwrap().value, "Space");
        assert_eq!(s.profile, "custom");
    }

    #[test]
    fn invalid_values_write_nothing() {
        let dir = TempDir::new("controls-bad");
        let path = dir.path().join("controls.ini");
        for bad in [
            ("move_up", "banana"),
            ("sensitivity", "50"),
            ("sensitivity", "abc"),
            ("invert_y", "maybe"),
            ("walk_scale", "1.5"),
            ("nope", "1"),
        ] {
            let r = apply(&path, &dir.path().join("b"), &[("walk".into(), "G".into()), (bad.0.into(), bad.1.into())], None);
            assert!(r.is_err(), "{bad:?}");
        }
        assert!(!path.exists());
    }

    #[test]
    fn a_layout_preset_sets_every_binding_and_the_profile() {
        let dir = TempDir::new("controls-preset");
        let path = dir.path().join("controls.ini");
        apply(&path, &dir.path().join("b"), &preset("classic").unwrap(), Some("classic")).unwrap();
        let s = state(&path).unwrap();
        assert_eq!(s.profile, "classic");
        assert_eq!(s.binds.iter().find(|b| b.key == "jump").unwrap().value, "B");
        assert!(s.binds.iter().all(|b| b.set));
        assert!(preset("weird").is_err());
    }

    #[test]
    fn shared_keys_are_reported_but_vehicle_keys_may_overlap() {
        let dir = TempDir::new("controls-conflict");
        let path = dir.path().join("controls.ini");
        fs::write(&path, "move_up = W\r\nmove_down = W\r\nhorn = W\r\n").unwrap();
        let s = state(&path).unwrap();
        assert_eq!(s.conflicts.len(), 1);
        assert!(s.conflicts[0].starts_with("W is bound to both"));
    }

    #[test]
    fn utf16_files_are_read() {
        let mut bytes = vec![0xFF, 0xFE];
        for u in "move_up = X\r\n".encode_utf16() {
            bytes.extend(u.to_le_bytes());
        }
        let dir = TempDir::new("controls-u16");
        let path = dir.path().join("controls.ini");
        fs::write(&path, bytes).unwrap();
        assert_eq!(state(&path).unwrap().binds[0].value, "X");
    }
}
