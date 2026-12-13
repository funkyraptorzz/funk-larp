//! Startup pre-flight check and hardware advisor for `larp run --execute`,
//! run before mods load and the title is mapped.
//!
//! Checks (read-only, no admin required, nothing is changed or aborted):
//! 1. Which GPU DXGI would pick: name, vendor, dedicated video memory.
//! 2. Whether an NVIDIA GPU still has the default 512 MiB shader heap (`0x001ABC0F`),
//!    which can cause `0x887A0005` Device Lost crashes.
//! 3. Advice for GPUs with 8 GiB of dedicated video memory or less.
//! 4. Required and optional runtime DLLs beside `larp.exe`.
//! 5. Whether desktop RAM is running below its SMBIOS rated speed (XMP/EXPO off).
//!
//! `LARP_NO_ADVISOR=1` silences the advice; missing required DLLs are still said.

use std::path::{Path, PathBuf};

use larp_hle::mfg::AdapterInfo;

const NVIDIA: u32 = 0x10DE;
const AMD: u32 = 0x1002;
const INTEL: u32 = 0x8086;
const GIB: u64 = 1 << 30;

/// Where runtimes are looked for and what changes which of them are needed.
struct RuntimeEnv<'a> {
    /// The folder of `larp.exe`.
    bin: &'a Path,
    /// A folder override (`LARP_SDL_PATH` and the like), if set and not empty.
    var: &'a dyn Fn(&str) -> Option<PathBuf>,
    exists: &'a dyn Fn(&Path) -> bool,
    /// The Agility SDK's `D3D12Core.dll` is used (not under Wine, not `LARP_AGILITY=0`).
    agility: bool,
    /// The GPU vendor, if DXGI could say.
    vendor: Option<u32>,
}

#[derive(Debug, Default, PartialEq, Eq)]
struct MissingRuntimes {
    required: Vec<&'static str>,
    optional: Vec<&'static str>,
}

fn missing_runtimes(env: &RuntimeEnv) -> MissingRuntimes {
    let bin = env.bin;
    let has = |dirs: &[Option<PathBuf>], file: &str| {
        dirs.iter().flatten().any(|d| (env.exists)(&d.join(file)))
    };
    let mut missing = MissingRuntimes::default();

    if env.agility && !(env.exists)(&bin.join("D3D12").join("D3D12Core.dll")) {
        missing.required.push(r"D3D12\D3D12Core.dll");
    }
    // As the loader does: the override replaces the executable's folder.
    let sdl = (env.var)("LARP_SDL_PATH").unwrap_or_else(|| bin.to_path_buf());
    if !has(&[Some(sdl)], "SDL3.dll") {
        missing.required.push("SDL3.dll");
    }

    // NVIDIA's runtimes mean nothing on an AMD or Intel card. `dxcompiler.dll`
    // is optional: the translator runs without it, and `setup-runtime.cmd` does
    // not provide it.
    if !matches!(env.vendor, Some(AMD | INTEL)) {
        if !has(&[(env.var)("LARP_DXC_DIR"), Some(bin.to_path_buf())], "dxcompiler.dll") {
            missing.optional.push("dxcompiler.dll");
        }
        let dlss = [(env.var)("LARP_DLSS_PATH"), Some(bin.join("dlss")), Some(bin.to_path_buf())];
        for file in ["nvngx_dlss.dll", "nvngx_dlssd.dll"] {
            if !has(&dlss, file) {
                missing.optional.push(file);
            }
        }
        let streamline = [
            (env.var)("LARP_STREAMLINE_DIR"),
            Some(bin.join("streamline")),
            Some(bin.join("dlss")),
            (env.var)("LARP_DLSS_PATH"),
        ];
        if !has(&streamline, "sl.interposer.dll") {
            missing.optional.push("sl.interposer.dll");
        }
    }
    let fsr = [(env.var)("LARP_FSR_PATH"), Some(bin.join("fsr")), Some(bin.to_path_buf())];
    if !has(&fsr, "amd_fidelityfx_loader_dx12.dll") {
        missing.optional.push("amd_fidelityfx_loader_dx12.dll");
    }
    missing
}

