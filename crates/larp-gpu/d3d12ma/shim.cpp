// The layer's use of D3D12 Memory Allocator (D3D12MemAlloc.h, D3D12MemAlloc.cpp: AMD's, v3.3.0, as
// released; LICENSE.txt, NOTICES.txt), as C functions for `larp_gpu::texheap`.
//
// A texture is placed in a piece of a heap of one of three pools of the allocator's: by what the heap
// may hold (textures that are targets, and those that are not: as the lowest heap tier wants them),
// and the textures placed on 4 KiB apart from the others (below).
// The pools have a fixed heap size. That is what keeps the allocator's own budget rule out: in its
// default pools, and in a pool that sizes its heaps itself, an allocation made while the process is
// over the system's budget gets a heap of its own before the heaps there are looked at
// (`CalcAllocationParams`, `AllocateMemory`), so their free space is never taken again and every
// texture is a heap. A pool with a fixed heap size has no such path. Whether a pool may make a heap
// is the caller's word (`grow`).
//
// A small texture is placed on 4 KiB where the host allows it (`on_4k`): at the default alignment
// every texture takes a multiple of 64 KiB, and most streamed textures are smaller than that. The
// allocator asks for it only on its own `CreateResource` path, which would own the texture; here
// the caller's `AllocateMemory` is given the sizes the device answers. These textures have heaps of
// their own: tens of thousands of pieces of a few KiB, taken and given back among pieces of
// megabytes, leave free space in which no large texture fits, and a heap is then made for one with
// hundreds of megabytes free (a drive as a Series S: 12 heaps made so with 600 to 870 MB free).
//
// The piece is the texture's private data, so it goes back to the allocator when the host destroys
// the texture, whoever held it last. It is held through a `Piece` of this file's, which counts what
// each heap of the pools holds: a heap goes back to the system only once it is empty, so the layer
// moves the textures out of the heaps that hold little (`larp_d3d12ma_sparse`,
// `larp_d3d12ma_relocate`, `crate::mips` `compact`), and those heaps empty. (LarpCity PR #5691,
// via VODKA v0.6.0 Wave 3.)
//
// No exception leaves this file: its functions are called from Rust, and an exception unwound
// across that boundary ends the process. The counts grow a map and a vector, which may throw
// `std::bad_alloc` when the process is short of memory; each place that can throw catches it,
// releases the counts' lock by hand (the build does not ask MSVC for `/EHsc`, so a guard object's
// destructor is not relied on during an unwind) and answers a failure or the empty answer.
#include "D3D12MemAlloc.h"
#include <algorithm>
#include <atomic>
#include <cctype>
#include <cstdlib>
#include <cstring>
#include <mutex>
#include <new>
#include <unordered_map>
#include <utility>
#include <vector>

// Whether `LARP_<name>` asks a switch off: `0`, `off`, `false` or `no` (any case, spaces around).
static bool switched_off(const char* name) {
    const char* v = std::getenv(name);
    if (!v) return false;
    while (*v && std::isspace(static_cast<unsigned char>(*v))) ++v;
    const char* end = v + std::strlen(v);
    while (end > v && std::isspace(static_cast<unsigned char>(*(end - 1)))) --end;
    const size_t len = static_cast<size_t>(end - v);
    if (len == 0 || len > 5) return false;
    char lower[6] = {};
    for (size_t i = 0; i < len; ++i) lower[i] = static_cast<char>(std::tolower(static_cast<unsigned char>(v[i])));
    return std::strcmp(lower, "0") == 0 || std::strcmp(lower, "off") == 0 || std::strcmp(lower, "false") == 0 ||
           std::strcmp(lower, "no") == 0;
}

// Best-fit placement in the pools' heaps (`STRATEGY_MIN_MEMORY`; `LARP_TEXHEAP_FIT=0` restores
// D3D12MA's default balanced choice): less free space stranded inside the heaps, no added locks.
// After MiniXS v2.1.1 `429399a` (LarpCeption@009337a).
static D3D12MA::ALLOCATION_FLAGS texheap_fit() {
    static const D3D12MA::ALLOCATION_FLAGS flags = switched_off("LARP_TEXHEAP_FIT")
                                                       ? D3D12MA::ALLOCATION_FLAG_NONE
                                                       : D3D12MA::ALLOCATION_FLAG_STRATEGY_MIN_MEMORY;
    return flags;
}

