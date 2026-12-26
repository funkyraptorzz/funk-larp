// Sharpening of the picture DLSS made (src/render/sharpen.rs): AMD's RCAS (Robust Contrast Adaptive Sharpening, `FsrRcasF` of FidelityFX Super
// Resolution 1, v1.20210629), with its own damping of what may be noise. For light, which the engine maps to the screen afterwards, and for colours
// from 0 to 1:
//
//   dxc -T cs_6_0 -E main -D LINEAR=1 -rootsig-define SIGNATURE -Fo sharpen_linear.dxil sharpen.hlsl
//   dxc -T cs_6_0 -E main -D LINEAR=0 -rootsig-define SIGNATURE -Fo sharpen_plain.dxil sharpen.hlsl
//
// It takes from each texel what its four neighbours have, only as much as leaves all of them between 0 and 1. So light is brought there first and back
// again behind it: by its brightest colour, the hue stays. What comes out is held near the darkest and the brightest of the five in light, too: a thin
// bright line would have a dark and a glaring rim otherwise, which break it into beads where it is not quite level. (Holding it, and the colour a texel
// keeps, are ours.)
//
// RCAS is AMD's:
//
// Copyright (c) 2021 Advanced Micro Devices, Inc. All rights reserved.
//
// Permission is hereby granted, free of charge, to any person obtaining a copy of this software and associated documentation files (the "Software"), to
// deal in the Software without restriction, including without limitation the rights to use, copy, modify, merge, publish, distribute, sublicense, and/or
// sell copies of the Software, and to permit persons to whom the Software is furnished to do so, subject to the following conditions:
//
// The above copyright notice and this permission notice shall be included in all copies or substantial portions of the Software.
//
// THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
// FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
// LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM, OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN
// THE SOFTWARE.
#define SIGNATURE "RootConstants(num32BitConstants=4, b0), DescriptorTable(SRV(t0), UAV(u0))"

cbuffer Words : register(b0) {
    uint2 size;
    // Of AMD's strongest.
    float strength;
    // How far light may go past the brightest and the darkest there is, of these.
    float past;
};
Texture2D<float4> made : register(t0);
RWTexture2D<float4> shown : register(u0);

// Where RCAS ends: more looks unnatural (AMD).
static const float LIMIT = 0.25 - 1.0 / 16.0;

float most(float3 c) { return max(c.r, max(c.g, c.b)); }
float luma(float3 c) { return dot(c, float3(0.25, 0.5, 0.25)); }

// A texel as RCAS wants it, and its brightest colour as it was.
float3 tap(int2 at, out float light) {
    float3 c = clamp(made[clamp(at, 0, int2(size) - 1)].rgb, 0.0, 65504.0);
    light = most(c);
#if LINEAR
    // x / (1 + x), and the root of it, as an eye tells darkness.
    return light > 0.0 ? c * (sqrt(light / (1.0 + light)) / light) : 0.0;
#else
    return min(c, 1.0);
#endif
}

[RootSignature(SIGNATURE)]
[numthreads(8, 8, 1)]
void main(uint2 id : SV_DispatchThreadID) {
    if (any(id >= size)) return;
    int2 at = int2(id);
    //    b
    //  d e f
    //    h
    float bright[5];
    float3 b = tap(at + int2(0, -1), bright[0]);
    float3 d = tap(at + int2(-1, 0), bright[1]);
    float3 e = tap(at, bright[2]);
    float3 f = tap(at + int2(1, 0), bright[3]);
    float3 h = tap(at + int2(0, 1), bright[4]);
    float3 ring_min = min(min(b, d), min(f, h));
    float3 ring_max = max(max(b, d), max(f, h));
    // As much as takes no colour below 0 or above 1.
    float3 to_min = min(ring_min, e) / max(4.0 * ring_max, 1e-6);
    float3 to_max = (1.0 - max(ring_max, e)) / min(4.0 * ring_min - 4.0, -1e-6);
    float lobe = clamp(most(max(-to_min, to_max)), -LIMIT, 0.0) * strength;
    // A texel that is unlike all around it may be noise: half as much.
    float4 around = float4(luma(b), luma(d), luma(f), luma(h));
    float own = luma(e);
    float highest = max(own, max(max(around.x, around.y), max(around.z, around.w)));
    float lowest = min(own, min(min(around.x, around.y), min(around.z, around.w)));
    lobe *= 1.0 - 0.5 * saturate(abs(dot(around, 0.25) - own) / max(highest - lowest, 1e-6));
    // Only how bright it is: colour by colour, grey beside a yellow line would turn blue.
    float sharp = saturate((lobe * (around.x + around.y + around.z + around.w) + own) / (4.0 * lobe + 1.0));
    float3 c = own > 0.0 ? saturate(e * (sharp / own)) : 0.0;
#if LINEAR
    float light = most(c);
    float back = min(light * light, 1.0 - 1.0 / 65536.0);
    back /= 1.0 - back;
    float dark = min(bright[2], min(min(bright[0], bright[1]), min(bright[3], bright[4])));
    float glare = max(bright[2], max(max(bright[0], bright[1]), max(bright[3], bright[4])));
    back = clamp(back, dark / (1.0 + past), min(glare * (1.0 + past), 65504.0));
    c = light > 0.0 ? c * (back / light) : 0.0;
#endif
    shown[id] = float4(c, made[id].a);
}
