//! The settings: what the weather goes by, the alerts, and a new forecast. Each setting is a row; what the
//! chosen one does is told at the bottom.

use super::*;
use crate::config::Config;
use crate::settings::Setting;

/// A card of the first of these pages, and a row of the others.
const TALL: f32 = 108.0;
const EACH: f32 = 60.0;
/// What is told at the bottom: so many lines, how high they are, and the room they have.
const FOOT_LINES: usize = 2;
const FOOT_LINE: f32 = 30.0;
pub(super) const FOOT: f32 = FOOT_LINE * FOOT_LINES as f32 + 26.0;
const SMALL: f32 = 22.0;
const ACCENT: Ink = (RAIN, 1.0);
/// What does nothing now, because the alerts or the seasons are off.
const IDLE: f32 = 0.45;

/// The groups of the settings, under a heading each, in the order of [`Setting::WEATHER`] and
/// [`Setting::ALERTS`].
fn groups(page: Page, l: Language) -> Vec<(&'static str, usize)> {
    match page {
        Page::WeatherSettings => vec![
            (l.say("Seasons", "Stagioni"), 4),
            (l.say("How much sun", "Quanto sole"), 3),
            (l.say("Now and then", "Ogni tanto"), 2),
            (l.say("Changes", "Cambiamenti"), 5),
        ],
        _ => vec![
            ("", 2),
            (l.say("Rough weather", "Maltempo"), 8),
            (l.say("Nice weather", "Bel tempo"), 4),
            (l.say("Day by day", "Giorno per giorno"), 5),
            (l.say("More", "Altro"), 2),
        ],
    }
}

const fn name(s: Setting, l: Language) -> &'static str {
    match s {
        Setting::Seasons => l.say("Season cycle", "Ciclo delle stagioni"),
        Setting::SeasonDays => l.say("Season length", "Durata"),
        Setting::FirstSeason => l.say("First season", "Prima stagione"),
        Setting::SunTimes => l.say("Sunrise and sunset", "Alba e tramonto"),
        Setting::FairShare => l.say("Sunny spells", "Periodi di sole"),
        Setting::LightShare => l.say("Sun and clouds", "Sole e nuvole"),
        Setting::SunnyBreaks => l.say("Sunny breaks", "Schiarite"),
        Setting::LongSpells => l.say("Long spells", "Periodi lunghi"),
        Setting::Hurricanes => l.say("Hurricanes", "Uragani"),
        Setting::Variance => l.say("How often", "Frequenza"),
        Setting::Mixes => l.say("Mixed weathers", "Tempo misto"),
        Setting::Fades => l.say("Speed", "Velocità"),
        Setting::Seasonal => l.say("More versions", "Più versioni"),
        Setting::Sleep => l.say("While you sleep", "Mentre dormi"),
        Setting::Alerts => l.say("Alerts", "Avvisi"),
        Setting::Look => l.say("Shown as", "Aspetto"),
        Setting::TellHurricanes => l.say("Hurricanes", "Uragani"),
        Setting::TellStorms => l.say("Thunderstorms", "Temporali"),
        Setting::TellHeavyRain => l.say("Heavy rain", "Pioggia forte"),
        Setting::TellRain => l.say("Rain", "Pioggia"),
        Setting::TellLightRain => l.say("Light rain", "Pioggia leggera"),
        Setting::TellHeat => l.say("Extreme heat", "Caldo intenso"),
        Setting::HeatFrom => l.say("Heat starts at", "Caldo a partire da"),
        Setting::TellFog => l.say("Fog", "Nebbia"),
        Setting::TellMorning => l.say("Morning summary", "Riepilogo del mattino"),
        Setting::TellMoments => l.say("Best moments", "Momenti migliori"),
        Setting::TellFullMoon => l.say("Full moon", "Luna piena"),
        Setting::TellClearing => l.say("Clearing skies", "Schiarite"),
        Setting::TellRainEnding => l.say("Rain ending", "Fine della pioggia"),
        Setting::TellTemperature => l.say("Temperature swings", "Sbalzi termici"),
        Setting::TellLongSpells => l.say("Long spells", "Periodi lunghi"),
        Setting::TellTomorrow => l.say("Tomorrow's weather", "Il tempo di domani"),
        Setting::TellStormAhead => l.say("Storms likely", "Temporali probabili"),
        Setting::TellChanged => l.say("Forecast updated", "Previsione aggiornata"),
        Setting::TellSeason => l.say("New season", "Nuova stagione"),
    }
}

