//! Cache size, the game log, the support ZIP and existing benchmark results.

use std::fs;
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, UNIX_EPOCH};

use serde::Serialize;

use crate::paths::{Env, Install};

#[derive(Debug, Default, Serialize)]
pub struct Cache {
    pub path: PathBuf,
    pub total_bytes: u64,
    pub shader_bytes: u64,
    pub pipeline_bytes: u64,
    /// The lists of pipelines a warm start prepares from.
    pub warm_manifest: bool,
}

fn size_of(dir: &Path) -> u64 {
    let mut total = 0;
    let mut stack = vec![dir.to_path_buf()];
    while let Some(d) = stack.pop() {
        for item in fs::read_dir(d).into_iter().flatten().flatten() {
            let Ok(kind) = item.file_type() else { continue };
            if kind.is_dir() {
                stack.push(item.path());
            } else if kind.is_file() {
                total += item.metadata().map_or(0, |m| m.len());
            }
        }
    }
    total
}

pub fn cache(dir: &Path) -> Cache {
    let pipelines = dir.join("pipelines");
    Cache {
        path: dir.to_path_buf(),
        total_bytes: size_of(dir),
        shader_bytes: size_of(&dir.join("shaders")),
        pipeline_bytes: size_of(&pipelines),
        warm_manifest: [
            "hot-pipelines.txt",
            "drawn-pipelines.txt",
            "created-pipelines.bin",
        ]
        .iter()
        .any(|f| fs::metadata(pipelines.join(f)).is_ok_and(|m| m.len() > 0)),
    }
}

/// Replaces the folder name after `Users` or `home` in any path, and the
/// user's own profile folder wherever it is.
pub fn redact(text: &str, profile: &Path) -> String {
    let mut out = text.to_owned();
    // A profile outside `Users` is only known by its whole path.
    let profile = profile.to_string_lossy().into_owned();
    if let Some((_, name)) = profile.rsplit_once(['\\', '/'])
        && !name.is_empty()
    {
        for p in [
            profile.clone(),
            profile.replace('\\', "/"),
            profile.replace('\\', r"\\"),
        ] {
            out = mask_after(&out, &p, p.len() - name.len());
        }
    }
    let mut result = String::with_capacity(out.len());
    let mut copied = 0;
    for (i, _) in out.match_indices(['\\', '/']) {
        if i < copied {
            continue;
        }
        let before = out[..i].to_ascii_lowercase();
        if !(before.ends_with("users") || before.ends_with("home")) {
            continue;
        }
        let rest = out[i..].trim_start_matches(['\\', '/']);
        let start = out.len() - rest.len();
        let end = rest
            .find(['\\', '/', '"', '\'', '\r', '\n', '\t', ':'])
            .unwrap_or(rest.len());
        if end == 0 || &rest[..end] == "<user>" {
            continue;
        }
        result.push_str(&out[copied..start]);
        result.push_str("<user>");
        copied = start + end;
    }
    result.push_str(&out[copied..]);
    result
}

/// Replaces what follows the first `keep` bytes of each match of `find`,
/// whatever its case, with `<user>`.
fn mask_after(text: &str, find: &str, keep: usize) -> String {
    // ASCII lowercasing keeps every byte offset.
    let (hay, needle) = (text.to_ascii_lowercase(), find.to_ascii_lowercase());
    let mut out = String::new();
    let mut copied = 0;
    for (i, _) in hay.match_indices(&needle) {
        out.push_str(&text[copied..i + keep]);
        out.push_str("<user>");
        copied = i + find.len();
    }
    out.push_str(&text[copied..]);
    out
}

/// The end of a file, however large it is.
pub fn tail_bytes(path: &Path, max: u64) -> Option<String> {
    let mut file = fs::File::open(path).ok()?;
    let len = file.metadata().ok()?.len();
    file.seek(SeekFrom::Start(len.saturating_sub(max))).ok()?;
    let mut bytes = Vec::new();
    file.take(max).read_to_end(&mut bytes).ok()?;
    Some(String::from_utf8_lossy(&bytes).into_owned())
}

/// The last lines of `play-funk.log`, redacted.
pub fn log_tail(env: &Env, lines: usize) -> String {
    let Some(text) = tail_bytes(&env.log_file(), 256 * 1024) else {
        return String::new();
    };
    let all: Vec<&str> = text.lines().collect();
    redact(
        &all[all.len().saturating_sub(lines)..].join("\n"),
        &env.user_profile,
    )
}

/// Asks `larp.exe zip-logs`, which gathers and redacts, and returns the ZIP.
fn engine_zip(install: &Install) -> Option<PathBuf> {
    let exe = install.bin().join("larp.exe");
    if !exe.is_file() {
        return None;
    }
    let out = crate::process::capture(
        Command::new(exe)
            .arg("zip-logs")
            .current_dir(&install.root)
            .env("LARP_DATA_DIR", &install.data)
            .env("LARP_CACHE_DIR", &install.cache),
        Duration::from_secs(60),
    )
    .ok()?;
    let line = out.lines().find(|l| l.starts_with("Logs zipped"))?;
    let path = PathBuf::from(line.split_once("): ")?.1.trim());
    path.is_file().then_some(path)
}

