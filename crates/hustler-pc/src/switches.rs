//! Switches the player keeps in files of their own, so that nobody needs a command line for them: `env.ini`, a `LARP_NAME = value` a line, and
//! `options.ini`, as Fidelity's launcher writes it. Both lie beside `START.cmd` (the folder above the program's) or beside the program. What they say
//! goes into this process's environment before anything reads that. `env.ini` counts most: more than `options.ini`, and more than what the process was
//! started with; a name with nothing after its `=` takes the switch away. (The files and their rules are Fidelity's.)
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, PoisonError};

use larp_game::settings::SETTINGS;

/// A line of `env.ini`: the switch, and what it is set to; none: a comment, or nothing of ours.
fn switch(line: &str) -> Option<(String, &str)> {
    let (name, value) = line.trim_start_matches('\u{feff}').split_once('=')?;
    let name = name.trim().to_ascii_uppercase();
    let ours = name.strip_prefix("LARP_")?;
    let plain = !ours.is_empty() && ours.bytes().all(|b| b.is_ascii_uppercase() || b.is_ascii_digit() || b == b'_');
    plain.then(|| (name, value.trim()))
}

/// Options of `options.ini` that are a switch by another name, with the same values.
const SAME: &[(&str, &str)] = &[
    ("resolution", "LARP_RESOLUTION"),
    ("upscaler", "LARP_UPSCALER"),
    ("dlss_preset", "LARP_DLSS_PRESET"),
    ("sharpening", "LARP_SHARPENING"),
    ("ray_reconstruction", "LARP_RR"),
    ("frame_generation", "LARP_FRAME_GENERATION"),
    ("frame_generator", "LARP_FRAME_GENERATOR"),
    ("reflex", "LARP_REFLEX"),
    ("hdr_paper_white", "LARP_HDR_PAPER_WHITE"),
    ("hdr_max_nits", "LARP_HDR_MAX_NITS"),
    ("exposure", "LARP_EXPOSURE"),
    ("hud_scale", "LARP_HUD_SCALE"),
    ("prompts", "LARP_PROMPTS"),
    ("controls", "LARP_CONTROLS"),
    ("mouse_sensitivity", "LARP_MOUSE_SENS"),
    ("vehicle_camera", "LARP_VEHICLE_AUTO_CENTER"),
    ("ds_touchpad", "LARP_DS_TOUCHPAD"),
    ("ds_lightbar", "LARP_DS_LIGHTBAR"),
    ("ds_trigger_strength", "LARP_DS_TRIGGER_STRENGTH"),
    ("ds_haptics_gain", "LARP_HAPTICS_GAIN_DB"),
    ("recording_threads", "LARP_SUBRENDER_WORKERS"),
    ("storage_workers", "LARP_DSTORAGE_WORKERS"),
    ("stream_budget", "LARP_STREAM_BUDGET_MB"),
    ("priority", "LARP_PRIORITY"),
    ("leave_out", "LARP_LEAVE_OUT"),
];

/// Options of `options.ini` that are on or off, and so is their switch: 1 or 0.
const ON_OFF: &[(&str, &str)] = &[
    ("vignette", "LARP_VIGNETTE"),
    ("first_person", "LARP_FIRST_PERSON"),
    ("no_tearing", "LARP_NO_TEARING"),
    ("stretch", "LARP_STRETCH"),
    ("mouse_invert", "LARP_MOUSE_INVERT_Y"),
    ("ds_triggers", "LARP_DS_TRIGGERS"),
    ("ds_haptics", "LARP_DS_HAPTICS"),
    ("ds_speaker", "LARP_DS_SPEAKER"),
    ("async_compute", "LARP_ASYNC_COMPUTE"),
    ("virtual_hud", "LARP_EXPERIMENTAL_VIRTUAL_HUD"),
    // (How Fidelity's translator makes programs: of those that are its own here.)
    ("quad_branches", "LARP_QUAD_BRANCHES"),
    ("fp16_full", "LARP_FP16_FULL"),
];

