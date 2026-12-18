//! Samplers as the host describes them, from the console's sampler
//! description (`CreateSamplerX`), which names the hardware's sampler
//! fields. (Immediate samplers in shader code come decoded with the
//! translation.)

use std::sync::OnceLock;

use windows::Win32::Graphics::Direct3D12::*;

/// The fields both forms share.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Fields {
    /// Point 0, bilinear 1, anisotropic point 2, anisotropic bilinear 3.
    mag: u32,
    min: u32,
    /// None 0, point 1, linear 2.
    mip: u32,
    /// Plain 0, minimum 1, maximum 2.
    mode: u32,
    /// Host address modes.
    address: [u32; 3],
    anisotropy: u32,
    /// Host comparison function.
    compare: u32,
    min_lod: f32,
    max_lod: f32,
    bias: f32,
    border: [f32; 4],
}

impl Fields {
    fn host(&self) -> D3D12_SAMPLER_DESC {
        let linear = |f: u32| u32::from(f == 1 || f == 3);
        let aniso = self.mag >= 2 || self.min >= 2;
        // The console compares when the instruction says so, with the
        // sampler's function; the host needs a comparison sampler for that.
        // A sampler given a real test (less ... greater-or-equal) is one;
        // never, always and none are plain samplers.
        const LESS: u32 = 2;
        const GREATER_EQUAL: u32 = 7;
        let compares = (LESS..=GREATER_EQUAL).contains(&self.compare);
        let reduction = match self.mode {
            1 => 2,
            2 => 3,
            _ => u32::from(compares),
        };
        let filter = if aniso {
            0x55
        } else {
            linear(self.min) << 4 | linear(self.mag) << 2 | u32::from(self.mip == 2)
        };
        D3D12_SAMPLER_DESC {
            Filter: D3D12_FILTER((reduction << 7 | filter) as i32),
            AddressU: D3D12_TEXTURE_ADDRESS_MODE(self.address[0] as i32),
            AddressV: D3D12_TEXTURE_ADDRESS_MODE(self.address[1] as i32),
            AddressW: D3D12_TEXTURE_ADDRESS_MODE(self.address[2] as i32),
            MipLODBias: self.bias,
            MaxAnisotropy: if aniso {
                raised_anisotropy(reduction << 7 | filter, self.anisotropy).clamp(1, 16)
            } else {
                1
            },
            ComparisonFunc: D3D12_COMPARISON_FUNC(self.compare.max(1) as i32),
            BorderColor: self.border,
            MinLOD: self.min_lod,
            // Without a mip filter the console samples mip 0 only.
            MaxLOD: if self.mip == 0 {
                self.min_lod
            } else {
                self.max_lod
            },
        }
    }
}

/// `LARP_TEXTURE_BIAS`: `None` selects automatic upscaler softening
/// (`auto`, opt-in). Unset, `off`, `0` or an unknown value keep the title's
/// own sharp mip bias (`Some(0.0)`); a number 0 to 2 is a fixed softening.
/// (Default `off` after Victory Bogdy V2.5.0, GPL-3.0.)
fn texture_bias(value: Option<&str>) -> Option<f32> {
    let Some(value) = value.map(str::trim) else {
        return Some(0.0);
    };
    if value.eq_ignore_ascii_case("auto") {
        return None;
    }
    Some(
        value
            .parse::<f32>()
            .ok()
            .filter(|v| v.is_finite())
            .map_or(0.0, |v| v.clamp(0.0, 2.0)),
    )
}

/// `LARP_ANISO_16`: a sampler the title made anisotropic with a plain filter
/// (not comparison, minimum or maximum) filters with 16x. Unset, `1` or `on`:
/// raised; `0`, `off` or `false`: the title's own. Read once, at the first
/// sampler made. After Victory Bogdy V2.5.0's anisotropy floor (GPL-3.0).
fn raised_anisotropy(filter: u32, anisotropy: u32) -> u32 {
    static AT_LEAST: OnceLock<u32> = OnceLock::new();
    let at_least = *AT_LEAST.get_or_init(|| {
        let at_least = aniso_16(std::env::var("LARP_ANISO_16").ok().as_deref());
        tracing::info!(
            at_least,
            "samplers: plain anisotropic samplers filter with at least this (0: the title's own; LARP_ANISO_16)"
        );
        at_least
    });
    raised(filter, anisotropy, at_least)
}

