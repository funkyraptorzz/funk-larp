//! The city at night, the engine's side of it: the clock the lit windows go by, and the light of the globe lamps along the streets. An option of the
//! player's, off by default; the programs that draw the windows are [`crate::render::night`]'s.
//!
//! *Windows.* Which rooms are lit is one pattern a night, from noon to noon: a night that begins on the 31st goes on into the 1st. The rooms of far
//! buildings are drawn in that pattern as it falls dark (from 17 to 19 o'clock) and in the engine's own by day (from 5 to 7 back again). The engine's
//! clock is read once a frame, behind its own update of the weather, and [`crate::render::night::say`] has it.
//!
//! *Lamps.* The engine has two models of a globe lamp: the near one brings its light with it, the far one is a dot in a table of all distant lights
//! and lights nothing. Between them the near one comes and goes with the streaming, and the street under it goes dark and light again. So the near one
//! serves up to 32 metres (its own limit is 60), and from 24 metres on the street gets its light from the table: for each globe lamp in it that
//! the camera may see one plain light, up to 850 metres away. Which entries are globe lamps their colour, their power and their kind say.
//!
//! All places are of this one build ([`crate::title::BUILD`]).
//!
//! (crsN's Nightlight Fix, `night-lighting.patch` and `src/lmb081` in git.gtahub.st/crsN/crsn-nightlight-fix, `3b2cce9`: `globes.rs` and what it adds to
//! `weather.rs`; GPL-3.0-or-later.)
use std::sync::{Mutex, OnceLock, PoisonError};

use larp_game::hooks::Weather;

use super::weather::{self, DateTime, time_of_day_fraction};
use crate::render::night;
use crate::title::{get, put};

/// The engine's "which model has this name?" (what IS_MODEL_VALID asks), by name, a place for its number, and nought.
const MODEL: usize = 0xBF810;
/// Whether the distant lights are drawn, and their table: room, rows, and where the rows are.
const DRAWN: usize = 0x6B5_26EC;
const TABLE: usize = 0x898_2230;
/// The camera the picture is drawn with: where it is, how it is turned (in radians), and how wide it sees (in degrees).
const CAMERA: usize = 0x208_DC20;
const TURNED: usize = 0x3CE_1A50;
const SEES: usize = 0x3CE_1A90;
/// The engine's "a light here, for this frame": place, red, green, blue, how far it reaches, how strong it is.
const LIGHT: usize = 0x3C3_4B80;

struct Site {
    base: usize,
    weather: Weather,
}

static SITE: OnceLock<Site> = OnceLock::new();

/// Behind the hooks that call [`before`] and [`after`]. `hooked`: whether one of them is there.
pub(super) fn install(base: usize, hooked: bool) {
    if !night::on() {
        return;
    }
    let table = larp_game::hooks::hooks(crate::title::BUILD).and_then(|h| h.weather);
    let Some(weather) = table.filter(|_| hooked) else {
        tracing::warn!("the engine: nobody sees its clock, so the city's windows stay as they are by day, and the lamps' light is left out");
        return;
    };
    let _ = SITE.set(Site { base, weather });
    tracing::info!("the engine: the Nightlight Fix is on, with the clock of the city's windows and the light of its street lamps");
}

/// The engine is about to update its weather.
///
/// # Safety
/// On the engine's thread that does so, from the hook in front of that function.
pub(super) unsafe fn before() {
    let Some(site) = SITE.get() else { return };
    // SAFETY: by contract; the engine's own thread for its models.
    unsafe { near_model_ends_early(site.base) };
}

/// It has done so.
///
/// # Safety
/// As [`before`].
pub(super) unsafe fn after() {
    let Some(site) = SITE.get() else { return };
    // SAFETY: by contract, and only once there is a world with weather.
    unsafe {
        let Some(clock) = weather::clock_of(&site.weather, site.base) else { return };
        static CLOCK: Mutex<WindowClock> = Mutex::new(WindowClock { previous: None, offset: 0 });
        let said = CLOCK.lock().unwrap_or_else(PoisonError::into_inner).sample(&clock);
        night::say(said);
        lamps::draw(site.base, said >> 24);
    }
}

/// The near model of the globe lamp serves up to 32 metres, not 60. Asked for each time: the engine can take the model away and bring it back.
///
/// # Safety
/// As [`before`].
unsafe fn near_model_ends_early(base: usize) {
    const GLOBE: u64 = 0x0029_240B_6BD0_D6A0;
    // SAFETY: the engine's function, on its thread; what it answers is a model of its own.
    unsafe {
        let lookup: extern "system" fn(u64, *mut u32, u32) -> usize = std::mem::transmute(base + MODEL);
        let mut index = 0x3F_FFFF;
        let model = lookup(GLOBE, &mut index, 0);
        // (Its name again, the bits of a number of its size, and its limit as the game has it.)
        if model != 0 && get::<u64>(model + 0x60) == GLOBE && get::<u32>(model + 0x48) == 0x409A_E3FC && get::<f32>(model + 0x3C) == 60.0 {
            put(model + 0x3C, 32.0f32);
            tracing::debug!("the engine: the near model of the globe lamps serves up to 32 metres");
        }
    }
}

