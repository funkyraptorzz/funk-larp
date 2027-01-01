//! The alerts: which of the weather to come the player is told of, when, and in what words. They have
//! room for about 20 letters of title and 24 of text. No game here, so it is tested.

use super::draw::Icon;
use super::moments::{Moment, What};
use super::outlook::Chances;
use super::recap::Recap;
use super::report::{DAY, Report, Sky, Sort, UP, Wet, Whose};
use super::words::Language;
use crate::brain::{Kind, SpellKind};
use crate::clock::MOST_ON;
use crate::config;
use crate::heat::Heat;
use crate::moon::Phase;
use crate::season::Season;

const HOUR: i64 = 60;
/// How long before it comes most of it is told, a hurricane or a tropical storm at first, and heat, in
/// in-game minutes. (One is five seconds of play.)
const BEFORE: i64 = HOUR;
const LONG_BEFORE: i64 = 8 * HOUR;
const HEAT_BEFORE: i64 = 2 * HOUR;
/// The same for what isn't rough: it is of no use long before.
const JUST_BEFORE: i64 = 45;
/// The same weather again so soon after it isn't told again.
const AGAIN: i64 = 2 * HOUR;
/// Worse weather that comes so soon after some is told in its place, and what comes so soon before some
/// that was told is part of that.
const WORSE_SOON: i64 = HOUR;
/// How long after one of the best moments was told another of its kind is.
const MOMENT_AGAIN: i64 = 12 * HOUR;
/// So many of them are told on a day.
const MOST_MOMENTS: usize = 2;
/// A sudden change of temperature, in degrees Celsius, and how long after one another isn't told.
const SUDDEN: f32 = 4.0;
const SUDDEN_AGAIN: i64 = 8 * HOUR;
/// A cooler evening that comes so soon before a walk in it, or after, is the same news.
const COOLS: i64 = 3 * HOUR;
/// How long it is dry after rain that is told to end, and how long open skies last that are told of.
const STAYS: i64 = 2 * HOUR;
/// How long it rained, and how long there was no open sky, before the end of that is told.
const RAINED: i64 = HOUR;
const MURKY: i64 = 5 * HOUR;
/// The day's weather is told on waking up from the first of these to the last, else at breakfast; and
/// what is a night's sleep as the clock shows it.
const DAWN: i64 = 5 * HOUR;
const BREAKFAST: std::ops::Range<i64> = 7 * HOUR..11 * HOUR;
const LATE: i64 = 14 * HOUR;
const SLEPT: i64 = 3 * HOUR;
/// When a day is over, as far as its heat and its weather in a line go.
const EVENING: i64 = 22 * HOUR;
/// From when on the season that is over is told of, on the first day of the next.
const OVER: i64 = 10 * HOUR;
/// When tomorrow is told of, and when the days behind it are: once a day at most.
const TOMORROW: std::ops::Range<i64> = 20 * HOUR..DAY - HOUR / 2;
const DAYS_AHEAD: std::ops::Range<i64> = 8 * HOUR..21 * HOUR;
/// How likely a storm or a hurricane has to be on a day to come (0 to 1).
const LIKELY_STORM: f32 = 0.55;
const LIKELY_HURRICANE: f32 = 0.25;
/// So many of the days to come are told of when they change, from tomorrow on. Those behind them do so often.
const CHANGES: i64 = 4;
/// A change of temperature so close to another change that was told is part of it.
const SAME_CHANGE: i64 = 20;
/// The clock went back so far: another save.
const WENT_BACK: i64 = 30;
/// Times are told to so many minutes: the weather comes over some, too.
const ROUND: i64 = 10;

/// Real milliseconds: the mod's weather is up for so long before the first one, so long are they apart,
/// and so long before one that matters or that comes after the morning's.
const SETTLED_MS: u64 = 10_000;
const APART_MS: u64 = 180_000;
const APART_ROUGH_MS: u64 = 30_000;

/// What an alert is about.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Topic {
    Hurricane,
    TropicalStorm,
    Sandstorm,
    Storm,
    HeavyRain,
    Rain,
    LightRain,
    Heat,
    Fog,
    Morning,
    Moment,
    FullMoon,
    Temperature,
    RainEnding,
    Clearing,
    LongSpell,
    /// The weather of tomorrow, in the evening.
    Tomorrow,
    /// A storm or a hurricane that has become likely on one of the days that aren't sure.
    StormAhead,
    /// A day that was fine is a rainy one now, or the other way round.
    Changed,
    /// One of the mod's seasons begins.
    Season,
    /// The first cold front of a winter.
    ColdFront,
    /// How a season was that is over.
    Recap,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Alert {
    pub topic: Topic,
    pub title: String,
    pub words: String,
    pub icon: Icon,
}

/// One that was shown, and the in-game minute it was.
#[derive(Clone, Debug, PartialEq)]
pub struct Told {
    pub at: i64,
    pub alert: Alert,
}

/// Those that were shown since the game started, the newest first.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Past {
    pub told: Vec<Told>,
    /// One came since the player last looked at them.
    pub unseen: bool,
}

impl Past {
    /// More than there are in two days.
    const MOST: usize = 16;

    pub fn add(&mut self, at: i64, alert: Alert) {
        self.told.insert(0, Told { at, alert });
        self.told.truncate(Self::MOST);
        self.unseen = true;
    }

    /// What there is of them at `now`. (The clock went back with another save: those after it never were.)
    pub fn at(&mut self, now: i64) -> Past {
        self.told.retain(|t| t.at <= now + WENT_BACK);
        self.unseen &= !self.told.is_empty();
        self.clone()
    }
}

/// How rough weather is that is told as it comes, the least first.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Grade {
    Light,
    Rain,
    Heavy,
    Storm,
    Tropical,
    Hurricane,
}

impl Grade {
    const ALL: [Grade; 6] = [Grade::Light, Grade::Rain, Grade::Heavy, Grade::Storm, Grade::Tropical, Grade::Hurricane];

    fn of(sky: &Sky) -> Option<Grade> {
        Some(match (sky.kind, sky.wet()) {
            (Kind::Hurricane, _) => Grade::Hurricane,
            (Kind::TropicalStorm, _) => Grade::Tropical,
            _ if sky.is_stormy() => Grade::Storm,
            (_, Wet::Rain(r)) if r < 0.48 => Grade::Light,
            (_, Wet::Rain(r)) if r < 0.8 => Grade::Rain,
            (_, Wet::Rain(_)) => Grade::Heavy,
            _ => return None,
        })
    }

    const fn topic(self) -> Topic {
        match self {
            Grade::Light => Topic::LightRain,
            Grade::Rain => Topic::Rain,
            Grade::Heavy => Topic::HeavyRain,
            Grade::Storm => Topic::Storm,
            Grade::Tropical => Topic::TropicalStorm,
            Grade::Hurricane => Topic::Hurricane,
        }
    }
}

impl Topic {
    pub const ALL: [Topic; 22] = [
        Topic::Hurricane,
        Topic::TropicalStorm,
        Topic::Sandstorm,
        Topic::Storm,
        Topic::HeavyRain,
        Topic::Rain,
        Topic::LightRain,
        Topic::Heat,
        Topic::Fog,
        Topic::Morning,
        Topic::Moment,
        Topic::FullMoon,
        Topic::Temperature,
        Topic::RainEnding,
        Topic::Clearing,
        Topic::LongSpell,
        Topic::Tomorrow,
        Topic::StormAhead,
        Topic::Changed,
        Topic::Season,
        Topic::ColdFront,
        Topic::Recap,
    ];

    const fn wanted(self, s: &config::Alerts) -> bool {
        s.on && match self {
            Topic::Hurricane | Topic::TropicalStorm | Topic::Sandstorm => s.hurricanes,
            Topic::Storm => s.storms,
            Topic::HeavyRain => s.heavy_rain,
            Topic::Rain => s.rain,
            Topic::LightRain => s.light_rain,
            Topic::Heat => s.heat,
            Topic::Fog => s.fog,
            Topic::Morning => s.morning,
            Topic::Moment => s.moments,
            Topic::FullMoon => s.full_moon,
            Topic::Temperature => s.temperature,
            Topic::RainEnding => s.rain_ending,
            Topic::Clearing => s.clearing,
            Topic::LongSpell => s.long_spells,
            Topic::Tomorrow => s.tomorrow,
            Topic::StormAhead => s.storm_ahead,
            Topic::Changed => s.changed,
            Topic::Season | Topic::ColdFront | Topic::Recap => s.season,
        }
    }

    /// The picture is red: the player had better be somewhere safe.
    pub const fn is_danger(self) -> bool {
        matches!(self, Topic::Hurricane | Topic::TropicalStorm | Topic::Sandstorm)
    }
}

fn round(min: i64) -> i64 {
    (min + ROUND / 2).div_euclid(ROUND) * ROUND
}

/// Open sky, and no rain from it.
fn is_open(sky: &Sky) -> bool {
    sky.kind.has_open_sky() && sky.wet() == Wet::Dry
}

/// What counts for whole days of what was told, and of the days to come as the player knows them: it is kept when
/// the game starts again, or a save from less than a day before is loaded.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Kept {
    /// The in-game minute it was so.
    at: i64,
    heat_of: Option<i64>,
    morning_of: Option<i64>,
    evening_of: Option<i64>,
    ahead_of: Option<i64>,
    season_of: Option<i64>,
    front_of: Option<i64>,
    recap_of: Option<i64>,
    days: Vec<(i64, Sort)>,
    stormy: Vec<(i64, bool)>,
}

impl Kept {
    /// Whether anything was told since `old`. (The clock alone goes on all the time.)
    pub fn is_news(&self, old: &Kept) -> bool {
        Kept { at: old.at, ..self.clone() } != *old
    }

    /// As its file has it.
    pub fn to_text(&self) -> String {
        let mut text = String::from(
            "; Weather Evolved: which alerts it has told of whole days, so that they don't come again after a restart.\n\
             ; Written by the mod. Times are in-game minutes, and days are counted.\n",
        );
        let mut line = |key: &str, value: String| text += &format!("{key} = {value}\n");
        line("at", self.at.to_string());
        let days = [("heat", self.heat_of), ("morning", self.morning_of), ("evening", self.evening_of), ("ahead", self.ahead_of)];
        let seasons = [("season", self.season_of), ("front", self.front_of), ("recap", self.recap_of)];
        for (key, of) in days.into_iter().chain(seasons) {
            of.into_iter().for_each(|of| line(key, of.to_string()));
        }
        self.days.iter().for_each(|(day, sort)| line("day", format!("{day} {sort:?}")));
        self.stormy.iter().for_each(|(day, rough)| line("storm", format!("{day} {}", if *rough { "hurricane" } else { "storm" })));
        text
    }

    /// `None` for a file that isn't one. What can't be read in it is left out.
    pub fn parse(text: &str) -> Option<Kept> {
        /// More of them than there are.
        const MOST: usize = 16;
        let mut kept = Kept::default();
        let mut at = None;
        for (key, value) in text.lines().filter(|l| !l.starts_with(';')).filter_map(|l| l.split_once('=')) {
            let mut words = value.split_whitespace();
            // (Within what the clock can be, so that no reckoning with it goes over.)
            let Some(n) = words.next().and_then(|w| w.parse::<i64>().ok()).filter(|n| n.unsigned_abs() < 1 << 40) else { continue };
            let what = words.next().unwrap_or("");
            match key.trim() {
                "at" => at = Some(n),
                "heat" => kept.heat_of = Some(n),
                "morning" => kept.morning_of = Some(n),
                "evening" => kept.evening_of = Some(n),
                "ahead" => kept.ahead_of = Some(n),
                "front" => kept.front_of = Some(n),
                "recap" => kept.recap_of = Some(n),
                // (Up to e43e6ab it was a day and its season.)
                "season" if what.is_empty() => kept.season_of = Some(n),
                "day" if kept.days.len() < MOST => kept.days.extend(Sort::ALL.into_iter().find(|s| format!("{s:?}") == what).map(|s| (n, s))),
                "storm" if kept.stormy.len() < MOST => kept.stormy.push((n, what == "hurricane")),
                _ => {}
            }
        }
        Some(Kept { at: at?, ..kept })
    }
}

