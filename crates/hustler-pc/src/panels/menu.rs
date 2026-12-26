//! The player's settings on a panel: where the choice stands, what a key does to it, and how it looks. What comes of a change is not done here:
//! every key is answered with what is to be done ([`Act`]).
use std::time::{Duration, Instant};

use super::page::*;
use super::words::{say, wide};

/// How many lines there are for settings; with more of them the page moves along.
const LINES: usize = 14;
/// A value stands for so long before it counts: whoever goes through many of them means the last one.
const RESTS: Duration = Duration::from_millis(450);

#[derive(Clone, PartialEq, Debug)]
pub(super) enum Is {
    /// One of several, and which. The first is what it is if the player says nothing.
    One { of: Vec<String>, at: usize },
    /// A key, or a button of the mouse.
    Key(String),
    /// It does something when it is told to.
    Does,
    /// An environment variable says it.
    Fixed { value: String, by: &'static str },
}

#[derive(Clone, PartialEq, Debug)]
pub(super) struct Item {
    pub(super) key: &'static str,
    pub(super) label: &'static str,
    pub(super) about: String,
    /// What there is to say of when a change counts; nothing: at once.
    pub(super) when: Option<&'static str>,
    /// The first of its values is no value: it is as if the player had said nothing.
    pub(super) usual: bool,
    /// What it asks before it does what it does.
    pub(super) asks: Option<&'static str>,
    pub(super) is: Is,
}

/// One of the menu's pages.
#[derive(Clone, PartialEq, Debug)]
pub(super) struct Leaf {
    pub(super) name: &'static str,
    pub(super) items: Vec<Item>,
}

/// What the player wants of the menu.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Do {
    Up,
    Down,
    Left,
    Right,
    Enter,
    Back,
    LeafBefore,
    LeafAfter,
    /// This one as if the player had said nothing, and all of the page.
    Usual,
    AllUsual,
}