// D3D12 Tight Alignment (`D3D12_RESOURCE_FLAG_USE_TIGHT_ALIGNMENT`, Agility SDK 1.618+), the values
// of DirectX-Headers' d3d12.h (SDK 621), spelled here since the Windows SDK headers the build may
// use (616) lack them. After MiniXS v2.1.2 `f3e870a`.
static constexpr D3D12_RESOURCE_FLAGS LARP_TIGHT_ALIGNMENT_FLAG = static_cast<D3D12_RESOURCE_FLAGS>(0x400);
static constexpr D3D12_FEATURE LARP_FEATURE_TIGHT_ALIGNMENT = static_cast<D3D12_FEATURE>(54);

struct LarpTightAlignmentFeature {
    UINT32 SupportTier;
};

// Whether the runtime and driver place tightly aligned resources (tier 1 or above), unless
// `LARP_TIGHT_ALIGNMENT=0`. An older runtime or driver (or vkd3d-proton) does not know the feature
// and refuses the query: the textures are placed as before.
static bool probe_tight_alignment(ID3D12Device* device) {
    if (switched_off("LARP_TIGHT_ALIGNMENT")) return false;
    LarpTightAlignmentFeature feat = {};
    const HRESULT hr = device->CheckFeatureSupport(LARP_FEATURE_TIGHT_ALIGNMENT, &feat, sizeof(feat));
    return SUCCEEDED(hr) && feat.SupportTier >= 1;
}

// {5C2E8E1B-93F4-4B0C-A6D1-3E7F0B2A9C44}
static const GUID PIECE = { 0x5c2e8e1b, 0x93f4, 0x4b0c, { 0xa6, 0xd1, 0x3e, 0x7f, 0x0b, 0x2a, 0x9c, 0x44 } };

// The pool of the targets: its pieces are never moved (`larp_d3d12ma_sparse`, `relocate`).
static const int TARGET_POOL = 1;

struct Heaps {
    D3D12MA::Allocator* allocator;
    // [0] textures that are no targets, [1] targets, [2] small textures placed on < 64 KiB (no targets).
    D3D12MA::Pool* pools[3];
    UINT64 block;
    bool tight_alignment;
    // The bytes of pieces taken in each heap of the pools, by heap, and the pool it is of.
    // (LarpCity PR #5691.)
    std::mutex* lock;
    struct Held {
        UINT64 taken;
        int pool;
    };
    std::unordered_map<ID3D12Heap*, Held>* taken;
    // Under lock, including equal-size replacements and actual destruction
    // after GPU retirement. Rejected trial placements never become pieces.
    UINT64 revision[3] = {};
    UINT64 sparse_scan = 0;
};

static D3D12_HEAP_FLAGS holds(int target) {
    return target ? D3D12_HEAP_FLAG_ALLOW_ONLY_RT_DS_TEXTURES : D3D12_HEAP_FLAG_ALLOW_ONLY_NON_RT_DS_TEXTURES;
}

// A texture's piece, as its private data: the allocator's allocation, and for a piece of a pool's
// heap its count in `Heaps::taken`, given back with the piece. (LarpCity PR #5691.)
struct Piece final : IUnknown {
    std::atomic<ULONG> refs{1};
    Heaps* heaps;
    D3D12MA::Allocation* allocation;
    ID3D12Heap* heap;
    UINT64 size;
    // The pool it is of; -1: a heap of its own.
    int pool;

    Piece(Heaps* h, D3D12MA::Allocation* a, int p)
        : heaps(h), allocation(a), heap(a->GetHeap()), size(a->GetSize()), pool(p) {}

