//! The best moments of today and tomorrow, each with its picture, when it is and why.

use super::*;
use crate::app::moments::{GLOW, Moment, What, best, open};

const EACH: f32 = 116.0;
/// More on one day than this are left out, the most ordinary ones first.
const MOST: usize = 6;
/// The times stand out.
const WHEN: Ink = ([0xFF, 0xD5, 0x8F], 1.0);

pub(super) fn moments_page(r: &Report) -> Layout<'_> {
    let l = r.language;
    let mut page = Layout::new(Some(Sign::Star), l.say("Best moments", "Momenti migliori"));
    page.shade = 0.3;
    if r.spans.is_empty() {
        no_forecast(&mut page, l);
        return page;
    }
    let all = r.moments();
    let days = [(Day::Today, l.say("Today", "Oggi")), (Day::Tonight, l.say("After midnight", "Dopo mezzanotte")), (Day::Tomorrow, l.say("Tomorrow", "Domani"))];
    let hidden = hidden(r, &all);
    for (day, title) in days {
        let of_day = best(all.iter().filter(|m| r.day(m.from) == day).cloned().collect(), MOST);
        let mut gap = 12.0;
        if !of_day.is_empty() {
            page.add(16.0, 32.0, None, move |c, y| {
                c.text(title, LEFT, y, 32.0, 26.0, Weight::Bold, Align::Left);
            });
        }
        for m in of_day {
            page.add(gap, EACH, None, move |c, y| one(c, y, r, &m));
            gap = 10.0;
        }
        if day == Day::Today && !hidden.is_empty() {
            let (hidden, tall) = (hidden.clone(), TITLE + 58.0 * hidden.len() as f32);
            page.add(16.0, tall, None, move |c, y| {
                panel(c, y, tall, Some((l.say("Not today", "Oggi no"), HEAD)));
                for (i, (name, icon)) in hidden.iter().enumerate() {
                    let y = y + TITLE + 58.0 * i as f32;
                    if i > 0 {
                        line_over(c, y);
                    }
                    c.text(name, LEFT + 20.0, y, 58.0, 26.0, Weight::Medium, Align::Left);
                    c.icon(*icon, RIGHT - 66.0, y + 6.0, 46.0);
                }
            });
        }
    }
    page
}

/// What the weather hides of today's sunset and tonight's stars, with that weather.
fn hidden(r: &Report, all: &[Moment]) -> Vec<(String, Icon)> {
    let (l, today) = (r.language, r.now.div_euclid(DAY) * DAY);
    let sunset = today + r.sun.1;
    let missing = |what, by: i64| !all.iter().any(|m| (m.what == what || matches!((what, m.what), (What::Stars, What::FullMoon) | (What::Sunset, What::Towers | What::SandSunset))) && m.from < by);
    let mut hidden = Vec::new();
    if sunset > r.now {
        // (Or it is hidden just before, while it has its colours.)
        let glow = (sunset - GLOW).max(r.now);
        let at = if r.at(glow).is_some_and(open) { sunset } else { glow };
        for (what, name, at) in [(What::Sunset, l.sunset_at(&r.time(sunset)), at), (What::Stars, l.say("Stars", "Stelle").into(), today + DAY)] {
            if missing(what, sunset + DAY / 2)
                && let Some(sky) = r.at(at)
            {
                hidden.push((name, sky.icon(what == What::Stars)));
            }
        }
    }
    hidden
}

fn one(c: &mut Canvas, y: f32, r: &Report, m: &Moment) {
    c.card(LEFT, y, WIDE, EACH, ROUND, glass(0.13));
    c.icon(m.icon(), LEFT + 16.0, y + (EACH - 78.0) / 2.0, 78.0);
    let (x, room) = (LEFT + 110.0, WIDE - 126.0);
    c.text_in(&[m.title(r)], room, x, y + 11.0, 34.0, 28.0, Weight::Bold);
    let when = m.when(r);
    let size = c.fitting(&when, room, 24.0, Weight::Bold).unwrap_or(SMALLEST);
    c.text_ink(&when, x, y + 45.0, 31.0, size, Weight::Bold, Align::Left, WHEN);
    let why = m.why(r);
    c.text_in(&[&why[0], &why[1]], room, x, y + 76.0, 29.0, 23.0, Weight::Medium);
}

#[cfg(test)]
mod tests {
    use super::super::tests::shown;
    use super::*;
    use crate::app::report::tests::{stormy, with};
    use Kind::*;

    #[test]
    fn every_moment_has_its_card_and_what_is_hidden_is_told() {
        let page = Ui { page: Page::Moments, ..Ui::default() };
        let blocks = |r: &Report| moments_page(r).blocks.iter().map(|b| b.height).collect::<Vec<_>>();
        // 18:03: the sunset is under clouds that go before the stars come.
        let grey = with(&[(0, Overcast), (120, Clear), (900, Overcast)]);
        let hidden = |r: &Report| hidden(r, &r.moments()).into_iter().map(|h| h.0).collect::<Vec<_>>();
        assert_eq!(hidden(&grey), ["Sunset at 19:30"]);
        assert_eq!(hidden(&with(&[(0, Overcast)])), ["Sunset at 19:30", "Stars"]);
        assert!(hidden(&with(&[(0, Clear)])).is_empty());
        assert!(blocks(&grey).contains(&(TITLE + 58.0)) && blocks(&grey).contains(&EACH));
        // After the sunset nothing of today is missed.
        assert!(hidden(&Report { now: grey.now + 100, ..grey.clone() }).is_empty());
        assert_ne!(shown(&grey, page).0, shown(&with(&[(0, Clear)]), page).0);
        assert_eq!(blocks(&with(&[])), [74.0]);
        shown(&Report { language: Language::Italian, clock24: false, ..stormy() }, page);
    }
}
