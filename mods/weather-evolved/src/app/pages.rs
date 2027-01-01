//! The app's pages: the first one with its cards, and what each card opens. The look is the game's own
//! Weather app's, with more in it: sizes and places were measured on pictures of that.

// (Where a text goes takes that many.)
#![allow(clippy::too_many_arguments)]

mod alerts;
mod bar;
mod days;
mod moments;
mod recap;
mod season;
mod settings;
mod sky;
mod temperature;

use std::collections::HashMap;
use std::collections::hash_map::Entry;

use tiny_skia::{IntSize, Pixmap};
use zune_jpeg::JpegDecoder;
use zune_jpeg::zune_core::bytestream::ZCursor;

use super::draw::{Align, Canvas, Font, HEIGHT, Icon, Ink, RAIN, SMALLEST, Sign, WHITE, WIDTH, Weight, glass, season_ink};
use super::report::{DAY, Report, Sky, Time, Warning, Wet};
use super::words::{Day, Language, capital};
use super::{Card, Page, Tab, Ui};
use crate::brain::Kind;
use crate::season::Season;

/// Where the cards are, and how round.
const LEFT: f32 = 27.0;
const WIDE: f32 = 458.0;
const RIGHT: f32 = LEFT + WIDE;
const ROUND: f32 = 9.0;
/// The strip at the top with the place.
const HEADER: f32 = 84.0;
/// Where the bar with the tabs begins: a page is seen down to there.
const FLOOR: f32 = HEIGHT as f32 - bar::TALL;
/// The heading of a card.
const TITLE: f32 = 56.0;
/// The rows of the coming weathers, and how many the first page has.
const ROW: f32 = 57.0;
const MOST_ROWS: usize = 7;
const BODY: Ink = glass(0.09);
const HEAD: Ink = glass(0.16);
const RED: Ink = ([0xC2, 0x3A, 0x26], 1.0);
/// The size the letters of "AM" and "PM" have beside their time, which they stand up from.
const HALF: f32 = 0.56;

/// What is behind the page.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Backdrop {
    Clear,
    Night,
    Clouds,
    CloudNight,
    Overcast,
    Drizzle,
    Storm,
    Hurricane,
    Sandstorm,
}

impl Backdrop {
    /// For a weather, and whether it is the day's picture darkened for the night.
    fn of(sky: Option<&Sky>, night: bool) -> (Backdrop, bool) {
        let by = |day, dark| (if night { dark } else { day }, false);
        let darker = |b| (b, night);
        let Some(sky) = sky else { return by(Backdrop::Clouds, Backdrop::CloudNight) };
        match sky.kind {
            _ if sky.is_sandstorm() => darker(Backdrop::Sandstorm),
            Kind::Sunny | Kind::Clear | Kind::HighPressure | Kind::Haze => by(Backdrop::Clear, Backdrop::Night),
            Kind::ScatteredClouds | Kind::Clouds | Kind::MixedSky => by(Backdrop::Clouds, Backdrop::CloudNight),
            Kind::LightOvercast | Kind::Overcast | Kind::MixedHeavy | Kind::Misty | Kind::Fog => by(Backdrop::Overcast, Backdrop::CloudNight),
            Kind::Drizzle | Kind::ShowerClear | Kind::ShowerMixed | Kind::Shower | Kind::Rain | Kind::HeavyRain => darker(Backdrop::Drizzle),
            Kind::Thunder | Kind::ThunderLightning | Kind::Thunderstorm => darker(Backdrop::Storm),
            Kind::DarkOvercast | Kind::TropicalStorm | Kind::Hurricane => darker(Backdrop::Hurricane),
        }
    }

    const fn file(self) -> &'static [u8] {
        match self {
            Backdrop::Clear => include_bytes!("../../assets/app/clear.jpg"),
            Backdrop::Night => include_bytes!("../../assets/app/night.jpg"),
            Backdrop::Clouds => include_bytes!("../../assets/app/clouds.jpg"),
            Backdrop::CloudNight => include_bytes!("../../assets/app/cloudnight.jpg"),
            // (With its light through the sand: see `read`.)
            Backdrop::Overcast | Backdrop::Sandstorm => include_bytes!("../../assets/app/overcast.jpg"),
            Backdrop::Drizzle => include_bytes!("../../assets/app/grey.jpg"),
            Backdrop::Storm => include_bytes!("../../assets/app/storm.jpg"),
            Backdrop::Hurricane => include_bytes!("../../assets/app/hurricane.jpg"),
        }
    }

    fn read(self, dark: bool) -> Option<Pixmap> {
        let rgb = JpegDecoder::new(ZCursor::new(self.file())).decode().ok()?;
        // The night is a little blue.
        let [r, g, b] = match self {
            Backdrop::Sandstorm if dark => [58, 46, 34],
            Backdrop::Sandstorm => [100, 79, 53],
            _ if dark => [56, 58, 66],
            _ => [100; 3],
        };
        let part = |v: u8, percent: u32| (v as u32 * percent / 100) as u8;
        let rgba = rgb.as_chunks::<3>().0.iter().flat_map(|p| [part(p[0], r), part(p[1], g), part(p[2], b), 255]).collect();
        Pixmap::from_vec(rgba, IntSize::from_wh(WIDTH, HEIGHT)?)
    }
}

/// The font, and the pictures read so far.
pub struct Art {
    pub font: Font,
    backdrops: HashMap<(Backdrop, bool), Pixmap>,
}

impl Art {
    /// `None` if the font can't be read.
    pub fn new() -> Option<Art> {
        Some(Art { font: Font::new()?, backdrops: HashMap::new() })
    }
}

/// Draws a part of a page, with its top at a height of the screen.
type Paint<'a> = Box<dyn Fn(&mut Canvas, f32) + 'a>;

/// A part of a page, from the page's top at `top`.
struct Block<'a> {
    top: f32,
    height: f32,
    card: Option<Card>,
    paint: Paint<'a>,
}

/// A page from top to end.
struct Layout<'a> {
    sign: Option<Sign>,
    title: String,
    /// A season and a line, under that.
    under: Option<(Season, String)>,
    /// How much darker it is behind the page (0 to 1), before it is scrolled.
    shade: f32,
    blocks: Vec<Block<'a>>,
    end: f32,
    /// The chosen row: how far down it begins, and how high it is.
    chosen: Option<(f32, f32)>,
    /// What stands at the bottom, over the page.
    foot: Option<String>,
}

