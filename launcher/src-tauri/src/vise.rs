//! VISE (MIT, `letilav0/VISE`): install, update and uninstall in one click,
//! following its `docs/launcher-integration.md`.
//!
//! - The newest stable release is read from the GitHub API; its
//!   `VISE-Runner-Bundle-<ver>-windows-x64.zip` is checked against the
//!   release's `SHA256SUMS.txt` before it is opened.
//! - Inside, every file is checked against the bundle's own `SHA256SUMS.txt`
//!   (only listed, verified files are placed), and an entry outside the
//!   single top folder, with `..`, a root, a drive or a link stops the install.
//! - Files go into `bin\` beside `larp.exe` through a staging folder in `bin\`
//!   and are swapped in one by one; a failure puts every replaced file back.
//! - `vise.ini`, the bundle's `preserved_user_files` and scripts or mods the
//!   user changed are never overwritten; a plugin or script the user moved to
//!   `.disabled\` is updated there; with `xinput1_4.dll.off` (VISE switched
//!   off) the new proxy goes there too.
//! - A `xinput1_4.dll` that is not VISE's is kept as
//!   `xinput1_4.dll.pre-vise.bak` (a new name if that is taken), and put back
//!   on uninstall.
//! - `.vise-manifest.json` records each placed file and its SHA-256, so an
//!   update removes what the old version had and the new one does not, and
//!   uninstall removes only files that are still exactly as placed.

use std::collections::BTreeMap;
use std::fs::{self, File};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

pub const API: &str = "https://api.github.com/repos/letilav0/VISE/releases/latest";
const DOWNLOADS: &str = "https://github.com/letilav0/VISE/releases/download/";
pub const MANIFEST: &str = ".vise-manifest.json";
const SCHEMA: &str = "funk.vise_manifest.v1";
const PROXY: &str = "xinput1_4.dll";
const PROXY_OFF: &str = "xinput1_4.dll.off";
const PROXY_BACKUP: &str = "xinput1_4.dll.pre-vise.bak";
/// User files VISE's own installer never overwrites, besides the bundle's list.
const USER_FILES: [&str; 3] = ["vise.ini", "plugins/vise-menu-settings.json", "plugins/vise-mnk.ini"];
const MAX_ZIP: u64 = 256 << 20;
const MAX_FILE: u64 = 128 << 20;

pub type Report<'a> = &'a mut dyn FnMut(crate::release::Progress);

fn say(report: Report<'_>, stage: &'static str, message: impl Into<String>, bytes: u64, total: Option<u64>) {
    report(crate::release::Progress { stage, message: message.into(), bytes, total });
}

/// `VISE-Runner-Bundle-<ver>-windows-x64.zip` gives `<ver>` (two to four
/// numbers, as `^VISE-Runner-Bundle-(\d+(?:\.\d+){1,3})-windows-x64\.zip$`).
pub fn bundle_version(name: &str) -> Option<&str> {
    let v = name.strip_prefix("VISE-Runner-Bundle-")?.strip_suffix("-windows-x64.zip")?;
    let parts: Vec<&str> = v.split('.').collect();
    ((2..=4).contains(&parts.len()) && parts.iter().all(|p| !p.is_empty() && p.bytes().all(|b| b.is_ascii_digit())))
        .then_some(v)
}

/// The newest stable release's Windows bundle.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Latest {
    pub tag: String,
    pub version: String,
    pub zip_name: String,
    pub zip_url: String,
    pub zip_size: u64,
    pub sums_url: String,
}

/// The Windows bundle and `SHA256SUMS.txt` of a `releases/latest` answer.
/// Drafts and pre-releases are refused, and only download addresses of the
/// VISE repository are taken.
pub fn latest_from(json: &str) -> Result<Latest, String> {
    let v: serde_json::Value = serde_json::from_str(json).map_err(|e| format!("GitHub's answer is not a release: {e}"))?;
    if v["draft"].as_bool() == Some(true) || v["prerelease"].as_bool() == Some(true) {
        return Err("The latest VISE release is a draft or a pre-release; it is not installed automatically.".into());
    }
    let tag = v["tag_name"].as_str().ok_or("The release has no tag")?.to_owned();
    let mut zip = None;
    let mut sums = None;
    for a in v["assets"].as_array().ok_or("The release lists no files")? {
        let (Some(name), Some(url)) = (a["name"].as_str(), a["browser_download_url"].as_str()) else {
            continue;
        };
        let ours = url.starts_with(DOWNLOADS) && url.rsplit('/').next() == Some(name);
        if !ours {
            continue;
        }
        if let Some(version) = bundle_version(name) {
            zip = Some((name.to_owned(), version.to_owned(), url.to_owned(), a["size"].as_u64().unwrap_or(0)));
        } else if name == "SHA256SUMS.txt" {
            sums = Some(url.to_owned());
        }
    }
    let (zip_name, version, zip_url, zip_size) =
        zip.ok_or_else(|| format!("VISE {tag} has no VISE-Runner-Bundle-<version>-windows-x64.zip"))?;
    let sums_url = sums.ok_or_else(|| format!("VISE {tag} has no SHA256SUMS.txt, so it cannot be verified"))?;
    Ok(Latest { tag, version, zip_name, zip_url, zip_size, sums_url })
}

