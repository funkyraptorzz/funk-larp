//! The app's place on the phone: PengVIn's `phone` table (ABI v1.7, 0.3.2 or newer), and what it calls.
//! Every call from it comes on the game's script thread and returns at once. ([`key`] is not from it, but
//! from the mod's own presses.)

use std::mem::offset_of;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{LazyLock, Mutex};
use std::thread::JoinHandle;

use super::alerts::{Alert, Alerts, Kept, Past};
use super::draw::{Font, Icon, badge, tile};
use super::notice::{Notice, Notices};
use super::pages::Art;
use super::recap::Diary;
use super::sound::Sound;
use super::words::Language;
use super::{App, NAME, Page, press};
use crate::pengvin::{self, HostApi, Utf8};
use crate::config::Config;
use crate::{dlog, log, os, runtime, settings};

/// The app's own name for its place on the phone, the same from run to run.
const KEY: &str = "weather";
/// The game's Weather app, which ours has the place of on the phone.
const GAMES: u32 = 0x5E18_DE2B;
/// The side of its icon, and of an alert's picture.
const ICON: u32 = 256;
/// What its file is called, beside that of the alerts.
const DIARY: &str = "days";
/// How often the alerts look at the weather to come (real ms).
const ALERTS_LOOK_MS: u64 = 10_000;
/// How often what the weather was like is written down (real ms).
const DIARY_MS: u64 = 60_000;

/// An app, for the host to add.
#[repr(C)]
struct PhoneApp {
    size: u32,
    flags: u32,
    key: Utf8,
    name: Utf8,
    icon: *const u8,
    icon_width: u32,
    icon_height: u32,
    title_icon: u64,
    title_app: u32,
    /// (`reserved` to a PengVIn that doesn't know it, which refuses an app with anything there.)
    replaces: u32,
    on_chosen: Option<unsafe extern "C" fn(user: usize)>,
    on_opened: Option<unsafe extern "C" fn(user: usize)>,
    on_press: Option<unsafe extern "C" fn(user: usize, press: u32, again: bool) -> bool>,
    on_wheel: Option<unsafe extern "C" fn(user: usize, notches: i32)>,
    on_closed: Option<unsafe extern "C" fn(user: usize, why: u32)>,
    user: usize,
    /// (The rest is only there for a PengVIn that takes [`TABS`]; see [`BEFORE_TABS`].)
    on_rotated: usize,
    /// What LB and RB do, for the game's help of buttons.
    tab_before: Utf8,
    tab_after: Utf8,
}

/// [`PhoneApp::flags`]: the mark of something new on its tile.
const MARK: u32 = 2;
/// The same: it has [`PhoneApp::tab_before`] and [`PhoneApp::tab_after`]. Only for a PengVIn
/// that knows this flag; any other refuses the app with it.
const TABS: u32 = 0x4000_0000;
/// The size of the app for a PengVIn without them.
const BEFORE_TABS: usize = offset_of!(PhoneApp, on_rotated);

/// What the phone is doing.
#[repr(C)]
struct PhoneState {
    size: u32,
    flags: u32,
    _selected_slot: [u32; 2],
    /// The app of a mod's that is open, or 0.
    open: u32,
    _reserved: u32,
}

/// [`PhoneState::flags`]: the phone's home is up, maybe under an app.
const HOME: u32 = 1;

/// A tile of the phone, the game's or a mod's.
#[repr(C)]
#[derive(Clone, Copy)]
struct PhoneTile {
    id: u32,
    flags: u32,
    label: u32,
    folder: u32,
    icon: u64,
    name: [u8; 96],
}