/// What comes of it.
#[derive(Clone, PartialEq, Eq, Debug)]
pub(super) enum Act {
    /// A setting gets another value: which one of [`Is::One`].
    Set { key: &'static str, to: usize },
    /// A control gets a key; none: it has none any more.
    Bind { key: &'static str, to: Option<u8> },
    /// These are as if the player had said nothing of them.
    Usual(Vec<&'static str>),
    /// An [`Is::Does`] was told to.
    Told(&'static str),
    /// The next key is for a control, whatever it is; or not any more.
    Listen(bool),
    Close,
}

const ESCAPE: u8 = 0x1b;
const DELETE: u8 = 0x2e;

pub(super) struct Menu {
    leaves: Vec<Leaf>,
    leaf: usize,
    /// For each leaf: the item the player is at, and the first one that is seen.
    places: Vec<(usize, usize)>,
    /// The item the player is at has got another value, and nobody knows of it yet: since when.
    changed: Option<Instant>,
    listening: bool,
    /// The player was asked whether they mean this; the same again says that they do.
    asked: Option<Do>,
    /// What there is to say of the last change, and its colour: whether it went wrong.
    said: Option<(String, Colour)>,
}

impl Menu {
    pub(super) fn new(leaves: Vec<Leaf>) -> Menu {
        let places = vec![(0, 0); leaves.len()];
        Menu { leaves, leaf: 0, places, changed: None, listening: false, asked: None, said: None }
    }

    /// The settings as they are by now. The player stays where they are.
    pub(super) fn renew(&mut self, leaves: Vec<Leaf>) {
        self.places.resize(leaves.len(), (0, 0));
        self.leaves = leaves;
        self.leaf = self.leaf.min(self.leaves.len().saturating_sub(1));
        for (leaf, place) in self.leaves.iter().zip(&mut self.places) {
            place.0 = place.0.min(leaf.items.len().saturating_sub(1));
        }
        self.changed = None;
    }

    /// How it went with a change.
    pub(super) fn went(&mut self, key: &str, how: Result<(), String>) {
        let label = self.leaves.iter().flat_map(|leaf| &leaf.items).find(|item| item.key == key).map_or("", |item| item.label);
        let here = self.item().filter(|item| item.key == key).map(|item| item.when.unwrap_or_default());
        self.said = match (how, here) {
            (Err(why), _) => Some((format!("{label}: {why}"), BAD)),
            (Ok(()), Some(when)) => Some((format!("Kept. {when}").trim_end().to_owned(), GOOD)),
            // (The player has gone on already.)
            (Ok(()), None) => return,
        };
    }

    /// Something is wrong that the player should know of.
    pub(super) fn tells(&mut self, wrong: String) {
        self.said = Some((wrong, BAD));
    }

    /// Something else came of a change of `key`, which the player should know of; and when the change counts, if that is not at once.
    pub(super) fn adds(&mut self, key: &str, what: &str) {
        let when = self.leaves.iter().flat_map(|leaf| &leaf.items).find(|item| item.key == key).and_then(|item| item.when);
        self.said = Some((format!("{} {what}", when.unwrap_or_default()).trim_start().to_owned(), GOOD));
    }

    /// What came of something the player had told it to do.
    pub(super) fn says(&mut self, how: Result<String, String>) {
        self.said = Some(match how {
            Ok(what) => (what, GOOD),
            Err(why) => (why, BAD),
        });
    }

    /// The next key is for a control.
    pub(super) fn listens(&self) -> bool {
        self.listening
    }

    fn item(&mut self) -> Option<&mut Item> {
        let at = self.places.get(self.leaf)?.0;
        self.leaves.get_mut(self.leaf)?.items.get_mut(at)
    }

    /// The value that nobody knows of yet, if it has stood long enough.
    pub(super) fn due(&mut self, now: Instant) -> Option<Act> {
        self.changed.filter(|&since| now.saturating_duration_since(since) >= RESTS)?;
        self.settle()
    }

    /// ... or at once.
    pub(super) fn settle(&mut self) -> Option<Act> {
        self.changed.take()?;
        let item = self.item()?;
        if let Is::One { at, .. } = item.is { Some(Act::Set { key: item.key, to: at }) } else { None }
    }

    pub(super) fn act(&mut self, what: Do, now: Instant) -> Vec<Act> {
        let mut acts = Vec::new();
        if what == Do::Usual {
            self.changed = None;
        } else if !matches!(what, Do::Left | Do::Right | Do::Enter) {
            acts.extend(self.settle());
        }
        self.said = None;
        let meant = self.asked.take() == Some(what);
        match what {
            Do::Up | Do::Down => self.go(what == Do::Down),
            Do::LeafBefore | Do::LeafAfter => {
                let n = self.leaves.len().max(1);
                self.leaf = (self.leaf + if what == Do::LeafAfter { 1 } else { n - 1 }) % n;
            }
            Do::Back => acts.push(Act::Close),
            Do::Usual => acts.extend(self.usual()),
            Do::AllUsual => {
                let chosen = |item: &Item| item.usual && matches!(item.is, Is::One { at: 1.., .. });
                let keys: Vec<_> = self.leaves.get(self.leaf).into_iter().flat_map(|leaf| &leaf.items).filter(|item| chosen(item)).map(|item| item.key).collect();
                if meant && !keys.is_empty() {
                    acts.push(Act::Usual(keys));
                } else if !keys.is_empty() {
                    self.asks(what, say("look.reset.text", "The settings in this tab will be set back to their defaults."));
                }
            }
            Do::Enter if !meant && let Some(asks) = self.item().and_then(|item| item.asks) => self.asks(what, asks),
            Do::Left | Do::Right | Do::Enter => acts.extend(self.turn(what, now)),
        }
        acts
    }

    /// The player has to do the same again before it is done.
    fn asks(&mut self, what: Do, asks: &str) {
        let again = if what == Do::Enter { "Enter" } else { "F" };
        self.said = Some((format!("{again}: {asks}"), WARN));
        self.asked = Some(what);
    }

    /// The item the player is at is as if they had said nothing.
    fn usual(&mut self) -> Option<Act> {
        let item = self.item().filter(|item| item.usual)?;
        match &mut item.is {
            Is::One { at, .. } if *at > 0 => {
                *at = 0;
                Some(Act::Set { key: item.key, to: 0 })
            }
            _ => None,
        }
    }

    fn go(&mut self, down: bool) {
        let (Some(leaf), Some((at, top))) = (self.leaves.get(self.leaf), self.places.get_mut(self.leaf)) else { return };
        let n = leaf.items.len().max(1);
        *at = (*at + if down { 1 } else { n - 1 }) % n;
        *top = (*top).clamp((*at + 1).saturating_sub(LINES), *at);
    }

    /// Something is done to the item the player is at.
    fn turn(&mut self, what: Do, now: Instant) -> Option<Act> {
        let item = self.item()?;
        let key = item.key;
        match &mut item.is {
            Is::One { of, at } => {
                let n = of.len().max(1);
                *at = (*at + if what == Do::Left { n - 1 } else { 1 }) % n;
                self.changed = Some(now);
                None
            }
            Is::Key(_) if what == Do::Enter => {
                self.listening = true;
                Some(Act::Listen(true))
            }
            Is::Does if what == Do::Enter => Some(Act::Told(key)),
            Is::Fixed { by, .. } => {
                let said = say("menu.note.fixed_by_env", "Fixed by {0} in the environment: not changed here.").replace("{0}", by);
                self.said = Some((said, BAD));
                None
            }
            Is::Key(_) | Is::Does => None,
        }
    }

    /// The key that was waited for: a key's or a mouse button's number.
    pub(super) fn heard(&mut self, vk: u8) -> Vec<Act> {
        self.listening = false;
        let mut acts = vec![Act::Listen(false)];
        match (self.item().map(|item| item.key), vk) {
            (_, ESCAPE) => self.said = Some(("It stays as it was.".into(), GOOD)),
            (Some(key), DELETE) => acts.push(Act::Bind { key, to: None }),
            (Some(key), vk) => acts.push(Act::Bind { key, to: Some(vk) }),
            (None, _) => {}
        }
        acts
    }

    pub(super) fn page(&self) -> Page {
        const WIDTH: f32 = 64.0;
        const MARGIN: f32 = 1.2;
        const INSIDE: f32 = WIDTH - 2.0 * MARGIN;
        const HIGH: f32 = 1.75;
        /// Where the values are: from here to the right side.
        const VALUES: f32 = 34.0;
        /// Room for what there is to say of an option: three lines.
        const ABOUT: f32 = 4.2;
        let mut p = Page::wide(WIDTH);
        let y = p.more(3.0);
        p.fill([0.0, y], [WIDTH, 3.0], HEAD);
        let title = say("menu.title", "Settings");
        let titled = 0.9 * wide(title) + 0.6;
        p.words([MARGIN, y], [titled, 3.0], title, How::of(TEXT).em(1.45).bold());
        // (Some languages have long words: then the names of the pages are smaller, so that all of them are seen.)
        let widths: Vec<f32> = self.leaves.iter().map(|leaf| 0.62 * wide(leaf.name) + 1.4).collect();
        let em = ((INSIDE - titled) / widths.iter().sum::<f32>()).min(1.0);
        let mut x = WIDTH - MARGIN;
        for (i, (leaf, width)) in self.leaves.iter().zip(&widths).enumerate().rev() {
            let width = width * em;
            x -= width;
            let this = i == self.leaf;
            let how = How::of(if this { TEXT } else { QUIET }).em(em).at(Side::Middle);
            p.words([x, y], [width, 3.0], leaf.name, if this { how.bold() } else { how });
            if this {
                p.fill([x + 0.4, y + 2.86], [width - 0.8, 0.14], ACCENT);
            }
        }
        p.more(0.5);
        let (items, (at, top)) = match (self.leaves.get(self.leaf), self.places.get(self.leaf)) {
            (Some(leaf), Some(&place)) => (&leaf.items[..], place),
            _ => (&[][..], (0, 0)),
        };
        for line in 0..LINES {
            let y = p.more(HIGH);
            let Some(item) = items.get(top + line) else { continue };
            let this = top + line == at;
            if this {
                p.fill([0.5, y], [WIDTH - 1.0, HIGH], CHOSEN);
                p.fill([0.5, y], [0.22, HIGH], ACCENT);
            }
            let label = How::of(if this { TEXT } else { QUIET });
            p.words([MARGIN, y], [VALUES - 1.4 - MARGIN, HIGH], item.label, if this { label.bold() } else { label });
            let (value, colour) = match &item.is {
                _ if this && self.listening => ("press a key or a mouse button".into(), WARN),
                // (What nobody chose stands back.)
                Is::One { of, at } => (of.get(*at).cloned().unwrap_or_default(), if *at == 0 { QUIET } else { VALUE }),
                Is::Key(key) => (key.clone(), VALUE),
                Is::Does => ("Enter".into(), QUIET),
                Is::Fixed { value, .. } => (value.clone(), QUIET),
            };
            let room = ([VALUES, y], [WIDTH - MARGIN - 1.5 - VALUES, HIGH]);
            p.words(room.0, room.1, value, How::of(if this && colour == QUIET { TEXT } else { colour }).at(Side::Right));
            if this && matches!(item.is, Is::One { .. }) {
                p.words([VALUES - 1.4, y], [1.2, HIGH], "\u{2039}", How::of(ACCENT).em(1.3).bold());
                p.words([WIDTH - MARGIN - 1.2, y], [1.2, HIGH], "\u{203a}", How::of(ACCENT).em(1.3).bold().at(Side::Right));
            }
        }
        // How far along the page is, at its right side.
        if items.len() > LINES {
            let (all, high) = (LINES as f32 * HIGH, items.len() as f32);
            let from = p.size[1] - all;
            p.fill([WIDTH - 0.32, from], [0.12, all], LINE);
            p.fill([WIDTH - 0.32, from + all * top as f32 / high], [0.12, all * LINES as f32 / high], EDGE);
        }
        p.more(0.4);
        p.rule(MARGIN);
        p.more(0.35);
        let y = p.more(ABOUT);
        let item = items.get(at);
        p.words([MARGIN, y], [INSIDE, ABOUT], item.map_or("", |i| &i.about), How::of(TEXT).wrap());
        let y = p.more(1.5);
        let when = || item.and_then(|i| i.when).map(|when| (when.to_owned(), QUIET));
        let said = self.said.clone();
        if let Some((text, colour)) = said.or_else(when) {
            p.words([MARGIN, y], [INSIDE, 1.5], text, How::of(colour));
        }
        p.more(0.3);
        let y = p.more(2.0);
        p.fill([0.0, y], [WIDTH, 2.0], HEAD);
        let all = |keys: &[(&str, &str)]| keys.iter().map(|(key, does)| format!("{key}  {does}")).collect::<Vec<_>>().join("      ");
        let [change, page, close] =
            [("look.foot.select", "Select"), ("look.foot.switch_tab", "Switch tab"), ("look.foot.back", "Back")].map(|(key, ours)| say(key, ours));
        let keys = match item.map(|i| &i.is) {
            _ if self.listening => all(&[("Esc", "as it was"), ("Delete", "no key")]),
            Some(Is::Key(_)) => all(&[("Enter", "another key"), ("Tab", page), ("Esc", close)]),
            Some(Is::Does) => all(&[("Enter", change), ("Tab", page), ("Esc", close)]),
            _ if item.is_some_and(|i| i.usual) => {
                let (one, whole) = (say("look.foot.reset_default", "Reset to default"), say("look.foot.reset_all", "Reset all"));
                all(&[("Left/Right", change), ("X", one), ("F", whole), ("Tab", page), ("Esc", close)])
            }
            _ => all(&[("Left/Right", change), ("Tab", page), ("Esc", close)]),
        };
        p.words([MARGIN, y], [INSIDE, 2.0], keys, How::of(QUIET).em(0.9));
        if !items.is_empty() {
            p.words([MARGIN, y], [INSIDE, 2.0], format!("{} / {}", at + 1, items.len()), How::of(QUIET).em(0.9).at(Side::Right));
        }
        p
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn item(key: &'static str, is: Is) -> Item {
        let usual = matches!(is, Is::One { .. });
        Item { key, label: key, about: format!("about {key}"), when: None, usual, asks: None, is }
    }

    fn one(key: &'static str, n: usize) -> Item {
        item(key, Is::One { of: (0..n).map(|i| format!("{key}{i}")).collect(), at: 0 })
    }

    fn menu() -> Menu {
        let keys = vec![item("Jump", Is::Key("Space".into())), item("back", Is::Does), item("set", Is::Fixed { value: "on".into(), by: "LARP_SET" })];
        let many: Vec<Item> = ["a", "b", "c", "d", "e", "f", "g", "h", "i", "j", "k", "l", "m", "n", "o", "p"].into_iter().map(|k| one(k, 3)).collect();
        Menu::new(vec![Leaf { name: "Picture", items: many }, Leaf { name: "Keys", items: keys }])
    }

    #[test]
    fn a_value_counts_once_it_stands_or_the_player_goes_on() {
        let (mut m, t) = (menu(), Instant::now());
        let later = |ms| t + Duration::from_millis(ms);
        assert_eq!(m.act(Do::Right, t), []);
        assert_eq!(m.act(Do::Right, later(200)), []);
        assert!(m.changed.is_some() && m.page().text().contains(&"a2"));
        assert_eq!(m.due(later(400)), None, "not that long since the last key");
        assert_eq!(m.due(later(700)), Some(Act::Set { key: "a", to: 2 }));
        assert_eq!((m.due(later(9000)), m.changed.is_some()), (None, false));
        // Round and round; and whoever goes on has made up their mind.
        assert_eq!(m.act(Do::Right, later(1000)), []);
        assert_eq!(m.act(Do::Left, later(1100)), []);
        assert_eq!(m.act(Do::Down, later(1200)), [Act::Set { key: "a", to: 2 }]);
        assert_eq!(m.act(Do::Left, later(1300)), []);
        assert_eq!(m.act(Do::Back, later(1400)), [Act::Set { key: "b", to: 2 }, Act::Close]);
        assert_eq!(m.act(Do::LeafAfter, later(1500)), []);
    }

    #[test]
    fn the_page_moves_along_with_the_player() {
        let (mut m, t) = (menu(), Instant::now());
        let seen = |m: &Menu| m.page().text().iter().filter(|t| t.len() == 1 && t.is_ascii()).map(ToString::to_string).collect::<String>();
        assert_eq!(seen(&m), "abcdefghijklmn");
        for _ in 0..14 {
            m.act(Do::Down, t);
        }
        assert_eq!((seen(&m).as_str(), m.item().unwrap().key), ("bcdefghijklmno", "o"));
        m.act(Do::Down, t);
        m.act(Do::Down, t);
        assert_eq!((seen(&m).as_str(), m.item().unwrap().key), ("abcdefghijklmn", "a"), "the first follows the last");
        m.act(Do::Up, t);
        assert_eq!((seen(&m).as_str(), m.item().unwrap().key), ("cdefghijklmnop", "p"));
        assert!(m.page().text().contains(&"16 / 16"));
        // Fewer of them: nobody stands beside the page.
        let mut fewer = menu().leaves;
        fewer[0].items.truncate(3);
        m.renew(fewer);
        assert_eq!(m.item().unwrap().key, "c");
        m.renew(Vec::new());
        assert!(m.item().is_none() && m.act(Do::Down, t).is_empty() && m.act(Do::Right, t).is_empty());
        m.page();
    }

    #[test]
    fn a_control_gets_the_next_key() {
        let (mut m, t) = (menu(), Instant::now());
        m.act(Do::LeafAfter, t);
        assert_eq!(m.act(Do::Right, t), [], "only Enter begins that");
        assert_eq!(m.act(Do::Enter, t), [Act::Listen(true)]);
        assert!(m.listens() && m.page().text().contains(&"press a key or a mouse button"));
        assert_eq!(m.heard(b'E'), [Act::Listen(false), Act::Bind { key: "Jump", to: Some(b'E') }]);
        assert!(!m.listens());
        m.act(Do::Enter, t);
        assert_eq!(m.heard(DELETE), [Act::Listen(false), Act::Bind { key: "Jump", to: None }]);
        m.act(Do::Enter, t);
        assert_eq!(m.heard(ESCAPE), [Act::Listen(false)]);
        m.act(Do::Down, t);
        assert_eq!(m.act(Do::Enter, t), [Act::Told("back")]);
        // What the environment says stays.
        m.act(Do::Down, t);
        assert_eq!(m.act(Do::Right, t), []);
        assert!(m.changed.is_none() && m.page().text().iter().any(|t| t.contains("LARP_SET")));
        // The one that does something is told by Enter alone, and the last page is followed by the first.
        m.act(Do::Up, t);
        assert_eq!(m.act(Do::Left, t), []);
        m.act(Do::LeafAfter, t);
        assert_eq!(m.item().unwrap().key, "a");
    }

    #[test]
    fn what_went_wrong_is_said_until_the_next_key() {
        let (mut m, t) = (menu(), Instant::now());
        m.leaves[0].items[0].when = Some("from the next start on");
        assert!(m.page().text().contains(&"from the next start on"));
        m.went("a", Err("the disk is full".into()));
        let page = m.page();
        assert!(page.text().contains(&"a: the disk is full") && !page.text().contains(&"from the next start on"));
        m.act(Do::Down, t);
        assert!(!m.page().text().contains(&"a: the disk is full"));
        // It went well: that is said where the player is, not of what they have left.
        m.went("a", Ok(()));
        assert!(m.said.is_none());
        m.went("b", Ok(()));
        assert!(m.page().text().contains(&"Kept."));
        m.act(Do::Up, t);
        m.went("a", Ok(()));
        assert!(m.page().text().contains(&"Kept. from the next start on"));
        // What was changed along with it does not hide that, also where the player has gone on.
        m.adds("a", "Also set: b.");
        assert!(m.page().text().contains(&"from the next start on Also set: b."));
        m.act(Do::Down, t);
        m.adds("a", "Also set: b.");
        assert!(m.page().text().contains(&"from the next start on Also set: b."));
        m.adds("b", "Also set: a.");
        assert!(m.page().text().contains(&"Also set: a."));
    }

    #[test]
    fn one_option_or_a_whole_page_goes_back_to_what_is_usual() {
        let (mut m, t) = (menu(), Instant::now());
        // It is that already: there is nothing to do.
        assert_eq!((m.act(Do::Usual, t), m.act(Do::AllUsual, t), m.said.is_none()), (vec![], vec![], true));
        m.act(Do::Right, t);
        assert_eq!(m.act(Do::Usual, t), [Act::Set { key: "a", to: 0 }], "at once, and what was not told yet is forgotten");
        assert!(m.changed.is_none());
        for key in ["a", "b"] {
            m.act(Do::Right, t);
            assert_eq!(m.act(Do::Down, t), [Act::Set { key, to: 1 }]);
        }
        // All of them: only whoever says it twice means it.
        assert_eq!(m.act(Do::AllUsual, t), []);
        assert!(m.page().text().iter().any(|t| t.starts_with("F: ")));
        assert_eq!(m.act(Do::Up, t), []);
        assert_eq!(m.act(Do::AllUsual, t), []);
        assert_eq!(m.act(Do::AllUsual, t), [Act::Usual(vec!["a", "b"])]);
        // Keys are none of those.
        m.act(Do::LeafAfter, t);
        assert_eq!((m.act(Do::Usual, t), m.act(Do::AllUsual, t)), (vec![], vec![]));
    }

    #[test]
    fn what_cannot_be_undone_asks_first() {
        let (mut m, t) = (menu(), Instant::now());
        m.leaves[1].items[1].asks = Some("really?");
        m.act(Do::LeafAfter, t);
        m.act(Do::Down, t);
        assert_eq!(m.act(Do::Enter, t), []);
        assert!(m.page().text().contains(&"Enter: really?"));
        assert_eq!(m.act(Do::Up, t), []);
        m.act(Do::Down, t);
        assert_eq!((m.act(Do::Enter, t), m.act(Do::Enter, t)), (vec![], vec![Act::Told("back")]));
    }
}
