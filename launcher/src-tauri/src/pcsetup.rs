//! PC Setup: what in this Windows machine affects FUNK, each as a check with
//! a plain verdict and, where the launcher can do it, a one-click fix. Checks
//! only read. A fix changes one thing, says what it will do first (the page
//! asks), and asks Windows for administrator rights only when it needs them.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

use serde::Serialize;

use crate::preflight::{self, NVIDIA};
use crate::process;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Status {
    Ok,
    Warn,
    Bad,
    Info,
}

#[derive(Debug, Serialize)]
pub struct Check {
    pub id: &'static str,
    pub title: &'static str,
    pub status: Status,
    pub detail: String,
    /// The label of the button that fixes it, if the launcher can.
    pub fix: Option<&'static str>,
    /// The fix asks for administrator rights (one prompt).
    pub admin: bool,
    /// The fix takes effect after Windows restarts.
    pub reboot: bool,
}

impl Check {
    fn new(id: &'static str, title: &'static str, status: Status, detail: impl Into<String>) -> Check {
        Check {
            id,
            title,
            status,
            detail: detail.into(),
            fix: None,
            admin: false,
            reboot: false,
        }
    }

    fn fix(mut self, label: &'static str, admin: bool, reboot: bool) -> Check {
        if self.status != Status::Ok {
            self.fix = Some(label);
            self.admin = admin;
            self.reboot = reboot;
        }
        self
    }

    /// A toggle: the button always shows, whatever the status (used by checks
    /// that can be switched either way, like Developer Mode).
    fn toggle(mut self, label: &'static str, admin: bool, reboot: bool) -> Check {
        self.fix = Some(label);
        self.admin = admin;
        self.reboot = reboot;
        self
    }
}

const MIN_NVIDIA_DRIVER: (u32, u32) = (572, 16);
const MEMORY_KEY: &str = r"HKLM\SYSTEM\CurrentControlSet\Control\Session Manager\Memory Management";
const GPU_PREFS_KEY: &str = r"HKCU\Software\Microsoft\DirectX\UserGpuPreferences";
const GAMEBAR_KEY: &str = r"HKCU\Software\Microsoft\GameBar";
const SCHED_KEY: &str = r"HKLM\SYSTEM\CurrentControlSet\Control\GraphicsDrivers";
const DEV_MODE_KEY: &str = r"HKLM\SOFTWARE\Microsoft\Windows\CurrentVersion\AppModelUnlock";

// ---------------------------------------------------------------------------
// Reading Windows through the tools every Windows has
// ---------------------------------------------------------------------------

fn run(program: &str, args: &[&str]) -> Option<String> {
    process::capture(Command::new(program).args(args), Duration::from_secs(20)).ok()
}

/// The data of `name` under `key`, as `reg query` prints it.
pub fn reg_value(key: &str, name: &str) -> Option<String> {
    native_reg_value(key, name)
}

#[cfg(windows)]
fn native_reg_value(key: &str, name: &str) -> Option<String> {
    use windows::Win32::System::Registry::*;
    let (root, subkey) = split_registry_key(key)?;
    let subkey: Vec<u16> = subkey.encode_utf16().chain([0]).collect();
    let name: Vec<u16> = name.encode_utf16().chain([0]).collect();
    let mut handle = HKEY::default();
    if unsafe { RegOpenKeyExW(root, windows::core::PCWSTR(subkey.as_ptr()), Some(0), KEY_QUERY_VALUE, &mut handle) }.is_err() { return None; }
    let mut kind = REG_VALUE_TYPE(0);
    let mut size = 0u32;
    let status = unsafe { RegQueryValueExW(handle, windows::core::PCWSTR(name.as_ptr()), None, Some(&mut kind), None, Some(&mut size)) };
    if status.is_err() { unsafe { let _ = RegCloseKey(handle); } return None; }
    let mut bytes = vec![0u8; size as usize];
    let status = unsafe { RegQueryValueExW(handle, windows::core::PCWSTR(name.as_ptr()), None, Some(&mut kind), Some(bytes.as_mut_ptr()), Some(&mut size)) };
    unsafe { let _ = RegCloseKey(handle); }
    if status.is_err() { return None; }
    bytes.truncate(size as usize);
    match kind {
        REG_DWORD if bytes.len() >= 4 => Some(format!("0x{:x}", u32::from_le_bytes(bytes[..4].try_into().ok()?))),
        REG_SZ | REG_EXPAND_SZ | REG_MULTI_SZ => {
            let words: Vec<u16> = bytes.chunks_exact(2).map(|b| u16::from_le_bytes([b[0], b[1]])).collect();
            let text = String::from_utf16_lossy(&words);
            Some(if kind == REG_MULTI_SZ { text.trim_matches('\0').split('\0').collect::<Vec<_>>().join("\\0") } else { text.trim_end_matches('\0').to_owned() })
        }
        _ => None,
    }
}

#[cfg(not(windows))]
fn native_reg_value(_key: &str, _name: &str) -> Option<String> { None }

#[cfg(windows)]
fn split_registry_key(key: &str) -> Option<(windows::Win32::System::Registry::HKEY, &str)> {
    use windows::Win32::System::Registry::*;
    let (root, rest) = key.split_once('\\')?;
    let root = match root.to_ascii_uppercase().as_str() { "HKCU" | "HKEY_CURRENT_USER" => HKEY_CURRENT_USER, "HKLM" | "HKEY_LOCAL_MACHINE" => HKEY_LOCAL_MACHINE, _ => return None };
    Some((root, rest))
}

