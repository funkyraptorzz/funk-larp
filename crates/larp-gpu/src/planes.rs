//! The display planes of a present, drawn into the window's back buffer.
//!
//! The title hands the display one or two planes with each present
//! (`frame_end`): its back buffer, and, where its video settings ask for a
//! user interface of its own size (its Series S preset does), a second
//! back buffer that its HUD phase draws the whole interface into: start
//! screen, menus, map, HUD (`pass_rphase_hud_postfx_q`; with one plane it
//! draws the interface into a target of its own and lays that over its
//! back buffer itself). Each plane covers the whole screen (the placement
//! it passes is the constant 0, 0, 1, 1) whatever its size, and the
//! console's display lays them over each other.
//!
//! Here the window's back buffer is the screen: every plane is drawn over
//! all of it, stretched if it is of another size, the base plane as it is
//! and each other one, in the order the title gives them, blended over what
//! is there by its alpha. The blend takes the plane's colours as already
//! weighted by its alpha (one, one minus alpha): that is what blending
//! interface elements into a cleared target leaves in it.
//!
//! The base is the first plane, except under an HDR output mode with two
//! planes: there `frame_end` gives the interface first (sRGB, 8 bits) and
//! the scene second (HDR10 colour space, 10 bits), and the scene is the
//! base, the interface blended over it (`queue::base_plane`).
//!
//! Not read in the title: the blend its own one-plane path uses for the
//! same picture.

use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Mutex, OnceLock};

use windows::Win32::Foundation::RECT;
use windows::Win32::Graphics::Direct3D12::*;
use windows::Win32::Graphics::Dxgi::Common::*;

const SOURCE: &str = r#"
Texture2D<float4> plane : register(t0);
SamplerState stretch : register(s0);
cbuffer Params : register(b0) {
    float exposure_mul;
    float paper_white_nits;
    uint flags;
    float wb_r;
    float wb_g;
    float wb_b;
    float contrast;
    float saturation;
};
struct Corner {
    float4 at : SV_Position;
    float2 uv : TEXCOORD0;
};
Corner corner(uint i : SV_VertexID) {
    Corner c;
    c.uv = float2(float(i & 1), float(i >> 1)) * 2.0;
    c.at = float4(c.uv.x * 2.0 - 1.0, 1.0 - c.uv.y * 2.0, 0.0, 1.0);
    return c;
}
float3 pq_to_linear(float3 pq) {
    float3 p = pow(max(pq, 0.0), 1.0 / 78.84375);
    float3 num = max(p - 0.8359375, 0.0);
    float3 den = max(18.8515625 - 18.6875 * p, 1e-6);
    return pow(num / den, 1.0 / 0.1593017578125) * 10000.0;
}
float3 linear_to_pq(float3 nits) {
    float3 y = saturate(nits / 10000.0);
    float3 p = pow(y, 0.1593017578125);
    return pow((0.8359375 + 18.8515625 * p) / (1.0 + 18.6875 * p), 78.84375);
}
float3 apply_grade(float3 lin, bool do_grade) {
    lin *= exposure_mul;
    if (do_grade) {
        float3 wb = float3(wb_r, wb_g, wb_b);
        float3 balanced = lin * wb;
        float lum = dot(lin, float3(0.2126, 0.7152, 0.0722));
        float hi = saturate((lum - 0.85) / 0.35);
        lin = lerp(balanced, lin, hi * 0.55);
        if (contrast != 1.0) {
            lin = max(lin, 0.0);
            lin = 0.18 * pow(max(lin / 0.18, 1e-6), contrast);
        }
        if (saturation != 1.0) {
            float l = dot(lin, float3(0.2126, 0.7152, 0.0722));
            lin = max(lerp(float3(l, l, l), lin, saturation), 0.0);
        }
    }
    return lin;
}
// Weight each texel by the area covered by the output pixel so thin UI
// strokes survive downscaling. Keep the sampler path at native size and up.
float4 fetch(Texture2D<float4> t, float2 uv) {
    uint w, h;
    t.GetDimensions(w, h);
    float2 size = float2(w, h);
    float2 step = float2(abs(ddx(uv.x)), abs(ddy(uv.y))) * size;
    float4 result = 0.0;
    [branch] if (step.x <= 1.01 && step.y <= 1.01) {
        result = t.SampleLevel(stretch, uv, 0.0);
    } else {
        float2 lo = uv * size - 0.5 * step;
        float2 hi = lo + step;
        int2 first = int2(floor(lo));
        int2 last = min(int2(ceil(hi)) - 1, first + 7);
        int2 most = int2(w, h) - 1;
        float4 sum = 0.0;
        float total = 0.0;
        [loop] for (int y = first.y; y <= last.y; ++y) {
            float wy = max(min(hi.y, y + 1.0) - max(lo.y, float(y)), 0.0);
            [loop] for (int x = first.x; x <= last.x; ++x) {
                float wx = max(min(hi.x, x + 1.0) - max(lo.x, float(x)), 0.0);
                float k = wx * wy;
                sum += k * t.Load(int3(clamp(int2(x, y), int2(0, 0), most), 0));
                total += k;
            }
        }
        result = sum / max(total, 1e-6);
    }
    return result;
}
float4 texel(Corner c) : SV_Target {
    float4 col = fetch(plane, c.uv);
    // flags & 2: SDR UI plane over HDR10 PQ back buffer
    // (un-premultiply before sRGB->PQ, then re-premultiply: the plane blends ONE / INV_SRC_ALPHA)
    if ((flags & 2u) != 0u) {
        float alpha = saturate(col.a);
        float3 straight = col.rgb / max(alpha, 1e-4);
        float3 lin709 = pow(saturate(straight), 2.2);
        float3 lin2020 = float3(
            0.6274039 * lin709.r + 0.3292830 * lin709.g + 0.0433131 * lin709.b,
            0.0690973 * lin709.r + 0.9195404 * lin709.g + 0.0113623 * lin709.b,
            0.0163914 * lin709.r + 0.0880133 * lin709.g + 0.8955953 * lin709.b
        );
        col.rgb = linear_to_pq(lin2020 * paper_white_nits) * alpha;
        col.a = alpha;
        return col;
    }
    bool do_grade = (flags & 4u) != 0u;
    if (exposure_mul != 1.0 || do_grade) {
        if ((flags & 1u) != 0u) {
            float pw = max(paper_white_nits, 1.0);
            float3 lin = pq_to_linear(col.rgb) / pw;
            col.rgb = linear_to_pq(apply_grade(lin, do_grade) * pw);
        } else {
            float3 lin = pow(max(col.rgb, 0.0), 2.2);
            col.rgb = pow(saturate(apply_grade(lin, do_grade)), 1.0 / 2.2);
        }
    }
    return col;
}
"#;

