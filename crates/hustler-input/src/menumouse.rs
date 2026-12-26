//! The mouse on the title's menus and map, ported from Darner's
//! `gameinput.rs` (v2026.12.04.01): the system cursor shows and points.
//!
//! On a menu the item under the cursor is selected (`mouselook`'s screen
//! hook), left click is A, right click B, the wheel the d-pad's up and
//! down, the side buttons the shoulders. On the map the cursor is the map's
//! own: dragging with the left (or middle) button pans it 1:1, the wheel
//! zooms about the cursor, a left click (no drag) is A (a waypoint), right
//! click B, a middle click X.
//!
//! The window's thread feeds it (`window_message`), each frame takes the pad
//! it makes (`pad`), the title's map and menu threads take the cursor, drag
//! and zoom (`mouselook`).
//!
//! The menus and the map's cursor are of the interface, the map under it is
//! of the picture: the two differ in a picture wider than 16:9, which has the
//! interface in its middle (as 808squigg found for Fidelity).

use std::sync::atomic::{AtomicBool, AtomicI32, AtomicU32, AtomicU64, Ordering};
use std::sync::{Mutex, MutexGuard};
use std::time::{Duration, Instant};

use windows_sys::Win32::Foundation::{POINT, RECT};
use windows_sys::Win32::Graphics::Gdi::ScreenToClient;
use windows_sys::Win32::UI::WindowsAndMessaging as wm;

use crate::pad::{A, B, DOWN, LEFT_SHOULDER, PadState, RIGHT_SHOULDER, UP, X};

/// What the mouse is for now.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum UiMode {
    /// The world (or no hooks): not the menus'.
    #[default]
    None,
    Menu,
    Map,
}

/// Drag past this (squared pixels) before the map pans.
const DRAG_THRESHOLD_SQ: i32 = 16;
// WM_MOUSEMOVE carries the button state at the time of the move.
const MK_LBUTTON: usize = 0x0001;
const MK_MBUTTON: usize = 0x0010;
/// Client-pixel motion squared required on the open map before mouse takes over the map cursor
/// (ignores stationary/synthetic `WM_MOUSEMOVE` messages when a gamepad user opens the map).
const MAP_CURSOR_ACTIVATE_SQ: i32 = 4;
/// How long a click's button is pressed.
const PULSE: Duration = Duration::from_millis(80);
/// A frame longer than that shows it anyway, if the click is no older than this.
const LATE: Duration = Duration::from_millis(500);
/// A wheel notch on a menu: pressed this long, then let go this long.
const WHEEL_PULSE: Duration = Duration::from_millis(70);
const WHEEL_GAP: Duration = Duration::from_millis(40);

/// One drag step since the map last took one: where the cursor was and is
/// (normalized to the picture), and by how many pixels it moved.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct DragStep {
    pub prev_norm: [f32; 2],
    pub cur_norm: [f32; 2],
    pub dx_px: i32,
    pub dy_px: i32,
}

static CURSOR_X: AtomicU32 = AtomicU32::new(0x3f00_0000);
static CURSOR_Y: AtomicU32 = AtomicU32::new(0x3f00_0000);
/// The same in the interface: beside it no number from 0 to 1.
static INTERFACE_X: AtomicU32 = AtomicU32::new(0x3f00_0000);
static INTERFACE_Y: AtomicU32 = AtomicU32::new(0x3f00_0000);
static HOVER_SEQ: AtomicU64 = AtomicU64::new(0);
static HOVER_TAKEN: AtomicU64 = AtomicU64::new(0);
static MAP_CURSOR_ACTIVE: AtomicBool = AtomicBool::new(false);
static ZOOM_WHEEL: AtomicI32 = AtomicI32::new(0);
static DRAG: Mutex<Option<DragStep>> = Mutex::new(None);
/// The same of fingers on a PlayStation pad's touch pad: a pad in use takes from the mouse what it has begun, but not this.
static FINGERS: Mutex<Fingers> = Mutex::new(Fingers { drag: None, zoom: 0 });

/// What fingers have done to the map since it last took it.
#[derive(Debug, Default, PartialEq)]
pub(crate) struct Fingers {
    pub drag: Option<DragStep>,
    pub zoom: i32,
}

