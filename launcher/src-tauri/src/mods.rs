//! Native `.dll` / `.asi` mods. `larp.exe` loads them at start from the
//! install's `mods\`, `bin\mods\` and `%LOCALAPPDATA%\larp\mods\`, folder by
//! folder and by name within each; the first copy of a name wins. A mod is
//! switched off by giving the file a `.disabled` ending, which the loader
//! does not match. Nothing here loads a mod into the launcher.

use std::fs;
use std::path::{Path, PathBuf};

use serde::Serialize;

pub const DISABLED: &str = ".disabled";
/// Removed mods are moved here, so a removal can be undone by hand.
pub const REMOVED: &str = ".removed";

#[derive(Debug, Serialize)]
pub struct Folder {
    pub path: PathBuf,
    pub exists: bool,
    /// Where the launcher installs new mods.
    pub primary: bool,
}

#[derive(Debug, Serialize)]
pub struct Mod {
    /// The mod's own file name, without the `.disabled` ending.
    pub name: String,
    pub path: PathBuf,
    pub folder: PathBuf,
    pub kind: &'static str,
    pub enabled: bool,
    pub size: u64,
    /// Load position among the enabled mods, from 1; `None` if it is off or shadowed.
    pub order: Option<usize>,
    /// Another enabled copy of the name comes first, so this one never loads.
    pub shadowed: bool,
    /// An enabled and a disabled copy share the name in one folder.
    pub duplicate: bool,
}

#[derive(Debug, Serialize)]
pub struct List {
    pub folders: Vec<Folder>,
    pub mods: Vec<Mod>,
}

/// The folders the engine searches, in the order it searches them.
pub fn folders(root: &Path, local_appdata: &Path) -> Vec<PathBuf> {
    vec![
        root.join("mods"),
        root.join("bin").join("mods"),
        local_appdata.join("larp").join("mods"),
    ]
}

fn safe_name(name: &str) -> bool {
    let stem = name.split('.').next().unwrap_or_default().to_ascii_uppercase();
    !name.is_empty()
        && !name.ends_with(['.', ' '])
        && !name.contains(['/', '\\', ':', '*', '?', '"', '<', '>', '|'])
        && !name.chars().any(char::is_control)
        && !matches!(stem.as_str(), "CON" | "PRN" | "AUX" | "NUL")
        && !(stem.len() == 4
            && (stem.starts_with("COM") || stem.starts_with("LPT"))
            && stem.as_bytes()[3].is_ascii_digit())
}

fn kind(name: &str) -> Option<&'static str> {
    let ext = Path::new(name).extension()?.to_str()?.to_ascii_lowercase();
    match ext.as_str() {
        "dll" => Some("dll"),
        "asi" => Some("asi"),
        _ => None,
    }
}

/// `(name, enabled)` of a file name that is a mod.
fn parse(file: &str) -> Option<(String, bool)> {
    let (base, enabled) = match file.strip_suffix(DISABLED) {
        Some(base) => (base, false),
        None => (file, true),
    };
    (kind(base).is_some() && safe_name(base)).then(|| (base.to_owned(), enabled))
}

/// A link or junction would let a "remove" or a rename reach outside the folder.
fn is_linked(meta: &fs::Metadata) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        meta.file_attributes() & 0x400 != 0
    }
    #[cfg(not(windows))]
    {
        meta.is_symlink()
    }
}

