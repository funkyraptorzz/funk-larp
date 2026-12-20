//! Host buffers cut from heaps of ours, for the buffers a frame makes and
//! lets go.
//!
//! A committed buffer is an allocation of the graphics kernel's on
//! Microsoft's runtime (`crate::made`): made and freed every frame by the
//! hundred, they keep the card at paging work. A placed buffer is a piece of
//! a heap that stays: making one maps nothing, and letting it go gives its
//! piece back for the next. vkd3d-proton cuts its buffers so by itself.
//!
//! A piece is whole multiples of 64 KiB, the alignment D3D12 places a
//! buffer on; it is given back when the host destroys the buffer, by a
//! private-data object of the buffer's that the host releases then (as
//! `crate::host`'s `Gone`). The layer lets a buffer go only once the
//! submissions that name it have finished (`crate::host::retire`, a list's
//! reset), so a piece is never taken again while the card may use it.
//!
//! What a piece holds when it is taken again is what the buffer before it
//! held: a committed buffer starts zeroed, a placed one does not. So only
//! buffers whose taker writes every byte it reads later are cut here: upload
//! memory the CPU fills, read-back buffers a copy fills, ray tracing's
//! structures, scratch, decoded inputs, instance arrays and compacted sizes
//! (zeroed by their maker), a list's indirect arguments, and buffer objects'
//! uploaded copies, whose every byte of the object goes up before their
//! first use (`crate::shadow`'s `Shadow::uploaded_copy`). Other host copies
//! of title memory, which are read where nothing was written, stay committed
//! (the fed graphics heap's is placed over a heap of its own, new and
//! zeroed: `Host::uav_buffer_in_heap`).
//!
//! A piece may also be taken with no buffer in it ([`Tiles`]): the memory
//! that tiles of a reserved buffer are mapped to, ray tracing's structure
//! memory and positions' pool (`crate::sparse`), whose takers write every
//! byte before it is read too. Those two never move and lie in small card
//! heaps of their own ([`Kind::CardTilesFixed`], [`FIXED_TILE_HEAP`]).
//!
//! **Heaps go back.** A piece is taken from the fullest heap that has room
//! for it, so that pieces gather in few heaps and the others empty. A heap
//! with every piece free is released, but for one spare of each kind kept
//! empty for the next buffers: made and let go every frame, they would
//! otherwise make and release a heap at the boundary, also while the card's
//! use is past the layer's target, where it stays on a small card. So
//! memory the reserved buffers give back is the card's again, but for one
//! heap. A heap's number stays its own while it lives (pieces name it); a released
//! one's number is taken by the next heap made. Releasing is safe once every
//! piece is free: a buffer's piece is given back when the host destroys the
//! buffer, and a [`Tiles`] only once no tile is mapped to it and no
//! submission may use it.
//!
//! **The lock.** `POOLS` protects the table of heaps and their free pieces.
//! The driver call that makes a heap is made with no lock held; the heap is
//! installed under the lock afterwards, its number looked for again there
//! ([`take`]). A heap is released after the lock is let go ([`put_back`]).

use std::collections::BTreeMap;
use std::ffi::c_void;
use std::sync::Mutex;
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};

use windows::Win32::Graphics::Direct3D12::*;
use windows::Win32::Graphics::Dxgi::Common::DXGI_SAMPLE_DESC;
use windows::core::{GUID, HRESULT, IUnknown, Interface};

/// A heap's default size (`128 MiB`), tight size (`32 MiB`, matching `MOST`)
/// for `Kind::Card` on `< 9 GiB` DXGI budgets to minimize buffer-heap
/// fragmentation and idle spare VRAM, fixed size (`4 MiB`) for immovable ray
/// tracing sparse tiles ([`Kind::CardTilesFixed`], LarpCity `#5692`), and the
/// largest buffer cut from a heap (`32 MiB`, larger ones are committed).
const HEAP: u64 = 128 << 20;
const HEAP_TIGHT: u64 = 32 << 20;
const HEAP_TIGHT_UNDER: u64 = 9 << 30;
const FIXED_TILE_HEAP: u64 = 4 << 20;
/// Streamed geometry sparse chunk size (matching `crate::pieces::CHUNK`, 4 MiB).
const GEOMETRY_CHUNK: u64 = 4 << 20;
/// Isolated geometry tile heap sizes (vodka/main `7132b81`): 16 MiB on tight
/// `< 9 GiB` cards (4 chunks), 32 MiB on larger cards (8 chunks), so streamed
/// geometry chunks never pin the frame's 32/128 MiB buffer heaps.
const GEOMETRY_TILE_HEAP_TIGHT: u64 = GEOMETRY_CHUNK * 4;
const GEOMETRY_TILE_HEAP: u64 = GEOMETRY_CHUNK * 8;
const MOST: u64 = 32 << 20;
/// What a buffer is placed on (`D3D12_DEFAULT_RESOURCE_PLACEMENT_ALIGNMENT`).
const STEP: u64 = 64 << 10;

/// Where a buffer's memory is and how it is reached.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(usize)]
pub(crate) enum Kind {
    /// The card's memory; shaders may write it.
    Card = 0,
    /// Upload memory, mapped for writing.
    Upload = 1,
    /// Read-back memory.
    ReadBack = 2,
    /// System memory the CPU maps (write-back) and shaders read and write
    /// (`Host::shared_buffer`'s).
    Shared = 3,
    /// The card's memory for [`Tiles`] of chunks that never move: ray
    /// tracing's structures and positions' pool (`crate::sparse`), in heaps
    /// of [`FIXED_TILE_HEAP`] apart from the buffers a frame makes (LarpCity
    /// `#5692`). Chosen by [`tiles`] only; callers ask for [`Kind::Card`].
    CardTilesFixed = 4,
    /// Streamed geometry chunks (`crate::pieces`, `Pool::Geometry`) isolated in
    /// 16/32 MiB heaps so they never pin the frame's buffer heaps (vodka `7132b81`).
    CardGeometryTiles = 5,
}

/// How many [`Kind`]s there are.
const KINDS: usize = 6;

fn choose_heap_size(kind: Kind, budget: u64) -> u64 {
    match kind {
        Kind::CardTilesFixed => FIXED_TILE_HEAP,
        Kind::CardGeometryTiles => {
            if budget > 0 && budget < HEAP_TIGHT_UNDER {
                GEOMETRY_TILE_HEAP_TIGHT
            } else {
                GEOMETRY_TILE_HEAP
            }
        }
        Kind::Card if budget > 0 && budget < HEAP_TIGHT_UNDER => HEAP_TIGHT,
        _ => HEAP,
    }
}

/// The size of a new heap of `kind` (`4 MiB` for [`Kind::CardTilesFixed`],
/// `16 MiB` / `32 MiB` for [`Kind::CardGeometryTiles`], `32 MiB` for
/// [`Kind::Card`] under a `9 GiB` DXGI budget, else `128 MiB`).
fn heap_size_for(kind: Kind) -> u64 {
    match kind {
        Kind::CardTilesFixed => FIXED_TILE_HEAP,
        Kind::CardGeometryTiles => {
            static GEO_HEAP: std::sync::OnceLock<u64> = std::sync::OnceLock::new();
            if let Some(&size) = GEO_HEAP.get() {
                return size;
            }
            let Some(f) = crate::cardmem::figures() else {
                return GEOMETRY_TILE_HEAP;
            };
            *GEO_HEAP.get_or_init(|| {
                let size = choose_heap_size(Kind::CardGeometryTiles, f.budget);
                tracing::info!(
                    heap_mb = size >> 20,
                    budget_mb = f.budget >> 20,
                    "placed buffers: geometry tile heap block size selected"
                );
                size
            })
        }
        Kind::Card => {
            static CARD_HEAP: std::sync::OnceLock<u64> = std::sync::OnceLock::new();
            if let Some(&size) = CARD_HEAP.get() {
                return size;
            }
            let Some(f) = crate::cardmem::figures() else {
                return HEAP;
            };
            *CARD_HEAP.get_or_init(|| {
                let size = choose_heap_size(Kind::Card, f.budget);
                tracing::info!(
                    heap_mb = size >> 20,
                    budget_mb = f.budget >> 20,
                    "placed buffers: card heap block size selected"
                );
                size
            })
        }
        _ => HEAP,
    }
}

impl Kind {
    /// Whether its heaps are in the card's own memory.
    fn on_card(self) -> bool {
        matches!(self, Kind::Card | Kind::CardTilesFixed | Kind::CardGeometryTiles)
    }

    /// Where its heaps lie, for `crate::hostmem`.
    fn place(self) -> crate::hostmem::Place {
        if self.on_card() { crate::hostmem::Place::Card } else { crate::hostmem::Place::Pc }
    }
}

struct Heap {
    heap: ID3D12Heap,
    /// Its size in bytes ([`heap_size_for`] its kind when made).
    size: u64,
    /// Free pieces: offset to length, none touching another.
    free: BTreeMap<u64, u64>,
    /// Their bytes.
    free_bytes: u64,
    /// When it last became wholly free (`host::now_ms`); `None` while a
    /// piece of it is taken. A card spare idle this long is released under
    /// pressure ([`trim_idle_card_spare`]).
    empty_since: Option<u64>,
}

impl Heap {
    fn empty(&self) -> bool {
        self.free_bytes == self.size
    }
}

#[derive(Default)]
struct Pool {
    /// By number; `None`: released, the number free for the next heap made.
    heaps: Vec<Option<Heap>>,
    /// Whether a heap of this kind may be made now ([`Growth`]).
    growth: Growth,
}
// SAFETY: D3D12 heaps are free-threaded.
unsafe impl Send for Pool {}