/// So many pixels wide the map counts as for the fingers, if it can only be moved by pixels.
const FINGERS_PX: f32 = 1280.0;

impl Fingers {
    /// One finger moved so far, as parts of the touch pad: the map's middle goes with it. Two came together or apart by so much of a wheel.
    fn moved(&mut self, [dx, dy]: [f32; 2], zoom: i32) {
        self.zoom = self.zoom.saturating_add(zoom);
        if !dx.is_finite() || !dy.is_finite() || (dx == 0.0 && dy == 0.0) {
            return;
        }
        let middle = DragStep { prev_norm: [0.5; 2], cur_norm: [0.5; 2], dx_px: 0, dy_px: 0 };
        let step = self.drag.get_or_insert(middle);
        step.cur_norm = [(step.cur_norm[0] + dx).clamp(0.05, 0.95), (step.cur_norm[1] + dy).clamp(0.15, 0.95)];
        step.dx_px = step.dx_px.saturating_add((dx * FINGERS_PX).round() as i32);
        step.dy_px = step.dy_px.saturating_add((dy * FINGERS_PX).round() as i32);
    }
}

/// Fingers on a pad's touch pad moved on the open map (its reader's thread). The map's own cursor in the middle is the one that counts again.
pub(super) fn on_fingers(moved: [f32; 2], zoom: i32) {
    if moved == [0.0; 2] && zoom == 0 {
        return;
    }
    on_pad_activity();
    lock(&FINGERS).moved(moved, zoom);
}

/// What the fingers have done since it was last taken.
pub(crate) fn take_fingers() -> Fingers {
    std::mem::take(&mut lock(&FINGERS))
}

