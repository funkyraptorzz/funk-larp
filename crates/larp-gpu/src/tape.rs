//! Compact 64-byte cache-aligned intermediate command tape and list-merge
//! planner (Tier 4.2 foundation). Title draws are recorded into a flat
//! `CommandTape` of fixed-size `TapeEntry` slots, then `plan_merges` collapses
//! the per-frame set of ~215 title lists into a small number of balanced,
//! barrier-respecting merged D3D12 command-list ranges.
//!
//! Live shadow-recording (`LARP_MERGED_LISTS=1`) records real PSO binds, root
//! signature binds, draws, dispatches, barriers, and list boundaries into a
//! per-thread `CommandTape` for elision-verification and merge-plan validation
//! before D3D12 replay emission.

use std::ops::Range;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::OnceLock;
use std::slice::Iter;

#[repr(u8)]
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum TapeOp {
    SetPso = 0,
    SetRootSig = 1,
    SetRootCbv = 2,
    SetRootConstants = 3,
    SetVertexBuffer = 4,
    SetIndexBuffer = 5,
    Draw = 6,
    DrawIndexed = 7,
    Dispatch = 8,
    Barrier = 9,
    ListBoundary = 10,
}

#[repr(C, align(64))]
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) struct TapeEntry {
    pub op: TapeOp,
    pad: [u8; 7],
    /// Primary handle/address/count. `SetPso`/`SetRootSig`: object handle;
    /// `SetRootCbv`/`SetRootConstants`: root parameter index; `SetVertexBuffer`:
    /// slot; `SetIndexBuffer`: GPU address; `Draw`/`DrawIndexed`: vertex/index
    /// count; `Dispatch`: group x.
    pub h0: u64,
    /// Secondary handle/address. `SetRootCbv`: GPU address; `SetRootConstants`:
    /// constant source address; `SetIndexBuffer`: format + size; `Draw`/
    /// `DrawIndexed`: instance count; `Dispatch`: group y.
    pub h1: u64,
    /// Tertiary args. `Draw`: start vertex / start instance; `DrawIndexed`:
    /// start index / base vertex / start instance; `Dispatch`: group z;
    /// `SetRootConstants`: dword count; `ListBoundary`: source list id.
    pub h2: u64,
    pub h3: u64,
    pub h4: u64,
    pub h5: u64,
    pub h6: u64,
}

const _: () = assert!(std::mem::size_of::<TapeEntry>() == 64);
const _: () = assert!(std::mem::align_of::<TapeEntry>() == 64);

impl TapeEntry {
    #[inline]
    pub(crate) fn new(op: TapeOp) -> Self {
        TapeEntry {
            op,
            pad: [0u8; 7],
            h0: 0,
            h1: 0,
            h2: 0,
            h3: 0,
            h4: 0,
            h5: 0,
            h6: 0,
        }
    }

    #[inline]
    pub(crate) fn with_handle(op: TapeOp, handle: u64) -> Self {
        let mut entry = Self::new(op);
        entry.h0 = handle;
        entry
    }
}

#[derive(Debug, Default)]
pub(crate) struct CommandTape {
    entries: Vec<TapeEntry>,
}

impl CommandTape {
    pub(crate) fn new() -> Self {
        CommandTape {
            entries: Vec::new(),
        }
    }

    pub(crate) fn with_capacity(capacity: usize) -> Self {
        CommandTape {
            entries: Vec::with_capacity(capacity),
        }
    }

    pub(crate) fn len(&self) -> usize {
        self.entries.len()
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    pub(crate) fn capacity(&self) -> usize {
        self.entries.capacity()
    }

    pub(crate) fn iter(&self) -> Iter<'_, TapeEntry> {
        self.entries.iter()
    }

    pub(crate) fn as_slice(&self) -> &[TapeEntry] {
        &self.entries
    }

    pub(crate) fn clear(&mut self) {
        self.entries.clear();
    }

