//! Weather+, the mod's own app on the phone (PengVIn 0.3.2 or newer): the weather now, the hours and
//! the day to come, the rain, tomorrow, and a warning of a hurricane.
//!
//! PengVIn gives an app the phone's screen as a picture and the player's presses. Both the presses and
//! what the app tells ([`report`]) come on the game's script thread, which must not wait: drawing takes
//! some milliseconds, so it is done on a thread of the app's own ([`App::paint_until_ended`]). What
//! touches PengVIn is in [`host`].

pub mod alerts;
pub mod draw;
pub mod host;
pub mod moments;
pub mod notice;
pub mod outlook;
pub mod pages;
pub mod place;
pub mod recap;
pub mod report;
pub mod sound;
pub mod words;

use std::cmp::Ordering;
use std::sync::{Condvar, Mutex, MutexGuard};

use pages::Art;
use report::Report;
use sound::Sound;

use crate::config::Config;
use crate::settings::Setting;

/// What the app is called; on the phone, in an Italian game, see [`words::Language::app`].
pub const NAME: &str = "Weather+";
/// How often it looks whether there is something new to show (real ms).
const LOOK_MS: u64 = 1_000;
/// How far a press moves a page that has no cards to choose.
const STEP: f32 = 170.0;
/// How long after the last change of a setting they count and are written (real ms): a held arrow goes
/// through many values.
const CHANGED_MS: u64 = 400;

/// The presses, as the host numbers them; the last two are ours, for what its phone has no press for.
pub mod press {
    pub const UP: u32 = 1;
    pub const DOWN: u32 = 2;
    pub const LEFT: u32 = 4;
    pub const RIGHT: u32 = 8;
    pub const ACCEPT: u32 = 16;
    pub const BACK: u32 = 32;
    /// To the tab before, or the next.
    pub const BEFORE: u32 = 1 << 16;
    pub const AFTER: u32 = 1 << 17;
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Page {
    #[default]
    Now,
    Rain,
    Hours,
    /// Tomorrow, and the days after it.
    Days,
    /// The mod's season, and how the year goes.
    Season,
    /// How the season before it was: the season's page opens it.
    Recap,
    Temperature,
    /// The sun and the moon.
    Sky,
    Moments,
    Alerts,
    Settings,
    /// What the first two rows of that one open.
    WeatherSettings,
    AlertSettings,
}

impl Page {
    /// The rows of the settings' page: what the weather goes by, the alerts, and a new forecast.
    const ROWS: usize = 3;

    /// The settings that are changed on it: left and right are for them there.
    pub const fn settings(self) -> &'static [Setting] {
        match self {
            Page::WeatherSettings => &Setting::WEATHER,
            Page::AlertSettings => &Setting::ALERTS,
            _ => &[],
        }
    }

    /// How many rows it has to choose from (the first page has its cards).
    const fn rows(self) -> usize {
        match self {
            Page::Settings => Page::ROWS,
            _ => self.settings().len(),
        }
    }
}

/// The tabs at the bottom, in order: the shoulder buttons go from one to the next, and round. (Left and
/// right stay free for what is on the pages.)
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tab {
    Weather,
    Temperature,
    Sky,
    Moments,
    Alerts,
    Settings,
}

impl Tab {
    pub const ALL: [Tab; 6] = [Tab::Weather, Tab::Temperature, Tab::Sky, Tab::Moments, Tab::Alerts, Tab::Settings];

    /// The one that a page is in: what a card opens is in the first.
    pub const fn of(page: Page) -> Tab {
        match page {
            Page::Now | Page::Rain | Page::Hours | Page::Days | Page::Season | Page::Recap => Tab::Weather,
            Page::Temperature => Tab::Temperature,
            Page::Sky => Tab::Sky,
            Page::Moments => Tab::Moments,
            Page::Alerts => Tab::Alerts,
            Page::Settings | Page::WeatherSettings | Page::AlertSettings => Tab::Settings,
        }
    }

    const fn opens(self) -> Page {
        match self {
            Tab::Weather => Page::Now,
            Tab::Temperature => Page::Temperature,
            Tab::Sky => Page::Sky,
            Tab::Moments => Page::Moments,
            Tab::Alerts => Page::Alerts,
            Tab::Settings => Page::Settings,
        }
    }
}

