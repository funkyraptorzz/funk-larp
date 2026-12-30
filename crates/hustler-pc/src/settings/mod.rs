//! What the player set (`docs/PC_SYSTEM.md`, "Settings"): `settings.ini` beside the saves, and what comes of it.
//!
//! An option is one of three kinds. Most are the engine's: fields of its own settings, for which the console's version has no menu. They go into
//! every block of settings the engine is about to make current ([`applying`]), so that already the first one has them. Some are ours, and who hears
//! of those stands in [`tell`]. The rest are options of the program that ran this game before: there is nothing for them here yet. They stay in the
//! file as they are, and the log names those that would change something.
//!
//! The file is the player's: a key is only ever replaced in its line, when the player changes it here. An environment variable that says the same
//! wins over it.
mod file;
pub(crate) mod share;

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU32, AtomicU64, AtomicUsize, Ordering::*};
use std::sync::{Mutex, MutexGuard, OnceLock, PoisonError};
use std::time::Duration;

use larp_core::patience::Patience;
use larp_game::hooks::SettingsManager;
use larp_game::settings::{
    BLOCK_SIZE, BY_ITSELF, Controller, GI_AT, Kind, Page, SETTINGS, ScreenEffect, Setting, TITLE_SIZES, Target, WITH_FULL, When, gi_title_level, is_gi_higher, size, size_of, title_lists,
};

use crate::engine;

/// An option, and what the player wants of it.
struct Opt {
    def: &'static Setting,
    /// Which of its choices stands in the file; none: as the engine has it, or we.
    pick: Option<usize>,
    /// A number in the file that is none of them, where any will do ([`any_number`]).
    free: Option<f64>,
    /// What an environment variable says.
    env: Option<f64>,
    /// The engine's own value, as its first settings have it.
    own: Option<f64>,
    /// What the engine's first settings had here, with the player's in them: what it was when the engine began.
    began: Option<f64>,
    /// What the engine was given last.
    given: Option<f64>,
}

/// Frames a second at most if nobody says anything: the engine's own number is the console's, 30.
const USUAL_RATE: f64 = 120.0;

impl Opt {
    fn value(&self) -> Option<f64> {
        self.env.or_else(|| self.pick.map(|i| self.def.choices[i].value)).or(self.free).or((self.def.key == "frame_rate").then_some(USUAL_RATE))
    }

    /// What the player chose, as the file has it.
    fn chosen(&self) -> String {
        match (self.pick, self.free) {
            (Some(i), _) => self.def.choices[i].text.into(),
            // (A colour without its `#`, which begins a comment there.)
            (None, Some(v)) => self.text(v).trim_start_matches('#').to_owned(),
            (None, None) => "default".into(),
        }
    }

    /// A value as the file would have it.
    fn text(&self, v: f64) -> String {
        match (self.def.choice_of(v), self.def.target) {
            // (Of levels that do the same only one is offered: the others are called like that one.)
            (Some(i), _) => self.def.choices[i].text.into(),
            (None, Target::OutputSize { .. }) => {
                let (w, h) = size_of(v);
                format!("{w}x{h}")
            }
            (None, Target::Controller(Controller::LightBar)) => format!("#{:06x}", v as u32),
            _ => format!("{}", (v * 1000.0).round() / 1000.0),
        }
    }
}

struct State {
    path: PathBuf,
    /// Why nothing of what stands in the file counts.
    unread: Option<String>,
    opts: Vec<Opt>,
    /// The size of the pictures the engine makes, once its first settings are current.
    output: Option<(u32, u32)>,
    /// What of the engine's own the player changed, and the engine has not heard of.
    changed: Vec<&'static str>,
    /// What stood in the options that go with full ray-traced shadows ([`WITH_FULL`]) before those were chosen.
    before_full: Vec<(&'static str, Option<usize>)>,
}

static STATE: Mutex<Option<State>> = Mutex::new(None);

fn state() -> MutexGuard<'static, Option<State>> {
    STATE.lock().unwrap_or_else(PoisonError::into_inner)
}

// ---- The file and the environment ---------------------------------------------------------------------------------------------------------

/// The size a short name stands for, as the file has it; any other text as it is.
fn size_named(text: &str) -> &str {
    match text.to_ascii_lowercase().as_str() {
        "4k" | "2160p" => "3840x2160",
        "1440p" => "2560x1440",
        "1080p" => "1920x1080",
        "936p" => "1664x936",
        "720p" => "1280x720",
        _ => text,
    }
}

/// The choice of `of` with this text, or with this number; `Some(None)`: `default`; none: it has no such choice. A level that is not offered any more
/// is the one the engine does the same with (`larp_game::settings::FORMER_LEVELS`).
fn choice(of: &Setting, text: &str) -> Option<Option<usize>> {
    if text.eq_ignore_ascii_case("default") {
        return Some(None);
    }
    let text = if of.at_launch() { size_named(text) } else { text };
    let by_number = || text.parse::<f64>().ok().and_then(|n| of.choice_of(n));
    of.choice_named(text).or_else(by_number).map(Some)
}

fn number(text: &str, least: f64, most: f64) -> Option<f64> {
    text.parse::<f64>().ok().filter(|n| n.is_finite()).map(|n| n.clamp(least, most))
}

/// A part of the whole: "75%", "0.75".
fn part(text: &str, from: f64, to: f64) -> Option<f64> {
    let part = match text.strip_suffix('%') {
        Some(percent) => percent.trim().parse::<f64>().ok()? / 100.0,
        None => text.parse().ok()?,
    };
    (from..=to).contains(&part).then_some(part)
}

/// "#rrggbb", or the same without the "#".
fn colour(text: &str) -> Option<u32> {
    let digits = text.strip_prefix('#').unwrap_or(text);
    (digits.len() == 6 && digits.bytes().all(|c| c.is_ascii_hexdigit())).then(|| u32::from_str_radix(digits, 16).ok()).flatten()
}

/// What the text of an option's environment variable means.
fn meant(of: &Setting, text: &str) -> Option<f64> {
    let text = text.trim();
    let word = text.to_ascii_lowercase();
    match of.target {
        // (Any rate, not only those of the menus.)
        Target::Field { .. } => text.parse::<u32>().ok().filter(|n| (1..=1000).contains(n)).map(f64::from),
        Target::DrawScale => part(text, 0.2, 1.5),
        Target::CrowdDensity | Target::TrafficDensity => part(text, 0.0, 1.5),
        // (Words of the switch.)
        Target::Figures if ["mini", "simple"].contains(&&*word) => Some(2.0),
        Target::Figures if ["full", "large"].contains(&&*word) => Some(1.0),
        Target::PanelScale => part(text, 0.25, 4.0),
        Target::PanelOpacity | Target::MenuSee => part(text, 0.0, 1.0),
        // (Fidelity's words for the corners have a line between them.)
        Target::PanelCorner => choice(of, &text.replace('-', " ")).flatten().map(|i| of.choices[i].value),
        // (Any number, not only those of the menus.)
        Target::HdrWhite => number(text, 40.0, 1000.0),
        Target::HdrBrightest if choice(of, text).flatten().is_none() => number(text, 200.0, 10000.0),
        Target::Exposure => number(text, -2.0, 2.0),
        // (Its numbers count the pictures shown for one of the engine's: 1 and 2 are both the smallest there is.)
        Target::FrameGeneration if let Ok(n @ 1..) = text.parse::<u32>() => choice(of, &format!("{}x", n.max(2))).flatten().map(|i| of.choices[i].value),
        // (What other builds call two of them.)
        Target::TextureSharpness if word == "nvidia" => Some(0.0),
        Target::TextureSharpness if word == "soft" => Some(1.0),
        // (Any part, not only those of the menus.)
        Target::UpscalerScale if choice(of, text).flatten().is_none() => part(text, 0.33, 1.0),
        Target::FrameWarpReach => number(text, 0.25, 15.0),
        // (Any strength, not only those of the menus.)
        Target::Controller(Controller::HapticsGain) => {
            let db: f64 = word.trim_end_matches("db").trim().parse().ok()?;
            db.is_finite().then(|| db.clamp(-24.0, 24.0))
        }
        // (Any colour, as "#rrggbb" or without the "#".)
        Target::Controller(Controller::LightBar) if let Some(colour) = colour(text) => Some(f64::from(colour)),
        Target::DisplayMode => match word.as_str() {
            "windowed" | "window" | "0" => Some(0.0),
            "borderless" | "borderless-fullscreen" | "borderless_fullscreen" | "fullscreen" | "exclusive" | "1" => Some(1.0),
            _ => None,
        },
        _ => match (choice(of, text).flatten(), word.as_str()) {
            (Some(i), _) => Some(of.choices[i].value),
            (None, "off" | "false" | "no") => Some(0.0),
            (None, "on" | "true" | "yes") => Some(1.0),
            _ => None,
        },
    }
}

/// The menu has a few choices for it, but any number between them does as well (and any colour).
fn any_number(of: &Setting) -> bool {
    use Target::*;
    let any = matches!(of.target, UpscalerScale | FrameWarpReach | DrawScale | CrowdDensity | TrafficDensity | HdrWhite | HdrBrightest | Exposure | PanelScale);
    any || of.key == "frame_rate" || matches!(of.target, Controller(self::Controller::HapticsGain | self::Controller::LightBar))
}

/// What a text in the file makes of an option: one of its choices (none: as if nobody had said anything) or a number of its own; nothing: it is no text of
/// that option's.
fn read_as(of: &Setting, text: &str) -> Option<(Option<usize>, Option<f64>)> {
    let own = || meant(of, text).filter(|_| any_number(of)).map(|v| (None, Some(v)));
    choice(of, text).map(|pick| (pick, None)).or_else(own)
}

fn environment(of: &Setting) -> Option<f64> {
    // (Fidelity has two older names for the size of the picture, which count before the one of today.)
    let older: &[&str] = if matches!(of.target, Target::OutputSize { .. }) { &["LARP_NATIVE_OUTPUT", "LARP_NATIVE_SIZE"] } else { &[] };
    let (name, text) = older.iter().copied().chain(of.env).find_map(|name| Some((name, std::env::var(name).ok()?)))?;
    let value = meant(of, &text);
    if value.is_none() {
        tracing::warn!("settings: {name}={text} is nothing {} can be; the file counts", of.key);
    }
    value
}

/// Keys there is nothing to say of. The first two are of the program that ran the game before, for its own use: a file of its has them. The last was an
/// option up to version 5 (the specks on roads); what it was for is always on now, whatever a file says.
const OTHERS: [&str; 3] = ["pipeline_cache_dir", "keep_graphics_pipelines", "texture_detail_fix"];

