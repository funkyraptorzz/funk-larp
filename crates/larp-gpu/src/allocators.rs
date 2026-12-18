//! The host's command allocators, shared by the lists a thread records one
//! after another in a frame.
//!
//! D3D12's rules: an allocator backs any number of lists, but only one of
//! them may be recording at a time; it may be reset only once the card
//! runs no list recorded from it; a list may be reset onto any allocator of
//! its type once it is closed, its earlier submission still running or
//! not. Its memory grows with what is recorded and is reused, not given
//! back, at its reset.
//!
//! So an allocator is taken by a thread for the frame (`crate::queue`'s
//! presents) it is taken in, and every list that thread opens in that frame
//! records from it while no other list is recording from it (a second list
//! the thread has open at the same time takes a second allocator). Each
//! list opened on it holds a [`Lease`] until its recording is done with:
//! the list is opened again (its submission has finished by then), given
//! back once its flight has landed, or dropped. When the frame has moved on
//! and every lease is back, the allocator is reset and kept for the next
//! thread that needs one. The lists the card may still run hold their
//! leases, and only those: that is what keeps an allocator from being reset
//! under them, whichever thread recorded, submitted or landed them.

use std::cell::RefCell;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering::Relaxed};
use std::sync::{Arc, Mutex, OnceLock, Weak};

use windows::Win32::Graphics::Direct3D12::*;

/// The kinds of allocator: for direct lists, for the copy queue's, and for
/// compute lists (host queue `crate::queues::COMPUTE` with
/// `crate::queues::async_compute`; a list is reset only onto an allocator
/// of its own type).
pub(crate) const DIRECT: usize = 0;
pub(crate) const COPY: usize = 1;
pub(crate) const COMPUTE: usize = 2;
const KINDS: [D3D12_COMMAND_LIST_TYPE; 3] =
    [D3D12_COMMAND_LIST_TYPE_DIRECT, D3D12_COMMAND_LIST_TYPE_COPY, D3D12_COMMAND_LIST_TYPE_COMPUTE];

/// One allocator and what it is used for.
struct Pooled {
    allocator: ID3D12CommandAllocator,
    kind: usize,
    home: Weak<Home<Arc<Pooled>>>,
    state: Mutex<State>,
}

// SAFETY: D3D12 allocators may be used from any thread; every use of this
// one (a list opened on it, its reset) is claimed under `state` first, so
// two threads never use it at once.
unsafe impl Send for Pooled {}
// SAFETY: as above.
unsafe impl Sync for Pooled {}

#[derive(Default)]
struct State {
    /// Leases out: lists recorded from it since its reset whose recording
    /// is not done with.
    leases: u32,
    /// One of those lists is recording.
    recording: bool,
    /// In a thread's allocators for the frame ([`Taken`]): lists may still
    /// be opened on it.
    taken: bool,
    /// The last frame a list was opened on it, for the counts.
    frame: u64,
    /// Lists recorded on it since its last reset ([`trim_on`]'s spike check).
    lists_since_reset: u32,
}

impl Drop for Pooled {
    fn drop(&mut self) {
        COUNTS[ALIVE].fetch_sub(1, Relaxed);
    }
}

/// What a list holds of the allocator it was opened on, until its recording
/// is done with: dropped, it gives the allocator back.
pub(crate) struct Lease {
    pooled: Arc<Pooled>,
    /// The list is recording (opened and not closed yet).
    recording: AtomicBool,
}

impl Lease {
    /// The list was closed: the allocator may take another list.
    pub(crate) fn closed(&self) {
        if self.recording.swap(false, Relaxed) {
            lock(&self.pooled).recording = false;
        }
    }
}

impl Drop for Lease {
    fn drop(&mut self) {
        let mut state = lock(&self.pooled);
        if *self.recording.get_mut() {
            state.recording = false;
        }
        state.leases -= 1;
        if state.leases == 0 && !state.taken {
            drop(state);
            free(self.pooled.clone());
        }
    }
}

