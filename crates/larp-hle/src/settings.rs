//! The layer's settings for the title (`larp_game::settings`): the
//! settings file beside the saves, the values it gives put into the
//! title's settings blocks at the title's own points, and the menu over
//! the game that changes them (F10, [`input`]).
//!
//! How a value reaches the title: at the entry of every
//! `frame_settings_mgr_apply` ([`applying`]), the block the title is about
//! to make current gets every value of ours, so the boot apply has them
//! before anything reads them. What this run puts in is fixed at the start
//! for an option that takes effect at the next start. An option that takes
//! effect while the title runs is changed the way the title's menu pages
//! change a setting: at the entry of the condition of the settings
//! manager's update ([`asking`]), which the title asks every frame, a copy
//! of the current block with the new value goes to the manager's set. The set keeps it as
//! pending, which the update then commits through the apply, or, for a
//! field of the title's restart list, as restart-pending with a frame
//! reset asked for, which the render thread commits at its next frame
//! boundary before it makes the renderer's resources again
//! (`larp_game::settings::When::Reset`).

mod extra;
mod file;
mod look;
mod menu;
pub mod pause;
mod share;

use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU32, AtomicUsize, Ordering};

use larp_game::hooks::SettingsManager;
use larp_game::settings::{
    BLOCK_SIZE, Choice, Kind, SETTINGS, Setting, Target, When, parse_output_size, size, size_of,
};

pub use menu::{
    BACK, CONFIRM, DOWN, FIRST_PERSON, LEFT, NEXT_PAGE, PREV_PAGE, RESET, RESET_ALL, RIGHT, TOGGLE, UP, UPSCALE, from_pad,
    input_with_state, is_open,
};
pub(crate) use menu::{CLOSING_ESC, CLOSING_F10, closing_inputs, closing_pad_buttons};
#[cfg(test)]
pub(crate) use menu::{SWALLOW_MAX, Swallow};

/// An option's value: one of its choices, or `None`, the title's own (the
/// layer's, for one of the layer's options).
type Pick = Option<usize>;

struct Opt {
    def: &'static Setting,
    /// The file's value.
    wanted: Pick,
    /// What this run puts into the title: the file's value at the start for
    /// an option that takes effect at the next start, the last one given to
    /// the title for one that takes effect at once.
    running: Pick,
    /// A change of an option that takes effect at once, waiting for the
    /// manager's next update.
    queued: Option<Pick>,
    /// The title's own value as its blocks carry it where ours is not in
    /// them (read at its first apply for every option).
    title: Option<f64>,
    /// The environment's value, when a variable fixes the option: its text
    /// and the number.
    env: Option<(String, f64)>,
}

impl Opt {
    /// The number this run writes, if any.
    fn written(&self) -> Option<f64> {
        self.env
            .as_ref()
            .map(|e| e.1)
            .or_else(|| self.running.map(|i| self.def.choices[i].value))
    }

    /// When a change takes effect in this run. One of the layer's own
    /// options does not go through the title's settings manager.
    fn when(&self, live: bool) -> When {
        if self.def.key == "rt_local_shadows" && rt_local_booted_off() {
            return When::Start("started off: their pool is made once, at boot");
        }
        match self.def.when {
            _ if matches!(self.def.target, Target::HudPlacement | Target::HudScale)
                && larp_gpu::hud_layout::virtual_hud() =>
            {
                if larp_gpu::hud_layout::live() {
                    When::Reset
                } else {
                    When::Start("the experimental HUD frame reset is unavailable")
                }
            }
            When::Now | When::Reset if !live && self.def.target.in_block() => {
                When::Start("no hook of the condition of the settings manager's update")
            }
            When::Reset if matches!(self.def.target, Target::Upscaler | Target::UpscalerScale) && !larp_gpu::dlss::live() => {
                When::Start("neither DLSS nor FSR is there, or no hook of the title's frame reset")
            }
            w => w,
        }
    }

    fn text(&self, pick: Pick) -> String {
        match pick {
            Some(i) => self.def.choices[i].text.to_owned(),
            None if let Some(ours) = self.def.target.layer_default() => format!("default ({ours})"),
            None => match self.title {
                Some(v) => format!("title ({})", self.number(v)),
                None => "title".to_owned(),
            },
        }
    }

    /// Display text for the F10 overlay menu (localised, unlike [`Self::text`]).
    fn display_text(&self, pick: Pick) -> String {
        match pick {
            Some(i) => display_choice(self.def.target, self.def.choices[i].text),
            None if let Some(ours) = self.def.target.layer_default() => {
                let default_word = larp_core::i18n::text("menu.value.default");
                let ours_label = match self.def.target {
                    Target::Upscaler | Target::FrameGenerator => {
                        larp_core::i18n::text("menu.default.dlss_or_fsr").to_owned()
                    }
                    _ => display_choice(self.def.target, ours),
                };
                format!("{default_word} ({ours_label})")
            }
            None => {
                let title_word = larp_core::i18n::text("menu.value.title");
                match self.title {
                    Some(v) => format!("{title_word} ({})", self.number(v)),
                    None => title_word.to_owned(),
                }
            }
        }
    }

    /// A number as its choice's text if one has it.
    fn number(&self, v: f64) -> String {
        if let Some(c) = self.def.choices.iter().find(|c| (c.value - v).abs() < 1e-4) {
            return c.text.to_owned();
        }
        if let Target::OutputSize { .. } = self.def.target {
            let (w, h) = size_of(v);
            return format!("{w}x{h}");
        }
        let t = format!("{v:.3}");
        t.trim_end_matches('0').trim_end_matches('.').to_owned()
    }
}

struct State {
    path: PathBuf,
    file: file::File,
    opts: Vec<Opt>,
    menu: menu::Menu,
    /// The title's settings manager as the hooks found it, and whether its
    /// update is hooked (changes at once).
    manager: Option<&'static SettingsManager>,
    live: bool,
    /// The title's first apply was seen.
    applied: bool,
}

static STATE: Mutex<Option<State>> = Mutex::new(None);
/// A change waits for the manager's update: the one thing the update's
/// hook reads while none does.
static QUEUED: AtomicBool = AtomicBool::new(false);
/// The title's settings manager update's condition was hooked: a change
/// made while the title runs takes effect at once, and [`asking`] runs
/// every frame (the LOD scale's hold rides on it).
static LIVE: AtomicBool = AtomicBool::new(false);
/// The option the LOD hold follows (`lod_scale` before its rename, which
/// `larp_game::settings` still maps to this key).
const LOD_KEY: &str = "object_detail_distance";
/// The world LOD scale the [`LOD_KEY`] option asked for, as f32 bits (`0` =
/// nothing asked): the title's LOD start-up stores 1.0 over it and a
/// subsystem init 0.0, and its per-frame consumer divides by it, so
/// [`lod_scale_once`] puts the asked value back.
static LOD_WANT: AtomicU32 = AtomicU32::new(0);
/// Where the title keeps that scale in the image (the table's global; `0`
/// until `apps/larp` `hooks.rs` `lod_scale` installed it).
static LOD_SCALE_AT: AtomicUsize = AtomicUsize::new(0);
/// Corrections said so far, to the log's sixteen lines a run.
static LOD_SAID: AtomicU8 = AtomicU8::new(0);
/// `rt_local_shadows` as the title's first apply left it ([`rt_local_boot`]; `0`: not applied
/// yet). The title makes the shadows' pool once, at boot: one slot when they start off, 33 when
/// on. Turned on later in the run, its job reads past that one slot and the process dies
/// (sov87's larp-rt-ultra guide), so a change from off waits for the next start.
static RT_LOCAL_BOOT: AtomicU32 = AtomicU32::new(0);

/// [`RT_LOCAL_BOOT`] for the value the title's first apply makes current: `1` off, `2` on.
fn rt_local_boot(value: f64) -> u32 {
    if value <= 0.0 { 1 } else { 2 }
}

/// `rt_local_shadows` started off in this run: turning it on waits for the next start.
fn rt_local_booted_off() -> bool {
    RT_LOCAL_BOOT.load(Ordering::Relaxed) == 1
}
/// Whether the F10 settings menu overlay is currently open (lock-free read).
static MENU_OPEN: AtomicBool = AtomicBool::new(false);

/// Native nofilter's groups held at neutral (`larp_game::settings::NOFILTER_*`
/// bits): the menu and the `LARP_NOFILTER_*` variables write it, the title's
/// timecycle update (`apps/larp` `timecycle`) reads it every frame. All off
/// unless asked.
static NOFILTER: AtomicU8 = AtomicU8::new(0);
/// Where native nofilter's timecycle hook stands (`NOFILTER_HOOK_*`).
static NOFILTER_HOOK: AtomicU8 = AtomicU8::new(NOFILTER_HOOK_NONE);
/// Not placed: another build, or nothing asked at the start (see `apps/larp` `timecycle`).
pub const NOFILTER_HOOK_NONE: u8 = 0;
/// Placed: every change applies from the next frame.
pub const NOFILTER_HOOK_PLACED: u8 = 1;
/// Left out: the title's code there is not what it was written for (VISE's
/// own timecycle hook, or another mod's).
pub const NOFILTER_HOOK_OTHER_CODE: u8 = 2;

/// The rain fix's F10 choice (`RAIN_FIX_*`). The menu writes only the
/// choice; the weather thread (`apps/larp` `rain`) owns every title write.
static RAIN_FIX: AtomicU8 = AtomicU8::new(RAIN_FIX_FOLLOW);
/// The dynamic weather update is hooked for the rain fix.
static RAIN_HOOK: AtomicBool = AtomicBool::new(false);
const RAIN_FIX_FOLLOW: u8 = 0;
const RAIN_FIX_OFF: u8 = 1;
const RAIN_FIX_ON: u8 = 2;

/// The rain fix's F10 override: `None` follows `LARP_RAIN_FIX` (on when
/// unset), so the variable never locks the menu.
pub fn rain_fix() -> Option<bool> {
    match RAIN_FIX.load(Ordering::Relaxed) {
        RAIN_FIX_OFF => Some(false),
        RAIN_FIX_ON => Some(true),
        _ => None,
    }
}

/// Said once at the start, after the weather update hook is in place.
pub fn set_rain_hook_available() {
    RAIN_HOOK.store(true, Ordering::Relaxed);
}

/// The nofilter groups to hold at neutral this frame.
pub fn nofilter_mask() -> u8 {
    NOFILTER.load(Ordering::Relaxed) & larp_game::settings::NOFILTER_ALL
}

fn set_nofilter(bit: u8, off: bool) {
    if off {
        NOFILTER.fetch_or(bit, Ordering::Relaxed);
    } else {
        NOFILTER.fetch_and(!bit, Ordering::Relaxed);
    }
}

/// Said once by `apps/larp` `timecycle` before the title runs.
pub fn set_nofilter_hook(state: u8) {
    NOFILTER_HOOK.store(state, Ordering::Relaxed);
}

fn nofilter_status() -> String {
    match NOFILTER_HOOK.load(Ordering::Relaxed) {
        NOFILTER_HOOK_PLACED => String::new(),
        NOFILTER_HOOK_OTHER_CODE => {
            "Not placed: timecycle code hooked already (VISE?). Use one or the other.".into()
        }
        _ => "Not placed this run: build 1.0.2.1 only, and one row on at the start.".into(),
    }
}

pub(super) fn menu_open() -> bool {
    MENU_OPEN.load(Ordering::Relaxed)
}

pub(super) fn set_menu_open(open: bool) {
    MENU_OPEN.store(open, Ordering::Relaxed);
}

#[cfg(test)]
pub(crate) fn set_menu_open_for_test(open: bool) {
    set_menu_open(open);
}

