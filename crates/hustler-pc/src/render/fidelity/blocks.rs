//! Fidelity's texture detail fix, for every pixel program that wants it (`docs/PC_RENDER.md`, "Blocks of four"). It is always on.
//!
//! Many programs read a texture for only some pixels of a block of two by two: where a road fades from one layer into the next, for one. How coarse
//! a texture is read the card takes from how far apart the four pixels' places in it are. On the console all four come along to such a read. In the pack's
//! programs those that have no use for it do not, so the card goes by places nobody worked out, and takes another level: dark specks on roads in the
//! sun. Fidelity's translator brings the four together, as the console does.
//!
//! Which programs that concerns shows in the game's own programs, and those are nowhere before the engine hands them over. So threads that let everything
//! else go first look at each pixel program the engine makes a pipeline of, translate those it concerns, and keep them on disk. From the next start on
//! they are ours. Not at once: what was compiled before play was compiled with the pack's, and would be compiled again while somebody plays.
//!
//! A folder has them, a file each ([`kept`]), and a list of those that stay the pack's. What another translator made, or this one for another card, goes, and
//! everything is looked at again.
use std::collections::{BTreeSet, HashMap, HashSet, VecDeque};
use std::fs::{File, OpenOptions};
use std::io::{ErrorKind, Seek, SeekFrom, Write};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex, OnceLock, PoisonError};
use std::time::Duration;

use larp_shader::emit;
use windows::Win32::System::Threading::{GetCurrentThread, SetThreadPriority, THREAD_PRIORITY_BELOW_NORMAL};

use super::super::desc::Stage;
use super::{Ours, STACK, kept, lock, made_of};

/// `0`: all of them stay the pack's (to compare).
const SWITCH: &str = "LARP_TEXTURE_DETAIL_FIX";
/// In the folder of Fidelity's programs.
const FOLDER: &str = "blocks";
/// Those that stay the pack's: behind a tag and the name of what looked at them ([`kept::every`]) eight bytes each.
const STAY: &str = "stay.bin";
const TAG: &[u8; 8] = b"FIDSTAY1";
const HEAD: usize = 40;
/// Threads that look and translate.
const THREADS: usize = 2;

fn on() -> bool {
    !std::env::var(SWITCH).is_ok_and(|v| matches!(v.trim(), "0" | "off"))
}

/// The programs that are ours in a run that begins now, for [`super::state`]. (`folder`: Fidelity's.)
pub(super) fn state(folder: &Path) -> BTreeSet<u64> {
    if on() { found(&folder.join(FOLDER), &kept::every()).unwrap_or_default().0 } else { BTreeSet::new() }
}

/// What earlier runs left: the programs that are ours, and those that stay the pack's. None: nothing, or nothing made of what `key` names.
fn found(folder: &Path, key: &[u8; 32]) -> Option<(BTreeSet<u64>, HashSet<u64>)> {
    let list = std::fs::read(folder.join(STAY)).ok()?;
    let stay: HashSet<u64> = list.strip_prefix(TAG)?.strip_prefix(key)?.chunks_exact(8).map(|h| u64::from_le_bytes(h.try_into().expect("eight bytes"))).collect();
    let made = std::fs::read_dir(folder).ok()?.flatten().filter_map(|f| of_file(f.file_name().to_str()?));
    Some((made.filter(|hash| !stay.contains(hash)).collect(), stay))
}

fn file(hash: u64) -> String {
    format!("{hash:016x}.made")
}

fn of_file(name: &str) -> Option<u64> {
    u64::from_str_radix(name.strip_suffix(".made")?, 16).ok()
}

/// A program and its form with the quad mask.
type Forms = (Ours, Option<Ours>);

pub(super) struct Blocks {
    folder: PathBuf,
    /// Names all that any of them is made of.
    key: [u8; 32],
    /// Those that are ours in this run, each read when it is first asked for. None in there: it does not read, and is the pack's.
    ours: HashMap<u64, OnceLock<Option<Forms>>>,
    books: Mutex<Books>,
    /// Something is in the queue.
    work: Condvar,
}

