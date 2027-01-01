//! What the app writes, in the game's language: English, or Italian. The place's name is the game's own
//! text, so it is in its language already.

use std::sync::atomic::{AtomicBool, Ordering};

use super::outlook::Chances;
use super::report::{Change, Sort, Time};
use crate::brain::{Kind, joaat};
use crate::moon::Phase;
use crate::season::{Mood, Season};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Language {
    /// Also for a game in a language the app doesn't have.
    #[default]
    English,
    Italian,
}

/// The game is in Italian, as last asked.
static ITALIAN: AtomicBool = AtomicBool::new(false);

/// Which day a time is on, as said in a sentence.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Day {
    Today,
    /// After midnight, before the day begins.
    Tonight,
    Tomorrow,
}

use Language::{English, Italian};

impl Language {
    /// By the game's number for it: the hash of "en", "it", "pt", "zh-hans" and so on.
    pub fn from_hash(h: u32) -> Language {
        if h == joaat("it") { Italian } else { English }
    }

    /// Keeps it for a page that has nothing else to go by.
    pub fn keep(self) {
        ITALIAN.store(self == Italian, Ordering::Relaxed);
    }

    pub fn kept() -> Language {
        if ITALIAN.load(Ordering::Relaxed) { Italian } else { English }
    }

    /// The one of these that is in this language.
    pub const fn say(self, english: &'static str, italian: &'static str) -> &'static str {
        match self {
            English => english,
            Italian => italian,
        }
    }

    /// What the app is called: after the game's own, "Weather" or "Meteo".
    pub const fn app(self) -> &'static str {
        self.say(super::NAME, "Meteo+")
    }

    /// A weather's name.
    pub const fn name(self, k: Kind) -> &'static str {
        match self {
            English => k.name(),
            Italian => italian(k)[0],
        }
    }

    pub const fn sandstorm(self) -> &'static str {
        self.say("Sandstorm", "Tempesta di sabbia")
    }

    /// A weather as part of a sentence, in a word or two: "drizzle".
    pub const fn noun(self, k: Kind) -> &'static str {
        match self {
            English => noun(k),
            Italian => italian(k)[1],
        }
    }

    /// A weather's name where there is little room.
    pub fn short_name(self, k: Kind) -> String {
        match (self, k) {
            // ("Tempesta" alone is the same as "Temporale" to a reader.)
            (Italian, Kind::TropicalStorm) => "Tempesta trop.".into(),
            _ => capital(self.noun(k)),
        }
    }

    /// So much of a weather, as part of a sentence: "a little haze", "some clouds".
    pub fn some(self, k: Kind, share: u8) -> String {
        const MUCH: u8 = 20;
        if self == Italian {
            let [_, _, some, little] = italian(k);
            return if share >= MUCH { some } else { little }.into();
        }
        let noun = noun(k);
        let much = match share {
            MUCH.. => "some",
            _ if noun.ends_with('s') => "a few",
            _ => "a little",
        };
        format!("{much} {noun}")
    }

    /// "01:11 tonight", "domani alle 10:14".
    fn when(self, how: How, t: &Time, day: Day) -> String {
        match (self, day) {
            (English, Day::Today) => t.to_string(),
            (English, _) => format!("{t}{}", self.day(day)),
            // "Dalle 18:33", but "domani dalle 10:14", and "fino a domani alle 10:14".
            (Italian, Day::Today) => how.with(t),
            (Italian, _) if how == How::Until => format!("fino a{} {}", self.day(day), How::At.with(t)),
            (Italian, _) => format!("{} {}", self.day(day).trim(), how.with(t)),
        }
    }

    const fn day(self, day: Day) -> &'static str {
        match day {
            Day::Today => "",
            Day::Tonight => self.say(" tonight", " stanotte"),
            Day::Tomorrow => self.say(" tomorrow", " domani"),
        }
    }

    pub fn rain_stops(self, t: &Time, day: Day) -> String {
        match self {
            English => format!("Rain stops at {}", self.when(How::At, t, day)),
            Italian => format!("Pioggia {}", self.when(How::Until, t, day)),
        }
    }

    pub fn rain_comes(self, storm: bool, t: &Time, day: Day) -> String {
        let what = if storm { self.say("Storms from", "Temporali") } else { self.say("Rain from", "Pioggia") };
        format!("{what} {}", self.when(How::From, t, day))
    }

    pub fn until_about(self, t: &Time, day: Day) -> String {
        match self {
            English => format!("Until about {}", self.when(How::At, t, day)),
            Italian => format!("{} circa", capital(&self.when(How::Until, t, day))),
        }
    }

    /// "Tomorrow at 08:10".
    pub fn today_or_tomorrow(self, t: &Time, tomorrow: bool) -> String {
        let day = if tomorrow { self.say("Tomorrow at", "Domani") } else { self.say("Today at", "Oggi") };
        format!("{day} {}", if self == Italian { How::At.with(t) } else { t.to_string() })
    }

    pub fn storms_start(self, t: &Time) -> String {
        match self {
            English => format!("Storms start at {t}"),
            Italian => format!("Temporali {}", How::From.with(t)),
        }
    }

    pub fn dry_from(self, t: &Time) -> String {
        match self {
            English => format!("Dry from {t}"),
            Italian => format!("Asciutto {}", How::From.with(t)),
        }
    }

    /// Rain from then on, to then, or now and again.
    pub fn rain_from(self, from: &Time, to: Option<&Time>) -> String {
        match (self, to) {
            (English, None) => format!("Rain from {from}"),
            (English, Some(to)) => format!("Rain from {from} to {to}"),
            (Italian, None) => format!("Pioggia {}", How::From.with(from)),
            (Italian, Some(to)) => format!("Pioggia {} {}", How::From.with(from), How::At.with(to)),
        }
    }

    pub fn rain_on_and_off(self, from: &Time) -> String {
        match self {
            English => format!("Rain on and off from {from}"),
            Italian => format!("Pioggia a tratti {}", How::From.with(from)),
        }
    }

    /// "Now, until 18:33".
    pub fn now_until(self, t: &Time) -> String {
        match self {
            English => format!("Now, until {t}"),
            Italian => format!("Ora, {}", How::Until.with(t)),
        }
    }

    /// "Around 17:00".
    pub fn around(self, t: &Time) -> String {
        match self {
            English => format!("Around {t}"),
            Italian => capital(&How::Toward.with(t)),
        }
    }

    /// "Until 19:30".
    pub fn until(self, t: &Time) -> String {
        match self {
            English => format!("Until {t}"),
            Italian => capital(&How::Until.with(t)),
        }
    }

    /// "From 17:00 to 19:30".
    pub fn from_until(self, from: &Time, to: &Time) -> String {
        // ("From 10:30 to 11:30 AM": shorter, and it says as much.)
        let from = &Time { half: from.half.filter(|_| from.half != to.half), ..from.clone() };
        match self {
            English => format!("From {}", self.from_to(from, to)),
            Italian => capital(&self.from_to(from, to)),
        }
    }

    /// "Take cover by 19:00".
    pub fn take_cover(self, by: &Time) -> String {
        match self {
            English => format!("Take cover by {by}"),
            Italian => format!("Al riparo {}", How::By.with(by)),
        }
    }

    /// "38° around 15:00", or now.
    pub fn degrees(self, degrees: i32, around: Option<&Time>) -> String {
        match (self, around) {
            (_, None) => format!("{degrees}° {}", self.say("now", "adesso")),
            (English, Some(t)) => format!("{degrees}° around {t}"),
            (Italian, Some(t)) => format!("{degrees}° {}", How::Toward.with(t)),
        }
    }

    /// "From 20:30".
    pub fn from(self, t: &Time) -> String {
        match self {
            English => format!("From {t}"),
            Italian => capital(&How::From.with(t)),
        }
    }

    /// "Today, 24° to 31°".
    pub fn today(self, degrees: Option<(i32, i32)>) -> String {
        self.day_of(self.say("Today", "Oggi"), degrees)
    }

    pub fn tomorrow(self, degrees: Option<(i32, i32)>) -> String {
        self.day_of(self.say("Tomorrow", "Domani"), degrees)
    }

    fn day_of(self, day: &str, degrees: Option<(i32, i32)>) -> String {
        match degrees {
            None => day.into(),
            Some((low, high)) if low == high => format!("{day}, {low}°"),
            Some((low, high)) => format!("{day}, {low}° {} {high}°", self.say("to", "a")),
        }
    }

    /// How likely something is on a day: "Friday, 60% chance".
    pub fn likely(self, day: &str, chance: f32) -> String {
        match (self, self.percent(chance)) {
            (English, percent) => format!("{day}, {percent} chance"),
            (Italian, percent) if percent.starts_with('>') => format!("{day}, oltre il {}", &percent[1..]),
            (Italian, percent) => format!("{day}, al {percent}"),
        }
    }

    /// What a day is to be like, for a forecast that has changed: "Friday: rain". (Without "now", which reads as
    /// if it were so already.)
    pub fn day_is(self, day: &str, sort: Sort) -> String {
        match (self, sort) {
            (Italian, Sort::Sun) => format!("{day}: soleggiato"),
            _ => format!("{day}: {}", sort.short_words(self)),
        }
    }

    /// "Sun from 15:00".
    pub fn sky_from(self, night: bool, t: &Time) -> String {
        let what = if night { self.say("Clear", "Sereno") } else { self.say("Sun", "Sole") };
        match self {
            English => format!("{what} from {t}"),
            Italian => format!("{what} {}", How::From.with(t)),
        }
    }

    /// "10:14 to 12:55".
    pub fn from_to(self, from: &Time, to: &Time) -> String {
        match self {
            English => format!("{from} to {to}"),
            Italian => format!("{} {}", How::From.with(from), How::At.with(to)),
        }
    }

    /// How long until the rain changes, of play: "In about 3 minutes of play, tomorrow".
    pub fn in_play(self, change: &Change, day: Day) -> String {
        let (long, day) = (self.play(change.play), self.day(day));
        let comma = if day.is_empty() { "" } else { "," };
        match self {
            English => format!("In {long} of play{comma}{day}"),
            Italian => format!("Tra {long} di gioco{comma}{day}"),
        }
    }

    /// How long until something, of play: "In about 48 minutes", and the rest of it.
    pub fn in_play_of(self, minutes: i64) -> [String; 2] {
        [format!("{} {}", self.say("In", "Tra"), self.play(minutes)), self.say("of play", "di gioco").into()]
    }

    /// "About 1 h 10 min of play".
    pub fn long_play(self, minutes: i64) -> String {
        format!("{} {}", capital(&self.play(minutes)), self.say("of play", "di gioco"))
    }

    /// "Tuesday 27 August": the weekday counts from Monday, the month from January, both from 0.
    pub fn date(self, (month, day, weekday): (usize, i64, usize)) -> String {
        format!("{} {day} {}", capital(self.weekday(weekday)), self.month(month))
    }

    pub const fn season(self, season: Season) -> &'static str {
        match season {
            Season::Winter => self.say("Winter", "Inverno"),
            Season::Spring => self.say("Spring", "Primavera"),
            Season::Summer => self.say("Summer", "Estate"),
            Season::Autumn => self.say("Autumn", "Autunno"),
        }
    }

    pub const fn this_season(self, season: Season) -> &'static str {
        match season {
            Season::Winter => self.say("This winter", "Quest'inverno"),
            Season::Spring => self.say("This spring", "Questa primavera"),
            Season::Summer => self.say("This summer", "Quest'estate"),
            Season::Autumn => self.say("This autumn", "Quest'autunno"),
        }
    }

    pub const fn season_begins(self, season: Season) -> &'static str {
        match season {
            Season::Winter => self.say("Winter begins", "Inizia l'inverno"),
            Season::Spring => self.say("Spring begins", "Inizia la primavera"),
            Season::Summer => self.say("Summer begins", "Inizia l'estate"),
            Season::Autumn => self.say("Autumn begins", "Inizia l'autunno"),
        }
    }

    /// When a season comes that is `days` off, on that day: "Autumn from Sunday", or "Autumn in 8 days".
    pub fn season_comes(self, season: Season, days: i64, weekday: &str) -> String {
        let name = self.season(season);
        match (self, days) {
            (English, ..=1) => format!("{name} from tomorrow"),
            (Italian, ..=1) => format!("{name} da domani"),
            (English, 2..=6) => format!("{name} from {weekday}"),
            (Italian, 2..=6) => format!("{name} da {}", weekday.to_lowercase()),
            (English, _) => format!("{name} in {days} days"),
            (Italian, _) => format!("{name} tra {days} giorni"),
        }
    }

    /// What a season is known for, as a forecast puts it: "Frequent fog".
    pub const fn mood(self, mood: Mood) -> &'static str {
        match mood {
            Mood::Stormy => self.say("High storm activity", "Temporali frequenti"),
            Mood::Calm => self.say("Low storm activity", "Pochi temporali"),
            Mood::Sunny => self.say("Abundant sunshine", "Ampio soleggiamento"),
            Mood::Grey => self.say("High cloud cover", "Alta nuvolosità"),
            Mood::Foggy => self.say("Frequent fog", "Nebbie frequenti"),
            Mood::Showery => self.say("Frequent showers", "Rovesci frequenti"),
            Mood::Hazy => self.say("Persistent heat haze", "Afa persistente"),
            Mood::Tropical => self.say("High tropical activity", "Alta attività tropicale"),
            Mood::Electric => self.say("Frequent lightning", "Alta attività elettrica"),
            Mood::Crisp => self.say("Frequent cold fronts", "Fronti freddi frequenti"),
            Mood::Mild => self.say("Few cold fronts", "Pochi fronti freddi"),
            Mood::Dramatic => self.say("Towering clouds", "Nubi cumuliformi"),
            Mood::Early => self.say("Early onset", "Inizio anticipato"),
            Mood::Late => self.say("Late onset", "Inizio ritardato"),
            Mood::Drizzly => self.say("Frequent drizzle", "Pioviggini frequenti"),
        }
    }

    /// The page of a season that is over.
    pub const fn season_summary(self, season: Season) -> &'static str {
        match season {
            Season::Winter => self.say("Winter summary", "Riepilogo inverno"),
            Season::Spring => self.say("Spring summary", "Riepilogo primavera"),
            Season::Summer => self.say("Summer summary", "Riepilogo estate"),
            Season::Autumn => self.say("Autumn summary", "Riepilogo autunno"),
        }
    }

    /// "Summer summary available".
    pub fn season_summary_there(self, season: Season) -> String {
        format!("{} {}", self.season_summary(season), self.say("available", "disponibile"))
    }

    pub const fn season_is_over(self, season: Season) -> &'static str {
        match season {
            Season::Winter => self.say("Winter has ended", "Inverno terminato"),
            Season::Spring => self.say("Spring has ended", "Primavera terminata"),
            Season::Summer => self.say("Summer has ended", "Estate terminata"),
            Season::Autumn => self.say("Autumn has ended", "Autunno terminato"),
        }
    }

    /// The sorts of days a season is counted in: sunny, cloudy, rainy, stormy.
    const fn sort_of_day(self, sort: usize) -> &'static str {
        match sort {
            0 => self.say("sunny", "sole"),
            1 => self.say("cloudy", "nuvole"),
            2 => self.say("rainy", "pioggia"),
            _ => self.say("stormy", "temporali"),
        }
    }

    /// So many days of a sort: "7 sunny days", or "4 stormy" after others.
    pub fn days_of(self, sort: usize, days: usize, first: bool) -> String {
        let sort = self.sort_of_day(sort);
        match (self, first, days) {
            (English, true, 1) => format!("1 {sort} day"),
            (English, true, _) => format!("{days} {sort} days"),
            (English, false, _) => format!("{days} {sort}"),
            (Italian, true, 1) => format!("1 giorno di {sort}"),
            (Italian, true, _) => format!("{days} giorni di {sort}"),
            (Italian, false, _) => format!("{days} di {sort}"),
        }
    }

    /// Two sorts of days in few letters: "7 sunny days, 4 stormy".
    pub fn few_days_of(self, (a, many): (usize, usize), (b, more): (usize, usize)) -> String {
        match self {
            English => format!("{}, {more} {}", self.days_of(a, many, true), self.sort_of_day(b)),
            Italian => format!("{} {many}, {} {more}", capital(self.sort_of_day(a)), self.sort_of_day(b)),
        }
    }

    /// Which day of so many it is: "day 10 of 14".
    pub fn season_day(self, day: u32, days: u32) -> String {
        format!("{} {day} {} {days}", self.say("day", "giorno"), self.say("of", "di"))
    }

    /// How much longer tomorrow is, or shorter: "4 min less tomorrow".
    pub fn longer_tomorrow(self, minutes: i64) -> String {
        let much = minutes.abs();
        match (self, minutes) {
            (_, 0) => self.say("The same tomorrow", "Domani uguale").into(),
            (English, 1..) => format!("{much} min more tomorrow"),
            (English, _) => format!("{much} min less tomorrow"),
            (Italian, 1..) => format!("Domani {much} min in più"),
            (Italian, _) => format!("Domani {much} min in meno"),
        }
    }

    /// How a day is that has most of a sort of weather.
    pub const fn mostly(self, sort: Sort) -> &'static str {
        match sort {
            Sort::Sun => self.say("Mostly sunny", "Per lo più soleggiato"),
            Sort::Clouds => self.say("Mostly cloudy", "Per lo più nuvoloso"),
            Sort::Overcast => self.say("Mostly overcast", "Per lo più coperto"),
            Sort::Mist => self.say("Mist or fog", "Foschia o nebbia"),
            Sort::Sandstorm => self.sandstorm(),
            Sort::Drizzle => self.say("Drizzle at times", "Pioviggine a tratti"),
            Sort::Rain => self.say("Rain at times", "Pioggia a tratti"),
            Sort::Storms => self.say("Storms at times", "Temporali a tratti"),
            Sort::Hurricane => self.say("Hurricane", "Uragano"),
        }
    }

    /// A chance (0 to 1), in tens: they are worked out no finer than that.
    pub fn percent(self, chance: f32) -> String {
        match (chance * 10.0).round() as u32 {
            0 => "<5%".into(),
            10 => ">95%".into(),
            tens => format!("{tens}0%"),
        }
    }

    /// How likely rain is, and a storm or a hurricane if one may come: "Rain 60%, storms 20%". And in fewer
    /// letters.
    pub fn chances(self, c: &Chances) -> [String; 2] {
        const MAY_COME: f32 = 0.05;
        let rain = format!("{} {}", self.say("Rain", "Pioggia"), self.percent(c.rain));
        let (more, less, chance) = if c.hurricane >= MAY_COME {
            (self.say("hurricane", "uragano"), self.say("hurricane", "uragano"), c.hurricane)
        } else if c.storm >= MAY_COME {
            (self.say("storms", "temporali"), self.say("storms", "temp."), c.storm)
        } else {
            return [rain.clone(), rain];
        };
        [more, less].map(|word| format!("{rain}, {word} {}", self.percent(chance)))
    }

    pub fn weekday(self, i: usize) -> &'static str {
        const ENGLISH: [&str; 7] = ["Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday", "Sunday"];
        const ITALIAN: [&str; 7] = ["lunedì", "martedì", "mercoledì", "giovedì", "venerdì", "sabato", "domenica"];
        self.say(ENGLISH[i % 7], ITALIAN[i % 7])
    }

    fn month(self, i: usize) -> &'static str {
        #[rustfmt::skip]
        const ENGLISH: [&str; 12] =
            ["January", "February", "March", "April", "May", "June", "July", "August", "September", "October", "November", "December"];
        #[rustfmt::skip]
        const ITALIAN: [&str; 12] =
            ["gennaio", "febbraio", "marzo", "aprile", "maggio", "giugno", "luglio", "agosto", "settembre", "ottobre", "novembre", "dicembre"];
        self.say(ENGLISH[i % 12], ITALIAN[i % 12])
    }

    /// What the moon of a night is called: `more` of it is lit each night.
    pub const fn moon(self, phase: Phase, more: Option<bool>) -> &'static str {
        match (phase, more) {
            (Phase::New, _) => self.say("New moon", "Luna nuova"),
            (Phase::Crescent, Some(true)) => self.say("Waxing crescent", "Falce crescente"),
            (Phase::Quarter, Some(true)) => self.say("First quarter", "Primo quarto"),
            (Phase::Gibbous, Some(true)) => self.say("Waxing moon", "Luna crescente"),
            (Phase::Full, _) => self.say("Full moon", "Luna piena"),
            (Phase::Gibbous, Some(false)) => self.say("Waning moon", "Luna calante"),
            (Phase::Quarter, Some(false)) => self.say("Last quarter", "Ultimo quarto"),
            (Phase::Crescent, Some(false)) => self.say("Waning crescent", "Falce calante"),
            (Phase::Crescent, None) => self.say("Crescent moon", "Falce di luna"),
            (Phase::Quarter, None) => self.say("Half moon", "Mezza luna"),
            (Phase::Gibbous, None) => self.say("Gibbous moon", "Luna gibbosa"),
        }
    }

    /// "8% lit", "Illuminata all'8%".
    pub fn lit(self, percent: i64) -> String {
        match (self, percent) {
            (English, _) => format!("{percent}% lit"),
            (Italian, 0) => "Illuminata allo 0%".into(),
            // (Uno, otto, undici, ottanta...)
            (Italian, 1 | 8 | 11 | 80..=89) => format!("Illuminata all'{percent}%"),
            (Italian, _) => format!("Illuminata al {percent}%"),
        }
    }

    /// "Fullest at 5:30, 88%": of a moon that is the same every night.
    pub fn moon_most(self, at: &Time, percent: i64) -> String {
        match self {
            English => format!("Fullest at {at}, {percent}%"),
            Italian => format!("Più piena {}, {percent}%", How::At.with(at)),
        }
    }

    /// "Full moon on Friday", or on a date further off.
    pub fn moon_on(self, phase: Phase, soon: bool, (month, day, weekday): (usize, i64, usize)) -> String {
        let moon = self.moon(phase, None);
        match (self, soon) {
            (English, true) => format!("{moon} on {}", self.weekday(weekday)),
            (Italian, true) => format!("{moon} {}", self.weekday(weekday)),
            (English, false) => format!("{moon} on {day} {}", self.month(month)),
            // "Il primo settembre", but "l'8" and "l'11".
            (Italian, false) => match day {
                1 => format!("{moon} il primo {}", self.month(month)),
                8 | 11 => format!("{moon} l'{day} {}", self.month(month)),
                _ => format!("{moon} il {day} {}", self.month(month)),
            },
        }
    }

    /// "Full moon in 12 days".
    pub fn moon_in(self, phase: Phase, days: i64) -> String {
        format!("{} {} {days} {}", self.moon(phase, None), self.say("in", "tra"), self.say("days", "giorni"))
    }

    /// The moon comes up then, or goes down.
    pub fn moon_turns(self, up: bool, t: &Time) -> String {
        match (self, up) {
            (English, false) => format!("Rises at {t}"),
            (English, true) => format!("Up until {t}"),
            (Italian, false) => format!("Sorge {}", How::At.with(t)),
            (Italian, true) => format!("Tramonta {}", How::At.with(t)),
        }
    }

    /// "Up to 30° around 13:15", or down to it.
    pub fn warmest(self, up: bool, degrees: i32, t: &Time) -> String {
        let to = if up { self.say("Up to", "Fino a") } else { self.say("Down to", "Giù fino a") };
        match self {
            English => format!("{to} {degrees}° around {t}"),
            Italian => format!("{to} {degrees}° {}", How::Toward.with(t)),
        }
    }

    /// "Cooler from 13:30".
    pub fn warmer_from(self, warmer: bool, t: &Time) -> String {
        let what = if warmer { self.say("Warmer", "Più caldo") } else { self.say("Cooler", "Più fresco") };
        match self {
            English => format!("{what} from {t}"),
            Italian => format!("{what} {}", How::From.with(t)),
        }
    }

    /// The evening's degrees, and the day's: "26° after a day of 34°".
    pub fn cooler(self, now: i32, day: i32) -> String {
        match self {
            English => format!("{now}° after a day of {day}°"),
            Italian => format!("{now}° dopo un giorno a {day}°"),
        }
    }

    pub fn sun_rises(self, t: &Time) -> String {
        match self {
            English => format!("The sun rises at {t}"),
            Italian => format!("Il sole sorge {}", How::At.with(t)),
        }
    }

    pub fn sunset_at(self, t: &Time) -> String {
        match self {
            English => format!("Sunset at {t}"),
            Italian => format!("Tramonto {}", How::At.with(t)),
        }
    }

    /// Play time in words: "about 3 minutes", "about 1 h 10 min".
    fn play(self, minutes: i64) -> String {
        let about = self.say("about", "circa");
        match minutes {
            ..1 => self.say("less than a minute", "meno di un minuto").into(),
            1 => format!("{about} {}", self.say("a minute", "un minuto")),
            2..60 => format!("{about} {minutes} {}", self.say("minutes", "minuti")),
            _ => format!("{about} {} h {:02} min", minutes / 60, minutes % 60),
        }
    }
}

