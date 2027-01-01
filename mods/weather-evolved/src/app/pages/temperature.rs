//! How warm it will be: the next 24 hours in a line, and the warmest and the coolest of them.

use super::*;

/// The line's place beside its panel's left end, and how large it is.
const IN: f32 = 18.0;
const WIDE_LINE: f32 = 386.0;
const TALL_LINE: f32 = 196.0;
/// Over it are the weathers.
const OVER: f32 = 52.0;
const WARM: [u8; 3] = [0xFF, 0xB5, 0x4A];
const PANEL: f32 = TITLE + 18.0 + OVER + TALL_LINE + 52.0;

/// The highest and the lowest of these, the first of them each: when, and how warm.
fn ends(all: &[(i64, f32)]) -> Option<((i64, f32), (i64, f32))> {
    let high = all.iter().rev().max_by(|a, b| a.1.total_cmp(&b.1))?;
    let low = all.iter().min_by(|a, b| a.1.total_cmp(&b.1))?;
    Some((*high, *low))
}

/// "Up to 30° around 13:15", and what makes the biggest difference: "Cooler from 13:30".
fn words(r: &Report, all: &[(i64, f32)]) -> (String, String) {
    /// A weather that changes it by so many degrees is worth a line.
    const MUCH: f32 = 2.0;
    let l = r.language;
    let (Some((high, low)), Some(now)) = (ends(all), all.first()) else { return (String::new(), String::new()) };
    let whole = |t: f32| t as i32;
    // (To the next five minutes, for an "around".)
    let around = |min: i64| r.time((min + 4).div_euclid(5) * 5);
    let first = if whole(high.1) > whole(now.1) {
        l.warmest(true, whole(high.1), &around(high.0))
    } else if whole(low.1) < whole(now.1) {
        l.warmest(false, whole(low.1), &around(low.0))
    } else {
        l.say("The same for 24 hours", "Stabile per 24 ore").into()
    };
    let second = match r.jumps().find(|(_, by)| by.abs() >= MUCH) {
        Some((from, by)) => l.warmer_from(by > 0.0, &r.time(from)),
        None => l.say("No sudden changes", "Nessuno sbalzo").into(),
    };
    (first, second)
}

pub(super) fn temperature_page(r: &Report) -> Layout<'_> {
    let l = r.language;
    let mut page = Layout::new(Some(Sign::Thermometer), l.say("Temperature", "Temperatura"));
    let all = r.warmths();
    let (first, line) = words(r, &all);
    let words = match r.sky.as_ref() {
        Some(sky) if first.is_empty() => vec![sky.shares(l), sky.short_shares(l)],
        _ => vec![first],
    };
    let hero = Hero { label: l.say("Now", "Adesso"), sky: r.sky.as_ref(), at: r.now, night: r.night(r.now), words, line };
    page.add(0.0, 294.0, None, move |c, y| hero.paint(c, y, 294.0));
    let Some((high, low)) = ends(&all) else {
        no_forecast(&mut page, l);
        return page;
    };
    page.add(13.0, PANEL, None, move |c, y| {
        panel(c, y, PANEL, Some((l.say("Next 24 hours", "Prossime 24 ore"), HEAD)));
        graph(c, LEFT + IN, y + TITLE + 18.0 + OVER, r, &all, high, low);
    });
    page.add(13.0, 96.0, None, move |c, y| {
        panel(c, y, 96.0, None);
        let half = WIDE / 2.0;
        c.rect(LEFT + half - 1.0, y, 2.0, 96.0, glass(0.12));
        for (x, name, up, (min, t)) in [(LEFT, l.say("High", "Max"), true, high), (LEFT + half, l.say("Low", "Min"), false, low)] {
            let (middle, tip) = (x + 33.0, if up { (y + 36.0, y + 60.0) } else { (y + 60.0, y + 36.0) });
            c.line(&[(middle, tip.0), (middle, tip.1)], WHITE, 4.0);
            let side = if up { 10.0 } else { -10.0 };
            c.line(&[(middle - 10.0, tip.0 + side), (middle, tip.0), (middle + 10.0, tip.0 + side)], WHITE, 4.0);
            c.text(name, x + 60.0, y + 20.0, 28.0, 23.0, Weight::Medium, Align::Left);
            time(c, &r.time(min), x + 60.0, y + 48.0, 27.0, 22.0, Weight::Medium, Align::Left);
            c.text(&format!("{}°", t as i32), x + half - 16.0, y, 96.0, 34.0, Weight::Bold, Align::Right);
        }
    });
    page
}

