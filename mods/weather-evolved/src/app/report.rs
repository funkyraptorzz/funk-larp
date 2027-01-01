//! What the app tells: the weather now, the plan ahead, and what follows from both, such as when the
//! rain stops. No game and no drawing here, so it is tested.

use super::alerts::Past;
use super::draw::Icon;
use super::outlook::Chances;
use super::recap::Recap;
use super::words::{Day, Language, capital};
use crate::brain::{DRAFT_DAYS, Kind, SURE_DAYS, Sort as Version, SpellKind, Weather, calendar};
use crate::heat::Heat;
use crate::moon::Moon;
use crate::season::{Cycle, Season, Spot, is_cold_front};

/// The days after this one that the app tells of: tomorrow by the hour, the others as the draft has them
/// ([`Later`]).
pub const DAYS: i64 = SURE_DAYS - 1 + DRAFT_DAYS;
const HOUR: i64 = 60;
pub const DAY: i64 = 24 * HOUR;
/// The part of a day that is told of it as a whole: while most people are up.
pub const UP: (i64, i64) = (6 * HOUR, 22 * HOUR);

/// The other weather of a mix from this share on (percent) shows in the icon.
const SHOWS: u8 = 25;
/// The other one counts as there from this share on (percent): a storm over a part of the sky, with sun beside it.
pub const COUNTS: u8 = 35;
/// From so much rain on (of the most there is) it rains, where only the other one has any.
const ENOUGH: f32 = 0.22;

/// A weather, or a mix of two.
#[derive(Clone, Debug, PartialEq)]
pub struct Sky {
    /// The stronger one of a mix; the other one, and its share in percent.
    pub kind: Kind,
    pub mix: Option<(Kind, u8)>,
    /// In the player's unit.
    pub heat: Option<Heat>,
    /// What the versions of the two are beside their season: dense fog, heavy showers and so on.
    pub sorts: [Option<Version>; 2],
}

/// A weather to come.
#[derive(Clone, Debug, PartialEq)]
pub struct Span {
    /// The in-game minute it comes, and how many minutes of play it is until then.
    pub from: i64,
    pub play: i64,
    /// `None` where it isn't known.
    pub sky: Option<Sky>,
    /// The spell it is part of.
    pub spell: Option<SpellKind>,
}

/// A day that isn't sure yet, as the draft has it.
#[derive(Clone, Debug, PartialEq)]
pub struct Later {
    /// The midnight it begins at.
    pub from: i64,
    /// The sort of weather there is most of, and the one of that sort.
    pub sort: Sort,
    pub kind: Kind,
    /// The least and the most degrees.
    pub heat: Option<(i32, i32)>,
    /// `None` until they are worked out, a few seconds after midnight.
    pub chances: Option<Chances>,
}

/// Whose weather there is now.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Whose {
    Mod,
    /// A mission's own: the plan waits until it is over.
    Mission,
    /// The game's: the mod is off, or not up yet.
    Game,
}

/// All that the app shows.
/// The mod's own seasons, where it has any.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Seasons {
    /// By the game's clock: each begins at a midnight.
    pub cycle: Cycle,
    /// Sunrise and sunset go by them.
    pub sun: bool,
    /// Their own versions of the weathers come, not only the general ones.
    pub own: bool,
    /// There can be hurricanes at all.
    pub hurricanes: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Report {
    /// What it is told in: the game's.
    pub language: Language,
    /// The county the player is in, if the game tells.
    pub place: Option<String>,
    /// The in-game minute it is.
    pub now: i64,
    /// The game's clock has jumped, as after a load, and the plan isn't there yet: the seasons and the weathers to come
    /// still go by the clock from before.
    pub astray: bool,
    pub clock24: bool,
    /// Kilometres an hour, not miles.
    pub metric: bool,
    /// Today's sunrise and sunset, in minutes of the day. Those of the other days: [`Report::sun_on`].
    pub sun: (i64, i64),
    pub seasons: Option<Seasons>,
    /// The moon in the game's sky, where it is known.
    pub moon: Option<Moon>,
    /// How fast the wind is, in that unit.
    pub wind: Option<u32>,
    pub whose: Whose,
    pub sky: Option<Sky>,
    /// The weathers from now on, in order, the first one from now; empty where there is no plan.
    pub spans: Vec<Span>,
    /// The in-game minute the last one ends, as far as is known.
    pub end: i64,
    /// The days behind that.
    pub later: Vec<Later>,
    /// How often other settings had those drawn anew ([`crate::brain::Engine::retuned`]).
    pub retuned: u32,
    /// The mod's weathers of the last day, as far as they are known ([`Report::remember`]): from when, to when
    /// and what.
    pub before: Vec<(i64, i64, Sky)>,
    /// The alerts there were, unless they are off.
    pub alerts: Option<Past>,
    /// How the season before this one was, if enough is known of it.
    pub recap: Option<Recap>,
}

/// Whether it rains.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Wet {
    Dry,
    /// Only the weaker weather of a mix has rain, and little: some of it, or none.
    Maybe,
    /// This much of the most there is (0 to 1), as the weather is as a rule.
    Rain(f32),
}

/// How much it rains under a weather as a rule, of the most there is. The mod knows which weather
/// comes, not how heavy the game makes it.
fn rain_of(k: Kind) -> f32 {
    match k {
        Kind::Drizzle => 0.35,
        Kind::ShowerClear => 0.4,
        Kind::ShowerMixed => 0.45,
        Kind::Shower => 0.5,
        Kind::Rain | Kind::Thunder => 0.65,
        Kind::ThunderLightning => 0.7,
        Kind::HeavyRain => 0.88,
        Kind::Thunderstorm => 0.92,
        Kind::TropicalStorm => 0.96,
        Kind::Hurricane => 1.0,
        _ => 0.0,
    }
}

impl Sky {
    /// Of the game's types, by their names. `None` for one the mod doesn't know.
    pub fn new(weather: u32, mix: Option<(u32, u8)>, heat: Option<Heat>) -> Option<Sky> {
        let kind = Kind::of_sky(weather)?;
        let both = [Some(weather), mix.map(|(other, _)| other)];
        let sorts = both.map(|w| Weather::from_hash(w?)?.sort());
        // (Two versions of one kind are one weather here.)
        let mix = mix.and_then(|(other, share)| Some((Kind::of_sky(other)?, share))).filter(|(k, _)| *k != kind);
        Some(Sky { kind, mix, heat, sorts })
    }

    /// As it is by night: a sunny sky is a clear one then.
    fn by_night(self) -> Sky {
        let called = |k| if k == Kind::Sunny { Kind::Clear } else { k };
        let kind = called(self.kind);
        let mix = self.mix.map(|(k, share)| (called(k), share)).filter(|(k, _)| *k != kind);
        Sky { kind, mix, ..self }
    }

    pub fn wet(&self) -> Wet {
        // (The heavy showers under a mixed sky pour. Those under scattered clouds only rain near one, as Andrea saw in the
        // game, so they are showers like others.)
        let rain_of = |k, sort| rain_of(if k == Kind::ShowerMixed && sort == Some(Version::Heavy) { Kind::HeavyRain } else { k });
        let [main, other] = self.sorts;
        let (main, other) = (rain_of(self.kind, main), self.mix.map_or((0.0, 0.0), |(k, share)| (rain_of(k, other), share as f32 / 100.0)));
        match (main > 0.0, other.0 > 0.0) {
            (true, _) => Wet::Rain((main * (1.0 - other.1) + other.0 * other.1).max(main * 0.7)),
            (false, true) if other.0 * other.1 >= ENOUGH => Wet::Rain(other.0 * other.1),
            (false, true) => Wet::Maybe,
            (false, false) => Wet::Dry,
        }
    }

    /// A sandstorm: the game's plan has it as a haze of its own sort.
    pub fn is_sandstorm(&self) -> bool {
        self.sorts[0] == Some(Version::Dust)
    }

