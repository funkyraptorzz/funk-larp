//! How a season was that is over: the page of its own, and the card at the end of the season's page that opens it.

use super::season::CARD;
use super::*;
use crate::app::recap::{Past, Recap};
use crate::app::report::Sort;

/// The top of the page and a line of what it was like in it, how high the days' counts are, and one thing that stood out.
const TOP: f32 = 58.0;
const LINE: f32 = 40.0;
const COUNTS: f32 = 128.0;
const EACH: f32 = 58.0;
/// The room around the days and between two of them.
const SIDE: f32 = 10.0;
const GAP: f32 = 6.0;

/// The card that opens the page.
pub(super) const SLIM: f32 = CARD;
pub(super) fn slim(c: &mut Canvas, y: f32, l: Language, recap: &Recap) {
    panel(c, y, SLIM, None);
    c.card(LEFT + 16.0, y + 15.0, 62.0, 62.0, 31.0, glass(0.13));
    c.season(recap.season, LEFT + 28.0, y + 27.0, 38.0, season_ink(recap.season));
    let room = RIGHT - 48.0 - LEFT - 96.0;
    c.text_in(&[l.season_summary(recap.season)], room, LEFT + 96.0, y + 13.0, 34.0, 27.0, Weight::Bold);
    c.text_in(&[&recap.line(l), &recap.short_line(l)], room, LEFT + 96.0, y + 48.0, 28.0, 22.5, Weight::Medium);
    let (x, middle) = (RIGHT - 26.0, y + SLIM / 2.0);
    c.line(&[(x - 4.0, middle - 9.0), (x + 5.0, middle), (x - 4.0, middle + 9.0)], glass(0.7), 3.0);
}

/// How a season's days are drawn: how many beside each other, and how high each is.
struct Tiles {
    across: usize,
    tall: f32,
}

impl Tiles {
    /// The number and the warmest hour of each where there is room, else its weather alone, else a colour for it.
    fn of(days: usize) -> Tiles {
        match days {
            ..=21 => Tiles { across: 7, tall: 98.0 },
            ..=35 => Tiles { across: 7, tall: 50.0 },
            _ => Tiles { across: 15, tall: 24.0 },
        }
    }

    fn has_colours(&self) -> bool {
        self.tall < 40.0
    }

    fn height(&self, days: usize) -> f32 {
        let rows = days.div_ceil(self.across) as f32;
        SIDE + rows * self.tall + (rows - 1.0) * GAP + SIDE
    }
}

/// The colours of the sorts of days as they are counted: sunny, cloudy, rainy, stormy.
fn colours() -> [Ink; 4] {
    [(season_ink(Season::Summer).0, 0.95), glass(0.5), (RAIN, 1.0), ([0x6C, 0x4F, 0xC9], 1.0)]
}

fn colour(sort: Sort) -> Ink {
    match sort {
        Sort::Sun => colours()[0],
        Sort::Clouds | Sort::Overcast | Sort::Mist | Sort::Sandstorm => colours()[1],
        Sort::Drizzle | Sort::Rain => colours()[2],
        Sort::Storms => colours()[3],
        Sort::Hurricane => RED,
    }
}

/// Every day with its weather.
fn days(c: &mut Canvas, y: f32, recap: &Recap, metric: bool) {
    let tiles = Tiles::of(recap.days.len());
    let wide = (WIDE - 2.0 * SIDE - (tiles.across - 1) as f32 * GAP) / tiles.across as f32;
    let marked = recap.marked(metric);
    for (i, day) in recap.days.iter().enumerate() {
        let (x, y) = (LEFT + SIDE + (wide + GAP) * (i % tiles.across) as f32, y + SIDE + (tiles.tall + GAP) * (i / tiles.across) as f32);
        let ink = match day {
            None => glass(0.04),
            Some(day) if tiles.has_colours() => colour(day.sort),
            Some(Past { sort: Sort::Hurricane, .. }) => (RED.0, 0.85),
            Some(_) if marked.contains(&(i + 1)) => (season_ink(Season::Summer).0, 0.36),
            Some(_) => glass(0.08),
        };
        c.card(x, y, wide, tiles.tall, if tiles.has_colours() { 5.0 } else { 7.0 }, ink);
        let middle = x + wide / 2.0;
        if tiles.tall > 60.0 {
            let bright = if day.is_some() { 0.75 } else { 0.4 };
            c.text_ink(&(i + 1).to_string(), middle, y + 3.0, 24.0, SMALLEST, Weight::Medium, Align::Middle, glass(bright));
        }
        let Some(day) = day.filter(|_| !tiles.has_colours()) else { continue };
        if tiles.tall > 60.0 {
            c.icon(day.sort.icon(), middle - 22.0, y + 25.0, 44.0);
            if let Some(warm) = day.warmest(metric) {
                c.text(&format!("{warm}°"), middle + 2.0, y + 69.0, 26.0, 21.0, Weight::Bold, Align::Middle);
            }
        } else {
            c.icon(day.sort.icon(), middle - 21.0, y + 4.0, 42.0);
        }
    }
}