fn agent(timeout: Duration) -> ureq::Agent {
    ureq::Agent::config_builder()
        .https_only(true)
        .timeout_connect(Some(Duration::from_secs(15)))
        .timeout_global(Some(timeout))
        .user_agent("funk-launcher")
        .build()
        .into()
}

pub fn fetch_latest() -> Result<Latest, String> {
    let body = agent(Duration::from_secs(20))
        .get(API)
        .header("Accept", "application/vnd.github+json")
        .call()
        .map_err(|e| format!("Could not check VISE releases. {}", crate::runtimes::net_problem(&e)))?
        .body_mut()
        .with_config()
        .limit(4 << 20)
        .read_to_string()
        .map_err(|e| e.to_string())?;
    latest_from(&body)
}

/// Downloads the bundle into `dir` and checks it against the release's
/// `SHA256SUMS.txt`. Returns the verified file.
pub fn download(latest: &Latest, dir: &Path, report: Report<'_>) -> Result<PathBuf, String> {
    let agent = agent(Duration::from_secs(900));
    say(report, "checking", format!("Fetching checksums for VISE {}", latest.tag), 0, None);
    let sums = agent
        .get(&latest.sums_url)
        .call()
        .map_err(|e| format!("Could not download VISE's checksums. {}", crate::runtimes::net_problem(&e)))?
        .body_mut()
        .with_config()
        .limit(64 * 1024)
        .read_to_string()
        .map_err(|e| e.to_string())?;
    let expected = crate::release::parse_sum(&sums, &latest.zip_name)
        .ok_or_else(|| format!("SHA256SUMS.txt has no entry for {}", latest.zip_name))?;
    fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    let part = dir.join(format!("{}.part", latest.zip_name));
    let mut response = agent
        .get(&latest.zip_url)
        .call()
        .map_err(|e| format!("Could not download VISE {}. {}", latest.tag, crate::runtimes::net_problem(&e)))?;
    let total = response.body().content_length().or(Some(latest.zip_size).filter(|s| *s > 0));
    if total.is_some_and(|t| t > MAX_ZIP) {
        return Err("The VISE bundle is larger than expected".into());
    }
    let mut out = File::create(&part).map_err(|e| e.to_string())?;
    let result = (|| {
        let mut reader = response.body_mut().with_config().limit(MAX_ZIP + 1).reader();
        let mut hash = Sha256::new();
        let mut buf = vec![0u8; 128 * 1024];
        let (mut bytes, mut last) = (0u64, Instant::now());
        loop {
            let n = reader.read(&mut buf).map_err(|_| "The connection was lost".to_owned())?;
            if n == 0 {
                break;
            }
            bytes += n as u64;
            if bytes > MAX_ZIP {
                return Err("The VISE bundle is larger than expected".to_owned());
            }
            hash.update(&buf[..n]);
            out.write_all(&buf[..n]).map_err(|e| e.to_string())?;
            if last.elapsed() >= Duration::from_millis(100) {
                say(report, "downloading", format!("Downloading VISE {}", latest.tag), bytes, total);
                last = Instant::now();
            }
        }
        say(report, "verifying", "Verifying SHA-256", bytes, total);
        out.sync_all().map_err(|e| e.to_string())?;
        let actual = format!("{:x}", hash.finalize());
        if actual != expected {
            return Err(format!("SHA-256 mismatch for {}: expected {expected}, received {actual}. Nothing was installed.", latest.zip_name));
        }
        Ok(())
    })();
    drop(out);
    if let Err(e) = result {
        let _ = fs::remove_file(&part);
        return Err(e);
    }
    let done = dir.join(&latest.zip_name);
    fs::rename(&part, &done).map_err(|e| e.to_string())?;
    Ok(done)
}

// ---------------------------------------------------------------------------
// The archive
// ---------------------------------------------------------------------------

/// A bundle-relative path (`plugins/vise-menu.asi`) that stays inside the
/// folder it is placed in: no `..`, `.`, root, drive, backslash or name
/// Windows would change.
fn safe_rel(rel: &str) -> bool {
    !rel.is_empty()
        && !rel.contains('\\')
        && rel.split('/').all(|p| {
            !p.is_empty()
                && p != "."
                && p != ".."
                && !p.contains([':', '*', '?', '"', '<', '>', '|'])
                && !p.ends_with(['.', ' '])
                && !p.chars().any(char::is_control)
        })
}

/// An archive entry's place in the bundle: `Ok(None)` for a folder, the
/// relative path for a file, an error for anything outside the top folder.
fn entry_rel(raw: &str, top: &str) -> Result<Option<String>, String> {
    let bad = || format!("The VISE bundle has an unsafe entry ({raw}); nothing was installed.");
    let rest = raw.strip_prefix(top).and_then(|r| r.strip_prefix('/')).ok_or_else(bad)?;
    if rest.is_empty() {
        return Ok(None);
    }
    let (rest, dir) = match rest.strip_suffix('/') {
        Some(r) => (r, true),
        None => (rest, false),
    };
    if !safe_rel(rest) {
        return Err(bad());
    }
    Ok((!dir).then(|| rest.to_owned()))
}