    HRESULT STDMETHODCALLTYPE QueryInterface(REFIID riid, void** out) override {
        if (IsEqualIID(riid, IID_IUnknown)) {
            *out = static_cast<IUnknown*>(this);
            AddRef();
            return S_OK;
        }
        *out = nullptr;
        return E_NOINTERFACE;
    }
    ULONG STDMETHODCALLTYPE AddRef() override { return ++refs; }
    ULONG STDMETHODCALLTYPE Release() override {
        const ULONG left = --refs;
        if (left == 0) {
            if (pool >= 0) {
                // (`find` and `erase` allocate nothing: no throw under the lock.)
                heaps->lock->lock();
                auto it = heaps->taken->find(heap);
                if (it != heaps->taken->end()) {
                    it->second.taken -= (std::min)(it->second.taken, size);
                    if (it->second.taken == 0) heaps->taken->erase(it);
                    ++heaps->revision[pool];
                }
                heaps->lock->unlock();
            }
            allocation->Release();
            delete this;
        }
        return left;
    }
};

// Counts `size` bytes taken in `heap` of `pool`; false where the count could not grow.
static bool count_taken(Heaps* heaps, ID3D12Heap* heap, UINT64 size, int pool) noexcept {
    bool ok = true;
    heaps->lock->lock();
    try {
        Heaps::Held& held = (*heaps->taken)[heap];
        held.taken += size;
        held.pool = pool;
        if (pool >= 0) ++heaps->revision[pool];
    } catch (...) {
        ok = false;
    }
    heaps->lock->unlock();
    return ok;
}

// The piece holding `allocation`, of `pool` (-1: a heap of its own, not counted); none where it
// could not be made or counted, and the allocation is then given back, as nothing holds it.
static Piece* piece_for(Heaps* heaps, D3D12MA::Allocation* allocation, int pool) noexcept {
    Piece* piece = new (std::nothrow) Piece(heaps, allocation, pool);
    if (!piece) {
        allocation->Release();
        return nullptr;
    }
    if (pool >= 0 && !count_taken(heaps, piece->heap, piece->size, pool)) {
        // Not counted: released uncounted, so nothing is taken off a count it never had.
        piece->pool = -1;
        piece->Release();
        return nullptr;
    }
    return piece;
}

// The piece `texture` holds, with a reference; none for a texture not placed here.
static Piece* piece_of(ID3D12Resource* texture) {
    IUnknown* held = nullptr;
    UINT size = sizeof(held);
    if (FAILED(texture->GetPrivateData(PIECE, &size, &held)) || size != sizeof(held) || !held) return nullptr;
    return static_cast<Piece*>(held);
}

// The allocator and its pools of heaps of `block` bytes.
extern "C" HRESULT larp_d3d12ma_create(ID3D12Device* device, IDXGIAdapter* adapter, UINT64 block, Heaps** heaps) {
    *heaps = nullptr;
    D3D12MA::ALLOCATOR_DESC desc = {};
    desc.pDevice = device;
    desc.pAdapter = adapter;
    // A heap is not zeroed at its making: a piece holds what the texture before it held anyway.
    desc.Flags = D3D12MA::ALLOCATOR_FLAG_DEFAULT_POOLS_NOT_ZEROED;
    Heaps made = {};
    made.block = block;
    made.tight_alignment = probe_tight_alignment(device);
    // (MSVC's map allocates in its constructor: caught, as everything here.)
    try {
        made.lock = new std::mutex();
        made.taken = new std::unordered_map<ID3D12Heap*, Heaps::Held>();
    } catch (...) {
    }
    if (!made.lock || !made.taken) {
        delete made.lock;
        delete made.taken;
        return E_OUTOFMEMORY;
    }
    HRESULT hr = D3D12MA::CreateAllocator(&desc, &made.allocator);
    for (int i = 0; SUCCEEDED(hr) && i < 3; ++i) {
        D3D12MA::POOL_DESC pool = {};
        pool.HeapProperties.Type = D3D12_HEAP_TYPE_DEFAULT;
        pool.HeapFlags = holds(i == 1) | D3D12MA_RECOMMENDED_HEAP_FLAGS;
        pool.BlockSize = block;
        hr = made.allocator->CreatePool(&pool, &made.pools[i]);
    }
    Heaps* kept = SUCCEEDED(hr) ? new (std::nothrow) Heaps(made) : nullptr;
    if (SUCCEEDED(hr) && !kept) hr = E_OUTOFMEMORY;
    if (FAILED(hr)) {
        for (D3D12MA::Pool* pool : made.pools)
            if (pool) pool->Release();
        if (made.allocator) made.allocator->Release();
        delete made.lock;
        delete made.taken;
        return hr;
    }
    *heaps = kept;
    return S_OK;
}

