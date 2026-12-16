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
                self.anisotropy.clamp(1, 16)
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

/// None selects automatic softening. Zero keeps the title's bias intact.
fn texture_bias(value: &str) -> Option<f32> {
    let value = value.trim();
    if value.eq_ignore_ascii_case("off") {
        return Some(0.0);
    }
    value
        .parse::<f32>()
        .ok()
        .filter(|v| v.is_finite())
        .map(|v| v.clamp(0.0, 2.0))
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
    let offset = OFFSET.get_or_init(|| {
        std::env::var("LARP_TEXTURE_BIAS")
            .ok()
            .and_then(|v| texture_bias(&v))
    });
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
        assert_eq!(texture_bias("auto"), None);
        assert_eq!(texture_bias("NaN"), None);
        assert_eq!(texture_bias(" OFF "), Some(0.0));
        assert_eq!(texture_bias("0"), Some(0.0));
        assert_eq!(texture_bias("0.75"), Some(0.75));
        assert_eq!(texture_bias("3"), Some(2.0));
        assert_eq!(level_bias(0.5, -1.5, |_| 0.75), -0.25);
        assert_eq!(level_bias(0.5, -0.5, |_| 2.0), 0.5);
        assert_eq!(level_bias(0.5, 0.5, |_| 2.0), 1.0);
        assert_eq!(auto_offset(1.0, -1.0), 0.0);
        assert_eq!(auto_offset(2.0 / 3.0, -1.585), 0.58);
        assert_eq!(auto_offset(0.5, -2.0), 1.0);
        assert_eq!(auto_offset(1.0 / 3.0, -2.0), 1.25);
        assert_eq!(auto_offset(0.0, -1.5), 0.5);
    }
}
