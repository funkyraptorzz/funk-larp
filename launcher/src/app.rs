//! The window, laid out as a desktop app shell: a left panel with
//! the app's mark and the pages as nav rows in sections (`NavItem`, `NavSection`), a status row in its foot; the
//! main surface beside it (square, a hairline at its left, Kelvaroq's sky over it), a 40-point toolbar with the
//! window's caption buttons, and the page: its title and line, then its options in cards of rows, each card's
//! top-right corner cut. Each row
//! holds its control: a switch, a segmented choice, a stepped slider, a select that opens a menu
//! (`DropdownMenu`), or buttons (`Button`). The row's long help shows in a tooltip (`Tooltip`) when the pointer
//! rests on its name; what happened last shows in a toast.
//!
//! For the mouse: a click on a switch's row turns it, on a select opens its menu; a right click sets a row back to
//! its default (as does the undo button that shows on a changed row); the wheel or the scroll bar scrolls the page.
//! Motion: the nav light slides, hovers fade (about 150 ms), switches and segments slide, pages fade and rise in,
//! menus and toasts drop in; frames are asked for only while something moves.

use std::collections::{HashMap, HashSet, VecDeque};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicI32, Ordering as AtomicOrdering};
use std::sync::mpsc::{Receiver, Sender, channel};

use eframe::egui::{
    self, Align, Color32, CornerRadius, CursorIcon, Id, Order, Painter, Rect, Response, Sense, Stroke, StrokeKind, Ui,
    ViewportCommand, pos2, vec2,
};

use crate::launcher::{Ask, CREDITS, Control, DwmVram, FOLDER_KEYS, Heap, Item, Launcher, MADE, PAGES, Style, Tone, brief, page};
use crate::launcher_more::PcWarnings;

#[path = "check.rs"]
mod check;
pub use check::package as test_package;
use crate::theme::{
    self, ACCENT, ACCENT_EDGE, ACCENT_INK, ACCENT_SOFT, Anim, BORDER, BORDER_HEAVY, BORDER_HOT, CARD, CUT_BANNER, CUT_CARD,
    CUT_TOAST, Corner, FG, FG_SECONDARY, FG_TERTIARY, FIELD, Glyph, HOVER, MENU, SIDEBAR, STATUS_SOFT, SUCCESS,
    SURFACE, T_BASE, T_HEADING, T_LG, T_SM, T_XS, Tint, WARNING, col, ease_out, ink, white,
};

// ---- the layout: top chrome + horizontal tab bar, left-aligned settings column ------------------------------------

/// The settings column, left-aligned with PAD_X margin so the ribbon breathes on the right.
const CONTENT_W: f32 = 700.0;
const PAD_X: f32 = 32.0;
/// The window's size in points (the window is this at zoom 1; smaller screens zoom it down).
pub const W: f32 = 1040.0;
pub const H: f32 = 760.0;
/// The smallest the window may be made: 900 x 560 so all 12 top tabs and every row fit cleanly.
pub const MIN_W: f32 = 900.0;
pub const MIN_H: f32 = 560.0;
/// The window's resize borders (it has no frame of its own): an edge's grip and a corner's.
const GRIP: f32 = 6.0;
const GRIP_CORNER: f32 = 14.0;
/// Top chrome: draggable title bar (Row 1), horizontal page tabs (Row 2), and compact bottom footer strip.
const TOOLBAR: f32 = 40.0;
const TAB_BAR: f32 = 38.0;
const FOOTER_H: f32 = 24.0;
const CAPTION_W: f32 = 46.0;
/// For so many seconds a question that has just come takes no key, and none after another key that is pressed while it is there:
/// the player goes on with what they were typing.
const QUESTION_KEYS: f64 = 1.0;
/// A settings row and its inner padding.
const ROW_H: f32 = 60.0;
const ROW_PAD: f32 = 16.0;
/// A menu's row and its tallest list.
const MENU_ITEM: f32 = 28.0;
const MENU_MAX_H: f32 = 350.0;
const HEADER_H: f32 = 112.0;
const HERO_H: f32 = 116.0;
const QUICK_PRESETS_H: f32 = 34.0;
const PLAY_TOP_H: f32 = HERO_H + 14.0 + QUICK_PRESETS_H + GROUP_GAP;
const GROUP_TITLE: f32 = 30.0;
const GROUP_GAP: f32 = 28.0;

const QUICK_PRESETS: [(&str, usize); 4] = [
    ("PS5 Pro", 5),
    ("Series X", 0),
    ("8 GB VRAM", 7),
    ("Performance", 4),
];

const COMMUNITY: [(&str, &str); 3] = [
    ("Discord", "https://discord.gg/dvuUxj8F7"),
    ("GitHub", "https://github.com/funkyraptorzz/funk-larp"),
    ("Ko-fi", "https://ko-fi.com/funkyraptorz"),
];
/// The widest a segmented choice may be before it becomes a select.
const SEG_MAX: f32 = 340.0;
const TOAST_TIME: f64 = 6.0;
const TIP_DELAY: f64 = 0.6;

/// A row of a page: an option or button of the launcher's, or one of the PRESETS page's tools.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Line {
    Item(Item),
    ResetAll,
}

/// Where a click can land; what was drawn where is kept each frame (for the pictures' run, which points at these).
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Target {
    /// A page in the left panel.
    Rail(usize),
    /// A row's control (its switch, select, the selected segment, the slider's knob, its button).
    Row(Line),
    /// The control's next value (a segment, a slider's stop, a folder row's other mode).
    Next(Line),
    /// A row's name: resting there shows its help.
    Info(Line),
    /// A folder row's open button.
    Open(Line),
    /// An entry of the open menu.
    Entry(usize),
    /// The frame rate's number box.
    Type,
    Play(bool),
    ResetPage,
    Minimise,
    Maximise,
    Close,
    /// The toolbar's empty middle (a double click there maximises).
    Toolbar,
    /// The page's scrolling area.
    List,
}

/// What a click asks for, done after the frame is drawn.
#[derive(Clone)]
enum Act {
    Page(usize),
    Choose(Item, usize),
    Step(Item, i32),
    Reset(Item),
    Activate(Item),
    FolderMode(usize, bool),
    OpenFolder(usize),
    ResetPage(usize),
    ResetAll,
    /// The frame rate's box opened for typing, and what was typed into it.
    TypeRate(Item),
    Rate(Item, String),
    OpenList(Item, Rect),
    ClosePopup,
    OpenUrl(&'static str),
    Minimise,
    /// Maximised and back.
    Maximise,
    Close,
}

/// A place the keyboard can be on a page, top to bottom.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
enum Stop {
    ResetPage,
    /// PLAY's start card: the other console (part 0) and Play (part 1).
    Hero,
    Row(Line),
}

/// Where the keyboard is: the left panel (on the page shown), or a page's stop and which of its controls.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Focus {
    Side,
    Page(Stop, usize),
}

/// A row's control.
enum Kind {
    Switch { on: bool },
    Segments { labels: Vec<String>, at: usize },
    Slider { labels: Vec<String>, at: usize },
    Dropdown,
    Action { verb: &'static str },
    Folder { i: usize, word: bool },
    /// Default, Uncapped, and a box for any number.
    Rate { at: usize },
    /// The value alone.
    Info,
}

/// A row as drawn.
struct Shown {
    line: Line,
    label: String,
    value: String,
    warn: bool,
    kind: Kind,
    about: String,
    sub: String,
    sub_tone: Tone,
    can_default: bool,
    /// Changed since the game started from here.
    later: bool,
}

struct Group {
    title: &'static str,
    lines: Vec<Line>,
}

/// The left panel's pages, in runs parted by a hairline: playing, the game's settings, the controls and the machine.
/// RUNS stays in `PAGES`, out of sight.
const NAV: [&[&str]; 3] = [
    &["PLAY", "PRESETS"],
    &["DISPLAY", "UPSCALING", "RAY TRACING", "GRAPHICS", "ENHANCEMENTS", "PERFORMANCE"],
    &["MOUSE AND KEYBOARD", "CONTROLLER", "GAME", "MODS", "ADVANCED", "THIS PC"],
];

/// The pages in the left panel's order (the keys go through them so).
pub(crate) fn nav_order() -> Vec<usize> {
    NAV.iter().flat_map(|run| run.iter().map(|name| page(name))).collect()
}

/// The page `d` places from `page` in the left panel's order, round.
fn nav_step(page: usize, d: i32) -> usize {
    let order = nav_order();
    let at = order.iter().position(|&p| p == page).unwrap_or(0) as i32;
    order[(at + d).rem_euclid(order.len() as i32) as usize]
}

struct Popup {
    item: Item,
    /// The entry the keyboard is on.
    hl: Option<usize>,
    anchor: Rect,
    opened: f64,
    scroll: f32,
    /// Where it was drawn last.
    rect: Rect,
}

struct Tip {
    id: Id,
    text: String,
    anchor: Rect,
    since: f64,
    delay: f64,
}

// ---- the pictures' run ----------------------------------------------------------------------------------------------

/// A pointer event of the pictures' run, at what a frame drew.
#[derive(Clone, Debug)]
pub enum Input {
    Gone,
    Move(Target),
    Press(Target, bool, bool),
    Wheel(Target, f32),
    /// A frame with nothing (to let a motion settle).
    Idle,
    /// A key pressed and let go (with Shift, with Ctrl).
    Key(egui::Key, bool, bool),
    /// Text typed.
    Text(String),
    /// The window made this size (points).
    Size(f32, f32),
}

pub struct ShotStep {
    pub page: Option<usize>,
    /// Pointer events to feed in, a frame's worth at a time, before the step settles.
    pub frames: Vec<Vec<Input>>,
    pub name: String,
}

enum Phase {
    Start,
    Delay(f64),
    Input,
    Settle(f64),
    Wait(f64),
}

/// The `--shot` run: each step's page, its pointer events, a moment to settle, then its picture.
pub struct Shots {
    pub steps: Vec<ShotStep>,
    pub dir: PathBuf,
    pub stem: String,
    at: usize,
    phase: Phase,
    tx: Sender<Arc<egui::ColorImage>>,
    rx: Receiver<Arc<egui::ColorImage>>,
    pub saved: Vec<PathBuf>,
    pub failed: Option<String>,
    /// On the screen: each picture's window state is printed (maximised, size).
    screen: bool,
}

fn moved(t: Target) -> Vec<Vec<Input>> {
    vec![vec![Input::Move(t)]]
}

fn click(t: Target) -> Vec<Vec<Input>> {
    vec![vec![Input::Move(t)], vec![Input::Press(t, false, true)], vec![Input::Press(t, false, false)], vec![]]
}

fn right_click(t: Target) -> Vec<Vec<Input>> {
    vec![vec![Input::Move(t)], vec![Input::Press(t, true, true)], vec![Input::Press(t, true, false)], vec![]]
}

fn wheel(t: Target, lines: f32) -> Vec<Vec<Input>> {
    vec![vec![Input::Move(t)], vec![Input::Wheel(t, lines)], vec![]]
}

/// Frames with nothing in them, for a scroll to settle before the next event is aimed.
fn idle(n: usize) -> Vec<Vec<Input>> {
    vec![vec![Input::Idle]; n]
}

/// Keys, a frame each (with a few frames after for the motion they start).
fn keys(list: &[egui::Key]) -> Vec<Vec<Input>> {
    let mut v: Vec<Vec<Input>> = list.iter().map(|k| vec![Input::Key(*k, false, false)]).collect();
    v.extend(idle(3));
    v
}

/// `text` typed into a box, and Enter.
fn typed(text: &str) -> Vec<Vec<Input>> {
    then(vec![vec![Input::Text(text.to_owned())]], then(idle(2), keys(&[egui::Key::Enter])))
}

fn ctrl_key(k: egui::Key, shift: bool) -> Vec<Vec<Input>> {
    then(vec![vec![Input::Key(k, shift, true)]], idle(3))
}

/// The window resized, then frames for it to arrive.
fn size(w: f32, h: f32) -> Vec<Vec<Input>> {
    then(vec![vec![Input::Size(w, h)]], idle(20))
}

fn then(mut a: Vec<Vec<Input>>, b: Vec<Vec<Input>>) -> Vec<Vec<Input>> {
    a.extend(b);
    a
}

/// The row of `ini::EXTRAS` named `key`.
fn extra(key: &str) -> Item {
    Item::Extra(crate::ini::EXTRAS.iter().position(|e| e.key == key).expect("an EXTRAS key"))
}

/// The row of the game's setting `key` (`game::ROWS`).
fn setting(key: &str) -> Item {
    Item::GameSet(crate::game::ROWS.iter().position(|r| r.key == key).expect("a setting's row") as u16)
}

impl Shots {
    /// Each page, a menu open, the pointer on Play and on a row's name, the page scrolled, a folder row, a click
    /// refused (its toast), Reset all asking; with `clicks`, a run of clicks that change the files (for a copy of the
    /// folder only).
    pub fn new(path: &std::path::Path, clicks: bool, screen: bool) -> Self {
        let dir = path.parent().map(PathBuf::from).unwrap_or_else(|| PathBuf::from("."));
        let stem = path.file_stem().map_or_else(|| "launcher".to_owned(), |s| s.to_string_lossy().into_owned());
        let pg = page;
        let row = |it: Item| Target::Row(Line::Item(it));
        let mut steps: Vec<ShotStep> = Vec::new();
        let mut add = |page: Option<usize>, frames: Vec<Vec<Input>>, name: &str| {
            let n = steps.len() + 1;
            steps.push(ShotStep { page, frames, name: format!("{n:02}-{name}") });
        };
        if screen {
            // On the screen (`--onscreen`): a moment to look at the window (its square corners), then a double click
            // on the toolbar (maximised), then the maximise button (back).
            add(Some(pg("PLAY")), idle(150), "screen-window");
            add(None, then(then(click(Target::Toolbar), click(Target::Toolbar)), idle(30)), "screen-maximised");
            add(None, then(click(Target::Maximise), idle(30)), "screen-restored");
        } else if !clicks {
            for i in nav_order() {
                add(Some(i), vec![], &PAGES[i].name.to_lowercase().replace(' ', "-"));
            }
            add(Some(pg("PLAY")), moved(Target::Play(false)), "play-hover");
            add(Some(pg("RAY TRACING")), moved(Target::Info(Line::Item(setting("ray_reconstruction")))), "ray-tracing-about");
            add(Some(pg("GAME")), moved(row(Item::Runtime)), "game-runtime-hover");
            for name in ["PRESETS", "DISPLAY", "RAY TRACING", "GRAPHICS", "GAME"] {
                add(Some(pg(name)), wheel(Target::List, -40.0), &format!("{}-scrolled", name.to_lowercase().replace(' ', "-")));
            }
            add(Some(pg("DISPLAY")), then(wheel(Target::List, 40.0), click(Target::Type)), "display-frame-rate-typing");
            // The keyboard: onto the page, down to its second row (its ring).
            use egui::Key as K;
            add(Some(pg("RAY TRACING")), keys(&[K::ArrowRight, K::ArrowRight, K::ArrowDown]), "ray-tracing-keyboard-focus");
            add(Some(pg("PLAY")), keys(&[K::Escape, K::ArrowRight, K::ArrowDown, K::ArrowDown]), "play-keyboard-hero");
            // The window at its smallest, asked smaller than that (it stays at its smallest), and wide.
            add(Some(pg("RAY TRACING")), size(MIN_W, MIN_H), "min-ray-tracing");
            add(Some(pg("PLAY")), vec![], "min-play");
            add(Some(pg("RAY TRACING")), size(600.0, 400.0), "below-min-ray-tracing");
            add(Some(pg("RAY TRACING")), size(1600.0, 900.0), "wide-ray-tracing");
            add(Some(pg("PLAY")), vec![], "wide-play");
        } else {
            let line = |it: Item| Line::Item(it);
            add(Some(pg("RAY TRACING")), vec![], "click-before");
            add(None, click(row(setting("ray_reconstruction"))), "click-ray-reconstruction-switch");
            add(None, right_click(row(setting("ray_reconstruction"))), "right-click-ray-reconstruction-default");
            add(Some(pg("DISPLAY")), click(row(extra("no_tearing"))), "click-no-tearing-switch");
            add(Some(pg("DISPLAY")), then(click(Target::Type), typed("73")), "type-frame-rate-73");
            add(None, click(Target::Next(line(setting("frame_rate")))), "click-frame-rate-default");
            add(None, click(Target::Next(line(setting("frame_rate")))), "click-frame-rate-uncapped");
            add(Some(pg("PRESETS")), click(row(Item::Preset(3))), "click-preset-ultra-rr");
            add(None, click(row(Item::Preset(0))), "click-preset-standard");
            add(None, click(Target::Rail(pg("PLAY"))), "click-rail-play");
            add(None, click(row(Item::SkipIntro)), "click-skip-intro-switch");
            // The keyboard: the pages by Ctrl+Tab and from the left panel, the zoom.
            use egui::Key as K;
            add(None, ctrl_key(K::Tab, false), "key-ctrl-tab");
            add(None, keys(&[K::Escape, K::ArrowDown]), "key-esc-side-down");
            add(None, ctrl_key(K::PageUp, false), "key-ctrl-pgup");
            add(None, ctrl_key(K::Plus, false), "key-zoom-in");
            add(None, ctrl_key(K::Num0, false), "key-zoom-reset");
            add(None, then(click(Target::Rail(pg("PLAY"))), keys(&[K::ArrowRight, K::ArrowDown, K::Space])), "key-play-skip-intro-space");
        }
        let (tx, rx) = channel();
        Self { steps, dir, stem, at: 0, phase: Phase::Start, tx, rx, saved: Vec::new(), failed: None, screen }
    }
}

// ---- the app --------------------------------------------------------------------------------------------------------

pub struct App {
    pub l: Launcher,
    /// The prompt shown (bandaid-enhance): what it asks, and the text typed so far.
    prompt: Option<(Ask, String)>,
    /// ... since when; Enter (true) or Escape (false) pressed there; and one that waits behind a question.
    prompted: f64,
    answer: Option<bool>,
    aside: Option<(Ask, String)>,
    page: usize,
    page_changed: f64,
    opened: Option<f64>,
    anim: Anim,
    popup: Option<Popup>,
    /// A button that asks for a second click, and until when.
    confirm: Option<(&'static str, f64)>,
    focused: bool,
    /// Each page's scroll (wanted), in points.
    scroll: [f32; PAGES.len()],
    /// The frame rate typed in: its row, the text so far, focus given; Enter (true) or Escape (false) seen.
    typing: Option<(Item, String, bool)>,
    typing_done: Option<bool>,
    /// A value changed: when, and the way it went (its slide in).
    value_anim: HashMap<Line, (f64, f32)>,
    /// options.ini as it stood when the game was started from here (while it runs).
    snapshot: Option<HashMap<&'static str, String>>,
    tip: Option<Tip>,
    tip_want: Option<(Id, String, Rect, f64)>,
    /// The page's scroll moved this frame (a menu or tooltip over it closes).
    scrolled: bool,
    main_rect: Rect,
    icons: bool,
    hits: Vec<(Target, Rect)>,
    pub shots: Option<Shots>,
    inject: VecDeque<Vec<Input>>,
    pub exit_code: Arc<AtomicI32>,
    /// The keyboard: where it is, whether its ring shows (and the ring's strength), the keys of this frame, a
    /// page to scroll to it; each stop's controls as last drawn (and whether Enter opens a list there).
    kb: Option<Focus>,
    kb_show: bool,
    kb_a: f32,
    keys: Vec<(egui::Key, bool, bool)>,
    /// The keys that are down, by their places on the keyboard; and which of them were down already when a prompt or a field
    /// came or went: those say nothing until they are let go. (A key that is held down repeats itself.)
    down: HashSet<egui::Key>,
    held: HashSet<egui::Key>,
    kb_reveal: bool,
    parts: HashMap<Stop, (Vec<Rect>, bool)>,
    /// The zoom: the screen's (fitting the window), the player's (Ctrl+Plus, Ctrl+Minus, Ctrl+0), and a size to
    /// give the window once a new zoom is in.
    zoom_base: f32,
    zoom_user: f32,
    resize_to: Option<(Option<egui::Vec2>, f32)>,
    /// `--feature-test`: the checks' folder.
    pub check: Option<PathBuf>,
    /// Whether the one-time interactive startup "This PC" warning check has run.
    startup_warn_checked: bool,
    /// Warnings shown in the `Ask::PcWarnings` startup modal.
    startup_warnings: Option<PcWarnings>,
}

impl App {
    pub fn new(cc: &eframe::CreationContext<'_>, mut l: Launcher, zoom: f32, shots: Option<Shots>, report: bool) -> Self {
        let faces = theme::load_fonts(&cc.egui_ctx);
        theme::style(&cc.egui_ctx);
        cc.egui_ctx.set_zoom_factor(zoom);
        // The keys are the launcher's own (see `keys`): egui's Ctrl+Plus zoom is not used, and its Ctrl+Q closes nothing.
        cc.egui_ctx.options_mut(|o| {
            o.zoom_with_keyboard = false;
            o.quit_shortcuts.clear();
        });
        // Square corners (Kelvaroq's look has no rounded corner, the window's included), where Windows 11 would
        // round them.
        let square = {
            use raw_window_handle::{HasWindowHandle, RawWindowHandle};
            match cc.window_handle().map(|h| h.as_raw()) {
                Ok(RawWindowHandle::Win32(w)) => {
                    l.window = w.hwnd.get();
                    crate::sys::square_window(l.window)
                }
                _ => false,
            }
        };
        if report {
            println!("window: {} corners (Windows build {})", if square { "square" } else { "the system's" }, crate::sys::windows_build());
        }
        let ctx = cc.egui_ctx.clone();
        l.waker = Some(Arc::new(move || ctx.request_repaint()));
        // What the game needs before anybody can play is done now, as far as it can be.
        if !l.no_spawn {
            l.find_game();
            l.look_at_heap();
            l.look_at_vram();
            l.go_on();
        }
        let page = l.first_page();
        Self {
            l,
            page,
            page_changed: -10.0,
            opened: None,
            anim: Anim::default(),
            popup: None,
            confirm: None,
            prompt: None,
            prompted: 0.0,
            answer: None,
            aside: None,
            focused: true,
            scroll: [0.0; PAGES.len()],
            typing: None,
            typing_done: None,
            value_anim: HashMap::new(),
            snapshot: None,
            tip: None,
            tip_want: None,
            scrolled: false,
            main_rect: Rect::NOTHING,
            icons: faces.icons,
            hits: Vec::new(),
            shots,
            inject: VecDeque::new(),
            exit_code: Arc::new(AtomicI32::new(0)),
            kb: None,
            kb_show: false,
            kb_a: 0.0,
            keys: Vec::new(),
            down: HashSet::new(),
            held: HashSet::new(),
            kb_reveal: false,
            parts: HashMap::new(),
            zoom_base: zoom,
            zoom_user: 1.0,
            resize_to: None,
            check: None,
            startup_warn_checked: false,
            startup_warnings: None,
        }
    }

