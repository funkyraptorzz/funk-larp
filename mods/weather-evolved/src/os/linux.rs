//! The same calls as `guard.c` and Windows give the DLL, through PengVIn's mod host. Its guarded
//! calls use the game's (Windows x64) calling convention and report a fault instead of crashing.

use std::ffi::c_void;
use std::fs::File;
use std::os::unix::fs::FileExt;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicPtr, Ordering};
use std::time::{Instant, SystemTime, UNIX_EPOCH};

use crate::game::NativeCtx;
use crate::pengvin::{host, memory_ext};

/// Any failure the host gives no code for.
const FAILED: i32 = -1;

/// Calls script command `id`. 0, or [`FAILED`].
///
/// # Safety
/// On a game script thread (the host's tick), with a context the command takes.
pub unsafe fn call_command(id: u64, _handler: usize, ctx: &mut NativeCtx) -> i32 {
    let Some(h) = host() else { return FAILED };
    // SAFETY: the context's slots are the caller's, with their counts.
    let ok = unsafe { (h.natives.invoke)(id, ctx.args, ctx.argc as usize, ctx.ret, ctx.retc as usize) };
    if ok { 0 } else { FAILED }
}

/// Copies `n` bytes from game memory. 0, or [`FAILED`] (the destination is then zeroed).
///
/// # Safety
/// `dst` takes `n` bytes.
pub unsafe fn vwe_read(dst: *mut c_void, src: *const c_void, n: usize) -> i32 {
    let dst = dst as *mut u8;
    let ok = match host() {
        // SAFETY: the host checks the source; the destination is the caller's.
        Some(h) => unsafe { (h.memory.read)(src as usize, dst, n) },
        // Without the host (examples/offline_check.rs): the kernel checks the source.
        None => {
            static MEM: OnceLock<Option<File>> = OnceLock::new();
            MEM.get_or_init(|| File::open("/proc/self/mem").ok()).as_ref().is_some_and(|f| {
                let mut buf = vec![0u8; n];
                let read = f.read_exact_at(&mut buf, src as u64).is_ok();
                // SAFETY: `n` bytes of our own into the caller's destination.
                unsafe { std::ptr::copy_nonoverlapping(buf.as_ptr(), dst, n) };
                read
            })
        }
    };
    if ok {
        return 0;
    }
    // SAFETY: as above.
    unsafe { std::ptr::write_bytes(dst, 0, n) };
    FAILED
}

/// Copies `n` bytes to game memory. 0, or [`FAILED`].
///
/// # Safety
/// `src` has `n` bytes, and the game can take them at `dst`.
pub unsafe fn vwe_write(dst: *mut c_void, src: *const c_void, n: usize) -> i32 {
    let ok = match host() {
        // SAFETY: the host checks the destination; the source is the caller's.
        Some(h) => unsafe { (h.memory.write)(dst as usize, src as *const u8, n) },
        // Without the host there is no game: the tests' own memory.
        None if cfg!(test) => {
            // SAFETY: as the caller vouches.
            unsafe { std::ptr::copy_nonoverlapping(src as *const u8, dst as *mut u8, n) };
            true
        }
        None => false,
    };
    if ok { 0 } else { FAILED }
}

/// Copies `n` bytes to game memory that the game only reads, if the `expected` ones are there. Whether it did.
///
/// # Safety
/// Both lists have `n` bytes, and the game can take the new ones at `dst`.
pub unsafe fn vwe_patch(dst: *mut c_void, expected: *const u8, new: *const u8, n: usize) -> bool {
    // SAFETY: as the caller vouches; the host checks the destination.
    match (host(), host().and_then(memory_ext)) {
        (_, Some(m)) => unsafe { (m.patch_live)(m.ctx, dst as usize, expected, new, n) },
        // The tests' own memory.
        (None, _) if cfg!(test) => unsafe {
            let same = std::slice::from_raw_parts(dst as *const u8, n) == std::slice::from_raw_parts(expected, n);
            if same {
                std::ptr::copy_nonoverlapping(new, dst as *mut u8, n);
            }
            same
        },
        _ => false,
    }
}

/// A guarded call of a game function: its `rax`, or the signal it raised.
///
/// # Safety
/// `f` is a function of the game's that takes `args`.
pub unsafe fn call(f: *mut c_void, args: &[u64]) -> Result<u64, i32> {
    let Some(h) = host() else { return Err(FAILED) };
    let (mut rax, mut signal) = (0u64, 0u32);
    // SAFETY: guarded by the host; the caller vouches for the function and its arguments.
    let ok = unsafe { (h.memory.call_win64)(f as usize, args.as_ptr(), args.len(), &mut rax, &mut signal) };
    if ok { Ok(rax) } else { Err(if signal == 0 { FAILED } else { signal as i32 }) }
}

/// # Safety
/// `f` is a game function `i32 (u32)`.
pub unsafe fn vwe_call_i32_u32(f: *mut c_void, a: u32, out: &mut i32) -> i32 {
    // SAFETY: as the caller vouches.
    match unsafe { call(f, &[a as u64]) } {
        Ok(rax) => {
            *out = rax as i32;
            0
        }
        Err(code) => {
            *out = -1;
            code
        }
    }
}

