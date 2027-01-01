//! The tick: the game's scripts run on worker threads of its job system, and nearly all of them call
//! `PLAYER_PED_ID` every frame. Its handler is detoured, and about 30 times a second one of those
//! calls runs the mod first, on a game script thread, where the script commands may be called
//! (ViceHook's method). Never two ticks at once. PengVIn calls the mod on that thread itself, so the
//! `.so` needs no detour.

use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

use crate::{log, os};

static TICKING: AtomicBool = AtomicBool::new(false);
static LAST_TICK: AtomicU64 = AtomicU64::new(0);
static STOPPED: AtomicBool = AtomicBool::new(false);

/// Real ms between ticks.
const TICK_MS: u64 = 30;

/// Stops ticking for good (after a panic, say); the detour then only passes calls on.
pub fn stop(why: &str) {
    if !STOPPED.swap(true, Ordering::SeqCst) {
        log!("stopped: {why}. The game carries on without the mod.");
    }
}

/// Whether the mod has stopped for good.
pub fn stopped() -> bool {
    STOPPED.load(Ordering::Relaxed)
}

/// Runs the mod if its next tick is due. On a game script thread.
pub fn maybe_tick() {
    if stopped() {
        return;
    }
    let now = os::ticks_ms();
    if now.wrapping_sub(LAST_TICK.load(Ordering::Relaxed)) >= TICK_MS
        && TICKING.compare_exchange(false, true, Ordering::Acquire, Ordering::Relaxed).is_ok()
    {
        LAST_TICK.store(now, Ordering::Relaxed);
        if catch_unwind(AssertUnwindSafe(crate::runtime::tick)).is_err() {
            stop("a panic in the tick");
        }
        TICKING.store(false, Ordering::Release);
    }
}

#[cfg(windows)]
pub use detour::install;

#[cfg(windows)]
mod detour {
    use std::ffi::c_void;
    use std::sync::atomic::{AtomicUsize, Ordering};

    use crate::game::NativeCtx;

    static ORIGINAL: AtomicUsize = AtomicUsize::new(0);

    unsafe extern "C" fn detour(ctx: *mut NativeCtx) {
        // SAFETY: the game passes its own context; a negative count is its id probe, left alone.
        if unsafe { (*ctx).argc } >= 0 {
            super::maybe_tick();
        }
        let orig = ORIGINAL.load(Ordering::Acquire);
        // SAFETY: the trampoline MinHook made for the original handler.
        let f: unsafe extern "C" fn(*mut NativeCtx) = unsafe { std::mem::transmute(orig) };
        unsafe { f(ctx) };
    }

    /// Detours the handler at `target`.
    pub fn install(target: usize) -> Result<(), String> {
        // SAFETY: `target` is a bound script command handler; the detour has its signature.
        unsafe {
            let orig = minhook::MinHook::create_hook(target as *mut c_void, detour as *mut c_void)
                .map_err(|e| format!("MH_CreateHook: {e:?}"))?;
            ORIGINAL.store(orig as usize, Ordering::Release);
            minhook::MinHook::enable_hook(target as *mut c_void).map_err(|e| format!("MH_EnableHook: {e:?}"))?;
        }
        Ok(())
    }
}