fn lock<T>(m: &'static Mutex<T>) -> MutexGuard<'static, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// The cursor, normalized to the picture (0..1 each way).
pub fn cursor_norm() -> [f32; 2] {
    [&CURSOR_X, &CURSOR_Y].map(|at| f32::from_bits(at.load(Ordering::Relaxed)))
}

fn interface_place() -> [f32; 2] {
    [&INTERFACE_X, &INTERFACE_Y].map(|at| f32::from_bits(at.load(Ordering::Relaxed)))
}

/// The cursor, normalized to the interface (0..1 each way): beside it, at its edge.
pub fn interface_norm() -> [f32; 2] {
    unit(interface_place())
}

/// Puts the cursor at a point of the picture and of the interface.
fn place([norm, interface]: [[f32; 2]; 2]) {
    let moved = cursor_norm() != norm || interface_place() != interface;
    for (at, v) in [(&CURSOR_X, norm[0]), (&CURSOR_Y, norm[1]), (&INTERFACE_X, interface[0]), (&INTERFACE_Y, interface[1])] {
        at.store(v.to_bits(), Ordering::Relaxed);
    }
    if moved {
        HOVER_SEQ.fetch_add(1, Ordering::AcqRel);
    }
}

/// The cursor on the interface, if it moved since a menu last took it.
pub fn take_hover_if_moved() -> Option<[f32; 2]> {
    let seq = HOVER_SEQ.load(Ordering::Acquire);
    let moved = HOVER_TAKEN.swap(seq, Ordering::AcqRel) != seq;
    moved.then(interface_place).filter(over_it)
}

/// Whether a point is on the interface, not beside it.
fn over_it(at: &[f32; 2]) -> bool {
    at.iter().all(|v| (0.0..=1.0).contains(v))
}

/// The map's own ring stands for the pointer: it follows the mouse over the interface. (Beside it the ring waits at its edge, and the pointer is still
/// wanted. As in Fidelity.)
pub(super) fn ring_is_the_pointer(mode: UiMode) -> bool {
    mode == UiMode::Map && map_cursor_active() && crate::mouselook::map_ring_follows() && over_it(&interface_place())
}

/// The map's cursor follows the mouse (it moved, clicked or scrolled on the map).
pub fn map_cursor_active() -> bool {
    MAP_CURSOR_ACTIVE.load(Ordering::Relaxed)
}

pub fn set_map_cursor_active(on: bool) {
    MAP_CURSOR_ACTIVE.store(on, Ordering::Relaxed);
}

/// The wheel's delta on the map since it was last taken (positive: in).
pub fn take_zoom_wheel() -> i32 {
    ZOOM_WHEEL.swap(0, Ordering::AcqRel)
}

/// The drag since it was last taken.
pub fn take_drag() -> Option<DragStep> {
    lock(&DRAG).take()
}

/// The wheel turned over the map while the mouse does nothing else there.
pub(super) fn zoom(delta: i32) {
    ZOOM_WHEEL.fetch_add(delta, Ordering::Relaxed);
}

fn clear_map_inputs() {
    ZOOM_WHEEL.store(0, Ordering::Relaxed);
    *lock(&DRAG) = None;
    *lock(&FINGERS) = Fingers::default();
}

/// Discard any gesture interrupted by focus loss or a panel of ours.
pub(super) fn cancel() {
    lock(&UI).sync(UiMode::None);
}

/// Real host gamepad input arrived: yield the map cursor back to the controller
/// immediately so a resting Windows cursor never blocks gamepad map navigation.
pub(super) fn on_pad_activity() {
    let was_cursor = MAP_CURSOR_ACTIVE.swap(false, Ordering::Relaxed);
    let had_wheel = ZOOM_WHEEL.swap(0, Ordering::Relaxed) != 0;
    if !was_cursor && !had_wheel {
        return;
    }
    let mut ui = lock(&UI);
    let mode = ui.mode;
    *ui = Ui { mode, ..Default::default() };
    *lock(&DRAG) = None;
}

#[derive(Clone, Copy, Debug, Default)]
struct Held {
    down: bool,
    origin: (i32, i32),
    last: (i32, i32),
    origin_norm: [f32; 2],
    last_norm: [f32; 2],
    dragged: bool,
}

impl Held {
    fn release(&mut self) -> bool {
        let was = std::mem::take(self);
        was.down && !was.dragged
    }

    fn press(&mut self, at: (i32, i32), norm: [f32; 2]) {
        *self = Held { down: true, origin: at, last: at, origin_norm: norm, last_norm: norm, dragged: false };
    }

    /// The pixels moved and the step's start, `None` short of a drag.
    fn moved(&mut self, at: (i32, i32), norm: [f32; 2]) -> Option<((i32, i32), [f32; 2])> {
        if !self.down {
            return None;
        }
        let from = if self.dragged {
            (self.last, self.last_norm)
        } else {
            let (dx, dy) = (at.0 - self.origin.0, at.1 - self.origin.1);
            if dx * dx + dy * dy < DRAG_THRESHOLD_SQ {
                return None;
            }
            self.dragged = true;
            (self.origin, self.origin_norm)
        };
        self.last = at;
        self.last_norm = norm;
        Some(((at.0 - from.0.0, at.1 - from.0.1), from.1))
    }
}

/// A click's button, since when, and whether a frame had it.
#[derive(Debug)]
struct Pulse {
    button: u32,
    at: Instant,
    shown: bool,
}

#[derive(Debug, Default)]
struct Ui {
    mode: UiMode,
    last_xy: Option<(i32, i32)>,
    lmb: Held,
    mmb: Held,
    rmb: bool,
    xb1: bool,
    xb2: bool,
    pulses: Vec<Pulse>,
    wheel_steps: i32,
    wheel_rest: i32,
    /// The wheel's press: up or down, and since when; then a gap until.
    wheel_now: Option<(bool, Instant)>,
    wheel_free_at: Option<Instant>,
}

static UI: Mutex<Ui> = Mutex::new(Ui {
    mode: UiMode::None,
    last_xy: None,
    lmb: Held { down: false, origin: (0, 0), last: (0, 0), origin_norm: [0.5; 2], last_norm: [0.5; 2], dragged: false },
    mmb: Held { down: false, origin: (0, 0), last: (0, 0), origin_norm: [0.5; 2], last_norm: [0.5; 2], dragged: false },
    rmb: false,
    xb1: false,
    xb2: false,
    pulses: Vec::new(),
    wheel_steps: 0,
    wheel_rest: 0,
    wheel_now: None,
    wheel_free_at: None,
});

impl Ui {
    fn poll_buttons(&mut self, buttons_held: u32) {
        let held = |vk: u32| buttons_held & (1 << vk) != 0;
        // A map click is emitted on button-up. The physical poll can see
        // a release before the window receives that message (#218,
        // @hodenbaer in #1201). Use the message order for map gestures.
        if self.mode != UiMode::Map && !held(1) {
            self.lmb = Held::default();
        }
        if !held(2) {
            self.rmb = false;
        }
        if !held(5) {
            self.xb1 = false;
        }
        if !held(6) {
            self.xb2 = false;
        }
    }

    fn map_move_buttons(&mut self, wparam: usize) {
        // If a release was lost outside the client area, the next move
        // must not drag the map or finish the old click.
        if wparam & MK_LBUTTON == 0 {
            self.lmb = Held::default();
        }
        if wparam & MK_MBUTTON == 0 {
            self.mmb = Held::default();
        }
    }

    fn note_move_xy(&mut self, x: i32, y: i32) -> bool {
        match self.last_xy {
            None => {
                self.last_xy = Some((x, y));
                false
            }
            Some((lx, ly)) => {
                let (dx, dy) = (x - lx, y - ly);
                if dx * dx + dy * dy >= MAP_CURSOR_ACTIVATE_SQ {
                    self.last_xy = Some((x, y));
                    true
                } else {
                    false
                }
            }
        }
    }

    fn pulse(&mut self, button: u32) {
        self.pulses.retain(|p| p.button != button);
        self.pulses.push(Pulse { button, at: Instant::now(), shown: false });
    }

    /// The clicks' buttons in the frame made at `now`.
    fn pulsed(&mut self, now: Instant) -> u32 {
        self.pulses.retain(|p| now.saturating_duration_since(p.at) < if p.shown { PULSE } else { LATE });
        self.pulses.iter_mut().fold(0, |all, p| {
            p.shown = true;
            all | p.button
        })
    }

    /// Follows the mode: a new mode starts clean (a button held across
    /// the change is never a click in it).
    fn sync(&mut self, mode: UiMode) {
        if self.mode != mode {
            *self = Ui { mode, ..Default::default() };
            clear_map_inputs();
            if mode != UiMode::Map {
                set_map_cursor_active(false);
            }
        }
    }
}

fn client(hwnd: *mut std::ffi::c_void) -> Option<(i32, i32)> {
    let mut rect = RECT { left: 0, top: 0, right: 0, bottom: 0 };
    // SAFETY: a plain query on a window of this process.
    (unsafe { wm::GetClientRect(hwnd, &mut rect) } != 0 && rect.right > 0 && rect.bottom > 0)
        .then_some((rect.right, rect.bottom))
}

fn unit(at: [f32; 2]) -> [f32; 2] {
    at.map(|v| v.clamp(0.0, 1.0))
}

/// Where a point of the window's inside lies in the picture (0..1, beside it at its edge) and in the interface (beside it, no such number), by
/// the parts of the window they take.
fn norms_at((x, y): (i32, i32), size: (i32, i32), [picture, interface]: [[f32; 4]; 2]) -> [[f32; 2]; 2] {
    let at = |[left, top, width, height]: [f32; 4]| [(x as f32 / size.0 as f32 - left) / width, (y as f32 / size.1 as f32 - top) / height];
    [unit(at(picture)), at(interface)]
}

/// The messages the menus do not take while the input is held out: a press or
/// a wheel turn then would queue a pulse, or leave a button held, that presses
/// the title's buttons afterwards. A button pressed then is not held after it;
/// its release is still taken.
fn ignored_while_held_out(message: u32) -> bool {
    matches!(
        message,
        wm::WM_LBUTTONDOWN | wm::WM_RBUTTONDOWN | wm::WM_MBUTTONDOWN | wm::WM_XBUTTONDOWN | wm::WM_MOUSEWHEEL
    )
}

/// A window message while the mouse is the menus' (`mode` not `None`):
/// the cursor's position, clicks, drags and the wheel. Returns whether it
/// was taken (the bindings do not see it).
pub(super) fn window_message(mode: UiMode, hwnd: *mut std::ffi::c_void, message: u32, wparam: usize, lparam: isize) -> bool {
    let mut ui = lock(&UI);
    ui.sync(mode);
    if mode == UiMode::None {
        return false;
    }
    if crate::held_out() && ignored_while_held_out(message) {
        return true;
    }
    let at = ((lparam & 0xffff) as u16 as i16 as i32, ((lparam >> 16) & 0xffff) as u16 as i16 as i32);
    let size = client(hwnd);
    let norms = |at| size.map_or_else(|| [cursor_norm(), interface_place()], |s| norms_at(at, s, crate::areas([s.0 as u32, s.1 as u32])));
    let there = norms(at);
    let norm = there[0];
    let map = mode == UiMode::Map;
    match message {
        wm::WM_MOUSEMOVE => {
            if map {
                ui.map_move_buttons(wparam);
                let already_active = map_cursor_active();
                let moved_enough = ui.note_move_xy(at.0, at.1);
                if !already_active && !moved_enough && !ui.lmb.down && !ui.mmb.down {
                    return false;
                }
                place(there);
                set_map_cursor_active(true);
                let step = ui.lmb.moved(at, norm).or_else(|| ui.mmb.moved(at, norm));
                if let Some(((dx, dy), prev)) = step {
                    let mut drag = lock(&DRAG);
                    match drag.as_mut() {
                        Some(s) => {
                            s.cur_norm = norm;
                            s.dx_px = s.dx_px.saturating_add(dx);
                            s.dy_px = s.dy_px.saturating_add(dy);
                        }
                        None => *drag = Some(DragStep { prev_norm: prev, cur_norm: norm, dx_px: dx, dy_px: dy }),
                    }
                }
            } else {
                place(there);
            }
        }
        wm::WM_LBUTTONDOWN => {
            place(there);
            ui.lmb.press(at, norm);
            if map {
                ui.last_xy = Some(at);
                set_map_cursor_active(true);
            } else {
                ui.pulse(A);
            }
        }
        wm::WM_LBUTTONUP => {
            if ui.lmb.release() && map {
                ui.pulse(A);
            }
        }
        wm::WM_MBUTTONDOWN if map => {
            place(there);
            ui.last_xy = Some(at);
            set_map_cursor_active(true);
            ui.mmb.press(at, norm);
        }
        wm::WM_MBUTTONUP if map => {
            if ui.mmb.release() {
                ui.pulse(X);
            }
        }
        wm::WM_MBUTTONDOWN | wm::WM_MBUTTONUP => {}
        wm::WM_RBUTTONDOWN => {
            if map {
                set_map_cursor_active(true);
            }
            ui.rmb = true;
            ui.pulse(B);
        }
        wm::WM_RBUTTONUP => ui.rmb = false,
        wm::WM_XBUTTONDOWN | wm::WM_XBUTTONUP => {
            let down = message == wm::WM_XBUTTONDOWN;
            let (held, button) =
                if (wparam >> 16) & 0xffff == 2 { (&mut ui.xb2, RIGHT_SHOULDER) } else { (&mut ui.xb1, LEFT_SHOULDER) };
            *held = down;
            if down {
                ui.pulse(button);
            }
        }
        wm::WM_MOUSEWHEEL => {
            let delta = i32::from((wparam >> 16) as u16 as i16);
            if map && crate::mouselook::map_zoom_hooked() {
                // (It may be the first the mouse does here, and says where the pointer is on the screen, not in the window.)
                let mut on = POINT { x: at.0, y: at.1 };
                // SAFETY: a plain question for a window of this process.
                if unsafe { ScreenToClient(hwnd, &mut on) } != 0 {
                    place(norms((on.x, on.y)));
                }
                set_map_cursor_active(true);
                ZOOM_WHEEL.fetch_add(delta, Ordering::Relaxed);
            } else {
                ui.wheel_rest += delta;
                let notches = ui.wheel_rest / 120;
                ui.wheel_rest %= 120;
                ui.wheel_steps = (ui.wheel_steps + notches).clamp(-16, 16);
            }
        }
        _ => return false,
    }
    true
}

/// The pad the mouse makes on the menus now; `buttons` the mouse buttons
/// held now (bits by virtual key), so a release the window missed lets go.
pub(super) fn pad(mode: UiMode, buttons_held: u32) -> PadState {
    let mut ui = lock(&UI);
    ui.sync(mode);
    if mode == UiMode::None {
        return PadState::default();
    }
    ui.poll_buttons(buttons_held);
    let now = Instant::now();
    let mut buttons = ui.pulsed(now);
    if mode == UiMode::Menu && ui.lmb.down {
        buttons |= A;
    }
    if ui.rmb {
        buttons |= B;
    }
    if ui.xb1 {
        buttons |= LEFT_SHOULDER;
    }
    if ui.xb2 {
        buttons |= RIGHT_SHOULDER;
    }
    // The wheel: one press per notch, a gap between.
    if let Some((_, since)) = ui.wheel_now
        && now.duration_since(since) >= WHEEL_PULSE
    {
        ui.wheel_now = None;
        ui.wheel_free_at = Some(now + WHEEL_GAP);
    }
    if ui.wheel_now.is_none() && ui.wheel_steps != 0 && ui.wheel_free_at.is_none_or(|t| now >= t) {
        let up = ui.wheel_steps > 0;
        ui.wheel_steps -= if up { 1 } else { -1 };
        ui.wheel_now = Some((up, now));
    }
    let mut pad = PadState { buttons, ..Default::default() };
    if let Some((up, _)) = ui.wheel_now {
        match mode {
            UiMode::Menu => pad.buttons |= if up { UP } else { DOWN },
            // The map without the zoom hook: the triggers zoom.
            _ => {
                if up {
                    pad.right_trigger = 1.0;
                } else {
                    pad.left_trigger = 1.0;
                }
            }
        }
    }
    pad
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_interface_in_the_middle_has_the_pointer_where_it_is() {
        // In a picture of 32:9 the interface takes the half in the middle.
        let areas = [[0.0, 0.0, 1.0, 1.0], [0.25, 0.0, 0.5, 1.0]];
        let at = |x, y| norms_at((x, y), (5120, 1440), areas);
        assert_eq!(at(1280, 720), [[0.25, 0.5], [0.0, 0.5]]);
        assert_eq!(at(2560, 360), [[0.5, 0.25], [0.5, 0.25]]);
        assert_eq!(at(3840, 1440), [[0.75, 1.0], [1.0, 1.0]]);
        // Beside it the map's cursor waits at its edge, and no item of a menu is there.
        assert_eq!(at(640, 720), [[0.125, 0.5], [-0.25, 0.5]]);
        assert_eq!(unit(at(640, 720)[1]), [0.0, 0.5]);
        assert!(over_it(&at(2560, 360)[1]) && !over_it(&at(640, 720)[1]));
        // 21:9: what the engine draws at this part of the interface lies under the pointer again.
        let part = 2560.0 / 3440.0;
        for (x, y) in [(440, 0), (1000, 900), (3000, 1440)] {
            let [_, [u, v]] = norms_at((x, y), (3440, 1440), [[0.0, 0.0, 1.0, 1.0], [440.0 / 3440.0, 0.0, part, 1.0]]);
            assert!((440.0 + u * 2560.0 - x as f32).abs() < 0.01 && (v * 1440.0 - y as f32).abs() < 0.01, "{x} {y}");
        }
        // With black above and below, a point there is at the picture's edge.
        assert_eq!(norms_at((960, 0), (1920, 1200), [[0.0, 0.05, 1.0, 0.9]; 2])[0], [0.5, 0.0]);
    }

    #[test]
    fn a_poll_before_the_map_receives_button_up_must_not_lose_the_click() {
        let mut ui = Ui { mode: UiMode::Map, ..Default::default() };
        ui.lmb.press((100, 100), [0.5; 2]);
        ui.mmb.press((100, 100), [0.5; 2]);
        // The poll sees the physical release before Windows dispatches either up message.
        ui.poll_buttons(0);
        assert!(ui.lmb.release());
        assert!(ui.mmb.release());
        assert!(!ui.lmb.release());
        assert!(!ui.mmb.release());
    }

    #[test]
    fn queued_drag_and_missed_release_do_not_set_waypoints() {
        let mut ui = Ui { mode: UiMode::Map, ..Default::default() };
        ui.lmb.press((100, 100), [0.5; 2]);
        ui.poll_buttons(0);
        ui.map_move_buttons(MK_LBUTTON);
        assert!(ui.lmb.moved((120, 120), [0.6; 2]).is_some());
        assert!(!ui.lmb.release());

        ui.lmb.press((100, 100), [0.5; 2]);
        ui.mmb.press((100, 100), [0.5; 2]);
        ui.map_move_buttons(0);
        assert!(ui.lmb.moved((120, 120), [0.6; 2]).is_none());
        assert!(ui.mmb.moved((120, 120), [0.6; 2]).is_none());
        assert!(!ui.lmb.release());
        assert!(!ui.mmb.release());
    }

    #[test]
    fn menu_hold_still_ends_even_when_button_up_is_lost() {
        let mut ui = Ui { mode: UiMode::Menu, ..Default::default() };
        ui.lmb.press((100, 100), [0.5; 2]);
        ui.poll_buttons(0);
        assert!(!ui.lmb.down);
    }

    #[test]
    fn presses_and_the_wheel_are_a_panels_but_releases_are_not() {
        for down in [wm::WM_LBUTTONDOWN, wm::WM_RBUTTONDOWN, wm::WM_MBUTTONDOWN, wm::WM_XBUTTONDOWN, wm::WM_MOUSEWHEEL] {
            assert!(ignored_while_held_out(down));
        }
        for other in [wm::WM_LBUTTONUP, wm::WM_RBUTTONUP, wm::WM_MBUTTONUP, wm::WM_XBUTTONUP, wm::WM_MOUSEMOVE] {
            assert!(!ignored_while_held_out(other));
        }
    }

    #[test]
    fn a_click_lasts_and_no_frame_is_too_long_for_it() {
        let mut ui = Ui { mode: UiMode::Menu, ..Default::default() };
        ui.pulse(A);
        let clicked = ui.pulses[0].at;
        let after = |ui: &mut Ui, ms| ui.pulsed(clicked + Duration::from_millis(ms));
        assert_eq!([after(&mut ui, 10), after(&mut ui, 79), after(&mut ui, 81)], [A, A, 0]);
        ui.pulse(B);
        let clicked = ui.pulses[0].at;
        let after = |ui: &mut Ui, ms| ui.pulsed(clicked + Duration::from_millis(ms));
        assert_eq!([after(&mut ui, 300), after(&mut ui, 316)], [B, 0]);
        ui.pulse(B);
        assert_eq!(after(&mut ui, 5000), 0);
    }

    #[test]
    fn what_fingers_do_adds_up_until_the_map_takes_it_and_stays_on_the_map() {
        let mut fingers = Fingers::default();
        fingers.moved([0.1, -0.05], 0);
        fingers.moved([0.15, -0.05], 40);
        let step = fingers.drag.unwrap();
        assert_eq!(step.prev_norm, [0.5; 2]);
        assert!((step.cur_norm[0] - 0.75).abs() < 1e-6 && (step.cur_norm[1] - 0.4).abs() < 1e-6, "{step:?}");
        assert_eq!((step.dx_px, step.dy_px, fingers.zoom), (320, -128, 40));
        fingers.moved([5.0, -5.0], -100);
        assert_eq!((fingers.drag.unwrap().cur_norm, fingers.zoom), ([0.95, 0.15], -60));

        let mut fingers = Fingers::default();
        fingers.moved([f32::NAN, 0.1], 0);
        fingers.moved([0.0; 2], 15);
        assert_eq!(fingers, Fingers { drag: None, zoom: 15 });
    }

    #[test]
    fn stationary_mouse_does_not_steal_map_cursor_and_pad_yields_it_back() {
        let mut ui = Ui::default();
        assert!(!ui.note_move_xy(500, 300));
        assert!(!ui.note_move_xy(500, 300));
        assert!(!ui.note_move_xy(501, 300));
        assert!(ui.note_move_xy(503, 300));

        set_map_cursor_active(true);
        ZOOM_WHEEL.store(120, Ordering::Relaxed);
        on_pad_activity();
        assert!(!map_cursor_active());
        assert_eq!(ZOOM_WHEEL.load(Ordering::Relaxed), 0);
    }
}
