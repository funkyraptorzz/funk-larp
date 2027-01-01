//! The days to come: tomorrow by the hour, which is sure, and those behind it, which may still change
//! ([`Later`]).

use super::*;
use crate::app::report::{DAYS, Later, UP};

/// The afternoon that stands for a day, in minutes of it.
pub(super) const AFTERNOON: i64 = 14 * 60;
/// The rows of the card on the first page, and the cards of the days that may change.
const EACH: f32 = 58.0;
const TALL: f32 = 120.0;
const NOTE: f32 = 34.0;
/// What the card on the first page has under its heading.
const UNDER: f32 = 42.0;
/// How long the lines are that tell how sure a day is, and where they end on the first page.
const LONG: f32 = 104.0;
const SHORT: f32 = 76.0;
const LINE_AT: f32 = 274.0;
const CHANCE: Ink = ([0x9C, 0xD4, 0xFF], 1.0);

/// The days after tomorrow that are told by the hour: one, on the day of an update from a version that had
/// told it as sure.
fn sure(r: &Report) -> impl Iterator<Item = i64> {
    (r.tomorrow() + DAY..r.end).step_by(DAY as usize).filter(|&day| r.at(day + AFTERNOON).is_some())
}

/// How sure the days after tomorrow are, in a phrase: by how many of the six are likely
/// to change, one or none to over three.
fn changes(r: &Report) -> &'static str {
    let l = r.language;
    match r.sureness() {
        Some(0.89..) => l.say("Very high confidence", "Affidabilità molto alta"),
        Some(0.76..) => l.say("High confidence", "Affidabilità alta"),
        None | Some(0.53..) => l.say("Moderate confidence", "Affidabilità media"),
        Some(0.45..) => l.say("Low confidence", "Affidabilità bassa"),
        _ => l.say("Very low confidence", "Affidabilità molto bassa"),
    }
}

/// How high the card of the first page is.
pub(super) fn card_height(r: &Report) -> f32 {
    let days = 1 + sure(r).count() + r.later.len();
    let turns = (0..days as i64).filter(|day| r.begins(r.tomorrow() + day * DAY).is_some()).count();
    TITLE + UNDER + EACH * (1 + days) as f32 + season::TURN * turns as f32
}

/// The card of the first page: a row for each day.
pub(super) fn card(c: &mut Canvas, y: f32, r: &Report) {
    let l = r.language;
    let title = match l {
        Language::English => format!("{DAYS} Day Forecast"),
        Language::Italian => format!("Previsioni a {DAYS} giorni"),
    };
    panel(c, y, card_height(r), Some((&title, HEAD)));
    let today = (l.say("Today", "Oggi").to_string(), r.sky.as_ref(), r.now);
    let then = |day: i64, name: String| (name, r.at(day + AFTERNOON), day + AFTERNOON);
    let tomorrow = then(r.tomorrow(), l.say("Tomorrow", "Domani").into());
    let mut y = y + TITLE;
    c.text(changes(r), WIDTH as f32 / 2.0, y, UNDER, 22.0, Weight::Bold, Align::Middle);
    y += UNDER;
    // What is over the row of the day that begins at this midnight. (A season that began today is no news.)
    let over = |c: &mut Canvas, y: &mut f32, day: i64| match r.begins(day).filter(|_| day > r.now) {
        Some(season) => {
            season::turn(c, *y, l, season, true);
            *y += season::TURN;
        }
        None => line_over(c, *y),
    };
    for (name, sky, min) in [today, tomorrow].into_iter().chain(sure(r).map(|day| then(day, r.weekday(day)))) {
        over(c, &mut y, min.div_euclid(DAY) * DAY);
        row(c, y, EACH, &name, sky.map(|s| s.icon(r.night(min))), |c, right| {
            sureness(c, LINE_AT, y + EACH / 2.0, SHORT, None);
            c.text(&degrees(sky, min), right, y, EACH, 26.0, Weight::Bold, Align::Right);
        });
        y += EACH;
    }
    for day in &r.later {
        over(c, &mut y, day.from);
        row(c, y, EACH, &r.weekday(day.from), Some(day.icon()), |c, right| {
            c.text_ink(&day.heat.map_or("–".into(), |(_, most)| format!("{most}°")), right, y, EACH, 26.0, Weight::Bold, Align::Right, glass(0.8));
            if let Some(chances) = day.chances {
                sureness(c, LINE_AT, y + EACH / 2.0, SHORT, Some(chances.same));
                c.text_ink(&l.percent(chances.rain), RIGHT - 142.0, y, EACH, 22.0, Weight::Bold, Align::Right, CHANCE);
            }
        });
        y += EACH;
    }
}

