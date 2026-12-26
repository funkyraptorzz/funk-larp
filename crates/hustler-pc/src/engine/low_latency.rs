//! Where the engine's update and its drawing begin: for Reflex, where that is there ([`crate::streamline`]), and for what the player changes
//! ([`crate::settings::frame_begins`]).
use std::sync::atomic::{AtomicUsize, Ordering::Acquire};

use larp_game::hooks::Hooks;

use crate::{settings, streamline};

static TICK: AtomicUsize = AtomicUsize::new(0);
static POST: AtomicUsize = AtomicUsize::new(0);

/// One update of the game: the pads are read in it, and at its end the frame's draws are made.
extern "system" fn tick(state: usize) -> usize {
    // SAFETY: the function whose place this took.
    let engine: extern "system" fn(usize) -> usize = unsafe { std::mem::transmute(TICK.load(Acquire)) };
    streamline::ticks();
    let done = engine(state);
    streamline::ticked();
    done
}

/// The thread that draws begins a frame (0: a usual one).
extern "system" fn post(kind: u64) -> u64 {
    // SAFETY: as above.
    let engine: extern "system" fn(u64) -> u64 = unsafe { std::mem::transmute(POST.load(Acquire)) };
    if kind == 0 && streamline::there() {
        streamline::posted();
    }
    settings::frame_begins();
    engine(kind)
}

/// # Safety
/// See [`super::install`].
pub(super) unsafe fn install(base: usize, hooks: &'static Hooks) -> Result<(), String> {
    let posts = super::known(hooks.post_frame_token, "the beginning of a frame")?;
    streamline::camera::at(base);
    // SAFETY: by contract.
    unsafe { super::before(base, &posts, post as *const () as usize, &POST, "the beginning of a frame")? };
    if !streamline::there() {
        return Ok(());
    }
    let ticks = super::known(hooks.ingame_tick, "the game's update")?;
    // SAFETY: by contract.
    unsafe { super::before(base, &ticks, tick as *const () as usize, &TICK, "the game's update") }
}
