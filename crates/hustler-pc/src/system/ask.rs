//! Where the game wants something typed ("The services" in docs/PC_SYSTEM.md).
//!
//! A console shows its keyboard then, and a player's card where one is asked for. Those are the only two things the game's program calls of the service
//! for such windows. Here a small window comes up, with what is wanted, a line to type in, and OK and Cancel; a card has nothing to show and is closed at
//! once. (Fidelity's `xgameui.rs`, GPL-3.0-or-later. "Called off" is an answer the game goes on with; any other one that is not "done" is an error to it.)
use std::ffi::c_char;

use windows::Win32::Foundation::{E_ABORT, E_NOTIMPL, S_OK};
use windows::Win32::System::Diagnostics::Debug::ReadProcessMemory;
use windows::Win32::System::Threading::GetCurrentProcess;
use windows::core::HRESULT;

use super::tasks::{self, Block, Outcome};
use super::{put, put_text, text};

/// The service and the way the game's program uses it, by their names of 16 bytes.
const SERVICE: [u8; 16] = [0x49, 0x46, 0xcd, 0xdf, 0xf8, 0x4f, 0x43, 0x40, 0xba, 0x07, 0x35, 0xd6, 0x07, 0xdf, 0x98, 0xb0];
const FORM: [u8; 16] = [0xdf, 0x69, 0xf6, 0xea, 0x42, 0x55, 0x90, 0x45, 0x99, 0xa3, 0x8d, 0xc0, 0x61, 0xf8, 0x37, 0xcc];