/// What it does, or what the value it has means.
fn hint(s: Setting, c: &Config, l: Language) -> String {
    let rest = 100 - c.fair_share.min(100) - c.light_share.min(100 - c.fair_share.min(100));
    let shares = |english: &str, italian: &str| match l {
        Language::English => format!("{english} The rest, {rest}%, is changeable or stormy."),
        Language::Italian => format!("{italian} Il resto, {rest}%, è variabile o burrascoso."),
    };
    let one = |english: &'static str, italian: &'static str| l.say(english, italian).to_string();
    match (s, s.value(c).as_str()) {
        (Setting::Seasons, "0") => one("The weather is the same all year.", "Il tempo è lo stesso tutto l'anno."),
        (Setting::Seasons, _) => one("Winter, spring, summer and autumn follow each other, each with its own weather.", "Inverno, primavera, estate e autunno si alternano, ognuno con il suo tempo."),
        (Setting::SeasonDays, _) => one("In days of the game. You stay as far into the season as you are.", "In giorni di gioco. Resti allo stesso punto della stagione."),
        (Setting::FirstSeason, _) => one("If you change it, the year begins anew from today.", "Se la cambi, l'anno ricomincia da oggi."),
        (Setting::SunTimes, "0") => one("The sun keeps the game's own times.", "Il sole segue gli orari del gioco."),
        (Setting::SunTimes, _) => one("Long days in summer, short ones in winter.", "Giornate lunghe in estate, corte in inverno."),
        (Setting::FairShare, _) => shares("Settled sunny weather.", "Sole stabile."),
        (Setting::LightShare, _) => shares("Sun and clouds by turns.", "Sole e nuvole alternati."),
        (Setting::SunnyBreaks, _) => one("Sun between the showers when the weather is changeable.", "Sole tra un rovescio e l'altro quando il tempo è variabile."),
        (Setting::LongSpells, "off") => one("No rain, grey skies or sun that stay for a day.", "Niente pioggia, grigio o sole che durano un giorno."),
        (Setting::LongSpells, "rare") => one("About every 10 days, rain, grey skies or sun stay for a day or so.", "Ogni 10 giorni circa, pioggia, grigio o sole durano circa un giorno."),
        (Setting::LongSpells, _) => one("About every 4 days, rain, grey skies or sun stay for a day or so.", "Ogni 4 giorni circa, pioggia, grigio o sole durano circa un giorno."),
        (Setting::Hurricanes, _) => one("Now and then a hurricane when the weather is stormy.", "Ogni tanto un uragano quando il tempo è burrascoso."),
        (Setting::Variance, "low") => one("A weather lasts 12 to 32 minutes of play. Few storms.", "Un tempo dura da 12 a 32 minuti di gioco. Pochi temporali."),
        (Setting::Variance, "medium") => one("A weather lasts 10 to 28 minutes of play. Some storms.", "Un tempo dura da 10 a 28 minuti di gioco. Qualche temporale."),
        (Setting::Variance, "high") => one("A weather lasts 8 to 24 minutes of play. Storms come often.", "Un tempo dura da 8 a 24 minuti di gioco. Temporali frequenti."),
        (Setting::Variance, _) => one("A weather lasts 6 to 16 minutes of play. Storms half the time.", "Un tempo dura da 6 a 16 minuti di gioco. Temporali metà delle volte."),
        (Setting::Mixes, "0") => one("Always one weather at a time.", "Sempre un solo tempo alla volta."),
        (Setting::Mixes, _) => one("How many weathers are two at once, such as clouds with some mist.", "Quante volte il tempo è doppio, come nuvole con un po' di foschia."),
        (Setting::Fades, "even") => one("One weather turns into the next in about a minute.", "Si passa da un tempo all'altro in circa un minuto."),
        (Setting::Fades, _) => one("One weather turns into the next in 4 to 10 minutes, now and then in 20.", "Si passa da un tempo all'altro in 4-10 minuti, ogni tanto in 20."),
        (Setting::Seasonal, "0") => one("Only the general version of each weather comes.", "Arriva solo la versione generale di ogni tempo."),
        (Setting::Seasonal, _) if c.seasons => one("The season's own versions come too, and cooler, thinner and thicker ones.", "Arrivano anche le versioni della stagione, e altre più fresche, leggere o fitte."),
        (Setting::Seasonal, _) => one("Weathers of all seasons come, also cooler, thinner and thicker ones.", "Arriva il meteo di ogni stagione, anche più fresco, leggero o fitto."),
        (Setting::Sleep, "0") => one("The weather waits for you until you wake up.", "Il tempo si ferma e ti aspetta fino al risveglio."),
        (Setting::Sleep, _) => one("The weather goes on: you wake up in what was forecast.", "Il tempo va avanti: al risveglio trovi quello previsto."),
        (Setting::Alerts, "0") => one("The phone tells you nothing.", "Il telefono non ti avvisa di nulla."),
        (Setting::Alerts, _) => one("The phone tells you about the weather to come.", "Il telefono ti avvisa del tempo in arrivo."),
        (Setting::Look, "card") => one("A card at the right, like the game's tips.", "Un riquadro a destra, come i consigli del gioco."),
        (Setting::Look, _) => one("A message of the phone, at the bottom right.", "Un messaggio del telefono, in basso a destra."),
        (Setting::TellHurricanes, _) => one("Tropical storms and sandstorms too. Hours before, and again just before.", "Anche tempeste tropicali e di sabbia. Ore prima, e di nuovo poco prima."),
        (Setting::TellStorms | Setting::TellHeavyRain | Setting::TellRain | Setting::TellLightRain, _) => one("About an hour of the game's before.", "Circa un'ora di gioco prima."),
        (Setting::TellHeat, _) => one("On days that get very hot.", "Nei giorni in cui fa molto caldo."),
        (Setting::HeatFrom, _) => one("How hot a day has to get for that alert.", "Quanto deve fare caldo per quell'avviso."),
        (Setting::TellFog, _) => one("Shortly before it comes.", "Poco prima che arrivi."),
        (Setting::TellMorning, _) => one("The day in a line, when you wake up or in the morning.", "La giornata in una riga, al risveglio o al mattino."),
        (Setting::TellMoments, _) => one("A clear sunset, a perfect day and more. The two best of a day at most.", "Un bel tramonto, una giornata perfetta e altro. Al massimo i due migliori del giorno."),
        (Setting::TellFullMoon, _) => one("On a clear night with a full moon.", "Nelle notti serene con la luna piena."),
        (Setting::TellClearing, _) => one("The sun or the stars, after half a day without.", "Il sole o le stelle, dopo mezza giornata senza."),
        (Setting::TellRainEnding, _) => one("The rain stops for two hours or more.", "La pioggia si ferma per due ore o più."),
        (Setting::TellTemperature, _) => one("It gets much warmer or colder at once.", "All'improvviso fa molto più caldo o più freddo."),
        (Setting::TellTomorrow, _) => one("Tomorrow in a line, in the evening.", "La giornata di domani in una riga, la sera."),
        (Setting::TellStormAhead, _) => one("A storm or a hurricane has become likely on a day that isn't sure yet.", "Un temporale o un uragano è diventato probabile in un giorno ancora incerto."),
        (Setting::TellChanged, _) => one("A fine day of the next four is rainy now, or the other way round.", "Uno dei prossimi quattro giorni era bello e ora è piovoso, o viceversa."),
        (Setting::TellSeason, _) => one("In the morning of its first day. Also the last one's summary, and a winter's first cold front.", "La mattina del suo primo giorno. Anche il riepilogo della scorsa, e il primo fronte freddo."),
        (Setting::TellLongSpells, _) => one("Rain, grey skies or sun that stay for a day or so.", "Pioggia, grigio o sole che durano circa un giorno."),
    }
}