/// How sure it is that a day comes as told, as a line up to `right` with its middle at `y`: straight where nothing
/// changes any more, in low waves for a day that is `sure` to stay by so much (0 to 1), in high ones where anything
/// may come.
fn sureness(c: &mut Canvas, right: f32, y: f32, long: f32, sure: Option<f32>) {
    c.wave(right - long, y, long, sure.map_or(0.0, |sure| 1.2 + 12.0 * (1.0 - sure)));
}

/// The weathers of a day from when people get up on: the one then may have come before.
fn through_the_day(r: &Report, day: i64) -> Vec<(i64, &Sky)> {
    let up = day + UP.0;
    r.until(day + DAY).filter(|(_, to, ..)| *to > up).map(|(from, .., sky)| (from.max(up), sky)).collect()
}

pub(super) fn days_page(r: &Report) -> Layout<'_> {
    let l = r.language;
    let mut page = Layout::new(Some(Sign::Calendar), l.say("Next days", "Prossimi giorni"));
    let day = r.tomorrow();
    if let Some(season) = r.begins(day) {
        page.add(0.0, season::TURN, None, move |c, y| {
            c.rect(0.0, y, WIDTH as f32, season::TURN, BODY);
            season::turn(c, y, l, season, false);
        });
    }
    let (words, line) = r.tomorrow_words();
    let label = l.say("Tomorrow afternoon", "Domani pomeriggio");
    let hero = Hero { label, sky: r.at(day + AFTERNOON), at: day + AFTERNOON, night: false, words: vec![words], line };
    page.add(0.0, 294.0, None, move |c, y| hero.paint(c, y, 294.0));
    page.add(28.0, TIMES, None, move |c, y| {
        let names = [("Night", "Notte", 3), ("Morning", "Mattina", 9), ("Midday", "Mezzodì", 13), ("Evening", "Sera", 19)];
        let parts = names.map(|(english, italian, hour)| {
            let min = day + hour * 60;
            (Time { text: l.say(english, italian).into(), half: None }, min, r.at(min))
        });
        times(c, y, r, &parts);
    });
    let list = through_the_day(r, day);
    if !list.is_empty() {
        let tall = TITLE + ROW * list.len() as f32;
        page.add(14.0, tall, None, move |c, y| {
            panel(c, y, tall, Some((l.say("Through the day", "Durante il giorno"), HEAD)));
            coming(c, y + TITLE, r, &list);
        });
    }
    for day in sure(r) {
        let list = through_the_day(r, day);
        let tall = TITLE + ROW * list.len() as f32;
        turn(&mut page, r, day);
        page.add(26.0, tall, None, move |c, y| {
            panel(c, y, tall, Some((&r.weekday(day), HEAD)));
            sureness(c, RIGHT - 18.0, y + TITLE / 2.0, LONG, None);
            coming(c, y + TITLE, r, &list);
        });
    }
    if !r.later.is_empty() {
        page.add(26.0, NOTE, None, move |c, y| {
            c.text(changes(r), WIDTH as f32 / 2.0, y, NOTE, 24.0, Weight::Bold, Align::Middle);
        });
    }
    for (i, day) in r.later.iter().enumerate() {
        let turns = turn(&mut page, r, day.from);
        page.add(if turns { 6.0 } else if i == 0 { 10.0 } else { 12.0 }, TALL, None, move |c, y| later(c, y, r, day));
    }
    page
}

/// Has the page say that a season begins at this midnight. Whether one does.
fn turn(page: &mut Layout, r: &Report, midnight: i64) -> bool {
    let (l, season) = (r.language, r.begins(midnight));
    if let Some(season) = season {
        page.add(8.0, season::TURN, None, move |c, y| season::turn(c, y, l, season, false));
    }
    season.is_some()
}

