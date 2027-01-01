//! What the days of the mod's seasons were like: what is kept of them while they go by ([`Diary`]), and what is told
//! of a season once it is over ([`Recap`]). No game and no drawing here, so it is tested.

use super::draw::Icon;
use super::report::{DAY, Report, Sky, Sort, UP, Whose};
use super::words::Language;
use crate::brain::{Kind, SpellKind};
use crate::heat::Heat;
use crate::season::{Cycle, Mood, Season, Unlike};

const HOUR: i64 = 60;
/// So much of a day while people are up has to be known for it to count, in in-game minutes, and so many days for a
/// recap.
const KNOWN: i64 = 8 * HOUR;
const LEAST_DAYS: usize = 3;
/// Rain goes on over a gap as short as this: the game was started again.
const GAP: i64 = 10;
/// A hot day, in degrees Celsius and Fahrenheit.
const HOT: (i32, i32) = (32, 90);
/// So many days are named one by one.
const NAMED: usize = 4;
/// The skies behind a cold front clear in so many in-game minutes at the most, from the start of that to halfway.
const CLEARS: i64 = 6 * HOUR;
/// So many letters an alert has room for.
const SHORT: usize = 24;

/// How many days of 14 each season has as a rule that are sunny, cloudy, rainy and stormy, by the weather that makes
/// most of them. From 4,000 years of `examples/seasons.rs`, with the default settings.
const USUAL: [[f64; 4]; 4] = [[7.1, 4.1, 2.1, 0.7], [5.4, 3.9, 3.3, 1.4], [5.5, 2.4, 3.2, 2.9], [3.7, 3.7, 4.2, 2.4]];

/// How much of the time each season has the weathers of a mood ([`Mood::weathers`]) as a rule, in percent. From the same
/// years.
const fn usual_share(mood: Mood) -> [f64; 4] {
    match mood {
        Mood::Foggy => [4.6, 3.5, 1.4, 4.6],
        Mood::Showery => [3.1, 7.4, 7.4, 7.6],
        Mood::Hazy => [0.8, 1.7, 4.1, 1.2],
        Mood::Tropical => [0.4, 0.6, 2.2, 2.5],
        Mood::Electric => [1.3, 2.8, 5.2, 3.8],
        Mood::Dramatic => [10.3, 12.7, 10.9, 9.0],
        Mood::Drizzly => [3.0, 3.9, 2.2, 5.5],
        _ => [0.0; 4],
    }
}

/// So many cold fronts a winter has as a rule, in 14 days. From the same years.
const FRONTS: f64 = 1.5;

/// A weather there was, by the minutes of its season.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Piece {
    from: i64,
    to: i64,
    kind: Kind,
    /// It rained, and there was a storm, over a good part of the sky.
    rains: bool,
    storms: bool,
    /// It was a sandstorm.
    dust: bool,
    /// The least and the most degrees Celsius, where they are known.
    heat: Option<(f32, f32)>,
}

/// What is kept of one season.
#[derive(Clone, Debug, PartialEq)]
struct Kept {
    /// Which one it is ([`Cycle::number`]), and how many days it has.
    number: i64,
    days: u32,
    /// One after the other. There are gaps where missions had their own weather, or the player wasn't there.
    pieces: Vec<Piece>,
    /// The minutes at which the skies cleared behind a winter's cold fronts.
    fronts: Vec<i64>,
}

/// The weathers there were in this season and in the one before it. It goes by the day of the season, not by the game's
/// date, which loads and missions move.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Diary {
    seasons: Vec<Kept>,
}

/// The least and the most of two.
fn both(a: Option<(f32, f32)>, b: Option<(f32, f32)>) -> Option<(f32, f32)> {
    match (a, b) {
        (Some(a), Some(b)) => Some((a.0.min(b.0), a.1.max(b.1))),
        _ => a.or(b),
    }
}

/// How warm a weather was between two in-game minutes, in degrees Celsius.
fn heat_of(sky: &Sky, from: i64, to: i64, metric: bool) -> Option<(f32, f32)> {
    let Some(Heat::ByHour(by)) = sky.heat else { return None };
    let celsius = |t: f32| if metric { t } else { (t - 32.0) / 1.8 };
    let next = (from.div_euclid(20) + 1) * 20;
    let all = [from, to].into_iter().chain((next..to).step_by(20)).map(|min| celsius(by.at(min)));
    // (To a tenth, as the file has it.)
    all.map(|t| (t * 10.0).round() / 10.0).fold(None, |most, t| both(most, Some((t, t))))
}

impl Kept {
    /// Nothing after this minute has been yet: an older save. (A cold front may have, until `clear`.)
    fn cut(&mut self, now: i64, clear: i64) {
        self.pieces.retain(|p| p.from < now);
        self.pieces.iter_mut().for_each(|p| p.to = p.to.min(now));
        self.fronts.retain(|&end| end <= clear);
    }

    /// Adds what is new of it. (Each day has its own pieces, because each has its own warmth.)
    fn add(&mut self, piece: Piece) {
        match self.pieces.last_mut() {
            Some(last) if last.to == piece.from && piece.from % DAY != 0 && (last.kind, last.rains, last.storms, last.dust) == (piece.kind, piece.rains, piece.storms, piece.dust) => {
                (last.to, last.heat) = (piece.to, both(last.heat, piece.heat));
            }
            _ => self.pieces.push(piece),
        }
    }

    fn known_to(&self) -> i64 {
        self.pieces.last().map_or(0, |p| p.to)
    }

    /// The weathers of one of its days, from 0, between these of its minutes: which, and how long.
    fn within(&self, day: i64, (from, to): (i64, i64)) -> impl Iterator<Item = (&Piece, i64)> {
        let (from, to) = (day * DAY + from, day * DAY + to);
        self.pieces.iter().map(move |p| (p, p.to.min(to) - p.from.max(from))).filter(|(_, long)| *long > 0)
    }

    fn day(&self, day: i64) -> Option<Past> {
        if self.within(day, UP).map(|(_, long)| long).sum::<i64>() < KNOWN {
            return None;
        }
        let sort = Sort::most(self.within(day, UP).map(|(p, long)| (p.kind, long)))?.0;
        // (Whatever else there was, and also by night.)
        let hurricane = self.within(day, (0, DAY)).any(|(p, _)| p.kind == Kind::Hurricane);
        let heat = self.within(day, (0, DAY)).fold(None, |most, (p, _)| both(most, p.heat));
        let dust = self.within(day, (0, DAY)).any(|(p, _)| p.dust);
        Some(Past { sort: if hurricane { Sort::Hurricane } else { sort }, dust, heat })
    }

