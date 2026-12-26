// The byte of the shadow-mask atlas of the ray-traced local shadows' constant-cost path, as the layer keeps it:
// a visibility in 6 bits, v6 = round(63 v), and a history class of 0 to 3 in one R8_UINT texel, which the
// passes of the path read back as both and the tiled lighting reads as a plain visibility, byte / 255.
//
// The value is above the class (issue #2806; the console has them the other way round). The two low bits are
// not the class itself: the lighting does not mask them, so a fully shadowed pixel of a settled scene (class 3)
// would be lit at 3 / 255, while a tile that is shadowed throughout has no atlas block, its table word is 0 and it
// is lit at 0. Under a bright lamp that step shows as 8 x 8 blocks along the dark side of every soft shadow. So
// the low bits are the value's own two top bits, which make the byte v6 repeated to 8 bits (0 at 0, 255 at 63, and
// round(255 v6 / 63) within 1 between), with a number for the class XORed in: 0 for class 3, 1 for class 0 (what a
// tile hit by something that moves has, every frame), 2 and 3 for classes 1 and 2, which a pixel leaves after a
// frame each. Class 3 is then read exactly, class 0 to within 1 / 255, which is the step of the table's own words.
// Every pair of a value and a class has its own byte, so what the passes read back is what they stored.
//
// The two translated writers (crates/larp-shader/src/emit/by_hash/code.rs, eb9a057a81d18c42 and e6ac855a4cddb16d)
// store v6 << 2: the same value, with the class this reads from low bits of 0. That is 3 for v6 below 16.

// `v6`: 0 to 63. `cls`: 0 to 3.
uint shadow_atlas_byte(uint v6, uint cls)
{
    return (v6 << 2u) | (((v6 >> 4u) ^ (cls + 1u)) & 3u);
}

// The class of a byte (the value is byte >> 2).
uint shadow_atlas_class(uint byte)
{
    return (((byte >> 6u) ^ byte) + 3u) & 3u;
}

// The value of a pixel that has a history: the old one, moved by `weight` of its way to the new one, as the console
// has it, but one that is less than a step of the 6 bits short of the new one takes the new one.
//
// Without that the last step was never made. With the least weight, a third, 1 / 63 goes a third of the way to 0,
// which is stored as 1 / 63 again: a pixel that had once been lit stayed at 1.6% of the lamp for good in full
// shadow, in every tile with an edge in it, beside dark tiles without a block, whose word goes on to 1 / 255. Those
// tiles showed as squares. The same at the other end, short of full light. (The console's square root has smaller
// steps in the dark and stops at 0.9%.)
float shadow_atlas_mix(float weight, float change, float before)
{
    precise float mixed = mad(weight, change, before);
    precise float after = before + change;
    precise float left = after - mixed;
    return (abs(left) < 0.01587301678955554962158203125f) ? after : mixed;
}
