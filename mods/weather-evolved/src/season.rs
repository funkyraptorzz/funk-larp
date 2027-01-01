//! The mod's own seasons: winter, spring, summer and autumn, one after the other, each some in-game days long.
//!
//! A season rules nothing out but the weathers that the game has for another one. It shifts odds
//! ([`Climate`]): how often there is sun, how often it storms, which weathers a spell has more of, how well the
//! days ahead can be told. All of that is on top of the player's settings, and the spells, how long everything
//! lasts, the mixes and the fades stay what they are.
//!
//! * No border is sharp: for some days around a change both seasons count ([`Cycle::climate`]).
//! * No two years are alike: each season has a mood of its own ([`Cycle::mood`]), out of many traits that
//!   combine as they come ([`Traits`]). One summer is mild and hazy, another one rough.
//! * Now and then a season comes some days early or late ([`Traits::late`]). The calendar and the sun don't.
//! * Now and then a season has some days in a row that are unlike the rest ([`Stretch`]): a heat wave in summer,
//!   late summer days in the middle of autumn.
//! * Some spells have cooler air ([`Air`]): then the cooler versions come, for as long as the spell lasts, so
//!   that it doesn't get warmer and cooler with every cloud.
//! * Hurricanes keep to no season, but late summer and the first half of autumn have most of them ([`tropics`]).
//! * Sunrise and sunset move a little each day ([`sun_times`]).
//!
//! It goes by days of the weather clock, not by the game's date, which loads and missions move. Where the
//! cycle is ([`Cycle`]) is all there is to save: the moods and the borders follow from the number of the season.

use std::collections::HashMap;
use std::f64::consts::PI;
use std::sync::LazyLock;

use crate::brain::{GAME_TYPE_NAMES, Kind, Rng, Sort, SpellKind, Weather, joaat, taken_apart};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Season {
    Winter,
    Spring,
    Summer,
    Autumn,
}

impl Season {
    /// In the order they come, a year.
    pub const ALL: [Season; 4] = [Season::Winter, Season::Spring, Season::Summer, Season::Autumn];

    pub const fn name(self) -> &'static str {
        match self {
            Season::Winter => "winter",
            Season::Spring => "spring",
            Season::Summer => "summer",
            Season::Autumn => "autumn",
        }
    }

    /// By the game's name for it (its hash).
    pub fn of_game(hash: u32) -> Option<Season> {
        Season::ALL.into_iter().find(|season| joaat(season.name()) == hash)
    }

    pub fn parse(s: &str) -> Option<Season> {
        let s = s.trim().to_ascii_lowercase();
        Season::ALL.into_iter().find(|season| season.name() == s || s == "fall" && *season == Season::Autumn)
    }
}

/// The season that the cycle begins with.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum First {
    /// That of the chapter the story has reached then.
    Chapter,
    Random,
    Of(Season),
}

impl First {
    pub fn parse(s: &str) -> Option<First> {
        match s.trim().to_ascii_lowercase().as_str() {
            "chapter" => Some(First::Chapter),
            "random" => Some(First::Random),
            s => Season::parse(s).map(First::Of),
        }
    }

    pub const fn name(self) -> &'static str {
        match self {
            First::Chapter => "chapter",
            First::Random => "random",
            First::Of(season) => season.name(),
        }
    }
}

/// How long a season may be, in in-game days.
pub const DAYS: std::ops::RangeInclusive<u32> = 4..=120;

/// Where the seasons are: one begins at `start`, and all others follow from that. The minutes are those of
/// any clock on which each day is as long (`day` below): the weather's, or the game's own.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Cycle {
    /// The midnight it begins at.
    pub start: i64,
    /// Which one it is, counted on through the years, four to each, winter first.
    pub number: i64,
    /// How many days each lasts.
    pub days: u32,
    /// The setting it was begun with.
    pub first: First,
}

/// A time in the cycle.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Spot {
    pub number: i64,
    /// Days since it began, and how many it has.
    pub gone: f64,
    pub days: u32,
}

impl Spot {
    pub fn season(self) -> Season {
        Season::ALL[self.number.rem_euclid(4) as usize]
    }

    /// The same time of the season before.
    pub fn before(self) -> Spot {
        Spot { number: self.number - 1, ..self }
    }

    /// Which day of the season it is, from 1.
    pub fn day(self) -> u32 {
        self.gone as u32 + 1
    }

    /// How far into the year it is: 0 to 1 for the winter, 1 to 2 for the spring and so on.
    pub fn of_year(self) -> f64 {
        self.number.rem_euclid(4) as f64 + self.gone / self.days as f64
    }
}

/// What some days in a row can be, that are unlike the rest of their season.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Unlike {
    /// Very hot, sunny days in summer. Often it is a storm that ends them.
    HeatWave,
    /// Warm, sunny days in the middle of autumn.
    LateSummer,
}

impl Unlike {
    pub const fn name(self) -> &'static str {
        match self {
            Unlike::HeatWave => "a heat wave",
            Unlike::LateSummer => "late summer days",
        }
    }
}

/// Some days in a row of a season that has them. They only shift the odds, too: the weather there is still has its
/// time when they begin, and a storm can come in the middle of them.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Stretch {
    pub what: Unlike,
    /// From when to when, in days since the season began.
    pub from: f64,
    pub to: f64,
    /// How much: about 1.
    much: f64,
}

impl Stretch {
    /// Those of a season, by its number and how many days it has. A long one can have more than one.
    fn of(number: i64, days: u32) -> impl Iterator<Item = Stretch> {
        // The part of the season they can be in, how many summers or autumns of ten have some, and how long the
        // odds take to go back behind them.
        let (what, within, odds, after) = match Season::ALL[number.rem_euclid(4) as usize] {
            // (Rather in a sunny summer than in a grey one, and while it is summer by the weather too.)
            Season::Summer => {
                let [late, next] = [number, number + 1].map(|number| Traits::of(number).late(days) / days as f64);
                (Unlike::HeatWave, (late.max(0.03), (1.0 + next).min(0.97)), 0.55 + 0.4 * Traits::of(number).bright, 1.2)
            }
            Season::Autumn => (Unlike::LateSummer, (0.2, 0.75), 0.4, 0.0),
            _ => (Unlike::HeatWave, (0.0, 0.0), 0.0, 0.0),
        };
        let (start, wide) = (within.0 * days as f64, (within.1 - within.0) * days as f64);
        let parts = (wide / 13.0).round().max(1.0);
        let wide = wide / parts;
        (0..parts as i64).filter_map(move |part| {
            let of = |which: u64| trait_of(number + (part << 32), which);
            let long = (2.3 + 1.7 * of(0xD1)).min(wide * 0.5);
            let from = start + part as f64 * wide + of(0xD2) * (wide - long - after).max(0.0);
            (of(0xD0) < odds).then(|| Stretch { what, from, to: from + long, much: 0.7 + 0.5 * of(0xD3) })
        })
    }

    /// What it does to the odds, `gone` days into the season. They come and go over a day.
    fn climate(&self, gone: f64) -> Climate {
        let step = |x: f64| {
            let x = (x + 0.5).clamp(0.0, 1.0);
            x * x * (3.0 - 2.0 * x)
        };
        let there = self.much * step(gone - self.from) * step(self.to - gone);
        let mut kinds = [0.0; KINDS];
        kinds[Kind::Sunny as usize] = 2.2 * there;
        let mut sorts = [0.0; SORTS];
        match self.what {
            Unlike::HeatWave => {
                kinds[Kind::Haze as usize] = 0.4 * there;
                sorts[Sort::Strong as usize] = 1.2 * there;
                sorts[Sort::Dust as usize] = 0.6 * there;
                // The heat ends in thunder, more often than not.
                let breaks = self.much * step(gone - self.to) * step(self.to + 1.2 - gone);
                Climate {
                    sun: 3.4 * there - 2.0 * breaks,
                    fair: 1.2 * there,
                    storms: 2.2 * breaks - there,
                    long: 0.6 * there,
                    long_kinds: [-there, -there, there],
                    sudden: 1.6 * breaks - 1.4 * there,
                    unrest: -0.3 * there,
                    cool: -there,
                    kinds,
                    sorts,
                    ..Climate::EVEN
                }
            }
            Unlike::LateSummer => Climate {
                sun: 4.0 * there,
                fair: 1.4 * there,
                storms: -0.8 * there,
                long_kinds: [-there, -there, 1.6 * there],
                sudden: -0.8 * there,
                unrest: -0.4 * there,
                cool: -there,
                kinds,
                ..Climate::EVEN
            },
        }
    }
}