/// What was told, and what the weather was, by the in-game minute.
#[derive(Debug, Default)]
pub struct Alerts {
    settings: config::Alerts,
    /// To be taken over at the next look, if it is of about the same time.
    kept: Option<Kept>,
    /// Since when (real ms) the weather is the mod's, and when the last one was shown, about what.
    settled: Option<u64>,
    last: Option<(u64, Topic)>,
    /// The clock at the last look.
    seen: Option<i64>,
    /// Until when there was weather at least as rough as each grade, from when to when the player was told
    /// of some, and until when they were told of it a second time.
    was: [Option<i64>; 6],
    told: Vec<(Grade, i64, i64)>,
    warned: [Option<i64>; 6],
    /// The same for fog.
    fog: Option<i64>,
    /// The end of the sandstorm last told of or seen, and of the one told of a second time.
    dust: Option<i64>,
    dust_soon: Option<i64>,
    /// The days whose heat and whose weather in a line were told, and the one that was slept into.
    heat_of: Option<i64>,
    morning_of: Option<i64>,
    woke: Option<i64>,
    /// The best moments told of, and when each one was to begin.
    moments: Vec<(What, i64)>,
    /// The last sudden change of temperature told of, and by how much.
    jump: Option<(i64, f32)>,
    /// Since when it rains, and since when there is no open sky; `None` while that isn't so.
    rains: Option<i64>,
    murky: Option<i64>,
    /// The ends of that, and the long spell, last told of.
    dry: Option<i64>,
    open: Option<i64>,
    spell: Option<i64>,
    /// The day whose evening told of tomorrow, and the one on which the days ahead were last told of.
    evening_of: Option<i64>,
    ahead_of: Option<i64>,
    /// The season whose beginning was last told of, by its number.
    season_of: Option<i64>,
    /// The winter whose first cold front was told of, by its number.
    front_of: Option<i64>,
    /// The season on whose first day the one before was told of, by its number.
    recap_of: Option<i64>,
    /// What the days to come were like as the player knows them, by the midnight each begins at, and those told
    /// of with a storm, or with a hurricane.
    days: Vec<(i64, Sort)>,
    stormy: Vec<(i64, bool)>,
    /// How often those were drawn anew for other settings.
    retuned: u32,
}

/// Whether `min` is after what is known, by enough to be told of.
fn is_new(known: Option<i64>, min: i64) -> bool {
    known.is_none_or(|known| min > known + AGAIN)
}

impl Alerts {
    pub fn new(settings: config::Alerts) -> Self {
        Alerts { settings, ..Default::default() }
    }

    /// Whether there are any.
    pub fn on(&self) -> bool {
        self.settings.on
    }

    /// The player has changed which ones there are.
    pub fn set(&mut self, settings: config::Alerts) {
        if settings.on && !self.settings.on {
            // (It hasn't looked for a while: the clock has gone on, and nobody has slept.)
            *self = Alerts { last: self.last, kept: self.kept(), retuned: self.retuned, ..Alerts::new(settings) };
        }
        if settings.changed && !self.settings.changed {
            self.days.clear();
            self.kept.iter_mut().for_each(|kept| kept.days.clear());
        }
        self.settings = settings;
    }

    /// What is to last over a restart. `None` until there is any.
    pub fn kept(&self) -> Option<Kept> {
        let (days, stormy) = (self.days.clone(), self.stormy.clone());
        let Alerts { heat_of, morning_of, evening_of, ahead_of, season_of, front_of, recap_of, .. } = *self;
        self.kept.clone().or(self.seen.map(|at| Kept { at, heat_of, morning_of, evening_of, ahead_of, season_of, front_of, recap_of, days, stormy }))
    }

    /// Goes on from there at the first look.
    pub fn recall(&mut self, kept: Kept) {
        self.kept = Some(kept);
    }

    /// Takes over what was kept, of days only if the clock doesn't say that it is of another time: a save from long
    /// before, or from days later, whose days have other weathers. The season goes on over any save.
    fn take_over(&mut self, now: i64) {
        let Some(kept) = self.kept.take() else { return };
        (self.season_of, self.front_of, self.recap_of) = (kept.season_of, kept.front_of, kept.recap_of);
        if (-DAY..=MOST_ON).contains(&(now - kept.at)) {
            (self.heat_of, self.morning_of, self.evening_of, self.ahead_of) = (kept.heat_of, kept.morning_of, kept.evening_of, kept.ahead_of);
            (self.days, self.stormy) = (kept.days, kept.stormy);
        }
    }

    /// All that comes was drawn anew: what was told of it doesn't count any more.
    pub fn forget(&mut self) {
        *self = Alerts {
            settled: self.settled,
            last: self.last,
            seen: self.seen,
            was: self.was,
            woke: self.woke,
            rains: self.rains,
            murky: self.murky,
            season_of: self.season_of,
            front_of: self.front_of,
            recap_of: self.recap_of,
            retuned: self.retuned,
            ..Alerts::new(self.settings)
        };
    }

    /// Looks at what comes: the alert to show now, if any. `free`: one can be shown now. It is told then,
    /// so it isn't an alert again.
    pub fn look(&mut self, r: &Report, now_ms: u64, free: bool) -> Option<Alert> {
        if r.whose != Whose::Mod || r.spans.is_empty() || r.astray {
            self.settled = None;
            return None;
        }
        if self.seen.is_some_and(|seen| r.now < seen - WENT_BACK) {
            *self = Alerts { last: self.last, kept: self.kept(), retuned: self.retuned, ..Alerts::new(self.settings) };
        }
        if self.seen.is_some_and(|seen| r.now > seen + MOST_ON) {
            // (The plan goes on at the next such time of day then, whatever the date.)
            self.days.clear();
            self.stormy.clear();
        }
        self.take_over(r.now);
        if std::mem::replace(&mut self.retuned, r.retuned) != r.retuned {
            // (The days that aren't sure go by other settings now: that is no news. So it is after a restart.)
            self.days.clear();
        }
        let settled = *self.settled.get_or_insert(now_ms);
        self.see(r);
        if !free || now_ms.saturating_sub(settled) < SETTLED_MS {
            return None;
        }
        let since = self.last.map_or(u64::MAX, |(ms, _)| now_ms.saturating_sub(ms));
        let after_morning = self.last.is_some_and(|(_, topic)| topic == Topic::Morning);
        if since < APART_ROUGH_MS {
            return None;
        }
        let calm = since >= APART_MS || after_morning;
        let alert = self
            .second_warning(r)
            .or_else(|| self.coming(r, |g| g >= Grade::Storm))
            .or_else(|| self.sandstorm(r))
            .or_else(|| if calm { self.morning(r) } else { None })
            .or_else(|| if calm { self.coming(r, |g| g < Grade::Storm) } else { None })
            .or_else(|| if calm { self.heat(r) } else { None })
            .or_else(|| if calm { self.fog(r) } else { None })
            .or_else(|| if calm { self.moment(r) } else { None })
            .or_else(|| if calm { self.long_spell(r) } else { None })
            .or_else(|| if calm { self.clearing(r) } else { None })
            .or_else(|| if calm { self.rain_ending(r) } else { None })
            .or_else(|| if calm { self.sudden(r) } else { None })
            // (These can wait.)
            .or_else(|| if calm { self.season(r) } else { None })
            .or_else(|| if calm { self.cold_front(r) } else { None })
            .or_else(|| if calm { self.recap(r) } else { None })
            .or_else(|| if calm { self.evening(r) } else { None })
            .or_else(|| if since >= APART_MS { self.days_ahead(r) } else { None })?;
        self.last = Some((now_ms, alert.topic));
        Some(alert)
    }

    /// One alert of each kind that there can be of this weather, whatever was told: for a look at them.
    pub fn samples(r: &Report) -> Vec<Alert> {
        let l = r.language;
        let at = |hours: i64| r.time(round(r.now + hours * HOUR));
        let night = r.night(r.now);
        let sample = |topic, words: String, icon| Alert { topic, title: title(topic, r).into(), words, icon };
        let from_until = || l.from_until(&at(1), &at(4));
        let mut all = vec![
            sample(Topic::Hurricane, l.from_until(&at(8), &at(11)), Icon::Hurricane),
            sample(Topic::Hurricane, l.take_cover(&at(1)), Icon::Hurricane),
            sample(Topic::TropicalStorm, l.around(&at(1)), Icon::Storm),
            sample(Topic::Sandstorm, l.from_until(&at(8), &at(11)), Icon::Sandstorm),
            sample(Topic::Sandstorm, l.take_cover(&at(1)), Icon::Sandstorm),
            sample(Topic::Storm, from_until(), Icon::Storm),
            sample(Topic::HeavyRain, from_until(), Icon::Rain),
            sample(Topic::Rain, from_until(), Icon::Rain),
            sample(Topic::LightRain, from_until(), Icon::CloudRain),
            sample(Topic::Heat, l.degrees(if r.metric { 34 } else { 93 }, Some(&at(2))), Icon::Sun),
            sample(Topic::Fog, from_until(), Icon::Mist),
            sample(Topic::RainEnding, l.around(&at(1)), if night { Icon::MoonCloud } else { Icon::SunCloud }),
            sample(Topic::Clearing, l.sky_from(night, &at(1)), if night { Icon::Moon } else { Icon::Sun }),
        ];
        let long = [(SpellKind::LongRainy, Icon::Rain), (SpellKind::LongGrey, Icon::Overcast), (SpellKind::LongSunny, Icon::Sun)];
        all.extend(long.map(|(spell, icon)| Alert { title: days_of(spell, r).into(), ..sample(Topic::LongSpell, l.around(&at(1)), icon) }));
        if let Some(sky) = r.sky.clone().or_else(|| r.spans.first()?.sky.clone()) {
            for what in What::ALL.into_iter().filter(|w| !matches!(w, What::Drive | What::FullMoon)) {
                let m = Moment { what, from: round(r.now + HOUR), to: round(r.now + 4 * HOUR), sky: sky.clone(), other: None };
                all.push(Alert { title: m.title(r).into(), ..sample(Topic::Moment, m.when(r), m.icon()) });
            }
        }
        all.push(sample(Topic::FullMoon, from_until(), Icon::FullMoon));
        all.push(sample(Topic::Temperature, l.degrees(if r.metric { 23 } else { 73 }, Some(&at(1))), Icon::Clouds));
        let day = r.weekday(r.tomorrow() + 2 * DAY);
        all.push(sample(Topic::StormAhead, l.likely(&day, 0.6), Icon::Storm));
        all.push(Alert { title: l.say("Hurricane possible", "Uragano possibile").into(), ..sample(Topic::StormAhead, l.likely(&day, 0.3), Icon::Hurricane) });
        all.push(sample(Topic::Changed, l.day_is(&day, Sort::Rain), Icon::Rain));
        all.extend(Season::ALL.map(|season| begins(season, r)));
        all.push(first_front(r));
        all.push(match &r.recap {
            Some(recap) => is_over(recap, l),
            None => sample(Topic::Recap, l.few_days_of((0, 7), (3, 4)), Icon::Season(Season::Summer)),
        });
        let evening = day_in_a_line(r, r.tomorrow() + UP.0, r.tomorrow() + UP.1);
        all.extend(evening.map(|(words, warm, icon)| Alert { title: l.tomorrow(warm), ..sample(Topic::Tomorrow, words, icon) }));
        all.insert(11, today(r, r.now + 14 * HOUR).unwrap_or_else(|| sample(Topic::Morning, String::new(), Icon::SunCloud)));
        all
    }

    /// Takes in the weather there is.
    fn see(&mut self, r: &Report) {
        let slept = self.seen.is_some_and(|seen| r.now - seen >= SLEPT);
        if slept {
            self.woke = Some(r.now.div_euclid(DAY));
        }
        self.seen = Some(r.now);
        let Some(sky) = r.at(r.now) else { return };
        if let Some(grade) = Grade::of(sky) {
            self.was[..=grade as usize].fill(Some(r.now));
        }
        self.told.retain(|(.., to)| *to > r.now - DAY);
        if sky.kind == Kind::Fog {
            self.fog = self.fog.max(Some(r.now));
        }
        if sky.is_sandstorm() {
            self.dust = self.dust.max(Some(r.now));
        }
        self.see_days(r);
        self.rains = if sky.rains() { self.rains.or(Some(r.now)) } else { None };
        self.murky = if is_open(sky) { None } else { self.murky.or(Some(r.now)) };
    }

    /// Weather at least as rough as this that comes then is one the player doesn't know of.
    fn is_news(&self, r: &Report, grade: Grade, from: i64) -> bool {
        // (What is on now is known to its end: a tropical storm is told hours before, and may come back before that.)
        let on = r.until(r.end).filter(|(_, to, ..)| *to > r.now).take_while(|(.., s)| Grade::of(s) >= Some(grade));
        let end = on.last().map(|(_, to, ..)| to).filter(|_| r.at(r.now).is_some());
        let was = self.was[grade as usize].max(end);
        let told = |&(of, start, end): &(Grade, i64, i64)| of == grade && (start - WORSE_SOON..=end + AGAIN).contains(&from);
        is_new(was, from) && !self.told.iter().any(told)
    }

