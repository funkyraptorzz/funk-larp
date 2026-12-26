//! A setting of NVIDIA's driver for a program: more room for programs on the card.
//!
//! The driver keeps settings by program ("profiles", which its control panel shows too). One of them has no name in NVIDIA's own list, [`SETTING`]:
//! the bytes the driver keeps programs in, 512 MiB if nothing is set. It has been seen to crash with that when a program has as many of them as this
//! game. Anybody may read it, and only an administrator may write it. It stays when the program is gone.
//!
//! The game looks at it at its start ([`super::driver_profile`]). The launcher has this file, too (`launcher/src/heap.rs`), and sees to it before the game
//! starts. So nothing in here is the game's: no log, and the program is named by whoever asks.
use std::ffi::c_void;
use std::path::Path;

use windows::Win32::System::LibraryLoader::{GetProcAddress, LOAD_LIBRARY_SEARCH_SYSTEM32, LoadLibraryExW};
use windows::core::{s, w};

/// NVIDIA's number among those who make cards.
pub const MAKER: u32 = 0x10de;

pub const SETTING: u32 = 0x001a_bc0f;

/// What the driver goes by if nobody has told it anything.
pub const UNTOLD: u32 = 512 << 20;

/// The bytes for a card with so much memory: 1 GiB, and 2 with 11 GiB or more. (Cards sold with 11 GB have a little less. After Fidelity's `advisor.rs`, from Darner. The most the setting can say.)
pub fn enough(card: u64) -> u32 {
    if card >= 11 << 30 { 2 << 30 } else { 1 << 30 }
}

/// The profile a program without one gets.
const PROFILE: &str = "FUNK";

/// Answers of the driver's that mean something here.
const NO_SUCH_SETTING: i32 = -160;
const NO_SUCH_PROFILE: i32 = -163;
const NO_SUCH_PROGRAM: i32 = -166;
const ADMINISTRATORS_ONLY: i32 = -137;

type Text = [u16; 2048];
pub(super) type Handle = *mut c_void;

#[repr(C)]
struct Profile {
    version: u32,
    name: Text,
    cards: u32,
    predefined: u32,
    programs: u32,
    settings: u32,
}

#[repr(C)]
struct Program {
    version: u32,
    predefined: u32,
    name: Text,
    friendly: Text,
    launcher: Text,
}

/// (Its values are a number, a text or bytes, whichever is longest.)
#[repr(C)]
struct Setting {
    version: u32,
    name: Text,
    id: u32,
    kind: u32,
    place: u32,
    predefined_now: u32,
    predefined_valid: u32,
    predefined: [u32; 1025],
    value: [u32; 1025],
}

const _: () = assert!(size_of::<Profile>() == 4116 && size_of::<Program>() == 12296 && size_of::<Setting>() == 12320);

/// A structure of the driver's: numbers throughout, with its version (which has its size in it).
fn empty<T>() -> Box<T> {
    // SAFETY: only the three above are made, for which noughts are fine; each begins with its version.
    unsafe {
        let mut new: Box<T> = Box::new(std::mem::zeroed());
        (&raw mut *new).cast::<u32>().write(size_of::<T>() as u32 | 1 << 16);
        new
    }
}

fn text(from: &str) -> Option<Text> {
    let mut to = [0; 2048];
    let mut n = 0;
    for c in from.encode_utf16() {
        *to[..2047].get_mut(n)? = c;
        n += 1;
    }
    Some(to)
}

/// Why it did not work, with the driver's answer if it gave one (nought: it did not).
pub struct Refused(String, pub i32);

impl Refused {
    /// The driver would do it for an administrator.
    pub fn wants_administrator(&self) -> bool {
        self.1 == ADMINISTRATORS_ONLY
    }
}

