// Cuts the numbers of groups of a dispatch into parts of at most 65,535 (src/render/parts.rs): so many a PC promises to run at once in one direction.
//
//   dxc -T cs_6_0 -E main -Fo parts.dxil parts.hlsl
//
// The first part has the first 65,535 groups in x, the next those behind them, and so on; what is left over has none. More than all parts hold is nothing the
// engine asks for, and does not run: a card that is told to do so much at once is stopped by Windows. The same goes for more than a million groups in more than
// one direction. The most that was ever asked for is kept, for the log.
#define ROOT "RootConstants(num32BitConstants = 3, b0), SRV(t0), UAV(u0), UAV(u1)"

ByteAddressBuffer record : register(t0);
RWByteAddressBuffer parts : register(u0);
RWByteAddressBuffer asked : register(u1);
cbuffer Words : register(b0) {
    // Bytes from the 16 the record begins in to it, how many parts there are, and whose they are.
    uint at, count, whose;
};

static const uint MOST = 65535;

[RootSignature(ROOT)]
[numthreads(1, 1, 1)]
void main() {
    uint3 groups = record.Load3(at);
    asked.InterlockedMax(8 * whose, groups.x);
    uint room = count * MOST;
    if (groups.x > room) {
        asked.InterlockedAdd(8 * whose + 4, groups.x - room);
    }
    for (uint n = 0; n < count; n++) {
        uint before = n * MOST;
        uint left = groups.x > before ? groups.x - before : 0;
        parts.Store3(12 * n, uint3(min(left, MOST), groups.yz));
    }
}

// GPU-counted split dispatch: writes exact part count to byte 0 (for ExecuteIndirect pCountBuffer)
// and `[first_group_x, groups_x, groups_y, groups_z]` (16 bytes each) starting at byte 16.
// Runs 100% of groups on frame 1 with zero dropped groups (up to `count * 65535`) and zero wasted empty dispatches.
[RootSignature(ROOT)]
[numthreads(1, 1, 1)]
void main_counted() {
    uint3 groups = record.Load3(at);
    asked.InterlockedMax(8 * whose, groups.x);
    uint used = groups.x == 0 ? 0 : min((groups.x + MOST - 1) / MOST, count);
    uint room = count * MOST;
    if (groups.x > room) {
        asked.InterlockedAdd(8 * whose + 4, groups.x - room);
    }
    parts.Store(0, used);
    for (uint n = 0; n < used; n++) {
        uint before = n * MOST;
        uint left = groups.x - before;
        parts.Store4(16 + 16 * n, uint4(before, min(left, MOST), groups.yz));
    }
}
