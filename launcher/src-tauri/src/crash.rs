//! What a game exit code means in words, what the log says about the run,
//! and how far startup has got while the game is still preparing.

use serde::Serialize;

/// A page action that helps with the problem, by the id the page knows.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Action {
    /// Open PC Setup.
    Setup,
    /// Open the runtime downloads.
    Runtimes,
    /// Apply the 8 GB Limited preset.
    Preset,
    /// Make the Support ZIP.
    Support,
    /// Open the log.
    Log,
}

#[derive(Debug, Clone, Serialize)]
pub struct Diagnosis {
    pub code: i32,
    pub hex: String,
    pub clean: bool,
    pub title: String,
    pub advice: Vec<String>,
    pub actions: Vec<Action>,
    /// Warnings and errors from the end of the log.
    pub log_hints: Vec<String>,
    /// The AMD driver's shader compiler crashed and the engine's guard caught
    /// it (the run may still have ended cleanly).
    pub amd: Option<AmdGuard>,
}

/// What `play-funk.log` says about `amdxc64.dll` crashes the compiler guard
/// caught (`larp_gpu::pipeline::make::lost`): the last pipeline and its
/// shaders, and how many times it happened.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct AmdGuard {
    /// Crashes caught in this log.
    pub faults: u32,
    /// The `pipeline=` key of the last one.
    pub pipeline: String,
    /// Its `shaders=` hashes, as logged.
    pub shaders: String,
    /// `rip_in_amdxc64=` of the last one: where in the driver it crashed.
    pub rip: String,
    /// The AMD driver version, filled in from the adapter.
    pub driver: String,
    /// The run ended because the guard gave up (too many crashes).
    pub gave_up: bool,
}

const GUARD_CAUGHT: &str = "the driver's compiler (amdxc64.dll) crashed making a pipeline";
const GUARD_GAVE_UP: &str = "the driver's compiler (amdxc64.dll) crashed ";

/// A `name=value` field of a tracing line; a value that starts with `[` or
/// `(` runs to its closing bracket, any other to the next space.
fn field_of(line: &str, name: &str) -> Option<String> {
    let at = line.find(&format!(" {name}="))? + name.len() + 2;
    let rest = &line[at..];
    let end = match rest.chars().next()? {
        open @ ('[' | '(' | '{') => {
            let close = match open {
                '[' => ']',
                '(' => ')',
                _ => '}',
            };
            let mut depth = 0usize;
            rest.char_indices()
                .find_map(|(i, c)| {
                    if c == open {
                        depth += 1;
                    } else if c == close {
                        depth -= 1;
                        if depth == 0 {
                            return Some(i + c.len_utf8());
                        }
                    }
                    None
                })
                .unwrap_or(rest.len())
        }
        _ => rest.find(char::is_whitespace).unwrap_or(rest.len()),
    };
    let value: String = rest[..end].trim_matches('"').chars().take(400).collect();
    (!value.is_empty()).then_some(value)
}

/// The compiler-guard crashes in a log, if any.
pub fn amd_guard(log: &str) -> Option<AmdGuard> {
    let mut out = AmdGuard::default();
    for line in log.lines() {
        let line = strip_ansi(line);
        if line.contains(GUARD_CAUGHT) {
            out.faults += 1;
            out.pipeline = field_of(&line, "pipeline").unwrap_or_default();
            out.shaders = field_of(&line, "shaders").unwrap_or_default();
            out.rip = field_of(&line, "rip_in_amdxc64").unwrap_or_default();
        } else if line.contains(GUARD_GAVE_UP) && line.contains(" times in this run") {
            out.gave_up = true;
        }
    }
    (out.faults > 0 || out.gave_up).then_some(out)
}