    /// Record a draw (non-indexed).
    #[inline]
    pub(crate) fn record_draw(&mut self, count: u32, instances: u32, start: u32, start_instance: u32) {
        let mut e = TapeEntry::new(TapeOp::Draw);
        e.h0 = u64::from(count);
        e.h1 = u64::from(instances);
        e.h2 = (u64::from(start) << 32) | u64::from(start_instance);
        self.entries.push(e);
    }

    /// Record a draw-indexed.
    #[inline]
    pub(crate) fn record_draw_indexed(
        &mut self,
        indices: u32,
        instances: u32,
        first: u32,
        base: u32,
        first_instance: u32,
    ) {
        let mut e = TapeEntry::new(TapeOp::DrawIndexed);
        e.h0 = u64::from(indices);
        e.h1 = u64::from(instances);
        e.h2 = (u64::from(first) << 32) | u64::from(base);
        e.h3 = u64::from(first_instance);
        self.entries.push(e);
    }

    /// Record a dispatch.
    #[inline]
    pub(crate) fn record_dispatch(&mut self, x: u32, y: u32, z: u32) {
        let mut e = TapeEntry::new(TapeOp::Dispatch);
        e.h0 = u64::from(x);
        e.h1 = u64::from(y);
        e.h2 = u64::from(z);
        self.entries.push(e);
    }

    /// Record a barrier.
    #[inline]
    pub(crate) fn record_barrier(&mut self) {
        self.entries.push(TapeEntry::new(TapeOp::Barrier));
    }

    /// Record a list boundary with `list_id`.
    #[inline]
    pub(crate) fn record_list_boundary(&mut self, list_id: u64) {
        let mut e = TapeEntry::new(TapeOp::ListBoundary);
        e.h0 = list_id;
        self.entries.push(e);
    }

    /// Validate tape ordering & state invariants for a dry-run replay.
    ///
    /// Checks:
    /// - Tape is not empty (empty tape usually means recording didn't run).
    /// - Every `ListBoundary` has a non-zero list id.
    /// - No redundant consecutive `SetPso`/`SetRootSig` (same handle).
    pub(crate) fn replay_dry_run(&self) -> Result<(), String> {
        if self.entries.is_empty() {
            return Err("tape is empty".to_owned());
        }
        for (i, entry) in self.entries.iter().enumerate() {
            match entry.op {
                TapeOp::ListBoundary => {
                    if entry.h0 == 0 {
                        return Err(format!("entry {i}: ListBoundary with zero list id"));
                    }
                }
                TapeOp::SetPso | TapeOp::SetRootSig => {
                    if let Some(next) = self.entries.get(i + 1) {
                        if next.op == entry.op && next.h0 == entry.h0 {
                            return Err(format!(
                                "entry {i}: redundant consecutive {:?} (handle {:#x})",
                                entry.op, entry.h0
                            ));
                        }
                    }
                }
                _ => {}
            }
        }
        Ok(())
    }

    pub(crate) fn push(&mut self, entry: TapeEntry) {
        match entry.op {
            TapeOp::SetPso | TapeOp::SetRootSig => {
                if let Some(last) = self.entries.last() {
                    if last.op == entry.op && last.h0 == entry.h0 {
                        return;
                    }
                }
                self.entries.push(entry);
            }
            _ => self.entries.push(entry),
        }
    }

    #[inline]
    pub(crate) fn set_pso(&mut self, handle: u64) {
        self.push(TapeEntry::with_handle(TapeOp::SetPso, handle));
    }

    #[inline]
    pub(crate) fn set_root_sig(&mut self, handle: u64) {
        self.push(TapeEntry::with_handle(TapeOp::SetRootSig, handle));
    }
}

// ---------- LARP_MERGED_LISTS env-var gate ----------

