//! How likely it is to rain, or to storm, on a day of the draft ([`Engine::plan_days`]). The draft may
//! still change at the midnights to come, so what it has for a day isn't what comes for certain. How it may
//! come out is tried here many times over, by the very rules the engine goes by, and counted: of the days
//! that are told to have rain with 60%, it rains on 6 in 10.

use super::report::{COUNTS, DAY, Sort, UP};
use crate::brain::{DRAFT_DAYS, Engine, Kind, Look, Rng};

const DAYS: usize = DRAFT_DAYS as usize;
/// How often it is tried: enough to tell the tens of a percentage. Once a tick, so that none is held up.
const TRIES: u32 = 240;
/// What the weather is, is looked at so often (in-game minutes).
const EVERY: i64 = 30;

/// Of a day, while most people are up ([`UP`]): in what part of the ways it may come out (0 to 1).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Chances {
    /// It rains for a while.
    pub rain: f32,
    pub storm: f32,
    pub hurricane: f32,
    /// There is most of the same sort of weather as in the draft.
    pub same: f32,
}

/// A day as it may come out.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Outcome {
    pub rain: bool,
    pub storm: bool,
    pub hurricane: bool,
    pub most: Option<Sort>,
}

/// The chances of the days of the draft, worked out bit by bit.
#[derive(Debug, Default)]
pub struct Outlook {
    /// For the draft with this number ([`Engine::drafts`]), sure up to then.
    of: Option<(u32, i64)>,
    draft: [Outcome; DAYS],
    tried: u32,
    counts: [[u32; 4]; DAYS],
}

/// The days of the draft as the plan has them.
fn days(w: &Engine) -> [Outcome; DAYS] {
    let (hours, minute_ms) = (w.hours, w.tuning.minute_ms());
    let sure = w.sure_to().unwrap_or_default();
    // From halfway through the change to it, a weather is the one there is.
    let mut plan = w.planned.iter().map(|p| (p.start_min + (p.fade_ms / minute_ms / 2) as i64, p.weather.kind, p.partner)).peekable();
    let mut now = w.current.map(|k| (k.kind, w.partner));
    std::array::from_fn(|n| {
        let mut day = Outcome::default();
        let times = (0..(UP.1 - UP.0) / EVERY).map(|i| hours.min_of(sure + n as i64 * DAY + UP.0 + i * EVERY));
        let kinds = times.filter_map(|min| {
            while let Some((_, k, partner)) = plan.next_if(|p| p.0 <= min) {
                now = Some((k, partner));
            }
            let (main, partner) = now?;
            let share = partner.map_or(0.0, |p| p.share_at(min));
            // (Of a mix also the weaker one, if there is a good part of it.)
            let counts = |k: &Kind| if *k == main { 1.0 - share } else { share } >= COUNTS as f32 / 100.0;
            let there = [Some(main), partner.map(|p| p.weather.kind)];
            for k in there.into_iter().flatten().filter(counts) {
                day.rain |= k.is_wet();
                day.storm |= k.is_stormy();
                day.hurricane |= k == Kind::Hurricane;
            }
            Some((there[(share > 0.5) as usize].unwrap_or(main), EVERY))
        });
        let most = Sort::most(kinds).map(|(sort, _)| sort);
        Outcome { most, ..day }
    })
}

impl Outlook {
    /// Works on it for a tick: anew once the draft is another. `true`: done just now.
    pub fn work(&mut self, w: &Engine, l: &Look) -> bool {
        let Some(sure) = w.sure_min.filter(|_| w.spell.is_some() && w.forced.is_none()) else {
            self.of = None;
            return false;
        };
        if self.of != Some((w.drafts, sure)) {
            *self = Outlook { of: Some((w.drafts, sure)), draft: days(w), ..Outlook::default() };
        }
        if self.tried == TRIES {
            return false;
        }
        // (The same ones for the same draft: a restart doesn't change what is told.)
        let seed = Rng::new((sure as u64) << 16 | self.tried as u64).next_u64();
        for ((day, draft), counts) in days(&w.future(l, seed)).iter().zip(&self.draft).zip(&mut self.counts) {
            let is = [day.rain, day.storm, day.hurricane, day.most == draft.most];
            counts.iter_mut().zip(is).for_each(|(count, is)| *count += is as u32);
        }
        self.tried += 1;
        self.tried == TRIES
    }