/// The number of the night that is, or that comes: from noon to noon. (The engine's months begin at nought.)
fn window_night(c: &DateTime) -> u32 {
    const START: [i32; 12] = [0, 31, 59, 90, 120, 151, 181, 212, 243, 273, 304, 334];
    let y = c.year - 1;
    let leap = c.year % 4 == 0 && (c.year % 100 != 0 || c.year % 400 == 0);
    let date = 365 * y + y / 4 - y / 100 + y / 400 + START[c.month as usize] + i32::from(leap && c.month >= 2) + c.day;
    (date - i32::from(c.hour < 12)) as u32
}

/// The night's number (bits 0 to 23) and how far it has fallen (24 to 31), in one word, so that no draw sees a new night with the old one's dusk.
fn window_state(c: &DateTime) -> u32 {
    let from_noon = (time_of_day_fraction(c) * 24.0 - 12.0).abs();
    let t = ((from_noon - 5.0) / 2.0).clamp(0.0, 1.0);
    let fade = (t * t * (3.0 - 2.0 * t) * 255.0).round() as u32;
    window_night(c) | fade << 24
}

/// A trainer's buttons for the hour can go past midnight without a new date. Those midnights are counted here, both ways, so that there and back
/// again is the same night; one with a new date has counted itself.
#[derive(Default)]
struct WindowClock {
    previous: Option<(u32, i32)>,
    offset: i32,
}

impl WindowClock {
    fn sample(&mut self, clock: &DateTime) -> u32 {
        let state = window_state(clock);
        let night = state & 0x00FF_FFFF;
        let day = night + u32::from(clock.hour < 12);
        if let Some((prev, hour)) = self.previous.replace((day, clock.hour)) {
            if day == prev {
                if hour >= 18 && clock.hour < 6 {
                    self.offset = self.offset.wrapping_add(1);
                } else if hour < 6 && clock.hour >= 18 {
                    self.offset = self.offset.wrapping_sub(1);
                }
            } else if day.abs_diff(prev) > 1 {
                // (Another date altogether, or another game loaded.)
                self.offset = 0;
            }
        }
        (state & 0xFF00_0000) | (night.wrapping_add_signed(self.offset) & 0x00FF_FFFF)
    }
}

mod lamps {
    //! The light of globe lamps out of the engine's table of distant lights.
    use super::*;

    /// The light ends here, and begins to fade so far before.
    const POOL_END: f32 = 850.0;
    const POOL_FADE: f32 = POOL_END - 200.0;
    /// Within these the lamp's own model hands over to it.
    const NEAR: [f32; 2] = [24.0, 38.0];

    fn smooth(v: f32) -> f32 {
        v * v * (3.0 - 2.0 * v)
    }

    #[inline]
    fn pool_fade(distance_sq: f32) -> f32 {
        if distance_sq >= POOL_END * POOL_END {
            return 0.0;
        }
        if distance_sq <= POOL_FADE * POOL_FADE {
            return 1.0;
        }
        smooth((POOL_END - distance_sq.sqrt()) / (POOL_END - POOL_FADE))
    }

    /// The engine's four numbers.
    #[repr(C, align(16))]
    #[derive(Default)]
    struct Vector([f32; 4]);

    /// A row of the table: which it was when it was looked through, and which of its lights are globe lamps.
    #[derive(Default)]
    struct Tile {
        identity: [usize; 4],
        slots: Vec<u16>,
    }

    /// Whether a light of the table is a globe lamp's: the table has no names of models, but the lights of those lamps have colours, powers and
    /// presets of their own.
    pub(super) fn profile(rgb: u32, power: f32, preset: u16) -> bool {
        match (rgb, preset) {
            (0xFFE5_F2FF, 0) => matches!(power, 64.0 | 120.0 | 218.0 | 250.0 | 500.0),
            (0xFFFF_DDCB, 0) => (power - 368.63).abs() < 0.01,
            // Amber globes on divided streets, and the lilac lamps of paths.
            (0xFF0E_89FF, 7) => power == 800.0,
            (0xFFF2_E1FF, 7) => power == 160.0,
            (0xFF57_A7FF, 7) => power == 636.0,
            (0xFF00_5AFF, 6) | (0xFFD7_FFF9, 0) => power == 325.0,
            (0xFFF2_E1FF, 4) => power == 500.0,
            (0xFFD0_FFF0, 0) => power == 320.0,
            (0xFFB5_F6FF, 0) => power == 40.0,
            _ => false,
        }
    }

