//! All of the interface goes by `hud_placement` and `hud_scale`, not the radar alone: with `LARP_EXPERIMENTAL_VIRTUAL_HUD=1`, in an output wider than 16:9.
//!
//! The engine lays its interface out for a picture of 3840x2160. That size is a pair of numbers in its data, which [`READS`] read. They are aimed at a pair of
//! ours: a stage with the output's shape has the engine put everything where the output's edges are, and on a larger one everything is smaller. The
//! interface is drawn into a picture of that size, too ([`crate::settings`]), for which there is memory ([`super::budget`]). Whatever the two settings say when
//! the game starts counts until it ends.
//!
//! One thing the engine has wrong then. It shows the map's ring as if the place it keeps for it were one in a picture of 3840x2160 in the middle of the
//! stage. So the place is put right on its way from the map to the interface ([`right`]).
//!
//! From Fidelity's experimental virtual interface (GPL-3.0-or-later; the places as VI-Ultrawide v0.1.9 has them).
use std::sync::atomic::{AtomicU32, AtomicUsize, Ordering::Relaxed};

use windows::Win32::System::Diagnostics::Debug::ReadProcessMemory;
use windows::Win32::System::Threading::GetCurrentProcess;

/// Where the engine has the size: width and height, 32 bits each.
const SIZE: usize = 0x092D_7924;