fn known(code: i32) -> Option<(&'static str, &'static [&'static str], &'static [Action])> {
    use Action::*;
    Some(match code as u32 {
        0x887A0005 => (
            "The graphics card was removed (0x887A0005)",
            &[
                "On NVIDIA this is most often the driver's 512 MiB shader heap. PC Setup can raise it.",
                "With 8 to 12 GB of video memory, try the 8 GB Limited preset and a lower streaming budget.",
                "Update the graphics driver and close overlays such as RTSS or Afterburner.",
            ],
            &[Setup, Preset, Log],
        ),
        0x887A0006 => (
            "The graphics card hung (0x887A0006)",
            &[
                "The GPU stopped answering for too long. Lower the upscaler mode or turn frame generation off.",
                "Check PC Setup for the shader heap and driver version.",
            ],
            &[Setup, Log],
        ),
        0x887A0007 => (
            "The graphics driver reset (0x887A0007)",
            &["Update the graphics driver. If it repeats, lower the resolution or the streaming budget."],
            &[Setup, Log],
        ),
        0x887A0020 => (
            "The graphics driver hit an internal error (0x887A0020)",
            &["Update or reinstall the graphics driver."],
            &[Setup, Log],
        ),
        0xC0000409 => (
            "The game stopped itself (0xC0000409)",
            &[
                "Usually Windows ran out of memory to commit. Keep the pagefile System Managed and close other programs.",
                "On a PC with two GPUs, make sure larp.exe runs on the high performance one.",
            ],
            &[Setup, Support],
        ),
        0xC0000005 => (
            "The game crashed (access violation, 0xC0000005)",
            &[
                "Turn off mods and overlays and start again.",
                "If it repeats, make the Support ZIP and attach it to a bug report.",
            ],
            &[Support, Log],
        ),
        0xC0000374 => (
            "The game crashed (heap corruption, 0xC0000374)",
            &["Turn off mods and overlays. If it repeats, make the Support ZIP and report it."],
            &[Support, Log],
        ),
        0xC0000135 | 0xC0000139 => (
            "A required library is missing (0xC0000135)",
            &["Download the runtime libraries, then start again."],
            &[Runtimes, Setup],
        ),
        0xC000007B => (
            "A library does not match the program (0xC000007B)",
            &["A runtime file is the wrong kind or damaged. Download the runtime libraries again."],
            &[Runtimes],
        ),
        0xC000013A => ("The window was closed while the game ran", &[], &[]),
        0x8007000E | 0xC0000017 => (
            "Out of memory",
            &[
                "Keep the pagefile System Managed and leave 20 GB free on the cache drive.",
                "Close other programs. With 16 GB of RAM turn Memory saver on.",
            ],
            &[Setup],
        ),
        0x000005AF => (
            "Windows ran out of virtual memory (1455)",
            &["Set the pagefile to System Managed in PC Setup, then restart Windows."],
            &[Setup],
        ),
        _ => return None,
    })
}

pub(crate) fn strip_ansi(line: &str) -> String {
    let mut out = String::with_capacity(line.len());
    let mut chars = line.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '\u{1b}' {
            if chars.peek() == Some(&'[') {
                for n in chars.by_ref() {
                    if n.is_ascii_alphabetic() {
                        break;
                    }
                }
            }
            continue;
        }
        out.push(c);
    }
    out
}

/// The warnings, errors and start-up advice near the end of the log, once each.
pub fn log_hints(log: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for line in log.lines().rev().take(1500) {
        let line = strip_ansi(line);
        let t = line.trim();
        let interesting = t.contains(" WARN ") || t.contains(" ERROR ") || t.starts_with("[preflight]") || t.starts_with("[advisor]");
        if !interesting {
            continue;
        }
        // Drop the timestamp and the module path: `… WARN larp::hooks: text`.
        let text = t
            .split_once(": ")
            .filter(|(head, _)| head.contains(" WARN ") || head.contains(" ERROR "))
            .map_or(t, |(_, rest)| rest);
        let text: String = text.chars().take(220).collect();
        if !out.contains(&text) {
            out.push(text);
        }
        if out.len() >= 6 {
            break;
        }
    }
    out.reverse();
    out
}

