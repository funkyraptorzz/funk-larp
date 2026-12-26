//! Films that are skipped (`LARP_SKIP_INTRO=1`: the intro alone, straight to the menu; `LARP_SKIP_BINK=1`: all that play once; `all`: those that begin
//! again too, and the menus' backgrounds stay dark). None is unless somebody asks for it.
//!
//! The library stays, and opens every film as before. But one that is skipped is put on its last picture before its first one is shown, and none of it
//! is decoded: the engine finds it at its end at once, and goes on. The engine opens its films from memory, so no name says which one is which: the intro
//! is the first of all, and only if it is as large and as long as the intro ([`INTRO`]).
//!
//! Only the functions are wrapped that a player calls for an open film. They all take the film first and three numbers or places at the most, so all four
//! registers go on as they came. Each film is judged once, with the first of these calls for it: whether it begins again may still change after it was
//! opened.
//!
//! Written by C-GDev (the idea from XCL's PR 1053, the code anew for VIctory's loader), as Fidelity carries it (`larp-hle`, `modules/bink.rs`, from
//! CuteBooty/victory-8gb and lobomfz/VIctory-xmem).
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicU8, AtomicUsize, Ordering::Relaxed};
use std::sync::{Mutex, MutexGuard, OnceLock, PoisonError};

/// Which films are skipped.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
enum Mode {
    None,
    Once,
    All,
    Intro,
}

impl Mode {
    fn of(films: Option<&str>, intro: Option<&str>) -> Mode {
        match films.map(|v| v.trim().to_ascii_lowercase()).as_deref() {
            Some("1") => Mode::Once,
            Some("all") => Mode::All,
            _ if intro.is_some_and(|v| v.trim() == "1") => Mode::Intro,
            _ => Mode::None,
        }
    }

    fn asked() -> Mode {
        static ASKED: OnceLock<Mode> = OnceLock::new();
        *ASKED.get_or_init(|| {
            let of = |name| std::env::var(name).ok();
            let mode = Mode::of(of("LARP_SKIP_BINK").as_deref(), of("LARP_SKIP_INTRO").as_deref());
            match mode {
                Mode::None => {}
                Mode::Once => tracing::info!("films: those that play once are skipped"),
                Mode::All => tracing::info!("films: all are skipped"),
                Mode::Intro => tracing::info!("films: the intro is skipped"),
            }
            mode
        })
    }
}

/// The intro's width, height and number of pictures. The game's other films are 1920x1080.
const INTRO: (u32, u32, u32) = (3840, 2160, 450);
/// The first film has been seen.
static FIRST_SEEN: AtomicBool = AtomicBool::new(false);

/// How the library's own film begins.
#[repr(C)]
struct Film {
    width: u32,
    height: u32,
    frames: u32,
    /// The picture shown now, from 1.
    frame: u32,
    last_frame: u32,
    _rate: [u32; 2],
    _error: u32,
    flags: u32,
}
const _: () = assert!(std::mem::offset_of!(Film, flags) == 0x20);

/// `flags`: it begins again after its last picture.
const AGAIN: u32 = 0x80;

type Function = extern "system" fn(*mut Film, usize, usize, usize) -> usize;

/// The functions that are wrapped, and by what.
const WRAPPED: [(&str, Function); 9] = [
    ("BinkClose", close),
    ("BinkWait", wait),
    ("BinkShouldSkip", should_skip),
    ("BinkDoFrame", do_frame),
    ("BinkDoFrameAsync", do_frame_async),
    ("BinkDoFrameAsyncMulti", do_frame_async_multi),
    ("BinkDoFrameAsyncWait", do_frame_async_wait),
    ("BinkNextFrame", next_frame),
    ("BinkGoto", goto),
];

