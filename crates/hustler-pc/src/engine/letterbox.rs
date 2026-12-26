//! No black bars above and below the picture in cutscenes and on the idle camera: the setting `no_letterbox`.
//!
//! The engine works out in one place how high they are, a part of the picture's height, and whatever draws them goes by that: the scissor of its last
//! draw into the picture (`render/film.rs`), and three passes that paint black. The scene behind them is drawn all the same. With a height of nought
//! there are none, and nothing is stretched:
//!
//! ```text
//! C5 FB 10 15 ..   vmovsd  xmm2, [how far they are out]    ; while they slide in and out
//! ..
//! C5 E8 59 C0      vmulps  xmm0, xmm2, xmm0
//! C5 F8 13 05 ..   vmovlps [how high they are], xmm0       ; two floats
//! ```
//!
//! The last of these goes by a word of ours here that the setting changes, so it can be turned on and off while the game runs. The code is changed once,
//! before anything runs.
//!
//! (Found by DriveLab, MIT, who changes the multiplication, `src/helpers/test_letterbox_code.py`; VODKA has that as `LARP_NO_LETTERBOX`, pull request 340 by
//! weedude12, who found out what draws the bars.)
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};

/// What is stored, and where the engine reads it.
const STORE: usize = 0x0191_4946;
const STORES: [u8; 8] = [0xC5, 0xF8, 0x13, 0x05, 0x8A, 0xCD, 0xFA, 0x07];
const HEIGHT: usize = 0x098C_16D8;
/// What it rests on: the two numbers are made in `xmm0` right before.
const AROUND: [(usize, &[u8]); 2] = [(0x0191_4932, &[0xC5, 0xFB, 0x10, 0x15, 0x92, 0xCD, 0xFA, 0x07]), (0x0191_4942, &[0xC5, 0xE8, 0x59, 0xC0])];

/// What stays of the engine's numbers, bit by bit: all of them, or nothing. (As large as the register.)
#[repr(C, align(16))]
struct Stays([AtomicU64; 2]);
static STAYS: Stays = Stays([const { AtomicU64::new(u64::MAX) }; 2]);

/// Whether the bars are left out.
pub fn leave_out(on: bool) {
    STAYS.0.iter().for_each(|half| half.store(if on { 0 } else { u64::MAX }, Relaxed));
}

/// The store, by way of `stays`. (Every register but `xmm0` and all flags stay as they are.)
fn store(stays: &'static Stays, height: usize) -> Vec<u8> {
    let mut code = vec![0x50, 0x48, 0xB8]; // push rax; mov rax, ..
    code.extend((std::ptr::from_ref(stays) as u64).to_le_bytes());
    code.extend([0xC5, 0xF8, 0x54, 0x00]); // vandps xmm0, xmm0, [rax]
    code.extend([0x48, 0xB8]); // mov rax, ..
    code.extend((height as u64).to_le_bytes());
    code.extend([0xC5, 0xF8, 0x13, 0x00]); // vmovlps [rax], xmm0
    code.extend([0x58, 0xC3]); // pop rax; ret
    code
}

