// The pixel stage of a pipeline that has none (depth or stencil alone) when the engine draws a part of each quad of four pixels: it
// leaves out the pixels whose bit of the mask is clear and writes no target. Pipelines with a pixel program have their own in a form
// that does the same (stage Quad of the pack).
//
// Bit (x & 1) | (y & 1) << 1 of the mask stands for pixel (x, y).
//
// Word 1 is always nought. It is added to the row the mask is read from, so that no driver can know the row when it makes the program:
// NVIDIA's gives a pixel program behind a mesh program old values for some root constants read at a row it knows. The finished programs
// do the same with their word of that kind.
//
// STEADY: that word is read at a row the driver knows, too, and may be another program's. So it counts only if it is one of two certain numbers, which none
// of them is; what is left is nought whatever the driver gives, and the driver does not know it (src/render/rows.rs does the same to the finished programs).
//
// The position is its only input: at row 0, where every first stage of such a pipeline hands it on.
//
// Compile (Windows SDK 10.0.26100, with dxil.dll beside dxc.exe so the result is signed):
//   dxc -T ps_6_0 -E main -Fo quad_mask.dxil quad_mask.hlsl
//   dxc -T ps_6_0 -E main -D STEADY -Fo quad_mask_steady.dxil quad_mask.hlsl
cbuffer Words : register(b0, space0) {
    uint4 words[1]; // [0].x the mask, [0].y nought
};

void main(float4 position : SV_Position) {
    uint2 pixel = uint2(position.xy) & 1;
    uint nought = words[0].y;
#ifdef STEADY
    if ((nought * nought ^ nought) != 434)
        nought = 0;
#endif
    uint mask = words[nought].x;
    if ((mask >> (pixel.x | pixel.y << 1) & 1) == 0)
        discard;
}