fn state() -> std::sync::MutexGuard<'static, Option<State>> {
    STATE.lock().unwrap_or_else(|e| e.into_inner())
}

/// Held by the tests that install a [`State`] or change the LOD hold's
/// globals, so they do not run over each other.
#[cfg(test)]
pub(crate) fn test_globals() -> std::sync::MutexGuard<'static, ()> {
    static HELD: Mutex<()> = Mutex::new(());
    HELD.lock().unwrap_or_else(|e| e.into_inner())
}

fn output_size_alias(text: &str) -> &str {
    let t = text.trim();
    if t.eq_ignore_ascii_case("4k") || t.eq_ignore_ascii_case("2160p") {
        "3840x2160"
    } else if t.eq_ignore_ascii_case("1440p") {
        "2560x1440"
    } else if t.eq_ignore_ascii_case("1080p") {
        "1920x1080"
    } else if t.eq_ignore_ascii_case("936p") {
        "1664x936"
    } else if t.eq_ignore_ascii_case("720p") {
        "1280x720"
    } else {
        t
    }
}

/// The choice of `s` whose text is `value` (any case) or whose number it
/// is, former levels included (`larp_game::settings::FORMER_LEVELS`);
/// `Some(None)` for `default`, `None` if it is neither.
fn parse(s: &Setting, value: &str) -> Option<Pick> {
    if value.eq_ignore_ascii_case("default") {
        return Some(None);
    }
    let lookup = if matches!(s.target, Target::OutputSize { .. }) {
        output_size_alias(value)
    } else {
        value
    };
    if let Some(i) = s.choice_named(lookup) {
        return Some(Some(i));
    }
    let n = value.parse::<f64>().ok()?;
    s.choice_of(n).map(Some)
}

/// `value` as a pick of `s`, as [`parse`] takes it. An output size may also
/// be any valid `WxH`: one that is no preset is added after the presets of
/// the returned setting, so the menu and the file handle it as any choice.
/// The addition is leaked; this runs only while the file is loaded.
fn parse_or_add(s: &'static Setting, value: &str) -> Result<(&'static Setting, Pick), Option<String>> {
    if let Some(pick) = parse(s, value) {
        return Ok((s, pick));
    }
    if !matches!(s.target, Target::OutputSize { .. }) {
        return Err(None);
    }
    let (width, height) = parse_output_size(value).map_err(Some)?;
    let v = size(width, height);
    if let Some(i) = s.choices.iter().position(|c| c.value == v) {
        return Ok((s, Some(i)));
    }
    let mut choices = s.choices.to_vec();
    choices.push(Choice {
        text: Box::leak(format!("{width}x{height}").into_boxed_str()),
        value: v,
    });
    let added = Box::leak(Box::new(Setting {
        choices: Box::leak(choices.into_boxed_slice()),
        ..*s
    }));
    Ok((added, Some(added.choices.len() - 1)))
}

/// The environment's value for `s`, if a variable fixes it.
fn env(s: &Setting) -> Option<(String, f64)> {
    let var = s.env?;
    let text = if matches!(s.target, Target::OutputSize { .. }) {
        ["LARP_NATIVE_OUTPUT", "LARP_NATIVE_SIZE", var]
            .into_iter()
            .find_map(|name| std::env::var(name).ok())?
    } else if s.target == Target::RayReconstruction {
        [var, "LARP_RAY_RECONSTRUCTION"]
            .into_iter()
            .find_map(|name| std::env::var(name).ok())?
    } else {
        std::env::var(var).ok()?
    };
    let value = match s.target {
        // One of the option's own values, by its text (as `settings.ini`
        // takes it), or a part of the output's size.
        Target::UpscalerScale => {
            let t = text.trim();
            s.choices
                .iter()
                .find(|c| c.text.eq_ignore_ascii_case(t))
                .map(|c| c.value)
                .or_else(|| t.parse::<f64>().ok().filter(|v| (0.33..=1.0).contains(v)))
        }
        Target::Field { .. } => text
            .trim()
            .parse::<u32>()
            .ok()
            .filter(|r| (1..=1000).contains(r))
            .map(f64::from),
        // One of the option's own values, by its text, or its number; off
        // (`off` or `0`) also leaves the title's upscaler unhooked
        // (`larp_gpu::dlss::wanted`).
        Target::Upscaler | Target::FrameGenerator => match text.trim() {
            "0" if s.target == Target::Upscaler => Some(0.0),
            "1" => Some(1.0),
            "2" => Some(2.0),
            "3" => Some(3.0),
            "4" if s.target == Target::FrameGenerator => Some(4.0),
            "5" if s.target == Target::FrameGenerator => Some(5.0),
            t => s.choices.iter().find(|c| c.text.eq_ignore_ascii_case(t)).map(|c| c.value),
        },
        // A strength from 0 to 1, or off.
        Target::Sharpening => match text.trim() {
            t if t.eq_ignore_ascii_case("off") => Some(0.0),
            t => t.parse::<f64>().ok().filter(|v| (0.0..=1.0).contains(v)),
        },
        Target::Exposure => match text.trim() {
            t if t.eq_ignore_ascii_case("off") => Some(0.0),
            t => t.parse::<f64>().ok().filter(|v| (-2.0..=2.0).contains(v)),
        },
        Target::ColorPreset => {
            s.choices.iter().find(|c| c.text.eq_ignore_ascii_case(text.trim())).map(|c| c.value)
        }
        Target::ColorTemperature => text.trim().parse::<f64>().ok().filter(|v| (-1.0..=1.0).contains(v)),
        Target::ColorTint => text.trim().parse::<f64>().ok().filter(|v| (-0.5..=0.5).contains(v)),
        Target::HdrPaperWhite => larp_gpu::hdr::parse_paper_white(&text).map(f64::from),
        Target::HdrToneMap | Target::HdrSceneWhite | Target::HdrUiWhite | Target::HdrBlackFloor => None,
        Target::ColorContrast => text.trim().parse::<f64>().ok().filter(|v| (0.5..=1.5).contains(v)),
        Target::ColorSaturation => text.trim().parse::<f64>().ok().filter(|v| (0.0..=2.0).contains(v)),
        // One of the option's own values, by its text.
        Target::HudPlacement | Target::HudScale | Target::Reflex | Target::Fov(_) => {
            s.choices.iter().find(|c| c.text.eq_ignore_ascii_case(text.trim())).map(|c| c.value)
        }
        Target::AntiLag2 => match text.trim() {
            "0" => Some(0.0),
            "1" => Some(1.0),
            t => s.choices.iter().find(|c| c.text.eq_ignore_ascii_case(t)).map(|c| c.value),
        },
        Target::FrameWarp => {
            larp_gpu::framewarp::Mode::parse(&text).map(|m| f64::from(m as u8))
        }
        // Degrees, with the same parse and clamp as `larp_gpu::framewarp`.
        Target::FrameWarpReach => larp_gpu::framewarp::parse_reach_env(&text).map(f64::from),
        // The same, or the variable's numbers: 0 none, 1 or 2 one picture
        // to each frame, 3 two, 4 three, 5 four, 6 five.
        Target::FrameGeneration => match text.trim() {
            "0" => Some(0.0),
            "1" | "2" => Some(1.0),
            "3" => Some(2.0),
            "4" => Some(3.0),
            "5" => Some(4.0),
            "6" => Some(5.0),
            t => s.choices.iter().find(|c| c.text.eq_ignore_ascii_case(t)).map(|c| c.value),
        },
        // A preset by its text (`2560x1440`) or shorthand (`1440p`), else any
        // valid `WxH`.
        Target::OutputSize { .. } => {
            let key = output_size_alias(&text);
            s.choices
                .iter()
                .find(|c| c.text.eq_ignore_ascii_case(key))
                .map(|c| c.value)
                .or_else(|| match parse_output_size(key) {
                    Ok((width, height)) => Some(size(width, height)),
                    Err(why) => {
                        tracing::warn!("settings: resolution from the environment: {why}");
                        None
                    }
                })
        }
        // The levels down, 0 to 2 (0 or 1 for a switch), or one of the
        // option's own values.
        Target::TextureDetail | Target::FirstPerson => match text.trim() {
            "0" => Some(0.0),
            "1" => Some(1.0),
            "2" if s.target == Target::TextureDetail => Some(2.0),
            t => s.choices.iter().find(|c| c.text.eq_ignore_ascii_case(t)).map(|c| c.value),
        },
        // Any text goes: `larp_gpu::framecap` reads the variable itself (`auto`, `off`, 30 to 360).
        Target::FrameCap | Target::FramePacing => {
            Some(s.choices.iter().find(|c| c.text.eq_ignore_ascii_case(text.trim())).map_or(-1.0, |c| c.value))
        }
        Target::NvapiCvv | Target::HeatHaze | Target::NoFilter(_) | Target::RayReconstruction => {
            match text.trim().to_ascii_lowercase().as_str() {
            "0" | "off" | "false" | "no" => Some(0.0),
            "1" | "on" | "true" | "yes" => Some(1.0),
            _ => None,
            }
        }
        Target::NeuralRendering | Target::NeuralRenderingScale | Target::RainFix => None,
        Target::Language => {
            let trimmed = text.trim();
            if trimmed.eq_ignore_ascii_case("auto") || trimmed.eq_ignore_ascii_case("system") {
                Some(-1.0)
            } else {
                larp_core::i18n::language_tag(trimmed)
                    .and_then(|tag| s.choices.iter().find(|c| c.text.eq_ignore_ascii_case(tag)))
                    .map(|c| c.value)
            }
        }
    };
    match value {
        Some(v) => Some((text.trim().to_owned(), v)),
        None => {
            tracing::warn!("settings: {var}={text} is not a value this option takes, not used");
            None
        }
    }
}

