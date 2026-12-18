//! Host copies of memory the GPU owns outside the title's alias pool
//! (`crate::shadow`'s owned copies), placed in heaps shared by many.
//!
//! Each such copy was a committed buffer of its own. Making one is a call
//! into the kernel, 1 to 3 ms on an RTX 5060, on the title's render thread
//! that binds the view asking for it. A frame reset made about 210 of them
//! in one frame (190 to 370 ms of the reset's stall), and the world's entry
//! 2,320 (640 ms). Placing a buffer in a heap made already takes
//! microseconds.
//!
//! Local copies use separate heaps for GPU-owned and uploaded buffers.
//! A resource's private COM tag retires its range on final release. After
//! outstanding submissions finish, reuse starts with a GPU clear before any
//! reads or uploads. Shared buffers and the opt-out bump path only place into
//! fresh ranges. Larger copies and failed placements fall back to committed
//! buffers. Growth stays within twice the live bytes plus [`SLACK`] ([`may_grow`]).

use std::collections::BTreeMap;
use std::ffi::c_void;
use std::sync::atomic::{
    AtomicBool, AtomicU32, AtomicU64,
    Ordering::{AcqRel, Acquire, Relaxed, Release},
};
use std::sync::{Arc, Mutex, OnceLock};

use windows::Win32::Graphics::Direct3D12::{
    D3D12_HEAP_DESC, D3D12_HEAP_FLAG_ALLOW_ONLY_BUFFERS, D3D12_HEAP_PROPERTIES,
    D3D12_HEAP_TYPE_DEFAULT, ID3D12Heap, ID3D12Resource,
};
use windows::core::{GUID, HRESULT, IUnknown, IUnknown_Vtbl, Interface};

/// Default heap size (`16 MiB`) and tight-4K heap size (`4 MiB`) on `< 9 GiB`
/// GPUs above 1440p (`> 4 MP`) for finer reclamation granularity and lower
/// dead-hole retention.
const HEAP: u64 = 16 << 20;
const HEAP_TIGHT_4K: u64 = 4 << 20;
/// The largest copy placed: fits 4+ times in a tight heap and 16+ times in a default heap.
const LARGEST: u64 = 1 << 20;
/// A buffer's placement alignment.
const ALIGN: u64 = 1 << 16;
/// What the heaps kept may hold past the growth multiple of copies alive.
const SLACK: u64 = 64 << 20;
const SLACK_TIGHT_4K: u64 = 16 << 20;
const TIGHT_BUDGET_UNDER: u64 = 9 << 30;
const TIGHT_HIGH_RES_PIXELS: u64 = 4_000_000;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct SlabConfig {
    heap: u64,
    slack: u64,
    mul_num: u64,
    mul_den: u64,
}

const DEFAULT_CFG: SlabConfig = SlabConfig {
    heap: HEAP,
    slack: SLACK,
    mul_num: 2,
    mul_den: 1,
};

const TIGHT_4K_CFG: SlabConfig = SlabConfig {
    heap: HEAP_TIGHT_4K,
    slack: SLACK_TIGHT_4K,
    mul_num: 4,
    mul_den: 3,
};

fn choose_slab_config(budget: u64, output_pixels: u64) -> SlabConfig {
    if budget > 0 && budget < TIGHT_BUDGET_UNDER && output_pixels > TIGHT_HIGH_RES_PIXELS {
        TIGHT_4K_CFG
    } else {
        DEFAULT_CFG
    }
}

/// The configuration for the card's budget now and the output chosen at
/// start (`larp_core::NATIVE_OUTPUT`; none set: not 4K). After MiniXS v2.1.1
/// `429399a`: an 8 GB card at 4K packs these copies 96.6% dense.
fn current_slab_config() -> SlabConfig {
    let budget = crate::cardmem::figures().map_or(0, |f| f.budget);
    let pixels = larp_core::NATIVE_OUTPUT.get().map_or(0, |&(w, h)| u64::from(w) * u64::from(h));
    choose_slab_config(budget, pixels)
}

/// The bytes of copies placed and alive, of heaps reserved for creation,
/// and of the heaps that hold them (with the one placed in now).
#[derive(Default)]
struct Counts {
    live: AtomicU64,
    kept: AtomicU64,
    reserved: AtomicU64,
}

static COUNTS: Counts = Counts {
    live: AtomicU64::new(0),
    kept: AtomicU64::new(0),
    reserved: AtomicU64::new(0),
};

// The two heap types have different budgets and mapping requirements.
// Do not let system memory occupancy prevent a VRAM allocation or vice
// versa. Neither of these bump allocators reuses ranges.
static SHARED_COUNTS: Counts = Counts {
    live: AtomicU64::new(0),
    kept: AtomicU64::new(0),
    reserved: AtomicU64::new(0),
};

/// A heap's share of `Counts::kept` (and `Counts::reserved`), given back when
/// the last copy in it and the heap's turn as the one placed in are over.
struct Book {
    counts: &'static Counts,
    capacity: u64,
    published: bool,
}

impl Drop for Book {
    fn drop(&mut self) {
        self.counts.reserved.fetch_sub(self.capacity, Relaxed);
        if self.published {
            self.counts.kept.fetch_sub(self.capacity, Relaxed);
        }
    }
}

/// Only bump placements are charged to the shadow. Reusable slots are
/// charged to the resource via [`SlotTag`], including any later descriptor
/// and list pins.
pub(crate) struct Placed {
    book: Option<Arc<Book>>,
    bytes: u64,
}

impl Drop for Placed {
    fn drop(&mut self) {
        if let Some(book) = &self.book {
            book.counts.live.fetch_sub(self.bytes, Relaxed);
        }
    }
}

/// Where in a heap whose next free offset is `next` a buffer of `size`
/// bytes goes (the offset, and the next free one after it); `None` if it
/// does not fit.
fn fit(next: u64, size: u64, heap: u64) -> Option<(u64, u64)> {
    let at = next.checked_next_multiple_of(ALIGN)?;
    let end = at.checked_add(size.checked_next_multiple_of(ALIGN)?)?;
    (end <= heap).then_some((at, end))
}

