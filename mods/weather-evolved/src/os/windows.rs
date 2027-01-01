use std::ffi::c_void;

use windows_sys::Win32::System::Diagnostics::Debug::MessageBeep;
use windows_sys::Win32::System::SystemInformation::GetTickCount64;
use windows_sys::Win32::System::Threading::GetCurrentProcessId;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::GetAsyncKeyState;
use windows_sys::Win32::UI::WindowsAndMessaging::{GetForegroundWindow, GetWindowThreadProcessId};

use crate::game::NativeCtx;

unsafe extern "C" {
    fn vwe_call_native(handler: *mut c_void, ctx: *mut NativeCtx) -> i32;
    pub fn vwe_read(dst: *mut c_void, src: *const c_void, n: usize) -> i32;
    pub fn vwe_write(dst: *mut c_void, src: *const c_void, n: usize) -> i32;
    fn vwe_patch_read_only(dst: *mut c_void, expected: *const c_void, src: *const c_void, n: usize) -> i32;
    pub fn vwe_call_i32_u32(f: *mut c_void, a: u32, out: *mut i32) -> i32;
    pub fn vwe_call_void_u8(f: *mut c_void, a: u8) -> i32;
    pub fn vwe_call_void_u32_u8(f: *mut c_void, a: u32, b: u8) -> i32;
    pub fn vwe_call_void(f: *mut c_void) -> i32;
    pub fn vwe_cas_ptr(dst: *mut *mut c_void, expected: *mut c_void, desired: *mut c_void, seen: *mut *mut c_void) -> i32;
}

/// Calls the script command bound to `handler`. 0, or the exception code it raised.
///
/// # Safety
/// On a game script thread, with a context the command takes.
pub unsafe fn call_command(_id: u64, handler: usize, ctx: &mut NativeCtx) -> i32 {
    // SAFETY: guarded; the caller vouches for the thread and the arguments.
    unsafe { vwe_call_native(handler as *mut c_void, ctx) }
}

/// Copies `n` bytes to game memory that the game only reads, if the `expected` ones are there. Whether it did.
///
/// # Safety
/// Both lists have `n` bytes, and the game can take the new ones at `dst`.
pub unsafe fn vwe_patch(dst: *mut c_void, expected: *const u8, new: *const u8, n: usize) -> bool {
    // SAFETY: guarded; as the caller vouches.
    unsafe { vwe_patch_read_only(dst, expected as *const c_void, new as *const c_void, n) == 0 }
}

/// Real ms, from an arbitrary start.
pub fn ticks_ms() -> u64 {
    // SAFETY: no arguments.
    unsafe { GetTickCount64() }
}

pub fn seed() -> u64 {
    // SAFETY: a plain query.
    ticks_ms() ^ ((unsafe { GetCurrentProcessId() } as u64) << 32)
}

/// Whether the game's window is in front.
pub fn game_in_front() -> bool {
    // SAFETY: plain window queries.
    unsafe {
        let w = GetForegroundWindow();
        let mut pid = 0u32;
        GetWindowThreadProcessId(w, &mut pid);
        !w.is_null() && pid == GetCurrentProcessId()
    }
}

pub fn key_down(vk: u32) -> bool {
    // SAFETY: a key state query.
    unsafe { GetAsyncKeyState(vk as i32) as u16 & 0x8000 != 0 }
}

/// Tells the player a development key was taken.
pub fn key_taken() {
    // SAFETY: a system sound.
    unsafe { MessageBeep(0) };
}

/// Shows a line on the screen for a while. (Not here: it is in the log.)
pub fn say(_text: &str, _ms: u32) {}

/// Whether what the scripts look up for the phone is watched, so that one weather can stand in for another.
pub fn lookups_watched() -> bool {
    false
}