/// The value in words, for what isn't a switch.
fn value(s: Setting, c: &Config, l: Language, metric: bool) -> String {
    let v = s.value(c);
    let word = match v.as_str() {
        "off" => l.say("None", "Nessuno"),
        "few" => l.say("Few", "Poche"),
        "normal" => l.say("Normal", "Normali"),
        "many" => l.say("Many", "Molte"),
        "rare" => l.say("Rare", "Rari"),
        "sometimes" => l.say("Sometimes", "A volte"),
        "low" => l.say("Low", "Bassa"),
        "medium" => l.say("Medium", "Media"),
        "high" => l.say("High", "Alta"),
        "extreme" => l.say("Extreme", "Estrema"),
        "varied" => l.say("Gradual", "Graduale"),
        "even" => l.say("Quick", "Rapida"),
        "phone" => l.say("Message", "Messaggio"),
        "card" => l.say("Card", "Riquadro"),
        "chapter" => l.say("Chapter's", "Del capitolo"),
        "winter" => l.say("Winter", "Inverno"),
        "spring" => l.say("Spring", "Primavera"),
        "summer" => l.say("Summer", "Estate"),
        "autumn" => l.say("Autumn", "Autunno"),
        "random" => l.say("Random", "A caso"),
        days if s == Setting::SeasonDays => return format!("{days} {}", l.say("days", "giorni")),
        _ if s == Setting::HeatFrom => {
            let c = c.alerts.heat_from;
            return if metric { format!("{c} °C") } else { format!("{:.0} °F", c as f32 * 1.8 + 32.0) };
        }
        _ => return format!("{v}%"),
    };
    match (s, v.as_str()) {
        (Setting::SunnyBreaks, "off") => l.say("None", "Nessuna"),
        _ => word,
    }
    .into()
}

