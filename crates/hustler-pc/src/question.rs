//! What a player is asked before the game has a window of its own: yes or no, in one of Windows' own.
use std::sync::mpsc::{RecvTimeoutError, channel};
use std::time::Duration;

use windows_sys::Win32::Foundation::{HWND, LPARAM, TRUE};
use windows_sys::Win32::System::Threading::{GetCurrentProcessId, GetCurrentThreadId};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    AllowSetForegroundWindow, EnumThreadWindows, GetClassNameW, IDNO, IDYES, MB_DEFBUTTON1, MB_DEFBUTTON2, MB_ICONQUESTION, MB_SETFOREGROUND, MB_TOPMOST, MB_YESNO,
    MessageBoxW, PostMessageW, WM_COMMAND,
};
use windows_sys::core::BOOL;

/// Asks it. `yes`: what Enter means. Nothing: nobody could be asked, or nobody has answered for `patience`, if there is an end to that.
pub(crate) fn asked(question: &str, yes: bool, patience: Option<Duration>) -> Option<bool> {
    let [question, name] = [question, "Grand Theft Auto VI"].map(|text| text.encode_utf16().chain([0]).collect::<Vec<u16>>());
    let style = MB_YESNO | MB_ICONQUESTION | MB_SETFOREGROUND | MB_TOPMOST | if yes { MB_DEFBUTTON1 } else { MB_DEFBUTTON2 };
    // SAFETY: a plain question.
    let here = unsafe { GetCurrentThreadId() };
    let (answered, waits) = channel::<()>();
    // (A box of Windows' has no end of its own. When the time is over another thread presses No, until the box is gone.)
    let clock = patience.and_then(|patience| {
        let press = move || {
            let mut over = false;
            let mut wait = patience;
            while waits.recv_timeout(wait) == Err(RecvTimeoutError::Timeout) {
                // SAFETY: a wish of this process for itself; a function of ours, for windows of a thread of ours.
                unsafe {
                    if !over {
                        // (With the box gone Windows puts another program in front. Nobody has pressed anything here, so the game's window, which comes some
                        // seconds later, would open behind that one, and a controller does nothing there. While the box is in front we can ask for the place.)
                        AllowSetForegroundWindow(GetCurrentProcessId());
                    }
                    EnumThreadWindows(here, Some(say_no), 0);
                }
                (over, wait) = (true, Duration::from_millis(200));
            }
            over
        };
        std::thread::Builder::new().name("a question's end".into()).spawn(press).ok()
    });
    if patience.is_some() && clock.is_none() {
        return None;
    }
    // SAFETY: texts that have an end.
    let answer = unsafe { MessageBoxW(std::ptr::null_mut(), question.as_ptr(), name.as_ptr(), style) };
    drop(answered);
    let over = clock.is_some_and(|clock| clock.join().unwrap_or(false));
    match answer {
        IDYES => Some(true),
        IDNO if !over => Some(false),
        _ => None,
    }
}

/// Presses No if the window is a box with a question.
unsafe extern "system" fn say_no(window: HWND, _: LPARAM) -> BOOL {
    let mut class = [0u16; 16];
    // SAFETY: room of our own; a window that is gone meanwhile takes nothing.
    unsafe {
        let n = GetClassNameW(window, class.as_mut_ptr(), class.len() as i32);
        // (What Windows calls all of its boxes.)
        if class[..n.max(0) as usize].iter().copied().eq("#32770".encode_utf16()) {
            PostMessageW(window, WM_COMMAND, IDNO as usize, 0);
        }
    }
    TRUE
}

#[cfg(test)]
mod tests {
    use super::*;

    /// It opens a window, and needs a screen for that: only by hand.
    #[test]
    #[ignore = "opens a window"]
    fn nobody_answers() {
        let began = std::time::Instant::now();
        assert_eq!(asked("Nobody answers this.", false, Some(Duration::from_secs(3))), None);
        assert!((2.9..10.0).contains(&began.elapsed().as_secs_f64()), "{:?}", began.elapsed());
    }
}