/// The options as `file` has them. Of a key that stands there twice the last value counts that is one.
fn options(path: &Path, file: &file::File) -> Vec<Opt> {
    let mut opts: Vec<_> = SETTINGS.iter().map(|def| Opt { def, pick: None, free: None, env: environment(def), own: None, began: None, given: None }).collect();
    for line in file.strays() {
        tracing::warn!("settings: {} line {line}: no `key = value`", path.display());
    }
    for e in file.entries() {
        let at = format!("{} line {}", path.display(), e.line);
        if OTHERS.contains(&e.key) {
            continue;
        }
        let Some(o) = opts.iter_mut().find(|o| o.def.key == e.key) else {
            tracing::warn!("settings: {at}: nobody knows `{}`", e.key);
            continue;
        };
        if o.def.page == Page::Unread {
            if !e.value.eq_ignore_ascii_case("default") {
                tracing::info!("settings: {at}: `{} = {}` changes nothing: nothing in the engine reads it", e.key, e.value);
            }
            continue;
        }
        match read_as(o.def, e.value) {
            Some(is) => (o.pick, o.free) = is,
            None => tracing::warn!("settings: {at}: {} is one of {}, not `{}`", e.key, file::values(o.def), e.value),
        }
    }
    opts
}

/// How long somebody else may have the file for himself.
const PATIENCE: Duration = Duration::from_secs(3);

fn read(path: &Path) -> std::io::Result<Option<String>> {
    match Patience::of(PATIENCE).with(|| larp_core::text::read(path)) {
        Ok(text) if text.contains('\0') => Err(std::io::Error::other("it has bytes that are no text")),
        Ok(text) => Ok(Some(text)),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e),
    }
}

/// Puts `text` in the place of the file, which still has to say `before` (nothing: there is none). Either all of it is there afterwards or nothing
/// has changed.
fn write(path: &Path, before: Option<&str>, text: &str) -> std::io::Result<()> {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let new = path.with_extension(format!("ini.{}.{}.new", std::process::id(), NEXT.fetch_add(1, Relaxed)));
    let mut file = std::fs::File::create_new(&new)?;
    let done = (|| {
        std::io::Write::write_all(&mut file, text.as_bytes())?;
        file.sync_all()?;
        drop(file);
        Patience::of(PATIENCE).with(|| {
            if read(path)?.as_deref() != before {
                return Err(std::io::Error::other("somebody else changed it meanwhile"));
            }
            std::fs::rename(&new, path)
        })
    })();
    if done.is_err() {
        let _ = std::fs::remove_file(&new);
    }
    done
}

/// Who writes into the file.
static ONE: Mutex<()> = Mutex::new(());

/// Writes what is chosen for one option into the file. One after the other, and each what is chosen by then: of two changes in quick succession the last
/// one stands there.
fn keep_chosen(path: &Path, of: &'static Setting) -> Result<(), String> {
    let _one = ONE.lock().unwrap_or_else(PoisonError::into_inner);
    let pick = state().as_ref().and_then(|s| s.opts.iter().find(|o| o.def.key == of.key)?.pick);
    let kept = keep(path, of, pick.map_or("default", |i| of.choices[i].text));
    kept.map_err(|e| format!("it counts until the game ends; it is not kept: {e}"))
}

/// Writes a value for one option into the file, as it is by now.
fn keep(path: &Path, of: &Setting, value: &str) -> std::io::Result<()> {
    keep_all(path, [(of, value)])
}

/// ... for some of them.
fn keep_all<'a>(path: &Path, values: impl IntoIterator<Item = (&'a Setting, &'a str)>) -> std::io::Result<()> {
    let before = read(path)?;
    let mut file = file::File::parse(&before.clone().unwrap_or_else(file::default_text));
    values.into_iter().for_each(|(of, value)| file.set(of.key, value, of.page));
    write(path, before.as_deref(), &file.text())
}

/// Reads the player's settings (a file with every option at its default is written if there is none) and tells everybody of ours. Once, before the
/// engine is changed.
pub fn load(path: PathBuf) {
    let mut unread = None;
    let text = match read(&path) {
        Ok(Some(text)) => text,
        Ok(None) => {
            let text = file::default_text();
            if let Err(e) = write(&path, None, &text) {
                tracing::warn!("settings: {} is not written: {e}", path.display());
            }
            text
        }
        Err(e) => {
            tracing::warn!("settings: {} is not read, everything is as if nothing were set: {e}", path.display());
            unread = Some(format!("settings.ini was not read, and nothing in it counts until the next start: {e}"));
            String::new()
        }
    };
    let opts = options(&path, &file::File::parse(&text));
    let set = opts.iter().filter(|o| o.value().is_some());
    let (later, now): (Vec<_>, Vec<_>) = set.partition(|o| idle(o.def));
    let [now, later] = [now, later].map(|some| some.into_iter().filter_map(|o| Some((o.def.key, o.text(o.value()?)))).collect::<Vec<_>>());
    crate::session::settings(&path, &now, &later, opts.len());
    opts.iter().for_each(tell);
    *state() = Some(State { path, unread, opts, output: None, changed: Vec::new(), before_full: Vec::new() });
}

/// The same for a process of ours that compiles and does not play: what the player chose can be asked for ([`wanted`]), and nothing else happens. The file
/// stays as it is, also if there is none yet (who writes one keeps Fidelity's from being taken over).
pub(crate) fn read_only(path: PathBuf) {
    let text = read(&path).unwrap_or_else(|e| {
        tracing::warn!("settings: {} is not read: {e}", path.display());
        None
    });
    let opts = options(&path, &file::File::parse(&text.unwrap_or_default()));
    *state() = Some(State { path, unread: None, opts, output: None, changed: Vec::new(), before_full: Vec::new() });
}

/// Fidelity's settings as they are here. `text` is its `settings.ini`, `menu` the other file its menu keeps choices in, `switches` what its launcher and
/// the player's own list said over them: what there is an option for goes into the file, where the menu can change it, and out of the list.
pub(crate) fn brought(text: &str, menu: &str, switches: &mut Vec<(String, String)>) -> String {
    let mut file = file::File::parse(text);
    let given = |file: &file::File, key: &str| file.entries().filter(|e| e.key == key).last().map(|e| e.value.to_ascii_lowercase());
    let give = |file: &mut file::File, key: &str, value: &str| {
        let Some(of) = SETTINGS.iter().find(|s| s.key == key && !s.ini_only()) else { return false };
        let pick = choice(of, value).flatten().or_else(|| meant(of, value).and_then(|v| of.choice_of(v)));
        let text = match pick {
            Some(pick) => of.choices[pick].text,
            // (A colour without its `#`, which begins a comment there.)
            None if any_number(of) && meant(of, value).is_some() => value.trim_start_matches('#'),
            None => return false,
        };
        file.set(key, text, of.page);
        true
    };
    let menu = menu.trim_start_matches('\u{feff}').lines().filter_map(|line| line.split_once('=')).map(|(key, value)| (key.trim(), value.trim()));
    for (key, value) in menu {
        match key {
            "panel_scale" | "panel_opacity" => give(&mut file, key, &format!("{value}%")),
            "see" => give(&mut file, "menu_see", &format!("{value}%")),
            "text" => give(&mut file, "menu_text", if value == "xlarge" { "extra large" } else { value }),
            // (What it has beside its settings may be one of them here.)
            _ => give(&mut file, key, value),
        };
    }
    switches.retain(|(name, value)| match SETTINGS.iter().find(|s| s.env == Some(name)) {
        Some(of) => !give(&mut file, of.key, value),
        None => true,
    });
    // (Its one switch for the dark corners is for the edges and for aiming, too. Wherever it was turned off.)
    if given(&file, "vignette").is_some_and(|v| v == "off") {
        for key in ["dark_edges", "aim_vignette"].into_iter().filter(|key| given(&file, key).is_none()).collect::<Vec<_>>() {
            give(&mut file, key, "off");
        }
    }
    file.text()
}

/// What the player should know of the file.
pub(crate) fn trouble() -> Option<String> {
    state().as_ref()?.unread.clone()
}

// ---- What is ours -------------------------------------------------------------------------------------------------------------------------

/// Tells who has to know of an option that is not only a field of the engine's settings.
fn tell(o: &Opt) {
    let value = o.value();
    match o.def.target {
        // (The engine counts its time by the field; how long a frame really takes is the renderer's.)
        Target::Field { .. } if o.def.key == "frame_rate" => crate::render::frames::limit(value.map(|v| v.round() as u32)),
        Target::DisplayMode => crate::system::window::covers(value != Some(0.0)),
        Target::HudPlacement => crate::wide::radar_at_the_edge(value == Some(1.0)),
        Target::HudScale => crate::wide::radar_scale(value.map_or(1.0, |v| v as f32)),
        Target::Figures => crate::panels::figures([0, 2, 1][value.unwrap_or(0.0) as usize % 3]),
        Target::TextureDetail => engine::leave_out_levels(value.unwrap_or(0.0) as u32),
        Target::TextureSharpness => crate::render::soften(value.unwrap_or(0.0)),
        Target::FirstPerson => engine::first_person::set(value == Some(1.0)),
        Target::NoLetterbox => engine::letterbox::leave_out(value == Some(1.0)),
        Target::FirstPersonFovOnFoot => engine::view_angle::set_on_foot(value.map(|v| v as f32).filter(|&v| v > 0.0)),
        Target::FirstPersonFovVehicle => engine::view_angle::set_vehicle(value.map(|v| v as f32).filter(|&v| v > 0.0)),
        Target::NoFilter(bit) => engine::timecycle::set(bit, value == Some(1.0)),
        Target::NoYellowTint => engine::timecycle::set_no_yellow_tint(value == Some(1.0)),
        Target::ColorFilter => engine::timecycle::set_color_filter(value.unwrap_or(0.0).round() as u8),
        Target::ColorFilterStrength => engine::timecycle::set_color_filter_strength(value.unwrap_or(1.0) as f32),
        Target::SmoothSteering => hustler_input::set_smooth_steering(value == Some(1.0)),
        Target::GyroAim => hustler_input::set_gyro_aim(value == Some(1.0)),
        Target::GyroSensitivity => hustler_input::set_gyro_sensitivity(value.unwrap_or(1.0) as f32),
        Target::CrowdDensity => engine::crowds::set_people(value.map(|v| v as f32)),
        Target::TrafficDensity => engine::crowds::set_cars(value.map(|v| v as f32)),
        Target::ScreenEffect(effect) => engine::effects::keep(effect, value != Some(0.0)),
        Target::Controller(what) => tell_pad(what, value),
        Target::Upscaler => crate::dlss::answers(value),
        Target::UpscalerScale => crate::dlss::draws(value),
        Target::DlssPreset => crate::dlss::takes_model(value),
        Target::NeuralRendering => crate::dlss::nr::ask(value.map(|v| v != 0.0)),
        Target::NeuralRenderingScale => crate::dlss::nr::ask_scale(value),
        Target::Reflex => crate::streamline::wants_reflex(value),
        Target::FrameWarp => crate::render::framewarp::set_mode(if value.is_some_and(|v| v != 0.0) {
            crate::render::framewarp::Mode::On
        } else {
            crate::render::framewarp::Mode::Off
        }),
        Target::FrameWarpReach => crate::render::framewarp::set_reach(value.map(|v| v as f32)),
        Target::FrameGeneration => crate::streamline::wants_between(value),
        Target::HdrWhite => crate::render::bright::white_is(value),
        Target::Exposure => crate::render::screen_light(value.unwrap_or(0.0)),
        Target::Sharpening => crate::render::sharpen::sharpens(value),
        // (Nothing chosen: the language of Windows.)
        Target::Language => larp_core::i18n::set_language(value.map(|v| o.text(v)).as_deref()),
        _ => {}
    }
}

