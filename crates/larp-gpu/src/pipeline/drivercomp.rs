//! Priority of the driver's own shader-compiler threads on NVIDIA
//! (`LARP_THROTTLE_NV_COMPILER`), ported from skuza-oss/vodka in its
//! final form (`abd2817` + `2d1dc51`, made opt-in by `9ac7af7`).
//!
//! D3D12 names its background compiler pool `D3D Background Thread`;
//! NVIDIA's driver also runs compile threads that start inside
//! `nvgpucomp64.dll`, and groups of three or more that start at one
//! address in `nvwgf2umx.dll`. Those threads are kept at
//! `THREAD_PRIORITY_NORMAL` while the layer builds pipelines in bulk
//! (the menu hold, the title's render-phase wait) and set to
//! `THREAD_PRIORITY_BELOW_NORMAL` in the world, so a late compile burst
//! does not take the cores the title's frame threads run on.
//!
//! On by default on a native NVIDIA host; `LARP_THROTTLE_NV_COMPILER=0`
//! turns it off, `=1` turns it on elsewhere. Vodka's opt-in form measured a
//! 3.9 s priority-inversion stall with it on: a title thread waiting inside
//! `CreateGraphicsPipelineState` on a compile the lowered threads do. Here
//! that cannot happen: a title thread that waits for a pipeline
//! ([`waited`]) raises the lowered compiler threads back to normal priority
//! at once, and they stay there while the wait lasts, before in-world
//! throttling resumes.
//!
//! Also the gate every pipeline creation passes right before the driver's
//! `Create*PipelineState` call ([`admit`]): bulk prewarm creations hold at
//! most their own share of the driver, so one a draw or dispatch asked for
//! never queues behind them.

use std::sync::atomic::{AtomicU8, AtomicU64, Ordering};
use std::sync::{Condvar, Mutex, MutexGuard, OnceLock};
use std::time::Instant;

/// NVIDIA's PCI vendor id, as a DXGI adapter's `VendorId`.
const NVIDIA: u32 = 0x10de;

/// `LARP_THROTTLE_NV_COMPILER`: `1`/`on`/`true`/`yes` turns it on,
/// `0`/`off`/`false`/`no` turns it off; anything else (or unset) leaves the
/// default ([`enabled`] on a native NVIDIA host).
fn parse(value: Option<&str>) -> Option<bool> {
    let value = value?.trim().to_ascii_lowercase();
    match value.as_str() {
        "1" | "on" | "true" | "yes" => Some(true),
        "0" | "off" | "false" | "no" => Some(false),
        _ => None,
    }
}

/// [`nvidia_host`]'s decision, pure for tests: a native NVIDIA host (not
/// under Wine, where vkd3d-proton compiles on its own threads, not the
/// driver's).
fn nvidia_host_for(vendor: u32, wine: bool) -> bool {
    !wine && vendor == NVIDIA
}

/// Whether the host adapter is a native NVIDIA one ([`nvidia_host_for`]):
/// the throttle's default, as only there do the driver's own compiler
/// threads exist.
fn nvidia_host() -> bool {
    nvidia_host_for(crate::host::host_vendor(), crate::host::on_wine())
}

/// [`on`]'s decision, pure for tests: opt-in only (`LARP_THROTTLE_NV_COMPILER=1`).
/// Defaulting off avoids periodic CreateToolhelp32Snapshot thread-table locks and
/// keeps in-world shader compiles at full speed.
fn enabled(setting: Option<bool>, _nvidia: bool) -> bool {
    setting.unwrap_or(false)
}

fn on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = enabled(
            parse(std::env::var("LARP_THROTTLE_NV_COMPILER").ok().as_deref()),
            nvidia_host(),
        );
        if on {
            tracing::info!(
                "pipelines (LARP_THROTTLE_NV_COMPILER on): the driver's shader compiler threads run below normal priority in the world"
            );
        } else {
            tracing::info!(
                "pipelines (LARP_THROTTLE_NV_COMPILER off): the driver's shader compiler threads keep their default priority"
            );
        }
        on
    })
}

/// UTF-16 of `D3D Background Thread`, the description D3D12 gives the
/// threads of its background compiler pool (followed by a number).
const D3D_BG: &[u16] = &[
    b'D' as u16, b'3' as u16, b'D' as u16, b' ' as u16, b'B' as u16, b'a' as u16, b'c' as u16, b'k' as u16,
    b'g' as u16, b'r' as u16, b'o' as u16, b'u' as u16, b'n' as u16, b'd' as u16, b' ' as u16, b'T' as u16,
    b'h' as u16, b'r' as u16, b'e' as u16, b'a' as u16, b'd' as u16,
];

/// Whether a thread description (UTF-16, without its NUL) names one of
/// D3D12's background compiler threads.
fn is_d3d_background(description: &[u16]) -> bool {
    description.starts_with(D3D_BG)
}