/// Gives the layer the value of one of its own options that takes effect
/// while the title runs (`None`: its default); nothing for the others.
fn ours(target: Target, value: Option<f64>) {
    use larp_gpu::reflex::{self, Mode};
    match target {
        Target::Reflex => reflex::set(match value {
            Some(0.0) => Mode::Off,
            Some(2.0) => Mode::Boost,
            _ => Mode::On,
        }),
        Target::AntiLag2 => larp_gpu::antilag::set(value == Some(1.0)),
        Target::FrameWarp => larp_gpu::framewarp::set_mode(larp_gpu::framewarp::Mode::from_u8(
            value.unwrap_or(0.0) as u8,
        )),
        Target::FrameWarpReach => larp_gpu::framewarp::set_reach(value.map(|v| v as f32)),
        Target::FrameGeneration => {
            larp_gpu::dlssfg::ask(value.unwrap_or(0.0) as u32);
        }
        Target::Upscaler => larp_gpu::dlss::ask_upscaler(value.map(|v| v as u32)),
        Target::UpscalerScale => larp_gpu::dlss::ask_scale(value.unwrap_or(f64::from(larp_gpu::dlss::DEFAULT_SCALE))),
        // Unset: 0.2, after Victory Bogdy V2.5.0 (GPL-3.0); an explicit off or 0 stays off.
        Target::Sharpening => {
            larp_gpu::sharpen::ask(value.unwrap_or(larp_game::settings::DEFAULT_SHARPENING))
        }
        Target::RayReconstruction => larp_gpu::rr::ask(value.map(|v| v != 0.0)),
        Target::NeuralRendering => larp_gpu::dlss::nr::ask(value.map(|v| v != 0.0)),
        Target::NeuralRenderingScale => larp_gpu::dlss::nr::ask_scale(value),
        Target::Exposure => larp_gpu::planes::ask_exposure(value.unwrap_or(0.0)),
        Target::ColorPreset => larp_gpu::planes::ask_color_preset(value.unwrap_or(0.0) as u32),
        Target::ColorTemperature => larp_gpu::planes::ask_color_temperature(value.unwrap_or(0.0)),
        Target::ColorTint => larp_gpu::planes::ask_color_tint(value.unwrap_or(0.0)),
        Target::HdrPaperWhite => larp_gpu::hdr::ask_paper_white(value.map(|v| v as f32)),
        Target::HdrToneMap => larp_gpu::hdr::ask_tone_map(value.and_then(|v| {
            larp_gpu::hdr::ToneMap::ALL.iter().map(|&(t, _)| t).find(|&t| f64::from(t as u8) == v)
        })),
        Target::HdrSceneWhite => larp_gpu::hdr::ask_renodx(larp_gpu::hdr::RenoDx::GameNits, value.map(|v| v as f32)),
        Target::HdrUiWhite => {
            larp_gpu::hdr::ask_renodx(larp_gpu::hdr::RenoDx::UiNits, value.filter(|&v| v > 0.0).map(|v| v as f32))
        }
        Target::HdrBlackFloor => larp_gpu::hdr::ask_renodx(larp_gpu::hdr::RenoDx::Flare, value.map(|v| v as f32)),
        Target::ColorContrast => larp_gpu::planes::ask_color_contrast(value.unwrap_or(1.0)),
        Target::ColorSaturation => larp_gpu::planes::ask_color_saturation(value.unwrap_or(1.0)),
        Target::HudPlacement => larp_gpu::hud_layout::ask_placement(value.unwrap_or(0.0)),
        Target::HudScale => larp_gpu::hud_layout::ask_scale(value.unwrap_or(1.0)),
        Target::FrameGenerator => larp_gpu::dlssfg::ask_generator(value.map(|v| v as u32)),
        Target::TextureDetail => larp_gpu::cardmem::ask_texture_drop(value.unwrap_or(0.0) as u32),
        Target::NvapiCvv => larp_gpu::nvapi::ask(value.is_some_and(|v| v >= 0.5)),
        Target::HeatHaze => larp_gpu::postfx::ask_heat_haze(value.is_none_or(|v| v >= 0.5)),
        Target::NoFilter(bit) => set_nofilter(bit, value.is_some_and(|v| v >= 0.5)),
        Target::RainFix => RAIN_FIX.store(value.map_or(RAIN_FIX_FOLLOW, |v| if v >= 0.5 { RAIN_FIX_ON } else { RAIN_FIX_OFF }), Ordering::Relaxed),
        Target::FirstPerson => crate::firstperson::set(value == Some(1.0)),
        Target::Fov(view) => crate::fov::set(view, value.map(|v| v as f32)),
        // Read at the first present; the variables there win.
        Target::FrameCap => larp_gpu::framecap::ask_cap(match value {
            Some(1.0) => Some("auto".to_owned()),
            Some(v) if v >= 30.0 => Some(format!("{v}")),
            _ => None,
        }),
        Target::FramePacing => larp_gpu::framecap::ask_smooth(value == Some(1.0)),
        Target::Language => {
            const LANG_TAGS: [&str; 11] =
                ["en", "de", "fr", "pl", "tr", "zh-CN", "zh-TW", "es", "pt-BR", "ru", "it"];
            let tag = match value {
                Some(v) if v >= 0.0 => LANG_TAGS.get(v as usize).copied(),
                _ => None,
            };
            larp_core::i18n::set_language(tag);
        }
        Target::Field { .. } | Target::OutputSize { .. } => {}
    }
}

fn display_choice(target: Target, text: &str) -> String {
    if target == Target::Language {
        return larp_core::i18n::language_name(text).unwrap_or(text).to_owned();
    }
    let key = match text {
        "off" => Some("menu.choice.off"),
        "on" => Some("menu.choice.on"),
        "low" => Some("menu.choice.low"),
        "medium" => Some("menu.choice.medium"),
        "high" => Some("menu.choice.high"),
        "ultra" => Some("menu.choice.ultra"),
        "native" => Some("menu.choice.native"),
        "ultra quality" => Some("menu.choice.ultra_quality"),
        "quality" => Some("menu.choice.quality"),
        "balanced" => Some("menu.choice.balanced"),
        "performance" => Some("menu.choice.performance"),
        "ultra performance" => Some("menu.choice.ultra_performance"),
        "boost" => Some("menu.choice.boost"),
        "full" => Some("menu.choice.full"),
        "1 level down" => Some("menu.choice.1_level_down"),
        "2 levels down" => Some("menu.choice.2_levels_down"),
        "auto" => Some("menu.choice.auto"),
        _ => None,
    };
    key.map_or_else(|| text.to_owned(), |k| larp_core::i18n::text(k).to_owned())
}

/// How one of the layer's own options stands, where it can say: a line
/// for the menu, empty with nothing to say.
fn ours_status(def: &Setting) -> String {
    if matches!(
        def.key,
        "hdr_peak_brightness" | "hdr_black_level" | "hdr_brightness" | "hdr_paper_white"
    ) {
        if !larp_gpu::hdr::hdr_active() {
            return "No effect while HDR10 is inactive.".into();
        }
        if def.key == "hdr_peak_brightness"
            && let Some([_, peak, _]) = larp_gpu::hdr::display_info()
        {
            return format!("HDR10 display peak used by the game is {peak:.0} nits.");
        }
    }
    match def.target {
        Target::HdrPaperWhite => larp_gpu::hdr::status(),
        Target::HdrToneMap | Target::HdrSceneWhite | Target::HdrUiWhite | Target::HdrBlackFloor => {
            larp_gpu::hdr::renodx_status()
        }
        Target::Reflex => larp_gpu::reflex::status(),
        Target::FrameWarp | Target::FrameWarpReach => larp_gpu::framewarp::status(),
        Target::AntiLag2 => String::new(),
        Target::FrameGeneration => larp_gpu::dlssfg::status(),
        Target::Upscaler | Target::UpscalerScale => larp_gpu::dlss::status(),
        Target::Sharpening => larp_gpu::sharpen::status(),
        Target::RayReconstruction => larp_gpu::rr::status(),
        Target::NeuralRendering | Target::NeuralRenderingScale => larp_gpu::dlss::nr::status(),
        Target::Exposure => larp_gpu::planes::exposure_status(),
        Target::ColorPreset
        | Target::ColorTemperature
        | Target::ColorTint
        | Target::ColorContrast
        | Target::ColorSaturation => larp_gpu::planes::color_grade_status(),
        Target::HudPlacement | Target::HudScale => String::new(),
        Target::FrameGenerator => larp_gpu::dlssfg::status(),
        Target::TextureDetail => larp_gpu::cardmem::texture_drop_status(),
        Target::NvapiCvv => larp_gpu::nvapi::status(),
        Target::NoFilter(_) => nofilter_status(),
        Target::RainFix if !RAIN_HOOK.load(Ordering::Relaxed) => "Not placed: build 1.0.2.1 weather hook only.".into(),
        Target::RainFix => String::new(),
        Target::HeatHaze
        | Target::Language
        | Target::FirstPerson
        | Target::Fov(_)
        | Target::FrameCap
        | Target::FramePacing
        | Target::Field { .. }
        | Target::OutputSize { .. } => String::new(),
    }
}

pub use extra::{set_by_menu, shader_heap_is};

/// The menu's own file beside the settings file (`menu::menu_file`).
fn menu_path(settings: &Path) -> PathBuf {
    settings.with_file_name("menu_style.ini")
}

/// A settings file's text, decoded as `controls.ini` is
/// (`mouse::decode_controls`): UTF-16 by its byte order mark, else UTF-8
/// with any byte that is not (a code page's accented letter in a comment)
/// replaced, and without a leading byte order mark. Read as strict UTF-8,
/// such a file was refused whole: none of its values was used, and the
/// menu's next change wrote it anew from what it had, nothing.
fn read_text(path: &Path) -> std::io::Result<String> {
    let text = crate::modules::gameinput::mouse::decode_controls(&std::fs::read(path)?);
    Ok(match text.strip_prefix('\u{FEFF}') {
        Some(rest) => rest.to_owned(),
        None => text,
    })
}

/// The menu's own file as key and value.
fn menu_values(settings: &Path) -> std::collections::BTreeMap<String, String> {
    let text = read_text(&menu_path(settings)).unwrap_or_default();
    text.lines()
        .filter_map(|l| {
            let (k, v) = l.split_once('=')?;
            Some((k.trim().to_owned(), v.trim().to_owned()))
        })
        .filter(|(k, v)| !k.is_empty() && !v.is_empty())
        .collect()
}

/// A value of the menu's own file beside `settings`.
pub fn menu_value(settings: &Path, key: &str) -> Option<String> {
    menu_values(settings).remove(key)
}

/// The settings file's keys that are the layer's own and no option of the
/// menu: `larp run` reads them before the title starts ([`layer_value`]).
pub const LAYER_KEYS: &[&str] = &["pipeline_cache_dir", "keep_graphics_pipelines", "rr_raw"];

/// The value of one of the layer's own keys ([`LAYER_KEYS`]) in the
/// settings file at `settings`, as written (its last line); none without
/// the file or the key.
pub fn layer_value(settings: &Path, key: &str) -> Option<String> {
    let text = read_text(settings).ok()?;
    // A value with a replaced byte (a folder named in a code page) names
    // no folder that is there: as if the key were not written.
    let value = layer_value_in(&text, key)?;
    if value.contains('\u{FFFD}') {
        tracing::warn!(
            "settings: {} `{key}` has a byte that is not text in UTF-8 or UTF-16, so it is not used",
            settings.display()
        );
        return None;
    }
    Some(value)
}

fn layer_value_in(text: &str, key: &str) -> Option<String> {
    let file = file::File::parse(text);
    let mut value = None;
    for e in file.entries() {
        if e.key == key {
            value = Some(e.value.to_owned());
        }
    }
    value
}

#[cfg(test)]
mod layer_tests {
    use super::{LAYER_KEYS, SETTINGS, file, layer_value, layer_value_in, menu_value};

    #[test]
    fn a_layer_key_is_read_as_written_whatever_its_section() {
        let text = "[picture]\nresolution = default\n\n[layer]\npipeline_cache_dir = D:\\larp cache\\pipelines ; mine\n";
        assert_eq!(layer_value_in(text, "pipeline_cache_dir").as_deref(), Some(r"D:\larp cache\pipelines"));
    }

    #[test]
    fn the_last_line_of_a_layer_key_counts_and_a_missing_key_is_none() {
        let text = "pipeline_cache_dir = D:\\a\npipeline_cache_dir = default\n";
        assert_eq!(layer_value_in(text, "pipeline_cache_dir").as_deref(), Some("default"));
        assert_eq!(layer_value_in("[picture]\n", "pipeline_cache_dir"), None);
    }