fn lock(pooled: &Pooled) -> std::sync::MutexGuard<'_, State> {
    pooled.state.lock().unwrap_or_else(|e| e.into_inner())
}

/// Allocators reset, with no list recorded from them, by kind.
static FREE: Mutex<[Vec<Arc<Pooled>>; 3]> = Mutex::new([Vec::new(), Vec::new(), Vec::new()]);

/// Free allocator stacks owned by one recording thread. The final lease may
/// return on another thread, so each kind has its own lock.
struct Home<T> {
    free: [Mutex<Vec<T>>; 3],
    counts: &'static [AtomicUsize; 3],
}

impl<T> Home<T> {
    fn new(counts: &'static [AtomicUsize; 3]) -> Self {
        Self {
            free: Default::default(),
            counts,
        }
    }

    fn pop(&self, kind: usize) -> Option<T> {
        let mut free = self.free[kind].lock().unwrap_or_else(|e| e.into_inner());
        let item = free.pop()?;
        self.counts[kind].fetch_sub(1, Relaxed);
        Some(item)
    }

    fn push(&self, kind: usize, item: T, cap: Option<usize>) {
        let mut free = self.free[kind].lock().unwrap_or_else(|e| e.into_inner());
        let count = &self.counts[kind];
        if let Some(cap) = cap {
            if count
                .fetch_update(Relaxed, Relaxed, |n| (n < cap).then(|| n + 1))
                .is_err()
            {
                return;
            }
        } else {
            count.fetch_add(1, Relaxed);
        }
        free.push(item);
    }
}

impl<T> Drop for Home<T> {
    fn drop(&mut self) {
        for (stack, count) in self.free.iter_mut().zip(self.counts) {
            let free = stack.get_mut().unwrap_or_else(|e| e.into_inner());
            count.fetch_sub(free.len(), Relaxed);
        }
    }
}

static HOME_FREE_COUNT: [AtomicUsize; 3] = [const { AtomicUsize::new(0) }; 3];

fn allocator_affine_on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| pool_flag("LARP_ALLOCATOR_AFFINE"))
}

fn allocator_pool_opt_on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| pool_flag("LARP_ALLOCATOR_POOL_OPT"))
}

fn pool_flag(name: &str) -> bool {
    !std::env::var(name).is_ok_and(|v| {
        ["0", "false", "off", "no"]
            .iter()
            .any(|off| v.trim().eq_ignore_ascii_case(off))
    })
}

/// `LARP_ALLOCATOR_TRIM=1` (an A/B, off): an allocator that had more than [`SPIKE_LISTS`] lists since its
/// reset, or one past [`FREE_CAP`] kept of its kind, is released instead of kept, so the driver gives back the
/// memory it grew to at a loading spike (kept, it holds its peak for good). From LarpCeption v2 (REA,
/// GPL-3.0-or-later): its allocator trim with its Wave 5A-1 thresholds (512 and 96, past which the 8 recording
/// workers stopped making and releasing allocators every frame); measured with it, -1.8 GB of shared memory.
fn trim_on() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| {
        let on = std::env::var("LARP_ALLOCATOR_TRIM")
            .is_ok_and(|v| matches!(v.trim(), "1" | "on" | "true" | "yes"));
        if on {
            let (spike_lists, free_cap) = trim_limits(allocator_pool_opt_on());
            tracing::info!(
                spike_lists,
                free_cap,
                "command allocators: spiked and surplus ones released (LARP_ALLOCATOR_TRIM)"
            );
        }
        on
    })
}
const SPIKE_LISTS: u32 = 512;
const FREE_CAP: usize = 96;
const LEGACY_SPIKE_LISTS: u32 = 64;
const LEGACY_FREE_CAP: usize = 24;

/// Whether a reset allocator that took `lists` lists since its last reset, with `kept` of its kind
/// already free, is released rather than kept ([`trim_on`]).
fn trim_limits(optimized: bool) -> (u32, usize) {
    if optimized {
        (SPIKE_LISTS, FREE_CAP)
    } else {
        (LEGACY_SPIKE_LISTS, LEGACY_FREE_CAP)
    }
}