    /// The first span ahead of which `is` is so, that comes within so many minutes and was not there
    /// just before it: from when to when it is so without a break, and its sky.
    fn next<'a>(&self, r: &'a Report, within: i64, is: impl Fn(&Sky) -> bool) -> Option<(i64, i64, &'a Sky)> {
        let mut found: Option<(i64, i64, &Sky)> = None;
        let mut before = r.at(r.now).is_some_and(&is);
        for (from, to, _, sky) in r.until(r.end) {
            match (&mut found, is(sky)) {
                (Some(f), true) if f.1 == from => f.1 = to,
                (Some(_), _) => break,
                (None, true) if !before && from > r.now => {
                    if from > r.now + within {
                        return None;
                    }
                    found = Some((from, to, sky));
                }
                (None, so) => before = so,
            }
        }
        found
    }

    /// Rough weather that was told hours before is all but there.
    fn second_warning(&mut self, r: &Report) -> Option<Alert> {
        for grade in [Grade::Hurricane, Grade::Tropical] {
            let Some((from, to, sky)) = self.next(r, BEFORE, |s| Grade::of(s) == Some(grade)) else { continue };
            // (Only a second one: without the first, that comes now.)
            let told = self.told.iter().any(|&(of, start, end)| of == grade && (start - BEFORE..=end).contains(&from));
            if !grade.topic().wanted(&self.settings) || !told || !is_new(self.warned[grade as usize], from) {
                continue;
            }
            self.warned[grade as usize] = Some(to);
            let at = r.time(round(from));
            let words = if grade == Grade::Hurricane { r.language.take_cover(&at) } else { r.language.around(&at) };
            return Some(alert(grade.topic(), r, words, from, sky));
        }
        None
    }

    /// The roughest weather that comes soon and isn't known, of those grades.
    fn coming(&mut self, r: &Report, of: impl Fn(Grade) -> bool) -> Option<Alert> {
        let next = |a: &Alerts, grade: Grade, within: i64| {
            let there = a.next(r, within, |s| Grade::of(s) >= Some(grade))?;
            // (Its start is no rougher: that would be another's.)
            (Grade::of(there.2) == Some(grade) && a.is_news(r, grade, there.0)).then_some(there)
        };
        let (grade, (from, to, sky)) = Grade::ALL.into_iter().rev().filter(|&g| of(g) && g.topic().wanted(&self.settings)).find_map(|grade| {
            let before = if grade.topic().is_danger() { LONG_BEFORE } else { BEFORE };
            // Some that is worse than what comes first, and right behind it.
            let first = Grade::ALL.into_iter().filter(|&g| g < grade && g.topic().wanted(&self.settings)).find_map(|g| next(self, g, before));
            let behind = first.map_or(0, |f| f.0 - r.now + WORSE_SOON);
            Some((grade, next(self, grade, before.max(behind))?))
        })?;
        // What is rougher and comes with it is known only by its own alert.
        let end = |least: Grade| {
            let on = r.until(r.end).filter(|(a, ..)| *a >= from).take_while(|(.., s)| Grade::of(s) >= Some(least));
            on.last().map_or(from, |(_, to, ..)| to)
        };
        for least in Grade::ALL.into_iter().filter(|&g| g <= grade) {
            self.told.push((least, from, end(least)));
        }
        if grade.topic().is_danger() && from <= r.now + BEFORE {
            self.warned[grade as usize] = Some(to);
        }
        Some(alert(grade.topic(), r, from_until(r, from, to), from, sky))
    }

    /// A sandstorm: hours before it, and again when it is all but there.
    fn sandstorm(&mut self, r: &Report) -> Option<Alert> {
        let (from, to, sky) = self.next(r, LONG_BEFORE, Sky::is_sandstorm).filter(|_| Topic::Sandstorm.wanted(&self.settings))?;
        let soon = from <= r.now + BEFORE;
        let words = if is_new(self.dust, from) {
            from_until(r, from, to)
        } else if soon && is_new(self.dust_soon, from) {
            r.language.take_cover(&r.time(round(from)))
        } else {
            return None;
        };
        self.dust = Some(to);
        if soon {
            self.dust_soon = Some(to);
        }
        Some(alert(Topic::Sandstorm, r, words, from, sky))
    }

    /// The day's weather in a line: on waking up, or at breakfast.
    fn morning(&mut self, r: &Report) -> Option<Alert> {
        let (day, of_day) = (r.now.div_euclid(DAY), r.now.rem_euclid(DAY));
        let up = BREAKFAST.contains(&of_day) || self.woke == Some(day) && (DAWN..LATE).contains(&of_day);
        if !Topic::Morning.wanted(&self.settings) || !up || self.morning_of >= Some(day) {
            return None;
        }
        self.morning_of = Some(day);
        today(r, day * DAY + EVENING)
    }

    fn heat(&mut self, r: &Report) -> Option<Alert> {
        let day = r.now.div_euclid(DAY);
        if !Topic::Heat.wanted(&self.settings) || self.heat_of >= Some(day) {
            return None;
        }
        let from = self.settings.heat_from as f32;
        let from = if r.metric { from } else { from * 1.8 + 32.0 };
        let mut hot = degrees(r, r.now, day * DAY + EVENING).filter(|(_, t)| *t >= from);
        let first = hot.next().filter(|(min, _)| *min <= r.now + HEAT_BEFORE)?;
        // (The first of the hottest.)
        let (at, top) = hot.fold(first, |top, t| if t.1 > top.1 { t } else { top });
        self.heat_of = Some(day);
        let when = r.time(round(at));
        let words = r.language.degrees(top.round() as i32, Some(&when).filter(|_| at > r.now + 2 * ROUND));
        Some(Alert { icon: Icon::Sun, ..alert(Topic::Heat, r, words, at, r.at(at)?) })
    }

    /// Fog, by the name of the moment that begins with it if that is one of the rare ones.
    fn fog(&mut self, r: &Report) -> Option<Alert> {
        let (from, to, sky) = self.next(r, BEFORE, |s| s.kind == Kind::Fog).filter(|_| Topic::Fog.wanted(&self.settings))?;
        if !is_new(self.fog, from) {
            return None;
        }
        self.fog = Some(to);
        let usual = alert(Topic::Fog, r, from_until(r, from, to), from, sky);
        let rare = |m: &Moment| matches!(m.what, What::SeaDawn | What::Lost) && (0..=WORSE_SOON).contains(&(m.from - from));
        let Some(m) = Some(r).filter(|_| Topic::Moment.wanted(&self.settings)).and_then(|r| r.moments().into_iter().find(rare)) else {
            return Some(usual);
        };
        self.moments.push((m.what, m.from));
        Some(Alert { title: m.title(r).into(), words: m.when(r), icon: m.icon(), ..usual })
    }

    /// Whether the player was told of the weather that begins about then: rain, a storm or fog.
    fn is_told(&self, from: i64) -> bool {
        self.told.iter().any(|(_, start, _)| (start - from).abs() <= WORSE_SOON)
    }

    /// One of the best moments, as the app's page has them: of a day's the most special ones, and the full moon
    /// besides.
    fn moment(&mut self, r: &Report) -> Option<Alert> {
        let (any, moon) = (Topic::Moment.wanted(&self.settings), Topic::FullMoon.wanted(&self.settings));
        if !any && !moon {
            return None;
        }
        self.moments.retain(|(_, from)| (from - r.now).abs() < DAY);
        let day = |min: i64| min.div_euclid(DAY);
        let is_full = |m: &Moment| m.what == What::FullMoon;
        // (Hours for a drive come on most days, and the morning's line tells of them.)
        let told_of = |m: &Moment| if m.what == What::FullMoon { moon } else { any && m.what != What::Drive };
        let all: Vec<Moment> = r.moments().into_iter().filter(|m| m.from > r.now && told_of(m) && !self.is_known(r, m)).collect();
        let m = all.iter().filter(|m| m.from <= r.now + JUST_BEFORE).find(|m| {
            let told = self.moments.iter().filter(|(what, from)| *what != What::FullMoon && day(*from) == day(m.from)).count();
            let better = all.iter().filter(|o| day(o.from) == day(m.from) && o.what > m.what && !is_full(o)).count();
            is_full(m) || told + better < MOST_MOMENTS
        })?;
        self.moments.push((m.what, m.from));
        if m.what == What::Lightning {
            self.told.push((Grade::Storm, m.from, m.to));
        }
        if matches!(m.what, What::After | What::Between | What::Perfect | What::Beach | What::Stars | What::FullMoon) {
            // (That the rain ends, or the sky opens, isn't told a second time.)
            (self.open, self.dry) = (Some(m.from), self.dry.max(Some(m.from)));
        }
        let (topic, title, icon) = match is_full(m) {
            true => (Topic::FullMoon, title(Topic::FullMoon, r), Icon::FullMoon),
            false => (Topic::Moment, m.title(r), m.icon()),
        };
        Some(Alert { topic, title: title.into(), words: m.when(r), icon })
    }

    /// Whether the player knows of a moment to come, or will by the alert of its weather: a lightning show is the
    /// storm that is told, and so is the calm before it; fog at dawn is the fog (the rare ones are news if it came hours before); and
    /// the rain, its end, the sky that opens and the cooler evening may have been told as that.
    fn is_known(&self, r: &Report, m: &Moment) -> bool {
        let told = self.moments.iter().any(|(what, from)| *what == m.what && (from - m.from).abs() < MOMENT_AGAIN);
        let before = r.at(m.from - 1);
        // (The page has a storm that goes on over midnight on both days.)
        let goes_on = m.what == What::Lightning && before.is_some_and(Sky::is_stormy);
        let grade = Grade::of(&m.sky).filter(|g| before.is_some_and(|s| Grade::of(s) < Some(*g)));
        let fog = m.sky.kind == Kind::Fog && before.is_some_and(|s| s.kind != Kind::Fog) && Topic::Fog.wanted(&self.settings);
        let fog = fog || matches!(m.what, What::Dawn | What::Moody) && self.fog.is_some_and(|until| until >= m.from);
        let opens = matches!(m.what, What::After | What::Between) && !(is_new(self.open, m.from) && is_new(self.dry, m.from));
        let calm = m.what == What::Calm
            && match m.other {
                Some(Kind::Hurricane | Kind::TropicalStorm) => Topic::Hurricane,
                _ => Topic::Storm,
            }
            .wanted(&self.settings);
        let cools = m.what == What::Walk && self.jump.is_some_and(|(from, by)| by < 0.0 && (from - m.from).abs() <= COOLS);
        let rains = m.what == What::Cosy && self.told.iter().any(|(_, from, to)| (*from..*to).contains(&m.from));
        told || goes_on || fog || opens || calm || cools || rains || self.is_told(m.from) || grade.is_some_and(|g| g.topic().wanted(&self.settings))
    }

    /// Tomorrow's weather in a line, in the evening.
    fn evening(&mut self, r: &Report) -> Option<Alert> {
        let (day, of_day) = (r.now.div_euclid(DAY), r.now.rem_euclid(DAY));
        if !Topic::Tomorrow.wanted(&self.settings) || !TOMORROW.contains(&of_day) || self.evening_of >= Some(day) {
            return None;
        }
        self.evening_of = Some(day);
        let (words, warm, icon) = day_in_a_line(r, r.tomorrow() + UP.0, r.tomorrow() + UP.1)?;
        Some(Alert { topic: Topic::Tomorrow, title: r.language.tomorrow(warm), words, icon })
    }

    /// A new season, on its first day.
    fn season(&mut self, r: &Report) -> Option<Alert> {
        let now = r.season(r.now).filter(|now| now.day() == 1 && Topic::Season.wanted(&self.settings))?;
        if !(DAWN..EVENING).contains(&r.now.rem_euclid(DAY)) || self.season_of == Some(now.number) {
            return None;
        }
        self.season_of = Some(now.number);
        Some(begins(now.season(), r))
    }

    /// The first cold front of a winter: some hours before it comes, or while it goes through.
    fn cold_front(&mut self, r: &Report) -> Option<Alert> {
        if !Topic::ColdFront.wanted(&self.settings) || !(DAWN..EVENING).contains(&r.now.rem_euclid(DAY)) {
            return None;
        }
        let (from, winter, _) = r.cold_front()?;
        if from > r.now + LONG_BEFORE || self.front_of == Some(winter) {
            return None;
        }
        self.front_of = Some(winter);
        Some(first_front(r))
    }

    /// How the last season was, on the first day of the one after it, once that has begun and the day was told of.
    fn recap(&mut self, r: &Report) -> Option<Alert> {
        let (recap, now) = r.recap.as_ref().zip(r.season(r.now)).filter(|_| Topic::Recap.wanted(&self.settings))?;
        if now.day() != 1 || !(OVER..EVENING).contains(&r.now.rem_euclid(DAY)) || self.recap_of == Some(now.number) {
            return None;
        }
        self.recap_of = Some(now.number);
        Some(is_over(recap, r.language))
    }

    /// Takes in what the days to come are like now, where the player isn't told of a change.
    fn see_days(&mut self, r: &Report) {
        // (They may still be on their way to being drawn: a few seconds later the chances are there, too.)
        if r.later.iter().any(|d| d.chances.is_none()) {
            return;
        }
        let near = r.tomorrow() + CHANGES * DAY;
        self.days.retain(|(day, _)| *day > r.now);
        self.stormy.retain(|(day, _)| *day > r.now);
        for (day, sort, _) in days(r) {
            match self.days.iter_mut().find(|d| d.0 == day) {
                Some(known) if day >= near || is_fine(known.1).is_none_or(|was| is_fine(sort) == Some(was)) => known.1 = sort,
                Some(_) => {}
                None => self.days.push((day, sort)),
            }
        }
    }

    /// A storm that has become likely on a day to come, or else a day that isn't what it was.
    fn days_ahead(&mut self, r: &Report) -> Option<Alert> {
        let today = r.now.div_euclid(DAY);
        if self.ahead_of >= Some(today) || !DAYS_AHEAD.contains(&r.now.rem_euclid(DAY)) {
            return None;
        }
        if r.later.iter().any(|d| d.chances.is_none()) {
            return None;
        }
        let l = r.language;
        let of = |day: i64| if day == r.tomorrow() { l.say("Tomorrow", "Domani").to_string() } else { r.weekday(day) };
        let days: Vec<_> = days(r).collect();
        let (ahead, changed) = (Topic::StormAhead.wanted(&self.settings), Topic::Changed.wanted(&self.settings));
        for (day, sort, chances) in days.iter().filter(|_| ahead) {
            let Some(Chances { storm, hurricane, .. }) = *chances else { continue };
            let rough = hurricane >= LIKELY_HURRICANE;
            let known = self.stormy.iter().any(|(d, was_rough)| d == day && (*was_rough || !rough));
            if known || !rough && storm < LIKELY_STORM {
                continue;
            }
            self.stormy.push((*day, rough));
            self.now_known(*day, *sort);
            self.ahead_of = Some(today);
            let title = if rough { l.say("Hurricane possible", "Uragano possibile") } else { title(Topic::StormAhead, r) };
            let words = l.likely(&of(*day), if rough { hurricane } else { storm });
            return Some(Alert { topic: Topic::StormAhead, title: title.into(), words, icon: if rough { Icon::Hurricane } else { Icon::Storm } });
        }
        for (day, sort, chances) in days.into_iter().filter(|_| changed) {
            let Some(was) = self.days.iter().find(|d| d.0 == day).map(|d| d.1) else { continue };
            let (Some(fine), Some(was_fine)) = (is_fine(sort), is_fine(was)) else { continue };
            // (It isn't fine yet while a storm is likely.)
            if fine == was_fine || fine && chances.is_some_and(|c| c.storm >= LIKELY_STORM || c.hurricane >= LIKELY_HURRICANE) {
                continue;
            }
            self.now_known(day, sort);
            if fine {
                self.stormy.retain(|(d, _)| *d != day);
            } else if self.stormy.iter().any(|(d, _)| *d == day) {
                // (The player was told of a storm on it.)
                continue;
            } else if matches!(sort, Sort::Storms | Sort::Hurricane) {
                self.stormy.push((day, sort == Sort::Hurricane));
            }
            self.ahead_of = Some(today);
            let words = l.day_is(&of(day), sort);
            return Some(Alert { topic: Topic::Changed, title: title(Topic::Changed, r).into(), words, icon: sort.icon() });
        }
        None
    }

    fn now_known(&mut self, day: i64, sort: Sort) {
        self.days.iter_mut().filter(|d| d.0 == day).for_each(|d| d.1 = sort);
    }

    /// A weather that makes it a lot warmer or cooler, if nothing else was told of it.
    fn sudden(&mut self, r: &Report) -> Option<Alert> {
        if !Topic::Temperature.wanted(&self.settings) {
            return None;
        }
        let much = if r.metric { SUDDEN } else { SUDDEN * 1.8 };
        let (from, by) = r.jumps().take_while(|(from, _)| *from <= r.now + JUST_BEFORE).find(|(_, by)| by.abs() >= much)?;
        // (A day that gets very hot was told of as that.)
        let hot = by > 0.0 && self.heat_of == Some(from.div_euclid(DAY));
        let walk = by < 0.0 && self.moments.iter().any(|(what, at)| *what == What::Walk && (at - from).abs() <= COOLS);
        let fog = r.at(from).is_some_and(|sky| sky.kind == Kind::Fog) && self.fog.is_some_and(|until| until >= from);
        let dust = r.at(from).is_some_and(Sky::is_sandstorm) && self.dust.is_some_and(|until| until >= from);
        // (The sun has its hours whatever the weather does.)
        let by_the_sun = |what: &What| matches!(what, What::Sunrise | What::Sunset | What::SandSunset | What::Moonrise);
        let moments = self.moments.iter().filter(|(what, _)| !by_the_sun(what)).map(|(_, at)| *at);
        let part = [self.open, self.dry, self.spell].into_iter().flatten().chain(moments).any(|at| (at - from).abs() <= SAME_CHANGE);
        if hot || walk || fog || dust || part || self.is_told(from) || self.jump.is_some_and(|(last, _)| from < last + SUDDEN_AGAIN) {
            return None;
        }
        self.jump = Some((from, by));
        let words = r.language.degrees(r.warmth(from + 15)?.round() as i32, Some(&r.time(round(from))));
        Some(Alert { title: much_warmer(by > 0.0, r).into(), ..alert(Topic::Temperature, r, words, from, r.at(from)?) })
    }

    fn long_spell(&mut self, r: &Report) -> Option<Alert> {
        if !Topic::LongSpell.wanted(&self.settings) {
            return None;
        }
        let spans = r.spans.windows(2).find(|s| s[1].from > r.now && s[1].spell != s[0].spell && s[1].spell.is_some_and(SpellKind::is_long))?;
        let (from, sky) = (spans[1].from, spans[1].sky.as_ref()?);
        if from > r.now + BEFORE || !is_new(self.spell, from) {
            return None;
        }
        self.spell = Some(from);
        let icon = match spans[1].spell? {
            SpellKind::LongRainy => Icon::Rain,
            SpellKind::LongGrey => Icon::Overcast,
            _ => sky.icon(r.night(from)),
        };
        let words = r.language.around(&r.time(round(from)));
        Some(Alert { title: days_of(spans[1].spell?, r).into(), icon, ..alert(Topic::LongSpell, r, words, from, sky) })
    }

    fn clearing(&mut self, r: &Report) -> Option<Alert> {
        let murky = self.murky.filter(|_| Topic::Clearing.wanted(&self.settings))?;
        let (from, to, sky) = self.next(r, JUST_BEFORE, is_open)?;
        if from - murky < MURKY || to - from < STAYS || !is_new(self.open, from) {
            return None;
        }
        // (The rain ends too: once is enough.)
        (self.open, self.dry) = (Some(from), self.dry.max(Some(from)));
        // (Not the sun when it is about to set.)
        let night = r.night(from + HOUR);
        let words = r.language.sky_from(night, &r.time(round(from)));
        Some(Alert { icon: sky.icon(night), ..alert(Topic::Clearing, r, words, from, sky) })
    }

    fn rain_ending(&mut self, r: &Report) -> Option<Alert> {
        let rains = self.rains.filter(|_| Topic::RainEnding.wanted(&self.settings))?;
        let (from, to, sky) = self.next(r, JUST_BEFORE, |s| !s.rains())?;
        if from - rains < RAINED || to - from < STAYS || !is_new(self.dry, from) {
            return None;
        }
        self.dry = Some(from);
        Some(alert(Topic::RainEnding, r, r.language.around(&r.time(round(from))), from, sky))
    }
}

