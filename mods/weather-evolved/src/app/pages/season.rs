//! The mod's own seasons: the line under the place and the card on the first page, what stands between two days
//! where one begins, and the page that the card opens.

use std::f32::consts::PI;

use super::*;
use crate::app::draw::season_ink;
use crate::app::report::Seasons;
use crate::heat;
use crate::season::{Hurricanes, Season, Spot, sun_at};

/// The card on the first page, and the row between two days.
pub(super) const CARD: f32 = 92.0;
pub(super) const TURN: f32 = 40.0;
/// The top of the page, a row of what the season is like, and the card of the daylight.
const TOP: f32 = 262.0;
const EACH: f32 = 58.0;
const LIGHT: f32 = TITLE + 176.0;
/// For so many days the card on the first page tells of how the last season was.
const NEWS: u32 = 3;
/// Around the dot that tells where the year is.
const EDGE: (Ink, f32) = (([0x12, 0x35, 0x6B], 1.0), 3.0);

/// The line under the place: "Summer, day 10 of 14".
pub(super) fn line(r: &Report) -> Option<(Season, String)> {
    let spot = r.season(r.now)?;
    Some((spot.season(), format!("{}, {}", r.language.season(spot.season()), r.language.season_day(spot.day(), spot.days))))
}

/// When the next one begins: "Autumn from Sunday", or in how many days if that is further off.
fn next(r: &Report, now: Spot) -> String {
    let (l, left) = (r.language, now.days as i64 + 1 - now.day() as i64);
    let day = r.tomorrow() + (left - 1) * DAY;
    l.season_comes(Season::ALL[(now.number + 1).rem_euclid(4) as usize], left, &r.weekday(day))
}

/// The card on the first page.
pub(super) fn card(c: &mut Canvas, y: f32, r: &Report, now: Spot) {
    let (l, season) = (r.language, now.season());
    panel(c, y, CARD, None);
    c.card(LEFT + 16.0, y + 15.0, 62.0, 62.0, 31.0, glass(0.13));
    c.season(season, LEFT + 28.0, y + 27.0, 38.0, season_ink(season));
    c.text(l.season(season), LEFT + 96.0, y + 13.0, 34.0, 27.0, Weight::Bold, Align::Left);
    // (While it is news.)
    let was = r.recap.as_ref().filter(|_| now.day() <= NEWS).map(|recap| l.season_summary_there(recap.season));
    c.text_in(&[&was.unwrap_or_else(|| next(r, now))], RIGHT - 48.0 - LEFT - 96.0, LEFT + 96.0, y + 48.0, 28.0, 22.5, Weight::Medium);
    c.text(&capital(&l.season_day(now.day(), now.days)), RIGHT - 48.0, y + 13.0, 34.0, 22.5, Weight::Medium, Align::Right);
    let (x, middle) = (RIGHT - 26.0, y + 31.0);
    c.line(&[(x - 4.0, middle - 9.0), (x + 5.0, middle), (x - 4.0, middle + 9.0)], glass(0.7), 3.0);
}

/// Between two days: a season begins. In a card it is a row of that.
pub(super) fn turn(c: &mut Canvas, y: f32, l: Language, season: Season, row: bool) {
    let (rgb, _) = season_ink(season);
    let text = l.season_begins(season);
    let wide = 34.0 + c.font.width(text, 22.0, Weight::Bold);
    let (x, middle) = ((WIDTH as f32 - wide) / 2.0, y + TURN / 2.0);
    if row {
        c.rect(LEFT, y, WIDE, TURN, (rgb, 0.13));
    }
    c.season(season, x, middle - 13.0, 26.0, (rgb, 1.0));
    c.text(text, x + 34.0, y, TURN, 22.0, Weight::Bold, Align::Left);
    for (from, to) in [(LEFT + 14.0, x - 14.0), (x + wide + 14.0, RIGHT - 14.0)] {
        c.rect(from, middle - 1.0, to - from, 2.0, (rgb, 0.6));
    }
}