/// Resets an allocator no lease and no thread holds and keeps it for reuse.
/// (Nothing else can reach it: no thread takes it, no list is on it.) With [`trim_on`], a spiked one or one
/// past the cap is released instead.
fn free(pooled: Arc<Pooled>) {
    let home = if allocator_affine_on() {
        let Some(home) = pooled.home.upgrade() else {
            return;
        };
        Some(home)
    } else {
        None
    };
    let (spike_lists, free_cap) = trim_limits(allocator_pool_opt_on());
    let lists = std::mem::take(&mut lock(&pooled).lists_since_reset);
    let trim = trim_on();
    if trim && lists > spike_lists {
        return;
    }
    // SAFETY: every list recorded from it since its reset gave its lease
    // back: none is recording, and none the card may still run.
    if let Err(e) = unsafe { pooled.allocator.Reset() } {
        crate::host::fail(format_args!("a command allocator did not reset ({e})"));
    }
    COUNTS[RESET].fetch_add(1, Relaxed);
    let kind = pooled.kind;
    if let Some(home) = home {
        home.push(kind, pooled, trim.then_some(free_cap));
        return;
    }
    let mut free = FREE.lock().unwrap_or_else(|e| e.into_inner());
    if trim && free[kind].len() >= free_cap {
        drop(free);
        drop(pooled);
        return;
    }
    free[kind].push(pooled);
}

/// A thread's allocators for the frame, by kind.
struct Taken {
    frame: u64,
    by_kind: [Vec<Arc<Pooled>>; 3],
    home: Option<Arc<Home<Arc<Pooled>>>>,
}

fn drain_preserving_capacity<T>(items: &mut Vec<T>, mut consume: impl FnMut(T)) {
    for item in items.drain(..) {
        consume(item);
    }
}

#[cfg(test)]
mod tests {
    use super::{
        COMPUTE, DIRECT, FREE_CAP, Home, SPIKE_LISTS, drain_preserving_capacity, trim_limits,
    };
    use std::sync::{
        Arc,
        atomic::{AtomicUsize, Ordering::Relaxed},
    };

    #[test]
    fn affine_pools_keep_kinds_separate_and_enforce_shared_trim_cap() {
        static COUNTS: [AtomicUsize; 3] = [const { AtomicUsize::new(0) }; 3];
        let first = Arc::new(Home::new(&COUNTS));
        let weak = Arc::downgrade(&first);
        let second = Home::new(&COUNTS);
        std::thread::spawn(move || {
            let home = weak.upgrade().unwrap();
            home.push(DIRECT, 1, Some(1));
            home.push(COMPUTE, 2, Some(1));
        })
        .join()
        .unwrap();

        second.push(DIRECT, 3, Some(1));
        assert_eq!(second.pop(DIRECT), None);
        assert_eq!(first.pop(DIRECT), Some(1));
        second.push(DIRECT, 3, Some(1));
        assert_eq!(second.pop(DIRECT), Some(3));

        let weak = Arc::downgrade(&first);
        drop(first);
        assert!(weak.upgrade().is_none());
        assert_eq!(COUNTS[COMPUTE].load(Relaxed), 0);
        assert_eq!(trim_limits(true), (SPIKE_LISTS, FREE_CAP));
        assert_eq!(trim_limits(false), (64, 24));
    }

    #[test]
    fn draining_allocators_keeps_the_per_kind_vector_allocation() {
        let mut allocators = Vec::with_capacity(8);
        allocators.extend([1, 2, 3]);
        let allocation = allocators.as_ptr();
        let capacity = allocators.capacity();
        let mut released = Vec::new();

        drain_preserving_capacity(&mut allocators, |allocator| released.push(allocator));

        assert_eq!(released, [1, 2, 3]);
        assert!(allocators.is_empty());
        assert_eq!(allocators.as_ptr(), allocation);
        assert_eq!(allocators.capacity(), capacity);
    }
}