/// How warm it is, every few minutes, as far as that is known.
fn degrees(r: &Report, from: i64, to: i64) -> impl Iterator<Item = (i64, f32)> {
    let known = move |min: i64| match r.at(min)?.heat? {
        Heat::ByHour(by) => Some((min, by.at(min))),
        Heat::Now(_) => None,
    };
    // (At the same times whenever it is asked, or its peak would come and go by a few minutes.)
    let next = (from + ROUND - 1).div_euclid(ROUND);
    std::iter::once(from).chain((next..=to.div_euclid(ROUND)).map(|i| i * ROUND)).filter_map(known)
}

/// When it comes and goes: "From 17:00 to 19:30". Where the end is far, or not known, "Around 17:00".
fn from_until(r: &Report, from: i64, to: i64) -> String {
    let (l, start, end) = (r.language, r.time(round(from)), r.time(round(to)));
    if to >= r.end || to - from >= DAY / 2 || round(from) == round(to) {
        l.around(&start)
    } else if from < r.now + ROUND {
        l.until(&end)
    } else {
        l.from_until(&start, &end)
    }
}

/// Today's weather from now on, in a line.
fn today(r: &Report, to: i64) -> Option<Alert> {
    let (words, warm, icon) = day_in_a_line(r, r.now, to)?;
    Some(Alert { topic: Topic::Morning, title: r.language.today(warm), words, icon })
}

/// A season begins, and what it is like.
fn begins(season: Season, r: &Report) -> Alert {
    let l = r.language;
    let words = match season {
        Season::Winter => l.say("Cool, mostly clear skies", "Fresco, cieli sereni"),
        Season::Spring => l.say("Mild, scattered showers", "Mite, rovesci sparsi"),
        Season::Summer => l.say("Hot, scattered storms", "Caldo, temporali sparsi"),
        Season::Autumn => l.say("Cloudy, prolonged rain", "Nubi, piogge prolungate"),
    };
    Alert { topic: Topic::Season, title: l.season_begins(season).into(), words: words.into(), icon: Icon::Season(season) }
}

fn is_over(recap: &Recap, l: Language) -> Alert {
    Alert { topic: Topic::Recap, title: l.season_is_over(recap.season).into(), words: recap.short_line(l), icon: Icon::Season(recap.season) }
}

fn first_front(r: &Report) -> Alert {
    let l = r.language;
    let (mut rains, mut storms) = (false, false);
    r.cold_front().into_iter().flat_map(|front| front.2).for_each(|sky| (rains, storms) = (rains || sky.rains(), storms || sky.is_stormy()));
    let words = match (storms, rains) {
        (true, _) => l.say("Storms, then clear skies", "Temporali, poi sereno"),
        (_, true) => l.say("Rain, then clear skies", "Pioggia, poi sereno"),
        // (About one in six has only clouds.)
        _ => l.say("Clouds, then clear skies", "Nuvole, poi sereno"),
    };
    Alert { topic: Topic::ColdFront, title: title(Topic::ColdFront, r).into(), words: words.into(), icon: Icon::Season(Season::Winter) }
}

/// Tomorrow, and the days behind it: the midnight each begins at, what it is like, and the chances of one that
/// isn't sure.
fn days(r: &Report) -> impl Iterator<Item = (i64, Sort, Option<Chances>)> {
    let day = r.tomorrow();
    let sort = Sort::most_of(r.within(day + UP.0, day + UP.1)).map(|(sort, _)| (day, sort, None));
    sort.into_iter().chain(r.later.iter().map(|d| (d.from, d.sort, d.chances)))
}

/// Good weather, or bad; `None` for what is neither.
fn is_fine(sort: Sort) -> Option<bool> {
    match sort {
        Sort::Sun | Sort::Clouds => Some(true),
        Sort::Overcast | Sort::Mist | Sort::Sandstorm => None,
        Sort::Drizzle | Sort::Rain | Sort::Storms | Sort::Hurricane => Some(false),
    }
}

/// The weather of these hours in a few words, its degrees, and its picture.
fn day_in_a_line(r: &Report, from: i64, to: i64) -> Option<(String, Option<(i32, i32)>, Icon)> {
    let words = r.short_words(from, to);
    let warm = degrees(r, from, to).map(|(_, t)| t.round() as i32);
    let warm = warm.fold(None, |all: Option<(i32, i32)>, t| Some(all.map_or((t, t), |(low, high)| (low.min(t), high.max(t)))));
    // The picture is of the weather there is most of.
    let mut long: Vec<(Icon, i64)> = Vec::new();
    for (a, b, sky) in r.within(from, to) {
        let (icon, long_it_is) = (sky.icon(false), b - a);
        match long.iter_mut().find(|(i, _)| *i == icon) {
            Some(known) => known.1 += long_it_is,
            None => long.push((icon, long_it_is)),
        }
    }
    let icon = long.iter().max_by_key(|(_, l)| *l)?.0;
    Some((words, warm, icon))
}

