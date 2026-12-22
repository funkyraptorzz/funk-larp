//! The Funk Launcher's commands. The page only names things (a setting, a
//! fork, a listed backup); paths and process arguments are decided here.

mod advanced;
mod config;
mod controls;
mod crash;
mod diagnostics;
#[cfg(windows)]
mod discord_rpc;
mod launch;
mod lens;
mod menu_style;
mod mods;
mod passport;
mod paths;
mod pcsetup;
mod playtime;
mod preflight;
mod process;
mod profiles;
mod release;
mod runtimes;
mod saves;
mod session;
mod shaders;
mod shortcut;
#[cfg(test)]
mod testutil;
mod updates;
mod vise;
mod window;

use std::collections::BTreeMap;
use std::fs;
use std::path::PathBuf;
use std::process::Child;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, MutexGuard, OnceLock};
use std::time::Duration;

use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Emitter, Manager, State};
use tauri_plugin_dialog::DialogExt;

use config::{FileKind, Ini};
use paths::{Env, Install};

/// What the launcher itself remembers, in `%APPDATA%\funk-larp\launcher.json`.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
struct Prefs {
    root: Option<PathBuf>,
    /// The console as older launchers kept it. `menu_style.ini` is the one the
    /// engine and F10 use (`menu_style`); this is only migrated there once and
    /// kept in step for an older launcher build.
    console: Option<String>,
    motion_paused: bool,
    bench_kit: Option<PathBuf>,
    bench_cmd: Option<PathBuf>,
    /// Close the launcher once Play has started the game (frees WebView2's RAM
    /// and CPU while playing); on unless turned off.
    close_on_play: session::On,
}

impl Prefs {
    fn console(&self) -> &'static str {
        match self.console.as_deref() {
            Some("series-s") => "series-s",
            _ => "series-x",
        }
    }
}

/// The two files as they were before the last change, for Undo.
struct Undo {
    files: Vec<(PathBuf, Option<Vec<u8>>)>,
    console: Option<String>,
}

struct App {
    env: Env,
    prefs: Mutex<Prefs>,
    /// Held while files change or the game starts, so they never overlap.
    work: Mutex<Option<Undo>>,
    /// The game was started and its script has not ended.
    launched: AtomicBool,
    /// A Prepare Shaders run (`launch-funk.ps1 -Preload`) has not ended.
    preparing: AtomicBool,
    /// PID of the active background Prepare Shaders PowerShell process (for cancellation).
    prep_pid: Mutex<Option<u32>>,
    /// How the last run ended, until the page dismisses it.
    last_exit: Mutex<Option<crash::Diagnosis>>,
    /// A runtime download or a release install is running.
    installing: AtomicBool,
    /// The primary GPU's PCI vendor, read once.
    vendor: OnceLock<Option<u32>>,
    /// Started by a Quick Play shortcut and the page has not asked yet.
    quick_play: AtomicBool,
    /// The window's last normal place, written when it closes.
    placement: window::Tracker,
    /// The FPS summary of the last finished session, until the page dismisses it.
    last_session: Mutex<Option<session::Summary>>,
}

impl App {
    fn nvidia(&self) -> bool {
        *self.vendor.get_or_init(|| preflight::gpu().map(|g| g.vendor_id)) == Some(preflight::NVIDIA)
    }

    fn prefs(&self) -> Prefs {
        self.prefs.lock().unwrap().clone()
    }

    fn update_prefs(&self, change: impl FnOnce(&mut Prefs)) -> Result<(), String> {
        let mut prefs = self.prefs.lock().unwrap();
        change(&mut prefs);
        let text = serde_json::to_vec_pretty(&*prefs).map_err(|e| e.to_string())?;
        config::write_atomic(&self.env.state_file(), &text)
    }

    fn install(&self) -> Result<Install, String> {
        let configured = std::env::var_os("FUNK_LAUNCHER_ROOT")
            .map(PathBuf::from)
            .filter(|p| paths::is_root(p))
            .or_else(|| self.prefs().root);
        let exe = std::env::current_exe().ok();
        paths::resolve_root(configured.as_deref(), exe.as_deref())
            .map(|root| Install::resolve(&root, &self.env))
            .ok_or_else(|| "Choose the FUNK install folder first".to_owned())
    }

    fn running(&self) -> bool {
        self.launched.load(Ordering::SeqCst)
            || self.preparing.load(Ordering::SeqCst)
            || process::game_running()
    }

    /// The console the next start uses: what `menu_style.ini` says (a value
    /// the engine does not know means Series X, as in the engine), else what
    /// an older launcher remembered, until it is migrated.
    fn console(&self, install: Option<&Install>) -> &'static str {
        match install.and_then(|i| menu_style::raw_console(&i.files().settings)) {
            Some(raw) => menu_style::parse(&raw).unwrap_or("series-x"),
            None => self.prefs().console(),
        }
    }

    fn work(&self) -> MutexGuard<'_, Option<Undo>> {
        self.work.lock().unwrap_or_else(|e| e.into_inner())
    }
}

/// The `options.ini` keys this install's script accepts, with its defaults.
fn script_defaults(install: &Install) -> BTreeMap<String, String> {
    fs::read_to_string(install.bin().join("launch-funk.ps1"))
        .map(|s| config::script_defaults(&s))
        .unwrap_or_default()
}

fn config_backups(install: &Install, kind: FileKind) -> PathBuf {
    match kind {
        FileKind::Options => install.root.join("launcher-backups"),
        FileKind::Settings => install.save_backups().join("config"),
    }
}

/// One-time repairs of what older launchers wrote, while the game is closed:
/// the `launcher.json` console moves into `menu_style.ini` when that has no
/// `console` line yet, and `RETIRED_VALUES` (an `xess` frame generator) go
/// back to default. Each file is backed up before it changes. Returns the
/// retired keys that were reset.
fn migrate(app: &App, install: &Install) -> Vec<String> {
    let _work = app.work();
    if app.running() {
        return Vec::new();
    }
    let files = install.files();
    let backups = config_backups(install, FileKind::Settings);
    if let Err(e) = menu_style::migrate(&files.settings, app.prefs().console.as_deref(), &backups) {
        eprintln!("console migration: {e}");
    }
    files
        .release_retired(&script_defaults(install), |kind| config_backups(install, kind))
        .unwrap_or_else(|e| {
            eprintln!("retired values: {e}");
            Vec::new()
        })
}

/// Applies changes to both files (and the console to `menu_style.ini`) and
/// remembers how all three were.
fn apply(app: &App, changes: &[(String, String)], console: Option<&str>) -> Result<(), String> {
    let mut undo = app.work();
    if app.running() {
        return Err("Close the game before changing settings".into());
    }
    let install = app.install()?;
    let defaults = script_defaults(&install);
    for (key, _) in changes {
        let needs_script =
            config::field(key).is_some_and(|f| f.file == FileKind::Options && !config::is_switch(f.key));
        if needs_script && !defaults.is_empty() && !defaults.contains_key(key) {
            return Err(format!("This build's launcher script does not know {key}"));
        }
    }
    if let Some(console) = console
        && menu_style::parse(console).is_none()
    {
        return Err("Unknown console profile".into());
    }
    let files = install.files();
    let menu = menu_style::path(&files.settings);
    let before = Undo {
        files: [&files.options, &files.settings, &menu]
            .map(|p| (p.clone(), fs::read(p).ok()))
            .into(),
        console: app.prefs().console,
    };
    files.apply(changes, &defaults, |kind| config_backups(&install, kind))?;
    *undo = Some(before);
    if let Some(console) = console {
        menu_style::write_console(
            &files.settings,
            console,
            &config_backups(&install, FileKind::Settings),
        )?;
        app.update_prefs(|p| p.console = Some(console.to_owned()))?;
    }
    Ok(())
}

#[derive(Serialize)]
struct Settings {
    fields: &'static [config::Field],
    /// Where a build may not know a setting: its `larp.exe` does not name it.
    engine_unknown: Vec<&'static str>,
    presets: &'static [config::Preset],
    values: BTreeMap<String, String>,
    unsupported: Vec<&'static str>,
    console: &'static str,
    preset: &'static str,
    can_undo: bool,
    /// Lines that would make the launch script stop.
    problems: Vec<String>,
    /// One-click graphics profiles, worded for this GPU.
    profiles: Vec<profiles::View>,
    /// The graphics profile that matches the files, else `custom`.
    profile: &'static str,
    /// Profiles use DLSS, Reflex and the MFG-Unlocker (else FSR).
    nvidia: bool,
    /// This build's engine ships XeSS.
    xess: bool,
    /// `bin\dlss\nvngx_dlssnr.dll` is there (DLSS 5 neural rendering).
    dlssnr: bool,
}

/// `settings.ini` keys only newer engines have: the key must be in this build's own table.
const ENGINE_ONLY: &[&str] = &[
    "frame_warp",
    "neural_rendering",
    "rr_raw",
    "draw_scale",
    "crowd_density",
    "traffic_density",
    // Build-dependent extras (`config::EXTRA_FIELDS`).
    "rain_fix",
    "nofilter_vignette",
    "nofilter_color",
    "nofilter_grain",
    "nofilter_lens",
    "hdr_peak_brightness",
    "hdr_black_level",
    "hdr_brightness",
];