    /// A settings file saved as UTF-16 (PowerShell 5's `>` and `Out-File`,
    /// Notepad's "Unicode") or with one code-page byte (an accented comment
    /// saved as ANSI) is read, as `controls.ini` is; a value with a byte
    /// that is not UTF-8 is taken as not written.
    #[test]
    fn a_settings_file_that_is_not_utf8_is_read() {
        let dir = std::env::temp_dir().join(format!("larp-settings-text-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("a scratch folder");
        let settings = dir.join("settings.ini");
        let utf16 = |text: &str| {
            let mut bytes = vec![0xFF, 0xFE];
            bytes.extend(text.encode_utf16().flat_map(u16::to_le_bytes));
            bytes
        };

        let text = "keep_graphics_pipelines = 0\r\npipeline_cache_dir = D:\\cache\r\n";
        std::fs::write(&settings, utf16(text)).unwrap();
        let from_utf16 = (
            layer_value(&settings, "keep_graphics_pipelines"),
            layer_value(&settings, "pipeline_cache_dir"),
        );

        std::fs::write(&settings, b"; r\xE9glages\npipeline_cache_dir = D:\\cache\n").unwrap();
        let beside_a_code_page_comment = layer_value(&settings, "pipeline_cache_dir");

        std::fs::write(&settings, b"pipeline_cache_dir = D:\\cach\xE9\n").unwrap();
        let a_code_page_path = layer_value(&settings, "pipeline_cache_dir");

        std::fs::write(dir.join("menu_style.ini"), utf16("console = series-s\n")).unwrap();
        let menu = menu_value(&settings, "console");

        let _ = std::fs::remove_dir_all(&dir);
        assert_eq!(from_utf16, (Some("0".to_owned()), Some(r"D:\cache".to_owned())));
        assert_eq!(beside_a_code_page_comment.as_deref(), Some(r"D:\cache"));
        assert_eq!(a_code_page_path, None);
        assert_eq!(menu.as_deref(), Some("series-s"));
    }

    #[test]
    fn layer_keys_are_no_menu_options_and_the_default_file_has_each() {
        let text = file::default_text();
        for key in LAYER_KEYS {
            assert!(SETTINGS.iter().all(|s| s.key != *key), "{key} is also an option");
            assert_eq!(layer_value_in(&text, key).as_deref(), Some("default"), "{key}");
        }
    }
}

/// The console chosen in the settings menu for the next start: true for
/// Series S, false for Series X, none if not chosen.
pub fn chosen_console(settings: &Path) -> Option<bool> {
    match menu_value(settings, "console")?.as_str() {
        "series-s" => Some(true),
        "series-x" => Some(false),
        _ => None,
    }
}

static CONSOLE_FROM_COMMAND_LINE: AtomicBool = AtomicBool::new(false);

/// Whether the command line chose the console (the menu's choice is then
/// not used).
pub fn console_from_command_line(given: bool) {
    CONSOLE_FROM_COMMAND_LINE.store(given, Ordering::Relaxed);
}

/// Writes the file's text, through a new file put in its place.
fn save(path: &Path, text: &str) -> std::io::Result<()> {
    let new = path.with_extension("ini.new");
    std::fs::write(&new, text)?;
    std::fs::rename(&new, path)
}

/// Reads the settings file at `path`, writing it with its defaults first
/// if there is none, and says in the log what it changes. Call before the
/// title runs.
/// Returns the explicitly requested output resolution `(width, height)` from
/// `LARP_RESOLUTION` or `settings.ini`, or `None` when left at default.
pub fn requested_resolution() -> Option<(u32, u32)> {
    let guard = state();
    let s = guard.as_ref()?;
    for o in &s.opts {
        if matches!(o.def.target, Target::OutputSize { .. }) {
            let val = o
                .env
                .as_ref()
                .map(|(_, v)| *v)
                .or_else(|| o.running.map(|i| o.def.choices[i].value));
            if let Some(v) = val {
                return Some(size_of(v));
            }
        }
    }
    None
}

pub fn load(path: PathBuf) {
    let text = match read_text(&path) {
        Ok(text) => text,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            let text = file::default_text();
            match save(&path, &text) {
                Ok(()) => println!(
                    "settings       {} written with its defaults",
                    path.display()
                ),
                Err(e) => tracing::warn!(
                    "settings: {} not written ({e}), the defaults are used",
                    path.display()
                ),
            }
            text
        }
        Err(e) => {
            tracing::warn!(
                "settings: {} not read ({e}), the defaults are used",
                path.display()
            );
            String::new()
        }
    };
    // Read lossily: a menu change saves the file as UTF-8, and such a byte
    // stays U+FFFD from then on, so say where it is while it can be fixed.
    for (i, line) in text.lines().enumerate() {
        if line.contains('\u{FFFD}') {
            tracing::warn!(
                "settings: {} line {}: a byte that is not text in UTF-8 or UTF-16, read as U+FFFD (a change in the menu saves it that way)",
                path.display(),
                i + 1
            );
        }
    }
    let file = file::File::parse(&text);
    let mut opts: Vec<Opt> = SETTINGS
        .iter()
        .map(|def| Opt {
            def,
            wanted: None,
            running: None,
            queued: None,
            title: None,
            env: env(def),
        })
        .collect();
    for line in file.strays() {
        tracing::warn!(
            "settings: {} line {line}: not a `key = value` line, ignored",
            path.display()
        );
    }
    for e in file.entries() {
        // Read by `larp run` before the title starts.
        if LAYER_KEYS.contains(&e.key) {
            continue;
        }
        let Some(o) = opts.iter_mut().find(|o| o.def.key == e.key) else {
            tracing::warn!(
                "settings: {} line {}: unknown key `{}`, ignored",
                path.display(),
                e.line,
                e.key
            );
            continue;
        };
        match parse_or_add(o.def, e.value) {
            Ok((def, pick)) => (o.def, o.wanted) = (def, pick),
            Err(Some(why)) => tracing::warn!(
                "settings: {} line {}: {}: {why}, ignored",
                path.display(),
                e.line,
                e.key
            ),
            Err(None) => tracing::warn!(
                "settings: {} line {}: `{}` is not a value of {} ({}), ignored",
                path.display(),
                e.line,
                e.value,
                e.key,
                file::values(o.def)
            ),
        }
    }
    for o in &mut opts {
        o.running = o.wanted;
        if o.def.target != Target::Language || o.written().is_some() {
            ours(o.def.target, o.written());
        }
    }
    let set: Vec<String> = opts
        .iter()
        .filter(|o| o.wanted.is_some())
        .map(|o| format!("{}={}", o.def.key, o.text(o.wanted)))
        .collect();
    let fixed: Vec<String> = opts
        .iter()
        .filter_map(|o| {
            o.env
                .as_ref()
                .map(|(t, _)| format!("{}={t} ({})", o.def.key, o.def.env.unwrap_or_default()))
        })
        .collect();
    println!(
        "settings       {}: {}{}",
        path.display(),
        if set.is_empty() {
            "every option at default (the title's own values)".to_owned()
        } else {
            format!(
                "{} of {} options set: {}",
                set.len(),
                opts.len(),
                set.join(", ")
            )
        },
        if fixed.is_empty() {
            String::new()
        } else {
            format!("; fixed by the environment: {}", fixed.join(", "))
        }
    );
    for o in opts.iter().filter(|o| matches!(o.def.target, Target::OutputSize { .. })) {
        if let Some(value) = o.written() {
            let (width, height) = size_of(value);
            larp_gpu::set_present_size(width, height);
        }
        let given = match (&o.env, o.running) {
            (Some((_, v)), _) => format!("{} from {}", o.number(*v), o.def.env.unwrap_or_default()),
            (None, Some(i)) => format!("{} from {}", o.def.choices[i].text, path.display()),
            (None, None) => "the title's own, its saved setting".to_owned(),
        };
        println!("resolution     the title's output size this run: {given}");
    }
    *state() = Some(State {
        path,
        file,
        opts,
        menu: menu::Menu::default(),
        manager: None,
        live: false,
        applied: false,
    });
    larp_gpu::on_alt_enter(alt_enter_switched);
    #[cfg(windows)]
    {
        larp_gpu::on_presenter_message(Some(
            crate::modules::gameinput::mouse::handle_window_message,
        ));
    }
}

/// Alt+Enter switched the window, on the window's thread (`larp_gpu::on_alt_enter`).
fn alt_enter_switched(borderless: bool) {
    if let Some(s) = state().as_mut() {
        extra::alt_enter_switched(s, borderless);
    }
}

/// The title's settings manager is hooked: its apply always, its update's
/// condition if `live` (else every change waits for the next start).
pub fn hooked(manager: &'static SettingsManager, live: bool) {
    LIVE.store(live, Ordering::Relaxed);
    if let Some(s) = state().as_mut() {
        s.manager = Some(manager);
        s.live = live;
    }
    #[cfg(feature = "diagnostics")]
    if live {
        let _ = count::TABLE.set(manager);
        larp_gpu::on_report(count::report);
    }
}

pub(crate) fn apply_hooked() -> bool {
    state().as_ref().is_some_and(|s| s.manager.is_some())
}

/// Whether the title's update's condition is hooked: a change made while
/// the title runs takes effect at once, and [`asking`] (with the LOD
/// scale's hold in it) runs every frame.
pub fn live() -> bool {
    LIVE.load(Ordering::Relaxed)
}

/// Where the title keeps its world LOD scale, in the image
/// (`larp_game::hooks::LodScale`).
pub fn lod_scale_at(at: usize) {
    LOD_SCALE_AT.store(at, Ordering::Relaxed);
}

/// The value the [`LOD_KEY`] option asks this run for, `None` for the
/// title's own: as much of it as the hold needs (`0` = nothing asked).
fn lod_want(want: Option<f64>) {
    LOD_WANT.store(want.map_or(0, |v| (v as f32).to_bits()), Ordering::Relaxed);
}

/// One look at the title's world LOD scale and its correction: the value
/// found before the write, when it wrote. Nothing is touched while nothing
/// is asked for, and an equal value is not written again.
fn lod_hold(want: u32, at: usize) -> Option<u32> {
    if want == 0 || at == 0 {
        return None;
    }
    // SAFETY: the global the table names, in the image at `at` (the caller
    // stored the table's RVA plus the base, before the title ran): a f32,
    // read and written here as the u32 the title's own store makes it.
    let was = unsafe { (at as *const u32).read_volatile() };
    if was == want {
        return None;
    }
    // SAFETY: as above; the same width and alignment the title stores it
    // with.
    unsafe { (at as *mut u32).write_volatile(want) };
    Some(was)
}

/// Whether a correction may be said: sixteen lines a run, then silence.
fn lod_say(said: &AtomicU8) -> bool {
    let n = said.load(Ordering::Relaxed);
    if n >= 16 {
        return false;
    }
    said.store(n + 1, Ordering::Relaxed);
    true
}

/// One hold of the title's world LOD scale: what the [`LOD_KEY`] option
/// asked for is put back whenever the title has replaced it (its LOD
/// start-up stores 1.0 at +0x1df504d, a subsystem init 0.0 at +0x5c7c855,
/// and the per-frame consumer divides by it, so 0.0 is worse than 1.0).
///
/// Called at the entry of the settings manager update's condition, which
/// the title asks every frame in the world, so the correction lands before
/// the next frame; from a thread's loop when that condition is not watched
/// (no hook of it in this build).
pub fn lod_scale_once() {
    let want = LOD_WANT.load(Ordering::Relaxed);
    let Some(was) = lod_hold(want, LOD_SCALE_AT.load(Ordering::Relaxed)) else {
        return;
    };
    if lod_say(&LOD_SAID) {
        tracing::info!(
            "settings: object detail distance put back to {} (the title's LOD start-up stored {})",
            f32::from_bits(want),
            f32::from_bits(was)
        );
    }
}

/// Diagnostics: what the hooks of the manager's update and of its condition
/// saw since the last report, so a run's log says whether a change made in
/// the menu was given, held by a flag of the manager ([`asking`] gives
/// nothing while either is set), and committed by an update.
#[cfg(feature = "diagnostics")]
mod count {
    use std::sync::OnceLock;
    use std::sync::atomic::{AtomicU64, Ordering::Relaxed};

    use larp_game::hooks::SettingsManager;

    /// The manager's offsets, read at every entry without the state's lock.
    pub(super) static TABLE: OnceLock<&'static SettingsManager> = OnceLock::new();
    /// Updates entered, and times the update's condition was asked.
    static CALLS: AtomicU64 = AtomicU64::new(0);
    static ASKED: AtomicU64 = AtomicU64::new(0);
    /// Of them, with the pending flag set and with the restart flag set at
    /// entry, whether or not a change of ours waited.
    static PENDING: AtomicU64 = AtomicU64::new(0);
    static RESTART: AtomicU64 = AtomicU64::new(0);
    /// Of them, with a change of ours waiting, and of those held by a flag.
    static WAITING: AtomicU64 = AtomicU64::new(0);
    static HELD: AtomicU64 = AtomicU64::new(0);
    /// Sets of ours given, and of those the title took as no change.
    static GIVEN: AtomicU64 = AtomicU64::new(0);
    static UNCHANGED: AtomicU64 = AtomicU64::new(0);