/// The instructions that read one of the two numbers (or want to know where they are): where each stands, what it is, and where in it the way to the number
/// begins, 32 bits counted from its end.
const READS: [(usize, &[u8], usize); 66] = [
    (0x0012_04CA, &[0xC5, 0xFA, 0x2A, 0x05, 0x52, 0x74, 0x1B, 0x09], 4),
    (0x0012_04E1, &[0xC5, 0xF2, 0x2A, 0x0D, 0x3F, 0x74, 0x1B, 0x09], 4),
    (0x0020_B464, &[0xC5, 0xF9, 0x6E, 0x05, 0xBC, 0xC4, 0x0C, 0x09], 4),
    (0x0020_B46C, &[0xC4, 0xE3, 0x79, 0x22, 0x05, 0xAE, 0xC4, 0x0C, 0x09, 0x01], 5),
    (0x0073_C7C0, &[0xC5, 0xFA, 0x2A, 0x05, 0x5C, 0xB1, 0xB9, 0x08], 4),
    (0x0073_C7C8, &[0xC5, 0xF2, 0x2A, 0x0D, 0x58, 0xB1, 0xB9, 0x08], 4),
    (0x0096_1776, &[0x8B, 0x05, 0xAC, 0x61, 0x97, 0x08], 2),
    (0x0096_177C, &[0x44, 0x8B, 0x0D, 0xA1, 0x61, 0x97, 0x08], 3),
    (0x00CA_B820, &[0x8B, 0x05, 0xFE, 0xC0, 0x62, 0x08], 2),
    (0x00CA_B828, &[0x8B, 0x05, 0xFA, 0xC0, 0x62, 0x08], 2),
    (0x0156_B7A7, &[0xC5, 0xFA, 0x2A, 0x05, 0x75, 0xC1, 0xD6, 0x07], 4),
    (0x0156_B7D7, &[0xC5, 0xF2, 0x2A, 0x0D, 0x49, 0xC1, 0xD6, 0x07], 4),
    (0x017C_0BFA, &[0x3B, 0x05, 0x24, 0x6D, 0xB1, 0x07], 2),
    (0x017C_0C08, &[0x3B, 0x05, 0x1A, 0x6D, 0xB1, 0x07], 2),
    (0x0183_3FE3, &[0xC5, 0xF2, 0x2A, 0x0D, 0x3D, 0x39, 0xAA, 0x07], 4),
    (0x0183_3FED, &[0xC5, 0xFA, 0x2A, 0x05, 0x2F, 0x39, 0xAA, 0x07], 4),
    (0x01A4_B883, &[0xC5, 0xF9, 0x6E, 0x05, 0x99, 0xC0, 0x88, 0x07], 4),
    (0x01A4_B88F, &[0xC4, 0xE3, 0x79, 0x22, 0x05, 0x8F, 0xC0, 0x88, 0x07, 0x01], 5),
    (0x01ED_B02D, &[0x8B, 0x0D, 0xF5, 0xC8, 0x3F, 0x07], 2),
    (0x01ED_B046, &[0x8B, 0x05, 0xD8, 0xC8, 0x3F, 0x07], 2),
    (0x01ED_C2B4, &[0x44, 0x8B, 0x0D, 0x6D, 0xB6, 0x3F, 0x07], 3),
    (0x01ED_C2BB, &[0x44, 0x8B, 0x05, 0x62, 0xB6, 0x3F, 0x07], 3),
    (0x01FB_4E38, &[0x8B, 0x35, 0xE6, 0x2A, 0x32, 0x07], 2),
    (0x01FB_4E3E, &[0x8B, 0x2D, 0xE4, 0x2A, 0x32, 0x07], 2),
    (0x0234_02DD, &[0xC5, 0xF9, 0x6E, 0x05, 0x3F, 0x76, 0xF9, 0x06], 4),
    (0x0234_02F3, &[0xC4, 0xE3, 0x79, 0x22, 0x35, 0x2B, 0x76, 0xF9, 0x06, 0x01], 5),
    (0x025D_3945, &[0x8B, 0x05, 0xDD, 0x3F, 0xD0, 0x06], 2),
    (0x025D_394B, &[0x44, 0x8B, 0x0D, 0xD2, 0x3F, 0xD0, 0x06], 3),
    (0x025E_FAD0, &[0x8B, 0x05, 0x4E, 0x7E, 0xCE, 0x06], 2),
    (0x025E_FAE0, &[0x8B, 0x05, 0x42, 0x7E, 0xCE, 0x06], 2),
    (0x0262_7EEF, &[0x8B, 0x05, 0x2F, 0xFA, 0xCA, 0x06], 2),
    (0x0262_7EF5, &[0x8B, 0x0D, 0x2D, 0xFA, 0xCA, 0x06], 2),
    (0x027F_6BC7, &[0x8B, 0x35, 0x57, 0x0D, 0xAE, 0x06], 2),
    (0x027F_6BCD, &[0x8B, 0x3D, 0x55, 0x0D, 0xAE, 0x06], 2),
    (0x028C_0794, &[0xC5, 0xF2, 0x2A, 0x05, 0x88, 0x71, 0xA1, 0x06], 4),
    (0x028C_07B1, &[0xC5, 0xF2, 0x2A, 0x0D, 0x6F, 0x71, 0xA1, 0x06], 4),
    (0x028E_DCBB, &[0xC5, 0xF9, 0x6E, 0x05, 0x61, 0x9C, 0x9E, 0x06], 4),
    (0x028E_DD00, &[0xC4, 0xE3, 0x79, 0x22, 0x05, 0x1E, 0x9C, 0x9E, 0x06, 0x01], 5),
    (0x028F_DE4A, &[0x8B, 0x1D, 0xD8, 0x9A, 0x9D, 0x06], 2),
    (0x028F_DE50, &[0x8B, 0x2D, 0xCE, 0x9A, 0x9D, 0x06], 2),
    (0x0323_910E, &[0x4C, 0x8D, 0x35, 0x0F, 0xE8, 0x09, 0x06], 3),
    (0x0323_911C, &[0x4C, 0x8D, 0x25, 0x05, 0xE8, 0x09, 0x06], 3),
    (0x032B_CF46, &[0xC5, 0xFA, 0x2A, 0x05, 0xD6, 0xA9, 0x01, 0x06], 4),
    (0x032B_CF56, &[0xC5, 0xF2, 0x2A, 0x0D, 0xCA, 0xA9, 0x01, 0x06], 4),
    (0x032B_E26D, &[0xC5, 0xF2, 0x2A, 0x05, 0xAF, 0x96, 0x01, 0x06], 4),
    (0x032B_E275, &[0xC5, 0xF2, 0x2A, 0x0D, 0xAB, 0x96, 0x01, 0x06], 4),
    (0x03A0_0051, &[0xC5, 0xF9, 0x6E, 0x05, 0xCB, 0x78, 0x8D, 0x05], 4),
    (0x03A0_0086, &[0xC4, 0xE3, 0x79, 0x22, 0x05, 0x98, 0x78, 0x8D, 0x05, 0x01], 5),
    (0x03C2_DD60, &[0xC5, 0xFA, 0x2A, 0x05, 0xBC, 0x9B, 0x6A, 0x05], 4),
    (0x03C2_DD68, &[0xC5, 0xF2, 0x2A, 0x0D, 0xB8, 0x9B, 0x6A, 0x05], 4),
    (0x04F2_1F00, &[0x8B, 0x05, 0x22, 0x5A, 0x3B, 0x04], 2),
    (0x04F2_1F10, &[0x8B, 0x05, 0x0E, 0x5A, 0x3B, 0x04], 2),
    (0x05B6_7ADC, &[0x44, 0x8B, 0x0D, 0x45, 0xFE, 0x76, 0x03], 3),
    (0x05B6_7AE3, &[0x44, 0x8B, 0x05, 0x3A, 0xFE, 0x76, 0x03], 3),
    (0x05B6_7BBA, &[0x44, 0x8B, 0x0D, 0x67, 0xFD, 0x76, 0x03], 3),
    (0x05B6_7BC1, &[0x44, 0x8B, 0x05, 0x5C, 0xFD, 0x76, 0x03], 3),
    (0x05B6_D756, &[0x48, 0x8D, 0x15, 0xCB, 0xA1, 0x76, 0x03], 3),
    (0x05B6_D7BF, &[0x48, 0x8D, 0x0D, 0x5E, 0xA1, 0x76, 0x03], 3),
    (0x05B6_D9CA, &[0xC5, 0xFA, 0x2A, 0x35, 0x52, 0x9F, 0x76, 0x03], 4),
    (0x05B6_D9D2, &[0xC5, 0xFA, 0x2A, 0x3D, 0x4E, 0x9F, 0x76, 0x03], 4),
    (0x05BC_2A2C, &[0x8B, 0x1D, 0xF2, 0x4E, 0x71, 0x03], 2),
    (0x05BC_2A32, &[0x8B, 0x2D, 0xF0, 0x4E, 0x71, 0x03], 2),
    (0x05BF_A640, &[0x8B, 0x05, 0xDE, 0xD2, 0x6D, 0x03], 2),
    (0x05BF_A648, &[0x44, 0x8B, 0x05, 0xD9, 0xD2, 0x6D, 0x03], 3),
    (0x05EF_BD20, &[0x8B, 0x05, 0xFE, 0xBB, 0x3D, 0x03], 2),
    (0x05EF_BD28, &[0x8B, 0x05, 0xFA, 0xBB, 0x3D, 0x03], 2),
];
/// The engine narrows a picture wider than 16:9 to that shape, unless this jump is taken: `jbe`, `jmp`.
const NARROWS: (usize, [u8; 2], [u8; 2]) = (0x032B_E289, [0x76, 0x2C], [0xEB, 0x2C]);