/// How many days there were of each sort, and how many there are as a rule.
fn counts(c: &mut Canvas, y: f32, l: Language, recap: &Recap) {
    let sorts = [
        (Icon::Sun, l.say("Sunny", "Sole")),
        (Icon::Clouds, l.say("Cloudy", "Nuvole")),
        (Icon::Rain, l.say("Rainy", "Pioggia")),
        (Icon::Storm, l.say("Stormy", "Temporali")),
    ];
    let wide = WIDE / 4.0;
    // (The colours are told here.)
    let key = Tiles::of(recap.days.len()).has_colours();
    for (i, (icon, name)) in sorts.into_iter().enumerate() {
        let middle = LEFT + wide * (i as f32 + 0.5);
        let n = recap.counts()[i].to_string();
        let left = middle - (50.0 + c.font.width(&n, 38.0, Weight::Bold)) / 2.0;
        c.icon(icon, left, y + 10.0, 44.0);
        c.text(&n, left + 50.0, y + 10.0, 46.0, 38.0, Weight::Bold, Align::Left);
        let dot = if key { 19.0 } else { 0.0 };
        let size = c.fitting(name, wide - 14.0 - dot, 22.5, Weight::Bold).unwrap_or(SMALLEST);
        if key {
            let x = middle - (dot + c.font.width(name, size, Weight::Bold)) / 2.0;
            c.card(x, y + 66.0, 13.0, 13.0, 3.0, colours()[i]);
        }
        c.text(name, middle + dot / 2.0, y + 58.0, 28.0, size, Weight::Bold, Align::Middle);
        let usual = format!("{} {}", l.say("average", "media"), recap.usual()[i]);
        c.text_ink(&usual, middle, y + 88.0, 26.0, SMALLEST, Weight::Medium, Align::Middle, glass(0.75));
    }
}

pub(super) fn recap_page(r: &Report) -> Layout<'_> {
    let l = r.language;
    let Some((recap, now)) = r.recap.as_ref().zip(r.season(r.now)) else {
        // (They were turned off while the page was open, or begun anew.)
        return Layout::new(Some(Sign::Calendar), l.say("Season", "Stagione"));
    };
    let mut page = Layout::new(Some(Sign::Season(recap.season)), l.season_summary(recap.season));
    let headline = recap.headline(l);
    let lines = LINE * headline.len() as f32;
    page.add(0.0, TOP + lines, None, move |c, y| {
        c.rect(0.0, y, WIDTH as f32, TOP + lines, BODY);
        let room = WIDTH as f32 - 56.0;
        for (i, line) in headline.iter().enumerate() {
            c.text_in(&[line], room, 28.0, y + 12.0 + LINE * i as f32, 42.0, 32.0, Weight::Bold);
        }
        c.text_in(&[&recap.length(l, now.day())], room, 28.0, y + 14.0 + lines, 32.0, 23.0, Weight::Medium);
    });
    let high = Tiles::of(recap.days.len()).height(recap.days.len());
    page.add(16.0, high + COUNTS, None, move |c, y| {
        panel(c, y, high + COUNTS, None);
        days(c, y, recap, r.metric);
        line_over(c, y + high);
        counts(c, y + high, l, recap);
    });
    let records = recap.records(l, r.metric);
    if !records.is_empty() {
        let tall = TITLE + EACH * records.len() as f32;
        page.add(16.0, tall, None, move |c, y| {
            panel(c, y, tall, Some((l.say("Notable events", "Eventi rilevanti"), HEAD)));
            for (i, record) in records.iter().enumerate() {
                let y = y + TITLE + EACH * i as f32;
                if i > 0 {
                    line_over(c, y);
                }
                c.icon(record.icon, LEFT + 16.0, y + 7.0, 44.0);
                c.text(&record.much, RIGHT - 20.0, y, EACH, 25.0, Weight::Bold, Align::Right);
                // (Those that stand under each other end at one place.)
                let right = RIGHT - 20.0 - c.font.width(&record.much, 25.0, Weight::Bold).max(50.0) - 14.0;
                c.text_ink(&record.when, right, y, EACH, 22.0, Weight::Medium, Align::Right, glass(0.75));
                let room = right - c.font.width(&record.when, 22.0, Weight::Medium) - 12.0 - LEFT - 74.0;
                c.text_in(&[record.what], room, LEFT + 74.0, y, EACH, 25.0, Weight::Medium);
            }
        });
    }
    page
}