    fn set_page(&mut self, page: usize, now: f64) {
        if page != self.page {
            self.page = page;
            self.page_changed = now;
            self.popup = None;
            self.confirm = None;
            self.tip = None;
        }
    }

    /// A rectangle that takes the pointer, if any of it shows inside `clip`; it is kept for the pictures' run.
    fn hit(&mut self, ui: &Ui, target: Option<Target>, r: Rect, clip: Rect, id: Id, sense: Sense) -> Option<Response> {
        let r = r.intersect(clip);
        if r.width() < 1.0 || r.height() < 1.0 {
            return None;
        }
        if let Some(t) = target {
            self.hits.push((t, r));
        }
        Some(ui.interact(r, id, sense))
    }

    /// Asks for `text` to show as a tooltip by `anchor` after the pointer has rested `delay` seconds.
    fn want_tip(&mut self, id: Id, text: String, anchor: Rect, delay: f64) {
        if !text.is_empty() {
            self.tip_want = Some((id, text, anchor, delay));
        }
    }

    // ---- the frame --------------------------------------------------------------------------------------------

    fn frame(&mut self, ui: &mut Ui) {
        let ctx = ui.ctx().clone();
        let now = ctx.input(|i| i.time);
        let focused = ctx.input(|i| i.viewport().focused.unwrap_or(true));
        if focused && !self.focused && !self.l.read_only {
            // options.ini may have been changed by hand meanwhile.
            self.l.reload();
        }
        self.focused = focused;
        // A prompt the launcher asked for. (After a question that a start waits for; what was being typed when that came
        // waits in its turn.)
        let waits = matches!(self.prompt, Some((Ask::ShaderHeap | Ask::PcWarnings, _)));
        if let Some(a) = self.l.ask.take_if(|_| !waits) {
            let start = match a {
                Ask::ProfileRename => self.l.profile.clone().unwrap_or_default(),
                Ask::Switch => "LARP_".to_owned(),
                Ask::OwnedDlc => self.l.owned_dlc().to_owned(),
                Ask::ProfileNew | Ask::ShaderHeap | Ask::PcWarnings => String::new(),
            };
            let before = self.prompt.replace((a, start));
            self.aside = before.filter(|_| a == Ask::ShaderHeap);
            self.prompted = now;
            self.popup = None;
            self.hold_keys();
        }
        // Interactive startup check for actionable "This PC" warnings (once per session, never in headless test modes).
        let opened = *self.opened.get_or_insert(now);
        if !self.startup_warn_checked && !self.l.no_spawn && self.shots.is_none() && self.check.is_none() {
            let nvidia = self.l.pc.as_ref().is_some_and(|pc| pc.nvidia.is_some());
            let heap_ready = !nvidia || self.l.heap != Heap::Unknown || now - opened >= 2.5;
            let vram_ready = self.l.dwm_vram != DwmVram::Unknown || now - opened >= 2.5;
            if self.l.pc.is_some() && heap_ready && vram_ready {
                self.startup_warn_checked = true;
                if self.prompt.is_none() {
                    let warnings = self.l.pc_warnings();
                    if !warnings.is_empty() {
                        self.startup_warnings = Some(warnings);
                        self.prompt = Some((Ask::PcWarnings, String::new()));
                        self.prompted = now;
                        self.popup = None;
                        self.hold_keys();
                    }
                }
            } else {
                ctx.request_repaint_after(std::time::Duration::from_millis(120));
            }
        }
        // What is done for the game (and live startup progress while it runs) says how far it is.
        if self.l.job.is_some() || self.l.playing {
            ctx.request_repaint_after(std::time::Duration::from_secs(1));
        }
        if let Some((_, until)) = self.confirm {
            if now > until {
                self.confirm = None;
            } else {
                ctx.request_repaint_after(std::time::Duration::from_secs_f64(until - now + 0.02));
            }
        }
        // While the game runs, what it was started with (for the Next start tags).
        if self.l.game_running && self.snapshot.is_none() {
            self.snapshot = Some(crate::ini::EXTRAS.iter().map(|e| (e.key, self.l.ini.get(e.key))).collect());
        } else if !self.l.game_running {
            self.snapshot = None;
        }
        self.hits.clear();
        self.tip_want = None;
        self.scrolled = false;
        self.pending_resize(&ctx);

        let full = ui.max_rect();
        // The left panel's ground: Kelvaroq's rail.
        ui.painter().rect_filled(full, CornerRadius::ZERO, col(SIDEBAR, 1.0));
        // The window fades in.
        let e = ease_out(((now - opened) / 0.25) as f32);
        if e < 1.0 {
            ctx.request_repaint();
        }
        let mut p = ui.painter().clone();
        p.multiply_opacity(e);

        let mut acts = Vec::new();
        self.keys(&ctx, now, &mut acts);
        // (Only now: a list that a key has opened opens where the last frame drew its row.)
        self.parts.clear();
        self.kb_a = self.anim.unit(&ctx, Id::unique("kb-ring"), self.kb_show && self.kb.is_some(), 22.0);
        self.main_surface(ui, &p, full, now, &mut acts);
        self.grips(ui, full);
        self.popup_ui(&ctx, &mut acts, now);
        if self.prompt.is_some() {
            self.tip_want = None;
        }
        self.prompt_ui(&ctx, now);
        self.tooltip(&ctx, now);
        self.toast(&ctx, now);
        self.apply(acts, &ctx, now);
    }

    /// A question with nothing to type, over all of the window but its title bar: what is behind it waits for the answer. Enter
    /// or the second button is Yes, Esc or the first one No.
    fn question_ui(&mut self, ctx: &egui::Context, ask: Ask, now: f64) {
        let (title, text, answers) = self.l.question(ask);
        let screen = ctx.content_rect();
        let screen = Rect::from_min_max(pos2(screen.left(), screen.top() + TOOLBAR), screen.max);
        let mut done: Option<bool> = None;
        egui::Area::new(Id::unique("question")).order(Order::Foreground).fixed_pos(screen.min).show(ctx, |ui| {
            let (all, _) = ui.allocate_exact_size(screen.size(), Sense::click());
            let p = ui.painter().clone();
            p.rect_filled(all, CornerRadius::ZERO, col(SIDEBAR, 0.72));
            let (w, pad) = (460.0, 24.0);
            let body = theme::wrapped(&p, &text, T_BASE, ink(FG_SECONDARY), w - 2.0 * pad, 19.0);
            let r = Rect::from_center_size(all.center(), vec2(w, 2.0 * pad + 36.0 + body.size().y + 20.0 + 36.0));
            let r = Rect::from_min_size(pos2(r.left().round(), r.top().round()), r.size());
            theme::shadow(&p, r, 10.0, 32.0, 0.45);
            theme::panel(&p, r, CUT_CARD, col(MENU, 1.0), BORDER_HEAVY);
            theme::tab(&p, r.left(), r.top());
            theme::text(&p, r.left() + pad, r.top() + pad + 10.0, Align::Min, title, T_LG, true, ink(FG));
            p.galley(pos2(r.left() + pad, r.top() + pad + 36.0), body, ink(FG_SECONDARY));
            let mut right = r.right() - pad;
            for (yes, label) in [(true, answers[1]), (false, answers[0])] {
                let size = vec2(theme::measure(&p, label, T_BASE, true) + 36.0, 36.0);
                let br = Rect::from_min_size(pos2(right - size.x, r.bottom() - pad - size.y), size);
                right = br.left() - 10.0;
                let id = Id::unique(("answer", yes));
                let resp = ui.interact(br, id, Sense::click()).on_hover_cursor(CursorIcon::PointingHand);
                let hot = self.anim.unit(ui.ctx(), id.with("h"), resp.hovered(), 22.0);
                let down = resp.is_pointer_button_down_on();
                let ink = if yes { theme::play_face(&p, br, hot, down, true) } else { theme::button_face(&p, br, Tint::Secondary, hot, down, true) };
                theme::text(&p, br.center().x, br.center().y, Align::Center, label, T_BASE, true, ink);
                if resp.clicked() {
                    done = Some(yes);
                }
            }
        });
        // (The question may have come in front of a window that the player is typing in: at first no key counts.)
        if now - self.prompted < QUESTION_KEYS {
            self.hold_keys();
        }
        let Some(yes) = done.or(self.answer.take()) else {
            self.prompt = Some((ask, String::new()));
            return;
        };
        self.prompt = self.aside.take();
        self.prompt_gone();
        if yes {
            self.l.prompt_done(ask, "");
        } else {
            self.l.prompt_left(ask);
        }
        ctx.request_repaint();
    }

    /// Startup modal summarizing actionable "This PC" warnings with 1-click fix.
    fn pc_warnings_ui(&mut self, ctx: &egui::Context, now: f64) {
        let Some(warnings) = self.startup_warnings.clone() else {
            self.prompt = self.aside.take();
            self.prompt_gone();
            return;
        };
        #[derive(Clone, Copy)]
        enum Choice {
            FixHeap,
            FixVram,
            OpenPc,
            Dismiss,
        }
        let screen = ctx.content_rect();
        let screen = Rect::from_min_max(pos2(screen.left(), screen.top() + TOOLBAR), screen.max);
        let mut chosen: Option<Choice> = None;
        egui::Area::new(Id::unique("pc-warnings")).order(Order::Foreground).fixed_pos(screen.min).show(ctx, |ui| {
            let (all, _) = ui.allocate_exact_size(screen.size(), Sense::click());
            let p = ui.painter().clone();
            p.rect_filled(all, CornerRadius::ZERO, col(SIDEBAR, 0.72));
            let (w, pad) = (510.0, 24.0);
            let bullet_w = w - 2.0 * pad - 16.0;
            let galleys: Vec<_> = warnings
                .items
                .iter()
                .map(|line| theme::wrapped(&p, line, T_BASE, ink(FG_SECONDARY), bullet_w, 19.0))
                .collect();
            let list_h: f32 = galleys.iter().map(|g| g.size().y + 8.0).sum();
            let total_h = 2.0 * pad + 38.0 + list_h + 16.0 + 36.0;
            let r = Rect::from_center_size(all.center(), vec2(w, total_h));
            let r = Rect::from_min_size(pos2(r.left().round(), r.top().round()), r.size());
            theme::shadow(&p, r, 10.0, 32.0, 0.45);
            theme::panel(&p, r, CUT_CARD, col(MENU, 1.0), BORDER_HEAVY);
            theme::tab(&p, r.left(), r.top());
            theme::glyph(&p, Glyph::Warning, pos2(r.left() + pad + 8.0, r.top() + pad + 10.0), 16.0, col(WARNING, 1.0), self.icons);
            theme::text(&p, r.left() + pad + 24.0, r.top() + pad + 10.0, Align::Min, "This PC \u{2014} Action Recommended", T_LG, true, ink(FG));
            let mut cy = r.top() + pad + 38.0;
            for g in galleys {
                let h = g.size().y;
                p.rect_filled(Rect::from_min_size(pos2(r.left() + pad + 2.0, cy + 7.0), vec2(5.0, 5.0)), CornerRadius::ZERO, col(WARNING, 1.0));
                p.galley(pos2(r.left() + pad + 16.0, cy), g, ink(FG_SECONDARY));
                cy += h + 8.0;
            }
            let buttons: Vec<(Choice, &'static str, bool, Tint)> = if warnings.heap_low {
                vec![
                    (Choice::FixHeap, "Raise Shader Heap", true, Tint::Secondary),
                    (Choice::OpenPc, "Open This PC", false, Tint::Secondary),
                    (Choice::Dismiss, "Dismiss", false, Tint::Ghost),
                ]
            } else if warnings.dwm_vram_high {
                vec![
                    (Choice::FixVram, "Free Stuck VRAM", true, Tint::Secondary),
                    (Choice::OpenPc, "Open This PC", false, Tint::Secondary),
                    (Choice::Dismiss, "Dismiss", false, Tint::Ghost),
                ]
            } else {
                vec![
                    (Choice::OpenPc, "Open This PC", true, Tint::Secondary),
                    (Choice::Dismiss, "Dismiss", false, Tint::Secondary),
                ]
            };
            let mut right = r.right() - pad;
            for (idx, (choice, label, primary, tint)) in buttons.into_iter().enumerate() {
                let size = vec2(theme::measure(&p, label, T_BASE, true) + 32.0, 36.0);
                let br = Rect::from_min_size(pos2(right - size.x, r.bottom() - pad - size.y), size);
                right = br.left() - 10.0;
                let id = Id::unique(("pc-warn-btn", idx));
                let resp = ui.interact(br, id, Sense::click()).on_hover_cursor(CursorIcon::PointingHand);
                let hot = self.anim.unit(ui.ctx(), id.with("h"), resp.hovered(), 22.0);
                let down = resp.is_pointer_button_down_on();
                let ink = if primary { theme::play_face(&p, br, hot, down, true) } else { theme::button_face(&p, br, tint, hot, down, true) };
                theme::text(&p, br.center().x, br.center().y, Align::Center, label, T_BASE, true, ink);
                if resp.clicked() {
                    chosen = Some(choice);
                }
            }
        });
        if now - self.prompted < QUESTION_KEYS {
            self.hold_keys();
        }
        let key_choice = self.answer.take().map(|yes| {
            if yes {
                if warnings.heap_low {
                    Choice::FixHeap
                } else if warnings.dwm_vram_high {
                    Choice::FixVram
                } else {
                    Choice::OpenPc
                }
            } else {
                Choice::Dismiss
            }
        });
        let Some(choice) = chosen.or(key_choice) else {
            self.prompt = Some((Ask::PcWarnings, String::new()));
            return;
        };
        self.startup_warnings = None;
        self.prompt = self.aside.take();
        self.prompt_gone();
        match choice {
            Choice::FixHeap => self.l.activate(Item::Heap),
            Choice::FixVram => self.l.activate(Item::FreeVram),
            Choice::OpenPc => self.set_page(page("THIS PC"), now),
            Choice::Dismiss => {}
        }
        ctx.request_repaint();
    }

    /// (The frame rate's box has lost egui's focus to what was over it: it takes it again.)
    fn prompt_gone(&mut self) {
        if let Some((_, _, focused)) = &mut self.typing {
            *focused = false;
        }
        self.hold_keys();
    }

    /// The window goes when the game begins, and comes back when that has ended or something is asked.
    fn comes_and_goes(&mut self, ctx: &egui::Context) {
        if std::mem::take(&mut self.l.minimise) {
            // (A frame rate that is only half typed would wait for the game's end, and the first click then would take it.)
            self.typing = None;
            ctx.send_viewport_cmd(ViewportCommand::Minimized(true));
        }
        if std::mem::take(&mut self.l.restore) {
            ctx.send_viewport_cmd(ViewportCommand::Minimized(false));
            ctx.send_viewport_cmd(ViewportCommand::Focus);
        }
    }