/// One thread of the process as [`targets`] sees it.
#[derive(Clone, Copy, Debug)]
struct Seen {
    tid: u32,
    /// Its description names it a D3D12 background compiler thread.
    d3d_background: bool,
    /// Its Win32 start address (0: not known).
    start: usize,
}

/// The threads to set: every D3D12 background compiler thread, every
/// thread that starts in `nvcomp` (`nvgpucomp64.dll`), and every group of
/// three or more that start at one address in `nvwgf` (`nvwgf2umx.dll`,
/// its compile pool; single threads there are the driver's other work).
fn targets(threads: &[Seen], nvcomp: Option<(usize, usize)>, nvwgf: Option<(usize, usize)>) -> Vec<u32> {
    let inside = |range: Option<(usize, usize)>, at: usize| range.is_some_and(|(lo, hi)| at >= lo && at < hi);
    let mut out = Vec::new();
    let mut by_start: Vec<(usize, u32)> = Vec::new();
    for t in threads {
        if t.d3d_background || (t.start != 0 && inside(nvcomp, t.start)) {
            out.push(t.tid);
        } else if t.start != 0 && inside(nvwgf, t.start) {
            by_start.push((t.start, t.tid));
        }
    }
    by_start.sort_unstable();
    for group in by_start.chunk_by(|a, b| a.0 == b.0) {
        if group.len() >= 3 {
            out.extend(group.iter().map(|&(_, tid)| tid));
        }
    }
    out
}

/// The state last set (`u8::MAX`: none) and when the threads were last
/// looked at: an unchanged state is looked at again at most every
/// [`RESWEEP_MS`], for threads the driver started since.
static LAST_STATE: AtomicU8 = AtomicU8::new(u8::MAX);
static LAST_SWEEP_MS: AtomicU64 = AtomicU64::new(0);
const RESWEEP_MS: u64 = 5_000;

/// Whether a sweep is due for `bulk` at `now_ms`, given the last state
/// set and the last sweep's time.
fn sweep_due(last_state: u8, last_ms: u64, bulk: bool, now_ms: u64) -> bool {
    last_state != u8::from(bulk) || now_ms.saturating_sub(last_ms) >= RESWEEP_MS
}

/// When a title thread last waited for a pipeline ([`waited`]); the
/// threads stay at normal priority for [`RESWEEP_MS`] after it.
static WAITED_MS: AtomicU64 = AtomicU64::new(u64::MAX);

/// The threads the last sweep set, for [`waited`] to raise again without
/// a new snapshot.
static TARGETS: Mutex<Vec<u32>> = Mutex::new(Vec::new());

fn now_ms() -> u64 {
    static START: OnceLock<Instant> = OnceLock::new();
    u64::try_from(START.get_or_init(Instant::now).elapsed().as_millis()).unwrap_or(u64::MAX)
}

/// Whether a title thread waited for a pipeline within [`RESWEEP_MS`] of
/// `now_ms` (`waited_ms`: when it last did; `u64::MAX`: never).
fn wait_recent(waited_ms: u64, now_ms: u64) -> bool {
    waited_ms != u64::MAX && now_ms.saturating_sub(waited_ms) < RESWEEP_MS
}

/// Whether [`sync`] should sweep for `bulk` at `now_ms`, given when a title
/// thread last waited for a pipeline (`waited_ms`, [`WAITED_MS`]), the
/// state last set (`last_state`) and the last sweep's time (`last_ms`): a
/// wait within [`RESWEEP_MS`] holds the threads at normal priority, so an
/// in-world (`bulk` false) sweep is skipped while one lasts, and the
/// throttling resumes once it has passed ([`sweep_due`]).
fn should_sweep(bulk: bool, waited_ms: u64, last_state: u8, last_ms: u64, now_ms: u64) -> bool {
    (bulk || !wait_recent(waited_ms, now_ms)) && sweep_due(last_state, last_ms, bulk, now_ms)
}

/// Sets the driver's compiler threads to normal priority (`bulk`) or below
/// normal (in the world). Nothing without `LARP_THROTTLE_NV_COMPILER`.
/// Not lowered within [`RESWEEP_MS`] of a title thread's wait for a
/// pipeline ([`waited`]). Takes a thread snapshot: called from the
/// pipeline workers and the layer's own waits, never a frame thread.
pub(super) fn sync(bulk: bool) {
    if !on() {
        return;
    }
    let now = now_ms();
    let last_state = LAST_STATE.load(Ordering::Relaxed);
    if !should_sweep(
        bulk,
        WAITED_MS.load(Ordering::Relaxed),
        last_state,
        LAST_SWEEP_MS.load(Ordering::Relaxed),
        now,
    ) {
        return;
    }
    LAST_SWEEP_MS.store(now, Ordering::Relaxed);
    LAST_STATE.store(u8::from(bulk), Ordering::Relaxed);
    sweep(bulk, last_state != u8::from(bulk));
}

