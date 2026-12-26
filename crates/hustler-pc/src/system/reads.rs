//! Reads from the game's files, done by threads of ours (docs/PC_SYSTEM.md, "Files").
//!
//! The console had a piece of hardware that read, unpacked and put in place what the engine asked for. Here a few threads do: each takes the next
//! read, has it from Windows, unpacks it into its place and says that it has landed. What is urgent goes first, but not at the cost of everything
//! else ([`Lanes`]). The first of them stand where the game's own threads do; more stand behind the rest of the process, for when there is much to
//! read ([`Threads`]).

use std::collections::{BTreeMap, VecDeque};
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering::Relaxed, Ordering::SeqCst};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, OnceLock};
use std::time::Instant;

use larp_formats::bcpack::{self, Tables};
use windows_sys::Win32::System::Threading::{
    GetCurrentThread, INFINITE, SetThreadPriority, THREAD_PRIORITY_BELOW_NORMAL, THREAD_PRIORITY_NORMAL, WaitOnAddress, WakeByAddressAll,
};

use super::files::File;
use super::store::{Key, Store};
use crate::render::{Landing, landed, landing};

/// How many threads read.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Threads {
    /// These take whatever is next.
    pub(super) first: usize,
    /// These take what the first ones do not get to, of what is urgent only when there is too much of it ([`Lanes::MANY`]), and unpack it in what the rest
    /// of the process leaves of the processor, as all of Fidelity's do.
    pub(super) behind: usize,
}

impl Threads {
    /// As many as `LARP_DSTORAGE_WORKERS` asks for, or else one for each of the processor's, as far as the PC's memory (in whole GiB) goes. The first
    /// ones of them are a quarter of the processor's, for the game wants most of it.
    pub(super) fn of(asked: Option<usize>, processors: usize, memory: Option<u64>) -> Threads {
        const MOST: usize = 64;
        // (Windows says a little less than what is built in: a PC with 32 GiB has 31. These are Fidelity's numbers, but for 16 and 24 GiB, where it has
        // 4 and 6, as of the threads that compile, which take half a GiB each. One of these keeps 40 MiB at the most, and with 4 of them a processor with
        // 16 threads has nobody behind the first ones.)
        let by_memory = match memory {
            Some(..=11) => 4,
            Some(..=24) => 8,
            Some(..=32) => 12,
            Some(..=64) => 16,
            Some(_) => 24,
            None => 8,
        };
        let first = (processors / 4).clamp(2, 6);
        let all = asked.map_or(processors.min(by_memory).max(first), |asked| asked.clamp(1, MOST));
        Threads { first: first.min(all), behind: all.saturating_sub(first) }
    }
}

/// What was done to a file's bytes, and has to be undone.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Packing {
    None,
    /// zlib.
    Stream,
    /// A texture of the format BC1…BC7, by that number, packed the console's own way.
    Blocks(u8),
}

/// Where a read has its bytes from.
#[derive(Clone, Copy)]
pub(super) enum Source {
    /// This file, from this byte on.
    File(&'static File, u64),
    /// Memory of the engine's.
    Memory(usize),
}

/// One read: so many bytes, unpacked to so many, to an address.
#[derive(Clone, Copy)]
pub(super) struct Read {
    pub(super) from: Source,
    pub(super) stored: u32,
    pub(super) packing: Packing,
    pub(super) to: usize,
    pub(super) bytes: u32,
}

/// How many reads somebody waits for are still on their way.
#[derive(Default)]
pub(super) struct Left {
    reads: AtomicU32,
    /// How many of them did not work.
    failed: AtomicU32,
}

impl Left {
    pub(super) fn none(&self) -> bool {
        self.reads.load(SeqCst) == 0
    }

    pub(super) fn add(&self, reads: usize) {
        self.reads.fetch_add(reads as u32, SeqCst);
    }

    fn one_less(&self, ok: bool) {
        if !ok {
            self.failed.fetch_add(1, SeqCst);
        }
        if self.reads.fetch_sub(1, SeqCst) == 1 {
            // SAFETY: an address nobody writes through here.
            unsafe { WakeByAddressAll(self.reads.as_ptr().cast()) };
        }
    }