/// # Safety
/// See [`super::install`].
pub(super) unsafe fn install(base: usize) -> Result<(), String> {
    const WHAT: &str = "the height of the black bars in cutscenes";
    for (at, code) in AROUND {
        // SAFETY: the program of this build.
        if unsafe { std::slice::from_raw_parts((base + at) as *const u8, code.len()) } != code {
            return Err(format!("the engine: {WHAT} at +{at:#x} is made by other code"));
        }
    }
    // SAFETY: by contract; one whole instruction, whose bytes are compared, and the same store in its place.
    unsafe { larp_loader::call_stub(base + STORE, &STORES, &store(&STAYS, base + HEIGHT)) }.map_err(|e| format!("the engine: {WHAT} at +{STORE:#x}: {e}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows_sys::Win32::System::Memory::{MEM_COMMIT, MEM_RELEASE, MEM_RESERVE, PAGE_EXECUTE_READWRITE, VirtualAlloc, VirtualFree};

    /// The engine's lines as they are, with the numbers they read and write right behind them in a page of the test's.
    const OUT: usize = 0x100;
    const HIGH: usize = 0x108;
    const AT: usize = 0x20;

    /// `fn(how high, flags) -> flags behind it`: loads as the engine does, multiplies, stores.
    fn lines() -> Vec<u8> {
        let mut code = vec![0xCC; 0x200];
        let mut at = 0;
        let mut put = |bytes: &[u8]| {
            code[at..at + bytes.len()].copy_from_slice(bytes);
            at += bytes.len();
        };
        put(&[0xC5, 0xF8, 0x28, 0xC0]); // vmovaps xmm0, xmm0 (the argument)
        put(&[0xC5, 0xF8, 0x14, 0xC0]); // vunpcklps xmm0, xmm0, xmm0: both numbers
        put(&[0xC5, 0xFB, 0x10, 0x15]); // vmovsd xmm2, [OUT]
        put(&((OUT - 16) as u32).to_le_bytes());
        put(&[0xC5, 0xE8, 0x59, 0xC0]); // vmulps xmm0, xmm2, xmm0
        put(&[0x48, 0xC7, 0xC0, 0x44, 0x33, 0x22, 0x11]); // mov rax, 11223344h
        put(&[0x48, 0x39, 0xC0]); // cmp rax, rax: ZF
        put(&[0x90, 0x90]);
        assert_eq!(at, AT);
        let mut put = |bytes: &[u8]| {
            code[at..at + bytes.len()].copy_from_slice(bytes);
            at += bytes.len();
        };
        put(&STORES[..4]); // vmovlps [HIGH], xmm0
        put(&((HIGH - AT - 8) as u32).to_le_bytes());
        put(&[0x75, 0x01, 0xC3]); // jne past; ret (rax)
        put(&[0x31, 0xC0, 0xC3]); // past: xor eax, eax; ret
        code
    }

    #[test]
    fn the_bars_go_and_come_back_while_it_runs() {
        // SAFETY: a page of the test's own with whole instructions in it, of which one is replaced before they run again.
        unsafe {
            let page = VirtualAlloc(std::ptr::null(), 4096, MEM_COMMIT | MEM_RESERVE, PAGE_EXECUTE_READWRITE).cast::<u8>();
            assert!(!page.is_null());
            let code = lines();
            std::ptr::copy_nonoverlapping(code.as_ptr(), page, code.len());
            let out = page.add(OUT).cast::<[f32; 2]>();
            let high = page.add(HIGH).cast::<[f32; 4]>();
            let run: extern "system" fn(f32) -> u64 = std::mem::transmute(page);
            let frame = |of: f32, by: f32| {
                out.write([by; 2]);
                high.write([9.0; 4]);
                // (What the engine has in rax and its flags is there behind it.)
                assert_eq!(run(of), 0x1122_3344);
                high.read()
            };
            assert_eq!(frame(0.12, 1.0), [0.12, 0.12, 9.0, 9.0], "the engine's");
            let theirs: [u8; 8] = std::slice::from_raw_parts(page.add(AT), 8).try_into().unwrap();
            larp_loader::call_stub(page as usize + AT, &theirs, &store(&STAYS, high as usize)).unwrap();
            for (on, height) in [(false, 0.12), (true, 0.0), (true, 0.0), (false, 0.12)] {
                leave_out(on);
                assert_eq!(frame(0.12, 1.0), [height, height, 9.0, 9.0], "{on}");
                assert_eq!(frame(0.12, 0.5)[0], height * 0.5, "half out, {on}");
            }
            VirtualFree(page.cast(), 0, MEM_RELEASE);
        }
    }

    #[test]
    fn the_places_belong_together() {
        // What is stored lies where the instruction says, right behind what is looked at.
        let to = u32::from_le_bytes(STORES[4..].try_into().unwrap()) as usize;
        assert_eq!(STORE + STORES.len() + to, HEIGHT);
        assert_eq!(AROUND[1].0 + AROUND[1].1.len(), STORE);
        assert!(store(&STAYS, HEIGHT).len() <= 48);
        assert_eq!(std::ptr::from_ref(&STAYS) as usize % 16, 0);
    }
}
