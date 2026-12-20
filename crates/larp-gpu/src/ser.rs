//! Shader Execution Reordering (SER; the `HitObject` / `ReorderThread`
//! intrinsics of shader model 6.9): whether the host device takes the
//! coherence hints our DXR `RayQuery` passes can emit on Ada/Blackwell, and
//! what shader model to compile their `.dxil` variants as.
//!
//! SER is opt-in (`LARP_SER`) and off until the SM 6.9 `.dxil` variants are
//! actually compiled. A device that reports shader model 6.9 *and* DXR tier
//! 1.1 clears [`SerSupport::enabled`]; every other device — or a driver that
//! answers neither query — falls back to the SM 6.6 variants the layer
//! already ships ([`probe`] never panics and returns the fallback).

use windows::Win32::Graphics::Direct3D12::{
    D3D12_FEATURE_DATA_D3D12_OPTIONS5, D3D12_FEATURE_DATA_SHADER_MODEL,
    D3D12_FEATURE_D3D12_OPTIONS5, D3D12_FEATURE_SHADER_MODEL, D3D12_RAYTRACING_TIER_1_1,
    D3D_SHADER_MODEL_6_6, D3D_SHADER_MODEL_6_9, ID3D12Device,
};
use windows::Win32::Graphics::Dxgi::{
    CreateDXGIFactory2, DXGI_CREATE_FACTORY_FLAGS, IDXGIAdapter1, IDXGIFactory4,
};

/// Shader model 6.9 (`D3D_SHADER_MODEL_6_9`), the first with `HitObject` /
/// `ReorderThread` — what SER needs. Raw value: 105.
const SER_SHADER_MODEL: u32 = D3D_SHADER_MODEL_6_9.0 as u32;

/// Shader model 6.6 (`D3D_SHADER_MODEL_6_6`), what every `.dxil` the layer
/// emits is compiled as today, and the fallback when SER is off or missing.
/// Raw value: 102.
const FALLBACK_SHADER_MODEL: u32 = D3D_SHADER_MODEL_6_6.0 as u32;

/// `D3D12_RAYTRACING_TIER_1_1`: inline ray queries (and so SER) need it.
const SER_RAYTRACING_TIER: u32 = D3D12_RAYTRACING_TIER_1_1.0 as u32;

/// What a device supports for SER, and what to compile the ray-query `.dxil`
/// variants as (`shader_model`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct SerSupport {
    /// SER coherence hints may be emitted on this device.
    pub(crate) enabled: bool,
    /// The shader model the ray-query `.dxil` variants are compiled as:
    /// the device's highest (>= 6.9) when `enabled`, otherwise 6.6.
    pub(crate) shader_model: u32,
    /// The adapter's PCI vendor id (`0x10de` NVIDIA, `0x1002` AMD), 0 where
    /// it could not be asked; informational only.
    pub(crate) vendor_id: u32,
    /// Whether `LARP_SER` asked for SER (its parsed value), for a log line.
    pub(crate) requested: bool,
    /// Why `enabled` is what it is, for a log line.
    pub(crate) reason: &'static str,
}

/// Read `LARP_SER`'s value as a switch: `1`, `on`, `true` or `yes` (any
/// case, trimmed) turn it on; everything else — `0`, `off`, `false`, `no`,
/// an empty or unset value, or any other word — leaves it off. SER is
/// opt-in, so an unknown word does not turn it on (unlike [`larp_core`]'s
/// `switch::on`).
pub(crate) fn parse_ser_env(value: Option<&str>) -> bool {
    matches!(
        value.map(str::trim).map(str::to_ascii_lowercase).as_deref(),
        Some("1" | "on" | "true" | "yes")
    )
}

/// Classify SER support from already-read capabilities, with no device or
/// environment access: `requested` (`LARP_SER` parsed), the device's highest
/// shader model (raw `D3D_SHADER_MODEL` value), the adapter's vendor id, and
/// the ray-tracing tier (raw `D3D12_RAYTRACING_TIER` value). SER is enabled
/// only when all three of `requested`, `highest_sm_raw >= 6.9`, and
/// `raytracing_tier >= 1.1` hold; otherwise the SM 6.6 fallback is returned.
pub(crate) fn classify(
    requested: bool,
    highest_sm_raw: u32,
    vendor_id: u32,
    raytracing_tier: u32,
) -> SerSupport {
    if !requested {
        return SerSupport {
            enabled: false,
            shader_model: FALLBACK_SHADER_MODEL,
            vendor_id,
            requested,
            reason: "shader execution reordering: off (opt-in; LARP_SER=1 turns it on)",
        };
    }
    if highest_sm_raw < SER_SHADER_MODEL {
        return SerSupport {
            enabled: false,
            shader_model: FALLBACK_SHADER_MODEL,
            vendor_id,
            requested,
            reason: "shader execution reordering: the device reports no shader model 6.9 (SER needs SM 6.9); SM 6.6 variants used",
        };
    }
    if raytracing_tier < SER_RAYTRACING_TIER {
        return SerSupport {
            enabled: false,
            shader_model: FALLBACK_SHADER_MODEL,
            vendor_id,
            requested,
            reason: "shader execution reordering: the device reports no DXR tier 1.1; SM 6.6 variants used",
        };
    }
    SerSupport {
        enabled: true,
        shader_model: highest_sm_raw,
        vendor_id,
        requested,
        reason: "shader execution reordering: shader model 6.9 and DXR tier 1.1; coherence hints may be emitted",
    }
}