    /// Until there are none.
    pub(super) fn wait(&self) {
        loop {
            let left = self.reads.load(SeqCst);
            if left == 0 {
                return;
            }
            // SAFETY: both hold four bytes; it returns when they differ, or somebody says that they do.
            unsafe { WaitOnAddress(self.reads.as_ptr().cast(), (&raw const left).cast(), 4, INFINITE) };
        }
    }
}

/// A read on its way.
pub(super) struct Underway {
    read: Read,
    landing: Landing,
    left: Arc<Left>,
    since: Instant,
    number: u64,
}

impl Underway {
    /// (The renderer is asked at once where it goes: what a texture is read into is known by its address only until all of it is there.)
    pub(super) fn new(read: Read, left: Arc<Left>) -> Underway {
        Underway { landing: landing(read.to, read.bytes as usize), read, left, since: Instant::now(), number: 0 }
    }

    /// What it takes of the threads' time, more or less.
    fn cost(&self) -> u64 {
        (16 << 10) + u64::from(self.read.stored.max(self.read.bytes))
    }
}

/// How urgent a read is: what plays next, what the player is about to see, the rest.
pub(super) const URGENT: usize = 0;
pub(super) const SOON: usize = 1;
pub(super) const SOMETIME: usize = 2;

/// The reads nobody has begun yet, by how urgent they are. Each kind pays for what it takes, the more urgent ones less, and the one that has paid
/// least is next.
#[derive(Default)]
struct Lanes {
    waiting: [VecDeque<Underway>; 3],
    paid: [u64; 3],
    /// How many threads wait for something to do, of the first ones and of those behind. (One that was woken counts until it is back.)
    idle: [usize; 2],
    /// So many urgent reads are left to the first threads.
    patient: usize,
}

impl Lanes {
    const PRICE: [u64; 3] = [1, 4, 16];
    /// So many urgent reads each of the first threads does in about a hundredth of a second (a third of a millisecond each, by players' logs). In play it
    /// seldom comes to that. While a world is loaded thousands wait at once, some for a third of a second, and the engine calls nearly all it reads
    /// urgent: without this those behind never had anything to do.
    const MANY: usize = 32;

    fn add(&mut self, lane: usize, reads: impl Iterator<Item = Underway>) {
        // (One that had nothing to do cannot save up for later.)
        if self.waiting[lane].is_empty()
            && let Some(least) = (0..3).filter(|&other| !self.waiting[other].is_empty()).map(|other| self.paid[other]).min()
        {
            self.paid[lane] = self.paid[lane].max(least);
        }
        self.waiting[lane].extend(reads);
    }

    /// The next one, for one of the first threads or for one of those behind.
    fn next(&mut self, behind: bool) -> Option<Underway> {
        let least = if behind && self.waiting[URGENT].len() <= self.patient { SOON } else { URGENT };
        let lane = (least..3).filter(|&lane| !self.waiting[lane].is_empty()).min_by_key(|&lane| self.paid[lane])?;
        let next = self.waiting[lane].pop_front()?;
        self.paid[lane] += next.cost() * Self::PRICE[lane];
        Some(next)
    }

    /// How many of the threads behind to wake: one for each read the first ones have nobody for, if it is one they take.
    fn wanted_behind(&self) -> usize {
        let urgent = self.waiting[URGENT].len();
        let others = self.waiting[SOON].len() + self.waiting[SOMETIME].len();
        let theirs = others + urgent.saturating_sub(self.patient);
        (urgent + others).saturating_sub(self.idle[0]).min(theirs).min(self.idle[1])
    }
}

/// The bytes something is being read into, for whoever wants to give that memory to somebody else.
#[derive(Default)]
struct Places {
    /// By where they begin (and by the read's number: there may be two), up to [`Places::SHORT`] bytes of them.
    short: BTreeMap<(usize, u64), usize>,
    long: Vec<(usize, u64, usize)>,
}

impl Places {
    const SHORT: usize = 1 << 20;

    fn add(&mut self, at: usize, number: u64, bytes: usize) {
        if bytes <= Self::SHORT {
            self.short.insert((at, number), bytes);
        } else {
            self.long.push((at, number, bytes));
        }
    }

    fn remove(&mut self, at: usize, number: u64) {
        if self.short.remove(&(at, number)).is_none() {
            self.long.retain(|&(_, other, _)| other != number);
        }
    }

