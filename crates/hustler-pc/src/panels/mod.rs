//! Panels of ours over the picture (`docs/PC_RENDER.md`, "Panels"): how the game runs (F9) and the player's settings (F10, or View with Menu on a pad).
//!
//! A thread of its own has them. It hears the keys from the window, reads the pads while the menu is open, does what the player wants, and paints a
//! panel anew when something on it has changed. The renderer asks with every picture what lies over it: a look at one number as long as nothing does.
pub(crate) mod building;
mod controls;
mod figures;
mod load;
mod menu;
mod page;
mod paint;
mod tabs;
pub(crate) mod waiting;
mod words;

use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU64, Ordering::*};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError};
use std::time::{Duration, Instant};

use hustler_input::{mnk, pad};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{MAPVK_VSC_TO_VK_EX, MapVirtualKeyW};
use windows_sys::Win32::UI::WindowsAndMessaging::{WM_CHAR, WM_KEYDOWN, WM_KEYUP, WM_SYSCHAR, WM_SYSKEYDOWN, WM_SYSKEYUP};

use crate::settings::share;
use crate::{render, settings, system};
use figures::Figures;
use load::Load;
use menu::{Act, Do, Is, Item, Leaf, Menu};
use page::Page;

/// A panel as it lies over a picture.
pub(crate) struct Pane {
    /// Its upper left corner in the picture.
    pub(crate) at: [u32; 2],
    pub(crate) size: [u32; 2],
    /// Row by row: blue in the lowest byte, green, red, and how much it covers. The colours are multiplied by that.
    pub(crate) texels: Vec<u32>,
}

/// The menu is open.
static OPEN: AtomicBool = AtomicBool::new(false);
/// How much there is of the figures: none, how fast the game runs, all.
static FIGURES: AtomicU8 = AtomicU8::new(0);
/// The size of the pictures the panels lie over: width, height.
static PICTURE: AtomicU64 = AtomicU64::new(0);
/// Something lies over them.
static ANY: AtomicBool = AtomicBool::new(false);
static PANES: Mutex<Vec<Arc<Pane>>> = Mutex::new(Vec::new());
static THREAD: OnceLock<Sender<Event>> = OnceLock::new();

/// What the thread hears of.
enum Event {
    /// The menu was opened or closed, there are more or fewer figures, or the picture has another size.
    Changed,
    /// A key went down while the menu is open; again and again as long as it is held.
    Key { vk: u8, again: bool },
    /// What the player was asked for is done, or not.
    Said(Result<String, String>),
}

fn lock<T>(of: &Mutex<T>) -> MutexGuard<'_, T> {
    of.lock().unwrap_or_else(PoisonError::into_inner)
}

fn tell(event: Event) {
    if let Some(thread) = THREAD.get() {
        let _ = thread.send(event);
    }
}

/// Begins the thread that has the panels. Without it there are none, and the game runs as well.
pub fn install() {
    let (say, heard) = channel();
    match std::thread::Builder::new().name("pc-panels".into()).spawn(move || Panels::default().run(&heard)) {
        Ok(_) => _ = THREAD.set(say),
        Err(e) => tracing::warn!("panels: there are none: {e}"),
    }
    if FIGURES.load(Relaxed) > 0 {
        tell(Event::Changed);
    }
}

/// The figures of how the game runs are there: 1 how fast, 2 all of them; 0 they are not. (F9 goes from each to the next.)
pub(crate) fn figures(which: u8) {
    FIGURES.store(which, Relaxed);
    tell(Event::Changed);
}

/// The menu opens, or closes: F10, Insert, and a chord of the pad's.
pub fn toggle() {
    if THREAD.get().is_some() {
        let open = !OPEN.fetch_xor(true, Relaxed);
        tracing::info!("panels: menu toggled open={open}");
        tell(Event::Changed);
    }
}

/// The menu is open: pads, keys and the mouse are its own.
pub fn open() -> bool {
    OPEN.load(Relaxed)
}

/// What lies over a picture of this size.
pub(crate) fn over(size: [u32; 2]) -> Vec<Arc<Pane>> {
    let picture = u64::from(size[0]) << 32 | u64::from(size[1]);
    if PICTURE.load(Relaxed) != picture {
        PICTURE.store(picture, Relaxed);
        tell(Event::Changed);
    }
    if ANY.load(Acquire) { lock(&PANES).clone() } else { Vec::new() }
}