/// Values of `options.ini` that have a switch and a value of their own there. (What an option of these is without the player is not in the list: that
/// launcher writes all of them down, and a switch of theirs would hold what the menu has.)
const OTHERS: &[(&str, &str, &str, &str)] = &[
    ("frame_rate", "uncapped", "LARP_FRAME_RATE", "1000"),
    ("display_mode", "window", "LARP_DISPLAY_MODE", "windowed"),
    ("display_mode", "borderless", "LARP_DISPLAY_MODE", "borderless"),
    ("upscaler_quality", "dlaa", "LARP_UPSCALER_SCALE", "1"),
    ("upscaler_quality", "ultra-quality", "LARP_UPSCALER_SCALE", "0.77"),
    ("upscaler_quality", "quality", "LARP_UPSCALER_SCALE", "0.6667"),
    ("upscaler_quality", "balanced", "LARP_UPSCALER_SCALE", "0.58"),
    ("upscaler_quality", "performance", "LARP_UPSCALER_SCALE", "0.5"),
    ("upscaler_quality", "ultra-performance", "LARP_UPSCALER_SCALE", "0.3334"),
    ("texture_detail", "full", "LARP_TEXTURE_DETAIL", "0"),
    ("texture_detail", "1-down", "LARP_TEXTURE_DETAIL", "1"),
    ("texture_detail", "2-down", "LARP_TEXTURE_DETAIL", "2"),
    ("overlay", "small", "LARP_PERF_OVERLAY", "mini"),
    ("overlay", "medium", "LARP_PERF_OVERLAY", "1"),
    ("movies", "intro", "LARP_SKIP_INTRO", "1"),
    ("movies", "logos", "LARP_SKIP_BINK", "1"),
    ("movies", "all", "LARP_SKIP_BINK", "all"),
    ("mods", "off", "LARP_NO_MODS", "1"),
    ("log_level", "warnings", "LARP_LOG", "warn"),
    ("hdr", "on", "LARP_HDR", "1"),
    ("depth_of_field", "off", "LARP_DEPTH_OF_FIELD", "0"),
    ("trainer", "on", "LARP_TRAINER", "1"),
    ("gpu_debug", "on", "LARP_D3D12_DRED", "1"),
    ("shader_replace", "off", "LARP_PC_RENDER_FIDELITY", "0"),
    ("mfg_unlocker", "on", "LARP_MFG_UNLOCKER", "1"),
    ("hud_placement", "centered", "LARP_HUD_PLACEMENT", "centered"),
    ("hud_placement", "edges", "LARP_HUD_PLACEMENT", "screen edges"),
    ("mouse_camera", "stick", "LARP_MOUSE_CAMERA", "stick"),
    ("map_mouse", "wheel", "LARP_MAP_MOUSE", "wheel"),
    ("map_mouse", "off", "LARP_MAP_MOUSE", "0"),
    ("rr_responsivity", "on", "LARP_RR_RESPONSIVITY", "on"),
    ("rr_raw_reflections", "off", "LARP_RR_RAW_REFLECTIONS", "off"),
    ("rr_prev_depth", "off", "LARP_RR_PREV_DEPTH", "off"),
    ("rr_guide_jitter", "off", "LARP_RR_GUIDE_JITTER", "off"),
    ("rr_guide_jitter", "flip", "LARP_RR_GUIDE_JITTER", "flip"),
    ("rr_specular", "envbrdf", "LARP_RR_SPECULAR", "envbrdf"),
    ("rr_specular", "f0", "LARP_RR_SPECULAR", "f0"),
    ("rr_toksvig", "off", "LARP_RR_TOKSVIG", "off"),
];

/// A line of `options.ini`: an option of that launcher's, and what it is set to.
fn said(line: &str) -> Option<(String, &str)> {
    let (key, value) = line.trim_start_matches('\u{feff}').split([';', '#']).next()?.split_once('=')?;
    Some((key.trim().to_ascii_lowercase(), value.trim().trim_matches('"')))
}