    /// The weather, or the stronger one of a mix, by its name, in a sentence, and where there is little room.
    pub fn name(&self, l: Language) -> &'static str {
        if self.is_sandstorm() { l.sandstorm() } else { l.name(self.kind) }
    }

    fn noun(&self, l: Language) -> &'static str {
        if self.is_sandstorm() { l.say("sandstorm", "tempesta di sabbia") } else { l.noun(self.kind) }
    }

    pub fn short_name(&self, l: Language) -> String {
        if self.is_sandstorm() { l.say("Sandstorm", "Sabbia").into() } else { l.short_name(self.kind) }
    }

    /// The same of the `other` one, in a change to a sandstorm or from one.
    pub fn other_name(&self, l: Language, other: Kind) -> &'static str {
        if self.sorts[1] == Some(Version::Dust) { l.sandstorm() } else { l.name(other) }
    }

    pub fn other_noun(&self, l: Language, other: Kind) -> &'static str {
        if self.sorts[1] == Some(Version::Dust) { l.say("dust", "polvere") } else { l.noun(other) }
    }

    fn other_some(&self, l: Language, other: Kind, share: u8) -> String {
        if self.sorts[1] == Some(Version::Dust) { l.say("some dust", "un po' di polvere").into() } else { l.some(other, share) }
    }

    pub fn rains(&self) -> bool {
        matches!(self.wet(), Wet::Rain(_))
    }

    /// Whether there is a storm, over all of the sky or a good part of it.
    pub fn is_stormy(&self) -> bool {
        self.kind.is_stormy() || self.mix.is_some_and(|(k, share)| k.is_stormy() && share >= COUNTS)
    }

    /// The other weather of a mix, unless the two are the same to whoever reads their names: such a mix is told as the
    /// stronger one alone.
    pub fn other(&self) -> Option<(Kind, u8)> {
        let group = |k| match k {
            Kind::Sunny | Kind::Clear => 1,
            Kind::ShowerClear | Kind::ShowerMixed | Kind::Shower => 2,
            Kind::Thunder | Kind::ThunderLightning => 3,
            _ => 0,
        };
        self.mix.filter(|&(other, _)| group(other) == 0 || group(other) != group(self.kind))
    }

    /// The same, unless a sentence has the same word for both: "clouds, some clouds".
    fn said_apart(&self, l: Language) -> Option<(Kind, u8)> {
        self.other().filter(|&(other, _)| self.other_noun(l, other) != self.noun(l))
    }

    /// "Clouds, some drizzle": the weather in a few words.
    pub fn words(&self, l: Language) -> String {
        let Some((other, share)) = self.said_apart(l) else { return self.name(l).into() };
        format!("{}, {}", self.name(l), self.other_some(l, other, share))
    }

    /// The same in fewer: "Clouds, drizzle".
    pub fn short_words(&self, l: Language) -> String {
        let Some((other, _)) = self.said_apart(l) else { return self.name(l).into() };
        format!("{}, {}", self.name(l), self.other_noun(l, other))
    }

    /// The other weather of a mix alone: "Some drizzle".
    pub fn other_words(&self, l: Language) -> Option<String> {
        self.mix.map(|(other, share)| capital(&self.other_some(l, other, share)))
    }

    /// "Thunderstorm 56%, thunder 44%".
    pub fn shares(&self, l: Language) -> String {
        match self.other() {
            Some((other, share)) => format!("{} {}%, {} {share}%", self.name(l), 100 - share, self.other_name(l, other).to_lowercase()),
            None => self.name(l).into(),
        }
    }

    /// The same in fewer: "Storms 56%, thunder 44%".
    pub fn short_shares(&self, l: Language) -> String {
        match self.said_apart(l) {
            Some((other, share)) => format!("{} {}%, {} {share}%", capital(self.noun(l)), 100 - share, self.other_noun(l, other)),
            None => self.name(l).into(),
        }
    }

    /// The two weathers of a mix with their shares, a line each, and the same in fewer and fewer letters: only in such
    /// that don't call both the same.
    pub fn lines(&self, l: Language) -> Option<[Vec<String>; 2]> {
        let (other, share) = self.other()?;
        let apart = self.said_apart(l).is_some();
        let with = match self.sorts[1] {
            Some(Version::Dust) => capital(self.other_noun(l, other)),
            _ => l.short_name(other),
        };
        let both = [(self.name(l), self.short_name(l), 100 - share), (self.other_name(l, other), with, share)];
        Some(both.map(|(name, noun, share)| {
            if apart { vec![format!("{name} {share}%"), format!("{noun} {share}%"), noun] } else { vec![format!("{name} {share}%"), name.into()] }
        }))
    }

    /// The same weathers, whatever their shares and their versions, but for a sandstorm.
    fn is_same(&self, o: &Sky) -> bool {
        (self.kind, self.mix.map(|m| m.0), self.is_sandstorm()) == (o.kind, o.mix.map(|m| m.0), o.is_sandstorm())
    }

    /// The same mix as `before` still, whose other weather has just become the stronger one.
    fn turned(&self, before: &Sky) -> bool {
        const HALF: u8 = 45;
        let (Some((a, _)), Some((b, share))) = (before.mix, self.mix) else { return false };
        (self.kind, b) == (a, before.kind) && share >= HALF && self.sorts == [before.sorts[1], before.sorts[0]]
    }

    /// The other weather of a mix shows in it: some sun behind the clouds, or rain, or a storm.
    pub fn icon(&self, night: bool) -> Icon {
        let by = |day, dark| if night { dark } else { day };
        let other = self.mix.filter(|&(_, share)| share >= SHOWS).map(|(k, _)| k);
        let either = |f: fn(Kind) -> bool| f(self.kind) || other.is_some_and(f);
        match self.kind {
            Kind::Hurricane => Icon::Hurricane,
            _ if either(Kind::is_stormy) => Icon::Storm,
            _ if either(Kind::is_wet) && either(Kind::has_open_sky) => by(Icon::SunRain, Icon::MoonRain),
            Kind::Rain | Kind::HeavyRain => Icon::Rain,
            _ if either(Kind::is_wet) => Icon::CloudRain,
            _ if self.is_sandstorm() => Icon::Sandstorm,
            Kind::Haze => by(Icon::Haze, Icon::Mist),
            Kind::Misty | Kind::Fog => Icon::Mist,
            k if k.is_fair() && other.is_some_and(|k| matches!(k, Kind::Haze | Kind::Misty | Kind::Fog)) => by(Icon::Haze, Icon::Mist),
            k if k.is_fair() && other.is_none_or(Kind::is_fair) => by(Icon::Sun, Icon::Moon),
            _ if either(Kind::has_open_sky) => by(Icon::SunCloud, Icon::MoonCloud),
            Kind::Clouds => by(Icon::Clouds, Icon::MoonCloud),
            Kind::LightOvercast => Icon::Clouds,
            _ => Icon::Overcast,
        }
    }
}

impl Wet {
    /// How much, in a word or three.
    pub fn words(self, l: Language) -> &'static str {
        match self {
            Wet::Dry => l.say("Dry", "Asciutto"),
            Wet::Maybe => l.say("A few drops", "Gocce"),
            Wet::Rain(r) if r < 0.48 => l.say("Light", "Debole"),
            Wet::Rain(r) if r < 0.8 => l.say("Moderate", "Moderata"),
            Wet::Rain(_) => l.say("Heavy", "Forte"),
        }
    }
}

/// A time of day as the phone writes it: "18:33", or "6:33" and "PM".
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Time {
    pub text: String,
    pub half: Option<&'static str>,
}

impl std::fmt::Display for Time {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        f.write_str(&self.text)?;
        self.half.map_or(Ok(()), |half| write!(f, " {half}"))
    }
}

/// When the rain next starts or stops.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Change {
    /// It rains now, and stops then.
    pub stops: bool,
    /// What comes is a storm.
    pub storm: bool,
    pub at: i64,
    pub play: i64,
}

/// A hurricane within a day.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Warning {
    /// From when to when.
    pub from: i64,
    pub to: i64,
    /// When the storms before it start, if any do.
    pub storms: Option<i64>,
}

/// What of a day a kind of weather makes, in a word or two.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sort {
    Sun,
    Clouds,
    Overcast,
    Mist,
    /// Told by its version, not by its kind ([`Sort::of_sky`]).
    Sandstorm,
    Drizzle,
    Rain,
    Storms,
    Hurricane,
}

impl Sort {
    pub const ALL: [Sort; 9] =
        [Sort::Sun, Sort::Clouds, Sort::Overcast, Sort::Mist, Sort::Sandstorm, Sort::Drizzle, Sort::Rain, Sort::Storms, Sort::Hurricane];

