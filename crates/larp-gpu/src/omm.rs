//! Opacity micromaps (OMM; DXR 1.2, `D3D12_RAYTRACING_TIER_1_2`): the device
//! side of hardware alpha-tested traversal, ported from clancy-larp 1.8.3
//! (`rt_hw.rs` and the `d3d12` part of `emit/omm.rs`).
//!
//! An OMM gives each of a triangle's 4^level micro-triangles an opacity state,
//! so that the card's traversal skips the transparent parts of an alpha-tested
//! triangle (leaves, fences) and accepts the opaque ones by itself. In the
//! 4-state format a micro-triangle whose state is not known for sure still
//! reaches the shader's own alpha test, so the picture is the same as without.
//!
//! What is here, and what is not yet:
//!
//! - the `d3d12.h` (Agility SDK 1.620) values and structures the `windows`
//!   crate does not have, field for field, their sizes tested;
//! - the device check and the default: on at ray tracing tier 1.2, but not on
//!   NVIDIA cards before the GeForce RTX 40 (Ada's PCI ids start at 0x2600):
//!   the RTX 30 reports tier 1.2 with a recent driver but has no micromap
//!   hardware, and its GPU time grew with them on (clancy #144);
//! - [`linkable`]: whether a BLAS may be built with OMMs linked. That also
//!   needs every ray-query pipeline made with
//!   [`d3d12::PIPELINE_FLAG_RAYQUERY_ALLOW_OMM_PRE_SM69`]: our shaders are
//!   SM 6.6, and without the flag a `RayQuery` that meets an OMM is undefined
//!   (spec, "Opacity micromaps and TraceRayInline"). The pipeline side says so
//!   through [`set_pipelines_allow`]; until it does nothing is linked, and
//!   ray tracing is exactly as before.
//!
//! Sources (public only): `d3d12.idl`/`d3d12.h` of the Microsoft.Direct3D.D3D12
//! 1.620 package, and the DirectX Raytracing spec (`d3d/Raytracing.md`,
//! "Opacity micromaps").

#![allow(dead_code, reason = "the ABI and the gate wait for the bake, the BLAS link and the pipeline flag")]

use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, Ordering};

use windows::Win32::Graphics::Direct3D12::ID3D12Device;
use windows::Win32::Graphics::Dxgi::{CreateDXGIFactory2, DXGI_CREATE_FACTORY_FLAGS, IDXGIAdapter1, IDXGIFactory4};

/// `D3D12_RAYTRACING_OPACITY_MICROMAP_OC1_MAX_SUBDIVISION_LEVEL`.
pub(crate) const MAX_LEVEL: u32 = 12;
/// `D3D12_RAYTRACING_OPACITY_MICROMAP_ARRAY_BYTE_ALIGNMENT`: the array's
/// destination and its input buffer.
pub(crate) const ARRAY_ALIGNMENT: u64 = 128;
/// `D3D12_RAYTRACING_OPACITY_MICROMAP_DESCS_BYTE_ALIGNMENT`.
pub(crate) const DESCS_ALIGNMENT: u64 = 4;

/// `D3D12_RAYTRACING_OPACITY_MICROMAP_STATE`.
pub(crate) mod state {
    pub(crate) const TRANSPARENT: u8 = 0;
    pub(crate) const OPAQUE: u8 = 1;
    pub(crate) const UNKNOWN_TRANSPARENT: u8 = 2;
    pub(crate) const UNKNOWN_OPAQUE: u8 = 3;
}

/// `D3D12_RAYTRACING_OPACITY_MICROMAP_SPECIAL_INDEX`: an index-buffer entry
/// that stands for a whole triangle of one state.
pub(crate) mod special {
    pub(crate) const FULLY_TRANSPARENT: i32 = -1;
    pub(crate) const FULLY_OPAQUE: i32 = -2;
    pub(crate) const FULLY_UNKNOWN_TRANSPARENT: i32 = -3;
    pub(crate) const FULLY_UNKNOWN_OPAQUE: i32 = -4;
}

/// `D3D12_RAYTRACING_OPACITY_MICROMAP_FORMAT`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[repr(u16)]
pub(crate) enum Format {
    /// `OC1_2_STATE`: one bit a micro-triangle, transparent or opaque.
    TwoState = 1,
    /// `OC1_4_STATE`: two bits, with the two unknown states (the shader's
    /// own alpha test decides those: what keeps the picture the same).
    FourState = 2,
}