/// An object as the program knows one: a word that says where its functions stand.
#[repr(transparent)]
struct Object(&'static [Function; 20]);
#[derive(Clone, Copy)]
#[repr(transparent)]
struct Function(*const ());
// SAFETY: the addresses of functions, which nothing changes.
unsafe impl Sync for Function {}

static WINDOWS: Object = Object(&FUNCTIONS);
static FUNCTIONS: [Function; 20] = {
    let mut all = [Function(not_here as *const ()); 20];
    // (One hands out another object; two count who holds this one, which is always there.)
    all[1] = Function(held as *const ());
    all[2] = Function(held as *const ());
    all[7] = Function(card as *const ());
    all[8] = Function(card_closed as *const ());
    all[17] = Function(typing as *const ());
    all[18] = Function(typed_size as *const ());
    all[19] = Function(typed as *const ());
    all
};

/// The service's object, if it is this one that is asked for, by the addresses of its names.
pub(super) fn object(service: usize, form: usize) -> Option<usize> {
    let is = |at: usize, name: &[u8; 16]| {
        let mut there = [0u8; 16];
        // SAFETY: room for as many bytes as are asked for. (Where nothing can be read, Windows says so.)
        let read = unsafe { ReadProcessMemory(GetCurrentProcess(), at as *const _, there.as_mut_ptr().cast(), there.len(), None) };
        read.is_ok() && there == *name
    };
    (is(service, &SERVICE) && is(form, &FORM)).then_some(&raw const WINDOWS as usize)
}

extern "system" fn not_here() -> HRESULT {
    E_NOTIMPL
}
extern "system" fn held(_: usize) -> u32 {
    1
}

extern "system" fn card(_: usize, block: *mut Block, _: usize, _whose: u64) -> HRESULT {
    tasks::answered(block, Ok(Outcome::nothing()))
}
extern "system" fn card_closed(_: usize, block: *mut Block) -> HRESULT {
    tasks::status(block, false)
}

/// The window comes up, and the game goes on. (What kind of text it is, a console's keyboard goes by.)
extern "system" fn typing(_: usize, block: *mut Block, title: *const c_char, about: *const c_char, before: *const c_char, _kind: u32, most: u32) -> HRESULT {
    // (Now: the game need not keep them until the window is there.)
    let [title, about, before] = [title, about, before].map(|at| text(at).unwrap_or_default());
    let call = match tasks::begin(block) {
        Ok(call) => call,
        Err(e) => return e,
    };
    let its = call.clone();
    let ask = move || {
        if !its.take() {
            return;
        }
        tracing::info!("the game wants something typed, {most} letters at the most: \"{title}\"");
        let typed = window::ask(&title, &about, &before, most).map(|typed| cut(typed, most));
        tracing::info!("{}", if typed.is_some() { "it has been typed" } else { "it was called off" });
        // (The game wants to know how much room it needs, with the end.)
        its.finish(typed.map(|typed| (typed.len() + 1, typed)).map(|(size, typed)| Outcome::sized(typed, size)).ok_or(E_ABORT));
    };
    if std::thread::Builder::new().name("typing".into()).spawn(ask).is_err() && call.take() {
        call.finish(Err(E_ABORT));
    }
    S_OK
}

extern "system" fn typed_size(_: usize, block: *mut Block, out: *mut u32) -> HRESULT {
    let mut size = 0;
    let answer = tasks::size(block, &mut size);
    if answer.is_err() { answer } else { put(out, size as u32) }
}

extern "system" fn typed(_: usize, block: *mut Block, size: u32, buffer: *mut u8, used: *mut u32) -> HRESULT {
    let typed = match tasks::outcome::<String>(block) {
        Ok(typed) => typed,
        Err(answer) => return answer,
    };
    let mut bytes = 0;
    let answer = put_text(&typed, size as usize, buffer, &mut bytes);
    if answer.is_ok() && !used.is_null() { put(used, bytes as u32) } else { answer }
}

/// No more letters than the game has room for (0: it does not say). A nought in it would be its end.
fn cut(typed: String, most: u32) -> String {
    let most = if most == 0 { usize::MAX } else { most as usize };
    typed.chars().filter(|&c| c != '\0').take(most).collect()
}

mod window {
    use windows_sys::Win32::Foundation::{HWND, LPARAM, WPARAM};
    use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::SetFocus;
    use windows_sys::Win32::UI::WindowsAndMessaging::*;

    pub(super) const LINE: i32 = 100;
    // (What a line to type in is told: Windows' own numbers.)
    const EM_SETSEL: u32 = 0xB1;
    const EM_LIMITTEXT: u32 = 0xC5;

    struct Asked {
        most: u32,
        typed: Option<String>,
    }

    /// The window as Windows wants it described: words, each part of it at a multiple of four bytes.
    pub(super) fn described(title: &str, about: &str, before: &str) -> Vec<u32> {
        fn long(to: &mut Vec<u16>, v: u32) {
            to.extend([v as u16, (v >> 16) as u16]);
        }
        fn text(to: &mut Vec<u16>, text: &str) {
            to.extend(text.encode_utf16().filter(|&c| c != 0));
            to.push(0);
        }
        // Windows' names for a button, a line and a text.
        let [button, line, words] = [0x80, 0x81, 0x82];
        let mut to = Vec::new();
        long(&mut to, WS_POPUP | WS_CAPTION | WS_SYSMENU | (DS_MODALFRAME | DS_CENTER | DS_SETFOREGROUND) as u32);
        long(&mut to, WS_EX_TOPMOST);
        // Four parts; the place, the size; no menu, and an ordinary window.
        to.extend([4, 0, 0, 240, 62, 0, 0]);
        text(&mut to, title);
        let next = WS_TABSTOP;
        let parts: [(u32, [u16; 4], u16, u16, &str); 4] = [
            (0, [7, 7, 226, 10], 0xffff, words, about),
            (WS_BORDER | next | ES_AUTOHSCROLL as u32, [7, 20, 226, 12], LINE as u16, line, before),
            (BS_DEFPUSHBUTTON as u32 | next, [129, 40, 50, 14], IDOK as u16, button, "OK"),
            (BS_PUSHBUTTON as u32 | next, [183, 40, 50, 14], IDCANCEL as u16, button, "Cancel"),
        ];
        for (style, place, number, kind, says) in parts {
            if to.len() % 2 == 1 {
                to.push(0);
            }
            long(&mut to, WS_CHILD | WS_VISIBLE | style);
            long(&mut to, 0);
            to.extend(place);
            to.extend([number, 0xffff, kind]);
            text(&mut to, says);
            to.push(0);
        }
        to.chunks(2).map(|c| u32::from(c[0]) | u32::from(c.get(1).copied().unwrap_or(0)) << 16).collect()
    }

    /// Waits until the player is done: what was typed, or nothing if it was called off (or there can be no window).
    pub(super) fn ask(title: &str, about: &str, before: &str, most: u32) -> Option<String> {
        let window = described(title, about, before);
        let mut asked = Asked { most, typed: None };
        // SAFETY: a whole description and a procedure of ours; what it writes to is there until the window has gone.
        unsafe {
            DialogBoxIndirectParamW(
                GetModuleHandleW(std::ptr::null()),
                window.as_ptr().cast::<DLGTEMPLATE>(),
                std::ptr::null_mut(),
                Some(procedure),
                (&raw mut asked) as LPARAM,
            );
        }
        // (The game's comes to the front again.)
        if let Some(game) = crate::system::window::handle() {
            // SAFETY: a plain wish; Windows takes any number for a window.
            unsafe { SetForegroundWindow(game as HWND) };
        }
        asked.typed
    }

    extern "system" fn procedure(window: HWND, message: u32, wparam: WPARAM, lparam: LPARAM) -> isize {
        // SAFETY: our window, on its own thread; the word it keeps for us is where `ask` waits, from its first message on.
        unsafe {
            let line = GetDlgItem(window, LINE);
            match message {
                WM_INITDIALOG => {
                    SetWindowLongPtrW(window, GWLP_USERDATA, lparam);
                    SendMessageW(line, EM_LIMITTEXT, (*(lparam as *const Asked)).most as WPARAM, 0);
                    SendMessageW(line, EM_SETSEL, 0, -1);
                    SetFocus(line);
                    // (The keys are where they belong already.)
                    0
                }
                WM_COMMAND => {
                    match (wparam & 0xffff) as i32 {
                        IDOK => {
                            let mut words = vec![0u16; GetWindowTextLengthW(line).max(0) as usize + 1];
                            let n = GetWindowTextW(line, words.as_mut_ptr(), words.len() as i32).max(0) as usize;
                            let asked = GetWindowLongPtrW(window, GWLP_USERDATA) as *mut Asked;
                            if !asked.is_null() {
                                (*asked).typed = Some(String::from_utf16_lossy(&words[..n]));
                            }
                            EndDialog(window, 1);
                        }
                        IDCANCEL => _ = EndDialog(window, 0),
                        _ => return 0,
                    }
                    1
                }
                _ => 0,
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::tasks::tests::block;
    use super::*;
    use windows_sys::Win32::UI::WindowsAndMessaging::{FindWindowW, IDCANCEL, IDOK, IsWindowVisible, PostMessageW, SetDlgItemTextW, WM_COMMAND};

    /// As the game's program has its functions: of the object, by their places.
    fn functions() -> [usize; 20] {
        // As the names are written.
        let names = [0xdfcd_4649_4ff8_4043_ba07_35d6_07df_98b0, 0xeaf6_69df_5542_4590_99a3_8dc0_61f8_37cc].map(windows::core::GUID::from_u128);
        let [service, form] = [&names[0], &names[1]].map(|name| &raw const *name as usize);
        let is = object(service, form).expect("the service");
        assert_eq!([(form, service), (service, service), (0, form), (service, 0), (service, 0x10)].map(|(a, b)| object(a, b)), [None; 5]);
        // SAFETY: an object begins with the address of its functions' addresses.
        unsafe { **(is as *const *const [usize; 20]) }
    }

    const PENDING: HRESULT = HRESULT(0x8000_000A_u32 as i32);

    #[test]
    fn a_card_is_closed_at_once_and_the_rest_is_not_here() {
        let all = functions();
        // SAFETY: the functions of this object, by their places, with what each of them takes.
        let [card, closed, other] = unsafe {
            let card: extern "system" fn(usize, *mut Block, usize, u64) -> HRESULT = std::mem::transmute(all[0x38 / 8]);
            let closed: extern "system" fn(usize, *mut Block) -> HRESULT = std::mem::transmute(all[0x40 / 8]);
            let other: extern "system" fn(usize) -> HRESULT = std::mem::transmute(all[0x18 / 8]);
            let its = block(std::ptr::null(), std::ptr::null_mut(), None);
            [card(1, its, 2, 3), closed(1, its), other(1)]
        };
        assert_eq!([card, closed, other], [S_OK, S_OK, E_NOTIMPL]);
    }

    /// (Without a desktop there can be no window: then it counts as called off.)
    #[test]
    fn what_is_typed_gets_to_the_game() {
        let all = functions();
        // SAFETY: as above.
        let (typing, size, typed) = unsafe {
            type Typing = extern "system" fn(usize, *mut Block, *const c_char, *const c_char, *const c_char, u32, u32) -> HRESULT;
            type Typed = extern "system" fn(usize, *mut Block, u32, *mut u8, *mut u32) -> HRESULT;
            let typing: Typing = std::mem::transmute(all[0x88 / 8]);
            let size: extern "system" fn(usize, *mut Block, *mut u32) -> HRESULT = std::mem::transmute(all[0x90 / 8]);
            let typed: Typed = std::mem::transmute(all[0x98 / 8]);
            (typing, size, typed)
        };
        for (pressed, letters) in [(IDOK, Some("Jürgen")), (IDCANCEL, None)] {
            let title = format!("a name for {} ({pressed})", std::process::id());
            let wide = |text: &str| text.encode_utf16().chain([0]).collect::<Vec<_>>();
            let its = block(std::ptr::null(), std::ptr::null_mut(), None);
            let given = [&*title, "What is it called?", "Nobody"].map(|text| std::ffi::CString::new(text).unwrap());
            assert_eq!(typing(0, its, given[0].as_ptr(), given[1].as_ptr(), given[2].as_ptr(), 0, 6), S_OK);
            drop(given);
            let window = loop {
                // SAFETY: plain questions.
                let window = unsafe { FindWindowW(std::ptr::null(), wide(&title).as_ptr()) };
                // SAFETY: as above.
                if !window.is_null() && unsafe { IsWindowVisible(window) } != 0 {
                    break window;
                }
                if tasks::status(its, false) != PENDING {
                    assert_eq!(tasks::status(its, false), E_ABORT);
                    return eprintln!("skipped: there is no desktop for a window");
                }
                std::thread::sleep(std::time::Duration::from_millis(5));
            };
            // SAFETY: the window that has just come up, and its line.
            unsafe {
                SetDlgItemTextW(window, super::window::LINE, wide("Jürgen the Second").as_ptr());
                PostMessageW(window, WM_COMMAND, pressed as usize, 0);
            }
            let answer = tasks::status(its, true);
            let (mut bytes, mut used, mut room) = (0, 0, [0xffu8; 16]);
            match letters {
                Some(letters) => {
                    assert_eq!((answer, size(0, its, &mut bytes), bytes), (S_OK, S_OK, 8));
                    assert_eq!((typed(0, its, 16, room.as_mut_ptr(), &mut used), used), (S_OK, 8));
                    assert_eq!((std::str::from_utf8(&room[..7]).unwrap(), room[7]), (letters, 0));
                }
                None => assert_eq!((answer, size(0, its, &mut bytes), typed(0, its, 16, room.as_mut_ptr(), &mut used)), (E_ABORT, E_ABORT, E_ABORT)),
            }
        }
    }

    #[test]
    fn no_more_letters_than_there_is_room_for() {
        assert_eq!(cut("Rosé\0 and more".into(), 6), "Rosé a");
        assert_eq!(cut("Rosé".into(), 0), "Rosé");
    }
}