#[repr(C)]
#[derive(Clone, Copy)]
struct PhoneApi {
    ctx: usize,
    _prepare: usize,
    add: unsafe extern "C" fn(ctx: usize, app: *const PhoneApp) -> u32,
    remove: unsafe extern "C" fn(ctx: usize, id: u32) -> bool,
    mark: unsafe extern "C" fn(ctx: usize, id: u32, flags: u32) -> bool,
    paint: unsafe extern "C" fn(ctx: usize, id: u32, rgba: *const u8, len: usize) -> bool,
    _open_close: [usize; 2],
    state: unsafe extern "C" fn(ctx: usize, out: *mut PhoneState) -> bool,
    tiles: unsafe extern "C" fn(ctx: usize, out: *mut PhoneTile, stride: u32, cap: u32) -> u32,
}

/// Where the host's table has it.
const PHONE: usize = 1624;

const _: () = {
    use std::mem::offset_of;
    assert!(size_of::<PhoneApi>() == 80);
    assert!(offset_of!(PhoneApi, add) == 16);
    assert!(offset_of!(PhoneApi, mark) == 32);
    assert!(offset_of!(PhoneApi, paint) == 40);
    assert!(offset_of!(PhoneApi, state) == 64);
    assert!(offset_of!(PhoneApi, tiles) == 72);
    assert!(size_of::<PhoneApp>() == 160);
    assert!(BEFORE_TABS == 120);
    assert!(offset_of!(PhoneApp, tab_before) == 128);
    assert!(offset_of!(PhoneApp, tab_after) == 144);
    assert!(offset_of!(PhoneApp, icon) == 40);
    assert!(offset_of!(PhoneApp, title_icon) == 56);
    assert!(offset_of!(PhoneApp, replaces) == 68);
    assert!(offset_of!(PhoneApp, on_chosen) == 72);
    assert!(offset_of!(PhoneApp, user) == 112);
    assert!(size_of::<PhoneTile>() == 120);
    assert!(size_of::<PhoneState>() == 24);
    assert!(offset_of!(PhoneState, open) == 16);
};

static APP: LazyLock<App> = LazyLock::new(App::default);
/// Its id on the phone, 0 while it isn't there.
static ID: AtomicU32 = AtomicU32::new(0);
/// Whether it is there instead of the game's.
static INSTEAD: AtomicBool = AtomicBool::new(false);
/// Whether the game's help of buttons is to have LB and RB while it is open.
static HELPS: AtomicBool = AtomicBool::new(false);
/// Whether its tile has the mark of something new: an alert came since it was last opened.
static MARKED: AtomicBool = AtomicBool::new(false);
/// The settings file, and what it has.
static FILE: Mutex<Option<(PathBuf, Config)>> = Mutex::new(None);
/// The alerts of the weather to come, once the mod has loaded.
static WATCH: Mutex<Option<Watch>> = Mutex::new(None);
/// The player asked for a look at the next kind of alert, with a development key.
static SAMPLE: AtomicBool = AtomicBool::new(false);
/// Wanted on the next tick: the phone's sounds made ready, and those to play.
static OPENS: AtomicBool = AtomicBool::new(false);
/// The same, for the schedule file: what the app tells as it opens.
static TELLS: AtomicBool = AtomicBool::new(false);
static SOUNDS: Mutex<Vec<Sound>> = Mutex::new(Vec::new());
/// The language the app's name on the phone is in, and when the game's was last asked (ms).
static NAMED: Mutex<(Language, u64)> = Mutex::new((Language::English, 0));
/// Why it closed: by Back, to the phone's home.
const BY_BACK: u32 = 0;
/// The thread that draws it, from the first time it is opened.
static PAINTER: Mutex<Option<JoinHandle<()>>> = Mutex::new(None);