/// Whether a title thread's wait ([`waited`]) must raise the threads the
/// last sweep set back to normal priority at once: only when that sweep
/// lowered them (state 0, in the world). Already normal (1) or never swept
/// ([`u8::MAX`]) needs nothing.
fn waited_raises(last_state: u8) -> bool {
    last_state == 0
}

/// A title thread waits for a pipeline a worker makes (`boost_maker`):
/// the driver's compiler threads that may be doing that compile go back to
/// normal priority at once (vodka's 3.9 s stall was this wait behind
/// lowered threads), with no snapshot - only the threads the last sweep
/// set - and stay there for [`RESWEEP_MS`].
pub(super) fn waited() {
    if !on() {
        return;
    }
    WAITED_MS.store(now_ms(), Ordering::Relaxed);
    if !waited_raises(LAST_STATE.swap(1, Ordering::Relaxed)) {
        return;
    }
    let tids = TARGETS.lock().unwrap_or_else(|e| e.into_inner()).clone();
    set_all(&tids, true);
}

/// Sets each thread of `tids` that still belongs to this process to normal
/// (`normal`) or below-normal priority; how many were set.
#[cfg(windows)]
fn set_all(tids: &[u32], normal: bool) -> usize {
    use windows_sys::Win32::Foundation::CloseHandle;
    use windows_sys::Win32::System::Threading::{
        GetCurrentProcessId, GetProcessIdOfThread, OpenThread, SetThreadPriority, THREAD_PRIORITY_BELOW_NORMAL,
        THREAD_PRIORITY_NORMAL, THREAD_QUERY_LIMITED_INFORMATION, THREAD_SET_LIMITED_INFORMATION,
    };
    let priority = if normal { THREAD_PRIORITY_NORMAL } else { THREAD_PRIORITY_BELOW_NORMAL };
    let mut set = 0;
    // SAFETY: plain calls on handles opened here and closed; a thread id
    // that left and was reused by another process is skipped.
    unsafe {
        let me = GetCurrentProcessId();
        for &tid in tids {
            let h = OpenThread(THREAD_SET_LIMITED_INFORMATION | THREAD_QUERY_LIMITED_INFORMATION, 0, tid);
            if h.is_null() {
                continue;
            }
            if GetProcessIdOfThread(h) == me && SetThreadPriority(h, priority) != 0 {
                set += 1;
            }
            CloseHandle(h);
        }
    }
    set
}

#[cfg(not(windows))]
fn set_all(_tids: &[u32], _normal: bool) -> usize {
    0
}