/// The anisotropy floor `LARP_ANISO_16` asks for (0: off).
fn aniso_16(text: Option<&str>) -> u32 {
    match text.map(str::trim) {
        Some(t) if t == "0" || t.eq_ignore_ascii_case("off") || t.eq_ignore_ascii_case("false") => {
            0
        }
        _ => 16,
    }
}

/// [`raised_anisotropy`] for a given `at_least` (0: off).
fn raised(filter: u32, anisotropy: u32, at_least: u32) -> u32 {
    /// D3D12_FILTER_ANISOTROPIC and D3D12_FILTER_MIN_MAG_ANISOTROPIC_MIP_POINT, plain reduction.
    const PLAIN_ANISOTROPIC: [u32; 2] = [0x55, 0x54];
    if at_least == 0 || !PLAIN_ANISOTROPIC.contains(&filter) {
        return anisotropy;
    }
    anisotropy.max(at_least).min(16)
}

/// Ease by -log2(render / output) through Performance, then another
/// quarter level by Ultra Performance. The title encodes log2(scale) - 1
/// in the secondary field, which saturates at half resolution.
fn auto_offset(scale: f32, second: f32) -> f32 {
    let x = if scale > 0.2 && scale <= 1.0 {
        -scale.log2()
    } else {
        (-(second + 1.0)).max(0.0)
    };
    let offset = if x <= 1.0 {
        x
    } else {
        1.0 + (x - 1.0) * (0.25 / 0.585)
    };
    (offset * 100.0).round() / 100.0
}

/// Apply changes only when the title creates a sampler. Its shader-visible
/// descriptors may still be in use when the render scale changes.
fn upscaler_offset(second: f32) -> f32 {
    static OFFSET: OnceLock<Option<f32>> = OnceLock::new();
    let offset =
        OFFSET.get_or_init(|| texture_bias(std::env::var("LARP_TEXTURE_BIAS").ok().as_deref()));
    offset.unwrap_or_else(|| {
        // Query the active ratio on a fine grid to avoid 16-pixel rounding.
        // With the title's own upscaler, infer it from the bias instead.
        let scale = if crate::dlss::wanted() && crate::dlss::on() {
            const SIDE: i32 = 1 << 20;
            crate::dlss::render_size(SIDE, SIDE).0 as f32 / SIDE as f32
        } else {
            0.0
        };
        auto_offset(scale, second)
    })
}

fn level_bias(first: f32, second: f32, offset: impl FnOnce(f32) -> f32) -> f32 {
    let finite = |v: f32| if v.is_finite() { v } else { 0.0 };
    // LOD_BIAS_SEC is signed 1.4. Only negative values mark upscaler samplers.
    let mut second = finite(second).clamp(-2.0, 31.0 / 16.0);
    if second < 0.0 {
        second = (second + offset(second)).min(0.0);
    }
    (finite(first) + second).clamp(D3D12_MIP_LOD_BIAS_MIN, D3D12_MIP_LOD_BIAS_MAX)
}