struct Books {
    /// Whatever needs no look (any more).
    seen: HashSet<u64>,
    queue: VecDeque<(u64, Arc<[u8]>)>,
    /// The threads are there.
    begun: bool,
    at_work: usize,
    /// In this run: so many were looked at, so many of them made, and what the log has of that.
    looked: usize,
    made: usize,
    told: usize,
    /// The file [`STAY`], to write on.
    stay: File,
    /// Those of ours the card refused.
    refused: HashSet<u64>,
}

impl Books {
    fn stays(&mut self, hash: u64) {
        // (Not written: the next run looks at it anew.)
        let _ = self.stay.write_all(&hash.to_le_bytes());
    }

    fn line(&self) -> String {
        format!("{} pixel programs were looked at, {} of them keep blocks of four whole from the next start on", self.looked, self.made)
    }
}

impl Blocks {
    /// None: a switch has it off, or nothing can be kept. `without`: those a switch leaves to the pack. (Behind [`super::host::tell`].)
    pub(super) fn open(folder: &Path, without: &HashSet<u64>) -> Option<Blocks> {
        if !on() {
            return None;
        }
        let folder = folder.join(FOLDER);
        let opened = Self::of(folder.clone(), kept::every(), without);
        opened.inspect_err(|e| tracing::warn!("PC renderer: the texture detail fix is off: {}: {e}", folder.display())).ok()
    }

    fn of(folder: PathBuf, key: [u8; 32], without: &HashSet<u64>) -> std::io::Result<Blocks> {
        let (mut ours, stay) = match found(&folder, &key) {
            Some(all) => all,
            None => {
                match std::fs::remove_dir_all(&folder) {
                    Err(e) if e.kind() != ErrorKind::NotFound => return Err(e),
                    _ => std::fs::create_dir_all(&folder)?,
                }
                std::fs::write(folder.join(STAY), [&TAG[..], &key].concat())?;
                Default::default()
            }
        };
        ours.retain(|hash| !without.contains(hash));
        let mut list = OpenOptions::new().write(true).open(folder.join(STAY))?;
        // (The last of it may be cut short.)
        list.set_len((HEAD + 8 * ((list.metadata()?.len() as usize - HEAD) / 8)) as u64)?;
        list.seek(SeekFrom::End(0))?;
        let seen = ours.iter().chain(&stay).chain(without).copied().collect();
        let books = Books { seen, queue: VecDeque::new(), begun: false, at_work: 0, looked: 0, made: 0, told: 0, stay: list, refused: HashSet::new() };
        let ours = ours.into_iter().map(|hash| (hash, OnceLock::new())).collect();
        Ok(Blocks { folder, key, ours, books: Mutex::new(books), work: Condvar::new() })
    }

    /// Names what one of them is made of. (Its own code is what its hash says.)
    fn key(&self, hash: u64) -> [u8; 32] {
        *blake3::Hasher::new().update(&self.key).update(&hash.to_le_bytes()).finalize().as_bytes()
    }

    /// Ours in the place of a pixel program of the pack's. None: it stays the pack's, in this run.
    pub(super) fn program(&self, hash: u64, quad: bool) -> Option<Ours> {
        let place = self.ours.get(&hash)?;
        if lock(&self.books).refused.contains(&hash) {
            return None;
        }
        let read = || {
            let path = self.folder.join(file(hash));
            let read = kept::mapped(&path, Stage::Pixel, &self.key(hash));
            if read.is_none() {
                tracing::warn!("PC renderer: {} is not as it was written; this run has the pack's, and the next makes it anew", path.display());
                let _ = std::fs::remove_file(&path);
            }
            read
        };
        let (whole, masked) = place.get_or_init(read).as_ref()?;
        if quad { masked.clone() } else { Some(whole.clone()) }
    }

    /// The engine makes a pipeline with this pixel program.
    pub(super) fn meet(self: &Arc<Self>, hash: u64, code: &[u8]) {
        let mut books = lock(&self.books);
        if !books.seen.insert(hash) {
            return;
        }
        books.queue.push_back((hash, code.into()));
        let begun = std::mem::replace(&mut books.begun, true);
        drop(books);
        self.work.notify_one();
        if !begun {
            (0..THREADS).for_each(|n| self.begin(n));
        }
    }

