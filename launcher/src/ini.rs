//! `options.ini`: what the game is started with that its F10 menu has no row for. The game's program reads the file itself
//! at its start (`crates\hustler-pc\src\switches.rs`), and each option that is not what it is anyway becomes a `LARP_`
//! switch there. `key = value` lines; `;` or `#` starts a comment; a key left out is as the template has it. Read whole
//! and written back whole, with only the value of a changed line replaced: comments, blank lines, spacing, line ends and
//! byte-order mark stay as they were.
//!
//! What F10 has a row for is in settings.ini (`crate::game`) and nowhere else: as a switch it could not be changed in the
//! menu any more. An options.ini of Fidelity's launcher has all of it in one file; [`Ini::renew`] takes it apart.

use std::path::{Path, PathBuf};

use crate::game;

/// A row that is kept in options.ini.
pub struct Extra {
    pub key: &'static str,
    pub label: &'static str,
    pub default: &'static str,
    /// What options.ini holds, and what the row shows for it.
    pub values: &'static [(&'static str, &'static str)],
}

const ON_OFF: &[(&str, &str)] = &[("on", "On"), ("off", "Off")];
const OFF_ON: &[(&str, &str)] = &[("off", "Off"), ("on", "On")];

/// Every option. `switches.rs` has a line for each of them (a test holds the two together); those without a page
/// (`launcher.rs`, `PAGES`) are there for who compares, and for old files.
pub const EXTRAS: &[Extra] = &[
    // GAME
    Extra { key: "movies", label: "Movies", default: "play", values: &[("play", "Play"), ("intro", "Skip the intro"), ("logos", "Skip logos and intros"), ("all", "Skip all")] },
    Extra { key: "mods", label: "Load mods", default: "on", values: ON_OFF },
    Extra { key: "trainer", label: "Trainer with a pad", default: "off", values: OFF_ON },
    // DISPLAY
    Extra { key: "no_tearing", label: "No tearing", default: "off", values: OFF_ON },
    Extra { key: "stretch", label: "Stretch to the window", default: "off", values: OFF_ON },
    Extra { key: "virtual_hud", label: "All of the HUD (experimental)", default: "off", values: OFF_ON },
    // PERFORMANCE
    Extra { key: "stream_budget", label: "Texture memory", default: "default", values: &[("default", "Default"), ("1000", "1000 MB"), ("1500", "1500 MB"), ("2000", "2000 MB"), ("2500", "2500 MB"), ("3000", "3000 MB"), ("3500", "3500 MB"), ("4000", "4000 MB"), ("5000", "5000 MB"), ("6000", "6000 MB")] },
    Extra { key: "priority", label: "Process priority", default: "high", values: &[("normal", "Normal"), ("above", "Above normal"), ("high", "High")] },
    Extra { key: "recording_threads", label: "Recording threads", default: "default", values: &[("default", "Default (by processor)"), ("5", "5 (the game's)"), ("6", "6"), ("7", "7"), ("8", "8")] },
    Extra { key: "storage_workers", label: "Storage workers", default: "default", values: &[("default", "Default (by memory)"), ("2", "2"), ("4", "4"), ("6", "6"), ("8", "8"), ("12", "12")] },
    // RAY TRACING
    Extra { key: "rr_raw_reflections", label: "Raw reflections", default: "on", values: ON_OFF },
    Extra { key: "rr_prev_depth", label: "Last frame's depth check", default: "on", values: ON_OFF },
    Extra { key: "rr_guide_jitter", label: "Guide jitter", default: "native", values: &[("native", "Native"), ("off", "Off"), ("flip", "Flipped")] },
    Extra { key: "rr_specular", label: "Specular guide", default: "nvidia", values: &[("nvidia", "NVIDIA"), ("envbrdf", "EnvBRDF"), ("f0", "F0")] },
    Extra { key: "rr_toksvig", label: "Roughness filter", default: "on", values: ON_OFF },
    Extra { key: "rr_responsivity", label: "Responsivity mask", default: "off", values: OFF_ON },
    // ADVANCED
    Extra { key: "log_level", label: "Log detail", default: "full", values: &[("full", "Full (for bug reports)"), ("warnings", "Warnings only")] },
    Extra { key: "gpu_debug", label: "Card crash notes", default: "off", values: OFF_ON },
    Extra { key: "shader_replace", label: "FUNK 3 shaders", default: "on", values: ON_OFF },
    Extra { key: "quad_branches", label: "Branches of four in FUNK 3 shaders", default: "on", values: ON_OFF },
    Extra { key: "fp16_full", label: "FP16 in FUNK 3 shaders", default: "on", values: ON_OFF },
];