/// A day that may still change: what it is mostly like, and how likely rain and storms are.
fn later(c: &mut Canvas, y: f32, r: &Report, day: &Later) {
    let l = r.language;
    panel(c, y, TALL, None);
    c.icon(day.icon(), LEFT + 16.0, y + (TALL - 72.0) / 2.0, 72.0);
    let (at, right) = (LEFT + 106.0, RIGHT - 18.0);
    c.text(&r.weekday(day.from), at, y + 13.0, 32.0, 27.0, Weight::Bold, Align::Left);
    if let Some((least, most)) = day.heat {
        let (least, wide) = (format!("{least}°"), c.font.width("00°", 26.0, Weight::Bold));
        c.text_ink(&least, right, y + 13.0, 32.0, 26.0, Weight::Medium, Align::Right, glass(0.65));
        c.text(&format!("{most}°"), right - wide - 12.0, y + 13.0, 32.0, 26.0, Weight::Bold, Align::Right);
    }
    if let Some(chances) = day.chances {
        sureness(c, right, y + 62.0, LONG, Some(chances.same));
    }
    c.text_in(&[l.mostly(day.sort)], right - LONG - 14.0 - at, at, y + 47.0, 28.0, 23.0, Weight::Medium);
    if let Some(chances) = &day.chances {
        let [long, short] = l.chances(chances);
        let text = if c.fitting(&long, right - at, 22.0, Weight::Bold).is_some() { long } else { short };
        c.text_ink(&text, at, y + 78.0, 28.0, 22.0, Weight::Bold, Align::Left, CHANCE);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::outlook::Chances;
    use crate::app::report::tests::{in_season, with_days};
    use crate::season::Season;

    /// A week whose days stay as told with this likelihood each.
    fn week(same: f32, language: Language) -> Report {
        Report { language, ..with_days(&[(0, Kind::Clouds)], Chances { same, ..Chances::default() }) }
    }

    #[test]
    fn a_phrase_tells_how_much_may_change() {
        let art = Art::new().unwrap();
        let said = |same| changes(&week(same, Language::English));
        assert_eq!(
            [0.95, 0.8, 0.6, 0.5, 0.4].map(said),
            ["Very high confidence", "High confidence", "Moderate confidence", "Low confidence", "Very low confidence"]
        );
        for language in [Language::English, Language::Italian] {
            assert!([0.95, 0.8, 0.6, 0.5, 0.4].iter().all(|&same| art.font.width(changes(&week(same, language)), 24.0, Weight::Bold) < WIDE - 20.0));
        }
        // Before the chances are worked out.
        let mut unknown = week(0.95, Language::English);
        unknown.later[2].chances = None;
        assert_eq!(changes(&unknown), "Moderate confidence");
    }

    #[test]
    fn the_less_sure_a_day_the_higher_the_waves() {
        let font = Font::new().unwrap();
        let height = |sure| {
            let mut c = Canvas::new(&font, 200, 60).unwrap();
            sureness(&mut c, 190.0, 30.0, LONG, sure);
            c.bytes().chunks(200 * 4).filter(|row| row.chunks(4).any(|p| p[3] > 150)).count()
        };
        let all = [None, Some(1.0), Some(0.9), Some(0.7), Some(0.5), Some(0.3), Some(0.1)].map(height);
        assert!(all.is_sorted_by(|a, b| a < b) && all[0] <= 4 && all[6] < EACH as usize - 20, "{all:?}");
    }

    #[test]
    fn a_season_begins_between_two_days() {
        let week = |day| in_season(week(0.6, Language::English), Season::Summer, day);
        // On the seventh of its 14 days the next one is a day too far off, and on the first it has begun already.
        let high = |day| card_height(&week(day));
        let without = high(7);
        assert_eq!(high(1), without);
        assert_eq!([8, 12, 13, 14].map(|day| high(day) - without), [season::TURN; 4]);
        let parts = |day| days_page(&week(day)).blocks.iter().map(|b| b.height).collect::<Vec<_>>();
        assert!(!parts(7).contains(&season::TURN) && parts(14)[0] == season::TURN);
        // (The note over the days that aren't sure is before it.)
        assert!([(8, 5), (13, 0)].iter().all(|&(day, before)| parts(day).iter().rev().position(|&h| h == season::TURN) == Some(6 - before)), "{:?}", parts(8));
        // Two of them, where they are short.
        let mut short = week(2);
        short.seasons.as_mut().unwrap().cycle.days = 4;
        assert_eq!(card_height(&short), without + 2.0 * season::TURN);
    }

    #[test]
    fn the_line_leaves_room_for_the_name_of_a_day() {
        let font = Font::new().unwrap();
        for l in [Language::English, Language::Italian] {
            let names = (0..7).map(|day| l.weekday(day).to_string()).chain([l.say("Tomorrow", "Domani").into()]);
            names.for_each(|name| assert!(LEFT + 20.0 + font.width(&name, 26.0, Weight::Medium) < LINE_AT - SHORT - 6.0, "{name}"));
        }
        assert!(font.width(">95%", 22.0, Weight::Bold) < RIGHT - 142.0 - LINE_AT - 6.0);
    }
}
