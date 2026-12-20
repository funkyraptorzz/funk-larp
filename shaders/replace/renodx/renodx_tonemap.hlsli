// The RenoDX tone mappers and OKLab grading of hdr-larp, in linear AP1 with 1.0 the paper white.
//
// From sov87/hdr-larp (src/hdr_shaders, GPL-3.0-or-later), which builds on RenoDX by Carlos Lopez
// (clshortfuse/renodx, MIT); see CREDITS.md. Left out: ACES, DICE, Reinhard and PsychoV35.

#ifndef RENODX_TONEMAP_INCLUDED
#define RENODX_TONEMAP_INCLUDED

#include "renodx_constants.hlsli"

static const float3 RDX_AP1_LUMA = float3(0.272228718f, 0.674081683f, 0.0536895208f);

// Legacy multiply (0 * Inf = 0, matching console v_mul_legacy_f32 for reverse-Z sky depth = +Inf)
float rdx_mul_legacy(float a, float b)
{
    return (a == 0.0f || b == 0.0f) ? 0.0f : (a * b);
}

float rdx_luma(float3 c)
{
    return dot(c, RDX_AP1_LUMA);
}

// Sanitize NaN -> 0 and +Inf -> 65504 so +Inf / +Inf never produces NaN black pixels
float3 rdx_sanitize(float3 c)
{
    c.x = isnan(c.x) ? 0.0f : clamp(c.x, 0.0f, 65504.0f);
    c.y = isnan(c.y) ? 0.0f : clamp(c.y, 0.0f, 65504.0f);
    c.z = isnan(c.z) ? 0.0f : clamp(c.z, 0.0f, 65504.0f);
    return c;
}

float rdx_signed_cbrt(float x)
{
    float ax = abs(x);
    float r = (ax > 0.0f) ? pow(ax, 0.333333343f) : 0.0f;
    return (x < 0.0f) ? -r : r;
}

// Exact ACEScg AP1 (D60) <-> OKLab (via Bradford D60->D65 + Ottosson OKLMS, row-normalized white=(1,1,1))
float3 rdx_ap1_to_oklab(float3 c)
{
    float l = 0.631763151f * c.r + 0.348899492f * c.g + 0.019337357f * c.b;
    float m = 0.270062909f * c.r + 0.630934422f * c.g + 0.099002669f * c.b;
    float s = 0.098742879f * c.r + 0.185232579f * c.g + 0.716024542f * c.b;

    float l_ = rdx_signed_cbrt(l);
    float m_ = rdx_signed_cbrt(m);
    float s_ = rdx_signed_cbrt(s);

    return float3(
        0.2104542553f * l_ + 0.7936177850f * m_ - 0.0040720468f * s_,
        1.9779984951f * l_ - 2.4285922050f * m_ + 0.4505937099f * s_,
        0.0259040371f * l_ + 0.7827717662f * m_ - 0.8086757660f * s_
    );
}

float3 rdx_oklab_to_ap1(float3 lab)
{
    float l_ = lab.x + 0.396337792f * lab.y + 0.215803758f * lab.z;
    float m_ = lab.x - 0.105561342f * lab.y - 0.063854175f * lab.z;
    float s_ = lab.x - 0.089484182f * lab.y - 1.291485538f * lab.z;

    float l = l_ * l_ * l_;
    float m = m_ * m_ * m_;
    float s = s_ * s_ * s_;

    return float3(
         2.068575889f * l - 1.175202699f * m + 0.106626810f * s,
        -0.876232537f * l + 2.149817663f * m - 0.273585126f * s,
        -0.058587834f * l - 0.394083380f * m + 1.452671214f * s
    );
}

// Constant-luminance AP1 gamut & peak clamp: eliminates negative channels and >peak overshoot cleanly
float3 rdx_clamp_ap1_gamut(float3 c, float peak)
{
    c = float3(isnan(c.x) ? 0.0f : c.x, isnan(c.y) ? 0.0f : c.y, isnan(c.z) ? 0.0f : c.z);
    float y = clamp(rdx_luma(c), 0.0f, peak);
    float min_c = min(c.r, min(c.g, c.b));
    if (min_c < 0.0f)
    {
        float t = (y > 1e-6f) ? saturate(y / (y - min_c)) : 0.0f;
        c = lerp(float3(y, y, y), c, t);
    }
    float max_c = max(c.r, max(c.g, c.b));
    if (max_c > peak && max_c > y + 1e-6f)
    {
        float t = saturate((peak - y) / (max_c - y));
        c = lerp(float3(y, y, y), c, t);
    }
    return clamp(c, 0.0f, peak);
}