/// Whether a pool may make a heap. A creation the system refuses for want of
/// memory (`E_OUTOFMEMORY`, as a 10 GB card at its budget answers for a
/// moment) holds growth back for [`GROWTH_RETRY_MS`] only, its buffers
/// committed meanwhile; any other refusal is for the session. Before
/// (`refused` for good after the first failure), one transient refusal a few
/// minutes into a drive left every buffer of the kind committed for the rest
/// of the run: a kernel allocation each, zeroed, and the card's memory
/// fragmented by them (VODKA v0.6.0 Wave 1 `#5692`).
#[derive(Clone, Copy, Default, Debug, PartialEq, Eq)]
enum Growth {
    #[default]
    Ready,
    /// Refused for memory: may be tried again from this time (`host::now_ms`).
    RetryAfter(u64),
    /// Refused otherwise: buffers of this kind are committed from now on.
    Unsupported,
}

/// How long a pool refused for memory waits before it makes a heap again.
const GROWTH_RETRY_MS: u64 = 1_000;

impl Growth {
    fn allowed(self, now: u64) -> bool {
        match self {
            Self::Ready => true,
            Self::RetryAfter(deadline) => now >= deadline,
            Self::Unsupported => false,
        }
    }

    fn failed(self, error: Option<HRESULT>, now: u64) -> Self {
        if self != Self::Unsupported && error == Some(HRESULT(crate::object::E_OUTOFMEMORY)) {
            Self::RetryAfter(now.saturating_add(GROWTH_RETRY_MS))
        } else {
            Self::Unsupported
        }
    }
}

static POOLS: Mutex<[Pool; KINDS]> =
    Mutex::new([const { Pool { heaps: Vec::new(), growth: Growth::Ready } }; KINDS]);

/// Buffers placed, buffers given back, pieces lost (a buffer that took no
/// private data), heaps released.
static COUNT: [AtomicU64; 4] = [const { AtomicU64::new(0) }; 4];

fn pools() -> std::sync::MutexGuard<'static, [Pool; KINDS]> {
    POOLS.lock().unwrap_or_else(|e| e.into_inner())
}

/// A piece of `len` bytes of a heap of `kind`: the heap, its number and the
/// offset. Taken from the fullest heap with a free piece that long (module
/// comment, "Heaps go back"), first fit within it; a heap is made when none
/// has room.
///
/// `POOLS` protects the table only: the heap is made with no lock held, so
/// that a creation (a driver call of 128 MiB) never holds up the buffers the
/// host gives back ([`put_back`]) or another take that finds room. The made
/// heap is then installed under the lock, in a free number looked for again
/// (one may have been released meanwhile), with its first piece cut from it.
/// A heap is in `POOLS` only once installed, so nothing cuts from it or
/// releases it before. Two takes short of room at once make a heap each; one
/// that empties goes by the rule for empty heaps, as any other.
#[track_caller]
fn take(device: &ID3D12Device, kind: Kind, len: u64) -> Option<(ID3D12Heap, usize, u64)> {
    if ahead_mode() == 2 {
        ahead_start();
    }
    {
        let mut pools = pools();
        let pool = &mut pools[kind as usize];
        let fullest = pool
            .heaps
            .iter()
            .enumerate()
            .filter_map(|(i, h)| {
                let h = h.as_ref()?;
                let (&at, &n) = h.free.iter().find(|&(_, &n)| n >= len)?;
                Some((h.free_bytes, i, at, n))
            })
            .min_by_key(|&(free, ..)| free);
        if let Some((_, i, at, n)) = fullest
            && let Some(h) = pool.heaps[i].as_mut()
        {
            h.free.remove(&at);
            if n > len {
                h.free.insert(at + len, n - len);
            }
            h.free_bytes -= len;
            h.empty_since = None;
            let got = (h.heap.clone(), i, at);
            // `LARP_HEAP_AHEAD=1`: room under the kind's line and fewer
            // empty heaps than its spares: the next heap is made ahead, on
            // the worker.
            let low = ahead_mode() == 2 && {
                CUT[kind as usize].fetch_add(len, Ordering::Relaxed);
                short_of_room(pool, kind)
            };
            drop(pools);
            if low {
                ahead_want(kind);
            }
            return Some(got);
        }
        if !pool.growth.allowed(crate::host::now_ms()) {
            return None;
        }
    }
    // `LARP_HEAP_AHEAD=1`: one making of a kind's heap at a time. A take
    // short of room while another thread (or the worker) makes one waits
    // for it and cuts from it (F8: five storage threads made five upload
    // heaps at once, 70-342 ms each, at the load).
    let _making = if ahead_mode() == 2 {
        match making_turn(kind) {
            Some(guard) => Some(guard),
            None => return take(device, kind, len),
        }
    } else {
        None
    };
    if ahead_mode() == 2 {
        CUT[kind as usize].fetch_add(len, Ordering::Relaxed);
        note_grown(kind);
    }
    let size = heap_size_for(kind);
    let desc = heap_desc(kind, size);
    let mut heap: Option<ID3D12Heap> = None;
    let began = (ahead_mode() != 0).then(|| (std::time::Instant::now(), crate::frame::current()));
    // SAFETY: plain creation.
    let made = unsafe { device.CreateHeap(&desc, &mut heap) };
    if let Some((began, frame)) = began {
        ahead_made_on_demand(kind, began.elapsed().as_nanos() as u64);
        make_span(kind, frame);
    }
    let error = made.as_ref().err().map(|e| e.code());
    let Some(heap) = made.ok().and(heap) else {
        let mut pools = pools();
        let pool = &mut pools[kind as usize];
        let previous = pool.growth;
        pool.growth = previous.failed(error, crate::host::now_ms());
        let state = pool.growth;
        drop(pools);
        if state == Growth::Unsupported && previous != Growth::Unsupported {
            tracing::warn!(kind = kind as usize, ?error, "no heap for placed buffers: buffers of this kind are committed from now on");
        } else if previous == Growth::Ready {
            static SAID: std::sync::Once = std::sync::Once::new();
            SAID.call_once(|| {
                tracing::warn!(
                    kind = kind as usize,
                    ?error,
                    "no heap for placed buffers for now (out of memory): committed buffers for {GROWTH_RETRY_MS} ms, \
                     then heaps again (said once)"
                );
            });
        }
        return None;
    };
    crate::made::at("heap of placed buffers", size);
    crate::hostmem::heap_of_pieces(kind.place(), size);
    crate::residency::set_heap(
        device,
        &heap,
        if kind.on_card() { crate::residency::Priority::Critical } else { crate::residency::Priority::Low },
    );
    crate::host::name(&heap, || "a heap of placed buffers".into());
    let mut free = BTreeMap::new();
    if size > len {
        free.insert(len, size - len);
    }
    let made = Heap { heap: heap.clone(), size, free, free_bytes: size - len, empty_since: None };
    let mut pools = pools();
    let pool = &mut pools[kind as usize];
    if matches!(pool.growth, Growth::RetryAfter(_)) {
        pool.growth = Growth::Ready;
    }
    let number = match pool.heaps.iter().position(Option::is_none) {
        Some(i) => {
            pool.heaps[i] = Some(made);
            i
        }
        None => {
            pool.heaps.push(Some(made));
            pool.heaps.len() - 1
        }
    };
    note_held(pool, kind);
    Some((heap, number, 0))
}

/// The description of a heap of `kind` (`size` bytes long).
fn heap_desc(kind: Kind, size: u64) -> D3D12_HEAP_DESC {
    D3D12_HEAP_DESC {
        SizeInBytes: size,
        Properties: match kind {
            Kind::Card | Kind::CardTilesFixed | Kind::CardGeometryTiles => {
                D3D12_HEAP_PROPERTIES { Type: D3D12_HEAP_TYPE_DEFAULT, ..Default::default() }
            }
            Kind::Upload => D3D12_HEAP_PROPERTIES { Type: D3D12_HEAP_TYPE_UPLOAD, ..Default::default() },
            Kind::ReadBack => D3D12_HEAP_PROPERTIES { Type: D3D12_HEAP_TYPE_READBACK, ..Default::default() },
            Kind::Shared => D3D12_HEAP_PROPERTIES {
                Type: D3D12_HEAP_TYPE_CUSTOM,
                CPUPageProperty: D3D12_CPU_PAGE_PROPERTY_WRITE_BACK,
                MemoryPoolPreference: D3D12_MEMORY_POOL_L0,
                ..Default::default()
            },
        },
        Alignment: 0,
        Flags: D3D12_HEAP_FLAG_ALLOW_ONLY_BUFFERS,
    }
}

/// Gives a placed buffer's piece back ([`put_back`]), counted.
fn give(kind: Kind, heap: usize, at: u64, len: u64) {
    put_back(kind, heap, at, len);
    COUNT[1].fetch_add(1, Ordering::Relaxed);
}

/// A piece free again: joined with the free pieces beside it. A heap it
/// leaves empty is released unless it is its kind's spare (module comment,
/// "Heaps go back"), or a tight `< 9 GiB` card is over its VRAM target.
fn put_back(kind: Kind, heap: usize, mut at: u64, mut len: u64) {
    let released = {
        let mut pools = pools();
        let pool = &mut pools[kind as usize];
        let Some(Some(h)) = pool.heaps.get_mut(heap) else { return };
        h.free_bytes += len;
        if let Some((&before, &n)) = h.free.range(..at).next_back()
            && before + n == at
        {
            h.free.remove(&before);
            at = before;
            len += n;
        }
        if let Some(&n) = h.free.get(&(at + len)) {
            h.free.remove(&(at + len));
            len += n;
        }
        h.free.insert(at, len);
        if h.empty() && h.empty_since.is_none() {
            h.empty_since = Some(crate::host::now_ms());
        }
        // Spares kept: one, or (`LARP_HEAP_AHEAD=1`) two for a kind that grew
        // twice in a minute ([`spares`]).
        let keep = if ahead_mode() == 2 { spares(kind) } else { 1 };
        // `LARP_HEAP_AHEAD=1`: the upload kind keeps every heap it made while
        // they hold no more than its bound (F15: upload heaps released empty
        // and made again 21 times in the laps, each make 70-90 ms against
        // the frame).
        let keep = if ahead_mode() == 2 && kind == Kind::Upload && held_bytes(pool) <= upload_bound() {
            usize::MAX
        } else {
            keep
        };
        let tight_card_pressure = kind.on_card()
            && crate::cardmem::figures()
                .is_some_and(|f| f.budget > 0 && f.budget < HEAP_TIGHT_UNDER && f.used > f.target());
        let other_empty =
            || pool.heaps.iter().enumerate().filter(|&(i, h)| i != heap && h.as_ref().is_some_and(Heap::empty)).count() >= keep;
        if pool.heaps[heap].as_ref().is_some_and(Heap::empty) && (tight_card_pressure || other_empty()) {
            pool.heaps[heap].take()
        } else {
            None
        }
    };
    // Dropped outside the lock: the host's release of the heap.
    release(kind, released);
}