impl Cycle {
    /// One that begins at the midnight `start` with `season`, in some year.
    pub fn new(season: Season, year: u64, start: i64, days: u32, first: First) -> Cycle {
        Cycle { start, number: 4 * (year % (1 << 20)) as i64 + season as i64, days, first }
    }

    pub fn at(&self, min: i64, day: i64) -> Spot {
        let long = self.days as i64 * day;
        let since = min - self.start;
        Spot { number: self.number + since.div_euclid(long), gone: since.rem_euclid(long) as f64 / day as f64, days: self.days }
    }

    /// The midnight at which the season there is at `min` began.
    pub fn began(&self, min: i64, day: i64) -> i64 {
        self.start + (self.at(min, day).number - self.number) * self.days as i64 * day
    }

    /// The same with its days beginning at the midnights there are, `midnight` one of them. (They move on the
    /// weather clock while something holds the game's.)
    pub fn aligned(self, midnight: i64, day: i64) -> Cycle {
        Cycle { start: midnight - (midnight - self.start + day / 2).div_euclid(day) * day, ..self }
    }

    /// The same with seasons of so many days: at `midnight` it is as far into the same season as it was.
    pub fn lasting(self, days: u32, midnight: i64, day: i64) -> Cycle {
        if days == self.days {
            return self;
        }
        let now = self.at(midnight, day);
        // (It doesn't begin a second time.)
        let first = (now.gone >= 1.0) as i64;
        let gone = ((now.gone * days as f64 / self.days as f64).round() as i64).clamp(first, days as i64 - 1);
        Cycle { start: midnight - gone * day, number: now.number, days, ..self }
    }

    /// When the sun rises and sets on the day that `min` is on, in minutes of the day. The cycle's days have to
    /// begin at midnight, as by the game's clock.
    pub fn sun_on(&self, min: i64, day: i64) -> (i64, i64) {
        sun_times(self.at(min, day))
    }

    /// The season there is at `min` by the weather, which may be some days ahead of the calendar or behind it, and its
    /// neighbour that counts then too, and how much (0 to 1, half at the border itself).
    fn beside(&self, min: i64, day: i64) -> (i64, i64, f64) {
        let (now, days) = (self.at(min, day), self.days as f64);
        // When each begins by the weather, in days since the calendar's one did.
        let begins = |number: i64| days * (number - now.number) as f64 + Traits::of(number).late(self.days);
        let number = now.number - (now.gone < begins(now.number)) as i64 + (now.gone >= begins(now.number + 1)) as i64;
        let (gone, left) = (now.gone - begins(number), begins(number + 1) - now.gone);
        // Each border has its own width: from a tenth of a season to a quarter, to either side.
        let wide = |number: i64| days * (0.1 + 0.15 * trait_of(number, 0xB0));
        let (other, from, wide) = if gone < left { (number - 1, gone, wide(number)) } else { (number + 1, left, wide(number + 1)) };
        let x = (0.5 - from / wide / 2.0).max(0.0);
        (number, other, x * x * (3.0 - 2.0 * x))
    }

    /// What the odds are like at `min`.
    pub fn climate(&self, min: i64, day: i64) -> Climate {
        let (now, (number, other, share)) = (self.at(min, day), self.beside(min, day));
        let of = |number: i64| Climate::of(Season::ALL[number.rem_euclid(4) as usize]).plus(&Cycle::mood(number));
        let mut c = of(number);
        if share > 0.0 {
            c = c.between(&of(other), share);
        }
        for (k, by) in tropics(now.of_year(), Traits::of(now.number).tropics) {
            c.kinds[k as usize] += by;
        }
        self.stretches(min, day).fold(c, |c, stretch| c.plus(&stretch.climate(now.gone)))
    }

    /// The days in a row that are unlike the rest of the season there is at `min`, if it has any.
    pub fn stretches(&self, min: i64, day: i64) -> impl Iterator<Item = Stretch> {
        let now = self.at(min, day);
        Stretch::of(now.number, now.days)
    }

    /// Those that `min` is in.
    pub fn unlike(&self, min: i64, day: i64) -> Option<Unlike> {
        let gone = self.at(min, day).gone;
        self.stretches(min, day).find(|s| (s.from..s.to).contains(&gone)).map(|s| s.what)
    }

    /// What is special about one season: mostly not much, now and then a lot.
    fn mood(number: i64) -> Climate {
        let of = |which: u64| either_way(number, which);
        let t = Traits::of(number);
        let mut kinds = Kind::ALL.map(|k| t.of_kind(k));
        for k in Kind::ALL.into_iter().filter(|k| k.is_stormy()) {
            kinds[k as usize] += 0.35 * t.rough;
        }
        let (fronts, showers, drizzle) = (t.fronts.0, t.showers.0, t.drizzle.0);
        Climate {
            sun: 0.55 * t.bright - 0.35 * t.rough + 0.25 * fronts,
            fair: 0.4 * of(0x80) - 0.3 * showers,
            // (A winter's fronts are its storm systems.)
            storms: 0.9 * t.rough + t.fronts.by(1.3) - 0.4 * showers - 0.4 * drizzle,
            long: 0.5 * of(0x90),
            long_kinds: [-0.4 * t.bright - 0.4 * showers, -0.3 * t.bright - 0.4 * fronts, 0.4 * t.bright],
            sudden: 0.8 * t.rough + t.lightning.by(0.6) + t.showers.by(0.3) - 0.3 * drizzle,
            clears: fronts,
            unrest: -0.45 * of(0x70) + 0.3 * fronts + 0.2 * showers,
            cool: 0.12 * of(0xA0) + 0.2 * fronts - 0.15 * t.haze.0,
            kinds,
            sorts: Sort::ALL.map(|s| t.of_sort(s)),
        }
    }

    /// What the season at `min` is known for, if it isn't one like most: the one or two things that are the most
    /// special about it, the first one more.
    pub fn known_for(&self, min: i64, day: i64) -> Vec<Mood> {
        const MOST: usize = 2;
        let mut all = Traits::of(self.at(min, day).number).moods();
        all.retain(|(_, much)| *much >= MUCH);
        all.sort_by(|a, b| b.1.total_cmp(&a.1));
        let mut known: Vec<Mood> = Vec::new();
        for (mood, _) in all {
            if known.len() < MOST && known.iter().all(|&other| mood.goes_with(other)) {
                known.push(mood);
            }
        }
        known
    }

    /// How much of the time it rains in the season at `min`, storms aside, and how much it storms, against the
    /// whole of a year: 1 is as much as then.
    pub fn against_the_year(&self, min: i64, day: i64) -> (f64, f64) {
        /// Winter first. These, and what a mood does to them, are from thousands of years of `examples/seasons.rs`.
        const RAIN: [f64; 4] = [0.62, 0.97, 1.0, 1.38];
        const STORMS: [f64; 4] = [0.34, 0.7, 1.56, 1.21];
        let now = self.at(min, day);
        let t = Traits::of(now.number);
        let rain = 0.12 * t.rough - 0.21 * t.bright + 0.14 * t.showers.0 - 0.18 * t.lightning.0;
        let storms = 0.58 * t.rough - 0.22 * t.bright + 0.4 * t.lightning.0 + 0.19 * t.fronts.0 + 0.16 * (t.tropics.0 - t.drizzle.0);
        let season = now.season() as usize;
        (RAIN[season] * rain.exp(), STORMS[season] * storms.exp())
    }

    /// How it is with hurricanes at `min`.
    pub fn hurricanes(&self, min: i64, day: i64) -> Hurricanes {
        let now = self.at(min, day);
        match Traits::of(now.number).tropics.0 {
            _ if hurricane_time(now.of_year()) <= 0.25 => Hurricanes::Rare,
            busy if busy >= MUCH => Hurricanes::Many,
            busy if busy <= -MUCH => Hurricanes::Few,
            _ => Hurricanes::Likelier,
        }
    }

