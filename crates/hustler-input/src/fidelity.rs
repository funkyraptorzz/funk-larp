//! The keys of a player who comes from Fidelity: its `controls.ini` as a `bindings.ini` of ours.
//!
//! The two name different things. There an action is a button of the pad by the game's own first layout (`sprint` is A, which jumps), here it is what a
//! player calls it, whatever layout the game has. So what is made here says `AutoPadLayout = 0`: every key sends the button it has there. The keys and
//! the rules for what a file leaves out are Fidelity's (`gameinput/mouse.rs`).
use std::collections::HashMap;

use crate::mnk::{self, PromptMode};
use crate::vehicle::AutoCenterMode;

type Entries = HashMap<String, String>;

/// A line of theirs that gives keys: the names it may have, and its key in a file that does not have it.
type Line = (&'static [&'static str], Option<u8>);

/// An action of ours, the lines of theirs that are the same, and the key that always does it there.
struct Same {
    ours: &'static str,
    lines: &'static [Line],
    always: Option<u8>,
}

const fn same(ours: &'static str, lines: &'static [Line]) -> Same {
    Same { ours, lines, always: None }
}

const fn and_always(ours: &'static str, lines: &'static [Line], key: u8) -> Same {
    Same { ours, lines, always: Some(key) }
}

const ON_FOOT: [Same; 24] = [
    same("MoveUp", &[(&["moveup", "move_up"], Some(b'W'))]),
    same("MoveDown", &[(&["movedown", "move_down"], Some(b'S'))]),
    same("MoveLeft", &[(&["moveleft", "move_left"], Some(b'A'))]),
    same("MoveRight", &[(&["moveright", "move_right"], Some(b'D'))]),
    same("RT", &[(&["rt", "shoot_key"], Some(b'X'))]),
    same("LT", &[(&["lt", "aim_key"], Some(b'Z'))]),
    same("A", &[(&["a", "sprint"], Some(0x10)), (&["confirm"], Some(0x0D))]),
    same("B", &[(&["b", "reload"], Some(b'R')), (&["cancel"], Some(0x08))]),
    same("X", &[(&["x", "jump"], Some(0x20)), (&["melee"], None)]),
    same("Y", &[(&["y", "enter_vehicle"], Some(b'F'))]),
    same("LB", &[(&["lb", "weapon_wheel"], Some(0x09))]),
    same("RB", &[(&["rb", "cover"], Some(b'Q'))]),
    same("LS", &[(&["ls", "crouch"], Some(0x11))]),
    same("RS", &[(&["rs", "look_behind"], Some(b'C'))]),
    same("Focus", &[(&["focus"], Some(0x14))]),
    same("Menu", &[(&["menu", "start"], Some(0x1B)), (&["pause"], Some(b'P')), (&["map"], Some(b'M'))]),
    same("View", &[(&["view", "back", "select"], Some(b'V'))]),
    and_always("DpadUp", &[(&["dpadup", "dpad_up"], Some(0x26))], b'1'),
    and_always("DpadDown", &[(&["dpaddown", "dpad_down"], Some(0x28))], b'2'),
    and_always("DpadLeft", &[(&["dpadleft", "dpad_left"], Some(0x25))], b'3'),
    and_always("DpadRight", &[(&["interact"], Some(b'E')), (&["dpadright", "dpad_right"], Some(0x27))], b'4'),
    same("RightStickMouse", &[(&["rightstickmouse", "right_stick_mouse"], Some(0x12)), (&["right_stick_drag"], None)]),
    same("LeftStickMouse", &[(&["left_stick_drag"], None)]),
    same("Walk", &[(&["walk"], None)]),
];

const AT_THE_WHEEL: [Same; 4] = [
    same("Handbrake", &[(&["handbrake"], Some(0x20))]),
    same("Horn", &[(&["horn"], None)]),
    same("Radio", &[(&["radio_wheel"], None)]),
    same("Headlights", &[(&["headlights"], None)]),
];