// The most a texture takes at the default alignment for the small alignment to be asked for it.
// The host allows 4 KiB for a texture whose most detailed level is 64 KiB at most, and such a
// texture with all its levels takes under 128 KiB; the device says whether one asked is allowed.
static const UINT64 SMALL_MOST = 128 << 10;

// DirectX-Headers exposes the COM return buffer explicitly on Windows GNU.
static D3D12_RESOURCE_ALLOCATION_INFO allocation_info(ID3D12Device* device, const D3D12_RESOURCE_DESC* desc) {
#if defined(_MSC_VER) || !defined(_WIN32)
    return device->GetResourceAllocationInfo(0, 1, desc);
#else
    D3D12_RESOURCE_ALLOCATION_INFO info;
    return *device->GetResourceAllocationInfo(&info, 0, 1, desc);
#endif
}

// What `desc` takes placed on 4 KiB, where that is allowed and is less than `whole` (what it takes
// at the default alignment): `desc` then names that alignment, as the placed texture's description
// must. Not for a target (the host allows those only the default) nor a texture of several samples.
// A host that cannot place on 4 KiB answers with the default alignment, with a size made larger so
// that it can align the texture itself (vkd3d-proton, where the driver wants more), or with no
// size: each leaves `desc` as it was.
static bool on_4k(ID3D12Device* device, D3D12_RESOURCE_DESC* desc, D3D12_RESOURCE_ALLOCATION_INFO* whole) {
    if (whole->SizeInBytes > SMALL_MOST || desc->Alignment != 0 || desc->SampleDesc.Count != 1 ||
        desc->Layout != D3D12_TEXTURE_LAYOUT_UNKNOWN || desc->Dimension == D3D12_RESOURCE_DIMENSION_BUFFER ||
        (desc->Flags & (D3D12_RESOURCE_FLAG_ALLOW_RENDER_TARGET | D3D12_RESOURCE_FLAG_ALLOW_DEPTH_STENCIL)))
        return false;
    desc->Alignment = D3D12_SMALL_RESOURCE_PLACEMENT_ALIGNMENT;
    const D3D12_RESOURCE_ALLOCATION_INFO on = allocation_info(device, desc);
    if (on.SizeInBytes != UINT64_MAX && on.Alignment == D3D12_SMALL_RESOURCE_PLACEMENT_ALIGNMENT &&
        on.SizeInBytes < whole->SizeInBytes) {
        *whole = on;
        return true;
    }
    desc->Alignment = 0;
    return false;
}

// What `asked` takes tightly aligned, where the device places it so for less than `*best` and the
// piece fits a heap of the pools': `desc` then has the flag (and no alignment of its own, as older
// tight-alignment runtimes want), as the placed texture's description must, and `best` the device's
// answer. Not for a target, a texture of several samples, a cross-adapter one or a 64 KiB swizzled
// layout (D3D12MA's own rules for the flag), nor one that names its alignment. Else both are left.
static bool on_tight(ID3D12Device* device, const D3D12_RESOURCE_DESC* asked, UINT64 block, D3D12_RESOURCE_DESC* desc,
                     D3D12_RESOURCE_ALLOCATION_INFO* best) {
    if (asked->Alignment != 0 || asked->SampleDesc.Count != 1 || asked->Dimension == D3D12_RESOURCE_DIMENSION_BUFFER ||
        (asked->Flags & (D3D12_RESOURCE_FLAG_ALLOW_RENDER_TARGET | D3D12_RESOURCE_FLAG_ALLOW_DEPTH_STENCIL |
                         D3D12_RESOURCE_FLAG_ALLOW_CROSS_ADAPTER)) != 0 ||
        asked->Layout == D3D12_TEXTURE_LAYOUT_64KB_UNDEFINED_SWIZZLE ||
        asked->Layout == D3D12_TEXTURE_LAYOUT_64KB_STANDARD_SWIZZLE)
        return false;
    D3D12_RESOURCE_DESC cand = *asked;
    cand.Flags = static_cast<D3D12_RESOURCE_FLAGS>(cand.Flags | LARP_TIGHT_ALIGNMENT_FLAG);
    const D3D12_RESOURCE_ALLOCATION_INFO tight = allocation_info(device, &cand);
    if (tight.SizeInBytes != UINT64_MAX && tight.SizeInBytes > 0 && tight.SizeInBytes <= block &&
        tight.Alignment > 0 && (tight.Alignment & (tight.Alignment - 1)) == 0 && tight.SizeInBytes < best->SizeInBytes) {
        *desc = cand;
        *best = tight;
        return true;
    }
    return false;
}