// Perceptual OKLab saturation scaling (constant perceptual hue, smooth gamut safety)
float3 rdx_apply_oklab_saturation(float3 c, float sat)
{
    if (abs(sat - 1.0f) <= 0.001f) return c;
    float y = max(rdx_luma(c), 0.0f);
    if (y <= 1e-6f) return float3(0.0f, 0.0f, 0.0f);
    float3 lab = rdx_ap1_to_oklab(c);
    lab.yz *= max(sat, 0.0f);
    float3 out_c = rdx_oklab_to_ap1(lab);
    // Keep non-negative inside AP1 without twisting hue
    float min_c = min(out_c.r, min(out_c.g, out_c.b));
    if (min_c < 0.0f)
    {
        float yo = max(rdx_luma(out_c), 0.0f);
        float t = (yo > min_c + 1e-6f) ? saturate(yo / (yo - min_c)) : 0.0f;
        out_c = lerp(float3(yo, yo, yo), out_c, t);
    }
    return max(out_c, 0.0f);
}

// Perceptual OKLab / OKLCh tone-map finisher:
// Preserves true scene OKLCh hue (stopping +23..34 deg sunset orange->yellow and cyan->purple shifts),
// smoothly blends per-channel natural highlight rolloff with luminance-preserving chrominance,
// applies constant-hue OKLab blowout, and enforces strict [0, peak] safety on every channel.
float3 rdx_finish_tonemap(float3 by_chan, float3 by_luma, float y_tm, float peak, float blowout, float hue_corr)
{
    float3 by_luma_safe = rdx_clamp_ap1_gamut(by_luma, peak);
    by_chan = clamp(by_chan, 0.0f, peak);

    float3 lab_ch = rdx_ap1_to_oklab(by_chan);
    float3 lab_lu = rdx_ap1_to_oklab(by_luma_safe);
    // Take exact unshifted scene hue direction from unclamped non-negative by_luma
    float3 lab_ref = rdx_ap1_to_oklab(max(by_luma, 0.0f));

    float c_ch = length(lab_ch.yz);
    float c_lu = length(lab_lu.yz);
    float c_ref = length(lab_ref.yz);

    float hc = saturate(hue_corr);
    float L_out = lerp(lab_ch.x, lab_lu.x, hc);

    float2 h_dir = float2(0.0f, 0.0f);
    if (c_ref > 1e-5f && c_ch > 1e-5f)
    {
        float2 d_ch = lab_ch.yz / c_ch;
        float2 d_ref = lab_ref.yz / c_ref;
        float2 d_mix = lerp(d_ch, d_ref, hc);
        float dn = length(d_mix);
        h_dir = (dn > 1e-5f) ? (d_mix / dn) : d_ref;
    }
    else if (c_ref > 1e-5f)
    {
        h_dir = lab_ref.yz / c_ref;
    }
    else if (c_ch > 1e-5f)
    {
        h_dir = lab_ch.yz / c_ch;
    }

    // Blend chrominance between natural per-channel desaturation and luminance-preserving chroma
    float C_out = lerp(c_ch, c_lu, hc * 0.75f);

    // Optional constant-hue OKLab highlight blowout
    if (blowout > 0.001f && y_tm > 0.18f)
    {
        float t = saturate((y_tm - 0.18f) / max(peak - 0.18f, 0.1f));
        C_out *= max(0.0f, 1.0f - saturate(blowout * t * t));
    }

    float3 res = rdx_oklab_to_ap1(float3(L_out, h_dir * C_out));
    return rdx_clamp_ap1_gamut(res, peak);
}

// Effective curve parameters (0 = curve default)
float rdx_eff_white_clip(float peak, float def_wc)
{
    float wc = (rdx_white_clip > 0.5f) ? rdx_white_clip : def_wc;
    return max(wc, peak * 1.5f);
}