/// A card of the first page that can be chosen, in the order they are in.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd)]
pub enum Card {
    Warning,
    #[default]
    Rain,
    Hours,
    Days,
    Season,
}

impl Card {
    const fn opens(self) -> Page {
        match self {
            Card::Warning | Card::Hours => Page::Hours,
            Card::Rain => Page::Rain,
            Card::Days => Page::Days,
            Card::Season => Page::Season,
        }
    }
}

/// Where the player is in the app.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Ui {
    pub page: Page,
    /// The chosen card of the first page.
    pub card: Card,
    /// The chosen row of a page with settings.
    pub row: usize,
    /// How far down the page is, and how far it goes (as last drawn).
    pub scroll: f32,
    pub most: f32,
    /// The settings as the player has them now.
    pub settings: Config,
    /// The settings' page asks for a second press before it draws a new forecast, or says that there is one.
    pub asks: bool,
    pub redrawn: bool,
    /// The settings file couldn't be written.
    pub unsaved: bool,
}

impl Ui {
    /// Up or down by `by`: to another card, or along the page.
    fn go(&mut self, by: i32, cards: &[Card]) {
        if self.page.rows() > 0 {
            self.row = self.row.saturating_add_signed(by as isize).min(self.page.rows() - 1);
            return;
        }
        if self.page != Page::Now {
            let to = (self.scroll + STEP * by as f32).clamp(0.0, self.most);
            // (Down doesn't go up on a page that has just become shorter: drawing it does that.)
            if (to > self.scroll) == (by > 0) {
                self.scroll = to;
            }
            return;
        }
        let at = cards.iter().position(|&c| c == self.card);
        let to = at.map_or(0, |at| at.saturating_add_signed(by as isize).min(cards.len().saturating_sub(1)));
        if let Some(&card) = cards.get(to) {
            self.card = card;
        }
    }

    /// To a page, at its top.
    fn open(&mut self, page: Page) {
        (self.page, self.row, self.scroll, self.redrawn) = (page, 0, 0.0, false);
    }

    /// The chosen setting's value before (`by` = -1) or after the one it has.
    fn change(&mut self, by: isize, round: bool) {
        if let Some(setting) = self.page.settings().get(self.row) {
            setting.change(&mut self.settings, by, round);
        }
    }

    /// To the tab `by` further on.
    fn turn(&mut self, by: isize) {
        let at = Tab::ALL.iter().position(|&t| t == Tab::of(self.page)).unwrap_or_default();
        let to = (at as isize + by).rem_euclid(Tab::ALL.len() as isize) as usize;
        self.open(Tab::ALL[to].opens());
    }

    /// One press. Whether the app used it: a Back it didn't use closes the app.
    fn press(&mut self, press: u32, cards: &[Card]) -> bool {
        // (Any other press is a no.)
        let asked = std::mem::take(&mut self.asks);
        match press {
            press::UP => self.go(-1, cards),
            press::DOWN => self.go(1, cards),
            press::LEFT if !self.page.settings().is_empty() => self.change(-1, false),
            press::RIGHT if !self.page.settings().is_empty() => self.change(1, false),
            press::ACCEPT if !self.page.settings().is_empty() => self.change(1, true),
            press::BEFORE => self.turn(-1),
            press::AFTER => self.turn(1),
            press::ACCEPT if self.page == Page::Now && cards.contains(&self.card) => {
                self.open(self.card.opens());
            }
            press::ACCEPT if self.page == Page::Settings => match self.row {
                0 => self.open(Page::WeatherSettings),
                1 => self.open(Page::AlertSettings),
                _ if self.redrawn => {}
                _ => (self.asks, self.redrawn) = (!asked, asked),
            },
            press::BACK => match self.page {
                Page::Now => return false,
                // (To its end, where the card is: drawing it knows where that is.)
                Page::Recap => {
                    self.open(Page::Season);
                    self.scroll = f32::MAX;
                }
                Page::WeatherSettings => self.open(Page::Settings),
                Page::AlertSettings => {
                    self.open(Page::Settings);
                    self.row = 1;
                }
                _ => self.page = Page::Now,
            },
            _ => {}
        }
        true
    }