#[cfg(windows)]
fn sweep(bulk: bool, changed_state: bool) {
    use std::ffi::c_void;
    use windows_sys::Win32::Foundation::{CloseHandle, INVALID_HANDLE_VALUE, LocalFree};
    use windows_sys::Win32::System::Diagnostics::ToolHelp::{
        CreateToolhelp32Snapshot, TH32CS_SNAPTHREAD, THREADENTRY32, Thread32First, Thread32Next,
    };
    use windows_sys::Win32::System::LibraryLoader::GetModuleHandleA;
    use windows_sys::Win32::System::ProcessStatus::{GetModuleInformation, MODULEINFO};
    use windows_sys::Win32::System::Threading::{
        GetCurrentProcess, GetCurrentProcessId, GetThreadDescription, OpenThread, THREAD_QUERY_LIMITED_INFORMATION,
    };

    #[link(name = "ntdll", kind = "raw-dylib")]
    unsafe extern "system" {
        fn NtQueryInformationThread(thread: *mut c_void, class: u32, info: *mut c_void, len: u32, ret_len: *mut u32) -> i32;
    }
    /// `ThreadQuerySetWin32StartAddress`.
    const WIN32_START_ADDRESS: u32 = 9;

    let module_range = |name: &std::ffi::CStr| -> Option<(usize, usize)> {
        // SAFETY: looks up a module of our own process and reads its bounds
        // into a local.
        unsafe {
            let h = GetModuleHandleA(name.as_ptr().cast());
            if h.is_null() {
                return None;
            }
            let mut mi: MODULEINFO = std::mem::zeroed();
            if GetModuleInformation(GetCurrentProcess(), h, &mut mi, size_of::<MODULEINFO>() as u32) == 0 {
                return None;
            }
            let base = mi.lpBaseOfDll as usize;
            Some((base, base.saturating_add(mi.SizeOfImage as usize)))
        }
    };
    let nvcomp = module_range(c"nvgpucomp64.dll");
    let nvwgf = module_range(c"nvwgf2umx.dll");

    // SAFETY: a snapshot of the system's threads, walked into a local entry
    // of the size it is told, and closed.
    let tids: Vec<u32> = unsafe {
        let me = GetCurrentProcessId();
        let snap = CreateToolhelp32Snapshot(TH32CS_SNAPTHREAD, 0);
        if snap == INVALID_HANDLE_VALUE || snap.is_null() {
            return;
        }
        let mut tids = Vec::with_capacity(128);
        let mut entry: THREADENTRY32 = std::mem::zeroed();
        entry.dwSize = size_of::<THREADENTRY32>() as u32;
        let mut more = Thread32First(snap, &mut entry) != 0;
        while more {
            if entry.th32OwnerProcessID == me && entry.th32ThreadID != 0 {
                tids.push(entry.th32ThreadID);
            }
            entry.dwSize = size_of::<THREADENTRY32>() as u32;
            more = Thread32Next(snap, &mut entry) != 0;
        }
        CloseHandle(snap);
        tids
    };

    let mut seen = Vec::with_capacity(tids.len());
    for tid in tids {
        // SAFETY: a query-only handle to a thread of our own process, closed
        // below; the description is NUL-terminated and freed with LocalFree.
        unsafe {
            let h = OpenThread(THREAD_QUERY_LIMITED_INFORMATION, 0, tid);
            if h.is_null() {
                continue;
            }
            let mut text: *mut u16 = std::ptr::null_mut();
            let mut d3d_background = false;
            if GetThreadDescription(h, &mut text) >= 0 && !text.is_null() {
                let mut len = 0;
                while len < D3D_BG.len() && *text.add(len) != 0 {
                    len += 1;
                }
                d3d_background = is_d3d_background(std::slice::from_raw_parts(text, len));
                LocalFree(text.cast());
            }
            let mut start = 0usize;
            if !d3d_background
                && NtQueryInformationThread(h, WIN32_START_ADDRESS, (&raw mut start).cast(), size_of::<usize>() as u32, std::ptr::null_mut())
                    < 0
            {
                start = 0;
            }
            CloseHandle(h);
            seen.push(Seen { tid, d3d_background, start });
        }
    }
    let to_set = targets(&seen, nvcomp, nvwgf);
    if to_set.is_empty() {
        return;
    }
    // (A wait that came in during the snapshot keeps them up.)
    let set = set_all(&to_set, bulk || wait_recent(WAITED_MS.load(Ordering::Relaxed), now_ms()));
    *TARGETS.lock().unwrap_or_else(|e| e.into_inner()) = to_set;
    static LAST_SET: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    if set > 0 && (LAST_SET.swap(set, Ordering::Relaxed) != set || changed_state) {
        tracing::info!(
            threads = set,
            below_normal = !bulk,
            "pipelines (LARP_THROTTLE_NV_COMPILER): the driver's shader compiler threads' priority is set"
        );
    }
}

#[cfg(not(windows))]
fn sweep(_bulk: bool, _changed_state: bool) {}

/// Whether a draw or dispatch has asked for the pipeline being created: its
/// `Pending::asked` (`u64::MAX`: not yet), whose address also names the
/// creation to [`promote`] and [`abandon`].
#[derive(Clone, Copy)]
pub(crate) struct Demand<'a>(pub(super) &'a AtomicU64);

impl Demand<'_> {
    fn key(self) -> usize {
        std::ptr::from_ref(self.0) as usize
    }

    fn asked(self) -> bool {
        self.0.load(Ordering::Relaxed) != u64::MAX
    }
}

/// How many creations may be in the driver at once: of bulk ones, and of
/// all. What `total` has over `bulk` is reserved for the demanded ones.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Budget {
    bulk: usize,
    total: usize,
}

impl Budget {
    /// Before the workers start (and in tests without them).
    const UNLIMITED: Budget = Budget { bulk: usize::MAX, total: usize::MAX };

    /// The budget for `workers` pipeline workers. With a ceiling (`cap`, the
    /// native AMD compiler cap, or `asked`, `LARP_DRIVER_CONCURRENCY`, which
    /// never passes `cap`), an eighth of it, at least one slot, is reserved
    /// for demanded creations. Without one, bulk creations have a slot per
    /// worker, as many as they ever used, and demanded ones are not limited:
    /// a lower bulk share there is for `LARP_DRIVER_CONCURRENCY` to measure.
    fn new(workers: usize, cap: Option<usize>, asked: Option<usize>) -> Budget {
        let ceiling = match (asked, cap) {
            (Some(asked), Some(cap)) => Some(asked.min(cap)),
            (asked, cap) => asked.or(cap),
        };
        let Some(total) = ceiling.map(|n| n.max(1)) else {
            return Budget { bulk: workers.max(1), total: usize::MAX };
        };
        // (With one slot there is none to reserve: a demanded creation is
        // the next to have it.)
        let reserved = if total == 1 { 0 } else { total.div_ceil(8) };
        Budget { bulk: workers.clamp(1, total - reserved), total }
    }
}

