//! Starting the game through the install's own `bin\launch-funk.ps1`, and the
//! classic `.cmd` launchers.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Child, Command};
use std::time::SystemTime;

use serde::Serialize;

use crate::config;
use crate::paths::{self, Install};

/// Records the session that began at `started` into the playtime tracker
/// (`playtime.json`): its wall-clock length adds to the total, the session
/// count grows by one, and "last played" becomes now.
pub fn record_playtime(dir: &Path, started: SystemTime) {
    crate::playtime::record_session(dir, started);
}

/// `-SeriesS` for the Series S profile. Play does not pass it (the engine
/// reads the console from `menu_style.ini`, and a command-line console locks
/// the F10 switch); Prepare Shaders does, so it compiles for that profile.
pub fn console_args(console: &str) -> Result<Vec<String>, String> {
    match console {
        "series-s" => Ok(vec!["-SeriesS".to_owned()]),
        "series-x" => Ok(Vec::new()),
        _ => Err("Unknown console profile".into()),
    }
}

/// The script arguments, built only from values that pass validation.
pub fn script_args(values: &BTreeMap<String, String>) -> Result<Vec<String>, String> {
    let mut args = Vec::new();
    for (key, flag) in [
        ("resolution", "-Resolution"),
        ("frame_rate", "-FrameRate"),
        ("cores", "-Cores"),
        ("recording_threads", "-RecordingThreads"),
    ] {
        let Some(value) = values.get(key).filter(|v| *v != "default") else {
            continue;
        };
        let field = config::field(key).ok_or("Unknown setting")?;
        if !config::accepts(field, value) {
            return Err(format!(
                "options.ini has an unsupported value: {key} = {value}"
            ));
        }
        args.push(flag.to_owned());
        args.push(value.clone());
    }
    Ok(args)
}

/// `-AsyncCompute` and `-Vrs <rate>` when the launcher has them set, but only
/// when the install's script has those switches; each value is validated the
/// same way `script_args` validates the others.
pub fn switch_args(values: &BTreeMap<String, String>, script: &str) -> Result<Vec<String>, String> {
    let mut args = Vec::new();
    if let Some(value) = values.get("async_compute").filter(|v| *v != "off") {
        require_switch(script, "AsyncCompute")?;
        let field = config::field("async_compute").ok_or("Unknown setting")?;
        if !config::accepts(field, value) {
            return Err(format!("options.ini has an unsupported value: async_compute = {value}"));
        }
        args.push("-AsyncCompute".into());
    }
    if let Some(rate) = values.get("vrs").filter(|v| *v != "off") {
        require_switch(script, "Vrs")?;
        let field = config::field("vrs").ok_or("Unknown setting")?;
        if !config::accepts(field, rate) {
            return Err(format!("options.ini has an unsupported value: vrs = {rate}"));
        }
        args.push("-Vrs".into());
        args.push(rate.clone());
    }
    Ok(args)
}

fn require_switch(script: &str, name: &str) -> Result<(), String> {
    if script_has_switch(script, name) {
        Ok(())
    } else {
        Err(format!("This build's launch-funk.ps1 has no -{name} switch. Update the build."))
    }
}

/// Whether an install's `launch-funk.ps1` has a `param()` switch of the name:
/// a `[switch]$Name` or `[string]$Name` parameter line.
pub fn script_has_switch(script: &str, name: &str) -> bool {
    script.lines().any(|l| {
        let t = l.trim().trim_end_matches(',');
        t.eq_ignore_ascii_case(&format!("[switch]${name}"))
            || t.eq_ignore_ascii_case(&format!("[string]${name}"))
    })
}

/// What stops a launch, if anything.
pub fn check_game(install: &Install) -> Result<PathBuf, String> {
    let script = install.bin().join("launch-funk.ps1");
    if !script.is_file() {
        return Err("bin\\launch-funk.ps1 is missing from the install folder".into());
    }
    if !install.bin().join("D3D12").join("D3D12Core.dll").is_file() {
        return Err("D3D12Core.dll is missing. Run Setup / repair first.".into());
    }
    let game = paths::read_game_dir(&install.root).ok_or("Choose the game folder first")?;
    // The script resolves a relative path from the install folder.
    let game = install.root.join(game);
    if !game.join(paths::GAME_EXE).is_file() {
        return Err(format!("{} is not in {}", paths::GAME_EXE, game.display()));
    }
    Ok(script)
}

