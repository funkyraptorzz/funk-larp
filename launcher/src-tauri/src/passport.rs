//! The Funk Passport: a shareable card of one machine's hardware, settings and
//! benchmark numbers (`.funk-passport.json` plus a flat SVG/PNG poster), and
//! the diff that lets someone else apply its settings to their own install.
//!
//! Benchmark numbers come from the activity bench kit's `summary.csv`, its
//! `gate-report.json` and any frame-time CSV in a result folder. Nothing is
//! invented: a number the kit does not have stays empty and shows as a dash.

use std::collections::BTreeMap;
use std::fs;
use std::path::Path;
use std::sync::Mutex;
use std::time::UNIX_EPOCH;

use serde::{Deserialize, Serialize};

use crate::config;
use crate::diagnostics;

pub const SCHEMA: &str = "funk-passport/1";
/// Frame times kept on the card (the graph is drawn from these).
const GRAPH_POINTS: usize = 240;
/// A card or INI bigger than this is not a passport.
pub const MAX_BYTES: u64 = 1 << 20;

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Perf {
    /// `series-s` or `series-x`.
    pub profile: String,
    pub scene: String,
    pub run: String,
    pub avg_fps: Option<f64>,
    pub low1_fps: Option<f64>,
    pub p99_ms: Option<f64>,
    pub prep_ms: Option<f64>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Passport {
    pub schema: String,
    pub created: String,
    pub funk_build: String,
    pub launcher: String,
    pub gpu: String,
    pub vram_mb: Option<u64>,
    pub driver: String,
    pub cpu: String,
    pub ram_gb: Option<u64>,
    pub console: String,
    pub preset: String,
    /// Portable settings only: no folders, nothing that names the machine.
    pub settings: BTreeMap<String, String>,
    pub perf: Vec<Perf>,
    pub frametimes_ms: Vec<f32>,
}

/// What the machine and install say about themselves.
#[derive(Debug, Clone, Default)]
pub struct Hardware {
    pub gpu: String,
    pub vram_mb: Option<u64>,
    pub driver: String,
    pub cpu: String,
    pub ram_gb: Option<u64>,
}

// ---------------------------------------------------------------------------
// Reading benchmark results
// ---------------------------------------------------------------------------

fn number(text: &str) -> Option<f64> {
    text.trim().parse::<f64>().ok().filter(|v| v.is_finite())
}

/// The first `p99` number anywhere in a `gate-report.json`.
pub fn gate_p99(text: &str) -> Option<f64> {
    fn walk(v: &serde_json::Value) -> Option<f64> {
        match v {
            serde_json::Value::Object(map) => map
                .iter()
                .find_map(|(k, v)| {
                    let k = k.to_ascii_lowercase();
                    (k.contains("p99") && !k.contains("fps"))
                        .then(|| v.as_f64())
                        .flatten()
                })
                .or_else(|| map.values().find_map(walk)),
            serde_json::Value::Array(items) => items.iter().find_map(walk),
            _ => None,
        }
    }
    walk(&serde_json::from_str(text.trim_start_matches('\u{FEFF}')).ok()?)
}

/// Frame times in ms from a CSV: the column named for frame time, else the
/// first column of numbers.
pub fn parse_frametimes(text: &str) -> Vec<f32> {
    let mut lines = text.trim_start_matches('\u{FEFF}').lines();
    let Some(first) = lines.next() else {
        return Vec::new();
    };
    let head: Vec<String> = first
        .split(',')
        .map(|h| h.trim().trim_matches('"').to_ascii_lowercase())
        .collect();
    let named = head
        .iter()
        .position(|h| h.contains("frametime") || h.contains("frame_time") || h.contains("frame_ms") || h == "ms");
    let header = named.is_some() || head.iter().all(|h| number(h).is_none());
    let column = named.unwrap_or(0);
    let body: Box<dyn Iterator<Item = &str>> = if header {
        Box::new(lines)
    } else {
        Box::new(std::iter::once(first).chain(lines))
    };
    body.filter_map(|l| number(l.split(',').nth(column)?.trim_matches('"')))
        .filter(|v| *v > 0.0 && *v < 10_000.0)
        .map(|v| v as f32)
        .collect()
}

/// At most `GRAPH_POINTS` values, each the worst of its bucket so hitches
/// survive the thinning.
pub fn thin(values: &[f32]) -> Vec<f32> {
    if values.len() <= GRAPH_POINTS {
        return values.to_vec();
    }
    (0..GRAPH_POINTS)
        .map(|i| {
            let a = i * values.len() / GRAPH_POINTS;
            let b = ((i + 1) * values.len() / GRAPH_POINTS).max(a + 1);
            values[a..b].iter().copied().fold(0.0, f32::max)
        })
        .collect()
}

/// The 99th percentile of frame times, in ms.
pub fn percentile_99(values: &[f32]) -> Option<f64> {
    if values.is_empty() {
        return None;
    }
    let mut sorted = values.to_vec();
    sorted.sort_by(|a, b| a.total_cmp(b));
    let at = ((sorted.len() as f64) * 0.99).ceil() as usize;
    Some(f64::from(sorted[at.clamp(1, sorted.len()) - 1]))
}

fn profile_of(text: &str) -> Option<&'static str> {
    let t: String = text
        .to_ascii_lowercase()
        .chars()
        .filter(char::is_ascii_alphanumeric)
        .collect();
    if t.contains("seriess") {
        Some("series-s")
    } else if t.contains("seriesx") {
        Some("series-x")
    } else {
        None
    }
}

