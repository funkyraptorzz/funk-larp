//! The phone taken out or put away leaves the light of the picture as it is.
//!
//! The phone's script chooses a look for the scene when the phone comes up (the blur behind it) and clears it when the phone goes. Both ask the engine to
//! forget for three frames how bright its pictures were: a number that is counted down one a frame, and while it is above nought the exposure goes to
//! what it is to be at once, instead of slowly. With the phone in the picture that is about half a stop away, so the scene got brighter or darker with a
//! step on the frame the phone came up, and back on the one it went. Around these two calls the number gets back what it was. The look stays, and whoever
//! else asks for it (a cut) is heard.
//!
//! Found by PengVIn (`crates/pengvin-game/src/phone_exposure.rs`, unstable `ca1766e`, GPL-3.0-or-later); after Fidelity's `phone_exposure.rs`.
use std::sync::atomic::{AtomicI32, AtomicU32, AtomicUsize, Ordering::*};

use larp_game::hooks::Function;

/// The scripts choose a look, by the hash of its name. (sub rsp, 28h; mov edx, ecx)
const CHOOSES: Function = Function { rva: 0x03C2_3680, entry: &[0x48, 0x83, 0xEC, 0x28, 0x89, 0xCA], rip_relative: &[] };
/// They clear it. (mov rax, 3F800000FFFFFFFFh: none, at full strength)
const CLEARS: Function = Function { rva: 0x03C3_5F40, entry: &[0x48, 0xB8, 0xFF, 0xFF, 0xFF, 0xFF, 0x00, 0x00, 0x80, 0x3F], rip_relative: &[] };
/// For so many frames more the engine forgets (a u32), and what both of these write there.
const FORGETS: usize = 0x0765_9800;
const ASKED: u32 = 3;
/// The engine's number of the look the scripts have chosen (an i32; -1: none).
const CHOSEN: usize = 0x0AB4_BB04;
/// The phone's look.
const PHONE: u32 = 0x89FC_4A95;
/// The engine's code that all of this is read from: where, how long, and its sum ([`sum`]). Both functions, what writes the number, and what reads it.
const CODE: [(usize, usize, u64); 4] = [
    (0x03C2_3680, 0x30, 0x2ED4_31B6_379C_CEA2),
    (0x03C3_5F40, 0x2C, 0xAC2B_57C5_5CDE_C7C1),
    (0x05B7_D8F0, 0x07, 0x6479_7BED_5051_5227),
    (0x0555_30A0, 0x1A5, 0x9E59_3AF1_0098_09AC),
];

static BASE: AtomicUsize = AtomicUsize::new(0);
static CHOOSE: AtomicUsize = AtomicUsize::new(0);
static CLEAR: AtomicUsize = AtomicUsize::new(0);
/// The number of the phone's look, once it was chosen (-1: it was not yet).
static PHONES: AtomicI32 = AtomicI32::new(-1);

/// FNV-1a, 64 bits.
fn sum(bytes: &[u8]) -> u64 {
    bytes.iter().fold(0xCBF2_9CE4_8422_2325, |h, &b| (h ^ u64::from(b)).wrapping_mul(0x100_0000_01B3))
}

/// Calls the engine. If it is for the phone, `forgets` is what it was before, unless a frame has counted it down meanwhile.
fn keeps(forgets: &AtomicU32, phone: bool, engine: impl FnOnce() -> u64) -> u64 {
    let before = forgets.load(Relaxed);
    let answer = engine();
    if phone {
        let _ = forgets.compare_exchange(ASKED, before, Relaxed, Relaxed);
    }
    answer
}

/// Whether the look that was chosen is the phone's.
fn is_phones(chosen: i32, phones: i32) -> bool {
    chosen >= 0 && chosen == phones
}

fn forgets() -> &'static AtomicU32 {
    // SAFETY: the engine's own number, on four bytes, in the program that is mapped there for good.
    unsafe { AtomicU32::from_ptr((BASE.load(Relaxed) + FORGETS) as *mut u32) }
}

fn chosen() -> i32 {
    // SAFETY: as above.
    unsafe { ((BASE.load(Relaxed) + CHOSEN) as *const i32).read_volatile() }
}

extern "system" fn choose(look: u32) -> u64 {
    // SAFETY: the function whose place this took.
    let engine: extern "system" fn(u32) -> u64 = unsafe { std::mem::transmute(CHOOSE.load(Acquire)) };
    let phone = look == PHONE;
    let answer = keeps(forgets(), phone, || engine(look));
    if phone {
        PHONES.store(chosen(), Relaxed);
    }
    answer
}

extern "system" fn clear() -> u64 {
    // SAFETY: the function whose place this took.
    let engine: extern "system" fn() -> u64 = unsafe { std::mem::transmute(CLEAR.load(Acquire)) };
    keeps(forgets(), is_phones(chosen(), PHONES.load(Relaxed)), || engine())
}

/// Whether all of the code is what this was made for.
///
/// # Safety
/// The program is mapped at `base`.
unsafe fn known(base: usize) -> Result<(), String> {
    for (at, len, is) in CODE {
        // SAFETY: by contract.
        if sum(unsafe { std::slice::from_raw_parts((base + at) as *const u8, len) }) != is {
            return Err(format!("the code at +{at:#x} is another"));
        }
    }
    Ok(())
}

/// If it cannot be done the picture's light steps with the phone as it did, and the log says why.
///
/// # Safety
/// See [`super::install`].
pub(super) unsafe fn install(base: usize) {
    BASE.store(base, Relaxed);
    // SAFETY: by contract.
    let done = unsafe {
        known(base)
            .and_then(|()| super::before(base, &CHOOSES, choose as *const () as usize, &CHOOSE, "the look the scripts choose"))
            .and_then(|()| super::before(base, &CLEARS, clear as *const () as usize, &CLEAR, "the look the scripts clear"))
    };
    if let Err(why) = done {
        tracing::warn!("the phone still changes the light of the picture: {why}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_phone_takes_nothing_back_but_its_own() {
        for (what, phone, before, after, want) in [
            ("nobody asked", true, 0, ASKED, 0),
            ("a cut had", true, 2, ASKED, 2),
            ("another look", false, 0, ASKED, ASKED),
            ("a frame has counted it down", true, 0, 2, 2),
        ] {
            let forgets = AtomicU32::new(before);
            let answer = keeps(&forgets, phone, || {
                forgets.store(after, Relaxed);
                7
            });
            assert_eq!((answer, forgets.load(Relaxed)), (7, want), "{what}");
        }
    }

    #[test]
    fn only_the_phones_look_is_the_phones() {
        assert!(is_phones(3553, 3553) && !is_phones(63, 3553) && !is_phones(-1, -1));
    }

    #[test]
    fn code_has_its_sum() {
        assert_eq!([&b""[..], b"a", b"foobar"].map(sum), [0xCBF2_9CE4_8422_2325, 0xAF63_DC4C_8601_EC8C, 0x8594_4171_F739_67E8]);
        // What is replaced is in what is compared.
        for f in [CHOOSES, CLEARS] {
            assert!(CODE.iter().any(|&(at, len, _)| at == f.rva && len >= f.entry.len()));
        }
    }
}