/// Puts the app on the phone, with the alerts, which keep in `told` what is to last over a restart, and the
/// settings, which are in `file`. Only while the mod loads. Whether it is there.
pub fn add(h: &HostApi, cfg: &Config, file: PathBuf, told: PathBuf) -> bool {
    let Some(api) = pengvin::table::<PhoneApi>(h, PHONE) else { return false };
    // (The game isn't up yet to tell its language.)
    // (All of it, or less for a PengVIn that doesn't know that.)
    let mut id = 0;
    for (instead, helps) in [(true, true), (true, false), (false, false)] {
        INSTEAD.store(instead, Ordering::Relaxed);
        HELPS.store(helps, Ordering::Relaxed);
        id = put(&api, Language::English);
        if id != 0 {
            break;
        }
    }
    ID.store(id, Ordering::Release);
    match (id, INSTEAD.load(Ordering::Relaxed)) {
        (0, _) => {}
        (_, true) => log!("{NAME} is on the phone instead of the game's Weather app, as long as the mod runs"),
        (_, false) => log!("{NAME} is on the phone beside the game's Weather app: this PengVIn can't put it in that one's place"),
    }
    if id != 0 {
        APP.have(cfg);
        *FILE.lock().unwrap_or_else(|e| e.into_inner()) = Some((file, *cfg));
        *WATCH.lock().unwrap_or_else(|e| e.into_inner()) = Some(Watch::new(cfg, told));
    }
    id != 0
}

/// Whether the app is on the phone.
pub fn is_there() -> bool {
    ID.load(Ordering::Relaxed) != 0
}

/// Adds the app under its name in this language, or changes the one that is there. Its id, 0 for none.
fn put(api: &PhoneApi, l: Language) -> u32 {
    static ICON_DRAWN: LazyLock<Option<Vec<u8>>> = LazyLock::new(|| Font::new().and_then(|f| tile(&f, ICON)));
    let icon = ICON_DRAWN.as_ref();
    let helps = HELPS.load(Ordering::Relaxed);
    let app = PhoneApp {
        size: if helps { size_of::<PhoneApp>() } else { BEFORE_TABS } as u32,
        flags: if MARKED.load(Ordering::Relaxed) { MARK } else { 0 } | if helps { TABS } else { 0 },
        key: Utf8::new(KEY),
        name: Utf8::new(l.app()),
        // (Without an icon of its own it gets one of PengVIn's.)
        icon: icon.map_or(std::ptr::null(), |i| i.as_ptr()),
        icon_width: if icon.is_some() { ICON } else { 0 },
        icon_height: if icon.is_some() { ICON } else { 0 },
        title_icon: 0,
        title_app: 0,
        replaces: if INSTEAD.load(Ordering::Relaxed) { GAMES } else { 0 },
        on_chosen: Some(chosen),
        on_opened: Some(opened),
        on_press: Some(press),
        on_wheel: Some(wheel),
        on_closed: Some(closed),
        user: 0,
        on_rotated: 0,
        tab_before: Utf8::new(l.say("Previous tab", "Scheda precedente")),
        tab_after: Utf8::new(l.say("Next tab", "Scheda successiva")),
    };
    // SAFETY: the host copies the app and what it points to; the functions live as long as the
    // library, which is never unloaded.
    unsafe { (api.add)(api.ctx, &app) }
}

/// Calls the app on the phone as the game's language has it, once that is known or when it changes.
fn name(now: u64) {
    const EVERY_MS: u64 = 1_000;
    let mut named = NAMED.lock().unwrap_or_else(|e| e.into_inner());
    if now.wrapping_sub(named.1) < EVERY_MS {
        return;
    }
    named.1 = now;
    let Some(l) = runtime::language().filter(|l| *l != named.0) else { return };
    named.0 = l;
    let put = api().map_or(0, |api| put(&api, l));
    log!("the app is called {} on the phone{}", l.app(), if put == 0 { ": the phone didn't take that name" } else { "" });
}

/// Gives the game's Weather app its place back, beside ours: the mod has stopped, and ours tells no more.
fn step_aside() {
    if !INSTEAD.swap(false, Ordering::Relaxed) {
        return;
    }
    let l = NAMED.lock().unwrap_or_else(|e| e.into_inner()).0;
    if let Some(api) = api() {
        put(&api, l);
    }
}

fn api() -> Option<PhoneApi> {
    pengvin::table(pengvin::host()?, PHONE)
}