/// Whether one more heap may be made for a copy of `size` bytes, with
/// `live` bytes of copies alive and `kept` bytes of heaps kept.
fn may_grow(live: u64, kept: u64, size: u64, cfg: SlabConfig) -> bool {
    let scaled = live.saturating_add(size).saturating_mul(cfg.mul_num) / cfg.mul_den;
    kept.saturating_add(cfg.heap) <= scaled.saturating_add(cfg.slack)
}

fn may_grow_reuse(live: u64, reserved: u64, size: u64, capacity: u64) -> bool {
    reserved.saturating_add(capacity) <= live.saturating_add(size).saturating_mul(2).saturating_add(SLACK)
}

/// The heap placed in now, and its next free offset.
struct Now<H> {
    heap: H,
    size: u64,
    next: u64,
    last_used: u64,
    book: Arc<Book>,
}

/// The heaps copies are placed in, of `H` (a host heap; a stand-in in the
/// tests).
struct Slabs<H> {
    counts: &'static Counts,
    now: Option<Now<H>>,
}

impl<H: Clone> Slabs<H> {
    /// A heap and an offset in it, never placed before, for a buffer of
    /// `size` bytes, made by `make` if the last does not hold it; `None`
    /// for a copy to commit on its own.
    fn place_with(
        &mut self,
        size: u64,
        cfg: SlabConfig,
        make: impl FnOnce(u64) -> Option<H>,
    ) -> Placing<H> {
        let mut out = Placing { placed: None, gone: None };
        out.placed = self.place_into(size, cfg, make, &mut out.gone);
        out
    }

    /// [`Self::place_with`]: the heap placed in before, where a new one
    /// takes its turn (or none can be made), goes into `gone`.
    fn place_into(
        &mut self,
        size: u64,
        cfg: SlabConfig,
        make: impl FnOnce(u64) -> Option<H>,
        gone: &mut Option<H>,
    ) -> Option<(H, u64, Placed)> {
        if size == 0 || size > LARGEST {
            return None;
        }
        let bytes = size.next_multiple_of(ALIGN);
        let counts = self.counts;
        if let Some(n) = self.now.as_mut()
            && let Some((at, end)) = fit(n.next, bytes, n.size)
        {
            n.next = end;
            n.last_used = crate::host::moment();
            counts.live.fetch_add(bytes, Relaxed);
            let placed = Placed {
                book: Some(n.book.clone()),
                bytes,
            };
            return Some((n.heap.clone(), at, placed));
        }
        // The last heap is let go (the copies in it hold it), released by
        // the caller once the placement lock is let go: a heap's last
        // release can take a while, and every placement waits on the lock.
        *gone = self.now.take().map(|n| n.heap);
        if !may_grow(counts.live.load(Relaxed), counts.kept.load(Relaxed), bytes, cfg) {
            return None;
        }
        // (Fit before making: a heap made for a copy it cannot hold would
        // count as kept with nothing in it.)
        let (at, end) = fit(0, bytes, cfg.heap)?;
        let heap = make(cfg.heap)?;
        counts.reserved.fetch_add(cfg.heap, Relaxed);
        counts.kept.fetch_add(cfg.heap, Relaxed);
        let book = Arc::new(Book {
            counts,
            capacity: cfg.heap,
            published: true,
        });
        counts.live.fetch_add(bytes, Relaxed);
        let placed = Placed {
            book: Some(book.clone()),
            bytes,
        };
        self.now = Some(Now {
            heap: heap.clone(),
            size: cfg.heap,
            next: end,
            last_used: crate::host::moment(),
            book,
        });
        Some((heap, at, placed))
    }

    #[cfg(test)]
    fn place(&mut self, size: u64, make: impl FnOnce() -> Option<H>) -> Option<(H, u64, Placed)> {
        self.place_with(size, DEFAULT_CFG, |_| make()).placed
    }
}

/// What [`Slabs::place_with`] gives: the placement, if any, and the heap
/// that stopped being placed in, if one did, to let go of outside the lock.
struct Placing<H> {
    placed: Option<(H, u64, Placed)>,
    gone: Option<H>,
}

/// [`Slabs::place_with`] under `slabs`' lock, the heap let go of after it.
/// Adapted from VODKA v0.7.2 (`skuza-oss/vodka` 60e4ffd).
fn place_owned<H: Clone>(
    slabs: &Mutex<Slabs<H>>,
    size: u64,
    cfg: SlabConfig,
    make: impl FnOnce(u64) -> Option<H>,
) -> Option<(H, u64, Placed)> {
    let out = slabs.lock().unwrap_or_else(|e| e.into_inner()).place_with(size, cfg, make);
    drop(out.gone);
    out.placed
}

static SLABS: Mutex<Slabs<ID3D12Heap>> = Mutex::new(Slabs {
    counts: &COUNTS,
    now: None,
});

#[allow(dead_code)]
static SHARED: Mutex<Slabs<ID3D12Heap>> = Mutex::new(Slabs {
    counts: &SHARED_COUNTS,
    now: None,
});

// ---------------------------------------------------------------------------
// Producer-segregated, fence-retired reusable slabs with first-use GPU clear
// (ported from VODKA v0.7.7 `f6426ea` & `41441a0`).
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, PartialEq, Eq)]
#[allow(dead_code)]
enum PoolKind {
    Owned,
    Uploaded,
}

struct ReuseHeap<H> {
    id: u64,
    heap: H,
    size: u64,
    zeroed_hwm: u64,
    free: BTreeMap<u64, u64>,
    live_bytes: u64,
    free_bytes: u64,
    empty_since: Option<u64>,
    _book: Book,
}

#[allow(dead_code)]
impl<H> ReuseHeap<H> {
    fn candidate(&self, bytes: u64, can_zero: bool) -> Option<u64> {
        if self.size - self.zeroed_hwm >= bytes {
            return Some(self.zeroed_hwm);
        }
        if !can_zero {
            return None;
        }
        self.free.iter().find_map(|(&at, &len)| (len >= bytes).then_some(at))
    }