/// What a time of day is to a sentence. In Italian it changes the word before it.
#[derive(Clone, Copy, PartialEq, Eq)]
enum How {
    At,
    From,
    Until,
    Toward,
    By,
}

impl How {
    /// In Italian: "alle 18:33", but "all'01:11" (one o'clock is the only hour that is not plural).
    fn with(self, t: &Time) -> String {
        let one = t.text.split(':').next().is_some_and(|h| h.parse() == Ok(1));
        let word = match (self, one) {
            (How::At, false) => "alle ",
            (How::At, true) => "all'",
            (How::From, false) => "dalle ",
            (How::From, true) => "dall'",
            (How::Until, false) => "fino alle ",
            (How::Until, true) => "fino all'",
            (How::Toward, false) => "verso le ",
            (How::Toward, true) => "verso l'",
            (How::By, false) => "entro le ",
            (How::By, true) => "entro l'",
        };
        format!("{word}{t}")
    }
}

pub fn capital(s: &str) -> String {
    let mut c = s.chars();
    c.next().map_or(String::new(), |first| first.to_uppercase().chain(c).collect())
}

/// A weather in English as part of a sentence: "some drizzle".
const fn noun(k: Kind) -> &'static str {
    match k {
        Kind::Sunny => "sun",
        Kind::Clear => "clear sky",
        Kind::HighPressure => "high pressure",
        Kind::Misty => "mist",
        Kind::Fog => "fog",
        Kind::Haze => "haze",
        Kind::ScatteredClouds | Kind::Clouds => "clouds",
        Kind::MixedSky => "mixed sky",
        Kind::LightOvercast => "light overcast",
        Kind::Overcast => "overcast",
        Kind::MixedHeavy => "heavy clouds",
        Kind::DarkOvercast => "dark overcast",
        Kind::Drizzle => "drizzle",
        Kind::ShowerClear | Kind::ShowerMixed | Kind::Shower => "showers",
        Kind::Rain => "rain",
        Kind::HeavyRain => "heavy rain",
        Kind::Thunder => "thunder",
        Kind::ThunderLightning => "lightning",
        Kind::Thunderstorm => "storms",
        Kind::TropicalStorm => "tropical storms",
        Kind::Hurricane => "hurricane",
    }
}

