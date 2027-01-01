//! How the game itself brings new clouds in, for the log. Nothing here changes anything.
//!
//! When the weather changes, the game doesn't thicken the sky everywhere at once: the new clouds
//! spread over its cloud map in a fixed order, and the spread takes as long as the change. How much
//! of that time one place takes, so how sharp the edge of the new clouds is, comes from numbers the
//! game loads while it starts. The game's own weather changes over a part of each of its schedule's
//! slots, on its clock. Both tell how long a change has to be for its clouds to be seen coming.

use crate::game::{Image, Site, plausible, read, rip_target, verify};

/// The schedule's weather at a time of day (1.0.2.1): `mov r8, [rip+X] ... mov rdi, [rip+Y]`, X = the
/// seasons ([`crate::game::SEASON_TABLE_READ`]), Y = the schedule's days (0x50 bytes each).
pub const SCHEDULE_READ: Site = Site {
    name: "weather schedule read",
    rva: 0x0158_13A0,
    bytes: &[
        0x41, 0x56, 0x56, 0x57, 0x53, 0x48, 0x83, 0xec, 0x38, 0xc5, 0xf8, 0x29, 0x74, 0x24, 0x20, 0x8b, 0x01, 0x44, 0x89,
        0xc3, 0x4c, 0x8b, 0x05, 0x7d, 0x51, 0x5c, 0x09, 0x8b, 0x51, 0x04, 0x48, 0x8b, 0x3d, 0x63, 0x51, 0x5c, 0x09,
    ],
};

/// In the same function: how far a slot's change is, `vmulss xmm0, xmm0, [rip+X]`, X = the `f32` part of
/// a slot that the change to its weather takes.
pub const SCHEDULE_CHANGE: Site = Site {
    name: "weather schedule's change",
    rva: 0x0158_1440,
    bytes: &[0xc5, 0xca, 0x5c, 0xd0, 0xc5, 0xf2, 0x5c, 0xc0, 0xc5, 0xfa, 0x59, 0x05, 0xcc, 0x50, 0x5c, 0x09, 0xc5, 0xea, 0x5e, 0xc0],
};

/// The weather's update: `mov eax, [rip+X]`, X = where the schedule is: `u32` season, cycle and day.
pub const SCHEDULE_NOW: Site = Site {
    name: "weather schedule's day",
    rva: 0x0237_0FA8,
    bytes: &[0x8b, 0x05, 0x9a, 0x55, 0x7d, 0x08, 0x48, 0x8b, 0x0d, 0x83, 0x55, 0x7d, 0x08, 0x8b, 0x15, 0x91, 0x55, 0x7d, 0x08],
};

/// The cloud shaders' constants: `vmovss xmm0, [rip+X]`, X = the `f32` softness of the edge of the new
/// clouds ([`Edge::soft`]). The one before it in the same settings is [`Edge::mask`].
pub const EDGE_READ: Site = Site {
    name: "cloud edge read",
    rva: 0x0545_D5EE,
    bytes: &[
        0xc7, 0x05, 0x64, 0x52, 0x03, 0x03, 0x00, 0x00, 0xa0, 0x40, 0xb8, 0xcd, 0xcc, 0xcc, 0x3d, 0xc5, 0xfa, 0x11, 0x05,
        0x6b, 0x52, 0x03, 0x03, 0xc5, 0xfa, 0x10, 0x05, 0x63, 0xdc, 0x03, 0x03,
    ],
};

/// The same settings, in the same function: `vmovaps xmm0, [rip+X]`, X = the first two of the five pairs of
/// `f32` a cloud layer's part of a change starts and ends at. The other three follow, [`LAYER_SIZE`] apart.
pub const LAYERS_READ: Site = Site {
    name: "cloud layers read",
    rva: 0x0545_D95F,
    bytes: &[
        0xc5, 0x82, 0x5e, 0x05, 0xf1, 0xd4, 0x03, 0x03, 0xc5, 0xfa, 0x11, 0x05, 0xc1, 0x52, 0x03, 0x03, 0xc5, 0xf8, 0x28,
        0x05, 0xe9, 0xd4, 0x03, 0x03,
    ],
};
const LAYER_SIZE: usize = 0xB0;

/// How the clouds of a new weather spread. A place's turn comes by a mask over the map (0 to 1, the high ones
/// first). `p` of the way through a change it is `t = (mask + 2 soft - (1 + 2 soft)(1 - p)) / (2 soft)`,
/// kept within 0 and 1, of the way itself, and each cloud layer goes from the old weather to the new
/// while `t` goes from the layer's start to its end.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Edge {
    pub soft: f32,
    /// Which of the mask's two pictures counts: the first at 0, the second from 0.5.
    pub mask: f32,
    pub layers: [(f32, f32); 5],
}