    fn take(&mut self, offset: u64, bytes: u64) -> bool {
        let needs_zero = offset < self.zeroed_hwm;
        if needs_zero {
            let len = self.free.remove(&offset).unwrap();
            if len > bytes {
                self.free.insert(offset + bytes, len - bytes);
            }
        } else {
            self.zeroed_hwm += bytes;
        }
        self.empty_since = None;
        self.live_bytes += bytes;
        self.free_bytes -= bytes;
        needs_zero
    }

    fn give(&mut self, mut offset: u64, bytes: u64) {
        let mut len = bytes;
        if let Some((&at, &prev)) = self.free.range(..offset).next_back()
            && at + prev == offset
        {
            self.free.remove(&at);
            offset = at;
            len += prev;
        }
        if let Some(next) = self.free.remove(&(offset + len)) {
            len += next;
        }
        self.free.insert(offset, len);
        self.live_bytes -= bytes;
        self.free_bytes += bytes;
        if self.live_bytes == 0 {
            self.empty_since = Some(crate::host::moment());
        }
    }
}

#[allow(dead_code)]
struct ReuseSlabs<H> {
    pools: Mutex<[Vec<ReuseHeap<H>>; 2]>,
    counts: &'static Counts,
    over_budget: fn() -> bool,
}

#[allow(dead_code)]
static REUSE_SLABS: ReuseSlabs<ID3D12Heap> = ReuseSlabs::new(&COUNTS, tight_over_budget);

fn over_budget() -> bool {
    crate::cardmem::figures().is_some_and(|f| f.over_budget())
}

fn tight_over_budget() -> bool {
    crate::cardmem::tight_budget() && over_budget()
}

#[allow(dead_code)]
fn reuse_capacity(tight: bool) -> u64 {
    if tight { 4 << 20 } else { 8 << 20 }
}

// Refusing a slab sends each buffer to a separate committed allocation,
// which can cost more memory than growing even on a tight budget.
#[allow(dead_code)]
fn growth_allowed(explicit: bool, cap: u64, may_grow: impl FnOnce(u64) -> bool) -> bool {
    !explicit || may_grow(cap)
}

impl<H> ReuseSlabs<H> {
    const fn new(counts: &'static Counts, over_budget: fn() -> bool) -> Self {
        Self {
            pools: Mutex::new([Vec::new(), Vec::new()]),
            counts,
            over_budget,
        }
    }

    #[allow(dead_code)]
    fn sweep(&self, idle: impl Fn(u64) -> bool) {
        let mut gone = Vec::new();
        let Ok(mut pools) = self.pools.try_lock() else {
            return;
        };
        for pool in pools.iter_mut() {
            gone.extend(pool.extract_if(.., |h| h.empty_since.is_some_and(&idle)));
        }
        drop(pools);
        drop(gone);
    }
}

impl<H: Clone> ReuseSlabs<H> {
    #[allow(dead_code)]
    fn allocate(
        &'static self,
        pool: PoolKind,
        size: u64,
        capacity: u64,
        can_zero: bool,
        allow: impl FnOnce(u64) -> bool,
        make: impl FnOnce(u64) -> Option<H>,
    ) -> Option<Slot<H>> {
        if size == 0 || size > LARGEST {
            return None;
        }
        let bytes = size.next_multiple_of(ALIGN);
        let counts = self.counts;
        let place = |heaps: &mut Vec<ReuseHeap<H>>| {
            // Minimum free space among fitting heaps, without sorting or
            // making a temporary vector on every allocation.
            let (h, offset) = heaps
                .iter_mut()
                .filter(|h| h.free_bytes >= bytes)
                .filter_map(|h| h.candidate(bytes, can_zero).map(|at| (h, at)))
                .min_by_key(|(h, _)| h.free_bytes)?;
            let needs_zero = h.take(offset, bytes);
            counts.live.fetch_add(bytes, Relaxed);
            Some(Slot {
                slabs: self,
                pool,
                heap: h.heap.clone(),
                heap_id: h.id,
                offset,
                bytes,
                needs_zero,
            })
        };
        let mut pools = self.pools.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(hit) = place(&mut pools[pool as usize]) {
            return Some(hit);
        }
        if !may_grow_reuse(counts.live.load(Relaxed), counts.reserved.load(Relaxed), bytes, capacity)
            || !allow(capacity)
        {
            return None;
        }
        counts.reserved.fetch_add(capacity, Relaxed);
        let mut book = Book {
            counts,
            capacity,
            published: false,
        };
        drop(pools);
        let heap = make(capacity)?;
        let mut pools = self.pools.lock().unwrap_or_else(|e| e.into_inner());
        let heaps = &mut pools[pool as usize];
        if let Some(hit) = place(heaps) {
            drop(pools);
            drop(heap);
            return Some(hit);
        }
        counts.kept.fetch_add(capacity, Relaxed);
        book.published = true;
        heaps.push(ReuseHeap {
            id: crate::host::fresh_id(),
            heap,
            size: capacity,
            zeroed_hwm: 0,
            free: BTreeMap::new(),
            live_bytes: 0,
            free_bytes: capacity,
            empty_since: None,
            _book: book,
        });
        place(heaps)
    }
}

/// Moved into the COM tag on success. Failed resource creation returns
/// the reservation synchronously. The heap reference outlives the return.
#[allow(dead_code)]
struct Slot<H: 'static> {
    slabs: &'static ReuseSlabs<H>,
    pool: PoolKind,
    heap: H,
    heap_id: u64,
    offset: u64,
    bytes: u64,
    needs_zero: bool,
}