/// Something of the app panicked: it goes off the phone, and the rest of the mod carries on.
fn fail(what: &str) {
    let id = ID.swap(0, Ordering::AcqRel);
    APP.end();
    if id == 0 {
        return;
    }
    log!("a panic in {NAME} ({what}): the app and its alerts are off until the game starts again; the weather carries on");
    if let Some(api) = api() {
        // SAFETY: plain values. Nothing of ours is locked here.
        unsafe { (api.remove)(api.ctx, id) };
    }
}

fn guarded<R>(what: &str, f: impl FnOnce() -> R) -> Option<R> {
    let r = catch_unwind(AssertUnwindSafe(f));
    if r.is_err() {
        fail(what);
    }
    r.ok()
}

unsafe extern "C" fn chosen(_user: usize) {
    static LOGGED: AtomicBool = AtomicBool::new(false);
    if !LOGGED.load(Ordering::Relaxed) {
        guarded("chosen", || LOGGED.store(log_tiles(), Ordering::Relaxed));
    }
}

unsafe extern "C" fn opened(_user: usize) {
    guarded("opened", || {
        start_painter();
        mark(false);
        OPENS.store(true, Ordering::Relaxed);
        TELLS.store(true, Ordering::Relaxed);
        APP.opened();
        dlog!("{NAME} is open");
    });
}

unsafe extern "C" fn press(_user: usize, press: u32, _again: bool) -> bool {
    guarded("a press", || {
        let (used, sound) = APP.press(press);
        hear(sound);
        used
    })
    .unwrap_or(false)
}

/// A key or a pad's button went down or up, before the phone and the game get it: whether they are not
/// to. That is so for what goes from tab to tab while the app is open, until it is let go. Comes on the
/// thread that reads them for the game.
pub fn key(vk: u8, down: bool, repeats: u16, modifiers: u8) -> bool {
    guarded("a key", || {
        // (One that was held before the app opened stays the game's.)
        if !down || repeats > 0 || !is_there() {
            return false;
        }
        // (The phone knows it at once when a menu closes the app. The app is only told on the script's next tick,
        // and there is none while the game is paused.)
        let has_it = || APP.is_open() && phone().is_some_and(|phone| phone.open == ID.load(Ordering::Relaxed));
        let Some(press) = turns(vk, modifiers).filter(|_| has_it()) else { return false };
        hear(APP.press(press).1);
        true
    })
    .unwrap_or(false)
}

const CTRL_OR_ALT: u8 = 1 | 4;

/// What goes from tab to tab: a pad's shoulder buttons, or Q and E.
const fn turns(vk: u8, modifiers: u8) -> Option<u32> {
    match vk {
        0xC8 => Some(press::BEFORE),
        0xC7 => Some(press::AFTER),
        b'Q' if modifiers & CTRL_OR_ALT == 0 => Some(press::BEFORE),
        b'E' if modifiers & CTRL_OR_ALT == 0 => Some(press::AFTER),
        _ => None,
    }
}

/// Has a sound played on the next tick.
fn hear(sound: Option<Sound>) {
    /// More at once than anybody hears apart.
    const MOST: usize = 4;
    let mut sounds = SOUNDS.lock().unwrap_or_else(|e| e.into_inner());
    if sounds.len() < MOST {
        sounds.extend(sound);
    }
}

unsafe extern "C" fn wheel(_user: usize, notches: i32) {
    guarded("the wheel", || hear(APP.wheel(notches)));
}

unsafe extern "C" fn closed(_user: usize, why: u32) {
    // (Put away, or with a call or a menu over it, the game has its own sound for that.)
    guarded("closed", || {
        hear((why == BY_BACK).then_some(Sound::Back));
        APP.closed();
    });
}

