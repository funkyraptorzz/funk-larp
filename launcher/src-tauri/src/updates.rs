//! Published releases, and the builds installed side by side. Switching a
//! build only changes which folder the launcher uses.

use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

pub const REPO_URL: &str = "https://github.com/funkyraptorzz/funk-larp/";
const API: &str = "https://api.github.com/repos/funkyraptorzz/funk-larp/releases?per_page=6";

#[derive(Debug, Serialize, Deserialize)]
pub struct Release {
    pub tag_name: String,
    #[serde(default)]
    pub name: Option<String>,
    pub html_url: String,
    #[serde(default)]
    pub published_at: Option<String>,
    #[serde(default)]
    pub prerelease: bool,
}

pub fn releases() -> Result<Vec<Release>, String> {
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .timeout_global(Some(Duration::from_secs(8)))
        .build()
        .into();
    let body = agent
        .get(API)
        .header("User-Agent", "funk-launcher")
        .header("Accept", "application/vnd.github+json")
        .call()
        .map_err(|e| format!("Could not check GitHub: {e}"))?
        .body_mut()
        .read_to_string()
        .map_err(|e| e.to_string())?;
    serde_json::from_str(&body).map_err(|e| format!("Unexpected reply from GitHub: {e}"))
}

#[derive(Debug, Serialize)]
pub struct Build {
    pub name: String,
    pub path: PathBuf,
    pub current: bool,
    /// `larp.exe`'s date, Unix milliseconds.
    pub modified: u64,
    /// Saves kept inside that folder rather than shared.
    pub portable_saves: bool,
}

/// The install and the folders beside it that are installs too.
pub fn local_builds(root: &Path) -> Vec<Build> {
    let siblings = root.parent().and_then(|p| fs::read_dir(p).ok());
    let mut dirs: Vec<PathBuf> = siblings
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path())
        .filter(|p| p != root && p.join("bin").join("larp.exe").is_file())
        .collect();
    dirs.push(root.to_path_buf());
    let mut builds: Vec<Build> = dirs
        .into_iter()
        .map(|path| Build {
            name: path
                .file_name()
                .map_or_else(String::new, |n| n.to_string_lossy().into_owned()),
            current: path == root,
            modified: fs::metadata(path.join("bin").join("larp.exe"))
                .and_then(|m| m.modified())
                .ok()
                .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
                .map_or(0, |d| d.as_millis() as u64),
            portable_saves: path.join("data").join(crate::paths::TITLE_ID).is_dir(),
            path,
        })
        .collect();
    builds.sort_by_key(|b| std::cmp::Reverse(b.modified));
    builds
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::TempDir;

    #[test]
    fn finds_side_by_side_builds() {
        let tmp = TempDir::new("builds");
        for name in ["one", "two"] {
            fs::create_dir_all(tmp.path().join(name).join("bin")).unwrap();
            fs::write(tmp.path().join(name).join("bin/larp.exe"), "x").unwrap();
        }
        fs::create_dir_all(tmp.path().join("other")).unwrap();
        let builds = local_builds(&tmp.path().join("one"));
        assert_eq!(builds.len(), 2);
        assert_eq!(builds.iter().filter(|b| b.current).count(), 1);
    }

    #[test]
    fn reads_a_release_list() {
        let list: Vec<Release> =
            serde_json::from_str(r#"[{"tag_name":"v1","html_url":"u","name":null,"extra":1}]"#)
                .unwrap();
        assert_eq!(list[0].tag_name, "v1");
    }
}