/// The `d3d12.h` (Agility 1.620) values this feature uses that the
/// `windows` crate does not define.
pub(crate) mod d3d12 {
    /// `D3D12_RAYTRACING_TIER_1_2`.
    pub(crate) const RAYTRACING_TIER_1_2: i32 = 12;
    /// `D3D12_RAYTRACING_ACCELERATION_STRUCTURE_TYPE_OPACITY_MICROMAP_ARRAY`.
    pub(crate) const TYPE_OPACITY_MICROMAP_ARRAY: i32 = 2;
    /// `D3D12_RAYTRACING_GEOMETRY_TYPE_OMM_TRIANGLES`.
    pub(crate) const GEOMETRY_TYPE_OMM_TRIANGLES: i32 = 2;
    /// `D3D12_RAYTRACING_ACCELERATION_STRUCTURE_BUILD_FLAG_ALLOW_OMM_UPDATE`.
    pub(crate) const BUILD_FLAG_ALLOW_OMM_UPDATE: i32 = 0x40;
    /// `D3D12_RAYTRACING_ACCELERATION_STRUCTURE_BUILD_FLAG_ALLOW_DISABLE_OMMS`.
    pub(crate) const BUILD_FLAG_ALLOW_DISABLE_OMMS: i32 = 0x80;
    /// `D3D12_RAYTRACING_INSTANCE_FLAG_FORCE_OMM_2_STATE`.
    pub(crate) const INSTANCE_FLAG_FORCE_OMM_2_STATE: u32 = 0x10;
    /// `D3D12_RAYTRACING_INSTANCE_FLAG_DISABLE_OMMS`.
    pub(crate) const INSTANCE_FLAG_DISABLE_OMMS: u32 = 0x20;
    /// `D3D12_RAY_FLAG_FORCE_OMM_2_STATE`.
    pub(crate) const RAY_FLAG_FORCE_OMM_2_STATE: u32 = 0x400;
    /// `D3D12_PIPELINE_STATE_FLAG_RAYQUERY_ALLOW_OPACITY_MICROMAPS_ON_PRE_SM69_SHADERS`:
    /// a compute or graphics pipeline whose shaders are below SM 6.9 (ours
    /// are 6.6) lets their `RayQuery` objects see OMMs, as if each had
    /// `RAYQUERY_FLAG_ALLOW_OPACITY_MICROMAPS`. Without it, a query that
    /// meets an OMM is undefined.
    pub(crate) const PIPELINE_FLAG_RAYQUERY_ALLOW_OMM_PRE_SM69: i32 = 0x80;

    /// `D3D12_RAYTRACING_OPACITY_MICROMAP_DESC` (`UINT ByteOffset;
    /// UINT SubdivisionLevel : 16; D3D12_RAYTRACING_OPACITY_MICROMAP_FORMAT
    /// Format : 16;`: the two bit fields share one 32-bit unit, level low).
    #[repr(C)]
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub(crate) struct OmmDesc {
        pub(crate) byte_offset: u32,
        pub(crate) level: u16,
        pub(crate) format: u16,
    }

    /// `D3D12_RAYTRACING_OPACITY_MICROMAP_HISTOGRAM_ENTRY`.
    #[repr(C)]
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub(crate) struct HistogramEntry {
        pub(crate) count: u32,
        pub(crate) level: u32,
        pub(crate) format: u32,
    }

    /// `D3D12_RAYTRACING_OPACITY_MICROMAP_ARRAY_DESC`: what an OMM array
    /// build's inputs point at (`pOpacityMicromapArrayDesc`, in the union
    /// where a BLAS build has `pGeometryDescs`).
    #[repr(C)]
    #[derive(Debug, Clone, Copy)]
    pub(crate) struct ArrayDesc {
        pub(crate) histogram_entries: u32,
        pub(crate) histogram: *const HistogramEntry,
        /// 128-byte aligned, `NON_PIXEL_SHADER_RESOURCE`.
        pub(crate) input: u64,
        /// One [`OmmDesc`] each; 4-byte aligned address and stride.
        pub(crate) per_omm: u64,
        pub(crate) per_omm_stride: u64,
    }

