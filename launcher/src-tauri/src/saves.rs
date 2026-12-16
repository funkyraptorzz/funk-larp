//! Save folders: scanning, verified backups, and copying a whole set into
//! FUNK. A source is only ever read. The target is never changed before a
//! verified backup of it exists.

use std::fs;
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

use serde::Serialize;

use crate::paths::{Env, Install, TITLE_ID};

const MAX_DEPTH: usize = 24;

#[derive(Debug, Clone, Serialize)]
pub struct Item {
    pub name: String,
    pub files: u64,
    pub bytes: u64,
    /// Unix milliseconds.
    pub modified: u64,
}

#[derive(Debug, Serialize)]
pub struct Set {
    pub id: String,
    pub path: PathBuf,
    pub summary: Option<Item>,
}

#[derive(Debug, Serialize)]
pub struct Scan {
    pub funk: Set,
    /// The save folders inside the FUNK set.
    pub entries: Vec<Item>,
    pub sources: Vec<Set>,
    /// Newest first.
    pub backups: Vec<Set>,
}

/// Every file under `dir` as a relative path. Links are refused: following one
/// could read or replace something outside the save folder.
fn walk(dir: &Path) -> Result<(Vec<PathBuf>, Vec<PathBuf>), String> {
    fn visit(
        base: &Path,
        rel: &Path,
        depth: usize,
        dirs: &mut Vec<PathBuf>,
        files: &mut Vec<PathBuf>,
    ) -> Result<(), String> {
        if depth > MAX_DEPTH {
            return Err("The save folder is nested too deeply".into());
        }
        let here = base.join(rel);
        let list =
            fs::read_dir(&here).map_err(|e| format!("Cannot read {}: {e}", here.display()))?;
        for item in list {
            let item = item.map_err(|e| format!("Cannot read {}: {e}", here.display()))?;
            let kind = item.file_type().map_err(|e| e.to_string())?;
            let rel = rel.join(item.file_name());
            if kind.is_symlink() {
                return Err(format!(
                    "{} is a link. Saves with links are not copied.",
                    item.path().display()
                ));
            } else if kind.is_dir() {
                dirs.push(rel.clone());
                visit(base, &rel, depth + 1, dirs, files)?;
            } else {
                files.push(rel);
            }
        }
        Ok(())
    }
    let (mut dirs, mut files) = (Vec::new(), Vec::new());
    visit(dir, Path::new(""), 0, &mut dirs, &mut files)?;
    Ok((dirs, files))
}

fn summarize(path: &Path, name: &str) -> Option<Item> {
    let meta = fs::symlink_metadata(path).ok()?;
    let mut item = Item {
        name: name.to_owned(),
        files: 0,
        bytes: 0,
        modified: 0,
    };
    let mut add = |p: &Path| {
        if let Ok(m) = fs::metadata(p) {
            item.files += 1;
            item.bytes += m.len();
            let ms = m
                .modified()
                .ok()
                .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
                .map_or(0, |d| d.as_millis() as u64);
            item.modified = item.modified.max(ms);
        }
    };
    if meta.is_dir() {
        for f in walk(path).ok()?.1 {
            add(&path.join(f));
        }
    } else {
        add(path);
    }
    (item.files > 0).then_some(item)
}

fn set_of(id: &str, path: PathBuf) -> Set {
    let summary = summarize(&path, id);
    Set {
        id: id.to_owned(),
        path,
        summary,
    }
}

pub fn scan(install: &Install, env: &Env) -> Scan {
    let funk = install.saves();
    let mut entries = Vec::new();
    // saves\<user>\<save folders>
    for user in fs::read_dir(funk.join("saves"))
        .into_iter()
        .flatten()
        .flatten()
    {
        for save in fs::read_dir(user.path()).into_iter().flatten().flatten() {
            let name = save.file_name().to_string_lossy().into_owned();
            entries.extend(summarize(&save.path(), &name));
        }
    }
    entries.sort_by_key(|e| std::cmp::Reverse(e.modified));
    let sources = env
        .sibling_saves()
        .into_iter()
        .filter(|(_, p)| p.is_dir() && !overlaps(p, &funk))
        .map(|(id, p)| set_of(id, p))
        .filter(|s| s.summary.is_some())
        .collect();
    let mut backups: Vec<Set> = fs::read_dir(install.save_backups())
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| {
            let id = e.file_name().into_string().ok()?;
            let set = set_of(&id, e.path().join(TITLE_ID));
            set.summary.is_some().then_some(set)
        })
        .collect();
    backups.sort_by(|a, b| b.id.cmp(&a.id));
    Scan {
        funk: set_of("funk-larp", funk),
        entries,
        sources,
        backups,
    }
}

/// Whether one folder is, or is inside, the other.
fn overlaps(a: &Path, b: &Path) -> bool {
    let real = |p: &Path| {
        let p = fs::canonicalize(p).unwrap_or_else(|_| p.to_path_buf());
        PathBuf::from(p.to_string_lossy().to_lowercase())
    };
    let (a, b) = (real(a), real(b));
    a.starts_with(&b) || b.starts_with(&a)
}