const WHAT: &str = "the size of its interface";

/// Which of the two numbers an instruction reads: how far from [`SIZE`] what it names is.
fn names((at, code, way): (usize, &[u8], usize)) -> usize {
    let by = i32::from_le_bytes([code[way], code[way + 1], code[way + 2], code[way + 3]]);
    (at + code.len()).wrapping_add_signed(by as isize).wrapping_sub(SIZE)
}

/// The same instruction, reading that number of the pair at `ours`.
fn aimed(base: usize, ours: usize, read: (usize, &[u8], usize)) -> Result<Vec<u8>, String> {
    let (at, code, way) = read;
    let by = (ours + names(read)) as i64 - (base + at + code.len()) as i64;
    let by = i32::try_from(by).map_err(|_| format!("the engine: {WHAT} at +{at:#x}: ours is out of reach"))?;
    let mut code = code.to_vec();
    code[way..way + 4].copy_from_slice(&by.to_le_bytes());
    Ok(code)
}

/// # Safety
/// The program of this build is mapped at `base`.
unsafe fn is_there(base: usize, at: usize, code: &[u8]) -> Result<(), String> {
    // SAFETY: by contract.
    let there = unsafe { std::slice::from_raw_parts((base + at) as *const u8, code.len()) };
    if there == code { Ok(()) } else { Err(format!("the engine: {WHAT}: other code at +{at:#x}")) }
}