impl<'a> Layout<'a> {
    fn new(sign: Option<Sign>, title: &str) -> Layout<'a> {
        Layout { sign, title: title.into(), under: None, shade: 0.0, blocks: Vec::new(), end: HEADER, chosen: None, foot: None }
    }

    /// Adds a part `gap` under the last one.
    fn add(&mut self, gap: f32, height: f32, card: Option<Card>, paint: impl Fn(&mut Canvas, f32) + 'a) {
        let top = self.end + gap;
        self.blocks.push(Block { top, height, card, paint: Box::new(paint) });
        self.end = top + height;
    }

    /// Has this part be the chosen row.
    fn choose(&mut self, part: usize) {
        self.chosen = self.blocks.get(part).map(|b| (b.top, b.height));
    }

    /// Down to where the page is seen.
    fn floor(&self) -> f32 {
        FLOOR - if self.foot.is_some() { settings::FOOT } else { 0.0 }
    }

    /// How far down the page can go.
    fn most(&self) -> f32 {
        (self.end + 16.0 - self.floor()).max(0.0)
    }

    /// How far down the page is, from `scroll`: no further than it goes, and with the chosen row in sight,
    /// and a little of what is before and after it.
    fn scroll_from(&self, scroll: f32) -> f32 {
        const AROUND: f32 = 76.0;
        let scroll = match self.chosen {
            Some((top, high)) => scroll.clamp(top + high + AROUND - self.floor(), top - HEADER - AROUND),
            None => scroll,
        };
        scroll.clamp(0.0, self.most())
    }

    /// How far down the page is for the chosen card to show, with what is under the last one.
    fn scroll_to(&self, card: Card) -> f32 {
        let mut cards = self.blocks.iter().filter(|b| b.card.is_some());
        let Some(b) = cards.clone().find(|b| b.card == Some(card)) else { return 0.0 };
        if cards.next_back().is_some_and(|last| last.card == Some(card)) {
            return self.most().min(b.top - HEADER - 16.0);
        }
        // Its end shows, or its top where it is higher than the screen.
        (b.top + b.height + 16.0 - FLOOR).clamp(0.0, (b.top - HEADER - 16.0).max(0.0)).min(self.most())
    }
}

/// The cards of the first page, in order.
pub fn cards(report: &Report) -> Vec<Card> {
    first_page(report).blocks.iter().filter_map(|b| b.card).collect()
}

/// Draws the page `ui` is on. How far down it can go is put into `ui`, and where it is.
pub fn draw<'a>(art: &'a mut Art, report: Option<&Report>, ui: &mut Ui) -> Option<Canvas<'a>> {
    let layout = match (report, ui.page) {
        (None, _) => no_weather(),
        (Some(r), Page::Now) => first_page(r),
        (Some(r), Page::Rain) => rain_page(r),
        (Some(r), Page::Hours) => hours_page(r),
        (Some(r), Page::Days) => days::days_page(r),
        (Some(r), Page::Season) => season::season_page(r),
        (Some(r), Page::Recap) => recap::recap_page(r),
        (Some(r), Page::Temperature) => temperature::temperature_page(r),
        (Some(r), Page::Sky) => sky::sky_page(r),
        (Some(r), Page::Moments) => moments::moments_page(r),
        (Some(r), Page::Alerts) => alerts::alerts_page(r),
        (Some(r), Page::Settings) => settings::settings_page(r, *ui),
        (Some(r), Page::WeatherSettings | Page::AlertSettings) => settings::list_page(r, *ui),
    };
    let first = report.is_some() && ui.page == Page::Now;
    ui.most = layout.most();
    ui.scroll = if first { layout.scroll_to(ui.card) } else { layout.scroll_from(ui.scroll) };

    let now = match (report, ui.page) {
        (Some(r), Page::Days) => (r.at(r.tomorrow() + days::AFTERNOON), false),
        (Some(r), _) => (r.sky.as_ref(), r.night(r.now)),
        (None, _) => (None, false),
    };
    let backdrop = Backdrop::of(now.0, now.1);
    let behind: &Pixmap = match art.backdrops.entry(backdrop) {
        Entry::Occupied(e) => e.into_mut(),
        Entry::Vacant(e) => e.insert(backdrop.0.read(backdrop.1)?),
    };
    let mut c = Canvas::new(&art.font, WIDTH, HEIGHT)?;
    c.cover(behind);
    let shade = layout.shade.max((ui.scroll / 300.0).min(1.0) * 0.34);
    c.rect(0.0, HEADER, WIDTH as f32, HEIGHT as f32 - HEADER, ([2, 22, 34], shade));
    for b in &layout.blocks {
        let y = b.top - ui.scroll;
        if y + b.height > HEADER && y < HEIGHT as f32 {
            (b.paint)(&mut c, y);
            // (The season's page has one card at most.)
            if first && b.card == Some(ui.card) || !first && b.card.is_some() {
                c.chosen(LEFT, y, WIDE, b.height, ROUND);
            }
        }
    }
    if let Some((top, high)) = layout.chosen {
        c.chosen(LEFT, top - ui.scroll, WIDE, high, ROUND);
    }
    // What has gone up under the heading.
    c.cover_top(behind, HEADER as u32);
    c.rect(0.0, 0.0, WIDTH as f32, HEADER, ([8, 18, 26], 0.26));
    heading(&mut c, layout.sign, &layout.title, layout.under.as_ref());
    if ui.most > 0.0 {
        let floor = layout.floor();
        let (room, whole) = (floor - HEADER - 20.0, floor + ui.most);
        let long = room * (floor / whole);
        c.card(WIDTH as f32 - 10.0, HEADER + 10.0 + (room - long) * ui.scroll / ui.most, 5.0, long, 2.5, glass(0.55));
    }
    if let Some(words) = &layout.foot {
        settings::foot(&mut c, words);
    }
    if let Some(r) = report {
        bar::paint(&mut c, r, Tab::of(ui.page));
    }
    Some(c)
}