fn alert(topic: Topic, r: &Report, words: String, from: i64, sky: &Sky) -> Alert {
    Alert { topic, title: title(topic, r).into(), words, icon: sky.icon(r.night(from)) }
}

fn title(topic: Topic, r: &Report) -> &'static str {
    let l = r.language;
    match topic {
        Topic::Hurricane => l.say("Hurricane", "Uragano"),
        Topic::TropicalStorm => l.say("Tropical storm", "Tempesta tropicale"),
        Topic::Sandstorm => l.sandstorm(),
        Topic::Storm => l.say("Thunderstorm", "Temporale"),
        Topic::HeavyRain => l.say("Heavy rain", "Pioggia intensa"),
        Topic::Rain => l.say("Rain", "Pioggia"),
        Topic::LightRain => l.say("Light rain", "Pioggia leggera"),
        Topic::Heat => l.say("Extreme heat", "Caldo estremo"),
        Topic::Fog => l.say("Fog", "Nebbia"),
        Topic::Morning => l.say("Today", "Oggi"),
        Topic::Moment => l.say("Best moment", "Momento migliore"),
        Topic::FullMoon => l.moon(Phase::Full, None),
        Topic::Temperature => much_warmer(false, r),
        Topic::RainEnding => l.say("Rain ending", "Fine della pioggia"),
        Topic::Clearing => l.say("Clearing skies", "Schiarite"),
        Topic::LongSpell => l.say("Stable conditions", "Condizioni stabili"),
        Topic::Tomorrow => l.say("Tomorrow", "Domani"),
        Topic::StormAhead => l.say("Storms likely", "Temporali probabili"),
        Topic::Changed => l.say("Forecast updated", "Previsione aggiornata"),
        Topic::Season => l.say("A new season", "Nuova stagione"),
        Topic::ColdFront => l.say("First cold front", "Primo fronte freddo"),
        Topic::Recap => l.say("Season has ended", "Stagione terminata"),
    }
}

fn much_warmer(warmer: bool, r: &Report) -> &'static str {
    match warmer {
        true => r.language.say("Sharp temp. rise", "Forte rialzo termico"),
        false => r.language.say("Sharp temp. drop", "Forte calo termico"),
    }
}

fn days_of(spell: SpellKind, r: &Report) -> &'static str {
    match spell {
        SpellKind::LongRainy => r.language.say("Persistent rain", "Piogge persistenti"),
        SpellKind::LongGrey => r.language.say("Persistent cloud", "Nubi persistenti"),
        SpellKind::LongSunny => r.language.say("Persistent sunshine", "Sole persistente"),
        _ => title(Topic::LongSpell, r),
    }
}

#[cfg(test)]
mod tests {
    use super::super::recap::tests::{SUMMER, recap};
    use super::super::report::Span;
    use super::super::report::tests::{NOW, in_season, sky, with};
    use super::super::words::Language;
    use super::*;
    use crate::brain::joaat;
    use crate::heat::ByHour;
    use Kind::*;

    /// Those of rough weather and of the day, and those of all weather, as it comes.
    fn usual() -> config::Alerts {
        config::Alerts { temperature: false, rain_ending: false, clearing: false, long_spells: false, ..every() }
    }

    fn every() -> config::Alerts {
        config::Alerts { moments: false, full_moon: false, tomorrow: false, storm_ahead: false, changed: false, season: false, ..Default::default() }
    }

    type Shown = (i64, String, String);

    struct Player {
        alerts: Alerts,
        ms: u64,
        last: Option<Report>,
    }

    impl Player {
        fn new(settings: config::Alerts) -> Player {
            Player { alerts: Alerts::new(settings), ms: 0, last: None }
        }

        /// Plays on for these in-game minutes after 18:03, under these weathers, each from so many
        /// minutes after it on. What the phone shows, and when.
        fn play(&mut self, plan: &[(i64, Kind)], minutes: std::ops::Range<i64>) -> Vec<Shown> {
            let mut shown = Vec::new();
            for min in minutes {
                self.ms += 5_000;
                let mut r = at(plan, min);
                self.last.iter().for_each(|last| r.remember(last, 0));
                if let Some(a) = self.alerts.look(&r, self.ms, true) {
                    shown.push((min, a.title, a.words));
                }
                self.last = Some(r);
            }
            shown
        }
    }

    /// What is told at such a minute.
    fn at(plan: &[(i64, Kind)], min: i64) -> Report {
        let mut r = with(plan);
        r.now = NOW + min;
        let gone = r.spans.iter().rposition(|s| s.from <= r.now).unwrap_or(0);
        r.spans.drain(..gone);
        r.spans[0].from = r.now;
        (r.sky, r.end) = (r.spans[0].sky.clone(), r.now + 2 * DAY);
        r
    }

    fn told(plan: &[(i64, Kind)], minutes: std::ops::Range<i64>) -> Vec<Shown> {
        Player::new(usual()).play(plan, minutes)
    }

    fn said(min: i64, title: &str, words: &str) -> Shown {
        (min, title.into(), words.into())
    }

    #[test]
    fn rain_is_told_an_hour_before_and_once() {
        let plan = [(0, Clouds), (200, Rain), (300, Clouds), (330, Rain), (400, Clouds), (700, Drizzle), (730, Overcast)];
        let want = [said(140, "Rain", "From 21:20 to 23:00"), said(640, "Light rain", "From 05:40 to 06:10")];
        assert_eq!(told(&plan, 0..720), want);
        // Not while it rains already, and not what is over by the time it could be told.
        assert_eq!(told(&[(0, Rain), (90, Drizzle), (150, Rain), (400, Rain)], 0..300), []);
        assert_eq!(told(&[(0, Clouds), (1, Rain)], 0..100), []);
    }

    #[test]
    fn worse_weather_is_told_though_it_rains() {
        let plan = [(0, Clouds), (100, Drizzle), (200, HeavyRain), (400, Thunderstorm), (520, Rain), (600, Clouds)];
        let want = [
            said(40, "Light rain", "From 19:40 to 04:00"),
            said(140, "Heavy rain", "From 21:20 to 02:40"),
            said(340, "Thunderstorm", "From 00:40 to 02:40"),
        ];
        assert_eq!(told(&plan, 0..510), want);
        // Right behind it, it is told in its place.
        let plan = [(0, Clouds), (100, Drizzle), (150, Thunderstorm), (300, Clouds)];
        assert_eq!(told(&plan, 0..300), [said(40, "Thunderstorm", "From 20:30 to 23:00")]);
        // With that one off, the rain is told.
        let mut p = Player::new(config::Alerts { storms: false, ..usual() });
        assert_eq!(p.play(&plan, 0..90), [said(40, "Light rain", "From 19:40 to 23:00")]);
    }

    #[test]
    fn a_hurricane_is_told_long_before_and_again() {
        let plan = [(0, Clouds), (500, Thunderstorm), (640, Hurricane), (800, Rain), (860, Clouds)];
        let want = [
            said(160, "Hurricane", "From 04:40 to 07:20"),
            said(440, "Thunderstorm", "From 02:20 to 07:20"),
            said(580, "Hurricane", "Take cover by 04:40"),
        ];
        assert_eq!(told(&plan, 0..750), want);
        // One that wasn't known of before is told once, and so is one that is there.
        let plan = [(0, Thunderstorm), (30, Hurricane), (200, Clouds)];
        assert_eq!(told(&plan, 0..200), [said(2, "Hurricane", "From 18:30 to 21:20")]);
        assert_eq!(told(&[(0, Hurricane), (200, Clouds)], 0..90), []);
    }

    #[test]
    fn a_storm_that_is_on_and_comes_back_soon_after_it_is_no_news() {
        // As Andrea had it, with a game started in the storm: 14:09, the storm until 20:00, and again at 21:52 for a while.
        let on = |back: i64, storm| [(0, storm), (351, Thunderstorm), (back, storm), (back + 160, ThunderLightning), (back + 300, Clouds)];
        for (storm, name) in [(TropicalStorm, "Tropical storm"), (Hurricane, "Hurricane")] {
            let titles = |back| told(&on(back, storm), 0..350).into_iter().filter(|t| t.1 == name).count();
            assert_eq!((titles(463), titles(351 + 119)), (0, 0), "{name}");
            // Hours after it, it is.
            assert_eq!(titles(351 + 180), 1, "{name}");
        }
    }

    #[test]
    fn the_day_is_told_at_breakfast_or_on_waking_up() {
        // 18:03 is minute 0, so 7:00 is 777.
        let plan = [(0, Clear), (780, Clouds), (1_100, Drizzle), (1_600, Clouds)];
        assert_eq!(told(&plan, 0..930), [said(777, "Today", "Cloudy, then drizzle")]);
        // Asleep from 22:03 to 6:00, and to 13:00.
        let mut p = Player::new(usual());
        assert_eq!(p.play(&plan, 0..240), []);
        assert_eq!(p.play(&plan, 717..930), [said(717, "Today", "Cloudy, then drizzle")]);
        let mut p = Player::new(usual());
        p.play(&plan, 0..240);
        assert_eq!(p.play(&plan, 1_137..1_140), [said(1_137, "Today", "Drizzle, then cloudy")]);
        // Not to 15:00.
        let mut p = Player::new(usual());
        p.play(&plan, 0..240);
        assert_eq!(p.play(&plan, 1_257..1_300), []);
    }

    #[test]
    fn heat_is_told_with_its_peak() {
        let warm = |r: &mut Report, name: &str| {
            let by = |fahrenheit| ByHour::new(joaat(name), None, 0, fahrenheit).map(Heat::ByHour);
            let heat = by(!r.metric);
            r.spans.iter_mut().for_each(|s| s.sky.as_mut().unwrap().heat = heat);
        };
        let mut told = Vec::new();
        for metric in [true, false] {
            let mut a = Alerts::new(config::Alerts { morning: false, ..every() });
            for min in 700..2_600 {
                let mut r = at(&[(0, Sunny)], min);
                r.metric = metric;
                warm(&mut r, if min < 1_700 { "am_sunny_su" } else { "am_clear" });
                told.extend(a.look(&r, min as u64 * 5_000, true).map(|a| (min, a.words, a.icon)));
            }
        }
        let [c, f] = &told[..] else { panic!("{told:?}") };
        assert_eq!((c.1.as_str(), f.1.as_str(), c.2), ("34° around 15:20", "93° around 15:20", Icon::Sun));
        assert_eq!(c.0, f.0);
        let from = (NOW + c.0 + HEAT_BEFORE).rem_euclid(DAY);
        assert!((11 * 60..12 * 60 + 30).contains(&from), "{from}");
    }

    #[test]
    fn the_end_of_bad_weather_is_told_where_it_is_wanted() {
        // Rain without open sky, then sun by day.
        let plan = [(0, Overcast), (600, Rain), (900, Clear), (1_200, Clouds)];
        let only = |s: config::Alerts| Player::new(config::Alerts { morning: false, rain: false, ..s }).play(&plan, 0..1_000);
        assert_eq!(only(every()), [said(855, "Clearing skies", "Sun from 09:00")]);
        assert_eq!(only(config::Alerts { clearing: false, ..every() }), [said(855, "Rain ending", "Around 09:00")]);
        assert_eq!(only(usual()), []);
        // A short break, or a short shower, is not worth it.
        assert_eq!(Player::new(every()).play(&[(0, Rain), (200, Overcast), (250, Rain)], 0..240), []);
        assert_eq!(Player::new(every()).play(&[(0, Clear), (100, Rain), (140, Clear)], 101..130), []);
    }

    #[test]
    fn fog_and_long_spells_are_told() {
        let plan = [(0, Clouds), (600, Fog), (750, Clouds)];
        assert_eq!(told(&plan, 0..760), [said(540, "Fog", "From 04:00 to 06:30")]);
        let mut a = Alerts::new(every());
        let mut r = at(&[(0, Clouds), (100, Overcast), (300, Clouds)], 50);
        r.spans[0].spell = Some(SpellKind::Mixed);
        r.spans[1..].iter_mut().for_each(|s| s.spell = Some(SpellKind::LongGrey));
        assert_eq!(a.look(&r, 0, true), None);
        let alert = a.look(&r, SETTLED_MS, true).unwrap();
        assert_eq!((alert.title.as_str(), alert.words.as_str(), alert.icon), ("Persistent cloud", "Around 19:40", Icon::Overcast));
        assert_eq!(a.look(&r, 1_000_000, true), None);
    }