/// The engine lays its interface out for a picture of the size `stage` from now on. If something does not fit, nothing is changed.
///
/// # Safety
/// See [`super::install`].
pub(super) unsafe fn install(base: usize, stage: [u32; 2]) -> Result<(), String> {
    let ours = larp_loader::near_data(base + SIZE, 8).map_err(|e| format!("the engine: {WHAT}: {e}"))?;
    let (at, is, will_be) = NARROWS;
    let mut changes = vec![(at, is.to_vec(), will_be.to_vec())];
    for read in READS {
        changes.push((read.0, read.1.to_vec(), aimed(base, ours, read)?));
    }
    // SAFETY: by contract: the eight bytes are ours, and the code stays what it is but for where it reads. (A part of the interface that went by another size
    // than the rest would be worse than none.)
    unsafe {
        for (at, is, _) in &changes {
            is_there(base, *at, is)?;
        }
        (ours as *mut [u32; 2]).write_unaligned(stage);
        for (i, (at, is, will_be)) in changes.iter().enumerate() {
            if let Err(why) = super::change(base, *at, is, will_be, WHAT) {
                for (at, is, was) in &changes[..i] {
                    super::change(base, *at, was, is, WHAT)?;
                }
                return Err(why);
            }
        }
        if let Err(why) = ring(base) {
            tracing::warn!("{why}: the map's ring is not where the mouse points");
        }
    }
    tracing::info!("the engine: its interface is laid out for {}x{}, by hud_placement and hud_scale as they are now", stage[0], stage[1]);
    Ok(())
}

// ---- The map's ring ------------------------------------------------------------------------------------------------------------------------

/// The map keeps the place of its ring, from the left and from above, with two calls of one function: this is the one for how far from the left (`rcx`:
/// where to).
const KEPT: (usize, [u8; 5]) = (0x0232_470F, [0xE8, 0x9C, 0x00, 0x00, 0x00]);
const KEEPS: usize = 0x0232_47B0;
/// The interface takes every number it shows from somewhere else with this call: `rcx` is where it lies, `r8b` 7 for one like these.
const TAKEN: (usize, [u8; 5]) = (0x0059_2E7E, [0xE8, 0x2D, 0xB0, 0x49, 0x00]);
const TAKES: usize = 0x00A2_DEB0;
/// What this rests on: the place lies in the map's object (`lea rsi, [rdi + 140h]; mov rcx, rsi`), and the other function asks for the 7 (`cmp r8b, 7`)
/// before it reads the number (`vmovss xmm0, [rcx]`).
const AROUND: [(usize, &[u8]); 3] = [
    (0x0232_4705, &[0x48, 0x8D, 0xB7, 0x40, 0x01, 0x00, 0x00, 0x48, 0x89, 0xF1]),
    (0x00A2_DECC, &[0x41, 0x80, 0xF8, 0x07]),
    (0x00A2_DEE9, &[0xC5, 0xFA, 0x10, 0x01]),
];
/// So far into the map's object the place lies; and what such an object begins with: where the functions of its kind are listed.
const IN_THE_MAP: usize = 0x140;
const MAPS: usize = 0x061B_AE50;

