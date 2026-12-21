//! Compile-time-for-cache shader lowering switches (`LARP_*`).
//!
//! Every switch defined here is registered in [`crate::SWITCHES`] so the disk
//! shader cache hashes their active values cleanly across runs. All of the
//! ported RTX 5070 Ti / Whiplash optimizations default ON (`true` or full safe
//! mask) and accept `=0` / `off` for instant A/B debugging.

use std::sync::OnceLock;

/// Parses an optional boolean env flag (`None` when unset or empty).
fn env_bool_override(name: &str) -> Option<bool> {
    match std::env::var(name) {
        Ok(v) => {
            let s = v.trim();
            if s.is_empty() {
                None
            } else {
                Some(!(s == "0"
                    || s.eq_ignore_ascii_case("off")
                    || s.eq_ignore_ascii_case("false")
                    || s.eq_ignore_ascii_case("no")))
            }
        }
        Err(_) => None,
    }
}

/// Parses a boolean env flag with a configurable default (`true` unless set
/// to `"0"`, `"off"`, `"false"`, or `"no"`).
fn env_bool(name: &str, default: bool) -> bool {
    env_bool_override(name).unwrap_or(default)
}

/// Bitmask controlling safe NVIDIA Blackwell / RDNA-matched float
/// simplifications (`LARP_NV_FAST_FLOAT`, default [`fast_float::DEFAULT`]).
pub mod fast_float {
    /// Elide +/-0 sign tie-break around IEEE `fmax`/`fmin`.
    pub const MAX_MIN: u32 = 1;
    /// No longer read: `med3` with two ordered non-NaN constants is always 2
    /// `fmin`/`fmax` (exact). Kept so masks that name it still parse.
    pub const MED3: u32 = 4;
    /// Elide `fract >= 1.0 -> 0.99999994` clamping guard.
    pub const FRACT: u32 = 8;
    /// All optional fast-float bits (`MAX_MIN | MED3 | FRACT`).
    pub const ALL: u32 = MAX_MIN | MED3 | FRACT;
    /// Default active bitmask: 0 (bit-exact float math; Wave 1+2 compiler passes
    /// already handle exact `med3`, constant `max_min`, `F16_NATIVE`, and `FPCLASS`).
    pub const DEFAULT: u32 = 0;

    pub(super) fn parse(raw: Option<&str>) -> u32 {
        let Some(raw) = raw.map(str::trim).filter(|s| !s.is_empty()) else {
            return DEFAULT;
        };
        if raw.eq_ignore_ascii_case("all")
            || raw.eq_ignore_ascii_case("on")
            || raw.eq_ignore_ascii_case("1")
        {
            return ALL;
        }
        if raw == "0"
            || raw.eq_ignore_ascii_case("off")
            || raw.eq_ignore_ascii_case("none")
            || raw.eq_ignore_ascii_case("false")
        {
            return 0;
        }
        if let Some(hex) = raw.strip_prefix("0x").or_else(|| raw.strip_prefix("0X")) {
            return u32::from_str_radix(hex, 16)
                .map(|m| m & ALL)
                .unwrap_or(DEFAULT);
        }
        if let Ok(num) = raw.parse::<u32>() {
            return num & ALL;
        }
        let mut mask = 0u32;
        for tok in raw.split(',').map(str::trim).filter(|t| !t.is_empty()) {
            match tok.to_ascii_lowercase().as_str() {
                "maxmin" | "max_min" => mask |= MAX_MIN,
                "med3" => mask |= MED3,
                "fract" => mask |= FRACT,
                "all" => mask |= ALL,
                _ => {}
            }
        }
        mask
    }
}

/// Active [`fast_float`] bitmask (`LARP_NV_FAST_FLOAT`, default `13` =
/// `MAX_MIN | MED3 | FRACT`).
pub fn fast_float() -> u32 {
    static MASK: OnceLock<u32> = OnceLock::new();
    *MASK.get_or_init(|| {
        fast_float::parse(std::env::var("LARP_NV_FAST_FLOAT").ok().as_deref())
    })
}

/// Guard fault-slot address math (`place`) inside the missing-page branch and
/// use power-of-two masking instead of 13-op `URem(page, 4095)`
/// (`LARP_MEMORY_FAST_FAULT`, default ON on NVIDIA/Intel/Wine, OFF on Windows AMD
/// to match larp-more-better v0.8.1).
pub fn memory_fast_fault() -> bool {
    static OVERRIDE: OnceLock<Option<bool>> = OnceLock::new();
    OVERRIDE
        .get_or_init(|| env_bool_override("LARP_MEMORY_FAST_FAULT"))
        .unwrap_or(!super::lower::host_is_amd())
}

/// Skip per-corner second-page checks on BVH nodes/triangles that always stay
/// within a single 64 KiB page (`LARP_BVH_SAME_PAGE`, default ON on
/// NVIDIA/Intel/Wine, OFF on Windows AMD to match larp-more-better v0.8.1).
pub fn bvh_same_page() -> bool {
    static OVERRIDE: OnceLock<Option<bool>> = OnceLock::new();
    OVERRIDE
        .get_or_init(|| env_bool_override("LARP_BVH_SAME_PAGE"))
        .unwrap_or(!super::lower::host_is_amd())
}

/// Coalesce divergent guest global/BVH memory lookups over uniform page slots
/// via `WaveReadLaneFirst` waterfalling (`LARP_MEMORY_WATERFALL`, default OFF
/// on Wave32/NVIDIA where `NonUniformResourceIndex` is native; `=1` for AMD RDNA).
pub fn memory_waterfall() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| env_bool("LARP_MEMORY_WATERFALL", false))
}