    /// The chances of the days from `sure_min` on. `None` until they are worked out.
    pub fn chances(&self) -> Option<[Chances; DAYS]> {
        self.of.filter(|_| self.tried >= TRIES)?;
        // (No day is told to be surer than the one before it: a common sort of weather may come again by chance.)
        let mut surest = 1.0f32;
        Some(self.counts.map(|c| {
            let [rain, storm, hurricane, same] = c.map(|n| n as f32 / TRIES as f32);
            surest = surest.min(same);
            Chances { rain, storm, hurricane, same: surest }
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::brain::{Fades, Holder, LongSpells, SunnyBreaks, Tuning, Unrest, Variance, hash};

    /// A day of the game's on the weather clock, and the first one here.
    const DAY_MIN: i64 = 3_600;
    const FIRST: i64 = 1_000;

    fn engine(seed: u64) -> Engine {
        let tuning = Tuning::new(Variance::High, true, 25, (600, 5_400), false);
        let tuning = tuning.with_sun(20, SunnyBreaks::Normal).with_long(LongSpells::Rare).with_mixes(33).with_fades(Fades::Varied);
        Engine::new(tuning, seed, Kind::ALL.to_vec())
    }

    /// Plays day after day, with a look every half an hour of the game's. `each` sees each day at its start,
    /// planned and as it is: the engine, a look, the number of the day.
    fn play(e: &mut Engine, days: i64, mut each: impl FnMut(&Engine, &Look, i64)) {
        let mut sky = (hash::SUNNY, hash::SUNNY, 0.0);
        for i in 0..days * DAY / EVERY {
            let clock_min = FIRST * DAY_MIN + i * DAY_MIN * EVERY / DAY;
            let holder = if e.held.is_some() { Holder::Us } else { Holder::Nobody };
            let (from, to, blend) = sky;
            let hour = e.hours.hour(clock_min);
            let l = Look { now_ms: i as u64 * 150_000, clock_min, busy: false, quiet: false, from, to, blend, holder, hour };
            e.tick(&l);
            e.plan_days(&l);
            sky = e.sky(l.now_ms).unwrap_or(sky);
            if i % (DAY / EVERY) == 0 {
                each(e, &l, FIRST + i * EVERY / DAY);
            }
        }
    }

    /// Something told of a day of the draft: what, in what a period, how likely, and whether it came so.
    struct Told {
        seed: u64,
        same: bool,
        period: usize,
        chance: f32,
        came: bool,
    }

    /// What was told each day for `long` days, and what those came out as once they were sure (that doesn't
    /// change any more): rain, storms, and mostly the weather of the draft.
    fn told_and_come(seed: u64, long: i64, tries: u32) -> Vec<Told> {
        let (mut told, mut came) = (Vec::new(), Vec::new());
        let mut outlook = Outlook::default();
        play(&mut engine(seed), long, |e, l, day| {
            // The day that has become sure, with its plan as if it were still to be drawn.
            let mut sure = e.clone();
            sure.sure_min = e.sure_min.map(|min| min - DAY_MIN);
            came.push((day + 1, days(&sure)[0]));
            (0..tries).for_each(|_| _ = outlook.work(e, l));
            assert_eq!(outlook.tried, tries);
            let period = [280, 720].iter().filter(|&&from| e.unrest.now >= from).count();
            for (i, ([rain, storm, _, same], draft)) in outlook.counts.into_iter().zip(outlook.draft).enumerate() {
                told.push((day + 2 + i as i64, period, [rain, storm, same].map(|n| n as f32 / tries as f32), draft.most));
            }
        });
        let came = |day: i64| came.iter().find(|c| c.0 == day).map(|c| c.1);
        let told = told.into_iter().filter_map(|(day, period, chances, most)| Some((came(day)?, period, chances, most)));
        told.flat_map(|(is, period, [rain, storm, same], most)| {
            [(false, rain, is.rain), (false, storm, is.storm), (true, same, is.most == most)].map(|(same, chance, came)| Told { seed, same, period, chance, came })
        })
        .collect()
    }

    #[test]
    fn it_rains_as_often_as_told() {
        const SEEDS: u64 = 20;
        // (Fewer tries than in the game, for the time it takes: the mean stays what it is.)
        let runs: Vec<_> = (0..SEEDS).map(|seed| std::thread::spawn(move || told_and_come(seed, 50, 80))).collect();
        let all: Vec<Told> = runs.into_iter().flat_map(|run| run.join().unwrap()).collect();
        // Of those told with about as high a chance, as many had it, in steady periods, in the usual ones and in
        // restless ones. So had those told to stay as they are. (One midnight changes many days, each of them told
        // six times: how far whole runs are out says how far all of them may be.)
        for (same, period, tenth) in (0..6).flat_map(|i| [0..3, 3..6, 6..9, 9..11].map(|tenth| (i > 2, i % 3, tenth))) {
            let is = |t: &&Told| (t.same, t.period) == (same, period) && tenth.contains(&((t.chance * 10.0).round() as i32));
            let out = |seed| all.iter().filter(is).filter(|t| t.seed == seed).map(|t| t.came as u32 as f32 - t.chance).sum::<f32>();
            let (sum, squares) = (0..SEEDS).map(out).fold((0.0, 0.0), |(sum, squares), out| (sum + out, squares + out * out));
            let n = all.iter().filter(is).count();
            assert!(sum.abs() < 3.0 * squares.sqrt() + 1.0, "same: {same}, period {period}, {tenth:?}: {sum} of {n} out, give or take {}", squares.sqrt());
        }
        // Days far off are told for all but certain in steady periods, and seldom in others.
        let certain = |period| {
            let of: Vec<_> = all.iter().filter(|t| t.same && t.period == period).collect();
            of.iter().filter(|t| t.chance >= 0.9).count() as f32 / of.len() as f32
        };
        assert!(certain(0) > 0.4 && certain(0) > 2.0 * certain(1) && certain(1) > 1.5 * certain(2), "{:?}", [0, 1, 2].map(certain));
    }

    #[test]
    fn it_is_worked_out_once_for_a_draft_and_the_same_again() {
        let mut e = engine(5);
        let mut seen = None;
        play(&mut e, 2, |e, l, _| seen = Some((e.clone(), *l)));
        let (e, l) = seen.unwrap();
        let all = |outlook: &mut Outlook| {
            let n = (1..=TRIES).find(|_| outlook.work(&e, &l)).unwrap();
            assert!(n == TRIES && !outlook.work(&e, &l));
            outlook.chances().unwrap()
        };
        let mut outlook = Outlook::default();
        assert_eq!(outlook.chances(), None);
        let first = all(&mut outlook);
        assert_eq!((all(&mut Outlook::default()), outlook.chances()), (first, Some(first)));
        // The nearer, the surer, and all the more so in a steady period.
        let of = |now| {
            let mut e = e.clone();
            e.unrest = Unrest::read(now, now, 8).unwrap();
            let mut outlook = Outlook::default();
            while !outlook.work(&e, &l) {}
            outlook.chances().unwrap().map(|c| c.same)
        };
        let [steady, usual, restless] = [100, 500, 900].map(of);
        assert!([steady, usual, restless].iter().all(|same| same.is_sorted_by(|a, b| a >= b)));
        assert!(steady[0] > 0.95 && steady[DAYS - 1] > 0.7 && usual[0] > 0.85 && usual[DAYS - 1] < 0.55 && restless[2] < 0.7, "{steady:?} {usual:?} {restless:?}");
        // It changes nothing for the engine, and another draft starts it anew.
        let mut other = e.clone();
        other.drafts += 1;
        assert!(!outlook.work(&other, &l) && outlook.chances().is_none());
        other.forced = Some(Kind::Rain.into());
        assert!(!outlook.work(&other, &l) && outlook.of.is_none());
    }
}