    /// Whether the weather was like this mood of the season, as far as that can be told. (Of sun and storms the counts of
    /// the days tell.)
    fn was(&self, mood: Mood) -> bool {
        let long = |is: &dyn Fn(Kind) -> bool| self.pieces.iter().filter(|p| is(p.kind)).map(|p| p.to - p.from).sum::<i64>() as f64;
        // More fronts than usual, or fewer?
        let fronts = || {
            let known = (0..self.days as i64).filter(|&day| self.day(day).is_some()).count() as f64;
            (self.fronts.len() as f64 * 14.0).total_cmp(&(FRONTS * known))
        };
        match mood {
            Mood::Stormy | Mood::Calm | Mood::Sunny | Mood::Grey => false,
            Mood::Crisp => fronts().is_gt(),
            Mood::Mild => fronts().is_lt(),
            _ if mood.weathers().is_empty() => true,
            _ => long(&|k| mood.weathers().contains(&k)) * 100.0 > usual_share(mood)[self.number.rem_euclid(4) as usize] * long(&|_| true),
        }
    }

    /// The longest time that it rained without an end: when that began, and how long it was.
    fn longest_rain(&self) -> Option<(i64, i64)> {
        let mut longest: Option<(i64, i64)> = None;
        let mut now: Option<(i64, i64)> = None;
        for p in self.pieces.iter().filter(|p| p.rains) {
            now = Some(match now {
                Some((from, to)) if p.from <= to + GAP => (from, p.to),
                _ => (p.from, p.to),
            });
            longest = now.filter(|n| longest.is_none_or(|l| n.1 - n.0 > l.1 - l.0)).or(longest);
        }
        longest.map(|(from, to)| (from, to - from))
    }
}

impl Diary {
    /// Takes in what there was until now. (Not in a mission, which may have a time of its own for a while, nor before
    /// the seasons have followed a load: this one would be cut to another day of it, or be gone.)
    pub fn look(&mut self, r: &Report) {
        let Some(cycle) = r.seasons.map(|s| s.cycle).filter(|_| r.whose != Whose::Mission && !r.astray) else { return };
        let long = cycle.days as i64 * DAY;
        let gone = |min: i64| (min - cycle.start).rem_euclid(long);
        let now = cycle.at(r.now, DAY).number;
        // (With another length its days are other ones.)
        self.seasons.retain(|s| s.number == now && s.days == cycle.days || s.number == now - 1);
        // (While the skies clear behind a front, the spell told is the one behind it already, and the front none of those to
        // come. It is still the one told before that, if it is in this spell. Just after a mission none is told for a moment.)
        let mut told = r.spans.iter().filter_map(|s| Some((s.from, s.spell?)));
        let clears = match told.next() {
            Some((_, clear @ (SpellKind::Fair | SpellKind::LongSunny))) => told.find(|s| s.1 != clear).map_or(CLEARS, |(end, _)| (end - r.now).min(CLEARS)),
            _ => 0,
        };
        self.seasons.iter_mut().filter(|s| s.number == now).for_each(|s| s.cut(gone(r.now), gone(r.now) + clears));
        for (from, to, sky) in &r.before {
            // (Each part in its own day, and so in its own season.)
            let mut at = *from;
            while at < *to {
                let next = (*to).min(at + DAY - gone(at) % DAY);
                self.add(&cycle, cycle.at(at, DAY).number, gone(at), at..next, sky, r.metric);
                at = next;
            }
        }
        // (Also those to come, for as long as they are told: they may go through while the player sleeps.)
        for end in r.fronts_end().filter(|&end| end > r.now && end <= r.end && cycle.at(end, DAY).number == now) {
            self.season(now, cycle.days).fronts.push(gone(end));
        }
        self.seasons.retain(|s| s.number == now || s.number == now - 1);
    }

    /// What is kept of this season, from now on if there is nothing yet.
    fn season(&mut self, number: i64, days: u32) -> &mut Kept {
        let i = self.seasons.iter().position(|s| s.number == number).unwrap_or_else(|| {
            self.seasons.push(Kept { number, days, pieces: Vec::new(), fronts: Vec::new() });
            self.seasons.len() - 1
        });
        &mut self.seasons[i]
    }

    fn add(&mut self, cycle: &Cycle, number: i64, gone: i64, min: std::ops::Range<i64>, sky: &Sky, metric: bool) {
        let kept = self.season(number, cycle.days);
        let (from, to) = (gone.max(kept.known_to()), gone + min.end - min.start);
        if from < to && kept.days == cycle.days {
            let heat = heat_of(sky, min.start + from - gone, min.end, metric);
            kept.add(Piece { from, to, kind: sky.kind, rains: sky.rains(), storms: sky.is_stormy(), dust: sky.is_sandstorm(), heat });
        }
    }

    /// The recap of the season before the one there is now, if enough of it is known.
    pub fn recap(&self, r: &Report) -> Option<Recap> {
        let now = r.season(r.now)?;
        let kept = self.seasons.iter().find(|s| s.number == now.number - 1)?;
        let days: Vec<Option<Past>> = (0..kept.days as i64).map(|day| kept.day(day)).collect();
        if days.iter().flatten().count() < LEAST_DAYS {
            return None;
        }
        let rain = kept.longest_rain().filter(|(_, long)| *long >= HOUR).map(|(from, long)| (from.div_euclid(DAY) as usize + 1, long));
        let cycle = r.seasons?.cycle;
        let before = Cycle { start: 0, number: kept.number, days: kept.days, ..cycle };
        let unlike = before.stretches(0, DAY).map(|s| (s.what, s.from as usize..s.to as usize + 1)).collect();
        let known = before.known_for(0, DAY).into_iter().filter(|&mood| kept.was(mood)).collect();
        Some(Recap { season: now.before().season(), days, rain, storms: kept.pieces.iter().any(|p| p.storms), unlike, known })
    }

    /// As its file has it.
    pub fn to_text(&self) -> String {
        let mut text = String::from(
            "; Weather Evolved: what the weather was like in this season and the one before it, for the recap in Weather+.\n\
             ; Written by the mod. A season is its number and how many days it has, a weather goes from one minute of it to another.\n\
             ; The skies clear behind a cold front at the minute it has.\n",
        );
        for s in &self.seasons {
            text += &format!("season = {} {}\n", s.number, s.days);
            for p in &s.pieces {
                let wet = if p.storms { "storm" } else if p.rains { "rain" } else if p.dust { "dust" } else { "dry" };
                let heat = p.heat.map_or(String::new(), |(low, high)| format!(" {low:.1} {high:.1}"));
                text += &format!("was = {} {} {:?} {wet}{heat}\n", p.from, p.to, p.kind);
            }
            s.fronts.iter().for_each(|end| text += &format!("front = {end}\n"));
        }
        text
    }

