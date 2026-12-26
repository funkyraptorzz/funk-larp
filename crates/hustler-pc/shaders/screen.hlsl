// What the window shows (src/render/screen.rs): the engine's picture, and its interface over it.
//
//   dxc -T vs_6_6 -E corner -Fo screen_corner.dxil screen.hlsl
//   dxc -T ps_6_6 -E texel -Fo screen_texel.dxil screen.hlsl
//   dxc -T ps_6_6 -E pane -Fo screen_pane.dxil screen.hlsl
//   dxc -T ps_6_6 -E alone -Fo screen_alone.dxil screen.hlsl
//
// The interface has a size of its own, and its colours are multiplied by how much they cover. On a screen in HDR the engine makes its picture for
// that (PQ, BT.2020), but not its interface: that is brought there, its white as bright as `white` says (nits).
cbuffer C : register(b0) {
    uint under, over, what;
    float white;
    // Where the picture and the interface lie in the window's buffer: left, top, width, height.
    float4 picture_at, interface_at;
    float light;
    // The rows of the window's buffer between the bars of a film scene: the first, and the one behind the last. (All of them, if it is none.)
    float2 film;
};
SamplerState stretch : register(s0);

static const uint COVERED = 1, UNDER_IS_PLAIN = 2, OVER_IS_PLAIN = 4, IS_LIT = 8, IS_BRIGHT = 16, SMALLER = 32;

float4 corner(uint i : SV_VertexID) : SV_Position {
    return float4(float2(i & 1, i >> 1) * 4.0 - 1.0, 0.0, 1.0);
}

float3 pq(float3 nits) {
    float3 p = pow(saturate(nits / 10000.0), 0.1593017578125);
    return pow((0.8359375 + 18.8515625 * p) / (1.0 + 18.6875 * p), 78.84375);
}

float3 nits_of(float3 c) {
    float3 p = pow(saturate(c), 1.0 / 78.84375);
    return 10000.0 * pow(max(p - 0.8359375, 0.0) / (18.8515625 - 18.6875 * p), 1.0 / 0.1593017578125);
}

// The player wants the picture so much brighter than the engine made it, or darker. (Fidelity's.)
float3 lit(float3 c) {
    return what & IS_BRIGHT ? pq(nits_of(c) * light) : pow(saturate(pow(max(c, 0.0), 2.2) * light), 1.0 / 2.2);
}

float4 brought(float4 c, float white) {
    float covers = saturate(c.a);
    float3 l = pow(saturate(c.rgb / max(covers, 1e-4)), 2.2);
    float3 wide = float3(
        dot(l, float3(0.6274039, 0.3292830, 0.0433131)),
        dot(l, float3(0.0690973, 0.9195404, 0.0113623)),
        dot(l, float3(0.0163914, 0.0880133, 0.8955953)));
    return float4(pq(wide * white) * covers, covers);
}

// The interface as it is laid over the picture at a point of the window's buffer. Beside it there is nothing.
float4 laid_over(float2 at) {
    float2 p = (at - interface_at.xy) / interface_at.zw;
    if (any(p < 0.0) || any(p > 1.0))
        return 0.0;
    Texture2D<float4> laid = ResourceDescriptorHeap[over];
    float4 i = laid.SampleLevel(stretch, p, 0.0);
    return what & OVER_IS_PLAIN ? brought(i, white) : i;
}

// The picture at a point of the window's buffer, as bright as it is shown. Beside it there is black.
float3 seen(float2 at) {
    Texture2D<float4> picture = ResourceDescriptorHeap[under];
    float4 c = float4(0.0, 0.0, 0.0, 1.0);
    if (what & SMALLER) {
        float2 p = (at - picture_at.xy) / picture_at.zw;
        float there = any(p < 0.0) || any(p > 1.0) ? 0.0 : 1.0;
        c.rgb = picture.SampleLevel(stretch, p, 0.0).rgb * there;
    } else {
        c.rgb = picture.Load(int3(at, 0)).rgb;
    }
    if (what & UNDER_IS_PLAIN)
        c = brought(c, white);
    if (what & IS_LIT)
        c.rgb = lit(c.rgb);
    return c.rgb;
}

float4 texel(float4 at : SV_Position) : SV_Target {
    float3 c = seen(at.xy);
    if (what & COVERED) {
        float4 i = laid_over(at.xy);
        c = c * (1.0 - i.a) + i.rgb;
    }
    return float4(c, 1.0);
}

// The interface alone as `texel` lays it over the picture, for frame generation, which does that itself. The bars of a film scene are part of it, with
// what the picture has there: they stay where they are.
float4 alone(float4 at : SV_Position) : SV_Target {
    if (at.y < film.x || at.y >= film.y)
        return texel(at);
    if (what & COVERED)
        return laid_over(at.xy);
    return 0.0;
}

// A panel of ours over it, texel for texel: from where it begins on, row by row, blue in the lowest byte.
//
// This runs for pixels beside the panel as well: they are drawn four at a time, and at its edge some of the four lie outside. Nobody sees what
// comes of them, but they read too, and the card does not know how long the buffer is.
cbuffer P : register(b0) {
    uint2 begins, extent;
    float nits;
};
ByteAddressBuffer sheet : register(t0);

float4 pane(float4 at : SV_Position) : SV_Target {
    uint2 p = min(uint2(at.xy) - begins, extent - 1);
    uint c = sheet.Load(4 * (p.y * extent.x + p.x));
    float4 t = float4(c >> 16 & 255, c >> 8 & 255, c & 255, c >> 24) / 255.0;
    return nits > 0.0 ? brought(t, nits) : t;
}