fn heading(c: &mut Canvas, sign: Option<Sign>, title: &str, under: Option<&(Season, String)>) {
    let (w, h) = sign.map_or((0.0, 0.0), Sign::size);
    let gap = if sign.is_some() { w + 11.0 } else { 0.0 };
    // (With a line under it, it goes up and is a little smaller.)
    let (top, line, large) = if under.is_some() { (5.0, 44.0, 31.0) } else { (0.0, HEADER, 35.0) };
    let size = c.fitting(title, WIDTH as f32 - 40.0 - gap, large, Weight::Bold).unwrap_or(24.0);
    let x = (WIDTH as f32 - gap - c.font.width(title, size, Weight::Bold)) / 2.0;
    if let Some(sign) = sign {
        c.sign(sign, x, top + (line - h) / 2.0);
    }
    c.text(title, x + gap, top, line, size, Weight::Bold, Align::Left);
    if let Some((season, words)) = under {
        let x = (WIDTH as f32 - 30.0 - c.font.width(words, 21.0, Weight::Bold)) / 2.0;
        c.season(*season, x, 50.0, 22.0, season_ink(*season));
        c.text_ink(words, x + 30.0, 47.0, 28.0, 21.0, Weight::Bold, Align::Left, glass(0.92));
    }
}

// --- Parts ----------------------------------------------------------------------------------------

/// How warm a weather is at an in-game minute.
fn degrees(sky: Option<&Sky>, min: i64) -> String {
    sky.and_then(|s| s.heat).map_or("–".into(), |h| format!("{}°", h.at(min)))
}

/// Writes a time, "PM" small and high beside it. Where it ends.
fn time(c: &mut Canvas, t: &Time, x: f32, y: f32, line: f32, size: f32, w: Weight, align: Align) -> f32 {
    let Some(half) = t.half else { return c.text(&t.text, x, y, line, size, w, align) };
    let small = size * HALF;
    let (wide, beside) = (c.font.width(&t.text, size, w), size * 0.08);
    let whole = wide + beside + c.font.width(half, small, Weight::Bold);
    let left = match align {
        Align::Left => x,
        Align::Middle => x - whole / 2.0,
        Align::Right => x - whole,
    };
    c.text(&t.text, left, y, line, size, w, Align::Left);
    // Their tops are level.
    let up = (size - small) * 0.36;
    c.text(half, left + wide + beside, y - up, line, small, Weight::Bold, Align::Left)
}

/// The big part at the top: the weather of a time.
struct Hero<'a> {
    label: &'a str,
    sky: Option<&'a Sky>,
    /// The in-game minute it is of.
    at: i64,
    night: bool,
    /// The first of these that fits.
    words: Vec<String>,
    line: String,
}

impl Hero<'_> {
    fn paint(&self, c: &mut Canvas, y: f32, h: f32) {
        c.rect(0.0, y, WIDTH as f32, h, BODY);
        let lines = !self.line.is_empty();
        let (up, words, icon) = if lines { (40.0, 206.0, (54.0, 148.0)) } else { (50.0, 222.0, (66.0, 148.0)) };
        c.text(self.label, 28.0, y + 16.0, 32.0, 26.0, Weight::Medium, Align::Left);
        c.text(&degrees(self.sky, self.at), 20.0, y + up, 156.0, 156.0, Weight::Regular, Align::Left);
        if let Some(sky) = self.sky {
            c.icon(sky.icon(self.night), WIDTH as f32 - 28.0 - icon.1, y + icon.0, icon.1);
        }
        let room = WIDTH as f32 - 56.0;
        let texts: Vec<&str> = self.words.iter().map(String::as_str).collect();
        c.text_in(&texts, room, 28.0, y + words, 34.0, 26.0, Weight::Medium);
        if lines {
            c.text_in(&[&self.line], room, 28.0, y + 242.0, 34.0, 27.0, Weight::Bold);
        }
    }
}

/// The small cards of some times beside each other: what each is called, the in-game minute, and the
/// weather then.
fn times(c: &mut Canvas, y: f32, r: &Report, all: &[(Time, i64, Option<&Sky>)]) {
    let n = all.len() as f32;
    let (gap, size) = (10.0, if n > 4.0 { 26.0 } else { 23.0 });
    let wide = (WIDE - gap * (n - 1.0)) / n;
    for (i, (when, min, sky)) in all.iter().enumerate() {
        let x = LEFT + (wide + gap) * i as f32;
        let middle = x + wide / 2.0;
        time(c, when, middle, y, 32.0, size, Weight::Bold, Align::Middle);
        c.fading_card(x, y + 50.0, wide, 156.0, ROUND, glass(0.17));
        if let Some(sky) = sky {
            c.icon(sky.icon(r.night(*min)), middle - 33.0, y + 68.0, 66.0);
        }
        let known = sky.is_some();
        c.text(&degrees(*sky, *min), middle + if known { 3.0 } else { 0.0 }, y + 146.0, 34.0, 28.0, Weight::Bold, Align::Middle);
    }
}
const TIMES: f32 = 206.0;

/// A card, with a heading if it has one.
fn panel(c: &mut Canvas, y: f32, h: f32, title: Option<(&str, Ink)>) {
    c.card(LEFT, y, WIDE, h, ROUND, BODY);
    if let Some((title, ink)) = title {
        c.strip(LEFT, y, WIDE, TITLE, ROUND, ink);
        c.text(title, LEFT + WIDE / 2.0, y, TITLE, 27.0, Weight::Bold, Align::Middle);
    }
}

fn line_over(c: &mut Canvas, y: f32) {
    c.rect(LEFT, y, WIDE, 2.0, BODY);
}

/// A row with its value at the right: "Sunset", 19:30.
fn row(c: &mut Canvas, y: f32, h: f32, name: &str, icon: Option<Icon>, value: impl Fn(&mut Canvas, f32)) {
    c.text(name, LEFT + 20.0, y, h, 26.0, Weight::Medium, Align::Left);
    if let Some(icon) = icon {
        c.icon(icon, RIGHT - 128.0, y + (h - 46.0) / 2.0, 46.0);
    }
    value(c, RIGHT - 20.0);
}