    pub fn of(k: Kind) -> Sort {
        match k {
            Kind::Sunny | Kind::Clear | Kind::HighPressure | Kind::Haze => Sort::Sun,
            Kind::ScatteredClouds | Kind::Clouds | Kind::MixedSky => Sort::Clouds,
            Kind::LightOvercast | Kind::Overcast | Kind::MixedHeavy | Kind::DarkOvercast => Sort::Overcast,
            Kind::Misty | Kind::Fog => Sort::Mist,
            Kind::Drizzle => Sort::Drizzle,
            Kind::ShowerClear | Kind::ShowerMixed | Kind::Shower | Kind::Rain | Kind::HeavyRain => Sort::Rain,
            Kind::Thunder | Kind::ThunderLightning | Kind::Thunderstorm | Kind::TropicalStorm => Sort::Storms,
            Kind::Hurricane => Sort::Hurricane,
        }
    }

    fn of_sky(sky: &Sky) -> Sort {
        if sky.is_sandstorm() { Sort::Sandstorm } else { Sort::of(sky.kind) }
    }

    const fn words(self, l: Language) -> &'static str {
        match self {
            Sort::Sun => l.say("sunny", "soleggiato"),
            Sort::Clouds => l.say("cloudy", "nuvoloso"),
            Sort::Overcast => l.say("overcast", "coperto"),
            Sort::Mist => l.say("misty", "foschia"),
            Sort::Sandstorm => l.say("a sandstorm", "tempesta di sabbia"),
            Sort::Drizzle => l.say("drizzle", "pioviggine"),
            Sort::Rain => l.say("rain", "pioggia"),
            Sort::Storms => l.say("storms", "temporali"),
            Sort::Hurricane => l.say("a hurricane", "uragano"),
        }
    }

    /// The same in fewer letters, for an alert.
    pub const fn short_words(self, l: Language) -> &'static str {
        match self {
            Sort::Sun => l.say("sunny", "sole"),
            Sort::Hurricane => l.say("hurricane", "uragano"),
            Sort::Sandstorm => l.say("sandstorm", "sabbia"),
            _ => self.words(l),
        }
    }

    const fn is_wet(self) -> bool {
        matches!(self, Sort::Drizzle | Sort::Rain | Sort::Storms | Sort::Hurricane)
    }

    pub const fn icon(self) -> Icon {
        match self {
            Sort::Sun => Icon::Sun,
            Sort::Clouds => Icon::SunCloud,
            Sort::Overcast => Icon::Overcast,
            Sort::Mist => Icon::Mist,
            Sort::Sandstorm => Icon::Sandstorm,
            Sort::Drizzle => Icon::CloudRain,
            Sort::Rain => Icon::Rain,
            Sort::Storms => Icon::Storm,
            Sort::Hurricane => Icon::Hurricane,
        }
    }

    /// Rough weather says more about a day than its length.
    pub const fn counts(self) -> i64 {
        match self {
            Sort::Hurricane | Sort::Sandstorm => 20,
            Sort::Storms => 3,
            Sort::Rain => 2,
            _ => 1,
        }
    }
}

impl Sort {
    /// The sort there is most of in weathers that last so long each, by what they count for a day, and the
    /// weather there is most of among those.
    pub fn most(weathers: impl Iterator<Item = (Kind, i64)>) -> Option<(Sort, Kind)> {
        let mut long = [0; Kind::ALL.len()];
        weathers.for_each(|(k, minutes)| long[k as usize] += minutes);
        let all = || Kind::ALL.into_iter().filter(|&k| long[k as usize] > 0).map(|k| (Sort::of(k), k));
        let of = |sort: Sort| all().filter(|a| a.0 == sort).map(|a| long[a.1 as usize]).sum::<i64>() * sort.counts();
        // (Of two as long, the rougher one.)
        all().max_by_key(|&(sort, k)| (of(sort), sort as usize, long[k as usize]))
    }

    /// The same of what a report tells, which knows a sandstorm: it makes a day, unless there are storms on it.
    pub fn most_of<'a>(weathers: impl Iterator<Item = (i64, i64, &'a Sky)>) -> Option<(Sort, Kind)> {
        let mut dust = false;
        let most = Sort::most(weathers.map(|(from, to, sky)| {
            dust |= sky.is_sandstorm();
            (sky.kind, to - from)
        }))?;
        Some(if dust && !matches!(most.0, Sort::Storms | Sort::Hurricane) { (Sort::Sandstorm, Kind::Haze) } else { most })
    }
}

impl Later {
    pub fn icon(&self) -> Icon {
        let sort = (self.sort == Sort::Sandstorm).then_some(Version::Dust);
        Sky { kind: self.kind, mix: None, heat: None, sorts: [sort, None] }.icon(false)
    }
}

impl Report {
    /// How sure the days are that may still change, taken together (0 to 1). `None` until it is worked out.
    pub fn sureness(&self) -> Option<f32> {
        let same = self.later.iter().map(|d| Some(d.chances?.same)).collect::<Option<Vec<f32>>>()?;
        (!same.is_empty()).then(|| same.iter().sum::<f32>() / same.len() as f32)
    }

    /// Keeps the hours of the days that are sure, up to midnight at `sure`, and of those behind it what the
    /// draft has for each as a whole. With the `chances` of those, if they are known.
    pub fn draw_the_line(&mut self, sure: i64, chances: Option<&[Chances]>) {
        let days = (sure..self.end).step_by(DAY as usize).enumerate();
        self.later = days
            .filter_map(|(i, day)| {
                let (sort, kind) = Sort::most_of(self.within(day + UP.0, day + UP.1))?;
                let chances = chances.and_then(|all| all.get(i)).copied();
                Some(Later { from: day, sort, kind, heat: self.least_and_most(day, day + DAY), chances })
            })
            .collect();
        self.end = self.end.min(sure);
        self.spans.retain(|s| s.from < sure);
    }

    /// The least and the most degrees between two minutes.
    pub fn least_and_most(&self, from: i64, to: i64) -> Option<(i32, i32)> {
        const EVERY: usize = 30;
        let all = (from..to).step_by(EVERY).filter_map(|min| Some(self.warmth(min)?.round() as i32));
        all.fold(None, |most, t| Some(most.map_or((t, t), |(a, b): (i32, i32)| (a.min(t), b.max(t)))))
    }

    /// What the day of this minute is called: "Thursday".
    pub fn weekday(&self, min: i64) -> String {
        capital(self.language.weekday(calendar(min).2))
    }

    /// Where the times of `old`, told a moment ago, are all but the same, keeps them: a time worked out
    /// anew every second goes back and forth by a minute.
    pub fn steady(&mut self, old: &Report) {
        const SAME: i64 = 3;
        for i in 1..self.spans.len() {
            let (after, before) = (self.spans[i - 1].from, self.spans.get(i + 1).map_or(i64::MAX, |s| s.from));
            let span = &mut self.spans[i];
            let same = |o: &&Span| o.sky == span.sky && (o.from - span.from).abs() <= SAME;
            if let Some(o) = old.spans.iter().find(same).filter(|o| after < o.from && o.from < before) {
                span.from = o.from;
            }
        }
    }

    /// What there was until now, from `old`, which was told some time ago: what it had until its own now, and
    /// what it told for the time since. (That is sure, so it holds however long ago it was.) `by`: the plan has moved
    /// by so many in-game minutes since, whole days, because the game's date has.
    pub fn remember(&mut self, old: &Report, by: i64) {
        let mut before = old.before.clone();
        if old.whose == Whose::Mod {
            before.extend(old.within(old.now, self.now - by).map(|(a, b, sky)| (a, b, sky.clone())));
        }
        before.iter_mut().for_each(|b| (b.0, b.1) = (b.0 + by, b.1 + by));
        // (The clock may have gone back, too: another save.)
        before.retain(|&(from, to, _)| from < self.now && to > self.now - DAY);
        self.before.clear();
        for (from, to, sky) in before {
            let to = to.min(self.now);
            match self.before.last_mut() {
                // (The shares of a mix wander while it lasts.)
                Some(last) if last.1 == from && last.2.is_same(&sky) => (last.1, last.2) = (to, sky),
                _ => self.before.push((from, to, sky)),
            }
        }
    }