/// Parse `LARP_MERGED_LISTS` env-var into a bool. Accepts "1", "true", "yes"
/// (case-insensitive); everything else is false.
#[inline]
pub(crate) fn parse_merged_lists_env(raw: Option<&str>) -> bool {
    raw.is_some_and(|v| {
        v.eq_ignore_ascii_case("1")
            || v.eq_ignore_ascii_case("true")
            || v.eq_ignore_ascii_case("yes")
    })
}

/// Whether merged-list shadow recording is enabled (`LARP_MERGED_LISTS=1`).
/// Uses `OnceLock` + `Relaxed` atomic so the first call pays one env lookup
/// and every subsequent call is a single relaxed atomic load.
#[inline]
pub(crate) fn merged_lists_enabled() -> bool {
    static ENABLED: OnceLock<AtomicBool> = OnceLock::new();
    ENABLED
        .get_or_init(|| {
            let on = parse_merged_lists_env(
                std::env::var_os("LARP_MERGED_LISTS")
                    .as_deref()
                    .and_then(|v| v.to_str()),
            );
            tracing::info!(
                "LARP_MERGED_LISTS={on}: command-tape shadow recording {}",
                if on { "ON" } else { "OFF" }
            );
            AtomicBool::new(on)
        })
        .load(Ordering::Relaxed)
}

// ---------- Live shadow-recording helpers (zero-overhead when off) ----------

thread_local! {
    /// Per-thread live shadow-recording tape. The `maybe_record_*` helpers
    /// return before this TLS lookup when merged-lists is off, so the hot path
    /// pays only the single relaxed `merged_lists_enabled()` load.
    static LIVE_TAPE: std::cell::RefCell<CommandTape> =
        std::cell::RefCell::new(CommandTape::new());
}

/// Upper bound on diagnostic shadow-recording entries per thread so a
/// long-running recording thread with `LARP_MERGED_LISTS=1` cannot grow
/// memory without bound before the replay path drains the tape.
const MAX_LIVE_TAPE_ENTRIES: usize = 65_536;

fn record_into(f: impl FnOnce(&mut CommandTape)) {
    LIVE_TAPE.with(|tape| {
        let mut t = tape.borrow_mut();
        if t.len() >= MAX_LIVE_TAPE_ENTRIES {
            t.clear();
        }
        f(&mut t);
    });
}

/// Shadow-record a root-signature bind (elides redundant consecutive binds).
#[inline]
pub(crate) fn maybe_record_root_sig(handle: u64) {
    if merged_lists_enabled() {
        record_into(|tape| tape.set_root_sig(handle));
    }
}

/// Shadow-record a pipeline-state bind (elides redundant consecutive binds).
#[inline]
pub(crate) fn maybe_record_pso(handle: u64) {
    if merged_lists_enabled() {
        record_into(|tape| tape.set_pso(handle));
    }
}

/// Shadow-record a non-indexed draw.
#[inline]
#[allow(dead_code)] // Wired into draw.rs in the next tier step.
pub(crate) fn maybe_record_draw(count: u32, instances: u32, start: u32, start_instance: u32) {
    if merged_lists_enabled() {
        record_into(|tape| tape.record_draw(count, instances, start, start_instance));
    }
}

/// Shadow-record a dispatch.
#[inline]
#[allow(dead_code)] // Wired into draw.rs in the next tier step.
pub(crate) fn maybe_record_dispatch(x: u32, y: u32, z: u32) {
    if merged_lists_enabled() {
        record_into(|tape| tape.record_dispatch(x, y, z));
    }
}

/// Shadow-record a command-list boundary for `list_id`.
#[inline]
#[allow(dead_code)] // Wired into draw.rs in the next tier step.
pub(crate) fn maybe_record_list_boundary(list_id: u64) {
    if merged_lists_enabled() {
        record_into(|tape| tape.record_list_boundary(list_id));
    }
}

// ---------- Per-list/frame tape summary counters ----------