pub fn list(root: &Path, local_appdata: &Path) -> List {
    let dirs = folders(root, local_appdata);
    let mut mods = Vec::new();
    let mut loaded: Vec<String> = Vec::new();
    for dir in &dirs {
        let mut found: Vec<(String, bool, PathBuf, u64)> = fs::read_dir(dir)
            .into_iter()
            .flatten()
            .flatten()
            .filter_map(|e| {
                let meta = fs::symlink_metadata(e.path()).ok()?;
                if !meta.is_file() || is_linked(&meta) {
                    return None;
                }
                let file = e.file_name().into_string().ok()?;
                let (name, enabled) = parse(&file)?;
                Some((name, enabled, e.path(), meta.len()))
            })
            .collect();
        // The engine sorts whole paths, which orders by file name in one folder.
        found.sort_by(|a, b| a.2.cmp(&b.2));
        let names: Vec<String> = found.iter().filter(|f| f.1).map(|f| f.0.to_ascii_lowercase()).collect();
        for (name, enabled, path, size) in found {
            let lower = name.to_ascii_lowercase();
            let same = names.iter().filter(|n| **n == lower).count();
            let duplicate = if enabled { same > 1 } else { same > 0 };
            let shadowed = enabled && loaded.contains(&lower);
            let order = (enabled && !shadowed).then(|| {
                loaded.push(lower.clone());
                loaded.len()
            });
            mods.push(Mod {
                kind: kind(&name).unwrap_or("dll"),
                name,
                path,
                folder: dir.clone(),
                enabled,
                size,
                order,
                shadowed,
                duplicate,
            });
        }
    }
    List {
        folders: dirs
            .into_iter()
            .enumerate()
            .map(|(i, path)| Folder {
                exists: path.is_dir(),
                primary: i == 0,
                path,
            })
            .collect(),
        mods,
    }
}

/// A mod of the list, by its path: the list is read again, so a path the
/// engine would not load from is never touched.
fn find(root: &Path, local_appdata: &Path, path: &Path) -> Result<Mod, String> {
    list(root, local_appdata)
        .mods
        .into_iter()
        .find(|m| m.path == path)
        .ok_or_else(|| "That mod is no longer listed. Refresh the list.".to_owned())
}

pub fn set_enabled(root: &Path, local_appdata: &Path, path: &Path, enabled: bool) -> Result<(), String> {
    let m = find(root, local_appdata, path)?;
    if m.enabled == enabled {
        return Err("The mod is already in that state. Refresh the list.".into());
    }
    let target = if enabled {
        m.folder.join(&m.name)
    } else {
        m.folder.join(format!("{}{DISABLED}", m.name))
    };
    if fs::symlink_metadata(&target).is_ok() {
        return Err(format!("{} already exists", target.display()));
    }
    fs::rename(&m.path, &target).map_err(|e| format!("Cannot rename the mod: {e}. Close the game first."))
}

pub fn remove(root: &Path, local_appdata: &Path, path: &Path) -> Result<PathBuf, String> {
    let m = find(root, local_appdata, path)?;
    let bin = m.folder.join(REMOVED);
    fs::create_dir_all(&bin).map_err(|e| e.to_string())?;
    let stamp = chrono::Local::now().format("%Y%m%d-%H%M%S");
    let file = path.file_name().and_then(|n| n.to_str()).unwrap_or("mod");
    let target = bin.join(format!("{stamp}-{file}"));
    fs::rename(&m.path, &target).map_err(|e| format!("Cannot remove the mod: {e}. Close the game first."))?;
    Ok(target)
}