#[derive(Serialize)]
struct Snapshot {
    version: &'static str,
    root: Option<PathBuf>,
    build: String,
    game_dir: Option<PathBuf>,
    game_ok: bool,
    running: bool,
    motion_paused: bool,
    data_dir: Option<PathBuf>,
    cache_dir: Option<PathBuf>,
    last_save: Option<saves::Item>,
    commands: Vec<String>,
    settings: Settings,
    error: Option<String>,
    /// Startup progress of a running game.
    progress: Option<crash::Progress>,
    /// How the last run ended, if it did not end cleanly.
    last_exit: Option<crash::Diagnosis>,
    installed_release: Option<String>,
    installing: bool,
    /// Settings an older launcher wrote with a value the engine does not have,
    /// put back to default (with a backup) by this snapshot.
    migrated: Vec<String>,
    /// A Prepare Shaders run is going on (`running` is then true as well).
    preparing: bool,
    /// This build's launch script has Prepare Shaders (`-Preload`).
    preload: bool,
    close_on_play: bool,
    /// The last finished session's summary, until dismissed.
    last_session: Option<session::Summary>,
    /// Total playtime, session count and last played, kept on disk.
    playtime: playtime::Tracker,
}

fn settings_of(app: &App, install: Option<&Install>) -> (Settings, Option<String>) {
    let mut settings = Settings {
        fields: config::all_fields(),
        engine_unknown: Vec::new(),
        presets: config::PRESETS,
        values: BTreeMap::new(),
        unsupported: Vec::new(),
        console: app.console(install),
        preset: "custom",
        can_undo: app.work().is_some(),
        problems: Vec::new(),
        profiles: profiles::views(app.nvidia()),
        profile: "custom",
        nvidia: app.nvidia(),
        xess: false,
        dlssnr: false,
    };
    let Some(install) = install else {
        return (settings, None);
    };
    settings.dlssnr = install.bin().join("dlss").join("nvngx_dlssnr.dll").is_file();
    let defaults = script_defaults(install);
    let files = install.files();
    if !defaults.is_empty() {
        settings.unsupported = config::all_fields()
            .iter()
            .filter(|f| f.file == FileKind::Options && !defaults.contains_key(f.key) && !config::is_switch(f.key))
            .map(|f| f.key)
            .collect();
        if let Ok(ini) = Ini::load(&files.options) {
            settings.problems = ini
                .entries()
                .filter(|(k, _)| {
                    let k = k.to_ascii_lowercase();
                    // The v1.6.2 script warns about and skips its dropped keys.
                    !defaults.contains_key(&k) && !config::IGNORED_KEYS.contains(&k.as_str())
                })
                .map(|(k, _)| format!("options.ini has a key the launch script rejects: {k}"))
                .collect();
        }
    }
    // A setting only newer builds have: the key must be in this build's own table.
    let exe = install.bin().join("larp.exe");
    settings.engine_unknown = ENGINE_ONLY
        .iter()
        .copied()
        .filter(|k| advanced::exe_knows_key(&exe, k) == Some(false))
        .collect();
    settings.xess = advanced::exe_knows_key(&exe, "libxess.dll") == Some(true);
    let error = match files.values(&defaults) {
        Ok(values) => {
            settings.preset = config::detect_preset(&values, settings.console);
            let skip: Vec<&str> = settings.unsupported.iter().chain(&settings.engine_unknown).copied().collect();
            settings.profile = profiles::detect(&values, settings.console, settings.nvidia, &skip);
            settings.values = values;
            None
        }
        Err(e) => Some(e),
    };
    (settings, error)
}

#[tauri::command(async)]
fn snapshot(app: State<'_, App>) -> Snapshot {
    let install = app.install();
    let error = install.as_ref().err().cloned();
    let install = install.ok();
    let migrated = install.as_ref().map(|i| migrate(&app, i)).unwrap_or_default();
    let (settings, settings_error) = settings_of(&app, install.as_ref());
    let game_dir = install.as_ref().and_then(|i| paths::read_game_dir(&i.root));
    let game_ok = install
        .as_ref()
        .zip(game_dir.as_ref())
        .is_some_and(|(i, g)| i.root.join(g).join(paths::GAME_EXE).is_file());
    Snapshot {
        version: env!("CARGO_PKG_VERSION"),
        root: install.as_ref().map(|i| i.root.clone()),
        build: install
            .as_ref()
            .and_then(|i| i.root.file_name())
            .map_or_else(
                || "no install".to_owned(),
                |n| n.to_string_lossy().into_owned(),
            ),
        game_dir,
        game_ok,
        running: app.running(),
        motion_paused: app.prefs().motion_paused,
        data_dir: install.as_ref().map(|i| i.data.clone()),
        cache_dir: install.as_ref().map(|i| i.cache.clone()),
        last_save: install
            .as_ref()
            .and_then(|i| saves::scan(i, &app.env).entries.into_iter().next()),
        commands: install
            .as_ref()
            .map(|i| launch::classic_commands(&i.root))
            .unwrap_or_default(),
        settings,
        error: error.or(settings_error),
        progress: (app.running() || app.preparing.load(Ordering::SeqCst))
            .then(|| current_progress(&app.env, app.preparing.load(Ordering::SeqCst))),
        last_exit: app
            .last_exit
            .lock()
            .ok()
            .and_then(|e| e.clone()),
        installed_release: install.as_ref().and_then(|i| release::installed_version(&i.root)),
        installing: app.installing.load(Ordering::SeqCst),
        migrated,
        preparing: app.preparing.load(Ordering::SeqCst),
        preload: install
            .as_ref()
            .and_then(|i| fs::read_to_string(i.bin().join("launch-funk.ps1")).ok())
            .is_some_and(|s| launch::script_has_preload(&s)),
        close_on_play: app.prefs().close_on_play.get(),
        last_session: app.last_session.lock().ok().and_then(|s| s.clone()),
        playtime: playtime::load(&app.env.funk_local()),
    }
}

fn current_progress(env: &Env, preparing: bool) -> crash::Progress {
    let path = if preparing {
        env.preload_log_file()
    } else {
        env.log_file()
    };
    let text = diagnostics::tail_bytes(&path, 256 * 1024).unwrap_or_default();
    let mut progress = crash::progress_from(&text);
    if preparing && progress.stage == "starting" {
        progress.message = "Starting background shader preparation".into();
    }
    progress
}

#[derive(Serialize)]
struct Preflight {
    gpu: Option<preflight::Gpu>,
    ram_bytes: Option<u64>,
    display: Option<preflight::Display>,
    dlls: Vec<preflight::Dll>,
    heap: preflight::ShaderHeap,
    recommended_heap_mb: Option<u32>,
    low_vram: bool,
    /// 4 GB or less, 5-6 GB or 7-8 GB, for the advice to give.
    vram_tier: Option<preflight::VramTier>,
    /// Runtime libraries the chosen settings need (DLSS chosen: nvngx_dlss.dll).
    needs: Vec<preflight::Need>,
}

/// The effective settings of an install, for checks that depend on them.
fn values_of(install: &Install) -> BTreeMap<String, String> {
    install.files().values(&script_defaults(install)).unwrap_or_default()
}

fn run_preflight(app: &App) -> Preflight {
    let gpu = preflight::gpu();
    let install = app.install().ok();
    let vendor = gpu.as_ref().map(|g| g.vendor_id);
    let _ = app.vendor.set(vendor);
    let dlls = install
        .as_ref()
        .map(|i| preflight::check_dlls(&i.bin(), vendor))
        .unwrap_or_default();
    let needs = install
        .as_ref()
        .map(|i| preflight::feature_needs(&i.bin(), &values_of(i)))
        .unwrap_or_default();
    let heap = match &install {
        Some(i) if vendor == Some(preflight::NVIDIA) && !app.running() => {
            preflight::shader_heap(&i.bin())
        }
        _ => preflight::ShaderHeap::default(),
    };
    Preflight {
        recommended_heap_mb: gpu
            .as_ref()
            .and_then(|g| preflight::recommended_heap(g, &heap)),
        low_vram: gpu.as_ref().is_some_and(preflight::low_vram),
        vram_tier: gpu.as_ref().and_then(preflight::vram_tier),
        needs,
        ram_bytes: preflight::ram_bytes(),
        display: preflight::display(),
        dlls,
        heap,
        gpu,
    }
}

#[tauri::command(async)]
fn preflight_check(app: State<'_, App>) -> Preflight {
    run_preflight(&app)
}

#[tauri::command(async)]
fn set_setting(app: State<'_, App>, key: String, value: String) -> Result<(), String> {
    apply(&app, &[(key, value)], None)
}

#[tauri::command(async)]
fn set_console(app: State<'_, App>, console: String) -> Result<(), String> {
    if menu_style::parse(&console).is_none() {
        return Err("Unknown console profile".into());
    }
    // Written to menu_style.ini, where F10 and the engine read it, with a
    // backup and an Undo like any other change.
    apply(&app, &[], Some(console.as_str()))
}

