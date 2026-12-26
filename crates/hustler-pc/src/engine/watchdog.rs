//! The engine's watchdog, which ends a game that hangs.
//!
//! A thread of the engine's looks once a second at a time that three of its functions write down as the game goes on. When that has been the same for 30
//! looks in a row the thread writes to address 0, and the game is gone as if it had crashed there. It knows nothing of what a PC's driver has to
//! compile: draws wait for their pipelines ([`crate::render`]), one after the other, and beside all that compiling the engine itself takes longer
//! where nothing waits (it was seen to set up its memory for 88 seconds). So the time gets one more twice a second as long as pipelines are made, and
//! the thread takes that for a sign of life; it only looks whether it has changed. When for two minutes not one was finished it gets none: then the
//! game does hang.
//!
//! `LARP_TITLE_WATCHDOG=0` sends the engine's thread away. A game that hangs stays then as it is.
//!
//! (By the authors of Fidelity: `crates/larp-loader/src/hooks.rs`, `crates/larp-gpu/src/pipeline/make.rs`. The word that sends the thread away is from
//! VIctory-NVIDIA #1428. GPL-3.0-or-later.)
use std::sync::atomic::{AtomicU8, AtomicU64, Ordering::*};
use std::time::{Duration, Instant};

/// The time (64 bits), and the byte whose lowest bit sends the thread away.
const ALIVE: usize = 0x71B_6338;
const LEAVES: usize = 0x71B_6340;
/// Where the thread ends the game: `mov dword ptr [0], 4D8BD421h`.
const ENDS: (usize, [u8; 11]) = (0x23C_F683, [0xC7, 0x04, 0x25, 0x00, 0x00, 0x00, 0x00, 0x21, 0xD4, 0x8B, 0x4D]);

const EVERY: Duration = Duration::from_millis(500);
const PATIENCE: Duration = Duration::from_secs(120);

/// How the making of pipelines goes on.
struct Work {
    waiting: u64,
    /// Since when it is so many.
    since: Instant,
}

impl Work {
    /// `waiting`: how many are still to be made. Whether somebody is at it.
    fn goes_on(&mut self, waiting: u64, now: Instant) -> bool {
        if waiting != self.waiting {
            *self = Work { waiting, since: now };
        }
        waiting != 0 && now.duration_since(self.since) < PATIENCE
    }
}

/// # Safety
/// See [`super::install`].
pub(super) unsafe fn install(base: usize) -> Result<(), String> {
    let (at, code) = ENDS;
    // SAFETY: the program of this build.
    if unsafe { std::slice::from_raw_parts((base + at) as *const u8, code.len()) } != code {
        return Err(format!("the engine: its watchdog at +{at:#x} is another"));
    }
    // SAFETY: two of the engine's variables, on 8 bytes and in a program that stays mapped. It reads and writes them as we do, whole.
    let (alive, leaves) = unsafe { (AtomicU64::from_ptr((base + ALIVE) as *mut u64), AtomicU8::from_ptr((base + LEAVES) as *mut u8)) };
    let away = !std::env::var("LARP_TITLE_WATCHDOG").is_ok_and(|v| v.trim() == "1");
    let help = move || {
        let mut work = Work { waiting: 0, since: Instant::now() };
        let mut told = false;
        loop {
            std::thread::sleep(EVERY);
            if away {
                // (Again and again: the engine clears it while it starts.)
                leaves.fetch_or(1, SeqCst);
            } else if work.goes_on(crate::render::pipelines_waiting(), Instant::now()) {
                alive.fetch_add(1, Relaxed);
                if !std::mem::replace(&mut told, true) {
                    tracing::info!("the engine: its watchdog waits while pipelines are made");
                }
            }
        }
    };
    std::thread::Builder::new().name("the engine's watchdog".into()).spawn(help).map_err(|e| format!("the engine: nobody tells its watchdog anything: {e}"))?;
    if away {
        tracing::info!("the engine: its watchdog is disabled by default so first-start shader compiles never crash (LARP_TITLE_WATCHDOG=1 re-enables)");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_watchdog_waits_while_somebody_makes_pipelines_and_no_longer() {
        let began = Instant::now();
        let mut work = Work { waiting: 0, since: began };
        let mut after = |seconds: u64, waiting| work.goes_on(waiting, began + Duration::from_secs(seconds));
        assert!(!after(1000, 0), "there is nothing to do");
        assert_eq!([(1001, 3), (1120, 3), (1121, 3), (1400, 3)].map(|(s, n)| after(s, n)), [true, true, false, false], "nobody is at it any more");
        assert_eq!([(1401, 2), (1520, 2), (1522, 2)].map(|(s, n)| after(s, n)), [true, true, false], "one was finished");
        assert_eq!([(1600, 9), (1601, 0), (1602, 0)].map(|(s, n)| after(s, n)), [true, false, false]);
    }

    #[test]
    fn the_engine_s_words_are_whole() {
        assert!(ALIVE.is_multiple_of(8) && LEAVES == ALIVE + 8);
    }
}
