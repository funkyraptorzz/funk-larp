//! The bottom levels alive, as a top level's instance pass reads them ([`Live`]), made again
//! only where one changed.
//!
//! The incremental tables are ported from larp-more-better v0.6.3 (GPL-3.0-or-later), with the
//! map's lock held only to copy what changed, and what a change replaces let go outside every
//! lock of this module.
//!
//! **What invalidates.** [`super::put`] and [`super::gone`] are the only writers of
//! [`super::MAP`]'s structures. Under the map's write lock each compares what the instance pass
//! reads of the bottom level at that name before and after ([`super::bottom`]: card address,
//! buffer, copy of positions, slab range, span); where they differ it marks the name's 4 MiB
//! bucket ([`mark`]) and then counts [`super::BOTTOMS`]. So a destruction (freed, released, a
//! refused build), a relocation (a rebuild into a new range, a copy or compaction), a rebuild
//! whose copy of positions moved and another structure at a reused address each mark the bucket;
//! a rebuild in place, which changes nothing the pass reads, marks none. The replaced record is
//! alive while the two are compared, so a range or copy made at a freed one's address is never
//! taken for it.
//!
//! `LARP_RT_LIVE_CHUNKED=0`: the whole map is read again after any change, as before.
//! `LARP_RT_LIVE_CACHE=0`: the tables go through each list's own upload memory, as before.

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, RwLock};

use windows::Win32::Graphics::Direct3D12::ID3D12Resource;
use windows::core::Interface;

use super::{BOTTOMS, Holds, Lease, NONE, Range, Structure, live_parts, map_read};
use crate::host::{FastSet, host};
use crate::sparse::Span;

/// A bucket's bytes of names: 4 MiB.
const CHUNK_SHIFT: u32 = 22;

fn bucket(at: u64) -> u64 {
    at >> CHUNK_SHIFT
}

/// The buckets whose bottom levels changed since [`CHUNKS`] was last brought up to date.
struct Dirty {
    /// Nothing is known of the chunks: all are made again.
    all: bool,
    buckets: Option<FastSet<u64>>,
}

static DIRTY: Mutex<Dirty> = Mutex::new(Dirty { all: true, buckets: None });

/// The bottom level named `at` changed: called with the map locked for writing, before
/// [`BOTTOMS`] is counted.
pub(super) fn mark(at: u64) {
    if !crate::perf_flags::rt_live_chunked() {
        return;
    }
    let mut d = DIRTY.lock().unwrap_or_else(|e| e.into_inner());
    if !d.all {
        d.buckets.get_or_insert_with(Default::default).insert(bucket(at));
    }
}

/// What a top level holds of one bucket's bottom levels ([`Holds`]).
pub(super) struct ChunkHolds {
    #[allow(dead_code)]
    buffers: Vec<ID3D12Resource>,
    #[allow(dead_code)]
    leases: Vec<Arc<Lease>>,
    #[allow(dead_code)]
    spans: Vec<Arc<Span>>,
}
// SAFETY: D3D12 objects are free-threaded.
unsafe impl Send for ChunkHolds {}
// SAFETY: as above.
unsafe impl Sync for ChunkHolds {}

/// One bucket's part of [`Live`]; never changed once made.
struct Chunk {
    table: Vec<u64>,
    offsets: Vec<u32>,
    holds: Arc<ChunkHolds>,
    ranges: Arc<Vec<Arc<Range>>>,
}

type Chunks = BTreeMap<u64, Arc<Chunk>>;

/// The chunks as of the last table made, by bucket; none is empty.
static CHUNKS: Mutex<Chunks> = Mutex::new(BTreeMap::new());