/// Without any of these a pilot has the pad's buttons there. Then ours stay as they are.
const IN_THE_AIR: [Same; 10] = [
    same("AircraftThrottleUp", &[(&["flight_throttle_up", "flightthrottleup"], None)]),
    same("AircraftThrottleDown", &[(&["flight_throttle_down", "flightthrottledown"], None)]),
    same("AircraftYawLeft", &[(&["flight_yaw_left", "flightyawleft"], None)]),
    same("AircraftYawRight", &[(&["flight_yaw_right", "flightyawright"], None)]),
    same("AircraftPitchForward", &[(&["flight_pitch_down", "flightpitchdown"], None)]),
    same("AircraftPitchBack", &[(&["flight_pitch_up", "flightpitchup"], None)]),
    same("AircraftRollLeft", &[(&["flight_roll_left", "flightrollleft"], None)]),
    same("AircraftRollRight", &[(&["flight_roll_right", "flightrollright"], None)]),
    same("AircraftFire", &[(&["flight_fire", "flightfire"], None)]),
    same("AircraftGear", &[(&["flight_gear", "flightgear"], None)]),
];

/// Its layout "Classic PC", which a player has there who never chose one.
const CLASSIC: [(&str, &str); 45] = [
    ("move_up", "W"),
    ("move_down", "S"),
    ("move_left", "A"),
    ("move_right", "D"),
    ("walk", "G"),
    ("sprint", "SPACE"),
    ("jump", "B"),
    ("crouch", "SHIFT"),
    ("reload", "CTRL"),
    ("enter_vehicle", "F, E"),
    ("interact", "none"),
    ("weapon_wheel", "TAB"),
    ("cover", "Q, MOUSE3"),
    ("look_behind", "C"),
    ("focus", "CAPSLOCK"),
    ("confirm", "ENTER"),
    ("cancel", "BACKSPACE"),
    ("view", "V, M"),
    ("menu", "ESC"),
    ("pause", "P"),
    ("map", "none"),
    ("dpad_up", "UP, T"),
    ("dpad_down", "DOWN"),
    ("dpad_left", "LEFT"),
    ("dpad_right", "RIGHT"),
    ("aim_key", "Z"),
    ("shoot_key", "X"),
    ("handbrake", "SPACE"),
    ("right_stick_mouse", "ALT"),
    ("horn", "G"),
    ("radio_wheel", "Q"),
    ("headlights", "H"),
    ("left_stick_drag", "MOUSE4"),
    ("right_stick_drag", "R, MOUSE5"),
    ("flight_throttle_up", "W, NUMADD"),
    ("flight_throttle_down", "S, NUMSUBTRACT"),
    ("flight_yaw_left", "A, NUM7"),
    ("flight_yaw_right", "D, NUM9"),
    ("flight_pitch_down", "NUM8, I"),
    ("flight_pitch_up", "NUM5, K"),
    ("flight_roll_left", "NUM4, J"),
    ("flight_roll_right", "NUM6, L"),
    ("flight_fire", "SPACE, NUM0"),
    ("flight_gear", "G"),
    // (Not a key: what this layout has if its file does not say.)
    ("keyboard_driving", "1"),
];

/// What that layout was in earlier versions, where it was something else. Fidelity takes a file of those for the one above.
const CLASSIC_BEFORE: [&[(&str, &str)]; 4] = [
    &[],
    &[("right_stick_drag", "MOUSE5")],
    &[("right_stick_drag", "MOUSE5"), ("cover", "Q"), ("jump", "MOUSE3, B")],
    &[("right_stick_drag", "MOUSE5"), ("cover", "Q"), ("jump", "none"), ("melee", "MOUSE3, B")],
];
const FLIGHT_BEFORE: [&[(&str, &str)]; 2] = [
    &[],
    &[
        ("flight_throttle_up", "NUMADD"),
        ("flight_throttle_down", "NUMSUBTRACT"),
        ("flight_yaw_left", "Q, NUM7"),
        ("flight_yaw_right", "E, NUM9"),
        ("flight_pitch_down", "W, NUM8"),
        ("flight_pitch_up", "S, NUM5"),
        ("flight_roll_left", "A, NUM4"),
        ("flight_roll_right", "D, NUM6"),
    ],
];

fn all_lines() -> impl Iterator<Item = &'static Line> {
    ON_FOOT.iter().chain(&AT_THE_WHEEL).chain(&IN_THE_AIR).flat_map(|same| same.lines)
}

fn gives_keys(name: &str) -> bool {
    all_lines().any(|(names, _)| names.contains(&name))
}

/// As it is read there: names in any case, comments after `;` or `#`, sections of no meaning, and a line without a value is none.
fn entries(text: &str) -> Entries {
    let lines = text.trim_start_matches('\u{FEFF}').lines().filter_map(|line| {
        let (name, value) = line.split([';', '#']).next()?.split_once('=')?;
        let (name, value) = (name.trim().to_ascii_lowercase(), value.trim());
        (!name.is_empty() && !name.starts_with('[') && !value.is_empty()).then(|| (name, value.to_owned()))
    });
    lines.collect()
}

