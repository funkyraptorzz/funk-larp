// 886e627be0526323, pixel: the title's interface drawn into the linear picture ahead of 6c948c6e56430fb7, its
// white at the layer's interface brightness while RenoDX is on.
//
// From sov87/hdr-larp (src/hdr_shaders, GPL-3.0-or-later). Used with LARP_RENODX alone. Not compared with the
// title's program on this host: no translation of it was at hand, only hdr-larp's reading of it.

#include "../view_heap_layout.hlsli"
#include "renodx_constants.hlsli"

cbuffer UserData : register(b0, space0) { uint4 ud[3]; };
ByteAddressBuffer _t252 : register(t252, space1);
SamplerState _s0 : register(s0, space0);

struct PSInput
{
    float4 pos : SV_Position;
    float4 col : COLOR0;
    float2 uv  : TEXCOORD0;
};

float safe_pow(float x, float e)
{
    return (x > 0.0f) ? pow(x, e) : 0.0f;
}

float srgb_to_linear(float x)
{
    if (x > 0.04045f)
    {
        return safe_pow((x + 0.055f) * 0.9478673339f, 2.4f);
    }
    return max(x, 0.0f) * 0.07739938051f;
}

float4 main(PSInput input) : SV_Target0
{
    rdx_load();
    uint tblA = ud[2].x;

    // 1. Sample UI texture at table A + 32
    uint src_slot = min(_t252.Load(min(((tblA + 32u) >> 5u) << 2u, 2147483584u)), NULL_SLOT);
    Texture2D<float4> src_tex = ResourceDescriptorHeap[src_slot];
    float4 src = src_tex.SampleLevel(_s0, input.uv, 0.0f);

    // 2. Load UI / dither CB at table A + 96
    uint cb2_w = _t252.Load(min(((tblA + 96u) >> 5u) << 2u, 2147483584u));
    bool cb2_hi = (cb2_w >> 31u) != 0u;
    uint cb2_slot = cb2_hi ? HEAP_VIEW_SLOT : min(cb2_w, NULL_SLOT);
    uint cb2_base = cb2_hi ? (cb2_w << 4u) : 0u;
    ByteAddressBuffer cb2 = ResourceDescriptorHeap[cb2_slot];

    uint4 row48 = cb2.Load4(min(cb2_base + 48u, 2147483584u));
    float alpha_gamma = asfloat(row48.x);
    bool is_srgb = (row48.y != 0u);

    // 3. Linearize SDR UI RGB
    float3 lin;
    if (is_srgb)
    {
        lin = float3(srgb_to_linear(src.r), srgb_to_linear(src.g), srgb_to_linear(src.b));
    }
    else
    {
        lin = float3(safe_pow(src.r, 2.2f), safe_pow(src.g, 2.2f), safe_pow(src.b, 2.2f));
    }

    // 4. Rec.709 (D65) -> ACEScg AP1 (D60), verified bit-exact against 886e627be0526323_t0.ll
    float3 ap1 = float3(
        0.613094199f * lin.r + 0.339519919f * lin.g + 0.047377747f * lin.b,
        0.070195645f * lin.r + 0.916357032f * lin.g + 0.013453233f * lin.b,
        0.020615599f * lin.r + 0.109569814f * lin.g + 0.869815656f * lin.b
    );
    float y = 0.2722287178f * ap1.r + 0.6740816832f * ap1.g + 0.05368952081f * ap1.b;

    // 5. Load calibration CB at table A + 64
    uint cb1_w = _t252.Load(min(((tblA + 64u) >> 5u) << 2u, 2147483584u));
    bool cb1_hi = (cb1_w >> 31u) != 0u;
    uint cb1_slot = cb1_hi ? HEAP_VIEW_SLOT : min(cb1_w, NULL_SLOT);
    uint cb1_base = cb1_hi ? (cb1_w << 4u) : 0u;
    ByteAddressBuffer cb1 = ResourceDescriptorHeap[cb1_slot];

    float pw_hi      = asfloat(cb1.Load4(min(cb1_base +  80u, 2147483584u))).x;
    float4 row96     = asfloat(cb1.Load4(min(cb1_base +  96u, 2147483584u)));
    float pw_lo      = row96.z;
    float knee_y     = row96.w;
    float black_pt   = asfloat(cb1.Load4(min(cb1_base + 112u, 2147483584u))).z;
    float gain       = asfloat(cb1.Load4(min(cb1_base + 128u, 2147483584u))).w;
    float contrast_s = asfloat(cb1.Load4(min(cb1_base + 144u, 2147483584u))).y;

    float t = (knee_y >= 0.999999f) ? 0.0f : saturate((y - knee_y) / (1.0f - knee_y));
    float ui_scale = pw_lo + (pw_hi - pw_lo) * (t * t * (3.0f - 2.0f * t));

    // The interface's white as the layer has it
    if ((rdx_active) && (rdx_ui_nits > 0.5f) && (ui_scale > 0.01f))
    {
        ui_scale = rdx_ui_nits;
    }

    float safe_gain = max(gain, 9.999999975e-07f);
    float3 out_rgb;
    if ((rdx_active) && (rdx_true_black))
    {
        // Synced with 6c948c6e cb1 bypass: 6c948c6e applies gain * src, yielding exact ap1 * ui_scale nits.
        // Guard small gain (fade-to-black) against FP16 RT +Inf overflow (which would flash 10,000 nits).
        out_rgb = (gain <= 1e-5f) ? float3(0.0f, 0.0f, 0.0f) : clamp(ap1 * (ui_scale / safe_gain), 0.0f, 65000.0f);
    }
    else
    {
        // Exact vanilla pre-inversion of 6c948c6e's black_pt + contrast_s + gain
        float safe_cs = max(contrast_s, 9.999999975e-07f);
        float safe_y = max(y, 9.999999975e-07f);
        float y_inv = (mad(ui_scale, y, -black_pt) / safe_cs + black_pt) / (safe_y * safe_gain);
        out_rgb = min(ap1 * y_inv, 65000.0f);
    }

    float out_a = (alpha_gamma == 0.0f) ? 1.0f : safe_pow(src.a, alpha_gamma);

    // 6. Optional blue-noise dither (cb2+32, cb2+80.w, table A + 0 Texture2DArray)
    uint4 dither_cfg = cb2.Load4(min(cb2_base + 32u, 2147483584u));
    if (dither_cfg.x != 0u)
    {
        uint frame_idx = cb2.Load4(min(cb2_base + 80u, 2147483584u)).w;
        int2 px = int2(uint2(input.pos.xy) & 63u);
        int slice = (dither_cfg.y != 0u) ? int(frame_idx & 31u) : 31;
        uint bn_slot = min(_t252.Load(min((tblA >> 5u) << 2u, 2147483584u)), NULL_SLOT);
        Texture2DArray<float4> bn_tex = ResourceDescriptorHeap[bn_slot];
        float n = mad(bn_tex.Load(int4(px, slice, 0)).x, 2.0f, -1.0f);
        if (dither_cfg.z != 0u)
        {
            float sgn = (n > 0.0f) ? 1.0f : ((n < 0.0f) ? -1.0f : 0.0f);
            n = (1.0f - sqrt(max(1.0f - abs(n), 0.0f))) * sgn;
        }
        out_rgb = mad(asfloat(dither_cfg.w), n, out_rgb);
    }

    return float4(out_rgb, out_a);
}