/// The recovery banner's words for compiler-guard crashes.
fn amd_advice(g: &AmdGuard, warm_bad: usize) -> Vec<String> {
    let mut out = vec![format!(
        "The AMD driver's shader compiler (amdxc64.dll) crashed {} time{} while making pipelines. {}",
        g.faults,
        if g.faults == 1 { "" } else { "s" },
        if g.gave_up {
            "It kept crashing, so the run was ended."
        } else {
            "FUNK's compiler guard caught it: the pipeline was left out and the game went on."
        }
    )];
    if !g.pipeline.is_empty() {
        out.push(format!(
            "Last one: pipeline={}{}{}",
            g.pipeline,
            if g.shaders.is_empty() { String::new() } else { format!(" shaders={}", g.shaders) },
            if g.rip.is_empty() { String::new() } else { format!(" at amdxc64.dll{}", g.rip) },
        ));
    }
    out.push(if warm_bad > 0 {
        format!("warm-bad.txt in the cache lists {warm_bad} pipeline{}: one that crashes again with this build and driver is left out from the next start on. Nothing to delete.", if warm_bad == 1 { "" } else { "s" })
    } else {
        "The pipeline is noted in warm-bad.txt in the cache and is left out from the next start on if it crashes again.".to_owned()
    });
    out.push(format!(
        "Update the AMD Adrenalin driver{}. If it repeats, make the Support ZIP and report the pipeline and shaders above.",
        if g.driver.is_empty() { String::new() } else { format!(" (now {})", g.driver) }
    ));
    out
}

/// `diagnose`, plus the AMD compiler-guard banner when the log has one. A
/// run that ended cleanly after a caught crash is still worth showing.
pub fn diagnose_with(code: i32, log: &str, driver: &str, warm_bad: usize) -> Diagnosis {
    let mut d = diagnose(code, log);
    if let Some(mut g) = amd_guard(log) {
        g.driver = driver.to_owned();
        let banner = amd_advice(&g, warm_bad);
        if d.clean {
            d.clean = false;
            d.title = "Recovered from AMD shader compiler crashes".into();
            d.advice = banner;
            d.actions = vec![Action::Support, Action::Log];
        } else {
            d.advice = banner.into_iter().chain(std::mem::take(&mut d.advice)).collect();
            for a in [Action::Support, Action::Log] {
                if !d.actions.contains(&a) {
                    d.actions.push(a);
                }
            }
        }
        d.amd = Some(g);
    }
    d
}

pub fn diagnose(code: i32, log: &str) -> Diagnosis {
    let hex = format!("0x{:08X}", code as u32);
    let hints = log_hints(log);
    if code == 0 {
        return Diagnosis {
            code,
            hex,
            clean: true,
            title: "The game closed normally".into(),
            advice: Vec::new(),
            actions: Vec::new(),
            log_hints: Vec::new(),
            amd: None,
        };
    }
    let (title, advice, actions) = match known(code) {
        Some((t, a, x)) => (t.to_owned(), a.iter().map(|s| (*s).to_owned()).collect(), x.to_vec()),
        None => (
            format!("The game ended with code {code} ({hex})"),
            vec!["The log usually says why. If it keeps happening, make the Support ZIP and report it.".to_owned()],
            vec![Action::Log, Action::Support],
        ),
    };
    Diagnosis {
        code,
        hex,
        clean: false,
        title,
        advice,
        actions,
        log_hints: hints,
        amd: None,
    }
}

// ---------------------------------------------------------------------------
// Live progress
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct Progress {
    /// `starting`, `device`, `pipelines`, `playing` or `closing`.
    pub stage: &'static str,
    pub message: String,
    pub done: Option<u64>,
    pub total: Option<u64>,
    pub fps: Option<f32>,
}

fn number_after(text: &str, marker: &str) -> Option<u64> {
    let rest = &text[text.find(marker)? + marker.len()..];
    let digits: String = rest.chars().take_while(char::is_ascii_digit).collect();
    digits.parse().ok()
}

