// SPDX-License-Identifier: GPL-3.0-or-later
//! Close-on-play and the last-session summary.
//!
//! Adapted from Victory Bogdy Launcher 2.1.0 (`launcher/src-tauri/src/session.rs`, GPL-3.0):
//! when Play starts the game, the launcher watches for it, leaves a small
//! `pending-session.json` in `%LOCALAPPDATA%\funk-larp` and exits, so its
//! WebView2 uses no RAM or CPU while the game runs. Opened again, it picks the
//! session up and, once the game has closed, summarizes `play-funk.log`
//! (duration, average / 10% low / minimum FPS, peak VRAM, freezes and
//! pipeline waits) for the Play page.

use std::io::BufRead;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

/// The file in `%LOCALAPPDATA%\funk-larp`.
pub const FILE: &str = "pending-session.json";

/// How often, and for how long, a start is watched for the game to appear.
/// Long, because a cold start may translate shaders for minutes first.
pub const DETECT_EVERY: Duration = Duration::from_secs(1);
pub const DETECT_FOR: Duration = Duration::from_secs(300);
/// How often a launcher opened over a running game asks whether it has closed.
pub const CLOSED_EVERY: Duration = Duration::from_secs(3);

/// A setting that is on unless the saved preferences say otherwise; a plain
/// JSON boolean.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq)]
#[serde(transparent)]
pub struct On(bool);

impl Default for On {
    fn default() -> Self {
        On(true)
    }
}

impl On {
    pub fn new(on: bool) -> Self {
        On(on)
    }

    pub fn get(self) -> bool {
        self.0
    }
}

/// A session the launcher closed over.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(default)]
pub struct Pending {
    /// The install folder's name, shown with the summary.
    pub build: String,
    /// When Play was pressed, milliseconds since 1970 (UTC).
    pub started: u64,
}

pub fn millis(at: SystemTime) -> u64 {
    at.duration_since(UNIX_EPOCH).map_or(0, |d| d.as_millis() as u64)
}

impl Pending {
    pub fn new(build: &str, started: SystemTime) -> Self {
        let build: String = build.chars().filter(|c| !c.is_control()).take(MAX_TEXT).collect();
        Pending { build, started: millis(started) }
    }
}

fn path(dir: &Path) -> PathBuf {
    dir.join(FILE)
}

/// Writes the pending session atomically (never half written).
pub fn save(dir: &Path, pending: &Pending) -> Result<(), String> {
    let text = serde_json::to_vec(pending).map_err(|e| e.to_string())?;
    std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    crate::config::write_atomic(&path(dir), &text)
}

/// The launcher writes this file itself, so anything bigger or odder is
/// damaged (or not ours) and is thrown away.
pub const MAX_FILE: u64 = 4096;
pub const MAX_TEXT: usize = 128;

/// The pending session, or `None`. A damaged, oversized or odd file is
/// deleted so it never gets stuck; a start time in the future becomes now.
pub fn load(dir: &Path) -> Option<Pending> {
    let file = path(dir);
    let meta = std::fs::metadata(&file).ok()?;
    let parsed = (meta.is_file() && meta.len() <= MAX_FILE)
        .then(|| std::fs::read(&file).ok())
        .flatten()
        .and_then(|bytes| serde_json::from_slice::<Pending>(&bytes).ok())
        .filter(|p| p.started > 0)
        .filter(|p| p.build.len() <= MAX_TEXT && !p.build.chars().any(char::is_control));
    let Some(mut pending) = parsed else {
        clear(dir);
        return None;
    };
    pending.started = pending.started.min(millis(SystemTime::now()));
    Some(pending)
}

pub fn clear(dir: &Path) {
    let _ = std::fs::remove_file(path(dir));
}

/// What watching a start for its game found.
#[derive(Debug, PartialEq, Eq)]
pub enum Watch {
    /// The game is running.
    Started,
    /// The start ended before the game appeared (it failed): stay open.
    StartEnded,
    /// Neither, within the limit.
    TimedOut,
}

/// Asks `game_running` every `every` until the game shows up, the start ends
/// or `limit` passes. `sleep` is injected for tests.
pub fn watch_for_game(
    game_running: impl Fn() -> bool,
    start_ended: impl Fn() -> bool,
    every: Duration,
    limit: Duration,
    sleep: impl Fn(Duration),
) -> Watch {
    let mut waited = Duration::ZERO;
    loop {
        if start_ended() {
            return Watch::StartEnded;
        }
        if game_running() {
            return Watch::Started;
        }
        if waited >= limit {
            return Watch::TimedOut;
        }
        sleep(every);
        waited += every;
    }
}