/// A switch that is an option by another name: what it says, and what the option says then. (`LARP_SKIP_INTRO` and
/// `LARP_SKIP_BINK` are not here: somebody may have both, and `movies` says one thing.)
const SWITCHES: &[(&str, &str, &[(&str, &str)])] = &[
    ("LARP_NO_MODS", "mods", &[("1", "off"), ("0", "on")]),
    ("LARP_TRAINER", "trainer", &[("1", "on"), ("0", "off")]),
    ("LARP_NO_TEARING", "no_tearing", &[("1", "on"), ("0", "off")]),
    ("LARP_STRETCH", "stretch", &[("1", "on"), ("0", "off")]),
    ("LARP_EXPERIMENTAL_VIRTUAL_HUD", "virtual_hud", &[("1", "on"), ("0", "off")]),
    ("LARP_STREAM_BUDGET_MB", "stream_budget", &[]),
    ("LARP_PRIORITY", "priority", &[]),
    ("LARP_SUBRENDER_WORKERS", "recording_threads", &[]),
    ("LARP_DSTORAGE_WORKERS", "storage_workers", &[]),
    ("LARP_RR_RAW_REFLECTIONS", "rr_raw_reflections", &[("1", "on"), ("0", "off")]),
    ("LARP_RR_PREV_DEPTH", "rr_prev_depth", &[("1", "on"), ("0", "off")]),
    ("LARP_RR_GUIDE_JITTER", "rr_guide_jitter", &[]),
    ("LARP_RR_SPECULAR", "rr_specular", &[]),
    ("LARP_RR_TOKSVIG", "rr_toksvig", &[]),
    ("LARP_RR_RESPONSIVITY", "rr_responsivity", &[("1", "on"), ("0", "off")]),
    ("LARP_LOG", "log_level", &[("warn", "warnings")]),
    ("LARP_D3D12_DRED", "gpu_debug", &[("1", "on")]),
    ("LARP_PC_RENDER_FIDELITY", "shader_replace", &[("0", "off")]),
];

/// The switches of env.ini that say what an option says, too: one of them counts over it.
pub fn switches_of(key: &str) -> Vec<&'static str> {
    if key == "movies" {
        return vec!["LARP_SKIP_INTRO", "LARP_SKIP_BINK"];
    }
    SWITCHES.iter().filter(|s| s.1 == key).map(|s| s.0).collect()
}

/// Whether a row of the launcher's says what this switch says.
pub fn has_row(switch: &str) -> bool {
    const OTHERS: [&str; 7] = ["LARP_SKIP_INTRO", "LARP_SKIP_BINK", "LARP_CONSOLE", "LARP_OWNED", "LARP_DATA_DIR", "LARP_CACHE_DIR", "LARP_MNK"];
    let is = |name: &str| name.eq_ignore_ascii_case(switch);
    OTHERS.into_iter().chain(SWITCHES.iter().map(|s| s.0)).chain(game::real::SETTINGS.iter().filter_map(|s| s.env)).any(is)
}