    /// At the update's entry.
    ///
    /// # Safety
    /// As [`super::updating`].
    pub(super) unsafe fn entered(manager: usize) {
        CALLS.fetch_add(1, Relaxed);
        let Some(m) = TABLE.get() else { return };
        // SAFETY: the manager's flag bytes (the caller; offsets of the table).
        let (pending, restart) = unsafe {
            (
                ((manager + m.pending_flag_at) as *const u8).read() != 0,
                ((manager + m.restart_flag_at) as *const u8).read() != 0,
            )
        };
        PENDING.fetch_add(u64::from(pending), Relaxed);
        RESTART.fetch_add(u64::from(restart), Relaxed);
    }

    pub(super) fn asked() {
        ASKED.fetch_add(1, Relaxed);
    }

    pub(super) fn waiting() {
        WAITING.fetch_add(1, Relaxed);
    }

    pub(super) fn held() {
        HELD.fetch_add(1, Relaxed);
    }

    pub(super) fn given(changed: bool) {
        GIVEN.fetch_add(1, Relaxed);
        UNCHANGED.fetch_add(u64::from(!changed), Relaxed);
    }

    /// The report's line: when the update ran or a change of ours waits.
    pub(super) fn report() {
        let take = |c: &AtomicU64| c.swap(0, Relaxed);
        let (calls, asked) = (take(&CALLS), take(&ASKED));
        let (pending, restart) = (take(&PENDING), take(&RESTART));
        let (waiting, held) = (take(&WAITING), take(&HELD));
        let (given, unchanged) = (take(&GIVEN), take(&UNCHANGED));
        let queued = super::QUEUED.load(Relaxed);
        if calls == 0 && given == 0 && !queued {
            return;
        }
        tracing::debug!(
            "settings manager's update since the last report: {calls} calls, at entry the pending flag set in \
             {pending} and the restart flag in {restart}; its condition asked {asked} times, {waiting} with a \
             change of ours waiting, {held} of them held by a flag; {given} sets given ({unchanged} taken as no \
             change); a change of ours waiting now: {}",
            if queued { "yes" } else { "no" }
        );
    }
}

/// Reads a field of a settings block.
///
/// # Safety
/// `block` must be a settings block of [`BLOCK_SIZE`] bytes.
unsafe fn read(block: *const u8, at: usize, kind: Kind) -> f64 {
    // SAFETY: inside the block, by the caller and the table.
    unsafe {
        let p = block.add(at);
        match kind {
            Kind::Bool => f64::from(p.read()),
            Kind::U32 => f64::from(p.cast::<u32>().read_unaligned()),
            Kind::I32 => f64::from(p.cast::<i32>().read_unaligned()),
            Kind::F32 => f64::from(p.cast::<f32>().read_unaligned()),
        }
    }
}

/// Writes a field of a settings block.
///
/// # Safety
/// As [`read`], and the block writable.
unsafe fn write(block: *mut u8, at: usize, kind: Kind, v: f64) {
    // SAFETY: inside the block, by the caller and the table.
    unsafe {
        let p = block.add(at);
        match kind {
            Kind::Bool => p.write(u8::from(v != 0.0)),
            Kind::U32 => p.cast::<u32>().write_unaligned(v as u32),
            Kind::I32 => p.cast::<i32>().write_unaligned(v as i32),
            Kind::F32 => p.cast::<f32>().write_unaligned(v as f32),
        }
    }
}

/// The value an option has in a settings block; `None` for one of the
/// layer's own options.
///
/// # Safety
/// As [`read`].
unsafe fn get(block: *const u8, target: Target) -> Option<f64> {
    // SAFETY: the caller's block; the offsets lie inside it (the table).
    unsafe {
        match target {
            Target::Field { at, kind } => Some(read(block, at, kind)),
            Target::OutputSize { width_at, height_at } => Some(size(
                read(block, width_at, Kind::U32) as u32,
                read(block, height_at, Kind::U32) as u32,
            )),
            Target::UpscalerScale
            | Target::Reflex
            | Target::FrameWarp
            | Target::FrameWarpReach
            | Target::AntiLag2
            | Target::Upscaler
            | Target::Sharpening
            | Target::RayReconstruction
            | Target::NeuralRendering
            | Target::NeuralRenderingScale
            | Target::HudPlacement
            | Target::HudScale
            | Target::Exposure
            | Target::ColorPreset
            | Target::ColorTemperature
            | Target::ColorTint
            | Target::HdrPaperWhite
            | Target::HdrToneMap
            | Target::HdrSceneWhite
            | Target::HdrUiWhite
            | Target::HdrBlackFloor
            | Target::ColorContrast
            | Target::ColorSaturation
            | Target::FrameGeneration
            | Target::FrameGenerator
            | Target::TextureDetail
            | Target::NvapiCvv
            | Target::HeatHaze
            | Target::NoFilter(_)
            | Target::RainFix
            | Target::FirstPerson
            | Target::Fov(_)
            | Target::FrameCap
            | Target::FramePacing
            | Target::Language => None,
        }
    }
}

/// Puts an option's value into a settings block; nothing for one of the
/// layer's own options.
///
/// # Safety
/// As [`write`].
unsafe fn put(block: *mut u8, target: Target, v: f64) {
    // SAFETY: the caller's block; the offsets lie inside it (the table).
    unsafe {
        match target {
            Target::Field { at, kind } => write(block, at, kind, v),
            Target::OutputSize { width_at, height_at } => {
                let (w, h) = size_of(v);
                write(block, width_at, Kind::U32, f64::from(w));
                write(block, height_at, Kind::U32, f64::from(h));
                // When rendering below 4K (e.g. 2560x1440 or 1920x1080 on Series X), enable
                // the title's legacy 4K UI layout flag (+0x638) and size (+0x63C/+0x640) so
                // HUD/menus scale properly and match the patched UI memory pool (Issues #7, #14).
                if (w, h) != (3840, 2160) {
                    write(block, 0x638, Kind::Bool, 1.0);
                    let active = if larp_gpu::hud_layout::virtual_hud() {
                        larp_gpu::hud_layout::active_virtual_size()
                    } else {
                        None
                    };
                    let legacy = legacy_ui_size(active);
                    write(block, 0x63C, Kind::U32, f64::from(legacy.0));
                    write(block, 0x640, Kind::U32, f64::from(legacy.1));
                }
            }
            Target::UpscalerScale
            | Target::Reflex
            | Target::FrameWarp
            | Target::FrameWarpReach
            | Target::AntiLag2
            | Target::Upscaler
            | Target::Sharpening
            | Target::RayReconstruction
            | Target::NeuralRendering
            | Target::NeuralRenderingScale
            | Target::HudPlacement
            | Target::HudScale
            | Target::Exposure
            | Target::ColorPreset
            | Target::ColorTemperature
            | Target::ColorTint
            | Target::HdrPaperWhite
            | Target::HdrToneMap
            | Target::HdrSceneWhite
            | Target::HdrUiWhite
            | Target::HdrBlackFloor
            | Target::ColorContrast
            | Target::ColorSaturation
            | Target::FrameGeneration
            | Target::FrameGenerator
            | Target::TextureDetail
            | Target::NvapiCvv
            | Target::HeatHaze
            | Target::NoFilter(_)
            | Target::RainFix
            | Target::FirstPerson
            | Target::Fov(_)
            | Target::FrameCap
            | Target::FramePacing
            | Target::Language => {}
        }
    }
}

/// At the entry of `frame_settings_mgr_apply(manager, block, flag)`: our
/// values into `block`, which the title is about to make current; the
/// title's own values read from it first where ours are not in it.
///
/// # Safety
/// `block` must be the title's settings block, [`BLOCK_SIZE`] bytes,
/// writable, and not read by another thread meanwhile.
pub unsafe fn applying(block: *mut u8) {
    let mut guard = state();
    let Some(s) = guard.as_mut() else { return };
    let first = !s.applied;
    s.applied = true;
    let mut ours = Vec::new();
    for o in &mut s.opts {
        if o.def.key == LOD_KEY {
            lod_want(o.written());
        }
        // SAFETY: the caller's block.
        let Some(was) = (unsafe { get(block, o.def.target) }) else {
            continue;
        };
        let was = if o.def.key == "hdr_black_level" {
            f64::from(larp_gpu::hdr::refresh::title_level(was as u32))
        } else {
            was
        };
        if first && o.def.key == "rt_local_shadows" {
            RT_LOCAL_BOOT.store(rt_local_boot(o.written().unwrap_or(was)), Ordering::Relaxed);
        }
        let written = if o.def.key == "reflection_quality" && larp_gpu::rrraw::armed() { Some(3.0) } else { o.written() };
        match written {
            None => o.title = Some(was),
            Some(v) => {
                if first {
                    o.title = Some(was);
                }
                // SAFETY: as above, and writable (the caller).
                unsafe { put(block, o.def.target, v) };
                if first {
                    ours.push(format!(
                        "{} {} (the title's {})",
                        o.def.key,
                        o.number(v),
                        o.number(was)
                    ));
                }
                if o.def.env == Some("LARP_FRAME_RATE") && o.env.is_some() && was != v {
                    println!(
                        "frame rate     the title's settings held a cap of {was} frames a second: made {v} (LARP_FRAME_RATE)"
                    );
                }
            }
        }
    }
    // SAFETY: the caller's block, writable; a field of the table.
    unsafe {
        let level = read(block, HDR_BLACK_LEVEL_AT, Kind::U32) as u32;
        if let Some(to) = larp_gpu::hdr::refresh::applying(level) {
            write(block, HDR_BLACK_LEVEL_AT, Kind::U32, f64::from(to));
        }
    }
    // Sync the title's effective frame-rate limit (`0x660`: 30, 40, or 60) into
    // the frame pacer floor so 40 fps mode (where the title's game clock steps
    // at 1/40 s while SetFrameInterval stays at 60 Hz) never fast-forwards in
    // light indoor scenes.
    // SAFETY: `block` is the caller's valid `BLOCK_SIZE` settings block.
    let effective_fps = unsafe { read(block, 0x660, Kind::U32) as u32 };
    if matches!(effective_fps, 30 | 40 | 60) {
        larp_gpu::frame::set_rate_floor(effective_fps);
    }
    if first {
        println!(
            "settings       the title's first settings apply: {}",
            if ours.is_empty() {
                "nothing of ours in it".to_owned()
            } else {
                format!("ours put in: {}", ours.join(", "))
            }
        );
    }
}

/// At the entry of `frame_settings_mgr_update(manager)`, in a diagnostics
/// build: counted.
///
/// # Safety
/// `manager` must be the title's settings manager.
#[cfg(feature = "diagnostics")]
pub unsafe fn updating(manager: usize) {
    // SAFETY: the caller's.
    unsafe { count::entered(manager) };
}

/// At the entry of `frame_settings_mgr_needs_update(manager)`: a change
/// waiting to take effect in this run goes to the manager's set in a copy
/// of its current block, unless the manager holds a pending or a
/// restart-pending block of its own (then at a later frame).
///
/// The place is the title's: the manager's update is a node of a job
/// graph the title begins every frame, and this function is the node's
/// condition. With the settings file idle and nothing pending it answers
/// no and the update is not entered, which is every frame of the world;
/// the update itself is no place to hand a change over. The condition is
/// asked every frame, after the frame before's run of the graph was waited
/// for and before this one's update can be queued, so the set races with
/// no update, and its answer then has the pending flag the set raised:
/// the update commits the change in the same frame. A change of the
/// restart list needs no update (`larp_game::settings::When::Reset`).
///
/// The frame's ask is also where the world LOD scale is held
/// ([`lod_scale_once`]): after the hand-over, whatever it did, so a frame that hands nothing
/// over still corrects the scale the title's LOD start-up or its
/// subsystem init has replaced.
///
/// # Safety
/// `manager` must be the title's settings manager, at the entry of its
/// update's condition.
/// Gives the manager a settings block; its set copies the block and returns
/// the change bit.
///
/// # Safety
/// As [`asking`]; `m` describes this manager, and `block` is an aligned,
/// readable copy of its current block with our changes.
unsafe fn give(manager: usize, m: &SettingsManager, block: *const u8) -> bool {
    // SAFETY: the manager and its vtable slot, of the caller's build.
    unsafe {
        let vtable = *(manager as *const usize);
        let set: extern "system" fn(usize, usize) -> u8 =
            std::mem::transmute(*((vtable + m.set_slot) as *const usize));
        set(manager, block as usize) & 1 != 0
    }
}

/// Where the title's settings block holds its HDR black level.
const HDR_BLACK_LEVEL_AT: usize = 0x488;

/// The startup HDR refresh (`larp_gpu::hdr::refresh`).
///
/// # Safety
/// As [`asking`].
unsafe fn hdr_step(manager: usize) {
    use larp_gpu::hdr::refresh;
    if !refresh::look() {
        return;
    }
    // Not held over the set: the title may apply inside it ([`applying`]).
    let Some(m) = state().as_ref().and_then(|s| s.manager) else { return };
    // SAFETY: the manager's flag bytes (the caller; offsets of the table).
    let busy = unsafe {
        ((manager + m.pending_flag_at) as *const u8).read() != 0
            || ((manager + m.restart_flag_at) as *const u8).read() != 0
    };
    if busy {
        return;
    }
    let mut copy = vec![0u128; BLOCK_SIZE.div_ceil(16)];
    let block = copy.as_mut_ptr().cast::<u8>();
    // SAFETY: the manager's current block, BLOCK_SIZE bytes, as in `hand_over`.
    unsafe { std::ptr::copy_nonoverlapping((manager + m.current_at) as *const u8, block, BLOCK_SIZE) };
    // SAFETY: our copy.
    let level = unsafe { read(block, HDR_BLACK_LEVEL_AT, Kind::U32) } as u32;
    let Some(to) = refresh::next(level) else { return };
    // SAFETY: our copy; then the caller's manager.
    let changed = unsafe {
        write(block, HDR_BLACK_LEVEL_AT, Kind::U32, f64::from(to));
        give(manager, &m, block)
    };
    if !changed {
        refresh::no_change();
    }
    println!(
        "settings       startup HDR refresh: black level {level} -> {to}{}",
        if changed { "" } else { " (no change)" }
    );
    drop(copy);
}

pub unsafe fn asking(manager: usize) {
    // SAFETY: the caller's.
    unsafe { hdr_step(manager) };
    // SAFETY: the caller's.
    unsafe { hand_over(manager) };
    // After the hand-over, so a change of the option made in F10 moves the
    // hold in this same frame.
    lod_scale_once();
    // RT Ultra's guards and live values (a no-op unless `LARP_RT_ULTRA` or
    // `LARP_RT_EXPERIMENTAL` asked for it and it was installed).
    crate::rtultra::frame();
}

/// [`asking`]'s hand-over of a waiting change to the manager's set.
///
/// # Safety
/// As [`asking`].
unsafe fn hand_over(manager: usize) {
    #[cfg(feature = "diagnostics")]
    count::asked();
    if !QUEUED.load(Ordering::Acquire) {
        return;
    }
    #[cfg(feature = "diagnostics")]
    count::waiting();
    let mut guard = state();
    let Some(s) = guard.as_mut() else { return };
    let Some(m) = s.manager else { return };
    // SAFETY: the manager's flag bytes (the caller; offsets of the table).
    let busy = unsafe {
        ((manager + m.pending_flag_at) as *const u8).read() != 0
            || ((manager + m.restart_flag_at) as *const u8).read() != 0
    };
    if busy {
        #[cfg(feature = "diagnostics")]
        count::held();
        return;
    }
    // Aligned as the title's own blocks; a copy the title only reads.
    let mut copy = vec![0u128; BLOCK_SIZE.div_ceil(16)];
    let block = copy.as_mut_ptr().cast::<u8>();
    // SAFETY: the manager's current block, BLOCK_SIZE bytes; written only
    // on this thread (by the apply).
    unsafe {
        std::ptr::copy_nonoverlapping((manager + m.current_at) as *const u8, block, BLOCK_SIZE)
    };
    let mut given = Vec::new();
    for o in &mut s.opts {
        let Some(pick) = o.queued.take() else {
            continue;
        };
        o.running = pick;
        // The hold follows the change now: the set may take it as no change
        // (the title's block already held that value), and then no apply
        // ([`applying`]) follows to update it, e.g. `1` to `default` with the
        // title's own `1`.
        if o.def.key == LOD_KEY {
            lod_want(o.written());
        }
        if o.def.target.in_block()
            && let Some(v) = pick.map(|i| o.def.choices[i].value).or(o.title)
        {
            if o.def.key == "rt_local_shadows" && v > 0.0 && rt_local_booted_off() {
                println!("settings       rt_local_shadows: on at the next start (it started off; its pool is made once, at boot)");
                continue;
            }
            // SAFETY: our copy, BLOCK_SIZE bytes.
            unsafe { put(block, o.def.target, v) };
            given.push(format!("{}={}", o.def.key, o.number(v)));
        }
    }
    QUEUED.store(false, Ordering::Release);
    drop(guard);
    if given.is_empty() {
        return;
    }
    // SAFETY: the manager's vtable and its set slot (the table); the set
    // reads the copy (frame_settings_copy into its pending block) and does
    // not keep it.
    let changed = unsafe { give(manager, &m, block) };
    #[cfg(feature = "diagnostics")]
    count::given(changed);
    if changed {
        let effective_fps = unsafe { read(block, 0x660, Kind::U32) as u32 };
        if matches!(effective_fps, 30 | 40 | 60) {
            larp_gpu::frame::set_rate_floor(effective_fps);
        }
    }
    println!(
        "settings       given at once to the title's settings manager ({}): {}{}",
        thread(),
        given.join(", "),
        if changed {
            ""
        } else {
            "; it took no change"
        }
    );
    drop(copy);
}

/// Resolves the legacy UI surface size (`+0x63C/+0x640`) for sub-4K outputs.
/// Only uses a virtual HUD layout when `ultrawide_output` actually installed one;
/// standard sub-4K Series X/S outputs (`2560x1440`, `1920x1080`, `1664x936`, `1280x720`)
/// use `(3840, 2160)` to match the patched UI memory pool.
fn legacy_ui_size(active_virtual: Option<(u32, u32)>) -> (u32, u32) {
    active_virtual.unwrap_or((3840, 2160))
}

/// The calling thread, for the log.
fn thread() -> String {
    // SAFETY: a plain query.
    let id = unsafe { windows_sys::Win32::System::Threading::GetCurrentThreadId() };
    format!("thread {id}")
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;
    use std::sync::atomic::Ordering;

    use larp_game::settings::{BLOCK_SIZE, SETTINGS, Setting, Target, size_of};

    use super::{
        CONFIRM, LEFT, LOD_KEY, LOD_SCALE_AT, LOD_WANT, Opt, Pick, QUEUED, RIGHT, State, TOGGLE,
        applying, asking, env, file, get, input_with_state, legacy_ui_size, lod_hold, lod_say, menu,
        NOFILTER, RAIN_FIX, nofilter_mask, ours, parse, put, rain_fix, set_nofilter, state, test_globals,
    };

    fn lod_setting() -> &'static Setting {
        SETTINGS
            .iter()
            .find(|s| s.key == LOD_KEY)
            .expect("the LOD hold's option exists")
    }

