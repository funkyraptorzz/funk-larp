//! Where the install, the game, the saves and the caches are. The data and
//! cache rules mirror `bin\launch-funk.ps1`, so the launcher shows the folders
//! the game will really use.

use std::fs;
use std::path::{Path, PathBuf};

use crate::config::Ini;

pub const TITLE_ID: &str = "7952987A";
pub const GAME_EXE: &str = "game_scarlett_master.exe";

/// The Windows profile folders the launch script uses.
#[derive(Debug, Clone)]
pub struct Env {
    pub appdata: PathBuf,
    pub local_appdata: PathBuf,
    pub user_profile: PathBuf,
}

impl Env {
    pub fn system() -> Env {
        let get = |name: &str, fallback: &str| {
            std::env::var_os(name)
                .filter(|v| !v.is_empty())
                .map(PathBuf::from)
                .unwrap_or_else(|| std::env::temp_dir().join(fallback))
        };
        Env {
            appdata: get("APPDATA", "Roaming"),
            local_appdata: get("LOCALAPPDATA", "Local"),
            user_profile: get("USERPROFILE", "Profile"),
        }
    }

    pub fn funk_local(&self) -> PathBuf {
        self.local_appdata.join("funk-larp")
    }

    pub fn log_file(&self) -> PathBuf {
        self.funk_local().join("logs").join("play-funk.log")
    }

    pub fn preload_log_file(&self) -> PathBuf {
        self.funk_local().join("logs").join("preload-funk.log")
    }

    /// The launcher's own state file.
    pub fn state_file(&self) -> PathBuf {
        self.appdata.join("funk-larp").join("launcher.json")
    }

    pub fn sibling_saves(&self) -> [(&'static str, PathBuf); 2] {
        ["larp", "vodka"].map(|fork| (fork, self.appdata.join(fork).join("data").join(TITLE_ID)))
    }
}

/// Whether a folder looks like a FUNK install.
pub fn is_root(dir: &Path) -> bool {
    dir.join("bin").join("launch-funk.ps1").is_file() || dir.join("bin").join("larp.exe").is_file()
}

/// The configured folder if it is one, else the launcher's own folder, or its
/// parent when it sits in `bin\`.
pub fn resolve_root(configured: Option<&Path>, exe: Option<&Path>) -> Option<PathBuf> {
    if let Some(dir) = configured.filter(|d| is_root(d)) {
        return Some(dir.to_path_buf());
    }
    let dir = exe?.parent()?;
    if is_root(dir) {
        return Some(dir.to_path_buf());
    }
    let in_bin = dir
        .file_name()
        .is_some_and(|n| n.eq_ignore_ascii_case("bin"));
    dir.parent()
        .filter(|p| in_bin && is_root(p))
        .map(Path::to_path_buf)
}

/// The first line of `game-dir.txt`, unquoted.
pub fn read_game_dir(root: &Path) -> Option<PathBuf> {
    let text = fs::read_to_string(root.join("game-dir.txt")).ok()?;
    let line = text
        .trim_start_matches('\u{FEFF}')
        .lines()
        .next()?
        .trim()
        .trim_matches('"');
    (!line.is_empty()).then(|| PathBuf::from(line))
}

pub fn write_game_dir(root: &Path, game: &Path) -> Result<(), String> {
    if !game.join(GAME_EXE).is_file() {
        return Err(format!("{GAME_EXE} is not in {}", game.display()));
    }
    // With a BOM: Windows PowerShell 5.1 reads a file without one as ANSI.
    let text = format!("\u{FEFF}{}\r\n", game.display());
    crate::config::write_atomic(&root.join("game-dir.txt"), text.as_bytes())
}

fn non_empty_dir(dir: &Path) -> bool {
    fs::read_dir(dir).is_ok_and(|mut d| d.next().is_some())
}

fn folder(root: &Path, setting: Option<&str>, local: &str, default: PathBuf) -> PathBuf {
    let portable = root.join(local);
    match setting.map(str::trim) {
        Some(v) if v.eq_ignore_ascii_case("portable") || v.eq_ignore_ascii_case("local") => {
            portable
        }
        // A relative custom folder is relative to the install: the launch
        // script runs from there.
        Some(v) if !v.is_empty() && !v.eq_ignore_ascii_case("default") => root.join(v),
        _ if non_empty_dir(&portable) => portable,
        _ => default,
    }
}

#[derive(Debug, Clone)]
pub struct Install {
    pub root: PathBuf,
    pub data: PathBuf,
    pub cache: PathBuf,
}

impl Install {
    pub fn resolve(root: &Path, env: &Env) -> Install {
        let options = Ini::load(&root.join("options.ini")).unwrap_or_default();
        Install {
            root: root.to_path_buf(),
            data: folder(
                root,
                options.get("data_dir"),
                "data",
                env.appdata.join("funk-larp").join("data"),
            ),
            cache: folder(
                root,
                options.get("cache_dir"),
                "cache",
                env.funk_local().join("cache"),
            ),
        }
    }