/// A heap taken out of its pool goes back to the system (outside the pools'
/// lock: the release may enter the driver), counted.
fn release(kind: Kind, released: Option<Heap>) {
    if let Some(h) = released {
        crate::hostmem::heap_of_pieces_gone(kind.place(), h.size);
        COUNT[3].fetch_add(1, Ordering::Relaxed);
        drop(h);
    }
}

/// How long a card heap stands wholly free before [`trim_idle_card_spare`]
/// may release it.
const SPARE_IDLE_MS: u64 = 5_000;
/// VGLALALA's vodka-rdna 9cd83d07 (VODKA v0.7.2): one sweep interval past
/// the budget.
const OVER_BUDGET_IDLE_MS: u64 = 1_000;

/// Whether a heap wholly free since `empty_since` is idle at `now`.
#[cfg(test)]
fn spare_idle(empty_since: Option<u64>, now: u64) -> bool {
    empty_since.is_some_and(|since| now.saturating_sub(since) >= SPARE_IDLE_MS)
}

/// How long a card spare must stand empty before it goes, or None while the
/// card has room: [`OVER_BUDGET_IDLE_MS`] past the budget, [`SPARE_IDLE_MS`]
/// at or past the target.
fn card_spare_idle_ms(f: crate::cardmem::Figures) -> Option<u64> {
    if f.over_budget() {
        Some(OVER_BUDGET_IDLE_MS)
    } else if card_over_target(f.used, f.target()) {
        Some(SPARE_IDLE_MS)
    } else {
        None
    }
}

/// Adapted from hodenbaer's VODKA #1541. A pool that cannot grow may still
/// be able to serve the next allocation from its spare: keep it then.
fn trim_card_spare(growth: Growth, empty: bool, empty_since: Option<u64>, now: u64, idle_ms: u64) -> bool {
    empty && growth.allowed(now) && empty_since.is_some_and(|since| now.saturating_sub(since) >= idle_ms)
}

/// Whether the card's use asks for idle spares to go: at or past the
/// layer's target (`crate::cardmem::Figures::target`).
fn card_over_target(used: u64, target: u64) -> bool {
    target > 0 && used >= target
}

/// Once a frame (`crate::cardmem::pressure_tick`): with the card at or past
/// its target, one card heap of placed buffers that has stood wholly free
/// for [`SPARE_IDLE_MS`] goes back to the system. `put_back` releases empty
/// heaps under pressure only on cards with a budget under 9 GiB, and a
/// 10 GB card's budget (commonly just over 9 GiB) is not: its spares (one, two with
/// `LARP_HEAP_AHEAD`, of 128 MiB each) were held for the whole run while
/// WDDM paged the frame's own resources out (VODKA v0.6.1). The pools' lock
/// covers the age check and the removal, so a take racing it either cut
/// from the heap first (and cleared its age) or finds another.
pub(crate) fn trim_idle_card_spare() {
    let Some(idle_ms) = crate::cardmem::figures().and_then(card_spare_idle_ms) else { return };
    let now = crate::host::now_ms();
    // The tiles' heaps' spare too (Clancy `SPARE_TRIM`): on a small card a
    // 4 MiB heap held empty is memory the textures want as well.
    for kind in CARD_KINDS {
        let released = {
            let mut pools = pools();
            let pool = &mut pools[kind as usize];
            let growth = pool.growth;
            pool.heaps
                .iter_mut()
                .find(|h| h.as_ref().is_some_and(|h| trim_card_spare(growth, h.empty(), h.empty_since, now, idle_ms)))
                .and_then(Option::take)
        };
        release(kind, released);
    }
}

/// How long a card heap stands wholly free before a sustained spill
/// releases it ([`trim_card_spares_now`]).
const SPILL_SPARE_IDLE_MS: u64 = 250;

/// The sustained WDDM spill guard's trim (`crate::cardmem::spill_guard`):
/// every card heap of placed buffers wholly free for [`SPILL_SPARE_IDLE_MS`]
/// goes back to the system at once, where [`trim_idle_card_spare`] gives back
/// one a frame after [`OVER_BUDGET_IDLE_MS`]. A heap is free only once every
/// buffer placed in it was destroyed, so nothing the GPU uses goes. Returns
/// the bytes released.
pub(crate) fn trim_card_spares_now() -> u64 {
    let now = crate::host::now_ms();
    let mut bytes = 0;
    for kind in CARD_KINDS {
        let released: Vec<Heap> = {
            let mut pools = pools();
            let pool = &mut pools[kind as usize];
            let growth = pool.growth;
            pool.heaps
                .iter_mut()
                .filter(|h| {
                    h.as_ref().is_some_and(|h| trim_card_spare(growth, h.empty(), h.empty_since, now, SPILL_SPARE_IDLE_MS))
                })
                .filter_map(Option::take)
                .collect()
        };
        for h in released {
            bytes += h.size;
            release(kind, Some(h));
        }
    }
    bytes
}

/// The heap kinds on the card.
const CARD_KINDS: [Kind; 3] = [Kind::Card, Kind::CardTilesFixed, Kind::CardGeometryTiles];

/// Whether the PC is short of RAM: commit or physical headroom under 2 GiB,
/// until both are back over 3 GiB (JamesCicada's #1675, VODKA v0.7.2). Read
/// by the adaptive mip limits (`crate::frame::mip_limits`).
static LOW_RAM: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

pub(crate) fn low_ram() -> bool {
    LOW_RAM.load(Ordering::Relaxed)
}

fn ram_pressure(previous: bool, headroom: Option<(u64, u64)>) -> bool {
    let Some((commit, physical)) = headroom else { return previous };
    commit.min(physical) < if previous { 3 << 30 } else { 2 << 30 }
}

/// Commit headroom (`ullAvailPageFile`) and free physical RAM.
fn ram_headroom() -> Option<(u64, u64)> {
    use windows_sys::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};
    let mut m = MEMORYSTATUSEX { dwLength: size_of::<MEMORYSTATUSEX>() as u32, ..Default::default() };
    // SAFETY: the length describes the writable structure.
    (unsafe { GlobalMemoryStatusEx(&mut m) } != 0).then_some((m.ullAvailPageFile, m.ullAvailPhys))
}

/// Once a second (the host's frame line): samples the PC's RAM headroom.
pub(crate) fn second() {
    let low = ram_pressure(low_ram(), ram_headroom());
    if LOW_RAM.swap(low, Ordering::Relaxed) != low {
        tracing::info!(low, "host memory: RAM headroom {}", if low { "low" } else { "recovered" });
    }
    // Idle GPU detile scratch arenas past the warm reserve go back to the
    // card heaps (all of them while the card is over its budget).
    crate::detile_gpu::trim_idle();
    // Idle pooled mip read buffers past their keep (`LARP_MIPS_READ_POOL`).
    crate::mips::trim_read_pool();
}

/// The piece a placed buffer lies in, given back when the host destroys the
/// buffer: private data of the buffer, a minimal COM object (its first
/// field the table of `IUnknown`'s three methods). Its bytes are counted in
/// `pool` (`crate::hostmem`) while it is taken.
#[repr(C)]
struct Piece {
    methods: &'static Methods,
    refs: AtomicU32,
    pool: crate::hostmem::Pool,
    kind: Kind,
    heap: usize,
    at: u64,
    len: u64,
}

#[repr(C)]
struct Methods {
    query: unsafe extern "system" fn(*mut c_void, *const GUID, *mut *mut c_void) -> HRESULT,
    add_ref: unsafe extern "system" fn(*mut c_void) -> u32,
    release: unsafe extern "system" fn(*mut c_void) -> u32,
}

static METHODS: Methods = Methods { query: Piece::query, add_ref: Piece::add_ref, release: Piece::release };

/// The key of a [`Piece`] in a buffer's private data.
const KEY: GUID = GUID::from_u128(0x8f3a_2c51_6d0b_4e7a_9c14_5b2e_71d8_a6f3);

impl Piece {
    unsafe extern "system" fn query(this: *mut c_void, iid: *const GUID, out: *mut *mut c_void) -> HRESULT {
        if out.is_null() {
            return windows::Win32::Foundation::E_POINTER;
        }
        // SAFETY: the caller's pointers; `this` is a live `Piece`.
        unsafe {
            if !iid.is_null() && *iid == IUnknown::IID {
                Piece::add_ref(this);
                *out = this;
                return windows::Win32::Foundation::S_OK;
            }
            *out = std::ptr::null_mut();
        }
        windows::Win32::Foundation::E_NOINTERFACE
    }

    unsafe extern "system" fn add_ref(this: *mut c_void) -> u32 {
        // SAFETY: a live `Piece`.
        unsafe { &*this.cast::<Piece>() }.refs.fetch_add(1, Ordering::Relaxed) + 1
    }

    unsafe extern "system" fn release(this: *mut c_void) -> u32 {
        // SAFETY: a live `Piece`.
        let left = unsafe { &*this.cast::<Piece>() }.refs.fetch_sub(1, Ordering::AcqRel) - 1;
        if left == 0 {
            // SAFETY: the last reference: made by `Box::into_raw` in `buffer`.
            let piece = unsafe { Box::from_raw(this.cast::<Piece>()) };
            crate::hostmem::piece_back(piece.pool, piece.kind.place(), piece.len);
            give(piece.kind, piece.heap, piece.at, piece.len);
        }
        left
    }
}