/// The console's sampler description (27 words): flags, magnification,
/// minification, mip and depth filters, filter mode, three address modes,
/// minimum and maximum LOD, LOD bias, secondary bias, anisotropy, its bias
/// and threshold, comparison, border color, then tuning words.
pub(crate) fn console(words: &[u32; 27]) -> D3D12_SAMPLER_DESC {
    let f = |i: usize| f32::from_bits(words[i]);
    Fields {
        mag: words[1],
        min: words[2],
        mip: words[3],
        mode: words[5],
        address: [words[6], words[7], words[8]],
        min_lod: f(9),
        max_lod: f(10),
        bias: level_bias(f(11), f(12), upscaler_offset),
        anisotropy: words[13],
        compare: words[16],
        border: [f(17), f(18), f(19), f(20)],
    }
    .host()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn both_bias_words_reach_the_host_within_hardware_limits() {
        let mut words = [0; 27];
        words[11] = 0.5f32.to_bits();
        words[12] = 3.0f32.to_bits();
        assert_eq!(console(&words).MipLODBias, 0.5 + 31.0 / 16.0);
        let raw = |_| 0.0;
        assert_eq!(level_bias(0.5, -3.0, raw), -1.5);
        assert_eq!(level_bias(-15.0, -2.0, raw), D3D12_MIP_LOD_BIAS_MIN);
        assert_eq!(level_bias(15.0, 1.0, raw), D3D12_MIP_LOD_BIAS_MAX);
        for invalid in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
            assert_eq!(level_bias(invalid, -1.5, raw), -1.5);
            assert_eq!(level_bias(0.5, invalid, raw), 0.5);
        }
    }

    #[test]
    fn softening_only_reduces_negative_secondary_bias() {
        assert_eq!(texture_bias(Some("auto")), None);
        assert_eq!(texture_bias(Some(" AUTO ")), None);
        assert_eq!(texture_bias(Some(" OFF ")), Some(0.0));
        assert_eq!(texture_bias(Some("0")), Some(0.0));
        assert_eq!(texture_bias(Some("0.75")), Some(0.75));
        assert_eq!(texture_bias(Some("3")), Some(2.0));
        assert_eq!(level_bias(0.5, -1.5, |_| 0.75), -0.25);
        assert_eq!(level_bias(0.5, -0.5, |_| 2.0), 0.5);
        assert_eq!(level_bias(0.5, 0.5, |_| 2.0), 1.0);
        assert_eq!(auto_offset(1.0, -1.0), 0.0);
        assert_eq!(auto_offset(2.0 / 3.0, -1.585), 0.58);
        assert_eq!(auto_offset(0.5, -2.0), 1.0);
        assert_eq!(auto_offset(1.0 / 3.0, -2.0), 1.25);
        assert_eq!(auto_offset(0.0, -1.5), 0.5);
    }

    #[test]
    fn texture_bias_defaults_to_the_titles_sharp_bias() {
        // Unset or unknown: off (no softening), so upscaler samplers keep their bias.
        assert_eq!(texture_bias(None), Some(0.0));
        assert_eq!(texture_bias(Some("NaN")), Some(0.0));
        assert_eq!(texture_bias(Some("bogus")), Some(0.0));
        let off = texture_bias(None).unwrap();
        assert_eq!(level_bias(0.5, -1.5, |_| off), -1.0);
    }

    #[test]
    fn aniso_16_raises_only_plain_anisotropic_filters() {
        assert_eq!(aniso_16(None), 16);
        assert_eq!(aniso_16(Some("1")), 16);
        assert_eq!(aniso_16(Some(" ON ")), 16);
        assert_eq!(aniso_16(Some("0")), 0);
        assert_eq!(aniso_16(Some(" Off ")), 0);
        assert_eq!(aniso_16(Some("false")), 0);
        // Plain anisotropic (0x55, and mip point 0x54): raised to 16.
        assert_eq!(raised(0x55, 4, 16), 16);
        assert_eq!(raised(0x54, 1, 16), 16);
        assert_eq!(raised(0x55, 16, 16), 16);
        // Comparison, minimum and maximum reductions: untouched.
        for filter in [0x80 | 0x55, 0x100 | 0x55, 0x180 | 0x55, 0x80 | 0x54] {
            assert_eq!(raised(filter, 4, 16), 4, "{filter:#x}");
        }
        // Non-anisotropic filters, and the switch off: untouched.
        assert_eq!(raised(0x15, 4, 16), 4);
        assert_eq!(raised(0x55, 4, 0), 4);
    }
}