/// Tells the pads what the player wants of them. (Before the input begins they only keep it.)
fn tell_pad(what: Controller, value: Option<f64>) {
    use hustler_input::controller;
    let by_itself_or_not = value.map(|v| (v != BY_ITSELF).then_some(v != 0.0));
    match what {
        Controller::Haptics => controller::haptics(by_itself_or_not),
        Controller::HapticsGain => controller::haptics_gain(value.map(|v| v as f32)),
        Controller::Speaker => controller::speaker(value.map(|v| v != 0.0)),
        Controller::Triggers => controller::triggers(by_itself_or_not),
        Controller::TriggerStrength => controller::trigger_strength(value.map(|v| v as u8)),
        Controller::LightBar => controller::light_bar(value.map(|v| {
            let [_, colour @ ..] = (v as u32).to_be_bytes();
            (v >= 0.0).then_some(colour)
        })),
        Controller::Touchpad => controller::touchpad(value.map(|v| v as u8)),
        Controller::ViewFirstPerson => controller::view_first_person(value.map(|v| v != 0.0)),
    }
}

pub(crate) fn wanted(target: Target) -> Option<f64> {
    state().as_ref()?.opts.iter().find(|o| o.def.target == target)?.value()
}

/// Whether one of the engine's effects of the screen stays.
pub fn screen_effect_kept(effect: ScreenEffect) -> bool {
    wanted(Target::ScreenEffect(effect)) != Some(0.0)
}

/// The size of the picture if it is given. (One the engine does not have itself is put into its list of them: `engine/wide.rs`.)
pub fn output() -> Option<(u32, u32)> {
    given(&state().as_ref()?.opts)
}

/// ... and the one this run has, once the engine has made its pictures: another one that is picked counts from the next start on.
pub(crate) fn output_of_run() -> Option<(u32, u32)> {
    let state = state();
    let s = state.as_ref()?;
    s.output.or_else(|| given(&s.opts))
}

fn given(opts: &[Opt]) -> Option<(u32, u32)> {
    let (w, h) = opts.iter().find(|o| o.def.at_launch())?.value().map(size_of)?;
    Some(if crate::wide::refused() && !title_lists(w, h) { listed(w, h) } else { (w, h) })
}

/// The largest size the engine has itself that is no larger than this one.
fn listed(w: u32, h: u32) -> (u32, u32) {
    let fits = TITLE_SIZES.iter().copied().filter(|&(lw, lh)| lw <= w && lh <= h);
    fits.max_by_key(|&(lw, lh)| u64::from(lw) * u64::from(lh)).unwrap_or((1280, 720))
}

/// How a panel looks.
#[derive(Clone, Copy, PartialEq, Debug)]
pub(crate) struct Looks {
    /// How large it is, of its usual size.
    pub(crate) scale: f32,
    /// How much its ground covers, of what it can.
    pub(crate) solid: f32,
    /// Which of the grounds it has.
    pub(crate) colour: usize,
}

fn look(target: Target, usual: f64) -> f64 {
    wanted(target).unwrap_or(usual)
}

/// ... the figures of how the game runs.
pub(crate) fn figures_look() -> Looks {
    Looks {
        scale: look(Target::PanelScale, 1.0).clamp(0.25, 4.0) as f32,
        solid: look(Target::PanelOpacity, 1.0).clamp(0.0, 1.0) as f32,
        colour: look(Target::PanelColour, 0.0) as usize,
    }
}

/// ... whether they are at the right side, and at the bottom; and whether the small ones say more than how many frames there are.
pub(crate) fn figures_place() -> [bool; 2] {
    let corner = look(Target::PanelCorner, 1.0) as u32;
    [corner & 1 != 0, corner & 2 != 0]
}

pub(crate) fn figures_say_more() -> bool {
    look(Target::PanelDetail, 1.0) != 0.0
}

/// ... the menu.
pub(crate) fn menu_look() -> Looks {
    Looks { scale: look(Target::MenuText, 1.0) as f32, solid: 1.0 - look(Target::MenuSee, 0.0).clamp(0.0, 1.0) as f32, colour: 0 }
}

/// An option as a menu shows it.
pub(crate) struct Shown {
    pub(crate) def: &'static Setting,
    /// What it is if nothing is chosen, if that is known.
    pub(crate) usual: String,
    pub(crate) pick: Option<usize>,
    /// An environment variable says it: the value, and which.
    pub(crate) fixed: Option<(String, &'static str)>,
    /// What is chosen counts from the next start on, and something else until then ([`waiting`]).
    pub(crate) later: bool,
}

/// All options that do something here and can be chosen while the game runs.
pub(crate) fn shown() -> Vec<Shown> {
    // (Before the settings are held: it asks them.)
    let wide = crate::wide::output().is_some();
    let guard = state();
    let later = guard.as_ref().map(|s| waiting(&s.opts)).unwrap_or_default();
    let there = |o: &&Opt| {
        let unseen = o.def.ini_only() || idle(o.def) || o.def.page == Page::Unread || !wide && matches!(o.def.target, Target::HudPlacement | Target::HudScale);
        !unseen
    };
    let all = guard.iter().flat_map(|s| &s.opts).filter(there).map(|o| Shown {
        def: o.def,
        usual: match (o.free, o.def.key) {
            // (A number of the player's that is no choice stands in the default's place: as long as he chooses nothing, it counts.)
            (Some(v), _) => o.text(v),
            (None, "frame_rate") => o.text(USUAL_RATE),
            _ => o.def.target.layer_default().map(str::to_owned).or_else(|| o.own.map(|v| o.text(v))).unwrap_or_default(),
        },
        pick: o.pick,
        fixed: o.env.map(|v| (o.text(v), o.def.env.unwrap_or_default())),
        later: later.contains(&o.def.key),
    });
    all.collect()
}

/// This program has nothing for it to change (yet).
fn idle(of: &Setting) -> bool {
    use Target::*;
    let later = [Sharpener];
    // (The engine makes all its pictures anew for `scaling_mode`, in the sizes they had: its own upscaler has the say, see `crate::scale`.)
    later.contains(&of.target) || ["sync_interval", "scaling_mode"].contains(&of.key)
}

/// How large the pictures are that a mode of the upscaler begins with, once the output is known; `text`: the mode.
pub(crate) fn drawn(of: &Setting, text: &str) -> Option<[i32; 2]> {
    drawn_for(state().as_ref()?.output?, of, text)
}

fn drawn_for((w, h): (u32, u32), of: &Setting, text: &str) -> Option<[i32; 2]> {
    let part = meant(of, text).filter(|_| of.target == Target::UpscalerScale)?;
    Some(crate::dlss::size([w, h].map(|side| side as i32), part))
}

/// Why an option does nothing in this run, though it was to when the game started.
pub(crate) fn missing(of: &Setting) -> Option<&'static str> {
    if matches!(of.target, Target::NoFilter(_) | Target::NoYellowTint | Target::ColorFilter | Target::ColorFilterStrength)
        && engine::timecycle::other_code()
    {
        return Some("Another mod (such as VISE) already hooked timecycle; visual filters are left to it.");
    }
    crate::dlss::missing(of.target)
        .or_else(|| crate::dlss::nr::missing(of.target))
        .or_else(|| crate::streamline::missing(of.target))
        .or_else(|| crate::render::framewarp::missing(of.target))
}

/// What it changes was not there when the game started: it counts from the next start on.
pub(crate) fn waits_for_start(of: &Setting) -> bool {
    match of.target {
        Target::Upscaler | Target::UpscalerScale | Target::DlssPreset => !crate::dlss::ready(),
        Target::Reflex => !crate::streamline::there(),
        Target::FrameGeneration => !crate::streamline::can_generate(),
        _ if matches!(of.when, When::Start(_)) => true,
        _ => state().as_ref().is_some_and(|s| of.key == LAMPS && without_lamps(&s.opts) || waiting(&s.opts).contains(&of.key)),
    }
}

/// The ray-traced shadows of lamps. The engine makes room for them once, as it starts: for 33 lamps, or for one if they are off. Turned on in a run that
/// began without them they end the game when it next makes its pictures anew: it reads address 0x34 at +0x4EAB9B4. A run that began with them takes
/// every change. (Found by Tempo, after funk-larp, larp-frontier and larp-rt-ultra.)
const LAMPS: &str = "rt_local_shadows";

/// This run began without the ray-traced shadows of lamps.
fn without_lamps(opts: &[Opt]) -> bool {
    opts.iter().any(|o| o.def.key == LAMPS && o.began == Some(0.0))
}

/// What the player has chosen and the engine hears of only at the next start: those shadows, if they were off when it began, and what was changed along
/// with them ([`WITH_FULL`]), or the lamps would have the worse shadow maps until then and nothing for it. For the engine all of it stays as it was
/// given last, whatever else changes meanwhile: every change goes to it with all that the player has set.
fn waiting(opts: &[Opt]) -> Vec<&'static str> {
    let on = |o: &Opt| o.def.key == LAMPS && o.value().is_some_and(|v| v != 0.0);
    if !without_lamps(opts) || !opts.iter().any(on) {
        return Vec::new();
    }
    let along = |o: &Opt| WITH_FULL.iter().any(|&(with, key, value)| with == LAMPS && key == o.def.key && o.chosen() == value) && o.value() != o.given;
    opts.iter().filter(|o| on(o) || along(o)).map(|o| o.def.key).collect()
}

/// The player chooses for an option: one of its choices, or none. It counts at once where that is possible; the file keeps it. What was changed along
/// with it, as the menu names it: with ray-traced shadows at full the maps of the same shadows ([`WITH_FULL`]). An error says why it does not count, or
/// that it only counts until the game ends.
pub(crate) fn choose(key: &str, pick: Option<usize>) -> Result<Vec<(&'static Setting, Option<usize>)>, String> {
    let also = state().as_mut().map(|s| along(s, key, pick)).unwrap_or_default();
    let (path, def) = take(key, pick)?;
    let mut kept = keep_chosen(&path, def);
    for &(with, pick) in &also {
        kept = kept.and(take(with.key, pick).and_then(|(path, def)| keep_chosen(&path, def)));
    }
    kept.map(|()| also)
}