/// How much of something there is, against the whole year: 1 is as much as then.
fn against_usual(much: f64, l: Language) -> &'static str {
    match much {
        ..0.75 => l.say("Below annual average", "Sotto la media annua"),
        ..1.33 => l.say("Near annual average", "Nella media annua"),
        _ => l.say("Above annual average", "Sopra la media annua"),
    }
}

/// What the season is like: a picture, what it is about, and how that is.
fn is_like(r: &Report, seasons: &Seasons, now: Spot) -> Vec<(Icon, &'static str, String)> {
    let l = r.language;
    let (low, high) = heat::warmest(Some(now.season()).filter(|_| seasons.own));
    let [low, high] = [low, high].map(|t| if r.metric { t } else { t * 1.8 + 32.0 } as i32);
    let (rain, storms) = seasons.cycle.against_the_year(r.now, DAY);
    let mut all = vec![
        (Icon::Sun, l.say("Daytime highs", "Massime diurne"), format!("{low}–{high}°")),
        (Icon::CloudRain, l.say("Rain", "Pioggia"), against_usual(rain, l).into()),
        (Icon::Storm, l.say("Storms", "Temporali"), against_usual(storms, l).into()),
    ];
    if seasons.hurricanes {
        let how = match seasons.cycle.hurricanes(r.now, DAY) {
            Hurricanes::Rare => l.say("Low risk", "Rischio basso"),
            Hurricanes::Few => l.say("Low activity", "Attività bassa"),
            Hurricanes::Likelier => l.say("Moderate risk", "Rischio moderato"),
            Hurricanes::Many => l.say("High activity", "Attività alta"),
        };
        all.push((Icon::Hurricane, l.say("Hurricanes", "Uragani"), how.into()));
    }
    all
}

pub(super) fn season_page(r: &Report) -> Layout<'_> {
    let l = r.language;
    let Some((seasons, now)) = r.seasons.zip(r.season(r.now)) else {
        // (They were turned off while the page was open.)
        return Layout::new(Some(Sign::Calendar), l.say("Season", "Stagione"));
    };
    let season = now.season();
    let mut page = Layout::new(Some(Sign::Season(season)), l.say("Season", "Stagione"));
    page.add(0.0, TOP, None, move |c, y| {
        c.rect(0.0, y, WIDTH as f32, TOP, BODY);
        ring(c, (134.0, y + TOP / 2.0), now);
        let x = 260.0;
        let room = WIDTH as f32 - 20.0 - x;
        let mut lines = vec![(capital(&l.season_day(now.day(), now.days)), Weight::Medium), (next(r, now), Weight::Bold)];
        // (What it is known for, if for anything: one thing or two.)
        lines.extend(seasons.cycle.known_for(r.now, DAY).into_iter().map(|mood| (l.mood(mood).into(), Weight::Medium)));
        let top = y + (TOP - 70.0 - 36.0 * lines.len() as f32) / 2.0;
        c.text_in(&[l.season(season)], room, x, top, 58.0, 46.0, Weight::Bold);
        for (i, (line, weight)) in lines.iter().enumerate() {
            c.text_in(&[line], room, x, top + 64.0 + 36.0 * i as f32, 34.0, 26.0, *weight);
        }
    });
    let rows = is_like(r, &seasons, now);
    let tall = TITLE + EACH * rows.len() as f32;
    page.add(16.0, tall, None, move |c, y| {
        panel(c, y, tall, Some((l.this_season(season), HEAD)));
        for (i, (icon, what, how)) in rows.iter().enumerate() {
            let y = y + TITLE + EACH * i as f32;
            if i > 0 {
                line_over(c, y);
            }
            c.icon(*icon, LEFT + 16.0, y + 7.0, 44.0);
            c.text(what, LEFT + 74.0, y, EACH, 25.0, Weight::Medium, Align::Left);
            c.text(how, RIGHT - 20.0, y, EACH, 24.0, Weight::Bold, Align::Right);
        }
    });
    // (Without its own times the sun does the same all year.)
    if seasons.sun {
        page.add(16.0, LIGHT, None, move |c, y| daylight(c, y, r, &seasons, now));
    }
    if let Some(recap) = &r.recap {
        page.add(16.0, recap::SLIM, Some(Card::Season), move |c, y| recap::slim(c, y, l, recap));
    }
    page
}