/// Live exposure offset in EV (`LARP_EXPOSURE`, -2.0 to +2.0, 0.0 = off), stored as f32 bits.
static EXPOSURE_EV: AtomicU32 = AtomicU32::new(0);
/// Live color-grade preset: 0 = off, 1 = neutral, 2 = crisp natural, 3 = cool, 4 = vivid.
static COLOR_PRESET: AtomicU32 = AtomicU32::new(0);
/// Live additive temperature (-1.0..=1.0), tint (-0.5..=0.5), and multipliers for contrast/saturation (f32 bits).
static COLOR_TEMP: AtomicU32 = AtomicU32::new(0);
static COLOR_TINT: AtomicU32 = AtomicU32::new(0);
static COLOR_CONTRAST: AtomicU32 = AtomicU32::new(0x3F80_0000); // 1.0f32
static COLOR_SATURATION: AtomicU32 = AtomicU32::new(0x3F80_0000); // 1.0f32

/// Sets the live exposure offset in EV (clamped to `-2.0..=2.0`, 0.0 = off).
pub fn ask_exposure(ev: f64) {
    let clamped = if ev.is_finite() { (ev as f32).clamp(-2.0, 2.0) } else { 0.0 };
    EXPOSURE_EV.store(clamped.to_bits(), Ordering::Relaxed);
}

/// Sets the live color grading preset (0 = off, 1 = neutral, 2 = crisp natural, 3 = cool, 4 = vivid).
pub fn ask_color_preset(preset: u32) {
    COLOR_PRESET.store(preset.min(4), Ordering::Relaxed);
}

/// Sets live additive color temperature (-1.0 cooler .. +1.0 warmer).
pub fn ask_color_temperature(temp: f64) {
    let clamped = if temp.is_finite() { (temp as f32).clamp(-1.0, 1.0) } else { 0.0 };
    COLOR_TEMP.store(clamped.to_bits(), Ordering::Relaxed);
}

/// Sets live additive color tint (-0.5 magenta .. +0.5 green).
pub fn ask_color_tint(tint: f64) {
    let clamped = if tint.is_finite() { (tint as f32).clamp(-0.5, 0.5) } else { 0.0 };
    COLOR_TINT.store(clamped.to_bits(), Ordering::Relaxed);
}

/// Sets live contrast multiplier (0.5..=1.5, 1.0 = neutral).
pub fn ask_color_contrast(contrast: f64) {
    let clamped = if contrast.is_finite() { (contrast as f32).clamp(0.5, 1.5) } else { 1.0 };
    COLOR_CONTRAST.store(clamped.to_bits(), Ordering::Relaxed);
}

/// Sets live saturation multiplier (0.0..=2.0, 1.0 = neutral).
pub fn ask_color_saturation(saturation: f64) {
    let clamped = if saturation.is_finite() { (saturation as f32).clamp(0.0, 2.0) } else { 1.0 };
    COLOR_SATURATION.store(clamped.to_bits(), Ordering::Relaxed);
}

