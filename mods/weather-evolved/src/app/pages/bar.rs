//! The bar at the bottom with the tabs: the one the player is on has its name.

use super::*;

/// How high it is.
pub(super) const TALL: f32 = 88.0;
/// A tab without its name, and the ground of the one with it.
const EACH: f32 = 42.0;
const HIGH: f32 = 56.0;
const GROUND: Ink = ([0x0A, 0x1C, 0x33], 1.0);
/// The game's own red dot.
const DOT: Ink = ([0xE6, 0x1F, 0x29], 1.0);
const NAME: f32 = 22.0;
/// The sign beside the name, and what is free around both.
const BESIDE: f32 = 12.0 + 34.0 + 8.0 + 16.0;

const fn sign(tab: Tab) -> Sign {
    match tab {
        Tab::Weather => Sign::Weather,
        Tab::Temperature => Sign::Thermometer,
        Tab::Sky => Sign::Sunrise,
        Tab::Moments => Sign::Star,
        Tab::Alerts => Sign::Bell,
        Tab::Settings => Sign::Gear,
    }
}

const fn name(tab: Tab, l: Language) -> &'static str {
    match tab {
        Tab::Weather => l.say("Weather", "Meteo"),
        Tab::Temperature => l.say("Temperature", "Temperatura"),
        Tab::Sky => l.say("Sun and moon", "Sole e luna"),
        Tab::Moments => l.say("Best moments", "Momenti"),
        Tab::Alerts => l.say("Alerts", "Avvisi"),
        Tab::Settings => l.say("Settings", "Impostazioni"),
    }
}

pub(super) fn paint(c: &mut Canvas, r: &Report, on: Tab) {
    let (top, wide) = (FLOOR, WIDTH as f32);
    c.rect(0.0, top, wide, TALL, GROUND);
    c.rect(0.0, top, wide, 2.0, glass(0.12));
    let middle = top + TALL / 2.0;
    let name = name(on, r.language);
    let long = c.font.width(name, NAME, Weight::Bold) + BESIDE;
    // What is left goes between the tabs, and beside the first and the last.
    let n = Tab::ALL.len() as f32;
    let gap = (wide - (n - 1.0) * EACH - long) / (n + 1.0);
    let mut x = gap;
    for tab in Tab::ALL {
        let here = tab == on;
        let (left, y) = (x + if here { 12.0 } else { 4.0 }, middle - 17.0);
        if here {
            c.card(x, middle - HIGH / 2.0, long, HIGH, HIGH / 2.0, glass(0.2));
            c.text(name, left + 42.0, middle - HIGH / 2.0, HIGH, NAME, Weight::Bold, Align::Left);
        }
        c.line_sign(sign(tab), left, y, glass(if here { 1.0 } else { 0.72 }));
        if tab == Tab::Alerts && !here && r.alerts.as_ref().is_some_and(|past| past.unseen) {
            c.dot(left + 30.0, y + 4.0, 6.5, DOT, Some((WHITE, 2.0)));
        }
        x += gap + if here { long } else { EACH };
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::shown;
    use super::*;
    use crate::app::alerts::Past;
    use crate::app::report::tests::stormy;

    #[test]
    fn every_name_fits_beside_the_other_tabs() {
        let art = Art::new().unwrap();
        for l in [Language::English, Language::Italian] {
            for tab in Tab::ALL {
                assert!(art.font.has(name(tab, l)));
                // (With something free beside each of them.)
                let (width, room) = (art.font.width(name(tab, l), NAME, Weight::Bold), WIDTH as f32 - 7.0 * 6.0 - 5.0 * EACH - BESIDE);
                assert!(width <= room, "{}: {width} of {room}", name(tab, l));
            }
        }
    }

    #[test]
    fn the_dot_is_there_until_the_alerts_are_seen() {
        let red = |unseen, page| {
            let r = Report { alerts: Some(Past { unseen, ..Past::default() }), ..stormy() };
            let (picture, _) = shown(&r, Ui { page, ..Ui::default() });
            let bar = (FLOOR as usize * WIDTH as usize) * 4..;
            picture[bar].as_chunks::<4>().0.iter().filter(|p| p[0] > 200 && p[1] < 60).count()
        };
        assert!(red(true, Page::Now) > 60 && red(true, Page::Sky) > 60);
        assert_eq!([red(false, Page::Now), red(true, Page::Alerts)], [0, 0]);
    }
}