#[tauri::command(async)]
fn apply_preset(app: State<'_, App>, id: String) -> Result<(), String> {
    let preset = config::PRESETS
        .iter()
        .find(|p| p.id == id)
        .ok_or("Unknown preset")?;
    let supported = script_defaults(&app.install()?);
    // Older scripts lack some keys; the preset sets the ones they know.
    let changes: Vec<(String, String)> = preset
        .values
        .iter()
        .filter(|(k, _)| {
            supported.is_empty()
                || config::field(k)
                    .is_none_or(|f| f.file == FileKind::Settings || supported.contains_key(*k))
        })
        .map(|(k, v)| (k.to_string(), v.to_string()))
        .collect();
    apply(&app, &changes, Some(preset.console))
}

/// Applies a graphics profile in one change (one backup, one Undo). Keys this
/// build does not have are left out and named in the answer.
#[tauri::command(async)]
fn apply_graphics_profile(app: State<'_, App>, id: String) -> Result<Vec<&'static str>, String> {
    let profile = profiles::find(&id).ok_or("Unknown graphics profile")?;
    let (settings, _) = settings_of(&app, Some(&app.install()?));
    let mut skipped = Vec::new();
    let mut changes = Vec::new();
    for (key, value) in profile.changes(app.nvidia()) {
        if settings.unsupported.contains(&key) || settings.engine_unknown.contains(&key) {
            skipped.push(key);
        } else {
            changes.push((key.to_owned(), value.to_owned()));
        }
    }
    apply(&app, &changes, Some(profile.console))?;
    Ok(skipped)
}

/// True once, when this start came from a Quick Play shortcut.
#[tauri::command]
fn take_quick_play(app: State<'_, App>) -> bool {
    app.quick_play.swap(false, Ordering::SeqCst)
}

/// Puts a "Funk 2 Quick Play" shortcut on the desktop. Returns its path.
#[tauri::command(async)]
fn create_quick_play_shortcut() -> Result<PathBuf, String> {
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    shortcut::create(&exe)
}

#[tauri::command(async)]
fn reset_settings(app: State<'_, App>) -> Result<(), String> {
    let defaults = script_defaults(&app.install()?);
    // Folder settings are left alone: resetting them would point the game away from saves.
    let changes: Vec<(String, String)> = config::all_fields()
        .iter()
        .filter(|f| !f.free)
        .filter(|f| {
            f.file == FileKind::Settings || defaults.is_empty() || defaults.contains_key(f.key) || config::is_switch(f.key)
        })
        .map(|f| (f.key.to_owned(), config::default_of(f, &defaults)))
        .collect();
    apply(&app, &changes, None)
}

/// Puts one settings tab back to its defaults. The save and cache folders stay
/// (moving them would point the game away from its saves); the Advanced tab
/// also covers the engine groups listed under it.
#[tauri::command(async)]
fn reset_tab(app: State<'_, App>, tab: u8) -> Result<(), String> {
    let groups: &[u8] = match tab {
        0..=3 => &[tab],
        4 => &[4, advanced::GROUP_ENGINE, advanced::GROUP_UNTESTED],
        _ => return Err("Unknown settings tab".into()),
    };
    let defaults = script_defaults(&app.install()?);
    let changes: Vec<(String, String)> = config::all_fields()
        .iter()
        .filter(|f| groups.contains(&f.group) && !matches!(f.key, "data_dir" | "cache_dir"))
        .filter(|f| {
            f.file == FileKind::Settings || defaults.is_empty() || defaults.contains_key(f.key) || config::is_switch(f.key)
        })
        .map(|f| (f.key.to_owned(), config::default_of(f, &defaults)))
        .collect();
    apply(&app, &changes, None)
}

/// The two community links. The page names one; the address is fixed here.
const LINKS: [(&str, &str); 2] = [
    ("discord", "https://discord.gg/dvuUxj8F7"),
    ("kofi", "https://ko-fi.com/funkyraptorz"),
];

#[tauri::command(async)]
fn open_link(which: String) -> Result<(), String> {
    let (_, url) = LINKS
        .iter()
        .find(|(name, _)| *name == which)
        .ok_or("Unknown link")?;
    std::process::Command::new("explorer.exe")
        .arg(url)
        .spawn()
        .map(drop)
        .map_err(|e| e.to_string())
}

#[tauri::command(async)]
fn undo_settings(app: State<'_, App>) -> Result<(), String> {
    let mut undo = app.work();
    if app.running() {
        return Err("Close the game before changing settings".into());
    }
    let last = undo.take().ok_or("Nothing to undo")?;
    for (path, bytes) in last.files {
        match bytes {
            Some(bytes) if fs::read(&path).ok().as_ref() != Some(&bytes) => {
                config::write_atomic(&path, &bytes)?
            }
            Some(_) => {}
            // The change made this file.
            None if path.is_file() => fs::remove_file(&path).map_err(|e| e.to_string())?,
            None => {}
        }
    }
    app.update_prefs(|p| p.console = last.console)
}

fn ini_path(app: &App, file: FileKind) -> Result<PathBuf, String> {
    Ok(app.install()?.files().path(file).to_path_buf())
}

fn kind_of(name: &str) -> Result<FileKind, String> {
    match name {
        "options" => Ok(FileKind::Options),
        "settings" => Ok(FileKind::Settings),
        _ => Err("Unknown file".into()),
    }
}

#[tauri::command(async)]
fn read_ini(app: State<'_, App>, file: String) -> Result<String, String> {
    Ini::load(&ini_path(&app, kind_of(&file)?)?).map(|i| i.text())
}

#[tauri::command(async)]
fn export_ini(
    handle: AppHandle,
    app: State<'_, App>,
    file: String,
) -> Result<Option<PathBuf>, String> {
    let kind = kind_of(&file)?;
    let text = Ini::load(&ini_path(&app, kind)?)?.text();
    let Some(dest) = handle
        .dialog()
        .file()
        .set_file_name(format!("{file}.ini"))
        .add_filter("INI", &["ini"])
        .blocking_save_file()
    else {
        return Ok(None);
    };
    let dest = dest.into_path().map_err(|e| e.to_string())?;
    config::write_atomic(&dest, text.as_bytes())?;
    Ok(Some(dest))
}

/// Takes the values the launcher knows from chosen INI files. Comments, other
/// keys and paths in them are not taken.
#[tauri::command(async)]
fn import_ini(handle: AppHandle, app: State<'_, App>) -> Result<Option<String>, String> {
    let Some(picked) = handle
        .dialog()
        .file()
        .add_filter("INI", &["ini"])
        .blocking_pick_files()
    else {
        return Ok(None);
    };
    let mut changes = Vec::new();
    let mut skipped = 0;
    for file in picked {
        let path = file.into_path().map_err(|e| e.to_string())?;
        if fs::metadata(&path).map_or(true, |m| m.len() > 1 << 20) {
            return Err("Choose INI files up to 1 MB".into());
        }
        for (key, value) in Ini::load(&path)?.entries() {
            let key = key.to_ascii_lowercase();
            let value = value.to_ascii_lowercase();
            match config::field(&key) {
                Some(f) if config::accepts(f, &value) => changes.push((key, value)),
                Some(_) => skipped += 1,
                None => {}
            }
        }
    }
    if changes.is_empty() {
        return Err("No supported values found".into());
    }
    let supported = script_defaults(&app.install()?);
    let count = changes.len();
    changes.retain(|(k, _)| {
        supported.is_empty()
            || config::field(k)
                .is_none_or(|f| f.file == FileKind::Settings || supported.contains_key(k))
    });
    skipped += count - changes.len();
    apply(&app, &changes, None)?;
    Ok(Some(format!(
        "Loaded {} settings, skipped {skipped}",
        changes.len()
    )))
}

fn pick_folder(handle: &AppHandle, title: &str) -> Option<PathBuf> {
    handle
        .dialog()
        .file()
        .set_title(title)
        .blocking_pick_folder()?
        .into_path()
        .ok()
}

#[tauri::command(async)]
fn choose_root(handle: AppHandle, app: State<'_, App>) -> Result<bool, String> {
    let Some(dir) = pick_folder(&handle, "Choose the FUNK install folder") else {
        return Ok(false);
    };
    let dir = match dir.file_name() {
        Some(n) if n.eq_ignore_ascii_case("bin") && !paths::is_root(&dir) => {
            dir.parent().map(PathBuf::from).unwrap_or(dir)
        }
        _ => dir,
    };
    if !paths::is_root(&dir) {
        return Err("That folder has no bin\\larp.exe or bin\\launch-funk.ps1".into());
    }
    let mut undo = app.work();
    *undo = None;
    app.update_prefs(|p| p.root = Some(dir))?;
    Ok(true)
}

#[tauri::command(async)]
fn choose_game_dir(handle: AppHandle, app: State<'_, App>) -> Result<bool, String> {
    let install = app.install()?;
    let Some(dir) = pick_folder(&handle, "Choose the game folder") else {
        return Ok(false);
    };
    paths::write_game_dir(&install.root, &dir)?;
    Ok(true)
}

#[derive(Clone, Serialize)]
struct GameState {
    running: bool,
    exit_code: Option<i32>,
}

/// AMD's PCI vendor id.
const AMD: u32 = 0x1002;

/// Remembers how the game ended, so the page can explain it.
fn record_exit(app: &App, code: i32) {
    let log = diagnostics::tail_bytes(&app.env.log_file(), 256 * 1024).unwrap_or_default();
    let log = diagnostics::redact(&log, &app.env.user_profile);
    // For the AMD compiler-guard banner: the driver and warm-bad.txt.
    let (driver, warm_bad) = if log.contains("amdxc64.dll") {
        (
            preflight::gpu()
                .filter(|g| g.vendor_id == AMD)
                .map(|g| g.driver)
                .unwrap_or_default(),
            app.install().map_or(0, |i| diagnostics::warm_bad_count(&i.cache)),
        )
    } else {
        (String::new(), 0)
    };
    let diagnosis = crash::diagnose_with(code, &log, &driver, warm_bad);
    if let Ok(mut last) = app.last_exit.lock() {
        *last = (!diagnosis.clean).then_some(diagnosis);
    }
}

/// Waits for a started script and tells the page how it ended.
fn watch_child(handle: AppHandle, mut child: Child, build: String, started: std::time::SystemTime) {
    std::thread::spawn(move || {
        let exit_code = child.wait().ok().and_then(|s| s.code());
        let app = handle.state::<App>();
        app.launched.store(false, Ordering::SeqCst);
        if let Some(code) = exit_code {
            record_exit(&app, code);
        }
        let summary = session::summarize_file(&app.env.log_file(), &build, Some(session::millis(started)));
        if summary.is_some() {
            *app.last_session.lock().unwrap_or_else(|e| e.into_inner()) = summary;
        }
        launch::record_playtime(&app.env.funk_local(), started);
        let _ = handle.emit(
            "game-state",
            GameState {
                running: process::game_running(),
                exit_code,
            },
        );
    });
}

#[tauri::command(async)]
fn launch_game(handle: AppHandle, app: State<'_, App>) -> Result<(), String> {
    let _work = app.work();
    if app.running() {
        return Err("The game is already running".into());
    }
    let install = app.install()?;
    let defaults = script_defaults(&install);
    let files = install.files();
    // F10 settings an older launcher locked through options.ini move to
    // settings.ini, so the script sets no LARP_* variable that pins them.
    files.release_env_locks(&defaults, |kind| config_backups(&install, kind))?;
    files.release_retired(&defaults, |kind| config_backups(&install, kind))?;
    // The console is not passed as -SeriesS: that pins it for the run and locks
    // the console switch in F10. The engine reads it from menu_style.ini, where
    // an older launcher.json choice is moved first if the file has none.
    menu_style::migrate(
        &files.settings,
        app.prefs().console.as_deref(),
        &config_backups(&install, FileKind::Settings),
    )?;
    let values = files.values(&defaults)?;
    let started = std::time::SystemTime::now();
    let child = launch::start(&install, &values)?;
    app.launched.store(true, Ordering::SeqCst);
    // A session left over by an earlier close-on-play is out of date now.
    session::clear(&app.env.funk_local());
    *app.last_session.lock().unwrap_or_else(|e| e.into_inner()) = None;
    let build = install.root.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    if app.prefs().close_on_play.get() {
        close_when_game_runs(handle.clone(), session::Pending::new(&build, started));
    }
    let _ = handle.emit(
        "game-state",
        GameState {
            running: true,
            exit_code: None,
        },
    );
    watch_child(handle.clone(), child, build, started);
    #[cfg(windows)]
    discord_presence(handle.clone());
    Ok(())
}

/// Discord Rich Presence while the game runs, in its own thread. Fails
/// silently (and stops) when Discord is not open or the game has closed.
#[cfg(windows)]
fn discord_presence(handle: AppHandle) {
    std::thread::spawn(move || {
        let app = handle.state::<App>();
        discord_rpc::run_until(|| !app.running());
    });
}

/// Close-on-play (after Victory Bogdy Launcher 2.1.0): once a second, for up
/// to five minutes, asks whether the game runs. When it does, the session is
/// saved to disk and the launcher exits; the game, in its own console, goes
/// on. A start that ends first (it failed) keeps the launcher open with its
/// usual crash help.
fn close_when_game_runs(handle: AppHandle, pending: session::Pending) {
    std::thread::spawn(move || {
        let app = handle.state::<App>();
        let ended = || !app.launched.load(Ordering::SeqCst);
        let found = session::watch_for_game(
            process::game_running,
            ended,
            session::DETECT_EVERY,
            session::DETECT_FOR,
            std::thread::sleep,
        );
        // Turned off in the meantime: stay open.
        if found != session::Watch::Started || !app.prefs().close_on_play.get() {
            return;
        }
        let dir = app.env.funk_local();
        // Without the saved session its summary would be lost: then stay open.
        if session::save(&dir, &pending).is_err() {
            return;
        }
        if ended() {
            // The game closed in that very moment: watch_child keeps its summary.
            session::clear(&dir);
            return;
        }
        // Closed like the user would (the window's place is saved on close);
        // the last window closing ends the launcher.
        let windows = handle.webview_windows();
        if windows.is_empty() {
            handle.exit(0);
        }
        for window in windows.values() {
            if window.close().is_err() {
                handle.exit(0);
            }
        }
    });
}

/// At startup: the session of a game the launcher closed over, summarized
/// once the game has closed (asked every 3 s while it still runs).
fn pick_up_session(handle: AppHandle) {
    std::thread::spawn(move || {
        let app = handle.state::<App>();
        let dir = app.env.funk_local();
        let Some(pending) = session::load(&dir) else { return };
        session::wait_until_closed(process::game_running, session::CLOSED_EVERY, std::thread::sleep);
        // A new Play from this launcher replaced the session meanwhile.
        if session::load(&dir).as_ref() != Some(&pending) {
            return;
        }
        session::clear(&dir);
        launch::record_playtime(
            &dir,
            std::time::UNIX_EPOCH + std::time::Duration::from_millis(pending.started),
        );
        let summary = session::summarize_file(&app.env.log_file(), &pending.build, Some(pending.started));
        if summary.is_some() {
            *app.last_session.lock().unwrap_or_else(|e| e.into_inner()) = summary;
            let _ = handle.emit("session-summary", ());
        }
    });
}

#[tauri::command(async)]
fn dismiss_session(app: State<'_, App>) {
    *app.last_session.lock().unwrap_or_else(|e| e.into_inner()) = None;
}

#[tauri::command(async)]
fn set_close_on_play(app: State<'_, App>, on: bool) -> Result<(), String> {
    app.update_prefs(|p| p.close_on_play = session::On::new(on))
}

/// Runs a `.cmd` of the install: a classic launcher, setup or a fix.
#[tauri::command(async)]
fn run_command_file(handle: AppHandle, app: State<'_, App>, name: String) -> Result<(), String> {
    let _work = app.work();
    if app.running() {
        return Err("Close the game first".into());
    }
    let mut child = launch::run_cmd(&app.install()?.root, &name)?;
    std::thread::spawn(move || {
        let _ = child.wait();
        let _ = handle.emit("checks-changed", ());
    });
    Ok(())
}

#[tauri::command(async)]
fn scan_saves(app: State<'_, App>) -> Result<saves::Scan, String> {
    Ok(saves::scan(&app.install()?, &app.env))
}

#[tauri::command(async)]
fn backup_saves(app: State<'_, App>) -> Result<String, String> {
    let _work = app.work();
    saves::backup(&app.install()?, app.running())
}

#[tauri::command(async)]
fn import_saves(app: State<'_, App>, fork: String) -> Result<Option<String>, String> {
    let mut undo = app.work();
    let backup = saves::import(&app.install()?, &app.env, &fork, app.running())?;
    // Undo would put the old settings.ini into the imported set.
    *undo = None;
    Ok(backup)
}

#[tauri::command(async)]
fn restore_saves(app: State<'_, App>, id: String) -> Result<Option<String>, String> {
    let mut undo = app.work();
    let backup = saves::restore(&app.install()?, &id, app.running())?;
    *undo = None;
    Ok(backup)
}

#[derive(Serialize)]
struct Diagnostics {
    cache: diagnostics::Cache,
    log: String,
    bench: diagnostics::Bench,
    bench_cmd: Option<PathBuf>,
    /// The Support Fingerprint block, ready to paste.
    fingerprint: String,
}

/// What support asks first, from files and the adapter only (no driver
/// queries that can take seconds): console, warm-up and wait modes, the
/// cache, `warm-bad.txt`, missing runtimes and conflicting settings.
fn fingerprint(app: &App, install: &Install, cache: &diagnostics::Cache) -> diagnostics::Fingerprint {
    let values = values_of(install);
    let gpu = preflight::gpu();
    let bin = install.bin();
    let mut missing: Vec<String> = preflight::check_dlls(&bin, gpu.as_ref().map(|g| g.vendor_id))
        .into_iter()
        .filter(|d| d.required && !d.present)
        .map(|d| d.path.to_owned())
        .collect();
    missing.extend(
        preflight::feature_needs(&bin, &values)
            .into_iter()
            .filter(|n| !n.present)
            .map(|n| format!("{} ({} = {})", n.path, n.key, n.value)),
    );
    let (settings, _) = settings_of(app, Some(install));
    let mut conflicts = diagnostics::conflicts(&values, app.nvidia());
    conflicts.extend(settings.problems);
    let value = |k: &str| values.get(k).cloned().unwrap_or_else(|| "default".into());
    diagnostics::Fingerprint {
        console: settings.console.to_owned(),
        warm_mode: value("warm_mode"),
        shader_wait: value("shader_wait"),
        warm_manifest: cache.warm_manifest,
        pipeline_bytes: cache.pipeline_bytes,
        warm_bad: diagnostics::warm_bad_count(&install.cache),
        missing_runtimes: missing,
        conflicts,
        gpu: gpu.as_ref().map(|g| g.name.clone()).unwrap_or_default(),
        driver: gpu.map(|g| g.driver).unwrap_or_default(),
        build: install.root.file_name().unwrap_or_default().to_string_lossy().into_owned(),
    }
}

#[tauri::command(async)]
fn diagnostics_report(app: State<'_, App>) -> Diagnostics {
    let prefs = app.prefs();
    let install = app.install().ok();
    let cache = install
        .as_ref()
        .map(|i| diagnostics::cache(&i.cache))
        .unwrap_or_default();
    let fingerprint = install
        .as_ref()
        .map(|i| fingerprint(&app, i, &cache).text())
        .unwrap_or_default();
    Diagnostics {
        cache,
        log: diagnostics::log_tail(&app.env, 200),
        bench: diagnostics::bench(prefs.bench_kit.as_deref(), &app.env),
        bench_cmd: prefs.bench_cmd,
        fingerprint,
    }
}

#[tauri::command(async)]
fn export_support_zip(app: State<'_, App>) -> Result<PathBuf, String> {
    let install = app.install()?;
    let check = run_preflight(&app);
    let print = fingerprint(&app, &install, &diagnostics::cache(&install.cache)).text();
    let summary = format!(
        "Funk Launcher {}\n{print}\nBuild folder: {}\nConsole: {}\n{}\n",
        env!("CARGO_PKG_VERSION"),
        install
            .root
            .file_name()
            .unwrap_or_default()
            .to_string_lossy(),
        app.console(Some(&install)),
        serde_json::to_string_pretty(&check).map_err(|e| e.to_string())?,
    );
    let path = diagnostics::support_zip(&install, &app.env, &summary)?;
    if let Some(dir) = path.parent() {
        let _ = process::open_folder(dir);
    }
    Ok(path)
}

#[tauri::command(async)]
fn choose_bench_command(handle: AppHandle, app: State<'_, App>) -> Result<bool, String> {
    let Some(file) = handle
        .dialog()
        .file()
        .add_filter("Command file", &["cmd"])
        .blocking_pick_file()
    else {
        return Ok(false);
    };
    let path = file.into_path().map_err(|e| e.to_string())?;
    if !path
        .extension()
        .is_some_and(|x| x.eq_ignore_ascii_case("cmd"))
    {
        return Err("Choose a .cmd file".into());
    }
    app.update_prefs(|p| p.bench_cmd = Some(path))?;
    Ok(true)
}

#[tauri::command(async)]
fn choose_bench_kit(handle: AppHandle, app: State<'_, App>) -> Result<bool, String> {
    let Some(dir) = pick_folder(&handle, "Choose the activity-bench-kit folder") else {
        return Ok(false);
    };
    if diagnostics::find_kit(Some(&dir), &app.env).as_ref() != Some(&dir) {
        return Err("That folder has no benchmark results".into());
    }
    app.update_prefs(|p| p.bench_kit = Some(dir))?;
    Ok(true)
}

/// Runs a listed or previously chosen benchmark `.cmd`, by its path.
#[tauri::command(async)]
fn run_benchmark(app: State<'_, App>, path: PathBuf) -> Result<(), String> {
    let _work = app.work();
    if app.running() {
        return Err("Close the game first".into());
    }
    let prefs = app.prefs();
    let listed = diagnostics::bench(prefs.bench_kit.as_deref(), &app.env)
        .commands
        .contains(&path)
        || prefs.bench_cmd.as_ref() == Some(&path);
    if !listed || !path.is_file() {
        return Err("Choose the benchmark file again".into());
    }
    let mut command = std::process::Command::new(&path);
    command.current_dir(path.parent().ok_or("The file has no folder")?);
    process::in_new_console(&mut command)
        .spawn()
        .map(drop)
        .map_err(|e| e.to_string())
}

#[derive(Serialize)]
struct Updates {
    releases: Vec<updates::Release>,
    error: Option<String>,
}

#[tauri::command(async)]
fn check_updates() -> Updates {
    match updates::releases() {
        Ok(releases) => Updates {
            releases,
            error: None,
        },
        Err(e) => Updates {
            releases: Vec::new(),
            error: Some(e),
        },
    }
}

#[tauri::command(async)]
fn local_builds(app: State<'_, App>) -> Result<Vec<updates::Build>, String> {
    Ok(updates::local_builds(&app.install()?.root))
}

#[tauri::command(async)]
fn use_build(app: State<'_, App>, path: PathBuf) -> Result<(), String> {
    let mut undo = app.work();
    if app.running() {
        return Err("Close the game first".into());
    }
    let current = app.install()?;
    let listed = updates::local_builds(&current.root)
        .iter()
        .any(|b| b.path == path);
    if !listed {
        return Err("Unknown build".into());
    }
    // A new folder starts with the same game location.
    if !path.join("game-dir.txt").exists()
        && let Some(game) = paths::read_game_dir(&current.root)
    {
        paths::write_game_dir(&path, &current.root.join(game))?;
    }
    *undo = None;
    app.update_prefs(|p| p.root = Some(path))
}

#[tauri::command(async)]
fn open_release(url: String) -> Result<(), String> {
    let safe = url.starts_with(updates::REPO_URL)
        && url
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || "-._~:/%+".contains(c));
    if !safe {
        return Err("Not a release page of this project".into());
    }
    std::process::Command::new("explorer.exe")
        .arg(url)
        .spawn()
        .map(drop)
        .map_err(|e| e.to_string())
}

