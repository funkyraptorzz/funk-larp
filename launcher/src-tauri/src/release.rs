//! Updating the install from `funkyraptorzz/funk-larp` releases: list them,
//! download one, verify it, put its files in place, keep what they replaced,
//! and put that back (rollback) or put the release's files back (repair).
//!
//! A release only ever replaces the program and its scripts. It never touches
//! saves or settings (`7952987A`, `data\`, `options.ini` once it exists,
//! `controls.ini`, `game-dir.txt`), the cache, `mods\`, or the runtime
//! libraries the launcher or `setup-runtime.cmd` installed.

use std::cmp::Ordering;
use std::fs::{self, File};
use std::io::{Read, Write};
use std::path::{Component, Path, PathBuf};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use zip::ZipArchive;

const API: &str = "https://api.github.com/repos/funkyraptorzz/funk-larp/releases?per_page=30";
const DOWNLOAD_PREFIX: &str = "https://github.com/funkyraptorzz/funk-larp/releases/download/";
const SUMS_NAME: &str = "SHA256SUMS.txt";
const MAX_ZIP: u64 = 256 * 1024 * 1024;
const MAX_MEMBER: u64 = 128 * 1024 * 1024;
/// How many replaced-file sets are kept for rollback.
const KEPT_SETS: usize = 5;

// ---------------------------------------------------------------------------
// Versions
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Version {
    nums: [u64; 3],
    pre: Option<String>,
}

impl Version {
    /// `v1.5.4`, `1.5.1-hotfix`, `v2026.12.06.07-test.7` (the first three numbers count).
    pub fn parse(text: &str) -> Option<Version> {
        let t = text.trim().trim_start_matches(['v', 'V']);
        let (core, pre) = match t.split_once(['-', '+']) {
            Some((core, pre)) => (core, Some(pre.to_owned()).filter(|p| !p.is_empty())),
            None => (t, None),
        };
        let mut nums = [0u64; 3];
        let mut count = 0;
        for (i, part) in core.split('.').enumerate() {
            let n = part.parse::<u64>().ok()?;
            if i < 3 {
                nums[i] = n;
            }
            count += 1;
        }
        (count >= 2).then_some(Version { nums, pre })
    }

    /// A version found in a folder name such as `funk-larp-v1.5.4-win64`.
    pub fn in_text(text: &str) -> Option<String> {
        for (i, _) in text.match_indices(['v', 'V']) {
            let rest = &text[i + 1..];
            if rest.as_bytes().first().is_some_and(u8::is_ascii_digit) {
                let end = rest
                    .find(|c: char| !(c.is_ascii_alphanumeric() || c == '.' || c == '-'))
                    .unwrap_or(rest.len());
                let candidate = rest[..end].trim_end_matches(['.', '-']);
                let core = candidate.split('-').next().unwrap_or("");
                if Version::parse(core).is_some() && core.contains('.') {
                    // `-win64` and the like are not part of a version.
                    let keep: Vec<&str> = candidate
                        .split('-')
                        .take_while(|p| !p.eq_ignore_ascii_case("win64") && !p.eq_ignore_ascii_case("exp"))
                        .collect();
                    return Some(format!("v{}", keep.join("-")));
                }
            }
        }
        None
    }
}