/// ... the switch it is here, and its value; none: a comment, what is left to the program or the menu, and what only that launcher or Fidelity's own
/// renderer had.
fn option(line: &str) -> Option<(&'static str, String)> {
    let (key, value) = said(line)?;
    let value = value.to_ascii_lowercase();
    if let Some(&(.., name, is)) = OTHERS.iter().find(|o| o.0 == key && o.1 == value) {
        return Some((name, is.into()));
    }
    // (Each of them means that the choice is somebody else's.)
    if ["", "default", "auto", "display", "none"].contains(&&*value) {
        return None;
    }
    if key == "frame_rate" {
        return Some(("LARP_FRAME_RATE", value));
    }
    if let Some(&(_, name)) = ON_OFF.iter().find(|o| o.0 == key) {
        return Some((name, if value == "on" { "1" } else { "0" }.into()));
    }
    SAME.iter().find(|o| o.0 == key).map(|&(_, name)| (name, value))
}

/// Where the player may keep them: beside `START.cmd`, or beside the program.
pub(crate) fn folders() -> Vec<PathBuf> {
    let program = std::env::current_exe().ok().and_then(|exe| Some(exe.parent()?.to_owned()));
    program.iter().flat_map(|bin| [bin.parent(), Some(bin)]).flatten().map(Path::to_owned).collect()
}

/// The folder that these two files of a Fidelity's give it for the game's data; none: they say nothing of it, or that it is in there (`data`). Empty: the
/// one it has without them.
pub(crate) fn data_folder(fidelity: &Path) -> Option<PathBuf> {
    let read = |name: &str| larp_core::text::read(&fidelity.join(name)).unwrap_or_default();
    let option = read("options.ini").lines().filter_map(|line| said(line).filter(|(key, _)| key == "data_dir").map(|(_, value)| value.to_owned())).last();
    let switched = read("env.ini").lines().filter_map(|line| switch(line).filter(|(name, _)| name == "LARP_DATA_DIR").map(|(_, value)| value.to_owned())).last();
    match (switched, option.as_deref()) {
        // (A path that is not whole is one from there.)
        (Some(folder), _) => Some(if folder.is_empty() { PathBuf::new() } else { fidelity.join(folder) }),
        (None, Some("default")) => Some(PathBuf::new()),
        (None, None | Some("" | "portable" | "local")) => None,
        (None, Some(folder)) => Some(fidelity.join(folder)),
    }
}

/// What the files of these folders say, in the order it counts: the last word on a switch is the last one.
pub(crate) fn all(folders: &[PathBuf]) -> Vec<(String, String)> {
    let first = |name: &str| folders.iter().find_map(|folder| larp_core::text::read(&folder.join(name)).ok()).unwrap_or_default();
    let options = first("options.ini");
    // (A package of Fidelity's may have switches of its own there, below all that the player says.)
    let wanted = !options.lines().filter_map(said).any(|(key, value)| key == "play_set" && value.eq_ignore_ascii_case("off"));
    let (package, env) = (if wanted { first("play-set.txt") } else { String::new() }, first("env.ini"));
    let lines = |text: &str| text.lines().filter_map(switch).map(|(name, value)| (name, value.to_owned())).collect::<Vec<_>>();
    let options = options.lines().filter_map(option).map(|(name, value)| (name.to_owned(), value));
    lines(&package).into_iter().chain(options).chain(lines(&env)).collect()
}

/// What the switches were before the files' values were put there.
static BEFORE: Mutex<Vec<(String, Option<OsString>)>> = Mutex::new(Vec::new());

/// The environment of a program begun by this one is as this one's was at its start.
pub(crate) fn put_back(program: &mut std::process::Command) {
    for (name, was) in BEFORE.lock().unwrap_or_else(PoisonError::into_inner).iter().rev() {
        match was {
            Some(value) => program.env(name, value),
            None => program.env_remove(name),
        };
    }
}

/// Puts them into the environment. Only while the program starts: there is one thread then, and nobody else reads or writes the environment.
pub(crate) fn put(all: &[(String, String)]) {
    for (name, value) in all {
        BEFORE.lock().unwrap_or_else(PoisonError::into_inner).push((name.clone(), std::env::var_os(name)));
        // SAFETY: as above.
        unsafe {
            if value.is_empty() { std::env::remove_var(name) } else { std::env::set_var(name, value) }
        }
    }
}