#[tauri::command(async)]
fn open_folder(app: State<'_, App>, which: String) -> Result<(), String> {
    let logs = app.env.funk_local().join("logs");
    let path = match which.as_str() {
        "logs" => logs,
        "bench" => diagnostics::find_kit(app.prefs().bench_kit.as_deref(), &app.env)
            .ok_or("No benchmark folder found")?,
        _ => {
            let install = app.install()?;
            match which.as_str() {
                "root" => install.root,
                "data" => install.data,
                "saves" => install.saves(),
                "cache" => install.cache,
                "backups" => install.save_backups(),
                "controls" => controls::find(&install.root, &install.saves())
                    .0
                    .parent()
                    .map(PathBuf::from)
                    .ok_or("No controls folder")?,
                _ => return Err("Unknown folder".into()),
            }
        }
    };
    process::open_folder(&path)
}


// ---------------------------------------------------------------------------
// Settings folders, Controls, Mods
// ---------------------------------------------------------------------------

#[tauri::command(async)]
fn choose_setting_folder(handle: AppHandle, app: State<'_, App>, key: String) -> Result<bool, String> {
    if !config::field(&key).is_some_and(|f| f.free) {
        return Err("That setting is not a folder".into());
    }
    let Some(dir) = pick_folder(&handle, "Choose a folder") else {
        return Ok(false);
    };
    apply(&app, &[(key, dir.to_string_lossy().into_owned())], None)?;
    Ok(true)
}