// A texture of `desc` in `state` placed at `piece`, which it holds from then on; the piece is given
// back where it cannot be made. (LarpCity PR #5691.)
static HRESULT made_at(ID3D12Device* device, Piece* piece, const D3D12_RESOURCE_DESC* desc, D3D12_RESOURCE_STATES state,
                       ID3D12Resource** texture) {
    *texture = nullptr;
    HRESULT hr = device->CreatePlacedResource(piece->heap, piece->allocation->GetOffset(), desc, state, nullptr,
                                              IID_PPV_ARGS(texture));
    if (SUCCEEDED(hr)) hr = (*texture)->SetPrivateDataInterface(PIECE, piece);
    // The texture holds the piece now; where it does not, this gives the piece back.
    piece->Release();
    if (FAILED(hr) && *texture) {
        (*texture)->Release();
        *texture = nullptr;
    }
    return hr;
}

// A texture of `desc` in `state`, placed in a piece of `info`'s size and alignment (what the device
// answered for `desc`) of a heap, of the pool of the textures on 4 KiB with `on_small`; `how` as
// `larp_d3d12ma_texture`'s, without the 4.
static HRESULT place(Heaps* heaps, ID3D12Device* device, const D3D12_RESOURCE_DESC* desc,
                     const D3D12_RESOURCE_ALLOCATION_INFO* info, bool on_small, D3D12_RESOURCE_STATES state, BOOL grow,
                     ID3D12Resource** texture, UINT32* how) {
    *texture = nullptr;
    *how = 0;
    const int target = (desc->Flags & (D3D12_RESOURCE_FLAG_ALLOW_RENDER_TARGET | D3D12_RESOURCE_FLAG_ALLOW_DEPTH_STENCIL)) != 0;
    D3D12MA::Allocation* allocation = nullptr;
    HRESULT hr;
    int pool = -1;
    if (info->SizeInBytes > heaps->block) {
        D3D12MA::ALLOCATION_DESC own = {};
        own.HeapType = D3D12_HEAP_TYPE_DEFAULT;
        own.ExtraHeapFlags = holds(target);
        own.Flags = D3D12MA::ALLOCATION_FLAG_COMMITTED;
        hr = heaps->allocator->AllocateMemory(&own, info, &allocation);
        *how = 2;
    } else {
        pool = on_small ? 2 : target;
        D3D12MA::ALLOCATION_DESC in = {};
        in.CustomPool = heaps->pools[pool];
        const D3D12MA::ALLOCATION_FLAGS fit = texheap_fit();
        in.Flags = static_cast<D3D12MA::ALLOCATION_FLAGS>(
            fit | (grow ? D3D12MA::ALLOCATION_FLAG_NONE : D3D12MA::ALLOCATION_FLAG_NEVER_ALLOCATE));
        hr = heaps->allocator->AllocateMemory(&in, info, &allocation);
        if (FAILED(hr) && !grow) {
            in.Flags = fit;
            hr = heaps->allocator->AllocateMemory(&in, info, &allocation);
            *how = 1;
        }
    }
    if (FAILED(hr)) return hr;
    Piece* piece = piece_for(heaps, allocation, pool);
    if (!piece) return E_OUTOFMEMORY;
    return made_at(device, piece, desc, state, texture);
}