    /// What can't be read in it, or can't be, is left out.
    pub fn parse(text: &str) -> Diary {
        let mut diary = Diary::default();
        for (key, value) in text.lines().filter(|l| !l.starts_with(';')).filter_map(|l| l.split_once('=')) {
            let words: Vec<&str> = value.split_whitespace().collect();
            let number = |i: usize| words.get(i).and_then(|w: &&str| w.parse::<i64>().ok()).filter(|n| n.unsigned_abs() < 1 << 40);
            match key.trim() {
                "season" => {
                    let days = number(1).and_then(|n| u32::try_from(n).ok()).filter(|n| crate::season::DAYS.contains(n));
                    diary.seasons.extend(number(0).zip(days).map(|(number, days)| Kept { number, days, pieces: Vec::new(), fronts: Vec::new() }));
                }
                "was" => {
                    let (Some(from), Some(to), Some(kept)) = (number(0), number(1), diary.seasons.last_mut()) else { continue };
                    let Some(kind) = words.get(2).and_then(|w| Kind::ALL.into_iter().find(|k| format!("{k:?}") == *w)) else { continue };
                    let wet = words.get(3).copied().unwrap_or_default();
                    let degrees = |i: usize| words.get(i).and_then(|w| w.parse::<f32>().ok()).filter(|t| (-50.0..80.0).contains(t));
                    if (kept.known_to()..kept.days as i64 * DAY).contains(&from) && from < to && to <= kept.days as i64 * DAY {
                        kept.pieces.push(Piece { from, to, kind, rains: !matches!(wet, "dry" | "dust"), storms: wet == "storm", dust: wet == "dust", heat: degrees(4).zip(degrees(5)) });
                    }
                }
                "front" => {
                    let Some((end, kept)) = number(0).zip(diary.seasons.last_mut()) else { continue };
                    if (0..kept.days as i64 * DAY).contains(&end) && kept.fronts.last().is_none_or(|&last| last < end) {
                        kept.fronts.push(end);
                    }
                }
                _ => {}
            }
        }
        diary
    }
}

/// A day of a season that is over.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Past {
    pub sort: Sort,
    /// There was a sandstorm.
    pub dust: bool,
    /// The least and the most degrees Celsius.
    heat: Option<(f32, f32)>,
}

/// Which of the sorts of days that are counted it is: sunny, cloudy, rainy or stormy.
pub const fn counted_as(sort: Sort) -> usize {
    match sort {
        Sort::Sun => 0,
        Sort::Clouds | Sort::Overcast | Sort::Mist | Sort::Sandstorm => 1,
        Sort::Drizzle | Sort::Rain => 2,
        Sort::Storms | Sort::Hurricane => 3,
    }
}

const fn hot(metric: bool) -> i32 {
    if metric { HOT.0 } else { HOT.1 }
}

/// In the player's unit.
fn degrees(celsius: f32, metric: bool) -> i32 {
    if metric { celsius } else { celsius * 1.8 + 32.0 }.round() as i32
}

impl Past {
    pub fn warmest(&self, metric: bool) -> Option<i32> {
        self.heat.map(|(_, high)| degrees(high, metric))
    }

    fn coolest(&self, metric: bool) -> Option<i32> {
        self.heat.map(|(low, _)| degrees(low, metric))
    }

    fn counts_as(&self) -> usize {
        counted_as(self.sort)
    }
}

/// How a season was that is over.
#[derive(Clone, Debug, PartialEq)]
pub struct Recap {
    pub season: Season,
    /// Its days in order, `None` where too little is known of one.
    pub days: Vec<Option<Past>>,
    /// The day the longest rain began on, from 1, and how many minutes it lasted.
    rain: Option<(usize, i64)>,
    /// There was a storm at all.
    storms: bool,
    /// The days it had that were to be unlike the rest, from 0.
    unlike: Vec<(Unlike, std::ops::Range<usize>)>,
    /// What its page had it known for, as far as it was like that.
    known: Vec<Mood>,
}

/// Something that stood out: a picture, what it is, on which days, and how much.
pub struct Record {
    pub icon: Icon,
    pub what: &'static str,
    pub when: String,
    pub much: String,
}

/// The longest of the times that something was so on days in a row: the first of them, from 0, and how many.
fn longest_row(days: impl Iterator<Item = bool>) -> Option<(usize, usize)> {
    let (mut most, mut now) = (None, 0);
    for (i, so) in days.enumerate() {
        now = if so { now + 1 } else { 0 };
        if now > most.map_or(0, |(_, n)| n) {
            most = Some((i + 1 - now, now));
        }
    }
    most
}

impl Recap {
    /// The days that are known, from 1.
    fn known(&self) -> impl Iterator<Item = (usize, &Past)> {
        self.days.iter().enumerate().filter_map(|(i, day)| Some((i + 1, day.as_ref()?)))
    }

    /// How many days were sunny, cloudy, rainy and stormy.
    pub fn counts(&self) -> [usize; 4] {
        let mut n = [0; 4];
        self.known().for_each(|(_, day)| n[day.counts_as()] += 1);
        n
    }

    /// How many are as a rule, of as many days.
    fn usually(&self) -> [f64; 4] {
        let known = self.known().count() as f64;
        USUAL[self.season as usize].map(|n| n * known / 14.0)
    }

    /// The same in whole days, which add up.
    pub fn usual(&self) -> [usize; 4] {
        let usually = self.usually();
        let mut whole = usually.map(|n| n as usize);
        let left = self.known().count() - whole.iter().sum::<usize>();
        let mut order = [0, 1, 2, 3];
        order.sort_by(|&a, &b| usually[b].fract().total_cmp(&usually[a].fract()));
        order.iter().take(left).for_each(|&i| whole[i] += 1);
        whole
    }

    /// The days on which there was a hurricane, one for each, from 1.
    fn hurricanes(&self) -> Vec<usize> {
        let is = |day: usize| day > 0 && self.days[day - 1].is_some_and(|d| d.sort == Sort::Hurricane);
        // (One that goes on over midnight is one.)
        (1..=self.days.len()).filter(|&day| is(day) && !is(day - 1)).collect()
    }