/// What Fidelity's menu keeps in a file of its own, `menu_style.ini` beside the settings, and there is a switch for here. (If there is an option for one of
/// them, too, that has it from there already, see [`crate::settings::brought`]: as a switch it could not be changed in the menu.)
const MENU: &[(&str, &str)] = &[
    ("ds_triggers", "LARP_DS_TRIGGERS"),
    ("ds_trigger_strength", "LARP_DS_TRIGGER_STRENGTH"),
    ("ds_lightbar", "LARP_DS_LIGHTBAR"),
    ("ds_haptics", "LARP_DS_HAPTICS"),
    ("ds_speaker", "LARP_DS_SPEAKER"),
    ("haptics_gain", "LARP_HAPTICS_GAIN_DB"),
    ("stream_budget", "LARP_STREAM_BUDGET_MB"),
    ("console", "LARP_CONSOLE"),
    ("stretch", "LARP_STRETCH"),
];

fn menu_line(line: &str) -> Option<(String, String)> {
    let (key, value) = line.trim_start_matches('\u{feff}').split_once('=')?;
    let &(_, name) = MENU.iter().find(|m| m.0 == key.trim()).filter(|m| SETTINGS.iter().all(|s| s.key != m.0))?;
    Some((name.to_owned(), value.trim().to_owned())).filter(|(_, value)| !value.is_empty())
}

/// What that file says counts where nothing else does.
pub(crate) fn menu(path: &Path) {
    let Ok(text) = larp_core::text::read(path) else { return };
    let all: Vec<_> = text.lines().filter_map(menu_line).filter(|(name, _)| std::env::var_os(name).is_none_or(|value| value.is_empty())).collect();
    put(&all);
}