    fn any_in(&self, at: usize, bytes: usize) -> bool {
        let end = at.saturating_add(bytes);
        let meets = |from: usize, bytes: usize| from < end && from.saturating_add(bytes) > at;
        let first = at.saturating_sub(Self::SHORT);
        self.short.range((first, 0)..(end, 0)).any(|(&(from, _), &bytes)| meets(from, bytes)) || self.long.iter().any(|&(from, _, bytes)| meets(from, bytes))
    }
}

/// What has been done since the last time somebody asked.
#[derive(Default)]
struct Counts {
    reads: AtomicU64,
    /// Those of them that the threads behind did.
    behind: AtomicU64,
    stored: AtomicU64,
    bytes: AtomicU64,
    kept: AtomicU64,
    reading: AtomicU64,
    unpacking: AtomicU64,
    /// The longest a read has waited for its turn, in microseconds.
    waited: AtomicU64,
    failed: AtomicU64,
}

/// The threads and what they have to do.
struct Reads {
    lanes: Mutex<Lanes>,
    /// Something to do, for the first threads and for those behind.
    more: [Condvar; 2],
    places: Mutex<Places>,
    numbers: AtomicU64,
    store: Option<Store>,
    tables: Option<Tables>,
    counts: Counts,
}

static READS: OnceLock<Reads> = OnceLock::new();

fn lock<T>(what: &Mutex<T>) -> MutexGuard<'_, T> {
    what.lock().unwrap_or_else(|e| e.into_inner())
}

/// This thread stands behind the rest of the process until this goes. (It holds nothing then that anybody could wait for: with the processor full
/// it might not get on for a while.)
struct Behind;

impl Behind {
    fn now() -> Behind {
        // SAFETY: this thread's own place among the others.
        unsafe { SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_BELOW_NORMAL) };
        Behind
    }
}

impl Drop for Behind {
    fn drop(&mut self) {
        // SAFETY: as above.
        unsafe { SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_NORMAL) };
    }
}

/// What a thread keeps for its reads.
#[derive(Default)]
struct Room {
    /// It is one of those behind.
    behind: bool,
    packed: Vec<u8>,
    other: Vec<u8>,
    unpacker: Option<larp_deflate::Decompressor>,
}

impl Room {
    /// What only one read in many has needed goes again.
    fn tidy(&mut self) {
        const KEPT: usize = 16 << 20;
        for buffer in [&mut self.packed, &mut self.other] {
            if buffer.capacity() > KEPT {
                *buffer = Vec::new();
            }
        }
    }
}

/// What is wrong with a read.
enum Wrong {
    /// Its bytes are not to be had.
    Gone(String),
    /// They make no sense.
    Damaged(String),
}

impl<T: Into<String>> From<T> for Wrong {
    fn from(why: T) -> Wrong {
        Wrong::Damaged(why.into())
    }
}

/// The first so many bytes of a buffer, which grows for them.
fn part(buffer: &mut Vec<u8>, bytes: usize) -> &mut [u8] {
    if buffer.len() < bytes {
        buffer.resize(bytes, 0);
    }
    &mut buffer[..bytes]
}

impl Reads {
    /// `first`: so many of the first threads there will be.
    fn new(first: usize, store: Option<Store>) -> Reads {
        let tables = Tables::builtin().inspect_err(|why| tracing::error!("files: no packed texture can be read: {why:?}")).ok();
        Reads {
            lanes: Mutex::new(Lanes { patient: first * Lanes::MANY, ..Lanes::default() }),
            more: Default::default(),
            places: Mutex::default(),
            numbers: AtomicU64::new(1),
            store,
            tables,
            counts: Counts::default(),
        }
    }

    /// Begins with these, when their turn comes.
    fn start(&self, lane: usize, mut reads: Vec<Underway>) {
        let first = self.numbers.fetch_add(reads.len() as u64, Relaxed);
        {
            let mut places = lock(&self.places);
            for (underway, number) in reads.iter_mut().zip(first..) {
                underway.number = number;
                if matches!(underway.landing, Landing::There) {
                    places.add(underway.read.to, number, underway.read.bytes as usize);
                }
            }
        }
        let n = reads.len();
        let behind = {
            let mut lanes = lock(&self.lanes);
            lanes.add(lane, reads.into_iter());
            lanes.wanted_behind()
        };
        let [first, others] = &self.more;
        if n == 1 { first.notify_one() } else { first.notify_all() }
        (0..behind).for_each(|_| others.notify_one());
    }

    /// The next read for one of the first threads, or for one of those behind, as soon as there is one.
    fn next(&self, behind: bool) -> Underway {
        let which = usize::from(behind);
        let mut lanes = lock(&self.lanes);
        loop {
            if let Some(next) = lanes.next(behind) {
                return next;
            }
            lanes.idle[which] += 1;
            lanes = self.more[which].wait(lanes).unwrap_or_else(|e| e.into_inner());
            lanes.idle[which] -= 1;
        }
    }