    /// What it was like, in a line or two.
    pub fn headline(&self, l: Language) -> Vec<String> {
        let (counts, usually) = (self.counts(), self.usually());
        let many = (self.known().count() as f64 * 0.12).max(2.0);
        let more: [f64; 4] = std::array::from_fn(|i| counts[i] as f64 - usually[i]);
        // (The rougher of two alike.)
        let most = (0..4).max_by(|&a, &b| more[a].total_cmp(&more[b])).filter(|&i| more[i] >= many);
        let hurricanes = self.hurricanes().len();
        // What it was known for says more than the counts, if it goes with them.
        let goes = |mood: &Mood, i: usize| mood.weathers().first().is_some_and(|&k| counted_as(Sort::of(k)) == i);
        let known: Vec<Mood> = self.known.iter().copied().filter(|mood| most.is_none_or(|i| goes(mood, i))).collect();
        let calm = hurricanes == 0 && !self.storms;
        // (Of two things only the first where there is more to tell.)
        let named = if hurricanes > 0 || calm { &known[..known.len().min(1)] } else { &known };
        let mut lines: Vec<String> = named.iter().map(|&mood| l.mood(mood).into()).collect();
        if lines.is_empty() {
            let first = match most {
                Some(0) => l.mood(Mood::Sunny),
                Some(1) => l.mood(Mood::Grey),
                Some(2) => l.say("High rainfall", "Piovosità alta"),
                Some(_) => l.mood(Mood::Stormy),
                None if calm => return vec![l.say("No storms recorded", "Nessun temporale registrato").into()],
                None => l.say("Near the seasonal average", "Nella media stagionale"),
            };
            lines.push(first.into());
        }
        match hurricanes {
            0 if calm => lines.push(l.say("No storms", "Nessun temporale").into()),
            0 => {}
            1 => lines.push(l.say("1 hurricane", "1 uragano").into()),
            n => lines.push(format!("{n} {}", l.say("hurricanes", "uragani"))),
        }
        lines
    }

    /// How long it was, and since when it is over, on this day of the next one.
    pub fn length(&self, l: Language, day: u32) -> String {
        let (all, known) = (self.days.len(), self.known().count());
        let days = match all == known {
            true => format!("{all} {}", l.say("days", "giorni")),
            false => format!("{known} {} {all} {}", l.say("of", "di"), l.say("days", "giorni")),
        };
        match day {
            1 => format!("{days}, {}", l.say("ended yesterday", "terminati ieri")),
            _ => format!("{days}, {} {day} {}", l.say("ended", "terminati"), l.say("days ago", "giorni fa")),
        }
    }

    /// The two sorts of days there were most of, and how many of each.
    fn most(&self) -> Vec<(usize, usize)> {
        let counts = self.counts();
        let mut order: Vec<(usize, usize)> = (0..4).map(|i| (i, counts[i])).filter(|c| c.1 > 0).collect();
        // (The rougher of two as many.)
        order.sort_by_key(|&(i, n)| std::cmp::Reverse((n, i)));
        order.truncate(2);
        order
    }

    /// "7 sunny days, 4 stormy".
    pub fn line(&self, l: Language) -> String {
        let parts: Vec<String> = self.most().iter().enumerate().map(|(at, &(i, n))| l.days_of(i, n, at == 0)).collect();
        parts.join(", ")
    }

    /// The same for an alert, or the first part of it where that is too long.
    pub fn short_line(&self, l: Language) -> String {
        let most = self.most();
        let Some(&(i, n)) = most.first() else { return String::new() };
        let both = most.get(1).map(|&(j, m)| l.few_days_of((i, n), (j, m))).filter(|text| text.chars().count() <= SHORT);
        both.unwrap_or_else(|| l.days_of(i, n, true))
    }

    /// The warmest days, from 1, and how warm they were, in the player's unit.
    fn warmest(&self, metric: bool) -> Option<(Vec<usize>, i32)> {
        let all = || self.known().filter_map(|(day, d)| Some((day, d.warmest(metric)?)));
        let top = all().map(|(_, t)| t).max()?;
        Some((all().filter(|(_, t)| *t == top).map(|(day, _)| day).collect(), top))
    }

    /// The days that stand out among the others: the warmest, if they are few.
    pub fn marked(&self, metric: bool) -> Vec<usize> {
        self.warmest(metric).map_or(Vec::new(), |(days, _)| if days.len() <= NAMED { days } else { Vec::new() })
    }

    /// The days, from 0, of the longest row of sunny ones in one part of it, for which `more` holds too.
    fn sunny_row(&self, days: std::ops::Range<usize>, more: impl Fn(&Past) -> bool) -> Option<std::ops::Range<usize>> {
        let days = days.start.min(self.days.len())..days.end.min(self.days.len());
        let so = |d: &Option<Past>| d.is_some_and(|d| d.counts_as() == 0 && more(&d));
        let (first, many) = longest_row(self.days[days.clone()].iter().map(so))?;
        Some(days.start + first..days.start + first + many)
    }

    /// A summer's: three sunny, hot days in a row or more, as they came. Where one was to be, two are enough.
    fn heat_wave(&self, metric: bool) -> Option<std::ops::Range<usize>> {
        let row = |days| self.sunny_row(days, |d| d.warmest(metric).is_some_and(|t| t >= hot(metric)));
        let longest = row(0..self.days.len()).filter(|row| self.season == Season::Summer && row.len() >= 3);
        let to_be = || self.unlike.iter().filter(|u| u.0 == Unlike::HeatWave).filter_map(|u| row(u.1.clone()));
        longest.or_else(|| to_be().find(|row| row.len() == 2))
    }

    /// An autumn's, if it was to have them and they came.
    fn late_summer(&self) -> Option<std::ops::Range<usize>> {
        let all = self.unlike.iter().filter(|u| u.0 == Unlike::LateSummer).filter_map(|u| self.sunny_row(u.1.clone(), |_| true));
        all.filter(|row| row.len() >= 2).max_by_key(|row| (row.len(), std::cmp::Reverse(row.start)))
    }

