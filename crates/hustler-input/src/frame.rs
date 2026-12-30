//! One frame's input, read as the frame begins.
//!
//! Pads, keys and mouse are read at one moment, on the thread that makes the frame, when the engine asks for the first of them
//! ([`crate::engine`]). Everything it asks afterwards is answered from that, so a press reaches the game in the very frame that reads it.

use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU64, Ordering::{Acquire, Relaxed, Release}};
use std::sync::{LazyLock, Mutex, MutexGuard, OnceLock, PoisonError};
use std::time::{Duration, Instant};

use crate::joined::{AutoHid, MotorTarget, any_pressed, joined_input, select_host_pads};
use crate::keys::{self, Kept, Keys};
use crate::pad::{LEFT_SHOULDER, LastInput, MENU, PADS, PadState, RIGHT_SHOULDER, VIEW, fallback, note_input, with_keys};
use crate::script::Scripted;
use crate::{menumouse, mnk, playstation, pointer, rumble, trainer, xinput};

/// The game's window is in front. Until a frame has looked it counts as if it were.
static FOCUSED: AtomicBool = AtomicBool::new(true);
/// ... and nothing of ours has the input.
static THE_GAMES: AtomicBool = AtomicBool::new(false);
/// When the player last did something in the game's window: milliseconds by [`clock`] and one (0: nothing yet).
static TOUCHED: AtomicU64 = AtomicU64::new(0);

/// What the engine is told in this frame.
#[derive(Clone, Copy)]
pub(crate) struct Shown {
    pub(crate) pad: PadState,
    /// The buttons of the pad's last state that was another one than this.
    pub(crate) before: u32,
}

static SHOWN: Mutex<Shown> = Mutex::new(Shown { pad: PadState::REST, before: 0 });
/// What all pads together read, also while something of ours has the input.
static PADS_NOW: Mutex<PadState> = Mutex::new(PadState::REST);

fn lock<T>(of: &Mutex<T>) -> MutexGuard<'_, T> {
    of.lock().unwrap_or_else(PoisonError::into_inner)
}

pub(crate) fn focused() -> bool {
    FOCUSED.load(Relaxed)
}

/// Whether this frame's input is the game's: its window is in front, and nothing of ours has the input.
pub(crate) fn is_the_games() -> bool {
    THE_GAMES.load(Relaxed)
}

fn clock() -> u64 {
    static BEGAN: OnceLock<Instant> = OnceLock::new();
    BEGAN.get_or_init(Instant::now).elapsed().as_millis() as u64
}

/// The player did something just now; it counts if the game's window is in front, for the game or for a panel of ours.
pub(crate) fn touched() {
    if focused() {
        TOUCHED.store(clock() + 1, Relaxed);
    }
}

pub(crate) fn untouched_for() -> Option<Duration> {
    let at = TOUCHED.load(Relaxed);
    (at != 0).then(|| Duration::from_millis((clock() + 1).saturating_sub(at)))
}

pub(crate) fn shown() -> Shown {
    *lock(&SHOWN)
}

pub(crate) fn pads_now() -> PadState {
    *lock(&PADS_NOW)
}

impl Shown {
    fn next(&mut self, pad: PadState) {
        if pad != self.pad {
            *self = Self { pad, before: self.pad.buttons };
        }
    }
}

/// Held together they open our settings, or close them, as F10 does: View with Menu (on a DualSense: Create or the touchpad's click with Options), or
/// View with both shoulders. (As in Fidelity.)
const CHORDS: [u32; 2] = [VIEW | MENU, VIEW | LEFT_SHOULDER | RIGHT_SHOULDER];

/// Hold View (on DualSense: touchpad click) alone for 500 ms while playing to toggle first-person view.
const VIEW_HOLD_DURATION: Duration = Duration::from_millis(500);
/// 0 off, 1 on, `u8::MAX` follows `LARP_PAD_VIEW_FIRST_PERSON` (default on).
static VIEW_FIRST_PERSON: AtomicU8 = AtomicU8::new(u8::MAX);

pub(crate) fn choose_view_first_person(on: Option<bool>) {
    VIEW_FIRST_PERSON.store(on.map_or(u8::MAX, u8::from), Release);
}