/// The engine's two functions, and where that list is.
static KEEPS_IT: AtomicUsize = AtomicUsize::new(0);
static TAKES_IT: AtomicUsize = AtomicUsize::new(0);
static OF_MAPS: AtomicUsize = AtomicUsize::new(0);
/// Where the place was put last.
static PLACE: AtomicUsize = AtomicUsize::new(0);
/// The place as the interface is to have it (two floats).
static RIGHT: [AtomicU32; 2] = [const { AtomicU32::new(0) }; 2];

/// # Safety
/// See [`super::install`].
unsafe fn ring(base: usize) -> Result<(), String> {
    let failed = |e: larp_loader::DetourError| format!("the engine: the place of the map's ring: {e}");
    // SAFETY: by contract. Both calls go to functions that hand on all they were given.
    unsafe {
        for (at, code) in AROUND.into_iter().chain([(KEPT.0, &KEPT.1[..]), (TAKEN.0, &TAKEN.1[..])]) {
            is_there(base, at, code)?;
        }
        for (what, at) in [(&KEEPS_IT, KEEPS), (&TAKES_IT, TAKES), (&OF_MAPS, MAPS)] {
            what.store(base + at, Relaxed);
        }
        larp_loader::call_site(base + TAKEN.0, &TAKEN.1, taken as *const () as usize).map_err(failed)?;
        larp_loader::call_site(base + KEPT.0, &KEPT.1, kept as *const () as usize).map_err(failed)
    }
}

/// Goes before the function that keeps the place.
#[unsafe(naked)]
extern "C" fn kept() {
    core::arch::naked_asm!("mov qword ptr [rip + {place}], rcx", "jmp qword ptr [rip + {keeps}]", place = sym PLACE, keeps = sym KEEPS_IT)
}

/// Goes before the function that takes a number. (That one has more arguments than are known here: they stay in their registers and on the stack.)
#[unsafe(naked)]
extern "C" fn taken() {
    core::arch::naked_asm!(
        "cmp r8b, 7",
        "jne 2f",
        "push rdx",
        "push r8",
        "push r9",
        "sub rsp, 0x20",
        "call {right}",
        "add rsp, 0x20",
        "pop r9",
        "pop r8",
        "pop rdx",
        "mov rcx, rax",
        "2:",
        "jmp qword ptr [rip + {takes}]",
        right = sym right,
        takes = sym TAKES_IT,
    )
}

/// Where to take the number from that lies at `from`: there, but for the two of the ring's place.
extern "C" fn right(from: usize) -> usize {
    let place = PLACE.load(Relaxed);
    if place == 0 || (from != place && from != place + 4) || !is_a_maps(place) {
        return from;
    }
    let axis = usize::from(from != place);
    // SAFETY: the engine is about to read this number itself.
    let is = unsafe { (from as *const f32).read_unaligned() };
    let its = in_the_middle(is, axis, crate::wide::interface());
    if !its.is_finite() {
        return from;
    }
    RIGHT[axis].store(its.to_bits(), Relaxed);
    RIGHT[axis].as_ptr() as usize
}

/// Whether a map is still there around this place: its memory may be somebody else's by now, or nobody's.
fn is_a_maps(place: usize) -> bool {
    let (mut list, maps) = (0usize, OF_MAPS.load(Relaxed));
    // SAFETY: a copy of eight bytes that fails if they are not there.
    let read = unsafe { ReadProcessMemory(GetCurrentProcess(), place.wrapping_sub(IN_THE_MAP) as *const _, (&raw mut list).cast(), size_of::<usize>(), None) };
    read.is_ok() && maps != 0 && list == maps
}

/// A place on the stage, from the left (`axis` 0) or from above, as one in a picture of 3840x2160 that lies in its middle, as large as it fits.
fn in_the_middle(at: f32, axis: usize, stage: [u32; 2]) -> f32 {
    let [w, h] = stage.map(|n| n as f32);
    let [across, down] = [w.min(h * 16.0 / 9.0), h.min(w * 9.0 / 16.0)];
    (at - [w - across, h - down][axis] / 2.0) * 3840.0 / across
}