#[tauri::command(async)]
fn dismiss_exit(app: State<'_, App>) {
    if let Ok(mut last) = app.last_exit.lock() {
        *last = None;
    }
}

fn controls_file(app: &App) -> Result<(PathBuf, PathBuf), String> {
    let install = app.install()?;
    let (path, _) = controls::find(&install.root, &install.saves());
    let backups = install.root.join("launcher-backups").join("controls");
    Ok((path, backups))
}

#[tauri::command(async)]
fn controls_state(app: State<'_, App>) -> Result<controls::State, String> {
    let (path, _) = controls_file(&app)?;
    controls::state(&path)
}

#[tauri::command(async)]
fn controls_apply(
    app: State<'_, App>,
    changes: Vec<(String, String)>,
    profile: Option<String>,
) -> Result<controls::State, String> {
    let _work = app.work();
    if app.running() {
        return Err("Close the game before changing controls".into());
    }
    let (path, backups) = controls_file(&app)?;
    controls::apply(&path, &backups, &changes, profile.as_deref())?;
    controls::state(&path)
}

#[tauri::command(async)]
fn controls_preset(app: State<'_, App>, id: String) -> Result<controls::State, String> {
    let _work = app.work();
    if app.running() {
        return Err("Close the game before changing controls".into());
    }
    let (path, backups) = controls_file(&app)?;
    let changes = controls::preset(&id)?;
    controls::apply(&path, &backups, &changes, Some(&id))?;
    controls::state(&path)
}