/// A result folder's numbers, newest first across the kit.
struct KitRun {
    modified: u64,
    perf: Perf,
    frames: Vec<f32>,
    classified: Option<&'static str>,
}

fn kit_results(kit: &Path) -> Vec<KitRun> {
    let mut out = Vec::new();
    for results in [kit.join("profile").join("results"), kit.join("results")] {
        for item in fs::read_dir(results).into_iter().flatten().flatten() {
            let dir = item.path();
            let Ok(csv) = fs::read_to_string(dir.join("summary.csv")) else {
                continue;
            };
            let modified = fs::metadata(dir.join("summary.csv"))
                .and_then(|m| m.modified())
                .ok()
                .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
                .map_or(0, |d| d.as_millis() as u64);
            let name = item.file_name().to_string_lossy().into_owned();
            let gate = fs::read_to_string(dir.join("gate-report.json"))
                .ok()
                .and_then(|t| gate_p99(&t));
            let frames = fs::read_dir(&dir)
                .into_iter()
                .flatten()
                .flatten()
                .filter(|e| {
                    let n = e.file_name().to_string_lossy().to_ascii_lowercase();
                    n.ends_with(".csv") && n.contains("frame") && n != "summary.csv"
                })
                .find_map(|e| {
                    let v = parse_frametimes(&fs::read_to_string(e.path()).ok()?);
                    (!v.is_empty()).then_some(v)
                })
                .unwrap_or_default();
            for run in diagnostics::parse_summary(&csv, &name, modified) {
                if run.crashed {
                    continue;
                }
                out.push(KitRun {
                    modified,
                    classified: profile_of(&name).or_else(|| profile_of(&run.scene)),
                    perf: Perf {
                        profile: String::new(),
                        scene: run.scene,
                        run: name.clone(),
                        avg_fps: number(&run.avg_fps),
                        low1_fps: number(&run.low1_fps),
                        p99_ms: gate.or_else(|| percentile_99(&frames)),
                        prep_ms: number(&run.prep_ms),
                    },
                    frames: frames.clone(),
                });
            }
        }
    }
    out.sort_by_key(|a| std::cmp::Reverse(a.modified));
    out
}

/// The newest run for each console profile, and the frame times of the one
/// for `console`. A run the kit does not label counts for the active profile.
pub fn perf_from_kit(kit: &Path, console: &str) -> (Vec<Perf>, Vec<f32>) {
    let results = kit_results(kit);
    let mut perf = Vec::new();
    let mut frames = Vec::new();
    for profile in ["series-s", "series-x"] {
        let hit = results
            .iter()
            .find(|r| r.classified == Some(profile))
            .or_else(|| {
                results
                    .iter()
                    .find(|r| r.classified.is_none() && profile == console)
            });
        if let Some(r) = hit {
            let mut p = r.perf.clone();
            p.profile = profile.to_owned();
            if profile == console || frames.is_empty() {
                frames = thin(&r.frames);
            }
            perf.push(p);
        }
    }
    (perf, frames)
}

// ---------------------------------------------------------------------------
// Building, reading and drawing the card
// ---------------------------------------------------------------------------

