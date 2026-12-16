//! Bounded, frame-sealed GPU detile scratch arenas.
//!
//! A GPU lease (an `Arc<Scratch<T>>` clone) is the reuse fence:
//! an arena can reset only when the pool owns its last strong reference.
//! Dropped resources must never be released under the pool mutex so that
//! COM / driver destruction cannot deadlock on a lock the pool holds.
//!
//! Ported from Diegodevcpp/Kovak `engine/renderer/src/detile_gpu/scratch.rs`
//! (GPL-3.0, commit 9bc3709de), adapted to larp-gpu's VRAM-aware Limits.
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

pub(super) const SCRATCH_BYTES: u64 = 16 << 20;
const IDLE: Duration = Duration::from_secs(10);

pub(super) struct Scratch<T> {
    pub(super) buffer: T,
}

struct Arena<T> {
    hold: Arc<Scratch<T>>,
    used: u64,
    frame: u64,
    idle_since: Option<Instant>,
}

pub(super) struct ScratchPool<T> {
    arenas: Vec<Arena<T>>,
    creating: bool,
}

impl<T> ScratchPool<T> {
    pub(super) const fn new() -> Self {
        Self {
            arenas: Vec::new(),
            creating: false,
        }
    }
}

#[derive(Clone, Copy)]
pub(super) struct Limits {
    pub(super) arenas: usize,
    pub(super) create: bool,
}

// Reset admission even if a driver callback fails or unwinds.
struct Creation<'a, T> {
    pool: &'a Mutex<ScratchPool<T>>,
    active: bool,
}
impl<T> Drop for Creation<'_, T> {
    fn drop(&mut self) {
        if self.active {
            self.pool.lock().unwrap_or_else(|e| e.into_inner()).creating = false;
        }
    }
}

pub(super) fn reserve<T: Clone>(
    scratch: &Mutex<ScratchPool<T>>,
    bytes: u64,
    frame: u64,
    limits: Limits,
    make: impl FnOnce(u64) -> Option<T>,
) -> Option<(T, u64, Arc<Scratch<T>>)> {
    let len = bytes.checked_next_multiple_of(512)?;
    if len == 0 || len > SCRATCH_BYTES {
        return None;
    }
    let mut pool = scratch.lock().unwrap_or_else(|e| e.into_inner());
    // Pack into this frame's live arenas first. An older frame's arena
    // becomes available only after all of its leases retire.
    let active = pool.arenas.iter().enumerate().find_map(|(i, arena)| {
        (arena.frame == frame
            && arena.used + len <= SCRATCH_BYTES
            && Arc::strong_count(&arena.hold) > 1)
            .then_some((i, arena.used))
    });
    let available = active.or_else(|| {
        pool.arenas
            .iter()
            .position(|arena| Arc::strong_count(&arena.hold) == 1)
            .map(|i| (i, 0))
    });
    if let Some((i, at)) = available {
        let arena = &mut pool.arenas[i];
        arena.used = at + len;
        arena.frame = frame;
        arena.idle_since = None;
        return Some((arena.hold.buffer.clone(), at, arena.hold.clone()));
    }
    if pool.creating || !limits.create || pool.arenas.len() >= limits.arenas {
        return None; // CPU detile remains the nonblocking overflow path.
    }
    pool.creating = true;
    drop(pool);
    let mut creation = Creation {
        pool: scratch,
        active: true,
    };
    let buffer = make(SCRATCH_BYTES)?;
    let hold = Arc::new(Scratch { buffer });
    let mut pool = scratch.lock().unwrap_or_else(|e| e.into_inner());
    pool.arenas.push(Arena {
        hold: hold.clone(),
        used: len,
        frame,
        idle_since: None,
    });
    pool.creating = false;
    creation.active = false;
    Some((hold.buffer.clone(), 0, hold))
}

/// Collect excess idle arenas, keeping one warm outside VRAM pressure.
/// The caller releases the resources outside the pool mutex.
pub(super) fn trim<T>(
    scratch: &Mutex<ScratchPool<T>>,
    now: Instant,
    limits: Limits,
) -> Vec<Arc<Scratch<T>>> {
    let mut retired = Vec::new();
    let mut pool = scratch.lock().unwrap_or_else(|e| e.into_inner());
    let mut kept_idle = false;
    let mut i = 0;
    while i < pool.arenas.len() {
        let over_limit = pool.arenas.len() > limits.arenas;
        let arena = &mut pool.arenas[i];
        if Arc::strong_count(&arena.hold) > 1 {
            arena.idle_since = None;
            i += 1;
            continue;
        }
        let since = *arena.idle_since.get_or_insert(now);
        let stale = now.saturating_duration_since(since) >= IDLE;
        if !limits.create || over_limit || (kept_idle && stale) {
            retired.push(pool.arenas.swap_remove(i).hold);
        } else {
            kept_idle = true;
            i += 1;
        }
    }
    retired
}

#[cfg(test)]
mod tests {
    use super::*;
    const TWO: Limits = Limits {
        arenas: 2,
        create: true,
    };