    #[test]
    fn rare_fog_is_told_by_its_own_name() {
        use crate::brain::Sort::{Dense, Sea};
        // Fog from 23:03 on, for ten hours: of the first sort until 4:03, then of the second. (The sun rises at 6:50.)
        let told = |sorts: [Option<crate::brain::Sort>; 2], settings: config::Alerts| {
            let mut a = Alerts::new(settings);
            let of = |min| {
                let mut r = at(&[(0, Clouds), (300, Fog), (600, Fog), (900, Clouds)], min);
                r.spans.iter_mut().filter_map(|s| Some((s.from, s.sky.as_mut()?))).filter(|(_, sky)| sky.kind == Fog).for_each(|(from, sky)| {
                    sky.sorts[0] = sorts[(from >= NOW + 600) as usize];
                });
                r
            };
            (0..640).filter_map(|min| Some((min, a.look(&of(min), min as u64 * 5_000, true)?))).map(|(min, a)| (min, a.title, a.words)).collect::<Vec<_>>()
        };
        let only = config::Alerts { moments: true, morning: false, heat: false, ..usual() };
        let (fog, lost) = (said(240, "Fog", "From 23:00 to 09:00"), said(240, "Lost in the fog", "From 23:03 to 04:03"));
        let sea = said(602, "Sea fog at dawn", "From 04:50 to 08:50");
        assert_eq!(told([None, None], only), [fog.clone()]);
        assert_eq!(told([Some(Dense), None], only), [lost.clone()]);
        // Hours later the other one is news.
        assert_eq!(told([Some(Dense), Some(Sea)], only), [lost, sea.clone()]);
        assert_eq!(told([None, Some(Sea)], only), [fog.clone(), sea]);
        // Without the best moments it is fog, and without fog a best moment.
        assert_eq!(told([Some(Dense), Some(Sea)], config::Alerts { moments: false, ..only }), [fog]);
        assert_eq!(told([Some(Dense), None], config::Alerts { fog: false, ..only })[0], said(255, "Lost in the fog", "From 23:03 to 04:03"));
    }

    #[test]
    fn a_sandstorm_is_told_hours_before_and_again_just_before() {
        // From 5:03 the next morning on, for four hours.
        let told = |settings: config::Alerts, first: i64| {
            let mut a = Alerts::new(settings);
            let of = |min| {
                let mut r = at(&[(0, Clouds), (660, Haze), (900, Haze), (1_100, Clouds)], min);
                r.spans.iter_mut().filter(|s| s.from == NOW + 660).for_each(|s| s.sky.as_mut().unwrap().sorts[0] = Some(crate::brain::Sort::Dust));
                r
            };
            (first..1_200).filter_map(|min| Some((min, a.look(&of(min), (min - first) as u64 * 5_000, true)?))).map(|(min, a)| {
                assert!(a.topic.is_danger() && a.icon == Icon::Sandstorm);
                (min, a.title, a.words)
            }).collect::<Vec<_>>()
        };
        let only = config::Alerts { morning: false, heat: false, ..usual() };
        assert_eq!(told(only, 0), [said(180, "Sandstorm", "From 05:00 to 09:00"), said(600, "Sandstorm", "Take cover by 05:00")]);
        // Once is enough where it is near already.
        assert_eq!(told(only, 620), [said(622, "Sandstorm", "From 05:00 to 09:00")]);
        assert_eq!(told(config::Alerts { hurricanes: false, ..only }, 0), []);
    }

    #[test]
    fn the_best_moments_are_told_just_before() {
        // (It is 18:03, and the sun sets at 19:30.)
        let evening = [(0, ScatteredClouds), (100, Clear), (500, Clouds)];
        let only = |moments, full_moon| config::Alerts { moments, full_moon, morning: false, heat: false, ..usual() };
        let (sunset, stars) = (said(22, "Colourful sunset", "Around 19:30"), said(102, "Stargazing", "From 20:30 to 02:23"));
        assert_eq!(Player::new(only(true, true)).play(&evening, 0..700), [sunset, stars]);
        assert_eq!(Player::new(only(false, true)).play(&evening, 0..700), []);
        // A storm was told already, and lightning is no news then.
        let storm = [(0, Overcast), (100, Thunderstorm), (200, Overcast)];
        assert_eq!(Player::new(only(true, true)).play(&storm, 0..300), [said(40, "Thunderstorm", "From 19:40 to 21:20")]);
        // Without that alert, both are.
        let no_storms = config::Alerts { storms: false, ..only(true, true) };
        let calm = said(2, "Calm before the storm", "From 18:43 to 19:43");
        let long = [(0, Overcast), (100, Thunderstorm), (800, Overcast)];
        assert_eq!(Player::new(no_storms).play(&long, 0..500), [calm.clone(), said(55, "Lightning show", "From 19:43 to 00:00")]);
        assert_eq!(Player::new(no_storms).play(&storm, 0..300), [calm, said(55, "Lightning show", "From 19:43 to 21:23")]);
    }

    #[test]
    fn a_day_tells_its_two_most_special_moments() {
        // 18:03 is minute 0, so 6:00 is 717. Mist at dawn, a clear sunrise, the beach, a clear sunset and stars.
        let plan = [(0, Overcast), (717, Misty), (760, Clear), (2_400, Clouds)];
        let moments = config::Alerts { moments: true, ..config::parse("alert_moments = 1", &mut Vec::new()).alerts };
        let only = config::Alerts { heat: false, morning: false, tomorrow: false, storm_ahead: false, changed: false, clearing: false, ..moments };
        let r = at(&plan, 700);
        let all: Vec<&str> = r.moments().iter().filter(|m| m.from.div_euclid(DAY) == r.now.div_euclid(DAY)).map(|m| m.title(&r)).collect();
        assert_eq!(all, ["Mist at dawn", "Clear sunrise", "Perfect day", "Clear sunset", "Stargazing"]);
        let told: Vec<String> = Player::new(only).play(&plan, 600..2_000).into_iter().map(|a| a.1).collect();
        assert_eq!(told, ["Mist at dawn", "Perfect day"]);
    }

    #[test]
    fn the_end_of_the_rain_is_told_once() {
        // Rain from 0:03, dry from 9:43 on.
        let plan = [(0, Overcast), (360, Rain), (940, Clear), (1_500, Overcast)];
        let all = config::Alerts { heat: false, morning: false, tomorrow: false, storm_ahead: false, changed: false, rain: false, full_moon: false, ..Default::default() };
        let told = |s: config::Alerts| Player::new(s).play(&plan, 500..1_100).into_iter().map(|a| a.1).collect::<Vec<_>>();
        assert_eq!(told(all), ["After the rain", "Beach weather"]);
        assert_eq!(told(config::Alerts { moments: false, ..all }), ["Clearing skies"]);
        assert_eq!(told(config::Alerts { moments: false, clearing: false, ..all }), ["Rain ending"]);
    }

    #[test]
    fn a_cooler_evening_is_told_once() {
        // 34 degrees until 19:43, and 26 from then on; warm again for an hour and a half in the night.
        let told = |s: config::Alerts| {
            let (mut a, mut last) = (Alerts::new(s), None::<Report>);
            let mut told = Vec::new();
            for min in 0..600 {
                let mut r = at(&[(0, Sunny), (100, Clouds), (400, ScatteredClouds), (490, Clouds)], min);
                let (now, warm) = (NOW, [(0, 34), (100, 26), (400, 33), (490, 26)]);
                for s in &mut r.spans {
                    let t = warm.iter().rev().find(|(from, _)| now + from <= s.from).unwrap().1;
                    s.sky.as_mut().unwrap().heat = Some(Heat::Now(t));
                }
                match &last {
                    Some(last) => r.remember(last, 0),
                    // (It was as hot all afternoon.)
                    None => r.before = vec![(NOW - 9 * HOUR, NOW, r.sky.clone().unwrap())],
                }
                told.extend(a.look(&r, min as u64 * 5_000, true).map(|a| a.title));
                last = Some(r);
            }
            told
        };
        let only = config::Alerts { heat: false, clearing: false, ..every() };
        assert_eq!(told(config::Alerts { moments: true, ..only }), ["Clear sunset", "Sharp temp. drop"]);
        assert_eq!(told(config::Alerts { moments: true, temperature: false, ..only }), ["Clear sunset", "Cool evening walk"]);
        // Nor each time that it goes up and down.
        assert_eq!(told(only), ["Sharp temp. drop"]);
    }

    /// These days after tomorrow, each with its weather and how likely a storm and a hurricane are. It is
    /// `hour` o'clock, on the first day or so many days on, and tomorrow has its own weather.
    fn week(day: i64, hour: i64, tomorrow: Kind, days: &[(Kind, f32, f32)]) -> Report {
        let mut r = with(&[]);
        let midnight = NOW.div_euclid(DAY) * DAY + day * DAY;
        r.now = midnight + hour * HOUR;
        let span = |from, kind| Span { from, play: 0, sky: Some(sky(kind, None, 25)), spell: None };
        r.spans = vec![span(r.now, Clouds), span(midnight + DAY, tomorrow)];
        r.spans.extend(days.iter().enumerate().map(|(i, d)| span(midnight + (2 + i as i64) * DAY, d.0)));
        r.sky = r.spans[0].sky.clone();
        r.end = midnight + (2 + days.len() as i64) * DAY;
        let chances: Vec<Chances> = days.iter().map(|&(_, storm, hurricane)| Chances { rain: storm, storm, hurricane, same: 0.5 }).collect();
        r.draw_the_line(midnight + 2 * DAY, Some(&chances));
        r
    }

    /// What is told of each of these mornings, looked at twice.
    fn mornings(settings: config::Alerts, days: &[(Kind, &[(Kind, f32, f32)])]) -> Vec<Vec<(String, String)>> {
        let (mut a, mut ms) = (Alerts::new(settings), 0);
        let mut told = |r: &Report| {
            ms += 600_000;
            a.look(r, ms, true).map(|a| (a.title, a.words))
        };
        let all = days.iter().enumerate();
        all.map(|(i, (tomorrow, days))| [1, 9, 10].iter().filter_map(|&hour| told(&week(i as i64, hour, *tomorrow, days))).collect()).collect()
    }

    fn ahead(storm_ahead: bool, changed: bool) -> config::Alerts {
        let off = config::Alerts { rain: false, storms: false, heavy_rain: false, light_rain: false, heat: false, morning: false, ..usual() };
        config::Alerts { storm_ahead, changed, ..off }
    }

    #[test]
    fn a_storm_that_gets_likely_is_told_once() {
        let says = |title: &str, words: &str| vec![(title.to_string(), words.to_string())];
        // (The first day is a Tuesday.)
        let first = week(0, 9, Clouds, &[(Sunny, 0.1, 0.0)]);
        let day = |i: i64| first.weekday(first.tomorrow() + i * DAY);
        let days: [(Kind, &[_]); 5] = [
            (Clouds, &[(Sunny, 0.1, 0.0), (Sunny, 0.2, 0.0), (Sunny, 0.3, 0.0)]),
            // The third of those days, which is the second one now.
            (Clouds, &[(Sunny, 0.1, 0.0), (Thunder, 0.8, 0.0), (Sunny, 0.2, 0.0)]),
            // It was told, and so was that it is no fine day any more.
            (Clouds, &[(Thunder, 0.9, 0.0), (Sunny, 0.1, 0.0), (Sunny, 0.1, 0.0)]),
            // It is sure now; and a hurricane is told though it isn't likely.
            (Thunder, &[(Sunny, 0.1, 0.0), (Sunny, 0.2, 0.0), (Clouds, 0.6, 0.3)]),
            (Clouds, &[(Sunny, 0.1, 0.0), (Clouds, 0.6, 0.3), (Clouds, 0.2, 0.0)]),
        ];
        let want = [vec![], says("Storms likely", &format!("{}, 80% chance", day(3))), vec![], says("Hurricane possible", &format!("{}, 30% chance", day(6))), vec![]];
        assert_eq!(mornings(ahead(true, true), &days), want);
        // Without that alert it is told as a change, while the day is near enough.
        let changed = says("Forecast updated", &format!("{}: storms", day(3)));
        assert_eq!(mornings(ahead(false, true), &days), [vec![], changed, vec![], vec![], vec![]]);
        assert_eq!(mornings(ahead(false, false), &days), vec![vec![]; 5]);
    }

