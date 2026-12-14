//! Starting the game through the install's own `bin\launch-funk.ps1`, and the
//! classic `.cmd` launchers.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Child, Command};

use crate::config;
use crate::paths::{self, Install};

/// The script arguments, built only from values that pass validation.
pub fn script_args(
    console: &str,
    values: &BTreeMap<String, String>,
) -> Result<Vec<String>, String> {
    let mut args = Vec::new();
    match console {
        "series-s" => args.push("-SeriesS".to_owned()),
        "series-x" => {}
        _ => return Err("Unknown console profile".into()),
    }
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

pub fn start(
    install: &Install,
    console: &str,
    values: &BTreeMap<String, String>,
) -> Result<Child, String> {
    let script = check_game(install)?;
    let text = command_text(&script, &script_args(console, values)?);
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

/// Runs `bin\larp.exe translate` over the game folder, with the install's
/// cache and data folders, in a console of its own that waits to be closed.
pub fn prepare_shaders(install: &Install, mode: &str) -> Result<Child, String> {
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
         Read-Host 'Shader preparation finished. Press Enter to close' | Out-Null; exit $c",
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
            script_args("series-s", &ok).unwrap(),
            ["-SeriesS", "-Resolution", "3440x1440", "-Cores", "fast"]
        );
        assert!(script_args("series-z", &ok).is_err());
        assert!(script_args("series-x", &values(&[("cores", "fast; calc")])).is_err());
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
        assert!(prepare_shaders(&install, "full").unwrap_err().contains("larp.exe"));
        fs::create_dir_all(tmp.path().join("bin")).unwrap();
        fs::write(tmp.path().join("bin/larp.exe"), "x").unwrap();
        assert!(prepare_shaders(&install, "full").unwrap_err().contains("game folder"));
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
