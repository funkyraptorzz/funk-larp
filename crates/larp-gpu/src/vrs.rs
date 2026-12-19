//! Variable rate shading (VRS), Tier 1 per-draw (`ID3D12GraphicsCommandList5::RSSetShadingRate`).
//!
//! Opt-in through `LARP_VRS=1x2|2x1|2x2` (default `off`). When off — the
//! unset default — nothing is recorded and nothing is queried: the draw
//! path returns before any device or command-list work. When on, a coarse
//! base shading rate is recorded before every rasterized draw that shades
//! depth-tested colour geometry, and `1x1` is recorded before every other
//! rasterized command (fullscreen UI/HUD, post-FX, depth-only and shadow
//! passes, mesh and indirect draws), so the rate never leaks into text or
//! the interface and it stays razor sharp.
//!
//! `RSSetShadingRate` with a base rate and no combiners is the Tier 1
//! per-draw form; it is recorded only where the device reports
//! `D3D12_OPTIONS6.VariableShadingRateTier` at Tier 1 or above. The rate
//! persists on the list (like viewport state), so every rasterized command
//! sets its own rate; compute dispatches are unaffected.

use std::sync::OnceLock;

use windows::Win32::Graphics::Direct3D12::{
    D3D12_FEATURE_DATA_D3D12_OPTIONS6, D3D12_FEATURE_D3D12_OPTIONS6, D3D12_SHADING_RATE,
    D3D12_SHADING_RATE_1X1, D3D12_SHADING_RATE_1X2, D3D12_SHADING_RATE_2X1, D3D12_SHADING_RATE_2X2,
    D3D12_VARIABLE_SHADING_RATE_TIER, D3D12_VARIABLE_SHADING_RATE_TIER_NOT_SUPPORTED, ID3D12Device,
};

/// The shading rate `LARP_VRS` asks for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Rate {
    /// `1x2`: a 1-wide by 2-tall pixel block shares a shading rate.
    OneX2,
    /// `2x1`: a 2-wide by 1-tall pixel block shares a shading rate.
    TwoX1,
    /// `2x2`: a 2-wide by 2-tall pixel block shares a shading rate.
    TwoX2,
}

impl Rate {
    fn shading_rate(self) -> D3D12_SHADING_RATE {
        match self {
            Rate::OneX2 => D3D12_SHADING_RATE_1X2,
            Rate::TwoX1 => D3D12_SHADING_RATE_2X1,
            Rate::TwoX2 => D3D12_SHADING_RATE_2X2,
        }
    }

    fn name(self) -> &'static str {
        match self {
            Rate::OneX2 => "1x2",
            Rate::TwoX1 => "2x1",
            Rate::TwoX2 => "2x2",
        }
    }
}

/// What `LARP_VRS` names, parsed once: `off` (unset, blank or `0`), a
/// rate, or something else.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Setting {
    Off,
    Rate(Rate),
    Unknown(String),
}

/// Parses `LARP_VRS`'s value (`None` unset): `off`, blank or `0` are off;
/// `1x2`, `2x1`, `2x2` (any case, trimmed) name a rate; anything else is
/// unknown.
fn parse(value: Option<&str>) -> Setting {
    let Some(raw) = value else {
        return Setting::Off;
    };
    let value = raw.trim();
    if value.is_empty() || value == "0" || value.eq_ignore_ascii_case("off") {
        Setting::Off
    } else if value.eq_ignore_ascii_case("1x2") {
        Setting::Rate(Rate::OneX2)
    } else if value.eq_ignore_ascii_case("2x1") {
        Setting::Rate(Rate::TwoX1)
    } else if value.eq_ignore_ascii_case("2x2") {
        Setting::Rate(Rate::TwoX2)
    } else {
        Setting::Unknown(raw.to_owned())
    }
}

/// The `LARP_VRS` setting, read from the environment once.
fn setting() -> &'static Setting {
    static SETTING: OnceLock<Setting> = OnceLock::new();
    SETTING.get_or_init(|| parse(std::env::var("LARP_VRS").ok().as_deref()))
}

/// The device's variable shading rate tier (`D3D12_FEATURE_D3D12_OPTIONS6`),
/// `None` if the query fails.
fn tier(device: &ID3D12Device) -> Option<D3D12_VARIABLE_SHADING_RATE_TIER> {
    let mut options = D3D12_FEATURE_DATA_D3D12_OPTIONS6::default();
    // SAFETY: a plain query into a struct of its size.
    unsafe {
        device.CheckFeatureSupport(
            D3D12_FEATURE_D3D12_OPTIONS6,
            (&raw mut options).cast(),
            size_of_val(&options) as u32,
        )
    }
    .ok()
    .map(|_| options.VariableShadingRateTier)
}