#[derive(Debug, PartialEq, Eq)]
enum HeapAdvice {
    /// Below 1024 MiB; `current_mb` is 512 when the profile sets nothing.
    Low { current_mb: u32, recommended_mb: u32 },
    /// An NVIDIA GPU whose heap could not be read.
    Unknown,
}

/// `heap` is `nvprofile::query_heap_mb`'s answer: `None` unreadable,
/// `Some(None)` the driver's default.
fn heap_advice(adapter: Option<&AdapterInfo>, heap: Option<Option<u32>>, wine: bool) -> Option<HeapAdvice> {
    if wine || adapter.is_some_and(|a| a.vendor_id != NVIDIA) {
        return None;
    }
    let Some(read) = heap else {
        // Without an adapter either, there is no reason to think it is NVIDIA's.
        return adapter.map(|_| HeapAdvice::Unknown);
    };
    let current_mb = read.unwrap_or(512);
    let small_card = adapter.is_some_and(|a| (1..11 * GIB).contains(&a.dedicated_vram_bytes));
    (current_mb < 1024).then_some(HeapAdvice::Low {
        current_mb,
        recommended_mb: if small_card { 1024 } else { 2048 },
    })
}

/// Whether the card reports 8 GiB of dedicated video memory or less (an unknown
/// adapter or size does not count).
fn low_vram(adapter: Option<&AdapterInfo>) -> bool {
    adapter.is_some_and(|a| (1..=8 * GIB).contains(&a.dedicated_vram_bytes))
}

fn describe_adapter(adapter: Option<&AdapterInfo>) -> String {
    let Some(a) = adapter else {
        return "GPU: could not be identified; video memory advice skipped.".to_owned();
    };
    let vendor = match a.vendor_id {
        NVIDIA => "NVIDIA",
        AMD => "AMD",
        INTEL => "Intel",
        _ => "other vendor",
    };
    let vram = match a.dedicated_vram_bytes {
        0 => "dedicated video memory unknown".to_owned(),
        bytes => format!("{:.1} GiB dedicated", bytes as f64 / GIB as f64),
    };
    format!("GPU: {} ({vendor}, {vram})", a.name)
}

/// `exe` is the program's own path, taken before `LARP_HOST_NAME` masks it.
#[cfg(windows)]
pub fn check(heap: Option<Option<u32>>, exe: Option<&Path>) {
    let quiet = std::env::var("LARP_NO_ADVISOR").is_ok_and(|v| v.trim() == "1");
    let adapter = larp_hle::mfg::probe_adapter();
    let adapter = adapter.as_ref();
    let wine = larp_hle::mfg::under_wine();

    let missing = exe.and_then(Path::parent).map(|bin| {
        missing_runtimes(&RuntimeEnv {
            bin,
            var: &|name| std::env::var_os(name).filter(|v| !v.is_empty()).map(PathBuf::from),
            exists: &|path| path.is_file(),
            agility: !wine
                && !std::env::var("LARP_AGILITY").is_ok_and(|v| matches!(v.trim(), "0" | "off" | "system")),
            vendor: adapter.map(|a| a.vendor_id),
        })
    });
    let missing = missing.unwrap_or_default();
    if !missing.required.is_empty() {
        eprintln!("[preflight] MISSING required runtime: {}", missing.required.join(", "));
        eprintln!("[preflight] Fix: run setup-runtime.cmd in the game launcher's folder, then start again.");
    }
    if quiet {
        return;
    }

    eprintln!("[preflight] {}", describe_adapter(adapter));
    if !missing.optional.is_empty() {
        eprintln!(
            "[preflight] Optional runtime not found (the features using it are off): {}",
            missing.optional.join(", ")
        );
    }

    // NVIDIA shader heap check
    match heap_advice(adapter, heap, wine) {
        Some(HeapAdvice::Low { current_mb, recommended_mb }) => {
            eprintln!("{}", larp_core::i18n::text("advisor.nv_heap_warn"));
            eprintln!("{}", larp_core::i18n::text("advisor.nv_heap_fix"));
            eprintln!("[preflight] Shader heap now: {current_mb} MiB; recommended for this card: {recommended_mb} MiB.");
            let name = exe.and_then(Path::file_name).map(|n| n.to_string_lossy());
            if let Some(name) = name.filter(|n| !n.eq_ignore_ascii_case("larp.exe")) {
                eprintln!("[preflight] This program is {name}: add `--exe {name}` to the nv-profile command.");
            }
        }
        Some(HeapAdvice::Unknown) => {
            eprintln!("[preflight] NVIDIA shader heap could not be read; check it with `larp.exe nv-profile`.");
        }
        None => {}
    }

    if low_vram(adapter) {
        eprintln!("[preflight] 8 GiB of video memory or less: 1080p, upscaler Balanced and Frame Generation off");
        eprintln!("[preflight] (or Series S) are recommended. Advice only: your settings are not changed.");
    }

    // SMBIOS Type 17 RAM speed vs rated speed check (XMP/EXPO off detection)
    if let Some((configured, rated)) = check_ram_below_rated() {
        eprintln!("{}", larp_core::i18n::format("advisor.ram_below_rated", &[&configured, &rated]));
    }
}