/// The first page: what there is to set, and a new forecast.
pub(super) fn settings_page(r: &Report, ui: Ui) -> Layout<'_> {
    let l = r.language;
    let mut page = Layout::new(Some(Sign::Gear), l.say("Settings", "Impostazioni"));
    page.shade = 0.42;
    let kinds: Vec<bool> = Setting::ALERTS.into_iter().filter(|s| *s != Setting::Alerts).filter_map(|s| s.switch(&ui.settings)).collect();
    let on = kinds.iter().filter(|on| **on).count();
    let alerts = match (ui.settings.alerts.on, l) {
        (false, _) => l.say("Off", "Disattivati").to_string(),
        (_, Language::English) => format!("{on} of {} kinds are on", kinds.len()),
        (_, Language::Italian) => format!("{on} tipi attivi su {}", kinds.len()),
    };
    let what = l.say("Sun, storms and changes", "Sole, temporali e cambiamenti").to_string();
    for (sign, title, line) in [(Sign::Weather, l.say("Weather", "Meteo"), what), (Sign::Bell, l.say("Alerts", "Avvisi"), alerts)] {
        page.add(16.0, TALL, None, move |c, y| {
            card(c, y, TALL, sign, title, &[&line]);
            let (x, y) = (RIGHT - 26.0, y + TALL / 2.0);
            c.line(&[(x - 8.0, y - 10.0), (x + 2.0, y), (x - 8.0, y + 10.0)], glass(0.7), 3.0);
        });
    }
    let title = if ui.asks { l.say("New forecast?", "Nuova previsione?") } else { l.say("New forecast", "Nuova previsione") };
    let lines: &[&str] = match (ui.asks, ui.redrawn, l) {
        (true, _, Language::English) => &["Press again: all of it changes,", "today and tomorrow too."],
        (true, _, Language::Italian) => &["Premi ancora: cambia tutta,", "anche oggi e domani."],
        (_, true, Language::English) => &["Done. You find it in the first tab."],
        (_, true, Language::Italian) => &["Fatto. La trovi nella prima scheda."],
        (_, false, Language::English) => &["Draws the coming weather anew,", "with your settings."],
        (_, false, Language::Italian) => &["Rifà tutto il tempo in arrivo,", "con le tue impostazioni."],
    };
    let tall = TALL + 26.0;
    page.add(16.0, tall, None, move |c, y| card(c, y, tall, Sign::Calendar, title, lines));
    page.add(20.0, 3.0 * 29.0, None, move |c, y| {
        let words = l.say(
            "Today and tomorrow keep their forecast. The days after, or a new forecast, go by your settings.",
            "Oggi e domani restano come previsti. I giorni dopo, o una nuova previsione, seguono le tue impostazioni.",
        );
        note(c, y, words, 0.85);
    });
    page.add(18.0, 2.0 * 29.0, None, move |c, y| {
        let words = l.say("More settings are in the mod's file, WeatherEvolved.ini.", "Altre impostazioni sono nel file della mod, WeatherEvolved.ini.");
        note(c, y, words, 0.6);
    });
    page.choose(ui.row);
    page
}

/// Small text under the cards.
fn note(c: &mut Canvas, y: f32, words: &str, bright: f32) {
    for (i, line) in c.wrapped(words, WIDE - 12.0, SMALL, Weight::Medium).iter().enumerate() {
        c.text_ink(line, LEFT + 6.0, y + 29.0 * i as f32, 29.0, SMALL, Weight::Medium, Align::Left, glass(bright));
    }
}