fn start_painter() {
    let mut painter = PAINTER.lock().unwrap_or_else(|e| e.into_inner());
    if painter.is_some() {
        return;
    }
    let run = || {
        guarded("the drawing", || {
            let Some(mut art) = Art::new() else {
                log!("{NAME} can't read its font: it stays dark");
                return;
            };
            let mut first = true;
            APP.paint_until_ended(&mut art, |rgba, ms| {
                let Some(api) = api() else { return };
                // SAFETY: the picture is ours, and as long as it says; the host copies it. (It takes
                // none once the app has closed.)
                let shown = unsafe { (api.paint)(api.ctx, ID.load(Ordering::Acquire), rgba.as_ptr(), rgba.len()) };
                if std::mem::take(&mut first) {
                    log!("{NAME} drew its first page in {ms} ms{}", if shown { "" } else { ", but the phone didn't take it" });
                }
            });
        });
    };
    match std::thread::Builder::new().name("weather-app".into()).spawn(run) {
        Ok(t) => *painter = Some(t),
        Err(e) => log!("{NAME} can't be drawn: {e}"),
    }
}

/// Writes the settings that differ into their file. Whether it has them now.
fn save(cfg: &Config) -> bool {
    let mut file = FILE.lock().unwrap_or_else(|e| e.into_inner());
    let Some((path, has)) = file.as_mut() else { return false };
    let changes = settings::differences(has, cfg);
    if changes.is_empty() {
        return true;
    }
    let list: Vec<String> = changes.iter().map(|(key, value)| format!("{key} = {value}")).collect();
    let saved = settings::save(path, &changes);
    match &saved {
        Ok(()) => {
            *has = *cfg;
            log!("settings changed on the phone: {}", list.join(", "));
        }
        Err(e) => log!("settings changed on the phone, but {} can't be written ({e}), so they last until the game closes: {}", path.display(), list.join(", ")),
    }
    saved.is_ok()
}

/// The settings the player has changed count from now on.
fn grant(now: u64) {
    let Some((cfg, redraw)) = APP.wishes(now) else { return };
    // (`None`: a tick has the mod, so on the next one.)
    if runtime::change(&cfg, redraw).is_none() {
        return;
    }
    pengvin::go_along(cfg.sleep);
    if let Some(watch) = WATCH.lock().unwrap_or_else(|e| e.into_inner()).as_mut() {
        watch.alerts.set(cfg.alerts);
        watch.notices.look(cfg.alerts.cards);
        if redraw {
            // (Those on the page are of weather that doesn't come any more.)
            watch.alerts.forget();
            watch.past = Past::default();
            mark(false);
        }
    }
    APP.granted(save(&cfg));
}

/// On the game's script thread, after a tick: what the app tells, if it is open.
pub fn feed() {
    if ID.load(Ordering::Relaxed) == 0 {
        return;
    }
    let now = os::ticks_ms();
    guarded("the settings", || grant(now));
    guarded("the weather it tells", || {
        if APP.wants_report(now)
            && let Some(mut report) = runtime::report()
        {
            if let (Some(report), Some(watch)) = (&mut report, WATCH.lock().unwrap_or_else(|e| e.into_inner()).as_mut()) {
                watch.past.unseen &= !APP.is_on(Page::Alerts);
                report.alerts = watch.alerts.on().then(|| watch.past.at(report.now));
                report.recap = watch.diary.recap(report);
            }
            APP.tell(report, now);
        }
        if !crate::hook::stopped()
            && let Some(watch) = WATCH.lock().unwrap_or_else(|e| e.into_inner()).as_mut()
        {
            watch.turn(now);
        }
        if OPENS.load(Ordering::Relaxed) && runtime::app_opened().is_some() {
            OPENS.store(false, Ordering::Relaxed);
        }
        if TELLS.load(Ordering::Relaxed) && runtime::app_told().is_some() {
            TELLS.store(false, Ordering::Relaxed);
        }
        let mut sounds = SOUNDS.lock().unwrap_or_else(|e| e.into_inner());
        if !sounds.is_empty() && runtime::play(&sounds).is_some() {
            sounds.clear();
        }
        drop(sounds);
        if crate::hook::stopped() {
            step_aside();
        } else {
            name(now);
        }
    });
}

