// DLSS-G bidirectional distortion field for a rotation about the camera center
// (src/render/framewarp/field.rs). Adapted from tomk134/vodka-fw, fw4
// (02792df2492a711c77b4903384f251dcb30741f6, GPL-3.0-or-later).
//
//   dxc -T cs_6_0 -E main -rootsig-define SIGNATURE -Fo framewarp_field.dxil framewarp_field.hlsl
#define SIGNATURE "RootConstants(num32BitConstants=36, b0), DescriptorTable(UAV(u0))"

cbuffer Constants : register(b0) {
    row_major float4x4 target_to_rendered;
    row_major float4x4 rendered_to_target;
    uint2 size;
    uint identity;
    uint padding;
};
RWTexture2D<float4> field : register(u0);

float2 offsetUV(float4 clip, float2 uv) {
    return (clip.xy / clip.w) * float2(0.5, -0.5) + 0.5 - uv;
}

[RootSignature(SIGNATURE)]
[numthreads(8, 8, 1)]
void main(uint3 id : SV_DispatchThreadID) {
    if (id.x >= size.x || id.y >= size.y) return;
    if (identity != 0u) {
        field[id.xy] = float4(0.0, 0.0, 0.0, 0.0);
        return;
    }
    float2 uv = (float2(id.xy) + 0.5) / float2(size);
    float4 clip = float4(uv.x * 2.0 - 1.0, 1.0 - uv.y * 2.0, 0.0, 1.0);
    float2 rg = offsetUV(mul(clip, target_to_rendered), uv);
    float2 ba = offsetUV(mul(clip, rendered_to_target), uv);
    field[id.xy] = float4(rg, ba);
}