/// One place of the launcher's for a choice.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Place {
    /// options.ini's key.
    Option(&'static str),
    /// settings.ini's.
    Setting(&'static str),
}

/// What a line of env.ini says if a row says it as well: which row, and what it says then.
pub fn owned(switch: &str, value: &str) -> Option<(Place, String)> {
    let value = value.trim();
    if value.is_empty() {
        return None;
    }
    if let Some((_, key, words)) = SWITCHES.iter().find(|s| s.0.eq_ignore_ascii_case(switch)) {
        let said = words.iter().find(|w| w.0.eq_ignore_ascii_case(value)).map_or(value, |w| w.1).to_ascii_lowercase();
        return check(key, &said).is_none().then_some((Place::Option(key), said));
    }
    let of = game::real::SETTINGS.iter().find(|s| s.env.is_some_and(|env| env.eq_ignore_ascii_case(switch)))?;
    let said = game::words(of.key, value).filter(|said| said != "default")?;
    Some((Place::Setting(of.key), said))
}

/// Options of Fidelity's launcher that F10 has here: the option, its key in settings.ini, and words that are other ones
/// there (an empty one: that launcher's own default, which chose nothing).
const MOVED: &[(&str, &str, &[(&str, &str)])] = &[
    ("frame_rate", "frame_rate", &[("uncapped", "1000")]),
    ("resolution", "resolution", &[]),
    ("display_mode", "display_mode", &[]),
    ("hdr", "hdr", &[("off", "")]),
    ("hdr_paper_white", "hdr_interface_white", &[("150", "")]),
    ("hdr_max_nits", "hdr_brightest", &[]),
    ("exposure", "exposure", &[]),
    ("vignette", "vignette", &[]),
    ("depth_of_field", "depth_of_field", &[("on", "")]),
    ("hud_placement", "hud_placement", &[("edges", "screen edges")]),
    ("hud_scale", "hud_scale", &[]),
    ("overlay", "perf_overlay", &[]),
    ("upscaler", "upscaler", &[]),
    ("upscaler_quality", "upscaler_mode", &[("dlaa", "native"), ("ultra-quality", "ultra quality"), ("ultra-performance", "ultra performance")]),
    ("dlss_preset", "dlss_preset", &[]),
    ("sharpening", "upscaler_sharpening", &[]),
    ("ray_reconstruction", "ray_reconstruction", &[("nohit", "on")]),
    ("frame_generation", "frame_generation", &[]),
    ("frame_generator", "frame_generator", &[]),
    ("mfg_unlocker", "mfg_unlocker", &[("off", "")]),
    ("reflex", "reflex", &[]),
    ("texture_detail", "texture_detail", &[("1-down", "1 level down"), ("2-down", "2 levels down")]),
    ("first_person", "first_person", &[]),
    ("async_compute", "async_compute", &[]),
    ("ds_triggers", "ds_triggers", &[]),
    ("ds_trigger_strength", "ds_trigger_strength", &[]),
    ("ds_haptics", "ds_haptics", &[]),
    ("ds_haptics_gain", "haptics_gain", &[]),
    ("ds_speaker", "ds_speaker", &[]),
    ("ds_lightbar", "ds_lightbar", &[]),
    ("ds_touchpad", "ds_touchpad", &[]),
];

/// What `key = value` of an options.ini of Fidelity's chose, as settings.ini has it here; nothing: it left the choice to
/// F10, or there is no such thing here.
pub fn moved(key: &str, value: &str) -> Vec<(&'static str, String)> {
    let value = value.trim().to_ascii_lowercase();
    if ["", "default", "auto", "display", "none"].contains(&&*value) {
        return Vec::new();
    }
    let Some((_, to, words)) = MOVED.iter().find(|m| m.0 == key) else { return Vec::new() };
    let said = words.iter().find(|w| w.0 == value).map_or(&*value, |w| w.1);
    let Some(said) = Some(said).filter(|said| !said.is_empty()).and_then(|said| game::words(to, said)) else { return Vec::new() };
    // (Its one switch for the dark corners was for the edges and for aiming, too.)
    let also: &[&'static str] = if *to == "vignette" && said == "off" { &["dark_edges", "aim_vignette"] } else { &[] };
    std::iter::once(*to).chain(also.iter().copied()).map(|to| (to, said.clone())).collect()
}

/// How far the camera turns by itself for one count of the mouse, as bindings.ini says it: 1.0 of Fidelity's sensitivity.
pub const AIM_USUAL: f64 = 0.0015;

/// ... and what it chose of the mouse and the keys, which bindings.ini has here.
pub fn moved_key(key: &str, value: &str) -> Option<(&'static str, String)> {
    let value = value.trim().to_ascii_lowercase();
    let word = |name, value: &str| Some((name, value.to_owned()));
    match (key, &*value) {
        ("mouse_sensitivity", value) => {
            let speed = value.parse::<f64>().ok().filter(|s| (0.01..=20.0).contains(s))?;
            word("AimSensitivity", &format!("{:.5}", speed * AIM_USUAL))
        }
        ("mouse_invert", "on") => word("InvertY", "1"),
        ("mouse_invert", "off") => word("InvertY", "0"),
        ("vehicle_camera", "on" | "off" | "auto") => word("VehicleAutoCenter", &value),
        ("prompts", "auto" | "keys" | "playstation" | "xbox") => word("Prompts", &value),
        ("mouse_camera", "stick") => word("NativeAim", "0"),
        ("map_mouse", "wheel") => word("MapMouse", "wheel"),
        ("map_mouse", "off") => word("MapMouse", "0"),
        ("controls", "pad") => word("Enabled", "0"),
        _ => None,
    }
}

/// The row of `key`, if it is one of [`EXTRAS`].
pub fn extra(key: &str) -> Option<&'static Extra> {
    EXTRAS.iter().find(|e| e.key == key)
}

/// What `key` is without a line of its own.
pub fn default_of(key: &str) -> &'static str {
    extra(key).map_or("", |e| e.default)
}