/// Copies a chosen `.dll` or `.asi` into the primary folder, never over a mod.
pub fn install(root: &Path, source: &Path) -> Result<PathBuf, String> {
    let name = source
        .file_name()
        .and_then(|n| n.to_str())
        .ok_or("The file has no name")?;
    if kind(name).is_none() || !safe_name(name) {
        return Err("Choose a .dll or .asi file".into());
    }
    let meta = fs::metadata(source).map_err(|e| format!("Cannot read the file: {e}"))?;
    if !meta.is_file() || meta.len() == 0 || meta.len() > 256 << 20 {
        return Err("That file cannot be a mod".into());
    }
    let mut header = [0u8; 2];
    {
        use std::io::Read;
        fs::File::open(source)
            .and_then(|mut f| f.read_exact(&mut header))
            .map_err(|e| format!("Cannot read the file: {e}"))?;
    }
    if &header != b"MZ" {
        return Err("That is not a Windows library".into());
    }
    let dir = root.join("mods");
    fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let target = dir.join(name);
    let off = dir.join(format!("{name}{DISABLED}"));
    if fs::symlink_metadata(&target).is_ok() || fs::symlink_metadata(&off).is_ok() {
        return Err(format!("{name} is already in the mods folder. Remove it first."));
    }
    // Installed switched off: a mod runs code in the game, so it is turned on on purpose.
    fs::copy(source, &off).map_err(|e| format!("Cannot copy the mod: {e}"))?;
    Ok(off)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::TempDir;

    fn setup() -> (TempDir, PathBuf, PathBuf) {
        let tmp = TempDir::new("mods");
        let root = tmp.path().join("root");
        let local = tmp.path().join("local");
        fs::create_dir_all(root.join("mods")).unwrap();
        fs::create_dir_all(root.join("bin").join("mods")).unwrap();
        fs::create_dir_all(local.join("larp").join("mods")).unwrap();
        (tmp, root, local)
    }

    fn mz(path: &Path) {
        fs::write(path, b"MZ\x90\x00").unwrap();
    }

    #[test]
    fn lists_in_the_engines_order_and_shadows_repeats() {
        let (_t, root, local) = setup();
        mz(&root.join("mods/b.dll"));
        mz(&root.join("mods/a.asi"));
        mz(&root.join("bin/mods/b.dll"));
        mz(&root.join("bin/mods/c.dll.disabled"));
        fs::write(root.join("mods/readme.txt"), "x").unwrap();
        let l = list(&root, &local);
        let names: Vec<_> = l.mods.iter().map(|m| (m.name.as_str(), m.enabled, m.order, m.shadowed)).collect();
        assert_eq!(
            names,
            [
                ("a.asi", true, Some(1), false),
                ("b.dll", true, Some(2), false),
                ("b.dll", true, None, true),
                ("c.dll", false, None, false),
            ]
        );
        assert_eq!(l.folders.len(), 3);
        assert!(l.folders[0].primary && l.folders[0].exists);
    }

    #[test]
    fn switching_off_and_on_renames_only_a_listed_mod() {
        let (_t, root, local) = setup();
        let file = root.join("mods/trainer.dll");
        mz(&file);
        set_enabled(&root, &local, &file, false).unwrap();
        assert!(!file.exists() && root.join("mods/trainer.dll.disabled").exists());
        assert!(set_enabled(&root, &local, &file, true).is_err(), "the old path is gone");
        let off = root.join("mods/trainer.dll.disabled");
        set_enabled(&root, &local, &off, true).unwrap();
        assert!(file.exists());
        let stray = root.join("mods/notes.txt");
        fs::write(&stray, "x").unwrap();
        assert!(set_enabled(&root, &local, &stray, false).is_err());
        assert!(set_enabled(&root, &local, &root.join("..").join("evil.dll"), false).is_err());
    }

    #[test]
    fn removing_moves_the_file_aside() {
        let (_t, root, local) = setup();
        let file = root.join("mods/old.asi");
        mz(&file);
        let moved = remove(&root, &local, &file).unwrap();
        assert!(!file.exists() && moved.exists());
        assert!(moved.starts_with(root.join("mods").join(REMOVED)));
        assert!(list(&root, &local).mods.is_empty());
    }

    #[test]
    fn installing_checks_the_file_and_never_overwrites() {
        let (t, root, local) = setup();
        let good = t.path().join("worldsmith.dll");
        mz(&good);
        let placed = install(&root, &good).unwrap();
        assert!(placed.ends_with("worldsmith.dll.disabled"));
        assert!(install(&root, &good).is_err(), "already there");
        let m = &list(&root, &local).mods[0];
        assert!(!m.enabled);
        let text = t.path().join("a.dll");
        fs::write(&text, "not a library").unwrap();
        assert!(install(&root, &text).is_err());
        let wrong = t.path().join("a.exe");
        mz(&wrong);
        assert!(install(&root, &wrong).is_err());
        let device = t.path().join("CON.dll");
        mz(&device);
        assert!(install(&root, &device).is_err());
    }

    #[test]
    fn names_that_windows_reserves_are_refused() {
        for bad in ["CON.dll", "nul.asi", "COM1.dll", "a:b.dll", "a.dll."] {
            assert!(parse(bad).is_none(), "{bad}");
        }
        assert_eq!(parse("ok.DLL.disabled"), Some(("ok.DLL".into(), false)));
    }
}