fn view_first_person_enabled() -> bool {
    static FROM_ENV: LazyLock<bool> = LazyLock::new(|| {
        std::env::var("LARP_PAD_VIEW_FIRST_PERSON")
            .ok()
            .is_none_or(|v| !matches!(v.trim().to_ascii_lowercase().as_str(), "0" | "off" | "false" | "no"))
    });
    match VIEW_FIRST_PERSON.load(Acquire) {
        0 => false,
        1 => true,
        _ => *FROM_ENV,
    }
}

/// What is kept from one frame to the next.
struct Reader {
    /// The PlayStation pads' waits are counted from here.
    began: Instant,
    script: Option<Scripted>,
    auto: AutoHid,
    /// What the Xbox pads read, by their places.
    pads: [Option<PadState>; PADS],
    /// What the PlayStation pads read, by their numbers.
    reports: Vec<(u64, PadState)>,
    /// The pads whose motors turn.
    motors: Vec<MotorTarget>,
    /// A pad was used: from then on a keyboard without bindings is a keyboard, and no stand-in for a pad.
    pad_used: bool,
    /// When a pad was pressed.
    presses: pointer::Presses,
    buttons: Kept,
    keys: Kept,
    /// Something of ours had the input in the frame before.
    out: bool,
    /// One of [`CHORDS`] was held in the frame before.
    chord: bool,
    /// When View (DualSense touchpad click) began being held alone while playing.
    view_hold_since: Option<Instant>,
    /// Whether the current View hold already toggled first-person view.
    view_hold_fired: bool,
    /// A trainer's menu in the game, if there is one.
    trainer: trainer::Heart,
    /// The next frame shows every press since this one, not only the last.
    every_press: bool,
}

/// What all pads together read, and which kind of them the player is using.
struct Pads {
    all: PadState,
    used: Option<LastInput>,
}

impl Reader {
    fn new(script: Option<Scripted>) -> Self {
        Self {
            began: Instant::now(),
            script,
            auto: AutoHid::default(),
            pads: [None; PADS],
            reports: Vec::new(),
            motors: Vec::new(),
            pad_used: false,
            presses: pointer::Presses::default(),
            buttons: Kept::default(),
            keys: Kept::default(),
            out: false,
            chord: false,
            view_hold_since: None,
            view_hold_fired: false,
            trainer: trainer::Heart::default(),
            every_press: false,
        }
    }

    /// The pads' part of a frame, after the Xbox pads were read; `read` reads the PlayStation pads.
    fn pads(&mut self, mode: playstation::Mode, focused: bool, now: u64, read: impl FnOnce(&mut Vec<(u64, PadState)>)) -> Pads {
        self.auto.sample(mode, &self.pads, now, &mut self.reports, read);
        let mut pads = self.pads;
        if focused {
            self.auto.motor_targets(mode, &pads, &self.reports, &mut self.motors);
        } else {
            // Everything is let go, and no motor turns, until the player is back.
            pads.fill(None);
            self.reports.clear();
            self.motors.clear();
        }
        let active = any_pressed(&pads);
        // The script plays on the first pad, for runs nobody plays: without the focus too, and it is no player's hand.
        if let Some(script) = &self.script {
            pads[0] = Some(script.over(pads[0].unwrap_or_default()));
        }
        let hid = self.reports.first().map(|&(_, pad)| pad);
        let used = select_host_pads(mode, &mut pads, active, hid);
        Pads { all: joined_input(mode, &pads, hid), used }
    }

    /// One of [`CHORDS`] has just come together.
    fn chord(&mut self, held: u32) -> bool {
        let now = CHORDS.iter().any(|all| held & all == *all);
        !std::mem::replace(&mut self.chord, now) && now
    }

    /// View (DualSense touchpad click) held alone for [`VIEW_HOLD_DURATION`]: fires once until released.
    fn view_hold(&mut self, sole_view_held: bool, now: Instant) -> bool {
        if !sole_view_held {
            self.view_hold_since = None;
            self.view_hold_fired = false;
            return false;
        }
        if self.view_hold_fired {
            return false;
        }
        let started = *self.view_hold_since.get_or_insert(now);
        if now.saturating_duration_since(started) >= VIEW_HOLD_DURATION {
            self.view_hold_fired = true;
            return true;
        }
        false
    }