/// `SHA256SUMS.txt` (`<sha256>  <path>`) as path and lowercase hash.
fn parse_sums(text: &str) -> Result<BTreeMap<String, String>, String> {
    let mut out = BTreeMap::new();
    for line in text.lines().map(str::trim).filter(|l| !l.is_empty()) {
        let (hash, path) = line.split_once(char::is_whitespace).ok_or("SHA256SUMS.txt has a line it cannot read")?;
        let path = path.trim_start().trim_start_matches('*').trim_start_matches("./");
        if hash.len() != 64 || !hash.bytes().all(|b| b.is_ascii_hexdigit()) || !safe_rel(path) {
            return Err(format!("SHA256SUMS.txt has an unsafe or broken line: {line}"));
        }
        out.insert(path.to_owned(), hash.to_ascii_lowercase());
    }
    Ok(out)
}

/// `vise-bundle.json`.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
struct BundleManifest {
    schema: String,
    version: String,
    platform: String,
    entry_proxy: String,
    preserved_user_files: Vec<String>,
}

fn sha_file(path: &Path) -> Option<String> {
    let mut file = File::open(path).ok()?;
    let mut hash = Sha256::new();
    let mut buf = vec![0u8; 128 * 1024];
    loop {
        let n = file.read(&mut buf).ok()?;
        if n == 0 {
            break;
        }
        hash.update(&buf[..n]);
    }
    Some(format!("{:x}", hash.finalize()))
}

/// A folder that removes itself.
struct Scratch(PathBuf);

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// The verified files of a bundle, extracted into `stage`.
struct Staged {
    files: Vec<(String, PathBuf, String)>,
    preserved: Vec<String>,
}

fn stage(zip_path: &Path, version: &str, stage: &Path) -> Result<Staged, String> {
    let top = format!("VISE-Runner-Bundle-{version}-windows-x64");
    let mut zip = zip::ZipArchive::new(File::open(zip_path).map_err(|e| e.to_string())?)
        .map_err(|e| format!("Opening the VISE bundle: {e}"))?;
    // Every entry first: one unsafe entry refuses the whole archive.
    for i in 0..zip.len() {
        let entry = zip.by_index_raw(i).map_err(|e| e.to_string())?;
        let is_link = entry.unix_mode().is_some_and(|m| m & 0o170000 == 0o120000);
        if is_link || entry.enclosed_name().is_none() {
            return Err(format!("The VISE bundle has a link or unsafe entry ({}); nothing was installed.", entry.name()));
        }
        entry_rel(entry.name(), &top)?;
    }
    let sums = {
        let mut entry = zip
            .by_name(&format!("{top}/SHA256SUMS.txt"))
            .map_err(|_| format!("The bundle has no {top}/SHA256SUMS.txt"))?;
        let mut text = String::new();
        entry.by_ref().take(1 << 20).read_to_string(&mut text).map_err(|e| e.to_string())?;
        parse_sums(&text)?
    };
    for required in [PROXY, "vise_core.dll", "vise-bundle.json"] {
        if !sums.contains_key(required) {
            return Err(format!("The bundle's SHA256SUMS.txt does not list {required}"));
        }
    }
    let mut files = Vec::new();
    for (rel, expected) in &sums {
        let mut entry = zip
            .by_name(&format!("{top}/{rel}"))
            .map_err(|_| format!("The bundle lists {rel} but does not have it"))?;
        let dest = at(stage, rel);
        if let Some(parent) = dest.parent() {
            fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        }
        let mut out = File::create(&dest).map_err(|e| e.to_string())?;
        let mut hash = Sha256::new();
        let mut buf = vec![0u8; 128 * 1024];
        let mut bytes = 0u64;
        loop {
            let n = entry.read(&mut buf).map_err(|e| format!("Reading {rel}: {e}"))?;
            if n == 0 {
                break;
            }
            bytes += n as u64;
            if bytes > MAX_FILE {
                return Err(format!("{rel} is larger than expected"));
            }
            hash.update(&buf[..n]);
            out.write_all(&buf[..n]).map_err(|e| e.to_string())?;
        }
        out.sync_all().map_err(|e| e.to_string())?;
        let actual = format!("{:x}", hash.finalize());
        if actual != *expected {
            return Err(format!("SHA-256 mismatch for {rel} inside the bundle; nothing was installed."));
        }
        files.push((rel.clone(), dest, actual));
    }
    let manifest: BundleManifest = fs::read_to_string(stage.join("vise-bundle.json"))
        .ok()
        .and_then(|t| serde_json::from_str(t.trim_start_matches('\u{FEFF}')).ok())
        .ok_or("The bundle's vise-bundle.json cannot be read")?;
    if manifest.schema != "vise.bundle_manifest.v1"
        || manifest.platform != "windows-x64"
        || manifest.version != version
        || !manifest.entry_proxy.eq_ignore_ascii_case(PROXY)
    {
        return Err(format!(
            "vise-bundle.json does not describe a Windows VISE {version} bundle (schema {}, platform {}, version {}, proxy {})",
            manifest.schema, manifest.platform, manifest.version, manifest.entry_proxy
        ));
    }
    let preserved = manifest.preserved_user_files.into_iter().filter(|p| safe_rel(p)).collect();
    Ok(Staged { files, preserved })
}

// ---------------------------------------------------------------------------
// The install record and placing files
// ---------------------------------------------------------------------------

