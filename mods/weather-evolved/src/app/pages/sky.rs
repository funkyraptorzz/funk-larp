//! The sun and the moon: where they are on their ways over the sky and what comes next, how long the day is,
//! and the moon of tonight and of the nights after, or of the hours of the night for one that is the same each night.

use std::f32::consts::PI;

use super::*;
use crate::brain::calendar;
use crate::moon::{Moon, Phase};

const WARM: Ink = ([0xFF, 0xB5, 0x4A], 1.0);
const COOL: Ink = ([0xDC, 0xE5, 0xF6], 1.0);
/// The way of the sun: half a circle over the ground by day, and flatter under it by night. It is the edge
/// of the sky for the moon, which has a way of its own.
const R: f32 = 190.0;
const UNDER: f32 = 42.0;
/// The ground, from the top of the page.
const GROUND: f32 = 284.0;
/// The words over the ground, in the middle, and the time under them: how high they are, and half as wide as
/// they are at most.
const WORDS: (f32, f32) = (90.0, 75.0);
const TIME: (f32, f32) = (61.0, 85.0);
/// How large the moon is by day and by night.
const SMALL: f32 = 34.0;
const LARGE: f32 = 46.0;
const NIGHTS: i64 = 7;
/// For a moon that is the same every night: at these minutes from midnight, two hours apart.
const HOURS: [i64; 7] = [-6 * 60, -4 * 60, -2 * 60, 0, 2 * 60, 4 * 60, 6 * 60];
const MOON: f32 = TITLE + 146.0 + 2.0 + 108.0;

pub(super) fn long(minutes: i64) -> String {
    format!("{} h {:02} min", minutes / 60, minutes % 60)
}

pub(super) fn sky_page(r: &Report) -> Layout<'_> {
    let l = r.language;
    let mut page = Layout::new(Some(Sign::Sunrise), l.say("Sun and moon", "Sole e luna"));
    let night = r.night(r.now);
    let tall = GROUND + if night { 140.0 } else { 112.0 };
    page.add(0.0, tall, None, move |c, y| {
        c.rect(0.0, y, WIDTH as f32, tall, BODY);
        // (The mod's seasons don't go by the game's date: that may be in August in their winter.)
        let date = if r.seasons.is_some() { r.weekday(r.now) } else { l.date(calendar(r.now)) };
        c.text(&date, 28.0, y + 16.0, 32.0, 26.0, Weight::Medium, Align::Left);
        ways(c, y + GROUND, r, night);
    });
    if let Some(moon) = r.moon {
        page.add(14.0, MOON, None, move |c, y| tonight(c, y, r, &moon));
    }
    page.add(14.0, 66.0, None, move |c, y| {
        panel(c, y, 66.0, None);
        row(c, y, 66.0, l.say("Daylight", "Ore di luce"), None, |c, right| {
            c.text(&long(r.sun.1 - r.sun.0), right, y, 66.0, 26.0, Weight::Bold, Align::Right);
        });
    });
    page
}

/// The way of the moon over the ground, from where it rises to where it sets, on a sky whose edge is `R` from
/// the middle, or a night's way from the east to the west for one that never sets. One that would go through the words
/// is drawn higher.
struct Path {
    rises: i64,
    sets: i64,
    lift: f32,
}

impl Path {
    /// `None` if there is none, or none that leaves the words free.
    fn of(moon: &Moon, min: i64, midnight: i64) -> Option<Path> {
        // (The face is 92 wide in a square of 100.)
        const ROOM: f32 = LARGE * 0.46 + 1.0;
        let (rises, sets) = moon.pass(min).or_else(|| moon.round(midnight))?;
        let way: Vec<(f32, f32)> = (0..=100).map(|i| moon.seen(rises + (sets - rises) * i / 100)).collect();
        let free = |lift: f32| {
            way.iter().all(|(x, up)| {
                let away = |(high, half): (f32, f32)| ((x * R).abs() - half).max(0.0).hypot((up * R * lift - high).max(0.0));
                up * lift <= 1.0 && away(WORDS).min(away(TIME)) >= ROOM
            })
        };
        let lift = (0..60).map(|i| 1.0 + 0.05 * i as f32).find(|&lift| free(lift))?;
        Some(Path { rises, sets, lift })
    }

