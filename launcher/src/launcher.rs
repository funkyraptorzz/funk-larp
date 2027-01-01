//! What the launcher knows and does, without its drawing: the pages and their rows, options.ini, game-dir.txt, the
//! presets, the logs, env.ini, and the start of the game. Mouse first: a click acts on a row directly; the keyboard moves
//! a focus ring over the same rows. (Fidelity-Enhance's launcher, which was ported from bandaid-enhance's, for Hustler.)
//!
//! It starts `bin\FUNK.exe` as START.cmd does. Before that it does what SETUP.cmd does: the program is made from the
//! player's own copy of the game, if there is none yet or if the copy or the builder is another one ([`Job::Make`]). The
//! game's first start takes over what the player has in Fidelity and writes settings.ini and bindings.ini; the launcher
//! asks for that alone ([`Job::Settle`]) before anybody plays, for where a settings.ini is already nothing is taken over
//! any more. And NVIDIA's driver is to have room for the game's shaders before the game begins ([`Job::Heap`]).

use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::{Duration, Instant};

use crate::game;
use crate::gpumem;
use crate::heap;
use crate::ini;
use crate::more;
use crate::presets::{self, PRESETS};
use crate::sys;

/// The folders a player can have elsewhere: each is a line of env.ini, and what it is called in `%LOCALAPPDATA%\Hustler`.
pub const FOLDER_KEYS: [&str; 2] = ["LARP_CACHE_DIR", "LARP_DATA_DIR"];
pub const FOLDER_LABELS: [&str; 2] = ["Cache folder", "Data folder"];
const FOLDER_NAMES: [&str; 2] = ["cache", "data"];

/// The line of env.ini that says from which Fidelity a first start takes the player's things ("none": from none).
pub const FIDELITY: &str = "LARP_FIDELITY_DIR";

/// The game's own folder in the data folder.
pub const TITLE: &str = "7952987A";
/// The game's program in the player's copy.
pub const PROGRAM: &str = "game_scarlett_master.exe";

/// Whether `item` is one of the rows of `launcher_more.rs`.
pub fn more_item(item: Item) -> bool {
    matches!(
        item,
        Item::GameSet(_)
            | Item::Switch(_)
            | Item::SwitchOther
            | Item::OwnedDlc
            | Item::Profile(_)
            | Item::ProfileNew
            | Item::ProfileSave
            | Item::ProfileRename
            | Item::ProfileDelete
            | Item::ProfileKeys
            | Item::ProfilesFolder
            | Item::KeyOption(_)
            | Item::KeysFile
            | Item::Pc(_)
            | Item::Heap
            | Item::FreeVram
            | Item::Need(_)
            | Item::CacheOpen
            | Item::CacheClear
            | Item::AutoBackup
            | Item::BackupNow
            | Item::BackupsFolder
            | Item::Run(_)
            | Item::Mod(_)
            | Item::ModsFolder
            | Item::ModsRefresh
    )
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash)]
pub enum Item {
    /// The folder of the player's copy of the game.
    Program,
    /// What has to lie in bin.
    Runtime,
    /// What the player has in Fidelity is copied, from a folder of their choice.
    TakeOver,
    /// One of `ini::EXTRAS`, by its place there.
    Extra(usize),
    Folder(usize),
    PlayX,
    PlayS,
    SkipIntro,
    Log,
    /// Opens the logs folder.
    Logs,
    /// The logs and settings in one zip for a bug report.
    ZipLogs,
    /// Opens env.ini (made with its comment when missing).
    EnvIni,
    /// Applies the built-in preset `presets::PRESETS[i]`.
    Preset(usize),
    // ---- (`crate::more`) ----
    /// A setting of the game's settings.ini, by its place in `Launcher::game_rows` (`game::ROWS` first).
    GameSet(u16),
    /// A LARP_ switch of env.ini, by its place in `Launcher::switch_rows`.
    Switch(u16),
    /// Another switch added by name (asks NAME=value).
    SwitchOther,
    /// The add-ons the player has: names with commas in env.ini.
    OwnedDlc,
    /// A profile of `profiles\`, by its place in `Launcher::profiles`: applied.
    Profile(u16),
    ProfileNew,
    ProfileSave,
    ProfileRename,
    ProfileDelete,
    ProfileKeys,
    ProfilesFolder,
    /// bindings.ini's option `more::KEY_OPTIONS[i]`.
    KeyOption(u8),
    /// Opens bindings.ini.
    KeysFile,
    /// What the game needs, against this PC: 0 graphics memory, 1 memory, 2 memory and page file.
    Need(u8),
    /// THIS PC's line `i`: 0 card, 1 its memory, 2 memory, 3 processor, 4 disk, 5 Windows, 6 GPU scheduling, 7 the Visual
    /// C++ runtime, 8 Developer Mode.
    Pc(u8),
    /// The room that NVIDIA's driver keeps for the game's shaders: raised, if it is too little.
    Heap,
    /// Windows desktop (`dwm.exe`) dedicated VRAM usage, with a 1-click restart to free leaked VRAM.
    FreeVram,
    /// Builds or rebuilds native PC shaders (`bin\render.pack`) via `bin\shadermaker.exe`.
    BuildShaders,
    /// Everything the engine is known to draw with is compiled now, or no more of it.
    CompileAll,
    CacheOpen,
    CacheClear,
    /// The saves copied before each Play (the launcher's own switch).
    AutoBackup,
    BackupNow,
    BackupsFolder,
    /// The run `i` of `Launcher::runs` (newest first): its kept log opened.
    Run(u16),
    /// A discovered mod in `mods\` or `bin\mods\`, by its index in `Launcher::mods`: toggles `.disabled`.
    Mod(u16),
    /// Opens the `mods\` folder in Explorer (creating it if needed).
    ModsFolder,
    /// Rescans `mods\` and `bin\mods\` for `.dll` / `.asi` mods.
    ModsRefresh,
}

/// The place of the one called `key` in a list of names.
macro_rules! place_of {
    ($list:expr, $name:ident, $key:expr) => {{
        let mut i = 0;
        loop {
            assert!(i < $list.len(), "no such row");
            let (a, b) = ($list[i].$name.as_bytes(), $key.as_bytes());
            let mut same = a.len() == b.len();
            let mut j = 0;
            while same && j < a.len() {
                same = a[j] == b[j];
                j += 1;
            }
            if same {
                break i;
            }
            i += 1;
        }
    }};
}

/// The row of `ini::EXTRAS` named `key`.
const fn x(key: &str) -> Item {
    Item::Extra(place_of!(ini::EXTRAS, key, key))
}

/// The row of the game's setting `key` (`game::ROWS`).
const fn g(key: &str) -> Item {
    Item::GameSet(place_of!(game::ROWS, key, key) as u16)
}

/// The row of bindings.ini's option `name` (`more::KEY_OPTIONS`).
const fn k(name: &str) -> Item {
    Item::KeyOption(place_of!(more::KEY_OPTIONS, name, name) as u8)
}

/// A page: its tab's name, its icon, the line under its title, and its rows in titled sections (PLAY's two play rows
/// are its two buttons). A page of [`MADE`] has its rows made from the files instead.
pub struct Page {
    pub name: &'static str,
    pub icon: Icon,
    pub blurb: &'static str,
    pub groups: &'static [(&'static str, &'static [Item])],
}

impl Page {
    pub fn items(&self) -> impl Iterator<Item = Item> + '_ {
        self.groups.iter().flat_map(|g| g.1.iter().copied())
    }
}

/// The page named `name`.
pub fn page(name: &str) -> usize {
    PAGES.iter().position(|p| p.name == name).unwrap_or(0)
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Icon {
    Play,
    Star,
    Cog,
    Monitor,
    Gauge,
    Sun,
    HalfCircle,
    Folder,
    Gamepad,
    Keyboard,
    Bolt,
    #[allow(dead_code)]
    Chip,
    Picture,
    Sliders,
}

pub const PAGES: [Page; 15] = [
    Page {
        name: "PLAY",
        icon: Icon::Play,
        blurb: "Start the game with the settings of these pages.",
        groups: &[
            ("Start", &[Item::PlayX, Item::PlayS]),
            ("Shaders", &[Item::BuildShaders, Item::CompileAll]),
            ("What the game needs", &[Item::Need(0), Item::Need(1), Item::Need(2)]),
            ("At the start", &[Item::SkipIntro]),
            ("Logs", &[Item::Log, Item::Logs, Item::ZipLogs]),
        ],
    },
    // (its rows: `Launcher::page_groups`)
    Page { name: "PRESETS", icon: Icon::Star, blurb: "One click for the quality settings. Resolution, HDR, controls and folders stay as they are.", groups: &[] },
    Page {
        name: "DISPLAY",
        icon: Icon::Monitor,
        blurb: "The window, HDR, the picture and the HUD.",
        groups: &[
            ("Output", &[g("resolution"), g("display_mode"), g("frame_rate"), x("no_tearing"), x("stretch")]),
            ("HDR", &[g("hdr"), g("hdr_interface_white"), g("hdr_brightest")]),
            (
                "Picture",
                &[
                    g("exposure"),
                    g("gamma"),
                    g("vignette"),
                    g("aim_vignette"),
                    g("dark_edges"),
                    g("depth_of_field"),
                    g("motion_blur"),
                    g("motion_blur_scale"),
                ],
            ),
            ("HUD", &[g("hud_placement"), g("hud_scale"), x("virtual_hud")]),
            ("Performance panel", &[g("perf_overlay"), g("panel_scale"), g("panel_corner")]),
        ],
    },
    Page {
        name: "UPSCALING",
        icon: Icon::Picture,
        blurb: "DLSS, frame generation and Reflex.",
        groups: &[
            ("Upscaler", &[g("upscaler"), g("upscaler_mode"), g("dlss_preset"), g("neural_rendering"), g("neural_rendering_scale"), g("upscaler_sharpening"), g("texture_sharpness")]),
            ("Frame generation", &[g("frame_generation"), g("frame_generator"), g("mfg_unlocker")]),
            ("Latency", &[g("reflex"), g("frame_warp"), g("frame_warp_reach")]),
        ],
    },
    Page {
        name: "RAY TRACING",
        icon: Icon::Sun,
        blurb: "Ray Reconstruction, global illumination, reflections and ray-traced shadows.",
        groups: &[
            ("Ray Reconstruction", &[g("ray_reconstruction"), x("rr_raw_reflections")]),
            ("Light and reflections", &[g("global_illumination_quality"), g("reflection_quality"), g("bvh_quality"), g("ambient_lighting_quality"), g("lighting_quality"), g("mirror_quality")]),
            ("Ray-traced shadows", &[g("rt_directional_shadows"), g("rt_local_shadows"), g("rt_dynamic_shadows"), g("rt_lod_light_shadows")]),
            ("Ray Reconstruction tests", &[x("rr_prev_depth"), x("rr_guide_jitter"), x("rr_specular"), x("rr_toksvig"), x("rr_responsivity")]),
        ],
    },
    // (and the settings changed in F10 that have no row: `Launcher::page_groups`)
    Page {
        name: "GRAPHICS",
        icon: Icon::HalfCircle,
        blurb: "The game's own graphics settings, the same as in its F10 menu.",
        groups: &[
            ("Shadow maps", &[g("directional_shadow_quality"), g("local_shadow_quality"), g("directional_screen_space_shadow_quality"), g("shadow_soft_shadows"), g("shadow_grass_shadows")]),
            ("World", &[g("tree_quality"), g("object_detail_distance"), g("texture_distance_all"), g("texture_streaming_quality"), g("vehicle_hd_count"), g("tessellation")]),
            ("Effects", &[g("volumetrics_raymarch_quality"), g("volumetrics_lighting_quality"), g("particle_quality"), g("particle_lighting_quality"), g("subsurface_scatter_quality"), g("hair_simulation_quality")]),
            ("Water", &[g("water_lighting_quality"), g("water_simulation_quality"), g("water_tessellation_quality")]),
        ],
    },
    Page {
        name: "PERFORMANCE",
        icon: Icon::Bolt,
        blurb: "Memory, how much there is in the world, the processor, and what is compiled for the card.",
        groups: &[
            ("Memory", &[x("stream_budget"), g("texture_detail")]),
            ("World", &[g("draw_scale"), g("crowd_density"), g("traffic_density")]),
            ("Processor", &[x("priority"), x("recording_threads"), x("storage_workers"), g("async_compute")]),
            ("Compiled programs", &[Item::CacheOpen, Item::CacheClear]),
        ],
    },
    Page {
        name: "ENHANCEMENTS",
        icon: Icon::Star,
        blurb: "Visual filters, summer tint & haze fixes, smooth steering, and DualSense gyro aim.",
        groups: &[
            (
                "Picture & Filters",
                &[
                    g("no_yellow_tint"),
                    g("heat_haze"),
                    g("color_filter"),
                    g("color_filter_strength"),
                    g("nofilter_vignette"),
                    g("nofilter_color"),
                    g("nofilter_grain"),
                    g("nofilter_lens"),
                    g("no_letterbox"),
                    g("night_lights"),
                ],
            ),
            ("Driving & Camera", &[g("smooth_steering"), g("gyro_aim"), g("gyro_sensitivity")]),
        ],
    },
    Page {
        name: "MOUSE AND KEYBOARD",
        icon: Icon::Keyboard,
        blurb: "Aiming, driving and flying. The keys themselves are set in the game: F10, Controls.",
        groups: &[
            ("Input", &[k("Enabled"), k("Prompts")]),
            ("Mouse", &[k("AimSensitivity"), k("AimFactor"), k("InvertY"), k("WheelReversed"), k("NativeAim"), k("MapMouse"), k("ClickPunches")]),
            ("Vehicles", &[k("KeyboardDriving"), k("VehicleAutoCenter"), k("MouseFlies")]),
            ("Keys", &[Item::KeysFile]),
        ],
    },
    Page {
        name: "CONTROLLER",
        icon: Icon::Gamepad,
        blurb: "A DualSense's triggers, haptics, speaker, light bar and touchpad.",
        groups: &[
            ("Triggers", &[g("ds_triggers"), g("ds_trigger_strength")]),
            ("Haptics and sound", &[g("ds_haptics"), g("haptics_gain"), g("ds_speaker")]),
            ("Light bar and touchpad", &[g("ds_lightbar"), g("ds_touchpad"), g("pad_view_first_person")]),
        ],
    },
    Page {
        name: "GAME",
        icon: Icon::Folder,
        blurb: "The game's files, what it starts with, and the folders.",
        groups: &[
            ("Program", &[Item::Program, Item::Runtime, Item::TakeOver]),
            ("Game", &[x("movies"), g("first_person"), g("fov_first_on_foot"), g("fov_first_vehicle"), x("trainer"), Item::OwnedDlc, g("language")]),
            ("Folders", &[Item::Folder(0), Item::Folder(1)]),
        ],
    },
    // (its installed mods list: `Launcher::page_groups`)
    Page {
        name: "MODS",
        icon: Icon::Folder,
        blurb: "Native .dll and .asi mods loaded from the mods folder before the game starts.",
        groups: &[("Mod loader", &[x("mods"), Item::ModsFolder, Item::ModsRefresh])],
    },
    // (its first sections, the switches in env.ini and others for playing: `Launcher::page_groups`)
    Page {
        name: "ADVANCED",
        icon: Icon::Sliders,
        blurb: "Any other LARP_ switch, what the log says, and the saves.",
        groups: &[
            ("Add", &[Item::SwitchOther, Item::EnvIni]),
            ("Saves", &[Item::AutoBackup, Item::BackupNow, Item::BackupsFolder]),
            ("When something goes wrong", &[x("log_level"), x("gpu_debug"), x("shader_replace")]),
        ],
    },
    Page { name: "THIS PC", icon: Icon::Cog, blurb: "The card, memory, processor, disk and Windows.", groups: &[] },
    // Not in the left panel (app.rs `NAV`): the runs' logs are in launcher-data.
    Page { name: "RUNS", icon: Icon::Gauge, blurb: "The last starts from here: when, how long, how they ended, their logs.", groups: &[] },
];

/// The line under the name of an option of options.ini, and of a folder. (The whole help is the tooltip. The other rows
/// have their own line: `game::ROWS`, `more::KEY_OPTIONS`.)
const BRIEFS: &[(&str, &str)] = &[
    ("no_tearing", "Never shows parts of two frames at once."),
    ("stretch", "Fills the window by changing the shape."),
    ("virtual_hud", "HUD placement and scale count for all of it, not the radar alone."),
    ("rr_raw_reflections", "Ray Reconstruction gets reflections as they were traced."),
    ("rr_prev_depth", "Checks last frame's depth on surfaces that move with the camera."),
    ("rr_guide_jitter", "How its inputs follow the camera's jitter."),
    ("rr_specular", "The formula for how reflective a surface is."),
    ("rr_toksvig", "Rougher where a surface's normals vary."),
    ("rr_responsivity", "Marks pixels that should follow the current frame."),
    ("stream_budget", "For textures and shapes from the disk. Default fits the card."),
    ("recording_threads", "Threads for the game's graphics work. Async compute needs 5."),
    ("storage_workers", "Threads that read and unpack textures and the rest of the world."),
    ("priority", "The priority Windows gives the game."),
    ("movies", "Which of the game's movies are skipped."),
    ("mods", "Loads what is in the mods folders."),
    ("trainer", "The Z-ROX trainer's menu with a pad."),
    ("log_level", "What logs\\play.log says."),
    ("gpu_debug", "The log names the card's last work when it is lost. Costs speed."),
    ("shader_replace", "Shadows, water and Ray Reconstruction's inputs, translated here."),
    ("LARP_CACHE_DIR", "Compiled programs and unpacked textures. Can be made again."),
    ("LARP_DATA_DIR", "Saves and settings."),
];

/// The line under option `key`'s name.
pub fn brief(key: &str) -> Option<&'static str> {
    BRIEFS.iter().find(|b| b.0 == key).map(|b| b.1)
}