/// Settings that name a machine rather than a choice, or that are folders.
fn portable(key: &str) -> bool {
    config::field(key).is_some_and(|f| !f.free)
}

/// Which install and moment a card is for.
pub struct Meta<'a> {
    pub build: &'a str,
    pub console: &'a str,
    pub preset: &'a str,
    pub created: String,
}

pub fn build(
    hw: &Hardware,
    meta: Meta<'_>,
    values: &BTreeMap<String, String>,
    perf: Vec<Perf>,
    frametimes_ms: Vec<f32>,
) -> Passport {
    let Meta { build, console, preset, created } = meta;
    Passport {
        schema: SCHEMA.to_owned(),
        created,
        funk_build: build.to_owned(),
        launcher: env!("CARGO_PKG_VERSION").to_owned(),
        gpu: hw.gpu.clone(),
        vram_mb: hw.vram_mb,
        driver: hw.driver.clone(),
        cpu: hw.cpu.clone(),
        ram_gb: hw.ram_gb,
        console: console.to_owned(),
        preset: preset.to_owned(),
        settings: values
            .iter()
            .filter(|(k, _)| portable(k))
            .map(|(k, v)| (k.clone(), v.clone()))
            .collect(),
        perf,
        frametimes_ms,
    }
}

pub fn parse(text: &str) -> Result<Passport, String> {
    let p: Passport = serde_json::from_str(text.trim_start_matches('\u{FEFF}'))
        .map_err(|_| "That is not a Funk Passport file".to_owned())?;
    if p.schema != SCHEMA {
        return Err("That is not a Funk Passport file, or it is from a newer launcher".into());
    }
    Ok(p)
}

fn xml(text: &str) -> String {
    text.chars()
        .filter(|c| !c.is_control())
        .map(|c| match c {
            '&' => "&amp;".to_owned(),
            '<' => "&lt;".to_owned(),
            '>' => "&gt;".to_owned(),
            '"' => "&quot;".to_owned(),
            c => c.to_string(),
        })
        .collect()
}

fn dash(v: Option<f64>, digits: usize, unit: &str) -> String {
    v.map_or_else(|| "\u{2014}".to_owned(), |v| format!("{v:.digits$}{unit}"))
}

fn title_case(v: &str) -> String {
    v.replace('-', " ")
        .split(' ')
        .map(|w| {
            let mut c = w.chars();
            c.next()
                .map_or_else(String::new, |f| f.to_uppercase().chain(c).collect())
        })
        .collect::<Vec<_>>()
        .join(" ")
}

const SLATE: &str = "#171b20";
const PANEL: &str = "#20262d";
const LINE: &str = "#2f3740";
const TEXT: &str = "#e8ecef";
const MUTED: &str = "#8a96a3";
const TEAL: &str = "#14c2a3";