/// Effective color-grade parameters combining the preset with live user offsets:
/// `(wb_r, wb_g, wb_b, contrast, saturation, active)`.
fn effective_grade() -> ([f32; 3], f32, f32, bool) {
    let (pt, pi, pc, ps) = match COLOR_PRESET.load(Ordering::Relaxed) {
        1 => (-0.35f32, -0.15f32, 1.04f32, 1.05f32), // neutral (removes yellow/green haze)
        2 => (-0.45f32, -0.18f32, 1.07f32, 1.10f32), // crisp natural
        3 => (-0.60f32, -0.20f32, 1.06f32, 1.04f32), // cool
        4 => (-0.30f32, -0.12f32, 1.10f32, 1.22f32), // vivid
        _ => (0.0f32, 0.0f32, 1.0f32, 1.0f32),
    };
    let temp = (pt + f32::from_bits(COLOR_TEMP.load(Ordering::Relaxed))).clamp(-1.0, 1.0);
    let tint = (pi + f32::from_bits(COLOR_TINT.load(Ordering::Relaxed))).clamp(-0.5, 0.5);
    let contrast = (pc * f32::from_bits(COLOR_CONTRAST.load(Ordering::Relaxed))).clamp(0.5, 1.6);
    let saturation = (ps * f32::from_bits(COLOR_SATURATION.load(Ordering::Relaxed))).clamp(0.0, 2.0);
    let active = temp.abs() > 1e-4
        || tint.abs() > 1e-4
        || (contrast - 1.0).abs() > 1e-4
        || (saturation - 1.0).abs() > 1e-4;
    if !active {
        return ([1.0, 1.0, 1.0], 1.0, 1.0, false);
    }
    // Linear white-balance gains normalized to unit Rec.709 luminance.
    let r = (1.0 + 0.14 * temp - 0.08 * tint).max(0.5);
    let g = (1.0 + 0.04 * temp + 0.24 * tint).max(0.5);
    let b = (1.0 - 0.38 * temp - 0.08 * tint).max(0.5);
    let luma = (0.2126 * r + 0.7152 * g + 0.0722 * b).max(1e-4);
    ([r / luma, g / luma, b / luma], contrast, saturation, true)
}

/// Current exposure offset in EV.
pub fn exposure_ev() -> f32 {
    f32::from_bits(EXPOSURE_EV.load(Ordering::Relaxed))
}

/// Whether a non-zero exposure or color-grading adjustment is currently active.
pub(crate) fn exposure_active() -> bool {
    exposure_ev().abs() > 1e-4 || effective_grade().3
}

/// Status string for the color-grading rows in the F10 settings menu.
pub fn color_grade_status() -> String {
    let (wb, contrast, sat, active) = effective_grade();
    if !active {
        String::new()
    } else {
        format!(
            "active (RGB {:.2}/{:.2}/{:.2}, contrast {:.2}x, sat {:.2}x)",
            wb[0], wb[1], wb[2], contrast, sat
        )
    }
}

/// Status string for the F10 settings menu.
pub fn exposure_status() -> String {
    let ev = exposure_ev();
    if ev.abs() <= 1e-4 {
        String::new()
    } else {
        let sign_ev = format!("{ev:+.2}");
        let mul = format!("{:.2}", ev.exp2());
        larp_core::i18n::format("status.exposure_active", &[&sign_ev, &mul])
    }
}

/// Views of planes, in a heap of ours used as a ring: a view lasts until
/// its list has run, and a present records one for each plane it draws.
const VIEWS: u32 = 64;

/// What the planes are drawn with: the heap of their views, the root
/// signature, and a pipeline for each back buffer format, blending or not
/// (`None`: the host refused).
struct Pass {
    views: ID3D12DescriptorHeap,
    cpu: usize,
    gpu: u64,
    step: u32,
    next: AtomicU32,
    root: ID3D12RootSignature,
    made: Mutex<Vec<(i32, bool, Option<ID3D12PipelineState>)>>,
}

// SAFETY: D3D12 objects are free-threaded.
unsafe impl Send for Pass {}
// SAFETY: as above.
unsafe impl Sync for Pass {}

fn pass(device: &ID3D12Device) -> Option<&'static Pass> {
    static PASS: OnceLock<Option<Pass>> = OnceLock::new();
    PASS.get_or_init(|| match Pass::new(device) {
        Ok(pass) => Some(pass),
        Err(e) => {
            tracing::warn!(error = %e, "present planes: nothing to draw them with, only the first is shown, if it has the window's size");
            None
        }
    })
    .as_ref()
}