/// The copies of the bottom levels in a table, held by the top levels built from it.
pub(super) enum LiveRanges {
    Flat(#[allow(dead_code)] Vec<Arc<Range>>),
    Chunked(#[allow(dead_code)] Vec<Arc<Vec<Arc<Range>>>>),
}

type Parts = (Vec<u64>, Vec<u32>, Vec<ID3D12Resource>, Vec<Arc<Lease>>, Vec<Arc<Span>>, Vec<Arc<Range>>);

/// The entries of `structures` in the order of their names.
fn parts<'a>(structures: impl Iterator<Item = (&'a u64, &'a Structure)>, count: usize) -> Parts {
    let items = structures.map(|(&address, s)| {
        (
            s.top,
            address,
            s.gpu,
            s.range.as_ref().map_or(NONE, |r| r.at as u32),
            &s.resource,
            s.lease.as_ref(),
            s.span.as_ref(),
            s.range.as_ref(),
        )
    });
    live_parts(items, count, |r: &ID3D12Resource| r.as_raw() as usize)
}

/// The chunk of bucket `b` of `m`; `None` where it has no bottom level.
fn chunk(m: &BTreeMap<u64, Structure>, b: u64) -> Option<Arc<Chunk>> {
    let first = b << CHUNK_SHIFT;
    let last = first | ((1 << CHUNK_SHIFT) - 1);
    let (table, offsets, buffers, leases, spans, ranges) = parts(m.range(first..=last), 0);
    (!offsets.is_empty()).then(|| {
        Arc::new(Chunk { table, offsets, holds: Arc::new(ChunkHolds { buffers, leases, spans }), ranges: Arc::new(ranges) })
    })
}

/// Brings `chunks` up to date with `m`; the chunks replaced, for the caller to let go with no
/// lock held.
fn refresh(chunks: &mut Chunks, m: &BTreeMap<u64, Structure>, dirty: Dirty) -> Vec<Arc<Chunk>> {
    let mut replaced = Vec::new();
    let buckets: Vec<u64> = if dirty.all {
        replaced.extend(std::mem::take(chunks).into_values());
        let mut all: Vec<u64> = m.iter().filter(|(_, s)| !s.top).map(|(&at, _)| bucket(at)).collect();
        all.dedup();
        all
    } else {
        dirty.buckets.into_iter().flatten().collect()
    };
    for b in buckets {
        replaced.extend(match chunk(m, b) {
            Some(c) => chunks.insert(b, c),
            None => chunks.remove(&b),
        });
    }
    replaced
}

/// The bottom levels alive, as a top level's instance pass reads them: the table of (name,
/// card address) in the order of the names (the two equal for a structure the title
/// allocates; the pass puts a prebuilt one's card address in place of its title address),
/// beside each entry the pool offset of its copy, what a top level built from the table holds
/// ([`Holds`]), and the copies' ranges.
pub(super) struct Live {
    /// The table and offsets for a list's own upload memory, and for the diagnostics' count;
    /// empty where [`Live::upload`] has them.
    pub(super) table: Vec<u64>,
    pub(super) offsets: Vec<u32>,
    /// Bottom levels in the table.
    pub(super) entries: u32,
    /// The table and offsets in a buffer every list that uses this table reads.
    pub(super) upload: Option<Upload>,
    pub(super) holds: Arc<Holds>,
    pub(super) ranges: Arc<LiveRanges>,
}
// SAFETY: D3D12 objects are free-threaded.
unsafe impl Send for Live {}
// SAFETY: as above.
unsafe impl Sync for Live {}

/// [`Live`]s made, for the report.
pub(super) static TABLES: AtomicU64 = AtomicU64::new(0);

/// The last [`Live`] made and the count of [`BOTTOMS`] it was made at. Locks are taken in the
/// order this, the map, [`DIRTY`], [`CHUNKS`].
static LIVE: RwLock<Option<(u64, Arc<Live>)>> = RwLock::new(None);

/// What was copied out of the map for a new table.
enum Taken {
    Flat(Parts),
    Chunked(Vec<Arc<Chunk>>),
}

/// The bottom levels alive now ([`Live`]): the one made last while no bottom level changed
/// since, else made here (the map is locked for the reading of its entries only).
pub(super) fn live() -> Arc<Live> {
    let now = BOTTOMS.load(Ordering::Acquire);
    if let Some((made_at, live)) = LIVE.read().unwrap_or_else(|e| e.into_inner()).as_ref()
        && *made_at == now
    {
        return live.clone();
    }
    let mut kept = LIVE.write().unwrap_or_else(|e| e.into_inner());
    let (at, taken, replaced) = {
        let m = map_read();
        let at = BOTTOMS.load(Ordering::Acquire);
        if let Some((made_at, live)) = kept.as_ref()
            && *made_at == at
        {
            return live.clone();
        }
        let none = BTreeMap::new();
        let m = m.as_ref().unwrap_or(&none);
        if crate::perf_flags::rt_live_chunked() {
            let dirty = std::mem::replace(
                &mut *DIRTY.lock().unwrap_or_else(|e| e.into_inner()),
                Dirty { all: false, buckets: None },
            );
            let mut chunks = CHUNKS.lock().unwrap_or_else(|e| e.into_inner());
            let replaced = refresh(&mut chunks, m, dirty);
            (at, Taken::Chunked(chunks.values().cloned().collect()), replaced)
        } else {
            let count = m.values().filter(|s| !s.top).count();
            (at, Taken::Flat(parts(m.iter(), count)), Vec::new())
        }
    };
    let live = Arc::new(made(taken));
    TABLES.fetch_add(1, Ordering::Relaxed);
    let old = kept.replace((at, live.clone()));
    drop(kept);
    // (what they held may be the last of a slab, a copy or a span: let go with no lock held)
    drop((old, replaced));
    live
}

fn made(taken: Taken) -> Live {
    match taken {
        Taken::Flat((table, offsets, buffers, leases, spans, ranges)) => {
            let entries = offsets.len() as u32;
            let upload = Upload::of(entries as usize, [(table.as_slice(), offsets.as_slice())].into_iter());
            Live {
                table,
                offsets,
                entries,
                upload,
                holds: Arc::new(Holds { buffers, leases, spans, chunks: Vec::new() }),
                ranges: Arc::new(LiveRanges::Flat(ranges)),
            }
        }
        Taken::Chunked(chunks) => {
            let entries: usize = chunks.iter().map(|c| c.offsets.len()).sum();
            let upload = Upload::of(entries, chunks.iter().map(|c| (c.table.as_slice(), c.offsets.as_slice())));
            let (table, offsets) = if upload.is_none() || cfg!(feature = "diagnostics") {
                joined(&chunks)
            } else {
                (Vec::new(), Vec::new())
            };
            Live {
                table,
                offsets,
                entries: entries as u32,
                upload,
                holds: Arc::new(Holds {
                    buffers: Vec::new(),
                    leases: Vec::new(),
                    spans: Vec::new(),
                    chunks: chunks.iter().map(|c| c.holds.clone()).collect(),
                }),
                ranges: Arc::new(LiveRanges::Chunked(chunks.iter().map(|c| c.ranges.clone()).collect())),
            }
        }
    }
}

/// The chunks' tables and offsets, one after another.
fn joined(chunks: &[Arc<Chunk>]) -> (Vec<u64>, Vec<u32>) {
    (
        chunks.iter().flat_map(|c| c.table.iter().copied()).collect(),
        chunks.iter().flat_map(|c| c.offsets.iter().copied()).collect(),
    )
}

/// A [`Live`]'s table and offsets in a buffer the card reads.
pub(super) struct Upload {
    buffer: Arc<Buffer>,
    pub(super) table_gpu: u64,
    pub(super) offsets_gpu: u64,
}

impl Upload {
    /// `entries` entries in `parts`, (table, offsets) slices one after another. `None` with
    /// `LARP_RT_LIVE_CACHE=0` or where no buffer could be made: the caller uploads through the
    /// list's own memory.
    fn of<'a>(entries: usize, parts: impl Iterator<Item = (&'a [u64], &'a [u32])>) -> Option<Upload> {
        if !crate::perf_flags::rt_live_cache() {
            return None;
        }
        let (offsets_at, len) = layout(entries);
        let buffer = Buffer::take(len)?;
        let spare = buffer.0.as_ref()?;
        // SAFETY: the mapping of a buffer of at least `len` bytes that no list reads (a spare is
        // one whose last holder let go of it); the parts are `entries` entries in all.
        unsafe { fill(spare.data, offsets_at, parts) };
        Some(Upload { table_gpu: spare.gpu, offsets_gpu: spare.gpu + offsets_at, buffer: Arc::new(buffer) })
    }