    /// The air of a spell that begins at `min`.
    pub fn air(&self, min: i64, day: i64, bright: bool) -> Air {
        let (now, other, share) = self.beside(min, day);
        let season = |number: i64| Season::ALL[number.rem_euclid(4) as usize];
        let climate = self.climate(min, day);
        // (After a cold front, and wherever winter has open skies, the air is cool.)
        let cool = climate.cool + if bright { climate.clears * 0.2 } else { 0.0 };
        let (mine, near) = (season(now), season(other));
        let season = if trait_of(min, 0xA1) < share { near } else { mine };
        Air { season: Some(season), near: (share > 0.0).then_some(if season == mine { near } else { mine }), cool: trait_of(min, 0xC0) < cool }
    }
}

/// A number from 0 to 1 that goes with another one, as long as that stays: it needn't be saved.
fn trait_of(number: i64, which: u64) -> f64 {
    Rng::new((number as u64).rotate_left(24) ^ which.wrapping_mul(0x9E37_79B9)).below(10_000) as f64 / 10_000.0
}

/// One from -1 to 1, mostly near 0. (It takes the next `which` too.)
fn either_way(number: i64, which: u64) -> f64 {
    trait_of(number, which) + trait_of(number, which + 1) - 1.0
}

/// So much of a trait is what a season is known for.
const MUCH: f64 = 0.5;

/// A trait of one season that is about how common some weathers are: how much there is of it (-1 to 1, mostly near 0),
/// and how much there can be in a season of that name.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Trait(f64, f64);

impl Trait {
    /// Winter first: how well it goes with each season.
    fn of(number: i64, which: u64, goes: [f64; 4]) -> Trait {
        let most = goes[number.rem_euclid(4) as usize];
        Trait(either_way(number, which) * most, most)
    }

    /// The same for something that all seasons of a year have together.
    fn of_year(number: i64, which: u64, goes: [f64; 4]) -> Trait {
        let most = goes[number.rem_euclid(4) as usize];
        Trait(either_way(number.div_euclid(4) * 4, which) * most, most)
    }

    /// What it adds to the odds of something, `by` at the most. It is a logarithm, so a bit is taken off: over many
    /// years that something is as common as without the trait.
    fn by(self, by: f64) -> f64 {
        by * self.0 - evened(by * self.1)
    }
}

/// The logarithm of the mean of `exp(by * x)` over all x of [`either_way`].
fn evened(by: f64) -> f64 {
    if by.abs() < 0.01 { 0.0 } else { (2.0 * (by.cosh() - 1.0) / (by * by)).ln() }
}

/// What is special about one season. Each goes from -1 to 1 and is mostly near 0, and none knows of the others, so
/// they combine as they come. What each does to the odds: [`Cycle::mood`], [`Traits::of_kind`].
#[derive(Clone, Copy, Debug)]
struct Traits {
    /// Storms, and sun.
    rough: f64,
    bright: f64,
    fog: Trait,
    /// Short showers with sun in between.
    showers: Trait,
    haze: Trait,
    /// How busy the hurricanes' time is, from summer to autumn.
    tropics: Trait,
    /// Thunder and lightning rather than heavy rain.
    lightning: Trait,
    /// How many cold fronts go through, with clear, cool days behind them.
    fronts: Trait,
    /// Big, broken clouds and mixed skies.
    drama: Trait,
    /// How late it comes, by the weather.
    late: f64,
    /// Soft, light rain rather than downpours.
    drizzle: Trait,
}

impl Traits {
    fn of(number: i64) -> Traits {
        Traits {
            rough: either_way(number, 0x50),
            bright: either_way(number, 0x60),
            fog: Trait::of(number, 0xE0, [0.9, 0.5, 0.2, 1.0]),
            showers: Trait::of(number, 0xE2, [0.3, 1.0, 0.6, 0.4]),
            haze: Trait::of(number, 0xE4, [0.1, 0.4, 1.0, 0.3]),
            tropics: Trait::of_year(number, 0xE6, [0.0, 0.0, 1.0, 1.0]),
            lightning: Trait::of(number, 0xE8, [0.2, 0.6, 1.0, 0.6]),
            fronts: Trait::of(number, 0xEA, [1.0, 0.4, 0.0, 0.4]),
            drama: Trait::of(number, 0xEC, [0.8; 4]),
            late: either_way(number, 0xEE),
            drizzle: Trait::of(number, 0xF0, [0.8, 0.5, 0.2, 1.0]),
        }
    }

    /// How many days late the season comes by the weather (less than 0: early), with so many days to each.
    fn late(&self, days: u32) -> f64 {
        const MOST: f64 = 9.0;
        self.late * (0.3 * days as f64).min(MOST)
    }

    /// What they do to how common a weather is.
    fn of_kind(&self, k: Kind) -> f64 {
        let (fog, showers, haze, lightning, drama, drizzle) = (self.fog, self.showers, self.haze, self.lightning, self.drama, self.drizzle);
        match k {
            Kind::Sunny => haze.by(0.2) + showers.by(0.3),
            Kind::Clear => drama.by(-0.4) + showers.by(0.3),
            Kind::HighPressure => drama.by(-0.5) + self.fronts.by(-0.4),
            Kind::ScatteredClouds => drama.by(1.1),
            Kind::Clouds => 0.0,
            Kind::MixedSky => drama.by(1.9),
            Kind::LightOvercast => drama.by(-0.9) + drizzle.by(0.4),
            Kind::Overcast => drama.by(-0.9) + showers.by(-0.6),
            Kind::MixedHeavy => drama.by(1.9),
            Kind::DarkOvercast => showers.by(-0.5),
            Kind::Misty => fog.by(1.6) + self.fronts.by(-0.4),
            Kind::Fog => fog.by(2.0),
            Kind::Haze => haze.by(1.8),
            Kind::Drizzle => drizzle.by(1.4) + showers.by(-0.4),
            Kind::ShowerClear | Kind::ShowerMixed => showers.by(1.6),
            Kind::Shower => showers.by(1.2),
            Kind::Rain => showers.by(-0.8) + drizzle.by(-0.6) + lightning.by(-0.4),
            Kind::HeavyRain => showers.by(-0.5) + drizzle.by(-1.2) + lightning.by(-1.2),
            Kind::Thunder => lightning.by(0.9),
            Kind::ThunderLightning => lightning.by(1.3),
            Kind::Thunderstorm => drizzle.by(-0.5),
            Kind::TropicalStorm | Kind::Hurricane => 0.0,
        }
    }

    /// What they do to how common a version of a weather is, against the others of that weather.
    fn of_sort(&self, s: Sort) -> f64 {
        match s {
            Sort::Patchy => self.fog.by(-0.4),
            Sort::Dense => self.fog.by(1.0),
            Sort::Sea => self.fog.by(0.4),
            Sort::Strong => self.haze.by(1.0),
            Sort::Building => self.drama.by(0.6) + self.lightning.by(0.5),
            Sort::BigClouds => self.drama.by(0.9),
            Sort::Heavy => self.showers.by(0.5) + self.drizzle.by(-1.0),
            Sort::CoolNights => self.fronts.by(0.6),
            Sort::Dust => self.haze.by(0.8) + self.showers.by(-0.6) + self.drizzle.by(-0.6),
            // (By the air: see `Air`.)
            Sort::Cool | Sort::Thin | Sort::Thick => 0.0,
        }
    }

    /// The moods of the season, and how much it is of each.
    fn moods(&self) -> Vec<(Mood, f64)> {
        vec![
            (Mood::Stormy, self.rough),
            (Mood::Calm, -self.rough),
            (Mood::Sunny, self.bright),
            (Mood::Grey, -self.bright),
            (Mood::Foggy, self.fog.0),
            (Mood::Showery, self.showers.0),
            (Mood::Hazy, self.haze.0),
            (Mood::Tropical, self.tropics.0),
            (Mood::Electric, self.lightning.0),
            (Mood::Crisp, self.fronts.0),
            (Mood::Mild, -self.fronts.0),
            (Mood::Dramatic, self.drama.0),
            (Mood::Early, -self.late),
            (Mood::Late, self.late),
            (Mood::Drizzly, self.drizzle.0),
        ]
    }
}

