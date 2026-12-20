// The live RenoDX values, t247 space1: a raw buffer the layer keeps (crates/larp-gpu/src/hdr.rs,
// SLOT_RENODX and renodx_words, which this list must match dword for dword).
//
// All zeros - the layer's null buffer, or HDR10 not presenting - is "off": every shader here then
// gives what the title's program gives.

#ifndef RENODX_CONSTANTS_INCLUDED
#define RENODX_CONSTANTS_INCLUDED

ByteAddressBuffer rdx_live : register(t247, space1);

static bool  rdx_active;               // [0]
static uint  rdx_tone_map;             // [1] 0 Vanilla+, 1 RenoDRT, 5 Neutwo, 6 exponential rolloff (hdr-larp's numbers)
static float rdx_peak_nits;            // [2]
static float rdx_game_nits;            // [3] the scene's paper white
static float rdx_exposure;             // [4] 1 neutral, as the next five
static float rdx_highlights;           // [5]
static float rdx_shadows;              // [6]
static float rdx_contrast;             // [7]
static float rdx_saturation;           // [8]
static float rdx_highlight_saturation; // [9]
static float rdx_blowout;              // [10] 0 none
static float rdx_flare;                // [11] black floor, 0 none
static float rdx_hue_correction;       // [12] 0 per channel, 1 hue locked
static float rdx_grade_strength;       // [13] the title's LUTs, 1 whole
static float rdx_vignette;             // [14] 1 the title's, 0 none
static float rdx_gradient;             // [15] the title's screen gradient, 1 whole, 0 none
static float rdx_ui_nits;              // [16] the interface's white
static float rdx_white_clip;           // [17] in paper whites, 0 the curve's own
static float rdx_shoulder_start;       // [18] share of the peak, 0 the curve's own
static uint  rdx_strip;                // [19] bit 0 no gradient, 1 no overlay, 2 no vignette
static bool  rdx_true_black;           // [20] the output and the interface both leave out the black point and contrast
static float rdx_psychov_cone_exponent;   // [21] the cone response exponent (0.1..4, 2 = Neutwo's rsqrt knee)
static float rdx_psychov_adaptive_anchor; // [22] the knee as a share of the peak (0.18 the reference)
static float rdx_psychov_gamut_compression; // [23] 0..1, toward the luminance-preserving chrominance
static float rdx_psychov_target_gamut;   // [24] 0 BT.709, 1 BT.2020

void rdx_load()
{
    uint4 a = rdx_live.Load4(0u);
    float4 b = asfloat(rdx_live.Load4(16u));
    float4 c = asfloat(rdx_live.Load4(32u));
    float4 d = asfloat(rdx_live.Load4(48u));
    uint4 e = rdx_live.Load4(64u);
    float4 f = asfloat(rdx_live.Load4(84u));
    rdx_active = a.x != 0u;
    rdx_tone_map = a.y;
    rdx_peak_nits = asfloat(a.z);
    rdx_game_nits = asfloat(a.w);
    rdx_exposure = b.x;
    rdx_highlights = b.y;
    rdx_shadows = b.z;
    rdx_contrast = b.w;
    rdx_saturation = c.x;
    rdx_highlight_saturation = c.y;
    rdx_blowout = c.z;
    rdx_flare = c.w;
    rdx_hue_correction = d.x;
    rdx_grade_strength = d.y;
    rdx_vignette = d.z;
    rdx_gradient = d.w;
    rdx_ui_nits = asfloat(e.x);
    rdx_white_clip = asfloat(e.y);
    rdx_shoulder_start = asfloat(e.z);
    rdx_strip = e.w;
    rdx_true_black = rdx_live.Load(80u) != 0u;
    rdx_psychov_cone_exponent = f.x;
    rdx_psychov_adaptive_anchor = f.y;
    rdx_psychov_gamut_compression = f.z;
    rdx_psychov_target_gamut = f.w;
}

#endif