/// The file as it is made when there is none; and the source of the help for a key whose comment is missing from the file.
pub const TEMPLATE: &str = "; Hustler's options: 1
; What the game is started with that its F10 menu has no row for. The launcher (funk3-launcher.exe) writes this file and
; the game reads it at its start. What F10 has is in settings.ini in the data folder, the keys are in bindings.ini. A line
; that is left out is as it is written here. A LARP_ line in env.ini counts more than all of these.

; The game's movies: play, intro (skip the intro), logos (skip the logos and intros, all that plays once), or all (skip every
; movie; the menus' backgrounds stay dark). LARP_SKIP_INTRO, LARP_SKIP_BINK.
movies = play

; What lies in the mods folders is loaded with the game: on or off. LARP_NO_MODS.
mods = on

; The menu of the Z-ROX trainer can be used with a pad, and the game does not hear what is pressed for it: off or on.
; LARP_TRAINER.
trainer = off

; No picture is shown while the screen draws, so no picture shows parts of two frames: off or on. LARP_NO_TEARING.
no_tearing = off

; A picture of another shape than the window is stretched over all of it, instead of black beside it: off or on. LARP_STRETCH.
stretch = off

; In a picture wider than 16:9 HUD placement and HUD scale count for all of the interface and not for the radar alone, from
; the start of the game (experimental): off or on. LARP_EXPERIMENTAL_VIRTUAL_HUD.
virtual_hud = off

