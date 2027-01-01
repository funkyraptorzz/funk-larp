//! The Windows library: a plain DLL for larp's mods folder. On load it starts a thread that waits
//! for the layer to map the game, binds the script commands and detours one for the tick.

use std::ffi::c_void;
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};

use windows_sys::Win32::Foundation::{HINSTANCE, HMODULE};
use windows_sys::Win32::System::LibraryLoader::{DisableThreadLibraryCalls, GetModuleFileNameW};
use windows_sys::Win32::System::SystemServices::DLL_PROCESS_ATTACH;
use windows_sys::Win32::System::Threading::{CreateThread, Sleep};

use crate::{NAME, VERSION, game, hook, log};

static MODULE: AtomicUsize = AtomicUsize::new(0);

/// The folder this DLL is in.
fn own_dir() -> Option<PathBuf> {
    let m = MODULE.load(Ordering::Relaxed);
    let mut buf = [0u16; 1024];
    // SAFETY: our own module handle and a buffer of ours.
    let n = unsafe { GetModuleFileNameW(m as HMODULE, buf.as_mut_ptr(), buf.len() as u32) } as usize;
    if n == 0 || n >= buf.len() {
        return None;
    }
    PathBuf::from(String::from_utf16_lossy(&buf[..n])).parent().map(PathBuf::from)
}

fn start() {
    let Some(dir) = own_dir() else { return };
    log::open(dir.join(format!("{NAME}.log")));
    log!("Weather Evolved {VERSION} loaded from {}", dir.display());
    let Some(cfg) = crate::settings(&dir) else { return };

    // Wait for the layer to map the game (it loads mods first, then the title).
    let mut img = None;
    for i in 0..9000 {
        if let Some(found) = game::find_image() {
            img = Some(found);
            break;
        }
        if i == 0 {
            log!("waiting for the game image");
        }
        // SAFETY: plain sleep.
        unsafe { Sleep(100) };
    }
    let Some(img) = img else {
        log!("no game image after 15 minutes: the mod stays off");
        return;
    };
    // Let the layer finish laying the image out before reading its code.
    // SAFETY: plain sleep.
    unsafe { Sleep(1500) };

    let commands = game::scan_natives(&img);
    let target = commands.get(&game::id::PLAYER_PED_ID).copied();
    if !crate::bring_up(cfg, &img, commands, dir.join(format!("{NAME}.state"))) {
        return;
    }
    let Some(target) = target else {
        log!("PLAYER_PED_ID not found: no way to run on the game's script threads, the mod stays off");
        return;
    };
    match hook::install(target) {
        Ok(()) => log!("hooked: running on the game's script threads from the next frame"),
        Err(e) => log!("hook failed ({e}): the mod stays off"),
    }
}

unsafe extern "system" fn thread_main(_: *mut c_void) -> u32 {
    if std::panic::catch_unwind(start).is_err() {
        log!("start-up panicked: the mod stays off");
    }
    0
}

/// # Safety
/// Called by the Windows loader.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn DllMain(module: HINSTANCE, reason: u32, _: *mut c_void) -> i32 {
    if reason == DLL_PROCESS_ATTACH {
        MODULE.store(module as usize, Ordering::Relaxed);
        // SAFETY: our own module; a thread that starts once the loader lock is released.
        unsafe {
            DisableThreadLibraryCalls(module);
            let h = CreateThread(std::ptr::null(), 0, Some(thread_main), std::ptr::null(), 0, std::ptr::null_mut());
            if !h.is_null() {
                windows_sys::Win32::Foundation::CloseHandle(h);
            }
        }
    }
    1
}
