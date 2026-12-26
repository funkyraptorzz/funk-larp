//! A page of memory that is shared with a menu of somebody else's in the game, the Z-ROX trainer's, so that it can be used with a pad:
//! `LARP_TRAINER=1`. All pads' buttons are told there, and while that menu says it is open the game does not get those that move it. A menu that is
//! gone does not hold them for long: its heart no longer beats. Without the switch there is no such page.
//!
//! (After Darner's and Zettrox's `cgbj-controller-hold.patch` for Z-ROX, GPL-3.0; by way of Fidelity.)
use std::sync::OnceLock;
use std::sync::atomic::{AtomicU32, Ordering::*};
use std::time::{Duration, Instant};

use windows_sys::Win32::System::Memory::{MEM_COMMIT, MEM_RESERVE, PAGE_READWRITE, VirtualAlloc};

use crate::pad::{A, B, DOWN, LEFT, LEFT_SHOULDER, RIGHT, RIGHT_SHOULDER, UP};

/// Where the other side looks for it: "ZROX", at a border of 64 KiB.
const PLACE: usize = 0x5A52_4F58_0000;
const MAGIC: u32 = 0x5A52_4F58;
const VERSION: u32 = 1;
/// The buttons that move that menu.
const ITS_OWN: u32 = UP | DOWN | LEFT | RIGHT | A | B | LEFT_SHOULDER | RIGHT_SHOULDER;
/// Without a beat for so long it is gone.
const GONE: Duration = Duration::from_secs(1);

/// The numbers and their order are the other side's.
#[repr(C)]
#[derive(Default)]
struct Page {
    magic: AtomicU32,
    version: AtomicU32,
    buttons: AtomicU32,
    menu_open: AtomicU32,
    heartbeat: AtomicU32,
}

/// The last beat, and when it came.
#[derive(Default)]
pub(crate) struct Heart(Option<(u32, Instant)>);

impl Heart {
    /// Tells the page what the pads read; which of the buttons are not the game's now.
    fn with(&mut self, page: &Page, buttons: u32, now: Instant) -> u32 {
        page.buttons.store(buttons, Release);
        if page.menu_open.load(Acquire) != 1 {
            return 0;
        }
        let beat = page.heartbeat.load(Acquire);
        let (_, since) = *self.0.insert(self.0.filter(|&(last, _)| last == beat).unwrap_or((beat, now)));
        if now.saturating_duration_since(since) > GONE { 0 } else { ITS_OWN }
    }

    /// As [`Self::with`], if there is a page.
    pub(crate) fn beats(&mut self, buttons: u32) -> u32 {
        static PAGE: OnceLock<Option<&'static Page>> = OnceLock::new();
        let page = PAGE.get_or_init(|| std::env::var("LARP_TRAINER").is_ok_and(|v| v.trim() == "1").then(page).flatten());
        page.map_or(0, |page| self.with(page, buttons, Instant::now()))
    }
}

/// The page, if that place is free.
fn page() -> Option<&'static Page> {
    // SAFETY: a page of its own there, or nothing if somebody has the place.
    let at = unsafe { VirtualAlloc(PLACE as *const _, 4096, MEM_RESERVE | MEM_COMMIT, PAGE_READWRITE) };
    if at as usize != PLACE {
        tracing::warn!("LARP_TRAINER: there is no page for the trainer's menu, for its place is taken");
        return None;
    }
    // SAFETY: a whole page, all nought, that stays as long as the program; both sides have only such numbers in it.
    let page = unsafe { &*at.cast::<Page>() };
    page.version.store(VERSION, Relaxed);
    page.magic.store(MAGIC, Release);
    tracing::info!("the trainer's menu gets the pads' buttons (LARP_TRAINER=1)");
    Some(page)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pad::{MENU, X};

    #[test]
    fn while_that_menu_lives_and_is_open_it_has_the_buttons_that_move_it() {
        let (page, mut heart, began) = (Page::default(), Heart::default(), Instant::now());
        let at = |ms| began + Duration::from_millis(ms);
        assert_eq!((heart.with(&page, A | X, at(0)), page.buttons.load(Relaxed)), (0, A | X), "it is told what is pressed before it is open, too");
        page.menu_open.store(1, Relaxed);
        page.heartbeat.store(7, Relaxed);
        let held = heart.with(&page, A | X | MENU, at(100));
        assert_eq!((held & (A | UP | RIGHT_SHOULDER), held & (X | MENU)), (A | UP | RIGHT_SHOULDER, 0));
        assert_eq!(heart.with(&page, A, at(1100)), ITS_OWN);
        page.heartbeat.store(8, Relaxed);
        assert_eq!(heart.with(&page, A, at(1200)), ITS_OWN);
        assert_eq!(heart.with(&page, A, at(2199)), ITS_OWN);
        assert_eq!(heart.with(&page, A, at(2300)), 0, "it is gone, and never said that it closed");
        page.heartbeat.store(9, Relaxed);
        assert_eq!(heart.with(&page, A, at(9000)), ITS_OWN);
        page.menu_open.store(0, Relaxed);
        assert_eq!(heart.with(&page, A, at(9001)), 0);
    }

    #[test]
    fn the_other_side_finds_the_page_as_it_knows_it() {
        let Some(page) = page() else { return };
        // SAFETY: the page just made; five numbers from its beginning.
        let numbers = unsafe { *(PLACE as *const [u32; 5]) };
        assert_eq!((numbers, std::ptr::from_ref(page) as usize), ([0x5A52_4F58, 1, 0, 0, 0], PLACE));
        page.heartbeat.store(3, Relaxed);
        // SAFETY: as above.
        assert_eq!(unsafe { *((PLACE + 16) as *const u32) }, 3);
    }
}
