//! The best moments of the weather to come: when it is good for the beach, a drive, or a picture. They are
//! picked from the plan, so nothing here is made up; no game and no drawing, so it is tested.

use super::draw::Icon;
use super::report::{DAY, Report, Sky, Wet};
use super::words::capital;
use crate::brain::{Kind, Sort};
use crate::moon::Phase;

const HOUR: i64 = 60;

/// What a moment is good for, from the most ordinary one to the one that is the most special.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum What {
    /// Hours without rain, for a car without a roof.
    Drive,
    /// Rain by night, with the city's lights on the streets.
    Neon,
    Stars,
    Beach,
    /// Hours of steady rain by day, without thunder.
    Cosy,
    /// Lightning, seen from under a roof.
    Lightning,
    Sunrise,
    Sunset,
    /// Mist or fog as the sun comes up.
    Dawn,
    /// Some sun on a rainy day: a break in the rain, or showers with open sky around them.
    Between,
    /// The evening of a very hot day, once it is cooler.
    Walk,
    /// Dry and sunny from morning to evening, and not too hot. The beach and a drive are part of it.
    Perfect,
    /// The last dry hour before a storm.
    Calm,
    /// Fog by night, with the city's lights in it.
    Moody,
    /// A sunset beside clouds that have grown tall in the warmth of the day.
    Towers,
    /// The big moon coming up in the evening.
    Moonrise,
    /// Fog off the sea as the sun comes up.
    SeaDawn,
    /// Open sky after hours of rain.
    After,
    /// Fog by night that hides even the city.
    Lost,
    /// A sunset in the dust that a sandstorm has left.
    SandSunset,
    /// Stars with a full moon.
    FullMoon,
}

impl What {
    pub const ALL: [What; 21] = [
        What::Drive,
        What::Neon,
        What::Stars,
        What::Beach,
        What::Cosy,
        What::Lightning,
        What::Sunrise,
        What::Sunset,
        What::Dawn,
        What::Between,
        What::Walk,
        What::Perfect,
        What::Calm,
        What::Moody,
        What::Towers,
        What::Moonrise,
        What::SeaDawn,
        What::After,
        What::Lost,
        What::SandSunset,
        What::FullMoon,
    ];
}

/// The `most` most special ones of these, in the order they come.
pub fn best(mut moments: Vec<Moment>, most: usize) -> Vec<Moment> {
    moments.sort_by_key(|m| std::cmp::Reverse(m.what));
    moments.truncate(most);
    moments.sort_by_key(|m| (m.from, m.to));
    moments
}

#[derive(Clone, Debug, PartialEq)]
pub struct Moment {
    pub what: What,
    /// The in-game minutes it is from and to.
    pub from: i64,
    pub to: i64,
    /// The weather it has, or most of it.
    pub sky: Sky,
    /// The storm that comes after the calm, or the roughest weather of the rain that was before.
    pub other: Option<Kind>,
}

/// How long before the sun is down its colours begin, and how long they stay once it is up.
pub(super) const GLOW: i64 = 20;
/// The other weather of a mix from this share on (percent) can be seen.
const SEEN: u8 = 25;
/// As much of the moon as this is a big one.
const BIG: f32 = 0.8;
/// A very hot day, in degrees Celsius, and how much cooler its evening is.
const HOT: f32 = 32.0;
const COOLER: f32 = 4.0;
/// How long after some rain, or before it, a sky still has to do with it: a weather takes hours, and one with
/// clouds comes between rain and sun, or before a storm.
const NEAR: i64 = 3 * HOUR;
/// How long the dust of a sandstorm is told to stay in the air.
const DUSTY: i64 = 6 * HOUR;

fn both(sky: &Sky, is: fn(Kind) -> bool) -> bool {
    is(sky.kind) && sky.mix.is_none_or(|(other, share)| share < SEEN || is(other))
}

/// (A sandstorm is dry as well, but it is good for nothing.)
fn dry(sky: &Sky) -> bool {
    sky.wet() == Wet::Dry && !sky.is_sandstorm()
}

fn fair(sky: &Sky) -> bool {
    dry(sky) && both(sky, Kind::is_fair)
}

/// Open sky, or enough of it between the clouds.
pub(super) fn open(sky: &Sky) -> bool {
    dry(sky) && sky.kind.has_open_sky() && both(sky, |k| k.has_open_sky() || k == Kind::Clouds)
}

fn rainy(sky: &Sky) -> bool {
    sky.rains() && !rough(sky)
}

/// Rain without thunder and without sun.
fn steady(sky: &Sky) -> bool {
    sky.rains() && !sky.kind.is_stormy() && !sky.kind.is_sun_shower() && sky.mix.is_none_or(|(other, _)| !other.is_stormy())
}

/// Weather to stay away from.
fn rough(sky: &Sky) -> bool {
    matches!(sky.kind, Kind::TropicalStorm | Kind::Hurricane)
}

fn misty(sky: &Sky) -> bool {
    matches!(sky.kind, Kind::Misty | Kind::Fog)
}

/// Fog of this sort, not only some beside another weather.
fn fog_of(sort: Sort) -> impl Fn(&Sky) -> bool {
    move |sky| sky.kind == Kind::Fog && sky.sorts[0] == Some(sort)
}

/// The sun can be seen, if only through a haze.
fn hazy(sky: &Sky) -> bool {
    dry(sky) && (open(sky) || sky.kind == Kind::Haze && both(sky, |k| k.has_open_sky() || matches!(k, Kind::Haze | Kind::Clouds)))
}

/// Clouds that have grown tall, enough of them to be seen.
fn towers(sky: &Sky) -> bool {
    sky.sorts[0] == Some(Sort::Building) || sky.sorts[1] == Some(Sort::Building) && sky.mix.is_some_and(|(_, share)| share >= SEEN)
}

fn lightning(sky: &Sky) -> bool {
    sky.is_stormy() && !rough(sky)
}