/// The launcher's own ZIP: the log, the two INI files and a summary. No saves
/// and no game folder.
fn own_zip(install: &Install, env: &Env, dest: &Path, summary: &str) -> Result<(), String> {
    let file = fs::File::options()
        .write(true)
        .create_new(true)
        .open(dest)
        .map_err(|e| format!("Cannot create {}: {e}", dest.display()))?;
    let mut zip = zip::ZipWriter::new(file);
    let options = zip::write::SimpleFileOptions::default();
    let mut add = |name: &str, text: &str| {
        zip.start_file(name, options)
            .map_err(|e| e.to_string())
            .and_then(|()| {
                zip.write_all(redact(text, &env.user_profile).as_bytes())
                    .map_err(|e| e.to_string())
            })
    };
    add("launcher-summary.txt", summary)?;
    for (name, path) in [
        ("play-funk.log", env.log_file()),
        (
            "play-funk.log.err",
            env.log_file().with_extension("log.err"),
        ),
        ("options.ini", install.root.join("options.ini")),
        ("settings.ini", install.saves().join("settings.ini")),
        ("crashes.log", install.saves().join("crashes.log")),
    ] {
        if let Some(text) = tail_bytes(&path, 8 * 1024 * 1024) {
            add(name, &text)?;
        }
    }
    zip.finish().map(drop).map_err(|e| e.to_string())
}

pub fn support_zip(install: &Install, env: &Env, summary: &str) -> Result<PathBuf, String> {
    if let Some(path) = engine_zip(install) {
        return Ok(path);
    }
    let dir = env.funk_local().join("support");
    fs::create_dir_all(&dir).map_err(|e| format!("Cannot create {}: {e}", dir.display()))?;
    let stamp = chrono::Local::now().format("%Y%m%d-%H%M%S%.3f");
    let dest = dir.join(format!("funk-support-{stamp}.zip"));
    own_zip(install, env, &dest, summary)?;
    Ok(dest)
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Run {
    /// The result folder's name, which starts with the date.
    pub run: String,
    pub scene: String,
    pub avg_fps: String,
    pub low1_fps: String,
    pub prep_ms: String,
    pub crashed: bool,
    pub modified: u64,
}

fn csv_row(line: &str) -> Vec<String> {
    let mut out = vec![String::new()];
    let mut quoted = false;
    let mut chars = line.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '"' if quoted && chars.peek() == Some(&'"') => {
                out.last_mut().unwrap().push('"');
                chars.next();
            }
            '"' => quoted = !quoted,
            ',' if !quoted => out.push(String::new()),
            c => out.last_mut().unwrap().push(c),
        }
    }
    out
}

/// The activity bench kit's `summary.csv`.
pub fn parse_summary(text: &str, run: &str, modified: u64) -> Vec<Run> {
    let mut lines = text.trim_start_matches('\u{FEFF}').lines();
    let header = lines.next().map(csv_row).unwrap_or_default();
    lines
        .map(csv_row)
        .filter_map(|row| {
            let get = |name: &str| {
                header
                    .iter()
                    .position(|h| h == name)
                    .and_then(|i| row.get(i))
                    .cloned()
                    .unwrap_or_default()
            };
            (!get("scene").is_empty()).then(|| Run {
                run: run.to_owned(),
                scene: get("scene"),
                avg_fps: get("larp_fps"),
                low1_fps: get("larp_low1_fps"),
                prep_ms: get("larp_prep"),
                crashed: get("crashed").eq_ignore_ascii_case("true"),
                modified,
            })
        })
        .collect()
}

#[derive(Debug, Default, Serialize)]
pub struct Bench {
    pub kit: Option<PathBuf>,
    pub runs: Vec<Run>,
    pub commands: Vec<PathBuf>,
}

fn is_kit(dir: &Path) -> bool {
    dir.join("profile").join("results").is_dir() || dir.join("results").is_dir()
}

/// The chosen folder, else an `activity-bench-kit*` in Downloads.
pub fn find_kit(chosen: Option<&Path>, env: &Env) -> Option<PathBuf> {
    if let Some(dir) = chosen.filter(|d| is_kit(d)) {
        return Some(dir.to_path_buf());
    }
    let mut found: Vec<PathBuf> = fs::read_dir(env.user_profile.join("Downloads"))
        .into_iter()
        .flatten()
        .flatten()
        .filter(|e| {
            e.file_name()
                .to_string_lossy()
                .starts_with("activity-bench-kit")
        })
        .flat_map(|e| [e.path().join("activity-bench-kit"), e.path()])
        .filter(|p| is_kit(p))
        .collect();
    found.sort_by_key(|p| {
        fs::metadata(p.join("profile").join("results"))
            .and_then(|m| m.modified())
            .ok()
    });
    found.pop()
}