    /// What stood out in it.
    pub fn records(&self, l: Language, metric: bool) -> Vec<Record> {
        const MOST: usize = 5;
        const USUALLY: usize = 4;
        let named = |days: &[usize]| match days {
            [day] => format!("{} {day}", l.say("day", "giorno")),
            _ if days.len() <= NAMED => days.iter().map(usize::to_string).collect::<Vec<_>>().join(", "),
            _ => format!("{} {}", days.len(), l.say("days", "giorni")),
        };
        let of = |t: i32| format!("{t}°");
        let hot = hot(metric);
        let winter = self.season == Season::Winter;
        let mut all = Vec::new();
        let mut row = |icon, what, days: std::ops::Range<usize>| {
            let top = self.days[days.clone()].iter().flatten().filter_map(|d| d.warmest(metric)).max();
            let when = format!("{} {}–{}", l.say("days", "giorni"), days.start + 1, days.end);
            all.push(Record { icon, what, when, much: top.map_or(String::new(), of) });
        };
        if let Some(days) = self.heat_wave(metric) {
            row(Icon::Haze, l.say("Heat wave", "Ondata di calore"), days);
        }
        if let Some(days) = self.late_summer() {
            row(Icon::Sun, l.say("Late warm spell", "Caldo tardivo"), days);
        }
        if let Some(coolest) = self.known().filter_map(|(_, d)| d.coolest(metric)).min().filter(|_| winter) {
            all.push(Record { icon: Icon::Moon, what: l.say("Season low", "Minima stagionale"), when: String::new(), much: of(coolest) });
        }
        if let Some((days, top)) = self.warmest(metric) {
            all.push(Record { icon: Icon::Sun, what: l.say("Season high", "Massima stagionale"), when: named(&days), much: of(top) });
        }
        let hot_days = self.known().filter(|(_, d)| d.warmest(metric).is_some_and(|t| t >= hot)).count();
        if hot_days > 0 && !winter {
            let what = match metric {
                true => l.say("Days at 32° or above", "Giorni con almeno 32°"),
                false => l.say("Days at 90° or above", "Giorni con almeno 90°"),
            };
            all.push(Record { icon: Icon::Haze, what, when: String::new(), much: hot_days.to_string() });
        }
        if let Some((day, long)) = self.rain {
            let much = format!("{} h", (long + HOUR / 2) / HOUR);
            all.push(Record { icon: Icon::Rain, what: l.say("Longest rainfall", "Pioggia più lunga"), when: named(&[day]), much });
        }
        let hurricanes = self.hurricanes();
        if !hurricanes.is_empty() {
            all.push(Record { icon: Icon::Hurricane, what: l.say("Hurricanes", "Uragani"), when: named(&hurricanes), much: hurricanes.len().to_string() });
        }
        let dust: Vec<usize> = self.known().filter(|(_, d)| d.dust).map(|(day, _)| day).collect();
        if !dust.is_empty() {
            // (Rarer than all but the hurricanes and the heat waves: it isn't the one left out.)
            all.truncate(MOST - 1);
            all.push(Record { icon: Icon::Sandstorm, what: l.say("Sandstorms", "Tempeste di sabbia"), when: named(&dust), much: dust.len().to_string() });
        }
        all.truncate(MOST);
        let dry = longest_row(self.days.iter().map(|d| d.is_some_and(|d| d.counts_as() < 2))).filter(|row| row.1 > 2);
        if let Some((_, many)) = dry.filter(|_| all.len() < USUALLY) {
            all.push(Record { icon: Icon::SunCloud, what: l.say("Consecutive dry days", "Giorni asciutti consecutivi"), when: String::new(), much: many.to_string() });
        }
        all
    }
}

#[cfg(test)]
pub mod tests {
    use super::super::report::tests::{NOW, sky, stormy};
    use super::*;
    use crate::app::report::Seasons;
    use crate::heat::ByHour;
    use crate::season::First;
    use Kind::*;

    /// The recap that there is on this day of the season after one with these days, each of one weather and as warm.
    pub fn recap(season: Season, year: i64, days: &[(Kind, f32)], day: i64) -> Report {
        let mut r = stormy();
        let number = 4 * year + season as i64;
        let next = Cycle { start: (r.now.div_euclid(DAY) + 1 - day) * DAY, number: number + 1, days: days.len() as u32, first: First::Chapter };
        r.seasons = Some(Seasons { cycle: next, sun: true, own: true, hurricanes: true });
        let mut text = format!("season = {number} {}\n", days.len());
        for (i, &(kind, warm)) in days.iter().enumerate() {
            let wet = if kind.is_stormy() { "storm" } else if kind.is_wet() { "rain" } else { "dry" };
            text += &format!("was = {} {} {kind:?} {wet} {} {warm}\n", i as i64 * DAY, (i as i64 + 1) * DAY, warm - 8.0);
        }
        r.recap = Diary::parse(&text).recap(&r);
        r
    }

    /// The summer of the mockup.
    pub const SUMMER: [(Kind, f32); 14] = [
        (Sunny, 27.0), (Clouds, 34.0), (Thunder, 32.0), (Thunderstorm, 34.0), (Rain, 28.0), (Sunny, 33.0), (Thunder, 32.0),
        (Clear, 32.0), (Sunny, 26.0), (Rain, 29.0), (Sunny, 34.0), (Hurricane, 33.0), (Sunny, 31.0), (HighPressure, 34.0),
    ];

    fn told(r: &Report, l: Language, metric: bool) -> Vec<String> {
        let all = r.recap.as_ref().unwrap().records(l, metric);
        all.iter().map(|x| [x.what, x.when.as_str(), x.much.as_str()].into_iter().filter(|t| !t.is_empty()).collect::<Vec<_>>().join(" | ")).collect()
    }