    /// Something that takes the keys has come or gone: the ones that are down now were meant for what was there before.
    fn hold_keys(&mut self) {
        self.held.clone_from(&self.down);
        self.answer = None;
    }

    /// The prompt (bandaid-enhance): a name or a switch typed; Enter or OK takes it, Esc or Cancel leaves it.
    fn prompt_ui(&mut self, ctx: &egui::Context, now: f64) {
        let Some((ask, mut text)) = self.prompt.take() else { return };
        let (title, line) = match ask {
            Ask::ShaderHeap => return self.question_ui(ctx, ask, now),
            Ask::PcWarnings => return self.pc_warnings_ui(ctx, now),
            Ask::ProfileNew => ("New preset", "The new preset's name:"),
            Ask::ProfileRename => ("Rename the preset", "Its new name:"),
            Ask::OwnedDlc => (
                "Add-ons you own",
                "Their Store IDs, with commas between them.\nNothing: no add-ons.",
            ),
            Ask::Switch => ("Another switch", "LARP_NAME=value (an empty value takes it away):"),
        };
        let mut done: Option<bool> = None;
        let key = self.answer.take();
        egui::Window::new(title)
            .collapsible(false)
            .resizable(false)
            .anchor(egui::Align2::CENTER_CENTER, egui::Vec2::ZERO)
            .show(ctx, |ui| {
                ui.label(line);
                // (Another field each time: egui keeps where the caret was in one.)
                let edit = ui.add(egui::TextEdit::singleline(&mut text).id_salt(self.prompted.to_bits()).desired_width(360.0));
                // (Not in every frame: egui would take the arrow keys for steps between the controls.)
                if !edit.has_focus() {
                    edit.request_focus();
                }
                let valid = ask != Ask::OwnedDlc || Launcher::valid_dlc_list(&text);
                if !valid {
                    ui.colored_label(ui.visuals().error_fg_color, "An ID has letters and digits; commas stand between them.");
                }
                done = key.filter(|yes| valid || !yes);
                ui.horizontal(|ui| {
                    if ui.add_enabled(valid, egui::Button::new("OK")).clicked() {
                        done = Some(true);
                    }
                    if ui.button("Cancel").clicked() {
                        done = Some(false);
                    }
                });
            });
        let Some(yes) = done else {
            self.prompt = Some((ask, text));
            return;
        };
        self.prompt_gone();
        if yes {
            self.l.prompt_done(ask, &text);
        }
        ctx.request_repaint();
    }

    fn apply(&mut self, acts: Vec<Act>, ctx: &egui::Context, now: f64) {
        for a in acts {
            // The mouse moves the keyboard's place to what it used (its ring stays hidden till a key).
            if !self.kb_show {
                self.mouse_focus(&a);
            }
            // A value changed slides in from the side it came from.
            let before = |l: &Launcher, item: Item| l.at(item);
            match a {
                Act::Page(p) => self.set_page(p, now),
                Act::Choose(item, at) => {
                    let was = before(&self.l, item);
                    self.l.choose(item, at);
                    self.popup = None;
                    if let Some(w) = was.filter(|w| *w != at) {
                        self.value_anim.insert(Line::Item(item), (now, if at > w { 1.0 } else { -1.0 }));
                    }
                }
                Act::Step(item, d) => {
                    self.l.step(item, d);
                    self.value_anim.insert(Line::Item(item), (now, d.signum() as f32));
                }
                Act::Reset(item) => {
                    let was = before(&self.l, item);
                    self.l.reset(item);
                    let after = before(&self.l, item);
                    if let (Some(w), Some(a)) = (was, after) {
                        if w != a {
                            self.value_anim.insert(Line::Item(item), (now, if a > w { 1.0 } else { -1.0 }));
                        }
                    }
                }
                Act::Activate(item) => self.l.activate(item),
                Act::FolderMode(i, f) => self.l.folder_mode(i, f),
                Act::OpenFolder(i) => self.l.open_folder(i),
                Act::ResetPage(p) => {
                    if self.ask("page", now) {
                        let n = self.l.reset_page(p);
                        if !self.l.read_only {
                            self.l.set_note(format!("{}: {n} options back to their defaults.", title_case(PAGES[p].name)), Tone::Now);
                        }
                    }
                }
                Act::ResetAll => {
                    if self.ask("all", now) {
                        self.l.reset_all();
                    }
                }
                Act::TypeRate(item) => {
                    let now = Some(self.l.now(item)).filter(|now| now.parse::<u32>().is_ok_and(|n| n < crate::game::FPS_MAX));
                    self.typing = Some((item, now.unwrap_or_default(), false));
                    self.typing_done = None;
                    self.hold_keys();
                }
                Act::Rate(item, text) => {
                    self.l.type_rate(&text);
                    self.value_anim.insert(Line::Item(item), (now, 1.0));
                }
                Act::OpenList(item, anchor) => {
                    if self.popup.as_ref().is_some_and(|p| p.item == item) {
                        self.popup = None;
                    } else {
                        let (n, at) = match self.l.row(item).control {
                            Control::Choice { values, at, .. } => (values.len(), at),
                            _ => (0, 0),
                        };
                        let list_h = n as f32 * MENU_ITEM;
                        let vis_h = list_h.min(MENU_MAX_H - 34.0);
                        let scroll = (at as f32 * MENU_ITEM - (vis_h - MENU_ITEM) * 0.5).clamp(0.0, (list_h - vis_h).max(0.0));
                        self.anim.set(Id::unique("popup-scroll"), scroll);
                        let hl = self.kb_show.then_some(at);
                        self.popup = Some(Popup { item, hl, anchor, opened: now, scroll, rect: Rect::NOTHING });
                        self.tip = None;
                    }
                }
                Act::ClosePopup => self.popup = None,
                Act::OpenUrl(url) => {
                    if !self.l.open_url(url) {
                        self.l.set_note("Could not open link in browser.", Tone::Fixed);
                    }
                }
                Act::Minimise => ctx.send_viewport_cmd(ViewportCommand::Minimized(true)),
                Act::Maximise => {
                    let maxed = ctx.input(|i| i.viewport().maximized.unwrap_or(false));
                    ctx.send_viewport_cmd(ViewportCommand::Maximized(!maxed));
                }
                Act::Close => ctx.send_viewport_cmd(ViewportCommand::Close),
            }
        }
    }

    // ---- the keyboard: the launcher's keys, on this layout ------------------------------------
    //
    // Up and Down move from row to row (in the left panel: from page to page), Left and Right change a row's value
    // (or move between a row's buttons; Left from a row's first button goes to the left panel, Right from the
    // panel into the page), Enter or Space turns a switch, steps a choice, opens a select's list or presses a
    // button; Tab and Shift+Tab go through every control; Esc closes a list, else goes back to the left panel;
    // Backspace or Delete sets a row back to its default (the mouse's right click); Ctrl+Tab and Ctrl+PageDown go to
    // the next page, Ctrl+Shift+Tab and Ctrl+PageUp to the one before; Ctrl+Plus, Ctrl+Minus and Ctrl+0 zoom.

    /// A page's keyboard stops, top to bottom.
    fn stops(&self, page: usize) -> Vec<Stop> {
        let mut v = Vec::new();
        if self.has_reset(page) {
            v.push(Stop::ResetPage);
        }
        if PAGES[page].name == "PLAY" {
            v.push(Stop::Hero);
        }
        for g in self.groups(page) {
            v.extend(g.lines.into_iter().map(Stop::Row));
        }
        v
    }

    fn has_reset(&self, page: usize) -> bool {
        !MADE.contains(&PAGES[page].name) && PAGES[page].items().any(|it| matches!(self.l.row(it).control, Control::Choice { .. }))
    }

    /// How many controls a stop has, left to right.
    fn part_count(stop: Stop) -> usize {
        match stop {
            Stop::Hero => 2,
            Stop::Row(Line::Item(Item::Folder(_))) => 3,
            _ => 1,
        }
    }

    /// The control the keyboard lands on in a stop: Play on the start card, else the first.
    fn first_part(stop: Stop) -> usize {
        if stop == Stop::Hero { 1 } else { 0 }
    }

    fn enter_page(&mut self, last: bool) {
        let stops = self.stops(self.page);
        let s = if last { stops.last() } else { stops.first() };
        self.kb = Some(match s {
            Some(&s) => Focus::Page(s, if last { Self::part_count(s) - 1 } else { Self::first_part(s) }),
            None => Focus::Side,
        });
        self.kb_reveal = true;
    }

    fn go(&mut self, stop: Stop, part: usize) {
        self.kb = Some(Focus::Page(stop, part));
        self.kb_reveal = true;
    }

    fn keys(&mut self, ctx: &egui::Context, now: f64, acts: &mut Vec<Act>) {
        use egui::Key as K;
        // (a prompt's text field takes the keyboard)
        if self.prompt.is_some() {
            self.keys.clear();
            return;
        }
        for (k, shift, ctrl) in std::mem::take(&mut self.keys) {
            if ctrl {
                match k {
                    K::Tab | K::PageDown | K::PageUp => {
                        let d = if k == K::PageUp || (k == K::Tab && shift) { -1 } else { 1 };
                        self.set_page(nav_step(self.page, d), now);
                        self.enter_page(false);
                        self.kb_show = true;
                    }
                    K::Plus | K::Equals => self.zoom(ctx, self.zoom_user + 0.1),
                    K::Minus => self.zoom(ctx, self.zoom_user - 0.1),
                    K::Num0 => self.zoom(ctx, 1.0),
                    _ => {}
                }
                continue;
            }
            self.kb_show = true;
            // An open list takes the keys.
            if let Some(pop) = &self.popup {
                let item = pop.item;
                let (n, at) = match self.l.row(item).control {
                    Control::Choice { values, at, .. } => (values.len(), at),
                    _ => (0, 0),
                };
                let mut hl = pop.hl.unwrap_or(at);
                match k {
                    K::ArrowUp => hl = hl.saturating_sub(1),
                    K::ArrowDown => hl = (hl + 1).min(n.saturating_sub(1)),
                    K::Home | K::PageUp => hl = 0,
                    K::End | K::PageDown => hl = n.saturating_sub(1),
                    K::Enter | K::Space => acts.push(Act::Choose(item, hl)),
                    K::Escape | K::Tab => acts.push(Act::ClosePopup),
                    _ => {}
                }
                if let Some(pop) = &mut self.popup {
                    pop.hl = Some(hl);
                    let vis_h = (n as f32 * MENU_ITEM).min(MENU_MAX_H - 26.0 - 8.0);
                    let top = hl as f32 * MENU_ITEM;
                    if top < pop.scroll {
                        pop.scroll = top;
                    } else if top + MENU_ITEM > pop.scroll + vis_h {
                        pop.scroll = top + MENU_ITEM - vis_h;
                    }
                }
                continue;
            }
            let stops = self.stops(self.page);
            let focus = match self.kb {
                Some(Focus::Page(s, p)) if stops.contains(&s) => Focus::Page(s, p),
                Some(Focus::Side) => Focus::Side,
                // The first key (or one after the page changed under it) puts the keyboard on the page's tab.
                _ => {
                    self.kb = Some(Focus::Side);
                    continue;
                }
            };
            match focus {
                Focus::Side => match k {
                    K::ArrowLeft | K::ArrowUp if nav_order().first() != Some(&self.page) => self.set_page(nav_step(self.page, -1), now),
                    K::ArrowRight if nav_order().last() != Some(&self.page) => self.set_page(nav_step(self.page, 1), now),
                    K::ArrowDown | K::Enter | K::Space => self.enter_page(false),
                    K::Tab => self.enter_page(shift),
                    _ => {}
                },
                Focus::Page(stop, part) => {
                    let si = stops.iter().position(|s| *s == stop).unwrap_or(0);
                    let n = Self::part_count(stop);
                    match k {
                        K::ArrowUp => {
                            if si > 0 {
                                self.go(stops[si - 1], Self::first_part(stops[si - 1]));
                            } else {
                                self.kb = Some(Focus::Side);
                            }
                        }
                        K::ArrowDown => {
                            if si + 1 < stops.len() {
                                self.go(stops[si + 1], Self::first_part(stops[si + 1]));
                            }
                        }
                        K::Tab if !shift => {
                            if part + 1 < n {
                                self.go(stop, part + 1);
                            } else if si + 1 < stops.len() {
                                self.go(stops[si + 1], 0);
                            } else {
                                self.kb = Some(Focus::Side);
                            }
                        }
                        K::Tab => {
                            if part > 0 {
                                self.go(stop, part - 1);
                            } else if si > 0 {
                                self.go(stops[si - 1], Self::part_count(stops[si - 1]) - 1);
                            } else {
                                self.kb = Some(Focus::Side);
                            }
                        }
                        K::ArrowLeft | K::ArrowRight => {
                            let right = k == K::ArrowRight;
                            if n > 1 {
                                if right {
                                    if part + 1 < n {
                                        self.go(stop, part + 1);
                                    }
                                } else if part > 0 {
                                    self.go(stop, part - 1);
                                } else {
                                    self.kb = Some(Focus::Side);
                                }
                            } else {
                                match self.key_step(stop, right) {
                                    Some(a) => acts.extend(a),
                                    None if !right => self.kb = Some(Focus::Side),
                                    None => {}
                                }
                            }
                        }
                        K::Enter | K::Space => {
                            acts.extend(self.key_press(stop, part));
                            self.kb_reveal = true;
                        }
                        K::Backspace | K::Delete => {
                            if let Stop::Row(line @ Line::Item(it)) = stop {
                                if self.shown(line).can_default {
                                    acts.push(Act::Reset(it));
                                }
                            }
                        }
                        K::Escape => self.kb = Some(Focus::Side),
                        _ => {}
                    }
                }
            }
        }
    }

    /// Left or Right on a row with a value: its next value that way (none at the end); None for a row without one.
    fn key_step(&self, stop: Stop, right: bool) -> Option<Option<Act>> {
        let Stop::Row(Line::Item(it)) = stop else { return None };
        match self.l.row(it).control {
            Control::Toggle(on) => Some((on != right).then_some(Act::Step(it, 1))),
            Control::Choice { values, at, style, .. } => {
                let want = match style {
                    Style::Switch { on } => {
                        if right { on } else if on == 0 { 1 } else { 0 }
                    }
                    _ => {
                        if right { (at + 1).min(values.len().saturating_sub(1)) } else { at.saturating_sub(1) }
                    }
                };
                Some((want != at && want < values.len()).then_some(Act::Choose(it, want)))
            }
            _ => None,
        }
    }

    /// Enter or Space on a stop's control: what its click does.
    fn key_press(&self, stop: Stop, part: usize) -> Option<Act> {
        match stop {
            Stop::ResetPage => Some(Act::ResetPage(self.page)),
            Stop::Hero => {
                let usable = self.l.ready().is_ok() && !self.l.playing;
                usable.then_some(Act::Activate(self.hero_items()[part.min(1)]))
            }
            Stop::Row(Line::ResetAll) => Some(Act::ResetAll),
            Stop::Row(Line::Item(it)) => match self.l.row(it).control {
                Control::Toggle(_) => Some(Act::Step(it, 1)),
                Control::Choice { style: Style::Rate, .. } => Some(Act::TypeRate(it)),
                Control::Choice { style, .. } => match self.parts.get(&stop) {
                    Some((parts, true)) => parts.first().map(|&anchor| Act::OpenList(it, anchor)),
                    // (Scrolled away: its row comes back first.)
                    None if matches!(style, Style::Dropdown) => None,
                    _ => Some(Act::Step(it, 1)),
                },
                Control::Folder { i, word, .. } => Some(match part {
                    0 => Act::FolderMode(i, word),
                    1 => Act::Activate(Item::Folder(i)),
                    _ => Act::OpenFolder(i),
                }),
                Control::Action(_) => Some(Act::Activate(it)),
                Control::Info => None,
            },
        }
    }

    /// The keyboard's place follows the mouse's last use.
    fn mouse_focus(&mut self, a: &Act) {
        let row = |it: Item, part: usize| Some(Focus::Page(Stop::Row(Line::Item(it)), part));
        let f = match *a {
            Act::Page(_) => Some(Focus::Side),
            Act::Activate(it @ (Item::PlayX | Item::PlayS)) => Some(Focus::Page(Stop::Hero, usize::from(it == self.l.play_item()))),
            Act::FolderMode(i, _) => row(Item::Folder(i), 0),
            Act::Activate(Item::Folder(i)) => row(Item::Folder(i), 1),
            Act::OpenFolder(i) => row(Item::Folder(i), 2),
            Act::Choose(it, _) | Act::Step(it, _) | Act::Reset(it) | Act::Activate(it) | Act::OpenList(it, _) | Act::TypeRate(it) | Act::Rate(it, _) => row(it, 0),
            Act::ResetPage(_) => Some(Focus::Page(Stop::ResetPage, 0)),
            Act::ResetAll => Some(Focus::Page(Stop::Row(Line::ResetAll), 0)),
            _ => None,
        };
        if f.is_some() {
            self.kb = f;
        }
    }

    /// A stop's controls as drawn: kept for the keyboard, and its ring on the one the keyboard is on.
    fn mark(&mut self, p: &Painter, stop: Stop, parts: Vec<Rect>, list: bool) {
        if let Some(Focus::Page(s, k)) = self.kb {
            if s == stop {
                if let Some(r) = parts.get(k) {
                    theme::focus_ring(p, *r, self.kb_a);
                }
            }
        }
        self.parts.insert(stop, (parts, list));
    }

    /// The player's zoom (60% to 200%, and no more than lets the smallest window fit the screen); the window grows
    /// or shrinks with it.
    fn zoom(&mut self, ctx: &egui::Context, z: f32) {
        let mut top = 2.0f32;
        if let Some((w, h)) = crate::sys::work_area() {
            let s = crate::sys::system_scale();
            top = top.min((w as f32 / s * 0.96 / (MIN_W * self.zoom_base)).min(h as f32 / s * 0.96 / (MIN_H * self.zoom_base)));
        }
        let z = ((z * 10.0).round() / 10.0).clamp(0.6, top.max(0.6));
        if (z - self.zoom_user).abs() < 0.01 {
            return;
        }
        let size = ctx.input(|i| i.viewport().inner_rect.map(|r| r.size()));
        self.zoom_user = z;
        ctx.set_zoom_factor(self.zoom_base * z);
        self.resize_to = Some((size, self.zoom_base * z));
        self.l.set_note(format!("Zoom {:.0}% (Ctrl+Plus, Ctrl+Minus, Ctrl+0)", z * 100.0), Tone::Dim);
    }

