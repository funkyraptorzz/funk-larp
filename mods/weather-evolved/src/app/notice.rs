//! How an alert is shown. There are three ways, each for where the one before it can't be had:
//!
//! - the notification of the game's phone at the bottom right, which a PengVIn that can do it has the
//!   phone's own script make: `start` of its `calls` table with [`NOTE`], which any other PengVIn refuses;
//! - a card of the game's, as it has for its tips, made with the game's own functions as VISE does it
//!   (MIT, `docs/ui/hud.md`), for game 1.0.2.1 alone;
//! - a line of PengVIn's.
//!
//! All of it on the game's script thread.

use std::ffi::{CString, c_void};
use std::sync::Mutex;

use crate::pengvin::{self, HostApi, Utf8, host};
use crate::{log, os};

/// How long one is up (ms), and how long the phone may take to show one: it has no room during a call. (Of the time the
/// game goes on: in a pause the phone does nothing.)
const LASTS_MS: u32 = 7_000;
const WAITS_MS: u64 = 15_000;
/// So many in a row that never came up, and the phone isn't asked any more.
const MISSES: u32 = 2;

/// A call, or with [`NOTE`] a notification, for PengVIn's `calls` table.
#[repr(C)]
struct NoteDesc {
    size: u32,
    flags: u32,
    title: Utf8,
    picture: *const u8,
    picture_width: u32,
    picture_height: u32,
    title_picture: u64,
    on_news: Option<unsafe extern "C" fn(user: usize, id: u32, news: u32)>,
    user: usize,
    words: Utf8,
    lasts: u32,
    reserved: u32,
}

/// It is a notification, not a call.
const NOTE: u32 = 0x4000_0000;

#[repr(C)]
#[derive(Clone, Copy)]
struct CallsApi {
    ctx: usize,
    start: unsafe extern "C" fn(ctx: usize, call: *const NoteDesc) -> u32,
    end: unsafe extern "C" fn(ctx: usize, id: u32) -> bool,
}

/// Where the host's table has it (ABI v1.9, 0.3.3).
const CALLS: usize = 1728;

/// What it tells of one: it is up, and, from this number on, that it is over.
const IS_UP: u32 = 1;
const IS_OVER: u32 = 3;
/// Over without having been up: the phone shows none.
const IS_REFUSED: u32 = 7;

const _: () = {
    use std::mem::offset_of;
    assert!(offset_of!(NoteDesc, picture) == 24);
    assert!(offset_of!(NoteDesc, title_picture) == 40);
    assert!(offset_of!(NoteDesc, user) == 56);
    assert!(offset_of!(NoteDesc, words) == 64);
    assert!(offset_of!(NoteDesc, lasts) == 80);
    assert!(size_of::<NoteDesc>() == 88);
    assert!(size_of::<CallsApi>() == 24);
};

/// What the host has told since the last look, by the number of the notification.
static NEWS: Mutex<Vec<(u32, u32)>> = Mutex::new(Vec::new());

unsafe extern "C" fn news(_user: usize, id: u32, news: u32) {
    NEWS.lock().unwrap_or_else(|e| e.into_inner()).push((id, news));
}

/// What one shows. The picture is `side` pixels a side, red, green, blue and alpha.
#[derive(Clone, Debug, PartialEq)]
pub struct Notice {
    pub title: String,
    pub words: String,
    pub picture: Vec<u8>,
    pub side: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Way {
    Phone,
    Card,
    Line,
}

/// One the phone was asked for.
struct Asked {
    id: u32,
    notice: Notice,
    /// When that was, or when it came up (ms that the game has gone on for, as all times here).
    since: u64,
    up: bool,
}

pub struct Notices {
    way: Way,
    asked: Option<Asked>,
    missed: u32,
    /// The player would rather have cards.
    cards: bool,
    /// The phone has shown one, and the log says so.
    showed: bool,
}

impl Notices {
    /// `cards`: the player would rather have the game's cards than the phone's notifications.
    pub fn new(cards: bool) -> Notices {
        Notices { way: if cards { Way::Card } else { Way::Phone }, asked: None, missed: 0, cards, showed: false }
    }

    /// The player has chosen how they look. (What couldn't be had before is tried again.)
    pub fn look(&mut self, cards: bool) {
        if cards != self.cards {
            *self = Notices { asked: self.asked.take(), showed: self.showed, ..Notices::new(cards) };
        }
    }

    /// One is up, or on its way.
    pub fn busy(&self) -> bool {
        self.asked.is_some()
    }