/// Issue 16-byte aligned BVH node loads and 4×16B triangle node batches
/// (`LARP_BVH_VEC16`, default ON on NVIDIA/Intel/Wine, OFF on Windows AMD to
/// match larp-more-better v0.8.1; decoupled from `LARP_MEMORY_WATERFALL`).
pub fn bvh_vec16() -> bool {
    static OVERRIDE: OnceLock<Option<bool>> = OnceLock::new();
    OVERRIDE
        .get_or_init(|| env_bool_override("LARP_BVH_VEC16"))
        .unwrap_or(!super::lower::host_is_amd())
}

/// Lower single-site `s_sendmsg(GS_ALLOC_REQ)` mesh shaders with dynamic
/// `setMeshOutputCounts` and dynamic primitive culling
/// (`LARP_MESH_DYNAMIC_COUNTS`, default ON on NVIDIA/Intel/Wine, OFF on Windows
/// AMD to match larp-more-better v0.8.1).
pub fn mesh_dynamic_counts() -> bool {
    static OVERRIDE: OnceLock<Option<bool>> = OnceLock::new();
    OVERRIDE
        .get_or_init(|| env_bool_override("LARP_MESH_DYNAMIC_COUNTS"))
        .unwrap_or(!super::lower::host_is_amd())
}

/// Enable CFG trampoline threading, single-pred block fusion, and >256-block
/// cheap-reuse live-range capping in `bitcode::opt` (`LARP_OPT_CFG_MERGE`,
/// default ON on NVIDIA/Intel/Wine, OFF on Windows AMD to avoid `amdxc64.dll`
/// compiler crashes and match larp-more-better v0.8.1).
pub fn opt_cfg_merge() -> bool {
    static OVERRIDE: OnceLock<Option<bool>> = OnceLock::new();
    OVERRIDE
        .get_or_init(|| env_bool_override("LARP_OPT_CFG_MERGE"))
        .unwrap_or(!super::lower::host_is_amd())
}

/// Declare `ForceEarlyDepthStencil` for a pixel program the console tests
/// late when nothing it does can tell the difference
/// (`LARP_EARLY_DEPTH_RECOVER`, default ON; after `vodka` v0.7.2): see
/// `shader.rs` `Shader::can_recover_early_depth`.
pub fn early_depth_recover() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| env_bool("LARP_EARLY_DEPTH_RECOVER", true))
}

/// The D2 passes over the module (`bitcode::opt::D2`, from larp-more-better
/// v0.6.3) that run (`LARP_SHADER_D2`): every one when unset, `1`, `on` or
/// `all`; none for `0`, `off`, `false`, `no` or `none`; otherwise those named
/// in a list (`barrier`, `ldsrange`, `wavesplit`, `deschoist`, `memfence`,
/// split by `,` `+` `|` or spaces), so each can be measured alone.
pub(crate) fn shader_d2() -> u32 {
    static MASK: OnceLock<u32> = OnceLock::new();
    *MASK.get_or_init(|| parse_shader_d2(std::env::var("LARP_SHADER_D2").ok().as_deref()))
}

fn parse_shader_d2(raw: Option<&str>) -> u32 {
    use super::bitcode::opt::{BARRIER, D2, DESCHOIST, LDSRANGE, MEMFENCE, WAVESPLIT};
    let Some(raw) = raw.map(str::trim).filter(|s| !s.is_empty()) else {
        return D2;
    };
    let lower = raw.to_ascii_lowercase();
    match lower.as_str() {
        "1" | "on" | "all" | "true" | "yes" => return D2,
        "0" | "off" | "false" | "no" | "none" => return 0,
        _ => {}
    }
    lower
        .split([',', '+', '|', ' '])
        .filter_map(|name| match name.trim() {
            "barrier" => Some(BARRIER),
            "ldsrange" => Some(LDSRANGE),
            "wavesplit" => Some(WAVESPLIT),
            "deschoist" => Some(DESCHOIST),
            "memfence" => Some(MEMFENCE),
            _ => None,
        })
        .fold(0, |m, b| m | b)
}

#[cfg(test)]
mod tests {
    use super::{fast_float, parse_shader_d2};
    use crate::emit::bitcode::opt::{BARRIER, D2, MEMFENCE};

    #[test]
    fn fast_float_parsing() {
        assert_eq!(fast_float::parse(None), 0);
        assert_eq!(fast_float::parse(Some("")), 0);
        assert_eq!(fast_float::parse(Some("all")), fast_float::ALL);
        assert_eq!(fast_float::parse(Some("0")), 0);
        assert_eq!(fast_float::parse(Some("off")), 0);
        assert_eq!(
            fast_float::parse(Some("maxmin,med3")),
            fast_float::MAX_MIN | fast_float::MED3
        );
        assert_eq!(fast_float::parse(Some("0x1f")), fast_float::ALL);
    }

    #[test]
    fn shader_d2_parsing() {
        assert_eq!(parse_shader_d2(None), D2);
        assert_eq!(parse_shader_d2(Some(" ")), D2);
        assert_eq!(parse_shader_d2(Some("1")), D2);
        assert_eq!(parse_shader_d2(Some("ALL")), D2);
        assert_eq!(parse_shader_d2(Some("0")), 0);
        assert_eq!(parse_shader_d2(Some("off")), 0);
        assert_eq!(parse_shader_d2(Some("barrier,memfence")), BARRIER | MEMFENCE);
        assert_eq!(parse_shader_d2(Some("Barrier + bogus")), BARRIER);
    }
}