    /// Calls each weather that comes by night, or is there now, what it is by night.
    pub fn name_nights(&mut self) {
        let mut spans = std::mem::take(&mut self.spans);
        for span in &mut spans {
            if self.night(span.from.max(self.now)) {
                span.sky = span.sky.take().map(Sky::by_night);
            }
        }
        self.spans = spans;
        if self.night(self.now) {
            self.sky = self.sky.take().map(Sky::by_night);
        }
    }

    /// The weathers from now to `end`: from when, to when, and what.
    pub fn until(&self, end: i64) -> impl Iterator<Item = (i64, i64, &Span, &Sky)> {
        let ends = self.spans.iter().skip(1).map(|s| s.from).chain([self.end]);
        self.spans.iter().zip(ends).filter(move |(s, _)| s.from < end).filter_map(|(s, to)| Some((s.from, to, s, s.sky.as_ref()?)))
    }

    /// The same for a list to read: a mix stays one row when its shares cross the half.
    pub fn rows(&self, end: i64) -> Vec<(i64, i64, &Sky)> {
        let mut rows: Vec<(i64, i64, &Sky)> = Vec::new();
        let mut last: Option<&Sky> = None;
        for (from, to, _, sky) in self.until(end) {
            match rows.last_mut().filter(|row| row.1 == from && last.is_some_and(|last| sky.turned(last))) {
                Some(row) => row.1 = to,
                None => rows.push((from, to, sky)),
            }
            last = Some(sky);
        }
        rows
    }

    pub fn at(&self, min: i64) -> Option<&Sky> {
        if min >= self.end {
            return None;
        }
        self.spans.iter().rev().find(|s| s.from <= min)?.sky.as_ref()
    }

    pub fn night(&self, min: i64) -> bool {
        let (rise, set) = self.sun_on(min);
        !(rise..set).contains(&min.rem_euclid(DAY))
    }

    /// Sunrise and sunset of the day that this minute is on, in minutes of the day.
    pub fn sun_on(&self, min: i64) -> (i64, i64) {
        match self.seasons {
            Some(seasons) if seasons.sun && min.div_euclid(DAY) != self.now.div_euclid(DAY) => seasons.cycle.sun_on(min, DAY),
            _ => self.sun,
        }
    }

    /// Where in the seasons it is at this minute.
    pub fn season(&self, min: i64) -> Option<Spot> {
        self.seasons.map(|seasons| seasons.cycle.at(min, DAY))
    }

    /// The cold fronts as far as is known, one that goes through now among them: the last weather of each.
    fn cold_fronts(&self) -> impl Iterator<Item = usize> {
        self.spans.windows(2).enumerate().filter(|(_, s)| {
            let season = self.season(s[1].from).map(Spot::season);
            season.is_some_and(|season| s[0].spell.zip(s[1].spell).is_some_and(|(a, b)| is_cold_front(season, a, b)))
        }).map(|(i, _)| i)
    }

    /// When the skies clear behind each of them.
    pub fn fronts_end(&self) -> impl Iterator<Item = i64> {
        self.cold_fronts().map(|i| self.spans[i + 1].from)
    }

    /// The next of them: when it comes, the number of its winter, and the weathers of it that are still to come.
    pub fn cold_front(&self) -> Option<(i64, i64, impl Iterator<Item = &Sky>)> {
        let behind = self.cold_fronts().next()?;
        let first = self.spans[..=behind].iter().rposition(|s| s.spell != self.spans[behind].spell).map_or(0, |i| i + 1);
        let skies = self.spans[first..=behind].iter().filter_map(|s| s.sky.as_ref());
        Some((self.spans[first].from, self.season(self.spans[behind + 1].from)?.number, skies))
    }

    /// The season that begins at this midnight, if one does.
    pub fn begins(&self, midnight: i64) -> Option<Season> {
        self.season(midnight).filter(|spot| spot.gone == 0.0).map(Spot::season)
    }

    pub fn time(&self, min: i64) -> Time {
        let (h, m) = (min.rem_euclid(DAY) / HOUR, min.rem_euclid(HOUR));
        if self.clock24 {
            return Time { text: format!("{h:02}:{m:02}"), half: None };
        }
        let half = Some(if h < 12 { "AM" } else { "PM" });
        Time { text: format!("{}:{m:02}", (h + 11) % 12 + 1), half }
    }

    /// A whole hour: "19:00", or "7" and "PM".
    pub fn hour(&self, min: i64) -> Time {
        let time = self.time(min);
        match time.half {
            Some(_) => Time { text: time.text.split(':').next().unwrap_or_default().into(), half: time.half },
            None => time,
        }
    }

    /// Midnight at the start of the day after this one.
    pub fn tomorrow(&self) -> i64 {
        (self.now.div_euclid(DAY) + 1) * DAY
    }

    /// The day a time to come is on.
    pub fn day(&self, min: i64) -> Day {
        match min - self.tomorrow() {
            ..0 => Day::Today,
            0..300 => Day::Tonight,
            _ => Day::Tomorrow,
        }
    }

    /// The next `n` whole hours.
    pub fn hours(&self, n: i64) -> Vec<(i64, Option<&Sky>)> {
        let next = (self.now.div_euclid(HOUR) + 1) * HOUR;
        (0..n).map(|i| next + i * HOUR).map(|min| (min, self.at(min))).collect()
    }

    /// Whether any rain is known to come before `end`.
    pub fn wet_until(&self, end: i64) -> bool {
        self.until(end).any(|(.., sky)| sky.wet() != Wet::Dry)
    }

    /// When the rain stops or starts within a day.
    pub fn rain_change(&self) -> Option<Change> {
        let raining = self.spans.first()?.sky.as_ref()?.rains();
        let (from, _, span, sky) = self.until(self.now + DAY).find(|(.., sky)| sky.rains() != raining)?;
        Some(Change { stops: raining, storm: sky.is_stormy(), at: from, play: span.play })
    }

    /// The line under the weather now: what matters most of what comes.
    pub fn headline(&self) -> String {
        let l = self.language;
        match (self.whose, self.rain_change()) {
            (Whose::Mission, _) => l.say("A mission has the weather", "Meteo scelto dalla missione").into(),
            (_, Some(c)) if c.stops => l.rain_stops(&self.time(c.at), self.day(c.at)),
            (_, Some(c)) => l.rain_comes(c.storm, &self.time(c.at), self.day(c.at)),
            _ if self.spans.is_empty() => String::new(),
            _ if self.sky.as_ref().is_some_and(Sky::rains) => l.say("Rain for the next 24 hours", "Pioggia per le prossime 24 ore").into(),
            _ => l.say("No rain for 24 hours", "Niente pioggia per 24 ore").into(),
        }
    }

    pub fn warning(&self) -> Option<Warning> {
        let within: Vec<_> = self.until(self.now + DAY).collect();
        let first = within.iter().position(|(.., sky)| sky.kind == Kind::Hurricane)?;
        let last = within[first..].iter().take_while(|(.., sky)| sky.kind == Kind::Hurricane).count() + first - 1;
        let before = within[..first].iter().rev().take_while(|(.., sky)| sky.kind.is_stormy()).last();
        Some(Warning { from: within[first].0, to: within[last].1, storms: before.map(|(from, ..)| *from) })
    }

    /// The minutes of play until then, as far as the plan tells.
    pub fn play_until(&self, min: i64) -> Option<i64> {
        let next = self.spans.iter().position(|s| s.from > min).unwrap_or(self.spans.len());
        // Between two weathers, or as fast as between the last two (or the first and now).
        let (a, b) = match next {
            _ if self.spans.len() < 2 || min >= self.end => return None,
            0 => return Some(0),
            n if n == self.spans.len() => (n - 2, n - 1),
            n => (n - 1, n),
        };
        // (Counted from now: the game's minutes are too many for an `f32`.)
        let at = |i: usize| ((self.spans[i].from - self.now).max(0) as f32, if i == 0 { 0.0 } else { self.spans[i].play as f32 });
        let ((from, play), (to, later)) = (at(a), at(b));
        (to > from).then(|| (play + (later - play) * ((min - self.now) as f32 - from) / (to - from)).round().max(0.0) as i64)
    }