    /// Once a new zoom is in: the window's least size again, and its size kept as a share of the screen.
    fn pending_resize(&mut self, ctx: &egui::Context) {
        let Some((size, want)) = self.resize_to else { return };
        if (ctx.zoom_factor() - want).abs() > 1e-4 {
            return;
        }
        self.resize_to = None;
        ctx.send_viewport_cmd(ViewportCommand::MinInnerSize(vec2(MIN_W, MIN_H)));
        let maxed = ctx.input(|i| i.viewport().maximized.unwrap_or(false));
        if let (Some(mut s), false) = (size, maxed) {
            // The old size in points is the same share of the screen at the new zoom.
            if let Some((w, h)) = crate::sys::work_area() {
                let sc = crate::sys::system_scale();
                s.x = s.x.min(w as f32 / sc * 0.96 / want);
                s.y = s.y.min(h as f32 / sc * 0.96 / want);
            }
            ctx.send_viewport_cmd(ViewportCommand::InnerSize(s.max(vec2(MIN_W, MIN_H))));
        }
    }

    /// The window's edges and corners: drag them to resize it (the window has no frame of its own), with the
    /// resize pointers; not while it is maximised.
    fn grips(&mut self, ui: &Ui, full: Rect) {
        let ctx = ui.ctx().clone();
        if ctx.input(|i| i.viewport().maximized.unwrap_or(false) || i.viewport().fullscreen.unwrap_or(false)) {
            return;
        }
        use egui::ResizeDirection as D;
        let (l, t, r, b) = (full.left(), full.top(), full.right(), full.bottom());
        let (e, c) = (GRIP, GRIP_CORNER);
        let zones = [
            (D::NorthWest, Rect::from_min_max(pos2(l, t), pos2(l + c, t + e)), CursorIcon::ResizeNwSe),
            (D::NorthWest, Rect::from_min_max(pos2(l, t), pos2(l + e, t + c)), CursorIcon::ResizeNwSe),
            (D::NorthEast, Rect::from_min_max(pos2(r - c, t), pos2(r, t + e)), CursorIcon::ResizeNeSw),
            (D::NorthEast, Rect::from_min_max(pos2(r - e, t), pos2(r, t + c)), CursorIcon::ResizeNeSw),
            (D::SouthWest, Rect::from_min_max(pos2(l, b - e), pos2(l + c, b)), CursorIcon::ResizeNeSw),
            (D::SouthWest, Rect::from_min_max(pos2(l, b - c), pos2(l + e, b)), CursorIcon::ResizeNeSw),
            (D::SouthEast, Rect::from_min_max(pos2(r - c, b - e), pos2(r, b)), CursorIcon::ResizeNwSe),
            (D::SouthEast, Rect::from_min_max(pos2(r - e, b - c), pos2(r, b)), CursorIcon::ResizeNwSe),
            (D::North, Rect::from_min_max(pos2(l + c, t), pos2(r - c, t + e)), CursorIcon::ResizeVertical),
            (D::South, Rect::from_min_max(pos2(l + c, b - e), pos2(r - c, b)), CursorIcon::ResizeVertical),
            (D::West, Rect::from_min_max(pos2(l, t + c), pos2(l + e, b - c)), CursorIcon::ResizeHorizontal),
            (D::East, Rect::from_min_max(pos2(r - e, t + c), pos2(r, b - c)), CursorIcon::ResizeHorizontal),
        ];
        for (k, (dir, rect, cursor)) in zones.into_iter().enumerate() {
            let resp = ui.interact(rect, Id::unique(("grip", k)), Sense::drag());
            if resp.contains_pointer() || resp.dragged() {
                ctx.set_cursor_icon(cursor);
            }
            if resp.drag_started() {
                ctx.send_viewport_cmd(ViewportCommand::BeginResize(dir));
            }
        }
    }

    /// A button that asks twice: true on the second click within three seconds.
    fn ask(&mut self, what: &'static str, now: f64) -> bool {
        if self.confirm.is_some_and(|c| c.0 == what && now <= c.1) {
            self.confirm = None;
            true
        } else {
            self.confirm = Some((what, now + 3.0));
            false
        }
    }

    // ---- the top chrome: Row 1 (brand, status, Play, links, caption) + Row 2 (horizontal tabs) + footer ---------

    /// Something worth knowing before playing: the game running, what is done for it, why Play cannot start. Nothing when
    /// all is ready.
    fn status(&self) -> Option<(String, Tone)> {
        if self.l.playing {
            return Some(("Game running: changes are for its next start".into(), Tone::Later));
        }
        if let Some(doing) = self.l.doing() {
            return Some((doing, Tone::Later));
        }
        if let Some(trouble) = &self.l.trouble {
            return Some((trouble.clone(), Tone::Fixed));
        }
        if let Err(e) = self.l.ready() {
            return Some((crate::launcher::capital(&e), Tone::Fixed));
        }
        None
    }

    // ---- the main surface: full-width canvas, top toolbar, horizontal tab bar, page, and footer -----------------

    fn main_surface(&mut self, ui: &mut Ui, p: &Painter, full: Rect, now: f64, acts: &mut Vec<Act>) {
        let ctx = ui.ctx().clone();
        let bar = Rect::from_min_max(full.min, pos2(full.right(), full.top() + TOOLBAR));
        let tab_bar = Rect::from_min_max(pos2(full.left(), bar.bottom()), pos2(full.right(), bar.bottom() + TAB_BAR));
        let footer = Rect::from_min_max(pos2(full.left(), full.bottom() - FOOTER_H), full.max);
        let view = Rect::from_min_max(pos2(full.left(), tab_bar.bottom()), pos2(full.right(), footer.top()));
        self.main_rect = view;

        // The full-width main canvas: obsidian-slate base with sky glows and FUNK's calligraphic teal ribbon.
        let live_anim = !self.l.no_spawn && self.shots.is_none() && self.check.is_none();
        let anim_t = if live_anim { now as f32 } else { 0.0 };
        if live_anim {
            ctx.request_repaint_after(std::time::Duration::from_millis(33));
        }
        p.rect_filled(full, CornerRadius::ZERO, col(SURFACE, 1.0));
        let surface_p = p.with_clip_rect(view.intersect(p.clip_rect()));
        theme::sky(&surface_p, view);
        crate::sauce::paint_ribbon_bg(&surface_p, view, anim_t);

        self.page_view(ui, p, view, now, acts);
        self.top_bar(ui, p, bar, now, acts);
        self.tab_bar(ui, p, tab_bar, acts);
        self.footer(p, footer);
    }

    /// Top Bar Row 1 (`TOOLBAR = 40px`): draggable window chrome with brand mark on the left, and status pill,
    /// quick Play button (off the Play page), community links, and window caption buttons on the right.
    fn top_bar(&mut self, ui: &mut Ui, p: &Painter, bar: Rect, now: f64, acts: &mut Vec<Act>) {
        let ctx = ui.ctx().clone();
        let mid = bar.center().y;
        p.rect_filled(bar, CornerRadius::ZERO, col(SIDEBAR, 1.0));
        p.rect_filled(Rect::from_min_max(pos2(bar.left(), bar.bottom() - 1.0), bar.max), CornerRadius::ZERO, white(0.05));

        // Dragging empty chrome moves the window; double-clicking maximises.
        let drag = ui.interact(bar, Id::unique("main-drag"), Sense::click_and_drag());
        if drag.drag_started() {
            ctx.send_viewport_cmd(ViewportCommand::StartDrag);
        }
        if drag.double_clicked() {
            acts.push(Act::Maximise);
        }
        self.hits.push((Target::Toolbar, Rect::from_min_max(pos2(bar.left() + 180.0, bar.top() + 6.0), pos2(bar.left() + 260.0, bar.bottom() - 6.0))));

        // Left: 3-bar slanted FUNK brand mark + "FUNK 3" bold title.
        crate::sauce::paint_brand_mark(p, Rect::from_center_size(pos2(bar.left() + 16.0 + 13.0, mid), vec2(26.0, 22.0)));
        let title_r = theme::text(p, bar.left() + 16.0 + 26.0 + 10.0, mid, Align::Min, "FUNK 3", T_BASE + 1.5, true, white(FG));
        let mut left_end = title_r.right() + 14.0;
        let sc = self.anim.follow(&ctx, Id::unique(("scroll", self.page)), self.scroll[self.page], 18.0, 0.3);
        let ta = ((sc - 40.0) / 30.0).clamp(0.0, 1.0);
        if ta > 0.0 {
            let sub = format!("\u{00b7}  {}", title_case(PAGES[self.page].name));
            let sr = theme::text(p, left_end, mid, Align::Min, &sub, T_SM, false, ink(FG_SECONDARY).gamma_multiply(ta));
            left_end = sr.right() + 14.0;
        }

        // Far right: window caption buttons (Minimise / Maximise / Close).
        let mut right = bar.right();
        let maxed = ctx.input(|i| i.viewport().maximized.unwrap_or(false));
        let size_glyph = if maxed { Glyph::Restore } else { Glyph::Maximise };
        for (target, glyph, act) in [(Target::Close, Glyph::Close, Act::Close), (Target::Maximise, size_glyph, Act::Maximise), (Target::Minimise, Glyph::Minimise, Act::Minimise)] {
            let r = Rect::from_min_max(pos2(right - CAPTION_W, bar.top()), pos2(right, bar.bottom() - 1.0));
            let id = Id::unique(("caption", format!("{target:?}")));
            if let Some(resp) = self.hit(ui, Some(target), r, bar, id, Sense::click()) {
                let hot = self.anim.unit(&ctx, id.with("h"), resp.hovered(), 26.0);
                let down = resp.is_pointer_button_down_on();
                if hot > 0.0 {
                    let fill = if target == Target::Close {
                        Color32::from_rgba_unmultiplied(196, 43, 28, (255.0 * hot * if down { 0.85 } else { 1.0 }) as u8)
                    } else {
                        white((0.06 + if down { 0.04 } else { 0.0 }) * hot)
                    };
                    p.rect_filled(r, CornerRadius::ZERO, fill);
                }
                theme::glyph(p, glyph, r.center(), 10.0, ink(FG_SECONDARY + (FG - FG_SECONDARY) * hot), self.icons);
                if resp.clicked() {
                    acts.push(act);
                }
                if resp.hovered() {
                    let tip = match target {
                        Target::Close => "Close",
                        Target::Maximise if maxed => "Restore down",
                        Target::Maximise => "Maximise",
                        _ => "Minimise",
                    };
                    self.want_tip(id.with("tip"), tip.into(), r, 0.6);
                }
            }
            right -= CAPTION_W;
        }
        p.rect_filled(Rect::from_center_size(pos2(right - 6.0, mid), vec2(1.0, 16.0)), CornerRadius::ZERO, white(BORDER));
        right -= 18.0;

        // Subtle Discord · GitHub · Ko-fi links just left of the caption divider.
        let sep_w = theme::measure(p, " \u{00b7} ", T_XS, false);
        let link_ws: [f32; 3] = [
            theme::measure(p, COMMUNITY[0].0, T_XS, false),
            theme::measure(p, COMMUNITY[1].0, T_XS, false),
            theme::measure(p, COMMUNITY[2].0, T_XS, false),
        ];
        let links_total = link_ws.iter().sum::<f32>() + sep_w * (COMMUNITY.len() - 1) as f32;
        let mut lx = right - links_total;
        let links_left = lx;
        for (i, &(label, url)) in COMMUNITY.iter().enumerate() {
            if i > 0 {
                theme::text(p, lx, mid, Align::Min, " \u{00b7} ", T_XS, false, ink(FG_TERTIARY));
                lx += sep_w;
            }
            let tw = link_ws[i];
            let lr = Rect::from_min_max(pos2(lx, mid - 10.0), pos2(lx + tw, mid + 10.0));
            let id = Id::unique(("community", i));
            let mut hot = 0.0;
            if let Some(resp) = self.hit(ui, None, lr.expand2(vec2(2.0, 2.0)), bar, id, Sense::click()) {
                let resp = resp.on_hover_cursor(CursorIcon::PointingHand);
                hot = self.anim.unit(&ctx, id.with("h"), resp.hovered(), 22.0);
                if resp.clicked() {
                    acts.push(Act::OpenUrl(url));
                }
                if resp.hovered() {
                    self.want_tip(id.with("tip"), url.to_owned(), lr, 0.4);
                }
            }
            let link_ink = lerp_color(ink(FG_TERTIARY), col(ACCENT, 1.0), hot);
            theme::text(p, lx, mid, Align::Min, label, T_XS, false, link_ink);
            lx += tw;
        }
        right = links_left - 16.0;

        // Quick "Play" button when not on the Play page.
        if PAGES[self.page].name != "PLAY" {
            let usable = self.l.ready().is_ok() && !self.l.playing;
            let item = self.l.play_item();
            let bh = 26.0;
            let w = 12.0 + 10.0 + 7.0 + theme::measure(p, "Play", T_SM, true) + 14.0;
            let r = Rect::from_min_size(pos2(right - w, mid - bh * 0.5), vec2(w, bh));
            let id = Id::unique("bar-play");
            if let Some(resp) = self.hit(ui, None, r, bar, id, Sense::click()) {
                let resp = if usable { resp.on_hover_cursor(CursorIcon::PointingHand) } else { resp.on_hover_cursor(CursorIcon::NotAllowed) };
                let hot = self.anim.unit(&ctx, id.with("h"), resp.hovered() && usable, 22.0);
                let down = resp.is_pointer_button_down_on() && usable;
                let ink = theme::button_face(p, r, Tint::Secondary, hot, down, usable);
                theme::play_mark(p, pos2(r.left() + 12.0 + 5.0, r.center().y), 9.5, if usable { col(ACCENT, 1.0) } else { ink });
                theme::text(p, r.left() + 12.0 + 10.0 + 7.0, r.center().y, Align::Min, "Play", T_SM, true, ink);
                if resp.hovered() {
                    let row = self.l.row(item);
                    let text = if usable { row.about } else { format!("{}\n\n{}", row.about, row.effect) };
                    self.want_tip(id.with("tip"), text, r, TIP_DELAY);
                }
                if resp.clicked() && usable {
                    acts.push(Act::Activate(item));
                }
            }
            right = r.left() - 12.0;
        }

        // Running / status pill (when game is running, doing work, or something needs attention).
        if let Some((text, tone)) = self.status() {
            let ink = match tone {
                Tone::Later => col(SUCCESS, 1.0),
                _ => col(WARNING, 1.0),
            };
            let room = (right - left_end - 8.0).clamp(60.0, 260.0);
            let short = theme::fit(p, &text, theme::T_XS, false, room - 36.0);
            let w = theme::measure(p, &short, theme::T_XS, false) + 36.0;
            let r = Rect::from_min_max(pos2(right - w, mid - 12.0), pos2(right, mid + 12.0));
            if r.left() >= left_end {
                if let Some(resp) = self.hit(ui, None, r, bar, Id::unique("status-pill"), Sense::click()) {
                    let resp = resp.on_hover_cursor(CursorIcon::PointingHand);
                    let hot = self.anim.unit(&ctx, Id::unique("status-h"), resp.hovered(), 22.0);
                    let base = match tone {
                        Tone::Later => SUCCESS,
                        _ => WARNING,
                    };
                    p.rect_filled(r, CornerRadius::ZERO, col(base, STATUS_SOFT + 0.06 * hot));
                    if resp.clicked() {
                        acts.push(Act::Page(0));
                    }
                    if resp.hovered() {
                        self.want_tip(Id::unique("status-tip"), text.clone(), r, 0.3);
                    }
                }
                if matches!(tone, Tone::Later) {
                    ctx.request_repaint_after(std::time::Duration::from_millis(33));
                    let pulse = 0.6 + 0.4 * ((now * 3.0).sin() as f32 * 0.5 + 0.5);
                    p.rect_filled(Rect::from_center_size(pos2(r.left() + 13.0, r.center().y), vec2(7.0, 7.0)), CornerRadius::ZERO, col(SUCCESS, pulse));
                } else {
                    theme::glyph(p, Glyph::Warning, pos2(r.left() + 14.0, r.center().y), 12.0, ink, self.icons);
                }
                theme::text(p, r.left() + 26.0, r.center().y, Align::Min, &short, theme::T_XS, false, ink);
            }
        }
    }

    /// Top Bar Row 2 (`TAB_BAR = 38px`): horizontal tabs for all `PAGES` with a smooth sliding teal 2px underline.
    fn tab_bar(&mut self, ui: &mut Ui, p: &Painter, bar: Rect, acts: &mut Vec<Act>) {
        let ctx = ui.ctx().clone();
        p.rect_filled(bar, CornerRadius::ZERO, col(SIDEBAR, 1.0));
        p.rect_filled(Rect::from_min_max(pos2(bar.left(), bar.bottom() - 1.0), bar.max), CornerRadius::ZERO, white(0.08));

        let order = nav_order();
        let labels: Vec<String> = order.iter().map(|&i| tab_label(PAGES[i].name)).collect();
        let text_ws: Vec<f32> = labels.iter().map(|l| theme::measure(p, l, T_SM, true)).collect();
        let total_text: f32 = text_ws.iter().sum();
        let sep_count = NAV.len().saturating_sub(1);
        let sep_w = 11.0;
        let margin_x = 12.0;
        let avail = (bar.width() - 2.0 * margin_x - sep_count as f32 * sep_w).max(0.0);
        let pad_both = ((avail - total_text) / order.len().max(1) as f32).clamp(8.0, 22.0);

        // Compute each tab's rect and the subtle section divider x-positions.
        let mut tab_rects: Vec<Rect> = Vec::with_capacity(order.len());
        let mut sep_xs: Vec<f32> = Vec::with_capacity(sep_count);
        let mut x = bar.left() + margin_x;
        let mut idx = 0usize;
        for (si, run) in NAV.iter().enumerate() {
            if si > 0 {
                sep_xs.push((x + sep_w * 0.5).round());
                x += sep_w;
            }
            for _ in run.iter() {
                let w = (text_ws[idx] + pad_both).round();
                tab_rects.push(Rect::from_min_max(pos2(x, bar.top()), pos2(x + w, bar.bottom() - 1.0)));
                x += w;
                idx += 1;
            }
        }

        // Subtle section hairlines between Play/Presets, Display..Performance, and Mouse & KB..This PC.
        for sx in sep_xs {
            p.rect_filled(Rect::from_center_size(pos2(sx, bar.center().y), vec2(1.0, 14.0)), CornerRadius::ZERO, white(0.07));
        }

        // Smooth sliding active tab wash + 2px teal underline indicator.
        if let Some(active_k) = order.iter().position(|&pg| pg == self.page) {
            let ar = tab_rects[active_k];
            let lx = self.anim.follow(&ctx, Id::unique("nav-light-x"), ar.left(), 22.0, 0.3);
            let lw = self.anim.follow(&ctx, Id::unique("nav-light-w"), ar.width(), 22.0, 0.3);
            p.rect_filled(Rect::from_min_max(pos2(lx, bar.top() + 2.0), pos2(lx + lw, bar.bottom() - 1.0)), CornerRadius::ZERO, col(MENU, 0.65));
            p.rect_filled(Rect::from_min_max(pos2(lx, bar.bottom() - 3.0), pos2(lx + lw, bar.bottom() - 1.0)), CornerRadius::ZERO, col(ACCENT, 1.0));
        }

        for (k, &i) in order.iter().enumerate() {
            let r = tab_rects[k];
            let Some(resp) = self.hit(ui, Some(Target::Rail(i)), r, bar, Id::unique(("nav", i)), Sense::click()) else { continue };
            let resp = resp.on_hover_cursor(CursorIcon::PointingHand);
            let active = i == self.page;
            let hot = self.anim.unit(&ctx, Id::unique(("nav-h", i)), resp.hovered() && !active, 22.0);
            if hot > 0.0 {
                p.rect_filled(Rect::from_min_max(pos2(r.left(), r.top() + 2.0), r.max), CornerRadius::ZERO, white(HOVER * hot));
            }
            let sel = self.anim.unit(&ctx, Id::unique(("nav-sel", i)), active, 22.0);
            let ink = theme::ink(FG_SECONDARY + (FG - FG_SECONDARY) * hot.max(sel));
            theme::text(p, r.center().x, r.center().y - 0.5, Align::Center, &labels[k], T_SM, active, ink);
            if active && self.kb == Some(Focus::Side) {
                theme::focus_ring(p, r.shrink(3.0), self.kb_a);
            }
            if resp.clicked() {
                acts.push(Act::Page(i));
            }
        }
    }