    /// `list` keeps the buffer until it is reset: once.
    pub(super) fn hold(&self, list: &crate::host::HostList) {
        if list.first(Arc::as_ptr(&self.buffer) as usize) {
            list.hold(Box::new(self.buffer.clone()));
        }
    }
}

/// (the offsets' place, the length) of `entries` entries: the table of 16-byte entries, then
/// the dword offsets on 256 bytes. Neither is empty: a root view names memory even where
/// nothing of it is read.
fn layout(entries: usize) -> (u64, u64) {
    let table = (entries as u64 * 16).max(16).next_multiple_of(256);
    (table, table + (entries as u64 * 4).max(16).next_multiple_of(256))
}

/// Writes the parts' tables from `data` on and their offsets from `offsets_at` on.
///
/// # Safety
/// `data` is writable for the [`layout`] of all the parts' entries.
unsafe fn fill<'a>(data: *mut u8, offsets_at: u64, parts: impl Iterator<Item = (&'a [u64], &'a [u32])>) {
    // SAFETY: the caller's.
    unsafe {
        let (mut t, mut o) = (data.cast::<u64>(), data.add(offsets_at as usize).cast::<u32>());
        for (table, offsets) in parts {
            std::ptr::copy_nonoverlapping(table.as_ptr(), t, table.len());
            std::ptr::copy_nonoverlapping(offsets.as_ptr(), o, offsets.len());
            (t, o) = (t.add(table.len()), o.add(offsets.len()));
        }
    }
}