/// What a season can be known for, against others of the same name.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mood {
    Stormy,
    Calm,
    Sunny,
    Grey,
    Foggy,
    Showery,
    Hazy,
    /// Many hurricanes.
    Tropical,
    Electric,
    /// Many cold fronts, and few.
    Crisp,
    Mild,
    Dramatic,
    Early,
    Late,
    Drizzly,
}

impl Mood {
    pub const ALL: [Mood; 15] = [
        Mood::Stormy, Mood::Calm, Mood::Sunny, Mood::Grey, Mood::Foggy, Mood::Showery, Mood::Hazy, Mood::Tropical,
        Mood::Electric, Mood::Crisp, Mood::Mild, Mood::Dramatic, Mood::Early, Mood::Late, Mood::Drizzly,
    ];

    /// Whether the two can be told of one season without sounding like opposites.
    fn goes_with(self, other: Mood) -> bool {
        let clash = |a: Mood, b: Mood| match a {
            Mood::Calm => matches!(b, Mood::Electric | Mood::Tropical | Mood::Crisp),
            Mood::Sunny => b == Mood::Drizzly,
            _ => false,
        };
        !clash(self, other) && !clash(other, self)
    }

    /// The weathers it has more of.
    pub const fn weathers(self) -> &'static [Kind] {
        match self {
            Mood::Foggy => &[Kind::Misty, Kind::Fog],
            Mood::Showery => &[Kind::ShowerClear, Kind::ShowerMixed, Kind::Shower],
            Mood::Hazy => &[Kind::Haze],
            Mood::Tropical => &[Kind::TropicalStorm, Kind::Hurricane],
            Mood::Electric => &[Kind::Thunder, Kind::ThunderLightning],
            Mood::Dramatic => &[Kind::ScatteredClouds, Kind::MixedSky, Kind::MixedHeavy],
            Mood::Drizzly => &[Kind::Drizzle],
            _ => &[],
        }
    }
}

/// How likely hurricanes are, against the whole of a year. Many and few: in their time, by how busy it is this year.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Hurricanes {
    Rare,
    Few,
    Likelier,
    Many,
}

const KINDS: usize = Kind::ALL.len();
const SORTS: usize = Sort::ALL.len();

/// What the time of the year does to the odds. Each number is a logarithm that is added to that of the odds, so
/// 0 leaves them as they are and seasons, moods and borders add up.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Climate {
    /// Bright spells against unsettled ones, and fair ones against light ones.
    pub sun: f64,
    pub fair: f64,
    /// Storm systems against changeable spells.
    pub storms: f64,
    /// Long spells, and which: rainy, grey, sunny.
    pub long: f64,
    pub long_kinds: [f64; 3],
    /// Storms straight out of the sun.
    pub sudden: f64,
    /// Settled sunny days after a storm system: a cold front that went through.
    pub clears: f64,
    /// How unsettled the forecast gets.
    pub unrest: f64,
    /// The part of the spells that have cooler air. (No logarithm.)
    pub cool: f64,
    /// Each weather, in the order of [`Kind::ALL`].
    pub kinds: [f64; KINDS],
    /// The versions of the weathers, against the others of the same one, in the order of [`Sort::ALL`].
    pub sorts: [f64; SORTS],
}

/// The seasons, winter first.
static CLIMATES: LazyLock<[Climate; 4]> = LazyLock::new(|| Season::ALL.map(Climate::made_of));

impl Climate {
    /// No season at all.
    pub const EVEN: Climate = Climate {
        sun: 0.0,
        fair: 0.0,
        storms: 0.0,
        long: 0.0,
        long_kinds: [0.0; 3],
        sudden: 0.0,
        clears: 0.0,
        unrest: 0.0,
        cool: 0.0,
        kinds: [0.0; KINDS],
        sorts: [0.0; SORTS],
    };

    fn of(season: Season) -> Climate {
        CLIMATES[season as usize]
    }

    fn made_of(season: Season) -> Climate {
        let kinds = Kind::ALL.map(|k| (percent(k)[season as usize] / 100.0).ln());
        let sorts = Sort::ALL.map(|s| (percent_of_sort(s)[season as usize] / 100.0).ln());
        match season {
            // Mostly fair and easy to tell. What rain there is comes in bands, with clear cool days behind.
            Season::Winter => Climate {
                sun: 0.9,
                fair: 0.35,
                storms: -0.25,
                long: 0.6,
                long_kinds: [-1.2, 0.7, 0.1],
                sudden: -1.0,
                clears: 2.2,
                unrest: -0.55,
                cool: 0.55,
                kinds,
                sorts,
            },
            // Mild and changeable: showers, and sun in between.
            Season::Spring => Climate {
                sun: 0.2,
                fair: -0.25,
                storms: -0.4,
                long: -0.1,
                long_kinds: [-0.2, 0.0, 0.0],
                sudden: 0.0,
                clears: 0.3,
                unrest: 0.15,
                cool: 0.45,
                kinds,
                sorts,
            },
            // Hot and sunny, with a storm every couple of days, many of them out of the sun.
            Season::Summer => Climate {
                sun: 0.0,
                fair: 0.1,
                storms: 0.65,
                long: 0.0,
                long_kinds: [-0.9, -1.3, 0.4],
                sudden: 0.9,
                clears: 0.0,
                unrest: 0.0,
                cool: 0.15,
                kinds,
                sorts,
            },
            // Grey, wet and hard to tell, with some sun in between.
            Season::Autumn => Climate {
                sun: -0.85,
                fair: -0.4,
                storms: 0.15,
                long: 0.5,
                long_kinds: [0.6, 0.3, -0.9],
                sudden: -0.1,
                clears: 0.2,
                unrest: 0.75,
                cool: 0.3,
                kinds,
                sorts,
            },
        }
    }

    fn with(&self, other: &Climate, by: impl Fn(f64, f64) -> f64) -> Climate {
        Climate {
            sun: by(self.sun, other.sun),
            fair: by(self.fair, other.fair),
            storms: by(self.storms, other.storms),
            long: by(self.long, other.long),
            long_kinds: std::array::from_fn(|i| by(self.long_kinds[i], other.long_kinds[i])),
            sudden: by(self.sudden, other.sudden),
            clears: by(self.clears, other.clears),
            unrest: by(self.unrest, other.unrest),
            cool: by(self.cool, other.cool),
            kinds: std::array::from_fn(|i| by(self.kinds[i], other.kinds[i])),
            sorts: std::array::from_fn(|i| by(self.sorts[i], other.sorts[i])),
        }
    }

    fn plus(&self, other: &Climate) -> Climate {
        self.with(other, |a, b| a + b)
    }

    fn between(&self, other: &Climate, share: f64) -> Climate {
        self.with(other, |a, b| a + (b - a) * share)
    }

    /// The same with tropical storms and hurricanes about as often as with the default settings. `storms`: how many
    /// weathers of storm systems the player's settings have, against those.
    pub fn with_tropics(mut self, storms: f64) -> Climate {
        for k in [Kind::TropicalStorm, Kind::Hurricane] {
            self.kinds[k as usize] -= storms.clamp(0.3, 2.0).ln();
        }
        self
    }

    /// How common each weather is in the spells, and each sort of its versions.
    pub fn lean(&self) -> Lean {
        let percent = |by: f64| (by.exp() * 100.0).round().clamp(1.0, Lean::MOST) as u16;
        Lean { kinds: self.kinds.map(percent), sorts: self.sorts.map(percent) }
    }
}

/// The odds `p` (0 to 1) with a logarithm added. What is ruled out, or certain, stays so.
pub fn shifted(p: f64, by: f64) -> f64 {
    if by == 0.0 || p <= 0.0 || p >= 1.0 { p } else { 1.0 / (1.0 + (1.0 - p) / p * (-by).exp()) }
}