/// Blocks until the game is no longer running.
pub fn wait_until_closed(game_running: impl Fn() -> bool, every: Duration, sleep: impl Fn(Duration)) {
    while game_running() {
        sleep(every);
    }
}

// ---------------------------------------------------------------------------
// play-funk.log summary
// ---------------------------------------------------------------------------

/// A `larp_gpu::host` line with fewer draws per frame is a menu or loading
/// screen; those are left out of the FPS figures when the run has any
/// in-world lines.
pub const WORLD_DRAWS: f64 = 100.0;
/// The weight of the first FPS line, and the most any gap between two lines
/// counts for (the engine writes one about every 5 s).
const FIRST_WEIGHT_S: f64 = 5.0;
const MAX_WEIGHT_S: f64 = 30.0;
/// The most of a log that is read.
const MAX_LOG: u64 = 512 << 20;

/// The summary the Play page shows.
#[derive(Serialize, Clone, Debug, Default, PartialEq)]
pub struct Summary {
    pub build: String,
    /// When the game started and how long it ran, from the log's timestamps.
    pub started: Option<u64>,
    pub duration_s: u64,
    /// FPS lines the figures are taken from.
    pub samples: u32,
    /// Time-weighted average FPS (frames over time).
    pub avg_fps: Option<f64>,
    /// The 10th percentile of the FPS lines.
    pub low10_fps: Option<f64>,
    pub min_fps: Option<f64>,
    pub peak_vram_gb: Option<f64>,
    pub vram_budget_gb: Option<f64>,
    /// `larp_gpu::stall` "no frame begun" events, counted once per frame.
    pub freezes: u32,
    pub longest_freeze_s: u32,
    /// Draws that waited for a pipeline still compiling.
    pub pipeline_waits: u64,
    pub pipeline_wait_ms: u64,
    pub longest_wait_ms: u64,
}

#[derive(Debug, Clone, Copy, PartialEq)]
struct Sample {
    at: Option<i64>,
    fps: f64,
    draws: Option<f64>,
    vram: Option<(f64, f64)>,
    waits: Option<(u64, u64, u64)>,
}

/// The number that ends right before `at` in `text` (`"39.6"` in `"x 39.6 fps"`).
fn number_before(text: &str, at: usize) -> Option<f64> {
    let head = text[..at].trim_end();
    let start = head
        .rfind(|c: char| !(c.is_ascii_digit() || c == '.'))
        .map_or(0, |i| i + 1);
    head[start..].parse().ok()
}

/// The number that starts right after `marker` in `text`.
fn number_after(text: &str, marker: &str) -> Option<f64> {
    let rest = text[text.find(marker)? + marker.len()..].trim_start();
    let end = rest
        .find(|c: char| !(c.is_ascii_digit() || c == '.'))
        .unwrap_or(rest.len());
    rest[..end].parse().ok()
}

/// The timestamp a tracing line starts with, in milliseconds since 1970.
fn timestamp(line: &str) -> Option<i64> {
    let first = line.split_whitespace().next()?;
    if !first.as_bytes().first()?.is_ascii_digit() {
        return None;
    }
    chrono::DateTime::parse_from_rfc3339(first)
        .ok()
        .map(|t| t.timestamp_millis())
}

/// One `larp_gpu::host: 39.6 fps, 25.2 ms/frame ...` line, ANSI codes removed.
fn sample(line: &str) -> Option<Sample> {
    let at = line.find("larp_gpu::host")?;
    let body = &line[at..];
    let fps_at = body.find(" fps, ")?;
    let fps = number_before(body, fps_at).filter(|f| f.is_finite() && *f >= 0.0)?;
    let draws = body.find(" draws/frame").and_then(|i| number_before(body, i));
    let vram = body.find("vram ").and_then(|i| {
        let rest = &body[i + "vram ".len()..];
        let (used, rest) = rest.split_once('/')?;
        let budget = rest.split_whitespace().next()?;
        Some((used.trim().parse().ok()?, budget.parse().ok()?))
    });
    let waits = body.find("pipeline waits: ").and_then(|i| {
        let rest = &body[i..];
        let n = number_after(rest, "pipeline waits: ")?;
        let ms = number_after(rest, "(")?;
        let max = number_after(rest, "max ").unwrap_or(0.0);
        Some((n as u64, ms as u64, max as u64))
    });
    Some(Sample { at: timestamp(line), fps, draws, vram, waits })
}