/// The rows of coming weathers.
fn coming(c: &mut Canvas, y: f32, r: &Report, list: &[(i64, &Sky)]) {
    // "6:33 PM" is longer than "18:33".
    let (l, times) = (r.language, if r.clock24 { 72.0 } else { 98.0 });
    let icon = LEFT + 18.0 + times + 11.0;
    for (i, (from, sky)) in list.iter().enumerate() {
        let y = y + ROW * i as f32;
        if i > 0 {
            line_over(c, y);
        }
        time(c, &r.time(*from), LEFT + 18.0, y, ROW, 25.0, Weight::Bold, Align::Left);
        c.icon(sky.icon(r.night(*from)), icon, y + (ROW - 44.0) / 2.0, 44.0);
        let (at, right) = (icon + 55.0, RIGHT - 20.0);
        let t = degrees(Some(sky), *from);
        c.text(&t, right, y, ROW, 25.0, Weight::Bold, Align::Right);
        let room = right - c.font.width(&t, 25.0, Weight::Bold) - 11.0 - at;
        c.text_in(&[&sky.words(l), &sky.short_words(l), sky.name(l), &sky.short_name(l)], room, at, y, ROW, 25.0, Weight::Medium);
    }
}

/// How much it rains from `from` on, a bar for every `step` in-game minutes.
struct Bars<'a> {
    report: &'a Report,
    from: i64,
    minutes: i64,
    step: i64,
    /// The hours under them: one every so many.
    every: i64,
    height: f32,
    /// The lines of light and heavy rain are named.
    named: bool,
}

/// How high the lines are, from the top of the bars.
const HEAVY: f32 = 0.08;
const LIGHT: f32 = 0.6;

impl Bars<'_> {
    /// The rain of one bar: the most of any weather that has a good part of it.
    fn wet(&self, from: i64) -> Wet {
        let sixth = (self.step / 6).max(1);
        let all = (0..6).filter_map(|i| self.report.at(from + i * sixth)).map(Sky::wet);
        all.fold(Wet::Dry, |most, wet| match (most, wet) {
            (Wet::Rain(a), Wet::Rain(b)) => Wet::Rain(a.max(b)),
            (Wet::Rain(_), _) | (_, Wet::Dry) => most,
            _ => wet,
        })
    }

    fn paint(&self, c: &mut Canvas, x: f32, y: f32, wide: f32) {
        let (n, h) = (self.minutes / self.step, self.height);
        let each = wide / n as f32;
        // (There is no room for them on a card that says it stays dry.)
        for line in [HEAVY, LIGHT].into_iter().filter(|_| h > 40.0) {
            c.rect(x, y + (h * line).round(), wide, 2.0, glass(0.16));
        }
        for i in 0..n {
            let (part, ink) = match self.wet(self.from + i * self.step) {
                Wet::Dry => (0.0, glass(0.3)),
                Wet::Maybe => (0.2, (RAIN, 0.55)),
                Wet::Rain(r) => (r, (RAIN, 1.0)),
            };
            let tall = (h * part).max(5.0);
            c.card(x + each * i as f32 + 1.5, y + h - tall, each - 3.0, tall, if part > 0.0 { 3.0 } else { 2.5 }, ink);
        }
        let every = self.every * 60;
        let mut min = (self.from + every - 1).div_euclid(every) * every;
        // (Not where it would go over the edge. Whole numbers: an `f32` can't tell these minutes apart.)
        while min <= self.from + self.minutes - every * 3 / 10 {
            let at = x + (min - self.from) as f32 / self.minutes as f32 * wide;
            let hour = self.report.hour(min);
            let hour = Time { text: hour.text.split(':').next().unwrap_or_default().into(), half: hour.half.filter(|_| self.every > 1) };
            let align = if at - x < 12.0 { Align::Left } else { Align::Middle };
            time(c, &hour, at, y + h + 6.0, 30.0, 22.0, Weight::Medium, align);
            min += every;
        }
        if self.named {
            let l = self.report.language;
            for (name, line) in [(l.say("Heavy", "Forte"), HEAVY), (l.say("Light", "Debole"), LIGHT)] {
                c.text(name, x + wide, y + h * line - 27.0, 26.0, 20.0, Weight::Medium, Align::Right);
            }
        }
    }
}

// --- Pages ----------------------------------------------------------------------------------------

fn first_page(r: &Report) -> Layout<'_> {
    let (l, place) = (r.language, r.place.as_deref());
    let mut page = Layout::new(place.map(|_| Sign::Pin), place.unwrap_or(l.app()));
    page.under = season::line(r);
    let warning = r.warning();
    if let Some(w) = warning {
        page.add(14.0, 158.0, Some(Card::Warning), move |c, y| warn(c, y, r, &w));
        page.end += 18.0;
    }
    let hero = Hero {
        label: l.say("Now", "Adesso"),
        sky: r.sky.as_ref(),
        at: r.now,
        night: r.night(r.now),
        words: r.sky.as_ref().map_or(Vec::new(), |s| vec![s.shares(l), s.short_shares(l)]),
        // (The warning says what matters most.)
        line: if warning.is_some() { String::new() } else { r.headline() },
    };
    let tall = if warning.is_some() { 270.0 } else { 294.0 };
    page.add(0.0, tall, None, move |c, y| hero.paint(c, y, tall));
    if r.spans.is_empty() {
        page.add(42.0, 150.0, None, move |c, y| {
            panel(c, y, 150.0, Some((l.say("No forecast now", "Nessuna previsione"), HEAD)));
            let why = l.say("The mod isn't making the weather.", "La mod ora non gestisce il meteo.");
            c.text(why, 256.0, y + TITLE, 94.0, 25.0, Weight::Medium, Align::Middle);
        });
        return with_wind(page, r);
    }

    page.add(28.0, TIMES, None, |c, y| {
        let hours: Vec<_> = r.hours(5).into_iter().map(|(min, sky)| (r.hour(min), min, sky)).collect();
        times(c, y, r, &hours);
    });
    let wet = r.wet_until(r.now + 6 * 60);
    let bars = if wet { 66.0 } else { 16.0 };
    let tall = TITLE + 18.0 + bars + 46.0;
    page.add(14.0, tall, Some(Card::Rain), move |c, y| {
        let title = if wet {
            l.say("Rain, next 6 hours", "Pioggia, prossime 6 ore")
        } else {
            l.say("Dry for the next 6 hours", "Asciutto per le prossime 6 ore")
        };
        panel(c, y, tall, Some((title, HEAD)));
        let from = r.now.div_euclid(10) * 10;
        Bars { report: r, from, minutes: 360, step: 10, every: 1, height: bars, named: false }.paint(c, LEFT + 18.0, y + TITLE + 18.0, WIDE - 36.0);
    });
    let next: Vec<(i64, &Sky)> = r.rows(r.now + DAY).into_iter().skip(1).map(|(from, .., sky)| (from, sky)).take(MOST_ROWS).collect();
    let tall = TITLE + ROW * next.len().max(1) as f32;
    page.add(16.0, tall, Some(Card::Hours), move |c, y| {
        panel(c, y, tall, Some((l.say("Next 24 hours", "Prossime 24 ore"), HEAD)));
        coming(c, y + TITLE, r, &next);
        if next.is_empty() {
            c.text(l.say("This weather stays", "Il tempo non cambia"), 256.0, y + TITLE, ROW, 25.0, Weight::Medium, Align::Middle);
        }
    });
    page.add(16.0, days::card_height(r), Some(Card::Days), |c, y| days::card(c, y, r));
    if let Some(now) = r.season(r.now) {
        page.add(16.0, season::CARD, Some(Card::Season), move |c, y| season::card(c, y, r, now));
    }
    with_wind(page, r)
}