pub fn bench(chosen: Option<&Path>, env: &Env) -> Bench {
    let Some(kit) = find_kit(chosen, env) else {
        return Bench::default();
    };
    let mut runs = Vec::new();
    for results in [kit.join("profile").join("results"), kit.join("results")] {
        for item in fs::read_dir(results).into_iter().flatten().flatten() {
            let csv = item.path().join("summary.csv");
            let Ok(text) = fs::read_to_string(&csv) else {
                continue;
            };
            let modified = fs::metadata(&csv)
                .and_then(|m| m.modified())
                .ok()
                .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
                .map_or(0, |d| d.as_millis() as u64);
            runs.extend(parse_summary(
                &text,
                &item.file_name().to_string_lossy(),
                modified,
            ));
        }
    }
    runs.sort_by(|a, b| {
        b.modified
            .cmp(&a.modified)
            .then_with(|| a.scene.cmp(&b.scene))
    });
    runs.truncate(48);
    let commands = bench_commands(&kit);
    Bench {
        kit: Some(kit),
        runs,
        commands,
    }
}

/// The kit's `.cmd` files, the newest "Run …" one first: the page preselects
/// the first, which should not be a setup or stop script.
fn bench_commands(kit: &Path) -> Vec<PathBuf> {
    let mut found: Vec<(bool, std::cmp::Reverse<std::time::SystemTime>, PathBuf)> =
        [kit.join("profile"), kit.to_path_buf()]
            .iter()
            .flat_map(|d| fs::read_dir(d).into_iter().flatten().flatten())
            .map(|e| e.path())
            .filter(|p| p.is_file() && p.extension().is_some_and(|x| x.eq_ignore_ascii_case("cmd")))
            .map(|p| {
                let name = p
                    .file_name()
                    .unwrap_or_default()
                    .to_string_lossy()
                    .to_ascii_lowercase();
                let run = name.starts_with("run ") || name.contains("- run ");
                let modified = fs::metadata(&p)
                    .and_then(|m| m.modified())
                    .unwrap_or(UNIX_EPOCH);
                (!run, std::cmp::Reverse(modified), p)
            })
            .collect();
    found.sort();
    found.into_iter().map(|(.., p)| p).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::TempDir;

    #[test]
    fn redacts_profile_names() {
        let profile = Path::new(r"D:\People\Example Name");
        for (input, expected) in [
            (r"C:\Users\Someone\x", r"C:\Users\<user>\x"),
            (r#""C:\\Users\\Someone\\x""#, r#""C:\\Users\\<user>\\x""#),
            ("/home/someone/game", "/home/<user>/game"),
            (r"d:\people\EXAMPLE NAME\saves", r"d:\people\<user>\saves"),
            (r"C:\Games\Title", r"C:\Games\Title"),
        ] {
            assert_eq!(redact(input, profile), expected, "{input}");
        }
    }

    #[test]
    fn own_zip_holds_redacted_text_and_no_saves() {
        let tmp = TempDir::new("zip");
        let env = Env {
            appdata: tmp.path().join("Roaming"),
            local_appdata: tmp.path().join("Local"),
            user_profile: PathBuf::from(r"C:\Users\Secret"),
        };
        let install = Install {
            root: tmp.path().join("root"),
            data: tmp.path().join("data"),
            cache: tmp.path().join("c"),
        };
        fs::create_dir_all(env.log_file().parent().unwrap()).unwrap();
        fs::write(env.log_file(), r"loaded C:\Users\Secret\file").unwrap();
        fs::create_dir_all(install.saves().join("saves")).unwrap();
        fs::write(install.saves().join("saves/slot.bin"), "save").unwrap();
        let path = support_zip(&install, &env, "gpu").unwrap();
        let mut zip = zip::ZipArchive::new(fs::File::open(path).unwrap()).unwrap();
        let mut names: Vec<String> = zip.file_names().map(str::to_owned).collect();
        names.sort();
        assert_eq!(names, ["launcher-summary.txt", "play-funk.log"]);
        let mut log = String::new();
        zip.by_name("play-funk.log")
            .unwrap()
            .read_to_string(&mut log)
            .unwrap();
        assert_eq!(log, r"loaded C:\Users\<user>\file");
    }

    #[test]
    fn a_run_script_is_listed_before_setup_and_stop() {
        let tmp = TempDir::new("kit");
        fs::create_dir_all(tmp.path().join("profile")).unwrap();
        for name in [
            "1 - Setup.cmd",
            "profile/Stop profile.cmd",
            "profile/Run profile.cmd",
            "notes.txt",
        ] {
            fs::write(tmp.path().join(name), "x").unwrap();
        }
        let commands = bench_commands(tmp.path());
        assert_eq!(commands.len(), 3);
        assert!(commands[0].ends_with("profile/Run profile.cmd"));
    }

    #[test]
    fn reads_bench_summaries() {
        let text = "\"scene\",\"crashed\",\"larp_fps\",\"larp_prep\",\"larp_low1_fps\"\n\"ss, one\",\"False\",\"50.2\",\"3.5\",\"34\"\n";
        let runs = parse_summary(text, "2026-01-01_0000", 5);
        assert_eq!(runs.len(), 1);
        assert_eq!(
            (
                runs[0].scene.as_str(),
                runs[0].avg_fps.as_str(),
                runs[0].low1_fps.as_str()
            ),
            ("ss, one", "50.2", "34")
        );
        assert!(!runs[0].crashed);
    }
}