/// `a/b` after one of the words the engine prints counts with.
fn counts(line: &str) -> Option<(u64, u64)> {
    let lower = line.to_ascii_lowercase();
    let at = lower
        .find("progress ")
        .map(|i| i + "progress ".len())
        .or_else(|| lower.find("prepared ").map(|i| i + "prepared ".len()))?;
    let rest = &line[at..];
    let a: String = rest.trim_start().chars().take_while(char::is_ascii_digit).collect();
    let after = rest.trim_start().strip_prefix(a.as_str())?.strip_prefix('/')?;
    let b: String = after.chars().take_while(char::is_ascii_digit).collect();
    Some((a.parse().ok()?, b.parse().ok()?))
}

/// What the end of the log says about how far startup is.
pub fn progress_from(log: &str) -> Progress {
    let mut p = Progress {
        stage: "starting",
        message: "Starting".into(),
        ..Progress::default()
    };
    let lines: Vec<String> = log.lines().map(strip_ansi).collect();
    for line in &lines {
        let l = line.as_str();
        if l.contains("D3D12 device made") {
            p.stage = "device";
            p.message = "Graphics device ready".into();
        }
        if l.contains("pipelines:") && (l.contains("hot set") || l.contains("queued") || l.contains("startup preload")) {
            p.stage = "pipelines";
            p.message = "Preparing pipelines".into();
            if let Some(n) = number_after(l, "queued=").or_else(|| number_after(l, "count=")) {
                p.total = Some(n);
            }
        }
        if let Some((done, total)) = counts(l) {
            p.stage = "pipelines";
            p.message = "Preparing shaders and pipelines".into();
            p.done = Some(done);
            p.total = Some(total);
        }
        if let Some(i) = l.find(" fps, ")
            && let Some(fps) = l[..i].rsplit(' ').next().and_then(|n| n.parse::<f32>().ok())
        {
            p.stage = "playing";
            p.message = "In game".into();
            p.fps = Some(fps);
            p.done = None;
            p.total = None;
        }
        if l.contains("constraining then suspending") || l.contains("title: ending") {
            p.stage = "closing";
            p.message = "Closing".into();
            p.fps = None;
        }
    }
    p
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exit_codes_are_explained_in_words() {
        let d = diagnose(-2005270523, "");
        assert_eq!(d.hex, "0x887A0005");
        assert!(d.title.contains("removed") && !d.clean);
        assert!(d.actions.contains(&Action::Setup) && d.actions.contains(&Action::Preset));
        assert!(diagnose(-2005270522, "").title.contains("hung"));
        assert!(diagnose(-1073740791, "").title.contains("0xC0000409"));
        assert!(diagnose(-1073741515, "").actions.contains(&Action::Runtimes));
        let other = diagnose(1234, "");
        assert!(other.title.contains("1234") && other.actions.contains(&Action::Support));
        let ok = diagnose(0, "WARN ignored");
        assert!(ok.clean && ok.log_hints.is_empty());
    }

    #[test]
    fn amd_compiler_guard_crashes_become_a_recovery_banner() {
        let caught = |key: &str| format!(
            "\u{1b}[2m2026-12-16T00:10:00Z\u{1b}[0m \u{1b}[31mERROR\u{1b}[0m larp_gpu::pipeline::make: the driver's compiler (amdxc64.dll) crashed making a pipeline: it is left out and the worker replaced (LARP_COMPILER_GUARD=0: not caught) pipeline={key} shaders=[0x1a2b3c4d5e6f7081, 0x99aabbccddeeff00] rip=0x7ffb12345678 rip_in_amdxc64=+0x2b5678 address=0x0\n"
        );
        let log = format!("{}INFO 55 fps, 18 ms\n{}", caught("8bbcbda6c0ffee00"), caught("feedface12345678"));
        let g = amd_guard(&log).unwrap();
        assert_eq!(g.faults, 2);
        assert_eq!(g.pipeline, "feedface12345678");
        assert_eq!(g.shaders, "[0x1a2b3c4d5e6f7081, 0x99aabbccddeeff00]");
        assert_eq!(g.rip, "+0x2b5678");
        assert!(!g.gave_up);
        assert_eq!(amd_guard("INFO the driver's compiler guard is off"), None);

        // A clean exit after caught crashes still shows the banner.
        let d = diagnose_with(0, &log, "32.0.21025.1024", 3);
        assert!(!d.clean && d.title.contains("AMD"));
        assert_eq!(d.amd.as_ref().unwrap().driver, "32.0.21025.1024");
        let text = d.advice.join("\n");
        assert!(text.contains("2 times") && text.contains("pipeline=feedface12345678"));
        assert!(text.contains("3 pipelines") && text.contains("now 32.0.21025.1024"));
        assert!(d.actions.contains(&Action::Support));

        let gave_up = format!("{log}ERROR the run failed: pipelines: the driver's compiler (amdxc64.dll) crashed 9 times in this run; each pipeline it crashed on is noted\n");
        let d = diagnose_with(-1073740791, &gave_up, "", 0);
        assert!(d.title.contains("0xC0000409") && d.amd.unwrap().gave_up);
        assert!(d.advice[0].contains("run was ended"));
        // No guard lines: nothing added.
        assert!(diagnose_with(0, "INFO fine", "x", 0).clean);
    }

    #[test]
    fn the_log_hints_are_the_last_warnings_without_colours_or_repeats() {
        let log = "\u{1b}[2m2026-12-13T17:31:47Z\u{1b}[0m \u{1b}[33m WARN\u{1b}[0m larp::hooks: audio: no output\n\
                   2026-12-13T17:31:48Z  INFO larp_gpu::host: 55 fps, 17 ms\n\
                   [preflight] NVIDIA shader heap now 512 MiB\n\
                   2026-12-13T17:31:49Z  WARN larp::hooks: audio: no output\n\
                   2026-12-13T17:31:50Z ERROR larp_gpu::device: device removed reason=5\n";
        let hints = log_hints(log);
        assert_eq!(hints, ["[preflight] NVIDIA shader heap now 512 MiB", "audio: no output", "device removed reason=5"]);
        assert!(log_hints("").is_empty());
    }

    #[test]
    fn startup_progress_follows_the_log() {
        let p = progress_from("INFO larp_gpu::host: host device: D3D12 device made\n");
        assert_eq!((p.stage, p.message.as_str()), ("device", "Graphics device ready"));
        let q = progress_from(
            "D3D12 device made\n2026 INFO larp_gpu::pipeline::make: pipelines: those of the title's creations in earlier runs are queued catalog_bytes=1 listed=83541 queued=83541 quad=1\n",
        );
        assert_eq!((q.stage, q.total), ("pipelines", Some(83541)));
        let counted = progress_from("pipelines: x queued=100\n  PROGRESS 40/100\n");
        assert_eq!((counted.done, counted.total), (Some(40), Some(100)));
        let prepared = progress_from("prepared 90/100 shaders (80 cached, 10 newly translated, 5 pipelines, 0 skipped)\n");
        assert_eq!((prepared.done, prepared.total), (Some(90), Some(100)));
        let playing = progress_from(
            "pipelines: queued=5\n2026 INFO larp_gpu::host: 55.9 fps, 17.9 ms/frame (0.1 ms preparing)\n",
        );
        assert_eq!(playing.stage, "playing");
        assert_eq!(playing.fps, Some(55.9));
        assert_eq!(playing.total, None);
        let closing = progress_from("55.9 fps, 17.9 ms/frame\ntitle: constraining then suspending (window closed)\n");
        assert_eq!(closing.stage, "closing");
        assert_eq!(progress_from("").stage, "starting");
    }
}