impl<H> Drop for Slot<H> {
    fn drop(&mut self) {
        let mut pools = self.slabs.pools.lock().unwrap_or_else(|e| e.into_inner());
        let heaps = &mut pools[self.pool as usize];
        let Some(index) = heaps.iter().position(|h| h.id == self.heap_id) else {
            return;
        };
        heaps[index].give(self.offset, self.bytes);
        self.slabs.counts.live.fetch_sub(self.bytes, Relaxed);
        if heaps[index].live_bytes != 0 {
            return;
        }
        let other = heaps.iter().position(|h| h.id != self.heap_id && h.live_bytes == 0);
        let gone = other.is_some().then(|| heaps.swap_remove(index));
        drop(pools);
        drop(gone);
        if !(self.slabs.over_budget)() {
            return;
        }
        // Reclaim the last empty spare when tight and over budget, querying
        // cardmem outside the pool lock to preserve lock ordering.
        let mut pools = self.slabs.pools.lock().unwrap_or_else(|e| e.into_inner());
        let heaps = &mut pools[self.pool as usize];
        let spare = heaps.iter().position(|h| h.live_bytes == 0).map(|i| heaps.swap_remove(i));
        drop(pools);
        drop(spare);
    }
}

#[allow(dead_code)]
const SLOT_TAG_GUID: GUID = GUID::from_u128(0x5a91_6b22_1939_4f86_a8da_561b_e265_cd84);

#[repr(C)]
#[allow(dead_code)]
struct SlotTag<H: 'static> {
    methods: &'static IUnknown_Vtbl,
    refs: AtomicU32,
    slot: Slot<H>,
}

#[allow(dead_code)]
impl<H: Send + Sync> SlotTag<H> {
    const METHODS: IUnknown_Vtbl = IUnknown_Vtbl {
        QueryInterface: Self::query,
        AddRef: Self::add_ref,
        Release: Self::release,
    };

    fn unknown(slot: Slot<H>) -> IUnknown {
        let tag = Box::new(Self {
            methods: &Self::METHODS,
            refs: AtomicU32::new(1),
            slot,
        });
        // SAFETY: repr(C) with the IUnknown vtable first, one owned reference.
        unsafe { IUnknown::from_raw(Box::into_raw(tag).cast()) }
    }

    unsafe extern "system" fn query(this: *mut c_void, iid: *const GUID, out: *mut *mut c_void) -> HRESULT {
        use windows::Win32::Foundation::{E_NOINTERFACE, E_POINTER, S_OK};
        if out.is_null() {
            return E_POINTER;
        }
        // SAFETY: the caller supplies a live tag and interface pointers.
        unsafe {
            if !iid.is_null() && *iid == IUnknown::IID {
                Self::add_ref(this);
                *out = this;
                return S_OK;
            }
            *out = std::ptr::null_mut();
        }
        E_NOINTERFACE
    }

    unsafe extern "system" fn add_ref(this: *mut c_void) -> u32 {
        // SAFETY: a live tag of this vtable's type.
        unsafe { &*this.cast::<Self>() }.refs.fetch_add(1, Relaxed) + 1
    }

    unsafe extern "system" fn release(this: *mut c_void) -> u32 {
        // SAFETY: this call consumes one owned tag reference.
        let left = unsafe { &*this.cast::<Self>() }.refs.fetch_sub(1, AcqRel) - 1;
        if left == 0 {
            // SAFETY: last reference to the Box allocated by unknown.
            let tag = unsafe { Box::from_raw(this.cast::<Self>()) };
            // Slot owns both the range and the heap. A new copy-queue clear
            // must wait for every submission that could still use these bytes.
            crate::host::retire(tag.slot);
        }
        left
    }
}

#[allow(dead_code)]
static ZERO_SOURCE: OnceLock<Option<ID3D12Resource>> = OnceLock::new();
#[allow(dead_code)]
static PENDING_ZEROS: Mutex<Vec<(ID3D12Resource, u64)>> = Mutex::new(Vec::new());
#[allow(dead_code)]
static ZEROS_WAITING: AtomicBool = AtomicBool::new(false);

#[allow(dead_code)]
pub(crate) fn zero_source() -> Option<&'static ID3D12Resource> {
    ZERO_SOURCE
        .get_or_init(|| crate::host::host()?.uav_buffer(crate::hostmem::Pool::Copies, LARGEST))
        .as_ref()
}

#[allow(dead_code)]
fn queue_zero<T>(pending: &Mutex<Vec<(T, u64)>>, waiting: &AtomicBool, needs_zero: bool, dst: &T, size: u64)
where
    T: Clone,
{
    if needs_zero {
        let mut queue = pending.lock().unwrap_or_else(|e| e.into_inner());
        queue.push((dst.clone(), size));
        waiting.store(true, Release);
    }
}

#[allow(dead_code)]
pub(crate) fn zeros_waiting() -> bool {
    ZEROS_WAITING.load(Acquire)
}

#[allow(dead_code)]
pub(crate) fn take_pending_zeros() -> Vec<(ID3D12Resource, u64)> {
    let mut queue = PENDING_ZEROS.lock().unwrap_or_else(|e| e.into_inner());
    ZEROS_WAITING.store(false, Release);
    std::mem::take(&mut *queue)
}

#[allow(dead_code)]
pub(crate) fn stats() -> (u64, u64) {
    (COUNTS.live.load(Relaxed), COUNTS.kept.load(Relaxed))
}

#[allow(dead_code)]
pub(crate) fn reserved() -> u64 {
    COUNTS.reserved.load(Relaxed)
}

#[allow(dead_code)]
fn trim_idle<H>(slabs: &Mutex<Slabs<H>>, idle: impl Fn(u64) -> bool) {
    let Ok(mut locked) = slabs.try_lock() else {
        return;
    };
    let gone = locked
        .now
        .take_if(|n| Arc::strong_count(&n.book) == 1 && idle(n.last_used));
    drop(locked);
    drop(gone);
}