    /// Beside the middle of the ground, and over it.
    fn at(&self, moon: &Moon, min: i64) -> (f32, f32) {
        let (x, up) = moon.seen(min);
        (x * R, up * R * self.lift)
    }
}

/// The sunset before and the sunrise after now, by night.
fn around(r: &Report) -> (i64, i64) {
    let night = r.midnight();
    (night - DAY + r.sun_on(night - 1).1, night + r.sun_on(night).0)
}

/// What the words over the ground tell: the next sunset or sunrise, or by night what the moon does before.
fn next(r: &Report, night: bool) -> (&'static str, i64) {
    let l = r.language;
    if !night {
        return (l.say("Sunset at", "Tramonto alle"), r.now.div_euclid(DAY) * DAY + r.sun.1);
    }
    let rise = around(r).1;
    match r.moon.and_then(|moon| Some((moon.is_up(r.now), moon.next_turn(r.now)?))) {
        Some((true, at)) if at < rise => (l.say("Moonset at", "Luna fino alle"), at),
        Some((false, at)) if at < rise => (l.say("Moonrise at", "Luna dalle"), at),
        _ => (l.say("Sunrise at", "Alba alle"), rise),
    }
}

/// The sun and the moon on their ways, over the ground at `base` and under it.
fn ways(c: &mut Canvas, base: f32, r: &Report, night: bool) {
    let (l, middle, today) = (r.language, WIDTH as f32 / 2.0, r.now.div_euclid(DAY) * DAY);
    let (set, rise) = if night { around(r) } else { (today + r.sun.1, today + r.sun.0) };
    let (from, to) = (rise.min(set), rise.max(set));
    let part = (r.now - from) as f32 / (to - from) as f32;
    // From the left over the ground, and back under it.
    let day = |part: f32| (middle - R * (PI * part).cos(), base - R * (PI * part).sin());
    let back = |part: f32| (middle + R * (PI * part).cos(), base + UNDER * (PI * part).sin());
    let line = |to: f32, at: &dyn Fn(f32) -> (f32, f32)| (0..=60).map(|i| at(to * i as f32 / 60.0)).collect::<Vec<_>>();
    // By night there is the moon's way, if it has one before the sun is back.
    let (what, at) = next(r, night);
    let moon = r.moon.and_then(|moon| Some((moon, Path::of(&moon, r.now, r.midnight())?)));
    let moon = moon.filter(|(_, path)| path.rises <= r.now || night && path.rises <= at);
    if night {
        c.dotted(&line(1.0, &back), glass(0.24), 4.0, 12.0);
    }
    if !night || moon.is_none() {
        c.dotted(&line(1.0, &day), glass(0.34), 5.0, 13.0);
    }
    if !night {
        c.line(&line(part, &day), WARM, 6.0);
    }
    if let Some((moon, path)) = &moon {
        let place = |min: i64| {
            let (x, up) = path.at(moon, min);
            (middle + x, base - up.max(0.0))
        };
        let way = |to: i64| (0..=60).map(|i| place(path.rises + (to - path.rises) * i / 60)).collect::<Vec<_>>();
        c.dotted(&way(path.sets), glass(if night { 0.4 } else { 0.26 }), if night { 5.0 } else { 4.0 }, 12.0);
        if path.rises < r.now {
            if night {
                c.line(&way(r.now), COOL, 5.0);
            }
            let ((x, y), face, size) = (place(r.now), moon.face(r.now), if night { LARGE } else { SMALL });
            // (Its way doesn't show through its dark side.)
            c.dot(x, y, size * 0.46, ([0x0B, 0x1C, 0x3A], 1.0), None);
            c.moon_face(x - size / 2.0, y - size / 2.0, size, face.lit, face.side);
        }
    }
    c.rect(30.0, base - 1.0, WIDTH as f32 - 60.0, 2.0, glass(0.5));

    let words = r.time(at);
    c.text(what, middle, base - WORDS.0 - 6.0, 29.0, 23.0, Weight::Medium, Align::Middle);
    time(c, &words, middle, base - TIME.0 - 9.0, 64.0, if words.half.is_some() { 48.0 } else { 62.0 }, Weight::Medium, Align::Middle);

    if night {
        let (x, y) = back(part);
        c.dot(x, y, 11.0, ([0xF7, 0xA6, 0x2C], 0.45), Some((([0xFF, 0xC6, 0x4F], 0.8), 2.5)));
    } else {
        let (x, y) = day(part);
        c.sun_at(x, y, 21.0);
    }

    let y = base + if night { 58.0 } else { 16.0 };
    for (x, align, name, min) in [(30.0, Align::Left, l.say("Sunrise", "Alba"), rise), (482.0, Align::Right, l.say("Sunset", "Tramonto"), set)] {
        c.text(name, x, y, 29.0, 23.0, Weight::Medium, align);
        time(c, &r.time(min), x, y + 30.0, 32.0, 26.0, Weight::Bold, align);
    }
    if let Some(play) = r.play_until(at) {
        for (i, words) in l.in_play_of(play).iter().enumerate() {
            c.text(words, middle, y + 1.0 + 30.0 * i as f32, 29.0, 22.0, Weight::Medium, Align::Middle);
        }
    }
}

