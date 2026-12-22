//! In-process input page shared with the co-op plugin. The host owns the
//! hardware snapshot and the plugin chooses which source the title sees.

use super::*;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};

#[cfg(windows)]
const ADDRESS: usize = 0x5A52_434F_0000;
#[cfg(windows)]
const MAGIC: u32 = 0x504F_4F43;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Route {
    Keyboard,
    Muted,
    Controller(usize),
}

impl Route {
    fn decode(value: u32) -> Option<Self> {
        match value {
            1 => Some(Self::Keyboard),
            2 => Some(Self::Muted),
            3..=6 => Some(Self::Controller((value - 3) as usize)),
            _ => None,
        }
    }

    pub(super) fn apply(self, pads: &mut [Option<PadState>; PADS]) {
        let reading = match self {
            Self::Controller(slot) => pads[slot],
            Self::Keyboard | Self::Muted => None,
        };
        // Preserve the title's device even during a reassignment or disconnect.
        *pads = [Some(reading.unwrap_or_default()), None, None, None];
    }
}

#[repr(C)]
struct PadReading {
    buttons_and_sticks: AtomicU64,
    look: AtomicU32,
}

#[repr(C)]
struct Page {
    magic: AtomicU32,
    version: AtomicU32,
    route: AtomicU32,
    sequence: AtomicU32,
    connected: AtomicU32,
    pads: [PadReading; PADS],
    camera_route: AtomicU32,
    passenger_combat: AtomicU32,
}

const _: () = {
    assert!(std::mem::size_of::<Page>() == 96);
    assert!(std::mem::offset_of!(Page, pads) == 24);
    assert!(std::mem::offset_of!(Page, camera_route) == 88);
    assert!(std::mem::offset_of!(Page, passenger_combat) == 92);
};

static PAGE: OnceLock<&'static Page> = OnceLock::new();

pub(super) fn active() -> bool {
    PAGE.get().is_some()
}

#[cfg(windows)]
pub fn enable_hosted_input() -> bool {
    map().is_some_and(|page| PAGE.set(page).is_ok())
}

#[cfg(windows)]
fn map() -> Option<&'static Page> {
    use windows_sys::Win32::System::Memory::{
        MEM_COMMIT, MEM_RESERVE, PAGE_READWRITE, VirtualAlloc,
    };

    // SAFETY: the address is a reserved convention shared with the plugin.
    // VirtualAlloc fails if the address is occupied. The page is kept for
    // the life of the process and contains only aligned atomic integers.
    let page = unsafe {
        VirtualAlloc(
            ADDRESS as *const _,
            4096,
            MEM_RESERVE | MEM_COMMIT,
            PAGE_READWRITE,
        )
    };
    if page as usize != ADDRESS {
        return None;
    }
    // SAFETY: the newly committed page is writable and zero-initialized.
    let page = unsafe { &*page.cast::<Page>() };
    page.version.store(1, Ordering::Relaxed);
    page.magic.store(MAGIC, Ordering::Release);
    Some(page)
}

pub(super) fn route() -> Option<Route> {
    Route::decode(PAGE.get()?.route.load(Ordering::Acquire))
}

pub(super) fn camera_route() -> Option<Route> {
    Route::decode(PAGE.get()?.camera_route.load(Ordering::Acquire))
}

pub(super) fn passenger_combat() -> bool {
    PAGE.get()
        .is_some_and(|page| page.passenger_combat.load(Ordering::Acquire) != 0)
}

pub(super) fn effective_camera_route() -> Option<Route> {
    let page = PAGE.get()?;
    Route::decode(page.camera_route.load(Ordering::Acquire))
        .or_else(|| Route::decode(page.route.load(Ordering::Acquire)))
}

fn pack(pad: PadState) -> (u64, u32) {
    let stick = |v: f32| (v.clamp(-1.0, 1.0) * 32767.0).round() as i16 as u16;
    let trigger = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round() as u8;
    let combined = u64::from(pad.buttons & 0xFFFF)
        | (u64::from(trigger(pad.left_trigger)) << 16)
        | (u64::from(trigger(pad.right_trigger)) << 24)
        | (u64::from(stick(pad.left_x)) << 32)
        | (u64::from(stick(pad.left_y)) << 48);
    let look = u32::from(stick(pad.right_x)) | (u32::from(stick(pad.right_y)) << 16);
    (combined, look)
}

