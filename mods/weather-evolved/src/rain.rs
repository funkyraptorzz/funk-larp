//! Rain that falls.
//!
//! Each weather type is a 0x38-byte record in the game's type table. It names its *kind* at +0x30
//! (a pointer to the kind's name hash: rain, shower, thunderstorm...) and its precipitation preset
//! at +0x28, whose `f32` at +0x18 is how hard it rains. The types the weather cycle uses (index 17
//! on: `am_rain`, `am_thunder_storm`, the seasonal `_sp`/`_su`/`_au` ones, and the ones the mod
//! picks) point at regional presets that are dry under larp, so rain clouds roll in and nothing
//! falls. (That number alone doesn't tell: under PengVIn it rained under types whose preset is dry.
//! The game works out the rain at the camera anew each frame, at 0x2371230 on 1.0.2.1, from other
//! values, and takes the preset's only where the weather is cut to.) This points each rainy type whose preset is dry at the game's own rainy preset of its
//! kind: those of the base types 0 to 16 (drizzle, rain, thunderstorm, hurricane, shower), found
//! by name and checked to rain before anything is changed.
//!
//! The method is KetcappDev's Larp Universal Rain Fix (MIT) and VODKA's Rain Fix (#2326 by
//! @kGierek, from Enlil's fix; GPL-3.0-or-later): the same records, the same kind-to-preset
//! choice. As VODKA's does, it gives the game's presets back during story missions. Every change
//! is a compare-and-swap, so a value the game (or another rain fix) wrote is never overwritten,
//! and a type that already rains is left alone.
//!
//! Pure logic over [`Mem`], so it is tested on the host.

/// Reads and swaps in game memory (or a test's).
pub trait Mem {
    fn u32(&self, addr: usize) -> Option<u32>;
    fn ptr(&self, addr: usize) -> Option<usize>;
    fn f32(&self, addr: usize) -> Option<f32>;
    /// Swaps the pointer at `addr` from `old` to `new`: `true` if it held `old` and now holds `new`.
    fn swap(&mut self, addr: usize, old: usize, new: usize) -> bool;
}

/// A weather type record's size, and where its preset and kind are.
pub const RECORD: usize = 0x38;
const PRESET: usize = 0x28;
const KIND: usize = 0x30;
/// In a preset: how hard it rains.
const PRESET_RAIN: usize = 0x18;
/// The weather cycle's types start here; below are the base types, each named by its kind.
pub const FIRST_CYCLE_TYPE: usize = 17;
pub const MAX_TYPES: usize = 512;

/// Kind name hashes (joaat).
pub mod kind {
    pub const RAIN: u32 = 0x54A6_9840;
    pub const HEAVYRAIN: u32 = 0x7D71_0BF6;
    pub const SHOWER: u32 = 0xE726_79D5;
    pub const SHOWERS: u32 = 0x031E_5073;
    pub const HEAVYSHOWER: u32 = 0xE7CB_5783;
    pub const DRIZZLE: u32 = 0x995C_7F44;
    pub const THUNDER: u32 = 0xB677_829F;
    pub const THUNDERLIGHTNING: u32 = 0x606D_FA69;
    pub const THUNDERSTORM: u32 = 0x7C1C_4A13;
    pub const TROPICALSTORM: u32 = 0x6515_D1FA;
    pub const HURRICANE: u32 = 0x320D_0951;
}

/// The base types whose presets rain, by name.
const BASES: [u32; 5] = [kind::DRIZZLE, kind::RAIN, kind::THUNDERSTORM, kind::HURRICANE, kind::SHOWER];