/// A weather in Italian: its name, and as part of a sentence: in a word, some of it, and a little of it.
/// The names are the game's own where it has one for that weather alone; it calls a dark overcast
/// "Soleggiato con nubi" too, and drizzle and every shower "Pioggia leggera".
const fn italian(k: Kind) -> [&'static str; 4] {
    match k {
        Kind::Sunny => ["Soleggiato", "sole", "sprazzi di sole", "poco sole"],
        Kind::Clear => ["Sereno", "schiarite", "schiarite", "rare schiarite"],
        Kind::HighPressure => ["Alta pressione", "alta pressione", "alta pressione", "alta pressione"],
        Kind::Misty => ["Foschia", "foschia", "un po' di foschia", "lieve foschia"],
        Kind::Fog => ["Nebbia", "nebbia", "un po' di nebbia", "lieve nebbia"],
        Kind::Haze => ["Afa", "afa", "un po' di afa", "lieve afa"],
        Kind::ScatteredClouds => ["Nubi sparse", "nubi sparse", "nubi sparse", "poche nubi"],
        Kind::Clouds => ["Nuvoloso", "nubi", "un po' di nubi", "poche nubi"],
        Kind::MixedSky => ["Soleggiato con nubi", "sole e nubi", "sole e nubi", "sole e nubi"],
        Kind::LightOvercast => ["Cielo velato", "velato", "cielo velato", "cielo velato"],
        Kind::Overcast => ["Coperto", "coperto", "a tratti coperto", "a tratti coperto"],
        Kind::MixedHeavy => ["Molto nuvoloso", "nubi dense", "nubi dense", "poche nubi dense"],
        Kind::DarkOvercast => ["Cielo plumbeo", "nubi scure", "nubi scure", "poche nubi scure"],
        Kind::Drizzle => ["Pioviggine", "pioviggine", "un po' di pioviggine", "poca pioviggine"],
        Kind::ShowerClear => ["Rovesci e schiarite", "rovesci", "qualche rovescio", "rari rovesci"],
        Kind::ShowerMixed => ["Rovesci e nubi", "rovesci", "qualche rovescio", "rari rovesci"],
        Kind::Shower => ["Rovesci", "rovesci", "qualche rovescio", "rari rovesci"],
        Kind::Rain => ["Pioggia", "pioggia", "un po' di pioggia", "poca pioggia"],
        Kind::HeavyRain => ["Pioggia intensa", "scrosci", "forti scrosci", "rari scrosci"],
        Kind::Thunder => ["Tuoni", "tuoni", "alcuni tuoni", "rari tuoni"],
        Kind::ThunderLightning => ["Tuoni e fulmini", "fulmini", "alcuni fulmini", "rari fulmini"],
        Kind::Thunderstorm => ["Temporale", "temporali", "temporali sparsi", "rari temporali"],
        Kind::TropicalStorm => ["Tempesta tropicale", "tempesta tropicale", "tempesta tropicale", "tempesta tropicale"],
        Kind::Hurricane => ["Uragano", "uragano", "uragano", "uragano"],
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_games_language_is_known_by_its_hash() {
        // As the game's scripts compare it.
        assert_eq!(Language::from_hash(383_825_714), Italian);
        assert_eq!(Language::from_hash(140_877_528), English);
        assert_eq!(Language::from_hash(0), English);
    }

    #[test]
    fn one_oclock_has_no_plural_in_italian() {
        let t = |text: &str, half| Time { text: text.into(), half };
        assert_eq!(How::At.with(&t("01:11", None)), "all'01:11");
        assert_eq!(How::From.with(&t("1:11", Some("PM"))), "dall'1:11 PM");
        assert_eq!(How::Until.with(&t("11:01", None)), "fino alle 11:01");
        assert_eq!(How::From.with(&t("21:01", None)), "dalle 21:01");
        assert_eq!(Italian.around(&t("01:10", None)), "Verso l'01:10");
        assert_eq!(Italian.take_cover(&t("1:00", Some("AM"))), "Al riparo entro l'1:00 AM");
    }

    #[test]
    fn play_time_reads_well() {
        for (minutes, english, italian) in [
            (0, "less than a minute", "meno di un minuto"),
            (1, "about a minute", "circa un minuto"),
            (3, "about 3 minutes", "circa 3 minuti"),
            (70, "about 1 h 10 min", "circa 1 h 10 min"),
        ] {
            assert_eq!((English.play(minutes).as_str(), Italian.play(minutes).as_str()), (english, italian));
        }
    }
}