/// A stretch of time with such a weather all through it, and the one there is most of then.
#[derive(Clone, Copy)]
struct Run<'a> {
    from: i64,
    to: i64,
    sky: &'a Sky,
}

impl Run<'_> {
    fn long(&self) -> i64 {
        self.to - self.from
    }

    fn moment(&self, what: What) -> Moment {
        Moment { what, from: self.from, to: self.to, sky: self.sky.clone(), other: None }
    }
}

/// The weathers before now and after it, as far as they are known.
struct Line<'a> {
    now: i64,
    parts: Vec<(i64, i64, &'a Sky)>,
}

impl<'a> Line<'a> {
    fn within(&self, (from, to): (i64, i64)) -> impl Iterator<Item = (i64, i64, &'a Sky)> {
        self.parts.iter().map(move |&(a, b, sky)| (a.max(from), b.min(to), sky)).filter(|(a, b, _)| b > a)
    }

    fn at(&self, min: i64) -> Option<&'a Sky> {
        self.within((min, min + 1)).next().map(|part| part.2)
    }

    /// The stretches of such a weather between these minutes, in the order they come.
    fn runs(&self, hours: (i64, i64), is: impl Fn(&Sky) -> bool) -> Vec<Run<'a>> {
        // (With how long there is the weather there is most of.)
        let mut runs: Vec<(Run, i64)> = Vec::new();
        for (from, to, sky) in self.within(hours).filter(|(.., sky)| is(sky)) {
            match runs.last_mut() {
                Some((run, most)) if run.to == from => {
                    if to - from > *most {
                        (run.sky, *most) = (sky, to - from);
                    }
                    run.to = to;
                }
                _ => runs.push((Run { from, to, sky }, to - from)),
            }
        }
        runs.into_iter().map(|(run, _)| run).collect()
    }

    /// The one of them there is most of still to come, if it lasts for `least` minutes. Of one that is on, a
    /// third of that has to be left.
    fn best(&self, hours: (i64, i64), is: impl Fn(&Sky) -> bool, least: i64) -> Option<Run<'a>> {
        let left = |run: &Run| run.to - run.from.max(self.now);
        let long = |run: &Run| run.long() >= least || self.began_before(run, hours.0);
        let lasts = |run: &Run| long(run) && left(run) >= if run.from <= self.now { least / 3 } else { least };
        // (The first of two that are as long.)
        self.runs(hours, is).into_iter().filter(lasts).rev().max_by_key(left)
    }

    /// It may be longer than is known: what was before it isn't, as when the game has just started.
    fn began_before(&self, run: &Run, start: i64) -> bool {
        run.from > start && self.at(run.from - 1).is_none()
    }
}

impl Report {
    /// The best moments from now to the end of tomorrow, in the order they come. One that is on already is
    /// among them as long as there is some of it left.
    pub fn moments(&self) -> Vec<Moment> {
        let before = self.before.iter().map(|(from, to, sky)| (*from, *to, sky));
        let line = Line { now: self.now, parts: before.chain(self.within(self.now, self.end)).collect() };
        let today = self.now.div_euclid(DAY) * DAY;
        // (The night before today may still go on.)
        let mut all: Vec<Moment> = [today - DAY, today, today + DAY].into_iter().flat_map(|day| self.moments_of(&line, day)).collect();
        all.retain(|m| m.to > self.now);
        all.sort_by_key(|m| (m.from, m.to));
        all
    }

    /// Those of one day, and of the night after it.
    fn moments_of(&self, line: &Line, day: i64) -> Vec<Moment> {
        let ((rise, set), midnight) = (self.sun_on(day), day + DAY);
        let (rise, set, next_rise) = (day + rise, day + set, midnight + self.sun_on(midnight).0);
        let mut all = Vec::new();
        let mut add = |what, run: Option<Run>| all.extend(run.map(|run| run.moment(what)));

        // (Each of the rare ones takes the place of the usual one it is a sort of.)
        let dawn = (rise - 2 * HOUR, rise + 2 * HOUR);
        match line.best(dawn, fog_of(Sort::Sea), 40) {
            Some(run) => add(What::SeaDawn, Some(run)),
            None => add(What::Dawn, line.best(dawn, misty, 40)),
        }
        match self.perfect(line, (day + 8 * HOUR, set)) {
            Some(run) => add(What::Perfect, Some(run)),
            None => {
                add(What::Beach, line.best((day + 10 * HOUR, day + 17 * HOUR), fair, 2 * HOUR));
                add(What::Drive, line.best((day + 8 * HOUR, day + 22 * HOUR), |sky| dry(sky) && !misty(sky), 4 * HOUR));
            }
        }
        add(What::Cosy, line.best((day + 7 * HOUR, set + HOUR / 2), steady, 3 * HOUR));
        add(What::Neon, line.best((set + HOUR / 2, next_rise - HOUR / 2), rainy, 45));
        let dark = (set + HOUR / 2, next_rise - 2 * HOUR);
        match line.best(dark, fog_of(Sort::Dense), 45) {
            Some(run) => add(What::Lost, Some(run)),
            None => add(What::Moody, line.best(dark, |sky| sky.kind == Kind::Fog, 45)),
        }
        add(What::Lightning, line.best((day, midnight), lightning, 20));
        add(What::Walk, self.cool_evening(line, day, (set - HOUR / 2, midnight)));

        // The sky as the sun comes up or goes down, and while it has its colours.
        let seen = |from: i64, to: i64| line.at(from.max(self.now)).filter(|sky| open(sky)).and(line.at(to).filter(|sky| open(sky)));
        let around = |from, to, sky| Run { from, to, sky };
        add(What::Sunrise, seen(rise, rise + GLOW).map(|sky| around(rise - 10, rise + GLOW, sky)));
        let sunset = seen(set - GLOW, set).filter(|_| set > self.now);
        let glow = |sky| around(set - GLOW, set + 10, sky);
        let dusty = !line.runs((set - DUSTY, set), Sky::is_sandstorm).is_empty();
        let through_dust = |min: i64| line.at(min.max(self.now)).filter(|sky| dusty && hazy(sky) && set > self.now);
        match through_dust(set - GLOW).and(through_dust(set)) {
            Some(sky) => add(What::SandSunset, Some(glow(sky))),
            None => add(if sunset.is_some_and(towers) { What::Towers } else { What::Sunset }, sunset.map(glow)),
        }

        let night = (set + HOUR, next_rise - HOUR);
        let stars = line.best(night, fair, 2 * HOUR);
        let moon = self.moon.and_then(|m| match m.round(midnight) {
            // (The game's own is up all night, and full only for some of it: it may be clear just then.)
            Some(_) => line.best(m.full_between(night)?, fair, 45),
            None => stars.filter(|run| m.is_up((run.from + run.to) / 2) && m.phase(midnight).0 == Phase::Full),
        });
        let full = moon.is_some();
        // (One clear sky is one thing, not two.)
        add(What::Stars, stars.filter(|s| moon.is_none_or(|m| m.to <= s.from || s.to <= m.from)));
        add(What::FullMoon, moon);
        // (The full moon has its moment already.)
        let rises = self.moon.filter(|m| !full && !m.is_up(set - HOUR / 2)).and_then(|m| {
            let up = m.next_turn(set - HOUR / 2).filter(|&up| up < midnight)?;
            (m.face(up + HOUR / 2).lit > BIG).then_some(up)
        });
        add(What::Moonrise, rises.and_then(|up| Some(around(up, up + HOUR, seen(up, up + HOUR)?))));

        all.extend(self.around_rain(line, day, (rise, set)));
        // (A break in the rain is one thing, not two.)
        if let Some(at) = all.iter().position(|m| m.what == What::Between).map(|i| all[i].from) {
            all.retain(|m| m.what != What::Beach || m.from != at);
        }
        all
    }