/// The base type (its name) whose preset rains like a rainy kind; `None` for a dry kind.
pub fn rainy_base(k: u32) -> Option<u32> {
    use kind::*;
    Some(match k {
        // The game's own thunder is dry: it rains like rain here.
        RAIN | THUNDER => RAIN,
        HEAVYRAIN | HEAVYSHOWER | THUNDERSTORM | THUNDERLIGHTNING => THUNDERSTORM,
        SHOWER | SHOWERS => SHOWER,
        DRIZZLE => DRIZZLE,
        TROPICALSTORM | HURRICANE => HURRICANE,
        _ => return None,
    })
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Patch {
    index: usize,
    kind: u32,
    original: usize,
    replacement: usize,
}

/// What one look did.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Report {
    /// Types given a rainy preset now (index, kind).
    pub fixed: Vec<(usize, u32)>,
    /// Types given their own preset back.
    pub restored: usize,
    /// Patches the game wrote over (a load remade the table): its values now.
    pub dropped: usize,
    /// Why nothing could be fixed.
    pub problem: Option<&'static str>,
}

#[derive(Debug, Default)]
pub struct RainFix {
    table: usize,
    patches: Vec<Patch>,
}

fn record(table: usize, i: usize) -> usize {
    table + i * RECORD
}

fn kind_of(m: &impl Mem, table: usize, i: usize) -> Option<u32> {
    let p = m.ptr(record(table, i) + KIND)?;
    if p == 0 {
        return None;
    }
    m.u32(p)
}

fn preset_of(m: &impl Mem, table: usize, i: usize) -> Option<usize> {
    m.ptr(record(table, i) + PRESET)
}

/// How hard a preset rains (`None`: no preset, or unreadable).
fn rain(m: &impl Mem, preset: usize) -> Option<f32> {
    if preset == 0 {
        return None;
    }
    m.f32(preset + PRESET_RAIN).filter(|r| r.is_finite())
}

impl RainFix {
    /// How many types have a rainy preset from the fix now.
    pub fn active(&self) -> usize {
        self.patches.len()
    }