    /// What the player should hear of a press that brought them here from `was`.
    fn sound(&self, was: &Ui, press: u32) -> Option<Sound> {
        if self.page != was.page || self.settings != was.settings || self.asks && !was.asks || self.redrawn && !was.redrawn {
            return Some(match press {
                press::LEFT | press::BEFORE => Sound::Previous,
                press::RIGHT | press::AFTER => Sound::Next,
                press::BACK => Sound::Back,
                _ => Sound::Open,
            });
            }
        match self.card.partial_cmp(&was.card)?.then(self.row.cmp(&was.row)).then(self.scroll.partial_cmp(&was.scroll)?) {
            Ordering::Less => Some(Sound::Previous),
            Ordering::Greater => Some(Sound::Next),
            Ordering::Equal => None,
        }
    }
}

#[derive(Default)]
struct State {
    open: bool,
    ended: bool,
    ui: Ui,
    report: Option<Report>,
    cards: Vec<Card>,
    /// It was told about the weather since it was opened, when that was, and what is to be drawn since.
    told: bool,
    looked: Option<u64>,
    news: bool,
    wishes: Wishes,
}

/// What the player has changed, until the mod goes by it.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Wishes {
    settings: bool,
    /// Since when nothing more was changed (real ms), once that was looked at.
    since: Option<u64>,
    redraw: bool,
}

/// The app, for the threads that share it.
#[derive(Default)]
pub struct App {
    state: Mutex<State>,
    wake: Condvar,
}

impl App {
    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// What `change` answers, and what is to be heard of it.
    fn change(&self, press: u32, change: impl FnOnce(&mut State) -> bool) -> (bool, Option<Sound>) {
        let mut state = self.state();
        let was = state.ui;
        let used = change(&mut state);
        if state.ui.settings != was.settings {
            (state.wishes.settings, state.wishes.since) = (true, None);
        }
        state.wishes.redraw |= state.ui.redrawn && !was.redrawn;
        if state.ui != was {
            state.news = true;
            self.wake.notify_all();
        }
        (used, state.ui.sound(&was, press))
    }

    /// The player opened it: at its first page.
    pub fn opened(&self) {
        let mut state = self.state();
        let ui = Ui { settings: state.ui.settings, unsaved: state.ui.unsaved, ..Ui::default() };
        *state = State { open: true, ended: state.ended, ui, wishes: state.wishes, ..State::default() };
    }

    /// The settings as the mod has read them.
    pub fn have(&self, settings: &Config) {
        self.state().ui.settings = *settings;
    }

    /// The settings that count from now on, and whether the player wants a new forecast with them; `None`
    /// while there is nothing new, or the player is still at it.
    pub fn wishes(&self, now_ms: u64) -> Option<(Config, bool)> {
        let mut state = self.state();
        let Wishes { settings, redraw, .. } = state.wishes;
        if !settings && !redraw {
            return None;
        }
        let since = *state.wishes.since.get_or_insert(now_ms);
        let done = redraw || !state.open || now_ms.saturating_sub(since) >= CHANGED_MS;
        done.then_some((state.ui.settings, redraw))
    }

    /// The mod goes by them now, and has written them down (`saved`) or not.
    pub fn granted(&self, saved: bool) {
        let mut state = self.state();
        state.wishes = Wishes::default();
        state.news |= state.ui.unsaved == saved;
        state.ui.unsaved = !saved;
        // (What it tells of the weather may have changed.)
        state.looked = None;
        self.wake.notify_all();
    }

    pub fn closed(&self) {
        self.state().open = false;
    }

    /// Whether the app used it (see [`Ui::press`]), and the sound it makes.
    pub fn press(&self, press: u32) -> (bool, Option<Sound>) {
        self.change(press, |s| {
            // (Without the mod's weather there are no tabs.)
            let nowhere = s.report.is_none() && matches!(press, press::BEFORE | press::AFTER);
            // (The one card of the season's page.)
            if press == press::ACCEPT && s.ui.page == Page::Season && s.report.as_ref().is_some_and(|r| r.recap.is_some()) {
                s.ui.open(Page::Recap);
            }
            nowhere || s.ui.press(press, &s.cards)
        })
    }