/// `.vise-manifest.json` in `bin\`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Manifest {
    pub schema: String,
    pub version: String,
    pub installed_at: String,
    /// Each placed file (relative to `bin\`, `/` separated) and its SHA-256.
    pub files: BTreeMap<String, String>,
    /// The `xinput1_4.dll` that was there before VISE, kept under this name.
    pub proxy_backup: Option<String>,
}

fn manifest_path(bin: &Path) -> PathBuf {
    bin.join(MANIFEST)
}

pub fn read_manifest(bin: &Path) -> Option<Manifest> {
    let m: Manifest = serde_json::from_slice(&fs::read(manifest_path(bin)).ok()?).ok()?;
    (m.schema == SCHEMA).then_some(m)
}

fn at(bin: &Path, rel: &str) -> PathBuf {
    rel.split('/').fold(bin.to_path_buf(), |p, part| p.join(part))
}

/// `dir/.disabled/name` for `dir/name` under `plugins/` or `scripts/`.
fn disabled_twin(rel: &str) -> Option<String> {
    let (dir, name) = rel.rsplit_once('/')?;
    let top = dir.split('/').next()?;
    (matches!(top, "plugins" | "scripts") && !dir.ends_with(".disabled")).then(|| format!("{dir}/.disabled/{name}"))
}

/// A free name for the old proxy: `xinput1_4.dll.pre-vise.bak`, then `-2`, …
/// An existing backup is never overwritten.
fn backup_name(bin: &Path) -> String {
    (1..)
        .map(|n| if n == 1 { PROXY_BACKUP.to_owned() } else { format!("{PROXY_BACKUP}-{n}") })
        .find(|name| !bin.join(name).exists())
        .unwrap_or_else(|| PROXY_BACKUP.to_owned())
}

