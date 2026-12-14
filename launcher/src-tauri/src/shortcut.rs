//! Quick Play: a desktop shortcut that starts this launcher with `--play`,
//! which launches the game through the same checks as the Play button.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

/// The argument a Quick Play shortcut passes.
pub const ARG: &str = "--play";
/// The shortcut's file name on the desktop.
pub const NAME: &str = "Funk 2 Quick Play.lnk";

/// Whether this start was asked to launch the game at once.
pub fn quick_play_requested(args: impl IntoIterator<Item = String>) -> bool {
    args.into_iter().skip(1).any(|a| a.eq_ignore_ascii_case(ARG))
}

/// The PowerShell that writes the shortcut. Every path arrives through an
/// environment variable, so no file name is ever parsed as script.
const SCRIPT: &str = "$ErrorActionPreference = 'Stop'; \
$desktop = [Environment]::GetFolderPath('Desktop'); \
if (-not $desktop -or -not (Test-Path -LiteralPath $desktop)) { throw 'The desktop folder could not be found.' }; \
$path = Join-Path $desktop $env:FUNK_LNK_NAME; \
$s = (New-Object -ComObject WScript.Shell).CreateShortcut($path); \
$s.TargetPath = $env:FUNK_LNK_TARGET; \
$s.Arguments = $env:FUNK_LNK_ARGS; \
$s.WorkingDirectory = $env:FUNK_LNK_DIR; \
$s.IconLocation = $env:FUNK_LNK_TARGET + ',0'; \
$s.Description = 'Start FUNK with your Funk 2 settings'; \
$s.Save(); \
$path";

/// Creates (or refreshes) the Quick Play shortcut for `exe`. Returns its path.
pub fn create(exe: &Path) -> Result<PathBuf, String> {
    if !exe.is_absolute() || !exe.is_file() {
        return Err("Could not locate the launcher program.".into());
    }
    let dir = exe.parent().ok_or("The launcher has no folder")?;
    let mut command = Command::new("powershell.exe");
    command
        .args(["-NoProfile", "-NonInteractive", "-ExecutionPolicy", "Bypass", "-Command", SCRIPT])
        .env("FUNK_LNK_NAME", NAME)
        .env("FUNK_LNK_TARGET", exe)
        .env("FUNK_LNK_ARGS", ARG)
        .env("FUNK_LNK_DIR", dir);
    let out = crate::process::capture(&mut command, Duration::from_secs(30))
        .map_err(|e| format!("Windows could not create the shortcut: {e}"))?;
    let path = PathBuf::from(out.lines().map(str::trim).rfind(|l| !l.is_empty()).unwrap_or_default());
    if path.extension().is_some_and(|e| e.eq_ignore_ascii_case("lnk")) && path.is_file() {
        Ok(path)
    } else {
        Err(format!("Windows could not create the shortcut. {}", out.trim()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_play_argument_asks_for_quick_play() {
        let args = |a: &[&str]| a.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        assert!(quick_play_requested(args(&["funk-launcher.exe", "--play"])));
        assert!(quick_play_requested(args(&["funk-launcher.exe", "--PLAY"])));
        assert!(!quick_play_requested(args(&["funk-launcher.exe"])));
        assert!(!quick_play_requested(args(&["--play"])), "the program's own path is not an argument");
        assert!(!quick_play_requested(args(&["funk-launcher.exe", "--playful"])));
    }

    #[test]
    fn the_script_takes_every_path_from_the_environment() {
        assert!(!SCRIPT.contains('"'));
        for var in ["FUNK_LNK_NAME", "FUNK_LNK_TARGET", "FUNK_LNK_ARGS", "FUNK_LNK_DIR"] {
            assert!(SCRIPT.contains(&format!("$env:{var}")), "{var}");
        }
        assert!(NAME.ends_with(".lnk") && NAME.starts_with("Funk 2"));
    }

    #[test]
    fn a_missing_launcher_is_refused_before_windows_is_asked() {
        assert!(create(Path::new("relative.exe")).is_err());
        assert!(create(&std::env::temp_dir().join("no-such-funk-launcher.exe")).is_err());
    }
}