/// Whether `tier` reports per-draw variable rate shading (Tier 1 or above).
fn supported(tier: D3D12_VARIABLE_SHADING_RATE_TIER) -> bool {
    tier != D3D12_VARIABLE_SHADING_RATE_TIER_NOT_SUPPORTED
}

/// The effective rate, resolved once: `None` off (or where `LARP_VRS` names
/// nothing the device supports), else the rate to record on eligible passes.
pub(crate) fn rate() -> Option<Rate> {
    static RATE: OnceLock<Option<Rate>> = OnceLock::new();
    *RATE.get_or_init(resolve)
}

fn resolve() -> Option<Rate> {
    match setting() {
        Setting::Off => None,
        Setting::Unknown(value) => {
            static SAID: std::sync::Once = std::sync::Once::new();
            SAID.call_once(|| {
                tracing::warn!(
                    value,
                    "variable rate shading: LARP_VRS is not off, 1x2, 2x1 or 2x2; left off"
                )
            });
            None
        }
        Setting::Rate(rate) => {
            let host = crate::host::host()?;
            let Some(tier) = tier(&host.device) else {
                tracing::warn!("variable rate shading: D3D12_FEATURE_D3D12_OPTIONS6 failed; LARP_VRS ignored");
                return None;
            };
            if !supported(tier) {
                tracing::info!(
                    tier = tier.0,
                    "variable rate shading: the device reports no VRS support; LARP_VRS ignored"
                );
                return None;
            }
            tracing::info!(
                rate = rate.name(),
                tier = tier.0,
                "variable rate shading: per-draw RSSetShadingRate on depth-tested colour passes (LARP_VRS)"
            );
            Some(*rate)
        }
    }
}

/// Whether a pass may have its shading rate coarsened: it shades colour and
/// depth (depth-tested colour geometry), so it is neither UI/HUD nor
/// post-FX (no depth) nor depth-only/shadow (no colour).
pub(crate) fn eligible(depth: bool, colour: bool) -> bool {
    depth && colour
}

/// Records the shading rate on `recorder` before a rasterized command: the
/// coarse rate where the pass is eligible, `1x1` otherwise, so text and the
/// interface stay sharp. Nothing is recorded when `LARP_VRS` is off.
pub(crate) fn apply(recorder: &crate::host::Recorder, eligible: bool) {
    let Some(rate) = rate() else {
        return;
    };
    let shading = if eligible { rate.shading_rate() } else { D3D12_SHADING_RATE_1X1 };
    let Some(list5) = recorder.list5() else {
        static SAID: std::sync::Once = std::sync::Once::new();
        SAID.call_once(|| tracing::warn!("variable rate shading: the host list is no ID3D12GraphicsCommandList5"));
        return;
    };
    // SAFETY: an open list; a base rate with no combiners (Tier 1 per-draw).
    unsafe { list5.RSSetShadingRate(shading, None) };
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_off_and_each_rate() {
        assert_eq!(parse(None), Setting::Off);
        assert_eq!(parse(Some("")), Setting::Off);
        assert_eq!(parse(Some("  ")), Setting::Off);
        assert_eq!(parse(Some("0")), Setting::Off);
        assert_eq!(parse(Some("off")), Setting::Off);
        assert_eq!(parse(Some("OFF")), Setting::Off);
        assert_eq!(parse(Some("1x2")), Setting::Rate(Rate::OneX2));
        assert_eq!(parse(Some(" 2X1 ")), Setting::Rate(Rate::TwoX1));
        assert_eq!(parse(Some("2x2")), Setting::Rate(Rate::TwoX2));
    }

    #[test]
    fn parses_unknown_values_as_unknown() {
        assert!(matches!(parse(Some("3x3")), Setting::Unknown(_)));
        assert!(matches!(parse(Some("yes")), Setting::Unknown(_)));
        assert!(matches!(parse(Some("1x1")), Setting::Unknown(_)));
    }

    #[test]
    fn rates_map_to_their_shading_rate() {
        assert_eq!(Rate::OneX2.shading_rate(), D3D12_SHADING_RATE_1X2);
        assert_eq!(Rate::TwoX1.shading_rate(), D3D12_SHADING_RATE_2X1);
        assert_eq!(Rate::TwoX2.shading_rate(), D3D12_SHADING_RATE_2X2);
    }

    #[test]
    fn only_tier_1_and_above_are_supported() {
        assert!(!supported(D3D12_VARIABLE_SHADING_RATE_TIER_NOT_SUPPORTED));
        assert!(supported(D3D12_VARIABLE_SHADING_RATE_TIER(1)));
        assert!(supported(D3D12_VARIABLE_SHADING_RATE_TIER(2)));
    }

    #[test]
    fn only_depth_tested_colour_passes_are_eligible() {
        assert!(eligible(true, true));
        assert!(!eligible(true, false));
        assert!(!eligible(false, true));
        assert!(!eligible(false, false));
    }
}