    /// Compact 24px bottom status/credits footer strip.
    fn footer(&self, p: &Painter, footer: Rect) {
        p.rect_filled(footer, CornerRadius::ZERO, col(SIDEBAR, 0.94));
        p.rect_filled(Rect::from_min_max(footer.min, pos2(footer.right(), footer.top() + 1.0)), CornerRadius::ZERO, white(0.06));
        let cy = footer.center().y;
        let r0 = theme::mono_text(p, footer.left() + 16.0, cy, Align::Min, self.l.release_name(), T_XS - 0.5, ink(FG_SECONDARY));
        let credits = format!("  \u{00b7}  {}", CREDITS.join("  \u{00b7}  "));
        theme::mono_text(p, r0.right(), cy, Align::Min, &credits, T_XS - 0.5, ink(FG_TERTIARY));
    }

    // ---- the page -----------------------------------------------------------------------------------------------

    fn groups(&self, page: usize) -> Vec<Group> {
        let name = PAGES[page].name;
        let mut out: Vec<Group> = self
            .l
            .page_groups(name)
            .into_iter()
            // (PLAY's two starts are its card's buttons)
            .map(|(title, items)| Group { title, lines: items.into_iter().filter(|i| !matches!(i, Item::PlayX | Item::PlayS)).map(Line::Item).collect() })
            .filter(|g| !g.lines.is_empty())
            .collect();
        if name == "PRESETS" {
            out.push(Group { title: "Start over", lines: vec![Line::ResetAll] });
        }
        out
    }

    fn key_of(&self, line: Line) -> Option<&'static str> {
        match line {
            Line::Item(Item::Folder(i)) => Some(FOLDER_KEYS[i]),
            Line::Item(it) => self.l.choices(it).map(|c| c.0),
            _ => None,
        }
    }

    fn shown(&self, line: Line) -> Shown {
        let plain = |label: &str, verb: &'static str, about: &str, sub: &str| Shown {
            line,
            label: label.to_owned(),
            value: String::new(),
            warn: false,
            kind: Kind::Action { verb },
            about: about.to_owned(),
            sub: sub.to_owned(),
            sub_tone: Tone::Dim,
            can_default: false,
            later: false,
        };
        let item = match line {
            Line::ResetAll => {
                return plain(
                    "Every setting to its default",
                    "Reset all",
                    "Sets every option of these pages, and all of the game's own settings (F10), back to what they are by themselves. The folders, the keys, your presets and env.ini stay. Asks for a second click.",
                    "The folders, keys and your presets stay. Asks for a second click.",
                );
            }
            Line::Item(it) => it,
        };
        let r = self.l.row(item);
        let later = self.snapshot.as_ref().is_some_and(|s| {
            self.key_of(line).is_some_and(|k| s.get(k).is_some_and(|v| !v.eq_ignore_ascii_case(&self.l.ini.get(k))))
        });
        let mut value = r.value.clone();
        // The line under the name: what it does now when that matters (a problem, a state), else what it is for. (The rows of
        // `launcher_more.rs` say that themselves.)
        let what = || match (item, &r.control) {
            (Item::Folder(i), _) => brief(FOLDER_KEYS[i]).map(str::to_owned),
            (Item::Extra(_), Control::Choice { key, .. }) => brief(key).map(str::to_owned),
            _ => Some(r.effect.clone()).filter(|effect| !effect.is_empty()),
        }
        .unwrap_or_else(|| first_sentence(&r.about));
        let (mut sub, mut sub_tone) = if matches!(r.tone, Tone::Fixed | Tone::Now) || r.fixed {
            (r.effect.clone(), if r.fixed { Tone::Fixed } else { r.tone })
        } else {
            (what(), Tone::Dim)
        };
        let (kind, can_default) = match &r.control {
            Control::Choice { values, at, default_at, style, .. } => {
                let can = default_at.is_some() && !r.is_default;
                let labels = || values.iter().map(|v| v.1.clone()).collect::<Vec<_>>();
                let kind = match style {
                    Style::Switch { on } => Kind::Switch { on: *at == *on },
                    Style::Segments => Kind::Segments { labels: labels(), at: *at },
                    Style::Slider => Kind::Slider { labels: labels(), at: *at },
                    Style::Dropdown => Kind::Dropdown,
                    Style::Rate => Kind::Rate { at: *at },
                };
                (kind, can)
            }
            Control::Toggle(on) => (Kind::Switch { on: *on }, !r.is_default),
            Control::Folder { i, word, .. } => {
                if !r.fixed {
                    sub = if *word { what() } else { r.value.clone() };
                    sub_tone = Tone::Dim;
                }
                (Kind::Folder { i: *i, word: *word }, !*word)
            }
            Control::Action(verb) => {
                sub = r.effect.clone();
                sub_tone = if r.fixed { Tone::Fixed } else { r.tone };
                // A button's own word is enough.
                if value == *verb {
                    value = String::new();
                }
                (Kind::Action { verb }, false)
            }
            Control::Info => {
                sub = r.effect.clone();
                sub_tone = r.tone;
                (Kind::Info, false)
            }
        };
        if matches!(item, Item::Logs | Item::EnvIni | Item::Log) {
            // Their value is the file's name: the line under says it.
            sub = format!("{}: {}", value, sub.trim_end_matches('.').to_lowercase());
            value = String::new();
        }
        Shown { line, label: r.label.clone(), value, warn: r.fixed, kind, about: r.about.clone(), sub, sub_tone, can_default, later }
    }

    /// The page: its head, PLAY's start card, its sections of rows; the scroll bar.
    fn page_view(&mut self, ui: &mut Ui, base: &Painter, view: Rect, now: f64, acts: &mut Vec<Act>) {
        let ctx = ui.ctx().clone();
        let page = self.page;
        let groups = self.groups(page);
        let shown: Vec<Vec<Shown>> = groups.iter().map(|g| g.lines.iter().map(|l| self.shown(*l)).collect()).collect();
        let is_play = PAGES[page].name == "PLAY";

        // The page's height, and the scroll.
        let mut content_h = HEADER_H + if is_play { PLAY_TOP_H } else { 0.0 };
        for g in &groups {
            content_h += GROUP_TITLE + g.lines.len() as f32 * ROW_H + GROUP_GAP;
        }
        content_h += 24.0;
        let max_scroll = (content_h - view.height()).max(0.0);
        self.hits.push((Target::List, view.shrink(8.0)));
        let ptr = ctx.input(|i| i.pointer.hover_pos());
        let over_popup = ptr.is_some_and(|q| self.popup.as_ref().is_some_and(|pp| pp.rect.contains(q)));
        if ptr.is_some_and(|q| view.contains(q)) && !over_popup && self.prompt.is_none() {
            let d = wheel_points(&ctx);
            if d != 0.0 {
                self.scroll[page] = (self.scroll[page] - d).clamp(0.0, max_scroll);
                self.scrolled = true;
            }
        }
        self.scroll[page] = self.scroll[page].clamp(0.0, max_scroll);
        // The keyboard moved: its stop scrolled into view.
        if std::mem::take(&mut self.kb_reveal) {
            if let Some(Focus::Page(stop, _)) = self.kb {
                let mut span = match stop {
                    Stop::ResetPage => Some((0.0, HEADER_H)),
                    Stop::Hero => Some((HEADER_H - 12.0, HEADER_H + HERO_H)),
                    Stop::Row(_) => None,
                };
                let mut cy = HEADER_H + if is_play { PLAY_TOP_H } else { 0.0 };
                for g in &groups {
                    cy += GROUP_TITLE;
                    for l in &g.lines {
                        if stop == Stop::Row(*l) {
                            span = Some((cy - GROUP_TITLE * 0.5, cy + ROW_H));
                        }
                        cy += ROW_H;
                    }
                    cy += GROUP_GAP;
                }
                if let Some((a, b)) = span {
                    let s = &mut self.scroll[page];
                    if a - 8.0 < *s {
                        *s = (a - 8.0).max(0.0);
                    } else if b + 16.0 > *s + view.height() {
                        *s = b + 16.0 - view.height();
                    }
                    *s = s.clamp(0.0, max_scroll);
                }
            }
        }

        // The scroll bar (`.scrollbar-on-hover`): shows while the pointer is over the page; drag or click it.
        let track = Rect::from_min_max(pos2(view.right() - 12.0, view.top() + 4.0), pos2(view.right() - 2.0, view.bottom() - 4.0));
        let th = if max_scroll > 0.0 { (track.height() * view.height() / content_h).max(36.0) } else { track.height() };
        let mut bar_hot = false;
        if max_scroll > 0.0 {
            let resp = ui.interact(track, Id::unique(("bar", page)), Sense::click_and_drag());
            bar_hot = resp.hovered() || resp.dragged();
            if resp.dragged() || resp.clicked() || resp.drag_started() {
                if let Some(q) = resp.interact_pointer_pos() {
                    let f = ((q.y - track.top() - th * 0.5) / (track.height() - th)).clamp(0.0, 1.0);
                    self.scroll[page] = f * max_scroll;
                    self.scrolled = true;
                }
            }
        }
        if self.scrolled {
            self.popup = None;
            self.tip = None;
        }
        let scroll = self.anim.follow(&ctx, Id::unique(("scroll", page)), self.scroll[page], 18.0, 0.3);

        // A page arrives fading in and rising 10 points.
        let pt = ease_out(((now - self.page_changed) / 0.26) as f32);
        if pt < 1.0 {
            ctx.request_repaint();
        }
        let rise = (1.0 - pt) * 10.0;
        let mut p = base.with_clip_rect(view.intersect(base.clip_rect()));
        p.multiply_opacity(0.0 + pt);
        let col_w = (view.width() - 2.0 * PAD_X).min(CONTENT_W).max(300.0);
        let cx0 = (view.left() + PAD_X).round();
        let cx1 = cx0 + col_w;
        let mut y = view.top() - scroll + rise;

        // The head: on PLAY, the signature FUNK 3 vector wordmark; on other pages, the page's name, its line, and Reset page.
        {
            if is_play {
                let live_anim = !self.l.no_spawn && self.shots.is_none() && self.check.is_none();
                let anim_t = if live_anim { now as f32 } else { 0.0 };
                let wm_h = 54.0;
                let wm_w = (wm_h * crate::sauce::WORDMARK_ASPECT).min(col_w);
                let wm_rect = Rect::from_min_size(pos2(cx0 - 2.0, y + 16.0), vec2(wm_w, wm_h));
                crate::sauce::paint_wordmark(&p, wm_rect, anim_t);
                theme::fade_text(&p, cx0, y + 88.0, PAGES[page].blurb, T_BASE, false, ink(FG_SECONDARY), col_w);
            } else {
                let ty = y + 40.0;
                theme::glyph(&p, Glyph::Page(PAGES[page].icon), pos2(cx0 + 11.0, ty + 1.0), 20.0, col(ACCENT, 0.92), self.icons);
                theme::text(&p, cx0 + 32.0, ty, Align::Min, &title_case(PAGES[page].name), T_HEADING, true, white(FG));
                theme::fade_text(&p, cx0, ty + 32.0, PAGES[page].blurb, T_BASE, false, ink(FG_SECONDARY), col_w);
                if self.has_reset(page) {
                    let asking = self.confirm.is_some_and(|c| c.0 == "page");
                    let label = if asking { "Click again to reset" } else { "Reset page" };
                    let w = theme::measure(&p, label, T_SM, false) + 16.0 + 24.0;
                    let r = Rect::from_min_max(pos2(cx1 - w, ty - 14.0), pos2(cx1, ty + 14.0));
                    if let Some(resp) = self.hit(ui, Some(Target::ResetPage), r, view, Id::unique(("reset-page", page)), Sense::click()) {
                        let resp = resp.on_hover_cursor(CursorIcon::PointingHand);
                        let hot = self.anim.unit(&ctx, Id::unique("reset-page-h"), resp.hovered(), 22.0);
                        let tint = if asking { Tint::Danger } else { Tint::Ghost };
                        let ink = theme::button_face(&p, r, tint, hot, resp.is_pointer_button_down_on(), true);
                        theme::glyph(&p, Glyph::Undo, pos2(r.left() + 17.0, r.center().y), 13.0, ink, self.icons);
                        theme::text(&p, r.left() + 30.0, r.center().y, Align::Min, label, T_SM, false, ink);
                        if resp.clicked() {
                            acts.push(Act::ResetPage(page));
                        }
                        if resp.hovered() && !asking {
                            self.want_tip(Id::unique("reset-page-tip"), "Puts this page's options back to their defaults (folders stay). Asks for a second click.".into(), r, 0.5);
                        }
                    }
                    self.mark(&p, Stop::ResetPage, vec![r], false);
                }
            }
            y += HEADER_H;
        }

        if is_play {
            self.hero(ui, &p, Rect::from_min_size(pos2(cx0, y), vec2(col_w, HERO_H)), view, acts);
            y += HERO_H + 14.0;
            self.quick_presets(ui, &p, Rect::from_min_size(pos2(cx0, y), vec2(col_w, QUICK_PRESETS_H)), view, acts);
            y += QUICK_PRESETS_H + GROUP_GAP;
        }

        for (g, rows) in groups.iter().zip(shown.iter()) {
            theme::caps(&p, cx0, y + 10.0, g.title, ink(FG_SECONDARY));
            y += GROUP_TITLE;
            let card = Rect::from_min_max(pos2(cx0, y), pos2(cx1, y + rows.len() as f32 * ROW_H));
            if card.bottom() > view.top() && card.top() < view.bottom() {
                // A card: Kelvaroq's glass with its edge, its top-right corner cut.
                theme::panel(&p, card, CUT_CARD, col(CARD, 0.88), BORDER);
            }
            for (k, s) in rows.iter().enumerate() {
                let r = Rect::from_min_size(pos2(cx0, y), vec2(col_w, ROW_H));
                if r.bottom() > view.top() && r.top() < view.bottom() {
                    self.row(ui, &p, r, view, s, k == 0, k + 1 == rows.len(), now, acts);
                } else if let Some((it, buf, _)) = self.typing.take_if(|t| t.2 && s.line == Line::Item(t.0)) {
                    // (Nobody sees the frame rate's box any more: what is in it counts, as after a click elsewhere.)
                    acts.push(Act::Rate(it, buf));
                    self.hold_keys();
                }
                y += ROW_H;
            }
            y += GROUP_GAP;
        }

        if max_scroll > 0.0 {
            let over = ptr.is_some_and(|q| view.contains(q));
            let a = self.anim.follow(&ctx, Id::unique("bar-a"), if bar_hot { 0.32 } else if over { 0.16 } else { 0.0 }, 14.0, 0.004);
            if a > 0.0 {
                let ty = track.top() + (track.height() - th) * (scroll / max_scroll);
                let w = if bar_hot { 8.0 } else { 6.0 };
                let tr = Rect::from_min_max(pos2(track.right() - 2.0 - w, ty), pos2(track.right() - 2.0, ty + th));
                base.rect_filled(tr, CornerRadius::ZERO, white(a));
            }
        }
    }

    /// The start card's two buttons, left to right: the other console, then the one Play starts.
    fn hero_items(&self) -> [Item; 2] {
        if self.l.play_item() == Item::PlayS { [Item::PlayX, Item::PlayS] } else { [Item::PlayS, Item::PlayX] }
    }