/// Where the library's own are (0: not known yet).
static OWN: [AtomicUsize; WRAPPED.len()] = [const { AtomicUsize::new(0) }; WRAPPED.len()];
static MODE: AtomicU8 = AtomicU8::new(Mode::None as u8);
/// The open films, and whether each is skipped.
static FILMS: Mutex<Option<HashMap<usize, bool>>> = Mutex::new(None);

/// What belongs into the program's slot for the library's function `name` at `own`.
pub(super) fn wrap(name: &str, own: usize) -> usize {
    wrapped(Mode::asked(), name, own)
}

fn wrapped(mode: Mode, name: &str, own: usize) -> usize {
    let Some(i) = WRAPPED.iter().position(|w| w.0 == name).filter(|_| mode != Mode::None) else { return own };
    OWN[i].store(own, Relaxed);
    MODE.store(mode as u8, Relaxed);
    WRAPPED[i].1 as usize
}

fn go_on(i: usize, film: *mut Film, a: usize, b: usize, c: usize) -> usize {
    // SAFETY: a wrapper is only called where it was put, and then the library's own function is known; all of these take what is given here (see above).
    let own = unsafe { std::mem::transmute::<usize, Function>(OWN[i].load(Relaxed)) };
    own(film, a, b, c)
}

fn films() -> MutexGuard<'static, Option<HashMap<usize, bool>>> {
    FILMS.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Whether this film is skipped: then it is on its last picture.
fn skipped(film: *mut Film) -> bool {
    if film.is_null() {
        return false;
    }
    let mut films = films();
    let skip = *films.get_or_insert_default().entry(film as usize).or_insert_with(|| {
        // SAFETY: the film the library opened, which begins like this.
        let f = unsafe { &*film };
        let (again, mode) = (f.flags & AGAIN != 0, MODE.load(Relaxed));
        let wanted = if mode == Mode::Intro as u8 {
            !FIRST_SEEN.swap(true, Relaxed) && (f.width, f.height, f.frames) == INTRO
        } else {
            !again || mode == Mode::All as u8
        };
        let skip = f.frames > 0 && wanted;
        tracing::info!("films: {}x{}, {} pictures{}: {}", f.width, f.height, f.frames, if again { ", again and again" } else { "" }, if skip { "skipped" } else { "shown" });
        skip
    });
    if skip {
        // SAFETY: as above. The engine reads these, and the library does nothing with this film any more but close it.
        unsafe { ((*film).frame, (*film).last_frame) = ((*film).frames, (*film).frames) };
    }
    skip
}

extern "system" fn close(film: *mut Film, a: usize, b: usize, c: usize) -> usize {
    if let Some(films) = films().as_mut() {
        films.remove(&(film as usize));
    }
    go_on(0, film, a, b, c)
}

/// One that says `$skipped` for a film that is skipped, and asks the library for any other.
macro_rules! wrapper {
    ($name:ident, $i:literal, $skipped:literal) => {
        extern "system" fn $name(film: *mut Film, a: usize, b: usize, c: usize) -> usize {
            if skipped(film) { $skipped } else { go_on($i, film, a, b, c) }
        }
    };
}