/// The row at the end of the first page.
fn with_wind<'a>(mut page: Layout<'a>, r: &'a Report) -> Layout<'a> {
    let l = r.language;
    if let Some(speed) = r.wind {
        page.add(14.0, 66.0, None, move |c, y| {
            panel(c, y, 66.0, None);
            row(c, y, 66.0, l.say("Wind", "Vento"), None, |c, right| {
                let text = format!("{speed} {}", if r.metric { "km/h" } else { "mph" });
                c.text(&text, right, y, 66.0, 26.0, Weight::Bold, Align::Right);
            });
        });
    }
    page
}

fn warn(c: &mut Canvas, y: f32, r: &Report, w: &Warning) {
    panel(c, y, 158.0, None);
    c.strip(LEFT, y, WIDE, TITLE, ROUND, RED);
    let l = r.language;
    let title = l.say("Hurricane warning", "Allerta uragano");
    let (wide, high) = Sign::Warning.size();
    let x = 256.0 - (wide + 12.0 + c.font.width(title, 27.0, Weight::Bold)) / 2.0;
    c.sign(Sign::Warning, x, y + (TITLE - high) / 2.0);
    c.text(title, x + wide + 12.0, y, TITLE, 27.0, Weight::Bold, Align::Left);
    c.icon(Icon::Hurricane, LEFT + 16.0, y + TITLE + 14.0, 74.0);
    let (when, more) = if w.from <= r.now {
        (l.say("It is here now", "È già qui").into(), l.until_about(&r.time(w.to), r.day(w.to)))
    } else {
        let before = w.storms.map(|at| match at <= r.now {
            true => l.say("Storms until then", "Temporali fino ad allora").into(),
            false => l.storms_start(&r.time(at)),
        });
        let when = l.today_or_tomorrow(&r.time(w.from), w.from >= r.tomorrow());
        (when, before.unwrap_or_else(|| l.until_about(&r.time(w.to), Day::Today)))
    };
    c.text_in(&[&when], 330.0, LEFT + 106.0, y + TITLE + 18.0, 36.0, 29.0, Weight::Bold);
    c.text_in(&[&more], 330.0, LEFT + 106.0, y + TITLE + 54.0, 29.0, 23.0, Weight::Medium);
}

fn rain_page(r: &Report) -> Layout<'_> {
    let l = r.language;
    let mut page = Layout::new(Some(Sign::Drop), l.say("Rain", "Pioggia"));
    let change = r.rain_change();
    let raining = r.until(r.now + 1).any(|(.., sky)| matches!(sky.wet(), Wet::Rain(_)));
    page.add(0.0, 266.0, None, move |c, y| {
        c.rect(0.0, y, WIDTH as f32, 266.0, BODY);
        let label = match change {
            Some(c) if c.stops => l.say("Rain stops at", "Fine della pioggia"),
            Some(c) if c.storm => l.say("Storms start at", "Inizio dei temporali"),
            Some(_) => l.say("Rain starts at", "Inizio della pioggia"),
            None => l.say("For the next 24 hours", "Per le prossime 24 ore"),
        };
        c.text(label, 28.0, y + 18.0, 32.0, 26.0, Weight::Medium, Align::Left);
        let icon = match &r.sky {
            Some(sky) if !raining && change.is_none() => sky.icon(r.night(r.now)),
            _ => Icon::Rain,
        };
        match change {
            Some(change) => {
                // "10:33 PM" is a lot longer than "18:33".
                let at = r.time(change.at);
                let half = at.half.map_or(0.0, |h| c.font.width(h, 138.0 * HALF, Weight::Bold) + 138.0 * 0.08);
                let size = 138.0 * (338.0 / (c.font.width(&at.text, 138.0, Weight::Regular) + half)).min(1.0);
                time(c, &at, 22.0, y + 50.0, 138.0, size, Weight::Regular, Align::Left);
                c.text_in(&[&l.in_play(&change, r.day(change.at))], 456.0, 28.0, y + 198.0, 34.0, 26.0, Weight::Medium);
                c.icon(icon, 376.0, y + 62.0, 122.0);
            }
            None => {
                let word = if raining { l.say("Rain", "Pioggia") } else { l.say("Dry", "Asciutto") };
                c.text_in(&[word], 344.0, 22.0, y + 50.0, 138.0, 138.0, Weight::Regular);
                c.icon(icon, 376.0, y + 62.0, 122.0);
            }
        }
    });
    let tall = TITLE + 34.0 + 130.0 + 48.0;
    page.add(13.0, tall, None, move |c, y| {
        panel(c, y, tall, Some((l.say("Next 24 hours", "Prossime 24 ore"), HEAD)));
        let from = r.now.div_euclid(30) * 30;
        Bars { report: r, from, minutes: DAY, step: 30, every: 6, height: 130.0, named: true }.paint(c, LEFT + 18.0, y + TITLE + 34.0, WIDE - 36.0);
    });
    let showers: Vec<(i64, i64, &Sky)> = r.rows(r.now + DAY).into_iter().filter(|(.., sky)| sky.wet() != Wet::Dry).collect();
    if !showers.is_empty() {
        const EACH: f32 = 84.0;
        let tall = TITLE + EACH * showers.len() as f32;
        page.add(16.0, tall, None, move |c, y| {
            panel(c, y, tall, Some((l.say("Showers", "Piogge"), HEAD)));
            for (i, (from, to, sky)) in showers.iter().enumerate() {
                shower(c, y + TITLE + EACH * i as f32, r, (*from, *to), sky);
            }
        });
    }
    page
}