impl Taken {
    /// The frame moved on (or the thread ends): its allocators take no
    /// more lists, and those with no lease out are reset.
    fn let_go(&mut self) {
        for kind in &mut self.by_kind {
            drain_preserving_capacity(kind, |pooled| {
                let mut state = lock(&pooled);
                state.taken = false;
                if state.leases == 0 {
                    drop(state);
                    free(pooled);
                }
            });
        }
    }
}

impl Drop for Taken {
    fn drop(&mut self) {
        drop(self.home.take());
        self.let_go();
    }
}

thread_local! {
    static TAKEN: RefCell<Taken> = const { RefCell::new(Taken { frame: 0, by_kind: [Vec::new(), Vec::new(), Vec::new()], home: None }) };
}

/// Opens a list on an allocator of `kind` of this thread's (`with` resets a
/// list onto it, or makes one on it): the lease it holds, and what `with`
/// gave.
fn open_with<T>(
    kind: usize,
    with: impl FnOnce(&ID3D12CommandAllocator) -> windows::core::Result<T>,
) -> windows::core::Result<(Lease, T)> {
    let frame = crate::queue::presented();
    let pooled = TAKEN
        .try_with(|taken| -> windows::core::Result<Arc<Pooled>> {
            let mut taken = taken.borrow_mut();
            if taken.frame != frame {
                taken.let_go();
                taken.frame = frame;
            }
            let found = taken.by_kind[kind].iter().find(|p| claim(p, frame)).cloned();
            match found {
                Some(p) => Ok(p),
                None => {
                    let home = allocator_affine_on().then(|| {
                        taken
                            .home
                            .get_or_insert_with(|| Arc::new(Home::new(&HOME_FREE_COUNT)))
                    });
                    let p = take(kind, true, home.as_deref())?;
                    claim(&p, frame);
                    taken.by_kind[kind].push(p.clone());
                    Ok(p)
                }
            }
        })
        .unwrap_or_else(|_| {
            // The thread is ending: one allocator for this list alone.
            let p = take(kind, false, None)?;
            claim(&p, frame);
            Ok(p)
        })?;
    let lease = Lease { pooled, recording: AtomicBool::new(true) };
    COUNTS[LISTS].fetch_add(1, Relaxed);
    let made = with(&lease.pooled.allocator)?;
    Ok((lease, made))
}

/// Claims `pooled` for a list to record on, if none is recording on it.
fn claim(pooled: &Pooled, frame: u64) -> bool {
    let mut state = lock(pooled);
    if state.recording {
        return false;
    }
    state.recording = true;
    state.leases += 1;
    state.lists_since_reset = state.lists_since_reset.saturating_add(1);
    if state.frame != frame {
        state.frame = frame;
        COUNTS[USED].fetch_add(1, Relaxed);
    }
    true
}

/// A reset allocator of `kind`, kept or made, taken by a thread (`taken`)
/// or by one list alone.
fn take(
    kind: usize,
    taken: bool,
    home: Option<&Arc<Home<Arc<Pooled>>>>,
) -> windows::core::Result<Arc<Pooled>> {
    let kept = if let Some(home) = home {
        home.pop(kind)
    } else if allocator_affine_on() {
        None
    } else {
        FREE.lock().unwrap_or_else(|e| e.into_inner())[kind].pop()
    };
    let pooled = match kept {
        Some(p) => p,
        None => {
            let Some(host) = crate::host::host() else {
                return Err(windows::core::Error::empty());
            };
            crate::made::at(
                if kind == COPY {
                    "copy command allocator"
                } else {
                    "command allocator"
                },
                0,
            );
            // SAFETY: plain object creation.
            let allocator: ID3D12CommandAllocator =
                unsafe { host.device.CreateCommandAllocator(KINDS[kind]) }?;
            COUNTS[ALIVE].fetch_add(1, Relaxed);
            Arc::new(Pooled {
                allocator,
                kind,
                home: home.map(Arc::downgrade).unwrap_or_default(),
                state: Mutex::default(),
            })
        }
    };
    lock(&pooled).taken = taken;
    Ok(pooled)
}