    /// The game's part of what the pads read, nothing while something of ours has the input (`out`).
    fn game_pad(&mut self, out: bool, all: PadState) -> PadState {
        let buttons = self.buttons.pass_buttons(out, all.buttons);
        if out { PadState::REST } else { PadState { buttons, ..all } }
    }
}

static READER: Mutex<Option<Reader>> = Mutex::new(None);

/// The script to play, if there is one. Before the first frame.
pub(crate) fn begin(script: Option<Scripted>) {
    *lock(&READER) = Some(Reader::new(script));
}

/// Reads everything for the frame that begins. The answer is the keyboard's keys.
pub(crate) fn next() -> Keys {
    let window = keys::window();
    let focused = window.is_some();
    let (mut out, (made, world)) = (crate::held_out(), crate::progress());
    FOCUSED.store(focused, Relaxed);
    THE_GAMES.store(focused && !out, Relaxed);

    let mut reader = lock(&READER);
    let reader = reader.get_or_insert_with(|| Reader::new(None));
    if let Some(script) = &mut reader.script {
        script.advance(Instant::now(), made, world);
    }
    xinput::read(&mut reader.pads);
    let now = reader.began.elapsed().as_micros() as u64;
    let Pads { all, used } = reader.pads(playstation::mode(), focused, now, playstation::pads_into);
    rumble::route(&reader.motors);
    *lock(&PADS_NOW) = all;
    // (Fingers only: a script's presses are not in `used`.)
    if reader.chord(if used.is_some() { all.buttons } else { 0 }) {
        crate::toggle_panel();
        // The game gets nothing of the chord itself, from this frame on.
        out = crate::held_out();
        THE_GAMES.store(focused && !out, Relaxed);
    }
    let sole_view = !out && used.is_some() && all.buttons == VIEW;
    if view_first_person_enabled() {
        if reader.view_hold(sole_view, Instant::now()) {
            crate::toggle_first_person();
        }
    } else {
        reader.view_hold_since = None;
        reader.view_hold_fired = false;
    }
    if let Some(input) = used
        && !out
    {
        note_input(input);
        menumouse::on_pad_activity();
        reader.pad_used = true;
        if reader.presses.begin(now)
            && let Some(window) = window
        {
            pointer::pad_taken(window);
        }
    }
    let not_the_games = reader.trainer.beats(all.buttons);
    let mut pad = reader.game_pad(out, PadState { buttons: all.buttons & !not_the_games, ..all });
    if !out
        && crate::smooth_steering_enabled()
        && matches!(
            crate::vehicle::seat(),
            crate::vehicle::Seat::Driver | crate::vehicle::Seat::BoatDriver | crate::vehicle::Seat::AircraftPilot
        )
        && !crate::mouselook::camera_locked_for_minigame()
    {
        let x = pad.left_x;
        pad.left_x = (x * (0.4 + 0.6 * x * x)).clamp(-1.0, 1.0);
    }
    crate::warp_menu_locked(out);
    if !out {
        crate::warp_vehicle(!matches!(crate::vehicle::seat(), crate::vehicle::Seat::None));
        crate::warp_stick(pad.right_x, pad.right_y);
    }

    let down = if focused { keys::down() } else { Keys::default() };
    // (Fingers only: the script's presses are not in `used`, and those a scene makes come as messages of the window's.)
    if used.is_some() || !down.is_empty() {
        touched();
    }
    let passed = reader.keys.pass(out, down);
    if out || reader.out {
        // What was pressed for something of ours, the key that closed it among them.
        keys::forget_all();
    }
    reader.out = out;
    let held = keys::frame(passed, if reader.every_press { keys::ALL } else { keys::LAST });
    let typed = mnk::sample(window.filter(|_| !out), keys::was_unfocused(), held, passed.buttons());
    reader.every_press = typed.as_ref().is_some_and(|typed| typed.retain_taps);
    let keyboard = held.without(keys::MOUSE);
    let typed = match typed {
        Some(typed) => typed.pad,
        None if reader.pad_used => PadState::REST,
        None => fallback(keyboard),
    };
    if !pad.pressed() && (!keyboard.is_empty() || typed.pressed()) {
        note_input(LastInput::KeyboardMouse);
    }
    lock(&SHOWN).next(with_keys(pad, &typed));
    keyboard
}