impl Pass {
    fn new(device: &ID3D12Device) -> windows::core::Result<Pass> {
        let kind = D3D12_DESCRIPTOR_HEAP_TYPE_CBV_SRV_UAV;
        let range = D3D12_DESCRIPTOR_RANGE {
            RangeType: D3D12_DESCRIPTOR_RANGE_TYPE_SRV,
            NumDescriptors: 1,
            BaseShaderRegister: 0,
            RegisterSpace: 0,
            OffsetInDescriptorsFromTableStart: D3D12_DESCRIPTOR_RANGE_OFFSET_APPEND,
        };
        let params = [
            D3D12_ROOT_PARAMETER {
                ParameterType: D3D12_ROOT_PARAMETER_TYPE_DESCRIPTOR_TABLE,
                Anonymous: D3D12_ROOT_PARAMETER_0 {
                    DescriptorTable: D3D12_ROOT_DESCRIPTOR_TABLE { NumDescriptorRanges: 1, pDescriptorRanges: &range },
                },
                ShaderVisibility: D3D12_SHADER_VISIBILITY_PIXEL,
            },
            D3D12_ROOT_PARAMETER {
                ParameterType: D3D12_ROOT_PARAMETER_TYPE_32BIT_CONSTANTS,
                Anonymous: D3D12_ROOT_PARAMETER_0 {
                    Constants: D3D12_ROOT_CONSTANTS {
                        ShaderRegister: 0,
                        RegisterSpace: 0,
                        Num32BitValues: 8,
                    },
                },
                ShaderVisibility: D3D12_SHADER_VISIBILITY_PIXEL,
            },
        ];
        let sampler = D3D12_STATIC_SAMPLER_DESC {
            Filter: D3D12_FILTER_MIN_MAG_MIP_LINEAR,
            AddressU: D3D12_TEXTURE_ADDRESS_MODE_CLAMP,
            AddressV: D3D12_TEXTURE_ADDRESS_MODE_CLAMP,
            AddressW: D3D12_TEXTURE_ADDRESS_MODE_CLAMP,
            ComparisonFunc: D3D12_COMPARISON_FUNC_NEVER,
            MaxLOD: f32::MAX,
            ShaderRegister: 0,
            RegisterSpace: 0,
            ShaderVisibility: D3D12_SHADER_VISIBILITY_PIXEL,
            ..Default::default()
        };
        let desc = D3D12_ROOT_SIGNATURE_DESC {
            NumParameters: params.len() as u32,
            pParameters: params.as_ptr(),
            NumStaticSamplers: 1,
            pStaticSamplers: &sampler,
            Flags: D3D12_ROOT_SIGNATURE_FLAG_NONE,
        };
        // SAFETY: the description points at the live parameter, range and
        // sampler; the blob's bytes are used before it is dropped; plain
        // heap creation and queries.
        unsafe {
            let mut blob: Option<windows::Win32::Graphics::Direct3D::ID3DBlob> = None;
            D3D12SerializeRootSignature(&desc, D3D_ROOT_SIGNATURE_VERSION_1, &mut blob, None)?;
            let blob = blob.ok_or_else(windows::core::Error::empty)?;
            let bytes = std::slice::from_raw_parts(blob.GetBufferPointer().cast::<u8>(), blob.GetBufferSize());
            let root: ID3D12RootSignature = device.CreateRootSignature(0, bytes)?;
            let views: ID3D12DescriptorHeap = device.CreateDescriptorHeap(&D3D12_DESCRIPTOR_HEAP_DESC {
                Type: kind,
                NumDescriptors: VIEWS,
                Flags: D3D12_DESCRIPTOR_HEAP_FLAG_SHADER_VISIBLE,
                NodeMask: 0,
            })?;
            Ok(Pass {
                cpu: views.GetCPUDescriptorHandleForHeapStart().ptr,
                gpu: views.GetGPUDescriptorHandleForHeapStart().ptr,
                step: device.GetDescriptorHandleIncrementSize(kind),
                views,
                next: AtomicU32::new(0),
                root,
                made: Mutex::default(),
            })
        }
    }

    /// The pipeline that draws into a target of `format`, blending over it
    /// (`blend`) or not.
    fn pipeline(&self, device: &ID3D12Device, format: DXGI_FORMAT, blend: bool) -> Option<ID3D12PipelineState> {
        let mut made = self.made.lock().unwrap_or_else(|e| e.into_inner());
        if let Some((_, _, pipeline)) = made.iter().find(|m| (m.0, m.1) == (format.0, blend)) {
            return pipeline.clone();
        }
        let pipeline = match self.make(device, format, blend) {
            Ok(pipeline) => Some(pipeline),
            Err(e) => {
                tracing::warn!(error = %e, format = format.0, blend, "present planes: no pipeline to draw one, it is not shown");
                None
            }
        };
        made.push((format.0, blend, pipeline.clone()));
        pipeline
    }

    fn make(&self, device: &ID3D12Device, format: DXGI_FORMAT, blend: bool) -> windows::core::Result<ID3D12PipelineState> {
        use windows::core::s;
        let vs = crate::host::compile(SOURCE, s!("corner"), s!("vs_5_1"))?;
        let ps = crate::host::compile(SOURCE, s!("texel"), s!("ps_5_1"))?;
        let code = |bytes: &[u8]| D3D12_SHADER_BYTECODE { pShaderBytecode: bytes.as_ptr().cast(), BytecodeLength: bytes.len() };
        let mut blending = D3D12_BLEND_DESC::default();
        blending.RenderTarget[0] = D3D12_RENDER_TARGET_BLEND_DESC {
            BlendEnable: blend.into(),
            SrcBlend: D3D12_BLEND_ONE,
            DestBlend: D3D12_BLEND_INV_SRC_ALPHA,
            BlendOp: D3D12_BLEND_OP_ADD,
            SrcBlendAlpha: D3D12_BLEND_ONE,
            DestBlendAlpha: D3D12_BLEND_INV_SRC_ALPHA,
            BlendOpAlpha: D3D12_BLEND_OP_ADD,
            LogicOp: D3D12_LOGIC_OP_NOOP,
            RenderTargetWriteMask: D3D12_COLOR_WRITE_ENABLE_ALL.0 as u8,
            ..Default::default()
        };
        let mut targets = [DXGI_FORMAT_UNKNOWN; 8];
        targets[0] = format;
        // SAFETY: the description points at live data through the call.
        unsafe {
            let desc = D3D12_GRAPHICS_PIPELINE_STATE_DESC {
                pRootSignature: std::mem::transmute_copy(&self.root),
                VS: code(&vs[..]),
                PS: code(&ps[..]),
                BlendState: blending,
                SampleMask: u32::MAX,
                RasterizerState: D3D12_RASTERIZER_DESC {
                    FillMode: D3D12_FILL_MODE_SOLID,
                    CullMode: D3D12_CULL_MODE_NONE,
                    DepthClipEnable: true.into(),
                    ..Default::default()
                },
                PrimitiveTopologyType: D3D12_PRIMITIVE_TOPOLOGY_TYPE_TRIANGLE,
                NumRenderTargets: 1,
                RTVFormats: targets,
                SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
                ..Default::default()
            };
            device.CreateGraphicsPipelineState(&desc)
        }
    }
}