/// A PowerShell single-quoted string. PowerShell also ends one at the curly
/// single quotes, so those are doubled too.
fn quote(text: &str) -> String {
    let mut out = String::from("'");
    for c in text.chars() {
        out.push(c);
        if matches!(c, '\'' | '\u{2018}' | '\u{2019}' | '\u{201A}' | '\u{201B}') {
            out.push(c);
        }
    }
    out.push('\'');
    out
}

/// Runs the script in its own console, which stays open if it fails so the
/// message can be read.
fn command_text(script: &Path, args: &[String]) -> String {
    let mut call = format!("& {}", quote(&script.display().to_string()));
    for arg in args {
        call.push(' ');
        // Flag names are ours; values are quoted.
        if arg.starts_with('-') {
            call.push_str(arg);
        } else {
            call.push_str(&quote(arg));
        }
    }
    format!(
        "try {{ {call}; $c = $LASTEXITCODE }} catch {{ Write-Host $_ -ForegroundColor Red; $c = 1 }}; \
         if ($c -ne 0) {{ Read-Host 'Press Enter to close' | Out-Null }}; exit $c"
    )
}

pub fn start(install: &Install, values: &BTreeMap<String, String>) -> Result<Child, String> {
    let script = check_game(install)?;
    let script_text = fs::read_to_string(&script).unwrap_or_default();
    let mut args = script_args(values)?;
    args.extend(switch_args(values, &script_text)?);
    let text = command_text(&script, &args);
    let mut command = Command::new("powershell.exe");
    command
        .args([
            "-NoProfile",
            "-ExecutionPolicy",
            "Bypass",
            "-Command",
            &text,
        ])
        .current_dir(&install.root);
    crate::process::in_new_console(&mut command)
        .spawn()
        .map_err(|e| format!("Cannot start PowerShell: {e}"))
}

/// Whether an install's `launch-funk.ps1` has the Prepare Shaders mode: a
/// `-Preload` switch that runs a `LARP_PRELOAD=1` session, compiles every
/// catalog pipeline on the GPU, then exits 0 (done), 2 (failed) or 3
/// (incomplete).
pub fn script_has_preload(script: &str) -> bool {
    script
        .lines()
        .any(|l| l.trim().trim_end_matches(',').eq_ignore_ascii_case("[switch]$Preload"))
}

/// How a Prepare Shaders run ended, by the script's exit code.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum PrepOutcome {
    /// 0: every pipeline blob is on disk.
    Done,
    /// 2: blobs or the catalog could not be written.
    Failed,
    /// 3: stopped before the end (the blob writer ran out of time, or the
    /// driver compiler guard paused compilation).
    Incomplete,
    /// Anything else: closed, crashed or stopped by hand.
    Stopped,
}

impl PrepOutcome {
    pub fn of(code: Option<i32>) -> PrepOutcome {
        match code {
            Some(0) => PrepOutcome::Done,
            Some(2) => PrepOutcome::Failed,
            Some(3) => PrepOutcome::Incomplete,
            _ => PrepOutcome::Stopped,
        }
    }

    pub fn message(self, code: Option<i32>) -> String {
        match self {
            PrepOutcome::Done => "Shaders prepared: every pipeline is compiled for this GPU and driver and kept on disk.".into(),
            PrepOutcome::Failed => "Prepare Shaders failed: some pipelines or the catalog could not be written. Check free space and permissions of the cache folder, then preload-funk.log.".into(),
            PrepOutcome::Incomplete => "Prepare Shaders is incomplete: the run stopped before every pipeline was written (time limit, or the driver compiler guard paused it). Run it again to finish; compiled pipelines are kept.".into(),
            PrepOutcome::Stopped => match code {
                Some(c) => format!("Prepare Shaders did not finish (exit {c}, 0x{:08X}). See preload-funk.log.", c as u32),
                None => "Prepare Shaders did not finish. See preload-funk.log.".into(),
            },
        }
    }
}