fn card(c: &mut Canvas, y: f32, tall: f32, sign: Sign, title: &str, lines: &[&str]) {
    c.card(LEFT, y, WIDE, tall, ROUND, HEAD);
    let (w, h) = sign.size();
    c.card(LEFT + 18.0, y + (tall - 62.0) / 2.0, 62.0, 62.0, 31.0, glass(0.16));
    c.sign(sign, LEFT + 49.0 - w / 2.0, y + (tall - h) / 2.0);
    let left = LEFT + 98.0;
    let top = y + (tall - 38.0 - 28.0 * lines.len() as f32) / 2.0 - 1.0;
    c.text(title, left, top, 38.0, 28.0, Weight::Bold, Align::Left);
    for (i, line) in lines.iter().enumerate() {
        c.text_in(&[line], RIGHT - 16.0 - left, left, top + 38.0 + 28.0 * i as f32, 28.0, 22.5, Weight::Medium);
    }
}

/// The settings of the weather or of the alerts.
pub(super) fn list_page(r: &Report, ui: Ui) -> Layout<'_> {
    let l = r.language;
    let (settings, c) = (ui.page.settings(), ui.settings);
    let title = if ui.page == Page::WeatherSettings { l.say("Weather", "Meteo") } else { l.say("Alerts", "Avvisi") };
    let mut page = Layout::new(Some(Sign::Gear), title);
    page.shade = 0.42;
    let mut first = 0;
    for (title, many) in groups(ui.page, l) {
        let at = first;
        let of = &settings[at..at + many];
        first += many;
        let head = if title.is_empty() { 0.0 } else { TITLE };
        let tall = head + EACH * many as f32;
        page.add(16.0, tall, None, move |canvas, y| {
            panel(canvas, y, tall, (head > 0.0).then_some((title, HEAD)));
            for (i, &s) in of.iter().enumerate() {
                let y = y + head + EACH * i as f32;
                if i > 0 || head > 0.0 {
                    line_over(canvas, y);
                }
                one(canvas, y, s, &c, at + i == ui.row, r);
            }
        });
        if (at..first).contains(&ui.row) {
            page.chosen = Some((page.end - tall + head + EACH * (ui.row - at) as f32, EACH));
        }
    }
    page.foot = Some(match settings.get(ui.row) {
        _ if ui.unsaved => l.say("WeatherEvolved.ini can't be written: this lasts until you close the game.", "Impossibile scrivere WeatherEvolved.ini: vale finché non chiudi il gioco.").into(),
        Some(s) => hint(*s, &c, l),
        None => String::new(),
    });
    page
}

/// Whether it does nothing, with the settings as they are.
fn is_idle(s: Setting, c: &Config) -> bool {
    let of_alerts = Setting::ALERTS.contains(&s) && s != Setting::Alerts;
    let of_seasons = matches!(s, Setting::SeasonDays | Setting::FirstSeason | Setting::SunTimes | Setting::TellSeason);
    of_alerts && !c.alerts.on || s == Setting::HeatFrom && !c.alerts.heat || of_seasons && !c.seasons
}

fn one(c: &mut Canvas, y: f32, s: Setting, cfg: &Config, chosen: bool, r: &Report) {
    let l = r.language;
    let bright = if is_idle(s, cfg) { IDLE } else { 1.0 };
    c.text_ink(name(s, l), LEFT + 20.0, y, EACH, 26.0, Weight::Medium, Align::Left, glass(bright));
    let middle = y + EACH / 2.0;
    if let Some(on) = s.switch(cfg) {
        let (wide, high) = (60.0, 33.0);
        let (x, top) = (RIGHT - 20.0 - wide, middle - high / 2.0);
        c.card(x, top, wide, high, high / 2.0, if on { (ACCENT.0, bright) } else { glass(0.24 * bright) });
        let at = if on { x + wide - high / 2.0 } else { x + high / 2.0 };
        c.dot(at, middle, high / 2.0 - 4.0, glass(if on { bright.max(0.6) } else { 0.85 * bright }), None);
        return;
    }
    // Between arrows while it is chosen: there is more to the left or the right.
    let words = value(s, cfg, l, r.metric);
    let right = RIGHT - 34.0;
    c.text_ink(&words, right, y, EACH, 25.0, Weight::Bold, Align::Right, glass(bright));
    if chosen {
        let left = right - c.font.width(&words, 25.0, Weight::Bold);
        for (x, tip, by) in [(left - 10.0, left - 18.0, -1), (right + 10.0, right + 18.0, 1)] {
            let more = s.next(cfg, by, false).is_some();
            c.line(&[(x, middle - 8.0), (tip, middle), (x, middle + 8.0)], if more { ACCENT } else { glass(0.22) }, 3.0);
        }
    }
}