/// `stall: no frame begun for 15 s (frame 14853)` -> (15, 14853).
fn stall(line: &str) -> Option<(u32, u64)> {
    let at = line.find("stall: no frame begun for ")?;
    if !line.contains("larp_gpu::stall") {
        return None;
    }
    let rest = &line[at..];
    let secs = number_after(rest, "no frame begun for ")? as u32;
    let frame = number_after(rest, "(frame ").map_or(0, |f| f as u64);
    Some((secs, frame))
}

/// Builds a summary line by line.
#[derive(Default)]
pub struct Reader {
    first: Option<i64>,
    last: Option<i64>,
    samples: Vec<Sample>,
    stalls: Vec<(u32, u64)>,
}

impl Reader {
    pub fn line(&mut self, raw: &str) {
        let line = crate::crash::strip_ansi(raw.trim_end_matches(['\r', '\n']));
        if let Some(at) = timestamp(&line) {
            self.first.get_or_insert(at);
            self.last = Some(at);
        }
        if let Some(s) = sample(&line) {
            self.samples.push(s);
        } else if let Some(s) = stall(&line) {
            self.stalls.push(s);
        }
    }

    /// The first timestamp of the log, in milliseconds since 1970.
    pub fn first(&self) -> Option<i64> {
        self.first
    }

    pub fn finish(self, build: &str) -> Summary {
        let mut out = Summary {
            build: build.to_owned(),
            started: self.first.and_then(|t| u64::try_from(t).ok()),
            duration_s: match (self.first, self.last) {
                (Some(a), Some(b)) if b > a => ((b - a) / 1000) as u64,
                _ => 0,
            },
            ..Summary::default()
        };
        // Freezes: one per stalled frame (a long one is logged at 5 s, 15 s, ...).
        let mut frames: Vec<u64> = Vec::new();
        for &(secs, frame) in &self.stalls {
            out.longest_freeze_s = out.longest_freeze_s.max(secs);
            if !frames.contains(&frame) {
                frames.push(frame);
            }
        }
        out.freezes = frames.len() as u32;
        // Weights: the time each line covers.
        let mut prev: Option<i64> = None;
        let weighted: Vec<(Sample, f64)> = self
            .samples
            .iter()
            .map(|s| {
                let w = match (prev, s.at) {
                    (Some(p), Some(t)) => ((t - p) as f64 / 1000.0).clamp(0.0, MAX_WEIGHT_S),
                    _ => FIRST_WEIGHT_S,
                };
                if s.at.is_some() {
                    prev = s.at;
                }
                (*s, w)
            })
            .collect();
        for (s, _) in &weighted {
            if let Some((used, budget)) = s.vram
                && out.peak_vram_gb.is_none_or(|p| used > p)
            {
                out.peak_vram_gb = Some(used);
                out.vram_budget_gb = Some(budget);
            }
            if let Some((n, ms, max)) = s.waits {
                out.pipeline_waits += n;
                out.pipeline_wait_ms += ms;
                out.longest_wait_ms = out.longest_wait_ms.max(max);
            }
        }
        let world = weighted.iter().any(|(s, _)| s.draws.is_some_and(|d| d >= WORLD_DRAWS));
        let used: Vec<(f64, f64)> = weighted
            .iter()
            .filter(|(s, _)| !world || s.draws.is_some_and(|d| d >= WORLD_DRAWS))
            .map(|(s, w)| (s.fps, *w))
            .collect();
        out.samples = used.len() as u32;
        if used.is_empty() {
            return out;
        }
        let time: f64 = used.iter().map(|(_, w)| w).sum();
        out.avg_fps = Some(if time > 0.0 {
            used.iter().map(|(f, w)| f * w).sum::<f64>() / time
        } else {
            used.iter().map(|(f, _)| f).sum::<f64>() / used.len() as f64
        });
        let mut fps: Vec<f64> = used.iter().map(|(f, _)| *f).collect();
        fps.sort_by(f64::total_cmp);
        out.min_fps = fps.first().copied();
        out.low10_fps = Some(fps[(fps.len() as f64 * 0.1) as usize]);
        out
    }
}

#[cfg(test)]
fn summarize(log: &str, build: &str) -> Summary {
    let mut reader = Reader::default();
    log.lines().for_each(|l| reader.line(l));
    reader.finish(build)
}