/// A buffer of `size` bytes of `kind` for `pool`, placed in a heap of ours,
/// starting in `state` with `flags`; `None` where it is too large for one
/// or no heap can be made (the caller makes a committed one, as before).
/// Its bytes are not zeroed.
#[track_caller]
pub(crate) fn buffer(
    device: &ID3D12Device,
    kind: Kind,
    pool: crate::hostmem::Pool,
    size: u64,
    state: D3D12_RESOURCE_STATES,
    flags: D3D12_RESOURCE_FLAGS,
) -> Option<ID3D12Resource> {
    let len = size.max(1).next_multiple_of(STEP);
    if len > MOST {
        return None;
    }
    let (heap, number, at) = take(device, kind, len)?;
    let desc = D3D12_RESOURCE_DESC {
        Dimension: D3D12_RESOURCE_DIMENSION_BUFFER,
        Width: size.max(1),
        Height: 1,
        DepthOrArraySize: 1,
        MipLevels: 1,
        SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
        Layout: D3D12_TEXTURE_LAYOUT_ROW_MAJOR,
        Flags: flags,
        ..Default::default()
    };
    let mut made: Option<ID3D12Resource> = None;
    // SAFETY: a heap of ours and a piece of it nothing else lies in.
    let placed = unsafe { device.CreatePlacedResource(&heap, at, &desc, state, None, &mut made) };
    let Some(buffer) = placed.as_ref().ok().and(made) else {
        give(kind, number, at, len);
        static SAID: std::sync::Once = std::sync::Once::new();
        SAID.call_once(|| {
            tracing::warn!(
                error = ?placed.err(),
                size,
                kind = kind as usize,
                "a buffer could not be placed in a heap of ours: committed instead (said once)"
            );
        });
        return None;
    };
    let piece = Box::into_raw(Box::new(Piece {
        methods: &METHODS,
        refs: AtomicU32::new(1),
        pool,
        kind,
        heap: number,
        at,
        len,
    }));
    // SAFETY: a COM object of ours, its first field its method table; the
    // `IUnknown` made here owns the reference it was made with.
    let unknown = unsafe { IUnknown::from_raw(piece.cast()) };
    // SAFETY: a plain call on a live buffer; the host takes a reference of
    // its own, and releases it when it destroys the buffer.
    if unsafe { buffer.SetPrivateDataInterface(&KEY, &unknown) }.is_err() {
        // The piece is given back when `unknown` goes, right here: keep it
        // out of the heap instead, so that nothing else is placed in it
        // while this buffer lives.
        std::mem::forget(unknown);
        COUNT[2].fetch_add(1, Ordering::Relaxed);
    }
    // Counted while taken; a lost piece stays counted, as it stays taken.
    crate::hostmem::piece(pool, kind.place(), len);
    COUNT[0].fetch_add(1, Ordering::Relaxed);
    Some(buffer)
}

/// A piece of a heap of ours with no buffer placed in it: memory that tiles of a reserved
/// resource are mapped to (`crate::sparse`). Counted in its pool (`crate::hostmem`) while it is
/// held, and given back when it is dropped: its holder drops it only once no tile is mapped to
/// it and no submission that may use it is running, so a piece is never another buffer's while
/// the card may reach it through a mapping.
/// A piece that was one buffer's is another's only in a later submission: D3D12 needs no
/// aliasing barrier there ("the synchronization definition of ExecuteCommandLists is equivalent
/// to an aliasing barrier", `CreatePlacedResource`), and a buffer needs no initialization.
pub(crate) struct Tiles {
    heap: ID3D12Heap,
    number: usize,
    at: u64,
    len: u64,
    kind: Kind,
    pool: crate::hostmem::Pool,
}

// SAFETY: D3D12 heaps are free-threaded.
unsafe impl Send for Tiles {}
// SAFETY: as above.
unsafe impl Sync for Tiles {}

impl Tiles {
    /// The heap it lies in.
    pub(crate) fn heap(&self) -> &ID3D12Heap {
        &self.heap
    }

    /// Its offset in the heap, in bytes (on 64 KiB, a tile's size).
    pub(crate) fn at(&self) -> u64 {
        self.at
    }
}

impl Drop for Tiles {
    fn drop(&mut self) {
        crate::hostmem::piece_back(self.pool, self.kind.place(), self.len);
        put_back(self.kind, self.number, self.at, self.len);
    }
}

/// The kind a chunk of `len` bytes for `pool` asked of `kind` is taken from: the card's
/// chunks of ray tracing (the structures' and positions' pool's, `crate::sparse`, which never
/// move) go to heaps of their own of [`FIXED_TILE_HEAP`] (LarpCity `#5692`); the rest as asked.
fn fixed_kind(kind: Kind, pool: crate::hostmem::Pool, len: u64) -> Kind {
    match kind {
        Kind::Card if matches!(pool, crate::hostmem::Pool::RayTracing) && len <= FIXED_TILE_HEAP => {
            Kind::CardTilesFixed
        }
        Kind::Card if matches!(pool, crate::hostmem::Pool::Geometry) && len == GEOMETRY_CHUNK => {
            Kind::CardGeometryTiles
        }
        kind => kind,
    }
}

/// A piece of `len` bytes (whole 64 KiB tiles, at most the largest piece a buffer is cut from)
/// of a heap of `kind` for `pool`, with no buffer in it; `None` where it is larger or no heap
/// has room and none can be made.
pub(crate) fn tiles(device: &ID3D12Device, kind: Kind, pool: crate::hostmem::Pool, len: u64) -> Option<Tiles> {
    if len == 0 || !len.is_multiple_of(STEP) || len > MOST {
        return None;
    }
    let kind = fixed_kind(kind, pool, len);
    let (heap, number, at) = take(device, kind, len)?;
    crate::hostmem::piece(pool, kind.place(), len);
    Some(Tiles { heap, number, at, len, kind, pool })
}

/// Asks for every live card heap at [`crate::residency::Priority::Critical`]
/// again (`crate::cardmem`, after the use went over the budget and came back),
/// so what the system moved to the PC's memory may come back.
pub(crate) fn repromote_card_heaps(device: &ID3D12Device) {
    // Collected first: the residency call stays outside the pools' lock.
    let heaps: Vec<ID3D12Heap> = {
        let pools = pools();
        CARD_KINDS
            .into_iter()
            .flat_map(|k| pools[k as usize].heaps.iter().flatten().map(|h| h.heap.clone()))
            .collect()
    };
    for heap in &heaps {
        crate::residency::set_heap(device, heap, crate::residency::Priority::Critical);
    }
}

/// For the line of `crate::made`: buffers placed and given back since the
/// start, pieces lost, heaps held, heaps released since the start.
pub(crate) fn counts() -> [u64; 5] {
    let heaps = pools().iter().map(|p| p.heaps.iter().flatten().count() as u64).sum();
    [
        COUNT[0].load(Ordering::Relaxed),
        COUNT[1].load(Ordering::Relaxed),
        COUNT[2].load(Ordering::Relaxed),
        heaps,
        COUNT[3].load(Ordering::Relaxed),
    ]
}

// ------------------------------------------------------------ heap ahead

// `LARP_HEAP_AHEAD=report|1` (off by default; unset, one cached load at a
// heap's making and at a cut that finds room).
//
// F1-stall-bus-alias: 35 of the 56 host calls of 20 ms+ were makes of a
// 128 MiB heap here (`take`'s slow path), 33 of them on the title's
// storage-read worker threads (24.9-367 ms each, 0.4 % on the processor),
// at the moment a pool ran out of room. `report`: every make on demand
// counted by kind and by the thread it fell on (frame threads, unnamed
// title threads, the layer's named threads), with its time. `1`: as
// report, and when a cut leaves a kind's heaps with under [`AHEAD_LOW`]
// free in all and no empty heap, the worker `larp-heap-ahead` (below
// normal priority) makes the next heap and installs it empty, so the take
// that would have made it finds room. A card heap is made ahead only while
// the card's use stays under its target with it (`crate::cardmem::may_grow`:
// it displaces no kept texture; refused, counted, the take makes it on
// demand as today). Empty heaps go by the module's rule (one spare a kind).
// Should be near 0 with `1`: makes on demand on title threads.

/// Free bytes of a kind's heaps under which the next is made ahead, at
/// least: the line is the kind's recent use over [`LEAD_MS`] (its peak rate,
/// decaying), between this and two heaps.
const AHEAD_LOW: u64 = 48 << 20;
/// How far ahead of its use a kind's room is kept: a heap's making took up
/// to 342 ms in F8 under the load's storage burst.
const LEAD_MS: u64 = 1_000;
/// A kind that grew twice within this long keeps two empty heaps.
const GREW_TWICE_MS: u64 = 60_000;

/// `LARP_HEAP_AHEAD_UPLOAD_MB` (default 1024, 256-8192): the upload heaps
/// are never released while they hold no more than this (`1`).
fn upload_bound() -> u64 {
    static B: std::sync::OnceLock<u64> = std::sync::OnceLock::new();
    *B.get_or_init(|| {
        std::env::var("LARP_HEAP_AHEAD_UPLOAD_MB")
            .ok()
            .and_then(|v| v.trim().parse::<u64>().ok())
            .unwrap_or(1024)
            .clamp(256, 8192)
            << 20
    })
}

/// `LARP_HEAP_AHEAD_UPLOAD_HEAPS` (default 4, 0-64): upload heaps made at
/// start by the worker, before the world (`1`), within the bound.
fn upload_stock() -> usize {
    static N: std::sync::OnceLock<usize> = std::sync::OnceLock::new();
    *N.get_or_init(|| {
        std::env::var("LARP_HEAP_AHEAD_UPLOAD_HEAPS").ok().and_then(|v| v.trim().parse::<usize>().ok()).unwrap_or(4).min(64)
    })
}