/// A flat 1200 x 800 poster: ribbon, hardware, the two profiles and the
/// frame-time graph. Flat fills only.
pub fn render_svg(p: &Passport) -> String {
    let mut s = String::new();
    s.push_str(&format!(
        "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"1200\" height=\"800\" viewBox=\"0 0 1200 800\" font-family=\"Segoe UI, Arial, sans-serif\">\
<rect width=\"1200\" height=\"800\" fill=\"{SLATE}\"/>\
<path d=\"M60 48H300L288 84H48ZM40 96H230L218 132H28ZM20 144H110L98 180H8Z\" fill=\"{TEAL}\"/>\
<text x=\"340\" y=\"96\" font-size=\"52\" font-weight=\"700\" fill=\"{TEXT}\">FUNK PASSPORT</text>\
<text x=\"342\" y=\"136\" font-size=\"20\" fill=\"{MUTED}\">{} \u{b7} build {} \u{b7} {}</text>",
        xml(&title_case(&p.console)),
        xml(&p.funk_build),
        xml(p.created.get(..10).unwrap_or(&p.created)),
    ));
    // Hardware block.
    s.push_str(&format!("<rect x=\"40\" y=\"210\" width=\"1120\" height=\"170\" fill=\"{PANEL}\"/>"));
    let rows = [
        ("GPU", format!("{}{}", p.gpu, p.vram_mb.map_or(String::new(), |m| format!(" \u{b7} {} GB", m.div_ceil(1024))))),
        ("Driver", p.driver.clone()),
        ("CPU", p.cpu.clone()),
        ("RAM", p.ram_gb.map_or_else(String::new, |g| format!("{g} GB"))),
        ("Preset", title_case(&p.preset)),
    ];
    for (i, (name, value)) in rows.iter().enumerate() {
        let y = 250 + i as i32 * 30;
        let value = if value.is_empty() { "\u{2014}" } else { value };
        s.push_str(&format!(
            "<text x=\"68\" y=\"{y}\" font-size=\"18\" fill=\"{MUTED}\">{name}</text>\
<text x=\"180\" y=\"{y}\" font-size=\"20\" fill=\"{TEXT}\">{}</text>",
            xml(value)
        ));
    }
    // One column of numbers for each console profile.
    for (i, profile) in ["series-s", "series-x"].iter().enumerate() {
        let x = 40 + i as i32 * 566;
        let perf = p.perf.iter().find(|q| q.profile == *profile);
        s.push_str(&format!(
            "<rect x=\"{x}\" y=\"400\" width=\"554\" height=\"170\" fill=\"{PANEL}\"/>\
<rect x=\"{x}\" y=\"400\" width=\"6\" height=\"170\" fill=\"{}\"/>\
<text x=\"{}\" y=\"436\" font-size=\"22\" font-weight=\"700\" fill=\"{TEXT}\">{}</text>",
            if perf.is_some() { TEAL } else { LINE },
            x + 26,
            title_case(profile),
        ));
        let cells = [
            ("AVG FPS", dash(perf.and_then(|q| q.avg_fps), 1, "")),
            ("1% LOW", dash(perf.and_then(|q| q.low1_fps), 1, "")),
            ("P99", dash(perf.and_then(|q| q.p99_ms), 1, " ms")),
            ("PREP", dash(perf.and_then(|q| q.prep_ms), 0, " ms")),
        ];
        for (j, (label, value)) in cells.iter().enumerate() {
            let cx = x + 26 + j as i32 * 132;
            s.push_str(&format!(
                "<text x=\"{cx}\" y=\"490\" font-size=\"15\" fill=\"{MUTED}\">{label}</text>\
<text x=\"{cx}\" y=\"534\" font-size=\"30\" font-weight=\"700\" fill=\"{TEXT}\">{}</text>",
                xml(value)
            ));
        }
        if perf.is_none() {
            s.push_str(&format!(
                "<text x=\"{}\" y=\"560\" font-size=\"14\" fill=\"{MUTED}\">No run recorded</text>",
                x + 26
            ));
        }
    }
    // Frame-time graph.
    s.push_str(&format!(
        "<rect x=\"40\" y=\"590\" width=\"1120\" height=\"170\" fill=\"{PANEL}\"/>\
<text x=\"68\" y=\"620\" font-size=\"15\" fill=\"{MUTED}\">FRAME TIME (ms)</text>"
    ));
    s.push_str(&graph(&p.frametimes_ms, 68.0, 632.0, 1064.0, 108.0));
    s.push_str(&format!(
        "<text x=\"1160\" y=\"784\" text-anchor=\"end\" font-size=\"13\" fill=\"{MUTED}\">Funk Launcher {}</text></svg>",
        xml(&p.launcher)
    ));
    s
}

/// The frame-time polyline inside a box, with a floor line at 0 and the
/// 16.7 ms (60 fps) guide when it fits.
fn graph(values: &[f32], x: f64, y: f64, w: f64, h: f64) -> String {
    if values.len() < 2 {
        return format!(
            "<text x=\"{x}\" y=\"{}\" font-size=\"16\" fill=\"{MUTED}\">No frame-time data in the benchmark results</text>",
            y + h / 2.0
        );
    }
    let top = f64::from(values.iter().copied().fold(0.0, f32::max)).max(20.0) * 1.1;
    let at = |v: f64| y + h - (v / top) * h;
    let mut out = format!(
        "<rect x=\"{x}\" y=\"{y}\" width=\"{w}\" height=\"{h}\" fill=\"none\" stroke=\"{LINE}\"/>\
<line x1=\"{x}\" x2=\"{}\" y1=\"{g:.1}\" y2=\"{g:.1}\" stroke=\"{LINE}\" stroke-dasharray=\"6 6\"/>\
<text x=\"{}\" y=\"{:.1}\" font-size=\"12\" fill=\"{MUTED}\">16.7</text>\
<text x=\"{}\" y=\"{:.1}\" font-size=\"12\" fill=\"{MUTED}\">{:.0}</text>",
        x + w,
        x + w - 34.0,
        at(16.7) - 4.0,
        x + w - 34.0,
        y + 12.0,
        top,
        g = at(16.7),
    );
    let points: Vec<String> = values
        .iter()
        .enumerate()
        .map(|(i, v)| {
            format!(
                "{:.1},{:.1}",
                x + w * i as f64 / (values.len() - 1) as f64,
                at(f64::from(*v))
            )
        })
        .collect();
    out.push_str(&format!(
        "<polyline points=\"{}\" fill=\"none\" stroke=\"{TEAL}\" stroke-width=\"2\" stroke-linejoin=\"round\"/>",
        points.join(" ")
    ));
    out
}