#[cfg(test)]
mod tests {
    use std::sync::{Mutex, PoisonError};

    use windows::Win32::System::Memory::{MEM_COMMIT, MEM_RESERVE, PAGE_READWRITE, VirtualAlloc};

    use super::*;

    /// Two tests put functions of their own in the place of the engine's.
    static ONE_AT_A_TIME: Mutex<()> = Mutex::new(());

    #[test]
    fn every_place_reads_the_width_or_the_height() {
        assert!(READS.windows(2).all(|two| two[0].0 + two[0].1.len() <= two[1].0), "in order, none twice");
        let of = |number: usize| READS.iter().filter(|&&read| names(read) == number).count();
        assert_eq!((of(0), of(4)), (33, 33));
        // (Four only want to know where it is.)
        assert_eq!(READS.iter().filter(|(_, code, way)| code[way - 2] == 0x8D).count(), 4);
    }

    #[test]
    fn an_instruction_reads_the_same_number_of_ours() {
        let (base, ours) = (0x1_4000_0000usize, 0x1_6000_0000usize);
        for read @ (at, code, way) in READS {
            let new = aimed(base, ours, read).unwrap();
            assert_eq!((new.len(), &new[..way], &new[way + 4..]), (code.len(), &code[..way], &code[way + 4..]));
            let by = i32::from_le_bytes(new[way..way + 4].try_into().unwrap());
            assert_eq!((base + at + code.len()).wrapping_add_signed(by as isize), ours + names(read), "{at:#x}");
        }
        assert!(aimed(base, base + (3 << 30), READS[0]).is_err());
    }

    #[test]
    fn all_of_a_programs_places_read_ours_or_none() {
        let _alone = ONE_AT_A_TIME.lock().unwrap_or_else(PoisonError::into_inner);
        // SAFETY: memory of this test's own, as large as the program is up to the number, with the program's code where it has these places.
        unsafe {
            let base = VirtualAlloc(None, SIZE + 8, MEM_RESERVE, PAGE_READWRITE) as usize;
            assert_ne!(base, 0);
            let there = |at: usize, len: usize| std::slice::from_raw_parts((base + at) as *const u8, len).to_vec();
            let put = |at: usize, code: &[u8]| {
                assert!(!VirtualAlloc(Some((base + at) as *const _), code.len(), MEM_COMMIT, PAGE_READWRITE).is_null());
                ((base + at) as *mut u8).copy_from_nonoverlapping(code.as_ptr(), code.len());
            };
            READS.iter().for_each(|&(at, code, _)| put(at, code));
            AROUND.iter().for_each(|&(at, code)| put(at, code));
            [KEPT, TAKEN].iter().for_each(|(at, call)| put(*at, call));
            put(NARROWS.0, &[0x90, 0x90]);
            assert!(install(base, [5160, 2160]).unwrap_err().contains("0x32be289"));
            assert!(READS.iter().all(|&(at, code, _)| there(at, code.len()) == code), "one of them is another: nothing is changed");
            put(NARROWS.0, &NARROWS.1);
            install(base, [5160, 2160]).unwrap();
            for read @ (at, code, way) in READS {
                let by = i32::from_le_bytes(there(at + way, 4).try_into().unwrap());
                let number = ((base + at + code.len()).wrapping_add_signed(by as isize) as *const u32).read_unaligned();
                assert_eq!(number, [5160, 2160][names(read) / 4], "{at:#x}");
            }
            assert_eq!(there(NARROWS.0, 2), NARROWS.2);
            assert!([KEPT, TAKEN].iter().all(|(at, call)| there(*at, 5) != call));
            assert_eq!([&KEEPS_IT, &TAKES_IT, &OF_MAPS].map(|at| at.load(Relaxed)), [KEEPS, TAKES, MAPS].map(|at| base + at));
        }
    }

    #[test]
    fn the_calls_are_of_the_two_functions() {
        for ((at, call), to) in [(KEPT, KEEPS), (TAKEN, TAKES)] {
            let by = i32::from_le_bytes(call[1..].try_into().unwrap());
            assert_eq!((call[0], (at + 5).wrapping_add_signed(by as isize)), (0xE8, to), "{at:#x}");
        }
    }