    /// The hours of the day, if it is dry and mostly sunny all through them and never too hot.
    fn perfect<'a>(&self, line: &Line<'a>, hours: (i64, i64)) -> Option<Run<'a>> {
        let run = line.best(hours, |sky| dry(sky) && !misty(sky), 3 * HOUR).filter(|run| (run.from, run.to) == hours)?;
        let sunny: i64 = line.within(hours).filter(|(.., sky)| open(sky)).map(|(from, to, _)| to - from).sum();
        (sunny * 4 >= run.long() * 3 && self.hottest(hours)? < self.degrees(HOT)).then_some(run)
    }

    /// From when to when it is dry and a lot cooler on the evening of a very hot day.
    fn cool_evening<'a>(&self, line: &Line<'a>, day: i64, evening: (i64, i64)) -> Option<Run<'a>> {
        let most = self.hottest((day + 10 * HOUR, day + 18 * HOUR)).filter(|&t| t >= self.degrees(HOT))?;
        let cool = most - (self.degrees(COOLER) - self.degrees(0.0));
        let run = line.best(evening, |sky| dry(sky) && !misty(sky), 90)?;
        let from = (run.from..run.to).step_by(10).find(|&min| self.warmth_then(min).is_some_and(|t| t <= cool))?;
        let to = (from..run.to).step_by(10).find(|&min| self.warmth_then(min).is_none_or(|t| t > cool)).unwrap_or(run.to);
        (to - from >= 90 && to - from.max(self.now) >= 30).then_some(Run { from, to, ..run })
    }

    /// The calm before a storm, some sun between two showers, and the open sky after hours of rain.
    fn around_rain(&self, line: &Line, day: i64, (rise, set): (i64, i64)) -> Vec<Moment> {
        let mut all: Vec<Moment> = Vec::new();
        let (from, to) = (day - DAY, day + 2 * DAY);
        let rains = line.runs((from, to), Sky::rains);
        let left = |run: &Run, least: i64| run.to - run.from.max(self.now) >= if run.from <= self.now { least / 3 } else { least };

        // The rain before the storm is part of it, unless it is long.
        let storms = line.runs((from, to), |sky| sky.kind.is_stormy());
        for calm in line.runs((from, day + DAY), dry).into_iter().filter(|run| run.to > day) {
            let long = calm.long() >= 2 * HOUR || line.began_before(&calm, from);
            let Some(storm) = storms.iter().find(|s| (0..=NEAR).contains(&(s.from - calm.to))) else { continue };
            let hour = Run { from: calm.from.max(calm.to - HOUR), ..calm };
            if long && left(&hour, HOUR) {
                all.push(Moment { other: Some(storm.sky.kind), ..hour.moment(What::Calm) });
                break;
            }
        }

        for run in line.runs((rise, set), open) {
            // (The clouds take a while to go, and to come.)
            let rained = rains.iter().rev().find(|r| (0..=NEAR).contains(&(run.from - r.to)) && r.long() >= HOUR / 2);
            let Some(rained) = rained else { continue };
            let again = rains.iter().any(|r| (0..=NEAR).contains(&(r.from - run.to)) && r.long() >= HOUR / 2);
            let (what, run) = match run.long() {
                45.. if again && run.long() <= 5 * HOUR => (What::Between, run),
                120.. if rained.long() >= 2 * HOUR => (What::After, Run { to: run.from + 2 * HOUR, ..run }),
                _ => continue,
            };
            if left(&run, 30) && all.iter().all(|m| m.what != what) {
                let kinds = line.within((rained.from, rained.to)).map(|(.., sky)| sky.kind);
                all.push(Moment { other: kinds.max_by_key(|k| k.level()), ..run.moment(what) });
            }
        }
        if all.iter().all(|m| m.what != What::Between) {
            let sunny = line.best((rise + HOUR, set - HOUR / 2), |sky| sky.kind.is_sun_shower() && !sky.mix.is_some_and(|(k, _)| k.is_stormy()), 90);
            all.extend(sunny.map(|run| run.moment(What::Between)));
        }
        all
    }

    /// Degrees Celsius in the player's unit.
    fn degrees(&self, celsius: f32) -> f32 {
        if self.metric { celsius } else { celsius * 1.8 + 32.0 }
    }

    /// The most degrees between these minutes, as far as they are known.
    fn hottest(&self, (from, to): (i64, i64)) -> Option<f32> {
        (from..to).step_by(20).filter_map(|min| self.warmth_then(min)).max_by(f32::total_cmp)
    }
}