/// Puts the mark of something new on the app's tile, or takes it off.
fn mark(on: bool) {
    if MARKED.swap(on, Ordering::Relaxed) == on {
        return;
    }
    if let Some(api) = api() {
        // SAFETY: plain values.
        unsafe { (api.mark)(api.ctx, ID.load(Ordering::Acquire), if on { MARK } else { 0 }) };
    }
}

/// The game's timer has stood for so long (real ms): the game is paused. (Its code, 0x22264D0, moves the timer in every
/// frame but in a pause. Slowed down it can stand for some ticks.)
const PAUSED_MS: u64 = 300;
/// About how long it is from one tick to the next.
const TICK_MS: u64 = 30;
/// Before it has gone on for so long, no alert comes: the player may only go from one menu to the next.
const GOES_ON_MS: u64 = 2_000;

/// Whether the game goes on or is paused. In a pause the mod still ticks, but the phone shows nothing.
#[derive(Debug, Default)]
struct Going {
    /// The game's timer, when it last moved, when the game was last paused, and the last look (real ms).
    timer: Option<u64>,
    moved: u64,
    paused: Option<u64>,
    looked: Option<u64>,
    /// For how long the game has gone on, all in all (ms).
    ms: u64,
}

impl Going {
    /// Each tick. (`None`: the timer couldn't be read now.)
    fn look(&mut self, timer: Option<u64>, now: u64) {
        if timer.is_some() && timer != self.timer {
            (self.timer, self.moved) = (timer, now);
        }
        let since = now.wrapping_sub(self.looked.replace(now).unwrap_or(now));
        if self.timer.is_some() && now.wrapping_sub(self.moved) >= PAUSED_MS {
            self.paused = Some(now);
        } else {
            self.ms += since.min(PAUSED_MS);
        }
    }

    /// Whether an alert can come now. (Not if the timer has just stopped either: that may be a pause.)
    fn is_on(&self) -> bool {
        let Some(now) = self.looked else { return false };
        let stands = self.timer.is_some() && now.wrapping_sub(self.moved) > 2 * TICK_MS;
        !stands && self.paused.is_none_or(|paused| now.wrapping_sub(paused) >= GOES_ON_MS)
    }
}

/// The alerts, how they are shown, and when they last looked at the weather (real ms).
struct Watch {
    alerts: Alerts,
    notices: Notices,
    /// The notices go by the time it goes on.
    going: Going,
    looked: Option<u64>,
    past: Past,
    /// What it has told that is to last over a restart, as the file has it.
    kept: Kept,
    file: PathBuf,
    /// What the days of the seasons were like, how it was last written down and when, and whether it could be.
    diary: Diary,
    written: Diary,
    wrote: Option<u64>,
    unwritten: bool,
    /// How many of the kinds the player has had a look at.
    samples: usize,
}

impl Watch {
    fn new(cfg: &Config, file: PathBuf) -> Watch {
        let (mut alerts, notices) = (Alerts::new(cfg.alerts), Notices::new(cfg.alerts.cards));
        // (Without its state the weather starts afresh, and what was told doesn't count.)
        let read = |file: &Path| std::fs::read_to_string(file).ok().filter(|_| file.with_extension("state").exists());
        let kept = read(&file).and_then(|text| Kept::parse(&text)).unwrap_or_default();
        let diary = read(&file.with_extension(DIARY)).map_or(Diary::default(), |text| Diary::parse(&text));
        if kept != Kept::default() {
            alerts.recall(kept.clone());
        }
        Watch { alerts, notices, going: Going::default(), looked: None, past: Past::default(), kept, file, written: diary.clone(), diary, wrote: None, unwritten: false, samples: 0 }
    }

    /// Writes down what was told, if there is anything new.
    fn keep(&mut self) {
        if let Some(kept) = self.alerts.kept().filter(|kept| kept.is_news(&self.kept)) {
            if !runtime::write_whole(&self.file, &kept.to_text()) {
                log!("{} can't be written: some alerts may come again after a restart", self.file.display());
            }
            self.kept = kept;
        }
    }

