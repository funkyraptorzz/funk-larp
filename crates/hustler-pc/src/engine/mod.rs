//! What is changed in the engine itself, apart from the functions that reached for the console (those are [`crate::render`]'s, [`crate::system`]'s
//! and the sound's): mistakes of its own that a PC brings out, sizes it has for one screen only, and what the player's settings ask of it.
//!
//! All of it is of one build of the game. Every change compares the bytes it replaces first; one that does not fit stops the start, for then the
//! program is not the one these tables are of.
use std::sync::atomic::AtomicUsize;

use larp_game::hooks::{Function, Hooks};

mod batch_contexts;
pub mod budget;
pub mod crowds;
pub mod effects;
mod enginehook_cpu;
pub mod first_person;
mod glass;
mod hair;
pub(crate) mod jobs;
mod joinwake;
pub mod letterbox;
mod low_latency;
mod near_far;
mod night_lights;
mod occlusion_raster;
pub(crate) mod order;
mod phone;
pub mod rain;
mod rain_range;
mod ranges;
mod records;
pub(crate) mod reflections;
mod rt_gather;
mod small;
mod stage;
mod tables;
mod textures;
mod tree_keys;
mod trees;
mod ultra_plus;
mod unheld;
pub mod threads;
pub mod timecycle;
pub mod view_angle;
mod watchdog;
mod water_order;
mod weather;
pub(crate) mod wide;

pub use small::leave_out_levels;

/// Where the engine has its functions and data.
pub fn places() -> Result<&'static Hooks, String> {
    larp_game::hooks::hooks(crate::title::BUILD).ok_or_else(|| "the engine: no table for this build of the game".into())
}

/// What a table must have for this build.
fn known<T>(entry: Option<T>, what: &str) -> Result<T, String> {
    entry.ok_or_else(|| format!("the engine: {what} is not in the table for this build"))
}

/// Puts `ours` before a function of the engine's, which can be called through `original` from then on.
///
/// # Safety
/// `f` is of the program mapped at `base`, of which nothing runs yet, and `ours` has the function's signature.
unsafe fn before(base: usize, f: &Function, ours: usize, original: &AtomicUsize, what: &str) -> Result<(), String> {
    // SAFETY: by contract; the bytes are compared.
    unsafe { larp_loader::detour(base + f.rva, f.entry, f.rip_relative, ours, original) }.map_err(|e| format!("the engine: {what} at +{:#x}: {e}", f.rva))
}

/// Changes some bytes of the engine's code.
///
/// # Safety
/// `rva` is in the program mapped at `base`, and nobody runs that code now.
unsafe fn change(base: usize, rva: usize, old: &[u8], new: &[u8], what: &str) -> Result<(), String> {
    // SAFETY: by contract; the bytes are compared.
    unsafe { larp_loader::patch(base + rva, old, new) }.map_err(|e| format!("the engine: {what} at +{rva:#x}: {e}"))
}

/// The calling thread's block of the program's thread-local data (nought: it has none).
pub(crate) fn thread_block() -> usize {
    let array: usize;
    // SAFETY: the thread's own pointer to its array of blocks.
    unsafe { std::arch::asm!("mov {}, gs:[0x58]", out(reg) array, options(nostack, readonly, preserves_flags)) };
    match larp_loader::title_tls_index() {
        // SAFETY: the array has a place for every module with such data.
        Some(slot) if array != 0 => unsafe { ((array + slot as usize * 8) as *const usize).read() },
        _ => 0,
    }
}

/// What came from Fidelity has been in the game with another program around it, but not with this one yet. What does not fit is left out, and the log
/// says so; each looks at everything it rests on before it changes anything.
fn or_without(done: Result<(), String>) {
    if let Err(why) = done {
        LEFT_OUT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        tracing::warn!("{why}: left out");
    }
}
static LEFT_OUT: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);

/// Puts all of them in place.
///
/// # Safety
/// The program of this build ([`crate::title::BUILD`]) is mapped at `base` and nothing of it runs yet; the settings are loaded.
pub unsafe fn install(base: usize) -> Result<(), String> {
    let hooks = places()?;
    // SAFETY: by contract.
    unsafe {
        ranges::install(base, hooks)?;
        wide::install(base);
        tables::install(base, hooks)?;
        textures::install(base)?;
        small::install(base, hooks)?;
        low_latency::install(base, hooks)?;
        // Install joinwake before jobs::install so Job_PoolWakeWorkers verifies cleanly before jobs hooks +0x4DA_42B1.
        joinwake::install_pc(base);
        jobs::install(base)?;
        or_without(batch_contexts::install(base));
        order::install(base, hooks)?;
        effects::install(base)?;
        first_person::install(base, hooks)?;
        view_angle::install(base)?;
        crowds::install(base, hooks)?;
        rain_range::install(base, hooks)?;
        or_without(reflections::install(base));
        or_without(ultra_plus::install(base));
        or_without(trees::install(base));
        or_without(records::install(base));
        or_without(water_order::install(base));
        or_without(near_far::install(base));
        or_without(glass::install(base));
        or_without(hair::install(base));
        or_without(letterbox::install(base));
        or_without(unheld::install(base, hooks));
        or_without(watchdog::install(base));
        enginehook_cpu::install(base);
        or_without(occlusion_raster::install(base));
        or_without(rt_gather::install(base));
        timecycle::install(base);
        phone::install(base);
    }
    // (These two only if they are asked for: `LARP_WEATHER_FIX=1`, `LARP_RAIN_FIX=1` or the setting.)
    weather::install(base);
    rain::install(base, weather::installed());
    // (Behind both, whose hooks it goes by. Only with the option on.)
    night_lights::install(base, weather::installed() || rain::watches());
    match LEFT_OUT.load(std::sync::atomic::Ordering::Relaxed) {
        0 => tracing::info!("the engine: every change is in place"),
        n => tracing::warn!("the engine: the changes are in place, but for {n} that were left out"),
    }
    Ok(())
}
