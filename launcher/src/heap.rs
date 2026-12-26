//! NVIDIA's shader heap: the room that the driver keeps for a program's shaders. It is 512 MB if nobody has told the driver
//! otherwise, and the game can crash with so little. The setting and how it is written are the game's own
//! (`crates\hustler-pc\src\render\nvidia.rs`), compiled in here.
//!
//! Anybody may read it, and only an administrator may write it. So before the game starts for the first time the launcher asks
//! the player, and then Windows asks for an administrator: for this program once more, which does that alone
//! (`--raise-shader-heap`) and ends. The game never has those rights, nor has anything that is loaded with it. The driver looks
//! at the setting when a program begins: done before the game starts, it counts from the first start on.
//!
//! Who leaves it as it is is not asked again; the page THIS PC has a row for it.

use std::ffi::OsString;
use std::path::Path;

use windows::Win32::Foundation::{CloseHandle, ERROR_CANCELLED, HWND, WAIT_OBJECT_0, WIN32_ERROR};
use windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE, CoInitializeEx, CoUninitialize};
use windows::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress};
use windows::Win32::System::Threading::{GetExitCodeProcess, WaitForSingleObject};
use windows::Win32::UI::Shell::{SEE_MASK_FLAG_NO_UI, SEE_MASK_NOASYNC, SEE_MASK_NOCLOSEPROCESS, SHELLEXECUTEINFOW, ShellExecuteExW};
use windows::Win32::UI::WindowsAndMessaging::SW_HIDE;
use windows::core::{HSTRING, PCWSTR, s, w};

#[path = "../../crates/hustler-pc/src/render/nvidia.rs"]
#[allow(dead_code)]
mod nvidia;

pub use nvidia::MAKER;

/// `--raise-shader-heap <MB> <the game's program>`: what this program is started with as an administrator, and all it does then.
pub const RAISE: &str = "--raise-shader-heap";

/// Why it was not raised: what Windows calls a question of its that was answered with No.
pub const DECLINED: u32 = ERROR_CANCELLED.0;
/// ... and what only this program knows. (Neither Windows nor the driver has numbers like these.)
const NO_ANSWER: u32 = 0x2000_0001;
const NOT_KEPT: u32 = 0x2000_0002;
const NOT_UNDERSTOOD: u32 = 0x2000_0003;

/// How long the driver may take, once the player has let it be asked (milliseconds).
const PATIENCE: u32 = 30_000;

/// The room there is, and what it should be (bytes).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Room {
    pub has: u32,
    pub wants: u32,
}

impl Room {
    pub fn is_enough(&self) -> bool {
        self.has >= self.wants
    }
}

/// "512 MB", "2 GB".
pub fn size(bytes: u32) -> String {
    if bytes % (1 << 30) == 0 { format!("{} GB", bytes >> 30) } else { format!("{} MB", bytes >> 20) }
}

/// Wine has a driver's library of its own, which knows of no such setting and refuses whoever writes one.
fn wine() -> bool {
    // SAFETY: plain questions, of a library that every program has.
    unsafe { GetModuleHandleW(w!("ntdll.dll")).is_ok_and(|ntdll| GetProcAddress(ntdll, s!("wine_get_version")).is_some()) }
}

/// What the driver keeps for `program` on a card with so many bytes of memory. An error: why nobody can say.
pub fn look(program: &Path, memory: u64) -> Result<Room, String> {
    if wine() {
        return Err("Wine has no such setting".into());
    }
    let (has, _) = nvidia::at_least(program, 0).map_err(|why| why.to_string())?;
    Ok(Room { has: if has == 0 { nvidia::UNTOLD } else { has }, wants: nvidia::enough(memory) })
}

/// What came of raising it with the rights this program has.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tried {
    /// They were enough: the launcher was started as administrator.
    Raised,
    Administrator,
    /// The driver does not do it for anybody.
    Never,
}

pub fn raise_here(program: &Path, bytes: u32) -> Tried {
    match nvidia::at_least(program, bytes) {
        Ok(_) => Tried::Raised,
        Err(why) if why.wants_administrator() => Tried::Administrator,
        Err(_) => Tried::Never,
    }
}

fn arguments(program: &Path, bytes: u32) -> OsString {
    let mut all = OsString::from(format!("{RAISE} {} \"", bytes >> 20));
    all.push(program);
    all.push("\"");
    all
}

/// ... as one line, for the tests' record.
pub fn line(program: &Path, bytes: u32) -> String {
    format!("as administrator: {}", arguments(program, bytes).display())
}

/// What this program does with [`RAISE`]: its exit code (nought: done; the driver's own answers are below nought).
pub fn raise(mut args: impl Iterator<Item = OsString>) -> i32 {
    let size = args.next().and_then(|n| n.to_str()?.parse::<u32>().ok()).filter(|n| [1024, 2048].contains(n));
    let (Some(size), Some(program), None) = (size, args.next(), args.next()) else { return NOT_UNDERSTOOD as i32 };
    match nvidia::at_least(Path::new(&program), size << 20) {
        Ok(_) => 0,
        Err(why) if why.1 != 0 => why.1,
        Err(_) => NO_ANSWER as i32,
    }
}