/// How common a weather is in its spells in winter, spring, summer and autumn, in percent of what the spells have.
const fn percent(k: Kind) -> [f64; 4] {
    match k {
        Kind::Sunny => [100.0, 100.0, 115.0, 90.0],
        Kind::Clear => [115.0, 100.0, 95.0, 95.0],
        Kind::HighPressure => [170.0, 90.0, 70.0, 90.0],
        Kind::ScatteredClouds => [80.0, 120.0, 120.0, 90.0],
        Kind::Clouds => [100.0, 110.0, 90.0, 100.0],
        Kind::MixedSky => [90.0, 120.0, 100.0, 110.0],
        Kind::LightOvercast => [110.0, 100.0, 70.0, 105.0],
        Kind::Overcast => [130.0, 90.0, 60.0, 115.0],
        Kind::MixedHeavy => [90.0, 100.0, 100.0, 110.0],
        Kind::DarkOvercast => [110.0, 80.0, 80.0, 115.0],
        Kind::Misty => [155.0, 100.0, 35.0, 150.0],
        Kind::Fog => [165.0, 80.0, 25.0, 165.0],
        Kind::Haze => [20.0, 60.0, 250.0, 50.0],
        Kind::Drizzle => [120.0, 120.0, 50.0, 130.0],
        // (In winter spring's come: see `Air`.)
        Kind::ShowerClear => [40.0, 150.0, 140.0, 80.0],
        Kind::ShowerMixed => [40.0, 140.0, 120.0, 90.0],
        Kind::Shower => [70.0, 140.0, 120.0, 90.0],
        Kind::Rain => [130.0, 90.0, 70.0, 130.0],
        Kind::HeavyRain => [80.0, 80.0, 130.0, 120.0],
        Kind::Thunder => [50.0, 90.0, 130.0, 80.0],
        Kind::ThunderLightning => [35.0, 80.0, 150.0, 70.0],
        Kind::Thunderstorm => [40.0, 80.0, 150.0, 80.0],
        // By the time of the year: see `tropics`.
        Kind::TropicalStorm | Kind::Hurricane => [100.0; 4],
    }
}

/// The same for the versions of the weathers, against the others of that weather in the same season. (Those with a
/// season in their name come in no other: see [`Air`].)
const fn percent_of_sort(s: Sort) -> [f64; 4] {
    match s {
        Sort::Cool | Sort::CoolNights | Sort::Thin | Sort::Thick | Sort::Patchy => [100.0; 4],
        Sort::Dense => [130.0, 80.0, 60.0, 120.0],
        // Mild air over a sea that is still cold.
        Sort::Sea => [130.0, 110.0, 60.0, 80.0],
        Sort::Strong => [20.0, 50.0, 160.0, 60.0],
        Sort::Building => [60.0, 100.0, 140.0, 90.0],
        Sort::Heavy => [60.0, 80.0, 140.0, 120.0],
        Sort::BigClouds => [70.0, 90.0, 110.0, 120.0],
        // Out of dry, hot air. (Haze is most of a summer's thing already.)
        Sort::Dust => [22.0, 143.0, 143.0, 86.0],
    }
}

/// How much of the hurricanes' time it is (0 to 1), by how far into the year it is ([`Spot::of_year`]): most from late
/// summer to the middle of autumn.
fn hurricane_time(of_year: f64) -> f64 {
    const MIDDLE: f64 = 3.05;
    const WIDE: f64 = 0.8;
    let off = (of_year - MIDDLE).abs();
    if off < WIDE { 0.5 + 0.5 * (PI * off / WIDE).cos() } else { 0.0 }
}

/// How likely tropical storms and hurricanes are then: rare in the rest of the year, but always possible. In their time
/// one year is busier than another. Over many years there is a tropical storm about every 45 hours of play and a
/// hurricane about every 85 (`examples/seasons.rs` tells how many there are).
fn tropics(of_year: f64, busy: Trait) -> [(Kind, f64); 2] {
    let much = |by: f64| hurricane_time(of_year) * busy.by(by).exp();
    [(Kind::TropicalStorm, 0.68 + 1.4 * much(1.0)), (Kind::Hurricane, 0.9 + 12.5 * much(1.8))].map(|(k, times)| (k, times.ln()))
}

/// How common each weather is, in percent of what the spells have, in the order of [`Kind::ALL`], and each sort of its
/// versions, in percent of [`Sort::percent`], in that of [`Sort::ALL`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Lean {
    kinds: [u16; KINDS],
    sorts: [u16; SORTS],
}

impl Lean {
    pub const EVEN: Lean = Lean { kinds: [100; KINDS], sorts: [100; SORTS] };
    /// Well above what hurricanes, which are rare in the spells, get in the middle of their time in a busy year.
    const MOST: f64 = 60_000.0;

    pub const fn of(&self, k: Kind) -> u64 {
        self.kinds[k as usize] as u64
    }

    pub const fn of_sort(&self, s: Sort) -> u64 {
        self.sorts[s as usize] as u64
    }
}

/// What the air of a spell is like: which versions of the weathers come in it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Air {
    /// The season whose own versions come. `None`: the seasons are off, and any may come.
    pub season: Option<Season>,
    /// Another one that counts as well, around the border between the two: what is there of it may stay on.
    pub near: Option<Season>,
    pub cool: bool,
}

/// The season that a type of the game's is for, if it is for one, and whether it is a cool one.
static TYPES: LazyLock<HashMap<u32, (Option<Season>, bool)>> = LazyLock::new(|| {
    let of = |name: &&str| {
        let (_, sort, season) = taken_apart(name);
        (joaat(name), (season.and_then(Season::parse), matches!(sort, Some(Sort::Cool | Sort::CoolNights))))
    };
    GAME_TYPE_NAMES.iter().map(of).collect()
});

/// Whether a weather that the game has for the season `of` comes in `season`: in its own only. But there are no
/// showers under an open sky for the winter, so spring's come in it now and then, the plain ones.
fn comes_in(w: Weather, of: Season, season: Season) -> bool {
    of == season || (of, season) == (Season::Spring, Season::Winter) && w.kind.is_sun_shower() && w.sort().is_none()
}

impl Air {
    pub const ANY: Air = Air { season: None, near: None, cool: false };

    /// Whether a weather can be there: one of the season, or one that is for none.
    pub fn has(self, w: Weather) -> bool {
        let of = TYPES.get(&w.hash).and_then(|t| t.0);
        let there = |season: Option<Season>| of.zip(season).is_some_and(|(of, season)| comes_in(w, of, season));
        self.season.is_none() || of.is_none() || there(self.season) || there(self.near)
    }

    /// How likely a version of a weather comes in this air, against the others of its kind. The general ones are as warm
    /// as winter's and spring's own, and a good deal cooler than those of summer and autumn. (What else counts:
    /// [`Sort`].)
    pub fn weight(self, w: Weather) -> u64 {
        let (Some(season), Some(&(of, cool))) = (self.season, TYPES.get(&w.hash)) else { return 1 };
        if of.is_some_and(|of| !comes_in(w, of, season)) {
            return 0;
        }
        let hot = matches!(season, Season::Summer | Season::Autumn);
        match (hot, self.cool, of.is_some(), cool) {
            // (The general haze is the hottest there is.)
            (_, false, false, false) if w.kind == Kind::Haze && season == Season::Summer => 60,
            (_, _, false, false) if w.kind == Kind::Haze => 8,
            // Clouds that build in summer and autumn are as cool as the general ones, but then they are the season's own.
            (true, fresh, true, false) if w.sort() == Some(Sort::Building) => if fresh { 100 } else { 50 },
            // Summer's cool scattered clouds are hardly cooler than the others, and the game has them a lot.
            (true, false, true, true) if w.kind == Kind::ScatteredClouds && season == Season::Summer => 40,
            // Cool nights are the coldest there is.
            (false, false, true, true) => 60,
            (true, false, true, false) => 100,
            (true, false, true, true) => 6,
            (true, false, false, false) => 8,
            (true, false, false, true) => 2,
            (true, true, true, false) => 8,
            (true, true, true, true) => 100,
            (true, true, false, _) => 70,
            (false, false, true, false) => 100,
            (false, false, false, false) => 60,
            (false, false, false, true) => 15,
            (false, true, true, true) => 120,
            (false, true, true, false) => 60,
            (false, true, false, false) => 40,
            (false, true, false, true) => 100,
        }
    }
}

/// Whether a spell with another one behind it is a cold front: a winter's band of rain or thunder, and then clear
/// skies. (The air of those is cool: see [`Cycle::air`].)
pub fn is_cold_front(season: Season, spell: SpellKind, behind: SpellKind) -> bool {
    season == Season::Winter && spell == SpellKind::StormSystem && matches!(behind, SpellKind::Fair | SpellKind::LongSunny)
}