    /// The mouse wheel turned, up is positive. The sound it makes.
    pub fn wheel(&self, notches: i32) -> Option<Sound> {
        let press = if notches > 0 { press::UP } else { press::DOWN };
        let went = self.change(press, |s| {
            s.ui.go(-notches.signum(), &s.cards);
            true
        });
        went.1
    }

    pub fn is_open(&self) -> bool {
        self.state().open
    }

    /// Whether the player looks at this page now.
    pub fn is_on(&self, page: Page) -> bool {
        let state = self.state();
        state.open && state.ui.page == page
    }

    /// Whether it is time to tell it about the weather again: at once when it was opened, then each
    /// second while it is open.
    pub fn wants_report(&self, now_ms: u64) -> bool {
        let state = self.state();
        state.open && state.looked.is_none_or(|t| now_ms.wrapping_sub(t) >= LOOK_MS)
    }

    /// The weather now and to come; `None` while the mod has none to tell.
    pub fn tell(&self, mut report: Option<Report>, now_ms: u64) {
        let mut state = self.state();
        state.looked = Some(now_ms);
        if let (Some(new), Some(old)) = (&mut report, &state.report) {
            new.steady(old);
        }
        if state.told && state.report == report {
            return;
        }
        state.cards = report.as_ref().map_or(Vec::new(), pages::cards);
        // The warning comes first, and is what the player should see; a card that is gone can't stay.
        let new = !state.told;
        if new || !state.cards.contains(&state.ui.card) {
            state.ui.card = state.cards.first().copied().unwrap_or_default();
        }
        (state.report, state.told, state.news) = (report, true, true);
        self.wake.notify_all();
    }

    /// Draws the app each time there is something new, and gives the picture to `show` with how many ms
    /// it took, until [`App::end`]. For a thread of its own.
    pub fn paint_until_ended(&self, art: &mut Art, mut show: impl FnMut(&[u8], u128)) {
        loop {
            let (report, mut ui) = {
                let ready = |s: &mut State| !(s.ended || s.open && s.told && s.news);
                let mut state = self.wake.wait_while(self.state(), ready).unwrap_or_else(|e| e.into_inner());
                if state.ended {
                    return;
                }
                state.news = false;
                (state.report.clone(), state.ui)
            };
            let (asked, began) = (ui, std::time::Instant::now());
            let Some(picture) = pages::draw(art, report.as_ref(), &mut ui) else { continue };
            {
                let mut state = self.state();
                // Where the page really is. (A press may have moved on meanwhile: it is drawn next.)
                if state.ui == asked {
                    state.ui = ui;
                } else {
                    if state.ui.page == ui.page {
                        state.ui.most = ui.most;
                    }
                }
            }
            show(picture.bytes(), began.elapsed().as_millis());
        }
    }

    /// The game is closing: the drawing ends.
    pub fn end(&self) {
        self.state().ended = true;
        self.wake.notify_all();
    }
}

#[cfg(test)]
mod tests {
    use super::press::*;
    use super::recap::tests::{SUMMER, recap};
    use super::report::tests::{in_season, stormy};
    use super::*;
    use crate::season::Season;

    const ALL: [Card; 3] = [Card::Rain, Card::Hours, Card::Days];

    #[test]
    fn the_player_moves_between_cards_opens_one_and_goes_back() {
        let mut ui = Ui::default();
        assert!(ui.press(UP, &ALL) && ui.card == Card::Rain);
        assert!(ui.press(DOWN, &ALL) && ui.press(DOWN, &ALL) && ui.press(DOWN, &ALL) && ui.card == Card::Days);
        assert!(ui.press(ACCEPT, &ALL) && ui.page == Page::Days);
        ui.most = 200.0;
        assert!(ui.press(DOWN, &ALL) && ui.press(DOWN, &ALL) && ui.scroll == 200.0);
        assert!(ui.press(BACK, &ALL) && (ui.page, ui.card) == (Page::Now, Card::Days));
        // Back on the first page closes the app.
        assert!(!ui.press(BACK, &ALL));
    }