/// Per-list/frame counters emitted via `tracing::info!` when merged-lists is
/// active. All fields are atomics so the recording hot path does relaxed adds.
#[derive(Debug, Default)]
pub(crate) struct TapeCounters {
    pub entries_recorded: AtomicU64,
    pub pso_elided: AtomicU64,
    pub root_elided: AtomicU64,
    pub draws: AtomicU64,
    pub dispatches: AtomicU64,
    pub barriers: AtomicU64,
    pub list_boundaries: AtomicU64,
    pub planned_merged_lists: AtomicU64,
}

impl TapeCounters {
    pub(crate) fn new() -> Self {
        Self::default()
    }

    pub(crate) fn reset(&self) {
        self.entries_recorded.store(0, Ordering::Relaxed);
        self.pso_elided.store(0, Ordering::Relaxed);
        self.root_elided.store(0, Ordering::Relaxed);
        self.draws.store(0, Ordering::Relaxed);
        self.dispatches.store(0, Ordering::Relaxed);
        self.barriers.store(0, Ordering::Relaxed);
        self.list_boundaries.store(0, Ordering::Relaxed);
        self.planned_merged_lists.store(0, Ordering::Relaxed);
    }

    /// Log a one-line summary. Call after `plan_merges` or on frame boundary.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn log_summary(&self, input_lists: usize, merged_ranges: usize) {
        let entries = self.entries_recorded.load(Ordering::Relaxed);
        let pso_elided = self.pso_elided.load(Ordering::Relaxed);
        let root_elided = self.root_elided.load(Ordering::Relaxed);
        let draws = self.draws.load(Ordering::Relaxed);
        let dispatches = self.dispatches.load(Ordering::Relaxed);
        let barriers = self.barriers.load(Ordering::Relaxed);
        let lb = self.list_boundaries.load(Ordering::Relaxed);
        let planned = self.planned_merged_lists.load(Ordering::Relaxed);
        tracing::info!(
            tape_entries = entries,
            pso_elided,
            root_elided,
            draws,
            dispatches,
            barriers,
            list_boundaries = lb,
            planned_merged = planned,
            input_lists,
            merged_ranges,
            "tape: frame summary"
        );
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct MergePlan {
    pub ranges: Vec<Range<usize>>,
}

impl MergePlan {
    pub(crate) fn build(
        list_weights: &[u64],
        barriers: &[bool],
        target_lists: usize,
    ) -> Self {
        MergePlan {
            ranges: plan_merges(list_weights, barriers, target_lists),
        }
    }
}

pub(crate) fn plan_merges(
    list_weights: &[u64],
    barriers: &[bool],
    target_lists: usize,
) -> Vec<Range<usize>> {
    let n = list_weights.len();
    if n == 0 {
        return Vec::new();
    }

    let mut segments: Vec<Range<usize>> = Vec::new();
    let mut seg_start = 0usize;
    for i in 1..n {
        if barriers.get(i).copied().unwrap_or(false) {
            segments.push(seg_start..i);
            seg_start = i;
        }
    }
    segments.push(seg_start..n);

    let target = target_lists.max(1);
    if segments.len() >= target {
        return segments;
    }

    let seg_weight: Vec<u64> = segments
        .iter()
        .map(|r| list_weights[r.clone()].iter().sum())
        .collect();

    let mut pieces = vec![1usize; segments.len()];
    let mut remaining = target - segments.len();
    while remaining > 0 {
        let mut best: Option<usize> = None;
        for i in 0..segments.len() {
            if pieces[i] >= segments[i].len() {
                continue;
            }
            match best {
                None => best = Some(i),
                Some(b) => {
                    let lhs = seg_weight[i] as u128 * pieces[b] as u128;
                    let rhs = seg_weight[b] as u128 * pieces[i] as u128;
                    if lhs > rhs {
                        best = Some(i);
                    }
                }
            }
        }
        match best {
            Some(i) => {
                pieces[i] += 1;
                remaining -= 1;
            }
            None => break,
        }
    }

    let mut out: Vec<Range<usize>> = Vec::with_capacity(target);
    for (i, segment) in segments.iter().enumerate() {
        out.extend(split_balanced(list_weights, segment.clone(), pieces[i]));
    }
    out
}

fn split_balanced(weights: &[u64], range: Range<usize>, pieces: usize) -> Vec<Range<usize>> {
    if pieces <= 1 || range.len() <= 1 {
        return vec![range];
    }
    let total: u128 = weights[range.clone()].iter().map(|&w| w as u128).sum();
    let mut out: Vec<Range<usize>> = Vec::with_capacity(pieces);
    let mut start = range.start;
    let mut cum: u128 = 0;
    let mut piece = 0usize;
    for i in range.clone() {
        cum += weights[i] as u128;
        let pieces_left = pieces - piece - 1;
        let lists_left = range.end - i - 1;
        let reached = cum * pieces as u128 >= total * (piece + 1) as u128;
        if pieces_left > 0 && i + 1 < range.end && (reached || lists_left <= pieces_left) {
            out.push(start..i + 1);
            start = i + 1;
            piece += 1;
        }
    }
    out.push(start..range.end);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tape_entry_is_64_bytes_and_cache_line_aligned() {
        assert_eq!(std::mem::size_of::<TapeEntry>(), 64);
        assert_eq!(std::mem::align_of::<TapeEntry>(), 64);
    }

    #[test]
    fn tape_op_tags_are_stable_u8_discriminants() {
        assert_eq!(TapeOp::SetPso as u8, 0);
        assert_eq!(TapeOp::SetRootSig as u8, 1);
        assert_eq!(TapeOp::DrawIndexed as u8, 7);
        assert_eq!(TapeOp::ListBoundary as u8, 10);
    }

    #[test]
    fn new_entry_is_zeroed_except_op() {
        let entry = TapeEntry::with_handle(TapeOp::SetPso, 0x1234);
        assert_eq!(entry.op, TapeOp::SetPso);
        assert_eq!(entry.h0, 0x1234);
        assert_eq!(entry.h1, 0);
        assert_eq!(entry.h6, 0);
    }

    #[test]
    fn elides_redundant_consecutive_set_pso() {
        let mut tape = CommandTape::new();
        tape.set_pso(0xAAAA);
        tape.set_pso(0xAAAA);
        tape.set_pso(0xBBBB);
        assert_eq!(tape.len(), 2);
        let handles: Vec<u64> = tape.iter().map(|e| e.h0).collect();
        assert_eq!(handles, vec![0xAAAA, 0xBBBB]);
    }

    #[test]
    fn elides_redundant_consecutive_set_root_sig() {
        let mut tape = CommandTape::new();
        tape.set_root_sig(7);
        tape.set_root_sig(7);
        tape.set_root_sig(7);
        tape.set_root_sig(9);
        assert_eq!(tape.len(), 2);
        let handles: Vec<u64> = tape.iter().map(|e| e.h0).collect();
        assert_eq!(handles, vec![7, 9]);
    }

    #[test]
    fn keeps_non_consecutive_same_handle() {
        let mut tape = CommandTape::new();
        tape.set_pso(0xAAAA);
        tape.push(TapeEntry::new(TapeOp::Draw));
        tape.set_pso(0xAAAA);
        assert_eq!(tape.len(), 3);
    }

    #[test]
    fn elision_is_per_op_type() {
        let mut tape = CommandTape::new();
        tape.set_pso(7);
        tape.set_root_sig(7);
        tape.set_pso(7);
        assert_eq!(tape.len(), 3);
    }

    #[test]
    fn clear_retains_capacity() {
        let mut tape = CommandTape::with_capacity(1024);
        for _ in 0..100 {
            tape.push(TapeEntry::new(TapeOp::Draw));
        }
        let capacity = tape.capacity();
        assert!(capacity >= 100);
        tape.clear();
        assert_eq!(tape.len(), 0);
        assert!(tape.is_empty());
        assert_eq!(tape.capacity(), capacity);
    }

    #[test]
    fn record_draw_packs_fields() {
        let mut tape = CommandTape::new();
        tape.record_draw(256, 4, 0, 2);
        assert_eq!(tape.len(), 1);
        let e = &tape.entries[0];
        assert_eq!(e.op, TapeOp::Draw);
        assert_eq!(e.h0, 256);
        assert_eq!(e.h1, 4);
        assert_eq!(e.h2, 2);
    }

    #[test]
    fn record_draw_indexed_packs_fields() {
        let mut tape = CommandTape::new();
        tape.record_draw_indexed(1024, 2, 100, 50, 3);
        assert_eq!(tape.len(), 1);
        let e = &tape.entries[0];
        assert_eq!(e.op, TapeOp::DrawIndexed);
        assert_eq!(e.h0, 1024);
        assert_eq!(e.h1, 2);
        assert_eq!(e.h2, (100u64 << 32) | 50);
        assert_eq!(e.h3, 3);
    }

    #[test]
    fn record_dispatch_packs_fields() {
        let mut tape = CommandTape::new();
        tape.record_dispatch(8, 4, 2);
        assert_eq!(tape.len(), 1);
        let e = &tape.entries[0];
        assert_eq!(e.op, TapeOp::Dispatch);
        assert_eq!(e.h0, 8);
        assert_eq!(e.h1, 4);
        assert_eq!(e.h2, 2);
    }

    #[test]
    fn record_barrier_creates_entry() {
        let mut tape = CommandTape::new();
        tape.record_barrier();
        assert_eq!(tape.len(), 1);
        assert_eq!(tape.entries[0].op, TapeOp::Barrier);
    }

    #[test]
    fn record_list_boundary_stores_id() {
        let mut tape = CommandTape::new();
        tape.record_list_boundary(42);
        assert_eq!(tape.len(), 1);
        assert_eq!(tape.entries[0].op, TapeOp::ListBoundary);
        assert_eq!(tape.entries[0].h0, 42);
    }

    #[test]
    fn replay_dry_run_valid_tape() {
        let mut tape = CommandTape::new();
        tape.record_list_boundary(1);
        tape.set_pso(0xAAAA);
        tape.set_root_sig(0xBBBB);
        tape.record_draw(3, 1, 0, 0);
        tape.record_barrier();
        tape.record_dispatch(1, 1, 1);
        tape.record_list_boundary(2);
        assert!(tape.replay_dry_run().is_ok());
    }

    #[test]
    fn replay_dry_run_rejects_empty_tape() {
        let tape = CommandTape::new();
        assert!(tape.replay_dry_run().is_err());
    }

    #[test]
    fn replay_dry_run_rejects_zero_list_id() {
        let mut tape = CommandTape::new();
        tape.record_list_boundary(0);
        assert!(tape.replay_dry_run().is_err());
    }

    #[test]
    fn replay_dry_run_rejects_redundant_consecutive_pso() {
        let mut tape = CommandTape::new();
        tape.entries.push(TapeEntry::with_handle(TapeOp::SetPso, 0xAAAA));
        tape.entries.push(TapeEntry::with_handle(TapeOp::SetPso, 0xAAAA));
        assert!(tape.replay_dry_run().is_err());
    }

    #[test]
    fn replay_dry_run_rejects_redundant_consecutive_root_sig() {
        let mut tape = CommandTape::new();
        tape.entries.push(TapeEntry::with_handle(TapeOp::SetRootSig, 7));
        tape.entries.push(TapeEntry::with_handle(TapeOp::SetRootSig, 7));
        assert!(tape.replay_dry_run().is_err());
    }

    #[test]
    fn parse_merged_lists_env_accepts_truthy() {
        assert!(parse_merged_lists_env(Some("1")));
        assert!(parse_merged_lists_env(Some("true")));
        assert!(parse_merged_lists_env(Some("yes")));
        assert!(parse_merged_lists_env(Some("True")));
        assert!(parse_merged_lists_env(Some("YES")));
        assert!(parse_merged_lists_env(Some("TRUE")));
    }

    #[test]
    fn parse_merged_lists_env_rejects_falsy() {
        assert!(!parse_merged_lists_env(Some("0")));
        assert!(!parse_merged_lists_env(Some("false")));
        assert!(!parse_merged_lists_env(Some("no")));
        assert!(!parse_merged_lists_env(Some("")));
        assert!(!parse_merged_lists_env(None));
    }

    #[test]
    fn tape_counters_reset() {
        let counters = TapeCounters::new();
        counters.entries_recorded.store(100, Ordering::Relaxed);
        counters.draws.store(50, Ordering::Relaxed);
        counters.reset();
        assert_eq!(counters.entries_recorded.load(Ordering::Relaxed), 0);
        assert_eq!(counters.draws.load(Ordering::Relaxed), 0);
        assert_eq!(counters.barriers.load(Ordering::Relaxed), 0);
    }

    #[test]
    fn plan_merges_empty() {
        assert!(plan_merges(&[], &[], 7).is_empty());
    }

    #[test]
    fn plan_merges_single_list() {
        assert_eq!(plan_merges(&[5], &[false], 7), vec![0..1]);
    }

    #[test]
    fn plan_merges_collapses_215_lists_into_balanced_ranges() {
        let weights = vec![1u64; 215];
        let barriers = vec![false; 215];
        let plan = plan_merges(&weights, &barriers, 7);
        assert_eq!(plan.len(), 7);
        assert_eq!(plan.first().unwrap().start, 0);
        assert_eq!(plan.last().unwrap().end, 215);
        for pair in plan.windows(2) {
            assert_eq!(pair[0].end, pair[1].start);
        }
        let lens: Vec<usize> = plan.iter().map(|r| r.len()).collect();
        let min = *lens.iter().min().unwrap();
        let max = *lens.iter().max().unwrap();
        assert!(max - min <= 1, "unbalanced range lengths: {lens:?}");
    }

    #[test]
    fn plan_merges_respects_barrier_boundaries() {
        let weights = vec![1u64; 215];
        let mut barriers = vec![false; 215];
        barriers[50] = true;
        barriers[150] = true;
        let plan = plan_merges(&weights, &barriers, 7);
        assert_eq!(plan.len(), 7);
        assert_eq!(plan.first().unwrap().start, 0);
        assert_eq!(plan.last().unwrap().end, 215);
        for range in &plan {
            for i in (range.start + 1)..range.end {
                assert!(!barriers[i], "range {range:?} crosses barrier at {i}");
            }
        }
        for pair in plan.windows(2) {
            assert_eq!(pair[0].end, pair[1].start);
        }
    }

    #[test]
    fn plan_merges_never_drops_below_barrier_segment_count() {
        let weights = vec![1u64; 100];
        let mut barriers = vec![false; 100];
        barriers[40] = true;
        barriers[80] = true;
        let plan = plan_merges(&weights, &barriers, 2);
        assert_eq!(plan.len(), 3);
    }

    #[test]
    fn plan_merges_clamps_zero_target_to_one() {
        let plan = plan_merges(&[1, 2, 3], &[false, false, false], 0);
        assert_eq!(plan, vec![0..3]);
    }

    #[test]
    fn plan_merges_balanced_by_weight() {
        let weights = vec![3u64; 6];
        let barriers = vec![false; 6];
        let plan = plan_merges(&weights, &barriers, 3);
        assert_eq!(plan.len(), 3);
        let sums: Vec<u64> = plan.iter().map(|r| weights[r.clone()].iter().sum()).collect();
        assert_eq!(sums, vec![6, 6, 6]);
    }

    #[test]
    fn merge_plan_build_wraps_plan_merges() {
        let plan = MergePlan::build(&[1, 1, 1, 1, 1, 1, 1], &[false; 7], 3);
        assert_eq!(plan.ranges.len(), 3);
    }
}