/// The line with its left end at `x` and its top at `y`.
fn graph(c: &mut Canvas, x: f32, y: f32, r: &Report, all: &[(i64, f32)], high: (i64, f32), low: (i64, f32)) {
    let (w, h, end) = (WIDE_LINE, TALL_LINE, r.now + DAY);
    // Room for a number over the highest and under the lowest.
    let each = ((high.1 - low.1) / (h - 88.0)).max(0.05);
    let bottom = (high.1 + low.1 - h * each) / 2.0;
    let across = |min: i64| x + (min - r.now) as f32 / DAY as f32 * w;
    let up = |t: f32| y + h - (t - bottom) / each;

    // The nights are darker.
    for day in [-1, 0, 1].map(|d| (r.now.div_euclid(DAY) + d) * DAY) {
        let (from, to) = ((day + r.sun_on(day).1).max(r.now), (day + DAY + r.sun_on(day + DAY).0).min(end));
        if to > from {
            c.card(across(from), y - OVER, across(to) - across(from), h + OVER, 6.0, ([4, 18, 43], 0.3));
        }
    }
    let step = [1, 2, 5, 10, 20].into_iter().find(|&s| s as f32 / each >= 44.0).unwrap_or(20);
    let mut t = (bottom / step as f32).ceil() as i32 * step;
    while up(t as f32) > y {
        c.rect(x, up(t as f32) - 1.0, w, 2.0, glass(0.16));
        c.text(&format!("{t}°"), x + w + 8.0, up(t as f32) - 14.0, 28.0, 20.0, Weight::Medium, Align::Left);
        t += step;
    }

    let points: Vec<(f32, f32)> = all.iter().map(|&(min, t)| (across(min), up(t))).collect();
    c.under(&points, y + h, (WARM, 0.2));
    c.line(&points, (WARM, 1.0), 5.0);

    // The weathers, where there is room for one, with a line where a new one comes.
    let mut before = false;
    for (from, to, _, sky) in r.until(end) {
        let (a, b) = (across(from), across(to.min(end)));
        let room = b - a >= 34.0;
        if from > r.now && (room || before) {
            c.line(&[(a, y - 44.0), (a, y - 14.0)], glass(0.3), 2.0);
        }
        if room {
            c.icon(sky.icon(r.night((from + to.min(end)) / 2)), (a + b) / 2.0 - 18.0, y - 47.0, 36.0);
        }
        before = room;
    }

    c.dot(across(r.now), up(all[0].1), 8.0, WHITE, None);
    for (min, t, above) in [(high.0, high.1, true), (low.0, low.1, false)] {
        let (at, height) = (across(min), up(t));
        if min > r.now {
            c.dot(at, height, 8.0, (WARM, 1.0), Some((WHITE, 3.0)));
        }
        let text = format!("{}°", t as i32);
        let half = c.font.width(&text, 26.0, Weight::Bold) / 2.0;
        let line = if above { height - 43.0 } else { height + 11.0 };
        c.text(&text, at.clamp(x + half, x + w - half), line, 32.0, 26.0, Weight::Bold, Align::Middle);
    }
    let mut min = (r.now + 239).div_euclid(240) * 240;
    while min < end {
        let hour = r.hour(min);
        let hour = Time { text: hour.text.split(':').next().unwrap_or_default().into(), half: hour.half };
        let at = across(min);
        let align = if at - x < 12.0 { Align::Left } else { Align::Middle };
        time(c, &hour, at, y + h + 10.0, 30.0, 22.0, Weight::Medium, align);
        min += 240;
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::shown;
    use super::*;
    use crate::app::report::tests::{NOW, stormy, with};
    use crate::heat::Heat;
    use Kind::*;

    /// These degrees from so many minutes on.
    fn warm(list: &[(i64, i32)]) -> Report {
        let mut r = with(&list.iter().map(|&(min, _)| (min, Clouds)).collect::<Vec<_>>());
        r.spans.iter_mut().zip(list).for_each(|(s, (_, t))| s.sky.as_mut().unwrap().heat = Some(Heat::Now(*t)));
        r
    }

    #[test]
    fn the_words_tell_the_peak_and_the_change() {
        let said = |r: &Report| words(r, &r.warmths());
        let up = warm(&[(0, 25), (200, 30), (400, 21)]);
        assert_eq!(said(&up), ("Up to 30° around 21:45".into(), "Warmer from 21:23".into()));
        assert_eq!(said(&Report { language: Language::Italian, ..up }), ("Fino a 30° verso le 21:45".into(), "Più caldo dalle 21:23".into()));
        assert_eq!(said(&warm(&[(0, 25), (200, 21)])), ("Down to 21° around 21:45".into(), "Cooler from 21:23".into()));
        assert_eq!(said(&warm(&[(0, 25), (200, 25)])), ("The same for 24 hours".into(), "No sudden changes".into()));
        assert_eq!(said(&with(&[])), (String::new(), String::new()));
    }

    #[test]
    fn the_first_of_the_highest_and_of_the_lowest_count() {
        assert_eq!(ends(&[(1, 5.0), (2, 9.0), (3, 9.0), (4, 2.0), (5, 2.0)]), Some(((2, 9.0), (4, 2.0))));
        assert_eq!(ends(&[]), None);
    }

    #[test]
    fn any_line_can_be_drawn() {
        let page = Ui { page: Page::Temperature, ..Ui::default() };
        let flat = shown(&warm(&[(0, 25)]), page).0;
        let steep = shown(&warm(&[(0, -20), (700, 110)]), page).0;
        assert!(flat != steep);
        // Without a plan, or without the temperatures.
        let mut unknown = stormy();
        unknown.spans.iter_mut().for_each(|s| s.sky.as_mut().unwrap().heat = None);
        for r in [with(&[]), unknown] {
            assert_eq!(temperature_page(&r).blocks.len(), 2);
            shown(&r, page);
        }
        assert_eq!(temperature_page(&Report { now: NOW + 5, ..stormy() }).blocks.len(), 3);
    }
}