    /// One look at the type table (where it is and how many types it has, as the game has them
    /// now). `fix`: make the rain fall (free roam); `false`: give the game's own presets back (a
    /// story mission, or the fix switched off).
    pub fn update(&mut self, m: &mut impl Mem, table: usize, count: u32, fix: bool) -> Report {
        let mut r = Report::default();
        if table != self.table {
            // The game made a new table (a load): the old patches went with the old one.
            self.patches.clear();
            self.table = table;
        }
        let n = count as usize;
        if table == 0 || n <= FIRST_CYCLE_TYPE || n > MAX_TYPES {
            return r;
        }
        // A slot the game has written since (or a record of another kind now) is the game's again.
        let before = self.patches.len();
        self.patches.retain(|p| {
            p.index >= n || (preset_of(m, table, p.index) == Some(p.replacement) && kind_of(m, table, p.index) == Some(p.kind))
        });
        r.dropped = before - self.patches.len();

        if !fix {
            let mut hidden = Vec::new();
            for p in std::mem::take(&mut self.patches) {
                if p.index >= n {
                    // Past the end for now: given back once the count is whole again.
                    hidden.push(p);
                } else if rain(m, p.original).is_some() && m.swap(record(table, p.index) + PRESET, p.replacement, p.original) {
                    r.restored += 1;
                }
            }
            self.patches = hidden;
            return r;
        }

        // The game's own rainy presets: each base type found by its name, and checked to rain.
        let mut bases = [0usize; BASES.len()];
        for (b, &name) in BASES.iter().enumerate() {
            let found = (0..FIRST_CYCLE_TYPE)
                .find(|&i| m.u32(record(table, i)) == Some(name))
                .and_then(|i| preset_of(m, table, i))
                .filter(|&p| rain(m, p).is_some_and(|x| x > 0.0));
            match found {
                Some(p) => bases[b] = p,
                None => {
                    r.problem = Some("the game's own rainy presets are not where this build keeps them: rain left as it is");
                    return r;
                }
            }
        }

        for i in FIRST_CYCLE_TYPE..n {
            if self.patches.iter().any(|p| p.index == i) {
                continue;
            }
            let Some(k) = kind_of(m, table, i) else { continue };
            let Some(base) = rainy_base(k) else { continue };
            let Some(cur) = preset_of(m, table, i) else { continue };
            // Only a dry preset: one that rains is the game's own (or another fix's) and stays.
            if !rain(m, cur).is_some_and(|x| x <= 0.0) {
                continue;
            }
            let Some(b) = BASES.iter().position(|&x| x == base) else { continue };
            let rep = bases[b];
            if rep == cur {
                continue;
            }
            if m.swap(record(table, i) + PRESET, cur, rep) {
                self.patches.push(Patch { index: i, kind: k, original: cur, replacement: rep });
                r.fixed.push((i, k));
            }
        }
        r
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::brain::joaat;
    use std::collections::HashMap;

    #[derive(Default)]
    struct Fake {
        words: HashMap<usize, u32>,
        ptrs: HashMap<usize, usize>,
        swaps: usize,
    }

    impl Mem for Fake {
        fn u32(&self, a: usize) -> Option<u32> {
            self.words.get(&a).copied()
        }
        fn ptr(&self, a: usize) -> Option<usize> {
            self.ptrs.get(&a).copied()
        }
        fn f32(&self, a: usize) -> Option<f32> {
            self.words.get(&a).map(|&w| f32::from_bits(w))
        }
        fn swap(&mut self, a: usize, old: usize, new: usize) -> bool {
            match self.ptrs.get_mut(&a) {
                Some(v) if *v == old => {
                    *v = new;
                    self.swaps += 1;
                    true
                }
                _ => false,
            }
        }
    }

    const TABLE: usize = 0x1000_0000;
    const OTHER_TABLE: usize = 0x2000_0000;
    const KINDS: usize = 0x3000_0000;
    const PRESETS: usize = 0x4000_0000;

    /// Kind name hash -> where it is stored.
    fn kind_at(k: u32) -> usize {
        KINDS + (k as usize % 0x10_0000) * 4
    }
    fn preset_at(n: usize) -> usize {
        PRESETS + n * 0x100
    }

    /// A table like the game's: the base types 0..17 (by their names, each its own preset), then
    /// cycle types (kind, preset, rain).
    fn world(table: usize, cycle: &[(u32, usize, f32)]) -> Fake {
        let mut m = Fake::default();
        let base_names = [
            "highpressure", "sunny", "misty", "fog", "clouds", "overcast", "x6", "drizzle", "rain", "thunder", "thunderstorm",
            "hurricane", "shower", "hail", "sandstorm", "x15", "x16",
        ];
        let base_rain = [0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.4, 0.6, 0.0, 1.0, 0.8, 0.2, 0.0, 0.0, 0.0, 0.0];
        for (i, name) in base_names.iter().enumerate() {
            let r = record(table, i);
            m.words.insert(r, joaat(name));
            m.ptrs.insert(r + KIND, 0);
            m.ptrs.insert(r + PRESET, preset_at(i));
            m.words.insert(preset_at(i) + PRESET_RAIN, f32::to_bits(base_rain[i]));
        }
        for (j, &(k, preset, rain)) in cycle.iter().enumerate() {
            let r = record(table, FIRST_CYCLE_TYPE + j);
            m.words.insert(r, 0xA000 + j as u32);
            m.words.insert(kind_at(k), k);
            m.ptrs.insert(r + KIND, kind_at(k));
            m.ptrs.insert(r + PRESET, preset_at(preset));
            m.words.insert(preset_at(preset) + PRESET_RAIN, f32::to_bits(rain));
        }
        m
    }

    fn preset(m: &Fake, table: usize, i: usize) -> usize {
        m.ptrs[&(record(table, i) + PRESET)]
    }

    #[test]
    fn kind_hashes_are_their_names() {
        for (h, name) in [
            (kind::RAIN, "rain"),
            (kind::HEAVYRAIN, "heavyrain"),
            (kind::SHOWER, "shower"),
            (kind::SHOWERS, "showers"),
            (kind::HEAVYSHOWER, "heavyshower"),
            (kind::DRIZZLE, "drizzle"),
            (kind::THUNDER, "thunder"),
            (kind::THUNDERLIGHTNING, "thunderlightning"),
            (kind::THUNDERSTORM, "thunderstorm"),
            (kind::TROPICALSTORM, "tropicalstorm"),
            (kind::HURRICANE, "hurricane"),
        ] {
            assert_eq!(joaat(name), h, "{name}");
            assert!(rainy_base(h).is_some(), "{name}");
        }
        assert_eq!(rainy_base(joaat("sunny")), None);
        assert_eq!(rainy_base(joaat("overcast")), None);
        assert_eq!(rainy_base(kind::HEAVYRAIN), Some(kind::THUNDERSTORM));
        assert_eq!(rainy_base(kind::TROPICALSTORM), Some(kind::HURRICANE));
    }

    // Cycle types 17.. : am_rain (dry regional preset 21), am_overcast (dry, not rainy), am_shower
    // (dry 19), am_hurricane (its own preset rains), am_tropical_storm (dry 23), am_thunder (dry 20).
    fn cycle() -> Vec<(u32, usize, f32)> {
        vec![
            (kind::RAIN, 21, 0.0),
            (joaat("overcast"), 22, 0.0),
            (kind::SHOWER, 19, 0.0),
            (kind::HURRICANE, 24, 0.9),
            (kind::TROPICALSTORM, 23, 0.0),
            (kind::THUNDER, 20, 0.0),
        ]
    }

    #[test]
    fn dry_rainy_types_get_their_kinds_preset_and_the_rest_stay() {
        let mut m = world(TABLE, &cycle());
        let mut f = RainFix::default();
        let r = f.update(&mut m, TABLE, 23, true);
        assert_eq!(r.problem, None);
        assert_eq!(r.fixed.len(), 4, "{r:?}");
        assert_eq!(preset(&m, TABLE, 17), preset_at(8)); // rain -> rain's
        assert_eq!(preset(&m, TABLE, 18), preset_at(22)); // overcast: not rainy
        assert_eq!(preset(&m, TABLE, 19), preset_at(12)); // shower -> shower's
        assert_eq!(preset(&m, TABLE, 20), preset_at(24)); // hurricane: rains already
        assert_eq!(preset(&m, TABLE, 21), preset_at(11)); // tropical storm -> hurricane's
        assert_eq!(preset(&m, TABLE, 22), preset_at(8)); // thunder -> rain's
        // Again: nothing more to do.
        let swaps = m.swaps;
        assert_eq!(f.update(&mut m, TABLE, 23, true), Report::default());
        assert_eq!(m.swaps, swaps);
        assert_eq!(f.active(), 4);
    }

    #[test]
    fn missions_get_the_games_presets_back_and_free_roam_the_rain_again() {
        let mut m = world(TABLE, &cycle());
        let mut f = RainFix::default();
        f.update(&mut m, TABLE, 23, true);
        let r = f.update(&mut m, TABLE, 23, false);
        assert_eq!(r.restored, 4);
        assert_eq!(f.active(), 0);
        for (i, p) in [(17, 21), (19, 19), (21, 23), (22, 20)] {
            assert_eq!(preset(&m, TABLE, i), preset_at(p));
        }
        assert_eq!(f.update(&mut m, TABLE, 23, true).fixed.len(), 4);
        assert_eq!(preset(&m, TABLE, 17), preset_at(8));
    }

    #[test]
    fn a_new_table_drops_the_old_patches_without_touching_the_old_one() {
        let mut m = world(TABLE, &cycle());
        let mut f = RainFix::default();
        f.update(&mut m, TABLE, 23, true);
        let other = world(OTHER_TABLE, &cycle());
        m.words.extend(other.words);
        m.ptrs.extend(other.ptrs);
        let swaps = m.swaps;
        let r = f.update(&mut m, OTHER_TABLE, 23, false);
        assert_eq!((r.restored, m.swaps), (0, swaps));
        assert_eq!(preset(&m, TABLE, 17), preset_at(8));
        assert_eq!(f.update(&mut m, OTHER_TABLE, 23, true).fixed.len(), 4);
        assert_eq!(preset(&m, OTHER_TABLE, 17), preset_at(8));
    }

    #[test]
    fn a_value_the_game_wrote_is_never_overwritten() {
        let mut m = world(TABLE, &cycle());
        let mut f = RainFix::default();
        f.update(&mut m, TABLE, 23, true);
        // The game writes its own preset into am_rain's slot (a load remade the table in place).
        m.ptrs.insert(record(TABLE, 17) + PRESET, preset_at(21));
        let r = f.update(&mut m, TABLE, 23, false);
        assert_eq!((r.dropped, r.restored), (1, 3));
        assert_eq!(preset(&m, TABLE, 17), preset_at(21));
        // Another fix already made a type rain: it stays theirs.
        m.ptrs.insert(record(TABLE, 17) + PRESET, preset_at(10));
        let r = f.update(&mut m, TABLE, 23, true);
        assert!(!r.fixed.iter().any(|&(i, _)| i == 17), "{r:?}");
        assert_eq!(preset(&m, TABLE, 17), preset_at(10));
        // When they give it back (dry again), the fix takes it.
        m.ptrs.insert(record(TABLE, 17) + PRESET, preset_at(21));
        assert_eq!(f.update(&mut m, TABLE, 23, true).fixed, vec![(17, kind::RAIN)]);
    }

    #[test]
    fn nothing_changes_unless_the_games_rainy_presets_are_found_and_rain() {
        for broken in [8usize, 12] {
            let mut m = world(TABLE, &cycle());
            m.words.insert(preset_at(broken) + PRESET_RAIN, f32::to_bits(0.0));
            let mut f = RainFix::default();
            let r = f.update(&mut m, TABLE, 23, true);
            assert!(r.problem.is_some());
            assert_eq!((r.fixed.len(), m.swaps), (0, 0));
        }
        let mut m = world(TABLE, &cycle());
        m.words.insert(record(TABLE, 10), joaat("not thunderstorm"));
        let r = RainFix::default().update(&mut m, TABLE, 23, true);
        assert!(r.problem.is_some());
        assert_eq!(m.swaps, 0);
    }

    #[test]
    fn bad_tables_and_unreadable_records_are_skipped() {
        let mut m = world(TABLE, &cycle());
        let mut f = RainFix::default();
        for (t, n) in [(0, 23), (TABLE, 17), (TABLE, 513)] {
            assert_eq!(f.update(&mut m, t, n, true), Report::default());
        }
        // A kind that can't be read, a preset that can't be read, a NaN rain.
        m.ptrs.remove(&(record(TABLE, 17) + KIND));
        m.ptrs.remove(&(record(TABLE, 19) + PRESET));
        m.words.insert(preset_at(23) + PRESET_RAIN, f32::NAN.to_bits());
        let r = f.update(&mut m, TABLE, 23, true);
        assert_eq!(r.fixed, vec![(22, kind::THUNDER)]);
    }

    #[test]
    fn a_shrunk_count_keeps_a_hidden_patch_until_it_can_be_given_back() {
        let mut m = world(TABLE, &cycle());
        let mut f = RainFix::default();
        f.update(&mut m, TABLE, 23, true);
        let r = f.update(&mut m, TABLE, 20, false);
        assert_eq!(r.restored, 2); // 17 and 19; 21 and 22 are past the end for now
        assert_eq!(f.active(), 2);
        assert_eq!(preset(&m, TABLE, 22), preset_at(8));
        let r = f.update(&mut m, TABLE, 23, false);
        assert_eq!(r.restored, 2);
        assert_eq!(preset(&m, TABLE, 22), preset_at(20));
        assert_eq!(f.active(), 0);
    }
}