/// Called by the once-per-second host sweep. External resource references
/// still retain their heap through poolheap::hold or their slot tag.
#[allow(dead_code)]
pub(crate) fn sweep() {
    if !enabled() {
        return;
    }
    let Some(f) = crate::cardmem::figures() else {
        return;
    };
    let (ms, frames) = if f.over_budget() {
        (5_000, 120)
    } else if crate::cardmem::tight_budget() {
        (30_000, 600)
    } else {
        return;
    };
    let idle = |stamp| crate::host::long_ago(stamp, ms, frames);
    if reuse_enabled() {
        REUSE_SLABS.sweep(|stamp| f.over_budget() || idle(stamp));
    } else {
        trim_idle(&SLABS, idle);
    }
}

/// Whether owned-copy slab placement is enabled (`LARP_COPY_SLAB`, default on).
fn enabled() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    crate::perf_flags::env_bool(&ON, "LARP_COPY_SLAB", "owned-copy slab heaps")
}

#[allow(dead_code)]
fn reuse_enabled() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    crate::perf_flags::env_bool(&ON, "LARP_COPY_SLAB_REUSE", "reuse freed copy-slab slots")
}

#[allow(dead_code)]
fn budget_gate_enabled() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = std::env::var("LARP_COPY_SLAB_BUDGET").is_ok_and(|v| v.trim() == "1");
        tracing::info!(on, "perf: gate copy slab growth on card budget (LARP_COPY_SLAB_BUDGET)");
        on
    })
}

#[allow(dead_code)]
pub(crate) fn log_mode() {
    enabled();
    reuse_enabled();
    budget_gate_enabled();
}

#[allow(dead_code)]
fn reuse_buffer(size: u64, pool: PoolKind) -> Option<(ID3D12Resource, Placed)> {
    let host = crate::host::host()?;
    let tight = crate::cardmem::tight_budget();
    let slot = REUSE_SLABS.allocate(
        pool,
        size,
        reuse_capacity(tight),
        !matches!(ZERO_SOURCE.get(), Some(None)),
        |cap| growth_allowed(budget_gate_enabled(), cap, crate::cardmem::may_grow),
        |cap| make_heap(false, cap),
    )?;
    let needs_zero = slot.needs_zero;
    if needs_zero {
        zero_source()?;
    }
    let buffer = match pool {
        PoolKind::Owned => host.owned_title_buffer(size, Some((&slot.heap, slot.offset)))?,
        PoolKind::Uploaded => host.uav_buffer_from(&slot.heap, slot.offset, size)?,
    };
    let unknown = SlotTag::unknown(slot);
    // SAFETY: the resource retains the tag through its final COM release.
    if let Err(error) = unsafe { buffer.SetPrivateDataInterface(&SLOT_TAG_GUID, &unknown) } {
        // Quarantine the range and its heap even if the driver kept a reference.
        std::mem::forget(unknown);
        tracing::warn!(%error, "copy slab tag refused, retiring slot permanently");
        return None;
    }
    // Clear only the resource width. Padding to the next slot is inaccessible.
    queue_zero(&PENDING_ZEROS, &ZEROS_WAITING, needs_zero, &buffer, size);
    crate::host::note_buffer("unordered access", &buffer, size);
    Some((buffer, Placed { book: None, bytes: 0 }))
}

/// Allocates a GPU-owned buffer from the producer-segregated reusable slab
/// pool (falling back to bump placement when `LARP_COPY_SLAB_REUSE=0`).
/// Callers must drain [`take_pending_zeros`] on the copy queue before use.
#[allow(dead_code)]
pub(crate) fn owned_buffer(size: u64) -> Option<(ID3D12Resource, Placed)> {
    if !enabled() || size == 0 || size > LARGEST {
        return None;
    }
    if reuse_enabled() {
        return reuse_buffer(size, PoolKind::Owned);
    }
    let (heap, offset, placed) = place(size)?;
    let buffer = crate::host::host()?.owned_title_buffer(size, Some((&heap, offset)))?;
    crate::poolheap::hold(&buffer, &heap).then_some((buffer, placed))
}

/// Allocates a small shadow upload buffer from the uploaded slab pool (or
/// shared L0 bump heap when `shared` is true).
#[allow(dead_code)]
pub(crate) fn shadow_buffer(size: u64, shared: bool) -> Option<(ID3D12Resource, Placed)> {
    static ON: OnceLock<bool> = OnceLock::new();
    if size == 0 || size > LARGEST || !crate::perf_flags::env_bool(&ON, "LARP_SHADOW_SLABS", "pool small shadow buffers") {
        return None;
    }
    if !shared && enabled() && reuse_enabled() {
        return reuse_buffer(size, PoolKind::Uploaded);
    }
    let (heap, offset, placed) = if shared {
        place_owned(&SHARED, size, DEFAULT_CFG, |cap| make_heap(true, cap))?
    } else {
        place(size)?
    };
    let buffer = crate::host::host()?.uav_buffer_from(&heap, offset, size)?;
    crate::poolheap::hold(&buffer, &heap).then_some((buffer, placed))
}

/// A heap and an offset in it, never placed before, for a buffer of
/// `size` bytes, and the place to keep with the copy; `None` for a copy to
/// commit on its own.
pub(crate) fn place(size: u64) -> Option<(ID3D12Heap, u64, Placed)> {
    if !enabled() {
        return None;
    }
    place_owned(&SLABS, size, current_slab_config(), |cap| make_heap(false, cap))
}

fn properties(shared: bool) -> D3D12_HEAP_PROPERTIES {
    use windows::Win32::Graphics::Direct3D12::{
        D3D12_CPU_PAGE_PROPERTY_WRITE_BACK, D3D12_HEAP_TYPE_CUSTOM, D3D12_MEMORY_POOL_L0,
    };
    if shared {
        D3D12_HEAP_PROPERTIES {
            Type: D3D12_HEAP_TYPE_CUSTOM,
            CPUPageProperty: D3D12_CPU_PAGE_PROPERTY_WRITE_BACK,
            MemoryPoolPreference: D3D12_MEMORY_POOL_L0,
            ..Default::default()
        }
    } else {
        D3D12_HEAP_PROPERTIES {
            Type: D3D12_HEAP_TYPE_DEFAULT,
            ..Default::default()
        }
    }
}

