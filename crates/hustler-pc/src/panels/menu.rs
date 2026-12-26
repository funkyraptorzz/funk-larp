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
        const WIDTH: f32 = 66.0;
        const MARGIN: f32 = 1.4;
        const INSIDE: f32 = WIDTH - 2.0 * MARGIN;
        const HIGH: f32 = 1.9;
        /// Room for the description below the rows.
        const ABOUT: f32 = 3.6;

        let (items, (at, top)) = match (self.leaves.get(self.leaf), self.places.get(self.leaf)) {
            (Some(leaf), Some(&place)) => (&leaf.items[..], place),
            _ => (&[][..], (0, 0)),
        };

        let mut p = Page::wide(WIDTH);
        p.shape = Shape::Chamfer { cut: 1.4 };

        // ---- Row 1: Brand header (slanted 3-bar FUNK mark + FUNK 3 + Settings badge + counter) ----
        let y_head = p.more(2.9);
        p.fill([0.0, y_head], [WIDTH, 2.9], HEAD);
        p.funk(MARGIN, y_head + 0.78, 1.32);
        p.words([MARGIN + 1.85, y_head], [8.5, 2.9], "FUNK 3", How::of(TEXT).em(1.38).bold());
        let title = say("menu.title", "Settings");
        let badge_w = (0.62 * wide(title) + 1.4).max(5.5);
        p.round_box([MARGIN + 10.6, y_head + 0.7], [badge_w, 1.5], 0.25, ACTIVE, Some(ACCENT));
        p.words([MARGIN + 10.6, y_head + 0.7], [badge_w, 1.5], title, How::of(VALUE).em(0.82).bold().at(Side::Middle));
        if !items.is_empty() {
            let count = format!("{} / {}", at + 1, items.len());
            let cw = 5.4;
            let cx = WIDTH - MARGIN - 1.4 - cw;
            p.round_box([cx, y_head + 0.72], [cw, 1.46], 0.25, RAISED, Some(EDGE));
            p.words([cx, y_head + 0.72], [cw, 1.46], count, How::of(SECONDARY).em(0.84).at(Side::Middle));
        }
        p.hairline(0.0, 2.9, WIDTH);

        // ---- Row 2: Full-width horizontal top tab bar with 2px Funk teal active underline ----
        let y_tabs = p.more(2.45);
        p.fill([0.0, y_tabs], [WIDTH, 2.45], DEEP);
        let widths: Vec<f32> = self.leaves.iter().map(|leaf| 0.64 * wide(leaf.name) + 1.8).collect();
        let total_w: f32 = widths.iter().sum();
        let tab_em = if total_w > 0.0 { (INSIDE / total_w).min(0.95) } else { 0.95 };
        let mut tx = MARGIN;
        for (i, (leaf, w)) in self.leaves.iter().zip(&widths).enumerate() {
            let w = w * tab_em;
            let this = i == self.leaf;
            if this {
                p.fill([tx, y_tabs + 0.15], [w, 2.25], CHOSEN);
                p.stroke([tx + 0.2, y_tabs + 2.40], [tx + w - 0.2, y_tabs + 2.40], 2, ACCENT);
            }
            let how = How::of(if this { TEXT } else { QUIET }).em(tab_em).at(Side::Middle);
            p.words([tx, y_tabs], [w, 2.40], leaf.name, if this { how.bold() } else { how });
            tx += w;
        }
        p.hairline(0.0, y_tabs + 2.45, WIDTH);

        // ---- Body: Airy left-aligned setting rows with right-aligned value pills ----
        p.more(0.45);
        let list_top = p.size[1];
        for line in 0..LINES {
            let y = p.more(HIGH);
            let Some(item) = items.get(top + line) else { continue };
            let this = top + line == at;
            if this {
                p.round_box([0.9, y + 0.08], [WIDTH - 2.0, HIGH - 0.16], 0.25, CHOSEN, Some(EDGE));
                p.fill([0.9, y + 0.24], [0.22, HIGH - 0.48], ACCENT);
            }
            let label_how = How::of(if this { TEXT } else { SECONDARY });
            let pill_max_w = 24.0;
            let label_w = WIDTH - MARGIN - pill_max_w - 4.2;
            p.words([MARGIN + 0.25, y], [label_w, HIGH], item.label, if this { label_how.bold() } else { label_how });

            let (value, text_col, pill_bg, pill_edge) = match &item.is {
                _ if this && self.listening => ("press a key or a mouse button".into(), WARN, WARN_BG, Some(WARN)),
                Is::One { of, at: idx } => {
                    let v = of.get(*idx).cloned().unwrap_or_default();
                    if *idx == 0 {
                        (v, if this { TEXT } else { QUIET }, RAISED, Some(if this { GRID } else { EDGE }))
                    } else {
                        (v, VALUE, ACTIVE, Some(ACCENT))
                    }
                }
                Is::Key(key) => (key.clone(), VALUE, RAISED, Some(if this { ACCENT } else { EDGE })),
                Is::Does => ("Enter".into(), if this { VALUE } else { QUIET }, RAISED, Some(if this { ACCENT } else { EDGE })),
                Is::Fixed { value, .. } => (value.clone(), QUIET, DEEP, Some(EDGE)),
            };

            let pill_w = (0.58 * wide(&value) + 2.0).clamp(5.6, pill_max_w);
            let right_anchor = WIDTH - MARGIN - if this && matches!(item.is, Is::One { .. }) { 1.45 } else { 0.35 };
            let pill_x = right_anchor - pill_w;
            let pill_h = HIGH - 0.46;
            let pill_y = y + 0.23;
            p.round_box([pill_x, pill_y], [pill_w, pill_h], 0.25, pill_bg, pill_edge);
            p.words([pill_x + 0.4, pill_y], [pill_w - 0.8, pill_h], value, How::of(text_col).em(0.92).at(Side::Middle));

            if this && matches!(item.is, Is::One { .. }) {
                p.words([pill_x - 1.35, y], [1.2, HIGH], "\u{2039}", How::of(ACCENT).em(1.25).bold().at(Side::Middle));
                p.words([right_anchor + 0.1, y], [1.2, HIGH], "\u{203a}", How::of(ACCENT).em(1.25).bold().at(Side::Middle));
            }
        }

        // Scroll thumb on the far right when the tab has more than LINES items.
        if items.len() > LINES {
            let (all_h, count_f) = (LINES as f32 * HIGH, items.len() as f32);
            p.round_box([WIDTH - 0.55, list_top + 0.1], [0.22, all_h - 0.2], 0.1, TRACK, None);
            let thumb_y = list_top + 0.1 + (all_h - 0.2) * top as f32 / count_f;
            let thumb_h = ((all_h - 0.2) * LINES as f32 / count_f).max(1.2);
            p.round_box([WIDTH - 0.55, thumb_y], [0.22, thumb_h], 0.1, ACCENT, None);
        }

        // ---- Inspector description + status line ----
        p.more(0.45);
        let y_info = p.more(ABOUT + 2.1);
        p.fill([0.0, y_info], [WIDTH, ABOUT + 2.1], HEAD);
        p.hairline(0.0, y_info, WIDTH);
        let item = items.get(at);
        p.words([MARGIN, y_info + 0.45], [INSIDE, ABOUT - 0.3], item.map_or("", |i| &i.about), How::of(SECONDARY).em(0.94).wrap());
        let when = || item.and_then(|i| i.when).map(|when| (when.to_owned(), QUIET));
        if let Some((text, colour)) = self.said.clone().or_else(when) {
            p.words([MARGIN, y_info + ABOUT + 0.3], [INSIDE, 1.45], text, How::of(colour).em(0.92).bold());
        }

        // ---- Keycap hint footer bar ----
        let y_foot = p.more(2.25);
        p.fill([0.0, y_foot], [WIDTH, 2.25], DEEP);
        p.hairline(0.0, y_foot, WIDTH);
        let [change, page_label, close] =
            [("look.foot.select", "Select"), ("look.foot.switch_tab", "Switch tab"), ("look.foot.back", "Back")].map(|(key, ours)| say(key, ours));
        let (one_reset, all_reset) = (say("look.foot.reset_default", "Reset"), say("look.foot.reset_all", "Reset tab"));
        let hints: Vec<(&str, &str)> = match item.map(|i| &i.is) {
            _ if self.listening => vec![("Esc", "Cancel"), ("Del", "Clear")],
            Some(Is::Key(_)) => vec![("Enter", "Rebind"), ("Tab", page_label), ("Esc", close)],
            Some(Is::Does) => vec![("Enter", change), ("Tab", page_label), ("Esc", close)],
            _ if item.is_some_and(|i| i.usual) => vec![("\u{2190} \u{2192}", change), ("X", one_reset), ("F", all_reset), ("Tab", page_label), ("Esc", close)],
            _ => vec![("\u{2190} \u{2192}", change), ("Tab", page_label), ("Esc", close)],
        };
        let mut hx = MARGIN;
        let cap_h = 1.35;
        let cap_y = y_foot + (2.25 - cap_h) * 0.5;
        for (key, label) in hints {
            let kw = (0.56 * wide(key) + 0.9).max(1.8);
            let lw = 0.56 * wide(label) + 0.3;
            if hx + kw + lw > WIDTH - MARGIN {
                break;
            }
            p.round_box([hx, cap_y], [kw, cap_h], 0.22, RAISED, Some(GRID));
            p.words([hx, cap_y], [kw, cap_h], key, How::of(TEXT).em(0.80).bold().at(Side::Middle));
            hx += kw + 0.35;
            p.words([hx, y_foot], [lw, 2.25], label, How::of(QUIET).em(0.84));
            hx += lw + 1.05;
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
        let seen = |m: &Menu| m.page().text().iter().filter(|t| t.len() == 1 && t.chars().all(|c| c.is_ascii_lowercase())).map(ToString::to_string).collect::<String>();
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