/// Records into `list`, a list of the layer's own, the draw of `plane`
/// over all of `back`: `back` a render target of `size` and `format`,
/// `plane` readable by pixel shaders and viewed as `viewed`; blended over
/// what `back` holds (`blend`) or in place of it. The draw sets the list's
/// descriptor heap, root signature, pipeline, target, viewport, scissor
/// and topology and puts none of them back. False if nothing was drawn.
/// Computes an aspect-preserving viewport inside `buf` (`[buf_w, buf_h]`) for a window
/// client size `win` (`[win_w, win_h]`) so DWM's stretch onto 16:10 (`1920x1200`),
/// 21:9 (`3440x1440`), or 32:9 (`5120x1440`) monitors produces unstretched square pixels
/// with black letterbox/pillarbox bars (Issue #22). Returns `None` when the aspect ratio
/// already matches within 1% (all 16:9 monitors) or when `LARP_STRETCH=1` is set.
fn aspect_viewport_for(buf: [u32; 2], win: [u32; 2]) -> Option<D3D12_VIEWPORT> {
    if buf[0] == 0 || buf[1] == 0 || win[0] == 0 || win[1] == 0 {
        return None;
    }
    let buf_ar = buf[0] as f32 / buf[1] as f32;
    let win_ar = win[0] as f32 / win[1] as f32;
    if (win_ar - buf_ar).abs() / buf_ar < 0.01 {
        return None;
    }
    let (bw, bh) = (buf[0] as f32, buf[1] as f32);
    let (x, y, w, h) = if win_ar < buf_ar {
        // Taller monitor (e.g. 1920x1200 16:10): letterbox top & bottom.
        let h = bh * (win_ar / buf_ar);
        (0.0, (bh - h) * 0.5, bw, h)
    } else {
        // Wider monitor (e.g. 3440x1440 21:9, 5120x1440 32:9): pillarbox left & right.
        let w = bw * (buf_ar / win_ar);
        ((bw - w) * 0.5, 0.0, w, bh)
    };
    Some(D3D12_VIEWPORT {
        TopLeftX: x,
        TopLeftY: y,
        Width: w,
        Height: h,
        MinDepth: 0.0,
        MaxDepth: 1.0,
    })
}

fn stretch() -> bool {
    static STRETCH: OnceLock<bool> = OnceLock::new();
    *STRETCH.get_or_init(|| std::env::var("LARP_STRETCH").is_ok_and(|v| v.trim() == "1"))
}

/// Where a picture of size `buf` shows in a window of client size `client`, as
/// `[left, top, width, height]` shares of it: all of it, or what the bars of
/// [`aspect_viewport`] leave.
pub fn picture_area(client: [u32; 2], buf: (u32, u32)) -> [f32; 4] {
    picture_area_for(client, buf, stretch())
}

fn picture_area_for(client: [u32; 2], buf: (u32, u32), stretch: bool) -> [f32; 4] {
    let (bw, bh) = (buf.0 as f32, buf.1 as f32);
    match (!stretch).then(|| aspect_viewport_for([buf.0, buf.1], client)).flatten() {
        Some(v) => [v.TopLeftX / bw, v.TopLeftY / bh, v.Width / bw, v.Height / bh],
        None => [0.0, 0.0, 1.0, 1.0],
    }
}

/// Where the title's interface shows in that window with a native `output`:
/// the picture and, in it, the centred 16:9 when the title lays its interface
/// out on a 16:9 `stage`.
pub fn interface_area(client: [u32; 2], output: (u32, u32), stage: (u32, u32)) -> [f32; 4] {
    interface_area_for(client, output, stage, stretch())
}

fn interface_area_for(client: [u32; 2], output: (u32, u32), stage: (u32, u32), stretch: bool) -> [f32; 4] {
    let mut area = picture_area_for(client, output, stretch);
    if output.0 == 0 || output.1 == 0 || u64::from(stage.0) * 9 != u64::from(stage.1) * 16 {
        return area;
    }
    // The 16:9 interface's width over the output's: under 1 on ultrawide
    // (bars beside it), over 1 on 16:10 (bars above and below).
    let share = output.1 as f32 * 16.0 / 9.0 / output.0 as f32;
    if share < 1.0 {
        area[0] += area[2] * (1.0 - share) * 0.5;
        area[2] *= share;
    } else if share > 1.0 {
        area[1] += area[3] * (1.0 - 1.0 / share) * 0.5;
        area[3] /= share;
    }
    area
}