/// `LARP_DRIVER_CONCURRENCY`: the most creations in the driver at once, 1 to
/// 64; anything else leaves the default ([`Budget::new`]).
fn parse_concurrency(value: Option<&str>) -> Option<usize> {
    let value = value?.trim();
    if value.is_empty() {
        return None;
    }
    match value.parse::<usize>() {
        Ok(n @ 1..=64) => Some(n),
        _ => {
            tracing::warn!(value, "LARP_DRIVER_CONCURRENCY: expected a number from 1 to 64, using the default");
            None
        }
    }
}

static BUDGET: OnceLock<Budget> = OnceLock::new();

/// Sets the gate's budget for `workers` pipeline workers, and the native AMD
/// compiler cap where it applies. Called once, before the first one starts.
pub(super) fn configure(workers: usize, cap: Option<usize>) {
    let asked = parse_concurrency(std::env::var("LARP_DRIVER_CONCURRENCY").ok().as_deref());
    let budget = *BUDGET.get_or_init(|| Budget::new(workers, cap, asked));
    tracing::info!(
        bulk = budget.bulk,
        total = (budget.total != usize::MAX).then_some(budget.total),
        "pipelines: creations in the driver at once (LARP_DRIVER_CONCURRENCY)"
    );
}

/// A creation waiting for the driver, or in it (`admitted`).
struct Entry {
    ticket: u64,
    key: usize,
    demanded: bool,
    admitted: bool,
}

struct Entries {
    next: u64,
    list: Vec<Entry>,
}

impl Entries {
    /// Whether the waiting `ticket` may enter the driver now. A demanded one
    /// needs only a free slot. A bulk one needs one of the bulk share, goes
    /// after every demanded one that waits, and with `yields` (the title is
    /// in play) also stays out while a demanded one is in the driver, whose
    /// process-wide lock it would contend for.
    fn admissible(&self, ticket: u64, budget: Budget, yields: bool) -> bool {
        let count = |f: fn(&Entry) -> bool| self.list.iter().filter(|e| f(e)).count();
        if count(|e| e.admitted) >= budget.total {
            return false;
        }
        if self.list.iter().any(|e| e.ticket == ticket && e.demanded) {
            return true;
        }
        count(|e| e.admitted && !e.demanded) < budget.bulk
            && count(|e| !e.admitted && e.demanded) == 0
            && !(yields && count(|e| e.admitted && e.demanded) > 0)
    }
}

/// The driver's admission gate ([`admit`]).
///
/// It cannot deadlock: a slot is held only for the driver's own call, whose
/// thread takes no other lock or translation of ours meanwhile, and whatever
/// keeps a creation out is one in the driver, or a demanded one that enters
/// first. Each that leaves wakes the waiting ones.
struct Gate {
    entries: Mutex<Entries>,
    changed: Condvar,
}

impl Gate {
    const fn new() -> Gate {
        Gate { entries: Mutex::new(Entries { next: 0, list: Vec::new() }), changed: Condvar::new() }
    }

    fn lock(&self) -> MutexGuard<'_, Entries> {
        self.entries.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Waits until the creation may enter the driver; it is in until the
    /// result drops.
    fn admit(&self, demand: Demand, budget: Budget, yields: impl Fn() -> bool) -> Admitted<'_> {
        let mut entries = self.lock();
        let ticket = entries.next;
        entries.next += 1;
        // Read under the lock: an ask from here on finds the entry ([`Gate::promote`]).
        entries.list.push(Entry { ticket, key: demand.key(), demanded: demand.asked(), admitted: false });
        let mut began = None;
        while !entries.admissible(ticket, budget, yields()) {
            began.get_or_insert_with(Instant::now);
            entries = self.changed.wait(entries).unwrap_or_else(|e| e.into_inner());
        }
        let mut demanded = false;
        if let Some(entry) = entries.list.iter_mut().find(|e| e.ticket == ticket) {
            entry.admitted = true;
            demanded = entry.demanded;
        }
        drop(entries);
        if let Some(began) = began {
            if demanded {
                // A bulk one may have waited only for this one to enter.
                self.changed.notify_all();
            }
            let [waits, us] = &WAITS[usize::from(demanded)];
            waits.fetch_add(1, Ordering::Relaxed);
            us.fetch_add(u64::try_from(began.elapsed().as_micros()).unwrap_or(u64::MAX), Ordering::Relaxed);
        }
        Admitted { gate: self, ticket }
    }

    /// A draw or dispatch asked for the pipeline (its `asked` is set
    /// already): its creation, if it waits here or is in the driver, counts
    /// as demanded from now on.
    fn promote(&self, key: usize) {
        let mut changed = false;
        for entry in self.lock().list.iter_mut().filter(|e| e.key == key && !e.demanded) {
            entry.demanded = true;
            changed = true;
        }
        if changed {
            self.changed.notify_all();
        }
    }

    fn remove(&self, gone: impl Fn(&Entry) -> bool) {
        self.lock().list.retain(|e| !gone(e));
        self.changed.notify_all();
    }
}