/// A message for the game's window. True: it was for a panel, and Windows has nothing more to do with it.
pub(crate) fn message(message: u32, wparam: usize, lparam: isize) -> bool {
    const F9: usize = 0x78;
    const F10: usize = 0x79;
    const INSERT: usize = 0x2D;
    const STILL_DOWN: isize = 1 << 30;
    if THREAD.get().is_none() {
        return false;
    }
    let down = matches!(message, WM_KEYDOWN | WM_SYSKEYDOWN);
    let again = lparam & STILL_DOWN != 0;
    match (wparam, message) {
        (F9 | F10 | INSERT, WM_KEYUP | WM_SYSKEYUP) => true,
        (F9, _) if down => {
            if !again {
                FIGURES.store((FIGURES.load(Relaxed) + 1) % 3, Relaxed);
                tell(Event::Changed);
            }
            true
        }
        (F10 | INSERT, _) if down => {
            if !again {
                toggle();
            }
            true
        }
        (_, WM_KEYUP | WM_SYSKEYUP | WM_CHAR | WM_SYSCHAR) => open(),
        _ if down && open() => {
            tell(Event::Key { vk: which(wparam, lparam), again });
            true
        }
        _ => false,
    }
}

/// The key that went down: of those there are two of, which one.
fn which(wparam: usize, lparam: isize) -> u8 {
    const EXTENDED: isize = 1 << 24;
    const SHIFT: usize = 0x10;
    const CONTROL: usize = 0x11;
    const ALT: usize = 0x12;
    let right = lparam & EXTENDED != 0;
    match wparam {
        // SAFETY: a plain question.
        SHIFT => match unsafe { MapVirtualKeyW((lparam >> 16 & 0xff) as u32, MAPVK_VSC_TO_VK_EX) } {
            0xa1 => 0xa1,
            _ => 0xa0,
        },
        CONTROL => 0xa2 + u8::from(right),
        ALT => 0xa4 + u8::from(right),
        other => other as u8,
    }
}

/// What a key wants of the menu. (Held down, only the ones that go somewhere do it again.)
fn wanted(vk: u8, again: bool) -> Option<Do> {
    let what = match vk {
        0x26 => Do::Up,
        0x28 => Do::Down,
        0x25 => Do::Left,
        0x27 => Do::Right,
        0x0d => Do::Enter,
        0x1b => Do::Back,
        0x21 => Do::LeafBefore,
        0x22 | 0x09 => Do::LeafAfter,
        // X, Space and Delete; F.
        0x58 | 0x20 | 0x2e => Do::Usual,
        0x46 => Do::AllUsual,
        _ => return None,
    };
    (!again || matches!(what, Do::Up | Do::Down | Do::Left | Do::Right)).then_some(what)
}

/// The pads as the menu uses them: what goes down counts, and a direction that is held counts again and again.
#[derive(Default)]
struct Pads {
    held: Option<u32>,
    again: Option<(u32, Instant)>,
}

impl Pads {
    const DIRECTIONS: u32 = pad::UP | pad::DOWN | pad::LEFT | pad::RIGHT;
    const FIRST: Duration = Duration::from_millis(350);
    const EVERY: Duration = Duration::from_millis(90);

    /// The buttons that are pressed; the left stick is the four of the cross as well.
    fn buttons(now: &pad::PadState) -> u32 {
        let far = |v: f32, less: u32, more: u32| match v {
            ..=-0.6 => less,
            0.6.. => more,
            _ => 0,
        };
        now.buttons | far(now.left_y, pad::DOWN, pad::UP) | far(now.left_x, pad::LEFT, pad::RIGHT)
    }

    fn read(&mut self, buttons: u32, now: Instant) -> Option<Do> {
        // (What is held while the menu opens was meant for the game.)
        let before = self.held.replace(buttons).unwrap_or(buttons);
        let new = buttons & !before;
        let mut what = new;
        if new & Self::DIRECTIONS != 0 {
            self.again = Some((new & Self::DIRECTIONS, now + Self::FIRST));
        } else if let Some((which, at)) = self.again {
            if buttons & which == 0 {
                self.again = None;
            } else if now >= at {
                self.again = Some((which, now + Self::EVERY));
                what |= which;
            }
        }
        let all = [
            (pad::UP, Do::Up),
            (pad::DOWN, Do::Down),
            (pad::LEFT, Do::Left),
            (pad::RIGHT, Do::Right),
            (pad::A, Do::Enter),
            (pad::B, Do::Back),
            (pad::LEFT_SHOULDER, Do::LeafBefore),
            (pad::RIGHT_SHOULDER, Do::LeafAfter),
            (pad::X, Do::Usual),
            (pad::Y, Do::AllUsual),
        ];
        all.iter().find(|(button, _)| what & button != 0).map(|&(_, what)| what)
    }
}

