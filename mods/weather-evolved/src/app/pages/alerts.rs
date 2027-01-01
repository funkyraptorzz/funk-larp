//! The alerts of today and of the day before, the newest first, each with its picture and when it came.

use super::*;
use crate::app::alerts::{Told, Topic};

/// One of them, and what is between two.
const EACH: f32 = 88.0;

pub(super) fn alerts_page(r: &Report) -> Layout<'_> {
    let l = r.language;
    let mut page = Layout::new(Some(Sign::Bell), l.say("Alerts", "Avvisi"));
    page.shade = 0.42;
    let today = r.now.div_euclid(DAY);
    let told = r.alerts.as_ref().map_or(&[][..], |past| &past.told);
    for (day, title) in [(today, l.say("Today", "Oggi")), (today - 1, l.say("Yesterday", "Ieri"))] {
        let of_day: Vec<&Told> = told.iter().filter(|t| t.at.div_euclid(DAY) == day).collect();
        if of_day.is_empty() {
            continue;
        }
        let tall = TITLE + EACH * of_day.len() as f32;
        page.add(16.0, tall, None, move |c, y| {
            panel(c, y, tall, Some((title, HEAD)));
            for (i, told) in of_day.iter().enumerate() {
                one(c, y + TITLE + EACH * i as f32, r, told, day == today);
            }
        });
    }
    if page.blocks.is_empty() {
        let (title, words) = match r.alerts {
            Some(_) => (l.say("No alerts yet", "Ancora nessun avviso"), l.say("The next ones will be here.", "I prossimi saranno qui.")),
            None => (l.say("Alerts are off", "Avvisi disattivati"), l.say("They are turned on in the settings.", "Si attivano nelle impostazioni.")),
        };
        page.add(16.0, 150.0, None, move |c, y| {
            panel(c, y, 150.0, Some((title, HEAD)));
            let size = c.fitting(words, WIDE - 36.0, 25.0, Weight::Medium).unwrap_or(SMALLEST);
            c.text(words, WIDTH as f32 / 2.0, y + TITLE, 94.0, size, Weight::Medium, Align::Middle);
        });
    }
    page
}

fn one(c: &mut Canvas, y: f32, r: &Report, told: &Told, today: bool) {
    line_over(c, y);
    let alert = &told.alert;
    if alert.topic.is_danger() {
        c.card(LEFT + 12.0, y + 12.0, 66.0, 66.0, ROUND, RED);
    }
    if let Icon::Season(season) = alert.icon {
        c.card(LEFT + 12.0, y + 12.0, 66.0, 66.0, ROUND, (season_ink(season).0, 0.22));
    }
    c.icon(alert.icon, LEFT + 16.0, y + 16.0, 58.0);
    let at = r.time(told.at);
    let right = RIGHT - 20.0;
    time(c, &at, right, y + 13.0, 31.0, 23.0, Weight::Medium, Align::Right);
    let half = at.half.map_or(0.0, |h| c.font.width(h, 23.0 * HALF, Weight::Bold) + 23.0 * 0.08);
    let left = LEFT + 92.0;
    let room = right - c.font.width(&at.text, 23.0, Weight::Medium) - half - 12.0 - left;
    // "Today, 23° to 31°" isn't about today any more.
    let title = match alert.title.split_once(", ") {
        _ if alert.topic != Topic::Morning || today => &alert.title,
        Some((_, warmth)) => warmth,
        None => r.language.say("The day", "La giornata"),
    };
    c.text_in(&[title], room, left, y + 13.0, 31.0, 26.0, Weight::Bold);
    c.text_in(&[&alert.words], right - left, left, y + 45.0, 29.0, 23.0, Weight::Medium);
}

#[cfg(test)]
mod tests {
    use super::super::tests::shown;
    use super::*;
    use crate::app::alerts::{Alerts, Past};
    use crate::app::report::tests::{NOW, stormy};

    #[test]
    fn the_alerts_of_two_days_are_there_and_no_older_ones() {
        let page = Ui { page: Page::Alerts, ..Ui::default() };
        let with = |alerts: Option<Past>| Report { alerts, ..stormy() };
        let blocks = |r: &Report| alerts_page(r).blocks.iter().map(|b| b.height).collect::<Vec<_>>();
        let (off, none) = (with(None), with(Some(Past::default())));
        assert_eq!([blocks(&off), blocks(&none)], [[150.0], [150.0]]);
        assert_ne!(shown(&off, page).0, shown(&none, page).0);

        let alert = Alerts::samples(&stormy()).swap_remove(0);
        let told = |at| Told { at, alert: alert.clone() };
        let past = |told: Vec<Told>| Some(Past { told, unseen: true });
        let two = with(past(vec![told(NOW), told(NOW - 30), told(NOW - DAY), told(NOW - 3 * DAY)]));
        assert_eq!(blocks(&two), [TITLE + 2.0 * EACH, TITLE + EACH]);
        let many = with(past((0..12).map(|i| told(NOW - i)).collect()));
        assert!(shown(&many, page).1.most > 100.0);
    }
}