/// The small card-tiles-fixed reserve made ahead at start (`1`): two 4 MiB
/// heaps, enough for the ray tracing structures' and positions' first tiles.
const FIXED_TILE_RESERVE: usize = 2;

/// A make counts "in play" after this long since the first heap of any
/// kind (start-up, world load and warp come before).
const WARM_MS: u64 = 150_000;

/// Per kind: heaps held now, the most held at once (the high-water), the
/// most held after warm; bytes free in its heaps (idle) now and most.
static HELD: [AtomicU64; KINDS] = [const { AtomicU64::new(0) }; KINDS];
static HELD_MAX: [AtomicU64; KINDS] = [const { AtomicU64::new(0) }; KINDS];
static HELD_MAX_PLAY: [AtomicU64; KINDS] = [const { AtomicU64::new(0) }; KINDS];
static IDLE_MAX: [AtomicU64; KINDS] = [const { AtomicU64::new(0) }; KINDS];
/// Per kind, window and run: makes after warm, frames a make overlapped
/// (the frames from its start to its end), makes overlapping 2+ frames.
static PLAY: [[[AtomicU64; 3]; KINDS]; 2] = [const { [const { [const { AtomicU64::new(0) }; 3] }; KINDS] }; 2];

fn held_bytes(pool: &Pool) -> u64 {
    pool.heaps.iter().flatten().map(|h| h.size).sum()
}

fn warm() -> bool {
    ms_now() > WARM_MS
}

/// Under the lock, after a heap of `kind` is installed.
fn note_held(pool: &Pool, kind: Kind) {
    if ahead_mode() == 0 {
        return;
    }
    let n = pool.heaps.iter().flatten().count() as u64;
    let k = kind as usize;
    HELD[k].store(n, Ordering::Relaxed);
    HELD_MAX[k].fetch_max(n, Ordering::Relaxed);
    if warm() {
        HELD_MAX_PLAY[k].fetch_max(n, Ordering::Relaxed);
    }
}

/// A heap of `kind` was made, begun in frame `from` (now ended).
fn make_span(kind: Kind, from: u64) {
    let frames = crate::frame::current().saturating_sub(from) + 1;
    for w in &PLAY {
        let k = &w[kind as usize];
        if warm() {
            k[0].fetch_add(1, Ordering::Relaxed);
        }
        k[1].fetch_add(frames, Ordering::Relaxed);
        if frames >= 2 {
            k[2].fetch_add(1, Ordering::Relaxed);
        }
    }
}

/// Bytes cut per kind since the start (`1` only), its rate (bytes/s, the
/// peak decaying a tenth a tick), the worker's last look.
static CUT: [AtomicU64; KINDS] = [const { AtomicU64::new(0) }; KINDS];
static RATE: [AtomicU64; KINDS] = [const { AtomicU64::new(0) }; KINDS];
static RATE_PEAK: [AtomicU64; KINDS] = [const { AtomicU64::new(0) }; KINDS];
/// Per kind: when (ms) its last two heaps were made.
static GREW: Mutex<[[u64; 2]; KINDS]> = Mutex::new([[0; 2]; KINDS]);

/// The kind's line ([`AHEAD_LOW`]).
fn line(kind: Kind) -> u64 {
    let rate = RATE[kind as usize].load(Ordering::Relaxed);
    let h = heap_size_for(kind);
    (rate * LEAD_MS / 1000).clamp(AHEAD_LOW.min(h), 2 * h)
}

/// Empty heaps a kind keeps: two if it grew twice in [`GREW_TWICE_MS`] or
/// its line is past one heap, else one.
fn spares(kind: Kind) -> usize {
    let k = kind as usize;
    let [a, b] = GREW.lock().unwrap_or_else(|e| e.into_inner())[k];
    let now = ms_now();
    let twice = a != 0 && b != 0 && now.saturating_sub(a.min(b)) < GREW_TWICE_MS;
    if twice || RATE[k].load(Ordering::Relaxed) * LEAD_MS / 1000 > heap_size_for(kind) { 2 } else { 1 }
}

/// A heap of `kind` is being made (on demand or ahead): kept for [`spares`].
fn note_grown(kind: Kind) {
    let mut g = GREW.lock().unwrap_or_else(|e| e.into_inner());
    let k = &mut g[kind as usize];
    *k = [k[1], ms_now().max(1)];
}

/// Under the lock: whether `pool` of `kind` is short of room ahead.
fn short_of_room(pool: &Pool, kind: Kind) -> bool {
    let (free, empty) =
        pool.heaps.iter().flatten().fold((0u64, 0usize), |(f, e), h| (f + h.free_bytes, e + usize::from(h.empty())));
    free < line(kind) && empty < spares(kind)
}

/// One making of a kind's heap at a time (`1`).
static MAKING: Mutex<[bool; KINDS]> = Mutex::new([false; KINDS]);
static MADE_CV: std::sync::Condvar = std::sync::Condvar::new();

/// Held while making a heap of its kind.
struct MakingGuard(usize);
impl Drop for MakingGuard {
    fn drop(&mut self) {
        if self.0 < KINDS {
            MAKING.lock().unwrap_or_else(|e| e.into_inner())[self.0] = false;
            MADE_CV.notify_all();
        }
    }
}

/// `Some`: make it (no other making of `kind`). `None`: another making of
/// `kind` ended while this waited (at most a second): take again.
fn making_turn(kind: Kind) -> Option<MakingGuard> {
    let k = kind as usize;
    let mut m = MAKING.lock().unwrap_or_else(|e| e.into_inner());
    if !m[k] {
        m[k] = true;
        return Some(MakingGuard(k));
    }
    let began = std::time::Instant::now();
    while m[k] && began.elapsed() < std::time::Duration::from_secs(1) {
        m = MADE_CV.wait_timeout(m, std::time::Duration::from_millis(50)).unwrap_or_else(|e| e.into_inner()).0;
    }
    let ns = began.elapsed().as_nanos() as u64;
    if !AHEAD_WORKER.get() {
        ahead_add(kind, A_JOINED, 1);
        ahead_add(kind, A_JOINED + 1, ns);
    }
    if m[k] {
        // Still making after a second: this one makes its own (counted).
        ahead_add(kind, A_JOIN_GAVE_UP, 1);
        return Some(MakingGuard(usize::MAX));
    }
    None
}

/// Dedicated VRAM from which `LARP_HEAP_AHEAD` unset means `1`: on 16 GB
/// cards it took driving stutters (16 fps, 710 ms) to "10 card heaps made
/// ahead in 20.6 ms, 0 on demand"; 8 GB cards keep heaps made on demand so
/// they do not hold spare 128 MiB heaps.
const HEAP_AHEAD_AUTO_MIN_VRAM: u64 = 10 << 30;

/// The mode (`0` off, `1` report, `2` make ahead) for `LARP_HEAP_AHEAD`
/// `raw` and the host adapter's dedicated VRAM `vram`. `None` while it
/// cannot be told: unset and the host not made yet.
fn parse_ahead_mode(raw: Option<&str>, vram: Option<u64>) -> Option<u8> {
    match raw.map(str::trim).filter(|s| !s.is_empty()) {
        Some("report") => Some(1),
        Some("1") => Some(2),
        Some(_) => Some(0),
        None => vram.map(|v| if v >= HEAP_AHEAD_AUTO_MIN_VRAM { 2 } else { 0 }),
    }
}

fn ahead_mode() -> u8 {
    static M: std::sync::OnceLock<u8> = std::sync::OnceLock::new();
    if let Some(&m) = M.get() {
        return m;
    }
    let raw = std::env::var("LARP_HEAP_AHEAD").ok();
    let explicit = raw.as_deref().is_some_and(|s| !s.trim().is_empty());
    // Unset: decided by the adapter's VRAM once the host exists (`0` until
    // then, not kept, so it is never fixed at `0` for want of a host).
    let vram = (!explicit).then(crate::host::host_if_initialized).flatten().map(|h| h.adapter_memory());
    let Some(m) = parse_ahead_mode(raw.as_deref(), vram) else {
        return 0;
    };
    *M.get_or_init(|| {
        if m != 0 {
            let _ = ms_now(); // the clock of "after warm" starts here
            tracing::info!(
                "LARP_HEAP_AHEAD={}{}: makes of {} MiB heaps of placed buffers counted by kind and thread{}",
                if m == 1 { "report" } else { "1" },
                if explicit { "" } else { " (auto: >= 10 GiB VRAM)" },
                HEAP >> 20,
                if m == 2 {
                    format!(
                        "; the next heap made ahead on a worker when a kind's free room falls under its line (its use over {LEAD_MS} ms, {} MB to two heaps) with fewer empty heaps than its spares (two for a kind that grew twice in a minute); one making of a kind at a time (card heaps under the card target)",
                        AHEAD_LOW >> 20
                    )
                } else {
                    String::new()
                }
            );
            crate::stall::on_exit(|| ahead_line(true));
        }
        m
    })
}

/// The worker, started at the first take with `1` (it stocks the upload
/// kind at once).
fn ahead_start() {
    static START: std::sync::Once = std::sync::Once::new();
    START.call_once(|| {
        if let Err(e) = std::thread::Builder::new().name("larp-heap-ahead".into()).spawn(ahead_worker) {
            tracing::warn!(error = %e, "LARP_HEAP_AHEAD: no worker thread; heaps are made on demand as today");
        }
    });
}