#[cfg(not(windows))]
pub fn check(_heap: Option<Option<u32>>, _exe: Option<&Path>) {}

/// Reads SMBIOS Type 17 (Memory Device) tables via `GetSystemFirmwareTable('RSMB', 0)`.
/// Returns `Some((configured_mts, rated_mts))` if any populated DIMM is running
/// meaningfully below its rated speed (e.g., 2133 vs 3200 MT/s).
#[cfg(windows)]
fn check_ram_below_rated() -> Option<(u16, u16)> {
    const RSMB: u32 = u32::from_be_bytes(*b"RSMB");
    unsafe extern "system" {
        fn GetSystemFirmwareTable(
            provider: u32,
            id: u32,
            buf: *mut u8,
            size: u32,
        ) -> u32;
    }
    let size = unsafe { GetSystemFirmwareTable(RSMB, 0, std::ptr::null_mut(), 0) };
    if !(16..=4 * 1024 * 1024).contains(&size) {
        return None;
    }
    let mut buf = vec![0u8; size as usize];
    let got = unsafe { GetSystemFirmwareTable(RSMB, 0, buf.as_mut_ptr(), size) };
    if got < 16 || got > size {
        return None;
    }
    // RawSMBIOSData header is 8 bytes; table data starts at offset 8.
    parse_smbios_ram_below_rated(&buf[8..got as usize])
}

/// Parses raw SMBIOS table bytes (after the 8-byte `RawSMBIOSData` header)
/// for Type 17 (Memory Device) entries running meaningfully below their rated
/// speed.
fn parse_smbios_ram_below_rated(data: &[u8]) -> Option<(u16, u16)> {
    let mut i = 0usize;
    let mut worst: Option<(u16, u16)> = None;
    while i + 4 <= data.len() {
        let kind = data[i];
        let len = data[i + 1] as usize;
        if len < 4 || i + len > data.len() {
            break;
        }
        // SMBIOS Type 17: Memory Device
        // Offset 0x0C: Size (u16; 0 = empty slot, 0xFFFF = unknown)
        // Offset 0x15: Speed (rated MT/s, u16)
        // Offset 0x20: Configured Memory Speed (MT/s, u16, SMBIOS 2.7+)
        if kind == 17 && len >= 0x22 {
            let mem_size = u16::from_le_bytes([data[i + 0x0C], data[i + 0x0D]]);
            let rated = u16::from_le_bytes([data[i + 0x15], data[i + 0x16]]);
            let configured = u16::from_le_bytes([data[i + 0x20], data[i + 0x21]]);
            if mem_size != 0
                && mem_size != 0xFFFF
                && (2400..20000).contains(&rated)
                && configured >= 1600
                && configured.saturating_add(200) < rated
            {
                worst = Some(match worst {
                    Some((c, r)) if c <= configured => (c, r),
                    _ => (configured, rated),
                });
            }
        }
        // Advance past formatted area + double-NUL string section.
        let mut j = i + len;
        let mut terminated = false;
        while j + 1 < data.len() {
            if data[j] == 0 && data[j + 1] == 0 {
                j += 2;
                terminated = true;
                break;
            }
            j += 1;
        }
        if !terminated {
            break;
        }
        i = j;
    }
    worst
}