    /// PLAY's start card: the state, Play (a primary button, for the console of the preset in use) and the other
    /// console (a secondary one).
    fn hero(&mut self, ui: &mut Ui, p: &Painter, r: Rect, view: Rect, acts: &mut Vec<Act>) {
        let ctx = ui.ctx().clone();
        let ready = self.l.ready();
        let running = self.l.playing;
        let doing = self.l.doing().filter(|_| !running);
        let usable = ready.is_ok() && !running;
        // Kelvaroq's banner: glass, its top-right corner cut, the accent's tab on its top edge.
        theme::panel(p, r, CUT_BANNER, col(CARD, 0.88), BORDER);
        theme::tab(p, r.left(), r.top());
        // The tile: the accent's play mark on a field.
        let tile = Rect::from_min_size(pos2(r.left() + 24.0, r.center().y - 26.0), vec2(52.0, 52.0));
        p.rect_filled(tile, CornerRadius::ZERO, col(FIELD, 1.0));
        p.rect_stroke(tile, CornerRadius::ZERO, Stroke::new(1.0, white(BORDER)), StrokeKind::Inside);
        let busy = running || doing.is_some();
        let tone = if busy { SUCCESS } else if usable && self.l.trouble.is_none() { ACCENT } else { WARNING };
        if busy {
            p.rect_stroke(Rect::from_center_size(tile.center(), vec2(18.0, 18.0)), CornerRadius::ZERO, Stroke::new(2.0, col(tone, 1.0)), StrokeKind::Inside);
        } else {
            theme::play_mark(p, tile.center() + vec2(2.0, 0.0), 20.0, col(tone, 1.0));
        }
        let (head, sub, sub_ink) = if running {
            let sub = self.l.play_status();
            ("Game running".to_owned(), sub.to_owned(), ink(FG_SECONDARY))
        } else if let Some(doing) = doing {
            ("One moment".to_owned(), format!("{doing}."), ink(FG_SECONDARY))
        } else if let Some(trouble) = &self.l.trouble {
            ("Not ready yet".to_owned(), trouble.clone(), col(WARNING, 1.0))
        } else {
            match &ready {
                Ok(_) => {
                    let preset = (0..crate::presets::PRESETS.len()).find(|&i| self.l.preset_in_use(i)).map_or("your own settings".to_owned(), |i| format!("preset {}", crate::presets::PRESETS[i].name));
                    ("Ready to play".to_owned(), format!("Series {}, {preset}.", if self.l.series_s { 'S' } else { 'X' }), ink(FG_SECONDARY))
                }
                Err(e) => ("Not ready yet".to_owned(), crate::launcher::capital(e), col(WARNING, 1.0)),
            }
        };
        let tx = tile.right() + 18.0;

        // The buttons, from the right: Play, then the other console.
        let bh = 40.0;
        let by = r.center().y - bh * 0.5;
        let play_w = 16.0 + 14.0 + 8.0 + theme::measure(p, "Play", T_BASE, true) + 22.0;
        let [other, play] = self.hero_items();
        let s_label = if other == Item::PlayS { "Series S" } else { "Series X" };
        let s_w = theme::measure(p, s_label, T_BASE, true) + 16.0 + 12.0 + 8.0 + 18.0;
        let play_r = Rect::from_min_size(pos2(r.right() - 24.0 - play_w, by), vec2(play_w, bh));
        let s_r = Rect::from_min_size(pos2(play_r.left() - 10.0 - s_w, by), vec2(s_w, bh));
        for (br, item) in [(play_r, play), (s_r, other)] {
            let second = item == other;
            let id = Id::unique(("play", second));
            let Some(resp) = self.hit(ui, Some(Target::Play(second)), br, view, id, Sense::click()) else { continue };
            let can = usable;
            let resp = if can { resp.on_hover_cursor(CursorIcon::PointingHand) } else { resp.on_hover_cursor(CursorIcon::NotAllowed) };
            let hot = self.anim.unit(&ctx, id.with("h"), resp.hovered() && can, 22.0);
            let down = resp.is_pointer_button_down_on() && can;
            let ink = if second { theme::button_face(p, br, Tint::Secondary, hot, down, can) } else { theme::play_face(p, br, hot, down, can) };
            if second {
                theme::play_mark(p, pos2(br.left() + 16.0 + 6.0, br.center().y), 12.0, ink);
                theme::text(p, br.left() + 16.0 + 12.0 + 8.0, br.center().y, Align::Min, s_label, T_BASE, true, ink);
            } else {
                theme::play_mark(p, pos2(br.left() + 16.0 + 6.0, br.center().y), 12.0, ink);
                theme::text(p, br.left() + 16.0 + 14.0 + 8.0, br.center().y, Align::Min, "Play", T_BASE, true, ink);
            }
            if resp.hovered() {
                let row = self.l.row(item);
                let text = if usable { row.about } else { format!("{}\n\n{}", row.about, row.effect) };
                self.want_tip(id.with("tip"), text, br, TIP_DELAY);
            }
            if resp.clicked() && usable {
                acts.push(Act::Activate(item));
            }
        }
        self.mark(p, Stop::Hero, vec![s_r, play_r], false);
        // (Why it cannot start may take more than a line.)
        let room = s_r.left() - 20.0 - tx;
        let text = theme::wrapped_to(p, &sub, T_SM, sub_ink, room, 17.0, 4);
        let top = r.center().y - (text.size().y + 24.0) * 0.5;
        theme::text(p, tx, top + 10.0, Align::Min, &theme::fit(p, &head, T_LG, true, room), T_LG, true, white(FG));
        p.galley(pos2(tx, top + 24.0), text, sub_ink);
    }

    /// 1-click preset pills right below the hero card on the PLAY page.
    fn quick_presets(&mut self, ui: &mut Ui, p: &Painter, r: Rect, view: Rect, acts: &mut Vec<Act>) {
        let ctx = ui.ctx().clone();
        let mut x = r.left();
        let label_r = theme::text(p, x, r.center().y, Align::Min, "Presets", T_XS, true, ink(FG_TERTIARY));
        x = label_r.right() + 12.0;
        for (i, &(label, preset_idx)) in QUICK_PRESETS.iter().enumerate() {
            let active = self.l.preset_in_use(preset_idx);
            let w = theme::measure(p, label, T_SM, active) + 22.0;
            if x + w > r.right() + 1.0 {
                break;
            }
            let br = Rect::from_min_size(pos2(x, r.top() + 2.0), vec2(w, r.height() - 4.0));
            let id = Id::unique(("quick-preset", i));
            let mut hot = 0.0;
            let mut down = false;
            if let Some(resp) = self.hit(ui, None, br, view, id, Sense::click()) {
                let resp = resp.on_hover_cursor(CursorIcon::PointingHand);
                hot = self.anim.unit(&ctx, id.with("h"), resp.hovered(), 22.0);
                down = resp.is_pointer_button_down_on();
                if resp.clicked() && !active {
                    acts.push(Act::Activate(Item::Preset(preset_idx)));
                }
                if resp.hovered() {
                    self.want_tip(id.with("tip"), crate::presets::PRESETS[preset_idx].about.to_owned(), br, TIP_DELAY);
                }
            }
            let (fill, edge, text_ink) = if active {
                (col(ACCENT, ACCENT_SOFT), col(ACCENT, ACCENT_EDGE), col(ACCENT, 1.0))
            } else {
                let f = if down { col(CARD, 0.95) } else { col(FIELD, 1.0) };
                let e = white(BORDER + (BORDER_HOT - BORDER) * hot);
                let ti = ink(FG_SECONDARY + (FG - FG_SECONDARY) * hot);
                (f, e, ti)
            };
            p.rect_filled(br, CornerRadius::ZERO, fill);
            if !active && hot > 0.0 {
                p.rect_filled(br, CornerRadius::ZERO, white(HOVER * hot));
            }
            p.rect_stroke(br, CornerRadius::ZERO, Stroke::new(1.0, edge), StrokeKind::Inside);
            theme::text(p, br.center().x, br.center().y, Align::Center, label, T_SM, active, text_ink);
            x += w + 8.0;
        }
    }