// Its time has come; it need not hurry; it is decoded at once, and what was begun beside is begun and done; it does not leave its last picture.
wrapper!(wait, 1, 0);
wrapper!(should_skip, 2, 0);
wrapper!(do_frame, 3, 0);
wrapper!(do_frame_async, 4, 1);
wrapper!(do_frame_async_multi, 5, 1);
wrapper!(do_frame_async_wait, 6, 1);
wrapper!(next_frame, 7, 0);
wrapper!(goto, 8, 0);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_is_skipped_is_said_with_two_switches() {
        let of = Mode::of;
        assert_eq!([of(None, None), of(Some("0"), None), of(Some("yes"), Some("0")), of(Some(""), None)], [Mode::None; 4]);
        assert_eq!([of(Some("1"), None), of(Some("1"), Some("1"))], [Mode::Once; 2]);
        assert_eq!([of(Some(" ALL "), None), of(None, Some("1")), of(Some("0"), Some("1"))], [Mode::All, Mode::Intro, Mode::Intro]);
    }

    static CALLS: AtomicUsize = AtomicUsize::new(0);

    extern "system" fn own_wait(_: *mut Film, _: usize, _: usize, _: usize) -> usize {
        CALLS.fetch_add(1, Relaxed);
        7
    }
    extern "system" fn own_next(film: *mut Film, _: usize, _: usize, _: usize) -> usize {
        CALLS.fetch_add(1, Relaxed);
        // SAFETY: the test's own.
        unsafe { (*film).frame += 1 };
        0
    }
    extern "system" fn own_close(_: *mut Film, _: usize, _: usize, _: usize) -> usize {
        0
    }

    fn film(size: (u32, u32), frames: u32, flags: u32) -> *mut Film {
        Box::into_raw(Box::new(Film { width: size.0, height: size.1, frames, frame: 1, last_frame: 0, _rate: [30, 1], _error: 0, flags }))
    }

    /// (All of it is one state: one test.)
    #[test]
    fn a_film_that_is_skipped_is_at_its_end_and_the_others_play() {
        const HD: (u32, u32) = (1920, 1080);
        let bind = |mode, name: &str, own: Function| -> Function {
            // SAFETY: either the same or a wrapper of its kind.
            unsafe { std::mem::transmute::<usize, Function>(wrapped(mode, name, own as usize)) }
        };
        // SAFETY: the test's own, which stay.
        let at = |f: *mut Film| unsafe { ((*f).frame, (*f).last_frame) };
        let calls = || CALLS.load(Relaxed);
        assert_eq!([wrapped(Mode::None, "BinkWait", 0x1000), wrapped(Mode::All, "BinkGetRects", 0x1000)], [0x1000; 2], "as they are");

        let wait = bind(Mode::Once, "BinkWait", own_wait);
        let next = bind(Mode::Once, "BinkNextFrame", own_next);
        let close = bind(Mode::Once, "BinkClose", own_close);
        let decode = bind(Mode::Once, "BinkDoFrameAsyncMulti", own_wait);
        // One that plays once: on its last picture with the first wait, and it stays there; the library hears nothing of it.
        let once = film(HD, 300, 0);
        assert_eq!((wait(once, 0, 0, 0), at(once)), (0, (300, 300)));
        assert_eq!((decode(once, 0, 0, 0), next(once, 0, 0, 0), at(once), calls()), (1, 0, (300, 300), 0));
        // One that begins again plays.
        let again = film(HD, 120, AGAIN);
        assert_eq!((wait(again, 0, 0, 0), next(again, 0, 0, 0), at(again), calls()), (7, 0, (2, 0), 2));
        for f in [once, again] {
            close(f, 0, 0, 0);
        }
        assert!(films().as_ref().unwrap().is_empty());

        bind(Mode::All, "BinkWait", own_wait);
        let again = film(HD, 120, AGAIN);
        assert_eq!((wait(again, 0, 0, 0), at(again)), (0, (120, 120)));
        close(again, 0, 0, 0);
        assert_eq!(wait(std::ptr::null_mut(), 0, 0, 0), 7, "none was opened");

        // The intro alone: the first of all, and as large and long; no later one like it, and no other.
        bind(Mode::Intro, "BinkWait", own_wait);
        let intro = || film((INTRO.0, INTRO.1), INTRO.2, 0);
        let all = [intro(), intro(), film(HD, 450, 0)];
        assert_eq!(all.map(|f| wait(f, 0, 0, 0)), [0, 7, 7]);
        all.iter().for_each(|&f| _ = close(f, 0, 0, 0));
        FIRST_SEEN.store(false, Relaxed);
        let all = [film(HD, 450, 0), intro()];
        assert_eq!(all.map(|f| wait(f, 0, 0, 0)), [7, 7], "the first is another one");
        all.iter().for_each(|&f| _ = close(f, 0, 0, 0));
    }
}