    /// How warm it is at a time to come. A weather that comes takes a while to change that.
    pub fn warmth(&self, min: i64) -> Option<f32> {
        const TAKES: i64 = 26;
        let heat = |sky: &Option<Sky>| sky.as_ref().and_then(|s| s.heat).map(|h| h.exact(min));
        let i = self.spans.iter().rposition(|s| s.from - TAKES / 2 <= min).filter(|_| min < self.end)?;
        let (now, part) = (heat(&self.spans[i].sky)?, (min - self.spans[i].from + TAKES / 2) as f32 / TAKES as f32);
        if i == 0 || part >= 1.0 {
            return Some(now);
        }
        let before = heat(&self.spans[i - 1].sky)?;
        Some(before + (now - before) * part * part * (3.0 - 2.0 * part))
    }

    /// How warm it is at a time to come, or was before.
    pub fn warmth_then(&self, min: i64) -> Option<f32> {
        if min >= self.now {
            return self.warmth(min);
        }
        self.before.iter().find(|(from, to, _)| (*from..*to).contains(&min))?.2.heat.map(|h| h.exact(min))
    }

    /// The warmth of the next 24 hours, every few minutes. Empty where it isn't known.
    pub fn warmths(&self) -> Vec<(i64, f32)> {
        const EVERY: i64 = 10;
        (0..=DAY / EVERY).map(|i| self.now + i * EVERY).filter_map(|min| Some((min, self.warmth(min)?))).collect()
    }

    /// When a weather that comes within a day makes it warmer or cooler, and by how much.
    pub fn jumps(&self) -> impl Iterator<Item = (i64, f32)> {
        // Before it and after it, without what the hour of the day does.
        self.until(self.now + DAY).filter(|(from, ..)| *from > self.now).filter_map(|(from, ..)| Some((from, self.warmth(from + 15)? - self.warmth(from - 15)?)))
    }

    /// The midnight of the night that is, or the next one.
    pub fn midnight(&self) -> i64 {
        let night_goes_on = self.now.rem_euclid(DAY) < self.sun.0;
        if night_goes_on { self.now.div_euclid(DAY) * DAY } else { self.tomorrow() }
    }

    /// The weathers from one minute to another: from when, to when, and what.
    pub fn within(&self, from: i64, to: i64) -> impl Iterator<Item = (i64, i64, &Sky)> {
        self.until(to).map(move |(a, b, _, sky)| (a.max(from), b.min(to), sky)).filter(|(a, b, _)| b > a)
    }

    /// The two sorts of weather there is most of between these minutes, in the order they come.
    fn sorts(&self, from: i64, to: i64) -> Vec<Sort> {
        // How long there is each sort, and how far on the middle of it is (as a sum, to be divided by how
        // long).
        let mut sorts: Vec<(Sort, i64, i64)> = Vec::new();
        for (a, b, sky) in self.within(from, to) {
            let sort = Sort::of_sky(sky);
            let (long, middle) = (b - a, (b - a) * ((a + b) / 2 - from));
            match sorts.iter_mut().find(|(s, ..)| *s == sort) {
                Some(s) => (s.1, s.2) = (s.1 + long, s.2 + middle),
                None => sorts.push((sort, long, middle)),
            }
        }
        sorts.sort_by_key(|(sort, long, _)| -long * sort.counts());
        sorts.truncate(2);
        sorts.sort_by_key(|(_, long, middle)| middle / long);
        sorts.into_iter().map(|(sort, ..)| sort).collect()
    }

    /// The weather between these minutes in a few words: "Drizzle, then sunny". Empty where none is known. Where neither
    /// of the two brings the rain there is, such as that beside the sun, it takes the place of one: "Sunny, some rain".
    pub fn short_words(&self, from: i64, to: i64) -> String {
        let l = self.language;
        let sorts = self.sorts(from, to);
        let (mut rains, mut storms) = (false, false);
        self.within(from, to).for_each(|(.., sky)| (rains, storms) = (rains || sky.rains(), storms || sky.rains() && sky.is_stormy()));
        let most = Sort::most_of(self.within(from, to)).filter(|_| rains && !sorts.iter().any(|s| s.is_wet()));
        capital(&match most {
            Some((sort, _)) => format!("{}, {}", sort.short_words(l), if storms { l.say("some storms", "temporali") } else { l.say("some rain", "piogge sparse") }),
            None => sorts.iter().map(|s| s.short_words(l)).collect::<Vec<_>>().join(l.say(", then ", ", poi ")),
        })
    }