impl Edge {
    /// The part of a change that one place takes for a layer.
    pub fn part(&self, (start, end): (f32, f32)) -> f32 {
        (end - start).abs() * 2.0 * self.soft / (1.0 + 2.0 * self.soft)
    }

    fn told(&self) -> String {
        let layers: Vec<String> = self.layers.iter().map(|&l| format!("{:.2} to {:.2} ({:.0}% of a change)", l.0, l.1, self.part(l) * 100.0)).collect();
        format!("softness {:.3}, mask {:.2}; what one place takes, by cloud layer: {}", self.soft, self.mask, layers.join(", "))
    }
}

/// Where the settings of the cloud edge are.
#[derive(Clone, Copy, Debug)]
struct EdgeAt {
    soft: usize,
    layers: usize,
}

impl EdgeAt {
    fn find(img: &Image) -> Option<EdgeAt> {
        Some(EdgeAt { soft: global(img, &EDGE_READ, 27, 31)?, layers: global(img, &LAYERS_READ, 20, 24)? })
    }

    /// The settings (`None`: not loaded yet, all zero, or not to be read).
    fn read(&self) -> Option<Edge> {
        let number = |at: usize| read::<f32>(at).filter(|v| v.is_finite());
        let pair = |at: usize| Some((number(at)?, number(at + 4)?));
        let l = self.layers;
        let layers = [pair(l)?, pair(l + 8)?, pair(l + LAYER_SIZE)?, pair(l + 2 * LAYER_SIZE)?, pair(l + 3 * LAYER_SIZE)?];
        let edge = Edge { soft: number(self.soft)?, mask: number(self.soft - 4)?, layers };
        (edge.soft >= 0.0 && layers.iter().any(|l| l.0 != l.1)).then_some(edge)
    }
}

/// The address the operand at `disp` of a site points at (`end`: where its instruction ends), if the
/// site is there.
fn global(img: &Image, s: &Site, disp: usize, end: usize) -> Option<usize> {
    verify(img, s).then(|| img.base + rip_target(s.rva, s.bytes, disp, end) as usize)
}

/// A slot of the game's schedule: the weather type's index and when it ends (part of the day).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Slot {
    pub weather: i32,
    pub end: f32,
}

/// Where the schedule is kept.
#[derive(Clone, Copy, Debug)]
struct ScheduleAt {
    seasons: usize,
    days: usize,
    change: usize,
    now: usize,
}

impl ScheduleAt {
    fn find(img: &Image) -> Option<ScheduleAt> {
        Some(ScheduleAt {
            seasons: global(img, &SCHEDULE_READ, 23, 27)?,
            days: global(img, &SCHEDULE_READ, 33, 37)?,
            change: global(img, &SCHEDULE_CHANGE, 12, 16)?,
            now: global(img, &SCHEDULE_NOW, 2, 6)?,
        })
    }

    /// The days of the cycle the game is on, and which of them it is.
    fn cycle(&self) -> Option<(Vec<Vec<Slot>>, usize)> {
        let [season, cycle, today] = [0, 4, 8].map(|o| read::<u32>(self.now + o).filter(|&i| i < 512).map(|i| i as usize));
        let pointer = |at: usize| read::<usize>(at).filter(|&p| plausible(p));
        let cycles = pointer(pointer(self.seasons)? + 24 * season? + 8)?;
        let entry = cycles + 40 * cycle?;
        let (list, count, days) = (pointer(entry + 8)?, read::<u16>(entry + 16)? as usize, pointer(self.days)?);
        let cycle: Option<Vec<Vec<Slot>>> = (0..count.min(64)).map(|i| Self::day(days + 0x50 * read::<u32>(list + 4 * i)? as usize)).collect();
        Some((cycle?, today?))
    }

    /// A day's slots, if they are in order.
    fn day(at: usize) -> Option<Vec<Slot>> {
        let (types, ends) = (read::<usize>(at + 0x20)?, read::<usize>(at + 0x30)?);
        let count = read::<u16>(at + 0x38)?.min(read::<u16>(at + 0x28)?) as usize;
        let slot = |i: usize| Some(Slot { weather: read(types + 4 * i)?, end: read(ends + 4 * i)? });
        let day: Vec<Slot> = (0..count.min(64)).map(slot).collect::<Option<_>>()?;
        let mut last = 0.0;
        day.iter().all(|s| s.end > std::mem::replace(&mut last, s.end) && s.end <= 1.001).then_some(day)
    }
}