/// A mapped buffer for a table.
struct Spare {
    resource: ID3D12Resource,
    gpu: u64,
    data: *mut u8,
    len: u64,
}
// SAFETY: D3D12 objects are free-threaded; the mapping is written by its one holder.
unsafe impl Send for Spare {}

/// A [`Spare`] in use: by the [`Live`] it was written for and every list that reads it, until
/// their reset. The last of them gives it back.
struct Buffer(Option<Spare>);
// SAFETY: written only before it is shared.
unsafe impl Sync for Buffer {}

/// Buffers no list reads.
static SPARES: Mutex<Vec<Spare>> = Mutex::new(Vec::new());
const MOST_SPARES: usize = 8;

impl Buffer {
    /// A buffer of at least `len` bytes: the smallest spare not more than four times too large,
    /// else a new one, in the card's memory where the CPU can map that.
    fn take(len: u64) -> Option<Buffer> {
        {
            let mut spares = SPARES.lock().unwrap_or_else(|e| e.into_inner());
            let most = len.saturating_mul(4).max(256 << 10);
            let fits = (0..spares.len()).filter(|&i| (len..=most).contains(&spares[i].len)).min_by_key(|&i| spares[i].len);
            if let Some(i) = fits {
                return Some(Buffer(Some(spares.swap_remove(i))));
            }
        }
        let host = host()?;
        let len = len.next_power_of_two().max(64 << 10);
        let pool = crate::hostmem::Pool::RayTracing;
        let (resource, data) = host
            .card_mapped_buffer(pool, len)
            .filter(|(_, data)| !data.is_null())
            .or_else(|| host.upload_buffer(pool, len))?;
        crate::host::name(&resource, || "host ray tracing: the bottom levels' table".into());
        // SAFETY: a live buffer.
        let gpu = unsafe { resource.GetGPUVirtualAddress() };
        Some(Buffer(Some(Spare { resource, gpu, data, len })))
    }
}