    /// A row: its name and line at the left, its control at the right, a hairline under it (`first` and `last` in
    /// their card).
    #[allow(clippy::too_many_arguments)]
    fn row(&mut self, ui: &mut Ui, p: &Painter, r: Rect, view: Rect, s: &Shown, first: bool, last: bool, now: f64, acts: &mut Vec<Act>) {
        let ctx = ui.ctx().clone();
        let page = self.page;
        let line = s.line;
        let mid = r.center().y;
        let item = match line {
            Line::Item(it) => Some(it),
            _ => None,
        };
        let open = self.popup.as_ref().is_some_and(|pp| Some(pp.item) == item);
        let pointer_free = self.popup.is_none();

        // The row takes a right click (its default), a click on a switch's or a select's row.
        let row_resp = self.hit(ui, None, r, view, Id::unique(("row", page, line)), Sense::click());
        let row_over = row_resp.as_ref().is_some_and(|x| x.contains_pointer()) && pointer_free;
        let hot = self.anim.unit(&ctx, Id::unique(("row-h", page, line)), row_over || open, 22.0);
        if hot > 0.0 {
            // Inside the card's cut corner on its first row.
            let cut = if first { CUT_CARD - 4.0 } else { 0.0 };
            theme::chamfer(p, r.shrink(4.0), cut, Corner::TopRight, white(0.03 * hot), Color32::TRANSPARENT);
        }
        if !last {
            p.rect_filled(Rect::from_min_max(pos2(r.left() + ROW_PAD, r.bottom() - 1.0), pos2(r.right() - ROW_PAD, r.bottom())), CornerRadius::ZERO, white(0.06));
        }
        let warn_ink = col(WARNING, 1.0);

        // The value slides in from the side it changed to.
        let (vt, vdir) = match self.value_anim.get(&line) {
            Some((t, d)) => {
                let vt = ease_out(((now - t) / 0.2) as f32);
                if vt < 1.0 {
                    ctx.request_repaint();
                }
                (vt, *d)
            }
            None => (1.0, 0.0),
        };
        let vshift = (1.0 - vt) * 10.0 * vdir;

        // The control, from the right edge in.
        let right = r.right() - ROW_PAD;
        let mut left;
        let mut row_click: Option<Act> = None;
        // The row's controls for the keyboard, left to right, and whether Enter opens a list.
        let mut parts: Vec<Rect> = Vec::new();
        let mut list = false;
        match &s.kind {
            Kind::Switch { on } => {
                let sr = Rect::from_min_max(pos2(right - 44.0, mid - 12.0), pos2(right, mid + 12.0));
                let knob = self.anim.unit(&ctx, Id::unique(("knob", line)), *on, 18.0);
                if let Some(resp) = self.hit(ui, Some(Target::Row(line)), sr.expand(4.0), view, Id::unique(("switch", page, line)), Sense::click()) {
                    let resp = resp.on_hover_cursor(CursorIcon::PointingHand);
                    if resp.clicked() {
                        acts.push(Act::Step(item.unwrap(), 1));
                    }
                    if resp.secondary_clicked() && s.can_default {
                        acts.push(Act::Reset(item.unwrap()));
                    }
                }
                theme::switch(p, sr, knob, hot, s.warn);
                parts.push(sr);
                left = sr.left();
                row_click = item.map(|it| Act::Step(it, 1));
            }
            Kind::Segments { labels, at } if segments_width(p, labels) <= SEG_MAX => {
                let ws: Vec<f32> = labels.iter().map(|l| theme::measure(p, l, T_SM, false) + 22.0).collect();
                let total: f32 = ws.iter().sum::<f32>() + 4.0;
                let box_r = Rect::from_min_max(pos2(right - total, mid - 15.0), pos2(right, mid + 15.0));
                p.rect_filled(box_r, CornerRadius::ZERO, col(FIELD, 1.0));
                p.rect_stroke(box_r, CornerRadius::ZERO, Stroke::new(1.0, white(BORDER)), StrokeKind::Inside);
                let mut xs = Vec::new();
                let mut x = box_r.left() + 2.0;
                for w in &ws {
                    xs.push(x);
                    x += w;
                }
                let sx = self.anim.follow(&ctx, Id::unique(("seg-x", line)), xs[*at], 22.0, 0.3);
                let sw = self.anim.follow(&ctx, Id::unique(("seg-w", line)), ws[*at], 22.0, 0.3);
                let pill = Rect::from_min_max(pos2(sx, box_r.top() + 2.0), pos2(sx + sw, box_r.bottom() - 2.0));
                let tone = if s.warn { WARNING } else { ACCENT };
                p.rect_filled(pill, CornerRadius::ZERO, col(tone, ACCENT_SOFT));
                p.rect_stroke(pill, CornerRadius::ZERO, Stroke::new(1.0, col(tone, ACCENT_EDGE)), StrokeKind::Inside);
                for (j, l) in labels.iter().enumerate() {
                    let sr = Rect::from_min_size(pos2(xs[j], box_r.top() + 2.0), vec2(ws[j], box_r.height() - 4.0));
                    let next = (*at + 1) % labels.len();
                    let target = if j == *at { Some(Target::Row(line)) } else if j == next { Some(Target::Next(line)) } else { None };
                    let id = Id::unique(("seg", page, line, j));
                    let mut seg_hot = 0.0;
                    if let Some(resp) = self.hit(ui, target, sr, view, id, Sense::click()) {
                        let resp = resp.on_hover_cursor(CursorIcon::PointingHand);
                        seg_hot = self.anim.unit(&ctx, id.with("h"), resp.hovered() && j != *at, 22.0);
                        if resp.clicked() && j != *at {
                            acts.push(Act::Choose(item.unwrap(), j));
                        }
                        if resp.secondary_clicked() && s.can_default {
                            acts.push(Act::Reset(item.unwrap()));
                        }
                    }
                    let a = if j == *at { FG } else { FG_SECONDARY + (FG - FG_SECONDARY) * seg_hot };
                    let ink = if j == *at && s.warn { warn_ink } else { ink(a) };
                    theme::text(p, sr.center().x, sr.center().y, Align::Center, l, T_SM, false, ink);
                }
                parts.push(box_r);
                left = box_r.left();
            }
            Kind::Slider { labels, at } => {
                let n = labels.len().max(2);
                let tw = 160.0;
                let track = Rect::from_min_max(pos2(right - tw - 7.0, mid - 2.0), pos2(right - 7.0, mid + 2.0));
                let stop_x = |j: f32| track.left() + track.width() * j / (n - 1) as f32;
                let id = Id::unique(("slider", page, line));
                let kx = self.anim.follow(&ctx, id.with("k"), *at as f32, 20.0, 0.002);
                let mut s_hot = 0.0;
                let mut dragging = false;
                let area = Rect::from_min_max(pos2(track.left() - 9.0, mid - 14.0), pos2(track.right() + 9.0, mid + 14.0));
                let knob_r = Rect::from_center_size(pos2(stop_x(*at as f32), mid), vec2(18.0, 18.0));
                self.hits.push((Target::Row(line), knob_r));
                let next = (*at + 1) % labels.len();
                self.hits.push((Target::Next(line), Rect::from_center_size(pos2(stop_x(next as f32), mid), vec2(10.0, 10.0))));
                if let Some(resp) = self.hit(ui, None, area, view, id, Sense::click_and_drag()) {
                    let resp = resp.on_hover_cursor(CursorIcon::PointingHand);
                    s_hot = self.anim.unit(&ctx, id.with("h"), resp.hovered() || resp.dragged(), 22.0);
                    dragging = resp.dragged();
                    if resp.clicked() || resp.dragged() || resp.drag_started() {
                        if let Some(q) = resp.interact_pointer_pos() {
                            let f = ((q.x - track.left()) / track.width()).clamp(0.0, 1.0);
                            let j = (f * (n - 1) as f32).round() as usize;
                            if j != *at && j < labels.len() {
                                acts.push(Act::Choose(item.unwrap(), j));
                            }
                        }
                    }
                    if resp.secondary_clicked() && s.can_default {
                        acts.push(Act::Reset(item.unwrap()));
                    }
                }
                let accent = if s.warn { WARNING } else { ACCENT };
                p.rect_filled(track, CornerRadius::ZERO, white(BORDER_HEAVY));
                let kxp = stop_x(kx);
                let fill = Rect::from_min_max(track.min, pos2(kxp, track.bottom()));
                if s.warn {
                    p.rect_filled(fill, CornerRadius::ZERO, col(accent, 1.0));
                } else {
                    theme::accent_fill(p, fill, 0.0, Corner::TopRight, 1.0);
                }
                for j in 0..labels.len() {
                    let x = stop_x(j as f32);
                    let on = x <= kxp + 0.5;
                    let tick = Rect::from_center_size(pos2(x, mid), vec2(3.0, 3.0));
                    p.rect_filled(tick, CornerRadius::ZERO, if on { col(SURFACE, 0.55) } else { white(0.30) });
                }
                // The knob: a square of the accent (Kelvaroq's 16), ringed in the ground so it stands off the fill.
                let ks = 14.0 + 2.0 * s_hot + if dragging { 1.0 } else { 0.0 };
                if s_hot > 0.0 {
                    p.rect_filled(Rect::from_center_size(pos2(kxp, mid), vec2(ks + 10.0 * s_hot, ks + 10.0 * s_hot)), CornerRadius::ZERO, col(accent, 0.16 * s_hot));
                }
                let knob = Rect::from_center_size(pos2(kxp, mid), vec2(ks, ks));
                p.rect_filled(knob, CornerRadius::ZERO, col(accent, 1.0));
                p.rect_stroke(knob, CornerRadius::ZERO, Stroke::new(2.0, col(SURFACE, 1.0)), StrokeKind::Inside);
                let v = &labels[*at];
                let vw = theme::measure_mono(p, v, T_XS);
                let vx = track.left() - 18.0;
                let ink = if s.warn { warn_ink } else { ink(FG_SECONDARY).gamma_multiply(0.4 + 0.6 * vt) };
                theme::mono_text(p, vx + vshift, mid, Align::Max, v, T_XS, ink);
                parts.push(area);
                left = vx - vw;
            }
            Kind::Rate { at } => {
                // Default | Uncapped | a box that takes any number: a click types it; Enter or a click elsewhere sets
                // it, Escape leaves it.
                let it = item.unwrap();
                let labels = ["Default", "Uncapped"];
                let mut ws: Vec<f32> = labels.iter().map(|l| theme::measure(p, l, T_SM, false) + 22.0).collect();
                ws.push(92.0);
                let total: f32 = ws.iter().sum::<f32>() + 4.0;
                let box_r = Rect::from_min_max(pos2(right - total, mid - 15.0), pos2(right, mid + 15.0));
                p.rect_filled(box_r, CornerRadius::ZERO, col(FIELD, 1.0));
                p.rect_stroke(box_r, CornerRadius::ZERO, Stroke::new(1.0, white(BORDER)), StrokeKind::Inside);
                let xs = [box_r.left() + 2.0, box_r.left() + 2.0 + ws[0], box_r.left() + 2.0 + ws[0] + ws[1]];
                let typing = self.typing.as_ref().is_some_and(|t| t.0 == it);
                let lit = if typing { 2 } else { *at };
                let sx = self.anim.follow(&ctx, Id::unique(("seg-x", line)), xs[lit], 22.0, 0.3);
                let sw = self.anim.follow(&ctx, Id::unique(("seg-w", line)), ws[lit], 22.0, 0.3);
                let pill = Rect::from_min_max(pos2(sx, box_r.top() + 2.0), pos2(sx + sw, box_r.bottom() - 2.0));
                let tone = if s.warn { WARNING } else { ACCENT };
                p.rect_filled(pill, CornerRadius::ZERO, col(tone, ACCENT_SOFT));
                p.rect_stroke(pill, CornerRadius::ZERO, Stroke::new(1.0, col(tone, if typing { 1.0 } else { ACCENT_EDGE })), StrokeKind::Inside);
                for (j, l) in labels.iter().enumerate() {
                    let sr = Rect::from_min_size(pos2(xs[j], box_r.top() + 2.0), vec2(ws[j], box_r.height() - 4.0));
                    let id = Id::unique(("rate", page, line, j));
                    let mut seg_hot = 0.0;
                    let target = if j == *at { Target::Row(line) } else { Target::Next(line) };
                    // (from a number, the next is Default)
                    let target = (*at < 2 || j == 0).then_some(target);
                    if let Some(resp) = self.hit(ui, target, sr, view, id, Sense::click()) {
                        let resp = resp.on_hover_cursor(CursorIcon::PointingHand);
                        seg_hot = self.anim.unit(&ctx, id.with("h"), resp.hovered() && j != lit, 22.0);
                        if resp.clicked() && j != *at {
                            acts.push(Act::Choose(it, j));
                        }
                    }
                    let a = if j == lit { FG } else { FG_SECONDARY + (FG - FG_SECONDARY) * seg_hot };
                    theme::text(p, sr.center().x, sr.center().y, Align::Center, l, T_SM, false, ink(a));
                }
                let nr = Rect::from_min_size(pos2(xs[2], box_r.top() + 2.0), vec2(ws[2], box_r.height() - 4.0));
                if typing {
                    theme::text(p, nr.right() - 10.0, mid, Align::Max, "fps", T_SM, false, ink(FG_TERTIARY));
                    let unit_w = theme::measure(p, "fps", T_SM, false) + 10.0 + 4.0;
                    let (_, mut buf, focused) = self.typing.take().unwrap();
                    let old = ui.visuals().clone();
                    {
                        let v = ui.visuals_mut();
                        v.selection.bg_fill = col(ACCENT, 0.35);
                        v.selection.stroke = Stroke::new(1.0, white(FG));
                        v.text_cursor.stroke = Stroke::new(1.5, white(FG));
                        v.extreme_bg_color = Color32::TRANSPARENT;
                    }
                    let edit = egui::TextEdit::singleline(&mut buf)
                        .frame(egui::Frame::NONE)
                        .font(theme::font(T_SM, true))
                        .text_color(white(FG))
                        .align(egui::Align2::CENTER_CENTER)
                        .char_limit(4);
                    let er = Rect::from_min_max(pos2(nr.left() + 8.0, nr.top() + 1.0), pos2(nr.right() - unit_w, nr.bottom() - 1.0));
                    let out = ui.scope_builder(egui::UiBuilder::new().max_rect(er), |ui| edit.desired_width(er.width()).min_size(er.size()).show(ui)).inner;
                    *ui.visuals_mut() = old;
                    let resp = out.response;
                    // Digits only.
                    buf.retain(|c| c.is_ascii_digit());
                    if !focused {
                        resp.request_focus();
                        // All of it chosen, so what is typed replaces it.
                        let mut st = out.state;
                        st.cursor.set_char_range(Some(egui::text::CCursorRange::two(egui::text::CCursor::new(0), egui::text::CCursor::new(buf.chars().count()))));
                        st.store(ui.ctx(), resp.id);
                    }
                    match self.typing_done.take().or_else(|| (focused && self.prompt.is_none() && resp.lost_focus()).then_some(true)) {
                        Some(true) => acts.push(Act::Rate(it, buf)),
                        Some(false) => {}
                        None => self.typing = Some((it, buf, true)),
                    }
                    if self.typing.is_none() {
                        self.hold_keys();
                    }
                } else {
                    let id = Id::unique(("rate", page, line, 2));
                    let mut n_hot = 0.0;
                    if let Some(resp) = self.hit(ui, Some(Target::Type), nr, view, id, Sense::click()) {
                        let resp = resp.on_hover_cursor(CursorIcon::Text);
                        n_hot = self.anim.unit(&ctx, id.with("h"), resp.hovered(), 22.0);
                        if resp.hovered() {
                            self.want_tip(id.with("tip"), format!("Click to type any frame rate, 1 to {}.", crate::game::FPS_MAX), nr, TIP_DELAY);
                        }
                        if resp.clicked() {
                            acts.push(Act::TypeRate(it));
                        }
                    }
                    let (text, a) = if *at == 2 { (s.value.as_str(), FG) } else { ("Type\u{2026}", FG_SECONDARY + (FG - FG_SECONDARY) * n_hot) };
                    theme::text(p, nr.center().x, mid, Align::Center, text, T_SM, false, if s.warn { warn_ink } else { ink(a) });
                }
                parts.push(box_r);
                left = box_r.left();
            }
            Kind::Info => {
                let v = theme::text(p, right, mid, Align::Max, &s.value, T_SM, false, if s.sub_tone == Tone::Fixed { warn_ink } else { ink(FG_SECONDARY) });
                parts.push(v);
                left = v.left();
            }
            Kind::Segments { .. } | Kind::Dropdown => {
                // A select: the value and a chevron; it opens the menu.
                let text_w = theme::measure(p, &s.value, T_SM, false);
                let w = (text_w + 12.0 + 10.0 + 14.0 + 10.0).clamp(120.0, 280.0);
                let tr = Rect::from_min_max(pos2(right - w, mid - 16.0), pos2(right, mid + 16.0));
                let id = Id::unique(("select", page, line));
                // A field: its edge strong, stronger under the pointer, the lighter mint while its menu is open.
                p.rect_filled(tr, CornerRadius::ZERO, col(FIELD, 1.0));
                let mut t_hot = 0.0;
                if let Some(resp) = self.hit(ui, Some(Target::Row(line)), tr, view, id, Sense::click()) {
                    let resp = resp.on_hover_cursor(CursorIcon::PointingHand);
                    t_hot = self.anim.unit(&ctx, id.with("h"), resp.hovered() || open, 22.0);
                    p.rect_filled(tr, CornerRadius::ZERO, white(HOVER * t_hot));
                    if resp.clicked() {
                        acts.push(Act::OpenList(item.unwrap(), tr));
                    }
                    if resp.secondary_clicked() && s.can_default {
                        acts.push(Act::Reset(item.unwrap()));
                    }
                }
                let ring = if open { col(ACCENT_INK, 1.0) } else if s.warn { col(WARNING, 0.5) } else { white(BORDER_HEAVY + (BORDER_HOT - BORDER_HEAVY) * t_hot) };
                p.rect_stroke(tr, CornerRadius::ZERO, Stroke::new(1.0, ring), StrokeKind::Inside);
                let v = theme::fit(p, &s.value, T_SM, false, w - 12.0 - 34.0);
                let ink = if s.warn { warn_ink } else { ink(FG).gamma_multiply(0.4 + 0.6 * vt) };
                let tp = p.with_clip_rect(tr.shrink(1.0).intersect(p.clip_rect()));
                theme::text(&tp, tr.left() + 12.0 + vshift, mid, Align::Min, &v, T_SM, false, ink);
                theme::glyph(p, Glyph::ChevronDown, pos2(tr.right() - 17.0, mid + 0.5), 12.0, col(ACCENT, 0.8 + 0.2 * hot), self.icons);
                parts.push(tr);
                list = true;
                left = tr.left();
                row_click = item.map(|it| Act::OpenList(it, tr));
            }
            Kind::Action { verb } => {
                let asking = line == Line::ResetAll && self.confirm.is_some_and(|c| c.0 == "all");
                // The preset whose settings all stand says so.
                let loaded = matches!(line, Line::Item(Item::Preset(i)) if self.l.preset_in_use(i));
                let label = if asking { "Click again to reset" } else if loaded { "In use" } else { verb };
                let tint = if line == Line::ResetAll { Tint::Danger } else if loaded { Tint::Ghost } else { Tint::Secondary };
                let br = self.button(ui, p, view, right, mid, label, tint, true, Some(Target::Row(line)), Id::unique(("btn", page, line)), |a| {
                    a.push(match line {
                        Line::ResetAll => Act::ResetAll,
                        Line::Item(it) => Act::Activate(it),
                    })
                }, acts);
                parts.push(br);
                left = br.left();
                if !s.value.is_empty() {
                    let vx = br.left() - 14.0;
                    let v = theme::fit(p, &s.value, T_SM, false, 200.0);
                    let vr = theme::text(p, vx, mid, Align::Max, &v, T_SM, false, if s.warn { warn_ink } else { ink(FG_TERTIARY + 0.1) });
                    left = vr.left();
                }
            }
            Kind::Folder { i, word } => {
                // Open (a ghost icon button), Browse, then Default | Folder.
                let i = *i;
                let or = Rect::from_min_max(pos2(right - 32.0, mid - 16.0), pos2(right, mid + 16.0));
                let oid = Id::unique(("open", page, line));
                if let Some(resp) = self.hit(ui, Some(Target::Open(line)), or, view, oid, Sense::click()) {
                    let resp = resp.on_hover_cursor(CursorIcon::PointingHand);
                    let o_hot = self.anim.unit(&ctx, oid.with("h"), resp.hovered(), 22.0);
                    let ink = theme::button_face(p, or, Tint::Ghost, o_hot, resp.is_pointer_button_down_on(), true);
                    theme::glyph(p, Glyph::FolderOpen, or.center(), 15.0, ink, self.icons);
                    if resp.clicked() {
                        acts.push(Act::OpenFolder(i));
                    }
                    if resp.hovered() {
                        self.want_tip(oid.with("tip"), "Open the folder in Explorer".into(), or, 0.4);
                    }
                }
                let br = self.button(ui, p, view, or.left() - 6.0, mid, "Browse", Tint::Secondary, true, Some(Target::Row(line)), Id::unique(("btn", page, line)), |a| {
                    a.push(Act::Activate(Item::Folder(i)))
                }, acts);
                let labels = ["Default", "Folder"];
                let ws: Vec<f32> = labels.iter().map(|l| theme::measure(p, l, T_SM, false) + 20.0).collect();
                let total = ws[0] + ws[1] + 4.0;
                let box_r = Rect::from_min_max(pos2(br.left() - 10.0 - total, mid - 15.0), pos2(br.left() - 10.0, mid + 15.0));
                p.rect_filled(box_r, CornerRadius::ZERO, col(FIELD, 1.0));
                p.rect_stroke(box_r, CornerRadius::ZERO, Stroke::new(1.0, white(BORDER)), StrokeKind::Inside);
                let at = if *word { 0 } else { 1 };
                let xs = [box_r.left() + 2.0, box_r.left() + 2.0 + ws[0]];
                let sx = self.anim.follow(&ctx, Id::unique(("seg-x", line)), xs[at], 22.0, 0.3);
                let sw = self.anim.follow(&ctx, Id::unique(("seg-w", line)), ws[at], 22.0, 0.3);
                let pill = Rect::from_min_max(pos2(sx, box_r.top() + 2.0), pos2(sx + sw, box_r.bottom() - 2.0));
                p.rect_filled(pill, CornerRadius::ZERO, col(ACCENT, ACCENT_SOFT));
                p.rect_stroke(pill, CornerRadius::ZERO, Stroke::new(1.0, col(ACCENT, ACCENT_EDGE)), StrokeKind::Inside);
                for j in 0..2 {
                    let sr = Rect::from_min_size(pos2(xs[j], box_r.top() + 2.0), vec2(ws[j], box_r.height() - 4.0));
                    let id = Id::unique(("fseg", page, line, j));
                    let mut seg_hot = 0.0;
                    if let Some(resp) = self.hit(ui, if j != at { Some(Target::Next(line)) } else { None }, sr, view, id, Sense::click()) {
                        let resp = resp.on_hover_cursor(CursorIcon::PointingHand);
                        seg_hot = self.anim.unit(&ctx, id.with("h"), resp.hovered() && j != at, 22.0);
                        if resp.clicked() && j != at {
                            acts.push(Act::FolderMode(i, j == 1));
                        }
                        if resp.secondary_clicked() && s.can_default {
                            acts.push(Act::Reset(Item::Folder(i)));
                        }
                    }
                    let a = if j == at { FG } else { FG_SECONDARY + (FG - FG_SECONDARY) * seg_hot };
                    theme::text(p, sr.center().x, sr.center().y, Align::Center, labels[j], T_SM, false, ink(a));
                }
                parts.push(box_r);
                parts.push(br);
                parts.push(or);
                left = box_r.left();
            }
        }
        self.mark(p, Stop::Row(line), parts, list);

        // Undo: a ghost button that shows on a changed row under the pointer.
        if s.can_default {
            let ur = Rect::from_min_max(pos2(left - 10.0 - 28.0, mid - 14.0), pos2(left - 10.0, mid + 14.0));
            let uid = Id::unique(("undo", page, line));
            let show = self.anim.unit(&ctx, uid.with("show"), row_over, 22.0);
            if show > 0.01 {
                if let Some(resp) = self.hit(ui, None, ur, view, uid, Sense::click()) {
                    let resp = resp.on_hover_cursor(CursorIcon::PointingHand);
                    let u_hot = self.anim.unit(&ctx, uid.with("h"), resp.hovered(), 22.0);
                    let mut up = p.clone();
                    up.multiply_opacity(show);
                    let ink = theme::button_face(&up, ur, Tint::Ghost, u_hot, resp.is_pointer_button_down_on(), true);
                    theme::glyph(&up, Glyph::Undo, ur.center(), 14.0, ink, self.icons);
                    if resp.clicked() {
                        if let Some(it) = item {
                            acts.push(Act::Reset(it));
                        }
                    }
                    if resp.hovered() {
                        self.want_tip(uid.with("tip"), "Back to the default (or right-click the row)".into(), ur, 0.35);
                    }
                }
            }
            left = left.min(ur.left());
        }

        // The row's own click and right click.
        if let Some(resp) = &row_resp {
            if row_click.is_some() && resp.hovered() {
                ctx.set_cursor_icon(CursorIcon::PointingHand);
            }
            if resp.clicked() {
                acts.extend(row_click);
            }
            if resp.secondary_clicked() && s.can_default {
                if let Some(it) = item {
                    acts.push(Act::Reset(it));
                }
            }
        }

        // The name (with Next start after it) and its line.
        let lx = r.left() + ROW_PAD;
        let room = left - 20.0 - lx;
        let name_y = mid - 9.0;
        let lw = theme::fade_text(p, lx, name_y, &s.label, T_BASE, false, ink(FG), room);
        if s.later {
            // A badge.
            let tw = theme::measure(p, "Next start", theme::T_XS, false);
            let br = Rect::from_min_size(pos2(lx + lw + 8.0, name_y - 9.0), vec2(tw + 14.0, 18.0));
            if br.right() < left - 12.0 {
                p.rect_filled(br, CornerRadius::ZERO, col(WARNING, STATUS_SOFT));
                theme::text(p, br.center().x, br.center().y, Align::Center, "Next start", theme::T_XS, false, col(WARNING, 1.0));
            }
        }
        let sub_ink = match s.sub_tone {
            Tone::Fixed => col(WARNING, 0.95),
            Tone::Now => col(SUCCESS, 0.95),
            _ => ink(FG_TERTIARY),
        };
        theme::fade_text(p, lx, mid + 11.0, &s.sub, T_SM, false, sub_ink, room);
        // Resting on the name shows the help.
        let info = Rect::from_min_max(pos2(r.left(), r.top()), pos2(left - 12.0, r.bottom()));
        self.hits.push((Target::Info(line), Rect::from_min_max(pos2(lx, r.top() + 8.0), pos2(lx + lw.max(20.0), mid))));
        if let Some(q) = ctx.input(|i| i.pointer.hover_pos()) {
            if info.intersect(view).contains(q) && pointer_free && !s.about.is_empty() {
                let anchor = Rect::from_min_max(pos2(lx - 8.0, r.top()), pos2(info.right(), r.bottom() - 4.0));
                self.want_tip(Id::unique(("about", page, line)), s.about.clone(), anchor, TIP_DELAY);
            }
        }
    }

    /// A button with `label`, its right edge at `right`, its middle at `mid` (32 high in a row). Its box.
    #[allow(clippy::too_many_arguments)]
    fn button(
        &mut self,
        ui: &mut Ui,
        p: &Painter,
        view: Rect,
        right: f32,
        mid: f32,
        label: &str,
        tint: Tint,
        enabled: bool,
        target: Option<Target>,
        id: Id,
        on_click: impl FnOnce(&mut Vec<Act>),
        acts: &mut Vec<Act>,
    ) -> Rect {
        let ctx = ui.ctx().clone();
        let w = theme::measure(p, label, T_SM, true) + 28.0;
        let r = Rect::from_min_max(pos2(right - w, mid - 16.0), pos2(right, mid + 16.0));
        let mut hot = 0.0;
        let mut down = false;
        if let Some(resp) = self.hit(ui, target, r, view, id, Sense::click()) {
            let resp = if enabled { resp.on_hover_cursor(CursorIcon::PointingHand) } else { resp };
            hot = self.anim.unit(&ctx, id.with("h"), resp.hovered() && enabled, 22.0);
            down = resp.is_pointer_button_down_on() && enabled;
            if resp.clicked() && enabled {
                on_click(acts);
            }
        }
        let ink = theme::button_face(p, r, tint, hot, down, enabled);
        theme::text(p, r.center().x, r.center().y, Align::Center, label, T_SM, true, ink);
        r
    }

    // ---- the menu of a select's values (`DropdownMenu`, `DropdownItem`, `DropdownTitle`) ---------------------------