fn copy_tree(source: &Path, dest: &Path) -> Result<(), String> {
    let (dirs, files) = walk(source)?;
    let failed = |p: &Path, e: std::io::Error| format!("Cannot copy to {}: {e}", p.display());
    // `create_dir`, not `create_dir_all`, at the top: the destination is new.
    fs::create_dir(dest).map_err(|e| failed(dest, e))?;
    for d in dirs {
        let to = dest.join(d);
        fs::create_dir_all(&to).map_err(|e| failed(&to, e))?;
    }
    for f in files {
        let to = dest.join(&f);
        fs::copy(source.join(&f), &to).map_err(|e| failed(&to, e))?;
    }
    Ok(())
}

/// Same files and folders with the same bytes.
fn verify(source: &Path, copy: &Path) -> Result<(), String> {
    let sorted = |p: &Path| {
        walk(p).map(|(mut d, mut f)| {
            d.sort();
            f.sort();
            (d, f)
        })
    };
    let (a, b) = (sorted(source)?, sorted(copy)?);
    if a != b {
        return Err("The copy does not have the same files".into());
    }
    for f in a.1 {
        let read =
            |p: PathBuf| fs::read(&p).map_err(|e| format!("Cannot verify {}: {e}", p.display()));
        if read(source.join(&f))? != read(copy.join(&f))? {
            return Err(format!("The copy of {} differs", f.display()));
        }
    }
    Ok(())
}

fn stamp() -> String {
    chrono::Local::now().format("%Y%m%d-%H%M%S").to_string()
}

fn closed(running: bool) -> Result<(), String> {
    if running {
        Err("Close the game first".into())
    } else {
        Ok(())
    }
}

/// Copies the whole FUNK set into a new, verified backup folder and returns
/// its id.
pub fn backup(install: &Install, running: bool) -> Result<String, String> {
    closed(running)?;
    let target = install.saves();
    if summarize(&target, TITLE_ID).is_none() {
        return Err("There are no FUNK saves to back up yet".into());
    }
    let parent = install.save_backups();
    fs::create_dir_all(&parent).map_err(|e| format!("Cannot create {}: {e}", parent.display()))?;
    let base = stamp();
    let mut id = base.clone();
    let mut n = 1;
    while parent.join(&id).exists() {
        n += 1;
        id = format!("{base}-{n}");
    }
    let dir = parent.join(&id);
    fs::create_dir(&dir).map_err(|e| format!("Cannot create {}: {e}", dir.display()))?;
    let dest = dir.join(TITLE_ID);
    if let Err(e) = copy_tree(&target, &dest).and_then(|()| verify(&target, &dest)) {
        // Only the folder made just now.
        let _ = fs::remove_dir_all(&dir);
        return Err(format!("Backup failed, nothing was changed. {e}"));
    }
    Ok(id)
}

/// Replaces the FUNK set with a copy of `source`: back up, stage a full copy,
/// verify it, then swap the folders.
fn replace(install: &Install, source: &Path) -> Result<Option<String>, String> {
    let target = install.saves();
    if !source.is_dir() || summarize(source, TITLE_ID).is_none() {
        return Err("The source has no saves".into());
    }
    if overlaps(source, &target) {
        return Err("The source and the FUNK save folder are the same folder".into());
    }
    let had_saves = summarize(&target, TITLE_ID).is_some();
    let saved = had_saves.then(|| backup(install, false)).transpose()?;

    fs::create_dir_all(&install.data)
        .map_err(|e| format!("Cannot create {}: {e}", install.data.display()))?;
    let tag = format!("{}-{}", stamp(), std::process::id());
    let staging = install.data.join(format!("{TITLE_ID}.staging-{tag}"));
    let old = install.data.join(format!("{TITLE_ID}.old-{tag}"));
    if let Err(e) = copy_tree(source, &staging).and_then(|()| verify(source, &staging)) {
        let _ = fs::remove_dir_all(&staging);
        return Err(format!("Copy failed, your saves are unchanged. {e}"));
    }
    let existed = target.exists();
    if existed && let Err(e) = fs::rename(&target, &old) {
        let _ = fs::remove_dir_all(&staging);
        return Err(format!(
            "The save folder is in use, nothing was changed. {e}"
        ));
    }
    if let Err(e) = fs::rename(&staging, &target) {
        if existed && let Err(back) = fs::rename(&old, &target) {
            return Err(format!(
                "Swap failed ({e}). Your saves are in {} ({back})",
                old.display()
            ));
        }
        let _ = fs::remove_dir_all(&staging);
        return Err(format!("Swap failed, your saves are unchanged. {e}"));
    }
    // The old folder goes only when the verified backup holds it; an empty
    // set had nothing to lose but may hold files, so it is kept.
    if existed && had_saves {
        let _ = fs::remove_dir_all(&old);
    }
    Ok(saved)
}