/// The pages with no Reset page: their rows are buttons, or made from the files.
pub const MADE: [&str; 5] = ["PRESETS", "MODS", "ADVANCED", "THIS PC", "RUNS"];

/// What the launcher asks the user to type (the window's prompt), and what for.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Ask {
    ProfileNew,
    ProfileRename,
    Switch,
    OwnedDlc,
    /// Yes or no, with nothing to type: whether the driver's room for shaders is to be raised.
    ShaderHeap,
    /// Startup modal summarizing actionable "This PC" warnings with 1-click fix.
    PcWarnings,
}

/// The keys shown as a stepped slider: ordered values a drag along a track suits.
const SLIDERS: [&str; 11] = [
    "exposure", "upscaler_sharpening", "hdr_interface_white", "hdr_brightest", "haptics_gain", "hud_scale", "stream_budget", "draw_scale", "crowd_density",
    "traffic_density", "panel_scale",
];

/// The colour of a line of help or a note: a problem, a change for the next start, a state that holds now, plain.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Tone {
    Fixed,
    Later,
    Now,
    Dim,
}

/// How a row of choices is shown.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Style {
    /// Off and on: a switch; `on` is the place of the value that is on.
    Switch { on: usize },
    /// A few short values side by side.
    Segments,
    /// Ordered values along a track.
    Slider,
    /// The frame rate: Default, Uncapped, or any number typed in.
    Rate,
    /// A button with the value that opens the list.
    Dropdown,
}

/// What a row's right side holds.
#[derive(Clone, Debug)]
#[allow(dead_code)]
pub enum Control {
    Choice { key: &'static str, values: Vec<(String, String)>, at: usize, default_at: Option<usize>, style: Style },
    /// The launcher's own switch (skip intro).
    Toggle(bool),
    /// A button with this text.
    Action(&'static str),
    /// The value alone.
    Info,
    /// A folder: its own, or the usual one (`word`).
    Folder { i: usize, word: bool, shown: String },
}

/// One row as shown.
pub struct Row {
    #[allow(dead_code)]
    pub item: Item,
    pub label: String,
    pub value: String,
    pub control: Control,
    /// The longer help (options.ini's comment), for the tooltip.
    pub about: String,
    /// A short line of what the row does now.
    pub effect: String,
    pub tone: Tone,
    /// The value is a problem (it cannot be, or a file is missing).
    pub fixed: bool,
    pub is_default: bool,
}

/// The lines below the build's name in the panel's foot: whose work this stands on. (The second is Fidelity's launcher's own.)
pub const CREDITS: [&str; 2] = ["Hustler: CoinTosser, CoinToss", "Credits: larp-more-better"];

/// A string field of a small JSON file (`"key": "value"`), without a JSON reader.
fn json_field(text: &str, key: &str) -> Option<String> {
    let at = text.find(&format!("\"{key}\""))? + key.len() + 2;
    let rest = &text[at..];
    let rest = &rest[rest.find(':')? + 1..];
    let start = rest.find('"')? + 1;
    let end = rest[start..].find('"')? + start;
    Some(rest[start..end].to_owned()).filter(|v| !v.trim().is_empty())
}

pub struct Paths {
    pub root: PathBuf,
    pub ini: PathBuf,
    pub game_file: PathBuf,
    pub bin: PathBuf,
    /// The game's PC program, which is made from the player's own copy.
    pub exe: PathBuf,
    /// Ours, which that program loads.
    pub library: PathBuf,
    /// What makes the program.
    pub builder: PathBuf,
    /// Standalone shader pack builder (`bin\shadermaker.exe`).
    pub shadermaker: PathBuf,
    pub log: PathBuf,
    pub compile_log: PathBuf,
    pub env: PathBuf,
}

impl Paths {
    /// `root` given (`--root`); else the first folder from the launcher's own upwards that holds bin\hustler_game.dll or
    /// START.cmd (a source tree has the launcher deep in its target folder); else the folder it is started in. Nothing
    /// depends on the launcher's own file name.
    pub fn find(root: Option<PathBuf>) -> Self {
        let own = std::env::current_exe().ok();
        let ours = |d: &&Path| d.join("bin").join("hustler_game.dll").is_file() || d.join("START.cmd").is_file();
        let root = root
            .or_else(|| own.as_deref().and_then(|e| e.ancestors().skip(1).find(ours)).map(Path::to_owned))
            .or_else(|| std::env::current_dir().ok())
            .unwrap_or_else(|| PathBuf::from("."));
        let root = std::path::absolute(&root).unwrap_or(root);
        let bin = root.join("bin");
        Self {
            ini: root.join("options.ini"),
            game_file: root.join("game-dir.txt"),
            exe: bin.join("FUNK.exe"),
            library: bin.join("hustler_game.dll"),
            builder: bin.join("hustler_builder.exe"),
            shadermaker: bin.join("shadermaker.exe"),
            log: root.join("logs").join("play.log"),
            compile_log: root.join("logs").join("compile.log"),
            env: root.join("env.ini"),
            bin,
            root,
        }
    }
}

/// `game-dir.txt`'s first line: the folder of the player's copy of the game. (Fidelity's launcher wrote the program in it
/// there, with a mark at the file's beginning, neither of which START.cmd can read.)
pub fn read_game(file: &Path) -> Option<String> {
    let bytes = std::fs::read(file).ok()?;
    let bytes = bytes.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(&bytes);
    let text = std::str::from_utf8(bytes).map_or_else(|_| sys::from_console(bytes), str::to_owned);
    let line = text.lines().next()?.trim().trim_matches('"').to_owned();
    let folder = match Path::new(&line).extension() {
        Some(kind) if kind.eq_ignore_ascii_case("exe") => Path::new(&line).parent()?.display().to_string(),
        _ => line,
    };
    (!folder.is_empty()).then_some(folder)
}

/// The folder with the game's program that `named` stands for, or why there is none.
pub fn resolve_game(named: &str) -> Result<PathBuf, String> {
    let folder = PathBuf::from(named);
    if folder.join(PROGRAM).is_file() {
        return Ok(folder);
    }
    Err(if folder.is_dir() { format!("there is no {PROGRAM} in the game's folder: choose it again (GAME)") } else { "the game's folder is not there: choose it again (GAME)".into() })
}

/// What some copies of the game do not have: it ends a few seconds after its title then. (As Fidelity's documents say.)
pub const OFTEN_MISSING: &str = r"data\ttdb\graphics\ttdb_graphics.ttpf";

/// The copy of the game in this folder is not a whole one, as far as one file tells.
fn is_incomplete(game: &Path) -> bool {
    !game.join(OFTEN_MISSING).is_file()
}

/// The folders beside this one and around it.
fn nearby(root: &Path) -> impl Iterator<Item = PathBuf> + '_ {
    let folders = root.ancestors().skip(1).take(2).flat_map(|d| std::fs::read_dir(d).into_iter().flatten().flatten().take(400)).map(|e| e.path());
    folders.filter(move |d| d != root)
}

/// A copy of the game that another version of this, or Fidelity, beside this folder or around it knows of.
fn game_nearby(root: &Path) -> Option<PathBuf> {
    nearby(root).find_map(|d| resolve_game(&read_game(&d.join("game-dir.txt"))?).ok())
}

/// NVIDIA's library for Ray Reconstruction. Hustler has no use for it; who plays Fidelity with it has it there, in the same place.
const RECONSTRUCTION: &str = "nvngx_dlssd.dll";

fn reconstruction_nearby(root: &Path) -> Option<PathBuf> {
    nearby(root).map(|d| d.join("bin").join("dlss").join(RECONSTRUCTION)).find(|file| file.is_file())
}

pub fn file_name(p: &Path) -> String {
    p.file_name().map_or_else(|| p.display().to_string(), |n| n.to_string_lossy().into_owned())
}

/// A path cut from the left to `max` characters.
pub fn short(path: &str, max: usize) -> String {
    let n = path.chars().count();
    if n <= max { path.to_owned() } else { format!("\u{2026}{}", path.chars().skip(n - max + 1).collect::<String>()) }
}

pub fn capital(text: &str) -> String {
    // (A path stays as it is.)
    if text.split(' ').next().is_some_and(|word| word.contains('\\')) {
        return text.to_owned();
    }
    let mut c = text.chars();
    c.next().map_or_else(String::new, |f| f.to_uppercase().chain(c).collect())
}

/// What the game's programs do for the launcher when nobody plays.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Job {
    /// Shaders (`bin\render.pack`) are built from the player's copy via `bin\shadermaker.exe`.
    Shaders,
    /// The game's PC program is made from the player's copy.
    Make,
    /// What a first start takes over and writes down is done, and no more.
    Settle,
    /// The player, and then Windows, are asked whether NVIDIA's driver may keep more room for the game's shaders. (No program of the game's.)
    Heap,
    /// Everything the engine is known to draw with is compiled for this card.
    Compile,
}

/// The room for the game's shaders in NVIDIA's driver, as far as it is known.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Heap {
    /// It is being looked at; or there is no card of NVIDIA's.
    Unknown,
    Room(heap::Room),
    /// The driver does not say, and why.
    Unsaid(String),
}

/// Dedicated VRAM held by Windows' desktop (`dwm.exe`), as far as it is known.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DwmVram {
    /// Being read, or not yet read.
    Unknown,
    /// Dedicated VRAM in MB.
    Mb(u64),
    /// Could not be read, and why.
    Unsaid(String),
}

/// What is to happen as soon as nothing stands before it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Then {
    Play { series_s: bool },
    Compile,
    TakeOver(PathBuf),
}

/// What ended.
#[derive(Clone, Copy, Debug)]
pub enum Ended {
    Game,
    Job(Job),
}

/// A native `.dll` or `.asi` mod discovered in `mods\` or `bin\mods\`.
#[derive(Clone, Debug)]
pub struct ModEntry {
    pub name: String,
    pub path: PathBuf,
    pub enabled: bool,
    pub in_bin: bool,
}