    /// Writes down what the weather was like, if there is anything new.
    fn write_diary(&mut self) {
        if self.diary == self.written {
            return;
        }
        let file = self.file.with_extension(DIARY);
        if runtime::write_whole(&file, &self.diary.to_text()) {
            self.written = self.diary.clone();
        } else if !std::mem::replace(&mut self.unwritten, true) {
            log!("{} can't be written: after a restart the recap of this season has fewer days", file.display());
        }
    }

    /// Each tick.
    fn turn(&mut self, now: u64) {
        self.going.look(runtime::timer(), now);
        if self.notices.turn(self.going.ms) {
            came_up();
        }
        let sample = SAMPLE.load(Ordering::Relaxed) && !self.notices.busy() && self.alerts.on() && self.going.is_on();
        if !sample && self.looked.is_some_and(|t| now.wrapping_sub(t) < ALERTS_LOOK_MS) {
            return;
        }
        // (`None`: a tick has the mod, so on the next one.)
        let Some(report) = runtime::report() else { return };
        let first = self.looked.replace(now).is_none();
        let Some(mut report) = report else { return };
        self.diary.look(&report);
        if now.wrapping_sub(*self.wrote.get_or_insert(now)) >= DIARY_MS {
            self.wrote = Some(now);
            self.write_diary();
        }
        // (The seasons' days are kept without the alerts as well.)
        if !self.alerts.on() {
            return;
        }
        report.recap = self.diary.recap(&report);
        if first {
            // The phone's sounds take a moment to load.
            OPENS.store(true, Ordering::Relaxed);
        }
        let alert = if sample {
            SAMPLE.store(false, Ordering::Relaxed);
            let mut all = Alerts::samples(&report);
            let at = self.samples % all.len();
            self.samples += 1;
            Some(all.swap_remove(at))
        } else {
            // (Not in a mission or a pause: what is still to come once it is over is told then.)
            let free = self.going.is_on() && !self.notices.busy() && !phone_is_out() && !runtime::in_mission();
            let alert = self.alerts.look(&report, now, free);
            self.keep();
            alert
        };
        let Some(alert) = alert else { return };
        OPENS.store(true, Ordering::Relaxed);
        log!("alert at {}: {} | {}", report.time(report.now), alert.title, alert.words);
        self.past.add(report.now, alert.clone());
        let notice = Notice { picture: picture(&alert).unwrap_or_default(), side: ICON, title: alert.title, words: alert.words };
        if self.notices.show(notice, self.going.ms) {
            came_up();
        }
    }
}

/// An alert is there: the phone's sound for it, and the mark on the app.
fn came_up() {
    hear(Some(Sound::Alert));
    mark(true);
}

/// The player looks at the phone: the alerts wait.
fn phone_is_out() -> bool {
    phone().is_some_and(|phone| phone.flags & HOME != 0)
}

/// What the phone is doing now. (Any thread, but not with the app's lock.)
fn phone() -> Option<PhoneState> {
    let mut state = PhoneState { size: size_of::<PhoneState>() as u32, flags: 0, _selected_slot: [0; 2], open: 0, _reserved: 0 };
    let api = api()?;
    // SAFETY: room for as much as its size says.
    unsafe { (api.state)(api.ctx, &mut state) }.then_some(state)
}

/// The picture of an alert, drawn the first time.
fn picture(alert: &Alert) -> Option<Vec<u8>> {
    type Drawn = Vec<((Icon, bool), Vec<u8>)>;
    static DRAWN: Mutex<Drawn> = Mutex::new(Vec::new());
    let of = (alert.icon, alert.topic.is_danger());
    let mut drawn = DRAWN.lock().unwrap_or_else(|e| e.into_inner());
    if let Some((_, picture)) = drawn.iter().find(|(o, _)| *o == of) {
        return Some(picture.clone());
    }
    let picture = badge(&Font::new()?, of.0, of.1, ICON)?;
    drawn.push((of, picture.clone()));
    Some(picture)
}