/// Prepare Shaders: `bin\launch-funk.ps1 -Preload` with the same arguments as
/// Play plus `-SeriesS` for the Series S profile, in a console of its own
/// (kept open when it fails, so its message can be read). This compiles the
/// GPU pipelines (PSOs) Play would otherwise compile while drawing.
pub fn preload(install: &Install, console: &str, values: &BTreeMap<String, String>) -> Result<Child, String> {
    let script = check_game(install)?;
    let text = fs::read_to_string(&script).map_err(|e| format!("Cannot read {}: {e}", script.display()))?;
    if !script_has_preload(&text) {
        return Err("This build's launch-funk.ps1 has no Prepare Shaders mode (-Preload). Update the build, or use Translate shaders (CPU only) under Updates & Cache.".into());
    }
    let mut args = console_args(console)?;
    args.extend(script_args(values)?);
    args.extend(switch_args(values, &text)?);
    args.push("-Preload".into());
    let mut command = Command::new("powershell.exe");
    command
        .args(["-NoProfile", "-ExecutionPolicy", "Bypass", "-Command", &command_text(&script, &args)])
        .current_dir(&install.root);
    crate::process::in_new_console(&mut command)
        .spawn()
        .map_err(|e| format!("Cannot start PowerShell: {e}"))
}

/// `larp translate` workers for a shader preparation mode: Full uses every
/// core, Balanced half of them, Fast two.
pub fn prep_jobs(mode: &str, cores: usize) -> Result<Option<usize>, String> {
    match mode {
        "full" | "default" => Ok(None),
        "balanced" => Ok(Some((cores / 2).max(1))),
        "fast" => Ok(Some(2.min(cores.max(1)))),
        _ => Err("Unknown shader preparation mode".into()),
    }
}

/// Translate shaders (CPU only): `bin\larp.exe translate` over the game
/// folder, with the install's cache and data folders, in a console of its own
/// that waits to be closed. It translates the title's shaders on the CPU; it
/// does not compile GPU pipelines (that is `preload`).
pub fn translate_shaders(install: &Install, mode: &str) -> Result<Child, String> {
    let exe = install.bin().join("larp.exe");
    if !exe.is_file() {
        return Err("bin\\larp.exe is missing from the install folder".into());
    }
    let game = paths::read_game_dir(&install.root).ok_or("Choose the game folder first")?;
    let game = install.root.join(game);
    if !game.join(paths::GAME_EXE).is_file() {
        return Err(format!("{} is not in {}", paths::GAME_EXE, game.display()));
    }
    let cores = std::thread::available_parallelism().map_or(4, |n| n.get());
    let mut call = format!("& {} translate", quote(&exe.display().to_string()));
    if let Some(jobs) = prep_jobs(mode, cores)? {
        call.push_str(&format!(" --jobs {jobs}"));
    }
    call.push(' ');
    call.push_str(&quote(&game.display().to_string()));
    let text = format!(
        "$env:LARP_CACHE_DIR = {}; $env:LARP_DATA_DIR = {}; \
         try {{ {call}; $c = $LASTEXITCODE }} catch {{ Write-Host $_ -ForegroundColor Red; $c = 1 }}; \
         Read-Host 'Shader translation (CPU only) finished. Press Enter to close' | Out-Null; exit $c",
        quote(&install.cache.display().to_string()),
        quote(&install.data.display().to_string()),
    );
    let mut command = Command::new("powershell.exe");
    command
        .args(["-NoProfile", "-ExecutionPolicy", "Bypass", "-Command", &text])
        .current_dir(&install.root);
    crate::process::in_new_console(&mut command)
        .spawn()
        .map_err(|e| format!("Cannot start PowerShell: {e}"))
}