fn shower(c: &mut Canvas, y: f32, r: &Report, (from, to): (i64, i64), sky: &Sky) {
    line_over(c, y);
    c.icon(sky.icon(r.night(from)), LEFT + 16.0, y + 13.0, 58.0);
    let l = r.language;
    let much = sky.wet().words(l);
    let right = c.text(much, RIGHT - 20.0, y, 84.0, 24.0, Weight::Bold, Align::Right);
    let room = right - c.font.width(much, 24.0, Weight::Bold) - 12.0 - (LEFT + 88.0);
    // Only the other one of the mix has rain: that is what the list is about.
    let (words, less, least) = match (sky.kind.is_wet(), sky.mix, sky.other_words(l)) {
        (false, Some((other, _)), Some(words)) => (words, capital(sky.other_noun(l, other)), sky.other_name(l, other)),
        _ => (sky.words(l), sky.short_words(l), sky.name(l)),
    };
    c.text_in(&[&words, &less, least], room, LEFT + 88.0, y + 12.0, 31.0, 26.0, Weight::Bold);
    let (starts, ends) = (r.time(from), r.time(to));
    let short = l.from_to(&starts, &ends);
    let long = match from {
        _ if from <= r.now => l.now_until(&ends),
        _ if from >= r.tomorrow() => format!("{}, {short}", l.say("Tomorrow", "Domani")),
        _ => capital(&short),
    };
    c.text_in(&[&long, &capital(&short), &format!("{starts} – {ends}")], room, LEFT + 88.0, y + 43.0, 29.0, 23.0, Weight::Medium);
}

/// A colour for a weather, for the shares of a mix.
fn tint(k: Kind) -> Ink {
    let rgb = match k {
        Kind::Sunny | Kind::HighPressure => [0xFF, 0xC6, 0x4F],
        Kind::Clear => [0x7F, 0x97, 0xEE],
        Kind::Haze => [0xE0, 0xA5, 0x5C],
        Kind::Misty | Kind::Fog => [0xB9, 0xC4, 0xC2],
        Kind::ScatteredClouds | Kind::Clouds | Kind::MixedSky => [0xC9, 0xD2, 0xD8],
        Kind::LightOvercast | Kind::Overcast | Kind::MixedHeavy | Kind::DarkOvercast => [0x94, 0xA3, 0xAD],
        Kind::Thunder | Kind::ThunderLightning => [0xFF, 0xE0, 0x3D],
        Kind::Thunderstorm | Kind::TropicalStorm => [0xFF; 3],
        Kind::Hurricane => [0xE8, 0x5A, 0x43],
        _ => RAIN,
    };
    (rgb, 1.0)
}

fn hours_page(r: &Report) -> Layout<'_> {
    let l = r.language;
    let mut page = Layout::new(Some(Sign::Clock), l.say("Next 24 hours", "Prossime 24 ore"));
    page.shade = 0.42;
    for (i, (from, _, sky)) in r.rows(r.now + DAY).into_iter().enumerate() {
        let tall = if sky.other().is_some() { 112.0 } else { 74.0 };
        page.add(if i == 0 { 16.0 } else { 11.0 }, tall, None, move |c, y| {
            c.card(LEFT, y, WIDE, tall, ROUND, glass(0.12));
            if i == 0 {
                c.text(l.say("Now", "Ora"), LEFT + 18.0, y, tall, 25.0, Weight::Bold, Align::Left);
            } else {
                time(c, &r.time(from), LEFT + 18.0, y, tall, 25.0, Weight::Bold, Align::Left);
            }
            let icon = LEFT + 18.0 + if r.clock24 { 72.0 } else { 98.0 } + 13.0;
            c.icon(sky.icon(r.night(from)), icon, y + (tall - 54.0) / 2.0, 54.0);
            // (The first page says how warm it is now.)
            let t = if i == 0 { degrees(r.sky.as_ref(), r.now) } else { degrees(Some(sky), from) };
            c.text(&t, RIGHT - 20.0, y, tall, 28.0, Weight::Bold, Align::Right);
            let (at, right) = (icon + 67.0, RIGHT - 33.0 - c.font.width(&t, 28.0, Weight::Bold));
            let room = right - at;
            let (Some((other, share)), Some([main, with])) = (sky.other(), sky.lines(l)) else {
                c.text_in(&[sky.name(l), &sky.short_name(l)], room, at, y, tall, 24.0, Weight::Bold);
                return;
            };
            fn texts(all: &[String]) -> Vec<&str> {
                all.iter().map(String::as_str).collect()
            }
            c.text_in(&texts(&main), room, at, y + 19.0, 28.0, 23.0, Weight::Bold);
            let first = (room - 4.0) * (100 - share) as f32 / 100.0;
            c.card(at, y + 53.0, first, 8.0, 4.0, tint(sky.kind));
            c.card(at + first + 4.0, y + 53.0, room - 4.0 - first, 8.0, 4.0, tint(other));
            c.text_in(&texts(&with), room, at, y + 67.0, 26.0, 22.0, Weight::Medium);
        });
    }
    if page.blocks.is_empty() {
        no_forecast(&mut page, l);
    }
    page
}

/// While the mod has no plan to tell from.
fn no_forecast(page: &mut Layout, l: Language) {
    page.add(16.0, 74.0, None, move |c, y| {
        panel(c, y, 74.0, None);
        c.text(l.say("No forecast now", "Nessuna previsione"), 256.0, y, 74.0, 25.0, Weight::Medium, Align::Middle);
    });
}

/// Before the mod's weather runs, or where it can't.
fn no_weather<'a>() -> Layout<'a> {
    let l = Language::kept();
    let mut page = Layout::new(None, l.app());
    page.add(200.0, 200.0, None, move |c, y| {
        c.icon(Icon::SunCloud, 196.0, y, 120.0);
        c.text(l.say("The mod's weather", "Il meteo della mod"), 256.0, y + 130.0, 34.0, 27.0, Weight::Bold, Align::Middle);
        c.text(l.say("isn't running", "non è attivo"), 256.0, y + 164.0, 34.0, 27.0, Weight::Bold, Align::Middle);
    });
    page
}