/// Shows the next kind of alert, as if the weather were coming (a development key).
pub fn show_a_sample() {
    SAMPLE.store(true, Ordering::Relaxed);
}

/// The game is closing: no thread of the app's outlives this.
pub fn end() {
    APP.closed();
    if let Some(watch) = WATCH.lock().unwrap_or_else(|e| e.into_inner()).as_mut() {
        watch.write_diary();
    }
    if let Some((cfg, _)) = APP.wishes(0) {
        save(&cfg);
    }
    APP.end();
    let painter = PAINTER.lock().unwrap_or_else(|e| e.into_inner()).take();
    if let Some(t) = painter {
        let _ = t.join();
    }
}

/// The phone's own apps, once, for the log: which one is the game's Weather app. Whether there were any
/// (not while the phone's home is away).
fn log_tiles() -> bool {
    let Some(api) = api() else { return false };
    let none = PhoneTile { id: 0, flags: 0, label: 0, folder: 0, icon: 0, name: [0; 96] };
    let mut tiles = vec![none; 96];
    // SAFETY: room for as many tiles as it says, of the size it says.
    let n = unsafe { (api.tiles)(api.ctx, tiles.as_mut_ptr(), size_of::<PhoneTile>() as u32, tiles.len() as u32) };
    let named = |t: &PhoneTile| {
        let end = t.name.iter().position(|&b| b == 0).unwrap_or(t.name.len());
        format!("{} {:#010x}", String::from_utf8_lossy(&t.name[..end]), t.id)
    };
    let list: Vec<String> = tiles.iter().take(n as usize).map(named).collect();
    if !list.is_empty() {
        log!("the phone's apps: {}", list.join(", "));
    }
    !list.is_empty()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn no_alert_comes_in_a_pause_and_the_pause_does_not_count() {
        let mut going = Going::default();
        let (mut now, mut timer) = (1_000, 50);
        let mut look = |going: &mut Going, ms: u64, runs: bool| {
            for _ in 0..ms / 50 {
                now += 50;
                timer += if runs { 50 } else { 0 };
                going.look(Some(timer), now);
            }
            (going.is_on(), going.ms)
        };
        assert_eq!(look(&mut going, 1_000, true), (true, 950));
        // (On 29 December 2026 Andrea's menu was up for 101 s.)
        assert!(look(&mut going, 50, false).0 && !look(&mut going, 50, false).0);
        let (on, before) = look(&mut going, 101_000, false);
        assert!(!on && before <= 950 + PAUSED_MS);
        // Only for a moment out of the menu, and then out of it for good.
        assert!(!look(&mut going, 1_000, true).0 && !look(&mut going, 5_000, false).0);
        assert!(!look(&mut going, GOES_ON_MS - 100, true).0);
        assert!(look(&mut going, 200, true).0);
        // The timer stands for some ticks as the game is slowed down, or can't be read.
        for _ in 0..20 {
            assert!(!look(&mut going, 200, false).0 && look(&mut going, 50, true).0);
        }
        let mut unknown = Going::default();
        (0..100).for_each(|i| unknown.look(None, i * 50));
        assert!(unknown.is_on() && unknown.ms == 99 * 50);
    }

    #[test]
    fn a_pad_and_a_keyboard_turn_the_tabs() {
        // (As PengVIn numbers them: LB, RB, Q, E, the pad's arrows, the keyboard's, and an A.)
        let turned = [0xC8, 0xC7, 0x51, 0x45, 0xCD, 0xCE, 0x25, 0x27, 0xC3].map(|vk| turns(vk, 0));
        let [before, after] = [Some(press::BEFORE), Some(press::AFTER)];
        assert_eq!(turned, [before, after, before, after, None, None, None, None, None]);
        // (With Ctrl they are for something else.)
        assert_eq!([0xC8, 0xC7, 0x51, 0x45].map(|vk| turns(vk, 1)), [before, after, None, None]);
    }
}
