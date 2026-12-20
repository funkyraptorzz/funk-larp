// PS_Composite, the final picture's full-screen pass, with a RenoDX tone map in place of the cut at the end
// of the title's output LUT: one source for its twelve programs, which differ by the RDX_* switches each
// composite_*.pixel.hlsl sets. Used with LARP_RENODX alone (crates/larp-gpu/src/shader_replace.rs, "renodx").
//
// The base is ../7c649c422f6208e4.pixel.hlsl, the program with no switch set, whose header describes what it
// reads and how the names came about; a fix there belongs here too. The rest is sov87/hdr-larp's
// (GPL-3.0-or-later), on RenoDX by Carlos Lopez (clshortfuse/renodx, MIT): the passes of the other eleven
// programs, and the tone map after the LUT at table B +0x3e0.
//
// With rdx_active off every statement of the base gives what it gives there.

#ifndef RDX_DISTORTION
#define RDX_DISTORTION 0
#endif
#ifndef RDX_NEAR_BLUR
#define RDX_NEAR_BLUR 0
#endif
#ifndef RDX_NOISE
#define RDX_NOISE 0
#endif
#ifndef RDX_MASKED_LUTS
#define RDX_MASKED_LUTS 0
#endif

#include "../view_heap_layout.hlsli"
#include "renodx_tonemap.hlsli"

cbuffer UserData : register(b0, space0) { uint4 ud[3]; };   // ud[2].x table A (dword 8), .y table B (dword 9)

ByteAddressBuffer _9 : register(t252, space1);    // the tables' lists of view slots
ByteAddressBuffer _10 : register(t253, space1);   // per slot, the raw view's shift

SamplerState _12 : register(s0, space0);
SamplerState _13 : register(s1, space0);
SamplerState _14 : register(s2, space0);

ByteAddressBuffer heap_bab(uint i) { ByteAddressBuffer r = ResourceDescriptorHeap[i]; return r; }
// A row (16 bytes) and a dword of the constant view cb at byte off, as the translation reads them.
#define CB4(off) asfloat(cb.Load4(min(cb_base + (off##u), 2147483584u)))
#define CB1(off) asfloat(cb.Load(min(cb_base + (off##u), 2147483584u)))
Texture2D<float4> heap_tex2d(uint i) { Texture2D<float4> r = ResourceDescriptorHeap[i]; return r; }
Buffer<float4> heap_buf(uint i) { Buffer<float4> r = ResourceDescriptorHeap[i]; return r; }
Texture1D<float4> heap_tex1d(uint i) { Texture1D<float4> r = ResourceDescriptorHeap[i]; return r; }
Texture3D<float4> heap_tex3d(uint i) { Texture3D<float4> r = ResourceDescriptorHeap[i]; return r; }
Texture2DArray<float4> heap_tex2darr(uint i) { Texture2DArray<float4> r = ResourceDescriptorHeap[i]; return r; }

// The console's v_max_f32 of 0 and x as the translation gives it: +0 for +-0 and a NaN, x above 0.
float max_zero(float x) { return x > 0.0f ? x : 0.0f; }
float safe_log2(float x) { float r = (x > 0.0f && isfinite(x)) ? log2(x) : -126.0f; return isfinite(r) ? r : -126.0f; }

static float4 gl_FragCoord;
static float4 TEXCOORD;
static float TEXCOORD_1;
static float4 SV_Target;

// The translation's signature: SV_Position (register 0), TEXCOORD0 float4 (1), TEXCOORD1 float (2); SV_Target0.
struct SPIRV_Cross_Input
{
    float4 gl_FragCoord : SV_Position;
    float4 TEXCOORD : TEXCOORD0;
    float TEXCOORD_1 : TEXCOORD1;
};

struct SPIRV_Cross_Output
{
    float4 SV_Target : SV_Target0;
};