/// Sunrise and sunset on that day, in minutes after midnight. (One pair for the whole of it.)
pub fn sun_times(on: Spot) -> (i64, i64) {
    let (rise, set) = sun_at(Spot { gone: on.gone.floor() + 0.5, ..on }.of_year());
    (rise.round() as i64, set.round() as i64)
}

/// The same by how far into the year it is ([`Spot::of_year`]): the shortest day is in the middle of the winter,
/// the longest in the middle of the summer. About as they are in Florida, and as the game's sky can have them
/// ([`crate::sun::Day::of`]).
pub fn sun_at(of_year: f64) -> (f64, f64) {
    /// On the shortest day and on the longest.
    const RISES: (f64, f64) = (7.0 * 60.0 + 10.0, 6.0 * 60.0 + 40.0);
    const SETS: (f64, f64) = (17.0 * 60.0 + 45.0, 20.0 * 60.0 + 10.0);
    let winter = 0.5 + 0.5 * (2.0 * PI * (of_year - 0.5) / 4.0).cos();
    let between = |(short, long): (f64, f64)| long + (short - long) * winter;
    (between(RISES), between(SETS))
}

#[cfg(test)]
mod tests {
    use super::*;

    const DAY: i64 = 1_440;
    const YEARS: u64 = 400;

    fn cycle(season: Season, year: u64) -> Cycle {
        Cycle::new(season, year, 0, 14, First::Of(season))
    }

    /// One number out of many: a tenth of them are lower, half, and a tenth higher.
    fn spread(mut of: Vec<f64>) -> [f64; 3] {
        of.sort_by(f64::total_cmp);
        [10, 50, 90].map(|p| of[of.len() * p / 100])
    }

    #[test]
    fn they_are_known_by_name() {
        for season in Season::ALL {
            assert_eq!((Season::parse(season.name()), First::parse(season.name())), (Some(season), Some(First::Of(season))));
            assert_eq!(Season::of_game(joaat(season.name())), Some(season));
        }
        assert_eq!((Season::parse(" Fall "), First::parse("Chapter"), First::parse("RANDOM")), (Some(Season::Autumn), Some(First::Chapter), Some(First::Random)));
        assert_eq!((Season::parse("dry"), First::parse(""), Season::of_game(7)), (None, None, None));
    }

    #[test]
    fn one_follows_the_other() {
        let c = cycle(Season::Autumn, 3);
        let at = |day: i64| (c.at(day * DAY + 700, DAY).season(), c.at(day * DAY + 700, DAY).day());
        use Season::*;
        assert_eq!([0, 13, 14, 28, 42, 56].map(at), [(Autumn, 1), (Autumn, 14), (Winter, 1), (Spring, 1), (Summer, 1), (Autumn, 1)]);
        // Also before it began, as after a clock set back.
        assert_eq!(at(-1), (Summer, 14));
        assert_eq!([0, 13, 14, -1].map(|day| c.began(day * DAY + 700, DAY) / DAY), [0, 0, 14, -14]);
    }

    #[test]
    fn a_new_length_keeps_the_place_in_the_season() {
        let c = cycle(Season::Spring, 1);
        for day in 0..200 {
            for days in [4, 7, 30, 120] {
                let midnight = day * DAY;
                let (was, now) = (c.at(midnight, DAY), c.lasting(days, midnight, DAY).at(midnight, DAY));
                assert_eq!((was.number, now.days), (now.number, days));
                assert!((was.gone / 14.0 - now.gone / days as f64).abs() <= 1.0 / days as f64, "{day} {days}");
                // The day it begins on comes once.
                assert!(now.day() > 1 || was.day() == 1);
                assert_eq!(now.gone.fract(), 0.0);
            }
        }
        assert_eq!(c.lasting(14, 5 * DAY, DAY), c);
        // Midnights that are some minutes later now.
        let on = c.aligned(20 * DAY + 90, DAY);
        assert_eq!((on.start, on.at(20 * DAY + 90, DAY).day(), on.aligned(20 * DAY, DAY)), (90, 7, c));
    }

    #[test]
    fn no_border_is_sharp() {
        for year in 0..40 {
            let c = cycle(Season::Winter, year);
            let mut most: f64 = 0.0;
            // (Days unlike the rest come and go faster: see below.)
            let near = |hour: i64| c.stretches(hour * 60, DAY).any(|s| (s.from - 0.6..s.to + 2.0).contains(&c.at(hour * 60, DAY).gone));
            for hour in (0..56 * 24).filter(|&hour| !near(hour) && !near(hour + 1)) {
                let [now, next] = [hour, hour + 1].map(|h| c.climate(h * 60, DAY));
                for by in [next.sun - now.sun, next.storms - now.storms, next.sudden - now.sudden, next.unrest - now.unrest, next.cool - now.cool] {
                    most = most.max(by.abs());
                }
                assert!(next.kinds.iter().zip(now.kinds).all(|(a, b)| (a - b).abs() < 0.12), "{hour}");
            }
            // (From one season to the next it can be 2.)
            assert!(most < 0.12, "{most}");
        }
    }

    #[test]
    fn no_two_years_are_alike() {
        for season in Season::ALL {
            // In the middle of the season.
            let of = |f: fn(&Climate) -> f64| spread((0..YEARS).map(|year| f(&cycle(season, year).climate(7 * DAY, DAY))).collect());
            let usual = Climate::of(season);
            for ([low, middle, high], usual) in [(of(|c| c.storms), usual.storms), (of(|c| c.sun), usual.sun), (of(|c| c.sudden), usual.sudden)] {
                // (Some are in days unlike the rest then, or near a border that came early or late.)
                assert!((middle - usual).abs() < 0.3 && high - middle > 0.25 && middle - low > 0.25, "{season:?}: {low} {middle} {high}, {usual}");
            }
        }
        // Some summers are milder than a rough winter, for all that summers have more storms.
        let storms = |season, year| cycle(season, year).climate(7 * DAY, DAY).storms;
        assert!((0..YEARS).any(|a| (0..YEARS).any(|b| storms(Season::Summer, a) < storms(Season::Winter, b))));
        assert_eq!(cycle(Season::Summer, 9).climate(500, DAY), cycle(Season::Summer, 9).climate(500, DAY));
    }

    #[test]
    fn most_seasons_are_known_for_something() {
        for season in Season::ALL {
            let known: Vec<(Vec<Mood>, Climate)> = (0..YEARS).map(|year| cycle(season, year)).map(|c| (c.known_for(0, DAY), c.climate(7 * DAY, DAY))).collect();
            let of = |many: usize| known.iter().filter(|k| k.0.len() == many).count() as f64 / YEARS as f64;
            assert!((0.18..0.42).contains(&of(0)) && (0.3..0.55).contains(&of(1)) && (0.15..0.45).contains(&of(2)), "{season:?}: {} {} {}", of(0), of(1), of(2));
            // What it is called goes with what it does.
            let mean = |mood: Mood, f: &dyn Fn(&Climate) -> f64| {
                let of: Vec<f64> = known.iter().filter(|k| k.0.contains(&mood)).map(|k| f(&k.1)).collect();
                assert!(of.len() > 20, "{mood:?} in {season:?}");
                of.iter().sum::<f64>() / of.len() as f64
            };
            assert!(mean(Mood::Stormy, &|c| c.storms) > mean(Mood::Calm, &|c| c.storms) + 0.8);
            assert!(mean(Mood::Sunny, &|c| c.sun) > mean(Mood::Grey, &|c| c.sun) + 0.4);
            assert!(mean(Mood::Early, &|_| 1.0) == mean(Mood::Late, &|_| 1.0));
            if season == Season::Winter {
                assert!(mean(Mood::Crisp, &|c| c.clears + c.storms) > mean(Mood::Mild, &|c| c.clears + c.storms) + 1.5);
            }
            // The weathers it is named after are a good deal more common than in most years.
            let home: &[Mood] = match season {
                Season::Winter => &[Mood::Foggy, Mood::Drizzly, Mood::Dramatic],
                Season::Spring => &[Mood::Showery, Mood::Dramatic],
                Season::Summer => &[Mood::Hazy, Mood::Electric, Mood::Dramatic],
                Season::Autumn => &[Mood::Foggy, Mood::Drizzly, Mood::Dramatic],
            };
            for &mood in home {
                for &k in mood.weathers() {
                    let usual = known.iter().map(|k| &k.1).map(|c| c.kinds[k as usize]).sum::<f64>() / YEARS as f64;
                    assert!(mean(mood, &|c| c.kinds[k as usize]) > usual + 0.35, "{mood:?} {k:?} in {season:?}");
                }
            }
        }
        // All the season long.
        let c = cycle(Season::Winter, 7);
        assert!((0..14).all(|day| c.known_for(day * DAY + 700, DAY) == c.known_for(0, DAY)));
    }