#[cfg(test)]
mod tests {
    use super::super::outlook::Chances;
    use super::super::recap::tests::{SUMMER, recap};
    use super::super::report::tests::{NOW, in_season, stormy, with, with_days};
    use super::super::report::{DAYS, Seasons, Whose};
    use super::*;
    use crate::season::{Cycle, First};

    const PAGES: [Page; 13] = [
        Page::Now,
        Page::Rain,
        Page::Hours,
        Page::Days,
        Page::Season,
        Page::Recap,
        Page::Temperature,
        Page::Sky,
        Page::Moments,
        Page::Alerts,
        Page::Settings,
        Page::WeatherSettings,
        Page::AlertSettings,
    ];

    pub(super) fn shown(report: &Report, ui: Ui) -> (Vec<u8>, Ui) {
        let mut art = Art::new().unwrap();
        let mut ui = ui;
        let picture = draw(&mut art, Some(report), &mut ui).unwrap().bytes().to_vec();
        (picture, ui)
    }

    fn at(page: Page, card: Card) -> Ui {
        Ui { page, card, ..Ui::default() }
    }

    #[test]
    fn the_cards_are_in_order_and_the_warning_is_first() {
        use Kind::*;
        assert_eq!(cards(&stormy()), [Card::Rain, Card::Hours, Card::Days]);
        let hurricane = with(&[(0, Clouds), (300, Hurricane), (420, Rain)]);
        assert_eq!(cards(&hurricane), [Card::Warning, Card::Rain, Card::Hours, Card::Days]);
        assert_eq!(cards(&Report { spans: Vec::new(), ..stormy() }), []);
        assert_eq!(cards(&in_season(stormy(), Season::Summer, 10)), [Card::Rain, Card::Hours, Card::Days, Card::Season]);
    }

    #[test]
    fn the_page_follows_the_chosen_card() {
        let report = stormy();
        let (first, hours, days) = (at(Page::Now, Card::Rain), at(Page::Now, Card::Hours), at(Page::Now, Card::Days));
        let (_, ui) = shown(&report, first);
        assert!(ui.scroll == 0.0 && ui.most > 300.0, "{ui:?}");
        let down = shown(&report, hours).1.scroll;
        let end = shown(&report, days).1;
        assert!(0.0 < down && down < end.scroll && end.scroll == end.most, "{down} {end:?}");
        let season = shown(&in_season(report.clone(), Season::Autumn, 3), at(Page::Now, Card::Season)).1;
        assert!(season.scroll == season.most && season.most > end.most + 60.0, "{season:?}");
        // A page can't go further than it is long.
        let (_, ui) = shown(&report, Ui { scroll: 9_999.0, ..at(Page::Hours, Card::Hours) });
        assert_eq!(ui.scroll, ui.most);
    }

    #[test]
    fn every_page_can_be_drawn_for_every_weather() {
        let mut art = Art::new().unwrap();
        for (i, k) in Kind::ALL.into_iter().enumerate() {
            let other = Kind::ALL[(i + 7) % Kind::ALL.len()];
            let mut report = with(&[(0, k), (200, other), (900, k)]);
            report.language = [Language::English, Language::Italian][i / 2 % 2];
            report.spans[1].sky.as_mut().unwrap().mix = Some((k, 30));
            (report.clock24, report.metric) = (i % 2 == 0, i % 2 == 0);
            report.now += i as i64 * 61;
            report.whose = [Whose::Mod, Whose::Mission, Whose::Game][i % 3];
            if i % 4 > 0 {
                report = in_season(report, Season::ALL[i % 4], 1 + i as i64 % 14);
                let all = report.seasons.as_mut().unwrap();
                *all = Seasons { sun: i % 3 > 0, own: i % 2 > 0, hurricanes: i % 5 > 0, ..*all };
            }
            for page in PAGES {
                let picture = draw(&mut art, Some(&report), &mut Ui { page, ..Ui::default() }).unwrap();
                // All of it is painted.
                assert!(picture.bytes().as_chunks::<4>().0.iter().all(|p| p[3] == 255), "{k:?} {page:?}");
            }
        }
        // The days that may change, of each weather, with all chances and before those are known.
        for (i, k) in Kind::ALL.into_iter().enumerate() {
            let chance = i as f32 / 23.0;
            let mut report = with_days(&[(0, k)], Chances { rain: chance, storm: chance, hurricane: chance / 9.0, same: chance });
            report.language = [Language::English, Language::Italian][i % 2];
            assert_eq!(report.later.len(), 6);
            report.later[2].chances = None;
            (report.later[1].heat, report.clock24) = (None, i % 3 == 0);
            // (A season that begins on each of the days, and none.)
            report = in_season(report, Season::ALL[i % 4], 14 - i as i64 % 8);
            let (_, ui) = shown(&report, Ui { scroll: 9_999.0, ..at(Page::Days, Card::Days) });
            assert_eq!(ui.scroll, ui.most);
            shown(&report, at(Page::Now, Card::Days));
        }
        // Without anything known.
        let report = Report { place: None, sky: None, spans: Vec::new(), wind: None, ..stormy() };
        for page in PAGES {
            draw(&mut art, Some(&report), &mut Ui { page, ..Ui::default() }).unwrap();
        }
        draw(&mut art, None, &mut Ui::default()).unwrap();
    }

    #[test]
    fn a_season_that_is_over_can_be_drawn_however_long_it_was() {
        for (i, long) in [4, 7, 14, 21, 22, 35, 36, 60, 120].into_iter().enumerate() {
            let days: Vec<(Kind, f32)> = SUMMER.into_iter().cycle().take(long).collect();
            for language in [Language::English, Language::Italian] {
                let mut report = Report { language, metric: i % 2 == 0, ..recap(Season::ALL[i % 4], i as i64, &days, 1 + i as i64 % 4) };
                let (_, ui) = shown(&report, Ui { scroll: 9_999.0, ..at(Page::Recap, Card::Season) });
                assert!(ui.scroll == ui.most && ui.most < 900.0, "{long} days: {ui:?}");
                // The season's page has its card at the end, and only then.
                let longer = shown(&report, at(Page::Season, Card::Season)).1.most;
                shown(&report, at(Page::Now, Card::Season));
                report.recap = None;
                assert!(shown(&report, at(Page::Season, Card::Season)).1.most < longer);
                shown(&report, at(Page::Recap, Card::Season));
            }
        }
    }