impl PartialOrd for Version {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for Version {
    fn cmp(&self, other: &Self) -> Ordering {
        self.nums.cmp(&other.nums).then_with(|| match (&self.pre, &other.pre) {
            (None, None) => Ordering::Equal,
            (None, Some(_)) => Ordering::Greater,
            (Some(_), None) => Ordering::Less,
            (Some(a), Some(b)) => a.cmp(b),
        })
    }
}

pub fn is_newer(current: &str, latest: &str) -> bool {
    match (Version::parse(current), Version::parse(latest)) {
        (Some(a), Some(b)) => b > a,
        _ => false,
    }
}

// ---------------------------------------------------------------------------
// The release list
// ---------------------------------------------------------------------------

#[derive(Debug, Deserialize)]
struct GhRelease {
    tag_name: String,
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    body: Option<String>,
    #[serde(default)]
    html_url: String,
    #[serde(default)]
    published_at: Option<String>,
    #[serde(default)]
    draft: bool,
    #[serde(default)]
    prerelease: bool,
    #[serde(default)]
    assets: Vec<GhAsset>,
}

#[derive(Debug, Deserialize)]
struct GhAsset {
    name: String,
    browser_download_url: String,
    #[serde(default)]
    size: u64,
    #[serde(default)]
    digest: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct Release {
    pub tag: String,
    pub name: String,
    pub prerelease: bool,
    pub published_at: Option<String>,
    pub html_url: String,
    pub notes: String,
    pub asset_url: String,
    pub asset_size: u64,
    pub sums_url: Option<String>,
    /// The hash GitHub reports for the zip, as a second source beside `SHA256SUMS.txt`.
    pub digest: Option<String>,
}

fn is_package(name: &str) -> bool {
    let n = name.to_ascii_lowercase();
    n.ends_with("-win64.zip") && n.starts_with("funk-larp-")
}

fn releases_from(json: &str) -> Result<Vec<Release>, String> {
    let all: Vec<GhRelease> = serde_json::from_str(json).map_err(|e| format!("Unexpected reply from GitHub: {e}"))?;
    Ok(all
        .into_iter()
        .filter(|r| !r.draft)
        .filter_map(|r| {
            let zip = r.assets.iter().find(|a| is_package(&a.name))?;
            if !zip.browser_download_url.starts_with(DOWNLOAD_PREFIX) {
                return None;
            }
            let sums = r
                .assets
                .iter()
                .find(|a| a.name == SUMS_NAME)
                .filter(|a| a.browser_download_url.starts_with(DOWNLOAD_PREFIX))
                .map(|a| a.browser_download_url.clone());
            Some(Release {
                name: r.name.filter(|n| !n.trim().is_empty()).unwrap_or_else(|| r.tag_name.clone()),
                notes: r.body.unwrap_or_default().chars().take(4000).collect(),
                asset_url: zip.browser_download_url.clone(),
                asset_size: zip.size,
                digest: zip
                    .digest
                    .as_deref()
                    .and_then(|d| d.strip_prefix("sha256:"))
                    .map(str::to_ascii_lowercase),
                sums_url: sums,
                tag: r.tag_name,
                prerelease: r.prerelease,
                published_at: r.published_at,
                html_url: r.html_url,
            })
        })
        .collect())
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

pub fn fetch() -> Result<Vec<Release>, String> {
    let body = agent(Duration::from_secs(15))
        .get(API)
        .header("Accept", "application/vnd.github+json")
        .call()
        .map_err(|e| format!("Could not check GitHub. {}", crate::runtimes::net_problem(&e)))?
        .body_mut()
        .with_config()
        .limit(8 << 20)
        .read_to_string()
        .map_err(|e| e.to_string())?;
    releases_from(&body)
}

/// The hash `SHA256SUMS.txt` gives for `file`.
pub fn parse_sum(text: &str, file: &str) -> Option<String> {
    text.lines().find_map(|line| {
        let mut parts = line.split_whitespace();
        let hash = parts.next()?;
        let name = parts.next()?.trim_start_matches('*');
        (hash.len() == 64 && hash.bytes().all(|b| b.is_ascii_hexdigit()) && name.eq_ignore_ascii_case(file))
            .then(|| hash.to_ascii_lowercase())
    })
}

// ---------------------------------------------------------------------------
// Which files a release may replace
// ---------------------------------------------------------------------------

#[derive(Debug, PartialEq, Eq)]
pub struct Entry {
    /// Under the install folder.
    pub rel: PathBuf,
    /// Placed only if the install has no such file (settings the user owns).
    pub seed_only: bool,
    /// The launcher itself: placed beside the running program for the next start.
    pub launcher: bool,
}

pub fn allowed_entry(raw: &str) -> Option<Entry> {
    let normalized = raw.replace('\\', "/");
    let trimmed = normalized.trim_start_matches("./");
    if trimmed.is_empty() || trimmed.ends_with('/') {
        return None;
    }
    let mut parts: Vec<&str> = Vec::new();
    for comp in Path::new(trimmed).components() {
        match comp {
            Component::Normal(p) => {
                let p = p.to_str()?;
                if p.contains([':', '*', '?', '"', '<', '>', '|']) || p.ends_with(['.', ' ']) || p.chars().any(char::is_control) {
                    return None;
                }
                parts.push(p);
            }
            _ => return None,
        }
    }
    let lower: Vec<String> = parts.iter().map(|p| p.to_ascii_lowercase()).collect();
    let ext = |s: &str| s.rsplit_once('.').map(|(_, e)| e.to_owned()).unwrap_or_default();
    let (rel_ok, seed_only, launcher) = match lower.as_slice() {
        [f] if f == "options.ini" => (true, true, false),
        [f] if f == "funk-launcher.exe" => (true, false, true),
        [f] if ext(f) == "cmd" || matches!(f.as_str(), "readme.md" | "credits.md" | "license") => (true, false, false),
        [b, f] if b == "bin" && (f == "larp.exe" || ext(f) == "ps1") => (true, false, false),
        [b, s, rest @ ..]
            if b == "bin"
                && s == "shader-replace"
                && !rest.is_empty()
                && rest.len() <= 3
                && crate::shaders::release_extension(&ext(rest.last().unwrap())) =>
        {
            (true, false, false)
        }
        _ => (false, false, false),
    };
    rel_ok.then(|| Entry {
        rel: parts.iter().collect(),
        seed_only,
        launcher,
    })
}

// ---------------------------------------------------------------------------
// History and backup sets
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct HistoryEntry {
    pub id: String,
    /// `update`, `install`, `repair` or `rollback`.
    pub action: String,
    pub from: Option<String>,
    pub to: Option<String>,
    pub at: String,
    pub files: usize,
    /// The backup set that holds what this change replaced; empty if it replaced nothing.
    pub backup: String,
    pub rolled_back: bool,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct History {
    pub current: Option<String>,
    pub entries: Vec<HistoryEntry>,
}

fn releases_dir(root: &Path) -> PathBuf {
    root.join("launcher-backups").join("releases")
}

fn history_path(root: &Path) -> PathBuf {
    releases_dir(root).join("history.json")
}

pub fn history(root: &Path) -> History {
    fs::read(history_path(root))
        .ok()
        .and_then(|b| serde_json::from_slice(&b).ok())
        .unwrap_or_default()
}

fn save_history(root: &Path, h: &History) -> Result<(), String> {
    let text = serde_json::to_vec_pretty(h).map_err(|e| e.to_string())?;
    crate::config::write_atomic(&history_path(root), &text)
}

/// The release the install is believed to be: what the launcher recorded, else
/// a version in the folder's name.
pub fn installed_version(root: &Path) -> Option<String> {
    history(root)
        .current
        .or_else(|| root.file_name().and_then(|n| n.to_str()).and_then(Version::in_text))
}

#[derive(Debug, Serialize, Deserialize)]
struct Manifest {
    from: Option<String>,
    to: Option<String>,
    replaced: Vec<String>,
    created: Vec<String>,
}

fn rel_string(rel: &Path) -> String {
    rel.components()
        .filter_map(|c| c.as_os_str().to_str())
        .collect::<Vec<_>>()
        .join("/")
}

fn sha_file(path: &Path) -> std::io::Result<String> {
    let mut f = File::open(path)?;
    let mut h = Sha256::new();
    let mut buf = vec![0u8; 128 * 1024];
    loop {
        let n = f.read(&mut buf)?;
        if n == 0 {
            break;
        }
        h.update(&buf[..n]);
    }
    Ok(format!("{:x}", h.finalize()))
}

fn same_bytes(a: &Path, b: &Path) -> bool {
    match (fs::metadata(a), fs::metadata(b)) {
        (Ok(x), Ok(y)) if x.len() == y.len() => sha_file(a).ok().is_some_and(|h| Some(h) == sha_file(b).ok()),
        _ => false,
    }
}

struct Temp(PathBuf);

impl Drop for Temp {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.0);
    }
}

fn temp_beside(dest: &Path) -> PathBuf {
    let name = dest.file_name().and_then(|n| n.to_str()).unwrap_or("file");
    dest.with_file_name(format!(".{name}.{}.upd", std::process::id()))
}

#[derive(Debug, Default, Serialize)]
pub struct Outcome {
    pub changed: usize,
    pub unchanged: usize,
    pub skipped: usize,
    pub kept_settings: bool,
    /// A new launcher was placed and takes over at its next start.
    pub launcher_staged: bool,
    pub backup: String,
    /// Binding sidecars removed because the release ships their shader without them.
    pub retired: usize,
    /// Replacement shaders still incomplete afterwards (`shaders::audit`).
    pub incomplete_shaders: Vec<String>,
}

/// Sidecars in the install that would sit beside a `.dxil` this release
/// replaces but no longer ships them for: the engine would pair the new
/// shader with stale bindings, so they go (into the backup set, like any
/// replaced file).
fn stale_sidecars(root: &Path, staged: &[(Entry, PathBuf, Temp)]) -> Vec<PathBuf> {
    let shipped: Vec<&Path> = staged.iter().map(|(e, ..)| e.rel.as_path()).collect();
    let mut out = Vec::new();
    for (entry, ..) in staged {
        let is_dxil = entry.rel.extension().is_some_and(|e| e.eq_ignore_ascii_case("dxil"));
        if !is_dxil || !entry.rel.starts_with(Path::new("bin").join("shader-replace")) {
            continue;
        }
        for ext in crate::shaders::SIDECARS {
            let rel = entry.rel.with_extension(ext);
            if !shipped.contains(&rel.as_path()) && root.join(&rel).is_file() {
                out.push(rel);
            }
        }
    }
    out
}

/// Puts the allowed files of a release archive into the install. All of them
/// are staged and checked first; the replaced ones are copied into a backup set
/// before anything is renamed into place, and a failure part-way puts back
/// what was already placed.
pub fn apply_zip(
    root: &Path,
    zip_path: &Path,
    tag: &str,
    action: &str,
    launcher_dir: Option<&Path>,
) -> Result<Outcome, String> {
    let mut archive = ZipArchive::new(File::open(zip_path).map_err(|e| e.to_string())?)
        .map_err(|e| format!("The release archive cannot be read: {e}"))?;
    let mut staged: Vec<(Entry, PathBuf, Temp)> = Vec::new();
    let mut out = Outcome::default();
    for i in 0..archive.len() {
        let mut member = archive.by_index(i).map_err(|e| e.to_string())?;
        if member.is_dir() {
            continue;
        }
        let Some(entry) = allowed_entry(member.name()) else {
            out.skipped += 1;
            continue;
        };
        if member.size() > MAX_MEMBER {
            return Err(format!("{} is larger than a release file should be", member.name()));
        }
        let dest = if entry.launcher {
            match launcher_dir {
                Some(dir) => dir.join("funk-launcher.exe.new"),
                None => {
                    out.skipped += 1;
                    continue;
                }
            }
        } else {
            root.join(&entry.rel)
        };
        if entry.seed_only && dest.exists() {
            out.kept_settings = true;
            continue;
        }
        if let Some(dir) = dest.parent() {
            fs::create_dir_all(dir).map_err(|e| format!("Cannot create {}: {e}", dir.display()))?;
        }
        let tmp = temp_beside(&dest);
        let mut file = File::create(&tmp).map_err(|e| format!("Cannot write {}: {e}", tmp.display()))?;
        let guard = Temp(tmp.clone());
        let copied = std::io::copy(&mut (&mut member).take(MAX_MEMBER + 1), &mut file).map_err(|e| e.to_string())?;
        if copied > MAX_MEMBER {
            return Err(format!("{} is larger than a release file should be", member.name()));
        }
        file.sync_all().map_err(|e| e.to_string())?;
        staged.push((entry, dest, guard));
    }
    if staged.is_empty() {
        return Err("The archive has no FUNK release files".into());
    }
    if !staged.iter().any(|(e, ..)| e.rel == Path::new("bin").join("larp.exe")) {
        return Err("The archive has no bin\\larp.exe, so it is not a FUNK release".into());
    }

    let id = chrono::Local::now().format("%Y%m%d-%H%M%S%.3f").to_string();
    let set = releases_dir(root).join(&id);
    let from = installed_version(root);
    let mut manifest = Manifest {
        from: from.clone(),
        to: Some(tag.to_owned()),
        replaced: Vec::new(),
        created: Vec::new(),
    };
    let mut todo: Vec<&(Entry, PathBuf, Temp)> = Vec::new();
    for item in &staged {
        let (entry, dest, tmp) = item;
        if !entry.launcher && same_bytes(dest, &tmp.0) {
            out.unchanged += 1;
            continue;
        }
        todo.push(item);
        if entry.launcher {
            continue;
        }
        if dest.is_file() {
            let keep = set.join("files").join(&entry.rel);
            fs::create_dir_all(keep.parent().unwrap_or(&set)).map_err(|e| e.to_string())?;
            fs::copy(dest, &keep).map_err(|e| format!("Cannot back up {}: {e}", dest.display()))?;
            manifest.replaced.push(rel_string(&entry.rel));
        } else {
            manifest.created.push(rel_string(&entry.rel));
        }
    }

    let retire = stale_sidecars(root, &staged);
    for rel in &retire {
        let keep = set.join("files").join(rel);
        fs::create_dir_all(keep.parent().unwrap_or(&set)).map_err(|e| e.to_string())?;
        fs::copy(root.join(rel), &keep).map_err(|e| format!("Cannot back up {}: {e}", rel.display()))?;
        manifest.replaced.push(rel_string(rel));
    }

    // Puts back what was placed (and retired) before a failure.
    let put_back = |done: &[&(Entry, PathBuf, Temp)], retired: &[&PathBuf]| {
        for (placed, dest, _) in done.iter().map(|d| (&d.0, &d.1, ())) {
            if placed.launcher {
                let _ = fs::remove_file(dest);
                continue;
            }
            let rel = rel_string(&placed.rel);
            if manifest.replaced.contains(&rel) {
                let _ = fs::copy(set.join("files").join(&placed.rel), dest);
            } else {
                let _ = fs::remove_file(dest);
            }
        }
        for rel in retired {
            let _ = fs::copy(set.join("files").join(rel), root.join(rel));
        }
        let _ = fs::remove_dir_all(&set);
    };
    let mut done: Vec<&(Entry, PathBuf, Temp)> = Vec::new();
    for item in todo {
        let (entry, dest, tmp) = item;
        if let Err(e) = fs::rename(&tmp.0, dest) {
            put_back(&done, &[]);
            return Err(format!(
                "Cannot replace {}: {e}. Close the game and any program using it, then try again.",
                dest.display()
            ));
        }
        if entry.launcher {
            out.launcher_staged = true;
        }
        done.push(item);
        out.changed += 1;
    }
    let mut retired: Vec<&PathBuf> = Vec::new();
    for rel in &retire {
        if let Err(e) = fs::remove_file(root.join(rel)) {
            put_back(&done, &retired);
            return Err(format!(
                "Cannot remove the stale {}: {e}. Close the game and any program using it, then try again.",
                rel.display()
            ));
        }
        retired.push(rel);
        out.retired += 1;
    }
    out.incomplete_shaders = crate::shaders::audit(&root.join("bin").join("shader-replace")).incomplete;

    let backed_up = !manifest.replaced.is_empty() || !manifest.created.is_empty();
    if backed_up {
        fs::create_dir_all(&set).map_err(|e| e.to_string())?;
        fs::write(set.join("manifest.json"), serde_json::to_vec_pretty(&manifest).map_err(|e| e.to_string())?)
            .map_err(|e| e.to_string())?;
        out.backup = id.clone();
    }
    let mut h = history(root);
    h.entries.push(HistoryEntry {
        id,
        action: action.to_owned(),
        from,
        to: Some(tag.to_owned()),
        at: chrono::Local::now().to_rfc3339(),
        files: out.changed + out.retired,
        backup: out.backup.clone(),
        rolled_back: false,
    });
    h.current = Some(tag.to_owned());
    save_history(root, &h)?;
    trim_sets(root, &mut h);
    Ok(out)
}

/// Keeps the newest `KEPT_SETS` backup sets; older ones cannot be rolled back.
fn trim_sets(root: &Path, h: &mut History) {
    let with_set: Vec<usize> = (0..h.entries.len()).filter(|&i| !h.entries[i].backup.is_empty()).collect();
    let excess = with_set.len().saturating_sub(KEPT_SETS);
    for &i in with_set.iter().take(excess) {
        let _ = fs::remove_dir_all(releases_dir(root).join(&h.entries[i].backup));
        h.entries[i].backup.clear();
    }
    if excess > 0 {
        let _ = save_history(root, h);
    }
}

/// Puts back what the newest change replaced and removes what it added.
pub fn rollback(root: &Path) -> Result<HistoryEntry, String> {
    let mut h = history(root);
    let at = h
        .entries
        .iter()
        .rposition(|e| !e.backup.is_empty() && !e.rolled_back && e.action != "rollback")
        .ok_or("There is no earlier version kept to go back to")?;
    let entry = h.entries[at].clone();
    let set = releases_dir(root).join(&entry.backup);
    let manifest: Manifest = serde_json::from_slice(&fs::read(set.join("manifest.json")).map_err(|_| "The backup set is missing".to_owned())?)
        .map_err(|e| format!("The backup set is damaged: {e}"))?;
    for rel in &manifest.replaced {
        if allowed_entry(rel).is_none() || !set.join("files").join(rel).is_file() {
            return Err(format!("The backup set is missing {rel}"));
        }
    }
    // Stage every file first, so a failure changes nothing.
    let mut staged = Vec::new();
    for rel in &manifest.replaced {
        let dest = root.join(rel);
        let tmp = temp_beside(&dest);
        fs::copy(set.join("files").join(rel), &tmp).map_err(|e| e.to_string())?;
        staged.push((dest, Temp(tmp)));
    }
    for (dest, tmp) in &staged {
        fs::rename(&tmp.0, dest).map_err(|e| format!("Cannot restore {}: {e}. Close the game and try again.", dest.display()))?;
    }
    for rel in &manifest.created {
        if allowed_entry(rel).is_some() {
            let _ = fs::remove_file(root.join(rel));
        }
    }
    h.entries[at].rolled_back = true;
    h.current = manifest.from.clone();
    let record = HistoryEntry {
        id: chrono::Local::now().format("%Y%m%d-%H%M%S%.3f").to_string(),
        action: "rollback".into(),
        from: manifest.to.clone(),
        to: manifest.from.clone(),
        at: chrono::Local::now().to_rfc3339(),
        files: manifest.replaced.len() + manifest.created.len(),
        backup: String::new(),
        rolled_back: false,
    };
    h.entries.push(record.clone());
    save_history(root, &h)?;
    Ok(record)
}

/// The change a rollback would undo.
pub fn rollback_target(root: &Path) -> Option<HistoryEntry> {
    history(root)
        .entries
        .into_iter()
        .rev()
        .find(|e| !e.backup.is_empty() && !e.rolled_back && e.action != "rollback")
}

// ---------------------------------------------------------------------------
// Download
// ---------------------------------------------------------------------------

#[derive(Clone, Serialize)]
pub struct Progress {
    pub stage: &'static str,
    pub message: String,
    pub bytes: u64,
    pub total: Option<u64>,
}

/// Downloads the release zip into `dir`, checks it against `SHA256SUMS.txt`
/// (and GitHub's own digest when it gives one), and returns its path.
pub fn download(release: &Release, dir: &Path, report: &mut dyn FnMut(Progress)) -> Result<PathBuf, String> {
    let sums_url = release
        .sums_url
        .as_deref()
        .ok_or("This release has no SHA256SUMS.txt, so its download cannot be verified")?;
    let agent = agent(Duration::from_secs(900));
    let say = |report: &mut dyn FnMut(Progress), stage, message: String, bytes, total| {
        report(Progress { stage, message, bytes, total })
    };
    say(report, "checking", format!("Fetching checksums for {}", release.tag), 0, None);
    let sums = agent
        .get(sums_url)
        .call()
        .map_err(|e| format!("Could not download the checksums. {}", crate::runtimes::net_problem(&e)))?
        .body_mut()
        .with_config()
        .limit(64 * 1024)
        .read_to_string()
        .map_err(|e| e.to_string())?;
    let file = release.asset_url.rsplit('/').next().unwrap_or_default().to_owned();
    let expected = parse_sum(&sums, &file).ok_or_else(|| format!("SHA256SUMS.txt has no entry for {file}"))?;
    if let Some(d) = &release.digest
        && !d.eq_ignore_ascii_case(&expected)
    {
        return Err("GitHub's digest and SHA256SUMS.txt disagree about this release. It was not installed.".into());
    }

    fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    let path = dir.join(format!("{file}.part"));
    let mut response = agent
        .get(&release.asset_url)
        .call()
        .map_err(|e| format!("Could not download {}. {}", release.tag, crate::runtimes::net_problem(&e)))?;
    let total = response.body().content_length().or(Some(release.asset_size).filter(|s| *s > 0));
    if total.is_some_and(|t| t > MAX_ZIP) {
        return Err("The release is larger than expected".into());
    }
    let mut out = File::create(&path).map_err(|e| e.to_string())?;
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
                return Err("The release is larger than expected".to_owned());
            }
            hash.update(&buf[..n]);
            out.write_all(&buf[..n]).map_err(|e| e.to_string())?;
            if last.elapsed() >= Duration::from_millis(100) {
                say(report, "downloading", format!("Downloading {}", release.tag), bytes, total);
                last = Instant::now();
            }
        }
        say(report, "verifying", "Verifying SHA-256".into(), bytes, total);
        if release.asset_size > 0 && bytes != release.asset_size {
            return Err("The download is not the size GitHub lists".to_owned());
        }
        out.sync_all().map_err(|e| e.to_string())?;
        let actual = format!("{:x}", hash.finalize());
        if actual != expected {
            return Err(format!("SHA-256 mismatch: expected {expected}, received {actual}. Nothing was installed."));
        }
        Ok(())
    })();
    drop(out);
    if let Err(e) = result {
        let _ = fs::remove_file(&path);
        return Err(e);
    }
    let done = dir.join(&file);
    fs::rename(&path, &done).map_err(|e| e.to_string())?;
    Ok(done)
}