/// Opens the closed list `list`, of `kind`, for recording on one of this
/// thread's allocators: the lease it holds until its recording is done
/// with. The list's earlier submission need not have finished.
pub(crate) fn open(kind: usize, list: &ID3D12GraphicsCommandList) -> windows::core::Result<Lease> {
    // SAFETY: a closed list of ours, onto an allocator of its type no other
    // list is recording on.
    open_with(kind, |allocator| unsafe { list.Reset(allocator, None) }).map(|(lease, ())| lease)
}

/// A new list of `kind`, open for recording on one of this thread's
/// allocators, and its lease.
pub(crate) fn create(kind: usize, device: &ID3D12Device) -> windows::core::Result<(Lease, ID3D12GraphicsCommandList)> {
    // SAFETY: plain object creation, on an allocator of its type no other
    // list is recording on.
    open_with(kind, |allocator| unsafe { device.CreateCommandList(0, KINDS[kind], allocator, None) })
}

/// A new list of `kind`, closed, on no allocator ([`open`] opens it).
pub(crate) fn closed_list(kind: usize, device: &ID3D12Device) -> windows::core::Result<ID3D12GraphicsCommandList> {
    use windows::core::Interface;
    // SAFETY: plain object creation.
    unsafe { device.cast::<ID3D12Device4>()?.CreateCommandList1(0, KINDS[kind], D3D12_COMMAND_LIST_FLAG_NONE) }
}

const USED: usize = 0;
const RESET: usize = 1;
const LISTS: usize = 2;
const SKIPPED: usize = 3;
const ALIVE: usize = 4;
/// Since the last report: allocators a list was opened on in a frame
/// (counted once a frame each), allocator resets, lists opened on them,
/// host lists a submission did not send as they held nothing
/// ([`skipped`]); and allocators alive.
static COUNTS: [AtomicU64; 5] = [const { AtomicU64::new(0) }; 5];

/// A submission did not send a host list: it was given back with nothing
/// recorded since (a title list submitted again with no reset).
pub(crate) fn skipped() {
    COUNTS[SKIPPED].fetch_add(1, Relaxed);
}

/// Since the last report (diagnostics): untouched host lists skipped without
/// submission (`crate::host::HostList::untouched`: no draw, dispatch, copy,
/// clear, texture state, barrier, or bottom-of-pipe write).
#[cfg(feature = "diagnostics")]
static UNTOUCHED: AtomicU64 = AtomicU64::new(0);

/// An untouched host list with no work was skipped without submission (diagnostics).
#[cfg(feature = "diagnostics")]
pub(crate) fn skipped_untouched() {
    UNTOUCHED.fetch_add(1, Relaxed);
}

/// The report's line, per frame (every build, beside the host objects
/// made).
pub(crate) fn log(frames: f64) {
    let [used, reset, lists, skipped] =
        [USED, RESET, LISTS, SKIPPED].map(|i| COUNTS[i].swap(0, Relaxed));
    let free = if allocator_affine_on() {
        HOME_FREE_COUNT
            .iter()
            .map(|count| count.load(Relaxed))
            .sum::<usize>()
    } else {
        FREE.lock()
            .unwrap_or_else(|e| e.into_inner())
            .iter()
            .map(Vec::len)
            .sum::<usize>()
    };
    #[cfg(feature = "diagnostics")]
    let untouched = format!(
        "; host lists skipped as untouched (no work or barriers) {:.1}",
        UNTOUCHED.swap(0, Relaxed) as f64 / frames
    );
    #[cfg(not(feature = "diagnostics"))]
    let untouched = "";
    tracing::debug!(
        "command allocators a frame: {:.1} recorded into, {:.1} lists opened on them ({:.1} an allocator), {:.1} reset; \
         {} alive, {free} of them reset and free; host lists not sent as they held nothing {:.1}{untouched}",
        used as f64 / frames,
        lists as f64 / frames,
        lists as f64 / used.max(1) as f64,
        reset as f64 / frames,
        COUNTS[ALIVE].load(Relaxed),
        skipped as f64 / frames,
    );
}