/// The keys of one line. A key that is not understood is left out; if that leaves nothing, it is as if the line were not there.
fn keys_of(of: &Entries, &(names, usual): &Line) -> Vec<u8> {
    for value in names.iter().filter_map(|&name| of.get(name)) {
        if ["none", "unbound"].iter().any(|none| value.eq_ignore_ascii_case(none)) {
            return Vec::new();
        }
        let keys: Vec<u8> = value.split(',').filter_map(mnk::key).collect();
        if !keys.is_empty() {
            return keys;
        }
    }
    usual.into_iter().collect()
}

fn keys(of: &Entries, same: &Same) -> Vec<u8> {
    let mut all = Vec::new();
    for vk in same.lines.iter().flat_map(|line| keys_of(of, line)).chain(same.always) {
        if !all.contains(&vk) {
            all.push(vk);
        }
    }
    all
}

/// The file is its "Classic PC" layout, perhaps of an earlier version, and not something that the player made of it.
fn is_classic(of: &Entries) -> bool {
    let named = of.get("profile").map(|name| name.to_ascii_lowercase());
    if !matches!(named.as_deref(), None | Some("classic")) {
        return false;
    }
    if !of.keys().any(|name| gives_keys(name)) {
        return true;
    }
    let all = |of: &Entries| ON_FOOT.iter().chain(&AT_THE_WHEEL).chain(&IN_THE_AIR).map(|same| keys(of, same)).collect::<Vec<_>>();
    CLASSIC_BEFORE.iter().flat_map(|keys| FLIGHT_BEFORE.map(|flight| (*keys, flight))).any(|(keys, flight)| {
        let was: Entries = CLASSIC.iter().chain(keys).chain(flight).map(|&(name, value)| (name.to_owned(), value.to_owned())).collect();
        // (These came later: a file without them has them.)
        let later = was.iter().filter(|(name, _)| name.starts_with("flight_") || name.ends_with("_drag"));
        let missing = later.filter(|(name, _)| !all_lines().any(|(names, _)| names.contains(&&***name) && names.iter().any(|&other| of.contains_key(other))));
        let now = of.iter().chain(missing).map(|(name, value)| (name.clone(), value.clone())).collect();
        all(&now) == all(&was)
    })
}

fn list(value: &str) -> Vec<Option<u8>> {
    value.split(',').map(mnk::key).collect()
}

fn on(value: &str) -> bool {
    ["1", "true", "on"].iter().any(|on| value.trim().eq_ignore_ascii_case(on))
}

fn names(keys: &[u8]) -> String {
    if keys.is_empty() { "none".to_owned() } else { keys.iter().map(|&vk| mnk::vk_name(vk)).collect::<Vec<_>>().join(", ") }
}