/// How far into the year the middle of this day is.
fn of_year(day: Spot) -> f64 {
    Spot { gone: day.gone.floor() + 0.5, ..day }.of_year()
}

/// The year as a ring around the season's sign, the middle of winter at its top, and where it is now.
fn ring(c: &mut Canvas, (x, y): (f32, f32), now: Spot) {
    const R: f32 = 84.0;
    const THICK: f32 = 18.0;
    const INNER: f32 = 74.0;
    let at = |of_year: f32| {
        let turn = PI / 2.0 * (of_year - 0.5) - PI / 2.0;
        (x + R * turn.cos(), y + R * turn.sin())
    };
    // (The ends of a line are round, and go beyond it.)
    let gap = THICK / (PI * R) + 0.024;
    for season in Season::ALL {
        let from = season as usize as f32 + gap;
        let part: Vec<_> = (0..=24).map(|i| at(from + (1.0 - 2.0 * gap) * i as f32 / 24.0)).collect();
        c.line(&part, (season_ink(season).0, if season == now.season() { 1.0 } else { 0.62 }), THICK);
    }
    let (dot_x, dot_y) = at(of_year(now) as f32);
    c.dot(dot_x, dot_y, THICK * 0.78, WHITE, Some(EDGE));
    c.season(now.season(), x - INNER / 2.0, y - INNER / 2.0, INNER, WHITE);
}

/// How long the day is, how the next one is, and how that goes over the year, from the first day of winter on.
fn daylight(c: &mut Canvas, y: f32, r: &Report, seasons: &Seasons, now: Spot) {
    let l = r.language;
    panel(c, y, LIGHT, Some((l.say("Daylight", "Ore di luce"), HEAD)));
    let top = y + TITLE;
    let long = |min: i64| seasons.cycle.sun_on(min, DAY).1 - seasons.cycle.sun_on(min, DAY).0;
    c.text(&sky::long(r.sun.1 - r.sun.0), LEFT + 20.0, top + 8.0, 34.0, 26.0, Weight::Bold, Align::Left);
    c.text(&l.longer_tomorrow(long(r.tomorrow()) - long(r.now)), RIGHT - 20.0, top + 8.0, 34.0, 23.0, Weight::Medium, Align::Right);

    let (x, wide, high, low) = (LEFT + 22.0, WIDE - 44.0, top + 58.0, top + 126.0);
    let light = |of_year: f64| sun_at(of_year).1 - sun_at(of_year).0;
    let (least, most) = (light(0.5), light(2.5));
    let at = |of_year: f64| (x + wide * of_year as f32 / 4.0, low - (low - high) * ((light(of_year) - least) / (most - least)) as f32);
    for season in Season::ALL {
        let (from, (rgb, _)) = (season as usize as f64, season_ink(season));
        let part: Vec<_> = (0..=20).map(|i| at(from + i as f64 / 20.0)).collect();
        c.line(&part, (rgb, if season == now.season() { 1.0 } else { 0.5 }), 5.0);
        c.season(season, x + wide * (from as f32 + 0.5) / 4.0 - 13.0, top + 140.0, 26.0, (rgb, if season == now.season() { 1.0 } else { 0.65 }));
    }
    let (dot_x, dot_y) = at(of_year(now));
    c.dot(dot_x, dot_y, 9.0, WHITE, Some(EDGE));
}