    fn lod_choice(text: &str) -> usize {
        lod_setting()
            .choices
            .iter()
            .position(|c| c.text == text)
            .expect("a choice of it")
    }

    fn lod_opt(pick: Pick) -> Opt {
        Opt {
            def: lod_setting(),
            wanted: pick,
            running: pick,
            queued: None,
            title: None,
            env: None,
        }
    }

    fn install(opts: Vec<Opt>, manager: Option<&'static larp_game::hooks::SettingsManager>) {
        *state() = Some(State {
            path: PathBuf::new(),
            file: file::File::parse(""),
            opts,
            menu: menu::Menu::default(),
            manager,
            live: manager.is_some(),
            applied: false,
        });
    }

    /// The LOD hold's globals, put back (and the state taken) on drop.
    struct LodGlobals(u32, usize, bool);

    impl LodGlobals {
        fn save() -> Self {
            Self(
                LOD_WANT.load(Ordering::Relaxed),
                LOD_SCALE_AT.load(Ordering::Relaxed),
                QUEUED.load(Ordering::Relaxed),
            )
        }
    }

    impl Drop for LodGlobals {
        fn drop(&mut self) {
            LOD_WANT.store(self.0, Ordering::Relaxed);
            LOD_SCALE_AT.store(self.1, Ordering::Relaxed);
            QUEUED.store(self.2, Ordering::Relaxed);
            state().take();
        }
    }

    /// The hold followed `lod_scale`, a key the option no longer has after
    /// its rename to `object_detail_distance`, so it never engaged.
    #[test]
    fn the_lod_hold_follows_an_option_that_exists() {
        let s = lod_setting();
        assert_eq!(s.key, "object_detail_distance");
        assert!(s.target.in_block());
        for text in ["0.5", "0.75", "1"] {
            let _ = lod_choice(text);
        }
        assert!(
            SETTINGS.iter().all(|s| s.key != "lod_scale"),
            "the old key is back as an option"
        );
    }

    #[test]
    fn rt_local_shadows_restart_in_both_directions() {
        let def = SETTINGS.iter().find(|s| s.key == "rt_local_shadows").unwrap();
        use super::{RT_LOCAL_BOOT, Ordering::Relaxed};
        let _globals = test_globals();
        struct Restore(u32);
        impl Drop for Restore {
            fn drop(&mut self) {
                RT_LOCAL_BOOT.store(self.0, Relaxed);
            }
        }
        let _restore = Restore(RT_LOCAL_BOOT.load(Relaxed));
        for (from, to) in [(0, 1), (1, 0)] {
            let opt = Opt { def, wanted: Some(to), running: Some(from), ..lod_opt(None) };
            RT_LOCAL_BOOT.store(super::rt_local_boot(def.choices[from].value), Relaxed);
            assert_eq!(super::rt_local_booted_off(), from == 0);
            assert!(matches!(opt.when(true), super::When::Start(_)));
        }
    }

    #[test]
    fn rt_local_shadows_boot_state_is_off_only_at_low() {
        // `1`: started off, a later change to on waits for the next start (its one-slot pool).
        assert_eq!(super::rt_local_boot(0.0), 1);
        assert_eq!(super::rt_local_boot(-1.0), 1);
        // `2`: started on (the title's medium, high and ultra all make the 33-slot pool).
        for on in [1.0, 2.0, 3.0] {
            assert_eq!(super::rt_local_boot(on), 2, "{on}");
        }
    }