/// A `xinput1_4.dll` in `bin\` that is not VISE's: VISE's own record (ours,
/// or `vise-bundle.json` from its installer) does not account for it.
pub fn foreign_proxy(bin: &Path) -> bool {
    let proxy = bin.join(PROXY);
    if !proxy.is_file() {
        return false;
    }
    let hash = sha_file(&proxy);
    match read_manifest(bin) {
        Some(m) => m.files.get(PROXY) != hash.as_ref(),
        None => !bin.join("vise-bundle.json").is_file(),
    }
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct Outcome {
    pub version: String,
    /// Files placed or updated.
    pub placed: usize,
    /// Files kept because they are the user's (settings, changed scripts).
    pub kept: Vec<String>,
    /// Old VISE files the new version does not have, removed.
    pub removed: usize,
    /// Where a foreign `xinput1_4.dll` was kept.
    pub proxy_backup: Option<String>,
    /// VISE is switched off (`xinput1_4.dll.off`).
    pub disabled: bool,
}

/// One change `place` made, so a failure can take it back.
enum Step {
    /// A file put at `dest`; what was there before moved to `aside`.
    Placed { dest: PathBuf, aside: Option<PathBuf> },
    /// A foreign proxy renamed from `from` to `to` (its backup name).
    Kept { from: PathBuf, to: PathBuf },
}

/// Takes back `steps`, newest first.
fn undo(steps: &mut Vec<Step>) {
    for step in steps.drain(..).rev() {
        match step {
            Step::Placed { dest, aside } => {
                let _ = fs::remove_file(&dest);
                if let Some(aside) = aside {
                    let _ = fs::rename(&aside, &dest);
                }
            }
            Step::Kept { from, to } => {
                let _ = fs::rename(&to, &from);
            }
        }
    }
}

/// What `stage` verified, placed into `bin\`: a failure puts back every
/// file it replaced and removes every file it added.
fn place(bin: &Path, staged: Staged, version: &str) -> Result<Outcome, String> {
    let old = read_manifest(bin).unwrap_or_default();
    let owned = |rel: &str, path: &Path| old.files.get(rel).is_some_and(|h| sha_file(path).as_ref() == Some(h));
    let switched_off = !bin.join(PROXY).exists() && bin.join(PROXY_OFF).is_file();
    // Decided before anything is placed: vise-bundle.json sorts before the proxy.
    let foreign = foreign_proxy(bin);
    let mut out = Outcome { version: version.to_owned(), disabled: switched_off, ..Outcome::default() };
    let mut manifest = Manifest {
        schema: SCHEMA.into(),
        version: version.into(),
        installed_at: chrono::Local::now().format("%Y-%m-%dT%H:%M:%S").to_string(),
        files: BTreeMap::new(),
        proxy_backup: old.proxy_backup.clone(),
    };
    let mut done: Vec<Step> = Vec::new();
    let pid = std::process::id();
    let result = (|| -> Result<(), String> {
        for (rel, staged_path, sha) in &staged.files {
            // Where it goes: the switched-off proxy, or a copy the user disabled.
            let mut dest_rel = rel.clone();
            if rel == PROXY && switched_off {
                dest_rel = PROXY_OFF.into();
            } else if let Some(twin) = disabled_twin(rel)
                && !at(bin, rel).exists()
                && at(bin, &twin).is_file()
            {
                dest_rel = twin;
            }
            let dest = at(bin, &dest_rel);
            let user_file = USER_FILES.contains(&rel.as_str()) || staged.preserved.iter().any(|p| p == rel);
            if dest.exists() {
                let current = sha_file(&dest);
                if current.as_ref() == Some(sha) {
                    manifest.files.insert(dest_rel, sha.clone());
                    continue;
                }
                let users = user_file
                    || ((rel.starts_with("scripts/") || rel.starts_with("mods/")) && !owned(&dest_rel, &dest));
                if users {
                    if owned(&dest_rel, &dest)
                        && let Some(current) = current
                    {
                        // Placed by us and untouched: still VISE's, still kept.
                        manifest.files.insert(dest_rel, current);
                    } else {
                        out.kept.push(dest_rel);
                    }
                    continue;
                }
            }
            if let Some(parent) = dest.parent() {
                fs::create_dir_all(parent).map_err(|e| e.to_string())?;
            }
            let mut aside = None;
            if dest.exists() {
                if dest_rel == PROXY && foreign {
                    // Someone else's proxy: kept for good under its own name.
                    let name = backup_name(bin);
                    fs::rename(&dest, bin.join(&name))
                        .map_err(|e| format!("Keeping the old {PROXY} as {name}: {e}. Close the game and try again."))?;
                    done.push(Step::Kept { from: dest.clone(), to: bin.join(&name) });
                    manifest.proxy_backup = Some(name.clone());
                    out.proxy_backup = Some(name);
                } else {
                    let moved = dest.with_file_name(format!(
                        "{}.vise-old-{pid}",
                        dest.file_name().unwrap_or_default().to_string_lossy()
                    ));
                    fs::rename(&dest, &moved)
                        .map_err(|e| format!("Replacing {dest_rel}: {e}. Close the game and try again."))?;
                    aside = Some(moved);
                }
            }
            if let Err(e) = fs::rename(staged_path, &dest) {
                if let Some(a) = &aside {
                    let _ = fs::rename(a, &dest);
                }
                return Err(format!("Placing {dest_rel}: {e}. Close the game and try again."));
            }
            done.push(Step::Placed { dest, aside });
            manifest.files.insert(dest_rel, sha.clone());
            out.placed += 1;
        }
        Ok(())
    })();
    if let Err(e) = result {
        undo(&mut done);
        return Err(e);
    }
    let text = match serde_json::to_vec_pretty(&manifest) {
        Ok(t) => t,
        Err(e) => {
            undo(&mut done);
            return Err(e.to_string());
        }
    };
    if let Err(e) = crate::config::write_atomic(&manifest_path(bin), &text) {
        undo(&mut done);
        return Err(e);
    }
    // Committed: the old copies go, and so do old VISE files this version
    // no longer ships, if they are still exactly as placed.
    for step in done {
        if let Step::Placed { aside: Some(a), .. } = step {
            let _ = fs::remove_file(a);
        }
    }
    for (rel, hash) in &old.files {
        let path = at(bin, rel);
        if !manifest.files.contains_key(rel) && sha_file(&path).as_ref() == Some(hash) && fs::remove_file(&path).is_ok() {
            out.removed += 1;
            prune(bin, &path);
        }
    }
    Ok(out)
}

/// Removes the empty folders between `file` and `bin\` (never `bin\` itself).
fn prune(bin: &Path, file: &Path) {
    let mut dir = file.parent();
    while let Some(d) = dir {
        if d == bin || !d.starts_with(bin) || fs::remove_dir(d).is_err() {
            break;
        }
        dir = d.parent();
    }
}

/// Installs or updates from a downloaded, verified bundle.
pub fn install_zip(bin: &Path, zip: &Path, version: &str, report: Report<'_>) -> Result<Outcome, String> {
    if crate::process::game_running() {
        return Err("Close the game first: VISE's files are loaded by it.".into());
    }
    if !bin.join("larp.exe").is_file() {
        return Err("bin\\larp.exe is missing: VISE goes beside it.".into());
    }
    say(report, "verifying", "Checking every file of the bundle", 0, None);
    let scratch = Scratch(bin.join(format!(".vise-stage-{}", std::process::id())));
    let _ = fs::remove_dir_all(&scratch.0);
    fs::create_dir_all(&scratch.0).map_err(|e| e.to_string())?;
    let staged = stage(zip, version, &scratch.0)?;
    say(report, "apply", "Installing VISE", 0, None);
    place(bin, staged, version)
}

/// Removes the files VISE placed that are still as placed, puts a kept
/// foreign `xinput1_4.dll` back, and removes the record.
pub fn uninstall(bin: &Path) -> Result<Outcome, String> {
    if crate::process::game_running() {
        return Err("Close the game first: VISE's files are loaded by it.".into());
    }
    let m = read_manifest(bin).ok_or("VISE was not installed by this launcher (no .vise-manifest.json). Use VISE's own Install-VISE.cmd /uninstall.")?;
    let mut out = Outcome { version: m.version.clone(), ..Outcome::default() };
    for (rel, hash) in &m.files {
        let path = at(bin, rel);
        if !path.is_file() {
            continue;
        }
        if sha_file(&path).as_ref() == Some(hash) {
            fs::remove_file(&path).map_err(|e| format!("Removing {rel}: {e}. Close the game and try again."))?;
            out.removed += 1;
            prune(bin, &path);
        } else {
            out.kept.push(rel.clone());
        }
    }
    if let Some(name) = &m.proxy_backup
        && bin.join(name).is_file()
        && !bin.join(PROXY).exists()
    {
        fs::rename(bin.join(name), bin.join(PROXY)).map_err(|e| format!("Putting back {PROXY}: {e}"))?;
        out.proxy_backup = Some(name.clone());
    }
    fs::remove_file(manifest_path(bin)).map_err(|e| e.to_string())?;
    Ok(out)
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct Status {
    /// The installed version: ours, else `vise-bundle.json` of VISE's own installer.
    pub installed: Option<String>,
    /// Installed by this launcher (it can update and uninstall it cleanly).
    pub managed: bool,
    /// `xinput1_4.dll` is VISE's and in place (not `.off`).
    pub enabled: bool,
    /// A `xinput1_4.dll` that is not VISE's is in `bin\`.
    pub foreign_proxy: bool,
}

pub fn status(bin: &Path) -> Status {
    let managed = read_manifest(bin);
    let installed = managed.as_ref().map(|m| m.version.clone()).or_else(|| {
        let text = fs::read_to_string(bin.join("vise-bundle.json")).ok()?;
        let m: BundleManifest = serde_json::from_str(text.trim_start_matches('\u{FEFF}')).ok()?;
        (!m.version.is_empty()).then_some(m.version)
    });
    let foreign = foreign_proxy(bin);
    Status {
        enabled: installed.is_some() && bin.join(PROXY).is_file() && !foreign,
        managed: managed.is_some(),
        installed,
        foreign_proxy: foreign,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::TempDir;
    use zip::write::SimpleFileOptions;

    const VER: &str = "0.6.2";

    fn sha(bytes: &[u8]) -> String {
        format!("{:x}", Sha256::digest(bytes))
    }

    fn bundle_json(version: &str) -> String {
        format!(
            r#"{{"schema":"vise.bundle_manifest.v1","version":"{version}","platform":"windows-x64","abi":"1.1","entry_proxy":"xinput1_4.dll","core_library":"vise_core.dll","bundled_plugins":["plugins/vise-menu.asi"],"preserved_user_files":["vise.ini","plugins/vise-menu-settings.json","plugins/vise-mnk.ini"]}}"#
        )
    }

    /// A bundle with `files`, listed in its SHA256SUMS.txt (except `unlisted`).
    fn make_zip(path: &Path, version: &str, files: &[(&str, &[u8])], extra: &[(&str, &[u8])]) {
        let top = format!("VISE-Runner-Bundle-{version}-windows-x64");
        let mut w = zip::ZipWriter::new(File::create(path).unwrap());
        let o = SimpleFileOptions::default();
        let json = bundle_json(version);
        let mut all: Vec<(&str, &[u8])> = files.to_vec();
        all.push(("vise-bundle.json", json.as_bytes()));
        let mut sums = String::new();
        for (name, bytes) in &all {
            sums.push_str(&format!("{}  {name}\n", sha(bytes)));
            w.start_file(format!("{top}/{name}"), o).unwrap();
            w.write_all(bytes).unwrap();
        }
        w.start_file(format!("{top}/SHA256SUMS.txt"), o).unwrap();
        w.write_all(sums.as_bytes()).unwrap();
        for (name, bytes) in extra {
            w.start_file(*name, o).unwrap();
            w.write_all(bytes).unwrap();
        }
        w.finish().unwrap();
    }

/// A bundle file: a function argument, so each byte string becomes a slice.
    fn e(name: &'static str, bytes: &'static [u8]) -> (&'static str, &'static [u8]) {
        (name, bytes)
    }

    fn base() -> Vec<(&'static str, &'static [u8])> {
        vec![
            e("xinput1_4.dll", b"vise proxy 1"),
            e("vise_core.dll", b"core 1"),
            e("vise.ini", b"enable_overlay = true\n"),
            e("plugins/vise-menu.asi", b"menu 1"),
            e("scripts/starter.luau", b"print('hi')"),
        ]
    }

    fn install(bin: &Path, zip: &Path, version: &str) -> Result<Outcome, String> {
        install_zip(bin, zip, version, &mut |_| {})
    }

    fn setup(tag: &str) -> (TempDir, PathBuf) {
        let tmp = TempDir::new(tag);
        let bin = tmp.path().join("bin");
        fs::create_dir_all(&bin).unwrap();
        fs::write(bin.join("larp.exe"), b"runner").unwrap();
        (tmp, bin)
    }

    #[test]
    fn only_a_stable_windows_bundle_of_the_vise_repository_is_taken() {
        assert_eq!(bundle_version("VISE-Runner-Bundle-0.6.2-windows-x64.zip"), Some("0.6.2"));
        assert_eq!(bundle_version("VISE-Runner-Bundle-1.2.3.4-windows-x64.zip"), Some("1.2.3.4"));
        assert_eq!(bundle_version("VISE-Runner-Bundle-1-windows-x64.zip"), None);
        assert_eq!(bundle_version("VISE-Runner-Bundle-0.6.2-rc1-windows-x64.zip"), None);
        assert_eq!(bundle_version("VISE-Linux-Runner-Bundle-0.6.2-linux-x64.tar.gz"), None);
        let dl = "https://github.com/letilav0/VISE/releases/download/v0.6.2";
        let json = format!(
            r#"{{"tag_name":"v0.6.2","draft":false,"prerelease":false,"assets":[
            {{"name":"VISE-Developer-SDK-0.6.2-windows-x64.zip","browser_download_url":"{dl}/VISE-Developer-SDK-0.6.2-windows-x64.zip","size":1}},
            {{"name":"VISE-Runner-Bundle-0.6.2-windows-x64.zip","browser_download_url":"{dl}/VISE-Runner-Bundle-0.6.2-windows-x64.zip","size":4096}},
            {{"name":"SHA256SUMS.txt","browser_download_url":"{dl}/SHA256SUMS.txt","size":300}}]}}"#
        );
        let latest = latest_from(&json).unwrap();
        assert_eq!((latest.version.as_str(), latest.zip_size), ("0.6.2", 4096));
        assert!(latest.sums_url.ends_with("/SHA256SUMS.txt"));
        assert!(latest_from(&json.replace(r#""prerelease":false"#, r#""prerelease":true"#)).is_err());
        assert!(latest_from(&json.replace("letilav0/VISE", "evil/VISE")).is_err(), "only the VISE repository");
        assert!(latest_from(&json.replace("SHA256SUMS.txt", "sums.txt")).unwrap_err().contains("SHA256SUMS"));
    }

    #[test]
    fn entries_outside_the_bundle_folder_are_refused() {
        let top = "VISE-Runner-Bundle-0.6.2-windows-x64";
        assert_eq!(entry_rel(&format!("{top}/plugins/a.asi"), top).unwrap().as_deref(), Some("plugins/a.asi"));
        assert_eq!(entry_rel(&format!("{top}/plugins/"), top).unwrap(), None);
        for bad in ["../x.dll", "other/x.dll", "VISE-Runner-Bundle-0.6.2-windows-x64/../x.dll", "VISE-Runner-Bundle-0.6.2-windows-x64/a\\..\\b", "VISE-Runner-Bundle-0.6.2-windows-x64/C:/x", "/abs"] {
            assert!(entry_rel(bad, top).is_err(), "{bad}");
        }
        assert!(parse_sums(&format!("{}  ../evil.dll\n", "a".repeat(64))).is_err());
        assert_eq!(parse_sums(&format!("{}  *plugins/a.asi\n", "A".repeat(64))).unwrap()["plugins/a.asi"], "a".repeat(64));
    }

    #[test]
    fn a_zip_slip_or_a_bad_checksum_installs_nothing() {
        let (tmp, bin) = setup("vise-bad");
        let zip = tmp.path().join("b.zip");
        make_zip(&zip, VER, &base(), &[e("../../evil.dll", b"x")]);
        assert!(install(&bin, &zip, VER).unwrap_err().contains("unsafe"));
        assert!(!bin.join(PROXY).exists() && !tmp.path().join("evil.dll").exists());

        // A file that does not match its listed hash.
        let top = format!("VISE-Runner-Bundle-{VER}-windows-x64");
        let mut w = zip::ZipWriter::new(File::create(&zip).unwrap());
        let o = SimpleFileOptions::default();
        let sums = format!("{}  xinput1_4.dll\n{}  vise_core.dll\n{}  vise-bundle.json\n", sha(b"other"), sha(b"c"), sha(bundle_json(VER).as_bytes()));
        let json = bundle_json(VER);
        let entries: [(&str, &[u8]); 4] = [
            ("xinput1_4.dll", b"proxy".as_slice()),
            ("vise_core.dll", b"c".as_slice()),
            ("vise-bundle.json", json.as_bytes()),
            ("SHA256SUMS.txt", sums.as_bytes()),
        ];
        for (n, b) in entries {
            w.start_file(format!("{top}/{n}"), o).unwrap();
            w.write_all(b).unwrap();
        }
        w.finish().unwrap();
        assert!(install(&bin, &zip, VER).unwrap_err().contains("mismatch"));
        assert!(!bin.join(PROXY).exists() && read_manifest(&bin).is_none());
        // No staging folder is left behind.
        let left: Vec<_> = fs::read_dir(&bin).unwrap().flatten().map(|e| e.file_name()).collect();
        assert_eq!(left, [std::ffi::OsString::from("larp.exe")]);
    }

    #[test]
    fn a_link_in_the_bundle_installs_nothing() {
        let (tmp, bin) = setup("vise-link");
        let zip = tmp.path().join("l.zip");
        make_zip(&zip, VER, &base(), &[]);
        // Re-open and add a symlink entry inside the bundle folder.
        let mut w = zip::ZipWriter::new_append(fs::OpenOptions::new().read(true).write(true).open(&zip).unwrap()).unwrap();
        w.add_symlink(format!("VISE-Runner-Bundle-{VER}-windows-x64/plugins/link.asi"), "C:/Windows/System32/x.dll", SimpleFileOptions::default())
            .unwrap();
        w.finish().unwrap();
        assert!(install(&bin, &zip, VER).unwrap_err().contains("link"));
        assert!(!bin.join(PROXY).exists());
    }

    #[test]
    fn install_update_and_uninstall_keep_the_users_files() {
        let (tmp, bin) = setup("vise-cycle");
        // Someone else's proxy and the user's own VISE settings are there first.
        fs::write(bin.join(PROXY), b"other hook").unwrap();
        fs::write(bin.join("vise.ini"), b"mine\n").unwrap();
        assert!(foreign_proxy(&bin));
        let zip = tmp.path().join("v1.zip");
        make_zip(&zip, VER, &base(), &[e("README-outside.txt", b"outside the bundle folder")]);
        assert!(install(&bin, &zip, VER).is_err(), "an entry outside the top folder refuses the archive");
        make_zip(&zip, VER, &base(), &[]);

        let out = install(&bin, &zip, VER).unwrap();
        assert_eq!(out.proxy_backup.as_deref(), Some(PROXY_BACKUP));
        assert_eq!(fs::read(bin.join(PROXY_BACKUP)).unwrap(), b"other hook");
        assert_eq!(fs::read(bin.join(PROXY)).unwrap(), b"vise proxy 1");
        assert_eq!(fs::read(bin.join("vise.ini")).unwrap(), b"mine\n", "vise.ini is the user's");
        assert!(out.kept.contains(&"vise.ini".to_owned()));
        assert_eq!(fs::read(bin.join("larp.exe")).unwrap(), b"runner");
        let m = read_manifest(&bin).unwrap();
        assert_eq!(m.version, VER);
        assert_eq!(m.files.get(PROXY), Some(&sha(b"vise proxy 1")));
        assert!(!m.files.contains_key("vise.ini"), "a kept user file is never VISE's");
        assert!(!foreign_proxy(&bin) && status(&bin).enabled);

        // The user disables the menu plugin, edits the starter script and switches VISE off.
        fs::create_dir_all(bin.join("plugins/.disabled")).unwrap();
        fs::rename(bin.join("plugins/vise-menu.asi"), bin.join("plugins/.disabled/vise-menu.asi")).unwrap();
        fs::write(bin.join("scripts/starter.luau"), b"print('mine')").unwrap();
        fs::rename(bin.join(PROXY), bin.join(PROXY_OFF)).unwrap();
        let v2 = "0.6.3";
        let zip2 = tmp.path().join("v2.zip");
        make_zip(
            &zip2,
            v2,
            &[
                e("xinput1_4.dll", b"vise proxy 2"),
                e("vise_core.dll", b"core 2"),
                e("vise.ini", b"enable_overlay = true\n"),
                e("plugins/vise-menu.asi", b"menu 2"),
                e("scripts/starter.luau", b"print('hi 2')"),
            ],
            &[],
        );
        let out = install(&bin, &zip2, v2).unwrap();
        assert!(out.disabled);
        assert!(!bin.join(PROXY).exists(), "switched off stays off");
        assert_eq!(fs::read(bin.join(PROXY_OFF)).unwrap(), b"vise proxy 2");
        assert_eq!(fs::read(bin.join("plugins/.disabled/vise-menu.asi")).unwrap(), b"menu 2");
        assert!(!bin.join("plugins/vise-menu.asi").exists());
        assert_eq!(fs::read(bin.join("scripts/starter.luau")).unwrap(), b"print('mine')");
        assert!(out.kept.contains(&"scripts/starter.luau".to_owned()));
        assert_eq!(fs::read(bin.join("vise_core.dll")).unwrap(), b"core 2");
        // Nothing from the swap is left.
        assert!(fs::read_dir(&bin).unwrap().flatten().all(|e| !e.file_name().to_string_lossy().contains(".vise-old-")));

        // Uninstall: VISE's unchanged files go, the user's stay, the old proxy comes back.
        fs::rename(bin.join(PROXY_OFF), bin.join(PROXY)).unwrap();
        let m = read_manifest(&bin).unwrap();
        assert!(m.files.contains_key(PROXY_OFF));
        let out = uninstall(&bin).unwrap();
        assert!(out.kept.is_empty() || out.kept.iter().all(|k| k == PROXY_OFF));
        assert!(!bin.join("vise_core.dll").exists() && !bin.join(MANIFEST).exists());
        assert_eq!(fs::read(bin.join("vise.ini")).unwrap(), b"mine\n");
        assert_eq!(fs::read(bin.join("scripts/starter.luau")).unwrap(), b"print('mine')");
        assert_eq!(fs::read(bin.join("larp.exe")).unwrap(), b"runner");
        assert!(!bin.join("plugins/.disabled/vise-menu.asi").exists());
        assert!(!bin.join("plugins").exists(), "emptied VISE folders are removed");
        // The proxy the user re-enabled was VISE's file under another name: left
        // with the user, so the old hook is not put over it.
        assert_eq!(fs::read(bin.join(PROXY)).unwrap(), b"vise proxy 2");
        assert!(bin.join(PROXY_BACKUP).exists());
    }

    #[test]
    fn uninstall_puts_the_old_proxy_back() {
        let (tmp, bin) = setup("vise-restore");
        fs::write(bin.join(PROXY), b"other hook").unwrap();
        let zip = tmp.path().join("v.zip");
        make_zip(&zip, VER, &base(), &[]);
        install(&bin, &zip, VER).unwrap();
        let out = uninstall(&bin).unwrap();
        assert_eq!(out.proxy_backup.as_deref(), Some(PROXY_BACKUP));
        assert_eq!(fs::read(bin.join(PROXY)).unwrap(), b"other hook");
        assert!(!bin.join(PROXY_BACKUP).exists());
        assert!(uninstall(&bin).is_err(), "nothing left to uninstall");
        assert_eq!(status(&bin).installed, None);
    }
}