    /// `D3D12_RAYTRACING_GEOMETRY_OMM_LINKAGE_DESC`.
    #[repr(C)]
    #[derive(Debug, Clone, Copy, Default)]
    pub(crate) struct Linkage {
        /// One index a triangle (or a special index); 0 is 1:1.
        pub(crate) index_buffer: u64,
        pub(crate) index_stride: u64,
        /// `DXGI_FORMAT`: R32_UINT, R16_UINT, R8_UINT or UNKNOWN.
        pub(crate) index_format: i32,
        pub(crate) base_location: u32,
        /// The built array (`RAYTRACING_ACCELERATION_STRUCTURE` state); read
        /// during traversal, so it must stay alive with the BLAS.
        pub(crate) array: u64,
    }

    /// `D3D12_RAYTRACING_GEOMETRY_OMM_TRIANGLES_DESC`: two pointers, in the
    /// geometry description's union where `Triangles` is.
    #[repr(C)]
    #[derive(Debug, Clone, Copy)]
    pub(crate) struct OmmTriangles {
        /// A `D3D12_RAYTRACING_GEOMETRY_TRIANGLES_DESC`.
        pub(crate) triangles: *const core::ffi::c_void,
        pub(crate) linkage: *const Linkage,
    }
}

/// Bytes of one OMM's states.
pub(crate) fn omm_bytes(level: u32, format: Format) -> usize {
    ((1usize << (2 * level)) * format as usize).div_ceil(8)
}

/// Whether opacity micromaps are on by default on the card `vendor`:`device`
/// (PCI ids): not on NVIDIA's before the GeForce RTX 40 (Ada's ids start at
/// 0x2600): the RTX 30 reports tier 1.2 with a recent driver but has no
/// micromap hardware, and with them on its GPU time grew.
pub(crate) fn on_by_default(vendor: u32, device: u32) -> bool {
    !(vendor == 0x10de && device < 0x2600)
}

/// Whether a device of ray tracing tier `tier` on card `ids` takes micromaps.
fn device_takes(tier: Option<i32>, ids: Option<(u32, u32)>) -> bool {
    tier.is_some_and(|t| t >= d3d12::RAYTRACING_TIER_1_2) && ids.is_none_or(|(vendor, device)| on_by_default(vendor, device))
}

/// Whether the host device takes micromaps ([`note_device`]).
static DEVICE_OK: AtomicBool = AtomicBool::new(false);
/// Whether every ray-query pipeline is made with
/// [`d3d12::PIPELINE_FLAG_RAYQUERY_ALLOW_OMM_PRE_SM69`] ([`set_pipelines_allow`]).
static PIPELINES_ALLOW: AtomicBool = AtomicBool::new(false);

/// The PCI ids of `device`'s adapter.
fn adapter_ids(device: &ID3D12Device) -> Option<(u32, u32)> {
    // SAFETY: plain queries of the device's adapter.
    unsafe {
        let factory: IDXGIFactory4 = CreateDXGIFactory2(DXGI_CREATE_FACTORY_FLAGS(0)).ok()?;
        let adapter: IDXGIAdapter1 = factory.EnumAdapterByLuid(device.GetAdapterLuid()).ok()?;
        let desc = adapter.GetDesc1().ok()?;
        Some((desc.VendorId, desc.DeviceId))
    }
}

/// Told by the host when its device is made, with its ray tracing tier:
/// whether micromaps can be used there, said once.
pub(crate) fn note_device(device: &ID3D12Device, tier: Option<i32>) {
    static SAID: OnceLock<()> = OnceLock::new();
    let ids = adapter_ids(device);
    let ok = device_takes(tier, ids);
    DEVICE_OK.store(ok, Ordering::Relaxed);
    SAID.get_or_init(|| {
        let card = ids.map(|(v, d)| format!("{v:04x}:{d:04x}")).unwrap_or_default();
        match tier {
            Some(t) if t >= d3d12::RAYTRACING_TIER_1_2 && !ok => tracing::info!(
                card,
                "opacity micromaps: off on this card (NVIDIA before the GeForce RTX 40: no micromap hardware)"
            ),
            Some(t) if t >= d3d12::RAYTRACING_TIER_1_2 => tracing::info!(
                card,
                "opacity micromaps: the device takes them (ray tracing tier 1.2); none are linked until ray-query \
                 pipelines carry the pre-SM 6.9 micromap flag"
            ),
            _ => tracing::debug!(card, "opacity micromaps: ray tracing tier below 1.2, off"),
        }
    });
}

