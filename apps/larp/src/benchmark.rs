//! A lightweight 60-second benchmark CSV exporter (opt-in: `LARP_BENCH=1`).
//!
//! While it is on, each frame's presentation timestamp is recorded on the
//! render thread. After sixty seconds it writes `larp-bench.csv`
//! (`elapsed_s,frame_ms`) into the cache directory, logs the mean and p99
//! frame time, and turns itself off. Unset (`LARP_BENCH` missing or not `1`),
//! nothing is sampled and nothing is written.

use std::path::PathBuf;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

const DURATION: Duration = Duration::from_secs(60);
const FILE_NAME: &str = "larp-bench.csv";

static ENABLED: AtomicBool = AtomicBool::new(false);
static OUT_DIR: Mutex<Option<PathBuf>> = Mutex::new(None);

struct Capture {
    started: Option<Instant>,
    last: Option<Instant>,
    samples: Vec<(f32, f32)>,
}

static CAPTURE: Mutex<Capture> =
    Mutex::new(Capture { started: None, last: None, samples: Vec::new() });

/// Arms the exporter when `LARP_BENCH=1`, writing into `out_dir`.
pub fn install(out_dir: PathBuf) {
    if std::env::var("LARP_BENCH").is_ok_and(|v| v.trim() == "1") {
        if let Ok(mut held) = OUT_DIR.lock() {
            *held = Some(out_dir);
        }
        ENABLED.store(true, Ordering::Release);
        tracing::info!("benchmark: 60s capture armed (LARP_BENCH=1)");
    }
}

/// One frame presented, on the render thread. No-op while disarmed.
pub fn frame() {
    if !ENABLED.load(Ordering::Acquire) {
        return;
    }
    let mut cap = CAPTURE.lock().unwrap_or_else(|e| e.into_inner());
    let now = Instant::now();
    let Some(started) = cap.started else {
        cap.started = Some(now);
        cap.last = Some(now);
        return;
    };
    let Some(last) = cap.last else {
        cap.last = Some(now);
        return;
    };
    cap.samples
        .push((now.duration_since(started).as_secs_f32(), now.duration_since(last).as_secs_f32() * 1000.0));
    cap.last = Some(now);
    if now.duration_since(started) >= DURATION {
        let out_dir = OUT_DIR.lock().unwrap_or_else(|e| e.into_inner()).clone();
        let samples = std::mem::take(&mut cap.samples);
        cap.started = None;
        cap.last = None;
        ENABLED.store(false, Ordering::Release);
        drop(cap);
        finish(out_dir.unwrap_or_else(|| PathBuf::from(".")), &samples);
    }
}

fn finish(out_dir: PathBuf, samples: &[(f32, f32)]) {
    let path = out_dir.join(FILE_NAME);
    match std::fs::write(&path, csv(samples)) {
        Ok(()) => {
            let (avg, p99) = summarize(samples);
            tracing::info!(path = %path.display(), samples = samples.len(), avg_ms = avg, p99_ms = p99, "benchmark: CSV written");
        }
        Err(e) => tracing::warn!(path = %path.display(), error = %e, "benchmark: CSV could not be written"),
    }
}

/// The CSV text for the samples.
pub fn csv(samples: &[(f32, f32)]) -> String {
    let mut out = String::with_capacity(samples.len() * 24 + 32);
    out.push_str("elapsed_s,frame_ms\n");
    for (elapsed, frame_ms) in samples {
        out.push_str(&format!("{elapsed:.6},{frame_ms:.3}\n"));
    }
    out
}

/// Mean and p99 frame time in milliseconds.
pub fn summarize(samples: &[(f32, f32)]) -> (f32, f32) {
    if samples.is_empty() {
        return (0.0, 0.0);
    }
    let avg = samples.iter().map(|&(_, ms)| ms).sum::<f32>() / samples.len() as f32;
    let mut ms: Vec<f32> = samples.iter().map(|&(_, m)| m).collect();
    ms.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    let p99 = ms[(ms.len() - 1) * 99 / 100];
    (avg, p99)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn csv_has_a_header_and_one_row_per_sample() {
        let text = csv(&[(1.0, 16.667), (2.5, 8.333)]);
        let lines: Vec<&str> = text.lines().collect();
        assert_eq!(lines[0], "elapsed_s,frame_ms");
        assert_eq!(lines[1], "1.000000,16.667");
        assert_eq!(lines[2], "2.500000,8.333");
        assert_eq!(lines.len(), 3);
    }

    #[test]
    fn empty_summary_is_zero() {
        assert_eq!(summarize(&[]), (0.0, 0.0));
    }

    #[test]
    fn summary_reports_mean_and_p99() {
        // Ten frames of 10ms and one of 100ms: mean 18.18..., p99 picks 10.
        let mut samples = vec![(0.0, 10.0); 10];
        samples.push((1.0, 100.0));
        let (avg, p99) = summarize(&samples);
        assert!((avg - 18.1818).abs() < 0.01, "{avg}");
        assert_eq!(p99, 10.0);
    }
}