/// A creation in the driver: its slot is free again once this drops.
#[must_use]
pub(super) struct Admitted<'a> {
    gate: &'a Gate,
    ticket: u64,
}

impl Drop for Admitted<'_> {
    fn drop(&mut self) {
        self.gate.remove(|e| e.ticket == self.ticket);
    }
}

static GATE: Gate = Gate::new();

/// Creations that waited at the gate and their microseconds: bulk, demanded.
static WAITS: [[AtomicU64; 2]; 2] = [const { [const { AtomicU64::new(0) }; 2] }; 2];

/// [`WAITS`] for the log: how many waited and their milliseconds, of the
/// demanded creations or of the bulk ones.
pub(super) fn gate_waits(demanded: bool) -> (u64, u64) {
    let [waits, us] = &WAITS[usize::from(demanded)];
    (waits.load(Ordering::Relaxed), us.load(Ordering::Relaxed) / 1_000)
}

/// Waits for a slot in the driver, for a creation whose shaders are all
/// translated and described: take it right before `Create*PipelineState`
/// and drop it right after, never over a translation or a file.
pub(super) fn admit(demand: Demand) -> Admitted<'static> {
    let budget = BUDGET.get().copied().unwrap_or(Budget::UNLIMITED);
    GATE.admit(demand, budget, || !super::make::bulk_building())
}

/// A draw or dispatch asks for the pipeline ([`Gate::promote`]).
pub(super) fn promote(demand: Demand) {
    GATE.promote(demand.key());
}

/// The driver's compiler crashed under the pipeline's creation and its
/// thread is parked for good (`make::lost`): its slot is free again.
pub(super) fn abandon(demand: Demand) {
    GATE.remove(|e| e.key == demand.key());
}

#[cfg(test)]
mod tests {
    use super::*;

    const NO_ASK: u64 = u64::MAX;

    fn wait_until(what: &str, done: impl Fn() -> bool) {
        let began = Instant::now();
        while !done() {
            assert!(began.elapsed() < std::time::Duration::from_secs(20), "timed out: {what}");
            std::thread::yield_now();
        }
    }

    /// Creations in the driver, and waiting for it.
    fn counts(gate: &Gate) -> (usize, usize) {
        let entries = gate.lock();
        let admitted = entries.list.iter().filter(|e| e.admitted).count();
        (admitted, entries.list.len() - admitted)
    }

    #[test]
    fn the_budget_reserves_slots_under_a_ceiling_and_leaves_bulk_whole_without_one() {
        let b = |bulk, total| Budget { bulk, total };
        // No ceiling: every worker can be in the driver, demand is unlimited.
        assert_eq!(Budget::new(14, None, None), b(14, usize::MAX));
        assert_eq!(Budget::new(0, None, None), b(1, usize::MAX));
        // The AMD cap is for all together, one slot of it for demand.
        assert_eq!(Budget::new(8, Some(8), None), b(7, 8));
        // Fewer workers than the cap lose nothing.
        assert_eq!(Budget::new(4, Some(8), None), b(4, 8));
        // The override sets the ceiling, never above the AMD cap.
        assert_eq!(Budget::new(14, None, Some(12)), b(10, 12));
        assert_eq!(Budget::new(16, Some(8), Some(32)), b(7, 8));
        assert_eq!(Budget::new(8, Some(8), Some(2)), b(1, 2));
        assert_eq!(Budget::new(8, None, Some(1)), b(1, 1));
    }

    #[test]
    fn the_concurrency_override_takes_one_to_sixty_four() {
        for v in [None, Some(""), Some("0"), Some("65"), Some("-1"), Some("many")] {
            assert_eq!(parse_concurrency(v), None, "{v:?}");
        }
        assert_eq!(parse_concurrency(Some(" 1 ")), Some(1));
        assert_eq!(parse_concurrency(Some("64")), Some(64));
    }

    #[test]
    fn a_demanded_creation_enters_while_bulk_ones_fill_their_share() {
        let gate = Gate::new();
        let budget = Budget { bulk: 2, total: 3 };
        let bulk = [const { AtomicU64::new(NO_ASK) }; 3];
        let asked = AtomicU64::new(7);
        std::thread::scope(|s| {
            let first = gate.admit(Demand(&bulk[0]), budget, || false);
            let _second = gate.admit(Demand(&bulk[1]), budget, || false);
            let third = s.spawn(|| drop(gate.admit(Demand(&bulk[2]), budget, || false)));
            wait_until("the third bulk one waits", || counts(&gate) == (2, 1));
            // On this thread: would hang here if it waited behind bulk.
            let demanded = gate.admit(Demand(&asked), budget, || false);
            assert_eq!(counts(&gate), (3, 1));
            drop(demanded);
            // The reserved slot is not for bulk, free or not.
            assert_eq!(counts(&gate), (2, 1));
            drop(first);
            third.join().unwrap();
        });
        assert_eq!(counts(&gate), (0, 0));
    }