/// Our file for a player who has `controls` there (`None`: no such file, and so its usual keys). `switch`: what the environment says, for options that
/// are switches there as well; the file counts more.
pub fn bindings(controls: Option<&str>, switch: impl Fn(&str) -> Option<String>) -> String {
    let mut of = entries(controls.unwrap_or_default());
    if is_classic(&of) {
        of.retain(|name, _| !gives_keys(name));
        for (name, value) in CLASSIC {
            of.entry(name.to_owned()).or_insert_with(|| value.to_owned());
        }
    }
    let said = |name: &str, variable: &str| of.get(name).cloned().or_else(|| Some(variable).filter(|name| !name.is_empty()).and_then(&switch));

    let mut ours: Vec<(&str, String)> = vec![("AutoPadLayout", "0".to_owned())];
    let mut on_foot: Vec<(&str, Vec<u8>)> = ON_FOOT.iter().map(|same| (same.ours, keys(&of, same))).collect();
    if !of.contains_key("walk")
        && let Some(walk) = switch("LARP_WALK_KEY")
    {
        on_foot.iter_mut().filter(|(name, _)| *name == "Walk").for_each(|(_, keys)| *keys = list(&walk).into_iter().flatten().collect());
    }
    // The mouse shoots and aims, unless another of its buttons does; its other buttons are the pad's until somebody needs them.
    for (trigger, button) in [("RT", 1), ("LT", 2)] {
        let keys = on_foot.iter_mut().find(|(name, _)| *name == trigger).map(|(_, keys)| keys).expect("a line of the table");
        keys.truncate(1);
        if !keys.iter().any(|&vk| mnk::is_mouse_button(vk)) {
            keys.insert(0, button);
        }
    }
    for (action, button) in [("RS", 4), ("LB", 5), ("RB", 6)] {
        let used = on_foot.iter().any(|(name, keys)| !name.starts_with("Move") && keys.contains(&button));
        if !used {
            on_foot.iter_mut().filter(|(name, _)| *name == action).for_each(|(_, keys)| keys.push(button));
        }
    }
    // Ours have two keys that nothing there has, and a mouse button that aims at the wheel as on foot.
    for (action, vk) in [("QuickThrow", b'G'), ("SwitchShoulder", b'X')] {
        if on_foot.iter().any(|(_, keys)| keys.contains(&vk)) {
            ours.push((action, "none".to_owned()));
        }
    }
    let aims = on_foot.iter().find(|(name, _)| *name == "LT").and_then(|(_, keys)| keys.iter().copied().find(|&vk| mnk::is_mouse_button(vk)));
    ours.extend(aims.map(|vk| ("VehicleAim", mnk::vk_name(vk))));
    ours.extend(on_foot.iter().map(|(name, keys)| (*name, names(keys))));
    for same in &AT_THE_WHEEL {
        let keys = keys(&of, same);
        ours.push((same.ours, names(if same.ours == "Radio" { &keys } else { &keys[..keys.len().min(1)] })));
    }
    let in_the_air: Vec<_> = IN_THE_AIR.iter().map(|same| (same.ours, keys(&of, same))).collect();
    if in_the_air.iter().any(|(_, keys)| !keys.is_empty()) {
        ours.extend(in_the_air.iter().map(|(name, keys)| (*name, names(if *name == "AircraftGear" { &keys[..keys.len().min(1)] } else { keys }))));
    }

    let number = |name: &str, variable: &str| said(name, variable).and_then(|value| value.trim().parse::<f32>().ok()).filter(|v| v.is_finite());
    let speed = number("sensitivity", "").or_else(|| number("mouse_sensitivity", "LARP_MOUSE_SENS"));
    if let Some(speed) = speed.filter(|&speed| speed >= 0.01) {
        ours.push(("AimSensitivity", format!("{:.5}", speed * mnk::DEFAULT_AIM_SENSITIVITY)));
    }
    let driving = said("keyboard_driving", "LARP_KEYBOARD_DRIVING").is_some_and(|value| on(&value));
    let centre = said("vehicle_auto_center", "LARP_VEHICLE_AUTO_CENTER").and_then(|value| AutoCenterMode::parse(&value));
    ours.push(("KeyboardDriving", u8::from(driving).to_string()));
    ours.push(("VehicleAutoCenter", centre.unwrap_or(AutoCenterMode::On).as_str().to_owned()));
    for (option, name, variable) in [
        ("InvertY", "invert_y", "LARP_MOUSE_INVERT_Y"),
        ("WheelReversed", "wheel_invert", "LARP_WHEEL_SCROLL_INVERT"),
        ("ClickPunches", "lmb_melee", "LARP_LMB_MELEE"),
        ("MouseFlies", "flight_mouse", "LARP_FLIGHT_MOUSE"),
    ] {
        ours.extend(said(name, variable).filter(|value| on(value)).map(|_| (option, "1".to_owned())));
    }
    for (option, name, variable) in [
        ("WalkLength", "walk_scale", "LARP_WALK_SCALE"),
        ("AimFactor", "ads_sensitivity", "LARP_ADS_SENS"),
        ("StickMouseRange", "stick_drag_range", "LARP_STICK_DRAG_RANGE"),
    ] {
        ours.extend(number(name, variable).map(|value| (option, value.to_string())));
    }
    // (The map's: 2.5 there is as far as the pointer goes.)
    for (option, variable) in [("MapWheelReversed", "LARP_MAP_WHEEL_INVERT"), ("MapDragReversed", "LARP_MAP_DRAG_INVERT")] {
        ours.extend(switch(variable).filter(|value| value.trim() == "1").map(|_| (option, "1".to_owned())));
    }
    let far = switch("LARP_MAP_DRAG_SENS").and_then(|value| value.trim().parse::<f32>().ok()).filter(|far| far.is_finite());
    ours.extend(far.map(|far| ("MapDrag", (far / 2.5).clamp(0.02, 20.0).to_string())));
    let mouse = switch("LARP_MAP_MOUSE").unwrap_or_default().trim().to_ascii_lowercase();
    if matches!(&*mouse, "0" | "wheel") {
        ours.push(("MapMouse", mouse));
    }
    ours.extend(switch("LARP_PROMPTS").and_then(|value| PromptMode::parse(&value)).map(|prompts| ("Prompts", prompts.as_str().to_owned())));
    if switch("LARP_MOUSE_CAMERA").is_some_and(|value| value.trim().eq_ignore_ascii_case("stick")) {
        ours.push(("NativeAim", "0".to_owned()));
    }
    // (Pads only, or keys and mouse whatever the file says.)
    let who = switch("LARP_CONTROLS").unwrap_or_default().trim().to_ascii_lowercase();
    let file = of.get("enabled").is_none_or(|value| !["0", "false", "off"].iter().any(|off| value.eq_ignore_ascii_case(off)));
    let keys_and_mouse = match &*who {
        "pad" | "controller" | "gamepad" => false,
        "mnk" | "kbm" | "kb" | "mouse" | "keyboard" => true,
        _ => file,
    };
    if !keys_and_mouse {
        ours.push(("Enabled", "0".to_owned()));
    }

    let all = ours.iter().fold(mnk::DEFAULT_BINDINGS_INI.to_owned(), |text, (name, value)| mnk::upsert_ini_key(&text, name, &[], value));
    format!("# These are the keys of Fidelity's controls.ini, each for the button of the pad that it has there.\n{all}")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn line(text: &str, name: &str) -> String {
        let mut all = text.lines().filter_map(|line| line.split_once('=')).filter(|(known, _)| known.trim() == name).map(|(_, value)| value.trim());
        let value = all.next().unwrap_or("nowhere").to_owned();
        assert_eq!(all.next(), None, "{name} twice");
        value
    }

    fn no_switch(_: &str) -> Option<String> {
        None
    }

    #[test]
    fn who_never_chose_keys_has_its_usual_ones() {
        let ours = bindings(None, no_switch);
        for (name, keys) in [
            ("AutoPadLayout", "0"),
            ("A", "Space, Enter"),
            ("B", "Ctrl, Backspace"),
            ("X", "B"),
            ("Y", "F, E"),
            ("LB", "Tab"),
            ("RB", "Q, Mouse3"),
            ("LS", "Shift"),
            ("RS", "C"),
            ("Focus", "CapsLock"),
            ("Menu", "Esc, P"),
            ("View", "V, M"),
            ("DpadUp", "Up, T, 1"),
            ("DpadDown", "Down, 2"),
            ("DpadLeft", "Left, 3"),
            ("DpadRight", "Right, 4"),
            ("RT", "Mouse1, X"),
            ("LT", "Mouse2, Z"),
            ("MoveUp", "W"),
            ("Handbrake", "Space"),
            ("Horn", "G"),
            ("Radio", "Q"),
            ("Headlights", "H"),
            ("Walk", "G"),
            ("RightStickMouse", "Alt, R, Mouse5"),
            ("LeftStickMouse", "Mouse4"),
            ("AircraftThrottleUp", "W, NumAdd"),
            ("AircraftThrottleDown", "S, NumSubtract"),
            ("AircraftYawLeft", "A, Num7"),
            ("AircraftYawRight", "D, Num9"),
            ("AircraftPitchForward", "Num8, I"),
            ("AircraftPitchBack", "Num5, K"),
            ("AircraftRollLeft", "Num4, J"),
            ("AircraftRollRight", "Num6, L"),
            ("AircraftFire", "Space, Num0"),
            ("AircraftGear", "G"),
            ("QuickThrow", "none"),
            ("SwitchShoulder", "none"),
            ("VehicleAim", "Mouse2"),
            ("KeyboardDriving", "1"),
            ("VehicleAutoCenter", "on"),
            ("AimSensitivity", "0.0015"),
            ("LookUp", "I"),
        ] {
            assert_eq!(line(&ours, name), keys, "{name}");
        }
        assert_eq!([line(&ours, "Enabled"), line(&ours, "WalkLength")], ["nowhere"; 2]);
        // It is all understood, and it is what the same file has that says it.
        assert_eq!(mnk::lines_not_understood(&ours), Vec::<String>::new());
        let written = CLASSIC.iter().map(|(name, value)| format!("{name} = {value}\n")).collect::<String>();
        for same in ["", "profile = classic\r\n", "sensitivity = 1\n", &written] {
            let its = bindings(Some(same), no_switch);
            assert!(mnk::says_the_same(&its, &ours), "{same}\n{its}");
        }
    }

    #[test]
    fn an_earlier_classic_file_is_todays_and_one_that_was_changed_is_the_players() {
        let usual = bindings(None, no_switch);
        let without = |names: &[&str]| -> String {
            CLASSIC.iter().filter(|(name, _)| !names.iter().any(|gone| name.starts_with(gone))).map(|(name, value)| format!("{name} = {value}\n")).collect()
        };
        for before in [
            "profile = classic\n".to_owned() + &without(&["flight_", "left_stick_drag", "right_stick_drag"]),
            without(&["cover", "jump", "right_stick_drag"]) + "cover = Q\njump = Mouse3, B\nright_stick_drag = MOUSE5\n",
            without(&["cover", "jump", "right_stick_drag"]) + "cover = Q\njump = none\nmelee = MOUSE3,B\n",
            without(&["flight_"])
                + "flight_throttle_up = numadd\nflight_throttle_down = numsubtract\nflight_yaw_left = q, num7\nflight_yaw_right = e, num9\n\
                   flight_pitch_down = w, num8\nflight_pitch_up = s, num5\nflight_roll_left = a, num4\nflight_roll_right = d, num6\n",
        ] {
            assert!(mnk::says_the_same(&bindings(Some(&before), no_switch), &usual), "{before}");
        }
        let mine = bindings(Some(&("profile = classic\n".to_owned() + &without(&["look_behind"]) + "look_behind = N\n")), no_switch);
        assert_eq!((line(&mine, "RS"), line(&mine, "RB")), ("N".into(), "Q, Mouse3".into()));
    }

    #[test]
    fn a_players_own_file_with_all_it_leaves_out() {
        let ours = bindings(
            Some(
                "\u{feff}[keys]\r\nPROFILE = custom ; mine\r\nsprint = LSHIFT\r\nshoot_key = Mouse4 # thumb\r\nmelee = Num+, nonsense\r\ncover = nonsense\r\n\
                 horn = N, B\r\nflight_gear = none\r\nsensitivity = 2\r\ninvert_y = ON\r\nvehicle_auto_center = auto\r\nwalk_scale = 0.3\r\nenabled = off\r\n",
            ),
            |name| match name {
                "LARP_WALK_KEY" => Some("LAlt".into()),
                "LARP_MOUSE_SENS" => Some("9".into()),
                "LARP_PROMPTS" => Some("xbox".into()),
                "LARP_ADS_SENS" => Some("0.7".into()),
                "LARP_MAP_DRAG_SENS" => Some("5".into()),
                "LARP_MAP_MOUSE" => Some("Wheel".into()),
                "LARP_MAP_WHEEL_INVERT" => Some("1".into()),
                "LARP_MAP_DRAG_INVERT" => Some("0".into()),
                _ => None,
            },
        );
        for (name, keys) in [
            // (Shift jumps there as it does in Fidelity without a layout.)
            ("A", "LShift, Enter"),
            ("X", "Space, NumAdd"),
            ("RB", "Q, Mouse5"),
            ("RT", "Mouse4"),
            ("LT", "Mouse2, Z"),
            ("LB", "Tab"),
            ("RS", "C, Mouse3"),
            ("DpadRight", "E, Right, 4"),
            ("Menu", "Esc, P, M"),
            ("Horn", "N"),
            ("Walk", "LAlt"),
            ("LeftStickMouse", "none"),
            ("QuickThrow", "G"),
            ("SwitchShoulder", "X"),
            ("AircraftGear", "G"),
            ("AircraftYawLeft", "Q"),
            ("KeyboardDriving", "0"),
            ("VehicleAutoCenter", "auto"),
            ("AimSensitivity", "0.00300"),
            ("InvertY", "1"),
            ("WalkLength", "0.3"),
            ("AimFactor", "0.7"),
            ("MapDrag", "2"),
            ("MapMouse", "wheel"),
            ("MapWheelReversed", "1"),
            ("MapDragReversed", "nowhere"),
            ("Prompts", "xbox"),
            ("Enabled", "0"),
        ] {
            assert_eq!(line(&ours, name), keys, "{name}");
        }
        assert_eq!(mnk::lines_not_understood(&ours), Vec::<String>::new());
    }
}