#[cfg(test)]
mod tests {
    use super::*;

    fn card(vendor_id: u32, dedicated_vram_bytes: u64) -> AdapterInfo {
        AdapterInfo { name: "Test GPU".to_owned(), vendor_id, dedicated_vram_bytes }
    }

    fn missing(present: &[&str], vendor: Option<u32>, agility: bool) -> MissingRuntimes {
        let bin = Path::new("bin");
        let present: Vec<PathBuf> = present.iter().map(|p| p.split('/').fold(bin.to_path_buf(), |d, s| d.join(s))).collect();
        missing_runtimes(&RuntimeEnv {
            bin,
            var: &|_| None,
            exists: &|path| present.iter().any(|p| p == path),
            agility,
            vendor,
        })
    }

    const ALL: [&str; 7] = [
        "D3D12/D3D12Core.dll",
        "SDL3.dll",
        "dxcompiler.dll",
        "dlss/nvngx_dlss.dll",
        "dlss/nvngx_dlssd.dll",
        "streamline/sl.interposer.dll",
        "fsr/amd_fidelityfx_loader_dx12.dll",
    ];

    #[test]
    fn advises_at_8_gib_or_less_only() {
        assert!(low_vram(Some(&card(NVIDIA, 8 * GIB))));
        assert!(low_vram(Some(&card(AMD, 6 * GIB))));
        assert!(!low_vram(Some(&card(NVIDIA, 8 * GIB + 1))));
        assert!(!low_vram(Some(&card(NVIDIA, 16 * GIB))));
        assert!(!low_vram(Some(&card(NVIDIA, 0))));
        assert!(!low_vram(None));
    }

    #[test]
    fn warns_on_512_mib_heap_but_not_on_raised_ones() {
        let big = card(NVIDIA, 16 * GIB);
        let low = |current_mb, recommended_mb| Some(HeapAdvice::Low { current_mb, recommended_mb });
        assert_eq!(heap_advice(Some(&big), Some(None), false), low(512, 2048));
        assert_eq!(heap_advice(Some(&big), Some(Some(512)), false), low(512, 2048));
        assert_eq!(heap_advice(Some(&card(NVIDIA, 8 * GIB)), Some(None), false), low(512, 1024));
        assert_eq!(heap_advice(Some(&big), Some(Some(1024)), false), None);
        assert_eq!(heap_advice(Some(&big), Some(Some(2048)), false), None);
    }

    #[test]
    fn unknown_probes_are_not_reported_as_the_default_heap() {
        let nvidia = card(NVIDIA, 12 * GIB);
        assert_eq!(heap_advice(Some(&nvidia), None, false), Some(HeapAdvice::Unknown));
        assert_eq!(heap_advice(None, None, false), None);
        assert_eq!(
            heap_advice(None, Some(None), false),
            Some(HeapAdvice::Low { current_mb: 512, recommended_mb: 2048 })
        );
        // Another vendor's card, or Wine: the NVIDIA profile does not matter.
        assert_eq!(heap_advice(Some(&card(AMD, 8 * GIB)), Some(None), false), None);
        assert_eq!(heap_advice(Some(&nvidia), Some(None), true), None);
        assert!(describe_adapter(None).contains("could not be identified"));
        assert!(describe_adapter(Some(&card(INTEL, 0))).contains("video memory unknown"));
    }

    #[test]
    fn separates_required_from_optional_runtimes() {
        assert_eq!(missing(&ALL, Some(NVIDIA), true), MissingRuntimes::default());
        let none = missing(&[], Some(NVIDIA), true);
        assert_eq!(none.required, [r"D3D12\D3D12Core.dll", "SDL3.dll"]);
        assert_eq!(
            none.optional,
            [
                "dxcompiler.dll",
                "nvngx_dlss.dll",
                "nvngx_dlssd.dll",
                "sl.interposer.dll",
                "amd_fidelityfx_loader_dx12.dll",
            ]
        );
        let required_only = missing(&ALL[..2], Some(NVIDIA), true);
        assert!(required_only.required.is_empty());
        assert_eq!(required_only.optional.len(), 5);
    }