/// The game's schedule in words: how long its weathers last in this cycle, how long the changes take, and
/// today's. `name` gives a weather type's name by its index.
fn schedule_told(cycle: &[Vec<Slot>], today: usize, change: f32, name: impl Fn(i32) -> String) -> Option<String> {
    let hours = |day: &[Slot]| {
        let starts = std::iter::once(0.0).chain(day.iter().map(|s| s.end));
        day.iter().zip(starts).map(|(s, start)| (s.end - start) * 24.0).collect::<Vec<f32>>()
    };
    let mut all: Vec<f32> = cycle.iter().flat_map(|d| hours(d)).collect();
    if all.is_empty() || !(0.0..=1.0).contains(&change) {
        return None;
    }
    all.sort_by(f32::total_cmp);
    let (least, usual, most) = (all[0], all[all.len() / 2], all[all.len() - 1]);
    let clock = |end: f32| {
        let min = (end * 1_440.0).round() as u32;
        format!("{:02}:{:02}", min / 60, min % 60)
    };
    let today: Vec<String> = cycle.get(today)?.iter().map(|s| format!("{} to {}", name(s.weather), clock(s.end))).collect();
    Some(format!(
        "{} weathers in {} days, each for {least:.1} to {most:.1} in-game hours (half of them over {usual:.1}), the change to it over the first {:.0}%: {:.0} to {:.0} in-game minutes (half over {:.0}); today {}",
        all.len(),
        cycle.len(),
        change * 100.0,
        least * change * 60.0,
        most * change * 60.0,
        usual * change * 60.0,
        today.join(", ")
    ))
}

/// Notes the two for the log: once, and again when they are others.
pub struct Clouds {
    edge: Option<EdgeAt>,
    schedule: Option<ScheduleAt>,
    edge_told: Option<Edge>,
    /// The season, cycle and day last told.
    day_told: Option<[u32; 3]>,
    lines: u32,
}

/// No more lines than this a session: what changes all the time tells nothing.
const MOST_LINES: u32 = 24;

impl Clouds {
    pub fn find(img: &Image) -> Clouds {
        Clouds { edge: EdgeAt::find(img), schedule: ScheduleAt::find(img), edge_told: None, day_told: None, lines: 0 }
    }