    #[test]
    fn the_texts_are_in_the_font_and_fit() {
        use super::super::report::Change;
        let art = Art::new().unwrap();
        let c = Canvas::new(&art.font, WIDTH, HEIGHT).unwrap();
        let fits = |text: &str, room: f32, size: f32, w: Weight| {
            assert!(art.font.has(text), "{text}");
            assert!(c.fitting(text, room, size, w).is_some(), "{text} in {room}");
        };
        for l in [Language::English, Language::Italian] {
            // A day that may change, beside how sure it is, and its chances; a day's row on the first page.
            use super::super::report::Sort;
            for k in Kind::ALL {
                let wide = c.font.width(l.say("Very uncertain", "Molto incerto"), 19.0, Weight::Bold) + 22.0;
                fits(l.mostly(Sort::of(k)), 334.0 - wide - 10.0, 23.0, Weight::Medium);
            }
            for (storm, hurricane) in [(0.0, 0.0), (0.99, 0.0), (0.99, 0.99)] {
                fits(&l.chances(&Chances { rain: 0.99, storm, hurricane, same: 1.0 })[1], 334.0, 22.0, Weight::Bold);
            }
            // What a season is known for, beside the ring of the year.
            (0..5_000).flat_map(|number| Cycle { number, ..Cycle::new(Season::Winter, 0, 0, 14, First::Chapter) }.known_for(0, DAY)).for_each(|mood| fits(l.mood(mood), 232.0, 26.0, Weight::Medium));
            // How a season was: the head of its page, its cards, and what stood out beside when and how much.
            for (i, season) in Season::ALL.into_iter().enumerate() {
                fits(l.season_summary(season), RIGHT - 48.0 - LEFT - 96.0, 27.0, Weight::Bold);
                fits(&l.season_summary_there(season), RIGHT - 48.0 - LEFT - 96.0, 22.5, Weight::Medium);
                for days in [&SUMMER[..], &[(Kind::Hurricane, 34.0), (Kind::Fog, 20.0), (Kind::Hurricane, 34.0), (Kind::Rain, 20.0)].repeat(30)] {
                    let recap = recap(season, i as i64, days, 1).recap.unwrap();
                    recap.headline(l).iter().for_each(|line| fits(line, WIDTH as f32 - 56.0, 32.0, Weight::Bold));
                    let line = if days.len() > 99 { recap.short_line(l) } else { recap.line(l) };
                    fits(&line, RIGHT - 48.0 - LEFT - 96.0, 22.5, Weight::Medium);
                    for r in recap.records(l, i % 2 == 0) {
                        let beside = c.font.width(&r.much, 25.0, Weight::Bold).max(50.0) + c.font.width(&r.when, 22.0, Weight::Medium);
                        fits(r.what, WIDE - 94.0 - 26.0 - beside, 25.0, Weight::Medium);
                    }
                }
            }
            for day in 0..7 {
                let wide = c.font.width(&capital(l.weekday(day)), 26.0, Weight::Medium) + c.font.width(">95%", 22.0, Weight::Bold);
                assert!(LEFT + 20.0 + wide + 12.0 < RIGHT - 142.0, "{}", l.weekday(day));
                // In the heading, beside the mark.
                assert!(c.font.width(&capital(l.weekday(day)), 27.0, Weight::Bold) / 2.0 + 120.0 < WIDE / 2.0);
            }
            for (clock24, half) in [(true, 0.0), (false, 26.0)] {
                // The rows of the coming weathers, and those of the page of hours.
                let (row, hour) = (222.0 - half, 200.0 - half);
                for k in Kind::ALL {
                    fits(&l.short_name(k), row, 25.0, Weight::Medium);
                    fits(&l.short_name(k), hour, 24.0, Weight::Bold);
                    for other in Kind::ALL {
                        let sky = Sky { kind: k, mix: Some((other, 49)), heat: None, sorts: [None; 2] };
                        fits(&sky.short_shares(l), 456.0, 26.0, Weight::Medium);
                        let Some(lines) = sky.lines(l).filter(|_| k != other) else { continue };
                        let read = lines.map(|all| {
                            let text = all.iter().find(|t| c.fitting(t, hour, 22.0, Weight::Bold).is_some());
                            text.unwrap_or_else(|| panic!("{all:?} in {hour}")).trim_end_matches(|c: char| !c.is_alphabetic()).to_lowercase()
                        });
                        // (By the first letters: "Temporale" and "temporali" are the same to a reader.)
                        let stem = |t: &str| t.chars().take(t.chars().count().max(5) - 1).collect::<String>();
                        assert!(stem(&read[0]) != stem(&read[1]), "{read:?}");
                    }
                }
                // The lines under the big numbers, for each hour the rain can change at.
                for at in (0..24).map(|h| NOW + h * 60) {
                    for rain in [Kind::Rain, Kind::Thunder] {
                        let there = |list: &[(i64, Kind)]| Report { language: l, clock24, ..with(list) };
                        let (starts, stops) = (there(&[(0, Kind::Clear), (at - NOW + 1, rain)]), there(&[(0, rain), (at - NOW + 1, Kind::Clear)]));
                        for r in [starts, stops] {
                            fits(&r.headline(), 456.0, 27.0, Weight::Bold);
                            let (words, line) = r.tomorrow_words();
                            fits(&words, 456.0, 26.0, Weight::Medium);
                            fits(&line, 456.0, 27.0, Weight::Bold);
                            fits(&l.until_about(&r.time(at), r.day(at)), 330.0, 23.0, Weight::Medium);
                            fits(&l.today_or_tomorrow(&r.time(at), true), 330.0, 29.0, Weight::Bold);
                            let change = Change { stops: true, storm: false, at, play: 119 };
                            fits(&l.in_play(&change, r.day(at)), 456.0, 26.0, Weight::Medium);
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn a_long_plan_and_a_long_place_fit() {
        // A new weather each quarter of an hour.
        let list: Vec<(i64, Kind)> = (0..(DAYS - 2) * 96).map(|i| (i * 15, Kind::ALL[i as usize % Kind::ALL.len()])).collect();
        let report = Report { place: Some("A County With Quite A Long Name Of Its Own".into()), ..in_season(with(&list), Season::Spring, 14) };
        assert_eq!(report.now, NOW);
        for page in PAGES {
            shown(&report, Ui { page, scroll: 500.0, ..Ui::default() });
        }
    }
}