impl Moment {
    /// It is on now.
    pub fn is_on(&self, r: &Report) -> bool {
        self.from <= r.now
    }

    pub const fn icon(&self) -> Icon {
        match self.what {
            What::Perfect => Icon::PerfectDay,
            What::Beach => Icon::Beach,
            What::Drive => Icon::Car,
            What::Sunrise => Icon::Sunrise,
            What::Sunset => Icon::Sunset,
            What::Moonrise => Icon::Moonrise,
            What::Stars => Icon::Stars,
            What::FullMoon => Icon::FullMoon,
            What::Calm => Icon::Calm,
            What::Lightning => Icon::Storm,
            What::After => Icon::Rainbow,
            What::Between => Icon::SunRain,
            What::Cosy => Icon::Umbrella,
            What::Walk => Icon::Palm,
            What::Neon => Icon::Neon,
            What::Moody => Icon::FoggyCity,
            What::Dawn => Icon::Dawn,
            What::Towers => Icon::TallClouds,
            What::SeaDawn => Icon::SeaFog,
            What::Lost => Icon::StreetLamp,
            What::SandSunset => Icon::SandSunset,
        }
    }

    /// It rained with thunder before.
    fn after_storm(&self) -> bool {
        self.other.is_some_and(Kind::is_stormy)
    }