; Memory for textures and shapes that come from the disk, in MB: default (by the card's memory), or a number. Less than the
; picture asks for makes textures coarser. LARP_STREAM_BUDGET_MB.
stream_budget = default

; The priority Windows gives the game's process: normal, above or high. LARP_PRIORITY.
priority = high

; Threads that record the frame for the card: default (as many as the processor is good for), 5 (as the game has them), 6, 7
; or 8. With async compute on they are 5. LARP_SUBRENDER_WORKERS.
recording_threads = default

; Threads that read the game's files and unpack what is in them: default (by the processor and the memory), or a number.
; Fewer leave more of the processor to the game; more bring textures and shapes sooner. LARP_DSTORAGE_WORKERS.
storage_workers = default

; Ray Reconstruction, to compare. Its reflections as they were traced, without the game's own cleaning: on or off.
; LARP_RR_RAW_REFLECTIONS.
rr_raw_reflections = on

; Surfaces are looked for in the last frame at the depth they had there: on or off. LARP_RR_PREV_DEPTH.
rr_prev_depth = on

; How what it is told follows the camera's place within a pixel: native, off or flip. LARP_RR_GUIDE_JITTER.
rr_guide_jitter = native

; The formula for how much a surface reflects: nvidia, envbrdf or f0. LARP_RR_SPECULAR.
rr_specular = nvidia

; Uneven normals make a surface rougher: on or off. LARP_RR_TOKSVIG.
rr_toksvig = on

; It is told where reflections changed: off or on. LARP_RR_RESPONSIVITY.
rr_responsivity = off

; What the log says (logs\\play.log): full (for bug reports) or warnings. LARP_LOG.
log_level = full

; The card notes what it does, and the log says what it did last when it is lost (0x887A0005): off or on. It costs speed; only
; to look for such an end. (Off: the start after such an end asks whether to, for five starts.) LARP_D3D12_DRED.
gpu_debug = off

; FUNK 3 shaders for the card (the sun's shadows, the lamps', the water, roads without dark specks, what Ray Reconstruction
; needs), translated on this computer: on, or off (all of them are render.pack's; Ray Reconstruction does without its raw
; reflections then). LARP_PC_RENDER_FIDELITY.
shader_replace = on

; In those programs alone: four pixels branch together where a texture is read behind the branch (off: dark specks on roads in
; the sun), and the card's own arithmetic of 16 bits: on or off. LARP_QUAD_BRANCHES, LARP_FP16_FULL.
quad_branches = on
fp16_full = on
";

/// The comment line that says a file is this launcher's; the template's first line.
pub const MARK: &str = "; Hustler's options: 1";

/// What an options.ini of Fidelity's launcher is called once there is one of ours in its place.
pub const BEFORE: &str = "options.ini.fidelity";

pub struct Ini {
    pub path: PathBuf,
    lines: Vec<String>,
    crlf: bool,
    bom: bool,
    /// The file is not there (yet): the template stands in for it.
    pub missing: bool,
    /// It is there, and could not be read: it is not written over.
    unread: bool,
}

/// Where a line's comment starts, or its end.
fn comment_at(line: &str) -> usize {
    line.find([';', '#']).unwrap_or(line.len())
}

/// A value line's key (lower case) and value (unquoted), or `None` for a blank or comment line. A line with text but no
/// `=` gives the key with no value.
fn parse(line: &str) -> Option<(String, Option<String>)> {
    let code = line[..comment_at(line)].trim();
    if code.is_empty() {
        return None;
    }
    match code.split_once('=') {
        Some((k, v)) => Some((k.trim().to_ascii_lowercase(), Some(v.trim().trim_matches('"').to_owned()))),
        None => Some((code.to_ascii_lowercase(), None)),
    }
}

fn split_lines(text: &str) -> Vec<String> {
    let mut lines: Vec<String> = text.split('\n').map(|l| l.strip_suffix('\r').unwrap_or(l).to_owned()).collect();
    if lines.last().is_some_and(String::is_empty) {
        lines.pop();
    }
    lines
}

impl Ini {
    pub fn load(path: &Path) -> Self {
        match crate::more::read_text(path) {
            Some((text, end, bom)) => {
                let crlf = end == "\r\n" || !text.contains('\n');
                Self { path: path.to_owned(), lines: split_lines(&text), crlf, bom, missing: false, unread: false }
            }
            None => {
                let unread = path.exists();
                Self { path: path.to_owned(), lines: split_lines(TEMPLATE), crlf: true, bom: false, missing: !unread, unread }
            }
        }
    }

    /// The value that counts for `key`: its last line's, or its default.
    pub fn get(&self, key: &str) -> String {
        self.lines
            .iter()
            .filter_map(|l| parse(l))
            .filter(|(k, _)| k == key)
            .filter_map(|(_, v)| v)
            .last()
            .unwrap_or_else(|| default_of(key).to_owned())
    }

    /// Sets `key` to `value`: the last line of the key has its value replaced (its spacing, quotes and comment
    /// kept); a key with no line gets one at the end, under its comment from the template. Then writes the file.
    pub fn set(&mut self, key: &str, value: &str) -> std::io::Result<()> {
        self.put(key, value);
        self.save()
    }

    /// Sets several keys with one write of the file.
    pub fn set_all(&mut self, all: &[(&str, &str)]) -> std::io::Result<()> {
        for (key, value) in all {
            self.put(key, value);
        }
        self.save()
    }

    fn put(&mut self, key: &str, value: &str) {
        let at = self.lines.iter().rposition(|l| parse(l).is_some_and(|(k, v)| k == key && v.is_some()));
        match at {
            Some(i) => {
                let line = &self.lines[i];
                let cut = comment_at(line);
                let (code, comment) = line.split_at(cut);
                let eq = code.find('=').unwrap_or(code.len());
                let after = &code[eq + 1..];
                let lead = &after[..after.len() - after.trim_start().len()];
                let trail = if comment.is_empty() { "" } else { &after[after.trim_end().len()..] };
                let quoted = after.trim().starts_with('"');
                let v = if quoted { format!("\"{value}\"") } else { value.to_owned() };
                let lead = if lead.is_empty() { " " } else { lead };
                self.lines[i] = format!("{}={lead}{v}{trail}{comment}", &code[..eq]);
            }
            None => {
                // Under its comment from the template, so the file still says what the key is (and the row's text is
                // its own, not the comment over the file's last lines).
                let template = split_lines(TEMPLATE);
                if let Some(at) = template.iter().position(|l| parse(l).is_some_and(|(k, v)| k == key && v.is_some())) {
                    let mut end = at;
                    while end > 0 && parse(&template[end - 1]).is_some() {
                        end -= 1;
                    }
                    let mut start = end;
                    while start > 0 && template[start - 1].trim_start().starts_with([';', '#']) {
                        start -= 1;
                    }
                    if start < end {
                        if self.lines.last().is_some_and(|l| !l.trim().is_empty()) {
                            self.lines.push(String::new());
                        }
                        self.lines.extend(template[start..end].iter().cloned());
                    }
                }
                self.lines.push(format!("{key} = {value}"));
            }
        }
    }

    /// The file is there and is not this launcher's: Fidelity's launcher, or somebody, wrote it.
    pub fn is_old(&self) -> bool {
        !self.missing && !self.lines.iter().any(|l| l.trim() == MARK)
    }

    /// Such a file becomes one of ours: a copy of it stays as [`BEFORE`], what is an option here goes into the new one, and
    /// what it said of everything else is given back, for the files that have it here.
    pub fn renew(&mut self) -> std::io::Result<Vec<(String, String)>> {
        let mut said: Vec<(String, String)> = Vec::new();
        for (key, value) in self.lines.iter().filter_map(|l| parse(l)) {
            let Some(value) = value else { continue };
            // (Of two lines the last one counts.)
            said.retain(|s| s.0 != key);
            said.push((key, value));
        }
        let copy = self.path.with_file_name(BEFORE);
        if !copy.exists() {
            std::fs::copy(&self.path, &copy)?;
        }
        (self.lines, self.crlf, self.bom) = (split_lines(TEMPLATE), true, false);
        let (ours, others): (Vec<_>, Vec<_>) = said.into_iter().partition(|(key, _)| extra(key).is_some());
        for (key, value) in ours.iter().filter(|(key, value)| check(key, value).is_none()) {
            self.put(key, &value.to_ascii_lowercase());
        }
        self.save()?;
        Ok(others)
    }

    /// The file as the template has it, if there is none.
    pub fn make(&mut self) -> std::io::Result<()> {
        if self.missing { self.save() } else { Ok(()) }
    }

    fn save(&mut self) -> std::io::Result<()> {
        if self.unread {
            return Err(std::io::Error::other("it could not be read"));
        }
        let end = if self.crlf { "\r\n" } else { "\n" };
        let mut text = String::new();
        if self.bom {
            text.push('\u{FEFF}');
        }
        for l in &self.lines {
            text.push_str(l);
            text.push_str(end);
        }
        crate::more::replace(&self.path, text.as_bytes())?;
        self.missing = false;
        Ok(())
    }

    /// The comment over `key`'s line in the file (the block of `;` lines above it, past the other keys of its
    /// group), as one paragraph; the template's when the file has none.
    pub fn help(&self, key: &str) -> String {
        help_in(&self.lines, key).unwrap_or_else(|| help_in(&split_lines(TEMPLATE), key).unwrap_or_default())
    }
}

fn help_in(lines: &[String], key: &str) -> Option<String> {
    let at = lines.iter().rposition(|l| parse(l).is_some_and(|(k, _)| k == key))?;
    let mut i = at;
    // Up past the other value lines of its group.
    while i > 0 && parse(&lines[i - 1]).is_some() {
        i -= 1;
    }
    let mut block = Vec::new();
    while i > 0 {
        let t = lines[i - 1].trim();
        if t.starts_with(';') || t.starts_with('#') {
            block.push(t.trim_start_matches([';', '#']).trim().to_owned());
            i -= 1;
        } else {
            break;
        }
    }
    if block.is_empty() {
        return None;
    }
    block.reverse();
    Some(block.join(" "))
}

/// Why `value` is nothing `key` can be, or `None` if it is.
pub fn check(key: &str, value: &str) -> Option<String> {
    let Some(e) = extra(key) else { return Some(format!("{key} is not an option")) };
    let listed = e.values.iter().any(|(text, _)| text.eq_ignore_ascii_case(value));
    // (Any number of megabytes, not only those of the row.)
    let number = key == "stream_budget" && !value.starts_with('0') && value.parse::<u32>().is_ok_and(|n| (100..=1_000_000).contains(&n));
    let all = || e.values.iter().map(|(text, _)| *text).collect::<Vec<_>>().join(", ");
    (!listed && !number).then(|| format!("{key} is one of {}, not {value}", all()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn folder(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("hustler-launcher-ini-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn set_keeps_layout() {
        let dir = folder("set");
        let path = dir.join("options.ini");
        std::fs::write(&path, "; head\r\n\r\n; how much\r\npriority   =  normal   ; note\r\nstream_budget = \"default\"\r\n").unwrap();
        let mut ini = Ini::load(&path);
        assert_eq!(ini.get("priority"), "normal");
        assert_eq!(ini.get("stream_budget"), "default");
        assert_eq!(ini.get("movies"), "play");
        assert_eq!(ini.help("priority"), "how much");
        ini.set("priority", "above").unwrap();
        ini.set("stream_budget", "3000").unwrap();
        ini.set("stretch", "on").unwrap();
        let out = std::fs::read_to_string(&path).unwrap();
        assert_eq!(
            out,
            "; head\r\n\r\n; how much\r\npriority   =  above   ; note\r\nstream_budget = \"3000\"\r\n\r\n\
             ; A picture of another shape than the window is stretched over all of it, instead of black beside it: off or on. LARP_STRETCH.\r\n\
             stretch = on\r\n"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn rules() {
        for (key, good) in [("priority", "High"), ("stream_budget", "2750"), ("stream_budget", "default"), ("movies", "all"), ("rr_specular", "f0")] {
            assert!(check(key, good).is_none(), "{key} = {good}");
        }
        for (key, bad) in [("priority", "realtime"), ("stream_budget", "0"), ("stream_budget", "99"), ("stream_budget", "lots"), ("movies", ""), ("frame_rate", "60"), ("cpu_cores", "fast")] {
            assert!(check(key, bad).is_some(), "{key} = {bad}");
        }
    }

    #[test]
    fn extras_are_whole() {
        let lines = split_lines(TEMPLATE);
        for e in EXTRAS {
            assert!(e.values.iter().any(|(v, _)| *v == e.default), "{}: default not listed", e.key);
            assert!(!e.label.is_empty(), "{}: no label", e.key);
            assert_eq!(EXTRAS.iter().filter(|x| x.key == e.key).count(), 1, "{}: twice", e.key);
            assert!(game::setting(e.key).is_none(), "{}: F10 has it", e.key);
            assert!(help_in(&lines, e.key).is_some_and(|h| h.contains("LARP_")), "{}: no help in the template", e.key);
            let line = lines.iter().filter_map(|l| parse(l)).find(|(k, _)| k == e.key);
            assert_eq!(line.and_then(|(_, v)| v).as_deref(), Some(e.default), "{}: template value", e.key);
        }
        // Every value line of the template is an option.
        for (k, _) in lines.iter().filter_map(|l| parse(l)) {
            assert!(extra(&k).is_some(), "{k}: not an option");
        }
        assert_eq!(lines[0], MARK);
    }

    /// The program reads the file by its own table: each option of ours is in it, with each value that is not the default.
    #[test]
    fn the_program_knows_every_option() {
        let table = include_str!("../../crates/hustler-pc/src/switches.rs");
        let table = table.split("fn said(").next().unwrap();
        for e in EXTRAS {
            for (value, _) in e.values.iter().filter(|(value, _)| *value != e.default) {
                let own = table.contains(&format!("(\"{}\", \"{value}\", \"LARP_", e.key));
                let same = table.contains(&format!("(\"{}\", \"LARP_", e.key));
                assert!(own || same, "{} = {value}: switches.rs has no line for it", e.key);
            }
            assert!(!table.contains(&format!("(\"{}\", \"{}\", \"LARP_", e.key, e.default)), "{}: its default is a switch there", e.key);
        }
    }

    #[test]
    fn a_line_of_env_ini_that_has_a_row_is_known() {
        let option = |key, value: &str| Some((Place::Option(key), value.to_owned()));
        let setting = |key, value: &str| Some((Place::Setting(key), value.to_owned()));
        for (switch, value, want) in [
            ("LARP_NO_MODS", "1", option("mods", "off")),
            ("larp_priority", "Above", option("priority", "above")),
            ("LARP_STREAM_BUDGET_MB", "2750", option("stream_budget", "2750")),
            ("LARP_LOG", "warn", option("log_level", "warnings")),
            // (What no row can say stays where it is.)
            ("LARP_LOG", "debug", None),
            ("LARP_PC_RENDER_FIDELITY", "0123456789abcdef", None),
            ("LARP_SKIP_INTRO", "1", None),
            ("LARP_RR", "on", setting("ray_reconstruction", "on")),
            ("LARP_FRAME_RATE", "141", setting("frame_rate", "141")),
            ("LARP_UPSCALER_SCALE", "0.6667", setting("upscaler_mode", "quality")),
            ("LARP_UPSCALER_SCALE", "1", setting("upscaler_mode", "native")),
            ("LARP_TEXTURE_DETAIL", "2", setting("texture_detail", "2 levels down")),
            ("LARP_UPSCALER", "fsr", setting("upscaler", "fsr")),
            ("LARP_UPSCALER", "bogus", None),
            ("LARP_HDR", "", None),
            ("LARP_WEATHER_FIX", "1", None),
        ] {
            assert_eq!(owned(switch, value), want, "{switch}={value}");
        }
        assert!(SWITCHES.iter().all(|s| extra(s.1).is_some_and(|e| s.2.iter().all(|w| e.values.iter().any(|v| v.0 == w.1)))));
    }

    #[test]
    fn a_file_of_fidelitys_launcher_is_taken_apart() {
        let dir = folder("renew");
        let path = dir.join("options.ini");
        let old = "; Fidelity's defaults: 2\r\nframe_rate = 73\r\nframe_rate = uncapped\r\nresolution = 3440x1440\r\npriority = Normal\r\nstretch = default\r\n\
                   hdr = on\r\nhdr_paper_white = 200\r\ndepth_of_field = on\r\nvignette = off\r\nupscaler_quality = ultra-quality\r\nupscaler = fsr\r\nframe_generation = 6x\r\nmfg_unlocker = on\r\n\
                   ds_haptics_gain = 12\r\nmouse_sensitivity = 1.5\r\ncpu_cores = fast\r\nkept_textures = 2048\r\nrr_specular = f0\r\ndata_dir = portable\r\n";
        std::fs::write(&path, old).unwrap();
        let mut ini = Ini::load(&path);
        assert!(ini.is_old());
        let others = ini.renew().unwrap();
        assert!(!ini.is_old() && !Ini::load(&path).is_old());
        assert_eq!([ini.get("priority"), ini.get("stretch"), ini.get("rr_specular")], ["normal", "off", "f0"]);
        assert_eq!(std::fs::read_to_string(dir.join(BEFORE)).unwrap(), old);
        let settings: Vec<_> = others.iter().flat_map(|(key, value)| moved(key, value)).collect();
        let settings: Vec<_> = settings.iter().map(|(key, value)| (*key, &**value)).collect();
        assert_eq!(
            settings,
            [
                ("frame_rate", "uncapped"),
                ("resolution", "3440x1440"),
                ("hdr", "on"),
                ("hdr_interface_white", "200"),
                ("vignette", "off"),
                ("dark_edges", "off"),
                ("aim_vignette", "off"),
                ("upscaler_mode", "ultra quality"),
                ("upscaler", "fsr"),
                ("frame_generation", "6x"),
                ("mfg_unlocker", "on"),
                ("haptics_gain", "12 dB"),
            ]
        );
        assert_eq!(others.iter().filter_map(|(key, value)| moved_key(key, value)).collect::<Vec<_>>(), [("AimSensitivity", "0.00225".to_owned())]);
        // Another time nothing is written over.
        std::fs::write(&path, "priority = high\r\n").unwrap();
        assert!(Ini::load(&path).renew().unwrap().is_empty());
        assert_eq!(std::fs::read_to_string(dir.join(BEFORE)).unwrap(), old);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The whole file as that launcher makes it chooses nothing.
    #[test]
    fn its_defaults_choose_nothing() {
        for (key, value) in [
            ("frame_rate", "default"), ("resolution", "default"), ("display_mode", "default"), ("ds_triggers", "auto"), ("ds_lightbar", "default"), ("overlay", "default"),
            ("hdr", "off"), ("hdr_paper_white", "150"), ("hdr_max_nits", "display"), ("depth_of_field", "on"), ("ds_touchpad", "auto"), ("upscaler", "default"), ("mfg_unlocker", "off"),
        ] {
            assert!(moved(key, value).is_empty(), "{key} = {value}");
        }
        for (key, value) in [("mouse_camera", "direct"), ("map_mouse", "on"), ("mouse_sensitivity", "default"), ("mouse_invert", "default"), ("vehicle_camera", "default"), ("prompts", "default"), ("controls", "default")] {
            assert_eq!(moved_key(key, value), None, "{key} = {value}");
        }
        assert!(MOVED.iter().all(|m| game::setting(m.1).is_some()));
    }

    #[test]
    fn a_key_the_file_lacks_comes_with_its_comment() {
        let dir = folder("add");
        let path = dir.join("options.ini");
        std::fs::write(&path, "; mine\r\npriority = normal\r\n").unwrap();
        let mut ini = Ini::load(&path);
        ini.set("trainer", "on").unwrap();
        let again = Ini::load(&path);
        assert_eq!([again.get("trainer"), again.get("priority")], ["on", "normal"]);
        assert!(again.help("trainer").starts_with("The menu of the Z-ROX trainer"), "{}", again.help("trainer"));
        assert_eq!(again.help("priority"), "mine");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