/// Where a `stage`-shaped plane lies in a picture of size `output`, as
/// `[left, top, width, height]` shares of it: as large as fits at the
/// stage's aspect, centred.
pub fn fit_area(output: (u32, u32), stage: (u32, u32)) -> [f32; 4] {
    let (ow, oh, sw, sh) = (u64::from(output.0), u64::from(output.1), u64::from(stage.0), u64::from(stage.1));
    if ow == 0 || oh == 0 || sw == 0 || sh == 0 {
        return [0.0, 0.0, 1.0, 1.0];
    }
    if ow * sh > oh * sw {
        // The output is wider: bars beside the plane.
        let width = (oh * sw) as f32 / (ow * sh) as f32;
        [(1.0 - width) * 0.5, 0.0, width, 1.0]
    } else {
        let height = (ow * sh) as f32 / (oh * sw) as f32;
        [0.0, (1.0 - height) * 0.5, 1.0, height]
    }
}

pub(crate) fn aspect_viewport(buf: [u32; 2]) -> Option<D3D12_VIEWPORT> {
    if stretch() {
        return None;
    }
    let win = crate::host::shown_client_size()?;
    aspect_viewport_for(buf, win)
}

pub(crate) fn record(
    host: &crate::host::Host,
    list: &ID3D12GraphicsCommandList,
    back: &ID3D12Resource,
    size: [u32; 2],
    format: DXGI_FORMAT,
    plane: &ID3D12Resource,
    viewed: DXGI_FORMAT,
    blend: bool,
) -> bool {
    let Some(pass) = pass(&host.device) else { return false };
    let Some(pipeline) = pass.pipeline(&host.device, format, blend) else { return false };
    let slot = pass.next.fetch_add(1, Ordering::Relaxed) % VIEWS;
    let view = D3D12_SHADER_RESOURCE_VIEW_DESC {
        Format: viewed,
        ViewDimension: D3D12_SRV_DIMENSION_TEXTURE2D,
        Shader4ComponentMapping: D3D12_DEFAULT_SHADER_4_COMPONENT_MAPPING,
        Anonymous: D3D12_SHADER_RESOURCE_VIEW_DESC_0 {
            Texture2D: D3D12_TEX2D_SRV { MostDetailedMip: 0, MipLevels: 1, ..Default::default() },
        },
    };
    let cpu = D3D12_CPU_DESCRIPTOR_HANDLE { ptr: pass.cpu + (slot * pass.step) as usize };
    let gpu = D3D12_GPU_DESCRIPTOR_HANDLE { ptr: pass.gpu + u64::from(slot * pass.step) };
    let target = host.rtv(0, Some(back), None);
    // SAFETY: an open list; a slot of our heap; live resources and objects
    // (the pass's own live as long as the process).
    unsafe {
        host.device.CreateShaderResourceView(plane, Some(&view), cpu);
        crate::shows::wrote(cpu, Some(plane), "as a pass's view of a plane");
        list.SetDescriptorHeaps(&[Some(pass.views.clone())]);
        list.SetGraphicsRootSignature(&pass.root);
        list.SetPipelineState(&pipeline);
        list.SetGraphicsRootDescriptorTable(0, gpu);
        let hdr = crate::hdr::hdr_active();
        let exposure_mul = if blend { 1.0f32 } else { exposure_ev().exp2() };
        let (wb, contrast, saturation, grade_on) = if blend {
            ([1.0, 1.0, 1.0], 1.0, 1.0, false)
        } else {
            effective_grade()
        };
        // A blended plane is the title's interface.
        let paper_white = if blend { crate::hdr::ui_white() } else { crate::hdr::paper_white() };
        let mut flags: u32 = if hdr && blend {
            2
        } else if hdr {
            1
        } else {
            0
        };
        if grade_on {
            flags |= 4;
        }
        let constants = [
            exposure_mul.to_bits(),
            paper_white.to_bits(),
            flags,
            wb[0].to_bits(),
            wb[1].to_bits(),
            wb[2].to_bits(),
            contrast.to_bits(),
            saturation.to_bits(),
        ];
        list.SetGraphicsRoot32BitConstants(1, constants.len() as u32, constants.as_ptr().cast(), 0);
        let window_viewport = aspect_viewport(size);
        let mut vp = window_viewport.unwrap_or(D3D12_VIEWPORT {
            TopLeftX: 0.0,
            TopLeftY: 0.0,
            Width: size[0] as f32,
            Height: size[1] as f32,
            MinDepth: 0.0,
            MaxDepth: 1.0,
        });
        if blend && !crate::hud_layout::active()
            && larp_core::NATIVE_OUTPUT.get() == Some(&(size[0], size[1])) {
            let source = plane.GetDesc();
            if source.Height > 0 && source.Width * 9 == u64::from(source.Height) * 16 {
                // Bars beside it on 21:9 / 32:9, above and below on 16:10
                // (so menus aren't cropped).
                let [left, top, width, height] = fit_area((size[0], size[1]), (16, 9));
                vp.TopLeftX += vp.Width * left;
                vp.TopLeftY += vp.Height * top;
                vp.Width *= width;
                vp.Height *= height;
            }
        }
        if !blend && window_viewport.is_some() {
            list.ClearRenderTargetView(target, &[0.0, 0.0, 0.0, 1.0], None);
        }
        list.OMSetRenderTargets(1, Some(&target), false, None);
        list.RSSetViewports(&[vp]);
        list.RSSetScissorRects(&[RECT { left: 0, top: 0, right: size[0] as i32, bottom: size[1] as i32 }]);
        list.IASetPrimitiveTopology(windows::Win32::Graphics::Direct3D::D3D_PRIMITIVE_TOPOLOGY(4));
        list.DrawInstanced(3, 1, 0, 0);
    }
    true
}