    /// At most 21 letters.
    pub fn title(&self, r: &Report) -> &'static str {
        let l = r.language;
        match self.what {
            What::Perfect => l.say("Perfect day", "Giornata perfetta"),
            What::Beach => l.say("Beach weather", "Tempo da spiaggia"),
            What::Drive => l.say("Top-down drive", "Giro in cabrio"),
            What::Sunrise if fair(&self.sky) => l.say("Clear sunrise", "Alba limpida"),
            What::Sunrise => l.say("Colourful sunrise", "Alba accesa"),
            What::Sunset if fair(&self.sky) => l.say("Clear sunset", "Tramonto limpido"),
            What::Sunset => l.say("Colourful sunset", "Tramonto acceso"),
            What::Moonrise => l.say("Moonrise", "Sorge la luna"),
            What::Stars => l.say("Stargazing", "Notte di stelle"),
            What::FullMoon => l.say("Full moon night", "Notte di luna piena"),
            What::Calm => l.say("Calm before the storm", "Prima del temporale"),
            What::Lightning => l.say("Lightning show", "Spettacolo di fulmini"),
            What::After if self.after_storm() => l.say("After the storm", "Dopo il temporale"),
            What::After => l.say("After the rain", "Dopo la pioggia"),
            What::Between => l.say("Sun between showers", "Sole tra i rovesci"),
            What::Cosy => l.say("Cosy rain", "Pioggia rilassante"),
            What::Walk => l.say("Cool evening walk", "Passeggiata al fresco"),
            What::Neon => l.say("Neon on wet streets", "Neon sull'asfalto"),
            What::Moody => l.say("Moody city", "Città nella nebbia"),
            What::Towers => l.say("Big clouds at sunset", "Cumuli al tramonto"),
            What::SeaDawn => l.say("Sea fog at dawn", "Alba di nebbia marina"),
            What::Lost => l.say("Lost in the fog", "Persi nella nebbia"),
            What::SandSunset => l.say("Sunset after the dust", "Tramonto di sabbia"),
            What::Dawn if self.sky.kind == Kind::Fog => l.say("Fog at dawn", "Nebbia all'alba"),
            What::Dawn => l.say("Mist at dawn", "Foschia all'alba"),
        }
    }

    /// When: "From 11:08 to 13:30".
    pub fn when(&self, r: &Report) -> String {
        let l = r.language;
        match self.what {
            What::Sunrise => l.around(&r.time(self.from + 10)),
            What::Sunset | What::Towers | What::SandSunset => l.around(&r.time(self.to - 10)),
            What::Moonrise => l.around(&r.time(self.from)),
            _ if self.is_on(r) => l.until(&r.time(self.to)),
            // (What is known ends there, not the weather.)
            _ if self.to >= r.end => l.from(&r.time(self.from)),
            _ => l.from_until(&r.time(self.from), &r.time(self.to)),
        }
    }

    /// Why, in a few words, and in fewer.
    pub fn why(&self, r: &Report) -> [String; 2] {
        let (l, name) = (r.language, self.sky.name(r.language));
        let same = |s: &str| [s.to_string(), s.to_string()];
        match self.what {
            What::Perfect | What::Beach => match r.hottest((self.from, self.to)) {
                Some(t) => {
                    let up_to = format!("{} {}°", l.say("up to", "fino a"), t as i32);
                    [format!("{name}, {up_to}"), capital(&up_to)]
                }
                None => same(name),
            },
            What::Drive => match (r.play_until(self.from), r.play_until(self.to)) {
                (Some(a), Some(b)) => [format!("{}, {}", l.say("Dry", "Asciutto"), l.long_play(b - a).to_lowercase()), l.long_play(b - a)],
                _ => same(l.say("No rain at all", "Niente pioggia")),
            },
            What::Sunrise | What::Sunset if fair(&self.sky) => same(l.say("Hardly a cloud", "Quasi senza nuvole")),
            What::Sunrise | What::Sunset => match self.sky.kind {
                Kind::ScatteredClouds => same(l.say("Only scattered clouds", "Solo nubi sparse")),
                _ => same(l.say("Clouds with open sky", "Nubi e cielo aperto")),
            },
            What::Moonrise => same(l.say("A big moon, and open sky", "Una gran luna, cielo aperto")),
            What::Stars => {
                let middle = (self.from + self.to) / 2;
                same(match r.moon.map(|m| (m.is_up(middle), m.face(middle).lit)) {
                    Some((false, _)) => l.say("Clear, and no moon", "Sereno, senza luna"),
                    Some((true, lit)) if lit < 0.2 => l.say("Clear, almost no moon", "Sereno, quasi senza luna"),
                    Some((true, lit)) if lit > BIG => l.say("Clear, with a big moon", "Sereno, con una gran luna"),
                    _ => l.say("Not a cloud in the sky", "Nemmeno una nuvola"),
                })
            }
            What::FullMoon => same(l.say("Not a cloud before the moon", "Nemmeno una nuvola")),
            What::Calm => same(match self.other {
                Some(Kind::Hurricane) => l.say("A hurricane is coming", "Arriva un uragano"),
                Some(Kind::TropicalStorm) => l.say("A tropical storm is coming", "Arriva una tempesta"),
                _ => l.say("A thunderstorm is coming", "Arriva un temporale"),
            }),
            What::Lightning => same(l.say("Best from under a roof", "Meglio da sotto un tetto")),
            What::After => [l.say("Open sky after hours of rain", "Cielo aperto dopo la pioggia").into(), l.say("Open sky again", "Di nuovo cielo aperto").into()],
            What::Between if dry(&self.sky) => same(l.say("A break in the rain", "Una pausa nella pioggia")),
            What::Between => same(l.say("Showers with open sky", "Rovesci e cielo aperto")),
            What::Cosy => [format!("{name}, {}", l.say("no thunder", "senza tuoni")), l.say("No thunder", "Senza tuoni").into()],
            What::Walk => {
                let day = (self.from.div_euclid(DAY) * DAY + 10 * HOUR, self.from.div_euclid(DAY) * DAY + 18 * HOUR);
                match (r.warmth_then(self.from.max(r.now)), r.hottest(day)) {
                    (Some(now), Some(then)) => same(&l.cooler(now as i32, then as i32)),
                    _ => same(l.say("Cooler after a hot day", "Più fresco dopo il caldo")),
                }
            }
            What::Neon => [format!("{name}, {}", l.say("good for photos", "belle foto")), l.say("Good for photos", "Belle foto").into()],
            What::Moody => same(l.say("City lights in the fog", "Le luci nella nebbia")),
            What::Towers => {
                let side = l.say("lit from the side", "illuminate di lato");
                [format!("{}, {side}", l.say("Towering clouds", "Torri di nubi")), capital(side)]
            }
            What::SeaDawn => same(l.say("The coast fades from view", "La costa scompare")),
            What::Lost => same(l.say("Hardly a street in sight", "Le strade non si vedono più")),
            What::SandSunset => same(l.say("Dust still in the air", "Polvere ancora nell'aria")),
            What::Dawn => same(&l.sun_rises(&r.time(r.sun_on(self.to).0))),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::draw::{Font, Weight};
    use super::super::report::tests::{NOW, stormy, with};
    use super::super::words::Language;
    use super::*;
    use crate::moon::Moon;
    use crate::heat::Heat;
    use Kind::*;

    /// (It is 18:03 there.)
    const MIDNIGHT: i64 = NOW - 18 * 60 - 3;

    /// These weathers from so many minutes of today on, at an hour of today.
    fn at(hour: i64, list: &[(i64, Kind)]) -> Report {
        let mut r = with(list);
        r.now = MIDNIGHT + hour * 60;
        r.spans.iter_mut().for_each(|s| (s.from, s.play) = ((s.from - NOW + MIDNIGHT).max(r.now), (s.from - NOW - hour * 60).max(0) / 10));
        r.end = r.now + 2 * DAY;
        r
    }

    fn told(r: &Report) -> Vec<(What, String)> {
        r.moments().iter().map(|m| (m.what, m.when(r))).collect()
    }

    #[test]
    fn a_sunny_day_has_the_beach_a_drive_a_sunset_and_stars() {
        let r = at(9, &[(0, Overcast), (11 * 60, HighPressure), (14 * 60, ScatteredClouds), (20 * 60, Clear), (30 * 60, Rain)]);
        let want = [
            (What::Drive, "Until 22:00"),
            (What::Beach, "From 11:00 to 14:00"),
            (What::Sunset, "Around 19:30"),
            (What::Stars, "From 20:30 to 05:50"),
            // (Tomorrow's.)
            (What::Cosy, "From 07:00 to 20:00"),
            (What::Neon, "From 20:00 to 06:20"),
        ];
        assert_eq!(told(&r), want.map(|(w, t)| (w, t.to_string())));
        let (all, why) = (r.moments(), |m: &Moment| m.why(&r)[0].clone());
        assert_eq!([why(&all[0]), why(&all[1]), why(&all[2])], ["Dry, about 1 h 18 min of play", "High pressure, up to 25°", "Only scattered clouds"]);
        assert_eq!((all[2].title(&r), all[1].icon()), ("Colourful sunset", Icon::Beach));
    }

    #[test]
    fn a_wet_night_has_neon_and_a_storm_its_lightning() {
        let r = at(12, &[(0, Overcast), (21 * 60, Thunderstorm), (22 * 60, Shower), (28 * 60, Fog), (32 * 60, DarkOvercast), (34 * 60, Rain)]);
        let want = [
            (What::Drive, "Until 21:00"),
            (What::Calm, "From 20:00 to 21:00"),
            (What::Lightning, "From 21:00 to 22:00"),
            (What::Neon, "From 21:00 to 04:00"),
            (What::Moody, "From 04:00 to 04:50"),
            (What::Dawn, "From 04:50 to 08:00"),
            (What::Cosy, "From 10:00 to 20:00"),
            (What::Neon, "From 20:00 to 06:20"),
        ];
        assert_eq!(told(&r), want.map(|(w, t)| (w, t.to_string())));
        let all = r.moments();
        assert_eq!((all[5].title(&r), all[5].why(&r)[0].as_str()), ("Fog at dawn", "The sun rises at 06:50"));
        assert_eq!((all[4].title(&r), all[4].icon()), ("Moody city", Icon::FoggyCity));
        // Nobody is sent out into a hurricane.
        assert_eq!(at(12, &[(0, Hurricane)]).moments(), []);
    }

    #[test]
    fn what_is_nearly_over_or_too_short_is_left_out() {
        let rain = [(What::Cosy, "From 16:30 to 20:00"), (What::Neon, "From 20:00 to 06:20"), (What::Cosy, "From 07:00 to 20:00"), (What::Neon, "From 20:00 to 06:20")];
        assert_eq!(told(&at(16, &[(0, Sunny), (16 * 60 + 30, Rain)])), rain.map(|(w, t)| (w, t.to_string())));
        let r = at(16, &[(0, Sunny), (17 * 60, Overcast), (18 * 60, Rain)]);
        assert_eq!(told(&r)[0], (What::Beach, "Until 17:00".into()));
        // A sunset under a sky that is half overcast can't be seen.
        let mut r = at(16, &[(0, ScatteredClouds)]);
        assert!(r.moments().iter().any(|m| m.what == What::Sunset));
        r.spans[0].sky.as_mut().unwrap().mix = Some((Overcast, 40));
        assert!(r.moments().iter().all(|m| m.what != What::Sunset));
        assert_eq!(with(&[]).moments(), []);
    }

    /// The moments of today as they are known at an hour of it, with the weather before it, which was seen.
    fn seen(hour: i64, list: &[(i64, Kind)]) -> (Report, Vec<Moment>) {
        let mut r = at(hour, list);
        r.remember(&at(0, list), 0);
        let all = r.moments().into_iter().filter(|m| m.from < r.tomorrow()).collect();
        (r, all)
    }

    fn one(hour: i64, list: &[(i64, Kind)], what: What) -> Option<(&'static str, String)> {
        let (r, all) = seen(hour, list);
        all.iter().find(|m| m.what == what).map(|m| (m.title(&r), m.when(&r)))
    }

    #[test]
    fn a_perfect_day_is_dry_and_sunny_from_morning_to_evening() {
        let fine = [(0, Overcast), (7 * 60, Sunny), (12 * 60, ScatteredClouds), (15 * 60, Clouds), (17 * 60, Clear), (30 * 60, Rain)];
        let want = Some(("Perfect day", "From 08:00 to 19:30".to_string()));
        assert_eq!(one(6, &fine, What::Perfect), want);
        // The beach and a drive are part of it, and it goes on as long as there is a good part of it left.
        let (_, all) = seen(6, &fine);
        assert!(all.iter().all(|m| !matches!(m.what, What::Beach | What::Drive)), "{all:?}");
        assert_eq!(one(13, &fine, What::Perfect), Some(("Perfect day", "Until 19:30".into())));
        assert_eq!(one(19, &fine, What::Perfect), None);
        // A shower at noon, clouds for half of it, or too much heat, and it is none.
        assert_eq!(one(6, &[(0, Sunny), (12 * 60, Shower), (12 * 60 + 30, Sunny)], What::Perfect), None);
        assert_eq!(one(6, &[(0, Clouds), (13 * 60, Sunny)], What::Perfect), None);
        let mut hot = at(6, &fine);
        hot.spans[2].sky.as_mut().unwrap().heat = Some(Heat::Now(33));
        assert!(hot.moments().iter().all(|m| m.what != What::Perfect) && hot.moments().iter().any(|m| m.what == What::Beach));
    }

    #[test]
    fn the_rare_ones_take_the_place_of_the_usual_ones() {
        // Each weather with the sort of it, from an hour of today on.
        let of = |hour: i64, list: &[(i64, Kind, Option<Sort>)]| {
            let mut r = at(hour, &list.iter().map(|&(from, k, _)| (from, k)).collect::<Vec<_>>());
            r.spans.iter_mut().zip(list).for_each(|(s, &(.., sort))| s.sky.as_mut().unwrap().sorts[0] = sort);
            r
        };
        let some = |r: &Report, all: &[What]| -> Vec<(&str, String)> {
            r.moments().iter().filter(|m| all.contains(&m.what)).map(|m| (m.title(r), m.when(r))).collect()
        };
        let night = |sorts: [Option<Sort>; 2]| {
            let r = of(12, &[(0, Overcast, None), (22 * 60, Fog, sorts[0]), (27 * 60, Fog, sorts[1]), (32 * 60, Overcast, None)]);
            some(&r, &[What::Moody, What::Lost, What::Dawn, What::SeaDawn])
        };
        let is = |title, when: &str| (title, when.to_string());
        let (moody, lost) = (is("Moody city", "From 22:00 to 04:50"), is("Lost in the fog", "From 22:00 to 03:00"));
        let (dawn, sea) = (is("Fog at dawn", "From 04:50 to 08:00"), is("Sea fog at dawn", "From 04:50 to 08:00"));
        assert_eq!(night([None, None]), [moody.clone(), dawn.clone()]);
        assert_eq!(night([Some(Sort::Dense), None]), [lost.clone(), dawn.clone()]);
        assert_eq!(night([Some(Sort::Dense), Some(Sort::Sea)]), [lost, sea]);
        // Fog off the sea by night is the usual one, and so is dense fog in the morning.
        assert_eq!(night([Some(Sort::Sea), None]), [moody, dawn.clone()]);
        assert_eq!(night([Some(Sort::Sea), Some(Sort::Dense)]), [is("Lost in the fog", "From 03:00 to 04:50"), dawn]);

        let sunset = |sort, mix: Option<(Kind, u8)>, other| {
            let mut r = of(12, &[(0, ScatteredClouds, sort)]);
            let sky = r.spans[0].sky.as_mut().unwrap();
            (sky.mix, sky.sorts[1]) = (mix, other);
            r.end = r.tomorrow();
            some(&r, &[What::Sunset, What::Towers])
        };
        let (big, usual) = ([is("Big clouds at sunset", "Around 19:30")], [is("Colourful sunset", "Around 19:30")]);
        let building = Some(Sort::Building);
        assert_eq!([sunset(building, None, None), sunset(None, None, None)], [big.clone(), usual.clone()]);
        assert_eq!(sunset(None, Some((Sunny, 40)), building), big);
        assert_eq!(sunset(None, Some((Sunny, 20)), building), usual);
        // Neither can be seen under a closed sky.
        assert_eq!(sunset(building, Some((Overcast, 40)), None), []);
    }

    #[test]
    fn a_very_hot_day_has_a_cooler_evening() {
        let of = |day: i32, evening: i32| {
            let mut r = at(12, &[(0, Sunny), (19 * 60, Clear), (22 * 60, Rain)]);
            r.spans.iter_mut().zip([day, evening]).for_each(|(s, t)| s.sky.as_mut().unwrap().heat = Some(Heat::Now(t)));
            r.moments().into_iter().find(|m| m.what == What::Walk).map(|m| (m.when(&r), m.why(&r)[0].clone()))
        };
        assert_eq!(of(34, 29), Some(("From 19:10 to 22:00".into(), "29° after a day of 34°".into())));
        assert_eq!([of(34, 31), of(31, 24)], [None, None]);
    }

    #[test]
    fn a_storm_has_a_calm_before_it_and_open_sky_after_it() {
        let storm = [(0, Clear), (12 * 60, Clouds), (13 * 60, Thunderstorm), (15 * 60 + 30, Clouds), (16 * 60, Sunny), (30 * 60, Clouds)];
        let calm = Some(("Calm before the storm", "From 12:00 to 13:00".to_string()));
        let after = Some(("After the storm", "From 16:00 to 18:00".to_string()));
        assert_eq!((one(9, &storm, What::Calm), one(9, &storm, What::After)), (calm, after.clone()));
        // It is still known in the storm, and once that is over, though no plan has it any more.
        assert_eq!((one(14, &storm, What::Calm), one(14, &storm, What::After)), (None, after));
        assert_eq!(one(17, &storm, What::After), Some(("After the storm", "Until 18:00".into())));
        assert_eq!(one(18, &storm, What::After), None);
        // Rain without thunder, and a shower that is too short to have an after.
        let rain = |kind, to| [(0, Overcast), (9 * 60, kind), (to, Sunny), (30 * 60, Clouds)];
        assert_eq!(one(8, &rain(Rain, 12 * 60), What::After), Some(("After the rain", "From 12:00 to 14:00".into())));
        assert_eq!([one(8, &rain(Shower, 10 * 60), What::After), one(8, &rain(Rain, 12 * 60), What::Calm)], [None, None]);
        // Dry for a few minutes between two storms is no calm.
        assert_eq!(one(8, &[(0, Thunderstorm), (12 * 60, Clouds), (13 * 60, Thunderstorm), (15 * 60, Clouds)], What::Calm), None);
    }

    #[test]
    fn a_rainy_day_may_have_some_sun() {
        let breaks = [(0, Rain), (11 * 60, Sunny), (13 * 60, Rain), (30 * 60, Clouds)];
        assert_eq!(one(9, &breaks, What::Between), Some(("Sun between showers", "From 11:00 to 13:00".into())));
        assert_eq!(one(9, &breaks, What::Beach), None);
        // Without another shower it is the open sky after the rain.
        assert_eq!(one(9, &[(0, Rain), (11 * 60, Sunny)], What::Between), None);
    }

    #[test]
    fn a_big_moon_comes_up_and_the_full_one_has_the_night() {
        // The moon was new on 30 August 2019, so it is full two weeks on.
        let night = |nights: i64, kind| {
            let mut r = at(12, &[(0, kind)]);
            let on = crate::brain::clock_minutes(2019, 7, 29, 12, 0) + nights * DAY - r.now;
            r.spans.iter_mut().for_each(|s| s.from += on);
            (r.now, r.end) = (r.now + on, r.now + on + DAY);
            let all = r.moments();
            [What::Stars, What::FullMoon, What::Moonrise].map(|what| all.iter().any(|m| m.what == what))
        };
        assert_eq!(night(15, Clear), [false, true, false]);
        assert_eq!(night(1, Clear), [true, false, false]);
        let rising: Vec<i64> = (0..30).filter(|&n| night(n, Clear)[2]).collect();
        assert!(!rising.is_empty() && rising.iter().all(|&n| (14..22).contains(&n) && night(n, Clear)[0]), "{rising:?}");
        assert!((0..30).all(|n| night(n, Overcast) == [false; 3]));
    }

    #[test]
    fn the_games_moon_is_full_before_a_winters_morning() {
        use crate::{moon::tests::GAMES, sun::Day as Sun};
        let night = |sun: (i64, i64), sky: &[(i64, Kind)]| {
            let mut r = at(12, sky);
            (r.sun, r.moon) = (sun, Some(Moon { sun: Sun::of(sun).unwrap(), ..GAMES }));
            r.end = r.now + DAY;
            let all = r.moments();
            let of = |what| all.iter().find(|m| m.what == what).map(|m| m.when(&r));
            assert_eq!(of(What::Moonrise), None);
            (of(What::Stars), of(What::FullMoon))
        };
        let (winter, summer) = ((430, 1_065), (400, 1_210));
        assert_eq!(night(winter, &[(0, Clear)]), (None, Some("From 03:35 to 05:30".into())));
        // Not if it clouds over before, and not in the other seasons.
        assert_eq!(night(winter, &[(0, Clear), (26 * 60, Overcast)]), (Some("From 18:45 to 02:00".into()), None));
        // One that opens just then has it too, also after an evening that was clear for longer.
        assert_eq!(night(winter, &[(0, Overcast), (28 * 60, Clear)]), (None, Some("From 04:00 to 05:30".into())));
        let twice = [(0, Clear), (24 * 60, Overcast), (28 * 60, Clear)];
        assert_eq!(night(winter, &twice), (Some("From 18:45 to 00:00".into()), Some("From 04:00 to 05:30".into())));
        assert_eq!(night(winter, &[(0, Overcast), (29 * 60, Clear)]), (None, None));
        assert_eq!(night(summer, &[(0, Clear)]), (Some("From 21:10 to 05:40".into()), None));
        assert_eq!(night((419, 1_117), &[(0, Clear)]).1, None);
    }

    #[test]
    fn a_night_that_goes_on_after_what_is_known_has_no_end() {
        let mut r = at(12, &[(0, Clear)]);
        r.end = r.tomorrow() + DAY;
        let stars = |r: &Report| r.moments().iter().filter(|m| m.what == What::Stars).map(|m| m.when(r)).collect::<Vec<_>>();
        assert_eq!(stars(&r), ["From 20:30 to 05:50", "From 20:30"]);
        r.language = Language::Italian;
        assert_eq!(stars(&r)[1], "Dalle 20:30");
    }

    #[test]
    fn a_sandstorm_is_good_for_nothing_but_the_sunset_after_it() {
        // (The sun sets at 19:30.)
        let of = |list: &[(i64, Kind)], from: i64| {
            let mut r = at(8, list);
            let dust = r.spans.iter_mut().find(|s| s.from == MIDNIGHT + from * 60).unwrap();
            dust.sky.as_mut().unwrap().sorts[0] = Some(Sort::Dust);
            r
        };
        let today = |r: &Report| told(r).into_iter().filter(|(what, _)| *what < What::FullMoon).take_while(|(what, _)| *what != What::Stars).collect::<Vec<_>>();
        let sunset = (What::SandSunset, "Around 19:30".to_string());
        // Through the haze it leaves, or under an open sky, but not hours after it or while it is there.
        for behind in [Haze, Sunny, ScatteredClouds] {
            let r = of(&[(0, Sunny), (13 * 60, Haze), (17 * 60, behind)], 13);
            assert_eq!(today(&r)[..3], [(What::Drive, "Until 13:00".into()), (What::Beach, "From 10:00 to 13:00".into()), sunset.clone()], "{behind:?}");
        }
        assert!(today(&of(&[(0, Sunny), (8 * 60, Haze), (12 * 60, Sunny)], 8)).contains(&(What::Sunset, sunset.1.clone())));
        for r in [of(&[(0, Sunny), (16 * 60, Haze), (20 * 60, Sunny)], 16), of(&[(0, Sunny), (13 * 60, Haze), (17 * 60, Overcast)], 13)] {
            let on_the_day = r.moments().into_iter().filter(|m| m.from < r.tomorrow());
            assert_eq!(on_the_day.filter(|m| matches!(m.what, What::Sunset | What::SandSunset | What::Perfect)).count(), 0);
        }
        let r = of(&[(0, Sunny), (13 * 60, Haze), (17 * 60, Haze)], 13);
        let m = r.moments().into_iter().find(|m| m.what == What::SandSunset).unwrap();
        assert_eq!((m.title(&r), m.why(&r)[0].as_str(), m.icon()), ("Sunset after the dust", "Dust still in the air", Icon::SandSunset));
    }

    #[test]
    fn a_day_keeps_its_most_special_ones() {
        let r = at(6, &[(0, Clear)]);
        let of = |what| Moment { what, from: r.now + What::ALL.iter().position(|w| *w == what).unwrap() as i64, to: r.end, sky: r.sky.clone().unwrap(), other: None };
        assert!(What::ALL.is_sorted());
        let all: Vec<Moment> = What::ALL.map(of).into();
        let kept: Vec<What> = best(all.clone(), 6).iter().map(|m| m.what).collect();
        assert_eq!(kept, What::ALL[15..]);
        assert_eq!(best(all[..3].to_vec(), 6), all[..3]);
    }

    #[test]
    fn the_night_that_goes_on_is_told_after_midnight() {
        let r = at(1, &[(0, Clear), (4 * 60, Rain), (36 * 60, Clouds)]);
        assert_eq!(told(&r)[0], (What::Stars, "Until 04:00".into()));
    }

    #[test]
    fn stars_are_told_with_the_moon() {
        let r = |nights: i64| {
            let mut r = at(12, &[(0, Clear)]);
            // The moon was new on 30 August 2019.
            let on = crate::brain::clock_minutes(2019, 7, 29, 12, 0) + nights * DAY - r.now;
            r.spans.iter_mut().for_each(|s| s.from += on);
            (r.now, r.end) = (r.now + on, r.end + on);
            r.moments().iter().find(|m| m.what == What::Stars).unwrap().why(&r)[0].clone()
        };
        assert_eq!([r(0), r(15)], ["Clear, and no moon", "Clear, with a big moon"]);
        let mut unknown = at(12, &[(0, Clear)]);
        unknown.moon = None;
        assert_eq!(unknown.moments().last().unwrap().why(&unknown)[0], "Not a cloud in the sky");
    }

    #[test]
    fn the_texts_fit_on_the_page_and_in_an_alert() {
        let font = Font::new().unwrap();
        for language in [Language::English, Language::Italian] {
            for clock24 in [true, false] {
                let sorts = [(Fog, Sort::Dense), (Fog, Sort::Sea), (ScatteredClouds, Sort::Building)].map(|(k, sort)| (k, Some(sort)));
                for (k, sort) in Kind::ALL.map(|k| (k, None)).into_iter().chain(sorts) {
                    for hour in [1, 7, 11, 18] {
                        let mut r = Report { language, clock24, ..at(hour, &[(0, k), (19 * 60, Clear), (20 * 60, k), (40 * 60, Sunny)]) };
                        r.spans.iter_mut().filter_map(|s| s.sky.as_mut()).filter(|s| s.kind == k).for_each(|s| s.sorts[0] = sort);
                        for m in r.moments() {
                            let why = m.why(&r);
                            assert!(m.title(&r).chars().count() <= 21, "{}", m.title(&r));
                            for text in [m.title(&r), &m.when(&r), &why[1]] {
                                assert!(font.has(text), "{text}");
                                assert!(font.width(text, 22.0, Weight::Bold) < 326.0, "{text}");
                            }
                        }
                    }
                }
            }
        }
        assert!(!stormy().moments().is_empty());
    }
}