#[cfg(windows)]
fn native_reg_set(key: &str, name: &str, kind: u32, data: &[u8]) -> bool {
    use windows::Win32::System::Registry::*;
    let Some((root, subkey)) = split_registry_key(key) else { return false; };
    let subkey: Vec<u16> = subkey.encode_utf16().chain([0]).collect();
    let name: Vec<u16> = name.encode_utf16().chain([0]).collect();
    let mut handle = HKEY::default();
    let mut disposition = REG_CREATE_KEY_DISPOSITION(0);
    if unsafe { RegCreateKeyExW(root, windows::core::PCWSTR(subkey.as_ptr()), Some(0), None, REG_OPTION_NON_VOLATILE, KEY_SET_VALUE, None, &mut handle, Some(&mut disposition)) }.is_err() { return false; }
    let status = unsafe { RegSetValueExW(handle, windows::core::PCWSTR(name.as_ptr()), Some(0), REG_VALUE_TYPE(kind), Some(data)) };
    unsafe { let _ = RegCloseKey(handle); }
    status.is_ok()
}

#[cfg(not(windows))]
fn native_reg_set(_key: &str, _name: &str, _kind: u32, _data: &[u8]) -> bool { false }

fn set_reg_dword(key: &str, name: &str, value: u32) -> bool {
    native_reg_set(key, name, 4, &value.to_le_bytes())
}

fn set_reg_string(key: &str, name: &str, value: &str) -> bool {
    let data: Vec<u8> = value.encode_utf16().chain([0]).flat_map(u16::to_le_bytes).collect();
    native_reg_set(key, name, 1, &data)
}

fn parse_reg_value(text: &str, name: &str) -> Option<String> {
    text.lines().find_map(|line| {
        let rest = line.trim().strip_prefix(name)?;
        if !rest.starts_with(char::is_whitespace) {
            return None;
        }
        let rest = rest.trim_start();
        let (kind, data) = rest.split_once(char::is_whitespace).unwrap_or((rest, ""));
        kind.starts_with("REG_").then(|| data.trim().to_owned())
    })
}

fn reg_dword(key: &str, name: &str) -> Option<u32> {
    let data = reg_value(key, name)?;
    let data = data.trim();
    match data.strip_prefix("0x") {
        Some(hex) => u32::from_str_radix(hex, 16).ok(),
        None => data.parse().ok(),
    }
}

/// Lower-case image names of the running programs.
fn processes() -> Vec<String> {
    process::running_processes()
        .into_iter()
        .map(|(_, name)| name.to_ascii_lowercase())
        .collect()
}

/// Runs `script` in an elevated PowerShell (one prompt) and waits. A declined
/// prompt ends with 1223 rather than success.
fn elevated(script: &str) -> Result<(), String> {
    let inner = script.replace('\'', "''");
    let outer = format!(
        "try {{ $p = Start-Process powershell.exe -Verb RunAs -WindowStyle Hidden -Wait -PassThru -ErrorAction Stop -ArgumentList '-NoProfile','-NonInteractive','-Command','{inner}' }} catch {{ exit 1223 }}; if (-not $p) {{ exit 1223 }}; exit $p.ExitCode"
    );
    process::capture(
        Command::new("powershell.exe").args(["-NoProfile", "-NonInteractive", "-WindowStyle", "Hidden", "-Command", &outer]),
        Duration::from_secs(300),
    )
    .map(drop)
    .map_err(|_| "The change was not made (administrator approval was declined or failed).".to_owned())
}

// ---------------------------------------------------------------------------
// Pure parsers and verdicts
// ---------------------------------------------------------------------------

/// The NVIDIA driver number (572.16) from the DXGI version `32.0.15.7216`.
pub fn nvidia_driver(umd: &str) -> Option<(u32, u32)> {
    let parts: Vec<u32> = umd.split('.').filter_map(|p| p.parse().ok()).collect();
    let [_, _, c, d] = parts[..] else {
        return None;
    };
    Some(((c % 10) * 100 + d / 100, d % 100))
}

#[derive(Debug, PartialEq)]
pub enum Pagefile {
    None,
    Managed,
    /// Combined configured maximum of the fixed pagefiles, in MB.
    Custom(u64),
}

