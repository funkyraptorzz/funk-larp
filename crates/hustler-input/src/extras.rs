//! What Fidelity's keys can do beyond ours ([`crate::mnk`]): to walk slowly, the radio at the wheel, the mouse on the left stick (for what one opens,
//! turns or rows), a pilot's own keys for throttle, roll and fire, and a few options of the mouse. None of it is bound or on by itself.
//!
//! Ported from Fidelity's `gameinput/mouse.rs`.

/// The actions that have keys here.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum List {
    Walk,
    Radio,
    LeftStickMouse,
    ThrottleUp,
    ThrottleDown,
    RollLeft,
    RollRight,
    Fire,
    /// All keys but the first of an action that has one in [`crate::mnk`].
    RightStickMouse,
    YawLeft,
    YawRight,
}

/// Those that are here altogether, by their names in `bindings.ini`.
const NAMES: [(&str, List); 8] = [
    ("Walk", List::Walk),
    ("Radio", List::Radio),
    ("LeftStickMouse", List::LeftStickMouse),
    ("AircraftThrottleUp", List::ThrottleUp),
    ("AircraftThrottleDown", List::ThrottleDown),
    ("AircraftRollLeft", List::RollLeft),
    ("AircraftRollRight", List::RollRight),
    ("AircraftFire", List::Fire),
];

/// The options, by their names in `bindings.ini`: what counts if nobody says anything, the least and the most. (`MapMouse` is one more, in words.)
pub(crate) const OPTIONS: [(&str, f32, f32, f32); 9] = [
    ("WalkLength", 0.4, 0.1, 0.95),
    ("StickMouseRange", 400.0, 50.0, 5000.0),
    ("AimFactor", 1.0, 0.1, 2.0),
    ("MapDrag", 1.0, 0.02, 20.0),
    ("ClickPunches", 0.0, 0.0, 1.0),
    ("WheelReversed", 0.0, 0.0, 1.0),
    ("MouseFlies", 0.0, 0.0, 1.0),
    ("MapDragReversed", 0.0, 0.0, 1.0),
    ("MapWheelReversed", 0.0, 0.0, 1.0),
];
/// As many of them are numbers; the others are on or off.
const NUMBERS: usize = 4;

/// What the mouse does on the map (`MapMouse`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum MapMouse {
    /// It points, the map goes where it is dragged, and the wheel makes it larger and smaller about the pointer.
    #[default]
    All,
    /// The wheel alone, about the middle. Otherwise the mouse does what it does in play.
    Wheel,
    Nothing,
}

/// The map and the mouse.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Map {
    pub(crate) mouse: MapMouse,
    /// How far a drag moves the map: 1 is as far as the pointer goes, less than nought the other way.
    pub(crate) drag: f32,
    pub(crate) wheel_reversed: bool,
}

impl Default for Map {
    fn default() -> Self {
        Extras::default().map()
    }
}

#[derive(Clone, Debug)]
pub(crate) struct Extras {
    keys: [Vec<u8>; NAMES.len() + 3],
    /// How far the left stick goes while a key of [`List::Walk`] is held.
    pub(crate) walk_length: f32,
    /// Counts of the mouse from the middle of the left stick to its edge.
    pub(crate) stick_range: f32,
    /// How fast the mouse turns the camera while the player aims a weapon: a part of what it is otherwise.
    pub(crate) aim_factor: f32,
    /// The left button is the fist as well as the trigger, with nothing in hand.
    pub(crate) click_punches: bool,
    pub(crate) wheel_reversed: bool,
    /// In the pilot's seat the mouse is the left stick and not the camera.
    pub(crate) mouse_flies: bool,
    map_mouse: MapMouse,
    map_drag: f32,
    map_drag_reversed: bool,
    map_wheel_reversed: bool,
}

impl Default for Extras {
    fn default() -> Self {
        let [walk_length, stick_range, aim_factor, map_drag, click, wheel, flies, drag, map_wheel] = OPTIONS.map(|(_, usual, ..)| usual);
        Self {
            keys: Default::default(),
            walk_length,
            stick_range,
            aim_factor,
            click_punches: click != 0.0,
            wheel_reversed: wheel != 0.0,
            mouse_flies: flies != 0.0,
            map_mouse: MapMouse::All,
            map_drag,
            map_drag_reversed: drag != 0.0,
            map_wheel_reversed: map_wheel != 0.0,
        }
    }
}

/// The action of this name.
pub(crate) fn list(name: &str) -> Option<List> {
    NAMES.iter().find(|(known, _)| known.eq_ignore_ascii_case(name)).map(|&(_, list)| list)
}

impl Extras {
    pub(crate) fn of(&self, list: List) -> &[u8] {
        &self.keys[list as usize]
    }