/// The summary of `play-funk.log` for a run started at `since` (ms), or `None`
/// when the log is from before it (the game never wrote one) or has no FPS.
pub fn summarize_file(log: &Path, build: &str, since: Option<u64>) -> Option<Summary> {
    let file = std::fs::File::open(log).ok()?;
    let mut input = std::io::BufReader::new(std::io::Read::take(file, MAX_LOG));
    let mut reader = Reader::default();
    let mut bytes = Vec::new();
    loop {
        bytes.clear();
        match input.read_until(b'\n', &mut bytes) {
            Ok(0) | Err(_) => break,
            Ok(_) => reader.line(&String::from_utf8_lossy(&bytes)),
        }
    }
    // Two minutes of slack for a clock that moved or a slow script start.
    if let (Some(since), Some(first)) = (since, reader.first())
        && first < since as i64 - 120_000
    {
        return None;
    }
    let summary = reader.finish(build);
    (summary.samples > 0).then_some(summary)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::TempDir;
    use std::cell::Cell;

    /// Real `play-funk.log` lines (ANSI colours and CRLF as the engine writes them).
    const HOST: &str = "\u{1b}[2m2026-12-18T10:52:07.190995Z\u{1b}[0m \u{1b}[32m INFO\u{1b}[0m \u{1b}[2mlarp_gpu::host\u{1b}[0m\u{1b}[2m:\u{1b}[0m 30.9 fps, 32.3 ms/frame (1.3 ms preparing: copies 0.0 ms 0.2 MB; 0.0 ms on the GPU; 0.1 ms copying back 0.0 MB), 8645 draws/frame; dropped per frame: 0 without a host pipeline (0 being made), 1 indirect executions; the card about 69% busy; vram 8.5/14.9 GB (shared 1.3 GB); pipeline waits: 2 (153 ms, max 133 ms gfx, 0 made_here in 0 ms [gfx=0 mesh=0 quad=0 comp=0, blob=0 new=0], late_drops=204)\r";

    fn host(at: &str, fps: f64, draws: u32, vram: &str, waits: &str) -> String {
        format!(
            "{at}  INFO larp_gpu::host: {fps:.1} fps, {:.1} ms/frame (0.1 ms preparing: copies 0.0 ms 0.0 MB; 0.0 ms on the GPU; 0.0 ms copying back 0.0 MB), {draws} draws/frame; dropped per frame: 0 without a host pipeline (0 being made), 0 indirect executions; the card about 50% busy; vram {vram} GB{waits}\n",
            1000.0 / fps.max(1.0)
        )
    }

    fn scratch(tag: &str) -> TempDir {
        TempDir::new(tag)
    }

    #[test]
    fn should_read_a_real_host_line_with_ansi_codes_and_crlf() {
        let line = crate::crash::strip_ansi(HOST.trim_end_matches('\r'));
        let s = sample(&line).expect("a host line");
        assert_eq!(s.fps, 30.9);
        assert_eq!(s.draws, Some(8645.0));
        assert_eq!(s.vram, Some((8.5, 14.9)));
        assert_eq!(s.waits, Some((2, 153, 133)));
        assert_eq!(s.at, timestamp("2026-12-18T10:52:07.190995Z x"));
        let sum = summarize(HOST, "FUNK-v1.7.0");
        assert_eq!(sum.samples, 1);
        assert_eq!(sum.avg_fps, Some(30.9));
        assert_eq!((sum.peak_vram_gb, sum.vram_budget_gb), (Some(8.5), Some(14.9)));
        assert_eq!((sum.pipeline_waits, sum.pipeline_wait_ms, sum.longest_wait_ms), (2, 153, 133));
        assert_eq!(sum.build, "FUNK-v1.7.0");
    }

    #[test]
    fn should_read_the_short_format_and_lines_without_vram_or_waits() {
        let s = sample("2026-01-01T00:00:00Z INFO larp_gpu::host: 39.6 fps, 25.2 ms/frame (0.4 ms preparing), 900 draws/frame; vram 10.4/13.8 GB").unwrap();
        assert_eq!((s.fps, s.draws, s.vram, s.waits), (39.6, Some(900.0), Some((10.4, 13.8)), None));
        let s = sample("larp_gpu::host: 55 fps, 18 ms/frame").unwrap();
        assert_eq!((s.fps, s.at, s.vram), (55.0, None, None));
        // Not FPS lines.
        assert!(sample("INFO larp_gpu::pipeline: 55 fps, 18 ms").is_none());
        assert!(sample("INFO larp_gpu::host: NaN fps, x").is_none());
        assert!(sample("INFO larp_gpu::host: card memory: 5 GB").is_none());
    }

    #[test]
    fn should_weight_by_time_leave_out_loading_screens_and_take_the_lows() {
        let mut log = String::from("nvidia         shader heap: 2048 MiB\n");
        log += "2026-12-18T10:50:00.000000Z  INFO larp: start\n";
        // A loading screen at 3 draws: not part of the FPS figures, but its VRAM is.
        log += &host("2026-12-18T10:50:05.000000Z", 120.0, 3, "1.6/14.9", "");
        for (i, fps) in [60.0, 60.0, 60.0, 60.0, 60.0, 60.0, 60.0, 60.0, 30.0, 45.0].iter().enumerate() {
            let at = format!("2026-12-18T10:50:{:02}.000000Z", 10 + i * 5);
            log += &host(&at, *fps, 8000, if i == 3 { "11.2/14.9" } else { "9.0/14.9" }, "; pipeline waits: 1 (20 ms, max 20 ms gfx, 0 made_here in 0 ms)");
        }
        log += "2026-12-18T11:00:00.000000Z  INFO larp_hle::modules::lifecycle: title: ending (suspended)\n";
        let s = summarize(&log, "b");
        assert_eq!(s.samples, 10, "loading screen left out");
        assert_eq!(s.duration_s, 600);
        assert_eq!(s.min_fps, Some(30.0));
        assert_eq!(s.low10_fps, Some(45.0), "10th percentile of 10 lines is the second lowest");
        // Every in-world line covers 5 s, so the average is the plain mean here.
        assert!((s.avg_fps.unwrap() - 55.5).abs() < 1e-9, "{:?}", s.avg_fps);
        assert_eq!((s.peak_vram_gb, s.vram_budget_gb), (Some(11.2), Some(14.9)));
        assert_eq!((s.pipeline_waits, s.pipeline_wait_ms, s.longest_wait_ms), (10, 200, 20));
        assert_eq!(s.freezes, 0);
        // A long gap counts for at most 30 s, not the whole gap.
        let log = host("2026-12-18T10:00:00Z", 60.0, 500, "1/2", "") + &host("2026-12-18T10:10:00Z", 20.0, 500, "1/2", "");
        let avg = summarize(&log, "").avg_fps.unwrap();
        assert!((avg - (60.0 * 5.0 + 20.0 * 30.0) / 35.0).abs() < 1e-9, "{avg}");
    }

    #[test]
    fn should_use_every_line_when_the_run_never_reached_the_world() {
        let log = host("2026-12-18T10:00:00Z", 30.0, 3, "1/2", "") + &host("2026-12-18T10:00:05Z", 60.0, 7, "1/2", "");
        let s = summarize(&log, "");
        assert_eq!((s.samples, s.min_fps), (2, Some(30.0)));
    }

    #[test]
    fn should_count_each_stalled_frame_once() {
        let log = "\u{1b}[2m2026-12-17T14:56:41.804399Z\u{1b}[0m \u{1b}[33m WARN\u{1b}[0m \u{1b}[2mlarp_gpu::stall\u{1b}[0m\u{1b}[2m:\u{1b}[0m stall: no frame begun for 5 s (frame 14853); the submitting thread is between submissions\r\n\
                   2026-12-17T14:56:41.804426Z  WARN larp_gpu::stall:   stall: thread 23400 \"\": PipelineMake at 0x3a04 for 5122 ms\n\
                   2026-12-17T14:56:51.847888Z  WARN larp_gpu::stall: stall: no frame begun for 15 s (frame 14853); the submitting thread\n\
                   2026-12-17T14:58:00.000000Z  WARN larp_gpu::stall: stall: no frame begun for 5 s (frame 20000); x\n\
                   2026-12-17T14:58:01.000000Z  WARN larp_hle::stallfeed: stall feed: no frame begun for 5 s (frame 20000) with a wait of ours open\n";
        let s = summarize(log, "");
        assert_eq!((s.freezes, s.longest_freeze_s), (2, 15));
        assert_eq!(s.samples, 0);
        assert_eq!(s.avg_fps, None);
    }

    #[test]
    fn should_skip_a_log_from_before_the_session_or_without_fps() {
        let dir = scratch("sumfile");
        let log = dir.path().join("play-funk.log");
        assert_eq!(summarize_file(&log, "", None), None, "no log");
        std::fs::write(&log, host("2026-12-18T10:00:00Z", 60.0, 500, "4.0/8.0", "")).unwrap();
        let at = timestamp("2026-12-18T10:00:00Z").unwrap() as u64;
        assert!(summarize_file(&log, "b", Some(at)).is_some());
        assert!(summarize_file(&log, "b", Some(at + 60_000)).is_some(), "within the slack");
        assert_eq!(summarize_file(&log, "b", Some(at + 3_600_000)), None, "an older run's log");
        // Invalid UTF-8 is read, not a failure.
        let mut bytes = b"\xff\xfe junk\n".to_vec();
        bytes.extend(host("2026-12-18T10:00:00Z", 60.0, 500, "4.0/8.0", "").as_bytes());
        std::fs::write(&log, bytes).unwrap();
        assert_eq!(summarize_file(&log, "b", None).unwrap().avg_fps, Some(60.0));
        std::fs::write(&log, "2026-12-18T10:00:00Z INFO larp: no frames\n").unwrap();
        assert_eq!(summarize_file(&log, "b", None), None);
    }

    #[test]
    fn should_be_on_unless_the_preferences_say_off() {
        assert!(On::default().get());
        assert!(!serde_json::from_str::<On>("false").unwrap().get());
        assert_eq!(serde_json::to_string(&On::default()).unwrap(), "true");
    }

    #[test]
    fn should_keep_a_pending_session_and_forget_it_once_cleared() {
        let dir = scratch("pending");
        assert_eq!(load(dir.path()), None);
        let at = UNIX_EPOCH + Duration::from_millis(1_766_000_123_456);
        let p = Pending::new("FUNK-v1.7.0\n", at);
        assert_eq!(p.build, "FUNK-v1.7.0", "control characters dropped");
        save(dir.path(), &p).unwrap();
        assert_eq!(load(dir.path()), Some(p));
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 1, "no temporary file left");
        clear(dir.path());
        assert_eq!(load(dir.path()), None);
    }

    #[test]
    fn should_throw_away_a_damaged_or_odd_pending_file() {
        let dir = scratch("damaged");
        for bad in [
            "{ not json".to_string(),
            "{}".to_string(),
            r#"{"build":"a\u0000b","started":5}"#.to_string(),
            format!(r#"{{"build":"{}","started":5}}"#, "x".repeat(MAX_TEXT + 1)),
            format!(r#"{{"build":"{}","started":5}}"#, "x".repeat(MAX_FILE as usize)),
            r#"{"started":-1}"#.to_string(),
        ] {
            std::fs::write(dir.path().join(FILE), &bad).unwrap();
            assert_eq!(load(dir.path()), None, "{bad}");
            assert!(!dir.path().join(FILE).exists(), "{bad}");
        }
        std::fs::create_dir(dir.path().join(FILE)).unwrap();
        assert_eq!(load(dir.path()), None, "a folder in its place");
        // A start in the future is clamped to now.
        std::fs::remove_dir(dir.path().join(FILE)).unwrap();
        save(dir.path(), &Pending { build: "b".into(), started: u64::MAX }).unwrap();
        assert!(load(dir.path()).unwrap().started <= millis(SystemTime::now()));
    }

    #[test]
    fn should_find_the_game_or_stop_when_the_start_ends_or_time_runs_out() {
        let asked = Cell::new(0u32);
        let slept = Cell::new(Duration::ZERO);
        let sleep = |d: Duration| slept.set(slept.get() + d);
        let found = watch_for_game(
            || {
                asked.set(asked.get() + 1);
                asked.get() == 3
            },
            || false,
            DETECT_EVERY,
            DETECT_FOR,
            sleep,
        );
        assert_eq!((found, slept.get()), (Watch::Started, Duration::from_secs(2)));
        assert_eq!(watch_for_game(|| true, || true, DETECT_EVERY, DETECT_FOR, |_| {}), Watch::StartEnded);
        slept.set(Duration::ZERO);
        assert_eq!(watch_for_game(|| false, || false, DETECT_EVERY, DETECT_FOR, sleep), Watch::TimedOut);
        assert_eq!(slept.get(), DETECT_FOR);
    }

    #[test]
    fn should_wait_for_the_game_to_close() {
        let left = Cell::new(3u32);
        let slept = Cell::new(0u32);
        wait_until_closed(
            || {
                let more = left.get() > 0;
                left.set(left.get().saturating_sub(1));
                more
            },
            CLOSED_EVERY,
            |_| slept.set(slept.get() + 1),
        );
        assert_eq!(slept.get(), 3);
        wait_until_closed(|| false, CLOSED_EVERY, |_| panic!("already closed"));
    }
}