/// Probe `device` for SER support: read `LARP_SER`, ask for the highest
/// shader model (`D3D12_FEATURE_SHADER_MODEL`) and ray-tracing tier
/// (`D3D12_FEATURE_D3D12_OPTIONS5`), and the adapter's vendor id. Every
/// query is checked and falls back (shader model 6.6, no ray tracing, vendor
/// 0) on a driver or GPU that answers nothing, so this never panics.
pub(crate) fn probe(device: &ID3D12Device) -> SerSupport {
    let requested = parse_ser_env(std::env::var("LARP_SER").ok().as_deref());
    classify(
        requested,
        highest_shader_model(device),
        adapter_vendor(device),
        raytracing_tier(device),
    )
}

/// The device's highest shader model (raw `D3D_SHADER_MODEL` value), 0 when
/// `D3D12_FEATURE_SHADER_MODEL` is refused. Queries 6.9 first (D3D12 treats
/// the input as the maximum requested model) and falls back to 6.6 on refusal.
fn highest_shader_model(device: &ID3D12Device) -> u32 {
    for candidate in [D3D_SHADER_MODEL_6_9, D3D_SHADER_MODEL_6_6] {
        let mut model = D3D12_FEATURE_DATA_SHADER_MODEL {
            HighestShaderModel: candidate,
        };
        // SAFETY: a plain query into a struct of its size.
        let asked = unsafe {
            device.CheckFeatureSupport(
                D3D12_FEATURE_SHADER_MODEL,
                (&raw mut model).cast(),
                size_of_val(&model) as u32,
            )
        };
        if asked.is_ok() {
            return model.HighestShaderModel.0.max(0) as u32;
        }
    }
    0
}

/// The device's ray-tracing tier (raw `D3D12_RAYTRACING_TIER` value), 0 when
/// `D3D12_FEATURE_D3D12_OPTIONS5` is refused.
fn raytracing_tier(device: &ID3D12Device) -> u32 {
    let mut options = D3D12_FEATURE_DATA_D3D12_OPTIONS5::default();
    // SAFETY: a plain query into a struct of its size.
    let asked = unsafe {
        device.CheckFeatureSupport(
            D3D12_FEATURE_D3D12_OPTIONS5,
            (&raw mut options).cast(),
            size_of_val(&options) as u32,
        )
    };
    if asked.is_ok() {
        options.RaytracingTier.0.max(0) as u32
    } else {
        0
    }
}

/// The adapter's PCI vendor id behind `device`, 0 where it cannot be asked.
fn adapter_vendor(device: &ID3D12Device) -> u32 {
    // SAFETY: plain queries of the device's adapter; each result is checked
    // before its value is read.
    unsafe {
        let Ok(factory) = CreateDXGIFactory2::<IDXGIFactory4>(DXGI_CREATE_FACTORY_FLAGS(0)) else {
            return 0;
        };
        let Ok(adapter) = factory.EnumAdapterByLuid::<IDXGIAdapter1>(device.GetAdapterLuid()) else {
            return 0;
        };
        match adapter.GetDesc1() {
            Ok(desc) => desc.VendorId,
            Err(_) => 0,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{FALLBACK_SHADER_MODEL, SER_SHADER_MODEL, classify, parse_ser_env};

    const NVIDIA: u32 = 0x10de;

    #[test]
    fn opt_in_is_off_by_default() {
        assert!(!parse_ser_env(None), "unset is off");
        let s = classify(false, SER_SHADER_MODEL, NVIDIA, 11);
        assert!(!s.enabled);
        assert_eq!(s.shader_model, FALLBACK_SHADER_MODEL);
    }

    #[test]
    fn sm_66_falls_back() {
        let s = classify(true, 102, NVIDIA, 11);
        assert!(!s.enabled);
        assert_eq!(s.shader_model, FALLBACK_SHADER_MODEL);
    }

    #[test]
    fn sm_69_dxr_11_is_enabled() {
        let s = classify(true, SER_SHADER_MODEL, NVIDIA, 11);
        assert!(s.enabled);
        assert_eq!(s.shader_model, SER_SHADER_MODEL);
        assert_eq!(s.vendor_id, NVIDIA);
    }

    #[test]
    fn missing_dxr_falls_back() {
        let s = classify(true, SER_SHADER_MODEL, NVIDIA, 0);
        assert!(!s.enabled);
        assert_eq!(s.shader_model, FALLBACK_SHADER_MODEL);

        let s = classify(true, SER_SHADER_MODEL, NVIDIA, 10);
        assert!(!s.enabled, "DXR tier 1.0 is below 1.1");
    }

    #[test]
    fn env_words() {
        for on in ["1", "on", "true", "yes", "ON", " 1 ", "True\r"] {
            assert!(parse_ser_env(Some(on)), "{on:?} should be on");
        }
        for off in ["0", "off", "false", "no", "", " ", "2", "offline", "yes please"] {
            assert!(!parse_ser_env(Some(off)), "{off:?} should be off");
        }
        assert!(!parse_ser_env(None), "unset is off");
    }
}