impl Drop for Buffer {
    fn drop(&mut self) {
        let Some(spare) = self.0.take() else { return };
        let left = {
            let mut spares = SPARES.lock().unwrap_or_else(|e| e.into_inner());
            if spares.len() < MOST_SPARES {
                spares.push(spare);
                None
            } else {
                Some(spare)
            }
        };
        drop(left.map(|s| s.resource));
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests_support::{fake_resource, structure};
    use super::super::{gone, put};
    use super::*;

    const MIB: u64 = 1 << 20;

    /// The module's statics are the process's: one test at a time.
    static ONE: Mutex<()> = Mutex::new(());

    /// A map beside chunks kept up to date only by what [`put`] and [`gone`] mark.
    struct Kept {
        m: BTreeMap<u64, Structure>,
        chunks: Chunks,
        _one: std::sync::MutexGuard<'static, ()>,
    }

    fn take_dirty() -> Dirty {
        std::mem::replace(&mut *DIRTY.lock().unwrap_or_else(|e| e.into_inner()), Dirty { all: false, buckets: None })
    }

    impl Kept {
        fn new() -> Kept {
            let one = ONE.lock().unwrap_or_else(|e| e.into_inner());
            take_dirty();
            Kept { m: BTreeMap::new(), chunks: BTreeMap::new(), _one: one }
        }

        /// The buckets marked since the last call; the chunks brought up to date with them
        /// alone are then the same as the whole map read again.
        fn step(&mut self) -> Vec<u64> {
            let dirty = take_dirty();
            let mut marked: Vec<u64> = dirty.buckets.iter().flatten().copied().collect();
            marked.sort_unstable();
            drop(refresh(&mut self.chunks, &self.m, dirty));
            let chunks: Vec<Arc<Chunk>> = self.chunks.values().cloned().collect();
            let (table, offsets, buffers, ..) = parts(self.m.iter(), 0);
            assert_eq!(joined(&chunks), (table, offsets), "chunks kept up to date against the whole map");
            let mut held: Vec<usize> =
                chunks.iter().flat_map(|c| c.holds.buffers.iter().map(|b| b.as_raw() as usize)).collect();
            held.sort_unstable();
            held.dedup();
            let mut whole: Vec<usize> = buffers.iter().map(|b| b.as_raw() as usize).collect();
            whole.sort_unstable();
            assert_eq!(held, whole, "buffers held");
            assert!(chunks.iter().all(|c| !c.offsets.is_empty()));
            marked
        }
    }

    impl Drop for Kept {
        fn drop(&mut self) {
            // (the process's own tables start from the whole map again)
            *DIRTY.lock().unwrap_or_else(|e| e.into_inner()) = Dirty { all: true, buckets: None };
        }
    }

    #[test]
    fn every_change_of_a_bottom_level_marks_its_bucket_and_no_other() {
        let mut k = Kept::new();
        let (a, b) = (fake_resource(), fake_resource());
        let name = 0x10_0000_0000;
        let far = name + 64 * MIB;
        put(&mut k.m, name, structure(&a, 0x1000, false));
        put(&mut k.m, name + 256, structure(&a, 0x2000, false));
        put(&mut k.m, far, structure(&a, 0x3000, false));
        assert_eq!(k.step(), [bucket(name), bucket(far)], "new ones");
        // A rebuild in place: the pass reads the same.
        let before = BOTTOMS.load(Ordering::Acquire);
        put(&mut k.m, name, structure(&a, 0x1000, false));
        assert_eq!(BOTTOMS.load(Ordering::Acquire), before);
        assert!(k.step().is_empty(), "a rebuild in place");
        // A relocation, in the same buffer and into another.
        put(&mut k.m, name, structure(&a, 0x9000, false));
        assert_eq!(k.step(), [bucket(name)], "moved in its buffer");
        put(&mut k.m, name, structure(&b, 0x9000, false));
        assert_eq!(k.step(), [bucket(name)], "moved to another buffer");
        assert_ne!(BOTTOMS.load(Ordering::Acquire), before);
        // A destruction, then another structure at the address.
        assert!(gone(&mut k.m, far).is_some());
        assert_eq!(k.step(), [bucket(far)], "destroyed");
        assert!(!k.chunks.contains_key(&bucket(far)), "an empty bucket has no chunk");
        put(&mut k.m, far, structure(&b, 0x3000, false));
        assert_eq!(k.step(), [bucket(far)], "the address reused");
        // Destroyed and made again between two tables.
        gone(&mut k.m, name + 256);
        put(&mut k.m, name + 256, structure(&b, 0x7000, false));
        assert_eq!(k.step(), [bucket(name)], "reused before a table was made");
        // Nothing there: nothing changes.
        assert!(gone(&mut k.m, far + 256).is_none());
        assert!(k.step().is_empty());
    }

    #[test]
    fn a_top_level_changes_the_table_only_in_place_of_a_bottom_level() {
        let mut k = Kept::new();
        let a = fake_resource();
        let name = 0x20_0000_0000;
        put(&mut k.m, name, structure(&a, 0x1000, true));
        assert!(gone(&mut k.m, name).is_some());
        assert!(k.step().is_empty(), "top levels are not in the table");
        put(&mut k.m, name, structure(&a, 0x1000, false));
        assert_eq!(k.step(), [bucket(name)]);
        put(&mut k.m, name, structure(&a, 0x1000, true));
        assert_eq!(k.step(), [bucket(name)], "a top level took the name");
        assert!(k.chunks.is_empty());
        put(&mut k.m, name, structure(&a, 0x1000, false));
        assert_eq!(k.step(), [bucket(name)], "and a bottom level took it back");
    }

    #[test]
    fn names_at_a_buckets_ends_are_in_it() {
        let mut k = Kept::new();
        let a = fake_resource();
        let start = 0x30_0000_0000;
        for at in [start, start + 4 * MIB - 1, start + 4 * MIB, start + 8 * MIB - 256, u64::MAX - 255, 0] {
            put(&mut k.m, at, structure(&a, at ^ 0x100, false));
        }
        assert_eq!(k.step(), [0, bucket(start), bucket(start) + 1, bucket(u64::MAX)]);
        assert_eq!(k.chunks.values().map(|c| c.offsets.len()).sum::<usize>(), 6);
    }

    #[test]
    fn a_long_run_of_changes_keeps_the_chunks_equal_to_the_map() {
        let mut k = Kept::new();
        let buffers = [fake_resource(), fake_resource(), fake_resource()];
        let mut seed = 0x9E37_79B9_7F4A_7C15u64;
        let mut next = |n: u64| {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            seed % n
        };
        for step in 0..4000u64 {
            // (few names, so most steps reuse an address)
            let at = 0x40_0000_0000 + next(8) * 3 * MIB + next(4) * 256;
            if next(3) == 0 {
                gone(&mut k.m, at);
            } else {
                let s = structure(&buffers[next(3) as usize], next(16) * 256, next(5) == 0);
                put(&mut k.m, at, s);
            }
            if step % 3 == 0 {
                k.step();
            }
        }
        k.step();
    }

    #[test]
    fn the_first_table_reads_the_whole_map() {
        let mut k = Kept::new();
        let a = fake_resource();
        for i in 0..10 {
            put(&mut k.m, 0x50_0000_0000 + i * 3 * MIB, structure(&a, i * 256, false));
        }
        // (marks lost)
        take_dirty();
        drop(refresh(&mut k.chunks, &k.m, Dirty { all: true, buckets: None }));
        assert!(k.step().is_empty());
        assert_eq!(k.chunks.values().map(|c| c.offsets.len()).sum::<usize>(), 10);
    }

    #[test]
    fn the_upload_lays_chunks_out_as_one_table() {
        for entries in [0usize, 1, 16, 17, 1000] {
            let (offsets_at, len) = layout(entries);
            assert_eq!((offsets_at % 256, len % 256), (0, 0));
            assert!(offsets_at >= 16 && offsets_at >= entries as u64 * 16);
            assert!(len >= offsets_at + 16 && len >= offsets_at + entries as u64 * 4);
        }
        let table: Vec<u64> = (0..34).collect();
        let offsets: Vec<u32> = (100..117).collect();
        let (offsets_at, len) = layout(17);
        let write = |parts: &[(&[u64], &[u32])]| {
            let mut out = vec![0u64; len as usize / 8];
            // SAFETY: the layout's bytes.
            unsafe { fill(out.as_mut_ptr().cast(), offsets_at, parts.iter().copied()) };
            out
        };
        let whole = write(&[(&table, &offsets)]);
        assert_eq!(whole[..34], table);
        assert_eq!(
            whole,
            write(&[(&table[..6], &offsets[..3]), (&table[6..8], &offsets[3..4]), (&table[8..], &offsets[4..])])
        );
    }
}