    #[test]
    fn the_ring_is_where_the_map_has_it() {
        let both = |[x, y]: [f32; 2], stage| [in_the_middle(x, 0, stage), in_the_middle(y, 1, stage)];
        assert_eq!(both([2580.0, 1080.0], [5160, 2160]), [1920.0, 1080.0]);
        assert_eq!(both([0.0, 0.0], [5160, 2160]), [-660.0, 0.0]);
        assert_eq!(both([3840.0, 1080.0], [7680, 2160]), [1920.0, 1080.0]);
        // One of 16:9 is that picture, whatever its size.
        assert_eq!(both([1920.0, 1080.0], [3840, 2160]), [1920.0, 1080.0]);
        assert_eq!(both([5120.0, 1440.0], [5120, 2880]), [3840.0, 1080.0]);
    }

    /// The two functions of ours before two that stand for the engine's.
    #[test]
    fn only_the_rings_place_is_taken_from_elsewhere() {
        let _alone = ONE_AT_A_TIME.lock().unwrap_or_else(PoisonError::into_inner);
        /// Nought before all else: the arguments, and the one on the stack.
        extern "C" fn takes(from: *const f32, a: usize, kind: usize, b: usize, last: usize) -> f64 {
            assert_eq!((a, kind & 0xFF00, b, last), (11, 0xAB00, 22, 33));
            // SAFETY: what the test gave, or what is ours.
            f64::from(unsafe { from.read() })
        }
        extern "C" fn keeps(to: *mut f32, x: f32) -> usize {
            // SAFETY: the test's own object.
            unsafe { to.write(x) };
            to as usize
        }
        const LIST: usize = 0x1234_5678;
        #[repr(C)]
        struct Map {
            list: usize,
            between: [usize; 39],
            place: [f32; 2],
            after: f32,
        }
        assert_eq!(std::mem::offset_of!(Map, place), IN_THE_MAP);
        let mut map = Box::new(Map { list: LIST, between: [0; 39], place: [0.0, 540.0], after: 7.0 });
        for (what, is) in [(&KEEPS_IT, keeps as *const () as usize), (&TAKES_IT, takes as *const () as usize), (&OF_MAPS, LIST)] {
            what.store(is, Relaxed);
        }
        // SAFETY: both hand on what they are given to functions with these arguments.
        let (keep, take) = unsafe {
            (
                std::mem::transmute::<extern "C" fn(), extern "C" fn(*mut f32, f32) -> usize>(kept),
                std::mem::transmute::<extern "C" fn(), extern "C" fn(*const f32, usize, usize, usize, usize) -> f64>(taken),
            )
        };
        let at = |map: &Map| map.place.as_ptr();
        assert_eq!(take(at(&map), 11, 0xAB07, 22, 33), 0.0, "nobody knows of a ring yet");
        let to = map.place.as_mut_ptr();
        assert_eq!(keep(to, 1920.0), to as usize);
        // (The stage of this process is the usual one: what is right is what is there, but taken from elsewhere.)
        assert_eq!(right(to as usize), RIGHT[0].as_ptr() as usize);
        assert_eq!(right(to as usize + 4), RIGHT[1].as_ptr() as usize);
        assert_eq!([0, 1, 2].map(|i| take(to.wrapping_add(i), 11, 0xAB07, 22, 33)), [1920.0, 540.0, 7.0]);
        assert_eq!(right(to as usize + 8), to as usize + 8);
        assert_eq!(take(to, 11, 0xAB06, 22, 33), 1920.0, "a number of another kind");
        // The map is gone, and something else lies there.
        map.list = LIST + 8;
        assert_eq!(right(to as usize), to as usize);
        PLACE.store(0x10_0000, Relaxed);
        assert_eq!(right(0x10_0000), 0x10_0000, "nothing is there at all");
    }
}
