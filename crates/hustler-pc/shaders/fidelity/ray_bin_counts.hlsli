#ifndef LARP_RAY_BIN_COUNTS_INCLUDED
#define LARP_RAY_BIN_COUNTS_INCLUDED

// Called at the end of the screen-probe and reflection traces. All callers
// require [WaveSize(32)], so the first mask word covers every active lane.
// Previously each iteration picked the first remaining lane's bin, added
// that bin's population once and removed those lanes. WaveMatch partitions
// the same lanes by the full uint key at once. Elect the same lowest lane.
// The atomic's return is unused: only the integer totals are observable,
// even if different keys map to the same address after clamping.
uint ray_bin_count(uint key)
{
    if (key == 65535u)
        return 0u;
    uint peers = WaveMatch(key).x;
    return (uint)firstbitlow(peers) == WaveGetLaneIndex() ? countbits(peers) : 0u;
}

#endif