/// Per kind: on demand on frame threads, unnamed title threads, named layer
/// threads (count, ns each), made ahead (count, ns), refused by the card's
/// target, wanted. Window [0] and run [1].
const A_FRAME: usize = 0;
const A_TITLE: usize = 2;
const A_LAYER: usize = 4;
const A_AHEAD: usize = 6;
const A_REFUSED: usize = 8;
const A_WANTED: usize = 9;
/// A heap made ahead released again while empty within [`FIGHT_S`] (by
/// `crate::memman`'s release of empty spares under RAM pressure): the two
/// would make and release heaps in turn, so heaps of that kind are not
/// made ahead for [`HOLD_S`]; and asks skipped while so held.
const A_FOUGHT: usize = 10;
const A_HELD: usize = 11;
/// Takes short of room that waited for another making of the kind (count,
/// ns), and those that gave up after a second and made their own.
const A_JOINED: usize = 12;
const A_JOIN_GAVE_UP: usize = 14;
const A_N: usize = 15;
const FIGHT_S: u64 = 10;
const HOLD_S: u64 = 30;
/// Per kind: the last heap made ahead (its raw pointer, 0 none) and when
/// (ms since the first), and the end of a hold (ms; 0 none).
static LAST_AHEAD: Mutex<[(usize, u64, u64); KINDS]> = Mutex::new([(0, 0, 0); KINDS]);

fn ms_now() -> u64 {
    static T0: std::sync::OnceLock<std::time::Instant> = std::sync::OnceLock::new();
    T0.get_or_init(std::time::Instant::now).elapsed().as_millis() as u64
}
static AHEAD_COUNTS: [[[AtomicU64; A_N]; KINDS]; 2] = [const { [const { [const { AtomicU64::new(0) }; A_N] }; KINDS] }; 2];
static AHEAD_LONGEST: [AtomicU64; 2] = [const { AtomicU64::new(0) }; 2];

fn ahead_add(kind: Kind, at: usize, n: u64) {
    for w in &AHEAD_COUNTS {
        w[kind as usize][at].fetch_add(n, Ordering::Relaxed);
    }
}

thread_local! {
    static AHEAD_WORKER: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// `take` made a heap of `kind` in `ns` (any thread; the worker's own are
/// counted by it).
fn ahead_made_on_demand(kind: Kind, ns: u64) {
    if AHEAD_WORKER.get() {
        return;
    }
    let at = if crate::hoststall::frame_thread() {
        A_FRAME
    } else if std::thread::current().name().is_none() {
        A_TITLE
    } else {
        A_LAYER
    };
    ahead_add(kind, at, 1);
    ahead_add(kind, at + 1, ns);
    for l in &AHEAD_LONGEST {
        l.fetch_max(ns, Ordering::Relaxed);
    }
}

static WANT: [std::sync::atomic::AtomicBool; KINDS] = [const { std::sync::atomic::AtomicBool::new(false) }; KINDS];
static WAKE_LOCK: Mutex<bool> = Mutex::new(false);
static WAKE: std::sync::Condvar = std::sync::Condvar::new();

fn ahead_want(kind: Kind) {
    if WANT[kind as usize].swap(true, Ordering::Relaxed) {
        return;
    }
    ahead_add(kind, A_WANTED, 1);
    ahead_start();
    *WAKE_LOCK.lock().unwrap_or_else(|e| e.into_inner()) = true;
    WAKE.notify_one();
}

fn ahead_worker() {
    AHEAD_WORKER.set(true);
    // SAFETY: a plain call on our own thread.
    unsafe {
        use windows::Win32::System::Threading::*;
        let _ = SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_BELOW_NORMAL);
    }
    upload_prestock();
    extra_prestock();
    let mut last = std::time::Instant::now();
    let mut last_cut = [0u64; KINDS];
    loop {
        {
            // Woken by a take short of room, else a look every 100 ms.
            let mut woken = WAKE_LOCK.lock().unwrap_or_else(|e| e.into_inner());
            if !*woken {
                woken = WAKE.wait_timeout(woken, std::time::Duration::from_millis(100)).unwrap_or_else(|e| e.into_inner()).0;
            }
            *woken = false;
        }
        // Each kind's use rate: the peak, decaying a tenth a look.
        let dt = last.elapsed().as_secs_f64().max(0.01);
        last = std::time::Instant::now();
        for k in 0..KINDS {
            let cut = CUT[k].load(Ordering::Relaxed);
            let now_rate = (cut.saturating_sub(last_cut[k]) as f64 / dt) as u64;
            last_cut[k] = cut;
            let r = RATE[k].load(Ordering::Relaxed);
            let r = now_rate.max(r - r / 10);
            RATE[k].store(r, Ordering::Relaxed);
            RATE_PEAK[k].fetch_max(r, Ordering::Relaxed);
        }
        for kind in [Kind::Card, Kind::Upload, Kind::ReadBack, Kind::Shared, Kind::CardTilesFixed, Kind::CardGeometryTiles] {
            // A kind in use is looked at whether asked or not (the line
            // moves with the rate); at most two heaps of it a look.
            let asked = WANT[kind as usize].swap(false, Ordering::Relaxed);
            let used = CUT[kind as usize].load(Ordering::Relaxed) != 0;
            if asked || used {
                for _ in 0..2 {
                    if !ahead_make(kind) {
                        break;
                    }
                }
            }
        }
    }
}

/// The worker: the next heap of `kind`, if its heaps are still short of
/// room; whether one was made.
fn ahead_make(kind: Kind) -> bool {
    let now = ms_now();
    let last = LAST_AHEAD.lock().unwrap_or_else(|e| e.into_inner())[kind as usize];
    if last.2 > now {
        ahead_add(kind, A_HELD, 1);
        return false;
    }
    {
        let pools = pools();
        let pool = &pools[kind as usize];
        if !pool.growth.allowed(crate::host::now_ms()) {
            return false;
        }
        // The last heap made ahead gone again soon after: released while
        // empty (a heap given back by its pieces is released only when
        // another stands empty, which is then not this ask): hold off.
        if last.0 != 0
            && now.saturating_sub(last.1) < FIGHT_S * 1000
            && !pool.heaps.iter().flatten().any(|h| h.heap.as_raw() as usize == last.0)
        {
            drop(pools);
            ahead_add(kind, A_FOUGHT, 1);
            let mut l = LAST_AHEAD.lock().unwrap_or_else(|e| e.into_inner());
            l[kind as usize] = (0, now, now + HOLD_S * 1000);
            static SAID: std::sync::Once = std::sync::Once::new();
            SAID.call_once(|| {
                tracing::info!(
                    "LARP_HEAP_AHEAD: a heap made ahead was released again while empty within {FIGHT_S} s (RAM release of spares); that kind is not made ahead for {HOLD_S} s at a time (said once)"
                );
            });
            return false;
        }
        if !short_of_room(pool, kind) {
            return false;
        }
    }
    let size = heap_size_for(kind);
    if kind.on_card() && !crate::cardmem::may_grow(size) {
        ahead_add(kind, A_REFUSED, 1);
        return false;
    }
    if kind == Kind::Upload && HELD[Kind::Upload as usize].load(Ordering::Relaxed) * size + size > upload_bound() {
        return false;
    }
    // A take of this kind making one now: that one serves.
    let _making = {
        let mut m = MAKING.lock().unwrap_or_else(|e| e.into_inner());
        if m[kind as usize] {
            return false;
        }
        m[kind as usize] = true;
        MakingGuard(kind as usize)
    };
    note_grown(kind);
    let Some(host) = crate::host::host() else { return false };
    let desc = heap_desc(kind, size);
    let mut heap: Option<ID3D12Heap> = None;
    let began = std::time::Instant::now();
    let from = crate::frame::current();
    // SAFETY: plain creation.
    let made = unsafe { host.device.CreateHeap(&desc, &mut heap) };
    make_span(kind, from);
    let Some(heap) = made.ok().and(heap) else { return false };
    ahead_add(kind, A_AHEAD, 1);
    ahead_add(kind, A_AHEAD + 1, began.elapsed().as_nanos() as u64);
    crate::made::at("heap of placed buffers", size);
    crate::hostmem::heap_of_pieces(kind.place(), size);
    crate::residency::set_heap(
        &host.device,
        &heap,
        if kind.on_card() { crate::residency::Priority::Critical } else { crate::residency::Priority::Low },
    );
    crate::host::name(&heap, || "a heap of placed buffers (made ahead)".into());
    let mut free = BTreeMap::new();
    free.insert(0, size);
    LAST_AHEAD.lock().unwrap_or_else(|e| e.into_inner())[kind as usize] = (heap.as_raw() as usize, now, 0);
    let made = Heap { heap, size, free, free_bytes: size, empty_since: Some(crate::host::now_ms()) };
    let mut pools = pools();
    let pool = &mut pools[kind as usize];
    match pool.heaps.iter().position(Option::is_none) {
        Some(i) => pool.heaps[i] = Some(made),
        None => pool.heaps.push(Some(made)),
    }
    note_held(pool, kind);
    true
}

/// The worker's start (`1`): the upload kind stocked with
/// [`upload_stock`] empty heaps, within its bound, before the world loads.
/// Made with the kind's making held, one at a time.
fn upload_prestock() {
    let want = upload_stock() as u64;
    let Some(host) = crate::host::host() else { return };
    for _ in 0..want {
        let held = {
            let pools = pools();
            held_bytes(&pools[Kind::Upload as usize])
        };
        if held / HEAP >= want || held + HEAP > upload_bound() {
            break;
        }
        let _making = {
            let mut m = MAKING.lock().unwrap_or_else(|e| e.into_inner());
            if m[Kind::Upload as usize] {
                break;
            }
            m[Kind::Upload as usize] = true;
            MakingGuard(Kind::Upload as usize)
        };
        let desc = heap_desc(Kind::Upload, HEAP);
        let mut heap: Option<ID3D12Heap> = None;
        let began = std::time::Instant::now();
        // SAFETY: plain creation.
        let made = unsafe { host.device.CreateHeap(&desc, &mut heap) };
        let Some(heap) = made.ok().and(heap) else { break };
        PRESTOCK.fetch_add(1, Ordering::Relaxed);
        PRESTOCK_NS.fetch_add(began.elapsed().as_nanos() as u64, Ordering::Relaxed);
        crate::made::at("heap of placed buffers", HEAP);
        crate::hostmem::heap_of_pieces(Kind::Upload.place(), HEAP);
        crate::host::name(&heap, || "a heap of placed buffers (upload, stocked at start)".into());
        let mut free = BTreeMap::new();
        free.insert(0, HEAP);
        let made = Heap { heap, size: HEAP, free, free_bytes: HEAP, empty_since: Some(crate::host::now_ms()) };
        let mut pools = pools();
        let pool = &mut pools[Kind::Upload as usize];
        match pool.heaps.iter().position(Option::is_none) {
            Some(i) => pool.heaps[i] = Some(made),
            None => pool.heaps.push(Some(made)),
        }
        note_held(pool, Kind::Upload);
    }
}