// A texture of `asked` in `state`, placed in a piece of a heap; `bytes` is the piece's size. With
// `grow` its pool may make a heap for it; without, it is placed in the heaps there are, and only
// where none has room is a heap made all the same (`how` 1: the texture is needed). A texture
// larger than a heap gets a heap of its own (`how` 2). `how` has 4 added for a texture placed on
// 4 KiB, and `saved` is what that took less than the default alignment would have. A texture the
// device said it places on 4 KiB and then does not is placed at the default alignment.
extern "C" HRESULT larp_d3d12ma_texture(Heaps* heaps, ID3D12Device* device, const D3D12_RESOURCE_DESC* asked,
                                           D3D12_RESOURCE_STATES state, BOOL grow, ID3D12Resource** texture,
                                           UINT64* bytes, UINT32* how, UINT64* saved) {
    *texture = nullptr;
    *how = 0;
    *saved = 0;
    D3D12_RESOURCE_DESC desc = *asked;
    const D3D12_RESOURCE_ALLOCATION_INFO whole = allocation_info(device, &desc);
    if (whole.SizeInBytes == UINT64_MAX) return E_INVALIDARG;
    D3D12_RESOURCE_ALLOCATION_INFO info = whole;
    bool smaller = on_4k(device, &desc, &info);
    if (heaps->tight_alignment && on_tight(device, asked, heaps->block, &desc, &info)) smaller = true;
    if (smaller) {
        // (the small pool for pieces under the default alignment and of a megabyte at most, so their
        // coming and going leaves the large textures' heaps whole)
        const bool use_small_pool = info.Alignment < 65536 && info.SizeInBytes <= (1ULL << 20);
        *bytes = info.SizeInBytes;
        if (SUCCEEDED(place(heaps, device, &desc, &info, use_small_pool, state, grow, texture, how))) {
            *how += 4;
            *saved = whole.SizeInBytes - info.SizeInBytes;
            return S_OK;
        }
        desc = *asked;
    }
    *bytes = whole.SizeInBytes;
    return place(heaps, device, &desc, &whole, false, state, grow, texture, how);
}

// Whether D3D12 Tight Alignment is in use on `heaps` (supported by the runtime and driver, and not
// switched off with `LARP_TIGHT_ALIGNMENT=0`).
extern "C" BOOL larp_d3d12ma_tight_alignment(Heaps* heaps) {
    return (heaps && heaps->tight_alignment) ? 1 : 0;
}

// The bytes of the allocator's heaps of the card's own memory, and those of them in pieces taken (the
// allocator's own counts; no pass over its heaps).
extern "C" void larp_d3d12ma_bytes(Heaps* heaps, UINT64* all, UINT64* taken) {
    D3D12MA::Budget own = {};
    heaps->allocator->GetBudget(&own, nullptr);
    *all = own.Stats.BlockBytes;
    *taken = own.Stats.AllocationBytes;
}

// The pools' heaps: their count and bytes (a pass over them, for a line said now and then). What
// `larp_d3d12ma_bytes` counts beyond these bytes is in heaps of one texture.
extern "C" void larp_d3d12ma_blocks(Heaps* heaps, UINT64* count, UINT64* bytes) {
    *count = 0;
    *bytes = 0;
    for (D3D12MA::Pool* pool : heaps->pools) {
        D3D12MA::Statistics s = {};
        pool->GetStatistics(&s);
        *count += s.BlockCount;
        *bytes += s.BlockBytes;
    }
}

// Where `texture`'s piece lies: its heap (as a number; 0 for a texture with a heap of its own or not
// placed here), the bytes taken in that heap, and the heap's size. (LarpCity PR #5691.)
extern "C" void larp_d3d12ma_where(Heaps* heaps, ID3D12Resource* texture, UINT64* heap, UINT64* taken, UINT64* size) {
    *heap = 0;
    *taken = 0;
    *size = 0;
    Piece* piece = piece_of(texture);
    if (!piece) return;
    if (piece->pool >= 0) {
        // (`find` allocates nothing: no throw under the lock.)
        heaps->lock->lock();
        auto it = heaps->taken->find(piece->heap);
        *heap = reinterpret_cast<UINT64>(piece->heap);
        *taken = it == heaps->taken->end() ? 0 : it->second.taken;
        *size = heaps->block;
        heaps->lock->unlock();
    }
    piece->Release();
}