    /// Tomorrow in a few words, and when it rains then.
    pub fn tomorrow_words(&self) -> (String, String) {
        let (day, l) = (self.tomorrow(), self.language);
        let sorts = self.sorts(day + UP.0, day + UP.1);
        let words = sorts.iter().map(|s| s.words(l)).collect::<Vec<_>>().join(l.say(", then ", ", poi "));

        let mut rain: Vec<(i64, i64)> = Vec::new();
        for (a, b, _) in self.within(day, day + DAY).filter(|(.., sky)| sky.rains()) {
            match rain.last_mut() {
                Some(last) if last.1 == a => last.1 = b,
                _ => rain.push((a, b)),
            }
        }
        let rains = match rain[..] {
            _ if words.is_empty() => String::new(),
            [] => l.say("Dry all day", "Asciutto tutto il giorno").into(),
            [(from, to)] if from == day && to == day + DAY => l.say("Rain all day", "Pioggia tutto il giorno").into(),
            [(from, to)] if from == day => l.dry_from(&self.time(to)),
            [(from, to)] => l.rain_from(&self.time(from), Some(&self.time(to)).filter(|_| to < day + DAY)),
            [(from, _), ..] => l.rain_on_and_off(&self.time(from)),
        };
        (capital(&words), rains)
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use crate::season::First;

    /// 18:03 one evening, as far on as the game's calendar is.
    pub const NOW: i64 = 750_000 * DAY + 18 * 60 + 3;

    pub fn sky(kind: Kind, mix: Option<(Kind, u8)>, degrees: i32) -> Sky {
        Sky { kind, mix, heat: Some(Heat::Now(degrees)), sorts: [None; 2] }
    }

    /// The plan of the mockups: a storm now, a dry night, drizzle in the morning.
    pub fn stormy() -> Report {
        use Kind::*;
        let list = [
            (0, Thunderstorm, Some((Thunder, 44)), 28),
            (30, Clouds, Some((Drizzle, 38)), 30),
            (79, ScatteredClouds, None, 31),
            (153, Clear, None, 26),
            (244, Clouds, Some((Haze, 15)), 24),
            (428, Clear, Some((Clouds, 43)), 29),
            (686, Clear, None, 26),
            (840, Overcast, None, 27),
            (971, Drizzle, Some((Thunder, 11)), 26),
            (1_132, Sunny, None, 29),
            (1_255, HighPressure, None, 28),
            (1_489, Sunny, None, 30),
            (1_700, Clear, None, 26),
        ];
        let spans = list.map(|(min, kind, mix, t)| Span { from: NOW + min, play: min / 10, sky: Some(sky(kind, mix, t)), spell: None });
        Report {
            language: Language::English,
            place: Some("Vice-Dale County".into()),
            now: NOW,
            astray: false,
            clock24: true,
            metric: true,
            sun: (6 * 60 + 50, 19 * 60 + 30),
            seasons: None,
            moon: Some(crate::moon::tests::REAL),
            wind: Some(24),
            whose: Whose::Mod,
            sky: spans[0].sky.clone(),
            spans: spans.to_vec(),
            end: NOW + 2 * DAY,
            later: Vec::new(),
            before: Vec::new(),
            retuned: 0,
            alerts: None,
            recap: None,
        }
    }

    /// The same with these weathers instead, each from so many in-game minutes on.
    pub fn with(list: &[(i64, Kind)]) -> Report {
        let spans = list.iter().map(|&(min, k)| Span { from: NOW + min, play: min / 10, sky: Some(sky(k, None, 25)), spell: None });
        let spans: Vec<Span> = spans.collect();
        Report { sky: spans.first().and_then(|s| s.sky.clone()), spans, ..stormy() }
    }

    /// The same on that day of a season of 14 days.
    pub fn in_season(r: Report, season: Season, day: i64) -> Report {
        let cycle = Cycle::new(season, 3, r.tomorrow() - day * DAY, 14, First::Chapter);
        Report { seasons: Some(Seasons { cycle, sun: true, own: true, hurricanes: true }), ..r }
    }

    /// The plan of the mockups, with these weathers after tomorrow, each from so many in-game minutes after its
    /// end on, all of which may still change.
    pub fn with_days(list: &[(i64, Kind)], chances: Chances) -> Report {
        let mut r = stormy();
        let over = r.tomorrow() + DAY;
        r.spans.retain(|s| s.from < over);
        r.spans.extend(list.iter().map(|&(min, k)| Span { from: over + min, play: min / 10, sky: Some(sky(k, None, 25 + min as i32 / 1_000)), spell: None }));
        r.end = over + (DAYS - 1) * DAY;
        r.draw_the_line(over, Some(&[chances; DRAFT_DAYS as usize]));
        r
    }

    #[test]
    fn what_there_was_moves_along_with_the_games_date() {
        let mut old = stormy();
        old.before = vec![(NOW - 200, NOW, sky(Kind::Rain, None, 25))];
        let of = |r: &Report| r.before.iter().map(|b| (b.0 - r.now, b.1 - r.now, b.2.kind)).collect::<Vec<_>>();
        // Ten minutes on, the date the same, and a save from three days before or five after.
        for days in [0, -3, 5] {
            let mut r = Report { now: NOW + 10 + days * DAY, ..stormy() };
            r.remember(&old, days * DAY);
            assert_eq!(of(&r), [(-210, -10, Kind::Rain), (-10, 0, Kind::Thunderstorm)], "{days} days");
        }
        // The plan waits for a clock that is behind it: what comes again isn't there yet.
        let mut r = Report { now: NOW - DAY - 60, ..stormy() };
        r.remember(&old, -DAY);
        assert_eq!(of(&r), [(-140, 0, Kind::Rain)]);
    }

    #[test]
    fn the_days_that_may_change_are_told_as_a_whole() {
        use Kind::*;
        let list = [(0, Clear), (700, Sunny), (1_500, Rain), (1_900, Clouds), (2_880, Overcast), (3_300, Shower), (3_400, Thunder), (3_800, Overcast), (4_330, Hurricane), (4_600, Clouds)];
        let chances = Chances { rain: 0.6, storm: 0.2, hurricane: 0.0, same: 0.8 };
        let r = with_days(&list, chances);
        let over = r.tomorrow() + DAY;
        // By the hour to the end of tomorrow.
        assert!(r.end == over && r.spans.last().unwrap().from < over);
        assert!(r.at(over - 1).is_some() && r.at(over).is_none());
        // Rain from 1:00 to 7:40, and clouds; overcast, and six hours of thunder; a hurricane by night, that
        // leaves four hours of clouds before six o'clock.
        let days: Vec<_> = r.later.iter().map(|d| (d.from, d.sort, d.kind)).collect();
        assert_eq!(days[..4], [(over, Sort::Sun, Sunny), (over + DAY, Sort::Clouds, Clouds), (over + 2 * DAY, Sort::Storms, Thunder), (over + 3 * DAY, Sort::Clouds, Clouds)]);
        assert_eq!((days.len() as i64, days[5]), (DRAFT_DAYS, (over + 5 * DAY, Sort::Clouds, Clouds)));
        assert_eq!(r.later.iter().take(4).map(|d| d.icon()).collect::<Vec<_>>(), [Icon::Sun, Icon::Clouds, Icon::Storm, Icon::Clouds]);
        assert_eq!((r.later[1].heat, r.later[3].heat), (Some((25, 26)), Some((28, 29))));
        assert_eq!(r.weekday(r.later[0].from), Language::English.weekday(calendar(r.now).2 + 2));
        // How sure they are, once that is worked out.
        assert!((r.sureness().unwrap() - 0.8).abs() < 1e-6);
        // One that was told as sure by a version that had one more of them.
        let two = |chances: Option<&[Chances]>| {
            let mut r = Report { later: Vec::new(), ..stormy() };
            r.end = r.tomorrow() + 3 * DAY;
            r.draw_the_line(r.end - DAY, chances);
            (r.later.len(), r.sureness(), r.at(r.end - 1).is_some())
        };
        assert_eq!([two(Some(&[chances; 6])), two(None)], [(1, Some(0.8), true), (1, None, true)]);
        // Without a plan there are none.
        let mut none = with(&[]);
        none.draw_the_line(over, None);
        assert!(none.later.is_empty() && none.sureness().is_none());
    }

    #[test]
    fn chances_are_told_in_tens() {
        let l = Language::English;
        assert_eq!([0.0, 0.04, 0.06, 0.44, 0.94, 0.96, 1.0].map(|c| l.percent(c)), ["<5%", "<5%", "10%", "40%", "90%", ">95%", ">95%"]);
        let of = |rain, storm, hurricane| Chances { rain, storm, hurricane, same: 1.0 };
        assert_eq!(l.chances(&of(0.3, 0.02, 0.0))[0], "Rain 30%");
        assert_eq!(l.chances(&of(0.6, 0.22, 0.01))[0], "Rain 60%, storms 20%");
        assert_eq!(Language::Italian.chances(&of(0.9, 0.8, 0.6)), ["Pioggia 90%, uragano 60%", "Pioggia 90%, uragano 60%"]);
    }

    #[test]
    fn the_line_tells_when_the_rain_stops_or_starts() {
        use Kind::*;
        assert_eq!(stormy().headline(), "Rain stops at 18:33");
        assert_eq!(with(&[(0, Clear), (244, Clouds), (971, Drizzle)]).headline(), "Rain from 10:14 tomorrow");
        assert_eq!(with(&[(0, Clear), (428, Thunder)]).headline(), "Storms from 01:11 tonight");
        assert_eq!(with(&[(0, Clear), (1_500, Rain)]).headline(), "No rain for 24 hours");
        assert_eq!(with(&[(0, Rain)]).headline(), "Rain for the next 24 hours");
        assert_eq!(with(&[]).headline(), "");
        assert_eq!(Report { whose: Whose::Mission, ..stormy() }.headline(), "A mission has the weather");
        assert_eq!(Report { clock24: false, ..stormy() }.headline(), "Rain stops at 6:33 PM");
    }

    #[test]
    fn the_line_is_in_italian_in_an_italian_game() {
        use Kind::*;
        let said = |r: Report| Report { language: Language::Italian, ..r }.headline();
        assert_eq!(said(stormy()), "Pioggia fino alle 18:33");
        assert_eq!(said(with(&[(0, Rain), (971, Clear)])), "Pioggia fino a domani alle 10:14");
        assert_eq!(said(with(&[(0, Rain), (428, Clear)])), "Pioggia fino a stanotte all'01:11");
        assert_eq!(said(with(&[(0, Clear), (120, Rain)])), "Pioggia dalle 20:03");
        assert_eq!(said(with(&[(0, Clear), (244, Clouds), (971, Drizzle)])), "Pioggia domani dalle 10:14");
        assert_eq!(said(with(&[(0, Clear), (428, Thunder)])), "Temporali stanotte dall'01:11");
        assert_eq!(said(with(&[(0, Clear)])), "Niente pioggia per 24 ore");
        assert_eq!(said(Report { clock24: false, ..stormy() }), "Pioggia fino alle 6:33 PM");
    }

    #[test]
    fn rain_that_only_a_mix_has_is_a_maybe() {
        let report = stormy();
        let wet: Vec<Wet> = report.until(NOW + DAY).map(|(.., sky)| sky.wet()).collect();
        assert!(matches!(wet[0], Wet::Rain(r) if r > 0.75), "{wet:?}");
        assert_eq!(wet[1], Wet::Maybe);
        assert_eq!((wet[2], wet[8].words(Language::English)), (Wet::Dry, "Light"));
        assert!(report.wet_until(NOW + 60) && !with(&[(0, Kind::Clear)]).wet_until(NOW + DAY));
    }

    #[test]
    fn heavy_showers_under_a_mixed_sky_have_the_rain_of_heavy_rain() {
        let sky = |name: &str, with: Option<&str>| {
            let of = |name: &str| Weather::parse(name).unwrap().hash;
            Sky::new(of(name), with.map(|w| (of(w), 40)), None).unwrap()
        };
        let much = |s: Sky| s.wet().words(Language::English);
        assert_eq!(much(sky("Shower", None)), "Moderate");
        for name in ["Mixed-sky shower (heavy)", "Mixed-sky shower (heavy, summer)", "Mixed-sky shower (heavy, autumn)", "Heavy rain"] {
            assert_eq!(much(sky(name, None)), "Heavy", "{name}");
        }
        // Those under scattered clouds are showers like others, also beside one of these.
        for name in ["Shower (heavy)", "Shower (heavy, summer)", "Shower (heavy, autumn)"] {
            assert_eq!(sky(name, None).wet(), sky("Shower", None).wet(), "{name}");
            assert_eq!(sky(name, Some("Mixed-sky shower (heavy)")).wet(), sky("Shower", Some("Mixed-sky shower (heavy)")).wet(), "{name}");
            assert_eq!(sky(name, Some("Mixed-sky shower")).wet(), sky("Shower", Some("Mixed-sky shower")).wet(), "{name}");
        }
        // Beside others only as much of it as there is, and nothing else gets heavier.
        assert_eq!(much(sky("Clouds", Some("Mixed-sky shower (heavy)"))), "Light");
        assert_eq!(much(sky("Drizzle", Some("Mixed-sky shower (heavy)"))), "Moderate");
        assert_eq!((much(sky("Mixed-sky shower (heavy)", Some("Clouds"))), much(sky("Mixed-sky shower", Some("Clouds")))), ("Moderate", "Light"));
        // Two versions of one weather are one.
        assert_eq!(sky("Shower", Some("Shower (heavy)")).mix, None);
        assert_eq!(Sky::new(0x1234, None, None), None);
    }

    #[test]
    fn a_change_of_the_weather_takes_a_while_to_warm() {
        let mut r = with(&[(0, Kind::Clouds), (200, Kind::Sunny)]);
        r.spans[1].sky.as_mut().unwrap().heat = Some(Heat::Now(31));
        let at = |min: i64| r.warmth(NOW + min).unwrap();
        assert_eq!([at(0), at(186), at(200), at(213), at(400)], [25.0, 25.0, 28.0, 31.0, 31.0]);
        let all = r.warmths();
        assert_eq!((all.len(), all[0], all[144]), (145, (NOW, 25.0), (NOW + DAY, 31.0)));
        assert_eq!((with(&[]).warmths().len(), r.warmth(r.end)), (0, None));
    }

    #[test]
    fn the_play_until_a_time_follows_the_plan() {
        let r = stormy();
        // (Each tenth in-game minute is one of play there.)
        assert_eq!([0, 30, 100, 1_700, 2_000].map(|m| r.play_until(NOW + m)), [Some(0), Some(3), Some(9), Some(170), Some(201)]);
        assert_eq!([r.play_until(r.end), with(&[(0, Kind::Clear)]).play_until(NOW + 5)], [None, None]);
    }

    #[test]
    fn a_night_has_one_midnight() {
        let at = |hour: i64| Report { now: NOW.div_euclid(DAY) * DAY + hour * HOUR, ..stormy() };
        assert_eq!([at(12), at(23)].map(|r| r.midnight() - NOW.div_euclid(DAY) * DAY), [DAY; 2]);
        assert_eq!(at(3).midnight(), NOW.div_euclid(DAY) * DAY);
    }

    #[test]
    fn hours_and_times_read_as_on_the_phone() {
        let report = stormy();
        let hours: Vec<String> = report.hours(5).iter().map(|(min, _)| report.hour(*min).to_string()).collect();
        assert_eq!(hours, ["19:00", "20:00", "21:00", "22:00", "23:00"]);
        assert_eq!(report.hours(1)[0].1.unwrap().kind, Kind::Clouds);
        let half = Report { clock24: false, ..stormy() };
        let hours: Vec<String> = half.hours(6).iter().map(|(min, _)| half.hour(*min).to_string()).collect();
        assert_eq!(hours, ["7 PM", "8 PM", "9 PM", "10 PM", "11 PM", "12 AM"]);
        assert_eq!(half.time(NOW - 6 * 60).to_string(), "12:03 PM");
        assert!(!report.night(NOW) && report.night(NOW + 120));
    }

    #[test]
    fn a_hurricane_is_warned_of_a_day_ahead() {
        use Kind::*;
        assert_eq!(stormy().warning(), None);
        let coming = with(&[(0, Clouds), (100, Thunderstorm), (200, TropicalStorm), (300, Hurricane), (420, HeavyRain)]);
        assert_eq!(coming.warning(), Some(Warning { from: NOW + 300, to: NOW + 420, storms: Some(NOW + 100) }));
        let here = with(&[(0, Hurricane), (90, Rain)]);
        assert_eq!(here.warning(), Some(Warning { from: NOW, to: NOW + 90, storms: None }));
        assert_eq!(with(&[(0, Clouds), (1_441, Hurricane)]).warning(), None);
    }

    #[test]
    fn each_weather_has_its_icon_by_day_and_by_night() {
        use Kind::*;
        let icons = |kind, mix| [false, true].map(|night| sky(kind, mix, 20).icon(night));
        for k in Kind::ALL {
            let want = match k {
                Sunny | Clear | HighPressure => [Icon::Sun, Icon::Moon],
                Haze => [Icon::Haze, Icon::Mist],
                Misty | Fog => [Icon::Mist; 2],
                ScatteredClouds | MixedSky => [Icon::SunCloud, Icon::MoonCloud],
                Clouds => [Icon::Clouds, Icon::MoonCloud],
                LightOvercast => [Icon::Clouds; 2],
                Overcast | MixedHeavy | DarkOvercast => [Icon::Overcast; 2],
                ShowerClear | ShowerMixed => [Icon::SunRain, Icon::MoonRain],
                Drizzle | Shower => [Icon::CloudRain; 2],
                Rain | HeavyRain => [Icon::Rain; 2],
                Thunder | ThunderLightning | Thunderstorm | TropicalStorm => [Icon::Storm; 2],
                Hurricane => [Icon::Hurricane; 2],
            };
            assert_eq!(icons(k, None), want, "{k:?}");
            // A little of another weather doesn't show.
            assert_eq!(icons(k, Some((Thunder, SHOWS - 1))), want, "{k:?}");
        }
        for (main, other, day) in [
            (Overcast, Sunny, Icon::SunCloud),
            (Sunny, Clouds, Icon::SunCloud),
            (Sunny, Clear, Icon::Sun),
            (Sunny, Haze, Icon::Haze),
            (Clear, Misty, Icon::Haze),
            (Overcast, Clouds, Icon::Overcast),
            (Rain, Clear, Icon::SunRain),
            (Clear, Drizzle, Icon::SunRain),
            (Rain, Overcast, Icon::Rain),
            (Fog, Drizzle, Icon::CloudRain),
            (Rain, Thunder, Icon::Storm),
            (Overcast, Thunder, Icon::Storm),
            (Hurricane, Rain, Icon::Hurricane),
        ] {
            assert_eq!(icons(main, Some((other, 40)))[0], day, "{main:?} and {other:?}");
        }
    }

    #[test]
    fn it_is_not_sunny_by_night() {
        use Kind::*;
        // 18:03, and dark from 19:30 to 6:50.
        let mut r = with(&[(0, Sunny), (120, Sunny), (300, Rain), (840, Sunny)]);
        r.spans[1].sky = Some(sky(Sunny, Some((Clear, 30)), 20));
        r.spans[2].sky = Some(sky(Clouds, Some((Sunny, 30)), 20));
        r.name_nights();
        let skies: Vec<_> = r.spans.iter().map(|s| s.sky.clone().unwrap()).map(|s| (s.kind, s.mix)).collect();
        assert_eq!(skies, [(Sunny, None), (Clear, None), (Clouds, Some((Clear, 30))), (Sunny, None)]);
        assert_eq!(r.sky.as_ref().map(|s| s.kind), Some(Sunny));
        // Later, with the first of them still there.
        r.now += 100;
        r.name_nights();
        assert_eq!((r.sky.unwrap().kind, r.spans[0].sky.as_ref().unwrap().kind), (Clear, Clear));
    }

    #[test]
    fn tomorrow_is_told_in_a_few_words() {
        use Kind::*;
        let (words, rain) = stormy().tomorrow_words();
        assert_eq!((words.as_str(), rain.as_str()), ("Drizzle, then sunny", "Rain from 10:14 to 12:55"));
        let (words, rain) = with(&[(0, Clear)]).tomorrow_words();
        assert_eq!((words.as_str(), rain.as_str()), ("Sunny", "Dry all day"));
        let (_, rain) = with(&[(0, Rain), (700, Clouds)]).tomorrow_words();
        assert_eq!(rain, "Dry from 05:43");
        let (words, rain) = with(&[(0, Clouds), (800, Thunder), (1_000, Clouds), (1_200, Shower)]).tomorrow_words();
        assert_eq!((words.as_str(), rain.as_str()), ("Storms, then rain", "Rain on and off from 07:23"));
        assert_eq!(with(&[]).tomorrow_words(), (String::new(), String::new()));

        let (words, rain) = Report { language: Language::Italian, ..stormy() }.tomorrow_words();
        assert_eq!((words.as_str(), rain.as_str()), ("Pioviggine, poi soleggiato", "Pioggia dalle 10:14 alle 12:55"));
    }

    #[test]
    fn a_day_in_short_has_its_rain() {
        use Kind::*;
        // Tomorrow is from minute 357 on, and told from 6:00 (717) to 22:00 (1,677).
        let day = |list: &[(i64, Kind)], n: usize, mix| {
            let mut r = with(list);
            r.spans[n].sky.as_mut().unwrap().mix = mix;
            let up = (r.tomorrow() + UP.0, r.tomorrow() + UP.1);
            let it = Report { language: Language::Italian, ..r.clone() };
            [r.short_words(up.0, up.1), it.short_words(up.0, up.1)]
        };
        // As in Andrea's game on 29 December 2026: sunny with 28% heavy rain in the afternoon.
        let plan = [(0, Clouds), (1_203, Sunny), (1_438, Sunny)];
        assert_eq!(day(&plan, 1, Some((HeavyRain, 28))), ["Cloudy, some rain", "Nuvoloso, piogge sparse"]);
        assert_eq!(day(&plan, 1, Some((Thunderstorm, 40))), ["Cloudy, some storms", "Nuvoloso, temporali"]);
        // Too little to count, and none.
        assert_eq!(day(&plan, 1, Some((HeavyRain, 20))), ["Cloudy, then sunny", "Nuvoloso, poi sole"]);
        assert_eq!(day(&plan, 1, None), ["Cloudy, then sunny", "Nuvoloso, poi sole"]);
        // A short rain that is neither of the two there is most of; one by night isn't told.
        assert_eq!(day(&[(0, Clouds), (1_000, Rain), (1_030, Sunny)], 0, None), ["Sunny, some rain", "Sole, piogge sparse"]);
        assert_eq!(day(&[(0, Rain), (600, Clouds), (1_203, Sunny)], 0, None), ["Cloudy, then sunny", "Nuvoloso, poi sole"]);
        // Rain that is told already.
        assert_eq!(day(&[(0, Rain), (1_100, Sunny)], 1, Some((HeavyRain, 28))), ["Rain, then sunny", "Pioggia, poi sole"]);
        // All of them have room in an alert.
        for l in [Language::English, Language::Italian] {
            let most = Sort::ALL.into_iter().filter(|s| !s.is_wet()).map(|s| s.short_words(l).chars().count()).max().unwrap();
            assert!(most + 2 + l.say("some storms", "piogge sparse").chars().count() <= 24);
        }
    }

    #[test]
    fn times_dont_go_back_and_forth() {
        let old = stormy();
        let mut new = stormy();
        new.now += 1;
        for (s, by) in new.spans.iter_mut().zip([1, 1, -2, 3, 9, 0, 0, 0, 0, 0, 0, 0, 0]) {
            s.from += by;
        }
        new.steady(&old);
        let moved: Vec<i64> = new.spans.iter().zip(&old.spans).map(|(n, o)| n.from - o.from).collect();
        // (The first is now, and one that has really moved is told.)
        assert_eq!(moved, [1, 0, 0, 0, 9, 0, 0, 0, 0, 0, 0, 0, 0]);
    }

    #[test]
    fn a_mix_reads_well() {
        use Kind::*;
        let (en, it) = (Language::English, Language::Italian);
        assert_eq!(sky(Thunderstorm, Some((Thunder, 44)), 0).shares(en), "Thunderstorm 56%, thunder 44%");
        assert_eq!(sky(Thunderstorm, Some((Thunder, 44)), 0).shares(it), "Temporale 56%, tuoni 44%");
        assert_eq!(sky(Clouds, Some((Haze, 15)), 0).words(en), "Clouds, a little haze");
        assert_eq!(sky(Clouds, Some((Haze, 15)), 0).words(it), "Nuvoloso, lieve afa");
        assert_eq!(sky(Clear, Some((ShowerMixed, 15)), 0).words(en), "Clear, a few showers");
        assert_eq!(sky(Clear, Some((ShowerMixed, 15)), 0).words(it), "Sereno, rari rovesci");
        assert_eq!(sky(Clouds, Some((Drizzle, 38)), 0).other_words(en).as_deref(), Some("Some drizzle"));
        assert_eq!(sky(Clouds, Some((Drizzle, 38)), 0).other_words(it).as_deref(), Some("Un po' di pioviggine"));
        assert_eq!(sky(Shower, Some((ShowerMixed, 20)), 0).words(it), "Rovesci");
        assert_eq!(sky(Shower, Some((ShowerMixed, 20)), 0).short_words(en), "Shower");
        assert_eq!(sky(Clouds, Some((Drizzle, 38)), 0).icon(false), Icon::CloudRain);
        assert_eq!(sky(Clouds, Some((Haze, 15)), 0).icon(true), Icon::MoonCloud);
        assert_eq!(sky(Clear, Some((Clouds, 43)), 0).icon(true), Icon::MoonCloud);
    }

    #[test]
    fn a_mix_never_has_two_words_for_the_same() {
        use Kind::*;
        let (en, it) = (Language::English, Language::Italian);
        // Andrea saw "Temporale 62%, Temporali 38%" for this one.
        let storms = sky(Thunderstorm, Some((TropicalStorm, 38)), 0);
        assert_eq!(storms.shares(it), "Temporale 62%, tempesta tropicale 38%");
        assert_eq!(storms.short_shares(it), "Temporali 62%, tempesta tropicale 38%");
        assert_eq!(storms.short_shares(en), "Storms 62%, tropical storms 38%");
        assert_eq!(storms.lines(it).unwrap()[1], ["Tempesta tropicale 38%", "Tempesta trop. 38%", "Tempesta trop."]);
        let showers = sky(Shower, Some((ShowerClear, 40)), 0);
        assert_eq!([showers.shares(it), showers.short_shares(it), showers.words(it)], ["Rovesci"; 3]);
        assert!(showers.lines(it).is_none());
        assert_eq!(sky(Clear, Some((Sunny, 40)), 0).shares(it), "Sereno");
        assert_eq!(sky(ThunderLightning, Some((Thunder, 40)), 0).shares(en), "Thunder and lightning");
        let clouds = sky(Clouds, Some((ScatteredClouds, 40)), 0);
        assert_eq!(clouds.lines(en).unwrap()[1], ["Scattered clouds 40%", "Scattered clouds"]);
    }

    #[test]
    fn a_mix_stays_one_row_when_its_other_weather_becomes_the_stronger_one() {
        use Kind::*;
        let list = |all: &[(i64, Kind, Option<(Kind, u8)>)]| {
            let mut r = with(&all.iter().map(|a| (a.0, a.1)).collect::<Vec<_>>());
            r.spans.iter_mut().zip(all).for_each(|(s, a)| s.sky.as_mut().unwrap().mix = a.2);
            r
        };
        let rows = |r: &Report| r.rows(NOW + DAY).iter().map(|row| (row.0 - NOW, row.1 - NOW, row.2.kind)).collect::<Vec<_>>();
        let (light, clear) = (ThunderLightning, Clear);
        // As Andrea saw it: 23:14, 1:22 and 1:40.
        let r = list(&[(0, light, Some((clear, 45))), (128, clear, Some((light, 50))), (146, light, Some((clear, 50))), (178, Clouds, None)]);
        assert_eq!(rows(&r)[0], (0, 178, light));
        assert_eq!(rows(&r)[1].2, Clouds);
        // Another mix of the same two is one of its own, and so is one with something in between.
        let r = list(&[(0, light, Some((clear, 45))), (128, clear, Some((light, 30))), (146, Clouds, None), (178, light, Some((clear, 50)))]);
        assert_eq!(rows(&r).len(), 4);
    }
}