/// The worker's start (`1`): beyond the upload stock, one shared heap and a
/// small card-tiles-fixed reserve, made ahead so their first allocations do
/// not fall on a frame thread (F8: 18-23 ms). Gated on RAM headroom and, for
/// the reserve, the card's target: under pressure they are made on demand as
/// today.
fn extra_prestock() {
    if !extra_prestock_room(ram_headroom()) {
        return;
    }
    let Some(host) = crate::host::host() else { return };
    prestock_one(&host.device, Kind::Shared, heap_size_for(Kind::Shared));
    if card_room(crate::cardmem::figures(), fixed_tile_reserve_bytes()) {
        for _ in 0..FIXED_TILE_RESERVE {
            prestock_one(&host.device, Kind::CardTilesFixed, FIXED_TILE_HEAP);
        }
    }
}

/// Whether the PC has RAM headroom for the start-up extra prestock: commit
/// and physical both at least 2 GiB free. `None` (cannot sample): no.
fn extra_prestock_room(headroom: Option<(u64, u64)>) -> bool {
    headroom.is_some_and(|h| !ram_pressure(false, Some(h)))
}

/// Whether a card has `bytes` of headroom under its target for the start-up
/// fixed-tile reserve: with no figures (or a zero budget) it does; otherwise
/// the use plus `bytes` stays at or under the target.
fn card_room(figures: Option<crate::cardmem::Figures>, bytes: u64) -> bool {
    match figures {
        None => true,
        Some(f) => f.budget == 0 || f.used.saturating_add(bytes) <= f.target(),
    }
}

/// The card headroom the fixed-tile reserve needs: the whole reserve (two
/// heaps of [`FIXED_TILE_HEAP`]), not one heap.
fn fixed_tile_reserve_bytes() -> u64 {
    FIXED_TILE_HEAP.saturating_mul(FIXED_TILE_RESERVE as u64)
}

/// Makes one empty heap of `kind` (`size` bytes) and installs it, if its
/// kind can grow and none is being made; whether it was made.
fn prestock_one(device: &ID3D12Device, kind: Kind, size: u64) -> bool {
    {
        let pools = pools();
        if !pools[kind as usize].growth.allowed(crate::host::now_ms()) {
            return false;
        }
    }
    let _making = {
        let mut m = MAKING.lock().unwrap_or_else(|e| e.into_inner());
        if m[kind as usize] {
            return false;
        }
        m[kind as usize] = true;
        MakingGuard(kind as usize)
    };
    let desc = heap_desc(kind, size);
    let mut heap: Option<ID3D12Heap> = None;
    // SAFETY: plain creation.
    let made = unsafe { device.CreateHeap(&desc, &mut heap) };
    let Some(heap) = made.ok().and(heap) else { return false };
    crate::made::at("heap of placed buffers", size);
    crate::hostmem::heap_of_pieces(kind.place(), size);
    crate::residency::set_heap(
        device,
        &heap,
        if kind.on_card() { crate::residency::Priority::Critical } else { crate::residency::Priority::Low },
    );
    crate::host::name(&heap, || "a heap of placed buffers (stocked at start)".into());
    let mut free = BTreeMap::new();
    free.insert(0, size);
    let made = Heap { heap, size, free, free_bytes: size, empty_since: Some(crate::host::now_ms()) };
    let mut pools = pools();
    let pool = &mut pools[kind as usize];
    match pool.heaps.iter().position(Option::is_none) {
        Some(i) => pool.heaps[i] = Some(made),
        None => pool.heaps.push(Some(made)),
    }
    note_held(pool, kind);
    true
}

static PRESTOCK: AtomicU64 = AtomicU64::new(0);
static PRESTOCK_NS: AtomicU64 = AtomicU64::new(0);

/// Every 5 s (`crate::host`'s report) and at exit.
pub(crate) fn ahead_report() {
    if ahead_mode() != 0 {
        ahead_line(false);
    }
}