    #[test]
    fn a_season_that_is_over_is_told_as_it_was() {
        // (A year whose summer has no heat wave, and is like most.)
        let summer = |y: i64| Cycle { start: 0, number: 4 * y + 2, days: 14, first: First::Chapter };
        let year = (0..).find(|&y| summer(y).stretches(0, DAY).next().is_none() && summer(y).known_for(0, DAY).is_empty()).unwrap();
        let r = recap(Season::Summer, year, &SUMMER, 1);
        let (was, l) = (r.recap.as_ref().unwrap(), Language::English);
        assert_eq!((was.season, was.counts(), was.usual()), (Season::Summer, [7, 1, 2, 4], [6, 2, 3, 3]));
        assert_eq!(was.line(l), "7 sunny days, 4 stormy");
        assert_eq!(was.line(Language::Italian), "7 giorni di sole, 4 di temporali");
        assert_eq!((was.short_line(l).as_str(), was.short_line(Language::Italian).as_str()), ("7 sunny days, 4 stormy", "Sole 7, temporali 4"));
        assert_eq!(was.headline(l), ["Near the seasonal average", "1 hurricane"]);
        assert_eq!([1, 2, 9].map(|day| was.length(l, day)), ["14 days, ended yesterday", "14 days, ended 2 days ago", "14 days, ended 9 days ago"]);
        assert_eq!(was.marked(true), [2, 4, 11, 14]);
        assert_eq!(told(&r, l, true), ["Season high | 2, 4, 11, 14 | 34°", "Days at 32° or above | 9", "Longest rainfall | day 3 | 72 h", "Hurricanes | day 12 | 1"]);
        assert_eq!(told(&r, l, false)[..2], ["Season high | 2, 4, 11, 14 | 93°", "Days at 90° or above | 9"]);
        // Only until the season after it is over, and only with enough days.
        assert!(recap(Season::Summer, year, &SUMMER, 14).recap.is_some() && recap(Season::Summer, year, &SUMMER, 15).recap.is_none());
        assert!(recap(Season::Summer, year, &SUMMER[..4], 1).recap.is_some());
        // Days that aren't known don't count.
        let mut few = r.clone();
        few.recap.as_mut().unwrap().days[..5].fill(None);
        let few = few.recap.unwrap();
        assert_eq!((few.counts(), few.length(l, 1), few.usual().iter().sum::<usize>()), ([6, 0, 1, 2], "9 of 14 days, ended yesterday".into(), 9));
    }

    /// The headline after so many days of each weather, in a season that was known for this, its lines beside each other.
    fn headline(season: Season, moods: &[Mood], kinds: &[(Kind, usize)], l: Language) -> String {
        let days: Vec<(Kind, f32)> = kinds.iter().flat_map(|&(k, n)| std::iter::repeat_n((k, 28.0), n)).collect();
        let cycle = |year: i64| Cycle { start: 0, number: 4 * year + season as i64, days: days.len() as u32, first: First::Chapter };
        let year = (1..).find(|&year| cycle(year).known_for(0, DAY) == moods).unwrap();
        recap(season, year, &days, 1).recap.unwrap().headline(l).join(" | ")
    }

    #[test]
    fn the_headline_has_what_the_season_was_known_for() {
        let of = |season, moods: &[Mood], kinds: &[(Kind, usize)]| [Language::English, Language::Italian].map(|l| headline(season, moods, kinds, l));
        let usual = [(Sunny, 4), (Overcast, 2), (Rain, 3), (Drizzle, 1), (Thunder, 2)];
        let and = |more: &[(Kind, usize)]| [&usual[..], more].concat();
        let foggy = and(&[(Fog, 2)]);
        assert_eq!(of(Season::Autumn, &[Mood::Foggy], &foggy), ["Frequent fog", "Nebbie frequenti"]);
        // Two things, but only the first beside a hurricane.
        let both = [Mood::Foggy, Mood::Drizzly];
        assert_eq!(of(Season::Autumn, &both, &foggy), ["Frequent fog | Frequent drizzle", "Nebbie frequenti | Pioviggini frequenti"]);
        assert_eq!(of(Season::Autumn, &both, &and(&[(Fog, 1), (Hurricane, 1)])), ["Frequent fog | 1 hurricane", "Nebbie frequenti | 1 uragano"]);
        // Not if there was none of it, nor if the days were about something else. What the days tell isn't told twice.
        assert_eq!(of(Season::Autumn, &[Mood::Foggy], &and(&[(Clouds, 2)])), ["Near the seasonal average", "Nella media stagionale"]);
        assert_eq!(of(Season::Autumn, &[Mood::Foggy], &[(Fog, 1), (Rain, 13)])[0], "High rainfall | No storms");
        assert_eq!(of(Season::Autumn, &[Mood::Foggy], &[(Fog, 7), (Rain, 4), (Sunny, 3)])[0], "Frequent fog | No storms");
        assert_eq!(of(Season::Autumn, &[Mood::Sunny], &and(&[(Clouds, 2)]))[0], "Near the seasonal average");
        // The days don't tell of these.
        assert_eq!(of(Season::Winter, &[Mood::Early], &[(Sunny, 7), (Overcast, 4), (Rain, 2), (Thunder, 1)]), ["Early onset", "Inizio anticipato"]);
    }

    #[test]
    fn the_headline_has_what_was_more_than_usual() {
        let of = |season, kinds: &[(Kind, usize)]| headline(season, &[], kinds, Language::English);
        assert_eq!(of(Season::Winter, &[(Sunny, 8), (Overcast, 4), (Rain, 2)]), "No storms recorded");
        assert_eq!(of(Season::Winter, &[(Sunny, 12), (Overcast, 2)]), "Abundant sunshine | No storms");
        assert_eq!(of(Season::Spring, &[(Sunny, 5), (Clouds, 4), (Shower, 4), (Thunder, 1)]), "Near the seasonal average");
        assert_eq!(of(Season::Autumn, &[(Sunny, 1), (Overcast, 3), (Rain, 9), (Thunder, 1)]), "High rainfall");
        assert_eq!(of(Season::Autumn, &[(Fog, 6), (Thunder, 5), (Hurricane, 2), (Clouds, 2), (Hurricane, 1)]), "High storm activity | 2 hurricanes");
    }

    #[test]
    fn a_heat_wave_is_told_if_it_came() {
        let wave = |y: i64| Cycle { start: 0, number: 4 * y + 2, days: 14, first: First::Chapter }.stretches(0, DAY).next();
        let year = (0..).find(|&y| wave(y).is_some()).unwrap();
        let first = wave(year).unwrap().from as usize;
        let mut days = [(Overcast, 27.0); 14];
        days[first..first + 3].fill((Sunny, 34.0));
        let told_of = |days: &[(Kind, f32)]| told(&recap(Season::Summer, year, days, 1), Language::English, true)[0].clone();
        assert_eq!(told_of(&days), format!("Heat wave | days {}–{} | 34°", first + 1, first + 3));
        // Two are enough where it was to be, but not with a cloudy day between them, or no more than warm.
        let mut two = days;
        two[first].0 = Clouds;
        assert_eq!(told_of(&two), format!("Heat wave | days {}–{} | 34°", first + 2, first + 3));
        two[first..first + 3].copy_from_slice(&[(Sunny, 34.0), (Clouds, 34.0), (Sunny, 34.0)]);
        assert!(told_of(&two).starts_with("Season high"));
        two[first..first + 3].fill((Sunny, 30.0));
        assert!(told_of(&two).starts_with("Season high"));
        // In a summer that wasn't to have one it takes three, and in a spring there is none.
        let year = (0..).find(|&y| wave(y).is_none()).unwrap();
        let of = |season, many: usize| {
            let mut days = [(Overcast, 27.0); 14];
            days[6..6 + many].fill((Clear, 33.0));
            told(&recap(season, year, &days, 1), Language::English, true)[0].clone()
        };
        assert_eq!(of(Season::Summer, 4), "Heat wave | days 7–10 | 33°");
        assert!(of(Season::Summer, 2).starts_with("Season high") && of(Season::Spring, 4).starts_with("Season high"));
    }

