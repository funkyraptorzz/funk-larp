//! Buffer-view membership and coalesced invalidation events.
//! Slot publication and GPU-resource ownership remain with HostHeap's guards.
//!
//! Ported from Diegodevcpp/Kovak `engine/renderer/src/descriptor/buffer_index.rs`
//! (GPL-3.0, commit ce270e953), adapted to larp-gpu naming and env-var conventions.
use std::collections::{BTreeSet, HashSet};
use std::sync::Mutex;
use std::sync::atomic::{
    AtomicU64,
    Ordering::{AcqRel, Acquire, Release},
};

pub(crate) enum BufferIndex {
    Atomic {
        members: Bits,
        dirty: Dirty,
    },
    Locked {
        members: Mutex<BTreeSet<u32>>,
        dirty: Mutex<HashSet<u32>>,
    },
}

impl BufferIndex {
    pub(crate) fn new(slots: u32, atomic: bool) -> Self {
        if atomic {
            Self::Atomic {
                members: Bits::new(slots),
                dirty: Dirty::new(slots),
            }
        } else {
            Self::Locked {
                members: Mutex::default(),
                dirty: Mutex::default(),
            }
        }
    }

    /// Every buffer write invalidates its slot. A removal invalidates only
    /// when the slot used to hold a buffer, matching the original sets.
    pub(crate) fn note(&self, index: u32, present: bool, skip_non_buffers: bool) {
        match self {
            Self::Atomic { members, dirty } => {
                if skip_non_buffers && !present && !members.contains(index) {
                    return;
                }
                if members
                    .set(index, present)
                    .is_some_and(|old| present || old)
                {
                    dirty.mark(index);
                }
            }
            Self::Locked { members, dirty } => {
                let mut members = members.lock().unwrap_or_else(|e| e.into_inner());
                let changed = if present {
                    members.insert(index);
                    true
                } else {
                    members.remove(&index)
                };
                if changed {
                    dirty
                        .lock()
                        .unwrap_or_else(|e| e.into_inner())
                        .insert(index);
                }
            }
        }
    }

    #[cfg(any(test, feature = "diagnostics"))]
    pub(crate) fn contains(&self, index: u32) -> bool {
        match self {
            Self::Atomic { members, .. } => members.contains(index),
            Self::Locked { members, .. } => members
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .contains(&index),
        }
    }

    /// Freeing a title slot reports a change but keeps membership until
    /// descriptor resolution judges the current record, as before.
    pub(crate) fn freed(&self, index: u32) -> bool {
        match self {
            Self::Atomic { members, dirty } => {
                if !members.contains(index) {
                    return false;
                }
                dirty.mark(index);
            }
            Self::Locked { members, dirty } => {
                let members = members.lock().unwrap_or_else(|e| e.into_inner());
                if !members.contains(&index) {
                    return false;
                }
                dirty
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .insert(index);
            }
        }
        true
    }

    pub(crate) fn snapshot(&self, from: u32, most: usize) -> Vec<u32> {
        match self {
            Self::Atomic { members, .. } => members.snapshot(from, most),
            Self::Locked { members, .. } => members
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .range(from..)
                .take(most)
                .copied()
                .collect(),
        }
    }

    #[cfg(any(test, feature = "diagnostics"))]
    pub(crate) fn count(&self) -> usize {
        match self {
            Self::Atomic { members, .. } => members
                .words
                .iter()
                .map(|w| w.load(Acquire).count_ones() as usize)
                .sum(),
            Self::Locked { members, .. } => members.lock().unwrap_or_else(|e| e.into_inner()).len(),
        }
    }

    #[cfg(any(test, feature = "diagnostics"))]
    pub(crate) fn changed(&self, index: u32) -> bool {
        match self {
            Self::Atomic { dirty, .. } => dirty.bits.contains(index),
            Self::Locked { dirty, .. } => dirty
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .contains(&index),
        }
    }