#[tauri::command(async)]
fn mods_list(app: State<'_, App>) -> Result<mods::List, String> {
    let install = app.install()?;
    Ok(mods::list(&install.root, &app.env.local_appdata))
}

#[tauri::command(async)]
fn mod_toggle(app: State<'_, App>, path: PathBuf, enabled: bool) -> Result<mods::List, String> {
    let _work = app.work();
    if app.running() {
        return Err("Close the game before changing mods".into());
    }
    let install = app.install()?;
    mods::set_enabled(&install.root, &app.env.local_appdata, &path, enabled)?;
    Ok(mods::list(&install.root, &app.env.local_appdata))
}

#[tauri::command(async)]
fn mod_remove(app: State<'_, App>, path: PathBuf) -> Result<mods::List, String> {
    let _work = app.work();
    if app.running() {
        return Err("Close the game before changing mods".into());
    }
    let install = app.install()?;
    mods::remove(&install.root, &app.env.local_appdata, &path)?;
    Ok(mods::list(&install.root, &app.env.local_appdata))
}

#[tauri::command(async)]
fn mod_install(handle: AppHandle, app: State<'_, App>) -> Result<Option<mods::List>, String> {
    let _work = app.work();
    if app.running() {
        return Err("Close the game before changing mods".into());
    }
    let install = app.install()?;
    let Some(file) = handle
        .dialog()
        .file()
        .set_title("Choose a mod (.dll or .asi)")
        .add_filter("Mods", &["dll", "asi"])
        .blocking_pick_file()
        .and_then(|f| f.into_path().ok())
    else {
        return Ok(None);
    };
    mods::install(&install.root, &file)?;
    Ok(Some(mods::list(&install.root, &app.env.local_appdata)))
}

#[tauri::command(async)]
fn open_mods_folder(app: State<'_, App>) -> Result<(), String> {
    let install = app.install()?;
    let dir = install.root.join("mods");
    fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    process::open_folder(&dir)
}

// ---------------------------------------------------------------------------
// PC Setup
// ---------------------------------------------------------------------------

fn pc_context<R>(app: &App, f: impl FnOnce(&pcsetup::Context) -> R) -> Result<R, String> {
    let install = app.install()?;
    let console = app.console(Some(&install));
    let values = install.files().values(&script_defaults(&install)).unwrap_or_default();
    let texture = values.get("texture_quality").cloned().unwrap_or_default();
    let cx = pcsetup::Context {
        root: &install.root,
        cache: &install.cache,
        game_dir: paths::read_game_dir(&install.root).map(|g| install.root.join(g)),
        console,
        texture: &texture,
        running: app.running(),
    };
    Ok(f(&cx))
}

#[tauri::command(async)]
fn pc_checks(app: State<'_, App>) -> Result<Vec<pcsetup::Check>, String> {
    pc_context(&app, pcsetup::run_checks)
}

#[tauri::command(async)]
fn pc_fix(app: State<'_, App>, id: String) -> Result<String, String> {
    pc_context(&app, |cx| pcsetup::apply(&id, cx))?
}

// ---------------------------------------------------------------------------
// Runtimes and releases
// ---------------------------------------------------------------------------

/// Marks a long download so two never run together.
struct Busy<'a>(&'a AtomicBool);

impl<'a> Busy<'a> {
    fn take(flag: &'a AtomicBool) -> Result<Busy<'a>, String> {
        flag.compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
            .map_err(|_| "A download or an update is already running".to_owned())?;
        Ok(Busy(flag))
    }
}

impl Drop for Busy<'_> {
    fn drop(&mut self) {
        self.0.store(false, Ordering::SeqCst);
    }
}

#[tauri::command(async)]
fn runtime_status(app: State<'_, App>) -> Vec<runtimes::Status> {
    runtimes::list(app.install().ok().map(|i| i.bin()).as_deref())
}

#[tauri::command(async)]
fn runtime_install(
    handle: AppHandle,
    app: State<'_, App>,
    id: Option<String>,
) -> Result<Vec<runtimes::Status>, String> {
    let _busy = Busy::take(&app.installing)?;
    let bin = app.install()?.bin();
    let mut report = |p: runtimes::Progress| {
        let _ = handle.emit("runtime-progress", p);
    };
    runtimes::install(&bin, id.as_deref(), &mut report)?;
    Ok(runtimes::list(Some(&bin)))
}

#[tauri::command(async)]
fn runtime_import(
    handle: AppHandle,
    app: State<'_, App>,
    id: String,
) -> Result<Option<Vec<runtimes::Status>>, String> {
    let _busy = Busy::take(&app.installing)?;
    let bin = app.install()?.bin();
    let Some(files) = handle
        .dialog()
        .file()
        .set_title("Choose the downloaded files")
        .blocking_pick_files()
    else {
        return Ok(None);
    };
    let files: Vec<PathBuf> = files.into_iter().filter_map(|f| f.into_path().ok()).collect();
    let mut report = |p: runtimes::Progress| {
        let _ = handle.emit("runtime-progress", p);
    };
    runtimes::import(&bin, &id, &files, &mut report)?;
    Ok(Some(runtimes::list(Some(&bin))))
}

#[tauri::command(async)]
fn runtime_import_latewarp(
    handle: AppHandle,
    app: State<'_, App>,
) -> Result<Option<String>, String> {
    let _busy = Busy::take(&app.installing)?;
    let bin = app.install()?.bin();
    let Some(file) = handle
        .dialog()
        .file()
        .set_title("Choose nvngx_latewarp.dll")
        .add_filter("DLL", &["dll"])
        .blocking_pick_file()
        .and_then(|f| f.into_path().ok())
    else {
        return Ok(None);
    };
    let mut report = |p: runtimes::Progress| {
        let _ = handle.emit("runtime-progress", p);
    };
    runtimes::import_latewarp(&bin, &file, &mut report).map(Some)
}

#[tauri::command(async)]
fn vise_status(app: State<'_, App>) -> Result<vise::Status, String> {
    Ok(vise::status(&app.install()?.bin()))
}

/// Installs or updates VISE from its newest stable release: download,
/// verify (release SHA256SUMS.txt, then every file), place into `bin\`.
#[tauri::command(async)]
fn vise_install(handle: AppHandle, app: State<'_, App>) -> Result<vise::Outcome, String> {
    let _busy = Busy::take(&app.installing)?;
    let _work = app.work();
    if app.running() {
        return Err("Close the game before installing VISE".into());
    }
    let bin = app.install()?.bin();
    let mut report = |p: release::Progress| {
        let _ = handle.emit("vise-progress", p);
    };
    let latest = vise::fetch_latest()?;
    let dir = app
        .env
        .funk_local()
        .join("downloads")
        .join(format!("vise-{}-{}", latest.version, std::process::id()));
    let result = vise::download(&latest, &dir, &mut report)
        .and_then(|zip| vise::install_zip(&bin, &zip, &latest.version, &mut report));
    let _ = fs::remove_dir_all(&dir);
    result
}

#[tauri::command(async)]
fn vise_uninstall(app: State<'_, App>) -> Result<vise::Outcome, String> {
    let _busy = Busy::take(&app.installing)?;
    let _work = app.work();
    if app.running() {
        return Err("Close the game before removing VISE".into());
    }
    vise::uninstall(&app.install()?.bin())
}

#[derive(Serialize)]
struct Releases {
    installed: Option<String>,
    /// The newest release when it is newer than the installed one.
    update: Option<String>,
    list: Vec<release::Release>,
    history: release::History,
    rollback: Option<release::HistoryEntry>,
    error: Option<String>,
}

fn releases_of(app: &App, list: Result<Vec<release::Release>, String>) -> Result<Releases, String> {
    let install = app.install()?;
    let (list, error) = match list {
        Ok(l) => (l, None),
        Err(e) => (Vec::new(), Some(e)),
    };
    let installed = release::installed_version(&install.root);
    let update = list
        .iter()
        .find(|r| !r.prerelease)
        .filter(|r| installed.as_deref().is_some_and(|i| release::is_newer(i, &r.tag)))
        .map(|r| r.tag.clone());
    Ok(Releases {
        installed,
        update,
        list,
        history: release::history(&install.root),
        rollback: release::rollback_target(&install.root),
        error,
    })
}

#[tauri::command(async)]
fn release_check(app: State<'_, App>) -> Result<Releases, String> {
    releases_of(&app, release::fetch())
}