fn ahead_line(exit: bool) {
    let w = usize::from(exit);
    let get = |a: &AtomicU64| if exit { a.load(Ordering::Relaxed) } else { a.swap(0, Ordering::Relaxed) };
    const NAMES: [&str; KINDS] = ["card", "upload", "read-back", "shared", "card-tiles-fixed", "card-geometry-tiles"];
    let kinds = [Kind::Card, Kind::Upload, Kind::ReadBack, Kind::Shared, Kind::CardTilesFixed, Kind::CardGeometryTiles];
    // Free bytes in each kind's heaps (held idle), now.
    let idle_now: [u64; KINDS] = {
        let pools = pools();
        std::array::from_fn(|k| pools[k].heaps.iter().flatten().map(|h| h.free_bytes).sum())
    };
    for (k, i) in idle_now.iter().enumerate() {
        IDLE_MAX[k].fetch_max(*i, Ordering::Relaxed);
    }
    let mut parts = Vec::new();
    for (k, name) in NAMES.iter().enumerate() {
        let c: [u64; A_N] = std::array::from_fn(|i| get(&AHEAD_COUNTS[w][k][i]));
        if c.iter().all(|&x| x == 0) {
            continue;
        }
        let ms = |ns: u64| ns as f64 / 1e6;
        parts.push(format!(
            "{name}: on demand on frame threads {} ({:.1} ms), title threads {} ({:.1} ms), layer threads {} ({:.1} ms); \
             made ahead {} ({:.1} ms), refused by the card target {}, asked ahead {}, released again while empty within {FIGHT_S} s (then held {HOLD_S} s) {}, asks skipped while held {}; takes that waited for another making of the kind {} ({:.1} ms; gave up after 1 s and made their own {}); use rate now {:.0} MB/s (peak {:.0}), line {} MB, spares kept {}; heaps held now {} (high-water {}, after warm {}), \
             idle in them now {:.0} MB (most {:.0} MB); made after warm {} (aim 0 for upload), frames a make overlapped {}, \
             makes over 2+ frames {}",
            c[A_FRAME],
            ms(c[A_FRAME + 1]),
            c[A_TITLE],
            ms(c[A_TITLE + 1]),
            c[A_LAYER],
            ms(c[A_LAYER + 1]),
            c[A_AHEAD],
            ms(c[A_AHEAD + 1]),
            c[A_REFUSED],
            c[A_WANTED],
            c[A_FOUGHT],
            c[A_HELD],
            c[A_JOINED],
            ms(c[A_JOINED + 1]),
            c[A_JOIN_GAVE_UP],
            RATE[k].load(Ordering::Relaxed) as f64 / 1048576.0,
            RATE_PEAK[k].load(Ordering::Relaxed) as f64 / 1048576.0,
            line(kinds[k]) >> 20,
            spares(kinds[k]),
            HELD[k].load(Ordering::Relaxed),
            HELD_MAX[k].load(Ordering::Relaxed),
            HELD_MAX_PLAY[k].load(Ordering::Relaxed),
            idle_now[k] as f64 / 1048576.0,
            IDLE_MAX[k].load(Ordering::Relaxed) as f64 / 1048576.0,
            get(&PLAY[w][k][0]),
            get(&PLAY[w][k][1]),
            get(&PLAY[w][k][2]),
        ));
    }
    let longest = get(&AHEAD_LONGEST[w]);
    tracing::info!(
        "heap ahead (LARP_HEAP_AHEAD={}) {}: heaps of {} MiB {}; longest on demand {:.3} ms; upload heaps stocked at start {} ({:.1} ms), kept while held is at most {} MB",
        if ahead_mode() == 2 { "1" } else { "report" },
        if exit { "at exit, the whole run" } else { "the last 5 s" },
        HEAP >> 20,
        if parts.is_empty() { "none made".to_string() } else { parts.join("; ") },
        longest as f64 / 1e6,
        PRESTOCK.load(Ordering::Relaxed),
        PRESTOCK_NS.load(Ordering::Relaxed) as f64 / 1e6,
        upload_bound() >> 20
    );
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// A heap refused for memory (a card at its budget for a moment) holds
    /// growth back for a second, not for the session; any other refusal is
    /// for good, and stays so.
    #[test]
    fn transient_memory_pressure_does_not_disable_a_pool_for_the_session() {
        let oom = Some(HRESULT(crate::object::E_OUTOFMEMORY));
        let other = Some(HRESULT(0x8007_0057_u32 as i32)); // E_INVALIDARG
        let retry = Growth::Ready.failed(oom, 100);
        assert_eq!(retry, Growth::RetryAfter(100 + GROWTH_RETRY_MS));
        assert!(!retry.allowed(100 + GROWTH_RETRY_MS - 1));
        assert!(retry.allowed(100 + GROWTH_RETRY_MS));
        // Failing again while waiting moves the deadline on.
        assert_eq!(retry.failed(oom, 2_000), Growth::RetryAfter(2_000 + GROWTH_RETRY_MS));
        // Never overflows.
        assert_eq!(Growth::Ready.failed(oom, u64::MAX), Growth::RetryAfter(u64::MAX));
        // Anything else, or no code: committed from then on.
        assert_eq!(Growth::Ready.failed(other, 0), Growth::Unsupported);
        assert_eq!(Growth::Ready.failed(None, 0), Growth::Unsupported);
        assert_eq!(Growth::Unsupported.failed(oom, 0), Growth::Unsupported);
        assert!(!Growth::Unsupported.allowed(u64::MAX));
        assert!(Growth::Ready.allowed(0));
    }

    /// Only a spare free for the whole idle time, with the card at its
    /// target, is released.
    #[test]
    fn trim_requires_a_continuously_empty_spare_and_a_card_at_its_target() {
        assert!(!spare_idle(None, 10_000));
        assert!(!spare_idle(Some(6_000), 10_000));
        assert!(spare_idle(Some(5_000), 10_000));
        // A clock read before the age was set never underflows.
        assert!(!spare_idle(Some(10_000), 5_000));
        assert!(card_over_target(9 << 30, 9 << 30));
        assert!(!card_over_target((9 << 30) - 1, 9 << 30));
        assert!(!card_over_target(1, 0));
    }

    #[test]
    fn heap_ahead_mode_by_setting_and_vram() {
        const GIB: u64 = 1 << 30;
        // Explicit settings are obeyed whatever the card.
        for vram in [None, Some(8 * GIB), Some(16 * GIB)] {
            assert_eq!(parse_ahead_mode(Some("0"), vram), Some(0));
            assert_eq!(parse_ahead_mode(Some("off"), vram), Some(0));
            assert_eq!(parse_ahead_mode(Some("report"), vram), Some(1));
            assert_eq!(parse_ahead_mode(Some(" 1 "), vram), Some(2));
        }
        // Unset: by the adapter's VRAM, undecided before the host exists.
        assert_eq!(parse_ahead_mode(None, None), None);
        assert_eq!(parse_ahead_mode(Some(""), None), None);
        assert_eq!(parse_ahead_mode(None, Some(0)), Some(0));
        assert_eq!(parse_ahead_mode(None, Some(8 * GIB)), Some(0));
        assert_eq!(parse_ahead_mode(None, Some(HEAP_AHEAD_AUTO_MIN_VRAM - 1)), Some(0));
        assert_eq!(parse_ahead_mode(None, Some(HEAP_AHEAD_AUTO_MIN_VRAM)), Some(2));
        assert_eq!(parse_ahead_mode(Some("  "), Some(16 * GIB)), Some(2));
    }

    #[test]
    fn the_extra_prestock_wants_2_gib_of_commit_and_physical_headroom() {
        const GIB: u64 = 1 << 30;
        assert!(!extra_prestock_room(None), "cannot sample: no prestock");
        assert!(!extra_prestock_room(Some((GIB, 4 * GIB))), "commit under 2 GiB: no");
        assert!(!extra_prestock_room(Some((4 * GIB, GIB))), "physical under 2 GiB: no");
        assert!(extra_prestock_room(Some((2 * GIB, 2 * GIB))));
        assert!(extra_prestock_room(Some((3 * GIB, 4 * GIB))));
    }

    #[test]
    fn the_fixed_tile_reserve_needs_card_headroom_under_the_target() {
        const GIB: u64 = 1 << 30;
        let f = |budget, used| crate::cardmem::Figures { budget, system: budget, used };
        // No figures (or a zero budget): allowed.
        assert!(card_room(None, FIXED_TILE_HEAP));
        assert!(card_room(Some(f(0, 0)), FIXED_TILE_HEAP));
        // A 16 GiB card: the target is 15 GiB.
        assert_eq!(f(16 * GIB, 0).target(), 15 * GIB);
        assert!(card_room(Some(f(16 * GIB, 15 * GIB - FIXED_TILE_HEAP)), FIXED_TILE_HEAP));
        assert!(!card_room(Some(f(16 * GIB, 15 * GIB - FIXED_TILE_HEAP + 1)), FIXED_TILE_HEAP));
        assert!(!card_room(Some(f(16 * GIB, 15 * GIB)), FIXED_TILE_HEAP));
    }

    #[test]
    fn the_fixed_tile_reserve_checks_headroom_for_the_whole_reserve() {
        const GIB: u64 = 1 << 30;
        // The reserve is two 4 MiB heaps: the check must use all 8 MiB.
        assert_eq!(fixed_tile_reserve_bytes(), FIXED_TILE_HEAP * 2);
        let f = |budget, used| crate::cardmem::Figures { budget, system: budget, used };
        let reserve = fixed_tile_reserve_bytes();
        assert!(card_room(Some(f(16 * GIB, 15 * GIB - reserve)), reserve));
        // One MiB over the line refuses.
        assert!(!card_room(Some(f(16 * GIB, 15 * GIB - reserve + 1)), reserve));
        // A card with only one heap of headroom (4 MiB) must refuse: the
        // reserve is two heaps.
        assert!(!card_room(Some(f(16 * GIB, 15 * GIB - FIXED_TILE_HEAP)), reserve));
    }

    #[test]
    fn fixed_chunks_have_small_card_heaps_and_tight_cards_get_32mb_card_heaps() {
        assert!(Kind::CardTilesFixed.on_card() && Kind::CardGeometryTiles.on_card() && Kind::Card.on_card());
        assert!(!Kind::Upload.on_card() && !Kind::ReadBack.on_card() && !Kind::Shared.on_card());
        assert!(matches!(Kind::CardTilesFixed.place(), crate::hostmem::Place::Card));
        assert!(matches!(Kind::CardGeometryTiles.place(), crate::hostmem::Place::Card));
        assert_eq!(Kind::CardGeometryTiles as usize, KINDS - 1);
        assert_eq!(choose_heap_size(Kind::CardTilesFixed, 16 << 30), FIXED_TILE_HEAP);
        assert_eq!(choose_heap_size(Kind::CardTilesFixed, 6 << 30), FIXED_TILE_HEAP);
        assert_eq!(choose_heap_size(Kind::CardGeometryTiles, 8 << 30), GEOMETRY_TILE_HEAP_TIGHT);
        assert_eq!(choose_heap_size(Kind::CardGeometryTiles, 8 << 30), 16 << 20);
        assert_eq!(choose_heap_size(Kind::CardGeometryTiles, 16 << 30), GEOMETRY_TILE_HEAP);
        assert_eq!(choose_heap_size(Kind::CardGeometryTiles, 16 << 30), 32 << 20);
        assert_eq!(choose_heap_size(Kind::Card, 0), HEAP);
        assert_eq!(choose_heap_size(Kind::Card, 8 << 30), HEAP_TIGHT);
        assert_eq!(choose_heap_size(Kind::Card, HEAP_TIGHT_UNDER - 1), HEAP_TIGHT);
        assert_eq!(choose_heap_size(Kind::Card, HEAP_TIGHT_UNDER), HEAP);
        assert_eq!(choose_heap_size(Kind::Card, 16 << 30), HEAP);
        assert_eq!(choose_heap_size(Kind::Upload, 6 << 30), HEAP);
        assert!(FIXED_TILE_HEAP < HEAP_TIGHT && FIXED_TILE_HEAP.is_multiple_of(STEP));
        assert!(FIXED_TILE_HEAP >= 4 * (1 << 20));
        assert_eq!(fixed_kind(Kind::Card, crate::hostmem::Pool::RayTracing, 1 << 20), Kind::CardTilesFixed);
        assert_eq!(fixed_kind(Kind::Card, crate::hostmem::Pool::RayTracing, 64 << 10), Kind::CardTilesFixed);
        assert_eq!(fixed_kind(Kind::Card, crate::hostmem::Pool::Geometry, 4 << 20), Kind::CardGeometryTiles);
        assert_eq!(fixed_kind(Kind::Card, crate::hostmem::Pool::Geometry, 8 << 20), Kind::Card);
        assert_eq!(fixed_kind(Kind::Card, crate::hostmem::Pool::RayTracing, 8 << 20), Kind::Card);
        assert_eq!(fixed_kind(Kind::Upload, crate::hostmem::Pool::RayTracing, 1 << 20), Kind::Upload);
    }

    /// Held by the tests that take card pieces on a real device and look at
    /// where they land, so that one does not take another's piece between a
    /// give-back and the take that expects it.
    pub(crate) static CARD_PIECES: Mutex<()> = Mutex::new(());

    /// A buffer object's uploaded copy (`crate::shadow`'s
    /// `Shadow::uploaded_copy`) as it asks for it: a card-heap piece in the
    /// copies' pool with unordered access, of the asked width, given back
    /// when the host destroys it and then taken by the next one; a copy past
    /// the largest piece is left to the caller, which commits it. Skipped
    /// without a D3D12 device.
    #[test]
    fn uploaded_copies_are_card_heap_pieces_up_to_the_largest() {
        use windows::Win32::Graphics::Direct3D::D3D_FEATURE_LEVEL_12_0;
        let _pieces = CARD_PIECES.lock().unwrap_or_else(|e| e.into_inner());
        let mut device: Option<ID3D12Device> = None;
        // SAFETY: plain device creation on the default adapter.
        if unsafe { D3D12CreateDevice(None, D3D_FEATURE_LEVEL_12_0, &mut device) }.is_err() {
            eprintln!("no D3D12 device: skipped");
            return;
        }
        let device = device.expect("a device");
        let copy = |size| {
            buffer(
                &device,
                Kind::Card,
                crate::hostmem::Pool::Copies,
                size,
                D3D12_RESOURCE_STATE_COMMON,
                D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS,
            )
        };
        for size in [STEP, 3 * STEP, MOST] {
            let placed = copy(size).expect("placed in a card heap");
            // SAFETY: a live buffer.
            let desc = unsafe { placed.GetDesc() };
            assert_eq!(desc.Width, size);
            assert!(desc.Flags.contains(D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS));
            // SAFETY: as above.
            let at = unsafe { placed.GetGPUVirtualAddress() };
            drop(placed);
            let again = copy(size).expect("placed again");
            // SAFETY: as above.
            assert_eq!(unsafe { again.GetGPUVirtualAddress() }, at, "the piece given back is taken again");
        }
        assert!(copy(MOST + STEP).is_none(), "past the largest piece: committed by the caller");
    }
}