    /// What is new since it was last asked, in lines for the log. `name` gives a weather type's name by its
    /// index in the game's table.
    pub fn news(&mut self, name: impl Fn(i32) -> String) -> Vec<String> {
        let mut out = Vec::new();
        if self.lines >= MOST_LINES {
            return out;
        }
        if let Some(edge) = self.edge.and_then(|at| at.read()).filter(|e| self.edge_told != Some(*e)) {
            self.edge_told = Some(edge);
            out.push(format!("how the game spreads the clouds of a new weather: {}", edge.told()));
        }
        let day = self.schedule.and_then(|at| Some((at, [read(at.now)?, read(at.now + 4)?, read(at.now + 8)?])));
        if let Some((at, day)) = day.filter(|(_, day)| self.day_told != Some(*day)) {
            let told = at.cycle().zip(read::<f32>(at.change)).and_then(|((cycle, today), change)| schedule_told(&cycle, today, change, name));
            if let Some(told) = told {
                self.day_told = Some(day);
                out.push(format!("the game's own weather schedule: {told}"));
            }
        }
        self.lines += out.len() as u32;
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_sites_point_at_the_values() {
        let to = |s: &Site, disp, end| rip_target(s.rva, s.bytes, disp, end);
        assert_eq!((to(&EDGE_READ, 27, 31), to(&LAYERS_READ, 20, 24)), (0x0849_B270, 0x0849_AE60));
        // Both in the one block of settings, from 0x849ADF0 on.
        assert_eq!(to(&EDGE_READ, 27, 31) - to(&LAYERS_READ, 20, 24), 0x480 - 0x70);
        assert_eq!([to(&SCHEDULE_READ, 23, 27), to(&SCHEDULE_READ, 33, 37)], [0x0AB4_6538, 0x0AB4_6528]);
        assert_eq!([to(&SCHEDULE_CHANGE, 12, 16), to(&SCHEDULE_NOW, 2, 6)], [0x0AB4_651C, 0x0AB4_6548]);
        // The seasons are the ones the mod reads elsewhere.
        let s = &crate::game::SEASON_TABLE_READ;
        assert_eq!(rip_target(s.rva, s.bytes, 17, 21), 0x0AB4_6538);
    }

    #[test]
    fn the_edge_tells_what_one_place_takes_of_a_change() {
        let mut block = vec![0u64; 0x500 / 8];
        let base = block.as_mut_ptr() as usize;
        let at = EdgeAt { soft: base + 0x480, layers: base + 0x70 };
        assert_eq!(at.read(), None, "nothing is loaded yet");
        // SAFETY: inside the block.
        let set = |o: usize, v: f32| unsafe { ((base + o) as *mut f32).write(v) };
        for (o, start, end) in [(0x70, 0.0, 1.0), (0x78, 0.0, 0.5), (0x120, 0.25, 1.0), (0x1D0, 0.0, 1.0), (0x280, 0.5, 1.0)] {
            (set(o, start), set(o + 4, end));
        }
        (set(0x480, 0.1), set(0x47C, 0.5));
        let edge = at.read().unwrap();
        assert_eq!((edge.soft, edge.mask, edge.layers[1], edge.layers[2], edge.layers[4]), (0.1, 0.5, (0.0, 0.5), (0.25, 1.0), (0.5, 1.0)));
        assert!((edge.part(edge.layers[0]) - 1.0 / 6.0).abs() < 1e-6);
        assert!(edge.told().starts_with("softness 0.100, mask 0.50") && edge.told().contains("0.00 to 1.00 (17% of a change), 0.00 to 0.50 (8% of a change)"));
        // Told once, and again when it changes.
        let mut c = Clouds { edge: Some(at), schedule: None, edge_told: None, day_told: None, lines: 0 };
        assert_eq!([c.news(|_| String::new()).len(), c.news(|_| String::new()).len()], [1, 0]);
        set(0x480, 0.2);
        assert_eq!([c.news(|_| String::new()).len(), c.news(|_| String::new()).len()], [1, 0]);
        // Something that never rests isn't told for ever.
        let told: usize = (0..100).map(|i| (set(0x480, i as f32), c.news(|_| String::new()).len()).1).sum();
        assert_eq!(told as u32, MOST_LINES - 2);
        assert_eq!(block.len(), 0x500 / 8);
    }

    #[test]
    fn the_games_schedule_is_read_and_told() {
        let types = [3i32, 7, 3, 5];
        let ends = [0.25f32, 0.5, 1.0, 1.0];
        let mut days = vec![0u64; 3 * 10];
        for (d, (from, count)) in [(1, (0, 3u16)), (2, (3, 1))] {
            days[10 * d + 4] = types[from..].as_ptr() as u64;
            days[10 * d + 5] = count as u64;
            days[10 * d + 6] = ends[from..].as_ptr() as u64;
            days[10 * d + 7] = count as u64;
        }
        let list = [2u32, 1];
        let cycles = [0u64, list.as_ptr() as u64, 2, 0, 0];
        let seasons = [0u64, cycles.as_ptr() as u64, 1];
        let (seasons_at, days_at, change) = (seasons.as_ptr() as usize, days.as_ptr() as usize, 0.25f32);
        let mut now = [0u32, 0, 1];
        let at = ScheduleAt { seasons: &raw const seasons_at as usize, days: &raw const days_at as usize, change: &raw const change as usize, now: now.as_mut_ptr() as usize };
        // SAFETY: the day, in `now`.
        let go_to = |day: u32| unsafe { (at.now as *mut u32).add(2).write(day) };
        let (cycle, today) = at.cycle().unwrap();
        assert_eq!((cycle.len(), today, cycle[0].as_slice()), (2, 1, [Slot { weather: 5, end: 1.0 }].as_slice()));
        assert_eq!(cycle[1].iter().map(|s| s.weather).collect::<Vec<_>>(), [3, 7, 3]);
        let mut c = Clouds { edge: None, schedule: Some(at), edge_told: None, day_told: None, lines: 0 };
        let told = c.news(|i| format!("w{i}"));
        assert_eq!(
            told,
            ["the game's own weather schedule: 4 weathers in 2 days, each for 6.0 to 24.0 in-game hours (half of them over 12.0), the change to it over the first 25%: 90 to 360 in-game minutes (half over 180); today w3 to 06:00, w7 to 12:00, w3 to 24:00"]
        );
        assert!(c.news(|_| String::new()).is_empty());
        // Another day is told, one that isn't there isn't.
        go_to(0);
        assert!(c.news(|i| format!("w{i}"))[0].ends_with("today w5 to 24:00"));
        go_to(9);
        assert!(c.news(|_| String::new()).is_empty());
        // Ends that aren't in order are no schedule.
        days[10 + 6] = [0.5f32, 0.25, 1.0].as_slice().as_ptr() as u64;
        go_to(1);
        assert!(at.cycle().is_none());
    }
}