    #[test]
    fn moods_combine_and_the_strongest_two_are_told() {
        let mut pairs = std::collections::HashSet::new();
        for number in 0..8_000 {
            let known = Cycle { start: 0, number, days: 14, first: First::Chapter }.known_for(0, DAY);
            let much = |mood: Mood| Traits::of(number).moods().into_iter().find(|m| m.0 == mood).unwrap().1;
            assert!(known.len() <= 2 && known.iter().all(|&m| much(m) >= MUCH));
            if let [first, second] = known[..] {
                assert!(much(first) >= much(second) && first.goes_with(second) && second.goes_with(first));
                pairs.insert(format!("{first:?} {second:?}"));
            }
            // The strongest is always told.
            let most = Traits::of(number).moods().into_iter().map(|m| m.1).fold(0.0, f64::max);
            assert_eq!(known.first().map(|&m| much(m)), Some(most).filter(|&most| most >= MUCH));
        }
        assert!(pairs.len() > 80 && pairs.contains("Foggy Grey") && pairs.contains("Grey Foggy"), "{}", pairs.len());
        assert!(!pairs.contains("Calm Electric") && !pairs.contains("Drizzly Sunny") && !pairs.contains("Early Late"));
        // Each of them comes in some season.
        assert!(Mood::ALL.iter().all(|m| pairs.iter().any(|p| p.contains(&format!("{m:?}")))));
    }

    #[test]
    fn over_the_years_the_moods_even_out() {
        for season in Season::ALL {
            let mean = |of: &dyn Fn(Traits) -> f64| (0..20 * YEARS as i64).map(|year| of(Traits::of(4 * year + season as i64)).exp()).sum::<f64>() / (20 * YEARS) as f64;
            for k in Kind::ALL {
                let mean = mean(&|t| t.of_kind(k));
                assert!((mean - 1.0).abs() < 0.04, "{k:?} in {season:?}: {mean}");
            }
            for s in Sort::ALL {
                let mean = mean(&|t| t.of_sort(s));
                assert!((mean - 1.0).abs() < 0.04, "{s:?} in {season:?}: {mean}");
            }
        }
        for of_year in [2.6, 3.0, 3.4] {
            let odds = |busy: f64, i: usize| tropics(of_year, Trait(busy, 1.0))[i].1.exp();
            // (The way an axis goes: the middle is the likeliest.)
            let mean = |i: usize| (-100..=100).map(|x| x as f64 / 100.0).map(|x| odds(x, i) * (1.0 - x.abs())).sum::<f64>() / 100.0;
            let of = |by: [f64; 2]| by[0] + by[1] * hurricane_time(of_year);
            assert!((mean(0) / of([0.68, 1.4]) - 1.0).abs() < 0.01 && (mean(1) / of([0.9, 12.5]) - 1.0).abs() < 0.01);
            assert!(odds(0.7, 1) > odds(-0.7, 1) * 4.0);
        }
    }

    #[test]
    fn a_mood_has_the_versions_that_suit_it() {
        // How often a sort comes in seasons known for something, against the rest of them.
        let more = |season: Season, mood: Mood, s: Sort| {
            let all: Vec<Cycle> = (0..YEARS * 4).map(|year| cycle(season, year)).collect();
            let (known, others): (Vec<&Cycle>, Vec<&Cycle>) = all.iter().partition(|c| c.known_for(7 * DAY, DAY).contains(&mood));
            let mean = |of: &[&Cycle]| of.iter().map(|c| c.climate(7 * DAY, DAY).lean().of_sort(s)).sum::<u64>() as f64 / of.len() as f64;
            mean(&known) / mean(&others)
        };
        for (season, mood, s) in [
            (Season::Autumn, Mood::Foggy, Sort::Dense),
            (Season::Winter, Mood::Foggy, Sort::Sea),
            (Season::Summer, Mood::Hazy, Sort::Strong),
            (Season::Spring, Mood::Showery, Sort::Heavy),
            (Season::Summer, Mood::Electric, Sort::Building),
            (Season::Summer, Mood::Dramatic, Sort::Building),
            (Season::Autumn, Mood::Dramatic, Sort::BigClouds),
            (Season::Winter, Mood::Crisp, Sort::CoolNights),
        ] {
            let more = more(season, mood, s);
            assert!((1.15..3.0).contains(&more), "{s:?} in a {mood:?} {season:?}: {more}");
        }
        assert!(more(Season::Autumn, Mood::Drizzly, Sort::Heavy) < 0.7);
        // In the heat of a heat wave the haze is at its strongest.
        let (mut within, mut beside) = (Vec::new(), Vec::new());
        for c in (0..YEARS).map(|year| cycle(Season::Summer, year)) {
            for min in (0..14).map(|day| day * DAY + 700) {
                let of = c.climate(min, DAY).lean().of_sort(Sort::Strong) as f64;
                if c.unlike(min, DAY).is_some() { within.push(of) } else { beside.push(of) }
            }
        }
        assert!(spread(within)[1] > 2.0 * spread(beside)[1]);
    }

    #[test]
    fn a_season_comes_early_or_late_but_the_calendar_stays() {
        let (mut early, mut late) = (0, 0);
        for year in 0..YEARS {
            // From the middle of the autumn to that of the winter.
            let c = cycle(Season::Autumn, year);
            let hours = (7 * 24..21 * 24).map(|hour| hour * 60);
            let begins = hours.clone().find(|&min| c.beside(min, DAY).0 != c.number).unwrap() as f64 / DAY as f64 - 14.0;
            assert!((begins - Traits::of(c.number + 1).late(14)).abs() < 0.1 && begins.abs() <= 4.2, "{begins}");
            let known = c.known_for(14 * DAY, DAY);
            assert!(known.contains(&Mood::Early) <= (begins <= -2.1) && known.contains(&Mood::Late) <= (begins >= 2.0), "{begins} {known:?}");
            (early, late) = (early + (begins <= -2.1) as u64, late + (begins >= 2.1) as u64);
            // The calendar and the sun know nothing of it.
            assert!(hours.clone().all(|min| c.at(min, DAY).season() == if min < 14 * DAY { Season::Autumn } else { Season::Winter }));
            assert_eq!(c.sun_on(14 * DAY, DAY), cycle(Season::Winter, 0).sun_on(0, DAY));
        }
        assert!([early, late].iter().all(|n| (YEARS / 13..YEARS / 6).contains(n)), "{early} {late}");
        // In long seasons it isn't weeks.
        assert!((0..YEARS as i64).all(|number| Traits::of(number).late(120).abs() <= 9.0));
    }

    #[test]
    fn the_busiest_year_has_its_hurricanes_in_full() {
        for year in 0..20 * YEARS {
            let c = cycle(Season::Summer, year);
            for day in 0..28 {
                // (0.3: the fewest storms that the settings can have.)
                let odds = c.climate(day * DAY, DAY).with_tropics(0.3);
                assert!(odds.kinds[Kind::Hurricane as usize].exp() * 100.0 < Lean::MOST, "{year} {day}");
            }
        }
    }

    #[test]
    fn one_years_hurricanes_are_more_than_anothers() {
        let of = |season, year| cycle(season, year).hurricanes(7 * DAY, DAY);
        let count = |season, how: Hurricanes| (0..YEARS).filter(|&year| of(season, year) == how).count() as u64;
        for how in [Hurricanes::Few, Hurricanes::Many] {
            assert!((YEARS / 13..YEARS / 6).contains(&count(Season::Autumn, how)), "{how:?}");
        }
        assert!([Season::Winter, Season::Spring].iter().all(|&season| count(season, Hurricanes::Rare) == YEARS));
        // From the end of the summer to the autumn it is the same one.
        assert!((0..YEARS).all(|year| cycle(Season::Summer, year).hurricanes(13 * DAY, DAY) == cycle(Season::Autumn, year).hurricanes(DAY, DAY)));
    }