    #[test]
    fn older_frames_drain_instead_of_being_repeatedly_pinned() {
        let pool = Mutex::new(ScratchPool::new());
        let first = reserve(&pool, 512, 1, TWO, Some).unwrap();
        let same = reserve(&pool, 512, 1, TWO, Some).unwrap();
        assert!(Arc::ptr_eq(&first.2, &same.2));
        assert_eq!(same.1, 512);
        let second = reserve(&pool, 512, 2, TWO, Some).unwrap();
        assert!(!Arc::ptr_eq(&first.2, &second.2));
        // Both frames still own leases: no old tail can be reused by frame 3.
        assert!(reserve(&pool, 512, 3, TWO, |_| panic!("must fall back")).is_none());
        drop(first);
        drop(same);
        let third = reserve(&pool, 512, 3, TWO, |_| panic!("must reuse")).unwrap();
        assert!(!Arc::ptr_eq(&second.2, &third.2));
        assert_eq!(third.1, 0);
    }

    #[test]
    fn allocations_are_aligned_disjoint_and_bounded_across_threads() {
        use std::sync::Barrier;
        let pool = Mutex::new(ScratchPool::new());
        let barrier = Barrier::new(8);
        std::thread::scope(|scope| {
            let handles: Vec<_> = (0..8)
                .map(|_| {
                    scope.spawn(|| {
                        let mut leases = Vec::new();
                        for _ in 0..128 {
                            if let Some(lease) = reserve(&pool, 513, 1, TWO, Some) {
                                leases.push(lease);
                            }
                        }
                        barrier.wait();
                        leases
                    })
                })
                .collect();
            let leases: Vec<_> = handles
                .into_iter()
                .flat_map(|h| h.join().unwrap())
                .collect();
            assert!(!leases.is_empty());
            let mut ranges: Vec<_> = leases
                .iter()
                .map(|(_, at, hold)| (Arc::as_ptr(hold) as usize, *at))
                .collect();
            ranges.sort_unstable();
            assert!(
                ranges
                    .windows(2)
                    .all(|p| p[0].0 != p[1].0 || p[0].1 + 1024 <= p[1].1)
            );
            assert!(
                ranges
                    .iter()
                    .all(|(_, at)| at % 512 == 0 && at + 1024 <= SCRATCH_BYTES)
            );
            assert!(pool.lock().unwrap().arenas.len() <= 2);
        });
    }

    #[test]
    fn creation_failure_and_unwind_restore_admission_without_locking_the_driver() {
        let pool = Mutex::new(ScratchPool::<u64>::new());
        let attempt = || {
            reserve(&pool, 512, 1, TWO, |_| {
                assert!(pool.try_lock().is_ok());
                assert!(reserve(&pool, 512, 1, TWO, |_| panic!("nested creation")).is_none());
                None
            })
        };
        assert!(attempt().is_none());
        let panic =
            std::panic::catch_unwind(|| reserve(&pool, 512, 1, TWO, |_| panic!("driver callback")));
        assert!(panic.is_err());
        assert!(reserve(&pool, 512, 1, TWO, Some).is_some());
    }

    #[test]
    fn memory_pressure_never_releases_live_leases_or_grows_the_pool() {
        let pool = Mutex::new(ScratchPool::new());
        let now = Instant::now();
        let first = reserve(&pool, SCRATCH_BYTES, 1, TWO, Some).unwrap();
        let pressure = Limits {
            arenas: 1,
            create: false,
        };
        assert!(reserve(&pool, 512, 2, pressure, |_| panic!("pressure allocation")).is_none());
        assert!(trim(&pool, now, pressure).is_empty());
        assert_eq!(pool.lock().unwrap().arenas.len(), 1);
        let original = Arc::downgrade(&first.2);
        drop(first);
        let reused = reserve(&pool, 512, 2, pressure, |_| panic!("pressure allocation")).unwrap();
        assert!(Arc::ptr_eq(&original.upgrade().unwrap(), &reused.2));
        assert_eq!(reused.1, 0);
        drop(reused);
        assert_eq!(trim(&pool, now, pressure).len(), 1);
        assert!(pool.lock().unwrap().arenas.is_empty());
        assert!(reserve(&pool, 512, 3, pressure, |_| panic!("pressure allocation")).is_none());
    }

    #[test]
    fn trim_keeps_one_warm_arena_and_releases_the_rest_outside_the_mutex() {
        struct Probe {
            pool: Arc<Mutex<ScratchPool<Arc<Probe>>>>,
        }
        impl Drop for Probe {
            fn drop(&mut self) {
                assert!(self.pool.try_lock().is_ok());
            }
        }
        let pool = Arc::new(Mutex::new(ScratchPool::new()));
        let now = Instant::now();
        let make = |_| Some(Arc::new(Probe { pool: pool.clone() }));
        let first = reserve(&pool, 512, 1, TWO, make).unwrap();
        let second = reserve(&pool, 512, 2, TWO, make).unwrap();
        drop((first, second));
        assert!(trim(&pool, now, TWO).is_empty());
        let excess = trim(&pool, now + IDLE, TWO);
        assert_eq!(excess.len(), 1);
        drop(excess);
        assert_eq!(pool.lock().unwrap().arenas.len(), 1);
        drop(trim(
            &pool,
            now + IDLE,
            Limits {
                arenas: 1,
                create: false,
            },
        ));
        assert!(pool.lock().unwrap().arenas.is_empty());
    }

    #[test]
    fn arena_supports_a_full_4k_bc7_mip() {
        assert_eq!(SCRATCH_BYTES, 4096 * 4096); // BC7: 1024x1024 blocks, 16 bytes each.
        let pool = Mutex::new(ScratchPool::new());
        assert!(reserve(&pool, SCRATCH_BYTES, 1, TWO, Some).is_some());
        for bytes in [0, SCRATCH_BYTES + 1, u64::MAX] {
            assert!(reserve(&pool, bytes, 1, TWO, |_| panic!("invalid size")).is_none());
        }
    }
}