/// Has Windows ask for an administrator, in front of `window` (the launcher's), and this program raise it with their rights. It
/// returns when that is over: nought if the driver has it, [`DECLINED`] if it is not to be, else what [`why`] knows.
pub fn raise_as_administrator(window: isize, program: &Path, bytes: u32) -> u32 {
    let Ok(own) = std::env::current_exe() else { return NO_ANSWER };
    let (own, args) = (HSTRING::from(own.as_os_str()), HSTRING::from(arguments(program, bytes)));
    let mut info = SHELLEXECUTEINFOW {
        cbSize: size_of::<SHELLEXECUTEINFOW>() as u32,
        // (Windows' question comes all the same. What is not to come is a box that says why nothing was started.)
        fMask: SEE_MASK_NOCLOSEPROCESS | SEE_MASK_NOASYNC | SEE_MASK_FLAG_NO_UI,
        hwnd: HWND(window as *mut _),
        lpVerb: w!("runas"),
        lpFile: PCWSTR(own.as_ptr()),
        lpParameters: PCWSTR(args.as_ptr()),
        nShow: SW_HIDE.0,
        ..Default::default()
    };
    // SAFETY: COM for a thread that gives it back; a structure with its size, whose texts live through the call; the process's
    // handle is ours, and is given back.
    let code = unsafe {
        let com = CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE);
        let started = ShellExecuteExW(&mut info);
        let mut code = NO_ANSWER;
        if let Err(e) = started {
            code = WIN32_ERROR::from_error(&e).map_or(NO_ANSWER, |e| e.0);
        } else if !info.hProcess.is_invalid() {
            if WaitForSingleObject(info.hProcess, PATIENCE) == WAIT_OBJECT_0 {
                let _ = GetExitCodeProcess(info.hProcess, &mut code);
            }
            let _ = CloseHandle(info.hProcess);
        }
        if com.is_ok() {
            CoUninitialize();
        }
        code
    };
    let kept = || nvidia::at_least(program, 0).is_ok_and(|(has, _)| has >= bytes);
    if code == 0 && !kept() { NOT_KEPT } else { code }
}

/// Why it is not raised, by the code that [`raise_as_administrator`] gave.
pub fn why(code: u32) -> String {
    match code {
        NO_ANSWER | NOT_UNDERSTOOD => "NVIDIA's driver could not be asked".into(),
        NOT_KEPT => "NVIDIA's driver did not keep it".into(),
        code if (-999..0).contains(&(code as i32)) => format!("NVIDIA's driver answered {}", code as i32),
        code => format!("Windows answered {code:#x}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_there_is_and_what_there_should_be() {
        let [small, large] = [8u64 << 30, 24 << 30].map(|memory| Room { has: nvidia::UNTOLD, wants: nvidia::enough(memory) });
        assert_eq!([small, large].map(|room| size(room.wants)), ["1 GB", "2 GB"]);
        assert_eq!(size(small.has), "512 MB");
        assert!(!small.is_enough() && !large.is_enough() && Room { has: small.wants, ..small }.is_enough());
        // What the player has set themselves stays if it is more.
        assert!(!Room { has: 1 << 30, ..large }.is_enough() && Room { has: 2 << 30, ..small }.is_enough());
    }

    #[test]
    fn an_administrator_is_asked_for_one_thing_only() {
        let program = Path::new(r"D:\Games\The game\bin\hustler.exe");
        assert_eq!(arguments(program, 2 << 30).to_str(), Some(r#"--raise-shader-heap 2048 "D:\Games\The game\bin\hustler.exe""#));
        // Whatever else it is called with, it does nothing.
        let args = |all: &[&str]| raise(all.iter().map(OsString::from).collect::<Vec<_>>().into_iter()) as u32;
        for wrong in [&[][..], &["2048"], &["many", "a.exe"], &["4096", "a.exe"], &["0", "a.exe"], &["2048", "a.exe", "b.exe"]] {
            assert_eq!(args(wrong), NOT_UNDERSTOOD, "{wrong:?}");
        }
    }

    #[test]
    fn it_is_known_who_said_no() {
        let declined = windows::core::Error::from_hresult(ERROR_CANCELLED.to_hresult());
        assert_eq!((DECLINED, WIN32_ERROR::from_error(&declined)), (1223, Some(ERROR_CANCELLED)));
        assert_eq!(why(-137i32 as u32), "NVIDIA's driver answered -137");
        assert_eq!(why(5), "Windows answered 0x5");
        assert_eq!(why(0xc000_0135), "Windows answered 0xc0000135");
        assert!(why(NOT_KEPT) != why(NO_ANSWER));
    }
}