pub(super) fn exchange(pads: &[Option<PadState>; PADS]) -> (Option<Route>, Option<Route>) {
    let Some(page) = PAGE.get() else {
        return (None, None);
    };
    page.sequence.fetch_add(1, Ordering::SeqCst);
    let mut connected = 0;
    for (index, pad) in pads.iter().enumerate() {
        if let Some(pad) = pad {
            connected |= 1 << index;
            let (combined, look) = pack(*pad);
            page.pads[index]
                .buttons_and_sticks
                .store(combined, Ordering::SeqCst);
            page.pads[index].look.store(look, Ordering::SeqCst);
        }
    }
    page.connected.store(connected, Ordering::SeqCst);
    page.sequence.fetch_add(1, Ordering::SeqCst);
    (
        Route::decode(page.route.load(Ordering::Acquire)),
        Route::decode(page.camera_route.load(Ordering::Acquire)),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exposes_only_the_selected_source_on_the_title_slot() {
        let main = PadState {
            buttons: 4,
            ..Default::default()
        };
        let other = PadState {
            buttons: 32,
            ..Default::default()
        };
        let host = [Some(main), None, Some(other), None];
        let mut pads = host;
        Route::Controller(2).apply(&mut pads);
        assert_eq!(pads, [Some(other), None, None, None]);
        for route in [Route::Keyboard, Route::Muted, Route::Controller(3)] {
            let mut pads = host;
            route.apply(&mut pads);
            assert_eq!(pads, [Some(PadState::default()), None, None, None]);
        }
    }

    #[test]
    fn serializes_the_gamepad_protocol() {
        let reading = PadState {
            buttons: 0x1020,
            left_trigger: 1.0,
            left_x: -1.0,
            right_y: 1.0,
            ..Default::default()
        };
        assert_eq!(pack(reading), (0x0000_8001_00ff_1020, 0x7fff_0000));
        assert_eq!(Route::decode(0), None);
        assert_eq!(Route::decode(6), Some(Route::Controller(3)));
        assert_eq!(Route::decode(7), None);
    }
}

// Only filter P1 after routing and keyboard mapping. The plugin still receives
// each physical pad unchanged for menu navigation and independent clone input.
#[derive(Default)]
struct BoardingButton {
    held: bool,
    consumed: bool,
}

fn coop_gameplay(
    pad: &mut PadState,
    button: &mut BoardingButton,
    redirect: bool,
    menu: bool,
) -> bool {
    let down = pad.buttons & Y != 0;
    let pressed = down && !button.held;
    button.held = down;
    // P1 can already be seated on the next poll. Do not forward the tail
    // of that same press as a second native vehicle action.
    button.consumed = down && (button.consumed || redirect);
    if button.consumed {
        pad.buttons &= !Y;
    }
    if menu {
        pad.buttons &= !(A | B | UP | DOWN | LEFT | RIGHT | LEFT_SHOULDER | RIGHT_SHOULDER);
    }
    redirect && pressed
}

#[test]
fn coop_board_once_and_keep_movement_live() {
    let mut held = BoardingButton::default();
    for (redirect, down, expected) in [
        (false, true, false),
        (true, true, false),
        (true, false, false),
        (true, true, true),
        (true, true, false),
        (false, false, false),
    ] {
        let mut p = PadState {
            left_y: 0.8,
            buttons: A | UP | if down { Y } else { 0 },
            ..Default::default()
        };
        assert_eq!(coop_gameplay(&mut p, &mut held, redirect, true), expected);
        assert_eq!(p.buttons, if down && !redirect { Y } else { 0 });
        assert_eq!(p.left_y, 0.8);
    }
}

#[test]
fn coop_passenger_press_stays_consumed_until_release() {
    let mut button = BoardingButton::default();
    for (redirect, down, request, native) in [
        (true, true, true, false),
        (false, true, false, false),
        (false, true, false, false),
        (false, false, false, false),
        (false, true, false, true),
    ] {
        let mut p = PadState {
            buttons: X | if down { Y } else { 0 },
            ..Default::default()
        };
        assert_eq!(coop_gameplay(&mut p, &mut button, redirect, false), request);
        assert_eq!(p.buttons, X | if native { Y } else { 0 });
    }
}

fn kb_pause_button(keys: &[KeyState]) -> u32 {
    // Allow keyboard Pause (Esc / P) regardless of which player owns the keyboard,
    // so the game can always be paused even while P1 uses a controller.
    if keys.iter().any(|k| matches!(k.virtual_key, 0x1b | 0x50)) {
        MENU
    } else {
        0
    }
}

fn apply_coop_camera_route(
    gameplay: &mut PadState,
    raw_pads: &[Option<PadState>; PADS],
    cam_route: Option<coop_input::Route>,
    kb_look: Option<PadState>,
) {
    let Some(cam) = cam_route else { return };
    // Forward only vehicle camera look axes and R3 (Look Behind) from the driver;
    // never let non-P1 controllers trigger Pause/View or other gameplay actions.
    gameplay.buttons &= !RIGHT_STICK;
    match cam {
        coop_input::Route::Controller(slot) => {
            let src = raw_pads.get(slot).and_then(|p| *p).unwrap_or_default();
            gameplay.right_x = src.right_x;
            gameplay.right_y = src.right_y;
            if src.buttons & RIGHT_STICK != 0 {
                gameplay.buttons |= RIGHT_STICK;
            }
        }
        coop_input::Route::Keyboard => {
            let src = kb_look.unwrap_or_default();
            gameplay.right_x = src.right_x;
            gameplay.right_y = src.right_y;
            if src.buttons & RIGHT_STICK != 0 {
                gameplay.buttons |= RIGHT_STICK;
            }
        }
        coop_input::Route::Muted => {
            gameplay.right_x = 0.0;
            gameplay.right_y = 0.0;
        }
    }
}

#[test]
fn coop_driver_camera_routes_only_look_and_keyboard_can_always_pause() {
    let p1 = PadState {
        left_x: 0.5,
        right_x: -0.9,
        right_y: 0.4,
        buttons: A | RIGHT_STICK,
        ..Default::default()
    };
    let p2_driver = PadState {
        right_x: 0.75,
        right_y: -0.25,
        buttons: MENU | VIEW | B | RIGHT_STICK,
        ..Default::default()
    };
    let raw = [Some(p1), Some(p2_driver), None, None];
    let mut gameplay = p1;
    apply_coop_camera_route(
        &mut gameplay,
        &raw,
        Some(coop_input::Route::Controller(1)),
        None,
    );
    assert_eq!(gameplay.left_x, 0.5);
    assert_eq!(gameplay.right_x, 0.75);
    assert_eq!(gameplay.right_y, -0.25);
    assert_eq!(gameplay.buttons, A | RIGHT_STICK);
    assert_eq!(gameplay.buttons & (MENU | VIEW | B), 0);

    let kb = PadState {
        right_x: 0.3,
        right_y: 0.6,
        buttons: MENU,
        ..Default::default()
    };
    let mut gameplay_kb = p1;
    apply_coop_camera_route(
        &mut gameplay_kb,
        &raw,
        Some(coop_input::Route::Keyboard),
        Some(kb),
    );
    assert_eq!(gameplay_kb.right_x, 0.3);
    assert_eq!(gameplay_kb.right_y, 0.6);
    assert_eq!(gameplay_kb.buttons, A);

    let esc = [KeyState {
        virtual_key: 0x1b,
        ..KeyState::default()
    }];
    let p_key = [KeyState {
        virtual_key: 0x50,
        ..KeyState::default()
    }];
    let w_key = [KeyState {
        virtual_key: b'W',
        ..KeyState::default()
    }];
    assert_eq!(kb_pause_button(&esc), MENU);
    assert_eq!(kb_pause_button(&p_key), MENU);
    assert_eq!(kb_pause_button(&w_key), 0);
}

#[derive(Default)]
pub(super) struct Session {
    boarding: BoardingButton,
    raw: [Option<PadState>; PADS],
    route: Option<Route>,
    camera: Option<Route>,
    menu: bool,
    playing: bool,
    pause: u32,
    look: Option<PadState>,
}

fn flag(name: &str) -> bool {
    std::env::var_os(name).as_deref() == Some("1".as_ref())
}

impl Session {
    pub(super) fn sample(&mut self, pads: &[Option<PadState>; PADS]) {
        self.raw = *pads;
        (self.route, self.camera) = exchange(pads);
    }

    pub(super) fn prepare(
        &mut self,
        pads: &mut [Option<PadState>; PADS],
        keys: &mut Vec<KeyState>,
        blocked: bool,
    ) -> bool {
        self.playing = crate::vehicle::playing();
        self.menu = flag("LARP_COOP_MENU_OPEN");
        self.pause = 0;
        self.look = None;
        let Some(route) = self.route else {
            return maps_keys();
        };
        route.apply(pads);
        if blocked {
            return false;
        }
        if route == Route::Keyboard || (!self.menu && !self.playing) {
            return true;
        }
        if !self.menu {
            self.pause = kb_pause_button(keys);
            if self.camera == Some(Route::Keyboard) {
                let mut look = mouse::mnk_pad(&[]);
                if keys.iter().any(|k| k.virtual_key == b'C') {
                    look.buttons |= RIGHT_STICK;
                }
                self.look = Some(look);
            }
        }
        keys.clear();
        false
    }

    pub(super) fn keyboard(&mut self, keys: &[KeyState]) -> PadState {
        let typed = if self.route.is_some() {
            mouse::mnk_pad(keys)
        } else {
            fallback(keys)
        };
        self.look = Some(typed);
        typed
    }

    pub(super) fn filter(&mut self, pad: &mut PadState, keys: &mut Vec<KeyState>) {
        pad.buttons |= self.pause;
        if self.playing {
            if passenger_combat() {
                pad.left_trigger = 0.0;
                pad.right_trigger = 0.0;
                keys.retain(|key| !matches!(key.virtual_key, 1 | 2));
            }
            if !self.menu {
                apply_coop_camera_route(pad, &self.raw, self.camera, self.look);
            }
        }
        if coop_gameplay(
            pad,
            &mut self.boarding,
            flag("LARP_COOP_PASSENGER_REDIRECT"),
            self.menu,
        ) {
            #[cfg(windows)]
            // SAFETY: Windows supports concurrent process environment updates.
            unsafe {
                std::env::set_var("LARP_COOP_PASSENGER_REQUEST", "1")
            };
        }
        if self.menu {
            keys.retain(|k| !matches!(k.virtual_key, 8 | 13 | 0x25..=0x28));
        }
    }
}

pub(super) fn rumble(hub: &Hub) {
    let mut previous = (None, None);
    loop {
        std::thread::sleep(POLL);
        let routes = (route(), camera_route());
        if routes != previous {
            let mut send = lock(&hub.rumbler);
            for slot in 0..PADS {
                send(slot, 0, 0);
            }
            previous = routes;
        }
        for (slot, wanted) in hub.rumble.iter().enumerate() {
            let wanted = wanted.swap(0, Ordering::Relaxed);
            if wanted & RUMBLE_SET == 0 {
                continue;
            }
            let primary = match routes.0 {
                None => Some(slot),
                Some(Route::Controller(i)) if slot == 0 => Some(i),
                _ => None,
            };
            let mut send = lock(&hub.rumbler);
            let mut play = |i| send(i, (wanted >> 16) as u16, wanted as u16);
            if let Some(i) = primary {
                play(i);
            }
            if slot == 0
                && let Some(Route::Controller(i)) = routes.1
                && Some(i) != primary
            {
                play(i);
            }
        }
    }
}

// SDL already retains slots. On the XInput fallback, keep each HID connection
// in its previous free slot when another report disappears or changes order.
#[cfg(windows)]
pub(super) fn hid_slots(
    mut ids: [u64; PADS],
    occupied: [bool; PADS],
    reports: &[(u64, PadState)],
) -> [u64; PADS] {
    for (i, id) in ids.iter_mut().enumerate() {
        if occupied[i] || !reports.iter().any(|r| r.0 == *id) {
            *id = u64::MAX;
        }
    }
    for &(id, _) in reports {
        if !ids.contains(&id)
            && let Some(i) = (0..PADS).find(|&i| !occupied[i] && ids[i] == u64::MAX)
        {
            ids[i] = id;
        }
    }
    ids
}

#[cfg(windows)]
#[test]
fn hid_reordering_and_disconnect_preserve_the_other_players_slot() {
    let empty = u64::MAX;
    let a = (42, PadState::default());
    let b = (55, PadState::default());
    let occupied = [true, false, false, false];
    let ids = hid_slots([empty; PADS], occupied, &[a, b]);
    assert_eq!(ids, [empty, 42, 55, empty]);
    assert_eq!(hid_slots(ids, occupied, &[b, a]), ids);
    assert_eq!(hid_slots(ids, occupied, &[b]), [empty, empty, 55, empty]);
}