pub struct Launcher {
    pub paths: Paths,
    pub ini: ini::Ini,
    pub skip_intro: bool,
    /// Each folder's own place while the usual one is in use, so it can be set back.
    pub folders: [Option<String>; 2],
    /// A line for the foot, its colour, and when it was made.
    pub note: Option<(String, Tone, Instant)>,
    /// The game started from here is running.
    pub game_running: bool,
    /// Somebody plays, wherever the game was started (at the last look).
    pub playing: bool,
    /// What is done for the game now, and its process.
    pub job: Option<(Job, u32)>,
    then: Option<Then>,
    /// How far [`Job::Compile`] is, and when that was read.
    progress: Option<(Instant, String)>,
    /// Current first-start / runtime milestone read from `logs\play.log`, and when it was read.
    play_stage: Option<(Instant, &'static str)>,
    /// Why the game's program could not be made, or not be set up, the last time.
    pub trouble: Option<String>,
    /// When it was last looked whether somebody plays.
    looked: Instant,
    /// What bin\FUNK.exe is and was made from, as its files' marks (`launcher-data\state.ini`).
    pub made_from: Option<String>,
    /// Out of the way while the things of a Fidelity of the player's choice are taken over.
    before: Option<Before>,
    /// The first start's part was done since the launcher is open: what it asks the player it asks once.
    asked: bool,
    /// The library (its mark) can do a first start alone.
    settles: Option<(String, bool)>,
    /// NVIDIA's shader heap, what a thread finds out about it, and whether it was seen to since the launcher is open.
    pub heap: Heap,
    heap_tx: Sender<Heap>,
    heap_rx: Receiver<Heap>,
    /// Why it could not be raised the last time.
    pub(crate) heap_why: Option<String>,
    pub(crate) heap_seen: bool,
    /// A start has waited for what the driver says.
    heap_waited: bool,
    /// Dedicated VRAM held by `dwm.exe`, read in a background thread.
    pub dwm_vram: DwmVram,
    dwm_tx: Sender<DwmVram>,
    dwm_rx: Receiver<DwmVram>,
    /// Whether `dwm.exe` is currently being restarted to free stuck VRAM.
    pub free_vram_busy: bool,
    free_vram_tx: Sender<Result<gpumem::Freed, String>>,
    free_vram_rx: Receiver<Result<gpumem::Freed, String>>,
    /// The launcher's window, for Windows' own questions (nought: none).
    pub window: isize,
    /// Nothing is written or started (the `--shot` pictures).
    pub read_only: bool,
    /// Nothing is started, opened or picked (the pictures, and the click test, which writes into a copy).
    pub no_spawn: bool,
    /// The test modes: what would have been started or opened (command lines, `open <path>`), in order; the
    /// folder or program a picker would have answered (taken once).
    pub spawned: Vec<String>,
    pub test_pick: Option<PathBuf>,
    /// Asks of the window: minimise (the game started), come back (it ended).
    pub minimise: bool,
    pub restore: bool,
    ended_tx: Sender<(Ended, u32)>,
    ended_rx: Receiver<(Ended, u32)>,
    /// Wakes the window when something ends.
    pub waker: Option<std::sync::Arc<dyn Fn() + Send + Sync>>,
    /// The console the last preset or profile plays as (a Series S), kept in `launcher-data\state.ini`.
    pub series_s: bool,
    // ---- (`crate::more`) ----
    pub game_rows: Vec<more::GameRow>,
    /// What the settings of `game::WITH_FULL` were when ray-traced shadows went to Full here.
    pub before_full: Vec<(&'static str, String)>,
    pub switch_rows: Vec<more::SwitchRow>,
    pub env_now: Vec<(String, String)>,
    pub profiles: Vec<String>,
    /// The profile applied or saved last (`launcher-data\state.ini`).
    pub profile: Option<String>,
    pub include_keys: bool,
    pub auto_backup: bool,
    pub pc: Option<more::Pc>,
    pub runs: Vec<more::Run>,
    pub mods: Vec<ModEntry>,
    /// When the game started from here began (seconds since 1970), for its run.
    pub run_start: Option<u64>,
    /// A prompt the window is to show.
    pub ask: Option<Ask>,
    /// A button that asks for a second click (delete, clear), and when it was clicked.
    pub confirm: Option<(Item, Instant)>,
}

/// What said that the player had been asked about a Fidelity already (`fidelity.txt`), and env.ini's line that names one.
struct Before {
    told: Option<(PathBuf, Vec<u8>)>,
    named: Option<String>,
}

/// How far compiling is, by the log's last word on it: "1200 of 5678, 43 %".
fn how_far(log: &str) -> Option<String> {
    let said = log.lines().rev().find_map(|line| Some(line.split_once("compiling before play: ")?.1))?;
    let (made, rest) = said.split_once(" compiled in ")?;
    let (part, _) = rest.split_once(" minutes, ")?.1.split_once(" % ")?;
    Some(format!("{made}, {} %", part.trim()))
}

/// How far `shadermaker.exe` is, by its last progress line (e.g. "1234 of 25905 programs (5%)").
pub(crate) fn shader_how_far(log: &str) -> Option<String> {
    for raw in log.split(['\r', '\n']).rev() {
        let line = raw.trim();
        if line.is_empty() {
            continue;
        }
        if let Some(of_pos) = line.find(" of ") {
            if line[of_pos..].contains("programs") && line[of_pos..].contains('%') {
                let start = line[..of_pos]
                    .rfind(|c: char| !c.is_ascii_digit())
                    .map_or(0, |i| i + 1);
                let end = line[of_pos..]
                    .find(')')
                    .map_or(line.len(), |i| of_pos + i + 1);
                let slice = line[start..end].trim();
                if !slice.is_empty() {
                    return Some(slice.to_owned());
                }
            }
        }
    }
    None
}

/// Human-readable file size ("1.42 GB", "842.5 MB", "64 KB").
pub(crate) fn format_size(bytes: u64) -> String {
    if bytes >= 1 << 30 {
        format!("{:.2} GB", bytes as f64 / (1u64 << 30) as f64)
    } else if bytes >= 1 << 20 {
        format!("{:.1} MB", bytes as f64 / (1u64 << 20) as f64)
    } else {
        format!("{} KB", bytes.div_ceil(1024))
    }
}

/// Live startup / runtime milestone parsed from the tail of `logs\play.log`.
pub(crate) fn play_stage_from_log(log: &str) -> &'static str {
    if log.contains("Ray Reconstruction: made for") || log.contains("DLSS: 1 pictures made") {
        return "Running \u{00b7} DLSS / Ray Reconstruction active";
    }
    for line in log.lines().rev() {
        if line.contains("the picture waits for pipelines") {
            return "Compiling GPU pipelines (not stuck \u{2014} first launch takes ~3-5 min once)";
        }
        if line.contains("texture detail fix:") {
            return "First launch: shaders patched \u{2014} finishing pipeline compile (not stuck, happens once)";
        }
    }
    "Starting FUNK 3\u{2026} (first launch compiles pipelines once, ~3-5 min)"
}

/// What a first start says it copied from Fidelity: from where, and what.
fn taken_over(log: &str) -> Option<(String, String)> {
    let said = log.lines().find_map(|line| Some(line.split_once("Fidelity kept the player's things in ")?.1))?;
    let (from, what) = said.split_once("; copied from there: ")?;
    let names = [("saves", "saves"), ("storage", ""), ("settings.ini", "settings"), ("menu_style.ini", ""), ("controls.ini", "keys")];
    let has = |file: &str| what.split(", ").any(|part| part.trim().starts_with(file));
    let what: Vec<_> = names.iter().filter(|(file, name)| !name.is_empty() && has(file)).map(|(_, name)| *name).collect();
    Some((from.to_owned(), what.join(", ")))
}

impl Launcher {
    /// What the package says of itself (`version.json` at the top): its name, and the processors it is for. Read once.
    fn package(&self) -> &'static (Option<String>, Option<String>) {
        static ABOUT: std::sync::OnceLock<(Option<String>, Option<String>)> = std::sync::OnceLock::new();
        ABOUT.get_or_init(|| {
            let json = std::fs::read_to_string(self.paths.root.join("version.json")).unwrap_or_default();
            (json_field(&json, "name"), json_field(&json, "cpu"))
        })
    }

    /// Which build this folder holds, for the left panel's foot.
    pub fn release_name(&self) -> &str {
        self.package().0.as_deref().unwrap_or("FUNK 3")
    }

