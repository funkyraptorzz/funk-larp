//! Read-only hardware and runtime checks, matching `apps/larp/src/advisor.rs`.
//! Nothing here changes the system.

use std::collections::BTreeMap;
use std::path::Path;
use std::process::Command;
use std::time::Duration;

use serde::Serialize;

pub const NVIDIA: u32 = 0x10DE;
const GIB: u64 = 1 << 30;

#[derive(Debug, Clone, Default, Serialize)]
pub struct Gpu {
    pub name: String,
    pub vendor_id: u32,
    pub dedicated_vram_bytes: u64,
    pub driver: String,
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct Display {
    pub width: u32,
    pub height: u32,
    pub refresh_hz: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Dll {
    pub path: &'static str,
    pub feature: &'static str,
    pub required: bool,
    pub present: bool,
}

/// Required runtimes, then optional ones. NVIDIA's mean nothing on another
/// vendor's card, so they are left out there.
pub fn check_dlls(bin: &Path, vendor: Option<u32>) -> Vec<Dll> {
    let nvidia = vendor.is_none_or(|v| v == NVIDIA);
    [
        (
            r"D3D12\D3D12Core.dll",
            "Direct3D 12 Agility SDK",
            true,
            false,
        ),
        ("SDL3.dll", "Controller support", true, false),
        (r"dlss\nvngx_dlss.dll", "DLSS upscaling", false, true),
        (r"dlss\nvngx_dlssd.dll", "Ray reconstruction", false, true),
        (
            r"streamline\sl.interposer.dll",
            "Streamline frame generation",
            false,
            true,
        ),
        (
            r"dlss\nvngx_latewarp.dll",
            "Frame Warp runtime",
            false,
            true,
        ),
        (r"fsr\amd_fidelityfx_loader_dx12.dll", "FSR", false, false),
    ]
    .into_iter()
    .filter(|&(.., nvidia_only)| nvidia || !nvidia_only)
    .map(|(path, feature, required, _)| Dll {
        path,
        feature,
        required,
        present: path
            .split('\\')
            .fold(bin.to_path_buf(), |d, part| d.join(part))
            .is_file(),
    })
    .collect()
}

/// A runtime library a chosen setting needs, so the check never turns green
/// while, say, DLSS is chosen and `nvngx_dlss.dll` is missing.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Need {
    /// The setting and the value that needs it (`upscaler = dlss`).
    pub key: &'static str,
    pub value: &'static str,
    /// Under `bin\`.
    pub path: &'static str,
    pub feature: &'static str,
    /// The `runtimes` package that installs it; empty when it cannot be
    /// downloaded (only imported by hand).
    pub runtime: &'static str,
    pub present: bool,
}

/// `key = value` settings and the library each one needs.
const NEEDS: &[(&str, &str, &str, &str, &str)] = &[
    ("upscaler", "dlss", r"dlss\nvngx_dlss.dll", "DLSS upscaling", "dlss"),
    ("ray_reconstruction", "on", r"dlss\nvngx_dlssd.dll", "DLSS Ray Reconstruction", "dlss-rr"),
    ("frame_warp", "on", r"dlss\nvngx_latewarp.dll", "Reflex 2 Frame Warp", "latewarp"),
    ("neural_rendering", "on", r"dlss\nvngx_dlssnr.dll", "DLSS 5 Neural Rendering", ""),
    ("upscaler", "xess", r"xess\libxess.dll", "XeSS upscaling", "xess"),
    ("upscaler", "fsr", r"fsr\amd_fidelityfx_loader_dx12.dll", "FSR upscaling", "fsr"),
];

fn in_bin(bin: &Path, path: &str) -> bool {
    path.split('\\').fold(bin.to_path_buf(), |d, part| d.join(part)).is_file()
}

/// What the effective settings need from `bin\`: each setting chosen with a
/// value that only works with a runtime library, and whether it is there.
/// `default` needs nothing the launcher can name (the game picks).
pub fn feature_needs(bin: &Path, values: &BTreeMap<String, String>) -> Vec<Need> {
    let is = |key: &str, value: &str| values.get(key).is_some_and(|v| v.eq_ignore_ascii_case(value));
    let mut out: Vec<Need> = NEEDS
        .iter()
        .filter(|(key, value, ..)| is(*key, *value))
        .map(|&(key, value, path, feature, runtime)| Need {
            key,
            value,
            path,
            feature,
            runtime,
            present: in_bin(bin, path),
        })
        .collect();
    // Frame generation through DLSS: Streamline's interposer, or NGX's own library.
    let generating = values
        .get("frame_generation")
        .is_some_and(|v| !matches!(v.as_str(), "off" | "default"));
    if generating && is("frame_generator", "dlss") {
        let (path, runtime) = if is("fg_backend", "ngx") {
            (r"dlss\nvngx_dlssg.dll", "dlss-g")
        } else {
            (r"streamline\sl.interposer.dll", "streamline")
        };
        out.push(Need {
            key: "frame_generator",
            value: "dlss",
            path,
            feature: "DLSS Frame Generation",
            runtime,
            present: in_bin(bin, path),
        });
    }
    out
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct ShaderHeap {
    /// `None`: unknown.
    pub heap_mb: Option<u32>,
    pub cache_limit: Option<String>,
}

/// The `larp.exe` line of `larp.exe nv-profile`.
pub fn parse_nv_profile(out: &str) -> ShaderHeap {
    let Some(line) = out.lines().find(|l| l.contains("shader heap ")) else {
        return ShaderHeap::default();
    };
    let after = |marker: &str| line.split_once(marker).map(|(_, rest)| rest.trim_start());
    let heap_mb = after("shader heap ").and_then(|rest| {
        if rest.starts_with("not set") {
            Some(512)
        } else {
            rest.split_once(" MiB")
                .and_then(|(n, _)| n.parse::<f64>().ok())
                .map(|n| n.round() as u32)
        }
    });
    let global = out
        .lines()
        .find_map(|l| l.split_once("shader disk cache: cap ").map(|(_, v)| v));
    let own = after("dxcache cap ").filter(|v| !v.starts_with("not set"));
    let cache_limit = own.or(global).map(|v| {
        v.split([',', ';', '('])
            .next()
            .unwrap_or(v)
            .trim()
            .to_owned()
    });
    ShaderHeap {
        heap_mb,
        cache_limit,
    }
}

/// Asks the install's own `larp.exe`; unknown if it cannot say.
pub fn shader_heap(bin: &Path) -> ShaderHeap {
    let exe = bin.join("larp.exe");
    if !exe.is_file() {
        return ShaderHeap::default();
    }
    crate::process::capture(
        Command::new(exe).arg("nv-profile").current_dir(bin),
        Duration::from_secs(10),
    )
    .map(|out| parse_nv_profile(&out))
    .unwrap_or_default()
}

/// The recommended heap for this card, when the current one is too small.
pub fn recommended_heap(gpu: &Gpu, heap: &ShaderHeap) -> Option<u32> {
    (gpu.vendor_id == NVIDIA && heap.heap_mb? < 1024).then(|| {
        if (1..11 * GIB).contains(&gpu.dedicated_vram_bytes) {
            1024
        } else {
            2048
        }
    })
}

/// How much video memory a card has, for the advice the launcher gives.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum VramTier {
    /// 4 GiB or less: below what the game needs.
    Unsupported,
    /// 5 to 6 GiB: experimental, Series S at 720p or 900p and 30 FPS.
    Experimental,
    /// 7 to 8 GiB: Series S at 1080p, Quality, no frame generation.
    Limited,
}

/// The card's tier, by its dedicated memory rounded to whole GiB (an "8 GB"
/// card reports a little under 8 GiB); none above 8 GiB or when unknown.
pub fn vram_tier(gpu: &Gpu) -> Option<VramTier> {
    if gpu.dedicated_vram_bytes == 0 {
        return None;
    }
    match (gpu.dedicated_vram_bytes + GIB / 2) / GIB {
        0..=4 => Some(VramTier::Unsupported),
        5..=6 => Some(VramTier::Experimental),
        7..=8 => Some(VramTier::Limited),
        _ => None,
    }
}

pub fn low_vram(gpu: &Gpu) -> bool {
    vram_tier(gpu).is_some()
}

/// The high-performance adapter, as the game would pick.
#[cfg(windows)]
pub fn gpu() -> Option<Gpu> {
    use windows::Win32::Graphics::Dxgi::{
        CreateDXGIFactory1, DXGI_ADAPTER_FLAG_SOFTWARE, DXGI_GPU_PREFERENCE_HIGH_PERFORMANCE,
        IDXGIAdapter1, IDXGIDevice, IDXGIFactory6,
    };
    use windows::core::Interface;
    // SAFETY: plain DXGI enumeration; every object is released on drop.
    unsafe {
        let factory: IDXGIFactory6 = CreateDXGIFactory1().ok()?;
        for i in 0.. {
            let adapter: IDXGIAdapter1 = factory
                .EnumAdapterByGpuPreference(i, DXGI_GPU_PREFERENCE_HIGH_PERFORMANCE)
                .ok()?;
            let desc = adapter.GetDesc1().ok()?;
            if desc.Flags & DXGI_ADAPTER_FLAG_SOFTWARE.0 as u32 != 0 {
                continue;
            }
            let len = desc
                .Description
                .iter()
                .position(|&c| c == 0)
                .unwrap_or(desc.Description.len());
            let driver = adapter
                .CheckInterfaceSupport(&IDXGIDevice::IID)
                .map(|v| {
                    format!(
                        "{}.{}.{}.{}",
                        (v >> 48) & 0xFFFF,
                        (v >> 32) & 0xFFFF,
                        (v >> 16) & 0xFFFF,
                        v & 0xFFFF
                    )
                })
                .unwrap_or_default();
            return Some(Gpu {
                name: String::from_utf16_lossy(&desc.Description[..len]),
                vendor_id: desc.VendorId,
                dedicated_vram_bytes: desc.DedicatedVideoMemory as u64,
                driver,
            });
        }
        None
    }
}

/// How many hardware adapters Windows lists (a laptop with a second GPU has two).
#[cfg(windows)]
pub fn adapter_count() -> usize {
    use windows::Win32::Graphics::Dxgi::{CreateDXGIFactory1, DXGI_ADAPTER_FLAG_SOFTWARE, IDXGIFactory1};
    // SAFETY: plain DXGI enumeration; every object is released on drop.
    unsafe {
        let Ok(factory) = CreateDXGIFactory1::<IDXGIFactory1>() else {
            return 0;
        };
        (0..)
            .map_while(|i| factory.EnumAdapters1(i).ok())
            .filter(|a| {
                a.GetDesc1()
                    .is_ok_and(|d| d.Flags & DXGI_ADAPTER_FLAG_SOFTWARE.0 as u32 == 0)
            })
            .count()
    }
}

#[cfg(windows)]
pub fn ram_bytes() -> Option<u64> {
    use windows::Win32::System::SystemInformation::{
        GetPhysicallyInstalledSystemMemory, GlobalMemoryStatusEx, MEMORYSTATUSEX,
    };
    // SAFETY: both write only into the locals passed to them.
    unsafe {
        let mut kib = 0u64;
        if GetPhysicallyInstalledSystemMemory(&mut kib).is_ok() {
            return Some(kib * 1024);
        }
        let mut status = MEMORYSTATUSEX {
            dwLength: size_of::<MEMORYSTATUSEX>() as u32,
            ..Default::default()
        };
        GlobalMemoryStatusEx(&mut status)
            .ok()
            .map(|()| status.ullTotalPhys)
    }
}

/// The primary display's current mode.
#[cfg(windows)]
pub fn display() -> Option<Display> {
    use windows::Win32::Graphics::Gdi::{DEVMODEW, ENUM_CURRENT_SETTINGS, EnumDisplaySettingsW};
    let mut mode = DEVMODEW {
        dmSize: size_of::<DEVMODEW>() as u16,
        ..Default::default()
    };
    // SAFETY: a null device name means the primary display; `mode` has its size set.
    unsafe { EnumDisplaySettingsW(None, ENUM_CURRENT_SETTINGS, &mut mode).as_bool() }.then_some({
        Display {
            width: mode.dmPelsWidth,
            height: mode.dmPelsHeight,
            refresh_hz: mode.dmDisplayFrequency,
        }
    })
}

#[cfg(not(windows))]
pub fn gpu() -> Option<Gpu> {
    None
}
#[cfg(not(windows))]
pub fn adapter_count() -> usize {
    0
}
#[cfg(not(windows))]
pub fn ram_bytes() -> Option<u64> {
    None
}
#[cfg(not(windows))]
pub fn display() -> Option<Display> {
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::TempDir;
    use std::fs;

    #[test]
    fn dll_checks_report_what_is_missing() {
        let tmp = TempDir::new("dlls");
        let bin = tmp.path();
        let none = check_dlls(bin, Some(NVIDIA));
        assert_eq!(none.len(), 7);
        assert!(none.iter().all(|d| !d.present));
        assert_eq!(none.iter().filter(|d| d.required).count(), 2);

        fs::create_dir_all(bin.join("D3D12")).unwrap();
        fs::write(bin.join("D3D12").join("D3D12Core.dll"), b"x").unwrap();
        fs::write(bin.join("SDL3.dll"), b"x").unwrap();
        let found = check_dlls(bin, Some(NVIDIA));
        assert!(found.iter().filter(|d| d.required).all(|d| d.present));
        assert!(found.iter().filter(|d| !d.required).all(|d| !d.present));
    }

    #[test]
    fn nvidia_runtimes_are_skipped_on_other_vendors() {
        let tmp = TempDir::new("amd");
        let names: Vec<_> = check_dlls(tmp.path(), Some(0x1002))
            .iter()
            .map(|d| d.path)
            .collect();
        assert_eq!(
            names,
            [
                r"D3D12\D3D12Core.dll",
                "SDL3.dll",
                r"fsr\amd_fidelityfx_loader_dx12.dll"
            ]
        );
    }

    #[test]
    fn a_chosen_feature_is_missing_until_its_library_is_there() {
        // RyanB94: DLSS chosen, nvngx_dlss.dll missing, and the check was green.
        let tmp = TempDir::new("needs");
        let bin = tmp.path();
        let values: BTreeMap<String, String> = [
            ("upscaler", "dlss"),
            ("frame_warp", "on"),
            ("ray_reconstruction", "on"),
            ("neural_rendering", "on"),
            ("frame_generation", "2x"),
            ("frame_generator", "dlss"),
            ("fg_backend", "streamline"),
        ]
        .iter()
        .map(|(k, v)| (k.to_string(), v.to_string()))
        .collect();
        let needs = feature_needs(bin, &values);
        let paths: Vec<_> = needs.iter().map(|n| n.path).collect();
        assert_eq!(
            paths,
            [
                r"dlss\nvngx_dlss.dll",
                r"dlss\nvngx_dlssd.dll",
                r"dlss\nvngx_latewarp.dll",
                r"dlss\nvngx_dlssnr.dll",
                r"streamline\sl.interposer.dll"
            ]
        );
        assert!(needs.iter().all(|n| !n.present));
        fs::create_dir_all(bin.join("dlss")).unwrap();
        fs::write(bin.join("dlss").join("nvngx_dlss.dll"), b"x").unwrap();
        let needs = feature_needs(bin, &values);
        assert!(needs[0].present && needs[0].runtime == "dlss");
        assert!(!needs[1].present);
        assert_eq!(needs[3].runtime, "", "nvngx_dlssnr.dll is imported by hand");

        // Default and off need nothing.
        let quiet: BTreeMap<String, String> = [("upscaler", "default"), ("frame_warp", "off"), ("frame_generator", "dlss"), ("frame_generation", "off")]
            .iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect();
        assert!(feature_needs(bin, &quiet).is_empty());
    }

    #[test]
    fn video_memory_is_split_into_tiers() {
        let gpu = |mib: u64| Gpu {
            dedicated_vram_bytes: mib << 20,
            ..Default::default()
        };
        assert_eq!(vram_tier(&gpu(0)), None);
        assert_eq!(vram_tier(&gpu(2048)), Some(VramTier::Unsupported));
        assert_eq!(vram_tier(&gpu(4096 - 100)), Some(VramTier::Unsupported));
        assert_eq!(vram_tier(&gpu(6144 - 150)), Some(VramTier::Experimental));
        assert_eq!(vram_tier(&gpu(5120)), Some(VramTier::Experimental));
        assert_eq!(vram_tier(&gpu(8192 - 200)), Some(VramTier::Limited));
        assert_eq!(vram_tier(&gpu(10240)), None);
        assert_eq!(vram_tier(&gpu(12288)), None);
        assert!(low_vram(&gpu(8000)) && !low_vram(&gpu(16384)));
    }

    #[test]
    fn reads_nv_profile_output() {
        let set = "global NVIDIA shader disk cache: cap Unlimited (0xFFFFFFFF)\nlarp.exe: profile \"x\", matched application \"larp.exe\" (lookup \"C:\\l\\larp.exe\"), shader heap 2048 MiB (0x80000000), dxcache dir not set (driver default), dxcache cap not set (inherits global/driver default)\n";
        assert_eq!(
            parse_nv_profile(set),
            ShaderHeap {
                heap_mb: Some(2048),
                cache_limit: Some("Unlimited".into())
            }
        );
        let unset = "larp.exe: in no profile, shader heap not set (the driver's 512 MiB), dxcache dir not set (driver default); lookup \"x\"";
        assert_eq!(parse_nv_profile(unset).heap_mb, Some(512));
        assert_eq!(
            parse_nv_profile("error: no NVIDIA driver"),
            ShaderHeap::default()
        );
    }

    #[test]
    fn recommends_a_heap_only_for_a_small_nvidia_one() {
        let gpu = |vendor_id, gib: u64| Gpu {
            vendor_id,
            dedicated_vram_bytes: gib * GIB,
            ..Default::default()
        };
        let heap = |mb| ShaderHeap {
            heap_mb: mb,
            cache_limit: None,
        };
        assert_eq!(
            recommended_heap(&gpu(NVIDIA, 16), &heap(Some(512))),
            Some(2048)
        );
        assert_eq!(
            recommended_heap(&gpu(NVIDIA, 8), &heap(Some(512))),
            Some(1024)
        );
        assert_eq!(recommended_heap(&gpu(NVIDIA, 8), &heap(Some(2048))), None);
        assert_eq!(recommended_heap(&gpu(NVIDIA, 8), &heap(None)), None);
        assert_eq!(recommended_heap(&gpu(0x1002, 8), &heap(Some(512))), None);
    }
}