void frag_main()
{
    rdx_load();
    uint4 _498 = ud[2];
    uint _499 = _498.y;
    // Where the scene is read: moved by the distortion texture at table B +0x3c0 in the programs with one.
#if RDX_DISTORTION
    float2 scene_uv = heap_tex2d(min(_9.Load(((_499 + 960u) >> 5u) << 2u), NULL_SLOT)).Sample(_12, float2(TEXCOORD.x, TEXCOORD.y)).xy;
#else
    float2 scene_uv = float2(TEXCOORD.x, TEXCOORD.y);
#endif
    uint _502 = ((_499 >> 5u) << 2u);
    uint _515 = _498.x;
    uint _523 = (((_499 + 128u) >> 5u) << 2u);
    uint _527 = (((_515 + 672u) >> 5u) << 2u);
    uint _531 = (((_515 + 192u) >> 5u) << 2u);
    // Table B +0x540: the constant view the program reads its constants from (console s[52:55], 0x70).
    uint cb_word = _9.Load(((_499 + 1344u) >> 5u) << 2u);
    bool cb_hi = (cb_word >> 31u) != 0u;
    uint cb_base = cb_hi ? (cb_word << 4u) : 0u;
    uint cb_slot = min((cb_hi ? HEAP_VIEW_SLOT : cb_word), NULL_SLOT);
    ByteAddressBuffer cb = heap_bab(cb_slot);
    // The list words read at more than one place, each once here, where every use is dominated:
    // table A +0xc0 (console 0xb00, 0x155c), A +0x2a0 (0xb5c, 0x1590), B +0x500 (0x1360, 0x1580).
    uint _2561 = _9.Load(_531);
    uint _2680 = min(_9.Load(_527), NULL_SLOT);
    uint _4012 = _9.Load(((_499 + 1280u) >> 5u) << 2u);
    bool _4014 = (_4012 >> 31u) != 0u;
    uint _4016 = _4014 ? (_4012 << 4u) : 0u;
    uint _4018 = min((_4014 ? HEAP_VIEW_SLOT : _4012), NULL_SLOT);
    // Issued here, ahead of every use: both are read on every path and are two loads deep (the view's shift,
    // then the data), so at their uses the pixel waited on each in turn. The exposure: the dword at byte 0 of
    // the buffer at table A +0x80 (console 0x50c).
    uint _1377 = _9.Load(((_515 + 128u) >> 5u) << 2u);
    uint _1378 = min(_1377, NULL_SLOT);
    float _1392 = asfloat(heap_bab(_1378).Load(_10.Load(min(_1377, 2097151u) << 2u)));   // byte 0 + the view's shift
    // The dword at byte 0x5f0 of the buffer at table A +0xc0, plus its view's shift (console 0xb00, 0x155c),
    // and with it the layer of the 2-D array at A +0x2a0 both reads take (0xb48, 0x1578): once.
    uint _2673 = heap_bab(min(_2561, NULL_SLOT)).Load(1520u + _10.Load(min(_2561, 2097151u) << 2u)) & 31u;
    // List words of table B used inside branches below (a read of t252 has no other effect), so that the
    // view's read there does not wait on its list first.
    uint w256 = _9.Load(((_499 + 256u) >> 5u) << 2u);
    uint w928 = _9.Load(((_499 + 928u) >> 5u) << 2u);
    uint w1152 = _9.Load(((_499 + 1152u) >> 5u) << 2u);
    uint w1184 = _9.Load(((_499 + 1184u) >> 5u) << 2u);
    uint w1248 = _9.Load(((_499 + 1248u) >> 5u) << 2u);
    uint w1312 = _9.Load(((_499 + 1312u) >> 5u) << 2u);
    bool rdx_is_hdr = heap_bab(_4018).Load(min(_4016 + 12u, 2147483584u)) != 0u;
    float4 r510 = CB4(1296);   // 0x510: .y 0x514 (0x9c), .w 0x51c (0xbfc)
    uint _564 = asuint(r510.y);
    bool _565 = _564 != 0u;
    uint _592;
    float4 r500 = 0.0f;        // 0x500: .x (0xb8), .yz (0xc5c, read only where _565)
    if (_564 == 0u)
    {
        _592 = 0u;
    }
    else
    {
        r500 = CB4(1280);
        _592 = (asuint(r500.x) != 0u) ? 4294967295u : 0u;
    }
    float4 _620 = CB4(784);
    float _621 = _620.x;
    float _622 = _620.y;
    float _623 = _620.z;
    float _624 = _620.w;
    float4 _647 = CB4(0);
    float _648 = _647.z;
    float4 _665 = CB4(656);
    float4 _685 = CB4(672);
    float4 _705 = CB4(688);
    float4 _725 = CB4(704);
    float _726 = _725.x;
    float _727 = _725.y;
    float _728 = _725.z;
    float _729 = _725.w;
    precise float _28 = _647.w + 1.0f;
    precise float _29 = scene_uv.y - _685.w;
    float _737 = saturate(_29);
    bool _738 = cb.Load(min(cb_base + 1040u, 2147483584u)) != 0u;
    precise float _30 = _726 * _737;
    precise float _31 = saturate(((_726 == 0.0f) || (_737 == 0.0f)) ? 0.0f : _30) - _705.w;
    float _744 = saturate(_31);
    precise float _32 = _28 - heap_tex2d(min(_9.Load(((_499 + 1024u) >> 5u) << 2u), NULL_SLOT)).SampleLevel(_12, scene_uv, 0.0f).x;
    precise float _33 = 1.0f / _32;
    precise float _34 = _648 * _33;
    float _748 = ((_648 == 0.0f) || (_33 == 0.0f)) ? 0.0f : _34;
    float4 _760 = heap_tex2d(min(_9.Load(((_499 + 1216u) >> 5u) << 2u), NULL_SLOT)).Sample(_13, scene_uv);
#if RDX_NEAR_BLUR
    // The near blur at table B +0x140 over it.
#if RDX_DISTORTION
    float4 rdx_nmb = heap_tex2d(min(_9.Load(((_499 + 320u) >> 5u) << 2u), NULL_SLOT)).SampleLevel(_13, scene_uv, 0.0f);
#else
    float4 rdx_nmb = heap_tex2d(min(_9.Load(((_499 + 320u) >> 5u) << 2u), NULL_SLOT)).SampleLevel(_14, scene_uv, 0.0f);
#endif
    _760.xyz = mad(1.0f - rdx_nmb.w, _760.xyz, rdx_nmb.xyz);
#endif
    float _761 = _760.x;
    float _762 = _760.y;
    float _763 = _760.z;
    float _769 = CB1(800);
    uint _770 = asuint(_769);
    uint _776 = min(_9.Load(_523), NULL_SLOT);
    float4 _780 = heap_tex2d(_776).Load(int3(uint2(2u, 0u), 0u));
    float _781 = _780.x;
    float _782 = _780.y;
    float _783 = _780.z;
    precise float _35 = _727 * scene_uv.y;
    precise float _36 = _665.w + saturate(((_727 == 0.0f) || (scene_uv.y == 0.0f)) ? 0.0f : _35);
    float _789 = saturate(_36);
    float _790 = mad(_728, _781, _665.x);
    uint _791 = asuint(_790);
    float _792 = mad(_728, _781, _665.y);
    uint _793 = asuint(_792);
    float _794 = mad(_728, _781, _665.z);
    uint _795 = asuint(_794);
    float _796 = mad(_729, _782, _685.y);
    uint _797 = asuint(_796);
    float _804 = (((_770 | _791) & 2147483647u) == 0u) ? asfloat(_770 & _791) : max(_769, _790);
    float _811 = (((_770 | _793) & 2147483647u) == 0u) ? asfloat(_770 & _793) : max(_769, _792);
    float _818 = (((_770 | _795) & 2147483647u) == 0u) ? asfloat(_770 & _795) : max(_769, _794);
    float _819 = mad(_729, _782, _685.x);
    uint _820 = asuint(_819);
    float _821 = mad(_729, _782, _685.z);
    uint _822 = asuint(_821);
    float4 _838 = CB4(720);
    float _839 = _838.x;
    float4 _858 = CB4(736);
    float4 _878 = CB4(752);
    float4 _898 = CB4(768);
    float _900 = _898.y;
    float _901 = _898.z;
    float _902 = _898.w;
    float _909 = (((_770 | _797) & 2147483647u) == 0u) ? asfloat(_770 & _797) : max(_769, _796);
    float _916 = (((_770 | _820) & 2147483647u) == 0u) ? asfloat(_770 & _820) : max(_769, _819);
    float _923 = (((_770 | _822) & 2147483647u) == 0u) ? asfloat(_770 & _822) : max(_769, _821);
    float _924 = mad(_839, _783, _705.x);
    uint _925 = asuint(_924);
    float _926 = mad(_839, _783, _705.y);
    uint _927 = asuint(_926);
    float _928 = mad(_839, _783, _705.z);
    uint _929 = asuint(_928);
    float _936 = (((_770 | _925) & 2147483647u) == 0u) ? asfloat(_770 & _925) : max(_769, _924);
    float _943 = (((_770 | _927) & 2147483647u) == 0u) ? asfloat(_770 & _927) : max(_769, _926);
    float _950 = (((_770 | _929) & 2147483647u) == 0u) ? asfloat(_770 & _929) : max(_769, _928);
    precise float _37 = _936 + _804;
    precise float _38 = _943 + _811;
    precise float _39 = _950 + _818;
    precise float _40 = (-0.0f) - _916;
    precise float _41 = (-0.0f) - _909;
    precise float _42 = (-0.0f) - _923;
    float _954 = mad(_623, mad(_37, 0.5f, _40), _916);
    float _955 = mad(_623, mad(_38, 0.5f, _41), _909);
    float _956 = mad(_623, mad(_39, 0.5f, _42), _923);
    precise float _43 = _954 - _804;
    precise float _44 = _955 - _811;
    precise float _45 = _956 - _818;
    precise float _46 = _950 - _956;
    float _957 = mad(_43, _789, _804);
    float _958 = mad(_44, _789, _811);
    float _959 = mad(_45, _789, _818);
    precise float _47 = _936 - _954;
    precise float _48 = _943 - _955;
    precise float _49 = mad(_46, _744, _956) - _959;
    precise float _50 = scene_uv.x - _878.x;
    float _963 = saturate(_50);
    precise float _51 = mad(_47, _744, _954) - _957;
    precise float _52 = mad(_48, _744, _955) - _958;
    float _964 = mad(_49, scene_uv.y, _959);
    precise float _53 = _900 * _963;
    float _970 = mad(_51, scene_uv.y, _957);
    float _971 = mad(_52, scene_uv.y, _958);
    precise float _54 = saturate(((_900 == 0.0f) || (_963 == 0.0f)) ? 0.0f : _53) - _898.x;
    float _972 = saturate(_54);
    float4 _974 = heap_tex2d(_776).Load(int3(uint2(3u, 0u), 0u));
    float _975 = _974.x;
    float _976 = _974.y;
    float _977 = _974.z;
    precise float _55 = _901 * scene_uv.x;
    precise float _56 = _858.x + saturate(((_901 == 0.0f) || (scene_uv.x == 0.0f)) ? 0.0f : _55);
    float _983 = saturate(_56);
    float _984 = mad(_622, _977, _878.y);
    uint _985 = asuint(_984);
    float _986 = mad(_902, _975, _838.y);
    uint _987 = asuint(_986);
    float _988 = mad(_622, _977, _878.z);
    uint _989 = asuint(_988);
    float _990 = mad(_622, _977, _878.w);
    uint _991 = asuint(_990);
    float _992 = mad(_902, _975, _838.z);
    uint _993 = asuint(_992);
    uint _1001 = asuint((((_770 | _985) & 2147483647u) == 0u) ? asfloat(_770 & _985) : max(_769, _984));
    float _1008 = (((_770 | _987) & 2147483647u) == 0u) ? asfloat(_770 & _987) : max(_769, _986);
    float _1009 = mad(_621, _976, _858.y);
    uint _1010 = asuint(_1009);
    uint _1018 = asuint((((_770 | _991) & 2147483647u) == 0u) ? asfloat(_770 & _991) : max(_769, _990));
    float _1019 = mad(_621, _976, _858.z);
    uint _1020 = asuint(_1019);
    uint _1032 = asuint((((_770 | _989) & 2147483647u) == 0u) ? asfloat(_770 & _989) : max(_769, _988));
    float _1033 = mad(_902, _975, _838.w);
    uint _1034 = asuint(_1033);
    float _1035 = mad(_621, _976, _858.w);
    uint _1036 = asuint(_1035);
    float _1046 = (((_770 | _993) & 2147483647u) == 0u) ? asfloat(_770 & _993) : max(_769, _992);
    float _1050 = asfloat(_1001);
    precise float _57 = _1050 + _1008;
    uint _1051 = asuint(_57);
    float _1058 = (((_770 | _1034) & 2147483647u) == 0u) ? asfloat(_770 & _1034) : max(_769, _1033);
    float _1065 = (((_770 | _1010) & 2147483647u) == 0u) ? asfloat(_770 & _1010) : max(_769, _1009);
    float _1072 = (((_770 | _1020) & 2147483647u) == 0u) ? asfloat(_770 & _1020) : max(_769, _1019);
    float _1079 = (((_770 | _1036) & 2147483647u) == 0u) ? asfloat(_770 & _1036) : max(_769, _1035);
    float _1083 = asfloat(_1032);
    precise float _58 = _1083 + _1046;
    uint _1084 = asuint(_58);
    float2 _1094 = CB4(80).xy;
    float _1095 = _1094.x;
    float _1101 = asfloat(_1018);
    precise float _59 = _1101 + _1058;
    uint _1102 = asuint(_59);
    precise float _60 = (-0.0f) - _1065;
    uint _1108 = asuint(mad(asfloat(_1051), 0.5f, _60));
    precise float _61 = (-0.0f) - _1072;
    uint _1114 = asuint(mad(asfloat(_1084), 0.5f, _61));
    float _1117 = mad(asfloat(_1108), _624, _1065);
    precise float _62 = (-0.0f) - _1079;
    float _1123 = mad(_624, mad(asfloat(_1102), 0.5f, _62), _1079);
    precise float _63 = _1117 - _1008;
    uint _1124 = asuint(_63);
    float _1126 = mad(asfloat(_1114), _624, _1072);
    precise float _64 = _1101 - _1123;
    precise float _65 = _1126 - _1046;
    uint _1130 = asuint(_65);
    float _1132 = mad(asfloat(_1124), _983, _1008);
    precise float _66 = _1123 - _1058;
    float _1136 = mad(_66, _983, _1058);
    precise float _67 = _1083 - _1126;
    float _1138 = mad(asfloat(_1130), _983, _1046);
    precise float _68 = _1050 - _1117;
    precise float _69 = mad(_64, _972, _1123) - _1136;
    precise float _70 = mad(_67, _972, _1126) - _1138;
    precise float _71 = mad(_68, _972, _1117) - _1132;
    float _1142 = mad(_69, scene_uv.x, _1136);
    float _1143 = mad(_70, scene_uv.x, _1138);
    float _1144 = mad(_71, scene_uv.x, _1132);
    precise float _72 = _970 * _761;
    float _1148 = ((_970 == 0.0f) || (_761 == 0.0f)) ? 0.0f : _72;
    precise float _73 = _971 * _762;
    float _1152 = ((_971 == 0.0f) || (_762 == 0.0f)) ? 0.0f : _73;
    precise float _74 = _1148 * _1144;
    float _1156 = ((_1148 == 0.0f) || (_1144 == 0.0f)) ? 0.0f : _74;
    precise float _75 = _1152 * _1143;
    float _1161 = ((_1152 == 0.0f) || (_1143 == 0.0f)) ? 0.0f : _75;
    precise float _76 = _964 * _763;
    float _1166 = ((_964 == 0.0f) || (_763 == 0.0f)) ? 0.0f : _76;
    precise float _77 = _1166 * _1142;
    float _1170 = ((_1166 == 0.0f) || (_1142 == 0.0f)) ? 0.0f : _77;
    if ((rdx_strip & 1u) != 0u) { _1156 = _761; _1161 = _762; _1170 = _763; }
    // Row 0x260 (.w 0x26c: console 0x40c, 0x8d8) and the falloff from rows 0x250, 0x270 and 0x280 that the
    // console computes twice with the same operands (0x424-0x4b0 and 0x8f8-0x984): once, here, where 0x26c is
    // not 0 (both uses test it). The console's two arms under EXEC (0x470 v_cmpx_gt_f32 1.0, 0x484 the other
    // lanes) are each lane's own branch.
    float4 _2181 = CB4(608);
    float _2185 = _2181.w;
    uint _1336 = 0u;
    if (asuint(_2185) != 0u)
    {
        float4 _1228 = CB4(592);
        float _1231 = _1228.z;
        float _1232 = _1228.w;
        float4 _1248 = CB4(624);
        float _1249 = _1248.x;
        float _1251 = _1248.z;
        float4 _1262 = CB4(640);
        float _1264 = _1262.w;
        precise float _78 = scene_uv.x - _1228.x;
        precise float _79 = scene_uv.y - _1228.y;
        precise float _80 = _1251 * _78;
        bool _1266 = _78 == 0.0f;
        precise float _81 = _1249 * _78;
        float _1272 = mad(_1248.w, _79, ((_1251 == 0.0f) || _1266) ? 0.0f : _80);
        float _1273 = mad(_1248.y, _79, ((_1249 == 0.0f) || _1266) ? 0.0f : _81);
        precise float _82 = _1232 * _1272;
        float _1277 = ((_1232 == 0.0f) || (_1272 == 0.0f)) ? 0.0f : _82;
        precise float _83 = _1231 * _1273;
        float _1281 = ((_1231 == 0.0f) || (_1273 == 0.0f)) ? 0.0f : _83;
        precise float _84 = (-0.0f) - _1262.x;
        float _1283 = mad(_1281, _1281, mad(_1277, _1277, _84));
        precise float _85 = _1264 * _1283;
        float _1288 = ((_1264 == 0.0f) || (_1283 == 0.0f)) ? 0.0f : _85;
        float _1293 = max_zero(_1288);
        float _1330;
        if (1.0f > _1293)
        {
            precise float _86 = (-10.0f) * _1293;
            precise float _87 = 1.0f - exp2(_86);
            _1330 = _87;
        }
        else
        {
            precise float _88 = (-2.0f) + _1293;
            precise float _89 = (-1.0f) + _1293;
            precise float _90 = 10.0f * _88;
            precise float _91 = 0.9980499744415283203125f + ((0.0f < _89) ? exp2(_90) : 0.0f);
            _1330 = _91;
        }
        precise float _92 = _2185 * _1330;
        _1336 = asuint(((_2185 == 0.0f) || (_1330 == 0.0f)) ? 0.0f : _92);
    }
    uint _1370;
    uint _1371;
    uint _1372;
    if (asuint(_1095) == 0u)
    {
        _1370 = asuint(_1156);
        _1371 = asuint(_1170);
        _1372 = asuint(_1161);
    }
    else
    {
        float _1349 = asfloat(_1336);
        float _1356 = saturate(mad(saturate(_1349), _1094.y, _1095));
        float4 _1359 = heap_tex2d(min(w1152, NULL_SLOT)).Sample(_13, scene_uv);
        precise float _93 = _1359.x - _1156;
        precise float _94 = _1359.y - _1161;
        precise float _95 = _1359.z - _1170;
        _1370 = asuint(mad(_93, _1356, _1156));
        _1371 = asuint(mad(_95, _1356, _1170));
        _1372 = asuint(mad(_94, _1356, _1161));
    }
    float _1393 = asfloat(_1372);
    precise float _96 = _1392 * _1393;
    bool _1394 = _1392 == 0.0f;
    float _1397 = (_1394 || (_1393 == 0.0f)) ? 0.0f : _96;
    float _1399 = asfloat(_1370);
    precise float _97 = _1392 * _1399;
    float _1402 = (_1394 || (_1399 == 0.0f)) ? 0.0f : _97;
    float _1404 = asfloat(_1371);
    precise float _98 = _1392 * _1404;
    float _1407 = (_1394 || (_1404 == 0.0f)) ? 0.0f : _98;
    precise float _99 = 0.7153999805450439453125f * _1397;
    float _1412 = mad(0.07209999859333038330078125f, _1407, mad(0.2125000059604644775390625f, _1402, _99));
#if RDX_NOISE
    // Film grain from table B +0x260 by row 0x60.
    {
        float4 rdx_ncfg = CB4(96);
        float2 rdx_nuv = frac(mad(rdx_ncfg.w, float2(1.6f * TEXCOORD.x, 0.9f * TEXCOORD.y), rdx_ncfg.xy));
        rdx_nuv = min(rdx_nuv, asfloat(0x3F7FFFFFu));
        float rdx_ns = heap_tex2d(min(_9.Load(((_499 + 608u) >> 5u) << 2u), NULL_SLOT)).Sample(_13, rdx_nuv).w;
        float rdx_nd = rdx_mul_legacy(rdx_ns - 0.5f, _1412);
        _1402 = max(0.5f * _1402, mad(rdx_ncfg.z, rdx_nd, _1402));
        _1397 = max(0.5f * _1397, mad(rdx_ncfg.z, rdx_nd, _1397));
        _1407 = max(0.5f * _1407, mad(rdx_ncfg.z, rdx_nd, _1407));
    }
#endif
    precise float _100 = 0.039999999105930328369140625f + _1412;
    precise float _101 = 1.0f / _100;
    precise float _102 = 0.039999999105930328369140625f * _101;
    // Element 0 of the buffer at table B +0 (console 0x558 .x, 0x58c .xy: the same element twice) or row 0x3e0
    // (.z 0x3e8 at 0x564, .w 0x3ec at 0x598), on 0x410 (_738): one read.
    uint _1453;
    uint _1498;
    if (_738)
    {
        float4 b0 = heap_buf(min(_9.Load(_502), NULL_SLOT)).Load(0u);
        _1453 = asuint(b0.x);
        _1498 = asuint(b0.y);
    }
    else
    {
        float4 r3e0 = CB4(992);
        _1453 = asuint(r3e0.z);
        _1498 = asuint(r3e0.w);
    }
    float _1454 = asfloat(_1453);
    float _1459 = saturate(_1454);
    uint _1460 = asuint(_1459);
    float _1499 = asfloat(_1498);
    float _1504 = saturate(_1499);
    uint _1505 = asuint(_1504);
    uint _2153;
    if (((_1505) | (_1460)) == 0u)
    {
        _2153 = asuint(TEXCOORD.z);
    }
    else
    {
        // Row 0x400 where 0x410 is not 0 (_738), else row 0x380 and dword 0x390: each read at two places of this
        // branch (0x640, 0x6b8-0x734, 0x7a4, 0x810-0x88c; 0x664-0x678, 0x7d0-0x7f8), once here. The list word of
        // the 1-D texture at table B +0x1c0 (console 0x6a8), sampled at 0x714 and 0x86c where 0x40c is 0, once.
        uint _1707 = (((_499 + 448u) >> 5u) << 2u);
        float4 r400 = 0.0f;
        float4 r380 = 0.0f;
        float r390 = 0.0f;
        uint t1c0 = 0u;
        if (_738)
        {
            r400 = CB4(1024);
            if (asuint(r400.w) == 0u)
            {
                t1c0 = min(_9.Load(_1707), NULL_SLOT);
            }
        }
        else
        {
            r380 = CB4(896);
            r390 = CB1(912);
        }
        float4 _1532 = heap_tex2d(min(w256, NULL_SLOT)).Sample(_13, scene_uv);
        float _1533 = _1532.x;
        float _1534 = _1532.y;
        float _1535 = _1532.z;
        float3 _1558 = CB4(1072).xyz;
        float _1559 = _1558.y;
        float _1561 = _1558.z;
        precise float _103 = _1392 * _1534;
        float _1565 = (_1394 || (_1534 == 0.0f)) ? 0.0f : _103;
        precise float _104 = _1392 * _1533;
        precise float _105 = _1392 * _1535;
        precise float _106 = 0.7153999805450439453125f * _1565;
        float _1575 = mad(0.07209999859333038330078125f, (_1394 || (_1535 == 0.0f)) ? 0.0f : _105, mad(0.2125000059604644775390625f, (_1394 || (_1533 == 0.0f)) ? 0.0f : _104, (_1565 == 0.0f) ? 0.0f : _106));
        float _1577 = min(_1575, _1559);
        float _1590 = ((((asuint(_1575) & 2147483647u) > 2139095040u) || ((asuint(_1559) & 2147483647u) > 2139095040u)) || ((asuint(_1561) & 2147483647u) > 2139095040u)) ? min(_1577, _1561) : max(_1577, min(max(_1575, _1559), _1561));
        uint _1667;
        if (_738)
        {
            float _1653 = r400.x;
            precise float _110 = 1.0f / max(9.9999999747524270787835121154785e-07f, _1590);
            precise float _111 = _1653 * _110;
            _1667 = asuint(log2(((_1653 == 0.0f) || (_110 == 0.0f)) ? 0.0f : _111));
        }
        else
        {
            float4 _1620 = r380;
            precise float _107 = _1620.w + _1590;
            float _1631 = log2(_107);
            precise float _108 = _1620.z + mad(r390, _1590, -10.0f);
            precise float _109 = 0.693147182464599609375f * _1631;
            _1667 = asuint(mad(_1620.y, (_1631 == 0.0f) ? 0.0f : _109, _108));
        }
        float4 _1695 = CB4(1008);
        float _1696 = _1695.x;
        uint _1697 = asuint(_1696);
        float _1698 = _1695.y;
        uint _1699 = asuint(_1698);
        float _1700 = _1695.z;
        uint _1701 = asuint(_1700);
        float _1702 = _1695.w;
        uint _1703 = asuint(_1702);
        uint _1832;
        if (_738)
        {
            uint _1805;
            if (asuint(r400.w) == 0u)
            {
                precise float _112 = _1698 - _1696;
                float _1759 = asfloat(_1667);
                float _1760 = min(_1759, _1696);
                precise float _113 = 1.0f / _112;
                precise float _114 = (((((_1667 & 2147483647u) > 2139095040u) || ((_1697 & 2147483647u) > 2139095040u)) || ((_1699 & 2147483647u) > 2139095040u)) ? min(_1760, _1698) : max(_1760, min(max(_1759, _1696), _1698))) - _1696;
                precise float _115 = _114 * _113;
                float4 _1787 = heap_tex1d(t1c0).SampleLevel(_13, ((_114 == 0.0f) || (_113 == 0.0f)) ? 0.0f : _115, 0.0f);
                float _1788 = _1787.x;
                float _1790 = min(_1788, _1700);
                _1805 = asuint(((((asuint(_1788) & 2147483647u) > 2139095040u) || ((_1701 & 2147483647u) > 2139095040u)) || ((_1703 & 2147483647u) > 2139095040u)) ? min(_1790, _1702) : max(_1790, min(max(_1788, _1700), _1702)));
            }
            else
            {
                _1805 = asuint(r400.z);
            }
            _1832 = asuint(mad(r400.y, asfloat(_1805), asfloat(_1667)));
        }
        else
        {
            _1832 = _1667;
        }
        float4 _1860 = CB4(1056);
        float _1861 = _1860.x;
        float _1863 = _1860.y;
        float _1865 = _1860.z;
        float _1866 = _1860.w;
        float _1872 = asfloat(_1832);
        float _1873 = min(_1872, _1861);
        bool _1881 = (asuint(_1861) & 2147483647u) > 2139095040u;
        bool _1883 = (asuint(_1863) & 2147483647u) > 2139095040u;
        float _1886 = ((((_1832 & 2147483647u) > 2139095040u) || _1881) || _1883) ? min(_1873, _1863) : max(_1873, min(max(_1872, _1861), _1863));
        float _1893 = abs(_1886);
        precise float _116 = _1866 * _1893;
        bool _1894 = _1866 == 0.0f;
        precise float _117 = _1865 + mad((_1894 || (_1893 == 0.0f)) ? 0.0f : _116, asfloat(((0.0f < _1886) || (0.0f > _1886)) ? (1065353216u | (2147483648u & asuint(_1886))) : 0u), _1886);
        float _1902 = min(_117, _1861);
        precise float _118 = (((((asuint(_117) & 2147483647u) > 2139095040u) || _1881) || _1883) ? min(_1902, _1863) : max(_1902, min(max(_117, _1861), _1863))) - TEXCOORD_1;
        float _1912 = mad(_1459, _118, TEXCOORD_1);
        uint _2108;
        if (_738)
        {
            float _1975 = r400.x;
            precise float _122 = 1.0f / max(9.9999999747524270787835121154785e-07f, _1412);
            precise float _123 = _1975 * _122;
            float _1987 = log2(((_1975 == 0.0f) || (_122 == 0.0f)) ? 0.0f : _123);
            uint _2082;
            if (asuint(r400.w) == 0u)
            {
                precise float _124 = _1698 - _1696;
                float _2037 = min(_1987, _1696);
                precise float _125 = 1.0f / _124;
                precise float _126 = (((((asuint(_1987) & 2147483647u) > 2139095040u) || ((_1697 & 2147483647u) > 2139095040u)) || ((_1699 & 2147483647u) > 2139095040u)) ? min(_2037, _1698) : max(_2037, min(max(_1987, _1696), _1698))) - _1696;
                precise float _127 = _126 * _125;
                float4 _2064 = heap_tex1d(t1c0).SampleLevel(_13, ((_126 == 0.0f) || (_125 == 0.0f)) ? 0.0f : _127, 0.0f);
                float _2065 = _2064.x;
                float _2067 = min(_2065, _1700);
                _2082 = asuint(((((asuint(_2065) & 2147483647u) > 2139095040u) || ((_1701 & 2147483647u) > 2139095040u)) || ((_1703 & 2147483647u) > 2139095040u)) ? min(_2067, _1702) : max(_2067, min(max(_2065, _1700), _1702)));
            }
            else
            {
                _2082 = asuint(r400.z);
            }
            _2108 = asuint(mad(r400.y, asfloat(_2082), _1987));
        }
        else
        {
            float4 _1941 = r380;
            precise float _119 = _1941.w + _1412;
            float _1951 = log2(_119);
            precise float _120 = 0.693147182464599609375f * _1951;
            precise float _121 = _1941.z + mad(r390, _1412, -10.0f);
            _2108 = asuint(mad(_1941.y, (_1951 == 0.0f) ? 0.0f : _120, _121));
        }
        float _2109 = asfloat(_2108);
        float _2110 = min(_2109, _1861);
        float _2119 = ((((_2108 & 2147483647u) > 2139095040u) || _1881) || _1883) ? min(_2110, _1863) : max(_2110, min(max(_2109, _1861), _1863));
        float _2131 = abs(_2119);
        precise float _128 = _1866 * _2131;
        precise float _129 = _1865 + mad((_1894 || (_2131 == 0.0f)) ? 0.0f : _128, asfloat(((0.0f < _2119) || (0.0f > _2119)) ? (1065353216u | (2147483648u & asuint(_2119))) : 0u), _2119);
        float _2139 = min(_129, _1861);
        precise float _130 = (((((asuint(_129) & 2147483647u) > 2139095040u) || _1881) || _1883) ? min(_2139, _1863) : max(_2139, min(max(_129, _1861), _1863))) - _1912;
        _2153 = asuint(exp2(mad(_1504, _130, _1912)));
    }
    uint _2334;
    uint _2335;
    uint _2336;
    if (asuint(_2185) == 0u)
    {
        _2334 = asuint(_1397);
        _2335 = asuint(_1402);
        _2336 = asuint(_1407);
    }
    else
    {
        float _2324 = asfloat(_1336);
        if ((rdx_strip & 4u) != 0u) { _2324 = 0.0f; }
        else if (rdx_active) { _2324 *= saturate(rdx_vignette); }
        precise float _146 = (-0.0f) - _1402;
        precise float _147 = (-0.0f) - _1407;
        precise float _148 = (-0.0f) - _1397;
        _2334 = asuint(mad(mad(_2181.y, _1397, _148), _2324, _1397));
        _2335 = asuint(mad(mad(_2181.x, _1402, _146), _2324, _1402));
        _2336 = asuint(mad(mad(_2181.z, _1407, _147), _2324, _1407));
    }
    if (((rdx_strip & 1u) == 0u) && (rdx_active) && (rdx_gradient < 0.999f))
    {
        float rdx_gs = saturate(rdx_gradient);
        float3 rdx_g = clamp(float3(_970 * _1144, _971 * _1143, _964 * _1142), 0.05f, 4.0f);
        float3 rdx_undo = lerp(1.0f / rdx_g, float3(1.0f, 1.0f, 1.0f), rdx_gs);
        _2335 = asuint(asfloat(_2335) * rdx_undo.r);
        _2334 = asuint(asfloat(_2334) * rdx_undo.g);
        _2336 = asuint(asfloat(_2336) * rdx_undo.b);
    }
    uint _3412;
    uint _3413;
    uint _3414;
    if (_565)
    {
        // The noise texels and the row of table B +0x520 feed the final colour sample below: issued first, so
        // they are in flight during the samples in between.
        uint _2633 = 63u & uint(int(gl_FragCoord.x));
        uint _2634 = 63u & uint(int(gl_FragCoord.y));
        float _noise0 = heap_tex2darr(_2680).Load(int4(uint3(_2633, _2634, _2673), 0u)).x;
        float _noise1 = heap_tex2darr(_2680).Load(int4(uint3(_2634, _2633, _2673), 0u)).x;
        uint _2653 = w1312;
        bool _2655 = (_2653 >> 31u) != 0u;
        uint _2659 = min((_2655 ? HEAP_VIEW_SLOT : _2653), NULL_SLOT);
        uint _2663 = min(((_2655 ? (_2653 << 4u) : 0u) + 64u), 2147483584u) >> 2u;
        float2 _2670 = asfloat(heap_bab(_2659).Load4(_2663 * 4).xy);
        float _2671 = _2670.x;
        float _2672 = _2670.y;
        uint _2556;
        float4 _2503 = CB4(960);
        if (asuint(_2503.x) == 0u)
        {
            _2556 = 1065353216u;
        }
        else
        {
            float4 _2475 = heap_tex2d(_776).Load(int3(uint2(4u, 0u), 0u));
            float _2515 = log2(TEXCOORD.z);
            precise float _159 = 9.9999999392252902907785028219223e-09f + _1412;
            float _2516 = log2(_159);
            precise float _160 = 9.9999999392252902907785028219223e-09f + _2475.y;
            precise float _161 = 9.9999999392252902907785028219223e-09f + _2475.z;
            float _2517 = log2(_160);
            precise float _162 = log2(_161) - _2517;
            precise float _163 = _2516 - _2517;
            precise float _164 = _2515 + _2516;
            precise float _165 = 0.96875f * _163;
            precise float _166 = 1.0f / max(9.9999999392252902907785028219223e-09f, _162);
            float4 _2532 = heap_tex3d(min(w1184, NULL_SLOT)).Sample(_13, float3(TEXCOORD.x, TEXCOORD.y, mad(_165, _166, 0.015625f)));
            float _2533 = _2532.x;
            float _2534 = _2532.y;
            float4 _2537 = heap_tex2d(min(w928, NULL_SLOT)).Sample(_13, float2(TEXCOORD.x, TEXCOORD.y));
            float _2538 = _2537.x;
            precise float _167 = 1.0f / _2534;
            precise float _168 = _2533 * _167;
            float _2547 = asfloat((0.001000000047497451305389404296875f > _2534) ? asuint(_2538) : asuint(((_2533 == 0.0f) || (_167 == 0.0f)) ? 0.0f : _168));
            precise float _169 = _2538 - _2547;
            precise float _170 = _2547 + _2515;
            precise float _171 = (-2.4739310741424560546875f) - _164;
            float _2548 = mad(CB1(976), _169, _170);
            precise float _172 = 2.4739310741424560546875f + _2548;
            precise float _173 = _164 - _2548;
            _2556 = asuint(exp2(mad(asfloat((0.0f < _172) ? asuint(_2503.z) : asuint(_2503.y)), _172, mad(_2503.w, _173, _171))));
        }
        float2 _2604 = CB4(64).xy;
        float _2605 = _2604.x;
        float _2606 = _2604.y;
        float4 r520 = CB4(1312);
        float3 _2617 = r520.xyz;
        float _2620 = _2617.z;
        float _2635 = asfloat(_2556);
        float _2636 = asfloat(_2335);
        precise float _174 = _2635 * _2636;
        bool _2637 = _2635 == 0.0f;
        float _2641 = asfloat(_2336);
        precise float _175 = _2635 * _2641;
        precise float _176 = _2671 * _2606;
        bool _2690 = _2606 == 0.0f;
        precise float _177 = _2672 * _2606;
        float _2700 = asfloat(_2334);
        precise float _178 = _2635 * _2700;
        float4 _2707 = heap_tex2d(min(w1248, NULL_SLOT)).Sample(_14, float2(mad(((_2671 == 0.0f) || _2690) ? 0.0f : _176, mad(_noise0, 2.0f, -1.0f), TEXCOORD.x), mad(((_2672 == 0.0f) || _2690) ? 0.0f : _177, mad(_noise1, 2.0f, -1.0f), TEXCOORD.y)));
        float _2708 = _2707.x;
        float _2709 = _2707.y;
        float _2710 = _2707.z;
        precise float _179 = _1392 * _2708;
        precise float _180 = _1392 * _2709;
        precise float _181 = _1392 * _2710;
        float _2720 = mad(_2605, (_1394 || (_2708 == 0.0f)) ? 0.0f : _179, (_2637 || (_2636 == 0.0f)) ? 0.0f : _174);
        float _2721 = mad(_2605, (_1394 || (_2709 == 0.0f)) ? 0.0f : _180, (_2637 || (_2700 == 0.0f)) ? 0.0f : _178);
        float _2722 = mad(_2605, (_1394 || (_2710 == 0.0f)) ? 0.0f : _181, (_2637 || (_2641 == 0.0f)) ? 0.0f : _175);
        precise float _182 = _2720 * TEXCOORD.z;
        bool _2724 = TEXCOORD.z == 0.0f;
        float _2726 = ((_2720 == 0.0f) || _2724) ? 0.0f : _182;
        precise float _183 = _2721 * TEXCOORD.z;
        float _2730 = ((_2721 == 0.0f) || _2724) ? 0.0f : _183;
        uint _2731 = asuint(_2730);
        precise float _184 = _2722 * TEXCOORD.z;
        float _2734 = ((_2722 == 0.0f) || _2724) ? 0.0f : _184;
        float _2739 = max_zero(_2726);
        float _2744 = max_zero(_2730);
        float _2749 = max_zero(_2734);
        uint _2820;
        uint _2821;
        uint _2822;
        if (asuint(_2617.y) == 0u)
        {
            _2820 = asuint(_2744);
            _2821 = asuint(_2739);
            _2822 = asuint(_2749);
        }
        else
        {
            float4 _2773 = r510;
            float _2774 = _2773.w;
            float _2780 = r520.x;
            precise float _185 = 1.0f / _2780;
            precise float _186 = _2739 * _185;
            bool _2782 = _185 == 0.0f;
            precise float _187 = _2744 * _185;
            precise float _188 = _2749 * _185;
            float _2791 = log2(((_2739 == 0.0f) || _2782) ? 0.0f : _186);
            float _2792 = log2(((_2744 == 0.0f) || _2782) ? 0.0f : _187);
            float _2793 = log2(((_2749 == 0.0f) || _2782) ? 0.0f : _188);
            precise float _189 = _2774 * _2791;
            bool _2794 = _2774 == 0.0f;
            precise float _190 = _2774 * _2792;
            float _2801 = exp2((_2794 || (_2791 == 0.0f)) ? 0.0f : _189);
            precise float _191 = _2774 * _2793;
            float _2805 = exp2((_2794 || (_2792 == 0.0f)) ? 0.0f : _190);
            float _2806 = exp2((_2794 || (_2793 == 0.0f)) ? 0.0f : _191);
            precise float _192 = _2780 * _2801;
            bool _2807 = _2780 == 0.0f;
            precise float _193 = _2780 * _2805;
            precise float _194 = _2780 * _2806;
            _2820 = asuint((_2807 || (_2805 == 0.0f)) ? 0.0f : _193);
            _2821 = asuint((_2807 || (_2801 == 0.0f)) ? 0.0f : _192);
            _2822 = asuint((_2807 || (_2806 == 0.0f)) ? 0.0f : _194);
        }
        uint _3086;
        uint _3087;
        uint _3088;
        if (4294967295u == _592)
        {
            float4 _2854 = CB4(1328);
            float _2855 = _2854.x;
            float _2856 = _2854.y;
            float _2857 = _2854.z;
            float _2858 = _2854.w;
            float3 _2869 = r500.xyz;
            float _2870 = _2869.y;
            float _2871 = _2869.z;
            uint _2875 = (((_499 + 704u) >> 5u) << 2u);
            uint t2c0 = min(_9.Load(_2875), NULL_SLOT);
            float2 r540 = CB4(1344).xy;
            float _2876 = asfloat(_2821);
            bool _2877 = _2855 > _2876;
            bool _2878 = _2856 < _2876;
            bool _2879 = !_2878;
            uint _2924;
            uint _2925;
            if (_2877 ? false : _2879)
            {
                _2924 = _2821;
                _2925 = _2731;
            }
            else
            {
                float2 _2905 = r540;
                uint _2913;
                if (_2877)
                {
                    precise float _195 = _2876 - _2855;
                    _2913 = asuint(mad(_2905.x, _195, _2857));
                }
                else
                {
                    _2913 = _2731;
                }
                uint _2921;
                uint _2922;
                if (_2877 || _2879)
                {
                    _2921 = _2913;
                    _2922 = _2913;
                }
                else
                {
                    precise float _196 = _2876 - _2856;
                    uint _2919 = asuint(mad(_2905.y, _196, _2858));
                    _2921 = _2919;
                    _2922 = _2919;
                }
                _2924 = _2921;
                _2925 = _2922;
            }
            uint _2944;
            if (_2877 || _2878)
            {
                _2944 = _2924;
            }
            else
            {
                _2944 = asuint(heap_tex1d(t2c0).SampleLevel(_13, mad(_2870, asfloat(_2924), _2871), 0.0f).x);
            }
            float _2945 = asfloat(_2820);
            bool _2946 = _2855 > _2945;
            bool _2947 = _2856 < _2945;
            bool _2948 = !_2947;
            uint _2992;
            if (_2946 ? false : _2948)
            {
                _2992 = _2820;
            }
            else
            {
                float2 _2974 = r540;
                uint _2982;
                if (_2946)
                {
                    precise float _197 = _2945 - _2855;
                    _2982 = asuint(mad(_2974.x, _197, _2857));
                }
                else
                {
                    _2982 = _2925;
                }
                uint _2990;
                if (_2946 || _2948)
                {
                    _2990 = _2982;
                }
                else
                {
                    precise float _198 = _2945 - _2856;
                    _2990 = asuint(mad(_2974.y, _198, _2858));
                }
                _2992 = _2990;
            }
            uint _3011;
            if (_2946 || _2947)
            {
                _3011 = _2992;
            }
            else
            {
                _3011 = asuint(heap_tex1d(t2c0).SampleLevel(_13, mad(_2870, asfloat(_2992), _2871), 0.0f).x);
            }
            float _3012 = asfloat(_2822);
            bool _3013 = _2855 > _3012;
            bool _3014 = _2856 < _3012;
            bool _3015 = !_3014;
            uint _3061;
            uint _3062;
            if (_3013 ? false : _3015)
            {
                _3061 = _592;
                _3062 = _2822;
            }
            else
            {
                float2 _3041 = r540;
                uint _3049;
                if (_3013)
                {
                    precise float _199 = _3012 - _2855;
                    _3049 = asuint(mad(_3041.x, _199, _2857));
                }
                else
                {
                    _3049 = _592;
                }
                uint _3058;
                uint _3059;
                if (_3013 || _3015)
                {
                    _3058 = _3049;
                    _3059 = _2822;
                }
                else
                {
                    precise float _200 = _3012 - _2856;
                    _3058 = asuint(mad(_3041.y, _200, _2858));
                    _3059 = asuint(_200);
                }
                _3061 = _3058;
                _3062 = _3059;
            }
            uint _3082;
            uint _3083;
            uint _3084;
            if (_3013 || _3014)
            {
                _3082 = _3011;
                _3083 = _2944;
                _3084 = _3061;
            }
            else
            {
                _3082 = _3011;
                _3083 = _2944;
                _3084 = asuint(heap_tex1d(t2c0).SampleLevel(_13, mad(_2870, asfloat(_3062), _2871), 0.0f).x);
            }
            _3086 = _3082;
            _3087 = _3083;
            _3088 = _3084;
        }
        else
        {
            _3086 = _2820;
            _3087 = _2821;
            _3088 = _2822;
        }
        float _c3087 = asfloat(_3087); _c3087 = isfinite(_c3087) ? _c3087 : 0.0f;
        float _c3088 = asfloat(_3088); _c3088 = isfinite(_c3088) ? _c3088 : 0.0f;
        float _c3086 = asfloat(_3086); _c3086 = isfinite(_c3086) ? _c3086 : 0.0f;
        precise float _201 = 0.00310505204834043979644775390625f + _c3087;
        precise float _202 = 0.00310505204834043979644775390625f + _c3088;
        precise float _203 = 0.00310505204834043979644775390625f + _c3086;
        uint _3095 = (((_499 + 96u) >> 5u) << 2u);
        uint _3100 = _9.Load(_3095);
        uint _3101 = min(_3100, NULL_SLOT);
        float4 _3131 = heap_tex3d(min(_9.Load(((_499 + 576u) >> 5u) << 2u), NULL_SLOT)).SampleLevel(_13, float3(mad(0.069264076650142669677734375f, safe_log2(_201), 0.5922052860260009765625f), mad(0.069264076650142669677734375f, safe_log2(_203), 0.5922052860260009765625f), mad(0.069264076650142669677734375f, safe_log2(_202), 0.5922052860260009765625f)), 0.0f);
        float _3132 = _3131.x;
        float _3134 = _3131.y;
        float _3136 = _3131.z;
        uint _3358;
        uint _3359;
        uint _3360;
        uint _3207 = _10.Load(min(_3100, 2097151u) << 2u);
        if (int(heap_bab(_3101).Load(_3207)) < int(1u))
        {
            _3358 = asuint(_3132);
            _3359 = asuint(_3134);
            _3360 = asuint(_3136);
        }
        else
        {
#if RDX_MASKED_LUTS
            // Six LUTs by the masks at table B +0x160 and +0x1a0, then the two the other programs have.
            float3 ml_c = float3(_3132, _3134, _3136);
            float ml_gain = asfloat(heap_bab(_3101).Load(4u + _3207));
            float3 ml_luma_rgb = heap_tex2d(min(_9.Load(((_499 + 224u) >> 5u) << 2u), NULL_SLOT)).Sample(_13, scene_uv).xyz;
            float ml_luma = mad(0.072200000286102294921875f, ml_luma_rgb.z, mad(0.2125999927520751953125f, ml_luma_rgb.x, 0.715200006961822509765625f * ml_luma_rgb.y));
            float4 ml_m03 = saturate(ml_gain * heap_tex2d(min(_9.Load(((_499 + 352u) >> 5u) << 2u), NULL_SLOT)).Sample(_12, scene_uv));
            float2 ml_m45 = saturate(ml_gain * heap_tex2d(min(_9.Load(((_499 + 416u) >> 5u) << 2u), NULL_SLOT)).Sample(_12, scene_uv).xy);
            const uint ml_lut_offs[6] = { 640u, 512u, 1088u, 384u, 864u, 480u };
            const float ml_masks[6] = { ml_m03.x, ml_m03.y, ml_m03.z, ml_m03.w, ml_m45.x, ml_m45.y };
            [unroll]
            for (uint ml_i = 0u; ml_i < 6u; ++ml_i)
            {
                float ml_w = rdx_mul_legacy(ml_luma, ml_masks[ml_i]);
                if (ml_w != 0.0f)
                {
                    float3 ml_s = heap_tex3d(min(_9.Load(((_499 + ml_lut_offs[ml_i]) >> 5u) << 2u), NULL_SLOT)).SampleLevel(_13, mad(0.96969699859619140625f, ml_c, 0.01515151560306549072265625f), 0.0f).xyz;
                    uint ml_cb_o = 56u + ml_i * 20u;
                    float z0 = asfloat(heap_bab(_3101).Load(ml_cb_o + 0u + _3207));
                    float s0 = asfloat(heap_bab(_3101).Load(ml_cb_o + 4u + _3207));
                    float z1 = asfloat(heap_bab(_3101).Load(ml_cb_o + 8u + _3207));
                    float s1 = asfloat(heap_bab(_3101).Load(ml_cb_o + 12u + _3207));
                    float b0 = asfloat(heap_bab(_3101).Load(ml_cb_o + 16u + _3207));
                    float dw = saturate(((z1 > _748) ? saturate(rdx_mul_legacy(_748 - z0, s0)) : saturate(rdx_mul_legacy(-s1, _748 - z1) + 1.0f)) + b0);
                    float3 ml_d = ml_s - ml_c;
                    ml_c = mad(float3(rdx_mul_legacy(ml_d.x, ml_w), rdx_mul_legacy(ml_d.y, ml_w), rdx_mul_legacy(ml_d.z, ml_w)), dw, ml_c);
                }
            }
            float ml_rem = saturate(1.0f - (ml_m03.x + ml_m03.y + ml_m03.z + ml_m03.w + ml_m45.x + ml_m45.y));
            float3 ml_base768 = heap_tex3d(min(_9.Load(((_499 + 768u) >> 5u) << 2u), NULL_SLOT)).SampleLevel(_13, mad(0.96969699859619140625f, ml_c, 0.01515151560306549072265625f), 0.0f).xyz;
            float z768_0 = asfloat(heap_bab(_3101).Load(16u + _3207));
            float s768_0 = asfloat(heap_bab(_3101).Load(20u + _3207));
            float z768_1 = asfloat(heap_bab(_3101).Load(24u + _3207));
            float s768_1 = asfloat(heap_bab(_3101).Load(28u + _3207));
            float b768   = asfloat(heap_bab(_3101).Load(32u + _3207));
            float dw768  = saturate(((z768_1 > _748) ? saturate(rdx_mul_legacy(_748 - z768_0, s768_0)) : saturate(rdx_mul_legacy(-s768_1, _748 - z768_1) + 1.0f)) + b768);
            ml_c = mad(ml_base768 - ml_c, dw768, ml_c);

            float4 _3316 = heap_tex2d(min(_9.Load(((_499 + 1120u) >> 5u) << 2u), NULL_SLOT)).Sample(_13, scene_uv);
            float ml_1120_luma = mad(0.072200000286102294921875f, _3316.z, mad(0.2125999927520751953125f, _3316.x, rdx_mul_legacy(0.715200006961822509765625f, _3316.y)));
            float3 ml_base192 = heap_tex3d(min(_9.Load(((_499 + 192u) >> 5u) << 2u), NULL_SLOT)).SampleLevel(_13, mad(0.96969699859619140625f, ml_c, 0.01515151560306549072265625f), 0.0f).xyz;
            float z192_0 = asfloat(heap_bab(_3101).Load(36u + _3207));
            float s192_0 = asfloat(heap_bab(_3101).Load(40u + _3207));
            float z192_1 = asfloat(heap_bab(_3101).Load(44u + _3207));
            float s192_1 = asfloat(heap_bab(_3101).Load(48u + _3207));
            float b192   = asfloat(heap_bab(_3101).Load(52u + _3207));
            float dw192  = saturate(((z192_1 > _748) ? saturate(rdx_mul_legacy(_748 - z192_0, s192_0)) : saturate(rdx_mul_legacy(-s192_1, _748 - z192_1) + 1.0f)) + b192);
            float ml_192_w = rdx_mul_legacy(ml_1120_luma, ml_rem);
            float3 ml_192_d = ml_base192 - ml_c;
            ml_c = mad(float3(rdx_mul_legacy(ml_192_d.x, dw192), rdx_mul_legacy(ml_192_d.y, dw192), rdx_mul_legacy(ml_192_d.z, dw192)), ml_192_w, ml_c);

            _3358 = asuint(ml_c.x);
            _3359 = asuint(ml_c.y);
            _3360 = asuint(ml_c.z);
#else
            float4 _3189 = heap_tex3d(min(_9.Load(((_499 + 768u) >> 5u) << 2u), NULL_SLOT)).SampleLevel(_13, float3(mad(0.96969699859619140625f, _3132, 0.01515151560306549072265625f), mad(0.96969699859619140625f, _3134, 0.01515151560306549072265625f), mad(0.96969699859619140625f, _3136, 0.01515151560306549072265625f)), 0.0f);
            float _3223 = asfloat(heap_bab(_3101).Load(20u + _3207));
            float _3231 = asfloat(heap_bab(_3101).Load(24u + _3207));
            float _3263 = asfloat(heap_bab(_3101).Load(40u + _3207));
            float _3271 = asfloat(heap_bab(_3101).Load(44u + _3207));
            precise float _204 = _748 - asfloat(heap_bab(_3101).Load(16u + _3207));
            precise float _205 = _748 - _3231;
            precise float _206 = _204 * _3223;
            precise float _207 = (-0.0f) - asfloat(heap_bab(_3101).Load(28u + _3207));
            precise float _208 = _207 * _205;
            precise float _209 = (((_207 == 0.0f) || (_205 == 0.0f)) ? 0.0f : _208) + 1.0f;
            precise float _210 = asfloat((_3231 > _748) ? asuint(saturate(((_204 == 0.0f) || (_3223 == 0.0f)) ? 0.0f : _206)) : asuint(saturate(_209))) + asfloat(heap_bab(_3101).Load(32u + _3207));
            float _3304 = saturate(_210);
            precise float _211 = _748 - asfloat(heap_bab(_3101).Load(36u + _3207));
            precise float _212 = _211 * _3263;
            precise float _213 = _3189.y - _3134;
            precise float _214 = _3189.x - _3132;
            precise float _215 = _3189.z - _3136;
            float _3311 = mad(_213, _3304, _3134);
            float _3312 = mad(_214, _3304, _3132);
            float _3313 = mad(_215, _3304, _3136);
            float4 _3316 = heap_tex2d(min(_9.Load(((_499 + 1120u) >> 5u) << 2u), NULL_SLOT)).Sample(_13, scene_uv);
            float _3318 = _3316.y;
            precise float _216 = _748 - _3271;
            precise float _217 = (-0.0f) - asfloat(heap_bab(_3101).Load(48u + _3207));
            precise float _218 = _217 * _216;
            precise float _219 = (((_217 == 0.0f) || (_216 == 0.0f)) ? 0.0f : _218) + 1.0f;
            float4 _3331 = heap_tex3d(min(_9.Load(((_499 + 192u) >> 5u) << 2u), NULL_SLOT)).SampleLevel(_13, float3(mad(0.96969699859619140625f, _3312, 0.01515151560306549072265625f), mad(0.96969699859619140625f, _3311, 0.01515151560306549072265625f), mad(0.96969699859619140625f, _3313, 0.01515151560306549072265625f)), 0.0f);
            precise float _220 = asfloat((_3271 > _748) ? asuint(saturate(((_211 == 0.0f) || (_3263 == 0.0f)) ? 0.0f : _212)) : asuint(saturate(_219))) + asfloat(heap_bab(_3101).Load(52u + _3207));
            float _3337 = saturate(_220);
            precise float _221 = 0.715200006961822509765625f * _3318;
            precise float _222 = _3331.y - _3311;
            precise float _223 = _3331.x - _3312;
            precise float _224 = _3331.z - _3313;
            float _3341 = mad(0.072200000286102294921875f, _3316.z, mad(0.2125999927520751953125f, _3316.x, (_3318 == 0.0f) ? 0.0f : _221));
            precise float _225 = _222 * _3337;
            bool _3343 = _3337 == 0.0f;
            precise float _226 = _223 * _3337;
            precise float _227 = _224 * _3337;
            _3358 = asuint(mad(((_223 == 0.0f) || _3343) ? 0.0f : _226, _3341, _3312));
            _3359 = asuint(mad(((_222 == 0.0f) || _3343) ? 0.0f : _225, _3341, _3311));
            _3360 = asuint(mad(((_224 == 0.0f) || _3343) ? 0.0f : _227, _3341, _3313));
#endif
        }
        precise float _228 = (-0.4183773100376129150390625f) + asfloat(_3358);
        precise float _229 = (-0.4183773100376129150390625f) + asfloat(_3359);
        precise float _230 = (-0.4183773100376129150390625f) + asfloat(_3360);
        precise float _231 = 1.0f / _2620;
        precise float _232 = 14.0f * _228;
        precise float _233 = 14.0f * _229;
        precise float _234 = 14.0f * _230;
        precise float _235 = _2620 + (-1.0f);
        precise float _236 = _235 * _231;
        bool _3372 = _231 == 0.0f;
        float _3374 = ((_235 == 0.0f) || _3372) ? 0.0f : _236;
        precise float _237 = 0.5f * _231;
        float _3376 = _3372 ? 0.0f : _237;
        float3 rdx_out;
        uint rdx_lut_slot = min(_9.Load(((_499 + 992u) >> 5u) << 2u), NULL_SLOT);
        float4 _3404 = heap_tex3d(rdx_lut_slot).SampleLevel(_13, float3(mad(_3374, mad(0.071428574621677398681640625f, log2(mad(0.180000007152557373046875f, exp2(_232), 1.0000000116860974230803549289703e-07f)), 0.59508669376373291015625f), _3376), mad(_3374, mad(0.071428574621677398681640625f, log2(mad(0.180000007152557373046875f, exp2(_233), 1.0000000116860974230803549289703e-07f)), 0.59508669376373291015625f), _3376), mad(_3374, mad(0.071428574621677398681640625f, log2(mad(0.180000007152557373046875f, exp2(_234), 1.0000000116860974230803549289703e-07f)), 0.59508669376373291015625f), _3376)), 0.0f);
        rdx_out = _3404.xyz;
        if (rdx_active && rdx_is_hdr)
        {
            const float rdx_units_per_nit = 1.0f;

            float rdx_eff_peak = max(rdx_peak_nits, 100.0f);
            float rdx_eff_game = clamp(rdx_game_nits, 50.0f, rdx_eff_peak);
            float rdx_pw_units = rdx_eff_game * rdx_units_per_nit;
            float rdx_peak_ratio = max(rdx_eff_peak / rdx_eff_game, 1.0f);
            float rdx_base_pw = 203.0f * rdx_units_per_nit;
            float3 rdx_vanilla = rdx_sanitize(rdx_out) / max(rdx_base_pw, 1e-4f);

            if (rdx_tone_map == 0u)
            {
                // Vanilla+ mode: preserves native LUT2 curve + OKLab grading + exact peak clamp
                float3 rdx_norm = rdx_apply_user_grading(rdx_vanilla, rdx_peak_ratio);
                if (rdx_blowout > 0.001f)
                {
                    float y_v = max(rdx_luma(rdx_norm), 0.0f);
                    float tv = saturate((y_v - 0.18f) / max(rdx_peak_ratio - 0.18f, 0.1f));
                    float3 lab_v = rdx_ap1_to_oklab(rdx_norm);
                    lab_v.yz *= max(0.0f, 1.0f - saturate(rdx_blowout * tv * tv));
                    rdx_norm = rdx_oklab_to_ap1(lab_v);
                }
                rdx_out = rdx_clamp_ap1_gamut(rdx_norm, rdx_peak_ratio) * rdx_pw_units;
            }
            else
            {
                // v1.1 Full-Range LUT2-Anchored RenoDX HDR Upgrade:
                // Shadows & midtones (<= LUT2 diffuse white) stay 100% faithful to the title's
                // LUT1+LUT2 grading (preserving Focus Mode, Pause Menu, and timecycle intent),
                // while compressed highlights above diffuse white smoothly un-compress using
                // pre-LUT2 linear scene energy so daylight skies/clouds/bloom/speculars scale
                // cleanly up to full rdx_peak_nits instead of stalling in LUT2's ~510-nit rolloff.
                float3 rdx_ungraded = rdx_sanitize(float3(asfloat(_3087), asfloat(_3086), asfloat(_3088)));
                float3 rdx_pre_lut2 = rdx_sanitize(float3(0.18f * exp2(_232), 0.18f * exp2(_233), 0.18f * exp2(_234)) - 0.00310505204834044f);

                float rdx_y_ug = rdx_luma(rdx_ungraded);
                float rdx_y_gr = rdx_luma(rdx_pre_lut2);
                float rdx_y_van = rdx_luma(rdx_vanilla);

                // Beyond LUT1's 14-stop ceiling (~16..48), smoothly restore ungraded specular peak energy
                float rdx_y_lin = rdx_y_gr;
                if (rdx_y_ug > 16.0f && rdx_y_ug > rdx_y_gr)
                {
                    rdx_y_lin = lerp(rdx_y_gr, rdx_y_ug, smoothstep(16.0f, 48.0f, rdx_y_ug));
                }

                // Probe LUT2's actual diffuse-white gain (at scene 1.0) and ceiling peak on this frame
                float rdx_uv_w1 = mad(_3374, 0.59508669376373291015625f, _3376);
                float rdx_lut_w1 = rdx_luma(rdx_sanitize(heap_tex3d(rdx_lut_slot).SampleLevel(_13, float3(rdx_uv_w1, rdx_uv_w1, rdx_uv_w1), 0.0f).xyz)) / max(rdx_base_pw, 1e-4f);
                float rdx_lut_peak = rdx_luma(rdx_sanitize(heap_tex3d(rdx_lut_slot).SampleLevel(_13, float3(1.0f, 1.0f, 1.0f), 0.0f).xyz)) / max(rdx_base_pw, 1e-4f);
                float rdx_w1_scale = clamp(rdx_lut_w1, 0.1f, 1.5f);

                // Exposure-match pre-LUT2 linear luminance & ungraded reference to LUT2's diffuse-white gain
                float rdx_y_lin_matched = rdx_y_lin * rdx_w1_scale;

                // Begin highlight uncompression smoothly just above LUT2's diffuse white (~140-210 nits)
                // reaching full pre-LUT2 linear restoration by 65% of LUT2's ceiling (~500 nits on 800-nit screen).
                // Dimmed Pause Menu & Focus Mode LUTs (lut_peak <= 1.6 or y <= sh_lo) stay 100% untouched.
                float rdx_sh_lo = max(rdx_w1_scale * 1.05f, 0.65f);
                float rdx_sh_hi = max(rdx_lut_peak * 0.65f, rdx_sh_lo + 0.65f);
                float rdx_max_uncomp = clamp(max(rdx_peak_ratio / max(rdx_lut_peak, 1.0f) * 2.0f, 6.0f), 6.0f, 24.0f);
                float3 rdx_graded_hdr = rdx_vanilla;
                if (rdx_lut_peak > 1.6f && rdx_y_van > rdx_sh_lo && rdx_y_lin_matched > rdx_y_van)
                {
                    float rdx_uncomp_w = smoothstep(rdx_sh_lo, rdx_sh_hi, rdx_y_van);
                    float rdx_y_restored = lerp(rdx_y_van, rdx_y_lin_matched, rdx_uncomp_w);
                    float rdx_ratio = min(rdx_y_restored / rdx_y_van, rdx_max_uncomp);
                    float rdx_y_capped = rdx_y_van * rdx_ratio;
                    rdx_graded_hdr = rdx_vanilla * rdx_ratio;

                    // Restore wide-gamut AP1 highlight chroma lost to LUT2's ACES highlight desaturation
                    // using capped luminance + constant-luminance AP1 gamut safety (zero luma blowup/hue twist)
                    if (rdx_y_gr > 1e-5f)
                    {
                        float3 rdx_pre_scaled = rdx_pre_lut2 * (rdx_y_capped / rdx_y_gr);
                        float3 lab_g = rdx_ap1_to_oklab(rdx_graded_hdr);
                        float3 lab_p = rdx_ap1_to_oklab(rdx_pre_scaled);
                        float cp = length(lab_p.yz);
                        float cg = length(lab_g.yz);
                        if (cp > cg && cg > 1e-5f)
                        {
                            float c_blend = lerp(cg, cp, rdx_uncomp_w * 0.50f);
                            lab_g.yz = (lab_g.yz / cg) * c_blend;
                            float3 out_g = rdx_oklab_to_ap1(lab_g);
                            float min_g = min(out_g.r, min(out_g.g, out_g.b));
                            if (min_g < 0.0f)
                            {
                                float yg = max(rdx_luma(out_g), 0.0f);
                                float tg = (yg > min_g + 1e-6f) ? saturate(yg / (yg - min_g)) : 0.0f;
                                out_g = lerp(float3(yg, yg, yg), out_g, tg);
                            }
                            rdx_graded_hdr = max(out_g, 0.0f);
                        }
                    }
                }

                // Anchor ColorGradeStrength to LUT2's diffuse-white scale so lowering it never shifts exposure
                float3 rdx_ungraded_matched = rdx_ungraded * rdx_w1_scale;
                float3 rdx_scene = lerp(rdx_ungraded_matched, rdx_graded_hdr, saturate(rdx_grade_strength));

                // Apply RenoDX grading before tone mapping
                rdx_scene = rdx_apply_user_grading(rdx_scene, rdx_peak_ratio);

                float3 rdx_mapped;
                if (rdx_tone_map == 1u)
                    rdx_mapped = rdx_tonemap_renodrt(rdx_scene, rdx_peak_ratio, rdx_blowout, rdx_hue_correction);
                else if (rdx_tone_map == 5u)
                    rdx_mapped = rdx_tonemap_neutwo(rdx_scene, rdx_peak_ratio, rdx_blowout, rdx_hue_correction);
                else if (rdx_tone_map == 7u)
                    rdx_mapped = rdx_tonemap_psychov35(rdx_scene, rdx_peak_ratio, rdx_blowout, rdx_hue_correction);
                else
                    rdx_mapped = rdx_tonemap_exprolloff(rdx_scene, rdx_peak_ratio, rdx_blowout, rdx_hue_correction);

                rdx_out = rdx_mapped * rdx_pw_units;
            }
        }
        _3412 = asuint(rdx_out.x);
        _3413 = asuint(rdx_out.y);
        _3414 = asuint(rdx_out.z);
    }
    else
    {
        uint _2345 = min(_9.Load(((_499 + 32u) >> 5u) << 2u), NULL_SLOT);
        float4 _2349 = heap_buf(_2345).Load(0u);
        float _2350 = _2349.x;
        float _2351 = _2349.y;
        float _2352 = _2349.z;
        float _2353 = asfloat(_2336);
        float _2354 = asfloat(_2153);
        precise float _149 = _2353 * _2354;
        bool _2356 = _2354 == 0.0f;
        float _2358 = ((_2353 == 0.0f) || _2356) ? 0.0f : _149;
        float _2360 = asfloat(_2335);
        precise float _150 = _2360 * _2354;
        float _2363 = ((_2360 == 0.0f) || _2356) ? 0.0f : _150;
        float _2365 = asfloat(_2334);
        precise float _151 = _2365 * _2354;
        float _2368 = ((_2365 == 0.0f) || _2356) ? 0.0f : _151;
        float4 _2371 = heap_buf(_2345).Load(1u);
        float _2372 = _2371.x;
        float _2373 = _2371.y;
        float _2374 = _2371.z;
        float _2379 = max_zero(_2358);
        float _2383 = max_zero(_2363);
        float _2387 = max_zero(_2368);
        precise float _152 = 1.0f / mad(mad(_2383, _2350, _2351), _2383, _2374);
        precise float _153 = 1.0f / mad(mad(_2379, _2350, _2351), _2379, _2374);
        precise float _154 = 1.0f / mad(mad(_2387, _2350, _2351), _2387, _2374);
        precise float _155 = (-0.0f) - _2371.w;
        float _2400 = mad(mad(mad(_2383, _2350, _2372), _2383, _2373), _152, _155);
        float _2401 = mad(mad(mad(_2379, _2350, _2372), _2379, _2373), _153, _155);
        float _2402 = mad(mad(mad(_2387, _2350, _2372), _2387, _2373), _154, _155);
        precise float _156 = _2401 * _2352;
        bool _2404 = _2352 == 0.0f;
        precise float _157 = _2400 * _2352;
        precise float _158 = _2402 * _2352;
        _3412 = asuint(saturate(((_2400 == 0.0f) || _2404) ? 0.0f : _157));
        _3413 = asuint(saturate(((_2402 == 0.0f) || _2404) ? 0.0f : _158));
        _3414 = asuint(saturate(((_2401 == 0.0f) || _2404) ? 0.0f : _156));
    }
    float4 _3442 = CB4(544);
    float _3443 = _3442.x;
    uint _3444 = asuint(_3443);
    float _3445 = _3442.y;
    uint _3446 = asuint(_3445);
    float _3447 = _3442.z;
    uint _3448 = asuint(_3447);
    float _3449 = _3442.w;
    uint _3690;
    uint _3691;
    uint _3692;
    if ((asuint(_3449) == 0u) || ((rdx_strip & 4u) != 0u) || (rdx_active && rdx_vignette <= 0.001f))
    {
        _3690 = _3412;
        _3691 = _3413;
        _3692 = _3414;
    }
    else
    {
        float4 _3482 = CB4(528);
        float _3485 = _3482.z;
        float _3486 = _3482.w;
        float4 _3502 = CB4(560);
        float _3503 = _3502.x;
        float _3505 = _3502.z;
        float4 _3519 = CB4(576);
        float _3521 = _3519.z;
        float _3522 = _3519.w;
        precise float _238 = TEXCOORD.x - _3482.x;
        precise float _239 = TEXCOORD.y - _3482.y;
        precise float _240 = _3505 * _238;
        bool _3536 = _238 == 0.0f;
        precise float _241 = _3503 * _238;
        float _3542 = mad(_3502.w, _239, ((_3505 == 0.0f) || _3536) ? 0.0f : _240);
        float _3543 = mad(_3502.y, _239, ((_3503 == 0.0f) || _3536) ? 0.0f : _241);
        precise float _242 = _3486 * _3542;
        float _3547 = ((_3486 == 0.0f) || (_3542 == 0.0f)) ? 0.0f : _242;
        precise float _243 = _3485 * _3543;
        float _3551 = ((_3485 == 0.0f) || (_3543 == 0.0f)) ? 0.0f : _243;
        precise float _244 = (-0.0f) - _3519.x;
        float _3553 = mad(_3551, _3551, mad(_3547, _3547, _244));
        precise float _245 = _3553 * _3522;
        float4 _3560 = heap_tex1d(min(_9.Load(((_499 + 160u) >> 5u) << 2u), NULL_SLOT)).Sample(_13, saturate(((_3553 == 0.0f) || (_3522 == 0.0f)) ? 0.0f : _245));
        float _3561 = _3560.w;
        bool _3563 = _3521 > 1.0f;
        precise float _246 = _3449 * _3561;
        float _3567 = ((_3449 == 0.0f) || (_3561 == 0.0f)) ? 0.0f : _246;
        if (rdx_active) { _3567 *= saturate(rdx_vignette); }
        uint _3589;
        uint _3590;
        uint _3591;
        if (_3521 <= 1.0f)
        {
            _3589 = _3412;
            _3590 = _3413;
            _3591 = _3414;
        }
        else
        {
            float _3571 = asfloat(_3412);
            precise float _247 = _3521 + _3571;
            float _3572 = asfloat(_3413);
            precise float _248 = _3521 + _3572;
            float _3573 = asfloat(_3414);
            precise float _249 = _3521 + _3573;
            precise float _250 = 1.0f / _247;
            precise float _251 = 1.0f / _248;
            precise float _252 = 1.0f / _249;
            precise float _253 = _3571 * _250;
            precise float _254 = _3572 * _251;
            precise float _255 = _3573 * _252;
            _3589 = asuint(((_3571 == 0.0f) || (_250 == 0.0f)) ? 0.0f : _253);
            _3590 = asuint(((_3572 == 0.0f) || (_251 == 0.0f)) ? 0.0f : _254);
            _3591 = asuint(((_3573 == 0.0f) || (_252 == 0.0f)) ? 0.0f : _255);
        }
        float _3623 = asfloat(_3589);
        precise float _256 = asfloat(_3563 ? asuint(clamp(_3443, 0.0f, 0.5f)) : _3444) - _3623;
        float _3625 = asfloat(_3590);
        precise float _257 = asfloat(_3563 ? asuint(clamp(_3445, 0.0f, 0.5f)) : _3446) - _3625;
        float _3627 = asfloat(_3591);
        precise float _258 = asfloat(_3563 ? asuint(clamp(_3447, 0.0f, 0.5f)) : _3448) - _3627;
        float _3628 = mad(_256, _3567, _3623);
        float _3630 = mad(_257, _3567, _3625);
        float _3632 = mad(_258, _3567, _3627);
        uint _3686;
        uint _3687;
        uint _3688;
        if (_3563)
        {
            precise float _259 = 1.0f - _3628;
            precise float _260 = 1.0f - _3630;
            precise float _261 = 1.0f - _3632;
            precise float _262 = _3521 * _3628;
            bool _3640 = _3521 == 0.0f;
            float _3643 = (_3640 || (_3628 == 0.0f)) ? 0.0f : _262;
            precise float _263 = _3521 * _3630;
            float _3646 = (_3640 || (_3630 == 0.0f)) ? 0.0f : _263;
            precise float _264 = _3521 * _3632;
            float _3670 = (_3640 || (_3632 == 0.0f)) ? 0.0f : _264;
            precise float _265 = 1.0f / max(9.9999999747524270787835121154785e-07f, _259);
            precise float _266 = 1.0f / max(9.9999999747524270787835121154785e-07f, _260);
            precise float _267 = 1.0f / max(9.9999999747524270787835121154785e-07f, _261);
            precise float _268 = _3643 * _265;
            precise float _269 = _3646 * _266;
            precise float _270 = _3670 * _267;
            _3686 = asuint(((_3643 == 0.0f) || (_265 == 0.0f)) ? 0.0f : _268);
            _3687 = asuint(((_3646 == 0.0f) || (_266 == 0.0f)) ? 0.0f : _269);
            _3688 = asuint(((_3670 == 0.0f) || (_267 == 0.0f)) ? 0.0f : _270);
        }
        else
        {
            _3686 = asuint(_3628);
            _3687 = asuint(_3630);
            _3688 = asuint(_3632);
        }
        _3690 = _3686;
        _3691 = _3687;
        _3692 = _3688;
    }
    uint _3781;
    uint _3782;
    uint _3783;
    if (_565)
    {
        _3781 = _3690;
        _3782 = _3691;
        _3783 = _3692;
    }
    else
    {
        float4 _3719 = asfloat(heap_bab(_4018).Load4(min(_4016 + 32u, 2147483584u)));
        float _3720 = _3719.w;
        float3 _3733 = asfloat(heap_bab(_4018).Load4(min(_4016 + 48u, 2147483584u)).xyz);
        float _3734 = _3733.x;
        float _3735 = _3733.y;
        float _3737 = asfloat(_3690);
        float _3738 = log2(_3737);
        float _3740 = asfloat(_3691);
        float _3741 = log2(_3740);
        float _3742 = asfloat(_3692);
        float _3743 = log2(_3742);
        precise float _271 = _3720 * _3737;
        bool _3744 = _3720 == 0.0f;
        precise float _272 = _3734 * _3738;
        bool _3749 = _3734 == 0.0f;
        precise float _273 = _3734 * _3741;
        precise float _274 = _3734 * _3743;
        precise float _275 = _3720 * _3740;
        precise float _276 = _3720 * _3742;
        precise float _277 = (-0.0f) - _3733.z;
        _3781 = (0.003130800090730190277099609375f > _3737) ? asuint((_3744 || (_3737 == 0.0f)) ? 0.0f : _271) : asuint(mad(exp2((_3749 || (_3738 == 0.0f)) ? 0.0f : _272), _3735, _277));
        _3782 = (0.003130800090730190277099609375f > _3740) ? asuint((_3744 || (_3740 == 0.0f)) ? 0.0f : _275) : asuint(mad(exp2((_3749 || (_3741 == 0.0f)) ? 0.0f : _273), _3735, _277));
        _3783 = (0.003130800090730190277099609375f > _3742) ? asuint((_3744 || (_3742 == 0.0f)) ? 0.0f : _276) : asuint(mad(exp2((_3749 || (_3743 == 0.0f)) ? 0.0f : _274), _3735, _277));
    }
    float _3784 = asfloat(_3781);
    precise float _278 = 0.514900028705596923828125f * _3784;
    precise float _279 = 0.265399992465972900390625f * _3784;
    precise float _280 = 0.02480000071227550506591796875f * _3784;
    float4 _3816 = CB4(1104);
    float _3820 = _3816.w;
    float2 _3830 = CB4(1120).xy;
    float _3833 = asfloat(_3782);
    float4 _3852 = CB4(1152);
    float _3855 = _3852.z;
    float _3856 = _3852.w;
    float _3858 = asfloat(_3783);
    float _3859 = mad(0.1606999933719635009765625f, _3858, mad(0.324400007724761962890625f, _3833, _278));
    float _3861 = mad(0.06419999897480010986328125f, _3858, mad(0.67040002346038818359375f, _3833, _279));
    float _3863 = mad(0.85039997100830078125f, _3858, mad(0.1247999966144561767578125f, _3833, _280));
    float _3875 = max_zero(_3861);
    precise float _281 = 1.0f / max(0.00999999977648258209228515625f, _3859);
    precise float _282 = (max_zero(_3863)) + _3875;
    float _3881 = saturate(mad((_101 == 0.0f) ? 0.0f : _102, _3830.x, _3830.y));
    float _3884 = mad(mad(_282, _281, 1.0f), 1.33000004291534423828125f, -1.67999994754791259765625f);
    precise float _283 = _3884 * _3875;
    float _3888 = ((_3884 == 0.0f) || (_3875 == 0.0f)) ? 0.0f : _283;
    precise float _284 = _3820 * _3888;
    float _3892 = ((_3820 == 0.0f) || (_3888 == 0.0f)) ? 0.0f : _284;
    precise float _285 = (-0.0f) - _3784;
    precise float _286 = (-0.0f) - _3833;
    precise float _287 = (-0.0f) - _3858;
    float _3896 = mad(mad(_3892, _3816.x, _285), _3881, _3784);
    float _3898 = mad(mad(_3892, _3816.y, _286), _3881, _3833);
    float _3900 = mad(mad(_3892, _3816.z, _287), _3881, _3858);
    uint _3972;
    uint _3973;
    uint _3974;
    if ((asuint(_3856) == 0u) || ((rdx_strip & 2u) != 0u))
    {
        _3972 = asuint(_3896);
        _3973 = asuint(_3898);
        _3974 = asuint(_3900);
    }
    else
    {
        float4 _3932 = CB4(1168);
        float _3933 = _3932.x;
        float _3936 = _3932.w;
        precise float _288 = 0.5f - _3852.y;
        precise float _289 = 0.5f - _3852.x;
        precise float _290 = _3932.y - _3933;
        precise float _291 = _3932.z - _3936;
        precise float _292 = (-0.5f) + TEXCOORD.x;
        precise float _293 = (-0.5f) + TEXCOORD.y;
        precise float _294 = 1.0f / mad(_290, TEXCOORD.x, _3933);
        precise float _295 = _3855 * _292;
        bool _3951 = _3855 == 0.0f;
        precise float _296 = _3855 * _293;
        precise float _297 = 1.0f / mad(_291, TEXCOORD.y, _3936);
        float4 _3962 = heap_tex2d(min(_9.Load(((_499 + 1056u) >> 5u) << 2u), NULL_SLOT)).Sample(_13, float2(mad((_3951 || (_292 == 0.0f)) ? 0.0f : _295, _297, _289), mad((_3951 || (_293 == 0.0f)) ? 0.0f : _296, _294, _288)));
        precise float _298 = _3962.x - _3896;
        precise float _299 = _3962.y - _3898;
        precise float _300 = _3962.z - _3900;
        _3972 = asuint(mad(_3856, _298, _3896));
        _3973 = asuint(mad(_3856, _299, _3898));
        _3974 = asuint(mad(_3856, _300, _3900));
    }
    float3 _4053 = CB4(384).xyz;
    float _4068 = asfloat(_3973);
    precise float _301 = 0.7153999805450439453125f * _4068;
    float _4071 = asfloat(_3972);
    float _4073 = asfloat(_3974);
    float _4074 = mad(0.07209999859333038330078125f, _4073, mad(0.2125000059604644775390625f, _4071, (_4068 == 0.0f) ? 0.0f : _301));
    uint _4075 = asuint(_4074);
    bool _4076 = asuint(asfloat(heap_bab(_4018).Load4(min(_4016, 2147483584u))).w) == 0u;
    float _4077 = mad(heap_tex2darr(_2680).Load(int4(uint3(63u & uint(gl_FragCoord.x), 63u & uint(gl_FragCoord.y), _2673), 0u)).x, 2.0f, -1.0f);
    uint _4078 = asuint(_4077);
    uint _4096;
    if (_4076)
    {
        _4096 = _4078;
    }
    else
    {
        precise float _302 = 1.0f - abs(_4077);
        precise float _303 = 1.0f - sqrt(_302);
        float _4090 = asfloat(((0.0f < _4077) || (0.0f > _4077)) ? (1065353216u | (2147483648u & _4078)) : 0u);
        precise float _304 = _303 * _4090;
        _4096 = asuint(((_303 == 0.0f) || (_4090 == 0.0f)) ? 0.0f : _304);
    }
    float _4097 = asfloat(_4096);
    float _4098 = mad(_4053.x, _4097, _4071);
    uint _4099 = asuint(_4098);
    float _4100 = mad(_4053.y, _4097, _4068);
    uint _4101 = asuint(_4100);
    float _4102 = mad(_4053.z, _4097, _4073);
    uint _4103 = asuint(_4102);
    uint _4131;
    uint _4132;
    uint _4133;
    uint _4134;
    if (_4076)
    {
        _4131 = asuint(saturate(_4098));
        _4132 = asuint(saturate(_4074));
        _4133 = asuint(saturate(_4100));
        _4134 = asuint(saturate(_4102));
    }
    else
    {
        _4131 = _4099;
        _4132 = _4075;
        _4133 = _4101;
        _4134 = _4103;
    }
    SV_Target.x = asfloat(_4131);
    SV_Target.y = asfloat(_4133);
    SV_Target.z = asfloat(_4134);
    SV_Target.w = asfloat(_4132);
}

SPIRV_Cross_Output main(SPIRV_Cross_Input stage_input)
{
    gl_FragCoord = stage_input.gl_FragCoord;
    gl_FragCoord.w = 1.0 / gl_FragCoord.w;
    TEXCOORD = stage_input.TEXCOORD;
    TEXCOORD_1 = stage_input.TEXCOORD_1;
    frag_main();
    SPIRV_Cross_Output stage_output;
    stage_output.SV_Target = SV_Target;
    return stage_output;
}