    #[test]
    fn a_freed_slot_goes_to_the_demanded_creation_first() {
        let gate = Gate::new();
        let budget = Budget { bulk: 1, total: 1 };
        let [held, bulk, asked] = [AtomicU64::new(NO_ASK), AtomicU64::new(NO_ASK), AtomicU64::new(1)];
        let order = Mutex::new(Vec::new());
        std::thread::scope(|s| {
            let slot = gate.admit(Demand(&held), budget, || false);
            for (name, ask, waiting) in [("bulk", &bulk, 1), ("demanded", &asked, 2)] {
                let (gate, order) = (&gate, &order);
                s.spawn(move || {
                    let _slot = gate.admit(Demand(ask), budget, || false);
                    order.lock().unwrap().push(name);
                });
                wait_until("it waits", || counts(gate) == (1, waiting));
            }
            drop(slot);
        });
        assert_eq!(*order.lock().unwrap(), ["demanded", "bulk"]);
    }

    #[test]
    fn an_ask_promotes_a_creation_that_waits_already() {
        let gate = Gate::new();
        let budget = Budget { bulk: 1, total: 2 };
        let [held, waiting] = [const { AtomicU64::new(NO_ASK) }; 2];
        std::thread::scope(|s| {
            let _slot = gate.admit(Demand(&held), budget, || false);
            let made = s.spawn(|| drop(gate.admit(Demand(&waiting), budget, || false)));
            wait_until("it waits", || counts(&gate) == (1, 1));
            waiting.store(3, Ordering::Relaxed);
            gate.promote(Demand(&waiting).key());
            // Into the reserved slot, with the bulk one still held.
            made.join().unwrap();
        });
    }

    #[test]
    fn in_play_bulk_stays_out_while_a_demanded_creation_is_in_the_driver() {
        let gate = Gate::new();
        let budget = Budget { bulk: 4, total: usize::MAX };
        let asked = AtomicU64::new(1);
        let [bulk, other] = [const { AtomicU64::new(NO_ASK) }; 2];
        std::thread::scope(|s| {
            let demanded = gate.admit(Demand(&asked), budget, || true);
            let made = s.spawn(|| drop(gate.admit(Demand(&bulk), budget, || true)));
            wait_until("bulk yields", || counts(&gate) == (1, 1));
            // While the title is held (a bulk build) it does not yield.
            drop(gate.admit(Demand(&other), budget, || false));
            drop(demanded);
            made.join().unwrap();
        });
        // One asked for once in the driver holds new bulk ones off too.
        let _inside = gate.admit(Demand(&other), budget, || true);
        assert!(gate.lock().admissible(u64::MAX, budget, true));
        gate.promote(Demand(&other).key());
        assert!(!gate.lock().admissible(u64::MAX, budget, true));
        assert!(gate.lock().admissible(u64::MAX, budget, false));
    }

    #[test]
    fn a_creation_whose_thread_crashed_gives_its_slot_back() {
        let gate = Gate::new();
        let budget = Budget { bulk: 1, total: 1 };
        let [crashed, next] = [const { AtomicU64::new(NO_ASK) }; 2];
        // Never dropped, as on a parked thread.
        std::mem::forget(gate.admit(Demand(&crashed), budget, || false));
        gate.remove(|e| e.key == Demand(&crashed).key());
        drop(gate.admit(Demand(&next), budget, || false));
        assert_eq!(counts(&gate), (0, 0));
    }

    #[test]
    fn mixed_creations_keep_to_the_budget_and_all_finish() {
        const THREADS: usize = 12;
        const EACH: usize = 200;
        let gate = Gate::new();
        let budget = Budget { bulk: 2, total: 3 };
        let finished = AtomicU64::new(0);
        std::thread::scope(|s| {
            for t in 0..THREADS {
                let (gate, finished) = (&gate, &finished);
                s.spawn(move || {
                    for n in 0..EACH {
                        let asked = AtomicU64::new(if (t + n) % 5 == 0 { 1 } else { NO_ASK });
                        let slot = gate.admit(Demand(&asked), budget, || n % 2 == 0);
                        {
                            let entries = gate.lock();
                            let inside = |bulk: bool| {
                                entries.list.iter().filter(|e| e.admitted && !(bulk && e.demanded)).count()
                            };
                            assert!(inside(false) <= budget.total);
                            assert!(inside(true) <= budget.bulk);
                        }
                        if n % 7 == 0 {
                            asked.store(2, Ordering::Relaxed);
                            gate.promote(Demand(&asked).key());
                        }
                        drop(slot);
                        finished.fetch_add(1, Ordering::Relaxed);
                    }
                });
            }
            wait_until("every creation finishes", || finished.load(Ordering::Relaxed) == (THREADS * EACH) as u64);
        });
        assert_eq!(counts(&gate), (0, 0));
    }