    /// Adds keys to an action's.
    pub(crate) fn bind(&mut self, list: List, keys: Vec<u8>) {
        self.keys[list as usize].extend(keys);
    }

    /// The same as [`Self::bind`] for an action that has one key elsewhere: `all` are its keys as the file has them.
    pub(crate) fn bind_others(&mut self, list: List, all: Vec<u8>) {
        self.keys[list as usize] = all.into_iter().skip(1).collect();
    }

    pub(crate) fn has(&self, list: List, vk: u8) -> bool {
        self.of(list).contains(&vk)
    }

    pub(crate) fn any(&self, list: List, held: impl Fn(u8) -> bool) -> bool {
        self.of(list).iter().any(|&vk| held(vk))
    }

    /// The pilot has keys of their own: what is bound to flying does only that then.
    pub(crate) fn flies(&self) -> bool {
        use List::{Fire, RollLeft, RollRight, ThrottleDown, ThrottleUp};
        [ThrottleUp, ThrottleDown, RollLeft, RollRight, Fire].iter().any(|&list| !self.of(list).is_empty())
    }

    /// What is asked for depends on the weapon in hand.
    pub(crate) fn asks_for_the_weapon(&self) -> bool {
        self.click_punches || self.aim_factor != 1.0
    }

    pub(crate) fn map(&self) -> Map {
        let drag = if self.map_drag_reversed { -self.map_drag } else { self.map_drag };
        Map { mouse: self.map_mouse, drag, wheel_reversed: self.map_wheel_reversed }
    }

    pub(crate) fn option(&self, name: &str) -> Option<f32> {
        let switch = |on: bool| f32::from(u8::from(on));
        let all = [
            self.walk_length,
            self.stick_range,
            self.aim_factor,
            self.map_drag,
            switch(self.click_punches),
            switch(self.wheel_reversed),
            switch(self.mouse_flies),
            switch(self.map_drag_reversed),
            switch(self.map_wheel_reversed),
        ];
        OPTIONS.iter().zip(all).find(|((known, ..), _)| known.eq_ignore_ascii_case(name)).map(|(_, value)| value)
    }

    /// Sets the option of this name (a number, or on and off by [`crate::mnk`]'s words). `None`: there is none; false: the value makes no sense.
    pub(crate) fn set(&mut self, name: &str, value: &str, flag: impl Fn(&str) -> Option<bool>) -> Option<bool> {
        if name.eq_ignore_ascii_case("MapMouse") {
            self.map_mouse = match flag(value) {
                Some(true) => MapMouse::All,
                Some(false) => MapMouse::Nothing,
                None if value.trim().eq_ignore_ascii_case("wheel") => MapMouse::Wheel,
                None => return Some(false),
            };
            return Some(true);
        }
        let at = OPTIONS.iter().position(|(known, ..)| known.eq_ignore_ascii_case(name))?;
        let (_, _, least, most) = OPTIONS[at];
        if at < NUMBERS {
            let Some(value) = value.trim().parse::<f32>().ok().filter(|v| v.is_finite()) else { return Some(false) };
            let value = value.clamp(least, most);
            match at {
                0 => self.walk_length = value,
                1 => self.stick_range = value,
                2 => self.aim_factor = value,
                _ => self.map_drag = value,
            }
        } else {
            let Some(on) = flag(value) else { return Some(false) };
            match at {
                4 => self.click_punches = on,
                5 => self.wheel_reversed = on,
                6 => self.mouse_flies = on,
                7 => self.map_drag_reversed = on,
                _ => self.map_wheel_reversed = on,
            }
        }
        Some(true)
    }
}

/// The left stick where it was pushed to, but only this far.
pub(crate) fn walk((x, y): (f32, f32), length: f32) -> (f32, f32) {
    let all = x.hypot(y);
    if all <= 0.001 { (x, y) } else { (x / all * length, y / all * length) }
}

/// The game takes a stick no further from its middle than this for one that rests.
const REST: f32 = 0.24;
/// Less than this from the middle the mouse has not moved it.
const MIDDLE: f32 = 0.02;

/// Where the mouse has put a stick that was at `at`: `range` counts are all the way, and it stays inside its circle, so that a circling mouse turns it.
pub(crate) fn placed([x, y]: [f32; 2], [dx, dy]: [i32; 2], range: f32) -> [f32; 2] {
    let (x, y) = (x + dx as f32 / range, y - dy as f32 / range);
    let far = x.hypot(y).max(1.0);
    [x / far, y / far]
}

/// The same place as the game is told it: a little way is past [`REST`] already.
pub(crate) fn told([x, y]: [f32; 2]) -> (f32, f32) {
    let far = x.hypot(y);
    if far < MIDDLE { (0.0, 0.0) } else { walk((x, y), REST + (1.0 - REST) * far.min(1.0)) }
}