    /// Shows one. Whether it is up at once; else [`Notices::turn`] tells when it is.
    pub fn show(&mut self, notice: Notice, now: u64) -> bool {
        if self.way == Way::Phone {
            if let Some(id) = ask_phone(&notice) {
                self.asked = Some(Asked { id, notice, since: now, up: false });
                return false;
            }
            log!("alerts: this PengVIn can't show notifications of the phone's: they are cards");
            self.way = Way::Card;
        }
        self.show_otherwise(&notice);
        true
    }

    fn show_otherwise(&mut self, notice: &Notice) {
        if self.way != Way::Line {
            match card(notice) {
                Ok(()) => return,
                Err(why) => {
                    log!("alerts: the game's cards can't be had ({why}): they are lines of PengVIn's");
                    // (One that the phone had no time for says nothing of the next.)
                    if self.way == Way::Card {
                        self.way = Way::Line;
                    }
                }
            }
        }
        pengvin::toast_for(&format!("{}: {}", notice.title, notice.words), LASTS_MS);
    }

    /// Each tick: whether one has just come up.
    pub fn turn(&mut self, now: u64) -> bool {
        let news = std::mem::take(&mut *NEWS.lock().unwrap_or_else(|e| e.into_inner()));
        let Some(asked) = &mut self.asked else { return false };
        let mut came = false;
        let mut refused = false;
        let mut over = false;
        for (_, news) in news.into_iter().filter(|(id, _)| *id == asked.id) {
            match news {
                IS_UP => {
                    (came, asked.up, asked.since) = (true, true, now);
                    self.missed = 0;
                    if !std::mem::replace(&mut self.showed, true) {
                        log!("alerts: the phone shows them as notifications of its own");
                    }
                }
                IS_REFUSED => refused = true,
                IS_OVER.. => over = true,
                _ => {}
            }
        }
        let late = now.wrapping_sub(asked.since) >= WAITS_MS;
        if refused && !asked.up {
            log!("alerts: the phone shows no notifications (PengVIn's log has why): they are cards");
            self.way = Way::Card;
        } else if late && !asked.up {
            self.missed += 1;
            log!("alerts: the phone didn't show \"{}\" for {} s: it is a card", asked.notice.title, WAITS_MS / 1_000);
            if self.missed >= MISSES {
                self.way = Way::Card;
            }
        } else if over || late {
            // (One that is up is over by itself long before.)
            self.asked = None;
            return came;
        } else {
            return came;
        }
        let Some(asked) = self.asked.take() else { return came };
        if late && !refused {
            take_back(asked.id);
        }
        self.show_otherwise(&asked.notice);
        true
    }
}

fn calls() -> Option<CallsApi> {
    pengvin::table(host()?, CALLS)
}

/// Asks the phone to show it. Its number, or none where the host has no notifications.
fn ask_phone(notice: &Notice) -> Option<u32> {
    let api = calls()?;
    let desc = NoteDesc {
        size: size_of::<NoteDesc>() as u32,
        flags: NOTE,
        title: Utf8::new(&notice.title),
        picture: if notice.picture.is_empty() { std::ptr::null() } else { notice.picture.as_ptr() },
        picture_width: if notice.picture.is_empty() { 0 } else { notice.side },
        picture_height: if notice.picture.is_empty() { 0 } else { notice.side },
        title_picture: 0,
        on_news: Some(news),
        user: 0,
        words: Utf8::new(&notice.words),
        lasts: LASTS_MS,
        reserved: 0,
    };
    // SAFETY: the host copies all of it; the function lives as long as the library, which is never
    // unloaded.
    let id = unsafe { (api.start)(api.ctx, &desc) };
    (id != 0).then_some(id)
}

fn take_back(id: u32) {
    if let Some(api) = calls() {
        // SAFETY: plain values.
        unsafe { (api.end)(api.ctx, id) };
    }
}

/// The game's functions for its cards, by their places and first bytes (`None`: any byte), and what its
/// scripts lock while they change what is on the screen.
type Known = (usize, &'static [Option<u8>]);
macro_rules! bytes {
    (@ _) => { None };
    (@ $b:literal) => { Some($b) };
    ($($b:tt)*) => { &[$(bytes!(@ $b)),*] };
}
const MANAGER: Known = (0x139_0610, bytes!(0x48 0x8B 0x05 _ _ _ _ 0xC3));
const POST: Known = (0x1CA_1CD0, bytes!(0x56 0x57 0x55 0x53 0x48 0x83 0xEC 0x38 0x4C 0x89 0xC6 0x45 0x8B 0x40 0x34));
const ALLOCATE: Known = (0x4F9_7130, bytes!(0xBA 0x10 0x00 0x00 0x00 0xE9));
const SET_TEXT: Known = (0xC1_B970, bytes!(0x56 0x57 0x48 0x83 0xEC 0x28 0x48 0x89 0xCE 0x48 0x89 0xD1 0xBA 0xFF 0xFF 0xFF 0xFF));
const MAKE_CARD: Known = (0x237_F0E0, bytes!(0x56 0x48 0x83 0xEC 0x20 0xBA 0x0C 0x00 0x00 0x00 0x48 0x89 0xCE 0xE8));
const LOCK: Known = (0x4B40, bytes!(0x41 0x57 0x41 0x56 0x56 0x57 0x55 0x53 0x48 0x83 0xEC 0x28 0x8B 0x69 0x1C));
const UNLOCK: Known = (0x4D9_DAB0, bytes!(0x48 0x8B 0x01 0xFF 0x49 0x10 0x75 0x2A 0x49 0xB8 0 0 0 0 0xFF 0xFF));
const SCREEN_LOCK: usize = 0xAAD_44E0;

/// A card: its size, its number among the game's messages, and its fields.
const CARD_SIZE: u64 = 0xC8;
const CARD: u32 = 12;
const CATEGORY: (usize, u32) = (0x34, 0x3310_4E7C);
/// Its buttons and its two sounds: none.
const NOTHING: [usize; 3] = [0x38, 0x3C, 0x40];
const NUMBER: usize = 0x48;
const SECONDS: usize = 0x4C;
const TITLE: usize = 0x98;
const WORDS: usize = 0xA8;

fn is_known(h: &HostApi, (at, bytes): Known) -> bool {
    let mut seen = vec![0; bytes.len()];
    // SAFETY: the host checks the address; the room is ours.
    let read = unsafe { (h.memory.read)(h.title_base + at, seen.as_mut_ptr(), seen.len()) };
    read && bytes.iter().zip(&seen).all(|(want, seen)| want.is_none_or(|want| want == *seen))
}

/// Shows it as a card of the game's.
fn card(notice: &Notice) -> Result<(), &'static str> {
    let h = host().ok_or("no host")?;
    if ![MANAGER, POST, ALLOCATE, SET_TEXT, MAKE_CARD, LOCK, UNLOCK].into_iter().all(|f| is_known(h, f)) {
        return Err("the game isn't as known");
    }
    // SAFETY: a function of the game, checked by its bytes, with the arguments it takes, guarded by the
    // host.
    let call = |(at, _): Known, args: &[u64]| unsafe { os::call((h.title_base + at) as *mut c_void, args) }.map_err(|_| "a function of the game's failed");
    let lock = (h.title_base + SCREEN_LOCK) as u64;
    call(LOCK, &[lock])?;
    let posted = post(h, notice, call);
    call(UNLOCK, &[lock])?;
    posted
}

fn post(h: &HostApi, notice: &Notice, call: impl Fn(Known, &[u64]) -> Result<u64, &'static str>) -> Result<(), &'static str> {
    let manager = call(MANAGER, &[])?;
    if manager == 0 {
        return Err("the game has no messages now");
    }
    let card = call(ALLOCATE, &[CARD_SIZE])?;
    if card == 0 {
        return Err("the game has no memory for one");
    }
    call(MAKE_CARD, &[card])?;
    let put = |at: usize, v: u32| {
        let v = v.to_le_bytes();
        // SAFETY: the host checks the address: a field of the card that was just made.
        unsafe { (h.memory.write)(card as usize + at, v.as_ptr(), v.len()) }
    };
    let numbers = [CATEGORY, (NUMBER, CARD), (SECONDS, (LASTS_MS as f32 / 1_000.0).to_bits())];
    if !numbers.into_iter().chain(NOTHING.map(|at| (at, 0))).all(|(at, v)| put(at, v)) {
        return Err("a card can't be written");
    }
    for (at, text) in [(TITLE, &notice.title), (WORDS, &notice.words)] {
        let text = CString::new(text.as_str()).unwrap_or_default();
        call(SET_TEXT, &[card + at as u64, text.as_ptr() as u64])?;
    }
    // (The card is the game's now, whether it takes it or not.)
    match call(POST, &[manager, CARD as u64, card])? as u32 {
        0 => Err("the game didn't take one"),
        _ => Ok(()),
    }
}