/// Ring of render-target copies used to apply exposure/color grading to the
/// Streamline HUD-less buffer so real and generated frames match bit-for-bit.
struct GradedHudless {
    size: [u32; 2],
    format: i32,
    next: usize,
    textures: Vec<ID3D12Resource>,
}

static GRADED_HUDLESS: Mutex<Option<GradedHudless>> = Mutex::new(None);

/// Draws `raw_hudless` (assumed in `HUDLESS_REST`, `0xC0`) through the exact
/// same exposure & color-grading pass into an internal ring texture and returns
/// that texture in `HUDLESS_REST` for `slfg::before_present`.
pub(crate) fn grade_hudless(
    host: &crate::host::Host,
    list: &ID3D12GraphicsCommandList,
    size: [u32; 2],
    format: DXGI_FORMAT,
    raw_hudless: &ID3D12Resource,
) -> Option<ID3D12Resource> {
    const RING: usize = 8;
    let dst = {
        let mut ring = GRADED_HUDLESS.lock().unwrap_or_else(|e| e.into_inner());
        let needs_new = ring
            .as_ref()
            .is_none_or(|r| r.size != size || r.format != format.0 || r.textures.len() < RING);
        if needs_new {
            let heap = D3D12_HEAP_PROPERTIES {
                Type: D3D12_HEAP_TYPE_DEFAULT,
                ..Default::default()
            };
            let desc = D3D12_RESOURCE_DESC {
                Dimension: D3D12_RESOURCE_DIMENSION_TEXTURE2D,
                Width: u64::from(size[0]),
                Height: size[1],
                DepthOrArraySize: 1,
                MipLevels: 1,
                Format: format,
                SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
                Flags: D3D12_RESOURCE_FLAG_ALLOW_RENDER_TARGET,
                ..Default::default()
            };
            let mut textures = Vec::with_capacity(RING);
            for _ in 0..RING {
                let mut res: Option<ID3D12Resource> = None;
                // SAFETY: plain default-heap 2D render-target texture creation.
                let ok = unsafe {
                    host.device.CreateCommittedResource(
                        &heap,
                        D3D12_HEAP_FLAG_NONE,
                        &desc,
                        crate::hudless::HUDLESS_REST,
                        None,
                        &mut res,
                    )
                };
                if ok.is_err() {
                    return None;
                }
                textures.push(res?);
            }
            *ring = Some(GradedHudless { size, format: format.0, next: 0, textures });
        }
        let r = ring.as_mut()?;
        let slot = r.next % r.textures.len();
        r.next = r.next.wrapping_add(1);
        r.textures[slot].clone()
    };
    let barrier = |before, after| D3D12_RESOURCE_BARRIER {
        Type: D3D12_RESOURCE_BARRIER_TYPE_TRANSITION,
        Flags: D3D12_RESOURCE_BARRIER_FLAG_NONE,
        Anonymous: D3D12_RESOURCE_BARRIER_0 {
            Transition: std::mem::ManuallyDrop::new(D3D12_RESOURCE_TRANSITION_BARRIER {
                pResource: unsafe { std::mem::transmute_copy(&dst) },
                Subresource: D3D12_RESOURCE_BARRIER_ALL_SUBRESOURCES,
                StateBefore: before,
                StateAfter: after,
            }),
        },
    };
    // SAFETY: `dst` starts and ends in `HUDLESS_REST`; `raw_hudless` is already in `HUDLESS_REST`.
    unsafe {
        list.ResourceBarrier(&[barrier(crate::hudless::HUDLESS_REST, D3D12_RESOURCE_STATE_RENDER_TARGET)]);
    }
    let ok = record(host, list, &dst, size, format, raw_hudless, format, false);
    unsafe {
        list.ResourceBarrier(&[barrier(D3D12_RESOURCE_STATE_RENDER_TARGET, crate::hudless::HUDLESS_REST)]);
    }
    ok.then_some(dst)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn area_filter_compiles_for_the_plane_pixel_shader() {
        use windows::core::s;
        crate::host::compile(SOURCE, s!("texel"), s!("ps_5_1")).expect("plane pixel shader");
    }

    fn near(a: [f32; 4], b: [f32; 4]) -> bool {
        a.iter().zip(b).all(|(a, b)| (a - b).abs() < 1e-5)
    }

    #[test]
    fn the_interface_area_of_a_native_output() {
        let centred = (3840, 2160);
        // 32:9 and 21:9, a 16:9 stage: the middle 2560 of 5120 and of 3440.
        assert!(near(interface_area_for([5120, 1440], (5120, 1440), centred, false), [0.25, 0.0, 0.5, 1.0]));
        assert!(near(
            interface_area_for([3440, 1440], (3440, 1440), centred, false),
            [440.0 / 3440.0, 0.0, 2560.0 / 3440.0, 1.0]
        ));
        // Screen edges: the stage has the output's aspect.
        assert!(near(interface_area_for([5120, 1440], (5120, 1440), (7680, 2160), false), [0.0, 0.0, 1.0, 1.0]));
        assert!(near(interface_area_for([3440, 1440], (3440, 1440), (5160, 2160), false), [0.0, 0.0, 1.0, 1.0]));
        // 16:10: bars above and below.
        assert!(near(interface_area_for([1920, 1200], (1920, 1200), centred, false), [0.0, 0.05, 1.0, 0.9]));
        // 16:9 is the whole window.
        assert!(near(interface_area_for([2560, 1440], (2560, 1440), centred, false), [0.0, 0.0, 1.0, 1.0]));
        // A 21:9 picture with bars in a 32:9 window.
        assert!(near(interface_area_for([5120, 1440], (3440, 1440), centred, false), [0.25, 0.0, 0.5, 1.0]));
        // Zero output dimensions guard.
        assert!(near(interface_area_for([1920, 1080], (0, 1080), centred, false), [0.0, 0.0, 1.0, 1.0]));
        assert!(near(interface_area_for([1920, 1080], (1920, 0), centred, false), [0.0, 0.0, 1.0, 1.0]));
    }

    #[test]
    fn the_interface_fits_custom_outputs_to_a_pixel() {
        // Output, then the 16:9 interface's rectangle in output pixels.
        for (output, want) in [
            ((1920, 1080), [0.0, 0.0, 1920.0, 1080.0]),
            ((3000, 1250), [3500.0 / 9.0, 0.0, 20000.0 / 9.0, 1250.0]),
            ((3440, 1440), [440.0, 0.0, 2560.0, 1440.0]),
            ((5120, 1440), [1280.0, 0.0, 2560.0, 1440.0]),
            ((2880, 1800), [0.0, 90.0, 2880.0, 1620.0]),
        ] {
            let (w, h) = (output.0 as f32, output.1 as f32);
            // A client of the output's own pixels, at 100% and at 150%.
            for client in [[output.0, output.1], [output.0 * 3 / 2, output.1 * 3 / 2]] {
                let a = interface_area_for(client, output, (3840, 2160), false);
                let got = [a[0] * w, a[1] * h, a[2] * w, a[3] * h];
                assert!(got.iter().zip(want).all(|(g, x)| (g - x).abs() < 1.0), "{output:?} {got:?}");
            }
            let a = fit_area(output, (16, 9));
            let got = [a[0] * w, a[1] * h, a[2] * w, a[3] * h];
            assert!(got.iter().zip(want).all(|(g, x)| (g - x).abs() < 1.0), "{output:?} {got:?}");
        }
    }

    #[test]
    fn the_picture_area_leaves_out_the_bars() {
        let buf = (3840, 2160);
        assert!(near(picture_area_for([5120, 1440], buf, false), [0.25, 0.0, 0.5, 1.0]));
        assert!(near(picture_area_for([1920, 1200], buf, false), [0.0, 0.05, 1.0, 0.9]));
        assert!(near(picture_area_for([5120, 1440], buf, true), [0.0, 0.0, 1.0, 1.0]));
    }

    #[test]
    fn aspect_viewport_matches_16_9_and_letterboxes_16_10_and_21_9() {
        assert!(aspect_viewport_for([3840, 2160], [1920, 1080]).is_none());
        assert!(aspect_viewport_for([3840, 2160], [2560, 1440]).is_none());
        // 1920x1200 (16:10): letterboxed vertically so displayed image is 1920x1080
        let vp = aspect_viewport_for([3840, 2160], [1920, 1200]).unwrap();
        assert_eq!(vp.TopLeftX, 0.0);
        assert!((vp.Height - 1944.0).abs() < 0.5);
        assert!((vp.TopLeftY - 108.0).abs() < 0.5);
        // 3440x1440 (21:9): pillarboxed horizontally so displayed image is 2560x1440
        let uw = aspect_viewport_for([3840, 2160], [3440, 1440]).unwrap();
        assert_eq!(uw.TopLeftY, 0.0);
        assert!((uw.Width - 2857.67).abs() < 1.0);
    }

    #[test]
    fn color_grade_neutral_boosts_blue_and_preserves_luma() {
        ask_color_preset(0);
        ask_color_temperature(0.0);
        ask_color_tint(0.0);
        ask_color_contrast(1.0);
        ask_color_saturation(1.0);
        assert!(!effective_grade().3);

        ask_color_preset(1); // neutral
        let (wb, contrast, sat, active) = effective_grade();
        assert!(active);
        assert!(wb[2] > 1.10 && wb[1] < 1.0, "expected blue boost and slight green trim, got {wb:?}");
        let luma = 0.2126 * wb[0] + 0.7152 * wb[1] + 0.0722 * wb[2];
        assert!((luma - 1.0).abs() < 1e-4, "white balance must preserve luminance: {luma}");
        assert!(contrast > 1.0 && sat > 1.0);

        ask_color_preset(0);
    }
}
