// Optional mirrored borders for Reflex 2 Latewarp (src/render/framewarp/margin.rs).
// Adapted from tomk134/vodka-fw patch 1d559c9a (GPL-3.0-or-later).
//
//   dxc -T cs_6_0 -E main -rootsig-define SIGNATURE -Fo framewarp_margin.dxil framewarp_margin.hlsl
#define SIGNATURE "RootConstants(num32BitConstants=8, b0), DescriptorTable(SRV(t0, numDescriptors=2), UAV(u0, numDescriptors=2))"

cbuffer Bounds : register(b0) {
    int2 colorSize, depthSize;
    int2 colorPad, depthPad;
};
Texture2D<float4> colorIn : register(t0);
Texture2D<float> depthIn : register(t1);
RWTexture2D<float4> colorOut : register(u0);
RWTexture2D<float> depthOut : register(u1);

// The margin on either side never exceeds the source extent.
int2 mirrorPixel(int2 p, int2 size) {
    return min(max(p, -1 - p), 2 * size - 1 - p);
}

[RootSignature(SIGNATURE)]
[numthreads(8, 8, 1)]
void main(uint3 tid : SV_DispatchThreadID) {
    int2 p = int2(tid.xy);
    if (all(p < colorSize + 2 * colorPad))
        colorOut[p] = colorIn.Load(int3(mirrorPixel(p - colorPad, colorSize), 0));
    if (all(p < depthSize + 2 * depthPad))
        depthOut[p] = depthIn.Load(int3(mirrorPixel(p - depthPad, depthSize), 0));
}