// Supplemental results for the synchronous texheap calls. Keep their ABI
// intact. Each caller (submission or worker) copies its own snapshot before
// another scan. No resource or allocator pointers escape in the snapshot.
struct SparseStats {
    UINT64 pooled = 0, taken = 0, page = 0;
    UINT64 revisions[64] = {}; // one per returned heap, up to mips::COMPACT_HEAPS
};
static thread_local SparseStats last_sparse;
extern "C" BOOL larp_d3d12ma_sparse_stats(UINT64* pooled, UINT64* taken, UINT64* page, UINT64* revisions, UINT64 count) noexcept {
    if (count > 64) return FALSE;
    *pooled = last_sparse.pooled;
    *taken = last_sparse.taken;
    *page = last_sparse.page;
    std::copy_n(last_sparse.revisions, count, revisions);
    return TRUE;
}

struct PoolSpace {
    UINT64 pooled, taken, elsewhere, revision;
    bool sparse;
    constexpr bool movable() const { return sparse && elsewhere != 0; }
};
static_assert(!PoolSpace{100, 20, 0, 0, true}.movable());
static_assert(!PoolSpace{100, 80, 20, 0, false}.movable());
static_assert(PoolSpace{200, 100, 20, 0, true}.movable());

// The last page can be short. Keep it separate so a permanently blocked
// prefix cannot consume the refusal budget again before the tail is tried.
extern "C" UINT64 larp_d3d12ma_sparse_page(UINT64 scan, UINT64 count, UINT64 cap) noexcept {
    if (!cap || count <= cap) return 0;
    return scan % (1 + (count - 1) / cap);
}

// JamesCicada #1675 and hodenbaer #1580. Only a pool with both a sparse
// source and space in a fuller heap can contribute to the fragmentation
// gate. Empty retained heaps are absent from taken and cannot absorb moves.
extern "C" void larp_d3d12ma_sparse(Heaps* heaps, UINT64 most, UINT64* sparse, UINT64 cap, UINT64* count, UINT64* free) {
    *count = 0;
    *free = 0;
    last_sparse = {};
    struct Candidate {
        UINT64 taken, heap;
        int pool;
    };
    std::vector<Candidate>* found = new (std::nothrow) std::vector<Candidate>();
    if (!found) return;
    const UINT64 size = heaps->block;
    bool ok = true;
    SparseStats stats = {};
    UINT64 elsewhere_total = 0;
    heaps->lock->lock();
    try {
        PoolSpace pools[3] = {};
        for (const auto& entry : *heaps->taken) {
            if (entry.second.pool == TARGET_POOL) continue;
            if (entry.second.pool < 0 || entry.second.pool >= 3) continue;
            const UINT64 taken = entry.second.taken;
            auto& pool = pools[entry.second.pool];
            pool.pooled += size;
            pool.taken += taken;
            pool.revision = heaps->revision[entry.second.pool];
            if (taken * 1000 <= size * most) {
                found->push_back({taken, reinterpret_cast<UINT64>(entry.first), entry.second.pool});
                pool.sparse = true;
            } else {
                pool.elsewhere += size - (std::min)(taken, size);
            }
        }
        std::sort(found->begin(), found->end(), [](const Candidate& a, const Candidate& b) {
            return a.taken < b.taken || (a.taken == b.taken && a.heap < b.heap);
        });
        for (const auto& pool : pools) {
            if (!pool.movable()) continue;
            elsewhere_total += pool.elsewhere;
            stats.pooled += pool.pooled;
            stats.taken += pool.taken;
        }
        // Page only eligible sources. Preserve the diagnostic list when
        // no pool has room (Rust requires nonzero free space to proceed).
        if (elsewhere_total) {
            found->erase(std::remove_if(found->begin(), found->end(), [&](const Candidate& c) {
                return !pools[c.pool].movable();
            }), found->end());
        }
        UINT64 page = 0;
        if (cap && found->size() > cap) {
            const UINT64 scan = heaps->sparse_scan++;
            page = larp_d3d12ma_sparse_page(scan, found->size(), cap);
        }
        stats.page = page;
        for (UINT64 i = page * cap; i < found->size() && *count < cap; ++i) {
            const auto& c = (*found)[i];
            if (*count < 64) stats.revisions[*count] = pools[c.pool].revision;
            sparse[(*count)++] = c.heap;
        }
        *free = elsewhere_total;
    } catch (...) {
        ok = false;
    }
    heaps->lock->unlock();
    if (ok) {
        last_sparse = stats;
    } else {
        *count = 0;
        *free = 0;
        last_sparse = {};
    }
    delete found;
}