    /// Where the files of this version itself come from, if one is missing.
    fn made_by(&self) -> &'static str {
        if self.package().0.is_some() { "unpack the download again" } else { "BUILD.cmd makes it" }
    }

    /// The processors this version is for, if the package says so (`avx2`, `avx512`).
    pub(crate) fn made_for(&self) -> Option<&str> {
        self.package().1.as_deref()
    }

    pub fn new(root: Option<PathBuf>, read_only: bool) -> Self {
        let paths = Paths::find(root);
        let ini = ini::Ini::load(&paths.ini);
        let (ended_tx, ended_rx) = channel();
        let (heap_tx, heap_rx) = channel();
        let (dwm_tx, dwm_rx) = channel();
        let (free_vram_tx, free_vram_rx) = channel();
        let mut l = Self {
            series_s: false,
            paths,
            ini,
            skip_intro: true,
            folders: [None, None],
            note: None,
            game_running: false,
            playing: false,
            job: None,
            then: None,
            progress: None,
            play_stage: None,
            trouble: None,
            looked: Instant::now(),
            made_from: None,
            before: None,
            asked: false,
            settles: None,
            heap: Heap::Unknown,
            heap_tx,
            heap_rx,
            heap_why: None,
            heap_seen: false,
            heap_waited: false,
            dwm_vram: DwmVram::Unknown,
            dwm_tx,
            dwm_rx,
            free_vram_busy: false,
            free_vram_tx,
            free_vram_rx,
            window: 0,
            read_only,
            no_spawn: read_only,
            spawned: Vec::new(),
            test_pick: None,
            minimise: false,
            restore: false,
            ended_tx,
            ended_rx,
            waker: None,
            game_rows: Vec::new(),
            before_full: Vec::new(),
            switch_rows: Vec::new(),
            env_now: Vec::new(),
            profiles: Vec::new(),
            profile: None,
            include_keys: false,
            auto_backup: true,
            pc: None,
            runs: Vec::new(),
            mods: Vec::new(),
            run_start: None,
            ask: None,
            confirm: None,
        };
        l.more_load();
        l
    }

    /// The Play item for the console of the preset in use.
    pub fn play_item(&self) -> Item {
        if self.series_s { Item::PlayS } else { Item::PlayX }
    }

    /// The page to open at: PLAY, or GAME while one of the program's files or the game is still missing.
    pub fn first_page(&self) -> usize {
        if self.missing().is_some() || self.game().is_err() { page("GAME") } else { 0 }
    }

    /// The files again (they may have been changed by hand).
    pub fn reload(&mut self) {
        self.ini = ini::Ini::load(&self.paths.ini);
        self.more_reload();
    }

    pub fn set_note(&mut self, text: impl Into<String>, tone: Tone) {
        self.note = Some((text.into(), tone, Instant::now()));
    }

    /// Refused in the picture mode.
    pub(crate) fn writable(&mut self) -> bool {
        if self.read_only {
            self.set_note("Picture mode: nothing is written or started.", Tone::Dim);
        }
        !self.read_only
    }

    /// Refused in the test modes: pickers, Explorer, editors, programs.
    pub(crate) fn may_spawn(&mut self) -> bool {
        if self.no_spawn {
            self.set_note("Test mode: nothing is opened or started.", Tone::Dim);
        }
        !self.no_spawn
    }

    /// Opens a file or folder in its program, unless in a test mode.
    pub(crate) fn open(&mut self, p: &Path) -> bool {
        if !self.may_spawn() {
            self.spawned.push(format!("open {}", p.display()));
            return true;
        }
        sys::open(p)
    }

    /// Opens a web URL in the default browser, unless in a test mode.
    pub fn open_url(&mut self, url: &str) -> bool {
        if !self.may_spawn() {
            self.spawned.push(format!("url {url}"));
            return true;
        }
        sys::open_url(url)
    }

    // ---- what there is to start -----------------------------------------------------------------------------------

    /// The game's own folder of the player's: saves, settings.ini, storage.
    pub(crate) fn title_dir(&self) -> Option<PathBuf> {
        Some(self.folder_path(1)?.join(TITLE))
    }

    /// The game's settings.ini (the F10 menu's file).
    pub(crate) fn settings_ini(&self) -> Option<PathBuf> {
        Some(self.title_dir()?.join("settings.ini"))
    }

    /// A file that the game has open for as long as somebody plays with that folder.
    fn playing_file(&self) -> Option<PathBuf> {
        Some(self.title_dir()?.join("playing"))
    }

    /// What is done for the game now, if anything is.
    pub fn doing(&self) -> Option<String> {
        Some(match self.job?.0 {
            Job::Shaders => format!(
                "Building native shaders{}",
                self.progress.as_ref().map_or(String::new(), |(_, far)| format!(": {far}"))
            ),
            Job::Make => "The game's PC program is made from your copy of the game".into(),
            Job::Settle => "Your saves, settings and keys are looked for; a window may ask about them".into(),
            Job::Heap => "NVIDIA's shader heap: waiting for your answer".into(),
            Job::Compile => format!("Everything is compiled{}", self.progress.as_ref().map_or(String::new(), |(_, far)| format!(": {far}"))),
        })
    }

    /// Whether somebody plays, wherever they started the game. Then it writes its settings itself.
    pub(crate) fn somebody_plays(&mut self) -> bool {
        // (A first start's part has that file, too, for as long as it takes.)
        let settles = matches!(self.job, Some((Job::Settle, _)));
        self.playing = self.game_running || !settles && self.playing_file().is_some_and(|file| more::is_held(&file));
        self.playing
    }

    /// The folder of the player's copy of the game, or why there is none.
    pub(crate) fn game(&self) -> Result<PathBuf, String> {
        resolve_game(&read_game(&self.paths.game_file).ok_or("no game chosen (GAME page)")?)
    }

    /// The file with the finished programs. The list of what is made of them ahead of play lies beside it.
    fn pack(&self) -> PathBuf {
        self.env_value("LARP_PC_RENDER_PACK").map_or_else(|| self.paths.bin.join("render.pack"), |named| self.under_root(named))
    }

    /// What is not in bin and has to be, as a sentence.
    pub(crate) fn missing(&self) -> Option<String> {
        if !self.paths.library.is_file() {
            return Some(format!("bin\\hustler_game.dll is missing: {}", self.made_by()));
        }
        // (Hustler's release was put over these files, instead of these over it.)
        if self.settles.as_ref().is_some_and(|(_, ours)| !ours) {
            return Some(format!("bin\\hustler_game.dll is not this version's: {}", self.made_by()));
        }
        let pack = self.pack();
        let core = self.paths.bin.join("D3D12").join("D3D12Core.dll");
        if !pack.is_file() && !self.paths.shadermaker.is_file() {
            return Some("bin\\render.pack is missing: run SETUP.cmd or place bin\\shadermaker.exe in bin".into());
        }
        if !core.is_file() {
            return Some(if self.paths.shadermaker.is_file() {
                "bin\\D3D12\\D3D12Core.dll is missing: run SETUP.cmd or bin\\shadermaker.exe".into()
            } else {
                "bin\\D3D12\\D3D12Core.dll is missing: run SETUP.cmd (README.md)".into()
            });
        }
        None
    }

    /// ... and what only some settings need: the file, and what it is for.
    fn wanting(&self) -> Option<(&'static str, &'static str)> {
        let bin = &self.paths.bin;
        let on = |key: &str| self.game_rows.iter().any(|r| r.key == key && r.now() != "off");
        let there = |named: &str, folder: &str, file: &str| self.env_value(named).map_or_else(|| bin.join(folder), |named| self.under_root(named)).join(file).is_file();
        if on("upscaler") && !there("LARP_DLSS_PATH", "dlss", "nvngx_dlss.dll") {
            return Some(("bin\\dlss\\nvngx_dlss.dll", "DLSS"));
        }
        if on("ray_reconstruction") && !there("LARP_DLSS_PATH", "dlss", "nvngx_dlssd.dll") {
            return Some(("bin\\dlss\\nvngx_dlssd.dll", "Ray Reconstruction"));
        }
        let intel = self.game_rows.iter().any(|r| r.key == "frame_generator" && r.now() == "xess");
        if on("frame_generation") && intel {
            for (file, whole) in [("libxess_fg.dll", "bin\\xess\\libxess_fg.dll"), ("libxell.dll", "bin\\xess\\libxell.dll")] {
                if !there("LARP_XESS_PATH", "xess", file) {
                    return Some((whole, "XeSS frame generation"));
                }
            }
        } else if on("frame_generation") && !there("LARP_STREAMLINE_DIR", "streamline", "sl.interposer.dll") {
            return Some(("bin\\streamline\\sl.interposer.dll", "frame generation"));
        }
        None
    }

    /// Why this PC cannot run this version.
    pub(crate) fn processor(&self) -> Option<&'static str> {
        let pc = self.pc.as_ref()?;
        if !pc.avx2 {
            return Some("the processor does not have AVX2, which the game's code is made of");
        }
        (self.made_for() == Some("avx512") && !pc.avx512).then_some("this version is for processors with AVX-512: take the one for AVX2")
    }

    /// Why the game cannot start as things stand, or the folder of the game it starts with.
    pub fn ready(&self) -> Result<PathBuf, String> {
        if let Some(why) = self.missing() {
            return Err(why);
        }
        if self.pc.as_ref().is_some_and(|pc| !pc.runtime) && !self.paths.bin.join("vcruntime140.dll").is_file() {
            return Err("Microsoft's Visual C++ runtime is missing (THIS PC)".into());
        }
        if let Some(why) = self.processor() {
            return Err(why.into());
        }
        let game = self.game()?;
        if !self.paths.exe.is_file() && !self.paths.builder.is_file() {
            return Err(format!("bin\\hustler_builder.exe is missing, which makes the game's PC program: {}", self.made_by()));
        }
        if let Some((Job::Compile, _)) = self.job {
            return Err(format!("the game's programs are being compiled{}", self.progress.as_ref().map_or(String::new(), |(_, far)| format!(": {far}"))));
        }
        Ok(game)
    }

    // ---- before the game starts --------------------------------------------------------------------------------------

    /// What bin\FUNK.exe is, and what it is made from, as the files stand.
    fn made_now(&self, game: &Path) -> Option<String> {
        let marks = [&self.paths.exe, &game.join(PROGRAM), &self.paths.builder].map(|file| more::mark_of(file));
        let [Some(exe), Some(game), Some(builder)] = marks else { return None };
        Some(format!("{exe} {game} {builder}"))
    }

    /// bin\FUNK.exe is not there, or it was made from another copy of the game or by another builder.
    fn program_is_old(&self, game: &Path) -> bool {
        if !self.paths.exe.is_file() {
            return true;
        }
        let now = self.made_now(game);
        let exe = |made: &str| made.split(' ').next().map(str::to_owned);
        match (&self.made_from, &now) {
            (_, None) => false,
            (Some(from), Some(now)) if exe(from) == exe(now) => from != now,
            // (SETUP.cmd made it: that is as good, if the builder is not newer.)
            _ => {
                let when = |file: &Path| std::fs::metadata(file).and_then(|about| about.modified()).ok();
                when(&self.paths.exe) < when(&self.paths.builder)
            }
        }
    }

    /// The game has not been started with this data folder yet.
    fn unsettled(&self) -> bool {
        self.settings_ini().is_some_and(|file| !file.exists())
    }

    /// Nobody has looked for a Fidelity on this PC yet, or the player has not said whether to go on with what it has
    /// (`crates\hustler-pc\src\fidelity.rs`: then `fidelity.txt` is there).
    fn unasked(&self) -> bool {
        let nowhere = self.env_value(FIDELITY).is_some_and(|dir| dir.eq_ignore_ascii_case("none"));
        !nowhere && self.title_dir().is_some_and(|dir| !dir.join("fidelity.txt").exists())
    }

    /// Whether bin\hustler_game.dll can do a first start alone. Another Hustler's would play instead ([`Self::missing`]).
    fn settles(&self) -> bool {
        self.settles.as_ref().is_some_and(|(_, can)| *can)
    }

    pub(crate) fn look_at_library(&mut self) {
        let Some(mark) = more::mark_of(&self.paths.library) else {
            self.settles = None;
            return;
        };
        if self.settles.as_ref().is_none_or(|(of, _)| *of != mark) {
            self.settles = Some((mark, more::says(&self.paths.library, b"LARP_PC_SETTLE")));
        }
    }

    /// settings.ini may be written: it is there. (Before that the game has not taken over yet what the player has in
    /// Fidelity, and does so only while there is none.)
    pub(crate) fn settled(&mut self) -> bool {
        if matches!(self.job, Some((Job::Settle, _))) {
            self.set_note("The game is being set up: one moment.", Tone::Fixed);
            return false;
        }
        if self.no_spawn || !self.unsettled() {
            return true;
        }
        let why = match self.ready() {
            Err(why) => format!("Not yet: {why}."),
            Ok(_) if self.job.is_some() => "The game is being set up: one moment.".into(),
            Ok(_) => "The game has no settings yet: Play makes them.".into(),
        };
        self.set_note(why, Tone::Fixed);
        false
    }

    /// The switches the game's programs are started with, as START.cmd has them.
    fn switches(&self, game: &Path) -> Vec<(&'static str, String)> {
        let mut all = vec![("LARP_GAME_DIR", game.display().to_string())];
        for (i, name) in [(1, "LARP_DATA_DIR"), (0, "LARP_CACHE_DIR")] {
            all.extend(self.folder_path(i).map(|folder| (name, folder.display().to_string())));
        }
        all.push(("LARP_DSTORAGE_CACHE_GB", "15".into()));
        all
    }

    /// Does `then` as soon as nothing stands before it.
    pub(crate) fn want(&mut self, then: Then) {
        self.look_at_library();
        if self.somebody_plays() {
            self.set_note("The game is running already.", Tone::Fixed);
            return;
        }
        if let Err(why) = self.ready() {
            self.set_note(capital(&why), Tone::Fixed);
            return;
        }
        if !self.writable() {
            return;
        }
        self.then = Some(then);
        if self.job.is_some() {
            self.set_note("The game is being set up; that comes right after it.", Tone::Now);
        } else {
            self.go_on();
        }
    }

    pub fn launch(&mut self, series_s: bool) {
        self.want(Then::Play { series_s });
    }

    /// The next thing the game needs before anybody can play: its program is made, a first start's part is done. If nothing
    /// is left, what is wanted ([`Then`]) happens.
    pub fn go_on(&mut self) {
        if self.read_only || self.job.is_some() {
            return;
        }
        if self.somebody_plays() {
            // (Somebody was quicker. What was wanted is not to happen later, when nobody thinks of it any more.)
            if self.then.take().is_some() {
                self.set_note("The game is running already.", Tone::Fixed);
            }
            return;
        }
        let Ok(game) = self.ready() else {
            self.then = None;
            return;
        };
        self.write_game(&game);
        self.take_reconstruction();
        if self.ini.missing {
            if let Err(e) = self.ini.make() {
                self.set_note(format!("options.ini not written: {e}"), Tone::Fixed);
            }
        }
        if !self.pack().is_file() && self.paths.shadermaker.is_file() {
            if self.begin(Job::Shaders, &game, None) {
                return;
            }
        }
        if self.program_is_old(&game) {
            if self.begin(Job::Make, &game, None) {
                return;
            }
        } else if self.made_from.is_none() {
            self.made_from = self.made_now(&game);
            self.save_state();
        }
        let taking = matches!(self.then, Some(Then::TakeOver(_)));
        let first = self.unsettled() || !self.asked && self.unasked();
        if first && !taking && !self.no_spawn && self.settles() && self.begin(Job::Settle, &game, None) {
            return;
        }
        // (The driver looks when a program begins that draws.)
        if matches!(self.then, Some(Then::Play { .. } | Then::Compile)) && self.begin(Job::Heap, &game, None) {
            return;
        }
        self.more_reload();
        match self.then.take() {
            None => {}
            Some(Then::Play { series_s }) => self.start_game(&game, series_s),
            Some(Then::Compile) => {
                self.begin(Job::Compile, &game, None);
            }
            Some(Then::TakeOver(folder)) => {
                self.begin(Job::Settle, &game, Some(&folder));
            }
        }
    }

    /// Ray Reconstruction's library is copied from a Fidelity beside this folder, if NVIDIA's others are here and it is not.
    pub(crate) fn take_reconstruction(&mut self) {
        let dlss = self.paths.bin.join("dlss");
        let here = dlss.join(RECONSTRUCTION);
        if self.no_spawn || self.env_value("LARP_DLSS_PATH").is_some() || here.exists() || !dlss.join("nvngx_dlss.dll").is_file() {
            return;
        }
        let Some(from) = reconstruction_nearby(&self.paths.root) else { return };
        // (Whole or not at all.)
        let new = here.with_extension("new");
        match std::fs::copy(&from, &new).and_then(|_| std::fs::rename(&new, &here)) {
            Ok(()) => self.set_note(format!("{RECONSTRUCTION} (Ray Reconstruction) was copied from {}", from.parent().unwrap_or(&from).display()), Tone::Now),
            Err(e) => {
                let _ = std::fs::remove_file(&new);
                self.set_note(format!("{} could not be copied to bin\\dlss: {e}", from.display()), Tone::Fixed);
            }
        }
    }

    /// Starts one of these. Whether that is all that can be done now (in the test modes it is not: there it is only written down).
    fn begin(&mut self, job: Job, game: &Path, fidelity: Option<&Path>) -> bool {
        let own = self.data_dir();
        let mut start = sys::Start { program: self.paths.exe.clone(), args: Vec::new(), env: Vec::new(), log: own.join("settle.log") };
        let (doing, what) = match job {
            Job::Heap => return self.asks_for_room(),
            Job::Shaders => {
                start.program = self.paths.shadermaker.clone();
                start.args = vec!["make".into(), game.display().to_string(), self.pack().display().to_string()];
                if let Some(cache) = self.folder_path(0) {
                    start.args.push("--cache".into());
                    start.args.push(cache.display().to_string());
                }
                start.log = own.join("shadermaker.log");
                ("Building shaders (bin\\render.pack) from your copy of the game\u{2026}", "shadermaker.exe")
            }
            Job::Make => {
                start.program = self.paths.builder.clone();
                // (The name is that of CoinToss's own SETUP.cmd: the same program comes of it. The library says which version it is.)
                start.args = vec!["pc-program".into(), game.join(PROGRAM).display().to_string(), self.paths.exe.display().to_string(), "d137".into()];
                start.log = own.join("make.log");
                ("The game's PC program is made from your copy of the game\u{2026}", "hustler_builder.exe")
            }
            Job::Settle => {
                start.env = self.switches(game);
                start.env.push(("LARP_PC_SETTLE", "1".into()));
                if let Some(folder) = fidelity {
                    start.env.push((FIDELITY, folder.display().to_string()));
                    self.put_aside();
                }
                self.asked = true;
                ("The game is set up: your saves, settings and keys\u{2026}", "FUNK.exe")
            }
            Job::Compile => {
                start.env = self.switches(game);
                start.env.push(("LARP_PC_RENDER_COMPILE", std::thread::available_parallelism().map_or(8, usize::from).to_string()));
                start.log = self.paths.compile_log.clone();
                ("Everything is compiled now. It can be stopped at any time and goes on where it was.", "FUNK.exe")
            }
        };
        self.trouble = None;
        match self.spawn(&start, Ended::Job(job)) {
            Ok(process) => {
                self.job = Some((job, process));
                self.progress = None;
                self.set_note(doing, Tone::Now);
                true
            }
            Err(_) if self.no_spawn => {
                self.put_back(false);
                false
            }
            Err(e) => {
                self.then = None;
                self.put_back(false);
                self.fails(format!("Could not start {what}: {e}"));
                true
            }
        }
    }

    /// Current live status line shown in the PLAY hero banner while the game runs.
    pub fn play_status(&self) -> &'static str {
        self.play_stage
            .map_or("Starting FUNK 3\u{2026} (first launch compiles pipelines once, ~3-5 min)", |(_, stage)| stage)
    }

    // ---- Desktop VRAM (dwm.exe) ---------------------------------------------------------------------------------------

    /// Reads how much dedicated VRAM `dwm.exe` holds in a background thread.
    pub(crate) fn look_at_vram(&mut self) {
        if self.no_spawn {
            return;
        }
        let (tx, waker) = (self.dwm_tx.clone(), self.waker.clone());
        std::thread::spawn(move || {
            let _ = tx.send(gpumem::dwm_mb().map_or_else(DwmVram::Unsaid, DwmVram::Mb));
            if let Some(w) = waker {
                w();
            }
        });
    }

    /// Restarts `dwm.exe` for the current session only (1 UAC prompt) to release leaked desktop VRAM.
    pub(crate) fn free_stuck_vram(&mut self) {
        if self.free_vram_busy {
            self.set_note("Restarting Windows' desktop already: one moment.", Tone::Dim);
            return;
        }
        if self.somebody_plays() || self.game_running {
            self.set_note("Close the game first.", Tone::Fixed);
            return;
        }
        if !self.writable() {
            return;
        }
        if self.no_spawn {
            self.spawned.push("free-stuck-vram".into());
            self.set_note("Desktop VRAM freed.", Tone::Now);
            return;
        }
        self.free_vram_busy = true;
        self.set_note("Restarting Windows' desktop (dwm.exe) to free stuck VRAM\u{2026}", Tone::Now);
        let (window, tx, waker) = (self.window, self.free_vram_tx.clone(), self.waker.clone());
        std::thread::spawn(move || {
            let _ = tx.send(gpumem::free(window));
            if let Some(w) = waker {
                w();
            }
        });
    }

    // ---- NVIDIA's shader heap ------------------------------------------------------------------------------------------

    /// The file that says that the player was asked and the driver's setting stayed as it was.
    fn heap_file(&self) -> PathBuf {
        self.data_dir().join("shader-heap.txt")
    }

    /// Looks at it in a thread: a tenth of a second or two, for which the window does not wait.
    pub(crate) fn look_at_heap(&mut self) {
        let Some(memory) = self.pc.as_ref().and_then(|pc| pc.nvidia).filter(|_| !self.no_spawn) else { return };
        let (program, tx, waker) = (self.paths.exe.clone(), self.heap_tx.clone(), self.waker.clone());
        std::thread::spawn(move || {
            let _ = tx.send(heap::look(&program, memory).map_or_else(Heap::Unsaid, Heap::Room));
            if let Some(w) = waker {
                w();
            }
        });
    }

    /// What the thread found, if it is there within `patience`.
    fn heap_heard(&mut self, patience: Duration) {
        while let Ok(heap) = self.heap_rx.recv_timeout(patience) {
            self.heap = heap;
            if patience > Duration::ZERO {
                break;
            }
        }
    }

    /// It is raised. What a look says that began before that does not count any more.
    fn heap_raised(&mut self, room: heap::Room) {
        (self.heap_tx, self.heap_rx) = channel();
        self.heap = Heap::Room(heap::Room { has: room.wants, ..room });
        self.heap_why = None;
        let _ = std::fs::remove_file(self.heap_file());
    }

    /// Before a program begins that draws: is there room for its shaders? If not the player is asked, once and for all. Whether
    /// the program has to wait for that.
    fn asks_for_room(&mut self) -> bool {
        if self.heap_seen || self.pc.as_ref().is_none_or(|pc| pc.nvidia.is_none()) {
            return false;
        }
        if self.heap == Heap::Unknown && !self.no_spawn && !std::mem::replace(&mut self.heap_waited, true) {
            self.heap_heard(Duration::from_secs(3));
        }
        // (A driver that takes longer has been heard by the next time.)
        let Heap::Room(room) = self.heap else { return false };
        self.heap_seen = true;
        if room.is_enough() || self.heap_file().exists() {
            return false;
        }
        match if self.no_spawn { heap::Tried::Administrator } else { heap::raise_here(&self.paths.exe, room.wants) } {
            heap::Tried::Raised => {
                self.heap_raised(room);
                return false;
            }
            heap::Tried::Never => return false,
            heap::Tried::Administrator => {}
        }
        self.job = Some((Job::Heap, 0));
        self.ask = Some(Ask::ShaderHeap);
        // (After a first start's work the player may be somewhere else by now.)
        self.restore = !self.no_spawn;
        true
    }

    /// Windows asks for an administrator, and it is raised with their rights.
    pub(crate) fn raise_heap(&mut self) {
        let Heap::Room(room) = self.heap else {
            self.job_ended(Job::Heap, heap::DECLINED);
            return;
        };
        self.job = Some((Job::Heap, 0));
        self.set_note("Windows asks for administrator rights, for this one setting.", Tone::Now);
        let (program, window) = (self.paths.exe.clone(), self.window);
        if self.no_spawn {
            self.spawned.push(heap::line(&program, room.wants));
            self.job_ended(Job::Heap, 0);
            return;
        }
        let (tx, waker) = (self.ended_tx.clone(), self.waker.clone());
        std::thread::spawn(move || {
            let code = heap::raise_as_administrator(window, &program, room.wants);
            let _ = tx.send((Ended::Job(Job::Heap), code));
            if let Some(w) = waker {
                w();
            }
        });
    }

    /// What the player said (`heap::DECLINED` for No), or what came of asking Windows; then what was wanted goes on.
    fn heap_ended(&mut self, code: u32) {
        let Heap::Room(room) = self.heap else {
            self.go_on();
            return;
        };
        if code == 0 {
            self.heap_raised(room);
            self.set_note(format!("NVIDIA's driver keeps {} for the game's shaders now.", heap::size(room.wants)), Tone::Now);
            self.go_on();
            return;
        }
        // (The window may be gone with the game's start, and what a note said with it: what went wrong is in the file and in the row, too.)
        self.heap_why = (code != heap::DECLINED).then(|| heap::why(code));
        let mut text = "The player was asked once whether NVIDIA's driver may keep more room for the game's shaders, and it stayed as it was.\r\nWithout this file the launcher asks again.\r\n".to_owned();
        text.extend(self.heap_why.iter().map(|why| format!("It could not be raised: {why}.\r\n")));
        let _ = more::replace(&self.heap_file(), text.as_bytes());
        let stays = format!("The shader heap stays at {}", heap::size(room.has));
        self.set_note(format!("{stays}. The page This PC can raise it."), Tone::Dim);
        self.go_on();
        // (It is said last: the game says itself that it starts. That something else is wrong counts for more.)
        if let Some(why) = self.heap_why.clone().filter(|_| !matches!(self.note, Some((_, Tone::Fixed, _)))) {
            self.set_note(format!("{stays}: {why}."), Tone::Fixed);
        }
    }

    /// What stands before playing: it is said now, and on PLAY as long as it does.
    fn fails(&mut self, why: String) {
        self.trouble = Some(why.clone());
        self.set_note(why, Tone::Fixed);
    }

    /// Before the player's things are taken over from a folder of their choice: that they have been asked about it once
    /// does not count now, nor does another folder that env.ini names (that would count more than what the game is started with).
    fn put_aside(&mut self) {
        let told = self.title_dir().map(|dir| dir.join("fidelity.txt")).and_then(|file| Some((file.clone(), std::fs::read(&file).ok()?)));
        if let Some((file, _)) = &told {
            let _ = std::fs::remove_file(file);
        }
        let named = self.env_value(FIDELITY).map(str::to_owned);
        if named.is_some() {
            let _ = more::set_line(&self.paths.env, FIDELITY, None);
        }
        self.before = Some(Before { told, named });
    }

    /// ... and what is needed of it is there again. Whether there was a folder of the player's choice.
    fn put_back(&mut self, taken: bool) -> bool {
        let Some(before) = self.before.take() else { return false };
        if let Some((file, text)) = before.told.filter(|(file, _)| !file.exists()) {
            let _ = std::fs::write(file, text);
        }
        if let Some(named) = before.named.filter(|_| !taken) {
            let _ = more::set_line(&self.paths.env, FIDELITY, Some(&named));
        }
        true
    }

    fn spawn(&mut self, start: &sys::Start, what: Ended) -> std::io::Result<u32> {
        if self.no_spawn {
            self.spawned.push(start.line());
            return Err(std::io::Error::other("test mode: nothing is started"));
        }
        let playing = matches!(what, Ended::Game).then(|| self.playing_file()).flatten();
        let tx = self.ended_tx.clone();
        let waker = self.waker.clone();
        sys::run(start, &self.paths.root, playing, what, tx, move || {
            if let Some(w) = waker {
                w();
            }
        })
    }

    fn start_game(&mut self, game: &Path, series_s: bool) {
        // The saves copied first (the last 10 kept), when that switch is on.
        if self.auto_backup && !self.no_spawn {
            self.backup_saves(false);
        }
        let mut env = self.switches(game);
        env.push(("LARP_CONSOLE", if series_s { "series-s" } else { "series-x" }.into()));
        let args = if self.skip_intro { vec!["-skipToIIS".to_owned()] } else { Vec::new() };
        let start = sys::Start { program: self.paths.exe.clone(), args, env, log: self.paths.log.clone() };
        match self.spawn(&start, Ended::Game) {
            Ok(_) => {
                self.run_start = Some(more::now_secs());
                self.game_running = true;
                self.playing = true;
                self.minimise = true;
                self.set_note(format!("Started as Series {}. Log: logs\\play.log", if series_s { 'S' } else { 'X' }), Tone::Now);
            }
            Err(e) => self.set_note(format!("Could not start bin\\FUNK.exe: {e}"), Tone::Fixed),
        }
    }

    /// The ends of what was started since the last call, taken in; and how far compiling is.
    pub fn poll(&mut self) {
        while let Ok((what, code)) = self.ended_rx.try_recv() {
            match what {
                Ended::Game => self.game_ended(code),
                Ended::Job(job) => self.job_ended(job, code),
            }
        }
        // (Not while it is asked about.)
        if !matches!(self.job, Some((Job::Heap, _))) {
            self.heap_heard(Duration::ZERO);
        }
        while let Ok(vram) = self.dwm_rx.try_recv() {
            self.dwm_vram = vram;
        }
        while let Ok(res) = self.free_vram_rx.try_recv() {
            self.free_vram_busy = false;
            match res {
                Ok(freed) => {
                    self.dwm_vram = DwmVram::Mb(freed.after);
                    if freed.before > freed.after {
                        self.set_note(
                            format!("Freed {} MB of stuck desktop VRAM ({} MB \u{2192} {} MB).", freed.before - freed.after, freed.before, freed.after),
                            Tone::Now,
                        );
                    } else {
                        self.set_note(format!("Windows' desktop restarted ({} MB held).", freed.after), Tone::Now);
                    }
                }
                Err(why) => self.set_note(why, Tone::Fixed),
            }
        }
        // (A game that was started elsewhere has an end, too, and has written its settings.)
        if self.looked.elapsed() >= Duration::from_secs(1) {
            self.looked = Instant::now();
            self.look_at_library();
            if self.playing && !self.somebody_plays() {
                self.reload();
            }
        }
        if self.playing {
            if self.play_stage.as_ref().is_none_or(|(at, _)| at.elapsed() >= Duration::from_secs(1)) {
                let tail = more::end_of(&self.paths.log, 4 << 10);
                self.play_stage = Some((Instant::now(), play_stage_from_log(&tail)));
            }
        } else {
            self.play_stage = None;
        }
        if let Some((Job::Compile, _)) = self.job {
            if self.progress.as_ref().is_none_or(|(at, _)| at.elapsed() >= Duration::from_secs(1)) {
                let far = how_far(&more::end_of(&self.paths.compile_log, 32 << 10)).unwrap_or_else(|| "looking for what is missing".into());
                self.progress = Some((Instant::now(), far));
            }
        }
        if let Some((Job::Shaders, _)) = self.job {
            if self.progress.as_ref().is_none_or(|(at, _)| at.elapsed() >= Duration::from_secs(1)) {
                let far = shader_how_far(&more::end_of(&self.data_dir().join("shadermaker.log"), 32 << 10))
                    .unwrap_or_else(|| "starting\u{2026}".into());
                self.progress = Some((Instant::now(), far));
            }
        }
    }

    fn game_ended(&mut self, code: u32) {
        self.game_running = false;
        self.play_stage = None;
        let log = more::end_of(&self.paths.log, 64 << 10);
        if let Some(start) = self.run_start.take() {
            more::add_run(&self.data_dir(), start, code, &self.paths.log);
        }
        self.reload();
        match more::end_said(code, &log) {
            None => self.set_note("The game ended. Log: logs\\play.log", Tone::Now),
            Some(said) => self.set_note(said, Tone::Fixed),
        }
        self.restore = true;
    }

    pub(crate) fn job_ended(&mut self, job: Job, code: u32) {
        self.job = None;
        match job {
            Job::Heap => self.heap_ended(code),
            Job::Shaders => {
                self.progress = None;
                if code == sys::STOPPED {
                    self.then = None;
                    self.set_note("Stopped building native shaders.", Tone::Dim);
                    return;
                }
                let log = more::end_of(&self.data_dir().join("shadermaker.log"), 16 << 10);
                if code == 0 && self.pack().is_file() {
                    self.set_note("Native shaders (bin\\render.pack) are ready.", Tone::Now);
                    self.go_on();
                    return;
                }
                self.then = None;
                let why = log.lines().rev().map(str::trim).find(|line| !line.is_empty()).map(|s| s.replace("VODKA", "FUNK 3"));
                let why = match why {
                    Some(why) if why.contains("0x887A0004") => {
                        format!("Shaders could not be built: {why} Run SETUP-RUNTIME.cmd (Agility SDK 1.620.2.0) and check your GPU driver.")
                    }
                    Some(why) => format!("Shaders could not be built: {why}"),
                    None => more::end_said(code, "").unwrap_or_else(|| "Shaders could not be built (run SETUP-RUNTIME.cmd or bin\\shadermaker.exe).".into()),
                };
                self.fails(why);
            }
            Job::Make => {
                let log = more::end_of(&self.data_dir().join("make.log"), 16 << 10);
                if code == 0 && self.paths.exe.is_file() {
                    self.made_from = self.game().ok().and_then(|game| self.made_now(&game));
                    self.save_state();
                    self.set_note("The game's PC program is ready.", Tone::Now);
                    self.go_on();
                    return;
                }
                self.then = None;
                let why = log.lines().rev().map(str::trim).find(|line| !line.is_empty()).map(str::to_owned);
                let why = match why {
                    Some(why) if why.contains("is not the build of the game") => "Your copy is another build of the game: this is for 1.0.2.1 of the Xbox Series.".into(),
                    Some(why) => format!("The game's PC program could not be made: {why}"),
                    None => more::end_said(code, "").unwrap_or_else(|| "The game's PC program could not be made.".into()),
                };
                self.fails(why);
            }
            Job::Settle => {
                let log = more::end_of(&self.data_dir().join("settle.log"), 256 << 10);
                let chosen = self.put_back(code == 0);
                self.reload();
                if code != 0 || self.unsettled() {
                    self.then = None;
                    let said = more::end_said(code, &log).unwrap_or_else(|| "The game could not be set up: launcher-data\\settle.log says why.".into());
                    let said = capital(said.strip_prefix("The game cannot start: ").unwrap_or(&said));
                    // (Where there are settings already, playing goes on without what could not be taken over.)
                    if self.unsettled() {
                        self.fails(said);
                    } else {
                        self.set_note(said, Tone::Fixed);
                    }
                    return;
                }
                let moved = self.note.take().filter(|(text, ..)| text.starts_with("Moved to")).map_or(String::new(), |(text, ..)| format!(" {text}"));
                self.set_note(
                    match taken_over(&log) {
                        Some((from, what)) if !what.is_empty() => format!("Taken over from {from}: {what}.{moved}"),
                        _ if chosen => "Nothing was taken over: what is here stays.".into(),
                        _ => format!("The game is set up.{moved}"),
                    },
                    Tone::Now,
                );
                self.go_on();
            }
            Job::Compile => {
                self.progress = None;
                let log = more::end_of(&self.paths.compile_log, 64 << 10);
                match code {
                    // (All of the line: "not every pipeline is compiled" has the first words, too.)
                    0 if log.contains("every pipeline is compiled and there is nothing else to do") => self.set_note("Everything is compiled.", Tone::Now),
                    0 => self.set_note("Not everything could be compiled: logs\\compile.log says why.", Tone::Fixed),
                    sys::STOPPED => self.set_note("Stopped. What is compiled stays.", Tone::Dim),
                    code => self.set_note(more::end_said(code, &log).unwrap_or_default(), Tone::Fixed),
                }
            }
        }
    }

    /// Builds or rebuilds `bin\render.pack` via `bin\shadermaker.exe`; or stops it while running.
    fn build_shaders(&mut self) {
        if let Some((Job::Shaders, process)) = self.job {
            if !sys::stop(process) {
                self.set_note("It could not be stopped.", Tone::Fixed);
            }
            return;
        }
        if self.somebody_plays() {
            self.set_note("The game is running: close it before building native shaders.", Tone::Fixed);
            return;
        }
        if self.job.is_some() {
            self.set_note("Another task is already running: wait for it to finish.", Tone::Fixed);
            return;
        }
        if !self.paths.shadermaker.is_file() {
            self.set_note("bin\\shadermaker.exe is missing: unpack the download or run SETUP.cmd.", Tone::Fixed);
            return;
        }
        let game = match self.game() {
            Ok(g) => g,
            Err(why) => {
                self.set_note(capital(&why), Tone::Fixed);
                return;
            }
        };
        if !self.writable() {
            return;
        }
        self.begin(Job::Shaders, &game, None);
    }

    /// Whether any pipeline list exists for `LARP_PC_RENDER_COMPILE` (`bin\render.pipelines` or a cache list from a prior run).
    pub fn has_pipeline_list(&self) -> bool {
        if self.pack().with_extension("pipelines").is_file() {
            return true;
        }
        if let Some(cache) = self.folder_path(0) {
            if cache.join("pipelines").join("pc").join("created.bin").is_file()
                || cache.join("pipelines").join("created-pipelines.bin").is_file()
            {
                return true;
            }
        }
        false
    }

    /// Everything the engine is known to draw with is compiled now; or, while that goes on, it is stopped.
    fn compile_all(&mut self) {
        if let Some((Job::Compile, process)) = self.job {
            if !sys::stop(process) {
                self.set_note("It could not be stopped.", Tone::Fixed);
            }
            return;
        }
        if !self.has_pipeline_list() {
            self.set_note(
                "No pipeline list yet \u{2014} just click Play! FUNK 3 compiles & caches pipelines automatically on first launch.",
                Tone::Now,
            );
            return;
        }
        self.want(Then::Compile);
    }

    // ---- options and choices --------------------------------------------------------------------------------------------

    /// Writes `key = value` into options.ini.
    pub fn set_option(&mut self, key: &str, value: &str) {
        if !self.writable() {
            return;
        }
        if let Some(why) = ini::check(key, value) {
            self.set_note(capital(&why), Tone::Fixed);
            return;
        }
        if let Err(e) = self.ini.set(key, value) {
            self.set_note(format!("options.ini not written: {e}"), Tone::Fixed);
        }
    }

    /// A choice row's key and its values (what the file holds, and what the row shows), the value it holds now added in
    /// its place when it is none of them.
    pub fn choices(&self, item: Item) -> Option<(&'static str, Vec<(String, String)>)> {
        let (key, mut list) = match item {
            Item::Extra(i) => {
                let e = &ini::EXTRAS[i];
                (e.key, e.values.iter().map(|v| (v.0.to_owned(), v.1.to_owned())).collect::<Vec<_>>())
            }
            Item::GameSet(_) | Item::Switch(_) | Item::KeyOption(_) => self.more_choices(item)?,
            _ => return None,
        };
        let now = self.now(item);
        if !now.is_empty() && !list.iter().any(|c| c.0.eq_ignore_ascii_case(&now)) {
            let shown = match item {
                Item::Extra(_) if key == "stream_budget" => format!("{now} MB"),
                Item::GameSet(_) => game::shown(key, &now),
                _ => capital(&now),
            };
            // (Among numbers it has its place. The frame rate's row shows it in a place of its own, the third.)
            let of = |text: &str| text.trim_end_matches(|c: char| !c.is_ascii_digit()).parse::<f64>().ok().filter(|_| key != "frame_rate");
            let at = of(&now).and_then(|now| list.iter().position(|c| of(&c.0).is_some_and(|n| n > now))).unwrap_or(list.len());
            list.insert(at, (now, shown));
        }
        Some((key, list))
    }

    /// The value a choice row holds now, as its file has it (empty: a switch that is not set).
    pub(crate) fn now(&self, item: Item) -> String {
        match item {
            Item::Extra(i) => self.ini.get(ini::EXTRAS[i].key),
            _ => self.more_now(item),
        }
    }

    /// Where that stands in [`Self::choices`].
    pub fn at(&self, item: Item) -> Option<usize> {
        let (_, list) = self.choices(item)?;
        let now = self.now(item);
        list.iter().position(|c| c.0.eq_ignore_ascii_case(&now))
    }

    /// Sets a choice row to its value at `at` in [`Self::choices`].
    pub fn choose(&mut self, item: Item, at: usize) {
        let Some((key, list)) = self.choices(item) else { return };
        let Some((value, shown)) = list.get(at).cloned() else { return };
        match item {
            Item::Extra(_) => {
                if !self.ini.get(key).eq_ignore_ascii_case(&value) {
                    self.set_option(key, &value);
                }
            }
            _ => self.more_choose(item, &value, &shown),
        }
    }

    /// The frame rate as typed: any whole number the game takes; 0 is no cap.
    pub fn type_rate(&mut self, text: &str) {
        let value = match text.trim().parse::<u32>() {
            Ok(0) => game::FPS_MAX,
            Ok(n) => n.min(game::FPS_MAX),
            Err(_) => return,
        };
        self.more_choose(g("frame_rate"), &value.to_string(), &game::shown("frame_rate", &value.to_string()));
    }

    /// A choice row's value one step on (`dir` 1) or back (-1), round.
    pub fn step(&mut self, item: Item, dir: i32) {
        match item {
            Item::SkipIntro => {
                self.skip_intro = !self.skip_intro;
                self.save_state();
            }
            Item::ProfileKeys | Item::AutoBackup => self.more_activate(item),
            _ => {
                if let Some((_, list)) = self.choices(item) {
                    let at = self.at(item).unwrap_or(0) as i32;
                    self.choose(item, (at + dir).rem_euclid(list.len().max(1) as i32) as usize);
                }
            }
        }
    }

    /// A row back to what it is by itself.
    pub fn reset(&mut self, item: Item) {
        match item {
            Item::Folder(i) => self.folder_mode(i, false),
            Item::SkipIntro => {
                self.skip_intro = true;
                self.save_state();
            }
            Item::AutoBackup => {
                self.auto_backup = true;
                self.save_state();
            }
            Item::ProfileKeys => {
                self.include_keys = false;
                self.save_state();
            }
            Item::OwnedDlc => self.prompt_done(Ask::OwnedDlc, ""),
            Item::GameSet(_) | Item::Switch(_) | Item::KeyOption(_) => self.more_reset(item),
            Item::Extra(i) => {
                let key = ini::EXTRAS[i].key;
                if !self.ini.get(key).eq_ignore_ascii_case(ini::default_of(key)) {
                    self.set_option(key, ini::default_of(key));
                }
            }
            _ => {}
        }
    }

    /// Every option of a page back to its default; its folders stay. How many changed.
    pub fn reset_page(&mut self, page: usize) -> usize {
        if !self.writable() {
            return 0;
        }
        let changed = |l: &Self, item: Item| {
            let row = l.row(item);
            matches!(row.control, Control::Choice { .. }) && !row.is_default
        };
        let items: Vec<Item> = PAGES[page].items().filter(|&item| changed(self, item)).collect();
        items.iter().for_each(|&item| self.reset(item));
        items.into_iter().filter(|&item| !changed(self, item)).count()
    }

    /// Every option, and every setting of the game (F10), back to its default; the folders, the keys and env.ini stay.
    pub fn reset_all(&mut self) {
        if !self.writable() {
            return;
        }
        if self.somebody_plays() {
            self.set_note("The game is running: close it first (it writes its settings itself).", Tone::Fixed);
            return;
        }
        let back: Vec<(&str, &str)> =
            ini::EXTRAS.iter().filter(|e| !self.ini.get(e.key).eq_ignore_ascii_case(e.default)).map(|e| (e.key, e.default)).collect();
        if !back.is_empty() {
            if let Err(e) = self.ini.set_all(&back) {
                self.set_note(format!("options.ini not written: {e}"), Tone::Fixed);
                return;
            }
        }
        let mut said = ("Every option and game setting is back to its default; the folders and keys stay.".to_owned(), Tone::Now);
        if let Some(p) = self.settings_ini().filter(|p| p.is_file()) {
            if let Err(e) = more::write_settings(&p, &[], true) {
                said = (format!("The options are back to their defaults; settings.ini not written: {e}"), Tone::Fixed);
            }
        }
        self.series_s = false;
        self.save_state();
        self.more_reload();
        self.set_note(said.0, said.1);
    }

    // ---- folders ----------------------------------------------------------------------------------------------------

    /// What env.ini sets the switch `name` to: its last line's value.
    pub(crate) fn env_value(&self, name: &str) -> Option<&str> {
        self.env_now.iter().rfind(|(k, _)| k.eq_ignore_ascii_case(name)).map(|(_, v)| v.as_str()).filter(|v| !v.is_empty())
    }

    /// A folder as the game reads it: a relative one is under the launcher's folder, in which it is started.
    pub fn under_root(&self, p: &str) -> PathBuf {
        self.paths.root.join(p)
    }

    /// The folder a folder row stands for now.
    pub fn folder_path(&self, i: usize) -> Option<PathBuf> {
        match self.env_value(FOLDER_KEYS[i]) {
            Some(named) => Some(self.under_root(named)),
            None => Some(PathBuf::from(std::env::var_os("LOCALAPPDATA")?).join("Hustler").join(FOLDER_NAMES[i])),
        }
    }

    /// The folder `i` is there from now on, or in its usual place. The player's data goes with it (as a copy: the old folder
    /// stays as it is).
    fn set_folder(&mut self, i: usize, to: Option<&str>) {
        if !self.writable() {
            return;
        }
        if self.somebody_plays() || self.job.is_some() {
            self.set_note("Not while the game or what is done for it runs.", Tone::Fixed);
            return;
        }
        let from = self.folder_path(i);
        let before = self.env_value(FOLDER_KEYS[i]).map(str::to_owned);
        if let Err(e) = more::set_line(&self.paths.env, FOLDER_KEYS[i], to) {
            self.set_note(format!("env.ini not written: {e}"), Tone::Fixed);
            return;
        }
        self.env_now = more::env_values(&self.paths.env);
        let now = self.folder_path(i);
        let mut copied = String::new();
        if i == 1 {
            if let (Some(from), Some(now)) = (&from, &now) {
                match more::copy_data(&from.join(TITLE), &now.join(TITLE)) {
                    Ok(0) => {}
                    Ok(_) => copied = " What was in the old folder is copied there.".into(),
                    Err(e) => {
                        let _ = more::set_line(&self.paths.env, FOLDER_KEYS[i], before.as_deref());
                        self.more_reload();
                        self.set_note(format!("The data folder stays: copying what is in it failed ({e})."), Tone::Fixed);
                        return;
                    }
                }
            }
        }
        self.more_reload();
        self.set_note(format!("{}: {}.{copied}", FOLDER_LABELS[i], now.map_or(String::new(), |p| p.display().to_string())), Tone::Now);
        self.go_on();
    }

    /// A folder row set to its own folder (the one kept, else a new one picked), or back to the usual one.
    pub fn folder_mode(&mut self, i: usize, folder: bool) {
        let named = self.env_value(FOLDER_KEYS[i]).map(str::to_owned);
        match (folder, named) {
            (true, None) => match self.folders[i].clone() {
                Some(kept) => self.set_folder(i, Some(&kept)),
                None => self.browse_folder(i),
            },
            (false, Some(named)) => {
                self.folders[i] = Some(named);
                self.set_folder(i, None);
            }
            _ => {}
        }
    }

    pub fn open_folder(&mut self, i: usize) {
        match self.folder_path(i) {
            Some(p) if p.is_dir() => {
                if !self.open(&p) {
                    self.set_note(format!("{} could not be opened.", p.display()), Tone::Fixed);
                }
            }
            Some(p) => self.set_note(format!("{} is not there (yet).", p.display()), Tone::Fixed),
            None => self.set_note("No folder set.", Tone::Dim),
        }
    }

    /// What a picker answers: the test's answer in the test modes (none: nothing is shown), else the dialog's.
    fn pick(&mut self, folder: bool, title: &str, start: Option<&Path>) -> Option<PathBuf> {
        if self.no_spawn {
            let answer = self.test_pick.take();
            if answer.is_none() {
                self.may_spawn();
            }
            return answer;
        }
        sys::pick(folder, title, start)
    }

    pub fn browse_folder(&mut self, i: usize) {
        if !self.writable() {
            return;
        }
        let start = self.folder_path(i).or_else(|| self.folders[i].as_deref().map(|p| self.under_root(p)));
        let Some(dir) = self.pick(true, FOLDER_LABELS[i], start.as_deref()) else { return };
        // (The program refuses to keep anything of the game's in a tree of sources.)
        if dir.ancestors().any(|d| d.join(".larp-root").exists()) {
            self.set_note("Not in a source tree: what is made of the game may not lie there.", Tone::Fixed);
            return;
        }
        let text = if i == 0 { more::cache_in(&dir) } else { dir }.display().to_string();
        self.folders[i] = Some(text.clone());
        self.set_folder(i, Some(&text));
    }

    /// Writes game-dir.txt as START.cmd reads it (the folder alone, in the letters of Windows' console), if it is not that yet.
    fn write_game(&mut self, folder: &Path) -> bool {
        let bytes = sys::to_console(&format!("{}\r\n", folder.display()));
        if std::fs::read(&self.paths.game_file).is_ok_and(|there| there == bytes) {
            return true;
        }
        match std::fs::write(&self.paths.game_file, bytes) {
            Ok(()) => true,
            Err(e) => {
                self.set_note(format!("game-dir.txt not written: {e}"), Tone::Fixed);
                false
            }
        }
    }

    pub fn browse_program(&mut self) {
        if !self.writable() {
            return;
        }
        let start = read_game(&self.paths.game_file).map(PathBuf::from);
        let Some(program) = self.pick(false, "The game's program", start.as_deref()) else { return };
        let Some(folder) = program.parent().filter(|_| file_name(&program).eq_ignore_ascii_case(PROGRAM)) else {
            self.set_note(format!("{} is not the game's program ({PROGRAM}).", file_name(&program)), Tone::Fixed);
            return;
        };
        if self.write_game(folder) {
            self.set_note("Saved in game-dir.txt.", Tone::Now);
            self.go_on();
        }
    }

    /// The first time: the copy of the game that a version beside this one plays with.
    pub fn find_game(&mut self) {
        if self.read_only || read_game(&self.paths.game_file).is_some() {
            return;
        }
        if let Some(folder) = game_nearby(&self.paths.root) {
            if self.write_game(&folder) {
                self.set_note(format!("The game was found: {}", folder.display()), Tone::Now);
            }
        }
    }

    /// Takes over what the player has in the Fidelity of their choice. What is here already is kept: the game asks first.
    fn browse_fidelity(&mut self) {
        if !self.writable() {
            return;
        }
        if !self.no_spawn && !self.settles() {
            self.set_note("This bin\\hustler_game.dll does that at its first start only.", Tone::Fixed);
            return;
        }
        let Some(folder) = self.pick(true, "FUNK 2 / Larp folder", self.paths.root.parent().map(Path::to_owned).as_deref()) else { return };
        self.want(Then::TakeOver(folder));
    }

    // ---- presets ----------------------------------------------------------------------------------------------------

    /// Whether everything preset `i` sets stands as it sets it.
    pub fn preset_in_use(&self, i: usize) -> bool {
        let p = &PRESETS[i];
        let want = |list: &[(&str, &'static str)], key: &str| list.iter().find(|(k, _)| *k == key).map(|(_, v)| *v);
        self.series_s == p.series_s
            && presets::OPTIONS.iter().all(|k| self.ini.get(k).eq_ignore_ascii_case(want(p.options, k).unwrap_or_else(|| ini::default_of(k))))
            && presets::GAME.iter().all(|k| {
                let Some(row) = self.game_rows.iter().find(|r| r.key == *k) else { return false };
                want(p.game, k).map_or_else(|| row.is_default(), |v| row.now().eq_ignore_ascii_case(v))
            })
    }

    /// Applies the built-in preset `i`: each setting some preset sets, to this one's value or its default.
    pub fn apply_preset(&mut self, i: usize) {
        if !self.writable() {
            return;
        }
        if self.somebody_plays() {
            self.set_note("The game is running: close it before applying a preset (it writes its settings itself).", Tone::Fixed);
            return;
        }
        if !self.settled() {
            return;
        }
        self.before_full.clear();
        let p = &PRESETS[i];
        let options: Vec<(&str, &str)> = presets::OPTIONS
            .iter()
            .map(|k| (*k, p.options.iter().find(|(o, _)| o == k).map_or_else(|| ini::default_of(k), |(_, v)| v)))
            .collect();
        if let Err(e) = self.ini.set_all(&options) {
            self.set_note(format!("{}: options.ini not written: {e}", p.name), Tone::Fixed);
            return;
        }
        let game: Vec<(&str, String)> =
            presets::GAME.iter().map(|k| (*k, p.game.iter().find(|(g, _)| g == k).map_or("default", |(_, v)| v).to_owned())).collect();
        let written = match self.settings_ini() {
            Some(path) => more::write_settings(&path, &game, false).err().map(|e| e.to_string()),
            None => Some("no data folder".to_owned()),
        };
        self.series_s = p.series_s;
        self.save_state();
        self.more_reload();
        let console = if p.series_s { 'S' } else { 'X' };
        match written {
            None => self.set_note(format!("{} is set. Play starts the game as a Series {console}.", p.name), Tone::Now),
            Some(e) => self.set_note(format!("{}: the options are set; the game's settings are not ({e}).", p.name), Tone::Fixed),
        }
    }

    fn open_env(&mut self) {
        if !self.writable() {
            return;
        }
        if !self.paths.env.is_file() {
            let text = "; env.ini: switches for the game, one LARP_NAME = value a line (docs\\SWITCHES.md). They count more than anything\r\n\
                        ; else. A name with nothing after its = takes the switch away.\r\n";
            if let Err(e) = std::fs::write(&self.paths.env, text) {
                self.set_note(format!("env.ini not written: {e}"), Tone::Fixed);
                return;
            }
        }
        if !self.open(&self.paths.env.clone()) {
            self.set_note("env.ini could not be opened.", Tone::Fixed);
        }
    }

    /// The logs and the player's files that say how the game was started, in one zip beside the logs.
    fn zip_logs(&mut self) {
        if !self.writable() {
            return;
        }
        let logs = self.paths.log.parent().map(Path::to_owned).unwrap_or_else(|| self.paths.root.clone());
        let mut files = vec![
            ("play.log", self.paths.log.clone()),
            ("compile.log", self.paths.compile_log.clone()),
            ("settle.log", self.data_dir().join("settle.log")),
            ("make.log", self.data_dir().join("make.log")),
            ("shadermaker.log", self.data_dir().join("shadermaker.log")),
            ("shader-heap.txt", self.heap_file()),
            ("options.ini", self.paths.ini.clone()),
            ("env.ini", self.paths.env.clone()),
        ];
        files.extend(self.title_dir().into_iter().flat_map(|dir| [("settings.ini", dir.join("settings.ini")), ("crashes.log", dir.join("crashes.log"))]));
        files.extend(self.bindings().map(|file| ("bindings.ini", file)));
        let out = logs.join(format!("hustler-logs-{}.zip", more::stamp(more::now_secs())));
        match more::zip_texts(&files, std::env::var("USERPROFILE").ok().as_deref(), &out) {
            Ok(n) => {
                self.open(&logs);
                self.set_note(format!("{} has {n} files; your Windows name is not in them.", file_name(&out)), Tone::Now);
            }
            Err(e) => self.set_note(format!("No zip was made: {e}"), Tone::Fixed),
        }
    }

    /// A row's button or a click on the row.
    pub fn activate(&mut self, item: Item) {
        match item {
            Item::Program => self.browse_program(),
            // The folder it goes in.
            Item::Runtime => {
                if !self.writable() {
                    return;
                }
                let dir = self.paths.bin.clone();
                if !self.open(&dir) {
                    self.set_note("The bin folder could not be opened.", Tone::Fixed);
                }
            }
            Item::TakeOver => self.browse_fidelity(),
            Item::Folder(i) => self.browse_folder(i),
            Item::PlayX => self.launch(false),
            Item::PlayS => self.launch(true),
            Item::Logs => {
                if !self.writable() {
                    return;
                }
                let dir = self.paths.log.parent().map(Path::to_owned).unwrap_or_else(|| self.paths.root.clone());
                let _ = std::fs::create_dir_all(&dir);
                if !self.open(&dir) {
                    self.set_note("The logs folder could not be opened.", Tone::Fixed);
                }
            }
            Item::ZipLogs => self.zip_logs(),
            Item::EnvIni => self.open_env(),
            Item::Preset(i) => self.apply_preset(i),
            Item::BuildShaders => self.build_shaders(),
            Item::CompileAll => self.compile_all(),
            Item::Log => {
                if !self.paths.log.is_file() {
                    self.set_note("No log yet: it is written at each start.", Tone::Fixed);
                } else if !self.open(&self.paths.log.clone()) {
                    self.set_note("The log could not be opened.", Tone::Fixed);
                }
            }
            Item::GameSet(_) | Item::Switch(_) | Item::KeyOption(_) => self.step(item, 1),
            it if more_item(it) => self.more_activate(it),
            _ => self.step(item, 1),
        }
    }

    /// The row of `item` as it stands.
    pub fn row(&self, item: Item) -> Row {
        if more_item(item) {
            return self.more_row(item);
        }
        let later = "Saved in options.ini at once: used at the next start.";
        let action = |label: &str, button: &'static str, about: String, effect: String, tone: Tone, fixed: bool, value: String| Row {
            item,
            label: label.to_owned(),
            value,
            control: Control::Action(button),
            about,
            effect,
            tone,
            fixed,
            is_default: true,
        };
        match item {
            Item::Program => {
                let game = self.game();
                let incomplete = game.as_deref().is_ok_and(is_incomplete);
                let (value, fixed, effect) = match (game, read_game(&self.paths.game_file)) {
                    (Ok(folder), _) if incomplete => (short(&file_name(&folder), 40), false, format!("Not a whole copy: {OFTEN_MISSING} is missing.")),
                    (Ok(folder), _) => (short(&file_name(&folder), 40), false, short(&folder.display().to_string(), 70)),
                    (Err(_), None) => ("Not chosen".to_owned(), true, format!("Choose {PROGRAM} in your copy of the game.")),
                    (Err(why), _) => ("Not found".to_owned(), true, capital(&why)),
                };
                let without = if incomplete { " Without the file that is missing the game ends a few seconds after its title: take it from a whole copy." } else { "" };
                action(
                    "Your copy of the game",
                    "Browse",
                    format!("Your own copy of the game, build 1.0.2.1 of the Xbox Series: Browse opens a file picker for its {PROGRAM}. Its folder is kept in game-dir.txt beside the launcher. The game's PC program (bin\\FUNK.exe) is made from it at once.{without}"),
                    effect,
                    if fixed || incomplete { Tone::Fixed } else { Tone::Dim },
                    fixed,
                    value,
                )
            }
            Item::Runtime => {
                let missing = self.missing();
                let wanting = self.wanting();
                let will_build_pack = missing.is_none() && !self.pack().is_file() && self.paths.shadermaker.is_file();
                let effect = match (&missing, will_build_pack, wanting) {
                    (Some(why), _, _) => format!("{}.", capital(why)),
                    (None, true, _) => "bin\\render.pack will be built automatically by bin\\shadermaker.exe.".into(),
                    (None, false, Some((file, what))) => format!("{file} is missing: no {what} without it."),
                    (None, false, None) => "Ready: every file is in place.".into(),
                };
                let fixed = missing.is_some();
                action(
                    "The program's files",
                    "Open bin",
                    "What has to be in bin: hustler_game.dll, hustler_builder.exe, and shadermaker.exe (this version's own). bin\\shadermaker.exe builds render.pack and render.pipelines from your copy of the game and fetches D3D12, DLSS, and Streamline locally (run SETUP.cmd or shadermaker.exe). FUNK.exe is made from your copy of the game.".into(),
                    effect,
                    if fixed || wanting.is_some() { Tone::Fixed } else { Tone::Now },
                    fixed,
                    if fixed { "Missing".into() } else { "Ready".into() },
                )
            }
            Item::TakeOver => action(
                "Import from FUNK 2 / Larp",
                "Import",
                "Goes on with a copy of the saves, the settings and the keys from a FUNK 2 / Larp folder on this PC: Import, then choose its folder. A window asks before anything of yours here makes room for them; it is kept in the folder before-fidelity then. Nothing in the source folder is changed. An install near this folder, or where its installer puts it, was looked for at the first start already.".into(),
                "Saves, settings and keys from a folder of your choice.".into(),
                Tone::Dim,
                false,
                String::new(),
            ),
            Item::Folder(i) => {
                let named = self.env_value(FOLDER_KEYS[i]);
                let word = named.is_none();
                let path = self.folder_path(i).map(|p| p.display().to_string()).unwrap_or_default();
                let shown = if word { "Default".to_owned() } else { short(&path, 48) };
                let about = match i {
                    0 => "What can be made again: the programs compiled for the card, unpacked textures (up to 15 GB). The first start in a new folder compiles everything once more. The old folder stays; you can delete it.",
                    _ => "Your saves and settings. In another folder a copy of them is made there; the old folder stays as it is.",
                };
                Row {
                    item,
                    label: FOLDER_LABELS[i].into(),
                    value: shown.clone(),
                    control: Control::Folder { i, word, shown },
                    about: format!("{path}. {about} ({}, a line of env.ini.)", FOLDER_KEYS[i]),
                    effect: short(&path, 70),
                    tone: Tone::Dim,
                    fixed: false,
                    is_default: word,
                }
            }
            Item::PlayX | Item::PlayS => {
                let s = item == Item::PlayS;
                let ready = self.ready();
                action(
                    if s { "Play as Series S" } else { "Play as Series X" },
                    "Play",
                    format!(
                        "Starts bin\\FUNK.exe as START.cmd does, without a console. The game sees a Series {}{}. The launcher minimises and comes back when the game ends.",
                        if s { 'S' } else { 'X' },
                        if s { " (less memory, the Series S's picture)" } else { "" },
                    ),
                    match &ready {
                        Ok(_) => "Ready. The log is logs\\play.log, written anew at each start.".into(),
                        Err(e) => capital(e),
                    },
                    if ready.is_ok() { Tone::Now } else { Tone::Fixed },
                    ready.is_err(),
                    if self.game_running { "Running\u{2026}".into() } else { "Play".into() },
                )
            }
            Item::SkipIntro => Row {
                item,
                label: "Skip intro".into(),
                value: if self.skip_intro { "On".into() } else { "Off".into() },
                control: Control::Toggle(self.skip_intro),
                about: "Starts at the game's menus, past its intro video (-skipToIIS, as START.cmd does). Off: the intro plays.".into(),
                effect: "For each start from here.".into(),
                tone: Tone::Dim,
                fixed: false,
                is_default: self.skip_intro,
            },
            Item::Logs => action(
                "Logs folder",
                "Open",
                "The logs folder beside the launcher: play.log of the last start.".into(),
                "Opens it in Explorer.".into(),
                Tone::Dim,
                false,
                "logs".into(),
            ),
            Item::ZipLogs => action(
                "Logs for a bug report",
                "Zip",
                "The logs, the crashes and your settings files in one zip in the logs folder. Nothing is sent anywhere; your Windows user folder's name is taken out.".into(),
                "Makes a zip in the logs folder and shows it.".into(),
                Tone::Dim,
                false,
                String::new(),
            ),
            Item::EnvIni => action(
                "Switches file",
                "Open",
                "env.ini beside the launcher: LARP_ switches for the game, one LARP_NAME = value a line; they count more than anything else (docs\\SWITCHES.md has them all). Opens it (made when missing).".into(),
                if self.paths.env.is_file() { "Opens in the text editor.".into() } else { "Not made yet: makes it and opens it.".into() },
                Tone::Dim,
                false,
                "env.ini".into(),
            ),
            Item::Log => action(
                "Log",
                "Open",
                "logs\\play.log in the launcher's folder: what the game's program says as it runs, written anew at each start.".into(),
                if self.paths.log.is_file() { "Opens in the text editor.".into() } else { "Not written yet.".into() },
                Tone::Dim,
                false,
                "logs\\play.log".into(),
            ),
            Item::BuildShaders => {
                let running = matches!(self.job, Some((Job::Shaders, _)));
                let pack = self.pack();
                let size = std::fs::metadata(&pack).ok().filter(|m| m.is_file()).map(|m| m.len());
                let (button, value, effect, tone, fixed) = if running {
                    (
                        "Stop",
                        self.progress.as_ref().map_or_else(|| "Building\u{2026}".into(), |(_, far)| far.clone()),
                        "Building bin\\render.pack via bin\\shadermaker.exe\u{2026}".into(),
                        Tone::Now,
                        false,
                    )
                } else if let Some(bytes) = size {
                    (
                        "Rebuild",
                        format!("Ready ({})", format_size(bytes)),
                        "bin\\render.pack is ready. Click Rebuild after a game or shader update.".into(),
                        Tone::Now,
                        false,
                    )
                } else if self.paths.shadermaker.is_file() {
                    (
                        "Build Native Shaders",
                        "Missing".into(),
                        "bin\\render.pack is missing. Click to build native shaders from your copy of the game.".into(),
                        Tone::Fixed,
                        true,
                    )
                } else {
                    (
                        "Build Native Shaders",
                        "Missing".into(),
                        "bin\\render.pack and bin\\shadermaker.exe are missing: run SETUP.cmd.".into(),
                        Tone::Fixed,
                        true,
                    )
                };
                action(
                    "Native shaders",
                    button,
                    "Builds native PC shaders (bin\\render.pack) from your copy of the game using bin\\shadermaker.exe. Required before playing; can be rebuilt at any time. Log: launcher-data\\shadermaker.log.".into(),
                    effect,
                    tone,
                    fixed,
                    value,
                )
            }
            Item::CompileAll => {
                let running = matches!(self.job, Some((Job::Compile, _)));
                let ready = self.has_pipeline_list();
                action(
                    "Pre-compile pipelines",
                    if running { "Stop" } else { "Compile" },
                    "Compiles every pipeline the engine is known to draw with, on all threads, before you play. On a fresh install, just click Play — FUNK 3 compiles & caches pipelines automatically. Use Compile later to re-warm your cache after a GPU driver update. Log: logs\\compile.log.".into(),
                    if running {
                        "The game cannot be played meanwhile.".into()
                    } else if !ready {
                        "Fresh install? Just click Play \u{2014} pipelines compile automatically on first launch.".into()
                    } else {
                        "Long, once: fewer hitches while playing.".into()
                    },
                    if running { Tone::Now } else { Tone::Dim },
                    false,
                    self.progress.as_ref().filter(|_| running).map_or(String::new(), |(_, far)| far.clone()),
                )
            }
            Item::Preset(i) => {
                let p = &PRESETS[i];
                let best = self.pc.as_ref().and_then(|pc| presets::for_card(pc.vram_mb)) == Some(i);
                let effect = if best { format!("Best for this card. {}", p.about) } else { p.about.to_owned() };
                let mut about = format!("{} Sets the quality settings below, and puts the others back to their defaults:", p.about);
                for (k, v) in p.options {
                    about += &format!("\n{}: {v} MB", ini::extra(k).map_or(*k, |e| e.label));
                }
                for (k, v) in p.game {
                    about += &format!("\n{}: {}", game::ROWS.iter().find(|r| r.key == *k).map_or(*k, |r| r.label), game::shown(k, v));
                }
                if p.options.is_empty() && p.game.is_empty() {
                    about += "\nnone: every quality setting at its default";
                }
                let tone = if best { Tone::Now } else { Tone::Dim };
                action(p.name, "Apply", about, effect, tone, false, String::new())
            }
            _ => {
                let (key, values) = self.choices(item).expect("a choice row");
                let now = self.ini.get(key);
                let at = self.at(item).unwrap_or(0);
                let default_at = values.iter().position(|c| c.0.eq_ignore_ascii_case(ini::default_of(key)));
                let bad = ini::check(key, &now);
                let over = self.counts_over(item);
                let effect = match (&bad, over) {
                    (Some(b), _) => capital(b),
                    (None, Some(name)) => format!("{name} in env.ini counts over this."),
                    (None, None) => later.to_owned(),
                };
                let style = style_of(key, &values);
                Row {
                    item,
                    label: ini::extra(key).map_or(key, |e| e.label).into(),
                    value: values[at].1.clone(),
                    control: Control::Choice { key, values, at, default_at, style },
                    about: self.ini.help(key),
                    effect,
                    tone: if bad.is_some() || over.is_some() { Tone::Fixed } else { Tone::Later },
                    fixed: bad.is_some(),
                    is_default: now.eq_ignore_ascii_case(ini::default_of(key)),
                }
            }
        }
    }
}