/// Swaps in a launcher placed as `funk-launcher.exe.new` beside the running
/// program. The running image keeps working, as Windows lets it be renamed.
pub fn finish_launcher_swap(exe: &Path) -> bool {
    let new = exe.with_file_name("funk-launcher.exe.new");
    let old = exe.with_file_name("funk-launcher.exe.old");
    let _ = fs::remove_file(&old);
    if !new.is_file() || !exe.is_file() {
        return false;
    }
    if fs::rename(exe, &old).is_err() {
        return false;
    }
    if fs::rename(&new, exe).is_err() {
        let _ = fs::rename(&old, exe);
        return false;
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::TempDir;
    use zip::write::SimpleFileOptions;

    fn make_zip(path: &Path, files: &[(&str, &str)]) {
        let mut z = zip::ZipWriter::new(File::create(path).unwrap());
        for (name, body) in files {
            z.start_file(*name, SimpleFileOptions::default()).unwrap();
            z.write_all(body.as_bytes()).unwrap();
        }
        z.finish().unwrap();
    }

    fn install(dir: &Path, files: &[(&str, &str)]) {
        for (name, body) in files {
            let p = dir.join(name);
            fs::create_dir_all(p.parent().unwrap()).unwrap();
            fs::write(p, body).unwrap();
        }
    }

    #[test]
    fn versions_compare_the_way_releases_are_numbered() {
        assert!(is_newer("v1.5.3", "v1.5.4"));
        assert!(!is_newer("v1.5.4", "v1.5.4"));
        assert!(!is_newer("v1.5.4", "v1.5.3"));
        assert!(is_newer("v1.5.1-hotfix", "v1.5.1"), "a plain release is above its hotfix tag");
        assert!(is_newer("v1.4.9", "v1.10.0"));
        assert!(!is_newer("junk", "v1.0.0"));
        assert_eq!(Version::in_text("funk-larp-v1.5.4-win64").as_deref(), Some("v1.5.4"));
        assert_eq!(Version::in_text("Funk-v1.5.1-hotfix").as_deref(), Some("v1.5.1-hotfix"));
        assert_eq!(Version::in_text("funk-larp-v1.5.4-exp").as_deref(), Some("v1.5.4"));
        assert_eq!(Version::in_text("my game folder"), None);
    }

    #[test]
    fn a_release_only_names_files_it_may_replace() {
        let ok = |n: &str| allowed_entry(n).is_some();
        for good in [
            "bin/larp.exe",
            "bin\\launch-funk.ps1",
            "bin/shader-replace/ab12.compute.dxil",
            "bin/shader-replace/heap-2097152/ab12.compute.dxil",
            "bin/shader-replace/nvidia-od/heap-2097152/ab12.compute.dxil",
            "README.md",
            "play-1440p.cmd",
            "setup-runtime.cmd",
            "LICENSE",
        ] {
            assert!(ok(good), "{good}");
        }
        for bad in [
            "game-dir.txt",
            "controls.ini",
            "data/7952987A/settings.ini",
            "mods/x.dll",
            "cache/shaders/a",
            "bin/SDL3.dll",
            "bin/D3D12/D3D12Core.dll",
            "bin/dlss/nvngx_dlss.dll",
            "bin/streamline/sl.interposer.dll",
            "bin/shader-replace/a.exe",
            "../evil.cmd",
            "bin/../../x.ps1",
            "/etc/x.cmd",
            "C:/x.cmd",
            "bin/larp.exe:stream",
            "bin/",
        ] {
            assert!(!ok(bad), "{bad}");
        }
        let o = allowed_entry("options.ini").unwrap();
        assert!(o.seed_only && !o.launcher);
        assert!(allowed_entry("funk-launcher.exe").unwrap().launcher);
    }

    #[test]
    fn checksum_lines_are_found_by_file_name() {
        let h = "a".repeat(64);
        assert_eq!(parse_sum(&format!("{h}  funk-larp-v1.zip\n"), "funk-larp-v1.zip"), Some(h.clone()));
        assert_eq!(parse_sum(&format!("{}  *Funk-Larp-V1.ZIP", h.to_uppercase()), "funk-larp-v1.zip"), Some(h));
        assert_eq!(parse_sum("abc  funk-larp-v1.zip", "funk-larp-v1.zip"), None);
        assert_eq!(parse_sum("", "x"), None);
    }

    #[test]
    fn the_release_list_keeps_only_real_packages_from_this_repo() {
        let json = r#"[
          {"tag_name":"v1.5.5","name":"Pre","prerelease":true,"draft":false,"assets":[
            {"name":"funk-larp-v1.5.5-win64.zip","browser_download_url":"https://github.com/funkyraptorzz/funk-larp/releases/download/v1.5.5/funk-larp-v1.5.5-win64.zip","size":10,"digest":"sha256:ABCD"},
            {"name":"SHA256SUMS.txt","browser_download_url":"https://github.com/funkyraptorzz/funk-larp/releases/download/v1.5.5/SHA256SUMS.txt","size":9}]},
          {"tag_name":"v1.5.4","draft":true,"assets":[]},
          {"tag_name":"v1.5.3","assets":[{"name":"notes.txt","browser_download_url":"https://github.com/funkyraptorzz/funk-larp/releases/download/v1.5.3/notes.txt"}]},
          {"tag_name":"v1.5.2","assets":[{"name":"funk-larp-v1.5.2-win64.zip","browser_download_url":"https://evil.example/funk-larp-v1.5.2-win64.zip"}]}
        ]"#;
        let list = releases_from(json).unwrap();
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].tag, "v1.5.5");
        assert!(list[0].prerelease && list[0].sums_url.is_some());
        assert_eq!(list[0].digest.as_deref(), Some("abcd"));
        assert!(releases_from("not json").is_err());
    }

    #[test]
    fn an_update_replaces_program_files_and_never_the_users_files() {
        let tmp = TempDir::new("rel-update");
        let root = tmp.path().join("Funk-v1.5.3");
        install(
            &root,
            &[
                ("bin/larp.exe", "old engine"),
                ("bin/launch-funk.ps1", "old script"),
                ("bin/SDL3.dll", "runtime"),
                ("bin/dlss/nvngx_dlss.dll", "runtime"),
                ("options.ini", "resolution = 3840x2160\n"),
                ("controls.ini", "move_up = X\n"),
                ("game-dir.txt", "C:\\Games\\X\n"),
                ("mods/trainer.dll", "mod"),
                ("data/7952987A/settings.ini", "[picture]\nreflex = on\n"),
                ("README.md", "same"),
            ],
        );
        let zip = tmp.path().join("r.zip");
        make_zip(
            &zip,
            &[
                ("bin/larp.exe", "new engine"),
                ("bin/launch-funk.ps1", "new script"),
                ("bin/get-runtime.ps1", "brand new"),
                ("bin/SDL3.dll", "zip runtime that must be ignored"),
                ("options.ini", "resolution = 1280x720\n"),
                ("controls.ini", "move_up = Q\n"),
                ("game-dir.txt", "elsewhere"),
                ("data/7952987A/settings.ini", "[picture]\nreflex = off\n"),
                ("mods/trainer.dll", "evil"),
                ("README.md", "same"),
                ("../escape.cmd", "x"),
            ],
        );
        let out = apply_zip(&root, &zip, "v1.5.4", "update", None).unwrap();
        let read = |p: &str| fs::read_to_string(root.join(p)).unwrap();
        assert_eq!(read("bin/larp.exe"), "new engine");
        assert_eq!(read("bin/launch-funk.ps1"), "new script");
        assert_eq!(read("bin/get-runtime.ps1"), "brand new");
        assert_eq!(read("bin/SDL3.dll"), "runtime");
        assert_eq!(read("bin/dlss/nvngx_dlss.dll"), "runtime");
        assert_eq!(read("options.ini"), "resolution = 3840x2160\n");
        assert_eq!(read("controls.ini"), "move_up = X\n");
        assert_eq!(read("game-dir.txt"), "C:\\Games\\X\n");
        assert_eq!(read("mods/trainer.dll"), "mod");
        assert_eq!(read("data/7952987A/settings.ini"), "[picture]\nreflex = on\n");
        assert!(!tmp.path().join("escape.cmd").exists());
        assert_eq!(out.changed, 3);
        assert_eq!(out.unchanged, 1);
        assert!(out.kept_settings && !out.backup.is_empty());
        assert_eq!(history(&root).current.as_deref(), Some("v1.5.4"));
        assert_eq!(installed_version(&root).as_deref(), Some("v1.5.4"));
        // No temporary files are left behind.
        for dir in [root.clone(), root.join("bin")] {
            assert!(fs::read_dir(dir).unwrap().flatten().all(|e| !e.file_name().to_string_lossy().ends_with(".upd")));
        }
    }

    #[test]
    fn a_fresh_folder_gets_the_default_options_file_once() {
        let tmp = TempDir::new("rel-seed");
        let root = tmp.path().join("fresh");
        let zip = tmp.path().join("r.zip");
        make_zip(&zip, &[("bin/larp.exe", "e"), ("options.ini", "resolution = 1280x720\n")]);
        apply_zip(&root, &zip, "v1.0.0", "install", None).unwrap();
        assert_eq!(fs::read_to_string(root.join("options.ini")).unwrap(), "resolution = 1280x720\n");
        fs::write(root.join("options.ini"), "resolution = 1920x1080\n").unwrap();
        apply_zip(&root, &zip, "v1.0.0", "repair", None).unwrap();
        assert_eq!(fs::read_to_string(root.join("options.ini")).unwrap(), "resolution = 1920x1080\n");
    }

    #[test]
    fn rollback_puts_back_what_the_update_replaced_and_removes_what_it_added() {
        let tmp = TempDir::new("rel-rollback");
        let root = tmp.path().join("Funk-v1.5.3");
        install(&root, &[("bin/larp.exe", "old engine"), ("options.ini", "mine\n"), ("play-1440p.cmd", "old cmd")]);
        let zip = tmp.path().join("r.zip");
        make_zip(
            &zip,
            &[("bin/larp.exe", "new engine"), ("bin/get-runtime.ps1", "added"), ("play-1440p.cmd", "new cmd")],
        );
        apply_zip(&root, &zip, "v1.5.4", "update", None).unwrap();
        assert_eq!(rollback_target(&root).unwrap().to.as_deref(), Some("v1.5.4"));
        let record = rollback(&root).unwrap();
        assert_eq!(record.action, "rollback");
        assert_eq!(fs::read_to_string(root.join("bin/larp.exe")).unwrap(), "old engine");
        assert_eq!(fs::read_to_string(root.join("play-1440p.cmd")).unwrap(), "old cmd");
        assert!(!root.join("bin/get-runtime.ps1").exists());
        assert_eq!(fs::read_to_string(root.join("options.ini")).unwrap(), "mine\n");
        assert_eq!(history(&root).current.as_deref(), Some("v1.5.3"));
        assert!(rollback(&root).is_err(), "there is nothing further back");
        assert!(rollback_target(&root).is_none());
    }

    #[test]
    fn promoted_sidecars_install_retire_on_downgrade_and_roll_back() {
        let tmp = TempDir::new("rel-sidecars");
        let root = tmp.path().join("Funk-v2.0.0");
        let stem = "bin/shader-replace/2dc364df5d3278b8.compute";
        let sidecars: Vec<String> = crate::shaders::SIDECARS.iter().map(|e| format!("{stem}.{e}")).collect();
        let dxil = format!("{stem}.dxil");
        for name in &sidecars {
            assert!(allowed_entry(name).is_some(), "{name}");
            assert!(allowed_entry(&format!("{name}.bak")).is_none());
        }
        let zip = tmp.path().join("promoted.zip");
        let mut files: Vec<(&str, &str)> = vec![("bin/larp.exe", "engine 2"), (dxil.as_str(), "promoted dxil")];
        files.extend(sidecars.iter().map(|s| (s.as_str(), "binding")));
        make_zip(&zip, &files);
        let out = apply_zip(&root, &zip, "v2.0.0", "install", None).unwrap();
        assert!(out.incomplete_shaders.is_empty(), "{:?}", out.incomplete_shaders);
        assert!(sidecars.iter().all(|s| root.join(s).is_file()));

        // A release whose shader has no promoted bindings: the old sidecars would be stale.
        let plain = tmp.path().join("plain.zip");
        make_zip(&plain, &[("bin/larp.exe", "engine 1"), (dxil.as_str(), "plain dxil")]);
        let out = apply_zip(&root, &plain, "v1.9.0", "update", None).unwrap();
        assert_eq!(out.retired, 4);
        assert!(out.incomplete_shaders.is_empty());
        assert!(sidecars.iter().all(|s| !root.join(s).exists()));
        assert_eq!(fs::read_to_string(root.join(&dxil)).unwrap(), "plain dxil");

        // Rolling back brings the promoted shader and every sidecar back.
        rollback(&root).unwrap();
        assert_eq!(fs::read_to_string(root.join(&dxil)).unwrap(), "promoted dxil");
        assert!(sidecars.iter().all(|s| fs::read_to_string(root.join(s)).unwrap() == "binding"));

        // An install missing a sidecar (an older updater) is reported after any update.
        fs::remove_file(root.join(&sidecars[3])).unwrap();
        let other = tmp.path().join("other.zip");
        make_zip(&other, &[("bin/larp.exe", "engine 3")]);
        let out = apply_zip(&root, &other, "v2.0.1", "update", None).unwrap();
        assert_eq!(out.incomplete_shaders, ["2dc364df5d3278b8.compute: missing .tuavs"]);
    }

    #[test]
    fn repair_restores_a_damaged_file_and_can_be_undone() {
        let tmp = TempDir::new("rel-repair");
        let root = tmp.path().join("Funk-v1.5.4");
        let zip = tmp.path().join("r.zip");
        make_zip(&zip, &[("bin/larp.exe", "good engine"), ("bin/launch-funk.ps1", "script")]);
        apply_zip(&root, &zip, "v1.5.4", "install", None).unwrap();
        fs::write(root.join("bin/larp.exe"), "corrupt").unwrap();
        let out = apply_zip(&root, &zip, "v1.5.4", "repair", None).unwrap();
        assert_eq!((out.changed, out.unchanged), (1, 1));
        assert_eq!(fs::read_to_string(root.join("bin/larp.exe")).unwrap(), "good engine");
        rollback(&root).unwrap();
        assert_eq!(fs::read_to_string(root.join("bin/larp.exe")).unwrap(), "corrupt");
    }

    #[test]
    fn an_archive_that_is_not_a_release_changes_nothing() {
        let tmp = TempDir::new("rel-bad");
        let root = tmp.path().join("r");
        install(&root, &[("bin/larp.exe", "keep")]);
        let zip = tmp.path().join("r.zip");
        make_zip(&zip, &[("readme.txt", "hi"), ("bin/other.exe", "x")]);
        assert!(apply_zip(&root, &zip, "v9", "update", None).is_err());
        make_zip(&zip, &[("README.md", "hi")]);
        assert!(apply_zip(&root, &zip, "v9", "update", None).unwrap_err().contains("larp.exe"));
        assert_eq!(fs::read_to_string(root.join("bin/larp.exe")).unwrap(), "keep");
        assert!(!history_path(&root).exists());
        fs::write(&zip, "not a zip").unwrap();
        assert!(apply_zip(&root, &zip, "v9", "update", None).is_err());
    }

    #[test]
    fn only_the_newest_backup_sets_are_kept() {
        let tmp = TempDir::new("rel-trim");
        let root = tmp.path().join("r");
        let zip = tmp.path().join("r.zip");
        install(&root, &[("bin/larp.exe", "v0")]);
        for n in 1..=(KEPT_SETS + 2) {
            make_zip(&zip, &[("bin/larp.exe", &format!("v{n}"))]);
            apply_zip(&root, &zip, &format!("v1.0.{n}"), "update", None).unwrap();
        }
        let h = history(&root);
        assert_eq!(h.entries.iter().filter(|e| !e.backup.is_empty()).count(), KEPT_SETS);
        assert_eq!(fs::read_dir(releases_dir(&root)).unwrap().flatten().filter(|e| e.path().is_dir()).count(), KEPT_SETS);
    }

    #[test]
    fn the_launcher_binary_is_staged_and_swapped_in() {
        let tmp = TempDir::new("rel-launcher");
        let root = tmp.path().join("r");
        let zip = tmp.path().join("r.zip");
        make_zip(&zip, &[("bin/larp.exe", "e"), ("funk-launcher.exe", "NEW")]);
        let exe_dir = tmp.path().join("exe");
        fs::create_dir_all(&exe_dir).unwrap();
        fs::write(exe_dir.join("funk-launcher.exe"), "OLD").unwrap();
        let out = apply_zip(&root, &zip, "v1.0.0", "install", Some(&exe_dir)).unwrap();
        assert!(out.launcher_staged);
        assert_eq!(fs::read_to_string(exe_dir.join("funk-launcher.exe")).unwrap(), "OLD");
        assert!(finish_launcher_swap(&exe_dir.join("funk-launcher.exe")));
        assert_eq!(fs::read_to_string(exe_dir.join("funk-launcher.exe")).unwrap(), "NEW");
        assert!(!finish_launcher_swap(&exe_dir.join("funk-launcher.exe")));
        // Without a place for it the launcher entry is skipped.
        let none = apply_zip(&tmp.path().join("r2"), &zip, "v1.0.0", "install", None).unwrap();
        assert!(!none.launcher_staged);
    }
}