// Only the two expected allocator outcomes are safe to remember.
// Everything else (including driver OOM during resource creation) retries.
enum class Refusal : UINT32 { Other = 0, NoFit = 1, Rejected = 2 };
static thread_local Refusal last_refusal;
extern "C" UINT32 larp_d3d12ma_last_refusal() noexcept {
    return static_cast<UINT32>(last_refusal);
}

static constexpr bool fuller(UINT64 there, UINT64 here) { return here != 0 && there > here; }
static_assert(!fuller(10, 10) && !fuller(0, 10) && fuller(11, 10));

// A texture like `old` (its description and pool) in `state`, placed in the free space of a heap
// there is that holds at least as much as `old`'s heap: no heap is made for it. `old` is left as it
// is; the caller copies it into the new texture and lets it go. Fails (E_FAIL) where there is no
// such place, or `old` was not placed in a pool's heap. `bytes` is the new piece's size.
// (LarpCity PR #5691.)
extern "C" HRESULT larp_d3d12ma_relocate(Heaps* heaps, ID3D12Device* device, ID3D12Resource* old,
                                         D3D12_RESOURCE_STATES state, ID3D12Resource** texture, UINT64* bytes) {
    *texture = nullptr;
    *bytes = 0;
    last_refusal = Refusal::Other;
    Piece* from = piece_of(old);
    if (!from) return E_FAIL;
    const int pool = from->pool;
    ID3D12Heap* const old_heap = from->heap;
    from->Release();
    if (pool < 0 || pool == TARGET_POOL) return E_FAIL;
#if defined(_MSC_VER) || !defined(_WIN32)
    const D3D12_RESOURCE_DESC desc = old->GetDesc();
#else
    D3D12_RESOURCE_DESC desc;
    old->GetDesc(&desc);
#endif
    const D3D12_RESOURCE_ALLOCATION_INFO info = allocation_info(device, &desc);
    if (info.SizeInBytes == UINT64_MAX || info.SizeInBytes == 0) return E_FAIL;
    D3D12MA::ALLOCATION_DESC in = {};
    in.CustomPool = heaps->pools[pool];
    in.Flags = static_cast<D3D12MA::ALLOCATION_FLAGS>(texheap_fit() | D3D12MA::ALLOCATION_FLAG_NEVER_ALLOCATE);
    D3D12MA::Allocation* allocation = nullptr;
    HRESULT hr = heaps->allocator->AllocateMemory(&in, &info, &allocation);
    if (FAILED(hr)) {
        if (hr == E_OUTOFMEMORY) last_refusal = Refusal::NoFit; // NEVER_ALLOCATE
        return hr;
    }
    // Only into another heap that holds at least as much as the one it leaves, or the move frees
    // nothing. (`find` allocates nothing: no throw under the lock.)
    bool denser = false;
    if (allocation->GetHeap() != old_heap) {
        heaps->lock->lock();
        auto at = heaps->taken->find(allocation->GetHeap());
        auto was = heaps->taken->find(old_heap);
        const UINT64 there = at == heaps->taken->end() ? 0 : at->second.taken;
        const UINT64 here = was == heaps->taken->end() ? 0 : was->second.taken;
        heaps->lock->unlock();
        denser = fuller(there, here);
    }
    if (!denser) {
        last_refusal = Refusal::Rejected;
        allocation->Release();
        return E_FAIL;
    }
    const UINT64 size = allocation->GetSize();
    Piece* piece = piece_for(heaps, allocation, pool);
    if (!piece) return E_OUTOFMEMORY;
    hr = made_at(device, piece, &desc, state, texture);
    if (SUCCEEDED(hr)) *bytes = size;
    return hr;
}