/// Whether the host device takes micromaps (tier 1.2, and a card they are on
/// by default on).
pub(crate) fn device_ok() -> bool {
    DEVICE_OK.load(Ordering::Relaxed)
}

/// Said by the pipeline side once every ray-query pipeline it makes carries
/// [`d3d12::PIPELINE_FLAG_RAYQUERY_ALLOW_OMM_PRE_SM69`] (and false again if the
/// runtime refused the flag and pipelines are made without it).
pub(crate) fn set_pipelines_allow(on: bool) {
    PIPELINES_ALLOW.store(on, Ordering::Relaxed);
}

/// Whether a BLAS may be built with micromaps linked: the device takes them
/// and every pipeline that traces through `RayQuery` sees them. False until
/// the pipeline side says so ([`set_pipelines_allow`]): an OMM that a pipeline
/// without the flag meets is undefined.
pub(crate) fn linkable() -> bool {
    linkable_with(device_ok(), PIPELINES_ALLOW.load(Ordering::Relaxed))
}

fn linkable_with(device: bool, pipelines: bool) -> bool {
    device && pipelines
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn micromaps_are_off_by_default_on_nvidia_cards_before_the_rtx_40() {
        // RTX 3060 Ti (GA104), RTX 3090 (GA102), RTX 3050 laptop (GA107): off.
        assert!(!on_by_default(0x10de, 0x2489));
        assert!(!on_by_default(0x10de, 0x2204));
        assert!(!on_by_default(0x10de, 0x25a2));
        // RTX 4090 (AD102), RTX 4060 (AD107), RTX 5090 (GB202): on.
        assert!(on_by_default(0x10de, 0x2684));
        assert!(on_by_default(0x10de, 0x2882));
        assert!(on_by_default(0x10de, 0x2b85));
        // Other vendors: as the device says.
        assert!(on_by_default(0x1002, 0x744c));
        assert!(on_by_default(0x8086, 0xe20b));
    }

    #[test]
    fn a_device_takes_micromaps_only_at_tier_1_2_on_a_card_they_are_on_by_default() {
        assert!(device_takes(Some(12), Some((0x10de, 0x2684))));
        assert!(!device_takes(Some(12), Some((0x10de, 0x2204))), "RTX 30 at tier 1.2: off");
        assert!(!device_takes(Some(11), Some((0x10de, 0x2684))), "tier 1.1: off");
        assert!(!device_takes(None, Some((0x10de, 0x2684))), "tier not read: off");
        assert!(device_takes(Some(12), None), "ids not read: the tier decides");
    }

    #[test]
    fn nothing_is_linked_until_the_pipelines_allow_it() {
        assert!(!linkable_with(true, false));
        assert!(!linkable_with(false, true));
        assert!(linkable_with(true, true));
    }

    #[test]
    fn states_take_their_bits() {
        assert_eq!(omm_bytes(0, Format::TwoState), 1);
        assert_eq!(omm_bytes(3, Format::TwoState), 8);
        assert_eq!(omm_bytes(2, Format::FourState), 4);
        assert_eq!(omm_bytes(MAX_LEVEL, Format::FourState), 1 << 22);
        assert_eq!((state::UNKNOWN_OPAQUE, special::FULLY_UNKNOWN_OPAQUE), (3, -4));
        assert_eq!((ARRAY_ALIGNMENT, DESCS_ALIGNMENT), (128, 4));
    }

    #[test]
    fn the_structures_are_the_header_sizes() {
        use std::mem::{offset_of, size_of};
        assert_eq!(size_of::<d3d12::OmmDesc>(), 8);
        assert_eq!(size_of::<d3d12::HistogramEntry>(), 12);
        assert_eq!(size_of::<d3d12::ArrayDesc>(), 40);
        assert_eq!(offset_of!(d3d12::ArrayDesc, input), 16);
        assert_eq!(size_of::<d3d12::Linkage>(), 32);
        assert_eq!(offset_of!(d3d12::Linkage, array), 24);
        assert_eq!(size_of::<d3d12::OmmTriangles>(), 16);
    }
}