/// What changes along with `key` when it becomes `pick`: ray-traced shadows turned to full take what draws the same shadows without rays down with
/// them, for both drawn is work twice over. Turned from full again, what still stands as it was made then goes back to what it was before (or to its
/// default, if full is from an earlier run); what the player has changed since stays. (Fidelity's.)
fn along(s: &mut State, key: &str, pick: Option<usize>) -> Vec<(&'static Setting, Option<usize>)> {
    let mut also = Vec::new();
    let State { opts, before_full, .. } = s;
    let Some(of) = opts.iter().find(|o| o.def.key == key && o.env.is_none()) else { return also };
    let is_full = |pick: Option<usize>| pick.and_then(|i| of.def.choices.get(i)).is_some_and(|c| c.text == "full");
    let (was, full) = (is_full(of.pick), is_full(pick));
    if was == full {
        return also;
    }
    for &(_, with, value) in WITH_FULL.iter().filter(|w| w.0 == key) {
        let Some(o) = opts.iter().find(|o| o.def.key == with && o.env.is_none()) else { continue };
        let goes = o.def.choice_named(value);
        let before = before_full.iter().position(|b| b.0 == with).map(|at| before_full.swap_remove(at).1);
        let next = if full {
            before_full.push((o.def.key, o.pick));
            goes
        } else if o.pick == goes {
            before.flatten()
        } else {
            o.pick
        };
        if next != o.pick {
            also.push((o.def, next));
        }
    }
    also
}

/// An option gets another value until the game ends, as the file would name it. (For scenes.)
pub(crate) fn try_out(key: &str, value: &str) -> Result<(), String> {
    take(key, named(key, value)?).map(|_| ())
}

/// The choice of an option that the file would name so (none: its default).
pub(crate) fn named(key: &str, value: &str) -> Result<Option<usize>, String> {
    let pick = SETTINGS.iter().find(|def| def.key == key).and_then(|def| choice(def, value));
    pick.ok_or_else(|| format!("no setting is {key} = {value}"))
}

/// The choice counts, as far as that is possible at once. The file, and the option it is.
fn take(key: &str, pick: Option<usize>) -> Result<(PathBuf, &'static Setting), String> {
    let mut guard = state();
    let s = guard.as_mut().ok_or("there are no settings")?;
    let o = s.opts.iter_mut().find(|o| o.def.key == key).ok_or("nobody knows it")?;
    if let Some(by) = o.def.env.filter(|_| o.env.is_some()) {
        return Err(format!("{by} in the environment says it"));
    }
    if pick.is_some_and(|i| i >= o.def.choices.len()) {
        return Err("it has no such choice".into());
    }
    let def = o.def;
    counts(o, (pick, None), &mut s.changed);
    Ok((s.path.clone(), def))
}

/// An option is this from here on, as far as that is possible at once. `changed`: what the engine has yet to hear of.
fn counts(o: &mut Opt, is: (Option<usize>, Option<f64>), changed: &mut Vec<&'static str>) {
    (o.pick, o.free) = is;
    tracing::info!("settings: {} = {}", o.def.key, o.chosen());
    tell(o);
    if o.def.target.in_block() && !matches!(o.def.when, When::Start(_)) {
        changed.push(o.def.key);
        CHANGED.store(true, Release);
    }
}