    fn popup_ui(&mut self, ctx: &egui::Context, acts: &mut Vec<Act>, now: f64) {
        let Some(pop) = &self.popup else { return };
        let (item, anchor, opened, hl) = (pop.item, pop.anchor, pop.opened, pop.hl);
        let kb_a = self.kb_a;
        let row = self.l.row(item);
        let Control::Choice { values, at, default_at, .. } = row.control else {
            self.popup = None;
            return;
        };
        let t = ease_out(((now - opened) / 0.16) as f32);
        if t < 1.0 {
            ctx.request_repaint();
        }
        let n = values.len();
        let pad = 4.0;
        let title_h = 26.0;
        let mp = ctx.layer_painter(egui::LayerId::new(Order::Foreground, Id::unique("measure")));
        let widest = values.iter().map(|v| theme::measure(&mp, &v.1, T_SM, false)).fold(0.0, f32::max);
        let def_w = theme::measure(&mp, "Default", T_SM, false);
        let w = (2.0 * pad + 8.0 + widest + 10.0 + def_w + 12.0 + 16.0 + 8.0).clamp(anchor.width().max(220.0), 380.0);
        let list_h = n as f32 * MENU_ITEM;
        let vis_h = list_h.min(MENU_MAX_H - title_h - 2.0 * pad);
        let h = 2.0 * pad + title_h + vis_h;
        let screen = ctx.content_rect();
        let (y, from) = if anchor.bottom() + 4.0 + h <= screen.bottom() - 8.0 {
            (anchor.bottom() + 4.0, -1.0)
        } else {
            ((anchor.top() - 4.0 - h).max(screen.top() + 8.0), 1.0)
        };
        let x = (anchor.right() - w).max(screen.left() + 8.0);
        let rect = Rect::from_min_size(pos2(x, y + (1.0 - t) * 6.0 * from), vec2(w, h));
        if let Some(pp) = &mut self.popup {
            pp.rect = rect;
        }
        let mut chosen = None;
        let mut reset = false;
        let mut hits = Vec::new();
        let icons = self.icons;
        egui::Area::new(Id::unique("choice-menu")).order(Order::Foreground).fixed_pos(rect.min).show(ctx, |ui| {
            let (r, _) = ui.allocate_exact_size(rect.size(), Sense::click());
            let mut p = ui.painter().clone();
            p.multiply_opacity(t);
            theme::shadow(&p, r, 8.0, 24.0, 0.45);
            theme::panel(&p, r, 0.0, col(MENU, 1.0), BORDER_HEAVY);
            // The title: the row's name.
            theme::text(&p, r.left() + pad + 8.0, r.top() + pad + title_h * 0.5, Align::Min, &row.label, T_SM, false, ink(FG_TERTIARY));
            let inner = Rect::from_min_max(pos2(r.left() + pad, r.top() + pad + title_h), pos2(r.right() - pad, r.bottom() - pad));
            let max_scroll = (list_h - vis_h).max(0.0);
            let ptr = ui.ctx().input(|i| i.pointer.hover_pos());
            if ptr.is_some_and(|q| r.contains(q)) {
                let d = wheel_points(ui.ctx());
                if let Some(pp) = &mut self.popup {
                    pp.scroll = (pp.scroll - d).clamp(0.0, max_scroll);
                }
            }
            let want = self.popup.as_ref().map_or(0.0, |pp| pp.scroll);
            let scroll = self.anim.follow(ui.ctx(), Id::unique("popup-scroll"), want, 18.0, 0.3);
            let lp = p.with_clip_rect(inner);
            let right = inner.right() - if max_scroll > 0.0 { 6.0 } else { 0.0 };
            for j in 0..n {
                let ey = inner.top() + j as f32 * MENU_ITEM - scroll;
                let er = Rect::from_min_max(pos2(inner.left(), ey), pos2(right, ey + MENU_ITEM));
                let vis = er.intersect(inner);
                if vis.height() < 2.0 {
                    continue;
                }
                let id = Id::unique(("entry", item, j));
                let resp = ui.interact(vis, id, Sense::click()).on_hover_cursor(CursorIcon::PointingHand);
                hits.push((Target::Entry(j), vis));
                let hot = self.anim.unit(ui.ctx(), id.with("h"), resp.hovered(), 26.0);
                let hot = if hl == Some(j) { hot.max(kb_a) } else { hot };
                if j == at {
                    lp.rect_filled(er, CornerRadius::ZERO, col(ACCENT, ACCENT_SOFT));
                    lp.rect_filled(Rect::from_min_max(er.min, pos2(er.left() + 2.0, er.bottom())), CornerRadius::ZERO, col(ACCENT, 1.0));
                }
                if hot > 0.0 {
                    lp.rect_filled(er, CornerRadius::ZERO, white(HOVER * hot));
                }
                if hl == Some(j) {
                    theme::focus_ring(&lp, er.shrink(4.0), kb_a);
                }
                if resp.clicked() {
                    chosen = Some(j);
                }
                if resp.secondary_clicked() {
                    reset = true;
                }
                let mid = er.center().y;
                let label = theme::fit(&lp, &values[j].1, T_SM, false, er.width() - 16.0 - def_w - 40.0);
                let lr = theme::text(&lp, er.left() + 10.0, mid, Align::Min, &label, T_SM, false, ink(FG));
                if Some(j) == default_at && !values[j].1.to_lowercase().starts_with("default") {
                    theme::text(&lp, lr.right() + 8.0, mid, Align::Min, "Default", T_SM, false, ink(FG_TERTIARY));
                }
                if j == at {
                    theme::glyph(&lp, Glyph::Check, pos2(er.right() - 15.0, mid), 13.0, col(ACCENT, 1.0), icons);
                }
            }
            if max_scroll > 0.0 {
                let th = (inner.height() * vis_h / list_h).max(24.0);
                let ty = inner.top() + (inner.height() - th) * (scroll / max_scroll);
                p.rect_filled(Rect::from_min_max(pos2(r.right() - 7.0, ty), pos2(r.right() - 3.0, ty + th)), CornerRadius::ZERO, white(0.18));
            }
        });
        self.hits.extend(hits);
        if let Some(j) = chosen {
            acts.push(Act::Choose(item, j));
            return;
        }
        if reset {
            acts.push(Act::Reset(item));
            acts.push(Act::ClosePopup);
            return;
        }
        // A press anywhere else closes it.
        let (pressed, ptr) = ctx.input(|i| (i.pointer.any_pressed(), i.pointer.interact_pos()));
        if let Some(q) = ptr {
            if pressed && !rect.contains(q) && !anchor.contains(q) && now > opened + 0.05 {
                acts.push(Act::ClosePopup);
            }
        }
    }

    // ---- the tooltip ----------------------------------------------------------------------------------------------

    fn tooltip(&mut self, ctx: &egui::Context, now: f64) {
        let pressed = ctx.input(|i| i.pointer.any_down());
        match self.tip_want.take() {
            Some((id, text, anchor, delay)) if !pressed => {
                let keep = self.tip.as_ref().is_some_and(|t| t.id == id);
                if keep {
                    if let Some(t) = &mut self.tip {
                        t.text = text;
                        t.anchor = anchor;
                    }
                } else {
                    self.tip = Some(Tip { id, text, anchor, since: now, delay });
                }
            }
            _ => self.tip = None,
        }
        let Some(tip) = &self.tip else { return };
        let shown_at = tip.since + tip.delay;
        if now < shown_at {
            ctx.request_repaint_after(std::time::Duration::from_secs_f64(shown_at - now + 0.01));
            return;
        }
        let a = ease_out(((now - shown_at) / 0.14) as f32);
        if a < 1.0 {
            ctx.request_repaint();
        }
        let mp = ctx.layer_painter(egui::LayerId::new(Order::Tooltip, Id::unique("tip")));
        let max_w = 380.0;
        let g = theme::wrapped(&mp, &tip.text, T_SM, ink(FG), max_w, 18.0);
        let size = g.size() + vec2(16.0, 10.0);
        let screen = ctx.content_rect();
        let mut pos = pos2(tip.anchor.left(), tip.anchor.bottom() + 4.0);
        if pos.y + size.y > screen.bottom() - 8.0 {
            pos.y = tip.anchor.top() - 4.0 - size.y;
        }
        pos.x = pos.x.min(screen.right() - 8.0 - size.x).max(screen.left() + 8.0);
        pos.y += (1.0 - a) * 3.0;
        let r = Rect::from_min_size(pos, size);
        let mut p = mp.clone();
        p.multiply_opacity(a);
        theme::shadow(&p, r, 4.0, 12.0, 0.35);
        theme::panel(&p, r, 0.0, col(MENU, 1.0), BORDER_HEAVY);
        p.galley(r.min + vec2(8.0, 5.0), g, ink(FG));
    }

    // ---- the toast: what happened last (a note of the launcher's) -----------------------------------------------

    fn toast(&mut self, ctx: &egui::Context, now: f64) {
        let Some((text, tone, at)) = &self.l.note else { return };
        let age = at.elapsed().as_secs_f64();
        if age >= TOAST_TIME {
            return;
        }
        ctx.request_repaint_after(std::time::Duration::from_secs_f64((TOAST_TIME - age).min(0.05).max(0.016)));
        let _ = now;
        let a_in = ease_out((age / 0.22) as f32);
        let a_out = ((TOAST_TIME - age) / 0.3).clamp(0.0, 1.0) as f32;
        let a = a_in * a_out;
        let m = self.main_rect;
        let p0 = ctx.layer_painter(egui::LayerId::new(Order::Foreground, Id::unique("toast")));
        let room = (m.width() - 80.0).min(560.0);
        let text = theme::fit(&p0, text, T_SM, false, room - 44.0);
        let w = theme::measure(&p0, &text, T_SM, false) + 44.0 + 16.0;
        let h = 40.0;
        let r = Rect::from_min_size(pos2((m.center().x - w * 0.5).round(), m.bottom() - 24.0 - h + (1.0 - a_in) * 12.0), vec2(w, h));
        let mut p = p0.clone();
        p.multiply_opacity(a);
        theme::shadow(&p, r, 10.0, 32.0, 0.40);
        theme::panel(&p, r, CUT_TOAST, col(MENU, 1.0), BORDER_HEAVY);
        let (glyph, tint) = match tone {
            Tone::Fixed => (Glyph::Warning, col(WARNING, 1.0)),
            Tone::Now => (Glyph::Check, col(SUCCESS, 1.0)),
            Tone::Later => (Glyph::Info, col(WARNING, 0.9)),
            Tone::Dim => (Glyph::Info, ink(FG_SECONDARY)),
        };
        p.rect_filled(Rect::from_min_max(r.min, pos2(r.left() + 3.0, r.bottom())), CornerRadius::ZERO, tint);
        theme::glyph(&p, glyph, pos2(r.left() + 22.0, r.center().y), 14.0, tint, self.icons);
        theme::text(&p, r.left() + 38.0, r.center().y, Align::Min, &text, T_SM, false, ink(FG));
    }

    // ---- pictures ---------------------------------------------------------------------------------------------

    fn shots_step(&mut self, ctx: &egui::Context) {
        let now = ctx.input(|i| i.time);
        let Some(shots) = &mut self.shots else { return };
        ctx.request_repaint();
        match shots.phase {
            Phase::Start => {
                let step = &mut shots.steps[shots.at];
                let page = step.page;
                let mut frames: VecDeque<Vec<Input>> = std::mem::take(&mut step.frames).into();
                frames.push_front(vec![Input::Gone]);
                self.inject = frames;
                shots.phase = Phase::Delay(now + 0.5);
                if let Some(p) = page {
                    self.popup = None;
                    self.set_page(p, now);
                }
            }
            Phase::Delay(until) => {
                if now >= until {
                    shots.phase = Phase::Input;
                }
            }
            Phase::Input => {
                if self.inject.is_empty() {
                    shots.phase = Phase::Settle(now + 1.0);
                }
            }
            Phase::Settle(until) => {
                if now >= until {
                    let tx = shots.tx.clone();
                    let c = ctx.clone();
                    ctx.request_screenshot(move |img| {
                        let _ = tx.send(img);
                        c.request_repaint();
                    });
                    shots.phase = Phase::Wait(now);
                }
            }
            Phase::Wait(since) => {
                if let Ok(img) = shots.rx.try_recv() {
                    let [w, h] = img.resolution();
                    let bytes: Vec<u8> = img.pixels().iter().flat_map(|c| c.to_array()).collect();
                    let path = shots.dir.join(format!("{}-{}.png", shots.stem, shots.steps[shots.at].name));
                    if shots.screen {
                        let (maxed, inner) = ctx.input(|i| (i.viewport().maximized, i.viewport().inner_rect));
                        println!("{}: maximized {:?}, inner {:?}, {w}x{h} pixels", shots.steps[shots.at].name, maxed, inner);
                    }
                    match crate::png::write(&path, w as u32, h as u32, &bytes) {
                        Ok(()) => shots.saved.push(path),
                        Err(e) => shots.failed = Some(format!("{}: {e}", path.display())),
                    }
                    shots.at += 1;
                    if shots.at >= shots.steps.len() || shots.failed.is_some() {
                        self.exit_code.store(if shots.failed.is_some() { 1 } else { 0 }, AtomicOrdering::SeqCst);
                        ctx.send_viewport_cmd(ViewportCommand::Close);
                    } else {
                        shots.phase = Phase::Start;
                    }
                } else if now - since > 6.0 {
                    shots.failed = Some("no picture came back from the window within 6 s".into());
                    self.exit_code.store(1, AtomicOrdering::SeqCst);
                    ctx.send_viewport_cmd(ViewportCommand::Close);
                }
            }
        }
    }
}

impl eframe::App for App {
    fn logic(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.l.poll();
        self.comes_and_goes(ctx);
    }

    fn ui(&mut self, ui: &mut Ui, _frame: &mut eframe::Frame) {
        self.frame(ui);
        let ctx = ui.ctx().clone();
        self.shots_step(&ctx);
        if let Some(dir) = self.check.take() {
            let code = self.feature_checks(&ctx, &dir);
            self.exit_code.store(code, AtomicOrdering::SeqCst);
            ctx.send_viewport_cmd(ViewportCommand::Close);
        }
    }

    /// The pictures' run: the step's pointer events, aimed at where the last frame drew their targets.
    fn raw_input_hook(&mut self, ctx: &egui::Context, raw: &mut egui::RawInput) {
        self.inject(ctx, raw);
        // The pointer in use hides the keyboard's ring.
        if raw.events.iter().any(|e| matches!(e, egui::Event::PointerMoved(_) | egui::Event::PointerButton { .. } | egui::Event::MouseWheel { .. })) {
            self.kb_show = false;
        }
        // The keys are the launcher's own (`keys`): egui gets none, so none moves egui's focus, clicks by Enter or
        // zooms by its own Ctrl+Plus. While something is typed into a field it gets them all but those that end that.
        let asked = self.prompt.as_ref().map(|(ask, _)| *ask);
        let field = asked.map_or(self.typing.is_some(), |ask| !matches!(ask, Ask::ShaderHeap | Ask::PcWarnings));
        // (The text a key gives comes right after the key.)
        let mut counts = true;
        let time = raw.time;
        raw.events.retain(|e| match e {
            egui::Event::Key { key, physical_key, pressed, modifiers, .. } => {
                let place = physical_key.unwrap_or(*key);
                if *pressed {
                    self.down.insert(place);
                } else {
                    self.down.remove(&place);
                    self.held.remove(&place);
                }
                counts = !self.held.contains(&place);
                let end = match key {
                    egui::Key::Enter => Some(true),
                    egui::Key::Escape => Some(false),
                    _ => None,
                };
                if *pressed && counts {
                    match end {
                        _ if asked.is_none() && !field => self.keys.push((*key, modifiers.shift, modifiers.ctrl || modifiers.command)),
                        Some(_) if asked.is_some() => self.answer = end,
                        Some(_) => self.typing_done = end,
                        None if matches!(asked, Some(Ask::ShaderHeap | Ask::PcWarnings)) => self.prompted = time.unwrap_or(self.prompted),
                        None => {}
                    }
                }
                field && counts && end.is_none() && *key != egui::Key::Tab
            }
            egui::Event::Text(_) => field && counts,
            // (What is let go in another window nobody hears of here.)
            egui::Event::WindowFocused(false) => {
                self.down.clear();
                self.held.clear();
                true
            }
            _ => true,
        });
    }

    fn clear_color(&self, _visuals: &egui::Visuals) -> [f32; 4] {
        [SIDEBAR[0] as f32 / 255.0, SIDEBAR[1] as f32 / 255.0, SIDEBAR[2] as f32 / 255.0, 1.0]
    }
}

impl App {
    /// The pictures' run: the step's pointer events and keys, aimed at where the last frame drew their targets.
    fn inject(&mut self, ctx: &egui::Context, raw: &mut egui::RawInput) {
        let Some(shots) = &mut self.shots else { return };
        if !matches!(shots.phase, Phase::Input) {
            return;
        }
        // (A page that still scrolls takes along what the next event is aimed at.)
        if !self.anim.rests(Id::unique(("scroll", self.page)), self.scroll[self.page]) {
            return;
        }
        let Some(frame) = self.inject.pop_front() else { return };
        for input in frame {
            let at = |t: Target| self.hits.iter().rev().find(|h| h.0 == t).map(|h| h.1.center());
            let target = match input {
                Input::Gone => {
                    raw.events.push(egui::Event::PointerGone);
                    continue;
                }
                Input::Idle => continue,
                Input::Key(key, shift, ctrl) => {
                    let modifiers = egui::Modifiers { shift, ctrl, command: ctrl, ..Default::default() };
                    for pressed in [true, false] {
                        raw.events.push(egui::Event::Key { key, physical_key: None, pressed, repeat: false, modifiers });
                    }
                    continue;
                }
                Input::Text(text) => {
                    raw.events.push(egui::Event::Text(text));
                    continue;
                }
                Input::Size(w, h) => {
                    ctx.send_viewport_cmd(ViewportCommand::InnerSize(vec2(w, h)));
                    continue;
                }
                Input::Move(t) | Input::Press(t, _, _) | Input::Wheel(t, _) => t,
            };
            let Some(pos) = at(target) else {
                shots.failed = Some(format!("{}: {target:?} was not drawn", shots.steps[shots.at].name));
                self.exit_code.store(1, AtomicOrdering::SeqCst);
                self.inject.clear();
                ctx.send_viewport_cmd(ViewportCommand::Close);
                return;
            };
            raw.events.push(match input {
                Input::Move(_) => egui::Event::PointerMoved(pos),
                Input::Press(_, secondary, pressed) => egui::Event::PointerButton {
                    pos,
                    button: if secondary { egui::PointerButton::Secondary } else { egui::PointerButton::Primary },
                    pressed,
                    modifiers: Default::default(),
                },
                Input::Wheel(_, lines) => egui::Event::MouseWheel {
                    unit: egui::MouseWheelUnit::Line,
                    delta: vec2(0.0, lines),
                    phase: egui::TouchPhase::Move,
                    source: egui::MouseWheelSource::Wheel,
                    modifiers: Default::default(),
                },
                Input::Gone | Input::Idle | Input::Key(..) | Input::Text(_) | Input::Size(..) => egui::Event::PointerGone,
            });
        }
    }
}

// ---- helpers ----------------------------------------------------------------------------------------------------

/// The wheel's turn this frame in points (down is negative, as egui gives it); a line is 48 points.
fn wheel_points(ctx: &egui::Context) -> f32 {
    ctx.input(|i| {
        i.events
            .iter()
            .map(|e| match e {
                egui::Event::MouseWheel { unit, delta, .. } => match unit {
                    egui::MouseWheelUnit::Line => delta.y * 48.0,
                    egui::MouseWheelUnit::Point => delta.y,
                    egui::MouseWheelUnit::Page => delta.y * 400.0,
                },
                _ => 0.0,
            })
            .sum()
    })
}

fn segments_width(p: &Painter, labels: &[String]) -> f32 {
    labels.iter().map(|l| theme::measure(p, l, T_SM, false) + 22.0).sum::<f32>() + 4.0
}


/// `a` toward `b` by `t` (0..1), unmultiplied.
fn lerp_color(a: Color32, b: Color32, t: f32) -> Color32 {
    let t = t.clamp(0.0, 1.0);
    let [ar, ag, ab, aa] = a.to_srgba_unmultiplied();
    let [br, bg, bb, ba] = b.to_srgba_unmultiplied();
    let m = |x: u8, y: u8| (x as f32 + (y as f32 - x as f32) * t).round() as u8;
    Color32::from_rgba_unmultiplied(m(ar, br), m(ag, bg), m(ab, bb), m(aa, ba))
}

/// The help's first sentence (up to its first full stop and space).
fn first_sentence(s: &str) -> String {
    let s = s.trim();
    match s.find(". ") {
        Some(i) => s[..=i].to_owned(),
        None => s.to_owned(),
    }
}

/// Compact label for the horizontal top tab bar.
fn tab_label(name: &str) -> String {
    match name {
        "MOUSE AND KEYBOARD" => "Mouse & KB".to_owned(),
        _ => title_case(name),
    }
}

/// "RAY TRACING" as "Ray tracing"; a short name of capitals stays as it is.
fn title_case(t: &str) -> String {
    if t.len() <= 3 || !t.is_ascii() {
        return t.to_owned();
    }
    // (bandaid-enhance: a later word of two letters stays as it is, "THIS PC" -> "This PC")
    t.split(' ')
        .enumerate()
        .map(|(i, w)| {
            if i > 0 && w.len() <= 2 {
                return w.to_owned();
            }
            let mut c = w.chars();
            match c.next() {
                Some(f) if i == 0 => f.to_ascii_uppercase().to_string() + &c.as_str().to_ascii_lowercase(),
                Some(f) => f.to_ascii_lowercase().to_string() + &c.as_str().to_ascii_lowercase(),
                None => String::new(),
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}