    pub fn bin(&self) -> PathBuf {
        self.root.join("bin")
    }

    pub fn saves(&self) -> PathBuf {
        self.data.join(TITLE_ID)
    }

    /// Outside the title folder, so a save import never takes them along.
    pub fn save_backups(&self) -> PathBuf {
        self.data.join("launcher-backups")
    }

    pub fn files(&self) -> crate::config::Files {
        crate::config::Files {
            options: self.root.join("options.ini"),
            settings: self.saves().join("settings.ini"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::TempDir;

    fn env(dir: &Path) -> Env {
        Env {
            appdata: dir.join("Roaming"),
            local_appdata: dir.join("Local"),
            user_profile: dir.to_path_buf(),
        }
    }

    fn install(dir: &Path) {
        fs::create_dir_all(dir.join("bin")).unwrap();
        fs::write(dir.join("bin/larp.exe"), b"x").unwrap();
    }

    #[test]
    fn the_root_is_the_configured_folder_the_exe_folder_or_bins_parent() {
        let tmp = TempDir::new("root");
        let (a, b) = (tmp.path().join("a"), tmp.path().join("b"));
        install(&a);
        install(&b);
        assert_eq!(
            resolve_root(Some(&b), Some(&a.join("funk-launcher.exe"))),
            Some(b.clone())
        );
        assert_eq!(
            resolve_root(None, Some(&a.join("funk-launcher.exe"))),
            Some(a.clone())
        );
        assert_eq!(
            resolve_root(None, Some(&a.join("bin").join("funk-launcher.exe"))),
            Some(a.clone())
        );
        assert_eq!(
            resolve_root(Some(&tmp.path().join("gone")), Some(&a.join("x.exe"))),
            Some(a.clone())
        );
        assert_eq!(resolve_root(None, Some(&tmp.path().join("x.exe"))), None);
    }

    #[test]
    fn data_and_cache_follow_the_launch_scripts_rules() {
        let tmp = TempDir::new("folders");
        let root = tmp.path().join("root");
        install(&root);
        let env = env(tmp.path());
        let default = Install::resolve(&root, &env);
        assert_eq!(default.data, env.appdata.join("funk-larp").join("data"));
        assert_eq!(
            default.cache,
            env.local_appdata.join("funk-larp").join("cache")
        );

        // An empty portable folder does not count; a filled one does.
        fs::create_dir_all(root.join("data")).unwrap();
        fs::create_dir_all(root.join("cache/shaders")).unwrap();
        let filled = Install::resolve(&root, &env);
        assert_eq!(filled.data, default.data);
        assert_eq!(filled.cache, root.join("cache"));

        let custom = tmp.path().join("Elsewhere");
        fs::write(
            root.join("options.ini"),
            format!(
                "data_dir = portable\ncache_dir = \"{}\"\n",
                custom.display()
            ),
        )
        .unwrap();
        let chosen = Install::resolve(&root, &env);
        assert_eq!(chosen.data, root.join("data"));
        assert_eq!(chosen.cache, custom);
    }

    #[test]
    fn game_dir_is_validated_and_read_back() {
        let tmp = TempDir::new("game");
        let game = tmp.path().join("My Game");
        fs::create_dir_all(&game).unwrap();
        assert!(write_game_dir(tmp.path(), &game).is_err());
        fs::write(game.join(GAME_EXE), b"x").unwrap();
        write_game_dir(tmp.path(), &game).unwrap();
        assert_eq!(read_game_dir(tmp.path()), Some(game.clone()));
        fs::write(
            tmp.path().join("game-dir.txt"),
            format!("\"{}\"\nnext", game.display()),
        )
        .unwrap();
        assert_eq!(read_game_dir(tmp.path()), Some(game));
    }
}