/// All settings as the menu shows them.
fn leaves() -> Vec<Leaf> {
    let mut all = settings::shown();
    all.sort_by_key(|o| tabs::place(o.def));
    let leaf = |(tab, &(key, ours, _)): (usize, &(&str, &'static str, _))| {
        let items = all.iter().filter(|o| tabs::place(o.def).0 == tab).map(item).collect();
        Leaf { name: words::say(key, ours), items }
    };
    let mut leaves: Vec<_> = tabs::TABS.iter().enumerate().map(leaf).filter(|leaf: &Leaf| !leaf.items.is_empty()).collect();
    let restart = Item {
        key: RESTART,
        label: words::say("look.restart.label", "Restart game"),
        about: words::say("look.restart.about", "Closes the game and starts it again at once, to use the changes that wait for the next start. Progress not saved is lost.").into(),
        when: None,
        usual: false,
        asks: Some(words::say("look.restart.again", "Press again to restart (unsaved progress is lost).")),
        is: Is::Does,
    };
    let does = |key, label, about: String| Item { key, label, about, when: None, usual: false, asks: None, is: Is::Does };
    let export = "Writes every F10 setting to {0} beside settings.ini and shows it in Explorer, so you can share it. Folders, paths and anything specific to this PC are left out.";
    let import = "Reads an exported .ini chosen in the Windows dialog and applies it. Unknown keys are ignored; invalid values, folders and paths are skipped.";
    if let Some(first) = leaves.first_mut() {
        first.items.push(does(EXPORT, words::say("look.share.export.label", "Export settings"), words::say("look.share.export.about", export).replace("{0}", share::NAME)));
        first.items.push(does(IMPORT, words::say("look.share.import.label", "Import settings"), words::say("look.share.import.about", import).into()));
        first.items.push(restart);
    }
    // (Beside what it changes.)
    if let Some(leaf) = leaves.iter_mut().find(|leaf| leaf.items.iter().any(|item| item.key == "upscaler_mode")) {
        let label = if share::faster() { ("look.preset.performance.restore", "Restore previous") } else { ("look.start.graphics_preset.label", "Performance preset") };
        let about = "Applies a reversible graphics preset: ultra-performance upscaling and textures two levels down. It leaves resolution, frame generation, memory \
            budgets and other settings unchanged. Press A to apply or restore the previous values.";
        leaf.items.push(does(PERFORMANCE, words::say(label.0, label.1), words::say("look.start.graphics_preset.about", about).into()));
    }
    leaves.push(controls::leaf());
    leaves
}

/// The row that ends the game and begins it anew.
const RESTART: &str = "restart";
/// The rows that write the settings into a file for others, and take those of such a file.
const EXPORT: &str = "export";
const IMPORT: &str = "import";
/// The row that makes the game faster, and undoes it.
const PERFORMANCE: &str = "performance";

fn item(o: &settings::Shown) -> Item {
    use larp_game::settings::When;
    // (Beside a mode of the upscaler stands how large the pictures are that it begins with.)
    let said = |value: &str| match settings::drawn(o.def, value) {
        Some([w, h]) => format!("{} \u{b7} {w} x {h}", words::value(o.def, value)),
        None => words::value(o.def, value),
    };
    let is = match &o.fixed {
        Some((value, by)) => Is::Fixed { value: said(value), by },
        None => {
            let usual = words::say("menu.value.default", "default");
            let usual = if o.usual.is_empty() { usual.into() } else { format!("{usual} ({})", said(&o.usual)) };
            let mut of: Vec<_> = std::iter::once(usual).chain(o.def.choices.iter().map(|c| said(c.text))).collect();
            let at = o.pick.map_or(0, |pick| pick + 1);
            // (In the row itself: the picture stays as it was, and the line below is easily missed.)
            if let Some(chosen) = of.get_mut(at).filter(|_| o.later) {
                *chosen = format!("{chosen} \u{b7} {}", words::say("menu.when.start", "next start"));
            }
            Is::One { of, at }
        }
    };
    let when = match o.def.when {
        _ if settings::waits_for_start(o.def) => Some(words::say("look.console.next", "It counts from the next start on.")),
        When::Reset => Some(words::say("menu.effect.reset", "The engine makes its pictures anew for it, which takes a moment.")),
        _ => None,
    };
    // (What is missing comes first: there is not room for everything.)
    let about = settings::missing(o.def).into_iter().chain([words::about(o.def)]).collect::<Vec<_>>().join(" ");
    Item { key: o.def.key, label: words::label(o.def), about, when, usual: o.fixed.is_none(), asks: None, is }
}

/// What the thread has.
#[derive(Default)]
struct Panels {
    menu: Option<Menu>,
    pads: Pads,
    /// The figures: how much of them is painted, and when they are painted anew.
    figures: u8,
    load: Option<Load>,
    next: Option<Instant>,
    /// The panels as they were painted last: the menu, the figures.
    painted: [Option<Arc<Pane>>; 2],
    /// The size of the picture they were painted for.
    picture: [u32; 2],
    failed: bool,
}

impl Panels {
    /// How often the pads are read while the menu is open.
    const PADS: Duration = Duration::from_millis(12);
    /// How often there are new figures.
    const FIGURES: Duration = Duration::from_millis(250);

    fn run(mut self, heard: &Receiver<Event>) {
        loop {
            let event = if self.menu.is_some() {
                heard.recv_timeout(Self::PADS)
            } else if let Some(next) = self.next {
                heard.recv_timeout(next.saturating_duration_since(Instant::now()))
            } else {
                heard.recv().map_err(|_| RecvTimeoutError::Disconnected)
            };
            let event = match event {
                Ok(event) => Some(event),
                Err(RecvTimeoutError::Timeout) => None,
                Err(RecvTimeoutError::Disconnected) => return,
            };
            self.turn(event, Instant::now());
        }
    }

    fn turn(&mut self, event: Option<Event>, now: Instant) {
        let packed = PICTURE.load(Relaxed);
        let picture = [(packed >> 32) as u32, packed as u32];
        let another = std::mem::replace(&mut self.picture, picture) != picture;
        let figures = FIGURES.load(Relaxed);
        let mut menu_changed = another;
        if open() && self.menu.is_none() {
            let mut menu = Menu::new(leaves());
            if let Some(first) = settings::trouble().or_else(|| mnk::trouble().into_iter().next()) {
                menu.tells(first);
            }
            self.menu = Some(menu);
            self.pads = Pads::default();
            menu_changed = true;
        }
        if let Some(menu) = &mut self.menu {
            let mut acts = Vec::new();
            if !open() {
                // (The key that closes it ends what was begun.)
                acts.extend(menu.settle());
                acts.push(Act::Close);
            }
            match event {
                Some(Event::Key { vk, again }) if menu.listens() => {
                    if !again {
                        acts.extend(menu.heard(vk));
                    }
                }
                Some(Event::Key { vk, again }) => {
                    if let Some(what) = wanted(vk, again) {
                        acts.extend(menu.act(what, now));
                        menu_changed = true;
                    }
                }
                Some(Event::Said(how)) => {
                    menu.renew(leaves());
                    menu.says(how);
                    menu_changed = true;
                }
                _ => {}
            }
            if menu.listens() {
                acts.extend(mnk::take_rebind_mouse_vk().map(|vk| menu.heard(vk)).unwrap_or_default());
            }
            if let Some(what) = self.pads.read(Pads::buttons(&hustler_input::pads_now()), now) {
                // (No button of a pad can be a key.)
                let what = if menu.listens() { menu.heard(0x1b) } else { menu.act(what, now) };
                acts.extend(what);
                menu_changed = true;
            }
            acts.extend(menu.due(now));
            menu_changed |= !acts.is_empty();
            let closes = acts.contains(&Act::Close);
            for act in acts {
                done(menu, act);
            }
            if closes {
                mnk::set_capturing_rebind(false);
                OPEN.store(false, Relaxed);
                self.menu = None;
            }
        }
        let figures_due = figures > 0 && (another || figures != self.figures || self.next.is_none_or(|next| now >= next));
        if !menu_changed && !figures_due && figures == self.figures {
            return;
        }
        self.figures = figures;
        if picture[0] == 0 {
            return;
        }
        if menu_changed {
            self.painted[0] = self.menu.as_ref().map(Menu::page).and_then(|page| self.paint(page, settings::menu_look(), None));
        }
        if figures == 0 {
            (self.painted[1], self.next, self.load) = (None, None, None);
        } else if figures_due {
            self.next = Some(now + Self::FIGURES);
            let all = figures == 2;
            let load = self.load.get_or_insert_with(Load::default);
            let (frames, times) = render::frames::last_minute();
            let mut numbers = Figures { shown: crate::streamline::shown_over_second(), maker: crate::dlss::maker(), ..Figures::of_frames(frames, &times) };
            if all {
                numbers.delay = crate::streamline::input_delay();
                load.fill(&mut numbers, now);
            }
            let page = numbers.page(all, settings::figures_say_more());
            self.painted[1] = self.paint(page, settings::figures_look(), Some(settings::figures_place()));
        }
        let panes: Vec<_> = self.painted.iter().rev().flatten().cloned().collect();
        let any = !panes.is_empty();
        *lock(&PANES) = panes;
        ANY.store(any, Release);
    }

    /// A panel for the picture as it is, in the middle or in a corner (at the right side, at the bottom).
    fn paint(&mut self, mut page: Page, looks: settings::Looks, corner: Option<[bool; 2]>) -> Option<Arc<Pane>> {
        page.covers *= looks.solid;
        page.ground = page::GROUNDS.get(looks.colour).copied().unwrap_or(page.ground);
        let [width, height] = self.picture.map(|n| n as f32);
        // Text is a little over a sixtieth of the picture high, and smaller where the panel would not fit.
        let em = (height / 64.0 * looks.scale).min(0.94 * width / page.size[0]).min(0.94 * height / page.size[1]).max(6.0);
        match paint::paint(&page, em) {
            Ok((size, texels)) => {
                let free = [0, 1].map(|i| self.picture[i].saturating_sub(size[i]));
                let margin = em.round() as u32;
                let at = match corner {
                    None => free.map(|n| n / 2),
                    Some(far) => [0, 1].map(|i| if far[i] { free[i].saturating_sub(margin) } else { margin.min(free[i]) }),
                };
                Some(Arc::new(Pane { at, size, texels }))
            }
            Err(why) => {
                if !std::mem::replace(&mut self.failed, true) {
                    tracing::warn!("panels: {why}");
                }
                None
            }
        }
    }
}

/// Does what the player wanted, and lets the menu say how it went.
fn done(menu: &mut Menu, act: Act) {
    let mut also = Vec::new();
    let (key, went) = match act {
        Act::Close => return,
        Act::Listen(on) => return mnk::set_capturing_rebind(on),
        Act::Set { key, to } if controls::has(key) => (key, controls::set(key, to)),
        Act::Set { key, to } => (key, settings::choose(key, to.checked_sub(1)).map(|with| also = with)),
        Act::Bind { key, to } => (key, controls::bind(key, to)),
        Act::Usual(keys) => {
            let went = keys.iter().map(|&key| settings::choose(key, None).map(|_| ())).fold(Ok(()), Result::and);
            (keys.first().copied().unwrap_or_default(), went)
        }
        Act::Told(RESTART) => return system::again(),
        Act::Told(which @ (EXPORT | IMPORT | PERFORMANCE)) => {
            let went = match which {
                EXPORT => exported(),
                IMPORT => share::ask(|went| tell(Event::Said(imported(went)))).map(|()| words::say("share.choose", "Choose the exported .ini in the Windows dialog (it may need the mouse).").into()),
                _ => faster(),
            };
            if let Err(why) = &went {
                tracing::warn!("panels: {which}: {why}");
            }
            menu.renew(leaves());
            return menu.says(went);
        }
        Act::Told(key) => (key, controls::told(key)),
    };
    if let Err(why) = &went {
        tracing::warn!("panels: {key}: {why}");
    }
    menu.renew(leaves());
    menu.went(key, went);
    if !also.is_empty() {
        let to = |of, pick: Option<usize>| pick.map_or_else(|| words::say("menu.value.default", "default").to_owned(), |i| words::value(of, of.choices[i].text));
        let also: Vec<_> = also.iter().map(|&(of, pick)| format!("{}: {}", words::label(of), to(of, pick))).collect();
        menu.adds(key, &words::say("menu.note.also_set", "Also set: {0}.").replace("{0}", &also.join(", ")));
    }
}

fn exported() -> Result<String, String> {
    match share::export() {
        Ok((many, path)) => {
            let said = words::say("share.exported", "Exported {0} settings to {1}");
            Ok(said.replace("{0}", &many.to_string()).replace("{1}", &path.display().to_string()))
        }
        Err(why) => Err(words::say("share.export_failed", "Export failed: {0}").replace("{0}", &why)),
    }
}

fn imported(went: Option<Result<share::Taken, String>>) -> Result<String, String> {
    match went {
        None => Ok(words::say("share.cancelled", "Import cancelled.").into()),
        Some(Err(why)) => Err(words::say("share.import_failed", "Not imported: {0}").replace("{0}", &why)),
        Some(Ok(share::Taken { options, skipped, unknown, later })) => {
            let numbers = [("{0}", options), ("{1}", skipped), ("{2}", unknown)];
            let said = words::say("share.imported", "Imported: {0} applied, {1} skipped, {2} ignored.");
            let said = numbers.iter().fold(said.to_owned(), |said, (at, n)| said.replace(at, &n.to_string()));
            Ok(if later { format!("{said} {}", words::say("share.restart", "Some need a restart.")) } else { said })
        }
    }
}

fn faster() -> Result<String, String> {
    match share::change_performance()? {
        Some(true) => Ok(words::say("look.preset.performance.applied", "Performance preset applied. Select Restore previous to undo it.").into()),
        Some(false) => Ok(words::say("look.preset.performance.restored", "Previous graphics settings restored.").into()),
        None => Err(words::say("look.preset.performance.fixed", "Performance preset not applied: its settings are fixed by environment variables.").into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_go_to_the_menu_only_while_it_is_open() {
        assert_eq!((wanted(0x26, true), wanted(0x0d, false), wanted(0x0d, true), wanted(b'W', false)), (Some(Do::Up), Some(Do::Enter), None, None));
        const RIGHT: isize = 1 << 24;
        assert_eq!([which(0x11, 0), which(0x11, RIGHT), which(0x12, RIGHT), which(b'Q'.into(), RIGHT)], [0xa2, 0xa3, 0xa5, b'Q']);
        // (The left and the right one have places of their own on every keyboard.)
        assert_eq!([which(0x10, 0x2a << 16), which(0x10, 0x36 << 16)], [0xa0, 0xa1]);
        // Without the thread nobody would close it again.
        assert!(!message(WM_KEYDOWN, 0x79, 0) && !open());
    }

    #[test]
    fn a_row_says_that_what_is_chosen_counts_from_the_next_start_on() {
        let def = larp_game::settings::SETTINGS.iter().find(|of| of.key == "rt_local_shadows").unwrap();
        let full = def.choice_named("full");
        let row = |pick, later| match item(&settings::Shown { def, usual: "low".into(), pick, fixed: None, later }).is {
            Is::One { of, at } => (of[at].clone(), of.iter().filter(|text| text.contains("next start")).count()),
            _ => unreachable!(),
        };
        assert_eq!(row(full, true), (format!("{} \u{b7} next start", words::value(def, "full")), 1));
        assert_eq!((row(full, false), row(None, false).1), ((words::value(def, "full"), 0), 0));
    }

    #[test]
    fn a_pad_goes_through_the_menu() {
        let (mut pads, t) = (Pads::default(), Instant::now());
        let at = |ms| t + Duration::from_millis(ms);
        assert_eq!(pads.read(pad::A | pad::DOWN, at(0)), None, "held since before the menu");
        assert_eq!(pads.read(pad::A, at(10)), None);
        assert_eq!(pads.read(pad::DOWN, at(20)), Some(Do::Down));
        assert_eq!(pads.read(pad::DOWN, at(300)), None);
        assert_eq!(pads.read(pad::DOWN, at(371)), Some(Do::Down));
        assert_eq!(pads.read(pad::DOWN, at(400)), None);
        assert_eq!(pads.read(pad::DOWN, at(465)), Some(Do::Down));
        assert_eq!(pads.read(pad::DOWN | pad::B, at(470)), Some(Do::Back));
        assert_eq!(pads.read(0, at(480)), None);
        assert_eq!(pads.read(0, at(900)), None);
        let stick = |left_x, left_y| Pads::buttons(&pad::PadState { left_x, left_y, buttons: pad::X, ..Default::default() });
        assert_eq!([stick(0.0, 0.9), stick(-0.7, 0.3), stick(0.5, -0.5)], [pad::X | pad::UP, pad::X | pad::LEFT, pad::X]);
    }
}