    /// What each thread does.
    fn work(&self, behind: bool) {
        let mut room = Room { behind, ..Room::default() };
        loop {
            let next = self.next(behind);
            self.counts.waited.fetch_max(next.since.elapsed().as_micros() as u64, Relaxed);
            self.finish(next, &mut room);
        }
    }

    /// Does a read, and says so.
    fn finish(&self, underway: Underway, room: &mut Room) {
        let Underway { read, landing, left, number, .. } = underway;
        let there = matches!(landing, Landing::There);
        let ok = !matches!(landing, Landing::Across) && self.do_it(&read, room);
        self.counts.reads.fetch_add(1, Relaxed);
        self.counts.behind.fetch_add(u64::from(room.behind), Relaxed);
        if !ok {
            self.counts.failed.fetch_add(1, Relaxed);
        }
        landed(landing, read.bytes as usize, ok);
        if there {
            lock(&self.places).remove(read.to, number);
        }
        left.one_less(ok);
    }

    /// Whether the bytes are in their place. If not, there are noughts.
    fn do_it(&self, read: &Read, room: &mut Room) -> bool {
        if read.bytes == 0 {
            return true;
        }
        if read.to == 0 {
            said(read, "there is no place for it");
            return false;
        }
        // SAFETY: the place is the engine's for this read, or the renderer's, which has as many bytes; nobody else touches it until it has landed.
        let out = unsafe { std::slice::from_raw_parts_mut(read.to as *mut u8, read.bytes as usize) };
        let mut why = String::new();
        // (Damaged bytes are read once more.)
        for _ in 0..2 {
            let done = self.unpacked(read, out, room);
            room.tidy();
            match done {
                Ok(n) => {
                    out[n..].fill(0);
                    self.counts.stored.fetch_add(u64::from(read.stored), Relaxed);
                    self.counts.bytes.fetch_add(n as u64, Relaxed);
                    return true;
                }
                Err(Wrong::Damaged(wrong)) => why = wrong,
                Err(Wrong::Gone(wrong)) => {
                    why = wrong;
                    break;
                }
            }
        }
        said(read, &why);
        out.fill(0);
        false
    }

    /// Fills `out` from its beginning on, and says how far.
    fn unpacked(&self, read: &Read, out: &mut [u8], room: &mut Room) -> Result<usize, Wrong> {
        let stored = read.stored as usize;
        if read.packing == Packing::None {
            let out = out.get_mut(..stored).ok_or("it is longer than its place")?;
            self.have(read, out)?;
            return Ok(stored);
        }
        let Room { behind, packed, other, unpacker } = room;
        let key = match (read.packing, read.from, &self.store) {
            (Packing::Blocks(format), Source::File(file, at), Some(store)) => {
                let key = Key::new(file, at, read.stored, read.bytes, format);
                let began = Instant::now();
                let n = store.get(&key, &file.name, out, other);
                self.counts.reading.fetch_add(began.elapsed().as_micros() as u64, Relaxed);
                if let Some(n) = n {
                    self.counts.kept.fetch_add(1, Relaxed);
                    return Ok(n);
                }
                Some((store, key, file))
            }
            _ => None,
        };
        let packed = match read.from {
            // SAFETY: the engine's memory, which has as many bytes until the read has landed.
            Source::Memory(at) => unsafe { std::slice::from_raw_parts(at as *const u8, stored) },
            Source::File(..) => {
                let packed = part(packed, stored);
                self.have(read, packed)?;
                &*packed
            }
        };
        let began = Instant::now();
        let after_the_rest = behind.then(Behind::now);
        let n = match read.packing {
            Packing::Blocks(format) => {
                let tables = self.tables.as_ref().ok_or("there are no tables for it")?;
                bcpack::decode(format, packed, out, tables).map(|()| out.len()).map_err(|e| format!("a packed texture: {e:?}"))
            }
            _ => {
                if unpacker.is_none() {
                    *unpacker = larp_deflate::Decompressor::new();
                }
                unpacker.as_mut().ok_or("no memory to unpack it")?.zlib(packed, out).map_err(|e| format!("a packed stream: {e:?}"))
            }
        }?;
        drop(after_the_rest);
        self.counts.unpacking.fetch_add(began.elapsed().as_micros() as u64, Relaxed);
        if let Some((store, key, file)) = key {
            store.keep(key, &file.name, &out[..n]);
        }
        Ok(n)
    }