/// The `.cmd` files in the install folder.
pub fn classic_commands(root: &Path) -> Vec<String> {
    let mut names: Vec<String> = fs::read_dir(root)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|e| e.path().is_file())
        .filter_map(|e| e.file_name().into_string().ok())
        .filter(|n| n.to_ascii_lowercase().ends_with(".cmd"))
        .collect();
    names.sort();
    names
}

/// Runs one of the install's `.cmd` files in a console of its own.
pub fn run_cmd(root: &Path, name: &str) -> Result<Child, String> {
    if !classic_commands(root).iter().any(|n| n == name) {
        return Err(format!("{name} is not in the install folder"));
    }
    let mut command = Command::new(root.join(name));
    command.current_dir(root);
    crate::process::in_new_console(&mut command)
        .spawn()
        .map_err(|e| format!("Cannot start {name}: {e}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::TempDir;

    fn values(pairs: &[(&str, &str)]) -> BTreeMap<String, String> {
        pairs
            .iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect()
    }

    #[test]
    fn arguments_are_validated() {
        let ok = values(&[
            ("resolution", "3440x1440"),
            ("frame_rate", "default"),
            ("cores", "fast"),
        ]);
        assert_eq!(
            script_args(&ok).unwrap(),
            ["-Resolution", "3440x1440", "-Cores", "fast"]
        );
        assert!(script_args(&values(&[("cores", "fast; calc")])).is_err());
        assert_eq!(console_args("series-s").unwrap(), ["-SeriesS"]);
        assert!(console_args("series-x").unwrap().is_empty());
        assert!(console_args("series-z").is_err());
    }

    #[test]
    fn async_compute_and_vrs_switches_are_passed_when_the_script_has_them() {
        let script = "param(\n    [switch]$SeriesS,\n    [switch]$AsyncCompute,\n    [string]$Vrs,\n)\n";
        assert!(script_has_switch(script, "AsyncCompute"));
        assert!(script_has_switch(script, "Vrs"));
        assert!(!script_has_switch(script, "Preload"));

        assert_eq!(
            switch_args(&values(&[("async_compute", "off"), ("vrs", "off")]), script).unwrap(),
            Vec::<String>::new()
        );
        assert_eq!(
            switch_args(&values(&[("async_compute", "on"), ("vrs", "2x2")]), script).unwrap(),
            ["-AsyncCompute", "-Vrs", "2x2"]
        );
        assert_eq!(
            switch_args(&values(&[("vrs", "1x2")]), script).unwrap(),
            ["-Vrs", "1x2"]
        );
        // A script without the switch refuses a value that is set.
        assert!(switch_args(&values(&[("async_compute", "on")]), "param([switch]$SeriesS)")
            .unwrap_err()
            .contains("-AsyncCompute"));
        // An invalid rate is refused even when the switch exists.
        assert!(switch_args(&values(&[("vrs", "3x3")]), script).is_err());
        assert!(switch_args(&values(&[("async_compute", "maybe")]), script).is_err());
    }

    #[test]
    fn a_path_with_a_leading_space_stays_one_literal_argument() {
        // `D:\ AceCombat\...`: PowerShell must not trim or split it.
        let path = r"D:\ AceCombat\FUNK\bin\launch-funk.ps1";
        assert_eq!(quote(path), r"'D:\ AceCombat\FUNK\bin\launch-funk.ps1'");
        let text = command_text(Path::new(path), &["-SeriesS".into(), "-Resolution".into(), "2560x1440".into()]);
        assert!(text.starts_with(r"try { & 'D:\ AceCombat\FUNK\bin\launch-funk.ps1' -SeriesS -Resolution '2560x1440';"), "{text}");
    }

    #[test]
    fn shader_preparation_modes_pick_the_workers() {
        assert_eq!(prep_jobs("full", 16), Ok(None));
        assert_eq!(prep_jobs("balanced", 16), Ok(Some(8)));
        assert_eq!(prep_jobs("balanced", 1), Ok(Some(1)));
        assert_eq!(prep_jobs("fast", 16), Ok(Some(2)));
        assert_eq!(prep_jobs("fast", 1), Ok(Some(1)));
        assert!(prep_jobs("full; calc", 4).is_err());
    }

    #[test]
    fn preparing_needs_the_program_and_the_game() {
        let tmp = TempDir::new("prep");
        let install = Install {
            root: tmp.path().into(),
            data: tmp.path().join("d"),
            cache: tmp.path().join("c"),
        };
        assert!(translate_shaders(&install, "full").unwrap_err().contains("larp.exe"));
        fs::create_dir_all(tmp.path().join("bin")).unwrap();
        fs::write(tmp.path().join("bin/larp.exe"), "x").unwrap();
        assert!(translate_shaders(&install, "full").unwrap_err().contains("game folder"));
    }

    #[test]
    fn prepare_shaders_needs_a_script_with_preload() {
        assert!(script_has_preload("param(\r\n    [switch]$SeriesS,\r\n    [switch]$Preload,\r\n)"));
        assert!(!script_has_preload("param([switch]$SeriesS)\n# -Preload is not here\n"));
        let tmp = TempDir::new("preload");
        let install = Install {
            root: tmp.path().into(),
            data: tmp.path().join("d"),
            cache: tmp.path().join("c"),
        };
        fs::create_dir_all(tmp.path().join("bin/D3D12")).unwrap();
        fs::write(tmp.path().join("bin/D3D12/D3D12Core.dll"), "x").unwrap();
        fs::write(tmp.path().join(paths::GAME_EXE), "x").unwrap();
        fs::write(tmp.path().join("game-dir.txt"), tmp.path().display().to_string()).unwrap();
        fs::write(tmp.path().join("bin/launch-funk.ps1"), "param([switch]$SeriesS)\n").unwrap();
        let err = preload(&install, "series-s", &BTreeMap::new()).unwrap_err();
        assert!(err.contains("-Preload") && err.contains("CPU only"), "{err}");
        assert!(preload(&install, "series-z", &BTreeMap::new()).is_err());
    }

    #[test]
    fn prepare_shaders_exit_codes_are_named() {
        assert_eq!(PrepOutcome::of(Some(0)), PrepOutcome::Done);
        assert_eq!(PrepOutcome::of(Some(2)), PrepOutcome::Failed);
        assert_eq!(PrepOutcome::of(Some(3)), PrepOutcome::Incomplete);
        assert_eq!(PrepOutcome::of(Some(1)), PrepOutcome::Stopped);
        assert_eq!(PrepOutcome::of(None), PrepOutcome::Stopped);
        assert!(PrepOutcome::Stopped.message(Some(-1073741510)).contains("0xC000013A"));
    }

    #[test]
    fn quoting_keeps_a_path_literal() {
        assert_eq!(quote(r"C:\it's $env:x"), r"'C:\it''s $env:x'");
        assert_eq!(quote("a\u{2019}b"), "'a\u{2019}\u{2019}b'");
    }

    #[test]
    fn only_listed_cmd_files_run() {
        let tmp = TempDir::new("cmd");
        fs::write(tmp.path().join("play-720p.cmd"), "@echo off").unwrap();
        assert_eq!(classic_commands(tmp.path()), ["play-720p.cmd"]);
        assert!(run_cmd(tmp.path(), r"..\evil.cmd").is_err());
    }

    #[test]
    fn a_missing_runtime_or_game_stops_the_launch() {
        let tmp = TempDir::new("check");
        let install = Install {
            root: tmp.path().into(),
            data: tmp.path().join("d"),
            cache: tmp.path().join("c"),
        };
        fs::create_dir_all(tmp.path().join("bin/D3D12")).unwrap();
        fs::write(tmp.path().join("bin/launch-funk.ps1"), "").unwrap();
        assert!(check_game(&install).unwrap_err().contains("D3D12Core"));
        fs::write(tmp.path().join("bin/D3D12/D3D12Core.dll"), "x").unwrap();
        assert!(check_game(&install).unwrap_err().contains("game folder"));
        fs::write(tmp.path().join(paths::GAME_EXE), "x").unwrap();
        fs::write(
            tmp.path().join("game-dir.txt"),
            tmp.path().display().to_string(),
        )
        .unwrap();
        assert!(check_game(&install).is_ok());
    }
}