    pub(crate) fn drain(&self) -> Vec<u32> {
        match self {
            Self::Atomic { dirty, .. } => dirty.drain(),
            Self::Locked { dirty, .. } => {
                std::mem::take(&mut *dirty.lock().unwrap_or_else(|e| e.into_inner()))
                    .into_iter()
                    .collect()
            }
        }
    }
}

pub(crate) struct Bits {
    words: Box<[AtomicU64]>,
    slots: u32,
}
impl Bits {
    fn new(slots: u32) -> Self {
        Self {
            words: (0..(slots as usize).div_ceil(64))
                .map(|_| AtomicU64::new(0))
                .collect(),
            slots,
        }
    }
    fn contains(&self, index: u32) -> bool {
        index < self.slots
            && self.words[index as usize / 64].load(Acquire) & (1 << (index % 64)) != 0
    }
    fn set(&self, index: u32, present: bool) -> Option<bool> {
        if index >= self.slots {
            return None;
        }
        let mask = 1 << (index % 64);
        let word = &self.words[index as usize / 64];
        let old = if present {
            word.fetch_or(mask, AcqRel)
        } else {
            word.fetch_and(!mask, AcqRel)
        };
        Some(old & mask != 0)
    }
    fn snapshot(&self, from: u32, most: usize) -> Vec<u32> {
        let mut out = Vec::new();
        if from >= self.slots || most == 0 {
            return out;
        }
        for i in from as usize / 64..self.words.len() {
            let mut word = self.words[i].load(Acquire);
            if i == from as usize / 64 {
                word &= u64::MAX << (from % 64);
            }
            while word != 0 {
                out.push((i * 64 + word.trailing_zeros() as usize) as u32);
                if out.len() == most {
                    return out;
                }
                word &= word - 1;
            }
        }
        out
    }
}