    impl Tile {
        /// Looks a row through once, and again when it is another: its columns are arrays of the engine's of `n` each.
        ///
        /// # Safety
        /// `data` is a row's of the table, on the engine's thread.
        unsafe fn index(&mut self, data: usize, n: usize, id: usize) {
            // SAFETY: by contract; every column read was seen to be there and as long as the row.
            unsafe {
                let positions = get::<usize>(data);
                let key = [data, positions, n, id];
                if self.identity == key {
                    return;
                }
                self.identity = [0; 4];
                self.slots.clear();
                for column in [0, 1, 2, 6, 8, 9, 10] {
                    if get::<u16>(data + 16 * column + 8) as usize != n || get::<usize>(data + 16 * column) == 0 {
                        return;
                    }
                }
                let [rgb, power, flags, preset, kind, extra] = [16, 32, 96, 128, 144, 160].map(|at| get::<usize>(data + at));
                for j in 0..n {
                    // (A lamp that shines all round, always there, without a flag.)
                    if get::<u8>(kind + j) == 1
                        && get::<u8>(extra + j) == 0
                        && get::<u16>(flags + 2 * j) == 0
                        && profile(get(rgb + 4 * j), get(power + 4 * j), get(preset + 2 * j))
                    {
                        self.slots.push(j as u16);
                    }
                }
                self.identity = key;
            }
        }
    }

    /// Asks the engine for a light for this frame at each globe lamp the camera may see. `night`: how far it has fallen, of 255.
    ///
    /// # Safety
    /// On the engine's thread that updates the weather, while there is a world; the program of this build is at `base`.
    pub(super) unsafe fn draw(base: usize, night: u32) {
        if night == 0 {
            return;
        }
        static CACHE: Mutex<Vec<Tile>> = Mutex::new(Vec::new());
        // SAFETY: by contract; the table the engine's own drawing of distant lights reads, and functions it calls itself, with their signatures.
        unsafe {
            if get::<u8>(base + DRAWN) != 1 {
                return;
            }
            let table = base + TABLE;
            let [room, count] = [0, 4].map(|at| get::<u32>(table + at));
            let rows = get::<usize>(table + 8);
            if count == 0 || count > room || room > 65535 || rows == 0 {
                return;
            }
            let camera: extern "system" fn(&mut Vector) = std::mem::transmute(base + CAMERA);
            let turned: extern "system" fn(&mut Vector, i32) = std::mem::transmute(base + TURNED);
            let sees: extern "system" fn() -> f32 = std::mem::transmute(base + SEES);
            let light: extern "system" fn(&Vector, i32, i32, i32, f32, f32) = std::mem::transmute(base + LIGHT);
            let (mut eye, mut angles) = (Vector::default(), Vector::default());
            camera(&mut eye);
            turned(&mut angles, 2);
            let [x, y, z, _] = eye.0;
            let (sp, cp) = angles.0[0].sin_cos();
            let (sy, cy) = angles.0[2].sin_cos();
            let half = (sees().clamp(5.0, 160.0).to_radians() * 0.5).tan();
            let mut cache = CACHE.lock().unwrap_or_else(PoisonError::into_inner);
            cache.resize_with(count as usize, Tile::default);
            for (i, tile) in cache.iter_mut().enumerate() {
                let row = rows + i * 64;
                let data = get::<usize>(row + 32);
                if data == 0 {
                    continue;
                }
                let n = get::<u16>(data + 88) as usize;
                if n == 0 {
                    continue;
                }
                tile.index(data, n, get::<u32>(row + 48) as usize);
                for &slot in &tile.slots {
                    let j = slot as usize;
                    let [a, b, c] = get::<[f32; 3]>(tile.identity[1] + j * 12);
                    let (dx, dy, dz) = (a - x, b - y, c - z);
                    // A wide cone around what the camera sees: however it is rolled, on a wide screen too, and with how far the light reaches.
                    let ahead = dy * cy - dx * sy;
                    let depth = ahead * cp + dz * sp;
                    let side = dx * cy + dy * sy;
                    let up = dz * cp - ahead * sp;
                    if depth < -15.0 || side * side + up * up > ((depth + 15.0) * half * 3.0 + 15.0).powi(2) {
                        continue;
                    }
                    let d2 = dx * dx + dy * dy + dz * dz;
                    let pool = pool_fade(d2);
                    let [from, to] = NEAR.map(|d| d * d);
                    let blend = smooth(((d2 - from) / (to - from)).clamp(0.0, 1.0));
                    if pool == 0.0 || blend == 0.0 {
                        continue;
                    }
                    let coverage = 1.0 / (1.0 + d2 * half * half / 1_300_000.0);
                    let rgb = get::<u32>(get::<usize>(data + 16) + 4 * j);
                    let power = get::<f32>(get::<usize>(data + 32) + 4 * j);
                    let gain = night as f32 * blend * pool * coverage / 255.0;
                    let [red, green, blue] = [0, 8, 16].map(|shift| (rgb >> shift & 255) as i32);
                    light(&Vector([a, b, c, 0.0]), red, green, blue, 12.0, power * 0.65 * gain);
                }
            }
        }
    }