    #[test]
    fn the_card_of_the_season_opens_its_page() {
        let app = App::default();
        app.opened();
        app.tell(Some(in_season(stormy(), Season::Summer, 10)), 0);
        let now = || {
            let ui = app.state().ui;
            (ui.page, ui.card)
        };
        for _ in 0..5 {
            app.press(DOWN);
        }
        assert_eq!(now(), (Page::Now, Card::Season));
        assert_eq!((app.press(ACCEPT), now().0), ((true, Some(Sound::Open)), Page::Season));
        // It is in the first tab, and Back goes to the card that opened it.
        assert_eq!(Tab::of(Page::Season), Tab::Weather);
        assert_eq!([LEFT, RIGHT, ACCEPT].map(|p| app.press(p)), [(true, None); 3]);
        assert_eq!((app.press(BACK), now()), ((true, Some(Sound::Back)), (Page::Now, Card::Season)));
        app.press(ACCEPT);
        assert_eq!((app.press(AFTER), now().0), ((true, Some(Sound::Next)), Page::Temperature));
        // The seasons are turned off: the card is gone, and the first one is chosen.
        app.press(BACK);
        app.tell(Some(stormy()), 10);
        assert_eq!(now(), (Page::Now, Card::Rain));
    }

    #[test]
    fn the_page_of_the_season_opens_how_the_last_one_was() {
        let app = App::default();
        app.opened();
        app.tell(Some(recap(Season::Summer, 5, &SUMMER, 2)), 0);
        assert!([DOWN; 5].iter().all(|&p| app.press(p).0));
        let page = || app.state().ui.page;
        assert_eq!([ACCEPT, ACCEPT].map(|p| (app.press(p), page())), [Page::Season, Page::Recap].map(|page| ((true, Some(Sound::Open)), page)));
        assert_eq!((app.press(ACCEPT), Tab::of(Page::Recap)), ((true, None), Tab::Weather));
        // Back goes to its card, which is the last thing on the season's page, and then to the first page.
        assert_eq!((app.press(BACK), page()), ((true, Some(Sound::Back)), Page::Season));
        let report = app.state().report.clone();
        let mut ui = app.state().ui;
        pages::draw(&mut Art::new().unwrap(), report.as_ref(), &mut ui).unwrap();
        assert!(ui.scroll == ui.most && ui.most > 0.0);
        assert_eq!((app.press(BACK), page()), ((true, Some(Sound::Back)), Page::Now));
    }

    #[test]
    fn each_press_that_does_something_is_heard() {
        let mut ui = Ui { most: 200.0, ..Ui::default() };
        let mut heard = |press| {
            let was = ui;
            ui.press(press, &ALL);
            ui.most = 200.0;
            ui.sound(&was, press)
        };
        // The first card is chosen already, and nothing is above it.
        assert_eq!([UP, DOWN, DOWN, DOWN, UP].map(&mut heard), [None, Some(Sound::Next), Some(Sound::Next), None, Some(Sound::Previous)]);
        assert_eq!([ACCEPT, ACCEPT, UP, DOWN, DOWN, DOWN, UP].map(&mut heard), [
            Some(Sound::Open),
            None,
            None,
            Some(Sound::Next),
            Some(Sound::Next),
            None,
            Some(Sound::Previous)
        ]);
        // The page has just become shorter, and isn't drawn again yet: down doesn't sound like up.
        ui.scroll = 300.0;
        let was = ui;
        ui.press(DOWN, &ALL);
        assert_eq!(ui.sound(&was, DOWN), None);
        let mut heard = |press| {
            let was = ui;
            ui.press(press, &ALL);
            ui.sound(&was, press)
        };
        // Back to the cards; the Back that closes the app is heard when it has closed (`host`).
        assert_eq!([BACK, BACK].map(&mut heard), [Some(Sound::Back), None]);
    }