/// Installs, updates or repairs from a release: download, verify, apply.
#[tauri::command(async)]
fn release_install(
    handle: AppHandle,
    app: State<'_, App>,
    tag: String,
    action: String,
) -> Result<Releases, String> {
    let action = match action.as_str() {
        "install" | "update" | "repair" => action,
        _ => return Err("Unknown action".into()),
    };
    let _busy = Busy::take(&app.installing)?;
    let _work = app.work();
    if app.running() {
        return Err("Close the game before changing the install".into());
    }
    let install = app.install()?;
    let list = release::fetch()?;
    let chosen = list
        .iter()
        .find(|r| r.tag == tag)
        .ok_or("That release is not in the list")?;
    let dir = app.env.funk_local().join("downloads").join(format!(
        "{}-{}",
        chosen.tag.replace(|c: char| !c.is_ascii_alphanumeric() && c != '.', "_"),
        std::process::id()
    ));
    fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let mut report = |p: release::Progress| {
        let _ = handle.emit("release-progress", p);
    };
    let result = release::download(chosen, &dir, &mut report).and_then(|zip| {
        let _ = handle.emit(
            "release-progress",
            release::Progress {
                stage: "apply",
                message: "Installing".into(),
                bytes: 0,
                total: None,
            },
        );
        let launcher_dir = std::env::current_exe()
            .ok()
            .and_then(|e| e.parent().map(PathBuf::from));
        release::apply_zip(&install.root, &zip, &chosen.tag, &action, launcher_dir.as_deref())
    });
    let _ = fs::remove_dir_all(&dir);
    result?;
    releases_of(&app, Ok(list))
}

#[tauri::command(async)]
fn release_rollback(app: State<'_, App>) -> Result<Releases, String> {
    let _busy = Busy::take(&app.installing)?;
    let _work = app.work();
    if app.running() {
        return Err("Close the game before changing the install".into());
    }
    let install = app.install()?;
    release::rollback(&install.root)?;
    releases_of(&app, release::fetch())
}

#[tauri::command(async)]
fn release_history(app: State<'_, App>) -> Result<release::History, String> {
    Ok(release::history(&app.install()?.root))
}

// ---------------------------------------------------------------------------
// Funk Passport, Funk Lens, Prepare Shaders, file settings
// ---------------------------------------------------------------------------

fn hardware() -> passport::Hardware {
    let gpu = preflight::gpu();
    passport::Hardware {
        vram_mb: gpu
            .as_ref()
            .map(|g| g.dedicated_vram_bytes >> 20)
            .filter(|m| *m > 0),
        driver: gpu.as_ref().map(|g| g.driver.clone()).unwrap_or_default(),
        gpu: gpu.map(|g| g.name).unwrap_or_default(),
        cpu: pcsetup::reg_value(
            r"HKLM\HARDWARE\DESCRIPTION\System\CentralProcessor\0",
            "ProcessorNameString",
        )
        .unwrap_or_default(),
        ram_gb: preflight::ram_bytes().map(|b| (b + (1 << 29)) >> 30),
    }
}

#[derive(Serialize)]
struct Exported {
    json: PathBuf,
    svg: PathBuf,
    png: PathBuf,
    svg_text: String,
    card: passport::Passport,
}

/// Where the last exported card's files are, minus the extension, so the page
/// can add its PNG next to them and nowhere else.
static LAST_CARD: Mutex<Option<PathBuf>> = Mutex::new(None);

/// Builds this PC's card from the settings and the benchmark kit, asks where
/// to keep it and writes `.funk-passport.json` and the SVG poster.
#[tauri::command(async)]
fn passport_export(handle: AppHandle, app: State<'_, App>) -> Result<Option<Exported>, String> {
    let install = app.install()?;
    let (settings, error) = settings_of(&app, Some(&install));
    if let Some(e) = error {
        return Err(e);
    }
    let prefs = app.prefs();
    let console = app.console(Some(&install));
    let (perf, frames) = diagnostics::find_kit(prefs.bench_kit.as_deref(), &app.env)
        .map(|kit| passport::perf_from_kit(&kit, console))
        .unwrap_or_default();
    let now = chrono::Local::now();
    let card = passport::build(
        &hardware(),
        passport::Meta {
            build: &install.root.file_name().unwrap_or_default().to_string_lossy(),
            console,
            preset: settings.preset,
            created: now.format("%Y-%m-%dT%H:%M:%S").to_string(),
        },
        &settings.values,
        perf,
        frames,
    );
    let Some(dest) = handle
        .dialog()
        .file()
        .set_file_name(format!("funk-passport-{}.funk-passport.json", now.format("%Y%m%d")))
        .add_filter("Funk Passport", &["json"])
        .blocking_save_file()
    else {
        return Ok(None);
    };
    let dest = dest.into_path().map_err(|e| e.to_string())?;
    let name = dest.file_name().unwrap_or_default().to_string_lossy().into_owned();
    let stem = name
        .strip_suffix(".json")
        .unwrap_or(&name)
        .trim_end_matches(".funk-passport");
    let stem = if stem.is_empty() { "funk-passport" } else { stem };
    let dir = dest.parent().ok_or("Choose a file in a folder")?;
    let base = dir.join(stem);
    let (json, svg, png) = (
        dir.join(format!("{stem}.funk-passport.json")),
        dir.join(format!("{stem}.svg")),
        dir.join(format!("{stem}.png")),
    );
    let svg_text = passport::render_svg(&card);
    config::write_atomic(
        &json,
        serde_json::to_string_pretty(&card)
            .map_err(|e| e.to_string())?
            .as_bytes(),
    )?;
    config::write_atomic(&svg, svg_text.as_bytes())?;
    if let Ok(mut last) = LAST_CARD.lock() {
        *last = Some(base);
    }
    Ok(Some(Exported { json, svg, png, svg_text, card }))
}

/// The PNG of the card just exported, rendered by the page from the SVG.
#[tauri::command(async)]
fn passport_save_png(bytes: Vec<u8>) -> Result<PathBuf, String> {
    if !bytes.starts_with(&[0x89, b'P', b'N', b'G']) || bytes.len() > 32 << 20 {
        return Err("That is not a PNG".into());
    }
    let base = LAST_CARD
        .lock()
        .ok()
        .and_then(|l| l.clone())
        .ok_or("Export the card first")?;
    let mut name = base.file_name().unwrap_or_default().to_os_string();
    name.push(".png");
    let path = base.with_file_name(name);
    config::write_atomic(&path, &bytes)?;
    Ok(path)
}

/// Reads a card and shows how it differs from this install. Nothing is
/// written until `passport_apply`.
#[tauri::command(async)]
fn passport_import(handle: AppHandle, app: State<'_, App>) -> Result<Option<passport::Diff>, String> {
    let Some(file) = handle
        .dialog()
        .file()
        .add_filter("Funk Passport", &["json"])
        .blocking_pick_file()
    else {
        return Ok(None);
    };
    let path = file.into_path().map_err(|e| e.to_string())?;
    if fs::metadata(&path).map_or(true, |m| m.len() > passport::MAX_BYTES) {
        return Err("Choose a Funk Passport file up to 1 MB".into());
    }
    let card = passport::parse(&fs::read_to_string(&path).map_err(|e| e.to_string())?)?;
    let install = app.install()?;
    let (settings, error) = settings_of(&app, Some(&install));
    if let Some(e) = error {
        return Err(e);
    }
    let diff = passport::diff(&card, &settings.values, &hardware(), &script_defaults(&install));
    passport::hold(card, diff.clone());
    Ok(Some(diff))
}

/// Applies the card that was shown (both INI files are backed up first, and
/// Undo restores them).
#[tauri::command(async)]
fn passport_apply(app: State<'_, App>, skip_risky: bool) -> Result<usize, String> {
    let (card, diff) = passport::held().ok_or("Open a Funk Passport first")?;
    let changes = passport::changes(&diff, skip_risky);
    let console = matches!(card.console.as_str(), "series-s" | "series-x").then_some(card.console.as_str());
    let current = app.console(app.install().ok().as_ref());
    if changes.is_empty() && console.is_none_or(|c| c == current) {
        return Err("Nothing to change: this install already matches".into());
    }
    apply(&app, &changes, console)?;
    passport::release();
    Ok(changes.len())
}

#[tauri::command(async)]
fn passport_cancel() {
    passport::release();
}

/// A file setting's Browse picker (the MFG-Unlocker DLL).
#[tauri::command(async)]
fn choose_setting_file(handle: AppHandle, app: State<'_, App>, key: String) -> Result<bool, String> {
    if key != "mfg_dll" {
        return Err("That setting is not a file".into());
    }
    let Some(file) = handle
        .dialog()
        .file()
        .add_filter("DLL", &["dll"])
        .blocking_pick_file()
    else {
        return Ok(false);
    };
    let path = file.into_path().map_err(|e| e.to_string())?;
    apply(&app, &[(key, path.to_string_lossy().into_owned())], None)?;
    Ok(true)
}

#[derive(Clone, Serialize)]
struct PrepState {
    exit_code: Option<i32>,
    outcome: launch::PrepOutcome,
    message: String,
}