fn percent(lit: f32) -> i64 {
    (lit * 100.0).round() as i64
}

/// The next new or full moon: on a day of this week, or a date. (Beside the mod's seasons there are no dates.)
fn next_big(r: &Report, moon: &Moon, midnight: i64) -> Option<String> {
    let (phase, on) = moon.next_big(midnight)?;
    let days = (on - midnight) / DAY;
    if r.seasons.is_some() && days >= 7 {
        return Some(r.language.moon_in(phase, days));
    }
    // (A night is of the day it begins on.)
    Some(r.language.moon_on(phase, days < 7, calendar(on - DAY)))
}

fn tonight(c: &mut Canvas, y: f32, r: &Report, moon: &Moon) {
    let (l, midnight) = (r.language, r.midnight());
    panel(c, y, MOON, Some((l.say("Moon tonight", "Luna di stanotte"), HEAD)));
    let (face, (phase, more)) = (moon.face_of(midnight), moon.phase(midnight));
    // (The game's own changes by the hour, not from night to night.)
    let same = more.is_none() && moon.round(midnight).is_some();
    let (face, phase) = if same && r.night(r.now) { (moon.face(r.now), Phase::of(moon.face(r.now).lit)) } else { (face, phase) };
    let top = y + TITLE;
    c.moon_face(LEFT + 20.0, top + 17.0, 112.0, face.lit, face.side);
    let (x, room) = (LEFT + 152.0, WIDE - 172.0);
    c.text_in(&[l.moon(phase, more)], room, x, top + 10.0, 34.0, 28.0, Weight::Bold);
    let turn = moon.next_turn(r.now).filter(|&at| at < r.now + DAY).map(|at| l.moon_turns(moon.is_up(r.now), &r.time(at)));
    let most = same.then(|| {
        let (at, lit) = moon.most(around(r));
        l.moon_most(&r.time(at), percent(lit))
    });
    let lines = [Some(l.lit(percent(face.lit))), turn, most, next_big(r, moon, midnight)];
    for (i, words) in lines.iter().flatten().enumerate() {
        c.text_in(&[words], room, x, top + 45.0 + 30.0 * i as f32, 30.0, 23.0, Weight::Medium);
    }

    let row = top + 146.0;
    line_over(c, row);
    let each = (WIDE - 24.0) / NIGHTS as f32;
    if same {
        for (i, at) in HOURS.map(|by| midnight + by).into_iter().enumerate() {
            let (face, middle) = (moon.face(at), LEFT + 12.0 + each * (i as f32 + 0.5));
            c.moon_face(middle - 23.0, row + 16.0, 46.0, face.lit, face.side);
            let near = r.night(r.now) && (r.now - at).abs() < 60;
            // (Only the hour: there is no room for "22:00" seven times.)
            let hour = r.hour(at);
            let hour = Time { text: hour.text.split(':').next().unwrap_or_default().into(), ..hour };
            time(c, &hour, middle, row + 68.0, 28.0, 22.0, if near { Weight::Bold } else { Weight::Medium }, Align::Middle);
        }
        return;
    }
    for i in 0..NIGHTS {
        let at = midnight + i * DAY;
        let (face, middle) = (moon.face_of(at), LEFT + 12.0 + each * (i as f32 + 0.5));
        c.moon_face(middle - 23.0, row + 16.0, 46.0, face.lit, face.side);
        let day: String = l.weekday(calendar(at - DAY).2).chars().take(3).collect();
        c.text(&day, middle, row + 68.0, 28.0, 22.0, if i == 0 { Weight::Bold } else { Weight::Medium }, Align::Middle);
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::shown;
    use super::*;
    use crate::app::report::tests::{NOW, in_season, stormy};
    use crate::brain::clock_minutes;
    use crate::season::Season;

    /// 27 August 2019 at this hour, with the moon of that night.
    fn on(hour: u32) -> Report {
        let now = clock_minutes(2019, 7, 27, hour, 0);
        let mut r = stormy();
        r.spans.iter_mut().for_each(|s| s.from += now - NOW);
        Report { now, end: now + 2 * DAY, ..r }
    }

    #[test]
    fn the_next_big_moon_is_told_by_its_day() {
        let r = on(9);
        let moon = r.moon.unwrap();
        let said = |r: &Report, midnight| next_big(r, &moon, midnight).unwrap();
        assert_eq!(said(&r, r.midnight()), "New moon on Thursday");
        let later = r.midnight() + 5 * DAY;
        assert!(said(&r, later).starts_with("Full moon on 1"), "{}", said(&r, later));
        let italian = Report { language: Language::Italian, ..r.clone() };
        assert_eq!(said(&italian, italian.midnight()), "Luna nuova giovedì");
        assert!(said(&italian, later).starts_with("Luna piena il 1") && said(&italian, later).ends_with(" settembre"));
        // The mod's seasons have no dates, but the days of the week.
        let [english, italian] = [Language::English, Language::Italian].map(|language| Report { language, ..in_season(r.clone(), Season::Winter, 5) });
        assert_eq!(said(&english, english.midnight()), "New moon on Thursday");
        assert!(said(&english, later).starts_with("Full moon in 1") && said(&english, later).ends_with(" days"), "{}", said(&english, later));
        assert!(said(&italian, later).starts_with("Luna piena tra 1") && said(&italian, later).ends_with(" giorni"));
    }

    /// The words that can be over the ground.
    fn over(l: Language) -> [&'static str; 4] {
        [("Sunset at", "Tramonto alle"), ("Moonrise at", "Luna dalle"), ("Moonset at", "Luna fino alle"), ("Sunrise at", "Alba alle")].map(|(e, i)| l.say(e, i))
    }

    #[test]
    fn the_moon_leaves_the_words_free() {
        let (font, real) = (Art::new().unwrap().font, on(9).moon.unwrap());
        for text in [Language::English, Language::Italian].map(over).iter().flatten() {
            assert!(font.has(text) && font.width(text, 23.0, Weight::Medium) <= 2.0 * WORDS.1, "{text}");
        }
        let half_day = font.width("10:58", 48.0, Weight::Medium) + 48.0 * 0.08 + font.width("PM", 48.0 * HALF, Weight::Bold);
        assert!(half_day.max(font.width("20:58", 62.0, Weight::Medium)) <= 2.0 * TIME.1);
        // The real one is as high as it is, one that stays low is drawn higher, and one that all but stays on one
        // side of the ground isn't drawn.
        let noon = clock_minutes(2019, 7, 27, 12, 0);
        let lift = |lean, beside| Path::of(&Moon { lean, beside, ..real }, noon, noon + DAY / 2).map(|p| p.lift);
        assert_eq!([(90.0, 0.5), (90.0, 0.0), (100.0, 0.5)].map(|(l, b)| lift(l, b)), [Some(1.0); 3]);
        assert!(lift(110.0, 0.7).unwrap() > 1.0);
        assert_eq!(lift(90.0, 3.0), None);
        // The game's own never sets: it goes over the words from the evening to the morning.
        let games = Moon { speed: 1.0, lean: 362.0, beside: 0.8, sway: 0.1, ..real };
        let path = Path::of(&games, noon, noon + DAY / 2).unwrap();
        assert_eq!((path.rises, path.sets), (noon + 6 * 60, noon + 18 * 60));
        let [from, middle, to] = [6, 12, 18].map(|hours| path.at(&games, noon + hours * 60));
        assert!(from.0 < -0.7 * R && middle.0.abs() < 2.0 && to.0 > 0.7 * R && (middle.1 - from.1).abs() < 12.0, "{from:?} {middle:?} {to:?}");
    }

    #[test]
    fn the_words_over_the_ground_tell_what_comes_first() {
        for l in [Language::English, Language::Italian] {
            // Half full on 23 August: it rises in the night. Full on 14 September.
            let at = |month, day, hour| {
                let now = clock_minutes(2019, month, day, hour, 0);
                let r = Report { now, language: l, ..on(hour) };
                let night = r.night(now);
                let (what, at) = next(&r, night);
                (what, (at - now) / 60)
            };
            assert_eq!(at(7, 27, 12), (l.say("Sunset at", "Tramonto alle"), 7));
            assert_eq!(at(7, 23, 21).0, l.say("Moonrise at", "Luna dalle"));
            assert_eq!(at(7, 24, 5).0, l.say("Sunrise at", "Alba alle"));
            assert_eq!(at(8, 6, 21).0, l.say("Moonset at", "Luna fino alle"));
        }
    }

    #[test]
    fn it_is_drawn_at_every_hour_with_and_without_a_moon() {
        let page = Ui { page: Page::Sky, ..Ui::default() };
        for hour in 0..24 {
            for clock24 in [true, false] {
                let r = Report { clock24, language: [Language::English, Language::Italian][hour as usize % 2], ..on(hour) };
                let with = shown(&r, page).0;
                let without = Report { moon: None, ..r };
                assert_ne!(with, shown(&without, page).0);
                assert_eq!(sky_page(&without).blocks.len(), 2);
            }
        }
    }

    #[test]
    fn the_games_moon_is_shown_by_the_hour() {
        // By day it is told as at midnight, and by night as it is now.
        let page = Ui { page: Page::Sky, ..Ui::default() };
        for (hour, clock24) in [(12, true), (22, true), (2, false), (5, true)] {
            let r = Report { clock24, moon: Some(crate::moon::tests::GAMES), ..on(hour) };
            assert_eq!(sky_page(&r).blocks.len(), 3);
            assert_ne!(shown(&r, page).0, shown(&Report { moon: Some(crate::moon::tests::REAL), ..r }, page).0);
        }
        let half_day = Report { clock24: false, ..stormy() }.hour(22 * 60);
        let font = Art::new().unwrap().font;
        let wide = font.width(&half_day.text, 22.0, Weight::Bold) + 22.0 * 0.08 + font.width("PM", 22.0 * HALF, Weight::Bold);
        assert!(wide < (WIDE - 24.0) / HOURS.len() as f32, "{wide}");
    }

    #[test]
    fn the_words_beside_the_moon_fit() {
        use crate::moon::Phase::*;
        let art = Art::new().unwrap();
        let c = Canvas::new(&art.font, WIDTH, HEIGHT).unwrap();
        for l in [Language::English, Language::Italian] {
            let fits = |text: &str, size, w| assert!(art.font.has(text) && c.fitting(text, WIDE - 172.0, size, w).is_some(), "{text}");
            for (phase, more) in [New, Crescent, Quarter, Gibbous, Full].into_iter().flat_map(|p| [(p, Some(true)), (p, Some(false)), (p, None)]) {
                fits(l.moon(phase, more), 28.0, Weight::Bold);
            }
            (0..=100).for_each(|p| fits(&l.lit(p), 23.0, Weight::Medium));
            fits(&l.moon_most(&Report { clock24: false, ..stormy() }.time(4 * 60 + 45), 100), 23.0, Weight::Medium);
            for (month, day) in (0..12).flat_map(|m| (1..=31).map(move |d| (m, d))) {
                fits(&l.moon_on(Full, false, (month, day, 2)), 23.0, Weight::Medium);
                fits(&l.moon_on(New, true, (month, day, day as usize % 7)), 23.0, Weight::Medium);
            }
            for clock24 in [true, false] {
                let r = Report { clock24, ..stormy() };
                (0..24).for_each(|h| [true, false].iter().for_each(|&up| fits(&l.moon_turns(up, &r.time(h * 60 + 47)), 23.0, Weight::Medium)));
            }
        }
    }
}