    #[test]
    fn the_shoulder_buttons_go_round_the_tabs() {
        let mut ui = Ui { most: 500.0, ..Ui::default() };
        let mut heard = |press| {
            let was = ui;
            assert!(ui.press(press, &ALL));
            (ui.page, ui.sound(&was, press))
        };
        let pages = [Page::Temperature, Page::Sky, Page::Moments, Page::Alerts, Page::Settings, Page::Now];
        assert_eq!([AFTER; 6].map(&mut heard), pages.map(|p| (p, Some(Sound::Next))));
        assert_eq!([BEFORE; 2].map(&mut heard), [Page::Settings, Page::Alerts].map(|p| (p, Some(Sound::Previous))));
        // Left and right do nothing on a page without settings.
        assert_eq!([LEFT, RIGHT].map(&mut heard), [(Page::Alerts, None); 2]);
        assert_eq!(heard(BACK), (Page::Now, Some(Sound::Back)));
        // From a page that a card has opened too, and at its top.
        assert_eq!(heard(ACCEPT), (Page::Rain, Some(Sound::Open)));
        heard(DOWN);
        assert_eq!(heard(AFTER), (Page::Temperature, Some(Sound::Next)));
        assert_eq!(ui.scroll, 0.0);
        // Also from a list of settings, which stay as they are.
        ui.open(Page::WeatherSettings);
        assert!(ui.press(BEFORE, &ALL) && (ui.page, ui.settings) == (Page::Alerts, Config::default()));
        for tab in Tab::ALL {
            assert_eq!(Tab::of(tab.opens()), tab);
        }
    }

    #[test]
    fn settings_are_chosen_and_changed_with_presses() {
        let mut ui = Ui::default();
        let heard = |ui: &mut Ui, press| {
            let was = *ui;
            assert!(ui.press(press, &ALL));
            ui.sound(&was, press)
        };
        assert_eq!(heard(&mut ui, BEFORE), Some(Sound::Previous));
        assert_eq!([UP, DOWN, ACCEPT].map(|p| heard(&mut ui, p)), [None, Some(Sound::Next), Some(Sound::Open)]);
        assert_eq!((ui.page, ui.row), (Page::AlertSettings, 0));
        // A switch: left is off and right is on, and nothing more is there; accept goes to and fro.
        assert_eq!([RIGHT, LEFT, LEFT].map(|p| heard(&mut ui, p)), [None, Some(Sound::Previous), None]);
        assert!(!ui.settings.alerts.on && heard(&mut ui, ACCEPT) == Some(Sound::Open) && ui.settings.alerts.on);
        assert_eq!([DOWN; 21].map(|p| heard(&mut ui, p)).iter().flatten().count(), 20);
        assert!(heard(&mut ui, ACCEPT).is_some() && !ui.settings.alerts.temperature);
        // Back is a page at a time, to the row that opened it.
        assert_eq!((heard(&mut ui, BACK), ui.page, ui.row), (Some(Sound::Back), Page::Settings, 1));
        assert_eq!([UP, ACCEPT].map(|p| heard(&mut ui, p)), [Some(Sound::Previous), Some(Sound::Open)]);
        assert_eq!([DOWN, RIGHT].map(|p| heard(&mut ui, p)), [Some(Sound::Next); 2]);
        assert_eq!((ui.page, ui.settings.season_days), (Page::WeatherSettings, 21));
        heard(&mut ui, BACK);
        // A new forecast takes a second press, and any other one is a no.
        assert_eq!([DOWN, DOWN, ACCEPT].map(|p| heard(&mut ui, p)), [Some(Sound::Next), Some(Sound::Next), Some(Sound::Open)]);
        assert!(ui.asks && !ui.redrawn);
        for (no, back) in [(UP, DOWN), (LEFT, RIGHT), (BEFORE, AFTER), (BACK, BEFORE)] {
            assert_eq!(heard(&mut ui, no).is_some(), no != LEFT);
            assert!(!ui.asks && !ui.redrawn);
            heard(&mut ui, back);
            ui.row = 2;
            assert!(ui.page == Page::Settings && heard(&mut ui, ACCEPT).is_some() && ui.asks);
        }
        assert_eq!([ACCEPT, ACCEPT].map(|p| heard(&mut ui, p)), [Some(Sound::Open), None]);
        assert!(!ui.asks && ui.redrawn && heard(&mut ui, AFTER).is_some() && ui.page == Page::Now && !ui.redrawn);
        assert_eq!((heard(&mut ui, BEFORE), heard(&mut ui, BACK), ui.page), (Some(Sound::Previous), Some(Sound::Back), Page::Now));
    }