    #[test]
    fn a_day_that_changes_is_told_once() {
        let says = |words: &str| vec![("Forecast updated".to_string(), words.to_string())];
        let first = week(0, 9, Clouds, &[(Sunny, 0.1, 0.0)]);
        let day = |i: i64| first.weekday(first.tomorrow() + i * DAY);
        let dry = 0.1;
        let days: [(Kind, &[_]); 6] = [
            (Clouds, &[(Sunny, dry, 0.0), (Clouds, dry, 0.0), (Rain, dry, 0.0), (Sunny, dry, 0.0), (Sunny, dry, 0.0)]),
            // Overcast is neither; the last one is too far ahead, so it is only taken in.
            (Sunny, &[(Overcast, dry, 0.0), (Rain, dry, 0.0), (Sunny, dry, 0.0), (Rain, dry, 0.0), (Sunny, dry, 0.0)]),
            // Fine to rainy, seen from the last time that it was either. Another one has to wait for the next day,
            // as one is told a day.
            (Rain, &[(Sunny, dry, 0.0), (Sunny, dry, 0.0), (Rain, dry, 0.0)]),
            (Sunny, &[(Sunny, dry, 0.0), (Rain, dry, 0.0)]),
            (Sunny, &[(Sunny, dry, 0.0)]),
            (Sunny, &[]),
        ];
        let want = [vec![], vec![], says("Tomorrow: rain"), says("Tomorrow: sunny"), says(&format!("{}: sunny", day(5))), vec![]];
        assert_eq!(mornings(ahead(true, true), &days), want);
        // The days that the player's own settings change are no news.
        let mut a = Alerts::new(ahead(true, true));
        let look = |a: &mut Alerts, ms, kind, retuned| a.look(&Report { retuned, ..week(0, 9, Clouds, &[(kind, dry, 0.0)]) }, ms, true);
        assert_eq!([look(&mut a, 0, Sunny, 0), look(&mut a, 600_000, Sunny, 0)], [None, None]);
        assert_eq!(look(&mut a, 1_200_000, Rain, 1), None);
        let mut restarted = Alerts::new(ahead(true, true));
        restarted.recall(a.kept().unwrap());
        assert_eq!([look(&mut restarted, 0, Sunny, 1), look(&mut restarted, 600_000, Sunny, 1)], [None, None]);
        assert!(look(&mut a, 1_800_000, Sunny, 1).is_some());
    }

    #[test]
    fn what_was_told_of_a_day_is_kept_over_a_restart_and_a_save_from_before() {
        let settings = config::Alerts { tomorrow: true, heat: false, morning: false, ..ahead(true, true) };
        let storm = [(Sunny, 0.1, 0.0), (Thunder, 0.8, 0.0), (Sunny, 0.1, 0.0), (Clouds, 0.1, 0.0)];
        let told = |a: &mut Alerts, ms: u64, day, hour| a.look(&week(day, hour, Clouds, &storm), ms * 600_000, true).map(|a| a.topic);
        let mut a = Alerts::new(settings);
        assert_eq!([1, 2, 3].map(|ms| told(&mut a, ms, 0, 9)), [None, Some(Topic::StormAhead), None]);
        assert_eq!(told(&mut a, 4, 0, 20), Some(Topic::Tomorrow));
        // The game starts again.
        let kept = a.kept().unwrap();
        assert_eq!(Kept::parse(&kept.to_text()), Some(kept.clone()));
        let again = |day, hour| {
            let mut a = Alerts::new(settings);
            a.recall(Kept::parse(&kept.to_text()).unwrap());
            [1, 2, 3].map(|ms| told(&mut a, ms, day, hour))
        };
        assert_eq!([again(0, 20), again(0, 12)], [[None; 3]; 2]);
        // In a save from days before, or days later, all is new.
        assert_eq!([again(-2, 12), again(4, 12)], [[None, Some(Topic::StormAhead), None]; 2]);
        // The clock goes back, as with a mission tried again, also over midnight, and by days.
        assert_eq!([(5, 0, 18), (6, 0, 20), (7, 0, 12)].map(|(ms, day, hour)| told(&mut a, ms, day, hour)), [None; 3]);
        assert_eq!([1, 2].map(|ms| told(&mut a, 7 + ms, -3, 12)), [None, Some(Topic::StormAhead)]);
        // All alerts off and on again.
        a.set(config::Alerts { on: false, ..settings });
        a.set(settings);
        assert_eq!([10, 11].map(|ms| told(&mut a, ms, -3, 13)), [None, None]);
        // Nor is it news to the file that the clock goes on.
        assert!(!Kept { at: kept.at + 60, ..kept.clone() }.is_news(&kept) && Kept { ahead_of: None, ..kept.clone() }.is_news(&kept));
    }

    #[test]
    fn a_season_is_told_in_the_morning_of_its_first_day() {
        let settings = config::Alerts { season: true, morning: true, ..usual() };
        let plan = [(0, Clouds)];
        // It is 18:03 on the last day of summer, and played on for two days, with a restart at noon.
        let on = |min: i64| in_season(at(&plan, min), Season::Summer, 14 + (min + 18 * 60 + 3).div_euclid(DAY));
        let play = |a: &mut Alerts, minutes: std::ops::Range<i64>| -> Vec<(i64, Topic, String)> {
            let told = minutes.filter_map(|min| Some((min, a.look(&on(min), min as u64 * 5_000, true)?)));
            told.map(|(min, alert)| (min, alert.topic, alert.title)).collect()
        };
        let mut a = Alerts::new(settings);
        let told = play(&mut a, 0..1_077);
        // (05:00 is minute 657, and breakfast 777.)
        assert_eq!((told[0].0, told[0].1, told[0].2.as_str()), (657, Topic::Season, "Autumn begins"));
        assert_eq!(told.iter().map(|t| t.1).collect::<Vec<_>>(), [Topic::Season, Topic::Morning]);
        let mut again = Alerts::new(settings);
        again.recall(Kept::parse(&a.kept().unwrap().to_text()).unwrap());
        assert!(play(&mut again, 1_077..2_800).iter().all(|t| t.1 == Topic::Morning));
        // A new forecast has the same season; and nobody is told where it isn't wanted, or later than on that day.
        a.forget();
        assert!(play(&mut a, 1_077..1_300).iter().all(|t| t.1 != Topic::Season));
        assert!(play(&mut Alerts::new(config::Alerts { season: false, ..settings }), 0..1_300).iter().all(|t| t.1 == Topic::Morning));
        assert!(play(&mut Alerts::new(settings), 1_900..3_000).iter().all(|t| t.1 == Topic::Morning));
        // Without seasons there is none to tell of.
        assert!(Player::new(settings).play(&plan, 0..1_300).iter().all(|t| t.1.starts_with("Today")));
    }

    #[test]
    fn the_first_cold_front_of_a_winter_is_told_once() {
        let settings = config::Alerts { on: true, season: true, ..config::Alerts::default() };
        // A storm system from noon of the next day on (minute 1,077) with clear skies behind it, and another one a
        // day later. It is 18:03 now.
        let spells = [(0, Clouds, SpellKind::Mixed), (1_077, Rain, SpellKind::StormSystem), (1_300, Thunder, SpellKind::StormSystem),
            (1_700, Clear, SpellKind::LongSunny), (2_500, Rain, SpellKind::StormSystem), (2_900, Sunny, SpellKind::Fair)];
        let plan = spells.map(|(min, k, _)| (min, k));
        let on = |season: Season, min: i64| {
            let mut r = in_season(at(&plan, min), season, 5 + (min + 18 * 60 + 3).div_euclid(DAY));
            let gone = spells.iter().rposition(|s| s.0 <= min).unwrap();
            r.spans.iter_mut().zip(&spells[gone..]).for_each(|(span, s)| span.spell = Some(s.2));
            r
        };
        let play = |a: &mut Alerts, season, minutes: std::ops::Range<i64>| -> Vec<(i64, String)> {
            let told = minutes.filter_map(|min| Some((min, a.look(&on(season, min), min as u64 * 5_000, true)?)));
            told.filter(|t| t.1.topic == Topic::ColdFront).map(|(min, alert)| (min, alert.title)).collect()
        };
        // From 05:00 on (minute 657): the eight hours before it begin in the night.
        let mut a = Alerts::new(settings);
        let told = play(&mut a, Season::Winter, 0..1_000);
        assert!(told.len() == 1 && (657..700).contains(&told[0].0) && told[0].1 == "First cold front", "{told:?}");
        // Once in that winter, over a restart and a new forecast as well.
        let mut again = Alerts::new(settings);
        again.recall(Kept::parse(&a.kept().unwrap().to_text()).unwrap());
        a.forget();
        assert!(play(&mut a, Season::Winter, 1_000..2_890).is_empty() && play(&mut again, Season::Winter, 1_000..2_890).is_empty());
        // Whoever comes in the middle of it is told, too, but not of one that is over, and only in winter.
        assert_eq!(play(&mut Alerts::new(settings), Season::Winter, 1_200..1_690).len(), 1);
        assert!(play(&mut Alerts::new(settings), Season::Winter, 1_700..2_000).is_empty());
        assert!(play(&mut Alerts::new(settings), Season::Autumn, 0..2_890).is_empty());
        // The winter goes on over a save from days before or after, and so does what was told of it.
        for days in [-5, -2, 1, 5] {
            let mut a = Alerts::new(settings);
            assert_eq!(play(&mut a, Season::Winter, 1_100..1_200).len(), 1);
            for min in 1_200..1_300 {
                let mut r = on(Season::Winter, min);
                r.seasons.iter_mut().for_each(|s| s.cycle.start += days * DAY);
                (r.now, r.end) = (r.now + days * DAY, r.end + days * DAY);
                r.spans.iter_mut().for_each(|s| s.from += days * DAY);
                assert!(a.look(&r, min as u64 * 5_000, true).is_none_or(|told| told.topic != Topic::ColdFront), "{days} days");
            }
        }
        assert!(play(&mut Alerts::new(config::Alerts { season: false, ..settings }), Season::Winter, 0..2_890).is_empty());
    }

    #[test]
    fn a_cold_front_is_told_with_what_it_brings() {
        let of = |kinds: [Kind; 2]| {
            let mut r = in_season(at(&[(0, kinds[0]), (90, kinds[1]), (300, Clear)], 0), Season::Winter, 5);
            let spells = [SpellKind::StormSystem, SpellKind::StormSystem, SpellKind::LongSunny];
            r.spans.iter_mut().zip(spells).for_each(|(span, s)| span.spell = Some(s));
            first_front(&r).words
        };
        assert_eq!(of([Overcast, Rain]), "Rain, then clear skies");
        assert_eq!(of([Thunder, Rain]), "Storms, then clear skies");
        assert_eq!(of([DarkOvercast, Overcast]), "Clouds, then clear skies");
    }

    #[test]
    fn nothing_is_told_before_the_plan_has_followed_a_load() {
        // (In a winter of which no more than the clock is there yet.)
        let mut r = in_season(at(&[(0, Clouds), (700, Clear)], 12 * 60), Season::Winter, 1);
        r.now += 4 * HOUR;
        let settings = config::Alerts { on: true, season: true, ..config::Alerts::default() };
        let told = |astray| {
            let (mut a, r) = (Alerts::new(settings), Report { astray, ..r.clone() });
            (0..5).filter_map(|i| a.look(&r, i * 300_000, true)).any(|told| told.topic == Topic::Season)
        };
        assert!(told(false) && !told(true));
    }

    #[test]
    fn how_the_last_season_was_is_told_once_on_the_first_day_of_the_next() {
        let settings = config::Alerts { on: true, season: true, ..config::Alerts::default() };
        let on = |day: i64, hour: i64| {
            let mut r = recap(Season::Summer, 5, &SUMMER, day);
            r.now = r.now.div_euclid(DAY) * DAY + hour * HOUR;
            r.spans = vec![Span { from: r.now, play: 0, sky: Some(sky(Sunny, None, 28)), spell: None }];
            (r.sky, r.end) = (r.spans[0].sky.clone(), r.now + 2 * DAY);
            r
        };
        let hours = |a: &mut Alerts, day: i64, hours: std::ops::Range<i64>| -> Vec<(i64, String, String)> {
            let told = hours.filter_map(|hour| Some((hour, a.look(&on(day, hour), (day * 24 + hour) as u64 * 300_000, true)?)));
            told.filter(|t| t.1.topic == Topic::Recap).map(|(hour, alert)| (hour, alert.title, alert.words)).collect()
        };
        let mut a = Alerts::new(settings);
        assert_eq!(hours(&mut a, 1, 6..14), [(10, "Summer has ended".into(), "7 sunny days, 4 stormy".into())]);
        // Not again after a restart or a new forecast.
        let mut again = Alerts::new(settings);
        again.recall(Kept::parse(&a.kept().unwrap().to_text()).unwrap());
        a.forget();
        assert!(hours(&mut a, 1, 14..23).is_empty() && hours(&mut again, 1, 14..23).is_empty());
        // Later the season's card still tells of it, and there is nothing to tell without a recap or the setting.
        assert!(hours(&mut Alerts::new(settings), 2, 0..24).is_empty());
        assert!(hours(&mut Alerts::new(config::Alerts { season: false, ..settings }), 1, 8..22).is_empty());
        let none = Report { recap: None, ..on(1, 12) };
        assert!((0..9).all(|i| Alerts::new(settings).look(&none, i * 300_000, true).is_none_or(|told| told.topic != Topic::Recap)));
    }