    #[test]
    fn applying_sets_the_lod_want_from_object_detail_distance() {
        let _globals = test_globals();
        let _saved = LodGlobals::save();
        let want_after_apply = |pick: Pick| {
            install(vec![lod_opt(pick)], None);
            let mut copy = vec![0u128; BLOCK_SIZE.div_ceil(16)];
            // SAFETY: our copy, BLOCK_SIZE bytes, on this thread only.
            unsafe { applying(copy.as_mut_ptr().cast::<u8>()) };
            state().take();
            LOD_WANT.load(Ordering::Relaxed)
        };
        LOD_WANT.store(0, Ordering::Relaxed);
        assert_eq!(want_after_apply(Some(lod_choice("0.75"))), 0.75f32.to_bits());
        assert_eq!(want_after_apply(None), 0, "default asks for nothing");
        assert_eq!(want_after_apply(Some(lod_choice("1"))), 1.0f32.to_bits());
    }

    static SETS: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

    extern "system" fn fake_set(_manager: usize, _block: usize) -> u8 {
        SETS.fetch_add(1, Ordering::Relaxed);
        0
    }

    #[test]
    fn a_live_change_moves_the_lod_hold_in_its_own_frame() {
        use larp_game::hooks::{Function, SettingsManager};
        let _globals = test_globals();
        let _saved = LodGlobals::save();
        const NONE: Function = Function {
            rva: 0,
            entry: &[],
            rip_relative: &[],
        };
        let m: &'static SettingsManager = Box::leak(Box::new(SettingsManager {
            apply: NONE,
            update: NONE,
            needs_update: NONE,
            current_at: 16,
            pending_flag_at: 8,
            restart_flag_at: 9,
            set_slot: 0,
        }));
        // The manager: its vtable at +0, its flags at +8 and +9, its current
        // block from +16. Leaked, as the title's is never freed.
        type Set = extern "system" fn(usize, usize) -> u8;
        let vtable: &'static [usize; 1] = Box::leak(Box::new([fake_set as Set as usize]));
        let at = Box::leak(vec![0u128; 1 + BLOCK_SIZE.div_ceil(16)].into_boxed_slice())
            .as_mut_ptr() as usize;
        // SAFETY: the first word of our manager, aligned (u128s).
        unsafe { (at as *mut usize).write(vtable.as_ptr() as usize) };
        // SAFETY: the pending flag's byte of our manager.
        let busy = |on: bool| unsafe { ((at + 8) as *mut u8).write(u8::from(on)) };
        // The title's global, leaked: the hold may write it from any frame.
        let scale: &'static std::sync::atomic::AtomicU32 =
            Box::leak(Box::new(std::sync::atomic::AtomicU32::new(1.0f32.to_bits())));
        LOD_SCALE_AT.store(scale.as_ptr() as usize, Ordering::Relaxed);
        let held = || f32::from_bits(scale.load(Ordering::Relaxed));
        let want = || LOD_WANT.load(Ordering::Relaxed);
        let queue = |pick: Pick| {
            state().as_mut().unwrap().opts[0].queued = Some(pick);
            QUEUED.store(true, Ordering::Release);
        };
        let running = || state().as_ref().unwrap().opts[0].running;
        // SAFETY: our manager, laid out as `m` says.
        let frame = || unsafe { asking(at) };

        let mut opt = lod_opt(Some(lod_choice("0.75")));
        opt.title = Some(1.0);
        install(vec![opt], Some(m));
        QUEUED.store(false, Ordering::Release);
        super::lod_want(Some(0.75));
        // A frame with nothing to hand over still holds the scale.
        frame();
        assert_eq!(held(), 0.75);

        // 0.75 to 0.5 while the manager is busy: nothing handed over, the
        // old value held.
        queue(Some(lod_choice("0.5")));
        busy(true);
        scale.store(1.0f32.to_bits(), Ordering::Relaxed);
        frame();
        assert_eq!(held(), 0.75, "the hold runs on the frame that waits");
        assert_eq!(want(), 0.75f32.to_bits());
        assert!(QUEUED.load(Ordering::Acquire));
        // Then handed over: the new value held in that frame.
        busy(false);
        let sets = SETS.load(Ordering::Relaxed);
        frame();
        assert_eq!(SETS.load(Ordering::Relaxed), sets + 1, "handed to the set");
        assert!(!QUEUED.load(Ordering::Acquire));
        assert_eq!(running(), Some(lod_choice("0.5")));
        assert_eq!(want(), 0.5f32.to_bits());
        assert_eq!(held(), 0.5, "the transition frame holds the new value");

        // 0.5 to 1, then 1 to default, the title's own value 1: the set sees
        // no change, no apply follows, and the hold lets go.
        queue(Some(lod_choice("1")));
        frame();
        assert_eq!(want(), 1.0f32.to_bits());
        assert_eq!(held(), 1.0);
        queue(None);
        frame();
        assert_eq!(running(), None);
        assert_eq!(want(), 0, "default asks for nothing");
        // The title's own LOD start-up or init now has its way.
        scale.store(0.25f32.to_bits(), Ordering::Relaxed);
        frame();
        assert_eq!(held(), 0.25);
    }

    #[test]
    fn output_size_parses_exact_and_shorthand_presets() {
        let res = SETTINGS
            .iter()
            .find(|s| matches!(s.target, Target::OutputSize { .. }))
            .expect("resolution setting exists");
        let parsed_dims = |raw: &str| {
            parse(res, raw)
                .flatten()
                .map(|idx| size_of(res.choices[idx].value))
        };
        assert_eq!(parsed_dims("2560x1440"), Some((2560, 1440)));
        assert_eq!(parsed_dims("1440p"), Some((2560, 1440)));
        assert_eq!(parsed_dims("1080P"), Some((1920, 1080)));
        assert_eq!(parsed_dims("936p"), Some((1664, 936)));
        assert_eq!(parsed_dims("720p"), Some((1280, 720)));
        assert_eq!(parsed_dims("4k"), Some((3840, 2160)));
        assert_eq!(parsed_dims("2160p"), Some((3840, 2160)));
        assert_eq!(parse(res, "default"), Some(None));
        assert_eq!(parse(res, "800x600"), None);
    }

    #[test]
    fn output_size_takes_any_valid_wxh_and_keeps_the_presets() {
        let res: &'static Setting = SETTINGS
            .iter()
            .find(|s| matches!(s.target, Target::OutputSize { .. }))
            .expect("resolution setting exists");
        for (raw, dims) in [
            ("1920x1080", (1920, 1080)),
            ("3000x1250", (3000, 1250)),
            ("3440x1440", (3440, 1440)),
            ("5120x1440", (5120, 1440)),
            (" 3000 X 1250 ", (3000, 1250)),
        ] {
            let (def, pick) = super::parse_or_add(res, raw).expect(raw);
            let choice = def.choices[pick.expect("not default")];
            assert_eq!(size_of(choice.value), dims, "{raw}");
            assert_eq!(choice.text, format!("{}x{}", dims.0, dims.1));
            // Only a size that is no preset adds a choice, after the presets.
            let added = usize::from(dims == (3000, 1250));
            assert_eq!(def.choices.len(), res.choices.len() + added, "{raw}");
            assert_eq!(&def.choices[..res.choices.len()], res.choices);
            // The added choice reads back by its text, as the menu saves it.
            assert_eq!(super::parse(def, choice.text), Some(pick));
        }
        assert_eq!(super::parse_or_add(res, "default").unwrap().1, None);
        for raw in ["0x0", "-1920x1080", "1920x-1080", "800x600", "1279x720", "7681x4320",
            "7680x4321", "99999999999x1080", "1920", "1920x", "x1080", "+1920x1080", "1920x1080x60"]
        {
            assert!(super::parse_or_add(res, raw).is_err(), "{raw} is rejected");
        }
    }

    #[test]
    fn legacy_ui_size_only_uses_active_virtual_hud() {
        assert_eq!(legacy_ui_size(None), (3840, 2160));
        assert_eq!(legacy_ui_size(Some((5160, 2160))), (5160, 2160));
    }

    /// The hold writes only when the title's value differs from what was
    /// asked for: a correction says its line once, an equal value and a run
    /// with nothing asked for are silent, and the log stops at sixteen.
    #[test]
    fn the_lod_hold_corrects_only_a_differing_value_and_says_it_sixteen_times() {
        let mut cell = 1.0f32.to_bits();
        let at = std::ptr::addr_of_mut!(cell) as usize;
        let read = || unsafe { (at as *const u32).read_volatile() };
        // The title's LOD start-up stored 1.0: the asked 2.0 goes back, once.
        assert_eq!(lod_hold(2.0f32.to_bits(), at), Some(1.0f32.to_bits()));
        assert_eq!(f32::from_bits(read()), 2.0);
        // Already the asked value: nothing written, nothing said.
        assert_eq!(lod_hold(2.0f32.to_bits(), at), None);
        // Nothing asked for: the title's own value stays as it is.
        assert_eq!(lod_hold(0, at), None);
        assert_eq!(f32::from_bits(read()), 2.0);
        // No global installed yet: nothing.
        assert_eq!(lod_hold(2.0f32.to_bits(), 0), None);
        let said = std::sync::atomic::AtomicU8::new(0);
        for i in 0..16 {
            assert!(lod_say(&said), "line {i}");
        }
        assert_eq!(said.load(Ordering::Relaxed), 16);
        assert!(!lod_say(&said), "sixteen lines a run");
        assert_eq!(said.load(Ordering::Relaxed), 16);
    }

    /// The title's first [`applying`] of a block holding its own `taa`:
    /// with `taa` at default the block keeps the title's value (nothing of
    /// ours goes in); an explicit 0, 1 or 2 is written over it. Either way
    /// the title's value is read first. One of the tests that set
    /// [`super::STATE`] (under [`super::test_globals`]).
    #[test]
    fn taa_at_default_leaves_the_titles_value_untouched() {
        let _globals = test_globals();
        let taa = SETTINGS
            .iter()
            .find(|s| s.key == "taa")
            .expect("setting exists");
        let values: Vec<f64> = taa.choices.iter().map(|c| c.value).collect();
        assert_eq!(values, [0.0, 1.0, 2.0]);
        // Non-zero title value (`1` or `2` depending on profile).
        const TITLE: f64 = 2.0;
        // With `taa` at `pick`: the block's `taa` after the apply, and the
        // title's value as read.
        let apply = |pick: Pick| {
            *state() = Some(State {
                path: PathBuf::new(),
                file: file::File::parse(""),
                opts: vec![Opt {
                    def: taa,
                    wanted: pick,
                    running: pick,
                    queued: None,
                    title: None,
                    env: None,
                }],
                menu: menu::Menu::default(),
                manager: None,
                live: false,
                applied: false,
            });
            let mut copy = vec![0u128; BLOCK_SIZE.div_ceil(16)];
            let block = copy.as_mut_ptr().cast::<u8>();
            // SAFETY: our copy, BLOCK_SIZE bytes, on this thread only.
            let after = unsafe {
                put(block, taa.target, TITLE);
                applying(block);
                get(block, taa.target)
            };
            let title = state().take().and_then(|s| s.opts[0].title);
            (after, title)
        };
        assert_eq!(apply(None), (Some(TITLE), Some(TITLE)));
        for (i, c) in taa.choices.iter().enumerate() {
            assert_eq!(apply(Some(i)), (Some(c.value), Some(TITLE)), "taa {}", c.text);
        }
    }

    /// `upscaler_mode` read from a variable of its own, so no other test
    /// or the user's environment can race it.
    fn scale_from_env(value: &str) -> Option<(String, f64)> {
        const VAR: &str = "LARP_TEST_663_UPSCALER_SCALE";
        let def = SETTINGS
            .iter()
            .find(|s| s.target == Target::UpscalerScale)
            .unwrap();
        let s = Setting {
            env: Some(VAR),
            ..*def
        };
        // SAFETY: only this test reads or writes this variable.
        unsafe { std::env::set_var(VAR, value) };
        let got = env(&s);
        // SAFETY: as above.
        unsafe { std::env::remove_var(VAR) };
        got
    }

    #[test]
    fn upscaler_scale_env_takes_the_choice_names() {
        assert_eq!(
            scale_from_env("quality"),
            Some(("quality".to_owned(), 2.0 / 3.0))
        );
        assert_eq!(
            scale_from_env(" Ultra Performance "),
            Some(("Ultra Performance".to_owned(), 1.0 / 3.0))
        );
        assert_eq!(scale_from_env("NATIVE"), Some(("NATIVE".to_owned(), 1.0)));
        // A number still works, in range only.
        assert_eq!(scale_from_env("0.75"), Some(("0.75".to_owned(), 0.75)));
        assert_eq!(scale_from_env("0.2"), None);
        assert_eq!(scale_from_env("junk"), None);
    }

    /// An existing `settings.ini` (or import, which parses the same way) keeps
    /// loading: merged shadow levels and keys nothing reads alike.
    #[test]
    fn a_settings_file_of_before_still_parses() {
        let text_of = |key: &str, value: &str| {
            let s = SETTINGS.iter().find(|s| s.key == key).unwrap_or_else(|| panic!("no option {key}"));
            parse(s, value).map(|pick| pick.map(|i| s.choices[i].text))
        };
        assert_eq!(text_of("rt_local_shadows", "ultra"), Some(Some("full")));
        assert_eq!(text_of("rt_directional_shadows", "2"), Some(Some("full")));
        assert_eq!(text_of("shadow_alpha_shadow_quality", "ultra"), Some(Some("1/2")));
        assert_eq!(text_of("shadow_alpha_shadow_quality", "default"), Some(None));
        assert_eq!(text_of("water_quality", "high"), Some(Some("high")));
        assert_eq!(text_of("sharpen_intensity", "1.25"), Some(Some("1.25")));
        assert_eq!(text_of("rt_local_shadows", "sharp"), None);
        // Every line of the default file is read back.
        for e in file::File::parse(&file::default_text()).entries() {
            if let Some(s) = SETTINGS.iter().find(|s| s.key == e.key) {
                assert_eq!(parse(s, e.value), Some(None), "{}", e.key);
            }
        }
    }

    #[test]
    fn antilag2_takes_its_two_values_by_text_or_number() {
        let s = SETTINGS.iter().find(|s| s.key == "antilag2").expect("the anti-lag option");
        assert_eq!(parse(s, "off"), Some(Some(0)));
        assert_eq!(parse(s, "on"), Some(Some(1)));
        assert_eq!(parse(s, "0"), Some(Some(0)));
        assert_eq!(parse(s, "1"), Some(Some(1)));
        assert_eq!(parse(s, "boost"), None);
    }

    #[test]
    fn heat_haze_takes_its_two_values_and_env_forms() {
        let s = SETTINGS.iter().find(|s| s.key == "heat_haze").expect("the heat_haze option");
        assert_eq!(parse(s, "off"), Some(Some(0)));
        assert_eq!(parse(s, "on"), Some(Some(1)));
        assert_eq!(parse(s, "0"), Some(Some(0)));
        assert_eq!(parse(s, "1"), Some(Some(1)));
        assert_eq!(parse(s, "default"), Some(None));
        assert_eq!(parse(s, "bogus"), None);

        const VAR: &str = "LARP_TEST_HEAT_HAZE";
        let env_s = Setting { env: Some(VAR), ..*s };
        let read_env = |value: &str| {
            // SAFETY: only this test reads or writes this variable.
            unsafe { std::env::set_var(VAR, value) };
            let got = env(&env_s);
            // SAFETY: as above.
            unsafe { std::env::remove_var(VAR) };
            got
        };
        for off in ["0", "off", "false", "no", " OFF "] {
            assert_eq!(read_env(off).map(|(_, v)| v), Some(0.0), "{off}");
        }
        for on in ["1", "on", "true", "yes", " ON "] {
            assert_eq!(read_env(on).map(|(_, v)| v), Some(1.0), "{on}");
        }
        assert_eq!(read_env("maybe"), None);
    }

    #[test]
    fn nofilter_rows_set_and_clear_their_own_bit_live() {
        use larp_game::settings::{NOFILTER_ALL, NOFILTER_COLOR, NOFILTER_GRAIN, NOFILTER_LENS, NOFILTER_VIGNETTE};
        let _globals = test_globals();
        let before = NOFILTER.swap(0, Ordering::Relaxed);
        assert_eq!(nofilter_mask(), 0, "every group the title's by default");
        for key in ["nofilter_vignette", "nofilter_color", "nofilter_grain", "nofilter_lens"] {
            let s = SETTINGS.iter().find(|s| s.key == key).expect(key);
            assert_eq!(parse(s, "on"), Some(Some(1)), "{key}");
            assert_eq!(parse(s, "off"), Some(Some(0)), "{key}");
            assert_eq!(parse(s, "default"), Some(None), "{key}");
        }
        ours(Target::NoFilter(NOFILTER_VIGNETTE), Some(1.0));
        ours(Target::NoFilter(NOFILTER_LENS), Some(1.0));
        assert_eq!(nofilter_mask(), NOFILTER_VIGNETTE | NOFILTER_LENS);
        ours(Target::NoFilter(NOFILTER_VIGNETTE), Some(0.0));
        ours(Target::NoFilter(NOFILTER_COLOR), Some(1.0));
        ours(Target::NoFilter(NOFILTER_GRAIN), Some(1.0));
        assert_eq!(nofilter_mask(), NOFILTER_COLOR | NOFILTER_GRAIN | NOFILTER_LENS);
        for bit in [NOFILTER_VIGNETTE, NOFILTER_COLOR, NOFILTER_GRAIN, NOFILTER_LENS] {
            // `default` is off.
            ours(Target::NoFilter(bit), None);
        }
        assert_eq!(nofilter_mask(), 0);
        set_nofilter(NOFILTER_ALL, true);
        assert_eq!(nofilter_mask(), NOFILTER_ALL);
        NOFILTER.store(before, Ordering::Relaxed);
    }

    #[test]
    fn rain_fix_follows_the_variable_until_f10_chooses() {
        let _globals = test_globals();
        let before = RAIN_FIX.load(Ordering::Relaxed);
        let s = SETTINGS.iter().find(|s| s.key == "rain_fix").expect("rain_fix");
        assert_eq!(parse(s, "default"), Some(None));
        ours(Target::RainFix, None);
        assert_eq!(rain_fix(), None, "default follows LARP_RAIN_FIX");
        ours(Target::RainFix, Some(1.0));
        assert_eq!(rain_fix(), Some(true));
        ours(Target::RainFix, Some(0.0));
        assert_eq!(rain_fix(), Some(false));
        ours(Target::RainFix, None);
        assert_eq!(rain_fix(), None);
        RAIN_FIX.store(before, Ordering::Relaxed);
    }

    #[test]
    fn sharpening_defaults_to_0_2_but_off_and_custom_values_are_kept() {
        let _globals = test_globals();
        let before = larp_gpu::sharpen::strength();
        let s = SETTINGS.iter().find(|s| s.target == Target::Sharpening).expect("sharpening");
        let pick = |text: &str| parse(s, text).unwrap().map(|i| s.choices[i].value);
        assert_eq!(parse(s, "default"), Some(None));
        ours(Target::Sharpening, None);
        assert_eq!(larp_gpu::sharpen::strength(), 0.2, "unset is a light 0.2");
        ours(Target::Sharpening, pick("off"));
        assert_eq!(larp_gpu::sharpen::strength(), 0.0, "off stays off");
        ours(Target::Sharpening, pick("0"));
        assert_eq!(larp_gpu::sharpen::strength(), 0.0, "0 stays off");
        ours(Target::Sharpening, pick("0.7"));
        assert_eq!(larp_gpu::sharpen::strength(), 0.7);
        larp_gpu::sharpen::ask(f64::from(before));
    }

    #[test]
    fn ray_reconstruction_changes_live_and_saves_from_picture_menu() {
        let _globals = test_globals();
        let def = SETTINGS.iter().find(|setting| setting.target == Target::RayReconstruction).unwrap();
        assert_eq!(def.target.layer_default(), Some("off"));
        let path = std::env::temp_dir().join(format!("larp-rr-menu-{}.ini", std::process::id()));
        let contents = "[picture]\nray_reconstruction = off\n";
        let off = parse(def, "off").unwrap();
        let on = parse(def, "on").unwrap();
        *state() = Some(State {
            path: path.clone(),
            file: file::File::parse(contents),
            opts: vec![Opt { def, wanted: off, running: off, queued: None, title: None, env: None }],
            menu: menu::Menu::default(),
            manager: None,
            live: false,
            applied: false,
        });
        ours(def.target, Some(0.0));

        let press = |action| {
            assert!(input_with_state(action, 0, &[]));
            input_with_state(0, 0, &[]);
        };
        press(TOGGLE);
        press(CONFIRM);
        press(RIGHT);
        press(CONFIRM);
        assert!(larp_gpu::rr::asked());
        assert_eq!(state().as_ref().unwrap().opts[0].running, on);
        assert!(std::fs::read_to_string(&path).unwrap().contains("ray_reconstruction = on"));

        press(CONFIRM);
        press(LEFT);
        press(CONFIRM);
        assert!(!larp_gpu::rr::asked());
        assert_eq!(state().as_ref().unwrap().opts[0].running, off);
        assert!(std::fs::read_to_string(&path).unwrap().contains("ray_reconstruction = off"));

        press(TOGGLE);
        *state() = None;
        larp_gpu::rr::ask(None);
        std::fs::remove_file(path).unwrap();
    }
}