// ---------------------------------------------------------------------------
// Importing: the diff against this install
// ---------------------------------------------------------------------------

/// Settings that grow with video memory or resolution.
const MEMORY_KEYS: &[&str] = &[
    "resolution",
    "texture_detail",
    "stream_budget",
    "kept_mips_mb",
    "alias_share",
    "frame_generation",
    "rt_local_shadows",
    "rt_directional_shadows",
];

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Row {
    pub key: String,
    pub name: String,
    pub theirs: String,
    pub yours: String,
    /// `same`, `differs` or `skipped` (this build or file cannot take it).
    pub state: &'static str,
    /// A memory-heavy setting that the card's GPU had room for and this one may not.
    pub risk: bool,
    pub why: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct Diff {
    pub gpu_theirs: String,
    pub gpu_yours: String,
    pub vram_theirs: Option<u64>,
    pub vram_yours: Option<u64>,
    pub console: String,
    pub preset: String,
    pub perf: Vec<Perf>,
    pub rows: Vec<Row>,
    pub warnings: Vec<String>,
}

/// How a card's settings compare with this install's. `supported` says which
/// `options.ini` keys this build's launch script accepts (empty: unknown).
pub fn diff(
    p: &Passport,
    yours: &BTreeMap<String, String>,
    hw: &Hardware,
    supported: &BTreeMap<String, String>,
) -> Diff {
    let mut warnings = Vec::new();
    let short = hw
        .vram_mb
        .zip(p.vram_mb)
        .is_some_and(|(mine, theirs)| mine + 512 < theirs);
    if let Some((mine, theirs)) = hw.vram_mb.zip(p.vram_mb)
        && short
    {
        warnings.push(format!(
            "This card was made on {} GB of video memory; this PC has {} GB. Rows marked with a warning may need more than you have.",
            theirs.div_ceil(1024),
            mine.div_ceil(1024)
        ));
    }
    if !p.gpu.is_empty() && !hw.gpu.is_empty() && p.gpu != hw.gpu {
        warnings.push(format!("Made on {}; this PC has {}.", p.gpu, hw.gpu));
    }
    let rows = p
        .settings
        .iter()
        .filter_map(|(key, theirs)| {
            let key = key.to_ascii_lowercase();
            let field = config::field(&key)?;
            if field.free {
                return None;
            }
            let theirs = theirs.trim().to_ascii_lowercase();
            let current = yours.get(&key).cloned().unwrap_or_default();
            let (state, why) = if !config::accepts(field, &theirs) {
                ("skipped", "This launcher does not accept that value.")
            } else if field.file == config::FileKind::Options
                && !supported.is_empty()
                && !supported.contains_key(&key)
            {
                ("skipped", "This build's launch script does not have this option.")
            } else if theirs == current.to_ascii_lowercase() {
                ("same", "")
            } else {
                ("differs", "")
            };
            Some(Row {
                name: field.name.to_owned(),
                risk: state == "differs" && short && MEMORY_KEYS.contains(&key.as_str()),
                key,
                theirs,
                yours: current,
                state,
                why: why.to_owned(),
            })
        })
        .collect();
    Diff {
        gpu_theirs: p.gpu.clone(),
        gpu_yours: hw.gpu.clone(),
        vram_theirs: p.vram_mb,
        vram_yours: hw.vram_mb,
        console: p.console.clone(),
        preset: p.preset.clone(),
        perf: p.perf.clone(),
        rows,
        warnings,
    }
}

/// What applying would change, optionally leaving out the memory-heavy rows.
pub fn changes(diff: &Diff, skip_risky: bool) -> Vec<(String, String)> {
    diff.rows
        .iter()
        .filter(|r| r.state == "differs" && !(skip_risky && r.risk))
        .map(|r| (r.key.clone(), r.theirs.clone()))
        .collect()
}

/// The card waiting for the user's decision. Held here so the page applies
/// what was shown and cannot name anything else.
static PENDING: Mutex<Option<(Passport, Diff)>> = Mutex::new(None);

pub fn hold(p: Passport, d: Diff) {
    if let Ok(mut slot) = PENDING.lock() {
        *slot = Some((p, d));
    }
}

pub fn held() -> Option<(Passport, Diff)> {
    PENDING.lock().ok().and_then(|s| s.clone())
}

pub fn release() {
    if let Ok(mut slot) = PENDING.lock() {
        *slot = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::TempDir;

    fn values(pairs: &[(&str, &str)]) -> BTreeMap<String, String> {
        pairs.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect()
    }

    fn card() -> Passport {
        build(
            &Hardware {
                gpu: "RTX 5090".into(),
                vram_mb: Some(32768),
                driver: "581.15".into(),
                cpu: "Ryzen 9".into(),
                ram_gb: Some(64),
            },
            Meta { build: "funk-1.6.0", console: "series-x", preset: "balanced", created: "2026-12-14T10:00:00".into() },
            &values(&[("resolution", "3840x2160"), ("texture_detail", "full"), ("data_dir", r"C:\Users\me\data")]),
            vec![Perf { profile: "series-x".into(), avg_fps: Some(88.4), ..Perf::default() }],
            vec![16.0, 17.0, 40.0],
        )
    }

    #[test]
    fn a_card_keeps_choices_but_never_folders() {
        let c = card();
        assert!(c.settings.contains_key("resolution"));
        assert!(!c.settings.contains_key("data_dir"));
        assert_eq!(parse(&serde_json::to_string(&c).unwrap()).unwrap(), c);
    }

    #[test]
    fn other_json_is_not_a_passport() {
        assert!(parse("{}").is_err());
        assert!(parse("not json").is_err());
        assert!(parse(r#"{"schema":"funk-passport/9"}"#).is_err());
    }

    #[test]
    fn frametimes_follow_the_named_column_or_the_first() {
        assert_eq!(parse_frametimes("frame,frametime_ms\n1,16.5\n2,33\n"), [16.5, 33.0]);
        assert_eq!(parse_frametimes("16.5\n17\nx\n"), [16.5, 17.0]);
        assert!(parse_frametimes("").is_empty());
    }

    #[test]
    fn thinning_keeps_the_worst_frame() {
        let mut v = vec![16.0f32; 5000];
        v[2777] = 90.0;
        let t = thin(&v);
        assert_eq!(t.len(), GRAPH_POINTS);
        assert!(t.contains(&90.0));
    }

    #[test]
    fn p99_is_the_nearest_rank() {
        let v: Vec<f32> = (1..=100).map(|n| n as f32).collect();
        assert_eq!(percentile_99(&v), Some(99.0));
        assert_eq!(percentile_99(&[]), None);
    }

    #[test]
    fn the_gate_report_p99_is_found_at_any_depth() {
        assert_eq!(gate_p99(r#"{"metrics":{"frame":{"p99_ms":21.5}}}"#), Some(21.5));
        assert_eq!(gate_p99(r#"{"p99_fps":3}"#), None);
        assert_eq!(gate_p99("nope"), None);
    }

    #[test]
    fn the_poster_is_flat_escaped_svg() {
        let mut c = card();
        c.gpu = "A <b>&\"GPU".into();
        let svg = render_svg(&c);
        assert!(svg.starts_with("<svg") && svg.ends_with("</svg>"));
        assert!(svg.contains("A &lt;b&gt;&amp;&quot;GPU"));
        assert!(!svg.contains("<b>"));
        assert!(!svg.contains("gradient") && !svg.contains("filter") && !svg.contains("opacity"));
        assert!(svg.contains("<polyline"));
        assert!(svg.contains("88.4"));
        // Series S has no run: dashes, not numbers.
        assert!(svg.contains("No run recorded"));
    }

    #[test]
    fn the_diff_marks_memory_risk_only_on_a_smaller_gpu() {
        let c = card();
        let yours = values(&[("resolution", "1920x1080"), ("texture_detail", "full")]);
        let small = Hardware { gpu: "RTX 3060".into(), vram_mb: Some(8192), ..Hardware::default() };
        let d = diff(&c, &yours, &small, &BTreeMap::new());
        let res = d.rows.iter().find(|r| r.key == "resolution").unwrap();
        assert_eq!((res.state, res.risk), ("differs", true));
        let tex = d.rows.iter().find(|r| r.key == "texture_detail").unwrap();
        assert_eq!((tex.state, tex.risk), ("same", false));
        assert!(d.warnings.iter().any(|w| w.contains("32 GB") && w.contains("8 GB")));
        assert_eq!(changes(&d, false), [("resolution".to_owned(), "3840x2160".to_owned())]);
        assert!(changes(&d, true).is_empty());

        let big = Hardware { gpu: "RTX 5090".into(), vram_mb: Some(32768), ..Hardware::default() };
        let d = diff(&c, &yours, &big, &BTreeMap::new());
        assert!(d.rows.iter().all(|r| !r.risk));
        assert!(d.warnings.is_empty());
    }

    #[test]
    fn unknown_keys_and_values_are_skipped_not_applied() {
        let mut c = card();
        c.settings.insert("resolution".into(), "640x480".into());
        c.settings.insert("not_a_setting".into(), "on".into());
        c.settings.insert("hdr".into(), "on".into());
        let supported = values(&[("resolution", "x")]);
        let d = diff(&c, &BTreeMap::new(), &Hardware::default(), &supported);
        assert!(d.rows.iter().all(|r| r.key != "not_a_setting"));
        assert_eq!(d.rows.iter().find(|r| r.key == "resolution").unwrap().state, "skipped");
        // `hdr` is an options.ini key the stand-in script does not list.
        assert_eq!(d.rows.iter().find(|r| r.key == "hdr").unwrap().state, "skipped");
        assert!(changes(&d, false).iter().all(|(k, _)| k != "hdr" && k != "resolution"));
    }

    #[test]
    fn a_kit_gives_the_newest_run_for_each_profile() {
        let kit = TempDir::new("kit");
        let make = |name: &str, fps: &str, frames: bool, gate: bool| {
            let dir = kit.path().join("results").join(name);
            fs::create_dir_all(&dir).unwrap();
            fs::write(
                dir.join("summary.csv"),
                format!("scene,larp_fps,larp_low1_fps,larp_prep,crashed\nmain,{fps},50.5,1200,false\n"),
            )
            .unwrap();
            if frames {
                fs::write(dir.join("frametimes.csv"), "frametime_ms\n10\n11\n30\n12\n").unwrap();
            }
            if gate {
                fs::write(dir.join("gate-report.json"), r#"{"p99_ms": 28.5}"#).unwrap();
            }
        };
        make("2026-12-01_series-s", "40.0", false, false);
        make("2026-12-02_series-x", "88.4", true, true);
        let (perf, frames) = perf_from_kit(kit.path(), "series-x");
        assert_eq!(perf.len(), 2);
        let s = perf.iter().find(|p| p.profile == "series-s").unwrap();
        let x = perf.iter().find(|p| p.profile == "series-x").unwrap();
        assert_eq!((s.avg_fps, s.p99_ms), (Some(40.0), None));
        assert_eq!((x.avg_fps, x.low1_fps, x.prep_ms), (Some(88.4), Some(50.5), Some(1200.0)));
        // The gate report wins over a computed percentile.
        assert_eq!(x.p99_ms, Some(28.5));
        assert_eq!(frames, [10.0, 11.0, 30.0, 12.0]);
    }

    #[test]
    fn an_unlabelled_run_counts_for_the_active_profile_only() {
        let kit = TempDir::new("kit-plain");
        let dir = kit.path().join("results").join("2026-12-01");
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("summary.csv"), "scene,larp_fps\nmain,60\n").unwrap();
        let (perf, _) = perf_from_kit(kit.path(), "series-s");
        assert_eq!(perf.len(), 1);
        assert_eq!(perf[0].profile, "series-s");
    }
}