    #[test]
    fn a_loaded_save_leaves_the_days_of_its_season() {
        let start = NOW.div_euclid(DAY) * DAY;
        let cycle = Cycle { start, number: 402, days: 14, first: First::Chapter };
        for days in [-30, -10, -3, -1, 1, 5, 10, 30] {
            let mut diary = Diary::default();
            play(&mut diary, Cycle { number: 401, start: start - 14 * DAY, ..cycle }, start - 14 * DAY..start + 6 * DAY, 30, |_| Sunny);
            let before = diary.clone();
            // The clock is the save's at once. The plan follows a little later, and is on the same day of the season then.
            let mut r = stormy();
            (r.now, r.astray) = (start + (6 + days) * DAY, true);
            r.seasons = Some(Seasons { cycle, sun: true, own: true, hurricanes: true });
            diary.look(&r);
            assert_eq!(diary, before, "{days} days");
            (r.seasons.as_mut().unwrap().cycle.start, r.astray) = (start + days * DAY, false);
            diary.look(&r);
            assert_eq!(diary, before, "{days} days");
        }
    }

    /// Played on from this in-game minute to that one, a look every so many, under a weather by the hour.
    fn play(diary: &mut Diary, cycle: Cycle, minutes: std::ops::Range<i64>, every: usize, weather: impl Fn(i64) -> Kind) -> Report {
        play_with(diary, cycle, minutes, every, weather, |_, _| None)
    }

    /// The same with the spells: the one of an hour, as it is told at a minute.
    fn play_with(diary: &mut Diary, cycle: Cycle, minutes: std::ops::Range<i64>, every: usize, weather: impl Fn(i64) -> Kind, spell: impl Fn(i64, i64) -> Option<SpellKind>) -> Report {
        let mut last: Option<Report> = None;
        for now in minutes.step_by(every) {
            let mut r = stormy();
            r.now = now;
            r.seasons = Some(Seasons { cycle, sun: true, own: true, hurricanes: true });
            r.spans = (0..60).map(|i| (now.div_euclid(HOUR) + i) * HOUR).map(|from| (from, Sky { heat: ByHour::new(crate::brain::joaat("am_sunny_su"), None, 0, false).map(Heat::ByHour), ..sky(weather(from), None, 0) }))
                .map(|(from, sky)| crate::app::report::Span { from: from.max(now), play: 0, sky: Some(sky), spell: spell(now, from) }).collect();
            r.end = now + 2 * DAY;
            last.iter().for_each(|last| r.remember(last, 0));
            diary.look(&r);
            last = Some(r);
        }
        last.unwrap()
    }

    #[test]
    fn it_is_kept_while_the_days_go_by() {
        let start = NOW.div_euclid(DAY) * DAY;
        let cycle = Cycle { start, number: 402, days: 5, first: First::Chapter };
        // Rain from 20:00 on the first day to 08:00 on the third, a hurricane in the fourth night.
        let weather = |min: i64| match (min - start).div_euclid(HOUR) {
            20..56 => Rain,
            97..100 => Hurricane,
            _ => Sunny,
        };
        let mut whole = Diary::default();
        let r = play(&mut whole, cycle, start..start + 5 * DAY + 100, 2, weather);
        let was = whole.recap(&r).unwrap();
        assert_eq!(was.days.iter().map(|d| d.unwrap().sort).collect::<Vec<_>>(), [Sort::Sun, Sort::Rain, Sort::Sun, Sort::Sun, Sort::Hurricane]);
        assert_eq!((was.rain, was.hurricanes(), was.storms), (Some((1, 36 * HOUR)), vec![5], true));
        assert!(was.days.iter().flatten().all(|d| d.warmest(true) == Some(34) && d.coolest(true) == Some(26)), "{:?}", was.days);
        // Its file has all of it.
        assert_eq!(Diary::parse(&whole.to_text()).recap(&r).unwrap(), was);
        // The same with the game closed and started again, an older save loaded, and a night slept through. (In whole
        // degrees: it depends a little on when it looks.)
        let seen = |was: Recap| (was.rain, was.days.iter().flatten().map(|d| (d.sort, d.warmest(true), d.coolest(true))).collect::<Vec<_>>());
        let mut again = Diary::default();
        play(&mut again, cycle, start..start + 2 * DAY + 700, 2, weather);
        let mut again = Diary::parse(&again.to_text());
        play(&mut again, cycle, start + DAY + 300..start + 3 * DAY, 2, weather);
        play(&mut again, cycle, start + 3 * DAY - 1..start + 5 * DAY + 100, 480, weather);
        let slept = play(&mut again, cycle, start + 5 * DAY + 50..start + 5 * DAY + 100, 2, weather);
        assert_eq!(seen(again.recap(&slept).unwrap()), seen(was));
        // A mission's weather isn't the season's, and without most of a day it isn't known.
        let mut r = slept.clone();
        (r.whose, r.now) = (Whose::Mission, r.now - 7 * HOUR);
        let before = again.clone();
        again.look(&r);
        assert_eq!(again, before);
        let mut late = Diary::default();
        let r = play(&mut late, cycle, start + DAY + 16 * HOUR..start + 5 * DAY + 100, 2, weather);
        assert_eq!(late.recap(&r).unwrap().days.iter().map(Option::is_some).collect::<Vec<_>>(), [false, false, true, true, true]);
    }