    /// The bytes as they are stored.
    fn have(&self, read: &Read, out: &mut [u8]) -> Result<(), Wrong> {
        match read.from {
            Source::File(file, at) => {
                let began = Instant::now();
                file.read(at, out).map_err(|e| Wrong::Gone(e.to_string()))?;
                self.counts.reading.fetch_add(began.elapsed().as_micros() as u64, Relaxed);
            }
            // SAFETY: the engine's memory, which has as many bytes until the read has landed.
            Source::Memory(at) => out.copy_from_slice(unsafe { std::slice::from_raw_parts(at as *const u8, out.len()) }),
        }
        Ok(())
    }
}

/// A read went wrong.
fn said(read: &Read, why: &str) {
    static SAID: AtomicU64 = AtomicU64::new(0);
    if SAID.fetch_add(1, Relaxed) < 32 {
        let from = match read.from {
            Source::File(file, at) => format!("{} at {at:#x}", file.name),
            Source::Memory(at) => format!("memory at {at:#x}"),
        };
        tracing::error!("files: {} bytes of {from} ({:?}, {} unpacked) cannot be read: {why}", read.stored, read.packing, read.bytes);
    }
}

fn reads() -> &'static Reads {
    READS.get().expect("the threads are there before the game")
}

/// Begins with these, when their turn comes.
pub(super) fn start(lane: usize, all: Vec<Underway>) {
    reads().start(lane, all);
}

/// Does these, comes back when all of them are done, and says whether all of them worked.
pub(super) fn now(all: Vec<Read>) -> bool {
    thread_local! {
        static ROOM: std::cell::RefCell<Room> = std::cell::RefCell::default();
    }
    /// So many whoever asks does alone: the threads would not have woken up sooner.
    const ALONE: usize = 2;
    let left = Arc::new(Left::default());
    left.add(all.len());
    let mut all: Vec<Underway> = all.into_iter().map(|read| Underway::new(read, left.clone())).collect();
    let mine = if all.len() <= ALONE { all.split_off(0) } else { Vec::new() };
    if !all.is_empty() {
        start(URGENT, all);
    }
    for read in mine {
        ROOM.with_borrow_mut(|room| reads().finish(read, room));
    }
    left.wait();
    left.failed.load(SeqCst) == 0
}

/// Whether something is being read into these bytes.
pub(super) fn into(at: usize, bytes: usize) -> bool {
    READS.get().is_some_and(|reads| lock(&reads.places).any_in(at, bytes))
}

/// How it goes, for the log.
pub(super) fn line() -> String {
    let Some(reads) = READS.get() else { return "files: none yet".into() };
    let take = |count: &AtomicU64| count.swap(0, Relaxed);
    let (counts, mb) = (&reads.counts, |bytes: u64| bytes as f64 / (1 << 20) as f64);
    let waiting: usize = lock(&reads.lanes).waiting.iter().map(VecDeque::len).sum();
    format!(
        "files: {} reads, {} of them by the threads behind, {:.1} MiB to {:.1} MiB, {} textures as they were kept; {} ms reading, {} ms unpacking, {} ms the longest wait, {waiting} waiting, {} tried again, {} failed; {}",
        take(&counts.reads),
        take(&counts.behind),
        mb(take(&counts.stored)),
        mb(take(&counts.bytes)),
        take(&counts.kept),
        take(&counts.reading) / 1000,
        take(&counts.unpacking) / 1000,
        take(&counts.waited) / 1000,
        super::files::AGAIN.load(Relaxed),
        take(&counts.failed),
        reads.store.as_ref().map_or_else(|| "nothing is kept".into(), Store::line),
    )
}

/// Starts the threads.
pub(super) fn install(threads: Threads, store: Option<Store>) -> Result<(), String> {
    let Threads { first, behind } = threads;
    if READS.set(Reads::new(first, store)).is_err() {
        return Err("the threads that read are there already".into());
    }
    for i in 0..first.max(1) {
        std::thread::Builder::new()
            .name(format!("pc-reads-{i}"))
            .spawn(|| reads().work(false))
            .map_err(|e| format!("a thread that reads files: {e}"))?;
    }
    // (It goes without one of these, too.)
    let begun = |i: &usize| std::thread::Builder::new().name(format!("pc-reads-{}", first + i)).spawn(|| reads().work(true)).is_ok();
    let behind = (0..behind).take_while(begun).count();
    tracing::info!("files: {first} threads read, and {behind} more behind the rest of the process");
    if reads().store.is_some() {
        std::thread::Builder::new()
            .name("pc-kept".into())
            .spawn(|| reads().store.as_ref().map(Store::work))
            .map_err(|e| format!("the thread that keeps textures: {e}"))?;
    }
    Ok(())
}

#[cfg(test)]
#[path = "reads_tests.rs"]
mod tests;