/// Many options at once, each as the file would name its value. What a switch of the environment says stays. Which of them are something else now.
fn choose_all(values: &[(&'static Setting, String)]) -> Result<Vec<&'static Setting>, String> {
    let _one = ONE.lock().unwrap_or_else(PoisonError::into_inner);
    let mut guard = state();
    let State { path, opts, changed, .. } = guard.as_mut().ok_or("there are no settings")?;
    let mut others = Vec::new();
    for (of, value) in values {
        let Some(o) = opts.iter_mut().find(|o| o.def.key == of.key && o.env.is_none()) else { continue };
        let Some(is) = read_as(of, value).filter(|&is| is != (o.pick, o.free)) else { continue };
        counts(o, is, changed);
        others.push((*of, &**value));
    }
    let path = path.clone();
    drop(guard);
    if !others.is_empty() {
        keep_all(&path, others.iter().copied()).map_err(|e| format!("they count until the game ends; they are not kept: {e}"))?;
    }
    Ok(others.into_iter().map(|(of, _)| of).collect())
}

/// The player looks through the eyes of the person played, or does not any more; the file keeps it.
pub fn change_first_person() {
    let on = !engine::first_person::on();
    engine::first_person::set(on);
    keep_beside(Target::FirstPerson, if on { "on" } else { "off" });
}

/// Alt+Enter: the window covers its screen, or does not any more; the file keeps it, and the next start begins so.
pub(crate) fn window_covers(whole: bool) {
    keep_beside(Target::DisplayMode, if whole { "borderless" } else { "windowed" });
}

/// An option was changed by a key instead of in the menu.
fn keep_beside(target: Target, to: &'static str) {
    let path = state().as_mut().and_then(|s| {
        let o = s.opts.iter_mut().find(|o| o.def.target == target)?;
        o.pick = choice(o.def, to).flatten();
        Some((s.path.clone(), o.def))
    });
    let Some((path, def)) = path else { return };
    // (Whoever presses the key is the thread the game runs on, or the window's, and a disk may take its time.)
    let written = move || match keep_chosen(&path, def) {
        Ok(()) => tracing::info!("settings: {} = {to}", def.key),
        Err(why) => tracing::warn!("settings: {} = {to}: {why}", def.key),
    };
    if let Err(e) = std::thread::Builder::new().name("pc-settings".into()).spawn(written) {
        tracing::warn!("settings: what was changed is not kept: {e}");
    }
}

// ---- The engine's own ---------------------------------------------------------------------------------------------------------------------

/// A block of the engine's settings.
#[derive(Clone, Copy)]
struct Block(*mut u8);

impl Block {
    /// # Safety
    /// It is a block of the engine's, which nobody else is at, and has a field of `kind` at `at`.
    unsafe fn get(self, at: usize, kind: Kind) -> f64 {
        // SAFETY: by contract.
        unsafe {
            let at = self.0.add(at);
            match kind {
                Kind::Bool => f64::from(at.read()),
                Kind::U32 => f64::from(at.cast::<u32>().read_unaligned()),
                Kind::I32 => f64::from(at.cast::<i32>().read_unaligned()),
                Kind::F32 => f64::from(at.cast::<f32>().read_unaligned()),
            }
        }
    }

    /// # Safety
    /// As for [`Self::get`].
    unsafe fn put(self, at: usize, kind: Kind, v: f64) {
        // SAFETY: by contract.
        unsafe {
            let at = self.0.add(at);
            match kind {
                Kind::Bool => at.write((v != 0.0).into()),
                Kind::U32 => at.cast::<u32>().write_unaligned(v as u32),
                Kind::I32 => at.cast::<i32>().write_unaligned(v as i32),
                Kind::F32 => at.cast::<f32>().write_unaligned(v as f32),
            }
        }
    }

    /// The value of an option; none: it is not one of the engine's.
    ///
    /// # Safety
    /// As for [`Self::get`]: the fields are those of the table.
    unsafe fn has(self, target: Target) -> Option<f64> {
        // SAFETY: by contract.
        unsafe {
            match target {
                Target::Field { at, kind } => Some(self.get(at, kind)),
                Target::OutputSize { width_at, height_at } => Some(size(self.get(width_at, Kind::U32) as u32, self.get(height_at, Kind::U32) as u32)),
                _ => None,
            }
        }
    }

    /// # Safety
    /// As for [`Self::has`].
    unsafe fn takes(self, target: Target, v: f64) {
        // SAFETY: by contract.
        unsafe {
            match target {
                // (The engine has no level between its last two: it is the last one, with other probes, see [`gi_higher`].)
                Target::Field { at: at @ GI_AT, kind } => self.put(at, kind, gi_title_level(v)),
                Target::Field { at, kind } => self.put(at, kind, v),
                Target::OutputSize { width_at, height_at } => {
                    let (w, h) = size_of(v);
                    self.put(width_at, Kind::U32, w.into());
                    self.put(height_at, Kind::U32, h.into());
                }
                _ => {}
            }
        }
    }
}

/// The option for how far objects are drawn.
const DISTANCE: &str = "object_detail_distance";

/// What the option for how far things are drawn makes of the engine's own value of a field; none: it does not concern this one.
fn at_distance(key: &str, own: f64, scale: f64) -> Option<f64> {
    Some(match key {
        DISTANCE if own > 0.0 => (own * scale).clamp(0.15, 4.0),
        "grass_lod" if own > 0.0 => (own * scale).clamp(0.1, 4.0),
        // (From which size on something is left out: it goes the other way, and only things closer than usual are.)
        "small_cull_threshold" if scale < 1.0 && own > 0.0 => (own / scale).min(4.0),
        "small_cull_threshold" if scale < 1.0 => ((1.0 - scale) * 2.5).clamp(0.0, 4.0),
        _ => return None,
    })
}

/// The light that comes back from surfaces has the level between the engine's two finest ([`gi_higher`]).
static HIGHER: AtomicBool = AtomicBool::new(false);
/// How far objects are drawn if the player has a say in it: the bits of an f32, nought if not ([`hold_distance`]).
static FAR: AtomicU32 = AtomicU32::new(0);

/// Whether the light that comes back from surfaces is at `higher`: to the engine that is its finest level, and before each reset of what gathers the
/// light [`engine::reflections`] gives that level fewer probes.
pub(crate) fn gi_higher() -> bool {
    HIGHER.load(Acquire)
}

/// Some options are more to the engine than a number in its settings; `v`: what it is given; none: it has its own.
fn beyond(of: &Setting, v: Option<f64>) {
    match of.target {
        Target::Field { at: GI_AT, .. } => HIGHER.store(v.is_some_and(is_gi_higher), Release),
        _ if of.key == DISTANCE => FAR.store(v.map_or(0, |v| (v as f32).to_bits()), Relaxed),
        _ => {}
    }
}

/// Where the engine keeps how far objects are drawn (an f32) while it runs: made of its settings when they become current. But the beginning of what
/// chooses their models puts 1 there afterwards (+0x1df504d), and another part's nought (+0x5c7c855); every frame it divides by it. So what the
/// player set was gone for the rest of the session. (Found by ToLIManl: VIctory-Hydra, "Stage 14"; GPL-3.0.)
const FAR_AT: usize = 0x0A15_E200;

/// What was there, if it is not what is wanted: that is there now.
///
/// # Safety
/// `at` is the engine's number, or a test's.
unsafe fn hold(want: u32, at: *mut u32) -> Option<u32> {
    if want == 0 {
        return None;
    }
    // SAFETY: by contract; the engine reads and writes it as one, too.
    let was = unsafe { at.read_volatile() };
    if was == want {
        return None;
    }
    // SAFETY: as above.
    unsafe { at.write_volatile(want) };
    Some(was)
}

/// How far objects are drawn stays as the player has it. Once a frame, on the thread the engine looks after its settings on.
fn hold_distance() {
    static SAID: AtomicU8 = AtomicU8::new(0);
    let want = FAR.load(Relaxed);
    let Some(&base) = BASE.get() else { return };
    // SAFETY: a number of the program of this build, which is mapped at `base`.
    if let Some(was) = unsafe { hold(want, (base + FAR_AT) as *mut u32) }
        && SAID.fetch_update(Relaxed, Relaxed, |n| (n < 16).then_some(n + 1)).is_ok()
    {
        tracing::info!("settings: how far objects are drawn is {} again (the engine had put {} there)", f32::from_bits(want), f32::from_bits(was));
    }
}

/// So many frames of the thread that draws from now on the engine is asked to make its pictures anew; nought: it is not.
static RESET_IN: AtomicU8 = AtomicU8::new(0);
/// A change is current in the frame it was given in, on the thread that updates the game; and that one is a frame ahead of the one that draws.
const RESET_AFTER: u8 = 2;

fn due(left: &AtomicU8) -> bool {
    left.fetch_update(Relaxed, Relaxed, |n| n.checked_sub(1)) == Ok(1)
}

/// The thread that draws begins a frame. After a change of the player's that the engine takes without making its pictures anew it is asked for that all
/// the same, for some of what it has made is made of the settings.
///
/// It has to be here: the thread that draws looks at the request twice at a frame's end, before and after it lets the thread that updates the game go on.
/// A request found the first time is answered while that one waits. One found the second time is answered while it makes the next frame, which then
/// draws with what is gone. (Fidelity's.)
///
/// The same goes for another size that the engine is to draw in for DLSS: it is asked until it has done it.
pub(crate) fn frame_begins() {
    let sizes = crate::dlss::wants_other_sizes() && crate::render::pictures_given_up() < GIVEN_UP;
    if !due(&RESET_IN) && !sizes {
        return;
    }
    let (Some(&base), Some(mode)) = (BASE.get(), engine::places().ok().and_then(|places| places.upscaler_mode.as_ref())) else { return };
    tracing::debug!("settings: the engine makes its pictures anew, for a change of the player's");
    // SAFETY: a byte of the engine's, which its own settings set to 1 the same way.
    unsafe { ((base + mode.reset_request) as *mut u8).write_volatile(1) };
}

/// The engine is about to make these settings current: the player's go in. What there is to say, the first time.
///
/// # Safety
/// `block` is a block of the engine's settings, and nobody else is at it.
unsafe fn applying(s: &mut State, block: Block) -> Option<String> {
    let first = s.output.is_none();
    let given = given(&s.opts);
    let scale = s.opts.iter().find(|o| o.def.target == Target::DrawScale).and_then(Opt::value);
    let later = waiting(&s.opts);
    let mut ours = Vec::new();
    // SAFETY: by contract; the places of the fields are the table's.
    unsafe {
        for o in &mut s.opts {
            let Some(was) = block.has(o.def.target) else { continue };
            let own = *o.own.get_or_insert(was);
            let now = if later.contains(&o.def.key) { o.given } else { o.value().or_else(|| at_distance(o.def.key, own, scale?)) };
            beyond(o.def, now);
            o.given = now.or(Some(was));
            o.began = o.began.or(o.given);
            if let Some(v) = now {
                block.takes(o.def.target, v);
                ours.push(format!("{} = {} (it had {})", o.def.key, o.text(v), o.text(was)));
            }
        }
        // The size of the picture is settled once: the engine makes its pictures once.
        if let Some(o) = s.opts.iter().find(|o| o.def.at_launch()) {
            let (w, h) = size_of(block.has(o.def.target).unwrap_or_default());
            let there = title_lists(w, h) || given == Some((w, h));
            let (w, h) = *s.output.get_or_insert(if there { (w, h) } else { listed(w, h) });
            block.takes(o.def.target, size(w, h));
            interface(block, (w, h));
            ours.push(format!("the picture is {w}x{h}"));
        }
    }
    first.then(|| ours.join(", "))
}

/// The engine can draw its interface into a picture of its own over the other one. It is to have one of 3840x2160 unless the picture is as large
/// itself (or of the size it is laid out for: `engine/stage.rs`): the memory for both is measured for that ([`engine::budget`]).
///
/// # Safety
/// As for [`applying`].
unsafe fn interface(block: Block, output: (u32, u32)) {
    const OWN: usize = 0x638;
    const WIDTH: usize = 0x63C;
    const HEIGHT: usize = 0x640;
    // SAFETY: by contract; read in the engine's code.
    unsafe {
        if output == (3840, 2160) {
            block.put(OWN, Kind::Bool, 0.0);
        } else {
            block.put(OWN, Kind::Bool, 1.0);
            let [width, height] = crate::wide::interface().map(f64::from);
            block.put(WIDTH, Kind::U32, width);
            block.put(HEIGHT, Kind::U32, height);
        }
    }
}

static BASE: OnceLock<usize> = OnceLock::new();
static ORIGINAL: AtomicUsize = AtomicUsize::new(0);

extern "system" fn apply(manager: usize, block: *mut u8, flag: u32) -> u64 {
    let told = state().as_mut().map(|s| {
        let given = s.opts.iter().any(|o| o.def.at_launch() && o.value().is_some());
        // SAFETY: the engine's settings, which it is about to copy.
        let said = unsafe { applying(s, Block(block)) };
        (said, s.output.filter(|_| !given))
    });
    if let Some((Some(said), output)) = told {
        tracing::info!("settings: the engine's first ones: {said}");
        // (A size it kept itself is not known before.)
        if let (Some((w, h)), Some(&base)) = (output, BASE.get()) {
            // SAFETY: the program of this build, which makes its pictures after this.
            if let Err(why) = unsafe { engine::budget::fit(base, w, h) } {
                tracing::error!("{why}");
            }
        }
    }
    // SAFETY: the engine's function, with its own arguments.
    unsafe {
        let original: extern "system" fn(usize, *mut u8, u32) -> u64 = std::mem::transmute(ORIGINAL.load(Relaxed));
        original(manager, block, flag)
    }
}

/// Something waits for the engine to hear of it.
static CHANGED: AtomicBool = AtomicBool::new(false);
static ASKED: AtomicUsize = AtomicUsize::new(0);
/// So much memory of the card's may be in pictures the engine gave up for the change before when it hears of the next: a change may have it make
/// all of them anew, and there is not room for many sets of them.
const GIVEN_UP: u64 = 512 << 20;
/// What the option for how far things are drawn changes ([`at_distance`]).
const BY_DISTANCE: [&str; 3] = [DISTANCE, "grass_lod", "small_cull_threshold"];

/// Puts what the player changed into a copy of the engine's settings. What it was, for the log, and whether the engine takes some of it without making
/// its pictures anew.
///
/// # Safety
/// As for [`applying`].
unsafe fn changing(s: &mut State, block: Block) -> (String, bool) {
    let changed = std::mem::take(&mut s.changed);
    let farther = changed.contains(&"draw_scale");
    let scale = s.opts.iter().find(|o| o.def.target == Target::DrawScale).and_then(Opt::value);
    let later = waiting(&s.opts);
    let mut given = Vec::new();
    let mut quietly = false;
    for o in &mut s.opts {
        let key = o.def.key;
        let Some(own) = o.own.filter(|_| changed.contains(&key) || (farther && BY_DISTANCE.contains(&key))) else { continue };
        if later.contains(&key) {
            tracing::info!("settings: {key} = {} counts from the next start on: this run began without ray-traced shadows of lamps", o.chosen());
            continue;
        }
        let theirs = o.value().or_else(|| at_distance(key, own, scale?));
        beyond(o.def, theirs);
        let v = theirs.unwrap_or(own);
        // SAFETY: by contract.
        unsafe { block.takes(o.def.target, v) };
        o.given = Some(v);
        quietly |= o.def.when == When::Now;
        given.push(format!("{key} = {}", o.text(v)));
    }
    (given.join(", "), quietly)
}

/// The engine asks once a frame whether its settings want something done. What the player changed meanwhile goes to it then, the way its own menus
/// would change it: a copy of what is current with the new values in it, given to its function for that. It makes them current when it is time.
extern "system" fn asked(manager: usize) -> u64 {
    hold_distance();
    if CHANGED.load(Acquire)
        && crate::render::pictures_given_up() < GIVEN_UP
        && let Some(m) = engine::places().ok().and_then(|places| places.settings.as_ref())
    {
        // SAFETY: the engine's keeper of its settings, on the thread that looks after them.
        unsafe { hand_over(manager, m) };
    }
    // SAFETY: the engine's function, with its own argument.
    let original: extern "system" fn(usize) -> u64 = unsafe { std::mem::transmute(ASKED.load(Relaxed)) };
    original(manager)
}

/// # Safety
/// `manager` is the engine's keeper of its settings, as `m` has it, and nobody else is at it.
unsafe fn hand_over(manager: usize, m: &SettingsManager) {
    // SAFETY: by contract.
    let waits = [m.pending_flag_at, m.restart_flag_at].iter().any(|at| unsafe { ((manager + at) as *const u8).read() } != 0);
    if waits {
        // (It is still at the change before: with the next frame, then.)
        return;
    }
    let mut copy = vec![0u128; BLOCK_SIZE.div_ceil(16)];
    let block = copy.as_mut_ptr().cast::<u8>();
    let higher = gi_higher();
    let (given, quietly) = {
        let mut guard = state();
        let Some(s) = guard.as_mut() else { return };
        CHANGED.store(false, Relaxed);
        // SAFETY: as many bytes on both sides; the copy is ours alone.
        unsafe {
            std::ptr::copy_nonoverlapping((manager + m.current_at) as *const u8, block, BLOCK_SIZE);
            changing(s, Block(block))
        }
    };
    if given.is_empty() {
        return;
    }
    // SAFETY: the function in the keeper's own table; it copies the block.
    let took = unsafe {
        let table = (manager as *const usize).read();
        let take: extern "system" fn(usize, *const u8) -> u8 = std::mem::transmute(((table + m.set_slot) as *const usize).read());
        take(manager, block) & 1 != 0
    };
    // (Between the two finest levels of the light nothing in the block changes, so the engine sees no change there: it is only the reset that gives the
    // light its probes.)
    if (quietly && took) || gi_higher() != higher {
        RESET_IN.store(RESET_AFTER, Relaxed);
    }
    tracing::info!("settings: the engine {}: {given}", if took { "changes" } else { "has already" });
}

/// Puts [`applying`] before the engine's own function that makes settings current, and [`asked`] before the one that says whether there are new ones.
///
/// # Safety
/// The program of this build is mapped at `base` and nothing of it runs yet; [`load`] was called.
pub unsafe fn install(base: usize) -> Result<(), String> {
    let _ = BASE.set(base);
    let manager = engine::places()?.settings.as_ref().ok_or("the engine: its settings are not in the table for this build")?;
    let f = &manager.apply;
    // SAFETY: by contract; the bytes are compared.
    unsafe {
        if let Some((w, h)) = output() {
            engine::budget::fit(base, w, h)?;
        }
        let ours = [(f, apply as *const () as usize, &ORIGINAL), (&manager.needs_update, asked as *const () as usize, &ASKED)];
        for (f, ours, original) in ours {
            larp_loader::detour(base + f.rva, f.entry, f.rip_relative, ours, original).map_err(|e| format!("settings: the engine's at +{:#x}: {e}", f.rva))?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use larp_game::settings::BLOCK_SIZE;

    use super::*;
    use std::os::windows::fs::OpenOptionsExt as _;

    fn opts(text: &str) -> Vec<Opt> {
        let mut all = options(Path::new("settings.ini"), &file::File::parse(text));
        // (Whoever runs the tests may have some of the variables.)
        all.iter_mut().for_each(|o| o.env = None);
        all
    }

    fn opt<'a>(all: &'a mut [Opt], key: &str) -> &'a mut Opt {
        all.iter_mut().find(|o| o.def.key == key).unwrap()
    }

    fn setting(key: &str) -> &'static Setting {
        SETTINGS.iter().find(|s| s.key == key).unwrap()
    }

    #[test]
    fn the_last_good_value_counts_and_the_environment_before_it() {
        let mut all = opts("[picture]\nframe_rate = 30\nframe_rate = 40\nframe_rate = fast\nvignette = OFF\nvignette = typo\nheat_haze = off\nheat_haze = default\nwho = 1\nstray\n");
        assert_eq!(opt(&mut all, "frame_rate").value(), Some(40.0));
        assert_eq!((opt(&mut all, "vignette").value(), opt(&mut all, "heat_haze").value()), (Some(0.0), None));
        let rate = opt(&mut all, "frame_rate");
        rate.env = Some(144.0);
        assert_eq!((rate.value(), rate.text(144.0), rate.text(40.0)), (Some(144.0), "144".into(), "40".into()));
    }

    #[test]
    fn a_variable_may_say_it_in_its_own_words() {
        let all = [
            ("frame_rate", "144", Some(144.0)),
            ("frame_generation", "0", Some(0.0)),
            ("frame_generation", "1", Some(1.0)),
            ("frame_generation", "2", Some(1.0)),
            ("frame_generation", "4x", Some(3.0)),
            ("frame_generation", "4", Some(3.0)),
            ("frame_generation", "6x", Some(5.0)),
            ("mfg_unlocker", "1", Some(1.0)),
            ("frame_generation", "9", None),
            ("upscaler_mode", " Ultra Quality ", Some(0.77)),
            ("upscaler_mode", "0.6667", Some(2.0 / 3.0)),
            ("upscaler_mode", "0.7", Some(0.7)),
            ("upscaler_mode", "0.2", None),
            ("texture_sharpness", "Nyquist", Some(1.0)),
            ("texture_sharpness", "0.5", Some(0.5)),
            ("texture_sharpness", "NVIDIA", Some(0.0)),
            ("texture_sharpness", "soft", Some(1.0)),
            ("texture_sharpness", "3", None),
            ("hdr_interface_white", "175", Some(175.0)),
            ("hdr_interface_white", "5", Some(40.0)),
            ("hdr_interface_white", "bright", None),
            ("hdr_brightest", "screen", Some(0.0)),
            ("hdr_brightest", "850", Some(850.0)),
            ("exposure", "+0.3", Some(0.3)),
            ("exposure", "-9", Some(-2.0)),
            ("frame_rate", "0", None),
            ("frame_rate", "fast", None),
            ("traffic_density", "75%", Some(0.75)),
            ("traffic_density", "0.5", Some(0.5)),
            ("traffic_density", "9", None),
            ("display_mode", " Windowed ", Some(0.0)),
            ("display_mode", "fullscreen", Some(1.0)),
            ("resolution", "2560x1440", Some(size(2560, 1440))),
            ("resolution", "2560x1441", None),
            ("hdr", "true", Some(1.0)),
            ("upscaler", "off", Some(0.0)),
            ("first_person", "1", Some(1.0)),
            ("ds_haptics", "auto", Some(BY_ITSELF)),
            ("ds_haptics", " no ", Some(0.0)),
            ("ds_triggers", "2", None),
            ("haptics_gain", "13.5", Some(13.5)),
            ("haptics_gain", "+8 dB", Some(8.0)),
            ("haptics_gain", "40", Some(24.0)),
            ("haptics_gain", "nan", None),
            ("ds_trigger_strength", "Weak", Some(2.0)),
            ("ds_lightbar", "dynamic", Some(-1.0)),
            ("ds_lightbar", "#0a0B0c", Some(658_188.0)),
            ("ds_lightbar", "000040", Some(64.0)),
            ("ds_lightbar", "magenta", Some(15_937_753.0)),
            ("ds_lightbar", "teal", None),
        ];
        for (key, text, want) in all {
            assert_eq!(meant(setting(key), text), want, "{key}={text}");
        }
    }

    #[test]
    fn any_number_will_do_where_the_engine_takes_one() {
        let mut all = opts("frame_rate = 116\nupscaler_mode = 0.72\nexposure = 0.4\nreflection_quality = 7\nhdr = 7\n");
        let value = |all: &mut Vec<Opt>, key: &str| opt(all, key).value();
        assert_eq!(value(&mut all, "frame_rate"), Some(116.0));
        assert_eq!(value(&mut all, "upscaler_mode"), Some(0.72));
        assert_eq!(value(&mut all, "exposure"), Some(0.4));
        assert_eq!([value(&mut all, "reflection_quality"), value(&mut all, "hdr")], [None, None], "a level is one of its choices");
        // The last one counts, and so does what is chosen after it.
        assert_eq!(value(&mut opts("frame_rate = 116\nframe_rate = 60\n"), "frame_rate"), Some(60.0));
        assert_eq!(value(&mut opts("frame_rate = 60\nframe_rate = 116\n"), "frame_rate"), Some(116.0));
    }

    #[test]
    fn a_mode_of_the_upscaler_has_a_size_beside_it() {
        let of = |key, text| drawn_for((3440, 1440), setting(key), text);
        assert_eq!([of("upscaler_mode", "native"), of("upscaler_mode", "performance")], [Some([3440, 1440]), Some([1728, 720])]);
        assert!(of("upscaler_mode", "ultra quality").is_some_and(|[w, h]| (2600..2700).contains(&w) && (1080..1130).contains(&h)));
        assert_eq!((of("upscaler_mode", "0.5"), of("upscaler_mode", "default"), of("draw_scale", "50%")), (Some([1728, 720]), None, None));
    }

    #[test]
    fn a_file_of_before_means_what_it_meant() {
        let text = |key: &str, value: &str| choice(setting(key), value).map(|pick| pick.map_or("default", |i| setting(key).choices[i].text));
        // Fidelity's words, and those of before it told the levels apart.
        for (key, value, want) in [
            ("rt_local_shadows", "full", Some("full")),
            ("rt_directional_shadows", "high", Some("full")),
            ("rt_directional_shadows", "low", Some("low")),
            ("rt_local_shadows", "2", Some("full")),
            ("directional_shadow_quality", "1536", Some("1536")),
            ("directional_shadow_quality", "ultra", Some("4096")),
            ("directional_shadow_quality", "medium", Some("1280")),
            ("directional_screen_space_shadow_quality", "3", Some("1")),
            ("directional_screen_space_shadow_quality", "0.25", Some("0.25")),
            ("shadow_alpha_shadow_quality", "ultra", Some("1/2")),
            ("global_illumination_quality", "Higher", Some("higher")),
            ("global_illumination_quality", "ultra", Some("ultra")),
            ("bvh_quality", "ultra+", Some("ultra+")),
            ("reflection_quality", "Default", Some("default")),
            ("rt_local_shadows", "sharp", None),
            ("tree_quality", "4", None),
            ("resolution", "1440p", Some("2560x1440")),
            ("resolution", "4K", Some("3840x2160")),
        ] {
            assert_eq!(text(key, value), want, "{key} = {value}");
        }
        // The names some options had, one that nothing reads, and what another program keeps for itself.
        let mut all = opts("[untested]\nlod_scale = 2\ntexture_distance_all = 1.5\npom_quality = ultra\n[layer]\npipeline_cache_dir = default\n");
        assert_eq!((opt(&mut all, DISTANCE).value(), opt(&mut all, "texture_distance_all").value()), (Some(2.0), Some(1.5)));
        assert_eq!(opt(&mut all, "pom_quality").value(), None);
        // The engine's own number of a level that is not offered any more has the name of what it does.
        assert_eq!(opt(&mut all, "reflection_quality").text(3.0), "full");
    }

    #[test]
    fn what_fidelity_kept_in_three_places_is_one_file_here() {
        let text = "[picture]\r\nupscaler_mode = quality ; mine\r\nvignette = off\r\n[untested]\r\nlod_scale = 2\r\n";
        let mut elsewhere = vec![("LARP_VIGNETTE".to_owned(), "off".to_owned())];
        let by_switch = brought("[picture]\r\n", "", &mut elsewhere);
        assert!(elsewhere.is_empty() && ["vignette = off", "dark_edges = off", "aim_vignette = off"].iter().all(|line| by_switch.contains(line)), "{by_switch}");
        let menu = "\u{feff}style = new\npanel_scale = 75\npanel_corner = bottom-left\ndisplay_mode = borderless\nds_lightbar = red\n";
        let menu = format!("{menu}ds_haptics = 1\nhaptics_gain = 12\nhud_placement = screen edges\nasync_compute = 0\n");
        let menu = format!("{menu}perf_overlay = mini\npanel_opacity = 50\npanel_color = plum\npanel_small_detail = 0\nsee = 30\ntext = xlarge\n");
        let switches = [("LARP_UPSCALER_SCALE", "0.77"), ("LARP_RR", "on"), ("LARP_HDR", "1"), ("LARP_FRAME_RATE", "123"), ("LARP_DS_LIGHTBAR", "#ff8800"), ("LARP_SKIP_INTRO", "1")];
        let mut switches: Vec<_> = switches
            .map(|(name, value)| (name.to_owned(), value.to_owned()))
            .into();
        let text = brought(text, &menu, &mut switches);
        for line in [
            "upscaler_mode = ultra quality ; mine",
            "dark_edges = off",
            "aim_vignette = off",
            "object_detail_distance = 2",
            "panel_scale = 75%",
            "panel_corner = bottom left",
            "display_mode = borderless",
            "ray_reconstruction = on",
            "hdr = on",
            // (No choice of the menu's, but any number does.)
            "frame_rate = 123",
            "ds_lightbar = ff8800",
            "ds_haptics = on",
            "haptics_gain = 12 dB",
            "hud_placement = screen edges",
            "async_compute = off",
            "perf_overlay = small",
            "panel_opacity = 50%",
            "panel_color = plum",
            "panel_small_detail = off",
            "menu_see = 30%",
            "menu_text = extra large",
        ] {
            assert!(text.lines().any(|l| l == line), "{line}\n{text}");
        }
        // What there is no option for stays a switch.
        let left: Vec<_> = switches.iter().map(|(name, _)| &**name).collect();
        assert_eq!(left, ["LARP_SKIP_INTRO"]);
        let mut read = opts(&text);
        assert_eq!((opt(&mut read, "frame_rate").value(), opt(&mut read, "ds_lightbar").value()), (Some(123.0), Some(f64::from(0xFF_8800))));
    }

    #[test]
    fn every_line_of_a_file_of_fidelitys_counts() {
        // (As one who plays with it had them, on a screen of 3440x1440.)
        let text = "resolution = 3440x1440
            frame_rate = 60
            upscaler = dlss
            upscaler_mode = ultra quality
            hud_placement = screen edges
            frame_generation = 2x
            first_person = off
            motion_blur = on
            ambient_lighting_quality = ultra
            directional_shadow_quality = 1536
            global_illumination_quality = ultra
            lighting_quality = full
            local_shadow_quality = low
            mirror_quality = ultra
            particle_quality = ultra
            reflection_quality = full
            subsurface_scatter_quality = full
            tessellation = ultra
            bvh_quality = ultra+
            decal_quality = full
            object_detail_distance = 1.5
            texture_distance_all = 4
            texture_streaming_quality = ultra
            lens_flares_screen_res_div_exponent = 0
            particle_lighting_quality = ultra
            rt_directional_shadows = full
            rt_local_shadows = full
            rt_lod_light_shadows = on
            rt_dynamic_shadows = on
            shadow_alpha_shadow_quality = full
            shadow_grass_shadows = full
            shadow_soft_shadows = ultra
            tree_quality = ultra
            tree_tessellation_enabled = on
            imposter_quality = ultra
            vehicle_lod_bias = 1
            vehicle_hd_count = 6
            volumetrics_lighting_quality = ultra
            volumetrics_raymarch_quality = ultra
            volumetrics_raymarch_resolution_unclamped = on
            water_simulation_quality = ultra
            water_surface_wave_sim_quality = ultra
            water_tessellation_quality = ultra
            weapon_texture_limit = ultra
            world_height_shadow_quality = 1
            timecycle_quality = ultra
            texture_level_bias = -0.5
";
        let all = opts(text);
        let wrong: Vec<_> = text
            .lines()
            .filter(|line| {
                let (key, value) = line.split_once('=').map(|(k, v)| (k.trim(), v.trim())).unwrap();
                let of = all.iter().find(|o| o.def.key == key && o.def.page != Page::Unread);
                of.is_none_or(|o| o.pick.is_none_or(|pick| o.def.choices[pick].text != value) || idle(o.def))
            })
            .collect();
        assert!(wrong.is_empty(), "{wrong:?}");
    }

    #[test]
    fn full_ray_traced_shadows_take_the_shadow_maps_down_and_give_them_back() {
        let mut s = State { path: PathBuf::new(), unread: None, opts: opts(""), output: None, changed: Vec::new(), before_full: Vec::new() };
        let text = |s: &State, key: &str| s.opts.iter().find(|o| o.def.key == key).map(|o| o.pick.map_or("default", |i| o.def.choices[i].text)).unwrap();
        let turn = |s: &mut State, key: &str, value: &str| {
            let pick = choice(setting(key), value).unwrap();
            let with = along(s, key, pick);
            opt(&mut s.opts, key).pick = pick;
            for &(of, pick) in &with {
                opt(&mut s.opts, of.key).pick = pick;
            }
            with.len()
        };
        let (lamp, sun) = ("rt_local_shadows", "rt_directional_shadows");
        let (maps, map, contact) = ("local_shadow_quality", "directional_shadow_quality", "directional_screen_space_shadow_quality");
        // The lamps' alone, and low is not full.
        turn(&mut s, maps, "high");
        assert_eq!(turn(&mut s, lamp, "low"), 0);
        assert_eq!(turn(&mut s, lamp, "full"), 1);
        assert_eq!((text(&s, maps), text(&s, map), text(&s, contact)), ("low", "default", "default"));
        assert_eq!(turn(&mut s, lamp, "default"), 1);
        assert_eq!(text(&s, maps), "high");
        // The sun's two; one changed since stays.
        turn(&mut s, contact, "0.5");
        assert_eq!(turn(&mut s, sun, "full"), 2);
        assert_eq!((text(&s, maps), text(&s, map), text(&s, contact)), ("high", "1536", "0"));
        turn(&mut s, map, "4096");
        assert_eq!(turn(&mut s, sun, "low"), 1);
        assert_eq!((text(&s, map), text(&s, contact)), ("4096", "0.5"));
        // Full since an earlier run: back to the default. And what the environment says stays.
        turn(&mut s, maps, "low");
        opt(&mut s.opts, lamp).pick = choice(setting(lamp), "full").unwrap();
        turn(&mut s, lamp, "low");
        assert_eq!(text(&s, maps), "default");
        opt(&mut s.opts, map).env = Some(3.0);
        assert_eq!(turn(&mut s, sun, "full"), 1);
        assert_eq!((text(&s, map), text(&s, contact)), ("4096", "0"));
    }

    #[test]
    fn the_light_between_the_finest_two_is_the_finest_one_to_the_engine() {
        let mut bytes = vec![0u8; BLOCK_SIZE];
        let block = Block(bytes.as_mut_ptr());
        let of = setting("global_illumination_quality");
        for (text, want) in [("high", 2.0), ("higher", 3.0), ("ultra", 3.0), ("low", 0.0)] {
            let v = of.choices[choice(of, text).unwrap().unwrap()].value;
            // SAFETY: this test's own.
            let has = unsafe {
                block.takes(of.target, v);
                block.has(of.target)
            };
            assert_eq!((has, is_gi_higher(v)), (Some(want), text == "higher"), "{text}");
        }
    }

    #[test]
    fn a_distance_the_engine_forgets_is_put_back() {
        let mut there = 1.0f32.to_bits();
        let at = &raw mut there;
        let [one, two] = [1.0f32, 2.0].map(f32::to_bits);
        // SAFETY: this test's own number.
        unsafe {
            assert_eq!((hold(two, at), at.read()), (Some(one), two));
            assert_eq!(hold(two, at), None, "it is there");
            assert_eq!((hold(0, at), at.read()), (None, two), "nobody has a say in it");
        }
    }

    #[test]
    fn the_engine_is_asked_once_and_two_frames_later() {
        let left = AtomicU8::new(0);
        assert!(!due(&left) && !due(&left));
        left.store(RESET_AFTER, Relaxed);
        assert_eq!([(); 4].map(|()| due(&left)), [false, true, false, false]);
    }

    #[test]
    fn the_log_names_what_cannot_be_done_yet() {
        let text = "reflex = on\nhdr = off\ndepth_of_field = off\nvignette = on\naim_vignette = off\nframe_generation = 2x\nframe_generator = dlss\nray_reconstruction = off\nscaling_mode = 0\nframe_rate = 60\npanel_scale = 100%\n";
        let missing: Vec<_> = opts(text).iter().filter(|o| o.value().is_some() && idle(o.def)).map(|o| o.def.key).collect();
        assert_eq!(missing, ["scaling_mode"]);
        // (The engine's own cap is the console's, so there is another where nobody says anything.)
        assert_eq!((opt(&mut opts(""), "frame_rate").value(), opt(&mut opts("frame_rate = 30\n"), "frame_rate").value()), (Some(120.0), Some(30.0)));
    }

    #[test]
    fn a_choice_changes_one_line_of_the_players_file() {
        let folder = std::env::temp_dir().join(format!("hustler-settings-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let path = folder.join("settings.ini");
        // None yet: all of it is written, and reads as nothing set.
        keep(&path, setting("first_person"), "on").unwrap();
        let text = std::fs::read_to_string(&path).unwrap();
        let set: Vec<_> = opts(&text).iter().filter(|o| o.value().is_some()).map(|o| o.def.key).collect();
        assert_eq!(set, ["frame_rate", "first_person"], "(the first has a value of ours)");
        // The player's own, with notes, other line ends and keys nobody here knows.
        let theirs = "; mine\r\n[picture]\r\nhdr = on ; for the TV\r\nsync_interval_of_mine = 1\r\nfirst_person = on\r\n";
        std::fs::write(&path, theirs).unwrap();
        keep(&path, setting("first_person"), "off").unwrap();
        assert_eq!(std::fs::read_to_string(&path).unwrap(), theirs.replace("first_person = on", "first_person = off"));
        // Somebody else wrote it meanwhile: theirs stays.
        assert!(write(&path, Some("what it was"), "ours").is_err());
        assert!(write(&path, None, "ours").is_err());
        assert_eq!(std::fs::read_to_string(&path).unwrap(), theirs.replace("first_person = on", "first_person = off"));
        // Written with an editor that takes two bytes for a letter: read all the same, and written the usual way.
        let wide = |text: &str| [vec![0xFF, 0xFE], text.encode_utf16().flat_map(u16::to_le_bytes).collect()].concat();
        std::fs::write(&path, wide(theirs)).unwrap();
        keep(&path, setting("first_person"), "off").unwrap();
        assert_eq!(std::fs::read_to_string(&path).unwrap(), theirs.replace("first_person = on", "first_person = off"));
        // Somebody has it for himself for a moment.
        let held = std::fs::File::options().read(true).share_mode(0).open(&path).unwrap();
        assert!(std::fs::read(&path).is_err());
        std::thread::scope(|s| {
            s.spawn(move || {
                std::thread::sleep(Duration::from_millis(200));
                drop(held);
            });
            keep(&path, setting("first_person"), "on").unwrap();
        });
        assert_eq!(std::fs::read_to_string(&path).unwrap(), theirs);
        assert_eq!(std::fs::read_dir(&folder).unwrap().count(), 1, "nothing is left over");
        std::fs::remove_dir_all(&folder).unwrap();
    }

    #[test]
    fn the_engines_settings_get_the_players_and_keep_the_rest() {
        let mut block = vec![0u8; BLOCK_SIZE];
        let b = Block(block.as_mut_ptr());
        let field = |key: &str| match setting(key).target {
            Target::Field { at, kind } => (at, kind),
            _ => panic!("{key} is no field"),
        };
        let (rate, lod, grass, small) = (field("frame_rate"), field(DISTANCE), field("grass_lod"), field("small_cull_threshold"));
        let Target::OutputSize { width_at, height_at } = setting("resolution").target else { panic!() };
        // SAFETY: a block of this test's.
        unsafe {
            let fill = || {
                b.put(rate.0, rate.1, 30.0);
                b.put(lod.0, lod.1, 1.0);
                b.put(grass.0, grass.1, 0.5);
                b.put(small.0, small.1, 0.0);
                b.put(width_at, Kind::U32, 1920.0);
                b.put(height_at, Kind::U32, 1200.0);
                b.put(0x638, Kind::Bool, 0.0);
            };
            fill();
            let mut s = State { path: PathBuf::new(), unread: None, opts: opts("frame_rate = 60\ngrass_lod = default\n"), output: None, changed: Vec::new(), before_full: Vec::new() };
            opt(&mut s.opts, "draw_scale").env = Some(0.5);
            let said = applying(&mut s, b).unwrap();
            assert!(said.contains("frame_rate = 60 (it had 30)") && said.contains("the picture is 1920x1080"), "{said}");
            let near = |a: f64, b: f64| assert!((a - b).abs() < 1e-5, "{a} {b}");
            near(b.get(rate.0, rate.1), 60.0);
            near(b.get(lod.0, lod.1), 0.5);
            near(b.get(grass.0, grass.1), 0.25);
            near(b.get(small.0, small.1), 1.25);
            // The size the engine does not have became one it has, and the interface has its own picture.
            assert_eq!((b.get(width_at, Kind::U32), b.get(height_at, Kind::U32)), (1920.0, 1080.0));
            assert_eq!([0x638, 0x63C, 0x640].map(|at| b.get(at, if at == 0x638 { Kind::Bool } else { Kind::U32 })), [1.0, 3840.0, 2160.0]);
            // Again: the same comes out of it, and nothing is said.
            fill();
            assert_eq!(applying(&mut s, b), None);
            near(b.get(lod.0, lod.1), 0.5);
            assert_eq!(b.get(height_at, Kind::U32), 1080.0);
            // As large as the interface's picture: it needs none.
            let mut s = State { path: PathBuf::new(), unread: None, opts: opts(""), output: None, changed: Vec::new(), before_full: Vec::new() };
            b.put(width_at, Kind::U32, 3840.0);
            b.put(height_at, Kind::U32, 2160.0);
            assert!(applying(&mut s, b).unwrap().ends_with("the picture is 3840x2160"));
            assert_eq!(b.get(0x638, Kind::Bool), 0.0);
            // Wider than 16:9: the engine has no such size itself, but the player's stays, and the interface has its picture as ever.
            let mut s = State { path: PathBuf::new(), unread: None, opts: opts("resolution = 3440x1440\n"), output: None, changed: Vec::new(), before_full: Vec::new() };
            fill();
            assert!(applying(&mut s, b).unwrap().ends_with("the picture is 3440x1440"));
            assert_eq!((given(&s.opts), s.output), (Some((3440, 1440)), Some((3440, 1440))));
            assert_eq!((b.get(width_at, Kind::U32), b.get(height_at, Kind::U32)), (3440.0, 1440.0));
            assert_eq!([0x638, 0x63C, 0x640].map(|at| b.get(at, if at == 0x638 { Kind::Bool } else { Kind::U32 })), [1.0, 3840.0, 2160.0]);
        }
        assert_eq!([(2560, 1600), (3440, 1440), (1680, 1050), (800, 600)].map(|(w, h)| listed(w, h)), [(2560, 1440), (2560, 1440), (1664, 936), (1280, 720)]);
    }

    #[test]
    fn a_change_goes_into_a_copy_of_what_the_engine_has() {
        let at = |key: &str| match setting(key).target {
            Target::Field { at, kind } => (at, kind),
            _ => unreachable!(),
        };
        let mut bytes = vec![0u8; BLOCK_SIZE];
        let block = Block(bytes.as_mut_ptr());
        // SAFETY: this test's own.
        let get = |key: &str| unsafe { block.get(at(key).0, at(key).1) };
        let put = |key: &str, v| unsafe { block.put(at(key).0, at(key).1, v) };
        put("frame_rate", 30.0);
        put(DISTANCE, 1.0);
        put("small_cull_threshold", 1.0);
        let mut s = State { path: PathBuf::new(), unread: None, opts: opts("frame_rate = 60\n"), output: Some((2560, 1440)), changed: Vec::new(), before_full: Vec::new() };
        // SAFETY: as above.
        let turn = |s: &mut State| unsafe { changing(s, block).0 };
        // (What the engine had by itself is known from its first settings.)
        for o in &mut s.opts {
            // SAFETY: as above.
            o.own = unsafe { block.has(o.def.target) };
        }
        assert_eq!(turn(&mut s), "");
        let pick = |s: &mut State, key: &'static str, text: &str| {
            let o = s.opts.iter_mut().find(|o| o.def.key == key).unwrap();
            o.pick = choice(o.def, text).unwrap();
            s.changed.push(key);
        };
        pick(&mut s, "frame_rate", "default");
        assert_eq!((turn(&mut s).as_str(), get("frame_rate")), ("frame_rate = 120", 120.0));
        // How far things are drawn is three fields, except what the player has set by itself.
        pick(&mut s, "draw_scale", "50%");
        pick(&mut s, "small_cull_threshold", "4");
        turn(&mut s);
        assert_eq!((get(DISTANCE), get("small_cull_threshold"), get("grass_lod")), (0.5, 4.0, 0.0));
        pick(&mut s, "draw_scale", "default");
        pick(&mut s, "small_cull_threshold", "default");
        turn(&mut s);
        assert_eq!((get(DISTANCE), get("small_cull_threshold")), (1.0, 1.0));
        assert!(s.changed.is_empty());
    }

    #[test]
    fn lamp_shadows_turned_on_in_a_run_without_them_wait_for_the_next_start() {
        let (lamps, maps, other) = (LAMPS, "local_shadow_quality", "mirror_quality");
        let at = |key: &str| match setting(key).target {
            Target::Field { at, kind } => (at, kind),
            _ => unreachable!(),
        };
        let mut bytes = vec![0u8; BLOCK_SIZE];
        let block = Block(bytes.as_mut_ptr());
        // SAFETY: this test's own.
        let has = || [lamps, maps, other].map(|key| unsafe { block.get(at(key).0, at(key).1) });
        // The engine makes a block of its own values current: the player's go in.
        let current = |s: &mut State| {
            for (key, own) in [(lamps, 0.0), (maps, 2.0), (other, 1.0)] {
                // SAFETY: as above.
                unsafe { block.put(at(key).0, at(key).1, own) };
            }
            // SAFETY: as above.
            unsafe { applying(s, block) };
            has()
        };
        // The player chooses, and the engine hears of it: what it is told, and whether it is asked for new pictures.
        let choose = |s: &mut State, all: &[(&str, &str)]| {
            for &(key, text) in all {
                let pick = choice(setting(key), text).unwrap();
                let also = along(s, key, pick);
                for (key, pick) in [(key, pick)].into_iter().chain(also.iter().map(|&(of, pick)| (of.key, pick))) {
                    counts(s.opts.iter_mut().find(|o| o.def.key == key).unwrap(), (pick, None), &mut s.changed);
                }
            }
            // SAFETY: as above.
            unsafe { changing(s, block) }
        };
        let begins = |text: &str| {
            let mut s = State { path: PathBuf::new(), unread: None, opts: opts(text), output: None, changed: Vec::new(), before_full: Vec::new() };
            let first = current(&mut s);
            (s, first)
        };
        let nothing = (String::new(), false);

        // Without them: neither they nor the maps that go down with them reach the engine, not with another change either.
        let (mut s, first) = begins("");
        assert_eq!(first, [0.0, 2.0, 1.0]);
        assert!(without_lamps(&s.opts) && waiting(&s.opts).is_empty());
        assert_eq!(choose(&mut s, &[(lamps, "full")]), nothing);
        assert_eq!(waiting(&s.opts), [maps, lamps]);
        assert_eq!([lamps, maps].map(|key| opt(&mut s.opts, key).chosen()), ["full", "low"], "the file has what was chosen");
        assert_eq!(choose(&mut s, &[(other, "ultra")]).0, "mirror_quality = ultra");
        assert_eq!((has(), current(&mut s)), ([0.0, 2.0, 3.0], [0.0, 2.0, 3.0]));
        // What the player wants of the maps meanwhile counts, and stays when low waits again.
        assert_eq!(choose(&mut s, &[(maps, "ultra")]).0, "local_shadow_quality = ultra");
        assert_eq!(waiting(&s.opts), [lamps]);
        assert_eq!(choose(&mut s, &[(maps, "low")]), nothing);
        assert_eq!(current(&mut s), [0.0, 3.0, 3.0]);
        // Off again: nothing waits, and the maps are what they were.
        choose(&mut s, &[(lamps, "default")]);
        assert!(waiting(&s.opts).is_empty());
        assert_eq!((has(), current(&mut s)), ([0.0, 2.0, 3.0], [0.0, 2.0, 3.0]));
        // Low is off as well, and what a file for others says goes the same way, whichever comes first.
        for list in [[(lamps, "full"), (maps, "low")], [(maps, "low"), (lamps, "full")]] {
            let (mut s, _) = begins("rt_local_shadows = low\n");
            for (key, text) in list {
                counts(opt(&mut s.opts, key), (choice(setting(key), text).unwrap(), None), &mut s.changed);
            }
            // SAFETY: as above.
            assert_eq!(unsafe { changing(&mut s, block) }, nothing);
            assert_eq!(current(&mut s), [0.0, 2.0, 1.0]);
        }

        // The next start has them, and takes every change at once.
        let (mut s, first) = begins("rt_local_shadows = full\nlocal_shadow_quality = low\n");
        assert_eq!(first, [1.0, 0.0, 1.0]);
        assert!(!without_lamps(&s.opts));
        assert_eq!(choose(&mut s, &[(lamps, "low")]), ("local_shadow_quality = high, rt_local_shadows = low".into(), true));
        assert_eq!(current(&mut s), [0.0, 2.0, 1.0]);
        assert_eq!(choose(&mut s, &[(lamps, "full")]), ("local_shadow_quality = low, rt_local_shadows = full".into(), true));
        assert_eq!((waiting(&s.opts).len(), current(&mut s)), (0, [1.0, 0.0, 1.0]));
    }

    #[test]
    fn a_menu_has_only_what_does_something() {
        let hidden: Vec<_> = SETTINGS.iter().filter(|d| idle(d)).map(|d| d.key).collect();
        let nothing = ["sync_interval", "scaling_mode"];
        assert!(nothing.iter().all(|key| hidden.contains(key)), "{hidden:?}");
        assert!(["dark_edges", "reflex", "hdr", "upscaler", "ray_reconstruction", "frame_generation"].iter().all(|key| !hidden.contains(key)), "{hidden:?}");
        assert!(choose("no such thing", None).is_err());
    }
}