/// What is told of the chosen setting, over the bar.
pub(super) fn foot(c: &mut Canvas, words: &str) {
    let top = FLOOR - FOOT;
    c.rect(0.0, top, WIDTH as f32, FOOT, ([0x0E, 0x25, 0x40], 1.0));
    c.rect(0.0, top, WIDTH as f32, 2.0, glass(0.12));
    let lines = c.wrapped(words, WIDE, SMALL, Weight::Medium);
    let first = top + (FOOT - FOOT_LINE * lines.len() as f32) / 2.0;
    for (i, line) in lines.iter().enumerate() {
        c.text(line, LEFT, first + FOOT_LINE * i as f32, FOOT_LINE, SMALL, Weight::Medium, Align::Left);
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::shown;
    use super::*;
    use crate::app::report::tests::stormy;

    const BOTH: [Language; 2] = [Language::English, Language::Italian];
    const LISTS: [Page; 2] = [Page::WeatherSettings, Page::AlertSettings];

    #[test]
    fn every_name_value_and_hint_has_room() {
        let art = Art::new().unwrap();
        let c = Canvas::new(&art.font, WIDTH, HEIGHT).unwrap();
        for l in BOTH {
            for s in Setting::all() {
                let mut cfg = Config::default();
                let left = LEFT + 20.0 + c.font.width(name(s, l), 26.0, Weight::Medium);
                for v in s.choices(&cfg) {
                    assert_eq!(crate::config::set(&mut cfg, s.key(), &v), Some(true));
                    let words = value(s, &cfg, l, false);
                    let room = RIGHT - 60.0 - 16.0 - left;
                    assert!(s.switch(&cfg).is_some() || c.font.width(&words, 25.0, Weight::Bold) < room, "{s:?} {words}");
                    let hint = hint(s, &cfg, l);
                    assert!(art.font.has(&hint) && art.font.has(&words) && art.font.has(name(s, l)));
                    assert!(c.wrapped(&hint, WIDE, SMALL, Weight::Medium).len() <= FOOT_LINES, "{hint}");
                }
                assert!(left < RIGHT - 90.0, "{s:?}");
            }
        }
    }

    #[test]
    fn the_groups_have_all_of_them() {
        for page in LISTS {
            for l in BOTH {
                assert_eq!(groups(page, l).iter().map(|g| g.1).sum::<usize>(), page.settings().len());
            }
        }
    }

    #[test]
    fn the_chosen_row_is_always_in_sight() {
        let r = stormy();
        for page in LISTS {
            let mut ui = Ui { page, ..Ui::default() };
            let last = page.settings().len() - 1;
            for row in (0..=last).chain((0..last).rev()) {
                ui = shown(&r, Ui { row, ..ui }).1;
                let layout = list_page(&r, ui);
                let (top, high) = layout.chosen.unwrap();
                let y = top - ui.scroll;
                assert!(y >= HEADER && y + high <= FLOOR - FOOT, "{page:?} {row}: {y}");
            }
            assert_eq!(ui.scroll, 0.0, "{page:?}");
        }
    }

    #[test]
    fn a_change_shows() {
        let r = stormy();
        for page in LISTS {
            for row in 0..page.settings().len() {
                let ui = Ui { page, row, ..Ui::default() };
                let mut other = ui;
                assert!(page.settings()[row].change(&mut other.settings, 1, true));
                assert_ne!(shown(&r, ui).0, shown(&r, other).0, "{page:?} {row}");
            }
        }
        let hub = Ui { page: Page::Settings, row: 2, ..Ui::default() };
        let (asks, done) = (Ui { asks: true, ..hub }, Ui { redrawn: true, ..hub });
        assert!(shown(&r, hub).0 != shown(&r, asks).0 && shown(&r, asks).0 != shown(&r, done).0 && shown(&r, hub).0 != shown(&r, done).0);
        assert_eq!(shown(&r, hub).1.most, 0.0);
    }
}