    #[test]
    fn settings_count_once_the_player_is_done_with_them() {
        let app = App::default();
        app.have(&Config { mixes: 50, ..Config::default() });
        app.opened();
        app.tell(Some(stormy()), 0);
        for press in [BEFORE, ACCEPT, DOWN] {
            app.press(press);
        }
        assert_eq!(app.wishes(10), None);
        app.press(RIGHT);
        assert_eq!([app.wishes(20), app.wishes(400)], [None; 2]);
        app.press(RIGHT);
        let new = Config { mixes: 50, season_days: 28, ..Config::default() };
        assert_eq!([app.wishes(410), app.wishes(809), app.wishes(810), app.wishes(820)], [None, None, Some((new, false)), Some((new, false))]);
        app.granted(false);
        let ui = || app.state().ui;
        assert_eq!((app.wishes(2_000), ui().unsaved, app.wants_report(821)), (None, true, true));
        // At once when the app closes, and still there when it is opened again.
        app.press(LEFT);
        assert_eq!(app.wishes(3_000), None);
        app.closed();
        app.opened();
        assert_eq!(app.wishes(3_001), None);
        app.closed();
        let new = Config { season_days: 21, ..new };
        assert_eq!(app.wishes(3_002), Some((new, false)));
        app.granted(true);
        app.opened();
        app.tell(Some(stormy()), 3_100);
        for press in [BEFORE, DOWN, DOWN, ACCEPT] {
            app.press(press);
        }
        assert_eq!(app.wishes(3_990), None);
        app.press(ACCEPT);
        assert_eq!(app.wishes(4_000), Some((new, true)));
        app.granted(true);
        assert!(app.wishes(9_000).is_none() && ui().redrawn && !ui().unsaved);
    }

    #[test]
    fn without_the_mods_weather_there_are_no_tabs() {
        let app = App::default();
        app.opened();
        app.tell(None, 5);
        assert_eq!(app.press(AFTER), (true, None));
        app.tell(Some(stormy()), 10);
        assert_eq!(app.press(AFTER), (true, Some(Sound::Next)));
        assert!(app.is_on(Page::Temperature));
    }

    #[test]
    fn without_a_plan_there_is_nothing_to_open() {
        let mut ui = Ui::default();
        assert!(ui.press(DOWN, &[]) && ui.press(ACCEPT, &[]) && ui.page == Page::Now);
        assert!(!ui.press(BACK, &[]));
    }

    #[test]
    fn it_draws_what_is_new_and_only_while_it_is_open() {
        let app = App::default();
        assert!(!app.wants_report(5));
        std::thread::scope(|s| {
            let (shown, seen) = std::sync::mpsc::channel();
            let app = &app;
            s.spawn(move || {
                let mut art = Art::new().unwrap();
                app.paint_until_ended(&mut art, |rgba, _| shown.send(rgba.len()).unwrap());
            });
            let wait = std::time::Duration::from_secs(20);
            let none = std::time::Duration::from_millis(150);
            app.opened();
            assert!(app.wants_report(5));
            // Not before it knows the weather.
            assert!(seen.recv_timeout(none).is_err());
            app.tell(Some(stormy()), 5);
            assert_eq!(seen.recv_timeout(wait), Ok(512 * 1024 * 4));
            assert!(!app.wants_report(6) && app.wants_report(1_005));
            app.tell(Some(stormy()), 1_005);
            assert!(seen.recv_timeout(none).is_err(), "nothing new");
            assert_eq!(app.press(DOWN), (true, Some(Sound::Next)));
            assert_eq!(seen.recv_timeout(wait), Ok(512 * 1024 * 4));
            assert!(seen.recv_timeout(none).is_err());
            app.closed();
            app.press(DOWN);
            assert!(seen.recv_timeout(none).is_err() && !app.wants_report(9_999));
            app.end();
        });
    }
}