/// Of what a key says and what the mouse says, the stronger.
pub(crate) fn stronger(key: f32, mouse: f32) -> f32 {
    if mouse.abs() > key.abs() { mouse } else { key }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn walking_keeps_the_way_and_shortens_the_stick() {
        assert_eq!(walk((0.0, 0.0), 0.4), (0.0, 0.0));
        assert_eq!(walk((0.0, 1.0), 0.4), (0.0, 0.4));
        let (x, y) = walk((-0.6, 0.8), 0.5);
        assert!((x + 0.3).abs() < 1e-6 && (y - 0.4).abs() < 1e-6, "{x} {y}");
    }

    #[test]
    fn the_mouse_puts_a_stick_somewhere_and_it_stays_there() {
        let mut at = placed([0.0; 2], [100, 0], 400.0);
        assert_eq!(at, [0.25, 0.0]);
        // (Up is up.)
        at = placed(at, [0, -100], 400.0);
        assert_eq!(at, [0.25, 0.25]);
        assert_eq!(placed(at, [0, 0], 400.0), at);
        // It does not leave its circle, and comes back at once.
        at = placed(at, [4000, -4000], 400.0);
        assert!((at[0].hypot(at[1]) - 1.0).abs() < 1e-6, "{at:?}");
        assert!(placed(at, [-40, 0], 400.0)[0] < at[0] - 0.05);
    }

    #[test]
    fn a_little_way_is_past_what_the_game_takes_for_rest() {
        assert_eq!(told([0.01, 0.0]), (0.0, 0.0));
        let (x, y) = told([0.0, -0.05]);
        assert!(x == 0.0 && y < -REST, "{x} {y}");
        assert_eq!(told([1.0, 0.0]), (1.0, 0.0));
        let (x, y) = told([0.3, 0.3]);
        assert!((x - y).abs() < 1e-6, "its way is kept");
        assert_eq!((stronger(1.0, -0.4), stronger(0.0, -0.4)), (1.0, -0.4));
    }

    #[test]
    fn options_have_limits_and_nothing_is_on_by_itself() {
        let mut extras = Extras::default();
        let flag = |value: &str| match value.trim() {
            "1" => Some(true),
            "0" => Some(false),
            _ => None,
        };
        assert!(!extras.flies() && !extras.asks_for_the_weapon() && extras.keys.iter().all(Vec::is_empty));
        for (name, usual, ..) in OPTIONS {
            assert_eq!(extras.option(&name.to_lowercase()), Some(usual), "{name}");
        }
        assert_eq!(extras.set("walklength", " 7 ", flag), Some(true));
        assert_eq!(extras.option("WalkLength"), Some(0.95));
        assert_eq!(extras.set("AimFactor", "0.5", flag), Some(true));
        assert!(extras.asks_for_the_weapon());
        assert_eq!([extras.set("AimFactor", "fast", flag), extras.set("MouseFlies", "2", flag)], [Some(false); 2]);
        assert_eq!(extras.set("MouseFlies", "1", flag), Some(true));
        assert!(extras.mouse_flies && extras.set("Whatever", "1", flag).is_none());
        // Each name is its own.
        for (name, usual, least, most) in OPTIONS {
            let mut extras = Extras::default();
            let other = if usual == most { least } else { most };
            assert_eq!(extras.set(name, &other.to_string(), flag), Some(true), "{name}");
            for (of, usual, ..) in OPTIONS {
                assert_eq!(extras.option(of), Some(if of == name { other } else { usual }), "{of} after {name}");
            }
        }
    }

    #[test]
    fn the_map_follows_the_pointer_unless_the_player_has_it_otherwise() {
        let flag = |value: &str| match value.trim() {
            "1" => Some(true),
            "0" => Some(false),
            _ => None,
        };
        let mut extras = Extras::default();
        assert_eq!(extras.map(), Map { mouse: MapMouse::All, drag: 1.0, wheel_reversed: false });
        assert_eq!(extras.map(), Map::default());
        for (name, value) in [("MapDrag", "2"), ("mapdragreversed", "1"), ("MapWheelReversed", "1"), ("MapMouse", " Wheel ")] {
            assert_eq!(extras.set(name, value, flag), Some(true), "{name}");
        }
        assert_eq!(extras.map(), Map { mouse: MapMouse::Wheel, drag: -2.0, wheel_reversed: true });
        assert_eq!([extras.set("MapMouse", "0", flag), extras.set("MapMouse", "keys", flag)], [Some(true), Some(false)]);
        assert_eq!(extras.map().mouse, MapMouse::Nothing);
    }
}