float rdx_eff_shoulder(float peak, float def_frac)
{
    float f = (rdx_shoulder_start > 0.05f) ? clamp(rdx_shoulder_start, 0.15f, 0.80f) : def_frac;
    return min(peak * f, peak * 0.85f);
}

// RenoDRT: rational shoulder from 0.45 of the peak
float rdx_renodrt_scalar(float x, float peak)
{
    x = max(x, 0.0f);
    float shoulder = rdx_eff_shoulder(peak, 0.45f);
    if (x <= shoulder) return x;
    float d = max(peak - shoulder, 1e-4f);
    float wc = rdx_eff_white_clip(peak, max(10.0f, peak * 2.5f));
    float u = (x - shoulder) / d;
    float w = max((wc - shoulder) / d, 1.5f);
    float y = (u * (1.0f + u / (w * w))) / (1.0f + u);
    return shoulder + d * min(y, 1.0f);
}

float3 rdx_tonemap_renodrt(float3 c, float peak, float blowout, float hue_corr)
{
    float y = max(rdx_luma(c), 0.0f);
    float y_tm = rdx_renodrt_scalar(y, peak);
    float3 by_luma = (y > 1e-6f) ? (c * (y_tm / y)) : float3(0.0f, 0.0f, 0.0f);
    float3 by_chan = float3(
        rdx_renodrt_scalar(c.r, peak),
        rdx_renodrt_scalar(c.g, peak),
        rdx_renodrt_scalar(c.b, peak)
    );
    return rdx_finish_tonemap(by_chan, by_luma, y_tm, peak, blowout, hue_corr);
}

// Neutwo (RenoDX smooth C-infinity perceptual curve, unit slope f'(0)=1.0, exact f(wc)=peak)
float rdx_neutwo_scalar(float x, float peak)
{
    x = max(x, 0.0f);
    float p = max(peak, 1e-4f);
    float wc = rdx_eff_white_clip(p, max(16.0f, p * 4.0f));
    float r = p / wc;
    float k = max(1.0f - r * r, 1e-4f);
    float xp = x / p;
    return min(x * rsqrt(1.0f + xp * xp * k), p);
}

float3 rdx_tonemap_neutwo(float3 c, float peak, float blowout, float hue_corr)
{
    float y = max(rdx_luma(c), 0.0f);
    float y_tm = rdx_neutwo_scalar(y, peak);
    float3 by_luma = (y > 1e-6f) ? (c * (y_tm / y)) : float3(0.0f, 0.0f, 0.0f);
    float3 by_chan = float3(
        rdx_neutwo_scalar(c.r, peak),
        rdx_neutwo_scalar(c.g, peak),
        rdx_neutwo_scalar(c.b, peak)
    );
    return rdx_finish_tonemap(by_chan, by_luma, y_tm, peak, blowout, hue_corr);
}

// Exponential rolloff (RenoDX classic: exact 1:1 through paper white 1.0, C1 exp rolloff to peak)
float rdx_exprolloff_scalar(float x, float peak)
{
    x = max(x, 0.0f);
    float start = (rdx_shoulder_start > 0.05f) ? rdx_eff_shoulder(peak, 0.25f) : min(1.0f, peak * 0.50f);
    if (x <= start) return x;
    float d = max(peak - start, 1e-4f);
    return start + d * (1.0f - exp(-(x - start) / d));
}

// PsychoV35 (hdr-larp 1.3+, tone map 7): a finite cone response — the
// Naka-Rushton soft knee, identity far below the knee and approaching the
// peak far above it — whose exponent is the cone-response exponent and whose
// knee sits at a share of the peak. This is the perceptual curve of
// sov87/hdr-larp's psycho35 model, adapted to our AP1 pipeline: the offline
// envelope / root-solve machinery and the BT.709 transport are left out, and
// the output reuses the same constant-luminance OKLab finisher as the others.
// The exponent 2 specializes to Neutwo's rsqrt form.
float rdx_psychov_scalar(float x, float peak, float shoulder, float n)
{
    x = max(x, 0.0f);
    float s = max(shoulder, 1e-4f);
    float xn = pow(x / s, n);
    return x / pow(1.0f + xn, 1.0f / n);
}