fn make_heap(shared: bool, heap_bytes: u64) -> Option<ID3D12Heap> {
    let host = crate::host::host()?;
    let counts = if shared { &SHARED_COUNTS } else { &COUNTS };
    let desc = D3D12_HEAP_DESC {
        SizeInBytes: heap_bytes,
        Properties: properties(shared),
        Alignment: 0,
        Flags: D3D12_HEAP_FLAG_ALLOW_ONLY_BUFFERS,
    };
    let mut heap: Option<ID3D12Heap> = None;
    // SAFETY: plain creation.
    let made = unsafe { host.device.CreateHeap(&desc, &mut heap) };
    let Some(heap) = made.as_ref().ok().and(heap) else {
        static SAID: [std::sync::Once; 2] = [const { std::sync::Once::new() }; 2];
        SAID[usize::from(shared)].call_once(|| {
            tracing::warn!(
                error = ?made.err(),
                shared,
                "host copies: no heap to place them in: each is made on its own (said once)"
            )
        });
        return None;
    };
    crate::hostmem::heap(crate::hostmem::Pool::Copies, &heap);
    crate::host::name(&heap, || {
        if shared {
            "shared buffer copies".to_owned()
        } else {
            "host copies of memory the GPU owns".to_owned()
        }
    });
    tracing::debug!(
        shared,
        heap_mb = heap_bytes >> 20,
        live_mb = counts.live.load(Relaxed) >> 20,
        kept_mb = (counts.kept.load(Relaxed) + heap_bytes) >> 20,
        "host copies: a heap made for copies of memory the GPU owns"
    );
    Some(heap)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn counts() -> &'static Counts {
        Box::leak(Box::default())
    }

    fn reusable<H>(over: fn() -> bool) -> &'static ReuseSlabs<H> {
        Box::leak(Box::new(ReuseSlabs::new(counts(), over)))
    }

    fn slot(slabs: &'static ReuseSlabs<u64>, pool: PoolKind, bytes: u64) -> Slot<u64> {
        slabs
            .allocate(pool, bytes, 4 * ALIGN, true, |_| true, |_| Some(crate::host::fresh_id()))
            .unwrap()
    }

    #[test]
    fn copies_are_placed_one_after_another_on_64_kib() {
        assert_eq!(fit(0, 1, HEAP), Some((0, ALIGN)));
        assert_eq!(fit(ALIGN, 3 * ALIGN, HEAP), Some((ALIGN, 4 * ALIGN)));
        assert_eq!(fit(ALIGN + 1, ALIGN, HEAP), Some((2 * ALIGN, 3 * ALIGN)));
    }

    #[test]
    fn a_copy_that_does_not_fit_asks_for_a_new_heap() {
        assert_eq!(fit(HEAP - ALIGN, ALIGN, HEAP), Some((HEAP - ALIGN, HEAP)));
        assert_eq!(fit(HEAP - ALIGN, ALIGN + 1, HEAP), None);
        assert_eq!(fit(HEAP, 1, HEAP), None);
        assert_eq!(fit(u64::MAX - 1, ALIGN, HEAP), None);
    }

    #[test]
    fn the_largest_copy_fits_a_fresh_heap_many_times() {
        const { assert!(LARGEST <= HEAP / 16) };
        const { assert!(LARGEST <= HEAP_TIGHT_4K / 4) };
        assert_eq!(fit(0, LARGEST, HEAP), Some((0, LARGEST)));
        assert_eq!(fit(0, LARGEST, HEAP_TIGHT_4K), Some((0, LARGEST)));
    }

    #[test]
    fn tight_4k_slab_config_only_applies_to_under_9gib_above_1440p() {
        assert_eq!(choose_slab_config(7 << 30, 3840 * 2160), TIGHT_4K_CFG);
        assert_eq!(choose_slab_config(7 << 30, 1920 * 1080), DEFAULT_CFG);
        assert_eq!(choose_slab_config(12 << 30, 3840 * 2160), DEFAULT_CFG);
        assert_eq!(choose_slab_config(16 << 30, 3840 * 2160), DEFAULT_CFG);
    }

    #[test]
    fn copies_and_heaps_are_counted_until_let_go() {
        let c = counts();
        let mut slabs = Slabs::<u32> {
            counts: c,
            now: None,
        };
        let a = slabs.place(1, || Some(1)).unwrap();
        let b = slabs.place(ALIGN + 1, || unreachable!()).unwrap();
        assert_eq!((a.0, a.1, b.0, b.1), (1, 0, 1, ALIGN));
        assert_eq!((c.live.load(Relaxed), c.kept.load(Relaxed)), (3 * ALIGN, HEAP));
        assert!(slabs.place(LARGEST + 1, || unreachable!()).is_none());
        drop((a, b));
        assert_eq!(c.live.load(Relaxed), 0);
        // The heap placed in now is still kept.
        assert_eq!(c.kept.load(Relaxed), HEAP);
        slabs.now = None;
        assert_eq!(c.kept.load(Relaxed), 0);
    }

    /// Places 200,000 copies of 64 KiB, the `n`th let go `life(n)` copies
    /// later (never for `None`), and checks after each that the heaps kept
    /// stay within twice the most copies alive so far, the slack and the
    /// heap being filled. Returns the copies placed, those left to commit,
    /// and the bytes of copies alive and of heaps kept at the end.
    fn churn(life: impl Fn(u32) -> Option<u32>) -> (u32, u32, u64, u64) {
        let c = counts();
        let mut slabs = Slabs::<u32> {
            counts: c,
            now: None,
        };
        let mut alive: std::collections::BTreeMap<u32, Vec<Placed>> = Default::default();
        let mut forever = Vec::new();
        let (mut placed, mut committed, mut most) = (0, 0, 0);
        for n in 0..200_000u32 {
            alive.remove(&n);
            match slabs.place(ALIGN, || Some(n)) {
                Some((_, _, p)) => {
                    placed += 1;
                    match life(n) {
                        Some(l) => alive.entry(n + l.max(1)).or_default().push(p),
                        None => forever.push(p),
                    }
                }
                None => committed += 1,
            }
            let (live, kept) = (c.live.load(Relaxed), c.kept.load(Relaxed));
            most = most.max(live);
            assert!(
                kept <= 2 * most + SLACK + HEAP,
                "kept {kept} most alive {most} at {n}"
            );
        }
        (placed, committed, c.live.load(Relaxed), c.kept.load(Relaxed))
    }

    /// Copies let go after a few hundred others, as a frame's are: all are
    /// placed.
    #[test]
    fn short_lived_copies_are_all_placed() {
        let (placed, committed, _, kept) = churn(|n| Some(200 + n % 300));
        assert_eq!((placed, committed), (200_000, 0));
        // The copies of about two heaps alive at the end.
        assert!(kept <= 3 * HEAP, "kept {kept}");
    }

    /// Lifetimes from one copy to about 100,000, spread: the heaps kept stay
    /// within the bound, and every copy is placed or committed.
    #[test]
    fn staggered_lifetimes_stay_within_the_bound() {
        let (placed, committed, _, _) = churn(|n| Some(n.wrapping_mul(2_654_435_761) % 100_000));
        assert_eq!(placed + committed, 200_000);
    }

    /// One copy in seven kept for good pins every heap: past the bound the
    /// rest are committed on their own, and the heaps kept stay within it.
    #[test]
    fn copies_kept_for_good_fall_back_to_their_own_buffers() {
        let (placed, committed, _, _) = churn(|n| (n % 7 != 0).then_some(300));
        assert!(placed > 0 && committed > 0, "placed {placed} committed {committed}");
    }

    #[test]
    fn replaced_heap_releases_after_unlock_even_when_growth_fails() {
        use std::sync::Weak;

        struct Probe(Weak<Mutex<Slabs<Arc<Probe>>>>, Arc<AtomicU64>);
        impl Drop for Probe {
            fn drop(&mut self) {
                if let Some(slabs) = self.0.upgrade() {
                    assert!(slabs.try_lock().is_ok(), "heap released under the placement lock");
                    self.1.fetch_add(1, Relaxed);
                }
            }
        }

        for grow in [true, false] {
            let c = counts();
            let slabs = Arc::new(Mutex::new(Slabs { counts: c, now: None }));
            let released = Arc::new(AtomicU64::new(0));
            let make = || Arc::new(Probe(Arc::downgrade(&slabs), released.clone()));
            drop(place_owned(&slabs, ALIGN, DEFAULT_CFG, |_| Some(make())).unwrap());
            slabs.lock().unwrap().now.as_mut().unwrap().next = HEAP;
            let next = place_owned(&slabs, ALIGN, DEFAULT_CFG, |_| grow.then(make));
            assert_eq!(released.load(Relaxed), 1);
            assert_eq!(next.is_some(), grow);
            assert_eq!(slabs.lock().unwrap().now.is_some(), grow);
            assert_eq!(c.kept.load(Relaxed), if grow { HEAP } else { 0 });
            assert_eq!(c.live.load(Relaxed), if grow { ALIGN } else { 0 });
        }
    }

    #[test]
    fn failed_growth_preserves_outstanding_placements_and_allows_retry() {
        let c = counts();
        let slabs = Mutex::new(Slabs { counts: c, now: None });
        let old = place_owned(&slabs, ALIGN, DEFAULT_CFG, |_| Some(1)).unwrap();
        slabs.lock().unwrap().now.as_mut().unwrap().next = HEAP;
        assert!(place_owned(&slabs, ALIGN, DEFAULT_CFG, |_| None).is_none());
        assert_eq!((c.kept.load(Relaxed), c.live.load(Relaxed)), (HEAP, ALIGN));
        let new = place_owned(&slabs, ALIGN, DEFAULT_CFG, |_| Some(2)).unwrap();
        assert_eq!((new.0, new.1), (2, 0));
        assert_eq!(c.kept.load(Relaxed), 2 * HEAP);
        drop(old);
        assert_eq!((c.kept.load(Relaxed), c.live.load(Relaxed)), (HEAP, ALIGN));
    }

    #[test]
    fn reused_slot_queues_zero_and_virgin_slot_does_not() {
        let slabs = reusable(|| false);
        let pending = Mutex::new(Vec::new());
        let waiting = AtomicBool::new(false);
        let first = slot(slabs, PoolKind::Owned, 2 * ALIGN);
        let id = first.heap_id;
        drop(first);
        let tail = slot(slabs, PoolKind::Owned, 2 * ALIGN);
        assert_eq!((tail.heap_id, tail.offset), (id, 2 * ALIGN));
        queue_zero(&pending, &waiting, tail.needs_zero, &tail.offset, tail.bytes);
        assert!(!waiting.load(Acquire));
        // A failed zero-source allocation disables reuse, including holes
        // large enough for the request.
        assert!(
            slabs
                .allocate(PoolKind::Owned, ALIGN, 4 * ALIGN, false, |_| false, |_| unreachable!())
                .is_none()
        );
        let reused = slot(slabs, PoolKind::Owned, ALIGN);
        assert_eq!((reused.heap_id, reused.offset), (id, 0));
        queue_zero(&pending, &waiting, reused.needs_zero, &reused.offset, reused.bytes);
        assert!(waiting.load(Acquire));
        assert_eq!(*pending.lock().unwrap(), [(0, ALIGN)]);
        let split = slot(slabs, PoolKind::Owned, ALIGN);
        assert_eq!((split.heap_id, split.offset, split.needs_zero), (id, ALIGN, true));
    }

    #[test]
    fn slot_only_returns_after_last_ref_drop_and_coalesces_off_lock() {
        let slabs = reusable(|| false);
        let a = slot(slabs, PoolKind::Owned, ALIGN);
        let b = slot(slabs, PoolKind::Owned, ALIGN);
        let id = b.heap_id;
        let c = slot(slabs, PoolKind::Owned, 2 * ALIGN);
        let resource = SlotTag::unknown(b);
        let descriptor = resource.cast::<IUnknown>().unwrap();
        let list = descriptor.clone();
        drop((a, c, resource, descriptor, Placed { book: None, bytes: 0 }));
        assert_eq!(slabs.counts.live.load(Relaxed), ALIGN);
        assert!(
            slabs
                .allocate(PoolKind::Owned, 3 * ALIGN, 4 * ALIGN, true, |_| false, |_| unreachable!())
                .is_none()
        );
        drop(list);
        assert_eq!(slabs.counts.live.load(Relaxed), 0);
        let all = slot(slabs, PoolKind::Owned, 4 * ALIGN);
        assert_eq!((all.heap_id, all.offset, all.needs_zero), (id, 0, true));
        slabs.sweep(|_| true);
        assert_eq!(slabs.counts.kept.load(Relaxed), 4 * ALIGN);
        drop(all);
        slabs.sweep(|_| false);
        assert_eq!(slabs.counts.kept.load(Relaxed), 4 * ALIGN);
        slabs.sweep(|_| true);
        assert_eq!(slabs.counts.reserved.load(Relaxed), 0);
    }

    struct ReuseProbe(&'static ReuseSlabs<Arc<ReuseProbe>>, Arc<AtomicU64>);

    impl Drop for ReuseProbe {
        fn drop(&mut self) {
            assert!(self.0.pools.try_lock().is_ok(), "final heap release under lock");
            self.1.fetch_add(1, Relaxed);
        }
    }

    #[test]
    fn fullest_heap_first_drains_sparse_heaps_and_releases_empty_off_lock() {
        let slabs = reusable(|| false);
        let releases = Arc::new(AtomicU64::new(0));
        let take = |n| {
            slabs
                .allocate(
                    PoolKind::Uploaded,
                    n * ALIGN,
                    4 * ALIGN,
                    true,
                    |_| true,
                    |_| Some(Arc::new(ReuseProbe(slabs, releases.clone()))),
                )
                .unwrap()
        };
        let sparse = take(1);
        let gone = take(3);
        let full = take(3);
        drop(gone);
        let fill = take(1);
        assert_eq!(fill.heap_id, full.heap_id);
        assert_ne!(fill.heap_id, sparse.heap_id);
        drop(sparse);
        assert_eq!(releases.load(Relaxed), 0);
        drop((full, fill));
        assert_eq!(releases.load(Relaxed), 1);
        assert_eq!(slabs.counts.kept.load(Relaxed), 4 * ALIGN);
        slabs.sweep(|_| true);
        assert_eq!(releases.load(Relaxed), 2);
        assert_eq!(slabs.counts.reserved.load(Relaxed), 0);
    }

    #[test]
    fn reuse_growth_rolls_back_failure_and_losing_creator_off_lock() {
        let slabs = reusable(|| false);
        let c = slabs.counts;
        let releases = Arc::new(AtomicU64::new(0));
        let make = || Some(Arc::new(ReuseProbe(slabs, releases.clone())));
        let cap = 4 * ALIGN;
        assert!(slabs.allocate(PoolKind::Owned, ALIGN, cap, true, |_| true, |_| None).is_none());
        assert_eq!(c.reserved.load(Relaxed), 0);
        let mut peer = None;
        let hit = slabs
            .allocate(PoolKind::Owned, ALIGN, cap, true, |_| true, |_| {
                assert!(slabs.pools.try_lock().is_ok());
                assert_eq!(c.reserved.load(Relaxed), cap);
                peer = slabs.allocate(PoolKind::Owned, ALIGN, cap, true, |_| true, |_| make());
                assert_eq!((c.reserved.load(Relaxed), c.kept.load(Relaxed)), (2 * cap, cap));
                make()
            })
            .unwrap();
        assert_eq!((c.reserved.load(Relaxed), c.kept.load(Relaxed)), (cap, cap));
        assert_eq!(releases.load(Relaxed), 1);
        let peer = peer.unwrap();
        assert_eq!(hit.heap_id, peer.heap_id);
        assert_ne!(hit.offset, peer.offset);
        drop((hit, peer));
        slabs.sweep(|_| true);
        assert_eq!(releases.load(Relaxed), 2);
    }

    #[test]
    fn owned_and_uploaded_never_share_a_heap() {
        let slabs = reusable(|| false);
        let owned = slot(slabs, PoolKind::Owned, ALIGN);
        let uploaded = slot(slabs, PoolKind::Uploaded, ALIGN);
        assert_ne!(owned.heap, uploaded.heap);
        assert_ne!(owned.heap_id, uploaded.heap_id);
        drop((owned, uploaded));
        assert_eq!(slabs.counts.kept.load(Relaxed), 8 * ALIGN);
    }

    #[test]
    fn budget_gate_only_checks_new_heap_growth() {
        let slabs = reusable(|| true);
        for tight in [false, true] {
            let cap = reuse_capacity(tight);
            assert_eq!(cap, if tight { 4 << 20 } else { 8 << 20 });
            let first = slabs
                .allocate(PoolKind::Owned, ALIGN, cap, true, |n| growth_allowed(true, n, |bytes| bytes == cap), Some)
                .unwrap();
            let more = slabs
                .allocate(PoolKind::Owned, ALIGN, cap, true, |_| unreachable!(), |_| unreachable!())
                .unwrap();
            assert_eq!(more.heap_id, first.heap_id);
            drop((first, more));
            assert_eq!(slabs.counts.reserved.load(Relaxed), 0);
        }
    }

    #[test]
    fn tight_over_budget_still_grows_unless_explicitly_gated() {
        let slabs = reusable(|| true);
        let cap = reuse_capacity(true);
        let allocate = |explicit| {
            slabs.allocate(PoolKind::Owned, ALIGN, cap, true, |n| growth_allowed(explicit, n, |_| false), Some)
        };
        assert!(allocate(true).is_none());
        let first = allocate(false).unwrap();
        assert_eq!(first.heap, 4 << 20);
        assert_eq!(slabs.counts.reserved.load(Relaxed), first.heap);
    }
}