#[cfg(test)]
mod nr_settings_tests {
    use super::*;

    #[test]
    fn neural_rendering_is_off_by_default() {
        let def = SETTINGS.iter().find(|setting| setting.target == Target::NeuralRendering).unwrap();
        assert_eq!(def.key, "neural_rendering");
        assert_eq!(def.target.layer_default(), Some("off"));
        assert_eq!(def.choices[0].text, "off");
        assert_eq!(parse(def, "default"), Some(None));
        assert_eq!(parse(def, "off"), Some(Some(0)));
        assert_eq!(parse(def, "on"), Some(Some(1)));
        assert_eq!(parse(def, "unknown"), None);
    }

    #[test]
    fn neural_rendering_resolution_defaults_to_full() {
        let def = SETTINGS.iter().find(|setting| setting.target == Target::NeuralRenderingScale).unwrap();
        assert_eq!(def.key, "neural_rendering_scale");
        assert_eq!(def.target.layer_default(), Some("100%"));
        assert_eq!(def.choices[0].text, "100%");
        for (text, scale) in [("100%", 1.0), ("75%", 0.75), ("50%", 0.5)] {
            let pick = parse(def, text).unwrap().expect("one of the choices");
            assert_eq!(def.choices[pick].value, scale);
        }
        assert_eq!(parse(def, "0.75").unwrap(), Some(1), "a number names its choice too");
    }

    #[test]
    fn frame_warp_reach_parses_its_choices_and_is_in_the_template() {
        let reach = SETTINGS.iter().find(|d| d.target == Target::FrameWarpReach).unwrap();
        assert_eq!(parse(reach, "default"), Some(None));
        assert_eq!(parse(reach, "1.0"), Some(Some(0)));
        assert_eq!(parse(reach, "1.9"), Some(Some(2)));
        assert_eq!(parse(reach, "2.50"), Some(Some(3)));
        assert_eq!(parse(reach, "4"), Some(Some(5)));
        assert_eq!(parse(reach, "2.2"), None, "not one of the slider's stops");
        let text = file::default_text();
        assert!(text.contains("frame_warp = default") && text.contains("frame_warp_reach = default"));
    }
}