    fn begin(self: &Arc<Self>, n: usize) {
        let its = Arc::downgrade(self);
        let work = move || {
            // SAFETY: a plain call on the thread itself.
            let _ = unsafe { SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_BELOW_NORMAL) };
            while let Some(all) = its.upgrade() {
                all.work_on_one();
            }
        };
        if let Err(e) = std::thread::Builder::new().name(format!("fidelity blocks {n}")).stack_size(STACK).spawn(work) {
            tracing::warn!("PC renderer: no thread for the texture detail fix: {e}");
        }
    }

    /// The work of a thread: one program, or a short wait for one.
    fn work_on_one(&self) {
        let books = lock(&self.books);
        // (Not for ever: a thread ends when nobody else has this any more.)
        let mut books = self.work.wait_timeout_while(books, Duration::from_secs(1), |b| b.queue.is_empty()).unwrap_or_else(PoisonError::into_inner).0;
        let Some((hash, code)) = books.queue.pop_front() else {
            if books.at_work == 0 && books.told != books.looked {
                books.told = books.looked;
                tracing::info!("PC renderer: texture detail fix: {}", books.line());
            }
            return;
        };
        books.at_work += 1;
        drop(books);
        let made = catch_unwind(AssertUnwindSafe(|| look(hash, &code))).unwrap_or_else(|_| Err("the translator gave up".to_owned()));
        let made = made.unwrap_or_else(|why| {
            tracing::debug!("PC renderer: pixel program {hash:016x} would keep blocks of four whole, but stays the pack's: {why}");
            None
        });
        let written = made.map(|made| kept::write(&self.folder.join(file(hash)), &self.key(hash), &made));
        let mut books = lock(&self.books);
        books.at_work -= 1;
        books.looked += 1;
        match written {
            Some(Ok(())) => books.made += 1,
            // (Something no program made here has: it cannot be kept, by no run.)
            Some(Err(e)) if e.kind() == ErrorKind::Unsupported => books.stays(hash),
            Some(Err(e)) => tracing::debug!("PC renderer: {}: {e}; the next run makes it anew", self.folder.join(file(hash)).display()),
            None => books.stays(hash),
        }
    }

    /// The card took no pipeline with one of ours.
    pub(super) fn refused(&self, hash: u64) {
        let mut books = lock(&self.books);
        if self.ours.contains_key(&hash) && books.refused.insert(hash) {
            books.stays(hash);
        }
    }

    pub(super) fn line(&self) -> String {
        let books = lock(&self.books);
        format!("texture detail fix: {} pixel programs keep blocks of four whole, {} are to be looked at; {}", self.ours.len() - books.refused.len(), books.queue.len() + books.at_work, books.line())
    }
}

/// A pixel program made so that it keeps blocks of four whole. None: it does so as it is, or need not.
fn look(hash: u64, code: &[u8]) -> Result<Option<Forms>, String> {
    if !emit::takes_quads_together(code) {
        return Ok(None);
    }
    emit::quad_branches_taken();
    let made = made_of(hash, Stage::Pixel, code)?;
    // (None: only the form without that could be made. The pack has that.)
    Ok((emit::quad_branches_taken() > 0).then_some(made))
}

#[cfg(test)]
mod tests {
    use super::super::synthetic;
    use super::*;