pub fn import(
    install: &Install,
    env: &Env,
    fork: &str,
    running: bool,
) -> Result<Option<String>, String> {
    closed(running)?;
    let (_, source) = env
        .sibling_saves()
        .into_iter()
        .find(|(id, _)| *id == fork)
        .ok_or("Unknown save source")?;
    replace(install, &source)
}

pub fn restore(install: &Install, id: &str, running: bool) -> Result<Option<String>, String> {
    closed(running)?;
    // Only a name that is in the list: never a path from the caller.
    let listed = fs::read_dir(install.save_backups())
        .into_iter()
        .flatten()
        .flatten()
        .any(|e| e.file_name().to_str() == Some(id));
    if !listed {
        return Err("Unknown backup".into());
    }
    replace(install, &install.save_backups().join(id).join(TITLE_ID))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::TempDir;

    fn fixture(tmp: &TempDir) -> (Install, Env) {
        let dir = tmp.path();
        let env = Env {
            appdata: dir.join("Roaming"),
            local_appdata: dir.join("Local"),
            user_profile: dir.into(),
        };
        let install = Install {
            root: dir.join("root"),
            data: env.appdata.join("funk-larp").join("data"),
            cache: dir.join("cache"),
        };
        (install, env)
    }

    fn put(path: PathBuf, text: &str) {
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }

    fn snapshot(dir: &Path) -> Vec<(PathBuf, Vec<u8>)> {
        let mut files: Vec<_> = walk(dir)
            .unwrap()
            .1
            .into_iter()
            .map(|f| (f.clone(), fs::read(dir.join(f)).unwrap()))
            .collect();
        files.sort();
        files
    }

    #[test]
    fn import_backs_up_the_target_and_leaves_the_source_alone() {
        let tmp = TempDir::new("import");
        let (install, env) = fixture(&tmp);
        let source = env.sibling_saves()[0].1.clone();
        put(source.join("saves/u/slot/a.bin"), "from larp");
        put(source.join("settings.ini"), "[picture]\n");
        put(install.saves().join("saves/u/slot/a.bin"), "funk");
        put(
            install.saves().join("only-funk.txt"),
            "keep me in the backup",
        );
        let (before_source, before_target) = (snapshot(&source), snapshot(&install.saves()));

        let id = import(&install, &env, "larp", false).unwrap().unwrap();

        assert_eq!(snapshot(&source), before_source);
        assert_eq!(snapshot(&install.saves()), before_source);
        assert_eq!(
            snapshot(&install.save_backups().join(&id).join(TITLE_ID)),
            before_target
        );
        let leftovers: Vec<_> = fs::read_dir(&install.data)
            .unwrap()
            .flatten()
            .map(|e| e.file_name())
            .collect();
        assert_eq!(leftovers.len(), 2, "{leftovers:?}");

        restore(&install, &id, false).unwrap();
        assert_eq!(snapshot(&install.saves()), before_target);
        assert_eq!(scan(&install, &env).backups.len(), 2);
    }

    #[test]
    fn nothing_happens_while_the_game_runs() {
        let tmp = TempDir::new("running");
        let (install, env) = fixture(&tmp);
        put(install.saves().join("a"), "funk");
        put(env.sibling_saves()[1].1.join("b"), "vodka");
        assert!(backup(&install, true).is_err());
        assert!(import(&install, &env, "vodka", true).is_err());
        assert!(restore(&install, "x", true).is_err());
        assert!(!install.save_backups().exists());
        assert_eq!(fs::read(install.saves().join("a")).unwrap(), b"funk");
    }

    #[test]
    fn a_failed_backup_aborts_the_import() {
        let tmp = TempDir::new("abort");
        let (install, env) = fixture(&tmp);
        put(install.saves().join("a"), "funk");
        put(env.sibling_saves()[0].1.join("b"), "larp");
        // A file where the backup folder should be.
        put(install.save_backups(), "in the way");
        assert!(import(&install, &env, "larp", false).is_err());
        assert_eq!(fs::read(install.saves().join("a")).unwrap(), b"funk");
        assert!(!install.saves().join("b").exists());
    }

    #[test]
    fn unknown_sources_and_the_target_itself_are_refused() {
        let tmp = TempDir::new("same");
        let (mut install, env) = fixture(&tmp);
        put(env.sibling_saves()[0].1.join("b"), "larp");
        // FUNK configured to use the other fork's data folder.
        install.data = env.appdata.join("larp").join("data");
        assert!(
            import(&install, &env, "larp", false)
                .unwrap_err()
                .contains("same folder")
        );
        assert!(import(&install, &env, r"..\..", false).is_err());
        assert!(restore(&install, "..", false).is_err());
        assert!(scan(&install, &env).sources.is_empty());
    }

    #[test]
    fn import_into_an_empty_target_needs_no_backup() {
        let tmp = TempDir::new("empty");
        let (install, env) = fixture(&tmp);
        put(env.sibling_saves()[0].1.join("saves/u/s/f"), "larp");
        assert_eq!(import(&install, &env, "larp", false).unwrap(), None);
        assert_eq!(scan(&install, &env).entries.len(), 1);
    }
}
