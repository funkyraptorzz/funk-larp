//! EngineHook 3.2 `policy/occlusion-raster`: AVX-512 / AVX2 software occlusion
//! rasterizer replacement for Xbox Series build 1.0.2.1 (GPL-3.0-or-later).
//!
//! Replaces the title's two software occlusion rasterizers (`0x52835cf` small,
//! `0x5283601` large) with bit-exact 512-bit AVX-512F/VL (16 samples/op) or
//! 256-bit AVX2+FMA (8 samples/op) Rust SIMD implementations.
//! Set `LARP_NO_OCCLUSION_RASTER=1` to keep the title's original rasterizers.

#[cfg(target_arch = "x86_64")]
mod half;
#[cfg(target_arch = "x86_64")]
mod wide;

/// Samples in a row of a tile: 32 pixels of 4.
pub(crate) const ROW: usize = 128;

/// A triangle as the title's set-up leaves it.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct Record {
    pub a: [f32; 4],
    pub b: [f32; 4],
    pub c: [f32; 4],
    pub d: [f32; 4],
}

#[cfg(target_arch = "x86_64")]
const SMALL_CALL_RVA: usize = 0x528_35cf;
#[cfg(target_arch = "x86_64")]
const SMALL_CALL_BYTES: [u8; 5] = [0xe8, 0x0c, 0x01, 0x00, 0x00];

#[cfg(target_arch = "x86_64")]
const LARGE_CALL_RVA: usize = 0x528_3601;
#[cfg(target_arch = "x86_64")]
const LARGE_CALL_BYTES: [u8; 5] = [0xe8, 0xea, 0x05, 0x00, 0x00];

#[cfg(target_arch = "x86_64")]
fn wide_here() -> bool {
    std::arch::is_x86_feature_detected!("avx512f") && std::arch::is_x86_feature_detected!("avx512vl")
}

#[cfg(target_arch = "x86_64")]
fn half_here() -> bool {
    std::arch::is_x86_feature_detected!("avx2") && std::arch::is_x86_feature_detected!("fma")
}

#[cfg(target_arch = "x86_64")]
extern "system" fn small_hook<const HALF: bool>(
    list: *const u16,
    count: u32,
    records: *const Record,
    tile: *mut f32,
    origin: *const [f32; 4],
) -> usize {
    // SAFETY: arguments from the title's occlusion tile driver; CPU feature checked at install.
    unsafe {
        let o = [(*origin)[0], (*origin)[1]];
        if HALF {
            half::small(list, count as usize, records, tile, o);
        } else {
            wide::small(list, count as usize, records, tile, o);
        }
    }
    count as usize
}

#[cfg(target_arch = "x86_64")]
extern "system" fn large_hook<const HALF: bool>(
    list: *const u16,
    count: u32,
    records: *const Record,
    tile: *mut f32,
    origin: *const [f32; 4],
) -> usize {
    let triangles = usize::try_from(count as i32).unwrap_or(0);
    // SAFETY: arguments from the title's occlusion tile driver; CPU feature checked at install.
    unsafe {
        let o = [(*origin)[0], (*origin)[1]];
        if HALF {
            half::large(list, triangles, records, tile, o);
        } else {
            wide::large(list, triangles, records, tile, o);
        }
    }
    0
}

/// Installs the AVX-512 (preferred) or AVX2+FMA occlusion rasterizer hooks.
///
/// # Safety
/// The retail 1.0.2.1 image is mapped at `base` and no title thread runs yet.
pub(super) unsafe fn install(base: usize) -> Result<(), String> {
    if std::env::var("LARP_NO_OCCLUSION_RASTER")
        .is_ok_and(|v| matches!(v.trim().to_ascii_lowercase().as_str(), "1" | "on" | "true" | "yes"))
    {
        tracing::info!("occlusion-raster: disabled by LARP_NO_OCCLUSION_RASTER");
        return Ok(());
    }
    #[cfg(target_arch = "x86_64")]
    {
        let (small_fn, large_fn, label) = if wide_here() {
            (small_hook::<false> as *const () as usize, large_hook::<false> as *const () as usize, "AVX-512")
        } else if half_here() {
            (small_hook::<true> as *const () as usize, large_hook::<true> as *const () as usize, "AVX2+FMA")
        } else {
            tracing::info!("occlusion-raster: CPU lacks AVX2+FMA; keeping title's rasterizers");
            return Ok(());
        };
        // SAFETY: verified 5-byte call sites before title runs.
        unsafe {
            larp_loader::call_site(base + SMALL_CALL_RVA, &SMALL_CALL_BYTES, small_fn)
                .map_err(|e| format!("occlusion-raster: small hook failed: {e}"))?;
            larp_loader::call_site(base + LARGE_CALL_RVA, &LARGE_CALL_BYTES, large_fn)
                .map_err(|e| format!("occlusion-raster: large hook failed: {e}"))?;
        }
        tracing::info!("occlusion-raster: {label} software occlusion rasterizer installed");
    }
    Ok(())
}