    #[test]
    fn some_seasons_have_days_in_a_row_that_are_unlike_the_rest() {
        for (season, what, days, often) in [
            (Season::Summer, Unlike::HeatWave, 0.4..13.0, 0.45..0.65),
            (Season::Autumn, Unlike::LateSummer, 2.7..10.6, 0.3..0.5),
        ] {
            let all: Vec<(Cycle, Stretch)> = (0..YEARS).filter_map(|y| Some(cycle(season, y)).zip(cycle(season, y).stretches(500, DAY).next())).collect();
            assert!(often.contains(&(all.len() as f64 / YEARS as f64)), "{season:?}: {}", all.len());
            for (c, s) in &all {
                assert!(s.what == what && days.start <= s.from && s.to <= days.end && (2.2..=4.1).contains(&(s.to - s.from)), "{s:?}");
                let at = |gone: f64| (gone * DAY as f64) as i64;
                let there = |gone: f64| c.unlike(at(gone), DAY);
                assert_eq!((there(s.from - 0.1), there((s.from + s.to) / 2.0), there(s.to + 0.1)), (None, Some(what), None));
                // Sunnier, warmer and calmer than the days before, but never for sure, and by and by.
                let (before, middle) = (c.climate(at(s.from - 0.6).max(0), DAY), c.climate(at((s.from + s.to) / 2.0), DAY));
                // (Around a border the other season counts too.)
                let within = [s.from - 0.6, s.to].iter().all(|&gone| c.beside(at(gone).max(0), DAY).2 == 0.0);
                assert!(!within || middle.sun > before.sun + 1.5 && middle.sudden < before.sudden && middle.cool < 0.0, "{middle:?}");
                assert!(middle.sun < 6.5, "{middle:?}");
                assert!(shifted(0.45, middle.sun) < 0.999 && middle.lean().of(Kind::Thunderstorm) >= 8);
                for hour in 0..14 * 24 - 1 {
                    let [now, next] = [hour, hour + 1].map(|h| c.climate(h * 60, DAY));
                    assert!((next.sun - now.sun).abs() < 0.45 && (next.storms - now.storms).abs() < 0.3, "{hour}");
                }
                // The heat breaks in a storm, more often than not.
                let behind = c.climate(at(s.to + 0.6), DAY);
                assert!(what != Unlike::HeatWave || behind.storms > before.storms + 0.8 && behind.sun < before.sun);
            }
        }
        // None in the others, the more the longer the season, and short enough for a short one.
        assert!([Season::Winter, Season::Spring].into_iter().all(|season| (0..YEARS).all(|y| cycle(season, y).stretches(0, DAY).next().is_none())));
        let many = |days: u32| (0..YEARS).map(|y| Cycle { days, ..cycle(Season::Summer, y) }.stretches(0, DAY).count()).sum::<usize>() as f64 / YEARS as f64;
        assert!(many(60) > 1.7 && many(120) > many(60) * 1.7 && many(4) > 0.4);
        assert!((0..YEARS).flat_map(|y| Stretch::of(4 * y as i64 + 2, 4)).all(|s| s.to - s.from < 2.0 && s.to < 3.0));
    }

    #[test]
    fn hurricanes_have_a_time_of_the_year_but_can_always_come() {
        let mut most = (f64::MIN, 0);
        let c = cycle(Season::Winter, 0);
        for day in 0..56 {
            let odds = |busy: f64| tropics(c.at(day * DAY, DAY).of_year(), Trait(busy, 1.0)).map(|(_, odds)| odds);
            let [storm, hurricane] = odds(0.0);
            assert!(storm > -0.4 && storm < 0.8 && hurricane > -0.2 && hurricane < 2.6);
            // Also in the quietest year.
            assert!(odds(-1.0).iter().all(|&odds| odds > -0.4) && odds(1.0)[1] < 4.2);
            if hurricane > most.0 {
                most = (hurricane, day);
            }
            // (Late summer to the middle of autumn.)
            assert_eq!(c.hurricanes(day * DAY, DAY) != Hurricanes::Rare, (36..=50).contains(&day), "{day}: {hurricane}");
        }
        assert!((40..=46).contains(&most.1), "{most:?}");
    }

    #[test]
    fn no_season_rules_a_weather_out() {
        for k in Kind::ALL {
            assert!(percent(k).iter().all(|p| (20.0..=250.0).contains(p)), "{k:?}");
        }
        for season in Season::ALL {
            for year in 0..YEARS {
                let c = cycle(season, year).climate(7 * DAY, DAY);
                assert!(Kind::ALL.iter().all(|&k| c.lean().of(k) >= 8), "{season:?}");
                // (Within days unlike the rest a bit further.)
                let most = if cycle(season, year).stretches(0, DAY).next().is_some() { 7.0 } else { 2.6 };
                assert!([c.sun, c.storms, c.sudden, c.long].iter().all(|v| v.abs() < most), "{c:?}");
            }
        }
    }

    #[test]
    fn a_versions_season_is_the_one_there_is() {
        let of = |w: Weather| w.season().and_then(Season::parse);
        for season in Season::ALL {
            for cool in [false, true] {
                let air = Air { season: Some(season), near: None, cool };
                for w in Weather::versions().chain(Kind::ALL.map(Weather::from)) {
                    // (Winter has spring's showers under an open sky.)
                    let lent = season == Season::Winter && [Kind::ShowerClear, Kind::ShowerMixed].map(Weather::from).contains(&w);
                    let fits = lent || of(w).is_none_or(|s| s == season);
                    assert_eq!((air.weight(w) > 0, air.has(w)), (fits, fits), "{} in {season:?}", w.name());
                    assert!(Air::ANY.weight(w) == 1 && Air::ANY.has(w));
                }
            }
        }
        // Far from a border there is only the one, near it both, and as much of the other the nearer it is.
        let c = (0..).map(|year| cycle(Season::Winter, year)).find(|c| Traits::of(c.number + 1).late.abs() < 0.03).unwrap();
        let airs = |day: i64| (0..200).map(|i| c.air(day * DAY + i * 7, DAY, false)).collect::<Vec<_>>();
        assert!(airs(7).iter().all(|a| (a.season, a.near) == (Some(Season::Winter), None)));
        let springs = |day: i64| airs(day).iter().filter(|a| a.season == Some(Season::Spring)).count();
        assert!((60..=140).contains(&(springs(13) / 2 + springs(14) / 2)) && springs(12) <= springs(14) && springs(20) == 200);
        assert!(airs(13).iter().any(|a| a.near.is_some()));
        // Some spells are cooler, most of them in winter.
        let cool = |season| (0..YEARS).map(|year| cycle(season, year).air(7 * DAY + year as i64, DAY, false).cool as usize).sum::<usize>();
        let [winter, spring, summer, autumn] = Season::ALL.map(cool);
        assert!(winter > spring && spring > autumn && autumn > summer && summer > 20, "{winter} {spring} {summer} {autumn}");
    }

    #[test]
    fn the_days_get_longer_and_shorter() {
        for days in [4, 14, 60] {
            let c = Cycle { days, ..cycle(Season::Winter, 0) };
            let year = days as i64 * 4;
            let sun: Vec<(i64, i64)> = (0..year).map(|day| c.sun_on(day * DAY + 100, DAY)).collect();
            assert_eq!(sun[0], c.sun_on(1_439, DAY));
            let long: Vec<i64> = sun.iter().map(|(rise, set)| set - rise).collect();
            let when = |of: Option<&i64>| long.iter().position(|v| Some(v) == of).unwrap() as f64 / days as f64;
            // The shortest day in the middle of the winter, the longest in that of the summer.
            assert!((when(long.iter().min()) - 0.5).abs() < 0.3 && (when(long.iter().max()) - 2.5).abs() < 0.3);
            assert!((9 * 60..11 * 60).contains(long.iter().min().unwrap()) && (13 * 60..15 * 60).contains(long.iter().max().unwrap()) || days == 4);
            if days == 14 {
                assert_eq!((sun[7], sun[35]), ((430, 1_065), (400, 1_210)));
                // A few minutes a day.
                assert!(sun.windows(2).all(|w| (w[1].0 - w[0].0).abs() <= 3 && (w[1].1 - w[0].1).abs() <= 10));
            }
        }
    }
}