/// Puts what the files say into the environment. What there is to say of it, once there is a log.
///
/// It has to be the first thing of all: nothing has read a switch yet, and there is one thread.
pub(crate) fn read() -> Option<String> {
    let all = all(&folders());
    put(&all);
    // (A folder's name can have the player's in it: which switches, and what the short ones say.)
    let said: Vec<_> = all.iter().map(|(name, value)| if value.contains(['\\', '/']) { format!("{name} = (a path)") } else { format!("{name} = {value}") }).collect();
    (!said.is_empty()).then(|| format!("the player's switches (options.ini, env.ini): {}", said.join(", ")))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_line_of_env_ini_is_a_switch_or_nothing() {
        let all = [
            ("LARP_WATER_DISTURBER_ORDER = 0", Some(("LARP_WATER_DISTURBER_ORDER", "0"))),
            ("  larp_reflex=boost  ", Some(("LARP_REFLEX", "boost"))),
            ("\u{feff}LARP_LOG=info,larp=debug", Some(("LARP_LOG", "info,larp=debug"))),
            ("LARP_DATA_DIR=D:\\My games\\a = b", Some(("LARP_DATA_DIR", "D:\\My games\\a = b"))),
            ("LARP_RR=", Some(("LARP_RR", ""))),
            ("; LARP_RR=on", None),
            ("# LARP_RR=on", None),
            ("PATH=C:\\", None),
            ("LARP_=1", None),
            ("LARP_A B=1", None),
            ("LARP_REFLEX", None),
            ("", None),
        ];
        for (line, want) in all {
            assert_eq!(switch(line), want.map(|(name, value)| (name.to_owned(), value)), "{line}");
        }
    }

    #[test]
    fn a_line_of_options_ini_is_the_switch_it_stands_for() {
        let all = [
            ("frame_rate = uncapped", Some(("LARP_FRAME_RATE", "1000"))),
            ("frame_rate = 144 ; my screen", Some(("LARP_FRAME_RATE", "144"))),
            ("frame_rate = default", None),
            ("display_mode = window", Some(("LARP_DISPLAY_MODE", "windowed"))),
            ("upscaler_quality = ultra-quality", Some(("LARP_UPSCALER_SCALE", "0.77"))),
            ("upscaler = DLSS", Some(("LARP_UPSCALER", "dlss"))),
            ("ray_reconstruction = on", Some(("LARP_RR", "on"))),
            ("hdr = on", Some(("LARP_HDR", "1"))),
            ("ds_triggers = off", Some(("LARP_DS_TRIGGERS", "0"))),
            ("ds_triggers = auto", None),
            ("mods = off", Some(("LARP_NO_MODS", "1"))),
            ("mods = on", None),
            ("shader_replace = off", Some(("LARP_PC_RENDER_FIDELITY", "0"))),
            ("shader_replace = on", None),
            ("mfg_unlocker = on", Some(("LARP_MFG_UNLOCKER", "1"))),
            ("mfg_unlocker = off", None),
            ("cache_dir = portable", None),
            ("quad_branches = on", Some(("LARP_QUAD_BRANCHES", "1"))),
            ("fp16_full = off", Some(("LARP_FP16_FULL", "0"))),
            ("rr_specular = envbrdf", Some(("LARP_RR_SPECULAR", "envbrdf"))),
            ("rr_guide_jitter = off", Some(("LARP_RR_GUIDE_JITTER", "off"))),
            ("stretch = default", None),
            ("compile_threads = 8", None),
            ("; hdr = on", None),
            // (That launcher writes all of its options down.)
            ("hdr = off", None),
            ("depth_of_field = on", None),
            ("depth_of_field = off", Some(("LARP_DEPTH_OF_FIELD", "0"))),
            ("hud_placement = edges", Some(("LARP_HUD_PLACEMENT", "screen edges"))),
            ("stretch = on", Some(("LARP_STRETCH", "1"))),
            ("rr_specular = nvidia", None),
            ("rr_specular = f0", Some(("LARP_RR_SPECULAR", "f0"))),
            ("leave_out = 0123456789ABCDEF,cad3ecfdcdcf2a7d", Some(("LARP_LEAVE_OUT", "0123456789abcdef,cad3ecfdcdcf2a7d"))),
            ("leave_out = none", None),
            ("map_mouse = on", None),
            ("map_mouse = off", Some(("LARP_MAP_MOUSE", "0"))),
        ];
        for (line, want) in all {
            assert_eq!(option(line), want.map(|(name, value)| (name, value.to_owned())), "{line}");
        }
    }

    #[test]
    fn env_ini_has_the_last_word() {
        let folder = std::env::temp_dir().join(format!("hustler-switches-{}", std::process::id()));
        let bin = folder.join("bin");
        std::fs::create_dir_all(&bin).unwrap();
        std::fs::write(folder.join("options.ini"), "reflex = boost\r\nhdr = on\r\n").unwrap();
        std::fs::write(bin.join("options.ini"), "reflex = off\r\n").unwrap();
        // (As Windows' notepad once saved a text.)
        let env: Vec<u8> = "\u{feff}LARP_REFLEX = on\r\nLARP_HDR =\r\n".encode_utf16().flat_map(u16::to_le_bytes).collect();
        std::fs::write(folder.join("env.ini"), env).unwrap();
        // A package's own come first, unless the player wants none of them.
        std::fs::write(folder.join("play-set.txt"), "# what it is played with\r\nLARP_REFLEX=off\r\nLARP_SKIP_INTRO=1\r\n").unwrap();
        let with = all(&[folder.clone(), bin.clone()]);
        std::fs::write(folder.join("options.ini"), "reflex = boost\r\nhdr = on\r\nplay_set = off\r\n").unwrap();
        let without = all(&[folder.clone(), bin]);
        std::fs::remove_dir_all(&folder).unwrap();
        let said = |all: &[(String, String)]| all.iter().map(|(name, value)| format!("{name}={value}")).collect::<Vec<_>>().join(" ");
        assert_eq!(said(&without), "LARP_REFLEX=boost LARP_HDR=1 LARP_REFLEX=on LARP_HDR=");
        assert_eq!(said(&with), format!("LARP_REFLEX=off LARP_SKIP_INTRO=1 {}", said(&without)));
    }
}