    #[cfg(test)]
    mod tests {
        use super::{pool_fade, profile};

        #[test]
        fn a_lamps_light_ends_softly_at_850_metres() {
            assert_eq!(pool_fade(650.0 * 650.0), 1.0);
            assert_eq!(pool_fade(750.0 * 750.0), 0.5);
            assert_eq!(pool_fade(510.0 * 510.0 + 680.0 * 680.0), 0.0);
            let mut previous = 1.0;
            for i in 0..=200_000 {
                let distance = i as f32 * 0.005;
                let gain = pool_fade(distance * distance);
                assert!((0.0..=1.0).contains(&gain));
                assert!(gain <= previous + 1e-6 && previous - gain < 0.00004);
                if distance >= 850.0 {
                    assert_eq!(gain, 0.0);
                }
                previous = gain;
            }
        }

        #[test]
        fn a_globe_lamp_is_known_by_its_colour_its_power_and_its_preset() {
            for power in [64.0, 120.0, 218.0, 250.0, 500.0] {
                assert!(profile(0xFFE5_F2FF, power, 0));
            }
            for (rgb, power, preset) in [
                (0xFFFF_DDCB, 368.63, 0),
                (0xFF0E_89FF, 800.0, 7),
                (0xFFF2_E1FF, 160.0, 7),
                (0xFF57_A7FF, 636.0, 7),
                (0xFF00_5AFF, 325.0, 6),
                (0xFFD7_FFF9, 325.0, 0),
                (0xFFF2_E1FF, 500.0, 4),
                (0xFFD0_FFF0, 320.0, 0),
                (0xFFB5_F6FF, 40.0, 0),
            ] {
                assert!(profile(rgb, power, preset));
                assert!(!profile(rgb, 0.0, preset));
                assert!(!profile(rgb, power, 99));
                assert!(!profile(0, power, preset));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_night_is_the_same_by_dates_and_by_a_trainers_hours_both_ways() {
        for new_dates in [false, true] {
            let mut clock = WindowClock::default();
            let start = DateTime { year: 2026, month: 11, day: 10, hour: 23, ..Default::default() };
            let first = window_night(&start);
            for t in (23..=191).chain((0..191).rev()) {
                let c = DateTime { day: start.day + if new_dates { t / 24 } else { 0 }, hour: t % 24, ..start };
                let said = clock.sample(&c);
                assert_eq!(said & 0x00FF_FFFF, first + ((t + 12) / 24) as u32 - 1);
                assert_eq!(said >> 24, window_state(&c) >> 24);
                assert_eq!(clock.sample(&c), said);
            }
        }
    }

    #[test]
    fn it_falls_and_ends_within_two_hours_and_stays_the_same_night() {
        let state = |hour| window_state(&DateTime { year: 2026, month: 11, day: 31, hour, ..Default::default() });
        assert_eq!([12, 5, 7, 17, 19, 18, 6].map(|hour| state(hour) >> 24), [0, 255, 0, 0, 255, 128, 128]);
        assert_eq!(state(18) & 0x00FF_FFFF, state(23) & 0x00FF_FFFF);
    }

    #[test]
    fn a_night_goes_on_into_the_next_date() {
        let night = |year, month, day, hour| window_night(&DateTime { year, month, day, hour, ..Default::default() });
        for ((y, m, d), (ny, nm, nd)) in [
            ((2025, 11, 31), (2026, 0, 1)),
            ((2024, 1, 28), (2024, 1, 29)),
            ((2024, 1, 29), (2024, 2, 1)),
            ((2100, 1, 28), (2100, 2, 1)),
            ((2000, 1, 29), (2000, 2, 1)),
            ((2026, 3, 30), (2026, 4, 1)),
            ((2026, 5, 14), (2026, 5, 15)),
        ] {
            let evening = night(y, m, d, 23);
            assert_eq!([night(ny, nm, nd, 0), night(ny, nm, nd, 11)], [evening; 2]);
            assert_eq!([night(ny, nm, nd, 12), night(ny, nm, nd, 23)], [evening + 1; 2]);
        }
    }
}