    #[test]
    fn a_save_from_days_later_has_other_weathers_and_no_changes() {
        let mut a = Alerts::new(ahead(true, true));
        let of = |day, kind| week(day, 9, kind, &[(kind, 0.1, 0.0); 6]);
        assert_eq!([1, 2].map(|ms| a.look(&of(0, Sunny), ms * 600_000, true)), [None, None]);
        assert_eq!([3, 4].map(|ms| a.look(&of(3, Rain), ms * 600_000, true)), [None, None]);
        // But a night slept through has the same days.
        assert!(a.look(&of(4, Sunny), 3_000_000, true).is_some());
    }

    #[test]
    fn a_file_of_what_was_told_may_have_anything_in_it() {
        assert_eq!([Kept::parse(""), Kept::parse("morning = 3"), Kept::parse("at = never")], [None, None, None]);
        let odd = "at = 1000\nday = 7200\nday = 8640 Snow\nday = 10080 Rain\nstorm = x\nseason = 7 dry\nseason = x\nahead = 99999999999999999999\nnew = 1\n= =\n";
        assert_eq!(Kept::parse(odd), Some(Kept { at: 1_000, days: vec![(10_080, Sort::Rain)], ..Kept::default() }));
        let many = format!("at = 1\n{}", "day = 7200 Sun\nstorm = 7200 storm\n".repeat(1_000));
        assert_eq!(Kept::parse(&many).map(|k| (k.days.len(), k.stormy.len())), Some((16, 16)));
    }

    #[test]
    fn a_change_of_temperature_that_comes_with_one_that_was_told_is_no_news() {
        // The rain ends at 1:23, and it is a lot warmer from then on.
        let told = |settings: config::Alerts| {
            let mut a = Alerts::new(settings);
            let of = |min| {
                let mut r = at(&[(0, Rain), (440, Overcast)], min);
                r.spans.iter_mut().for_each(|s| s.sky.as_mut().unwrap().heat = Some(Heat::Now(if s.sky.as_ref().unwrap().kind == Rain { 22 } else { 28 })));
                r
            };
            (0..440).filter_map(|min| a.look(&of(min), min as u64 * 5_000, true)).map(|a| a.title).collect::<Vec<_>>()
        };
        assert_eq!(told(every()), ["Rain ending"]);
        assert_eq!(told(config::Alerts { rain_ending: false, ..every() }), ["Sharp temp. rise"]);
    }

    #[test]
    fn rain_that_was_told_is_no_cosy_rain() {
        // From 5:03 to 15:03.
        let plan = [(0, Clouds), (660, Rain), (1_260, Clouds)];
        let only = config::Alerts { moments: true, morning: false, heat: false, ..usual() };
        let told = |s| Player::new(s).play(&plan, 500..900).into_iter().map(|a| a.1).collect::<Vec<_>>();
        assert_eq!(told(only), ["Rain"]);
        assert_eq!(told(config::Alerts { rain: false, ..only }), ["Neon on wet streets", "Cosy rain"]);
    }

    #[test]
    fn tomorrow_is_told_in_the_evening() {
        let settings = config::Alerts { tomorrow: true, ..usual() };
        // 20:00 is minute 117.
        let plan = [(0, Clouds), (400, Overcast), (1_000, Clear)];
        assert_eq!(Player::new(settings).play(&plan, 0..320), [said(117, "Tomorrow", "Overcast, then sunny")]);
        assert_eq!(Player::new(usual()).play(&plan, 0..320), []);
    }

    #[test]
    fn a_full_moon_is_told_in_a_clear_night() {
        let night = |min: i64| {
            let mut r = at(&[(0, Clear)], min);
            // The moon was new on 30 August 2019, so it is full two weeks on.
            let on = crate::brain::clock_minutes(2019, 7, 29, 18, 3) + 15 * DAY - NOW;
            r.spans.iter_mut().for_each(|s| s.from += on);
            (r.now, r.end) = (r.now + on, r.end + on);
            r
        };
        let told = |settings: config::Alerts| {
            let mut a = Alerts::new(settings);
            (0..200).filter_map(|min| a.look(&night(min), 5_000 * (min as u64 + 3), true)).map(|a| a.title).collect::<Vec<_>>()
        };
        let usual = config::Alerts { heat: false, moments: true, full_moon: true, ..usual() };
        assert_eq!(told(usual), ["Clear sunset", "Full moon"]);
        assert_eq!(told(config::Alerts { full_moon: false, ..usual }), ["Clear sunset"]);
        assert_eq!(told(config::Alerts { moments: false, ..usual }), ["Full moon"]);
    }

    #[test]
    fn a_sudden_change_of_temperature_is_told_where_it_is_wanted() {
        let look = |settings, to: i32| {
            let mut r = at(&[(0, Clouds), (40, Overcast)], 0);
            for (span, t) in r.spans.iter_mut().zip([30, to]) {
                span.sky.as_mut().unwrap().heat = Some(Heat::Now(t));
            }
            let mut a = Alerts::new(settings);
            [0, 100_000, 400_000].map(|ms| a.look(&r, ms, true).map(|a| (a.title, a.words)))
        };
        let told = |title: &str, words: &str| [None, Some((title.to_string(), words.to_string())), None];
        assert_eq!(look(every(), 24), told("Sharp temp. drop", "24° around 18:40"));
        assert_eq!(look(every(), 35), told("Sharp temp. rise", "35° around 18:40"));
        assert_eq!([look(every(), 27), look(usual(), 24)], [const { [const { None }; 3] }; 2]);
    }

    #[test]
    fn alerts_wait_for_a_good_moment() {
        let plan = [(0, Clouds), (50, Rain), (100, Clouds)];
        let mut a = Alerts::new(every());
        let r = at(&plan, 5);
        // The weather is a mission's, then the mod's, for not long enough yet, and the phone is in use.
        assert_eq!(a.look(&Report { whose: Whose::Mission, ..r.clone() }, 100_000, true), None);
        assert_eq!(a.look(&r, 105_000, true), None);
        assert_eq!(a.look(&r, 114_000, true), None);
        assert_eq!(a.look(&r, 116_000, false), None);
        assert_eq!(a.look(&r, 117_000, true).unwrap().topic, Topic::Rain);
        // Others keep apart, those of storms less so.
        let fog = at(&[(0, Clouds), (50, Fog), (100, Clouds)], 10);
        assert_eq!(a.look(&fog, 290_000, true), None);
        assert_eq!(a.look(&fog, 298_000, true).unwrap().topic, Topic::Fog);
        let storm = at(&[(0, Clouds), (50, Thunder), (100, Clouds)], 15);
        assert_eq!(a.look(&storm, 320_000, true), None);
        assert_eq!(a.look(&storm, 330_000, true).unwrap().topic, Topic::Storm);
    }

    #[test]
    fn another_save_has_its_own_alerts() {
        let plan = [(0, Clouds), (100, Rain), (300, Clouds)];
        let mut p = Player::new(usual());
        assert_eq!(p.play(&plan, 30..60).len(), 1);
        assert_eq!(p.play(&plan, 45..60), [], "the clock goes back a little now and then");
        assert_eq!(p.play(&plan, 0..80).len(), 1);
    }

    #[test]
    fn each_has_its_switch() {
        let plan = [(0, Clouds), (500, Thunderstorm), (640, Hurricane), (800, Fog), (1_000, Clouds)];
        let off = |s: config::Alerts| Player::new(s).play(&plan, 0..790).into_iter().map(|a| a.1).collect::<Vec<_>>();
        let usual = usual();
        assert_eq!(off(usual), ["Hurricane", "Thunderstorm", "Hurricane", "Fog", "Today"]);
        assert_eq!(off(config::Alerts { hurricanes: false, morning: false, ..usual }), ["Thunderstorm", "Fog"]);
        assert_eq!(off(config::Alerts { on: false, ..usual }), Vec::<String>::new());
    }

    #[test]
    fn they_fit_in_both_languages() {
        for language in [Language::English, Language::Italian] {
            // A forecast that has changed, for any day and weather.
            let days = (0..7).map(|i| language.weekday(i)).chain([language.say("Tomorrow", "Domani")]);
            for text in days.flat_map(|day| Sort::ALL.map(|sort| language.day_is(day, sort))) {
                assert!(text.chars().count() <= 24, "{text}");
            }
            let r = Report { language, ..at(&[(0, Sunny), (30, Thunder), (400, DarkOvercast)], 0) };
            let samples = Alerts::samples(&r);
            for topic in Topic::ALL {
                assert!(samples.iter().any(|a| a.topic == topic), "{topic:?}");
            }
            for a in samples {
                assert!(!a.words.is_empty() && a.title.chars().count() <= 21 && a.words.chars().count() <= 24, "{a:?}");
            }
        }
        let it = Language::Italian;
        assert_eq!(Sort::ALL.map(|sort| it.day_is("Domani", sort))[..2], ["Domani: soleggiato", "Domani: nuvoloso"]);
        let r = Report { language: Language::Italian, ..at(&[(0, Clouds), (50, Hurricane), (400, Clouds)], 0) };
        let mut a = Alerts::new(every());
        a.look(&r, 0, true);
        let alert = a.look(&r, SETTLED_MS, true).unwrap();
        assert_eq!((alert.title.as_str(), alert.words.as_str()), ("Uragano", "Dalle 18:50 alle 00:40"));
        assert!(alert.topic.is_danger() && alert.icon == Icon::Hurricane);
    }

    #[test]
    fn the_morning_is_told_though_another_alert_came_just_before() {
        // 18:03 is minute 0, so breakfast is from 777 on. The rain is told at 6:40, less than two minutes before.
        let all = told(&[(0, Clear), (817, Rain), (1_000, Clouds), (1_600, Clouds)], 0..1_100);
        let when = |title: &str| all.iter().find(|a| a.1.starts_with(title)).map(|a| a.0);
        let (rain, morning) = (when("Rain").unwrap(), when("Today").unwrap());
        assert!((750..777).contains(&rain) && morning as u64 * 5_000 >= rain as u64 * 5_000 + APART_MS && morning < 830, "{all:?}");
        assert_eq!(all.iter().filter(|a| a.1.starts_with("Today")).count(), 1, "{all:?}");
    }

    #[test]
    fn after_a_new_forecast_its_weather_is_told_afresh() {
        let mut p = Player::new(usual());
        let old = [(0, Clouds), (100, Thunderstorm), (200, Clouds)];
        assert_eq!(p.play(&old, 0..60).len(), 1);
        // Another storm at about that time is no news as long as it may be the one that was told.
        let new = [(0, Clouds), (130, Thunderstorm), (260, Clouds)];
        let mut same = Player::new(usual());
        assert_eq!((same.play(&old, 0..60).len(), same.play(&new, 60..125).len()), (1, 0));
        p.alerts.forget();
        assert_eq!(p.play(&new, 60..125), [said(70, "Thunderstorm", "From 20:10 to 22:20")]);
        // Weather that is there already isn't.
        let mut there = Player::new(usual());
        there.play(&[(0, Thunderstorm), (300, Clouds)], 0..60);
        there.alerts.forget();
        assert_eq!(there.play(&[(0, Thunderstorm), (300, Clouds)], 60..200), []);
    }

    #[test]
    fn those_that_were_shown_are_kept_until_the_clock_goes_back() {
        let alert = Alerts::samples(&at(&[(0, Clouds)], 0)).swap_remove(0);
        let mut past = Past::default();
        for i in 0..20 {
            past.add(NOW + i, alert.clone());
        }
        let there = past.at(NOW + 20);
        assert!(there.unseen && there.told.len() == Past::MOST && there.told[0].at == NOW + 19);
        // Another save, from before them.
        assert_eq!(past.at(NOW - DAY), Past::default());
    }
}