/// How a choice row of `key` with `values` is drawn.
pub(crate) fn style_of(key: &str, values: &[(String, String)]) -> Style {
    if key == "frame_rate" {
        return Style::Rate;
    }
    if let [a, b] = values {
        match (&*a.1, &*b.1) {
            ("Off", "On") => return Style::Switch { on: 1 },
            ("On", "Off") => return Style::Switch { on: 0 },
            _ => {}
        }
    }
    if SLIDERS.contains(&key) {
        return Style::Slider;
    }
    let total: usize = values.iter().map(|v| v.1.chars().count()).sum();
    if values.len() <= 4 && total <= 30 && values.iter().all(|v| v.1.chars().count() <= 13) {
        return Style::Segments;
    }
    Style::Dropdown
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_option_row_has_its_line() {
        for it in PAGES.iter().flat_map(|p| p.items()) {
            let key = match it {
                Item::Folder(i) => FOLDER_KEYS[i],
                Item::Extra(i) => ini::EXTRAS[i].key,
                _ => continue,
            };
            assert!(brief(key).is_some(), "{key}");
        }
        for (key, _) in BRIEFS {
            assert!(ini::extra(key).is_some() || FOLDER_KEYS.contains(key), "{key}");
        }
    }

    /// Each setting is in one place: no row twice, and none without a page but two for who compares.
    #[test]
    fn every_row_is_on_one_page() {
        let mut seen = std::collections::HashSet::new();
        for p in &PAGES {
            assert!(!p.blurb.is_empty(), "{}", p.name);
            for item in p.items() {
                assert!(seen.insert(item), "{item:?} is on two pages");
            }
        }
        for (i, row) in game::ROWS.iter().enumerate() {
            assert!(seen.contains(&Item::GameSet(i as u16)), "{} has no page", row.key);
        }
        for (i, of) in more::KEY_OPTIONS.iter().enumerate() {
            assert!(seen.contains(&Item::KeyOption(i as u8)), "{} has no page", of.name);
        }
        let without: Vec<_> = ini::EXTRAS.iter().enumerate().filter(|(i, _)| !seen.contains(&Item::Extra(*i))).map(|(_, e)| e.key).collect();
        assert_eq!(without, ["quad_branches", "fp16_full"]);
    }

    #[test]
    fn what_logs_say_is_understood() {
        let log = "2026-12-24T04:00:00Z  INFO PC renderer: compiling before play: 1200 of 5678 compiled in 3.4 minutes, 43 % of the work (1 ms expected, 2 on 16 threads), 7 of 9 were there, 0 cannot be; x\n\
                   2026-12-24T04:00:10Z  INFO something else\n";
        assert_eq!(how_far(log).as_deref(), Some("1200 of 5678, 43 %"));
        assert_eq!(how_far("nothing"), None);
        let log = "INFO Fidelity kept the player's things in E:\\Fidelity\\data\\7952987A; copied from there: saves (6 bytes), storage (4 bytes), settings.ini, menu_style.ini, controls.ini\n";
        assert_eq!(taken_over(log), Some(("E:\\Fidelity\\data\\7952987A".into(), "saves, settings, keys".into())));
        assert_eq!(taken_over("INFO Fidelity kept the player's things in E:\\x; copied from there: nothing\n"), Some(("E:\\x".into(), String::new())));
        assert_eq!(json_field("{\"name\": \"Hustler 3\", \"cpu\":\"avx2\"}", "cpu").as_deref(), Some("avx2"));
        assert_eq!((capital("no game chosen"), capital("bin\\render.pack is missing")), ("No game chosen".into(), "bin\\render.pack is missing".into()));
        assert_eq!(
            shader_how_far("starting\r1200 of 25905 programs (4%)\r14500 of 25905 programs (56%)").as_deref(),
            Some("14500 of 25905 programs (56%)")
        );
        assert_eq!(shader_how_far("no progress yet"), None);
        assert_eq!(format_size(512), "1 KB");
        assert_eq!(format_size(500 << 20), "500.0 MB");
        assert_eq!(format_size(2 << 30), "2.00 GB");
    }

    /// A look at the driver that began before the heap was raised says nothing any more, whether it has ended by then or not.
    #[test]
    fn what_was_seen_before_raising_is_old() {
        let dir = std::env::temp_dir().join(format!("hustler-launcher-old-look-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let mut l = Launcher::new(Some(dir.clone()), false);
        l.no_spawn = true;
        let low = heap::Room { has: 512 << 20, wants: 2 << 30 };
        l.heap = Heap::Room(low);
        let slow = l.heap_tx.clone();
        slow.send(Heap::Room(low)).unwrap();
        l.job = Some((Job::Heap, 0));
        l.job_ended(Job::Heap, 0);
        let _ = slow.send(Heap::Room(low));
        l.poll();
        assert_eq!(l.heap, Heap::Room(heap::Room { has: 2 << 30, ..low }));
        // One that begins now counts.
        l.heap_tx.send(Heap::Room(low)).unwrap();
        l.poll();
        assert_eq!(l.heap, Heap::Room(low));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_games_folder_is_read_in_every_form() {
        let dir = std::env::temp_dir().join(format!("hustler-launcher-game-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let game = dir.join("The game");
        std::fs::create_dir_all(&game).unwrap();
        let folder = game.display().to_string();
        for text in [format!("{folder}\r\n"), folder.clone(), format!("\u{feff}{folder}\\{PROGRAM}\r\n"), format!("\"{folder}\"\n")] {
            std::fs::write(dir.join("game-dir.txt"), &text).unwrap();
            assert_eq!(read_game(&dir.join("game-dir.txt")).as_deref(), Some(&*folder), "{text:?}");
        }
        assert!(resolve_game(&folder).unwrap_err().contains(PROGRAM));
        std::fs::write(game.join(PROGRAM), "x").unwrap();
        assert_eq!(resolve_game(&folder).unwrap(), game);
        // A version beside this one knows of it. (One folder deeper: it looks around the folder it is in as well, and other tests are beside this one.)
        let (old, new) = (dir.join("shelf").join("Old"), dir.join("shelf").join("New"));
        std::fs::create_dir_all(&old).unwrap();
        std::fs::create_dir_all(&new).unwrap();
        std::fs::remove_file(dir.join("game-dir.txt")).unwrap();
        assert_eq!(game_nearby(&new), None);
        std::fs::write(old.join("game-dir.txt"), format!("\u{feff}{folder}\\{PROGRAM}\r\n")).unwrap();
        assert_eq!(game_nearby(&new), Some(game));
        std::fs::write(dir.join("game-dir.txt"), "").unwrap();
        assert_eq!(read_game(&dir.join("game-dir.txt")), None);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn ray_reconstruction_comes_from_a_fidelity_beside_this_folder() {
        let shelf = std::env::temp_dir().join(format!("hustler-launcher-rr-{}", std::process::id())).join("shelf");
        let _ = std::fs::remove_dir_all(&shelf);
        let (root, fidelity) = (shelf.join("Fidelity-Hustler"), shelf.join("Larp"));
        let (here, there) = (root.join("bin").join("dlss"), fidelity.join("bin").join("dlss"));
        std::fs::create_dir_all(&here).unwrap();
        std::fs::create_dir_all(&there).unwrap();
        std::fs::write(there.join(RECONSTRUCTION), "Fidelity's").unwrap();
        let mut l = Launcher::new(Some(root.clone()), false);
        // Without NVIDIA's other libraries nobody wants it yet.
        l.take_reconstruction();
        assert!(!here.join(RECONSTRUCTION).exists());
        std::fs::write(here.join("nvngx_dlss.dll"), "CoinToss's").unwrap();
        l.no_spawn = true;
        l.take_reconstruction();
        assert!(!here.join(RECONSTRUCTION).exists());
        l.no_spawn = false;
        l.take_reconstruction();
        assert_eq!(std::fs::read_to_string(here.join(RECONSTRUCTION)).unwrap(), "Fidelity's");
        assert!(l.note.as_ref().is_some_and(|(text, ..)| text.contains("was copied from") && text.contains("Larp")), "{:?}", l.note.as_ref().map(|n| &n.0));
        assert_eq!(std::fs::read_dir(&here).unwrap().count(), 2);
        // What is here stays.
        std::fs::write(there.join(RECONSTRUCTION), "a newer one").unwrap();
        l.take_reconstruction();
        assert_eq!(std::fs::read_to_string(here.join(RECONSTRUCTION)).unwrap(), "Fidelity's");
        let _ = std::fs::remove_dir_all(shelf.parent().unwrap());
    }
}