    #[test]
    fn a_winter_is_told_as_crisp_or_mild_by_its_cold_fronts() {
        let start = NOW.div_euclid(DAY) * DAY;
        let of = |mood: Mood| (1..).map(|year| Cycle { start, number: 4 * year, days: 14, first: First::Chapter }).find(|c| c.known_for(start, DAY) == [mood]).unwrap();
        // Storm systems of twelve hours from noon of these days on, with clear skies behind them.
        let fronts = |diary: &mut Diary, cycle: Cycle, days: &[i64], minutes: std::ops::Range<i64>, every: usize| {
            let storms = |min: i64| days.iter().any(|day| (12..24).contains(&((min - start).div_euclid(HOUR) - day * 24)));
            // (In its last hour the change to those has begun, so it is told as theirs once it is there.)
            let spell = |now: i64, from: i64| if storms(from) && (from > now || storms(from + HOUR)) { SpellKind::StormSystem } else { SpellKind::Fair };
            play_with(diary, cycle, minutes, every, |min| if storms(min) { Rain } else { Sunny }, |now, from| Some(spell(now, from)))
        };
        let told = |mood: Mood, days: &[i64]| {
            let mut diary = Diary::default();
            let r = fronts(&mut diary, of(mood), days, start..start + 14 * DAY + 60, 30);
            assert_eq!(Diary::parse(&diary.to_text()), diary);
            assert_eq!(diary.seasons[0].fronts, days.iter().map(|day| (day + 1) * DAY).collect::<Vec<_>>());
            diary.recap(&r).unwrap().known
        };
        assert_eq!((told(Mood::Crisp, &[]), told(Mood::Crisp, &[4])), (vec![], vec![]));
        assert_eq!((told(Mood::Crisp, &[4, 9]), told(Mood::Mild, &[4, 9])), (vec![Mood::Crisp], vec![]));
        assert_eq!((told(Mood::Mild, &[4]), told(Mood::Mild, &[])), (vec![Mood::Mild], vec![Mood::Mild]));
        // One that went through while the player slept counts, and one of an older save that is still to come once.
        let mut diary = Diary::default();
        fronts(&mut diary, of(Mood::Crisp), &[1, 4], start..start + DAY + 600, 30);
        fronts(&mut diary, of(Mood::Crisp), &[1, 4], start + DAY + 600..start + 3 * DAY + 600, 1_000);
        fronts(&mut diary, of(Mood::Crisp), &[1, 4], start + 4 * DAY..start + 5 * DAY + 600, 30);
        assert_eq!(diary.seasons[0].fronts, [2 * DAY, 5 * DAY]);
        fronts(&mut diary, of(Mood::Crisp), &[1, 4], start + 2 * DAY + 60..start + 2 * DAY + 120, 30);
        assert_eq!(diary.seasons[0].fronts, [2 * DAY]);
        fronts(&mut diary, of(Mood::Crisp), &[1, 4], start + 2 * DAY + 60..start + 6 * DAY, 30);
        assert_eq!(diary.seasons[0].fronts, [2 * DAY, 5 * DAY]);
        // One whose skies began to clear in a mission: just after it nothing is told for a moment, and then the clear skies.
        let mut diary = Diary::default();
        let before = fronts(&mut diary, of(Mood::Crisp), &[1, 4], start + DAY..start + DAY + 18 * HOUR, 30);
        let mut after = Report { now: start + 2 * DAY - 4 * HOUR, ..before };
        after.spans.retain(|s| s.from >= start + 2 * DAY);
        after.spans.insert(0, crate::app::report::Span { from: after.now + 5, ..after.spans[0].clone() });
        after.spans.insert(0, crate::app::report::Span { from: after.now, play: 0, sky: None, spell: None });
        diary.look(&after);
        assert_eq!(diary.seasons[0].fronts, [2 * DAY]);
    }

    #[test]
    fn the_seasons_that_are_over_for_longer_are_left_out() {
        let start = NOW.div_euclid(DAY) * DAY;
        let cycle = |days: u32| Cycle { start, number: 402, days, first: First::Chapter };
        let mut diary = Diary::default();
        let r = play(&mut diary, cycle(4), start..start + 9 * DAY, 30, |_| Sunny);
        assert_eq!(diary.seasons.iter().map(|s| s.number).collect::<Vec<_>>(), [403, 404]);
        assert_eq!(diary.recap(&r).unwrap().season, Season::Autumn);
        // The date moves on by weeks, as in a mission: the season's day is the same, and what there was stays.
        let on = Cycle { start: start + 30 * DAY, ..cycle(4) };
        let r = play(&mut diary, on, start + 39 * DAY..start + 40 * DAY, 30, |_| Sunny);
        assert_eq!(diary.recap(&r).unwrap().days.iter().flatten().count(), 4);
        // With another length the season there is begins to be known anew, and the one before it stays.
        let longer = Cycle { start: start + 30 * DAY, number: 404, days: 14, first: First::Chapter };
        let r = play(&mut diary, longer, start + 40 * DAY..start + 40 * DAY + 60, 30, |_| Sunny);
        assert!(diary.recap(&r).is_some() && diary.seasons.iter().any(|s| s.number == 404 && s.days == 14));
        // Other seasons have nothing of these.
        let r = play(&mut diary, Cycle { number: 90, ..longer }, start + 41 * DAY..start + 41 * DAY + 60, 30, |_| Sunny);
        assert!(diary.recap(&r).is_none() && diary.seasons.len() == 1);
    }

    #[test]
    fn its_file_may_have_anything_in_it() {
        assert_eq!(Diary::parse("; nothing\nseason = x 14\nwas = 1 2 Sunny dry\nseason = 5 3\nseason = 5"), Diary::default());
        let some = Diary::parse("season = 5 14\nwas = 10 5 Sunny dry\nwas = 0 20 Sunny dry 20 30\nwas = 10 40 Rain rain\nwas = 20 99999 Rain rain\nwas = 30 40 Snow dry\nwas = 50 60 Rain rain 20\nfront = 70\nfront = 60\nfront = x\nfront = 99999\n");
        assert_eq!(some.seasons[0].fronts, [70]);
        let pieces: Vec<_> = some.seasons[0].pieces.iter().map(|p| (p.from, p.to, p.kind, p.heat)).collect();
        assert_eq!(pieces, [(0, 20, Sunny, Some((20.0, 30.0))), (50, 60, Rain, None)]);
        assert_eq!(Diary::parse(&some.to_text()), some);
    }

    #[test]
    fn the_words_are_short_enough() {
        for l in [Language::English, Language::Italian] {
            for season in Season::ALL {
                assert!(l.season_is_over(season).chars().count() <= 21);
            }
            for (days, n) in [(&SUMMER[..], 1), (&SUMMER[..5], 3)] {
                let long: Vec<(Kind, f32)> = days.iter().cycle().take(days.len() * 8).copied().collect();
                for days in [days.to_vec(), long] {
                    let was = recap(Season::Autumn, 3, &days, n).recap.unwrap();
                    assert!((1..=SHORT).contains(&was.short_line(l).chars().count()), "{}", was.short_line(l));
                }
            }
        }
    }
}