pub(crate) struct Dirty {
    bits: Bits,
    pending: Box<[AtomicU64]>,
}
impl Dirty {
    fn new(slots: u32) -> Self {
        let bits = Bits::new(slots);
        let pending = (0..bits.words.len().div_ceil(64))
            .map(|_| AtomicU64::new(0))
            .collect();
        Self { bits, pending }
    }
    fn mark(&self, index: u32) {
        if index >= self.bits.slots {
            return;
        }
        let leaf = index as usize / 64;
        self.bits.words[leaf].fetch_or(1 << (index % 64), Release);
        // Publish AFTER the leaf. A concurrent drain either takes the event
        // now or leaves this summary bit for the next pass. Never clear a
        // summary with a load/store pair: that can overwrite a producer.
        self.pending[leaf / 64].fetch_or(1 << (leaf % 64), Release);
    }
    fn drain(&self) -> Vec<u32> {
        let mut out = Vec::new();
        for (group, summary) in self.pending.iter().enumerate() {
            // Empty frames need only cached loads, not a locked exchange per word.
            // A racing producer keeps its summary set for this or the next drain.
            if summary.load(Acquire) == 0 {
                continue;
            }
            let mut leaves = summary.swap(0, AcqRel);
            while leaves != 0 {
                let leaf = group * 64 + leaves.trailing_zeros() as usize;
                let mut word = self.bits.words[leaf].swap(0, AcqRel);
                while word != 0 {
                    out.push((leaf * 64 + word.trailing_zeros() as usize) as u32);
                    word &= word - 1;
                }
                leaves &= leaves - 1;
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{Arc, Barrier};
    fn sorted(mut v: Vec<u32>) -> Vec<u32> {
        v.sort_unstable();
        v
    }

    #[test]
    fn randomized_operations_match_the_original_two_sets() {
        for slots in [0, 1, 63, 64, 65, 4095, 4096, 4097, 131073] {
            let fast = BufferIndex::new(slots, true);
            let old = BufferIndex::new(slots, false);
            let mut seed = 42u64;
            for step in 0..40000 {
                seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1);
                if slots == 0 {
                    assert!(fast.snapshot(0, usize::MAX).is_empty());
                    break;
                }
                let i = (seed >> 32) as u32 % slots;
                match seed % 7 {
                    0..=2 => {
                        let on = seed & 8 != 0;
                        let skip_non_buffers = seed & 16 != 0;
                        fast.note(i, on, skip_non_buffers);
                        old.note(i, on, skip_non_buffers);
                    }
                    3 => assert_eq!(fast.freed(i), old.freed(i)),
                    4 => assert_eq!(fast.snapshot(i, 17), old.snapshot(i, 17)),
                    5 => assert_eq!(fast.changed(i), old.changed(i)),
                    _ => assert_eq!(sorted(fast.drain()), sorted(old.drain())),
                }
                assert_eq!(fast.contains(i), old.contains(i));
                if step % 997 == 0 {
                    assert_eq!(fast.count(), old.count());
                    assert_eq!(fast.snapshot(0, usize::MAX), old.snapshot(0, usize::MAX));
                }
            }
            assert_eq!(sorted(fast.drain()), sorted(old.drain()));
        }
    }

    #[test]
    fn writes_coalesce_but_removal_and_freed_slots_still_invalidate() {
        let index = BufferIndex::new(65, true);
        index.note(64, false, true);
        assert!(index.drain().is_empty());
        for _ in 0..100 {
            index.note(64, true, true);
        }
        assert_eq!(index.drain(), [64]);
        assert!(index.freed(64));
        assert!(index.contains(64));
        index.note(64, false, true);
        assert_eq!(index.drain(), [64]);
        assert!(!index.freed(64));
        assert!(index.drain().is_empty());
        assert_eq!(index.snapshot(65, 1), []);
        assert_eq!(index.snapshot(0, 0), []);
        index.note(u32::MAX, true, true);
        assert!(!index.contains(u32::MAX));
        assert!(index.drain().is_empty());
    }

    #[test]
    fn summary_races_leave_every_event_in_this_or_the_next_drain() {
        let dirty = Dirty::new(8193);
        dirty.mark(3);
        let summary = dirty.pending[0].swap(0, AcqRel);
        assert_eq!(summary, 1);
        // A second leaf published after the summary was taken must survive.
        dirty.mark(70);
        let first = dirty.bits.words[0].swap(0, AcqRel);
        assert_eq!(first, 1 << 3);
        // A same-leaf write AFTER its drain must also survive.
        dirty.mark(5);
        assert_eq!(dirty.drain(), [5, 70]);
        assert!(dirty.drain().is_empty());
        // A same-leaf event consumed before its summary is published may
        // produce an empty next pass, never a lost event.
        dirty.bits.words[0].fetch_or(1 << 7, Release);
        assert_eq!(dirty.bits.words[0].swap(0, AcqRel), 1 << 7);
        dirty.pending[0].fetch_or(1, Release);
        assert!(dirty.drain().is_empty());
    }

    #[test]
    fn concurrent_producers_and_drain_never_lose_completed_slot_events() {
        const SLOTS: u32 = 32769;
        let index = Arc::new(BufferIndex::new(SLOTS, true));
        let ready = Barrier::new(5);
        let done = std::sync::atomic::AtomicUsize::new(0);
        let mut seen = BTreeSet::new();
        std::thread::scope(|scope| {
            for worker in 0..4 {
                let index = &index;
                let ready = &ready;
                let done = &done;
                scope.spawn(move || {
                    ready.wait();
                    for slot in (worker..SLOTS).step_by(4) {
                        index.note(slot, true, true);
                    }
                    done.fetch_add(1, Release);
                });
            }
            ready.wait();
            while done.load(Acquire) != 4 {
                seen.extend(index.drain());
                std::thread::yield_now();
            }
        });
        seen.extend(index.drain());
        assert_eq!(seen, (0..SLOTS).collect());
        assert_eq!(
            index.snapshot(0, usize::MAX),
            (0..SLOTS).collect::<Vec<_>>()
        );
        assert!(index.drain().is_empty());
    }
}
