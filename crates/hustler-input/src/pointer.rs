//! Windows' arrow goes off the picture when the player takes a pad.
//!
//! In the menus and on the map it would stand where the mouse left it. A press on a pad takes it away, and it stays away for as long as the mouse lies
//! still: a move of it, its buttons, its wheel, a key, or another window in front bring it back. With mouse and keyboard off it is never over the
//! picture. (Fidelity's `pad_cursor.rs`, GPL-3.0-or-later, after LarpCity. There F10 brings the arrow back as well, since its menu takes the mouse.)
//!
//! Only a window's own thread can change its pointer, and Windows asks for one when the mouse moves, not before. So a press goes there as a message.
use std::cell::Cell;

use windows_sys::Win32::Foundation::{HWND, POINT, RECT};
use windows_sys::Win32::Graphics::Gdi::{PtInRect, ScreenToClient};
use windows_sys::Win32::UI::WindowsAndMessaging as wm;

use crate::pad::{LastInput, last_input};

/// A pad was taken while the pointer was there. (`hustler-pc`'s `system::window` has a message of its own, one before it.)
const TAKEN: u32 = wm::WM_APP + 0x851;
/// A pad that rested for so long is taken anew with its next press, in microseconds. (Fidelity's.)
const RESTS: u64 = 300_000;

/// Where the pointer was as it went: the window and the place on the screen.
type Place = (usize, i32, i32);

thread_local! {
    static HIDDEN: Cell<Option<Place>> = const { Cell::new(None) };
}

/// Whether a pad in use was at rest before.
#[derive(Default)]
pub(crate) struct Presses {
    until: u64,
}

impl Presses {
    /// A pad is pressed now.
    pub(crate) fn begin(&mut self, now: u64) -> bool {
        std::mem::replace(&mut self.until, now.saturating_add(RESTS)) <= now
    }
}

fn place() -> Option<(i32, i32)> {
    let mut p = POINT::default();
    // SAFETY: room for the answer.
    (unsafe { wm::GetCursorPos(&mut p) } != 0).then_some((p.x, p.y))
}

fn in_front(window: HWND) -> bool {
    // SAFETY: a plain query.
    !window.is_null() && unsafe { wm::GetForegroundWindow() } == window
}

/// Over the inside of the window: not over its title, and not over another one that lies there.
fn over_picture(window: HWND, (x, y): (i32, i32)) -> bool {
    let mut at = POINT { x, y };
    let mut inside = RECT::default();
    // SAFETY: plain queries, with room for their answers.
    unsafe {
        wm::WindowFromPoint(at) == window
            && wm::GetClientRect(window, &mut inside) != 0
            && ScreenToClient(window, &mut at) != 0
            && PtInRect(&inside, at) != 0
    }
}

fn hide() {
    // SAFETY: plain; no pointer is one.
    unsafe { wm::SetCursor(std::ptr::null_mut()) };
}

/// The player has just taken a pad, with this window in front. (Any thread.)
pub(crate) fn pad_taken(window: HWND) {
    if let Some((x, y)) = place() {
        // SAFETY: two numbers for a window of this process.
        unsafe { wm::PostMessageW(window, TAKEN, x as usize, y as isize) };
    }
}

/// The mouse still lies where it lay. Once it has moved it counts as moved.
fn still(hidden: &Cell<Option<Place>>, now: Option<Place>) -> bool {
    if hidden.get() != now {
        hidden.set(None);
    }
    hidden.get().is_some()
}

/// One of the window's messages, on its thread. An answer: that is all there is to do.
pub(crate) fn message(window: HWND, message: u32, wparam: usize, lparam: isize) -> Option<isize> {
    let its_own = window as usize;
    // (Windows asks which pointer to show inside the window.)
    let asks = message == wm::WM_SETCURSOR && (lparam & 0xffff) as u32 == wm::HTCLIENT;
    match message {
        TAKEN => {
            let there = (wparam as i32, lparam as i32);
            let pad = last_input().is_some_and(|input| input != LastInput::KeyboardMouse);
            // (What was so as the message was sent need not be any more.)
            if pad && !crate::held_out() && in_front(window) && place() == Some(there) && over_picture(window, there) {
                HIDDEN.set(Some((its_own, there.0, there.1)));
                hide();
            }
            return Some(0);
        }
        wm::WM_SETCURSOR | wm::WM_MOUSEMOVE => {
            let now = place().map(|(x, y)| (its_own, x, y));
            if HIDDEN.with(|hidden| still(hidden, now)) && asks {
                hide();
                return Some(1);
            }
        }
        wm::WM_KILLFOCUS
        | wm::WM_DESTROY
        | wm::WM_LBUTTONDOWN
        | wm::WM_RBUTTONDOWN
        | wm::WM_MBUTTONDOWN
        | wm::WM_XBUTTONDOWN
        | wm::WM_MOUSEWHEEL
        | wm::WM_KEYDOWN
        | wm::WM_SYSKEYDOWN => HIDDEN.set(None),
        _ => {}
    }
    if asks && !crate::mnk::enabled() && !crate::held_out() && in_front(window) {
        hide();
        return Some(1);
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_pointer_stays_away_until_the_mouse_moves() {
        let at = Some((1, -125, 56));
        let hidden = Cell::new(at);
        assert!(still(&hidden, at) && still(&hidden, at));
        assert!(!still(&hidden, Some((1, -124, 56))));
        assert!(!still(&hidden, at), "it has moved, and came back");
        hidden.set(at);
        assert!(!still(&hidden, None), "nobody knows where it is");
        assert!(!still(&Cell::new(None), None));
    }

    #[test]
    fn a_pad_is_taken_once_while_it_is_used() {
        let mut presses = Presses::default();
        assert!(presses.begin(1_000));
        // Held, and let go for a moment.
        assert!(!presses.begin(17_000) && !presses.begin(250_000) && !presses.begin(549_999));
        assert!(presses.begin(549_999 + RESTS));
    }
}