impl std::fmt::Display for Refused {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl<T: Into<String>> From<T> for Refused {
    fn from(why: T) -> Refused {
        Refused(why.into(), 0)
    }
}

/// The driver's functions, by their numbers.
pub(super) struct Driver(unsafe extern "C" fn(u32) -> *const c_void);

impl Driver {
    pub(super) fn load() -> Result<Driver, Refused> {
        // SAFETY: the driver's library from Windows' folder, for good; its one export has this signature.
        unsafe {
            let library = LoadLibraryExW(w!("nvapi64.dll"), None, LOAD_LIBRARY_SEARCH_SYSTEM32).map_err(|e| format!("nvapi64.dll: {e}"))?;
            let query = GetProcAddress(library, s!("nvapi_QueryInterface")).ok_or("nvapi64.dll has no nvapi_QueryInterface")?;
            let driver = Driver(std::mem::transmute::<unsafe extern "system" fn() -> isize, unsafe extern "C" fn(u32) -> *const c_void>(query));
            let begin: unsafe extern "C" fn() -> i32 = driver.get(0x0150_e828)?;
            good(begin(), "NvAPI_Initialize")?;
            Ok(driver)
        }
    }

    /// Function `id`.
    ///
    /// # Safety
    /// `F` is the type of a pointer to it.
    pub(super) unsafe fn get<F: Copy>(&self, id: u32) -> Result<F, Refused> {
        const { assert!(size_of::<F>() == size_of::<*const c_void>()) };
        // SAFETY: the driver's question for its own functions, and the caller's word for the type.
        unsafe {
            let at = (self.0)(id);
            if at.is_null() { Err(format!("the driver has no function {id:#010x}").into()) } else { Ok(std::mem::transmute_copy(&at)) }
        }
    }
}

pub(super) fn good(answer: i32, what: &str) -> Result<(), Refused> {
    if answer == 0 { Ok(()) } else { Err(Refused(format!("{what}: {answer}"), answer)) }
}

/// Sees to it that the profile of `program` (its whole path) has at least so much: with nought nothing is changed. The value there was, and the one there is
/// now (nought: nobody has told the driver, see [`UNTOLD`]).
pub fn at_least(program: &Path, bytes: u32) -> Result<(u32, u32), Refused> {
    let mut whole = program.to_str().and_then(text).ok_or("the program's path is too long for the driver")?;
    let name = program.file_name().and_then(|n| n.to_str()).and_then(text).ok_or("the program's name is too long for the driver")?;
    let driver = Driver::load()?;
    // SAFETY: the driver's functions as its header has them; every pointer is to a value of ours that lives through the call.
    unsafe {
        let open: unsafe extern "C" fn(*mut Handle) -> i32 = driver.get(0x0694_d52e)?;
        let close: unsafe extern "C" fn(Handle) -> i32 = driver.get(0xdad9_cff8)?;
        let mut all: Handle = std::ptr::null_mut();
        good(open(&mut all), "NvAPI_DRS_CreateSession")?;
        let done = in_session(&driver, all, &mut whole, name, bytes);
        close(all);
        done
    }
}

/// What a profile says of it, or has from the one for all programs. Nought: nobody has said anything.
///
/// # Safety
/// `all` is an open session, and `profile` is one of its.
unsafe fn said(driver: &Driver, all: Handle, profile: Handle) -> Result<u32, Refused> {
    let mut setting = empty::<Setting>();
    // SAFETY: as in `at_least`.
    let answer = unsafe {
        let read: unsafe extern "C" fn(Handle, Handle, u32, *mut Setting) -> i32 = driver.get(0x73bf_8338)?;
        read(all, profile, SETTING, &mut *setting)
    };
    if answer == NO_SUCH_SETTING {
        return Ok(0);
    }
    good(answer, "NvAPI_DRS_GetSetting")?;
    Ok(setting.value[0])
}

/// What it is for a program that has no profile: the driver goes by the one for all programs then, which a player may have changed. That one is only read.
///
/// # Safety
/// `all` is an open session.
unsafe fn said_of_all(driver: &Driver, all: Handle) -> Result<u32, Refused> {
    let mut profile: Handle = std::ptr::null_mut();
    // SAFETY: as in `at_least`.
    unsafe {
        let global: unsafe extern "C" fn(Handle, *mut Handle) -> i32 = driver.get(0x617b_ff9f)?;
        good(global(all, &mut profile), "NvAPI_DRS_GetCurrentGlobalProfile")?;
        said(driver, all, profile)
    }
}

/// # Safety
/// `all` is an open session.
unsafe fn in_session(driver: &Driver, all: Handle, whole: &mut Text, name: Text, bytes: u32) -> Result<(u32, u32), Refused> {
    // SAFETY: as in `at_least`.
    unsafe {
        let load: unsafe extern "C" fn(Handle) -> i32 = driver.get(0x375d_bd6b)?;
        let find: unsafe extern "C" fn(Handle, *mut u16, *mut Handle, *mut Program) -> i32 = driver.get(0xeee5_66b2)?;
        good(load(all), "NvAPI_DRS_LoadSettings")?;
        let mut profile: Handle = std::ptr::null_mut();
        let mut found_program = empty::<Program>();
        let found = find(all, whole.as_mut_ptr(), &mut profile, &mut *found_program);
        let mut new = found == NO_SUCH_PROGRAM;
        let mut legacy_hustler = false;
        let before = if new {
            // (If nobody can say it, it is as if nobody had changed it, which is so for nearly everybody.)
            said_of_all(driver, all).unwrap_or(0)
        } else {
            good(found, "NvAPI_DRS_FindApplicationByName")?;
            // Check if this exe is still attached to an old "Hustler" profile (causes ShadowPlay to save under Videos\NVIDIA\Hustler\).
            if let Ok(get_info) = driver.get::<unsafe extern "C" fn(Handle, Handle, *mut Profile) -> i32>(0x61cd_6fd6) {
                let mut info = empty::<Profile>();
                if get_info(all, profile, &mut *info) == 0 {
                    let end = info.name.iter().position(|&c| c == 0).unwrap_or(info.name.len());
                    if String::from_utf16_lossy(&info.name[..end]).eq_ignore_ascii_case("Hustler") {
                        legacy_hustler = true;
                    }
                }
            }
            said(driver, all, profile)?
        };
        if before >= bytes && (!legacy_hustler || bytes == 0) {
            return Ok((before, before));
        }
        let save: unsafe extern "C" fn(Handle) -> i32 = driver.get(0xfcbc_7e14)?;
        let by_name: unsafe extern "C" fn(Handle, *mut u16, *mut Handle) -> i32 = driver.get(0x7e4a_9a0b)?;
        let new_profile: unsafe extern "C" fn(Handle, *mut Profile, *mut Handle) -> i32 = driver.get(0xcc17_6068)?;
        let new_program: unsafe extern "C" fn(Handle, Handle, *mut Program) -> i32 = driver.get(0x4347_a9de)?;
        let write: unsafe extern "C" fn(Handle, Handle, *mut Setting) -> i32 = driver.get(0x577d_d202)?;
        if legacy_hustler {
            let del_program: unsafe extern "C" fn(Handle, Handle, *mut u16) -> i32 = driver.get(0x2c69_4bc6)?;
            good(del_program(all, profile, found_program.name.as_mut_ptr()), "NvAPI_DRS_DeleteApplication")?;
            profile = std::ptr::null_mut();
            new = true;
        }
        if new {
            let mut ours = text(PROFILE).ok_or("a name")?;
            let there = by_name(all, ours.as_mut_ptr(), &mut profile);
            if there == NO_SUCH_PROFILE {
                let mut made = empty::<Profile>();
                made.name = ours;
                good(new_profile(all, &mut *made, &mut profile), "NvAPI_DRS_CreateProfile")?;
            } else {
                good(there, "NvAPI_DRS_FindProfileByName")?;
            }
            let mut program = empty::<Program>();
            program.name = name;
            good(new_program(all, profile, &mut *program), "NvAPI_DRS_CreateApplication")?;
        }
        let target = before.max(bytes);
        let mut setting = empty::<Setting>();
        (setting.id, setting.value[0]) = (SETTING, target);
        good(write(all, profile, &mut *setting), "NvAPI_DRS_SetSetting")?;
        good(save(all), "NvAPI_DRS_SaveSettings")?;
        Ok((before, target))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_drivers_structures_say_their_size_and_names_end() {
        assert_eq!((empty::<Profile>().version, empty::<Program>().version, empty::<Setting>().version), (0x1_1014, 0x1_3008, 0x1_3020));
        assert_eq!(text("ab").unwrap()[..3], [97, 98, 0]);
        assert_eq!(text(&"x".repeat(2047)).unwrap()[2045..], [120, 120, 0]);
        assert!(text(&"x".repeat(2048)).is_none());
    }

    #[test]
    fn a_large_card_has_more_room() {
        assert_eq!([0, 8 << 30, 10 << 30].map(enough), [1 << 30; 3]);
        assert_eq!([12 << 30, (24 << 30) - (1 << 28)].map(enough), [0x8000_0000; 2]);
    }
}