float3 rdx_tonemap_psychov35(float3 c, float peak, float blowout, float hue_corr)
{
    float3 s = rdx_sanitize(c);
    float n = clamp(rdx_psychov_cone_exponent, 0.1f, 4.0f);
    float anchor = clamp(rdx_psychov_adaptive_anchor, 0.0f, 1.0f);
    float gc = saturate(rdx_psychov_gamut_compression);
    if (rdx_psychov_target_gamut <= 0.5f) gc *= 0.5f;

    float y = max(rdx_luma(s), 0.0f);
    float shoulder = lerp(peak * 0.35f, peak, anchor);
    float y_tm = rdx_psychov_scalar(y, peak, shoulder, n);
    float3 by_luma = (y > 1e-6f) ? (s * (y_tm / y)) : float3(0.0f, 0.0f, 0.0f);
    float3 by_chan = float3(
        rdx_psychov_scalar(s.r, peak, shoulder, n),
        rdx_psychov_scalar(s.g, peak, shoulder, n),
        rdx_psychov_scalar(s.b, peak, shoulder, n)
    );
    // Gamut compression: toward the luminance-preserving chrominance.
    return rdx_finish_tonemap(lerp(by_chan, by_luma, gc), by_luma, y_tm, peak, blowout, hue_corr);
}

float3 rdx_tonemap_exprolloff(float3 c, float peak, float blowout, float hue_corr)
{
    float y = max(rdx_luma(c), 0.0f);
    float y_tm = rdx_exprolloff_scalar(y, peak);
    float3 by_luma = (y > 1e-6f) ? (c * (y_tm / y)) : float3(0.0f, 0.0f, 0.0f);
    float3 by_chan = float3(
        rdx_exprolloff_scalar(c.r, peak),
        rdx_exprolloff_scalar(c.g, peak),
        rdx_exprolloff_scalar(c.b, peak)
    );
    return rdx_finish_tonemap(by_chan, by_luma, y_tm, peak, blowout, hue_corr);
}

float3 rdx_apply_user_grading(float3 c, float peak)
{
    c = rdx_sanitize(c);
    // 1. Exposure
    c *= max(rdx_exposure, 0.0f);

    float y = rdx_luma(c);
    if (y > 1e-6f)
    {
        float y_new = y;
        // 2. Contrast around 0.18 mid-gray
        if (abs(rdx_contrast - 1.0f) > 0.001f)
        {
            y_new = pow(max(y_new / 0.18f, 1e-6f), max(rdx_contrast, 0.05f)) * 0.18f;
        }
        // 3. Highlights (strictly monotonic above 0.18)
        if (abs(rdx_highlights - 1.0f) > 0.001f && y_new > 0.18f)
        {
            y_new = pow(y_new / 0.18f, max(rdx_highlights, 0.05f)) * 0.18f;
        }
        // 4. Shadows (log-symmetric power below 0.18)
        if (abs(rdx_shadows - 1.0f) > 0.001f && y_new < 0.18f)
        {
            float s = saturate(y_new / 0.18f);
            float exp_s = exp2(1.0f - clamp(rdx_shadows, 0.0f, 2.0f));
            y_new = pow(s, exp_s) * 0.18f;
        }
        // 5. Flare / Black-floor fix (smooth toe to true 0.0000 OLED black)
        if (rdx_flare > 0.001f)
        {
            float k = rdx_flare * 0.005f;
            y_new = y_new * (y_new / (y_new + k));
        }
        c *= (y_new / y);
    }

    // 6. Perceptual OKLab Saturation & Highlight Saturation (constant hue, zero AP1 twist)
    float y2 = rdx_luma(c);
    if (abs(rdx_saturation - 1.0f) > 0.001f)
    {
        c = rdx_apply_oklab_saturation(c, rdx_saturation);
    }
    if (abs(rdx_highlight_saturation - 1.0f) > 0.001f && y2 > 0.18f)
    {
        float hw = smoothstep(0.18f, max(peak, 1.0f), y2);
        float hs = lerp(1.0f, rdx_highlight_saturation, hw);
        c = rdx_apply_oklab_saturation(c, hs);
    }
    return rdx_sanitize(c);
}

#endif