/// Prepare Shaders: compiles the GPU pipelines through `launch-funk.ps1
/// -Preload` (with `-SeriesS` for the Series S profile) in its own console,
/// then tells the page how it ended (`prepare-state`).
#[tauri::command(async)]
fn prepare_shaders(handle: AppHandle, app: State<'_, App>) -> Result<(), String> {
    let _work = app.work();
    if app.running() {
        return Err("Close the game first".into());
    }
    let install = app.install()?;
    let defaults = script_defaults(&install);
    let files = install.files();
    // The same files Play would start with.
    files.release_env_locks(&defaults, |kind| config_backups(&install, kind))?;
    files.release_retired(&defaults, |kind| config_backups(&install, kind))?;
    let values = files.values(&defaults)?;
    let _ = fs::remove_file(app.env.preload_log_file());
    let mut child = launch::preload(&install, app.console(Some(&install)), &values)?;
    let pid = child.id();
    if let Ok(mut slot) = app.prep_pid.lock() {
        *slot = Some(pid);
    }
    app.preparing.store(true, Ordering::SeqCst);
    let _ = handle.emit(
        "launch-progress",
        current_progress(&app.env, true),
    );
    std::thread::spawn(move || {
        let exit_code = child.wait().ok().and_then(|s| s.code());
        let app = handle.state::<App>();
        if let Ok(mut slot) = app.prep_pid.lock() {
            if *slot == Some(pid) {
                *slot = None;
            }
        }
        app.preparing.store(false, Ordering::SeqCst);
        let outcome = launch::PrepOutcome::of(exit_code);
        let _ = handle.emit(
            "prepare-state",
            PrepState {
                exit_code,
                outcome,
                message: outcome.message(exit_code),
            },
        );
        let _ = handle.emit("checks-changed", ());
    });
    Ok(())
}

/// Cancels a running background Prepare Shaders job cleanly.
#[tauri::command(async)]
fn cancel_prepare_shaders(app: State<'_, App>) -> Result<(), String> {
    let pid = app.prep_pid.lock().ok().and_then(|g| *g);
    if let Some(pid) = pid {
        process::kill_tree(pid);
    }
    Ok(())
}

/// Translate shaders (CPU only): `larp.exe translate` over the game folder in
/// its own console. No GPU pipeline is compiled; the secondary, offline action.
#[tauri::command(async)]
fn translate_shaders(handle: AppHandle, app: State<'_, App>) -> Result<(), String> {
    let _work = app.work();
    if app.running() {
        return Err("Close the game first".into());
    }
    let install = app.install()?;
    let values = install.files().values(&script_defaults(&install))?;
    let mode = values.get("shader_prep").map_or("full", String::as_str);
    let mut child = launch::translate_shaders(&install, mode)?;
    std::thread::spawn(move || {
        let _ = child.wait();
        let _ = handle.emit("checks-changed", ());
    });
    Ok(())
}

/// A screenshot for the Lens view.
#[tauri::command(async)]
fn lens_pick(handle: AppHandle) -> Result<Option<lens::Shot>, String> {
    let Some(file) = handle
        .dialog()
        .file()
        .add_filter("Screenshot", &["png", "jpg", "jpeg"])
        .blocking_pick_file()
    else {
        return Ok(None);
    };
    lens::load(&file.into_path().map_err(|e| e.to_string())?).map(Some)
}

#[tauri::command(async)]
fn set_motion_paused(app: State<'_, App>, paused: bool) -> Result<(), String> {
    app.update_prefs(|p| p.motion_paused = paused)
}

/// Notices a game started outside the launcher, and its end.
fn watch_processes(handle: AppHandle) {
    std::thread::spawn(move || {
        let mut was = false;
        loop {
            let app = handle.state::<App>();
            let preparing = app.preparing.load(Ordering::SeqCst);
            let now = app.running() || preparing;
            if now {
                let _ = handle.emit("launch-progress", current_progress(&app.env, preparing));
            }
            if now != was {
                if was {
                    // The run may have changed settings.ini or the console in
                    // F10: an Undo from before it would silently put those
                    // back. The page reads all three files again on this event.
                    *app.work() = None;
                }
                was = now;
                let _ = handle.emit(
                    "game-state",
                    GameState {
                        running: now,
                        exit_code: None,
                    },
                );
            }
            std::thread::sleep(Duration::from_secs(if now { 1 } else { 2 }));
        }
    });
}

/// A second copy asks the first one to show itself and ends. True when this is the second.
#[cfg(windows)]
fn single_instance_taken() -> bool {
    use windows::Win32::Foundation::{ERROR_ALREADY_EXISTS, GetLastError};
    use windows::Win32::System::Threading::CreateMutexW;
    use windows::Win32::UI::WindowsAndMessaging::{
        FindWindowW, SW_RESTORE, SetForegroundWindow, ShowWindow,
    };
    use windows::core::w;
    // SAFETY: plain Win32 calls with constant names; the mutex handle is kept for the process lifetime.
    unsafe {
        let Ok(handle) = CreateMutexW(None, false, w!("Local\\FunkLauncherSingleInstance")) else {
            return false;
        };
        // Never closed: the mutex lives as long as the process.
        let _ = handle;
        if GetLastError() != ERROR_ALREADY_EXISTS {
            return false;
        }
        if let Ok(hwnd) = FindWindowW(None, w!("Funk 2")) {
            let _ = ShowWindow(hwnd, SW_RESTORE);
            let _ = SetForegroundWindow(hwnd);
        }
        true
    }
}

#[cfg(not(windows))]
fn single_instance_taken() -> bool {
    false
}

pub fn run() {
    let env = Env::system();
    let prefs = fs::read(env.state_file())
        .ok()
        .and_then(|b| serde_json::from_slice(&b).ok())
        .unwrap_or_default();
    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .manage(App {
            env,
            prefs: Mutex::new(prefs),
            work: Mutex::new(None),
            launched: AtomicBool::new(false),
            preparing: AtomicBool::new(false),
            prep_pid: Mutex::new(None),
            last_exit: Mutex::new(None),
            installing: AtomicBool::new(false),
            vendor: OnceLock::new(),
            quick_play: AtomicBool::new(shortcut::quick_play_requested(std::env::args())),
            placement: window::Tracker::default(),
            last_session: Mutex::new(None),
        })
        .on_window_event(|window, event| {
            let app = window.state::<App>();
            app.placement.event(window, event, &app.env.funk_local());
        })
        .setup(|app| {
            if let Ok(exe) = std::env::current_exe() {
                release::finish_launcher_swap(&exe);
            }
            // One window per user, and a profile folder of its own so a fast relaunch
            // never meets a WebView2 still holding the old one.
            if single_instance_taken() {
                std::process::exit(0);
            }
            let data = app.state::<App>().env.funk_local().join("webview2");
            let _ = fs::create_dir_all(&data);
            let config = app.config().app.windows.first().cloned();
            if let Some(config) = config {
                // Hidden until it is where it was last time, so it never jumps.
                let window = tauri::WebviewWindowBuilder::from_config(app.handle(), &config)?
                    .data_directory(data)
                    .visible(false)
                    .build()?;
                let min = (
                    config.min_width.unwrap_or_default() as u32,
                    config.min_height.unwrap_or_default() as u32,
                );
                window::restore(&window, &app.state::<App>().env.funk_local(), min);
            }
            watch_processes(app.handle().clone());
            pick_up_session(app.handle().clone());
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            snapshot,
            preflight_check,
            set_setting,
            set_console,
            apply_preset,
            apply_graphics_profile,
            take_quick_play,
            create_quick_play_shortcut,
            reset_settings,
            undo_settings,
            read_ini,
            export_ini,
            import_ini,
            choose_root,
            choose_game_dir,
            launch_game,
            run_command_file,
            scan_saves,
            backup_saves,
            import_saves,
            restore_saves,
            diagnostics_report,
            export_support_zip,
            choose_bench_command,
            choose_bench_kit,
            run_benchmark,
            check_updates,
            local_builds,
            use_build,
            open_release,
            open_folder,
            set_motion_paused,
            choose_setting_folder,
            dismiss_exit,
            dismiss_session,
            set_close_on_play,
            controls_state,
            controls_apply,
            controls_preset,
            mods_list,
            mod_toggle,
            mod_remove,
            mod_install,
            open_mods_folder,
            pc_checks,
            pc_fix,
            runtime_status,
            runtime_install,
            runtime_import,
            runtime_import_latewarp,
            vise_status,
            vise_install,
            vise_uninstall,
            release_check,
            release_install,
            release_rollback,
            release_history,
            reset_tab,
            open_link,
            passport_export,
            passport_save_png,
            passport_import,
            passport_apply,
            passport_cancel,
            choose_setting_file,
            prepare_shaders,
            cancel_prepare_shaders,
            translate_shaders,
            lens_pick,
        ])
        .run(tauri::generate_context!())
        .expect("error while running Funk Launcher");
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_community_links_are_fixed_and_https() {
        assert_eq!(LINKS[0], ("discord", "https://discord.gg/dvuUxj8F7"));
        assert_eq!(LINKS[1], ("kofi", "https://ko-fi.com/funkyraptorz"));
        assert!(open_link("https://evil.example".into()).is_err());
    }

    #[test]
    fn close_on_play_is_on_unless_the_saved_preferences_say_otherwise() {
        assert!(serde_json::from_str::<Prefs>("{}").unwrap().close_on_play.get(), "an older launcher.json");
        assert!(Prefs::default().close_on_play.get());
        assert!(!serde_json::from_str::<Prefs>(r#"{"close_on_play":false}"#).unwrap().close_on_play.get());
        let saved = serde_json::to_value(Prefs::default()).unwrap();
        assert_eq!(saved["close_on_play"], serde_json::Value::Bool(true), "a plain boolean");
    }
}