    fn utf16(s: &str) -> Vec<u16> {
        s.encode_utf16().collect()
    }

    #[test]
    fn parsing_has_off_on_and_unset() {
        for v in [None, Some(""), Some("2"), Some("below")] {
            assert_eq!(parse(v), None, "{v:?}");
        }
        for v in ["0", "off", " OFF ", "false", "no"] {
            assert_eq!(parse(Some(v)), Some(false), "{v}");
        }
        for v in ["1", "on", " ON ", "true", "yes"] {
            assert_eq!(parse(Some(v)), Some(true), "{v}");
        }
    }

    #[test]
    fn default_is_off_and_explicit_one_enables_it() {
        // Unset: off by default so in-world compiles run at full speed.
        assert!(!enabled(None, true));
        assert!(!enabled(None, false));
        // `LARP_THROTTLE_NV_COMPILER=0` keeps it disabled.
        assert!(!enabled(Some(false), true));
        // `=1` opts in on any host.
        assert!(enabled(Some(true), true));
        assert!(enabled(Some(true), false));
    }

    #[test]
    fn only_a_native_nvidia_host_defaults_on() {
        assert!(nvidia_host_for(NVIDIA, false));
        // Under Wine vkd3d-proton compiles, not the driver's threads.
        assert!(!nvidia_host_for(NVIDIA, true));
        assert!(!nvidia_host_for(0x1002, false));
        assert!(!nvidia_host_for(0x8086, false));
        assert!(!nvidia_host_for(0, false));
    }

    #[test]
    fn only_d3d_background_threads_match_the_description() {
        assert!(is_d3d_background(&utf16("D3D Background Thread")));
        assert!(is_d3d_background(&utf16("D3D Background Thread 7")));
        assert!(!is_d3d_background(&utf16("D3D Background")));
        assert!(!is_d3d_background(&utf16("larp-pipelines-0")));
        assert!(!is_d3d_background(&[]));
    }

    #[test]
    fn targets_take_d3d_threads_nvcomp_and_nvwgf_groups_of_three() {
        let nvcomp = Some((0x1000, 0x2000));
        let nvwgf = Some((0x8000, 0x9000));
        let t = |tid, d3d_background, start| Seen { tid, d3d_background, start };
        let threads = [
            t(1, true, 0),
            t(2, false, 0x1500),
            t(3, false, 0x8100),
            t(4, false, 0x8100),
            t(5, false, 0x8100),
            t(6, false, 0x8200),
            t(7, false, 0x8200),
            t(8, false, 0x3000),
            t(9, false, 0),
            t(10, false, 0x2000),
        ];
        let mut got = targets(&threads, nvcomp, nvwgf);
        got.sort_unstable();
        assert_eq!(got, [1, 2, 3, 4, 5]);
        // Without NVIDIA's modules only D3D12's own threads are taken.
        assert_eq!(targets(&threads, None, None), [1]);
    }

    #[test]
    fn a_sweep_is_due_on_a_change_or_after_the_interval() {
        assert!(sweep_due(u8::MAX, 0, false, 0));
        assert!(sweep_due(1, 100, false, 101));
        assert!(!sweep_due(0, 100, false, 100 + RESWEEP_MS - 1));
        assert!(sweep_due(0, 100, false, 100 + RESWEEP_MS));
    }

    #[test]
    fn a_recent_wait_keeps_the_threads_up() {
        assert!(!wait_recent(u64::MAX, 0));
        assert!(!wait_recent(u64::MAX, 1_000_000));
        assert!(wait_recent(100, 100));
        assert!(wait_recent(100, 100 + RESWEEP_MS - 1));
        assert!(!wait_recent(100, 100 + RESWEEP_MS));
    }

    #[test]
    fn a_wait_lifts_the_compiler_threads_and_throttling_resumes_after() {
        // Lowered in the world (state 0): a title thread's wait raises them at once.
        assert!(waited_raises(0));
        // Already normal (1) or never swept (u8::MAX): nothing to raise.
        assert!(!waited_raises(1));
        assert!(!waited_raises(u8::MAX));

        let waited = 10_000;
        let last_state = 0;
        let last_ms = 0;
        // While the wait is recent the in-world sweep is skipped, so the
        // threads stay at normal priority for the draw or dispatch.
        assert!(!should_sweep(false, waited, last_state, last_ms, waited));
        assert!(!should_sweep(false, waited, last_state, last_ms, waited + RESWEEP_MS - 1));
        // Once the wait has passed, the next in-world sweep lowers them again.
        assert!(should_sweep(false, waited, last_state, last_ms, waited + RESWEEP_MS));
        // Bulk (startup) sweeps even while a wait is recent: startup
        // compilation is never throttled.
        assert!(should_sweep(true, waited, last_state, last_ms, waited));
    }
}