fn fixed_pagefile(entry: &str) -> Option<(&str, u64)> {
    let entry = entry.trim_start_matches(r"\??\");
    if entry.starts_with('?') {
        return None;
    }
    let (prefix, maximum) = entry.rsplit_once(char::is_whitespace)?;
    let maximum = maximum.parse::<u64>().ok()?;
    let prefix = prefix.trim_end();
    let (path, initial) = prefix
        .rsplit_once(char::is_whitespace)
        .and_then(|(path, size)| size.parse::<u64>().ok().map(|n| (path.trim_end(), n)))
        .unwrap_or((prefix, 0));
    (initial != 0 || maximum != 0).then_some((path, maximum))
}

/// `PagingFiles` as `reg query` prints a REG_MULTI_SZ: entries joined by `\0`.
pub fn parse_pagefile(data: &str) -> Pagefile {
    let mut limits = std::collections::BTreeMap::new();
    for entry in data.split("\\0").map(str::trim).filter(|e| !e.is_empty()) {
        let Some((path, maximum)) = fixed_pagefile(entry) else {
            return Pagefile::Managed;
        };
        let limit = limits.entry(path.to_ascii_lowercase()).or_insert(0);
        *limit = maximum.max(*limit);
    }
    if limits.is_empty() {
        Pagefile::None
    } else {
        Pagefile::Custom(limits.into_values().fold(0, u64::saturating_add))
    }
}

fn pagefile_check(raw: Option<&str>, ram_gb: f64) -> Check {
    let title = "Windows pagefile";
    let ram_mb = (ram_gb.max(0.0) * 1024.0) as u64;
    let wanted_mb = (36u64 * 1024).saturating_sub(ram_mb).max(16 * 1024);
    match raw.map(parse_pagefile) {
        Some(Pagefile::Managed) => Check::new("pagefile", title, Status::Ok, "System managed: Windows grows it when the game needs more memory."),
        Some(Pagefile::Custom(mb)) if mb >= wanted_mb => Check::new("pagefile", title, Status::Ok, format!("Custom, up to {} GB.", mb / 1024)),
        Some(Pagefile::Custom(mb)) => Check::new(
            "pagefile",
            title,
            Status::Bad,
            format!(
                "Custom and small (up to {} GB, so roughly {} GB of memory in all). The game and the shader compiler can crash with os error 1455 when it runs out.",
                mb / 1024,
                (ram_mb + mb) / 1024
            ),
        )
        .fix("Set to System Managed", true, true),
        Some(Pagefile::None) => Check::new("pagefile", title, Status::Bad, "Turned off. The game needs one: crashes with os error 1455 are likely.")
            .fix("Set to System Managed", true, true),
        None => Check::new("pagefile", title, Status::Info, "Could not be read."),
    }
}

/// The cap in MiB of an NVIDIA disk-cache text such as `Unlimited` or `4096 MiB`.
/// `Some(None)` is unlimited; `None` is a text that says nothing.
pub fn cache_cap(text: &str) -> Option<Option<u64>> {
    let t = text.trim();
    if t.eq_ignore_ascii_case("unlimited") {
        return Some(None);
    }
    let n: String = t.chars().take_while(char::is_ascii_digit).collect();
    let n: u64 = n.parse().ok()?;
    let unit = t[n.to_string().len()..].trim().to_ascii_lowercase();
    Some(Some(match unit.as_str() {
        "gib" | "gb" => n * 1024,
        _ => n,
    }))
}

fn heap_checks(heap: &preflight::ShaderHeap, recommended: Option<u32>) -> Vec<Check> {
    let mut out = Vec::new();
    out.push(match (heap.heap_mb, recommended) {
        (Some(mb), None) => Check::new("nvheap", "NVIDIA shader heap", Status::Ok, format!("{mb} MiB: enough to avoid the 0x887A0005 device reset after loading.")),
        (Some(mb), Some(rec)) => Check::new(
            "nvheap",
            "NVIDIA shader heap",
            Status::Warn,
            format!("{mb} MiB, the driver's default. It commonly causes exit -2005270523 (0x887A0005) after the loading screen. {rec} MiB is recommended for this card."),
        )
        .fix("Raise the shader heap", true, false),
        (None, _) => Check::new("nvheap", "NVIDIA shader heap", Status::Info, "Could not be read."),
    });
    if let Some(limit) = &heap.cache_limit {
        out.push(match cache_cap(limit) {
            Some(None) => Check::new("nvcache", "NVIDIA driver shader cache size", Status::Ok, "Unlimited: compiled shaders are not evicted."),
            Some(Some(mb)) if mb >= 16384 => Check::new("nvcache", "NVIDIA driver shader cache size", Status::Ok, format!("{mb} MiB.")),
            Some(Some(mb)) => Check::new(
                "nvcache",
                "NVIDIA driver shader cache size",
                Status::Warn,
                format!("Capped at {mb} MiB. FUNK's pipelines need more, so the driver throws some away and starts take longer."),
            )
            .fix("Make the cache unlimited", true, false),
            None => Check::new("nvcache", "NVIDIA driver shader cache size", Status::Info, limit.clone()),
        });
    }
    out
}

fn gpu_pref_check(value: Option<&str>) -> Check {
    let title = "GPU used by larp.exe";
    let Some(value) = value else {
        return Check::new("gpupref", title, Status::Warn, "Not set. This PC has more than one GPU, so Windows may run the game on the integrated one (very slow, or crashes).")
            .fix("Use the High performance GPU", false, false);
    };
    if value.split(';').any(|f| f.trim().eq_ignore_ascii_case("GpuPreference=2")) {
        Check::new("gpupref", title, Status::Ok, "Set to High performance.")
    } else {
        Check::new("gpupref", title, Status::Warn, "This PC has more than one GPU and larp.exe is not set to the High performance one.")
            .fix("Use the High performance GPU", false, false)
    }
}

/// `GpuPreference=2;` first, keeping any other graphics setting in the value.
pub fn high_performance_value(current: &str) -> String {
    let mut value = String::from("GpuPreference=2;");
    for field in current.split(';').map(str::trim).filter(|f| !f.is_empty()) {
        if !field.to_ascii_lowercase().starts_with("gpupreference") {
            value.push_str(field);
            value.push(';');
        }
    }
    value
}

fn hags_check(mode: Option<u32>) -> Check {
    let title = "Hardware-accelerated GPU scheduling";
    match mode {
        Some(2) => Check::new("hags", title, Status::Ok, "On (needed for DLSS Frame Generation)."),
        Some(1) => Check::new("hags", title, Status::Warn, "Off: DLSS Frame Generation cannot run without it.").fix("Turn on", true, true),
        _ => Check::new("hags", title, Status::Info, "Could not be checked."),
    }
}

fn game_mode_check(value: Option<u32>) -> Check {
    let title = "Windows Game Mode";
    match value {
        Some(0) => Check::new("gamemode", title, Status::Warn, "Off. Game Mode keeps background work from taking CPU time during play.").fix("Turn on", false, false),
        Some(_) => Check::new("gamemode", title, Status::Ok, "On."),
        // Windows turns it on by default when no value is stored.
        None => Check::new("gamemode", title, Status::Ok, "On (Windows' default)."),
    }
}

/// Developer Mode (`AllowDevelopmentWithoutDevLicense`). An absent or zero
/// value means off, so a value that cannot be read also reads as off.
fn dev_mode_enabled() -> bool {
    reg_dword(DEV_MODE_KEY, "AllowDevelopmentWithoutDevLicense").map_or(false, |v| v != 0)
}

fn dev_mode_check() -> Check {
    let title = "Windows Developer Mode";
    let on = dev_mode_enabled();
    let detail = if on {
        "On: symlinks and unsigned developer apps work without an elevated prompt."
    } else {
        "Off. Turning it on lets mods use symlinks and unsigned developer apps."
    };
    Check::new("devmode", title, Status::Info, detail).toggle(if on { "Turn off" } else { "Turn on" }, true, false)
}

fn cpu_check() -> Check {
    let title = "CPU instructions";
    #[cfg(target_arch = "x86_64")]
    {
        let need: [(&str, bool); 7] = [
            ("AVX2", is_x86_feature_detected!("avx2")),
            ("BMI1", is_x86_feature_detected!("bmi1")),
            ("BMI2", is_x86_feature_detected!("bmi2")),
            ("FMA", is_x86_feature_detected!("fma")),
            ("F16C", is_x86_feature_detected!("f16c")),
            ("LZCNT", is_x86_feature_detected!("lzcnt")),
            ("MOVBE", is_x86_feature_detected!("movbe")),
        ];
        let missing: Vec<&str> = need.iter().filter(|(_, ok)| !ok).map(|(n, _)| *n).collect();
        if missing.is_empty() {
            Check::new("cpu", title, Status::Ok, "Everything the x86-64-v3 build needs is there.")
        } else {
            Check::new("cpu", title, Status::Bad, format!("This CPU lacks {}. The build needs x86-64-v3 (a 2013 or later Intel, or Ryzen).", missing.join(", ")))
        }
    }
    #[cfg(not(target_arch = "x86_64"))]
    {
        Check::new("cpu", title, Status::Info, "Not an x86-64 CPU.")
    }
}

const REMAPPERS: &[(&str, &str)] = &[
    ("ds4windows.exe", "DS4Windows"),
    ("dsx.exe", "DSX"),
    ("rewasd.exe", "reWASD"),
    ("rewasdengine.exe", "reWASD"),
    ("x360ce.exe", "x360ce"),
    ("joytokey.exe", "JoyToKey"),
    ("antimicrox.exe", "AntiMicroX"),
];
const OVERLAYS: &[(&str, &str)] = &[
    ("rtss.exe", "RivaTuner Statistics Server"),
    ("msiafterburner.exe", "MSI Afterburner"),
    ("discord.exe", "Discord (overlay)"),
];

fn running(list: &[(&str, &'static str)], procs: &[String]) -> Vec<&'static str> {
    let mut found: Vec<&'static str> = list
        .iter()
        .filter(|(exe, _)| procs.iter().any(|p| p == exe))
        .map(|(_, n)| *n)
        .collect();
    found.dedup();
    found
}

fn remappers_check(procs: &[String]) -> Check {
    let found = running(REMAPPERS, procs);
    if found.is_empty() {
        Check::new("remappers", "Controller remappers", Status::Ok, "None running. If buttons still feel swapped, turn off Steam Input for FUNK and the pad's own remap app.")
    } else {
        Check::new(
            "remappers",
            "Controller remappers",
            Status::Warn,
            format!("{} running: it can swap triggers and bumpers or send each button twice. Close it while playing.", found.join(", ")),
        )
    }
}

fn overlays_check(procs: &[String]) -> Option<Check> {
    let found = running(OVERLAYS, procs);
    (!found.is_empty()).then(|| {
        Check::new(
            "overlays",
            "Overlays",
            Status::Warn,
            format!("{} running: an overlay can crash Frame Generation or cost frames. Close it if you have problems.", found.join(", ")),
        )
    })
}

/// Whether `dirs` are all covered by the exclusion list `paths`.
pub fn exclusions_cover(paths: &[String], dirs: &[&Path]) -> bool {
    let norm = |p: &str| p.trim().trim_end_matches('\\').to_ascii_lowercase();
    dirs.iter().all(|d| {
        let d = norm(&d.display().to_string());
        paths.iter().map(|p| norm(p)).any(|p| !p.is_empty() && (d == p || d.starts_with(&format!("{p}\\"))))
    })
}

fn defender_check(reply: Option<&str>, dirs: &[PathBuf]) -> Check {
    let title = "Windows Defender exclusion";
    let refs: Vec<&Path> = dirs.iter().map(PathBuf::as_path).collect();
    let fix = |c: Check| c.fix("Add exclusions", true, false);
    let Some(reply) = reply else {
        return fix(Check::new("defender", title, Status::Info, "Could not be checked."));
    };
    let reply = reply.trim();
    if reply.eq_ignore_ascii_case("off") {
        return Check::new("defender", title, Status::Info, "Windows real-time protection is off or another antivirus is in charge. Add the folders to that program's exclusions if starts are slow.");
    }
    if reply.is_empty() || reply.starts_with("N/A") {
        return fix(Check::new(
            "defender",
            title,
            Status::Info,
            "Windows only shows exclusions to an administrator. Scanning every shader file the game writes slows starts; excluding the install and cache folders avoids that.",
        ));
    }
    let paths: Vec<String> = reply.lines().map(str::to_owned).collect();
    if exclusions_cover(&paths, &refs) {
        Check::new("defender", title, Status::Ok, "The install and cache folders are excluded from scanning.")
    } else {
        fix(Check::new("defender", title, Status::Warn, "Real-time scanning covers the install and cache folders. It slows shader and pipeline writes, so starts take longer."))
    }
}

fn memory_check(ram_gb: f64, free_gb: Option<f64>) -> Check {
    let mut notes = Vec::new();
    let mut status = Status::Ok;
    if ram_gb > 0.0 {
        if ram_gb < 15.0 {
            status = Status::Warn;
            notes.push(format!("{ram_gb:.0} GB of RAM: 16 GB or more is needed. Keep the pagefile System Managed and close other programs."));
        } else {
            notes.push(format!("{ram_gb:.0} GB of RAM."));
        }
    }
    if let Some(free) = free_gb {
        if free < 20.0 {
            status = Status::Warn;
            notes.push(format!("Only {free:.0} GB free where the shader cache lives: keep at least 20 GB free."));
        } else {
            notes.push(format!("{free:.0} GB free where the shader cache lives."));
        }
    }
    Check::new("memory", "Memory and disk", status, notes.join(" "))
}

#[cfg(windows)]
fn free_gb(path: &Path) -> Option<f64> {
    use std::os::windows::ffi::OsStrExt;
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetDiskFreeSpaceExW(dir: *const u16, free: *mut u64, total: *mut u64, total_free: *mut u64) -> i32;
    }
    // The nearest folder that exists, so a cache folder not made yet still answers.
    let dir = path.ancestors().find(|p| p.is_dir())?;
    let wide: Vec<u16> = dir.as_os_str().encode_wide().chain([0]).collect();
    let mut free = 0u64;
    // SAFETY: `wide` is NUL-terminated and the three pointers are valid or null.
    let ok = unsafe { GetDiskFreeSpaceExW(wide.as_ptr(), &mut free, std::ptr::null_mut(), std::ptr::null_mut()) };
    (ok != 0).then(|| free as f64 / (1u64 << 30) as f64)
}

#[cfg(not(windows))]
fn free_gb(_path: &Path) -> Option<f64> {
    None
}

/// Files the game checks for at start.
const GAME_FILES: &[&str] = &["appdata0.rpf", r"data\ttdb\graphics\ttdb_graphics.ttpf"];

fn game_files_check(game: Option<&Path>) -> Check {
    use std::io::Read;
    let title = "Game files";
    let Some(game) = game else {
        return Check::new("gamefiles", title, Status::Info, "Choose the game folder first.");
    };
    let mut header = [0u8; 2];
    let exe = game.join(crate::paths::GAME_EXE);
    if std::fs::File::open(&exe).and_then(|mut f| f.read_exact(&mut header)).is_err() || &header != b"MZ" {
        return Check::new("gamefiles", title, Status::Bad, format!("{} could not be read as a program. Check the game folder.", crate::paths::GAME_EXE));
    }
    let missing: Vec<&str> = GAME_FILES.iter().filter(|p| !game.join(p).is_file()).copied().collect();
    if missing.is_empty() {
        Check::new("gamefiles", title, Status::Ok, "The files the game checks for at start are there.")
    } else {
        Check::new("gamefiles", title, Status::Bad, format!("Missing: {}. Copy your game files again.", missing.join(", ")))
    }
}

/// Replacement shaders: a promoted one needs its `.dxil` and all four binding
/// sidecars, or the engine refuses it and translates the original instead.
fn shader_replace_check(dir: &Path) -> Check {
    let title = "Replacement shaders";
    let audit = crate::shaders::audit(dir);
    if !audit.present || audit.shaders == 0 {
        return Check::new("shaders", title, Status::Info, "This build ships no replacement shaders in bin\\shader-replace.");
    }
    if audit.incomplete.is_empty() {
        let promoted = if audit.promoted > 0 {
            format!(", {} with complete binding sidecars (.cbvs, .srvs, .tsrvs, .tuavs)", audit.promoted)
        } else {
            String::new()
        };
        return Check::new("shaders", title, Status::Ok, format!("{} replacement shader{}{promoted}.", audit.shaders, if audit.shaders == 1 { "" } else { "s" }));
    }
    Check::new(
        "shaders",
        title,
        Status::Warn,
        format!(
            "{} incomplete, so the game translates them instead: {}. Repair the installed release under Updates & Cache.",
            audit.incomplete.len(),
            audit.incomplete.join("; ")
        ),
    )
}

// ---------------------------------------------------------------------------
// Running the checks
// ---------------------------------------------------------------------------

pub struct Context<'a> {
    pub root: &'a Path,
    pub cache: &'a Path,
    pub game_dir: Option<PathBuf>,
    pub console: &'a str,
    pub texture: &'a str,
    pub running: bool,
}

pub fn run_checks(cx: &Context) -> Vec<Check> {
    let bin = cx.root.join("bin");
    let gpu = preflight::gpu();
    let vendor = gpu.as_ref().map(|g| g.vendor_id);
    let ram_gb = preflight::ram_bytes().map_or(0.0, |b| b as f64 / (1u64 << 30) as f64);
    let vram_gb = gpu.as_ref().map_or(0.0, |g| g.dedicated_vram_bytes as f64 / (1u64 << 30) as f64);
    let mut checks = Vec::new();
    checks.push(match &gpu {
        Some(g) => Check::new(
            "gpu",
            "Graphics card",
            if g.vendor_id == NVIDIA || g.vendor_id == 0x1002 { Status::Ok } else { Status::Warn },
            format!("{} · {vram_gb:.0} GB of video memory", g.name),
        ),
        None => Check::new("gpu", "Graphics card", Status::Info, "Could not be read."),
    });
    checks.push(cpu_check());
    let missing: Vec<&str> = crate::runtimes::list(Some(&bin))
        .into_iter()
        .filter(|s| s.required && s.state == crate::runtimes::State::Missing)
        .map(|s| s.title)
        .collect();
    checks.push(if missing.is_empty() {
        Check::new("runtimes", "Runtime libraries", Status::Ok, "D3D12Core.dll and SDL3.dll are present.")
    } else {
        Check::new("runtimes", "Runtime libraries", Status::Bad, format!("Missing: {}.", missing.join(", "))).fix("Download them", false, false)
    });
    if let Some(version) = gpu.as_ref().filter(|g| g.vendor_id == NVIDIA).and_then(|g| nvidia_driver(&g.driver)) {
        let detail = format!("Version {}.{:02}.", version.0, version.1);
        checks.push(if version >= MIN_NVIDIA_DRIVER {
            Check::new("driver", "NVIDIA driver", Status::Ok, detail)
        } else {
            Check::new(
                "driver",
                "NVIDIA driver",
                Status::Warn,
                format!("{detail} Older than {}.{:02}: update for DLSS 4, Frame Generation and fewer driver resets.", MIN_NVIDIA_DRIVER.0, MIN_NVIDIA_DRIVER.1),
            )
            .fix("Get the latest driver", false, false)
        });
    }
    if vram_gb > 0.0 && vram_gb < 11.0 {
        let (want, texture) = if vram_gb < 7.0 { ("series-s", "2 levels down") } else { ("series-s", "default") };
        let ok = cx.console == want && (texture == "default" || cx.texture == texture);
        checks.push(if ok {
            Check::new("preset", "Settings for your video memory", Status::Ok, format!("Match the recommendation for {vram_gb:.0} GB."))
        } else {
            Check::new(
                "preset",
                "Settings for your video memory",
                Status::Warn,
                format!("With {vram_gb:.0} GB the 8 GB Limited preset is recommended: Series S, 1080p, no frame generation."),
            )
            .fix("Apply 8 GB Limited", false, false)
        });
    }
    checks.push(pagefile_check(reg_value(MEMORY_KEY, "PagingFiles").as_deref(), ram_gb));
    if vendor == Some(NVIDIA) && !cx.running && bin.join("larp.exe").is_file() {
        let heap = preflight::shader_heap(&bin);
        let g = gpu.as_ref().expect("an NVIDIA vendor came from a GPU");
        checks.extend(heap_checks(&heap, preflight::recommended_heap(g, &heap)));
    }
    if preflight::adapter_count() > 1 {
        let exe = bin.join("larp.exe");
        checks.push(gpu_pref_check(
            reg_value(GPU_PREFS_KEY, &exe.display().to_string()).as_deref(),
        ));
    }
    if vendor == Some(NVIDIA) {
        checks.push(hags_check(reg_dword(SCHED_KEY, "HwSchMode")));
    }
    checks.push(game_mode_check(reg_dword(GAMEBAR_KEY, "AutoGameModeEnabled")));
    checks.push(dev_mode_check());
    checks.push(defender_check(
        defender_exclusions().as_deref(),
        &[cx.root.to_path_buf(), cx.cache.to_path_buf()],
    ));
    checks.push(game_files_check(cx.game_dir.as_deref()));
    checks.push(shader_replace_check(&bin.join("shader-replace")));
    let procs = processes();
    checks.push(remappers_check(&procs));
    checks.extend(overlays_check(&procs));
    checks.push(memory_check(ram_gb, free_gb(cx.cache)));
    checks
}

/// The exclusion paths, one per line; `off` when real-time protection is not
/// Windows', `N/A…` when the reader is not an administrator.
fn defender_exclusions() -> Option<String> {
    let script = "try { $s = Get-MpComputerStatus -ErrorAction Stop; if (-not $s.RealTimeProtectionEnabled) { 'off' } else { (Get-MpPreference -ErrorAction Stop).ExclusionPath -join [Environment]::NewLine } } catch { 'off' }";
    run("powershell.exe", &["-NoProfile", "-NonInteractive", "-Command", script])
}

/// Applies one fix by its check's id. Returns what was done.
pub fn apply(id: &str, cx: &Context) -> Result<String, String> {
    if cx.running {
        return Err("Close the game first".into());
    }
    let bin = cx.root.join("bin");
    let exe = bin.join("larp.exe");
    match id {
        "pagefile" => {
            let drive = std::env::var("SystemDrive").unwrap_or_else(|_| "C:".into());
            elevated(&format!(
                "Set-ItemProperty -Path 'HKLM:\\SYSTEM\\CurrentControlSet\\Control\\Session Manager\\Memory Management' -Name PagingFiles -Type MultiString -Value '{drive}\\pagefile.sys 0 0'"
            ))?;
            Ok("The pagefile is now System Managed. Restart Windows to apply it.".into())
        }
        "hags" => {
            elevated("Set-ItemProperty -Path 'HKLM:\\SYSTEM\\CurrentControlSet\\Control\\GraphicsDrivers' -Name HwSchMode -Type DWord -Value 2")?;
            Ok("Hardware-accelerated GPU scheduling is on. Restart Windows to apply it.".into())
        }
        "gamemode" => {
            set_reg_dword(GAMEBAR_KEY, "AutoGameModeEnabled", 1).then(|| "Game Mode is on.".to_owned()).ok_or_else(|| "Windows refused the change.".to_owned())
        }
        "devmode" => {
            let on = !dev_mode_enabled();
            elevated(&format!(
                "Set-ItemProperty -Path 'HKLM:\\SOFTWARE\\Microsoft\\Windows\\CurrentVersion\\AppModelUnlock' -Name AllowDevelopmentWithoutDevLicense -Type DWord -Value {}",
                if on { 1 } else { 0 }
            ))?;
            Ok(if on { "Developer Mode is on.".into() } else { "Developer Mode is off.".into() })
        }
        "gpupref" => {
            let name = exe.display().to_string();
            let current = reg_value(GPU_PREFS_KEY, &name).unwrap_or_default();
            let value = high_performance_value(&current);
            if !set_reg_string(GPU_PREFS_KEY, &name, &value) { return Err("Windows refused the GPU preference.".into()); }
            Ok("larp.exe now runs on the High performance GPU.".into())
        }
        "nvheap" | "nvcache" => {
            if !exe.is_file() {
                return Err("bin\\larp.exe is missing".into());
            }
            let gpu = preflight::gpu();
            let heap = preflight::shader_heap(&bin);
            let mb = gpu
                .as_ref()
                .and_then(|g| preflight::recommended_heap(g, &heap))
                .or(heap.heap_mb.filter(|m| *m >= 1024))
                .unwrap_or(2048);
            let exe_q = exe.display().to_string().replace('\'', "''");
            let args = if id == "nvheap" {
                format!("nv-profile --mb {mb}")
            } else {
                "nv-profile --dxcache-mb unlimited".to_owned()
            };
            elevated(&format!("& '{exe_q}' {args}; exit $LASTEXITCODE"))?;
            Ok(if id == "nvheap" {
                format!("The NVIDIA shader heap is {mb} MiB.")
            } else {
                "The NVIDIA driver shader cache is unlimited.".to_owned()
            })
        }
        "defender" => {
            let q = |p: &Path| p.display().to_string().replace('\'', "''");
            elevated(&format!(
                "Add-MpPreference -ExclusionPath '{}','{}'",
                q(cx.root),
                q(cx.cache)
            ))?;
            Ok("Windows Defender now skips the install and cache folders.".into())
        }
        other => Err(format!("The launcher has nothing to apply for {other}")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_nvidia_driver_number_comes_from_the_dxgi_version() {
        assert_eq!(nvidia_driver("32.0.15.7216"), Some((572, 16)));
        assert_eq!(nvidia_driver("31.0.15.5186"), Some((551, 86)));
        assert_eq!(nvidia_driver("32.0.101.6881"), Some((168, 81)));
        assert_eq!(nvidia_driver("nonsense"), None);
        assert_eq!(nvidia_driver(""), None);
    }

    #[test]
    fn pagefile_data_is_classified() {
        assert_eq!(parse_pagefile(r"?:\pagefile.sys"), Pagefile::Managed);
        assert_eq!(parse_pagefile(r"C:\pagefile.sys 0 0"), Pagefile::Managed);
        assert_eq!(parse_pagefile(""), Pagefile::None);
        assert_eq!(parse_pagefile(r"C:\pagefile.sys 8192 8192"), Pagefile::Custom(8192));
        assert_eq!(parse_pagefile(r"C:\pagefile.sys 1024 8192\0D:\pagefile.sys 1024 4096"), Pagefile::Custom(12288));
        assert_eq!(parse_pagefile(r"D:\My Files\pagefile.sys 1024 2048"), Pagefile::Custom(2048));
    }

    #[test]
    fn the_pagefile_verdict_names_the_risk() {
        assert_eq!(pagefile_check(Some(r"?:\pagefile.sys"), 16.0).status, Status::Ok);
        let small = pagefile_check(Some(r"C:\pagefile.sys 1024 2048"), 16.0);
        assert_eq!(small.status, Status::Bad);
        assert!(small.fix.is_some() && small.admin && small.reboot);
        assert_eq!(pagefile_check(Some(r"C:\pagefile.sys 40000 40000"), 16.0).status, Status::Ok);
        assert_eq!(pagefile_check(None, 16.0).status, Status::Info);
        assert!(pagefile_check(None, 16.0).fix.is_none());
    }

    #[test]
    fn registry_output_is_parsed() {
        let out = "\r\nHKEY_LOCAL_MACHINE\\X\r\n    HwSchMode    REG_DWORD    0x2\r\n\r\n";
        assert_eq!(parse_reg_value(out, "HwSchMode").as_deref(), Some("0x2"));
        assert_eq!(parse_reg_value(out, "Other"), None);
        assert_eq!(parse_reg_value("    HwSchModeX    REG_DWORD    0x2", "HwSchMode"), None);
    }

    #[test]
    fn heap_and_driver_cache_are_judged_separately() {
        let heap = |mb, cap: &str| preflight::ShaderHeap {
            heap_mb: mb,
            cache_limit: Some(cap.into()),
        };
        let low = heap_checks(&heap(Some(512), "4096 MiB"), Some(2048));
        assert_eq!(low.iter().map(|c| (c.id, c.status)).collect::<Vec<_>>(), [("nvheap", Status::Warn), ("nvcache", Status::Warn)]);
        assert!(low.iter().all(|c| c.fix.is_some() && c.admin));
        let good = heap_checks(&heap(Some(2048), "Unlimited"), None);
        assert!(good.iter().all(|c| c.status == Status::Ok && c.fix.is_none()));
        assert_eq!(heap_checks(&heap(None, "Unlimited"), None)[0].status, Status::Info);
        assert_eq!(cache_cap("Unlimited"), Some(None));
        assert_eq!(cache_cap("4 GiB"), Some(Some(4096)));
        assert_eq!(cache_cap("65536 MiB"), Some(Some(65536)));
        assert_eq!(cache_cap("not set"), None);
    }

    #[test]
    fn a_gpu_preference_value_keeps_other_settings() {
        assert_eq!(high_performance_value(""), "GpuPreference=2;");
        assert_eq!(high_performance_value("GpuPreference=1;"), "GpuPreference=2;");
        assert_eq!(high_performance_value("SwapEffectUpgradeEnable=1;GpuPreference=1;"), "GpuPreference=2;SwapEffectUpgradeEnable=1;");
        assert_eq!(gpu_pref_check(Some("GpuPreference=2;")).status, Status::Ok);
        assert_eq!(gpu_pref_check(Some("GpuPreference=1;")).status, Status::Warn);
        assert!(gpu_pref_check(None).fix.is_some());
    }

    #[test]
    fn hags_and_game_mode_verdicts() {
        assert_eq!(hags_check(Some(2)).status, Status::Ok);
        let off = hags_check(Some(1));
        assert!(off.fix.is_some() && off.admin && off.reboot);
        assert_eq!(hags_check(None).status, Status::Info);
        assert_eq!(game_mode_check(Some(0)).status, Status::Warn);
        assert!(!game_mode_check(Some(0)).admin);
        assert_eq!(game_mode_check(None).status, Status::Ok);
        assert_eq!(game_mode_check(Some(1)).status, Status::Ok);
    }

    #[test]
    fn defender_exclusions_are_matched_by_folder_and_parents() {
        let root = Path::new(r"C:\Games\Funk");
        let cache = Path::new(r"C:\Users\me\AppData\Local\funk-larp\cache");
        let both = vec![r"c:\games\funk\".to_owned(), r"C:\Users\me\AppData\Local\funk-larp".to_owned()];
        assert!(exclusions_cover(&both, &[root, cache]));
        assert!(!exclusions_cover(&[r"C:\Games".to_owned() + "x"], &[root]));
        assert!(exclusions_cover(&[r"C:\Games".to_owned()], &[root]));
        assert!(!exclusions_cover(&[], &[root]));
        let dirs = [root.to_path_buf(), cache.to_path_buf()];
        assert_eq!(defender_check(Some("N/A: Must be an administrator to view exclusions"), &dirs).status, Status::Info);
        assert!(defender_check(Some("N/A: Must be an administrator"), &dirs).fix.is_some());
        assert_eq!(defender_check(Some("off"), &dirs).status, Status::Info);
        assert!(defender_check(Some("off"), &dirs).fix.is_none());
        assert_eq!(defender_check(Some(&both.join("\n")), &dirs).status, Status::Ok);
        assert_eq!(defender_check(Some(r"D:\Other"), &dirs).status, Status::Warn);
        assert_eq!(defender_check(None, &dirs).status, Status::Info);
    }

    #[test]
    fn remappers_and_overlays_are_found_by_process_name() {
        let procs = vec!["ds4windows.exe".to_owned(), "rtss.exe".to_owned(), "explorer.exe".to_owned()];
        assert_eq!(remappers_check(&procs).status, Status::Warn);
        assert_eq!(remappers_check(&["explorer.exe".to_owned()]).status, Status::Ok);
        assert!(overlays_check(&procs).unwrap().detail.contains("RivaTuner"));
        assert!(overlays_check(&["explorer.exe".to_owned()]).is_none());
    }

    #[test]
    fn memory_warns_on_little_ram_or_disk() {
        assert_eq!(memory_check(32.0, Some(200.0)).status, Status::Ok);
        assert_eq!(memory_check(8.0, Some(200.0)).status, Status::Warn);
        assert_eq!(memory_check(32.0, Some(5.0)).status, Status::Warn);
        assert_eq!(memory_check(0.0, None).status, Status::Ok);
    }

    #[test]
    fn incomplete_promoted_shaders_are_reported_without_a_fix_button() {
        let dir = crate::testutil::TempDir::new("pc-shaders");
        let folder = dir.path().join("shader-replace");
        assert_eq!(shader_replace_check(&folder).status, Status::Info);
        std::fs::create_dir_all(&folder).unwrap();
        let stem = folder.join("2dc364df5d3278b8.compute");
        for ext in ["dxil", "cbvs", "srvs", "tsrvs", "tuavs"] {
            std::fs::write(stem.with_extension(ext), b"x").unwrap();
        }
        let ok = shader_replace_check(&folder);
        assert_eq!(ok.status, Status::Ok);
        assert!(ok.detail.starts_with("1 replacement shader, 1 with complete"), "{}", ok.detail);
        std::fs::remove_file(stem.with_extension("srvs")).unwrap();
        let warn = shader_replace_check(&folder);
        assert_eq!(warn.status, Status::Warn);
        assert!(warn.detail.contains("missing .srvs") && warn.fix.is_none(), "{}", warn.detail);
    }

    #[test]
    fn game_files_need_the_exe_and_the_files_it_checks() {
        let dir = crate::testutil::TempDir::new("pc-game");
        assert_eq!(game_files_check(None).status, Status::Info);
        assert_eq!(game_files_check(Some(dir.path())).status, Status::Bad);
        std::fs::write(dir.path().join(crate::paths::GAME_EXE), b"MZ..").unwrap();
        assert!(game_files_check(Some(dir.path())).detail.contains("Missing"));
        std::fs::write(dir.path().join("appdata0.rpf"), b"x").unwrap();
        std::fs::create_dir_all(dir.path().join("data/ttdb/graphics")).unwrap();
        std::fs::write(dir.path().join("data/ttdb/graphics/ttdb_graphics.ttpf"), b"x").unwrap();
        assert_eq!(game_files_check(Some(dir.path())).status, Status::Ok);
    }

    #[test]
    fn a_fix_is_offered_only_for_a_check_that_is_not_ok() {
        assert!(Check::new("x", "t", Status::Ok, "").fix("go", true, true).fix.is_none());
        assert!(Check::new("x", "t", Status::Warn, "").fix("go", true, true).fix.is_some());
    }

    #[test]
    fn a_toggle_shows_whatever_the_status() {
        let on = Check::new("devmode", "t", Status::Ok, "").toggle("Turn off", true, false);
        assert_eq!(on.fix, Some("Turn off"));
        assert!(on.admin && !on.reboot);
        let off = Check::new("devmode", "t", Status::Info, "").toggle("Turn on", true, false);
        assert_eq!(off.fix, Some("Turn on"));
        assert!(off.admin && !off.reboot);
    }

    #[test]
    fn no_fix_runs_while_the_game_is_open_or_for_an_unknown_id() {
        let dir = crate::testutil::TempDir::new("pc-apply");
        let cx = |running| Context {
            root: dir.path(),
            cache: dir.path(),
            game_dir: None,
            console: "series-x",
            texture: "default",
            running,
        };
        assert!(apply("pagefile", &cx(true)).unwrap_err().contains("Close the game"));
        assert!(apply("format-c", &cx(false)).is_err());
    }
}