    fn folder(name: &str) -> PathBuf {
        let folder = std::env::temp_dir().join("hustler_pc_render_test").join(format!("blocks-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        folder
    }

    /// Without its threads: the test does the work.
    fn open(folder: &Path, key: u8, without: &[u64]) -> Arc<Blocks> {
        let blocks = Blocks::of(folder.to_owned(), [key; 32], &without.iter().copied().collect()).unwrap();
        lock(&blocks.books).begun = true;
        Arc::new(blocks)
    }

    fn work(blocks: &Blocks) {
        while !lock(&blocks.books).queue.is_empty() {
            blocks.work_on_one();
        }
    }

    #[test]
    fn a_program_that_wants_whole_blocks_is_ours_from_the_next_run_on() {
        let folder = folder("next");
        let (wants, not) = (synthetic::left_pixels_of_each_four(), synthetic::all_pixels());
        let first = open(&folder, 1, &[]);
        for _ in 0..2 {
            first.meet(7, &wants);
            first.meet(8, &not);
            first.meet(9, b"no container");
        }
        assert_eq!(lock(&first.books).queue.len(), 3);
        work(&first);
        // Not in this run: what was compiled before it has the pack's.
        assert!(first.program(7, false).is_none());
        assert!(first.line().starts_with("texture detail fix: 0 pixel programs keep blocks of four whole, 0 are to be looked at; 3 pixel programs were looked at, 1 of them"), "{}", first.line());
        drop(first);
        let ours = |blocks: &Blocks| blocks.ours.keys().copied().collect::<Vec<_>>();
        let second = open(&folder, 1, &[]);
        assert_eq!((ours(&second), found(&folder, &[1; 32]).unwrap().0), (vec![7], BTreeSet::from([7])));
        let [whole, masked] = [false, true].map(|quad| second.program(7, quad).unwrap());
        assert!(whole.code.starts_with(b"DXBC") && masked.code.starts_with(b"DXBC") && *whole.code != *masked.code);
        assert_eq!(*whole.code, *made_of(7, Stage::Pixel, &wants).unwrap().0.code);
        assert!([8, 9].iter().all(|&hash| second.program(hash, false).is_none()));
        // Nobody looks twice.
        [7, 8, 9].into_iter().for_each(|hash| second.meet(hash, &wants));
        assert!(lock(&second.books).queue.is_empty());
        // A switch leaves one to the pack.
        let left = open(&folder, 1, &[7]);
        left.meet(7, &wants);
        assert!(ours(&left).is_empty() && lock(&left.books).queue.is_empty());
        drop((whole, masked, second, left));
        // Another translator, or another card: all of it anew.
        assert!(found(&folder, &[2; 32]).is_none());
        let other = open(&folder, 2, &[]);
        assert!(ours(&other).is_empty() && !folder.join(file(7)).exists());
        other.meet(8, &wants);
        work(&other);
        drop(other);
        assert_eq!(ours(&open(&folder, 2, &[])), [8]);
        let _ = std::fs::remove_dir_all(&folder);
    }

    #[test]
    fn what_the_card_refuses_or_the_disk_spoils_is_the_packs() {
        let folder = folder("refused");
        let wants = synthetic::left_pixels_of_each_four();
        let first = open(&folder, 1, &[]);
        (1..=3).for_each(|hash| first.meet(hash, &wants));
        work(&first);
        drop(first);
        // (The end of a list that was cut short is no program.)
        OpenOptions::new().append(true).open(folder.join(STAY)).unwrap().write_all(&[1, 2, 3]).unwrap();
        let mut spoiled = std::fs::read(folder.join(file(2))).unwrap();
        *spoiled.last_mut().unwrap() ^= 1;
        std::fs::write(folder.join(file(2)), spoiled).unwrap();
        let second = open(&folder, 1, &[]);
        assert!(second.program(1, false).is_some() && second.program(2, false).is_none() && second.program(3, true).is_some());
        second.refused(1);
        second.refused(1);
        second.refused(5);
        assert!(second.program(1, false).is_none() && second.program(3, false).is_some());
        assert!(second.line().starts_with("texture detail fix: 2 pixel"), "{}", second.line());
        drop(second);
        let (ours, stay) = found(&folder, &[1; 32]).unwrap();
        assert_eq!((ours, stay), (BTreeSet::from([3]), HashSet::from([1])));
        // (The spoiled one is met again, and made.)
        let third = open(&folder, 1, &[]);
        [1, 2, 3].into_iter().for_each(|hash| third.meet(hash, &wants));
        work(&third);
        drop(third);
        assert_eq!(found(&folder, &[1; 32]).unwrap().0, BTreeSet::from([2, 3]));
        let _ = std::fs::remove_dir_all(&folder);
    }
}