/// The frame could not be read: nothing is pressed in it.
pub(crate) fn nothing() -> Keys {
    THE_GAMES.store(false, Relaxed);
    lock(&SHOWN).next(PadState::REST);
    Keys::default()
}

#[cfg(test)]
pub(crate) fn show(pad: PadState) {
    lock(&SHOWN).next(pad);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pad::{A, B, X};
    use crate::playstation::Mode;

    const PRESSED: PadState = PadState { buttons: A, left_trigger: 0.5, left_x: -0.75, ..PadState::REST };

    fn frame(reader: &mut Reader, focused: bool, now: u64, reports: &[(u64, PadState)]) -> PadState {
        reader.pads(Mode::Auto, focused, now, |out| out.extend_from_slice(reports)).all
    }

    #[test]
    fn a_touch_counts_when_the_window_is_in_front() {
        FOCUSED.store(false, Relaxed);
        touched();
        assert_eq!(untouched_for(), None, "in another window");
        FOCUSED.store(true, Relaxed);
        assert_eq!(untouched_for(), None, "the window in front is no touch");
        touched();
        let at_once = untouched_for().expect("a touch");
        std::thread::sleep(Duration::from_millis(30));
        FOCUSED.store(false, Relaxed);
        touched();
        let later = untouched_for().expect("a touch");
        FOCUSED.store(true, Relaxed);
        assert!(at_once < Duration::from_secs(5) && later >= at_once + Duration::from_millis(25), "{at_once:?}, {later:?}");
    }

    #[test]
    fn a_pad_is_read_in_its_frame() {
        let mut reader = Reader::new(None);
        assert_eq!(frame(&mut reader, true, 0, &[]), PadState::REST);
        assert!(reader.motors.is_empty());
        reader.pads[2] = Some(PRESSED);
        assert_eq!(frame(&mut reader, true, 16_667, &[]), PRESSED);
        assert_eq!(reader.motors, [MotorTarget::Host(2)]);
    }

    #[test]
    fn a_pad_leaves_and_comes_back_in_another_place() {
        let mut reader = Reader::new(None);
        reader.pads[0] = Some(PRESSED);
        assert_eq!(frame(&mut reader, true, 0, &[]), PRESSED);
        reader.pads[0] = None;
        assert_eq!(frame(&mut reader, true, 16_667, &[]), PadState::REST);
        assert!(reader.motors.is_empty());
        reader.pads[3] = Some(PRESSED);
        assert_eq!(frame(&mut reader, true, 33_333, &[]), PRESSED);
        assert_eq!(reader.motors, [MotorTarget::Host(3)]);
        // A PlayStation pad comes back with a new number.
        reader.pads[3] = None;
        for (id, begins) in [(7, 1_000_000), (9, 2_000_000)] {
            assert_eq!(frame(&mut reader, true, begins, &[(id, PRESSED)]).buttons, A, "at once: no other pad could be the same finger's");
            assert_eq!(reader.motors, [MotorTarget::Hid(id)]);
            assert_eq!(frame(&mut reader, true, begins + 16_667, &[]), PadState::REST);
        }
    }

    #[test]
    fn without_the_focus_everything_is_let_go_and_no_motor_turns() {
        for mode in [Mode::Auto, Mode::Native, Mode::Both, Mode::Off] {
            let mut reader = Reader::new(None);
            let frame = |reader: &mut Reader, focused, now| {
                let pads = reader.pads(mode, focused, now, |out| out.push((1, PadState { buttons: X, ..PadState::REST })));
                (pads.all, pads.used)
            };
            reader.pads[1] = Some(PRESSED);
            frame(&mut reader, true, 0);
            let (there, _) = frame(&mut reader, true, 50_000);
            assert_ne!(there, PadState::REST);
            assert!(!reader.motors.is_empty());
            assert_eq!(frame(&mut reader, false, 66_667), (PadState::REST, None));
            assert!(reader.motors.is_empty(), "{mode:?}");
            assert_eq!(frame(&mut reader, true, 83_333).0, there);
            assert!(!reader.motors.is_empty());
        }
    }

    #[test]
    fn a_panel_of_ours_has_the_pad_and_the_button_that_closed_it() {
        let mut reader = Reader::new(None);
        let stick = PadState { left_x: 0.5, ..PadState::REST };
        let with = |buttons| PadState { buttons, ..stick };
        assert_eq!(reader.game_pad(false, with(A)), with(A));
        assert_eq!(reader.game_pad(true, with(A)), PadState::REST);
        // B closes the panel, and stays down for a while.
        assert_eq!(reader.game_pad(false, with(A | B)), with(A));
        assert_eq!(reader.game_pad(false, with(B)), stick);
        assert_eq!(reader.game_pad(false, stick), stick);
        assert_eq!(reader.game_pad(false, with(B)), with(B));
    }

    #[test]
    fn a_chord_counts_once_until_it_is_let_go() {
        let mut reader = Reader::new(None);
        let mut held = |buttons| reader.chord(buttons);
        assert!(!held(VIEW) && !held(LEFT_SHOULDER | RIGHT_SHOULDER) && !held(VIEW | LEFT_SHOULDER | A));
        assert!(held(VIEW | MENU));
        // Held, with others, or as the other of the two: it is the same one still.
        assert!(!held(VIEW | MENU) && !held(VIEW | MENU | X) && !held(VIEW | LEFT_SHOULDER | RIGHT_SHOULDER));
        assert!(!held(MENU));
        assert!(held(VIEW | LEFT_SHOULDER | RIGHT_SHOULDER));
        assert!(!held(0));
        assert!(held(VIEW | MENU | A));
    }

    #[test]
    fn holding_view_alone_toggles_first_person_once_until_released() {
        let mut reader = Reader::new(None);
        let t0 = Instant::now();
        assert!(!reader.view_hold(true, t0));
        assert!(!reader.view_hold(true, t0 + Duration::from_millis(499)));
        assert!(reader.view_hold(true, t0 + Duration::from_millis(500)));
        // Still held: does not fire a second time.
        assert!(!reader.view_hold(true, t0 + Duration::from_millis(1200)));
        // Released and held again: fires again after another 500 ms.
        assert!(!reader.view_hold(false, t0 + Duration::from_millis(1250)));
        assert!(!reader.view_hold(true, t0 + Duration::from_millis(1300)));
        assert!(reader.view_hold(true, t0 + Duration::from_millis(1800)));
    }

    #[test]
    fn a_script_plays_without_the_focus_and_is_no_players_hand() {
        let mut reader = Reader::new(Some(crate::script::from_text("0s down A")));
        reader.script.as_mut().unwrap().advance(Instant::now(), 1, false);
        for focused in [true, false] {
            let pads = reader.pads(Mode::Auto, focused, 0, |_| {});
            assert_eq!((pads.all.buttons, pads.used), (A, None));
        }
        reader.pads[0] = Some(PadState { buttons: X, ..PadState::REST });
        let pads = reader.pads(Mode::Auto, true, 0, |_| {});
        assert_eq!((pads.all.buttons, pads.used), (A | X, Some(LastInput::Pad)));
    }

    #[test]
    fn the_state_before_is_the_last_that_was_another() {
        let mut shown = Shown { pad: PadState::REST, before: 0 };
        let with = |buttons, left_x| PadState { buttons, left_x, ..PadState::REST };
        shown.next(with(A, 0.0));
        shown.next(with(A, 0.0));
        assert_eq!((shown.pad.buttons, shown.before), (A, 0));
        shown.next(with(0, 0.0));
        shown.next(with(0, 0.0));
        assert_eq!((shown.pad.buttons, shown.before), (0, A));
        shown.next(with(0, 0.5));
        assert_eq!((shown.pad.buttons, shown.before), (0, 0));
    }

    /// Without the focus, so the keys' part is not in it ([`crate::keys`] measures that), and without PlayStation pads.
    #[test]
    #[ignore = "measures this computer"]
    fn a_whole_frame() {
        if !crate::alone(concat!(module_path!(), "::a_whole_frame"), &[("LARP_DUALSENSE", &"0"), ("LARP_MNK", &"0")]) {
            return;
        }
        begin(None);
        xinput::start();
        rumble::start();
        let mut times: Vec<_> = (0..1000)
            .map(|_| {
                std::thread::sleep(std::time::Duration::from_millis(2));
                let begun = Instant::now();
                std::hint::black_box(next());
                begun.elapsed()
            })
            .collect();
        times.sort();
        println!("a frame: {:?} as a rule, {:?} one in a hundred, at worst {:?}", times[500], times[990], times[999]);
    }
}
