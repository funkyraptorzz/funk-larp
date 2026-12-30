//! Helper thread that looks ahead at 64-record blocks of an RT scene walk
//! while the walk thread commits earlier blocks in original order.

use std::cell::UnsafeCell;
use std::os::windows::io::AsRawHandle;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread::JoinHandle;
use std::time::Duration;

use enginehook_rt_gather::handover::Board;
use enginehook_rt_gather::head::Head;
use enginehook_rt_gather::mem::Process;
use enginehook_rt_gather::title::Elsewhere;
use enginehook_rt_gather::walk::{Looks, look_block_while};
use enginehook_rt_gather::world::World;
use windows_sys::Win32::System::Threading::{SetThreadPriority, THREAD_PRIORITY_ABOVE_NORMAL, THREAD_PRIORITY_NORMAL};

use super::{Asked, BLOCK, Places};

pub(super) const HELPERS: usize = 1;
pub(super) const PROCESSORS: usize = 12;
const DESKS: usize = 2;
const ROOM: usize = 256;
const PATIENCE: Duration = Duration::from_secs(2);

static TAKEN: AtomicBool = AtomicBool::new(false);

pub(super) fn take(taken: bool) {
    TAKEN.store(taken, Ordering::Relaxed);
}

pub(super) fn taken() -> bool {
    TAKEN.load(Ordering::Relaxed)
}

#[derive(Clone, Copy)]
struct Job {
    scene: u64,
    world: World,
    head: Head,
    end: u32,
    mxcsr: u32,
    kind: u32,
}

struct Desk {
    held: AtomicBool,
    board: Board<Looks>,
    job: UnsafeCell<Option<Job>>,
}

// SAFETY: `job` is written only by the walk holding `desk` while `board` is closed.
unsafe impl Sync for Desk {}

static DESK: OnceLock<[Desk; DESKS]> = OnceLock::new();
static CREW: OnceLock<Vec<JoinHandle<()>>> = OnceLock::new();

fn mxcsr() -> u32 {
    let mut value = 0u32;
    // SAFETY: stores MXCSR into local.
    unsafe { std::arch::asm!("stmxcsr [{}]", in(reg) &raw mut value, options(nostack, preserves_flags)) };
    value
}

fn set_mxcsr(value: u32) {
    // SAFETY: loads MXCSR saved from walk thread.
    unsafe { std::arch::asm!("ldmxcsr [{}]", in(reg) &raw const value, options(nostack, preserves_flags, readonly)) };
}

fn desks() -> &'static [Desk; DESKS] {
    DESK.get_or_init(|| {
        std::array::from_fn(|_| Desk {
            held: AtomicBool::new(false),
            board: Board::new(ROOM, HELPERS, Looks::default),
            job: UnsafeCell::new(None),
        })
    })
}

fn crew(places: &'static Places) -> Option<&'static [JoinHandle<()>]> {
    let slice = CREW.get_or_init(|| {
        let desks = desks();
        (0..HELPERS)
            .filter_map(|me| {
                std::thread::Builder::new()
                    .name(format!("rt-gather-helper-{me}"))
                    .spawn(move || run(me, desks, places))
                    .map_err(|e| tracing::warn!("rt-gather: failed to spawn helper {me}: {e}"))
                    .ok()
            })
            .collect()
    });
    (!slice.is_empty()).then_some(slice.as_slice())
}

fn run(me: usize, desks: &'static [Desk; DESKS], places: &'static Places) -> ! {
    // SAFETY: helper reads title memory only while a walk's board is open.
    let m = unsafe { Process::new() };
    let asked = Asked(places);
    loop {
        let mut looked = 0;
        for desk in desks {
            if !desk.board.enter(me) {
                continue;
            }
            // SAFETY: job is immutable while board is open.
            if let Some(job) = unsafe { *desk.job.get() } {
                set_mxcsr(job.mxcsr);
                let title = Elsewhere::new(&asked, job.kind);
                looked += desk.board.help(|k, rows, hold| {
                    rows.clear();
                    rows.afar = true;
                    let from = k as u32 * BLOCK;
                    look_block_while(&m, &title, &job.world, &job.head, job.scene, from, job.end.min(from + BLOCK), rows, || hold.on());
                });
            }
            desk.board.leave(me);
        }
        if looked == 0 {
            std::thread::park();
        }
    }
}

pub(super) struct Helped {
    places: &'static Places,
    desk: &'static Desk,
}

pub(super) fn open(places: &'static Places, scene: u64, world: World, head: Head, end: u32, use_help: bool) -> Option<Helped> {
    if !use_help {
        return None;
    }
    let blocks = end.div_ceil(BLOCK) as usize;
    if !(2..=ROOM).contains(&blocks) {
        return None;
    }
    let kind = places.thread_kind()?;
    let crew = crew(places)?;
    if crew.iter().any(JoinHandle::is_finished) {
        return None;
    }
    let desk = desks()
        .iter()
        .find(|desk| desk.held.compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst).is_ok())?;
    // SAFETY: desk is exclusively held and board is closed.
    unsafe { *desk.job.get() = Some(Job { scene, world, head, end, mxcsr: mxcsr(), kind }) };
    desk.board.open(blocks);
    for helper in crew {
        helper.thread().unpark();
    }
    Some(Helped { places, desk })
}

fn lift(helper: &JoinHandle<()>, up: bool) {
    // Never use THREAD_PRIORITY_TIME_CRITICAL: FUNK 3 runs in HIGH_PRIORITY_CLASS,
    // where TIME_CRITICAL becomes priority 31 and starves DWM / DLSS-G / Reflex.
    let to = if up { THREAD_PRIORITY_ABOVE_NORMAL } else { THREAD_PRIORITY_NORMAL };
    // SAFETY: live thread handle.
    unsafe { SetThreadPriority(helper.as_raw_handle() as _, to) };
}

impl Helped {
    pub(super) fn fetch<'a>(&mut self, k: usize, own: &'a mut Looks, look: impl FnMut(usize, &mut Looks)) -> &'a Looks {
        let (rows, _) = self.desk.board.fetch(k, own, look);
        rows
    }

    pub(super) fn close(self) {
        if let Some(crew) = crew(self.places) {
            if let Err((helper, _)) = self.desk.board.close_within(PATIENCE, |h, up| lift(&crew[h], up)) {
                tracing::error!(helper, "rt-gather: helper thread did not leave walk within timeout");
            }
        }
        self.desk.held.store(false, Ordering::SeqCst);
    }
}