/// # Safety
/// `f` is a game function `void (u8)`.
pub unsafe fn vwe_call_void_u8(f: *mut c_void, a: u8) -> i32 {
    // SAFETY: as the caller vouches.
    unsafe { call(f, &[a as u64]) }.err().unwrap_or(0)
}

/// # Safety
/// `f` is a game function `void (u32, u8)`.
pub unsafe fn vwe_call_void_u32_u8(f: *mut c_void, a: u32, b: u8) -> i32 {
    // SAFETY: as the caller vouches.
    unsafe { call(f, &[a as u64, b as u64]) }.err().unwrap_or(0)
}

/// # Safety
/// `f` is a game function `void ()`.
pub unsafe fn vwe_call_void(f: *mut c_void) -> i32 {
    // SAFETY: as the caller vouches.
    unsafe { call(f, &[]) }.err().unwrap_or(0)
}

/// The swap itself, with the calling convention the host's guarded call uses.
extern "win64" fn swap(dst: *const AtomicPtr<c_void>, expected: *mut c_void, desired: *mut c_void) -> *mut c_void {
    // SAFETY: aligned by the caller; an address that can't be written faults inside the guard.
    match unsafe { &*dst }.compare_exchange(expected, desired, Ordering::SeqCst, Ordering::SeqCst) {
        Ok(v) | Err(v) => v,
    }
}

/// Swaps the pointer at `dst` from `expected` to `desired` in one atomic step. 0, or the failure;
/// `seen` gets what was there before.
///
/// # Safety
/// `dst` is an aligned address of game memory.
pub unsafe fn vwe_cas_ptr(dst: *mut *mut c_void, expected: *mut c_void, desired: *mut c_void, seen: &mut *mut c_void) -> i32 {
    // SAFETY: `swap` holds nothing that a fault would leave behind.
    match unsafe { call(swap as *mut c_void, &[dst as u64, expected as u64, desired as u64]) } {
        Ok(was) => {
            *seen = was as *mut c_void;
            0
        }
        Err(code) => {
            *seen = std::ptr::null_mut();
            code
        }
    }
}

/// Real ms, from an arbitrary start.
pub fn ticks_ms() -> u64 {
    static START: OnceLock<Instant> = OnceLock::new();
    // Not from 0: the tick compares with a last time of 0.
    START.get_or_init(Instant::now).elapsed().as_millis() as u64 + 60_000
}

/// The time of day here (the host's log has none).
pub fn time_of_day() -> String {
    /// C's `struct tm`, as glibc has it.
    #[repr(C)]
    #[derive(Default)]
    struct Tm {
        sec: i32,
        min: i32,
        hour: i32,
        date: [i32; 6],
        gmtoff: i64,
        zone: usize,
    }
    unsafe extern "C" {
        fn localtime_r(time: *const i64, out: *mut Tm) -> *mut Tm;
    }
    let now = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs() as i64);
    let mut t = Tm::default();
    // SAFETY: both are ours, and the struct is as large as C's.
    unsafe { localtime_r(&now, &mut t) };
    format!("{:02}:{:02}:{:02}", t.hour, t.min, t.sec)
}

pub fn seed() -> u64 {
    let t = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_nanos() as u64);
    t ^ ((std::process::id() as u64) << 32)
}

/// Whether the game's window is in front.
pub fn game_in_front() -> bool {
    host().is_some_and(|h| (h.input.window_focused)())
}

pub fn key_down(vk: u32) -> bool {
    u8::try_from(vk).is_ok_and(|vk| host().is_some_and(|h| (h.input.is_key_down)(vk)))
}

/// Tells the player a development key was taken.
pub fn key_taken() {
    crate::pengvin::toast("Weather Evolved: key taken");
}

/// Shows a line on the screen for a while.
pub fn say(text: &str, ms: u32) {
    crate::pengvin::toast_for(text, ms);
}

/// Whether what the scripts look up for the phone is watched, so that one weather can stand in for another.
pub fn lookups_watched() -> bool {
    crate::pengvin::lookups_watched()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_time_of_day_has_the_minutes_of_the_clock() {
        // (The hours are the time zone's.)
        let minute = || SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_secs() / 60 % 60;
        let (before, t, after) = (minute(), time_of_day(), minute());
        let parts: Vec<u64> = t.split(':').map(|x| x.parse().unwrap()).collect();
        assert!(parts.len() == 3 && parts[0] < 24 && parts[2] < 61, "{t}");
        assert!([before, after].iter().any(|m| m % 15 == parts[1] % 15), "{t}: {before} to {after}");
    }

    #[test]
    fn a_pointer_is_swapped_only_from_what_was_expected() {
        let [a, b, c] = [0x10, 0x20, 0x30].map(|v: usize| v as *mut c_void);
        let slot = AtomicPtr::new(a);
        assert_eq!(swap(&slot, b, c), a);
        assert_eq!(slot.load(Ordering::SeqCst), a);
        assert_eq!(swap(&slot, a, c), a);
        assert_eq!(slot.load(Ordering::SeqCst), c);
    }
}