    #[test]
    fn skips_runtimes_the_host_does_not_use() {
        let amd = missing(&[], Some(AMD), true);
        assert_eq!(amd.optional, ["amd_fidelityfx_loader_dx12.dll"]);
        // Wine or `LARP_AGILITY=0`: Windows' own D3D12 runtime.
        assert_eq!(missing(&[], None, false).required, ["SDL3.dll"]);
        assert_eq!(missing(&[], None, true).optional.len(), 5);
    }

    #[test]
    fn sdl_override_replaces_the_executable_folder() {
        let at = |dir: &str| {
            let dll = Path::new(dir).join("SDL3.dll");
            missing_runtimes(&RuntimeEnv {
                bin: Path::new("bin"),
                var: &|name| (name == "LARP_SDL_PATH").then(|| PathBuf::from("sdl")),
                exists: &|path| path == dll,
                agility: false,
                vendor: Some(AMD),
            })
            .required
        };
        assert!(at("sdl").is_empty());
        assert_eq!(at("bin"), ["SDL3.dll"]);
    }

    fn type17(mem_size: u16, rated: u16, configured: u16, strings: &[u8]) -> Vec<u8> {
        let mut t = vec![0u8; 0x28];
        t[0] = 17;
        t[1] = t.len() as u8;
        t[0x0C..0x0E].copy_from_slice(&mem_size.to_le_bytes());
        t[0x15..0x17].copy_from_slice(&rated.to_le_bytes());
        t[0x20..0x22].copy_from_slice(&configured.to_le_bytes());
        if strings.is_empty() {
            t.extend_from_slice(&[0, 0]);
        } else {
            t.extend_from_slice(strings);
            t.push(0);
        }
        t
    }

    #[test]
    fn detects_xmp_off_and_picks_slowest_populated_dimm() {
        let mut table = Vec::new();
        // Type 0 header with a string section before Type 17 entries.
        table.extend_from_slice(&[0, 8, 0, 0, 0, 0, 0, 0]);
        table.extend_from_slice(b"BIOS\0\0");
        // Populated DIMM at rated speed (3200/3200): no warning.
        table.extend_from_slice(&type17(16384, 3200, 3200, b"DIMM_A1\0"));
        assert_eq!(parse_smbios_ram_below_rated(&table), None);

        // Add two underclocked DIMMs: 2666/3600 and 2133/3200 -> reports slowest (2133, 3200).
        table.extend_from_slice(&type17(16384, 3600, 2666, b"DIMM_A2\0"));
        table.extend_from_slice(&type17(16384, 3200, 2133, b"DIMM_B2\0"));
        assert_eq!(parse_smbios_ram_below_rated(&table), Some((2133, 3200)));
    }

    #[test]
    fn ignores_empty_and_unknown_size_slots() {
        let mut table = Vec::new();
        table.extend_from_slice(&type17(0, 3200, 2133, &[]));
        table.extend_from_slice(&type17(0xFFFF, 3200, 2133, &[]));
        assert_eq!(parse_smbios_ram_below_rated(&table), None);
    }

    #[test]
    fn ignores_out_of_range_configured_speeds_without_overflowing() {
        for configured in [u16::MAX - 100, u16::MAX] {
            let table = type17(16384, 3200, configured, &[]);
            assert_eq!(parse_smbios_ram_below_rated(&table), None);
        }
    }

    #[test]
    fn handles_truncated_and_malformed_tables_without_panicking() {
        assert_eq!(parse_smbios_ram_below_rated(&[]), None);
        assert_eq!(parse_smbios_ram_below_rated(&[17, 2, 0, 0]), None);
        assert_eq!(parse_smbios_ram_below_rated(&[17, 0x28, 0, 0, 0, 0]), None);
        // Valid Type 17 header without double-NUL terminator terminates cleanly.
        let mut unterminated = type17(16384, 3200, 2133, &[]);
        unterminated.pop();
        assert_eq!(parse_smbios_ram_below_rated(&unterminated), Some((2133, 3200)));
    }
}
