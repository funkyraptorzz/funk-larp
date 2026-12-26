//! Windows, windshields and other glass seen with the camera under water.
//!
//! The engine draws glass over a copy of the scene behind it. Two passes of plain glass (0x0B, and 0x2B for the mirrored one) get black in place of that
//! copy. With the camera under water glass is drawn once more behind the water, by a caller that says so with the fourth argument, and by then there is a
//! scene to be seen: black behind the glass is what makes it black. The test asks only which pass it is:
//!
//! ```text
//! 89 F0        mov  eax, esi      ; the pass
//! 83 C8 20     or   eax, 20h
//! 83 F8 2B     cmp  eax, 2Bh      ; 0Bh or 2Bh
//! 0F 84 ..     je   <black>
//! ```
//!
//! In its eight bytes one that also asks for the fourth argument to be nought:
//!
//! ```text
//! 8D 46 F5     lea  eax, [rsi - 0Bh]
//! 24 DF        and  al, DFh       ; 0 for 0Bh and 2Bh
//! 40 08 F8     or   al, dil       ; the fourth argument
//! ```
//!
//! (Found in Coroq, `hooks/water_glass.rs`; GPL-3.0. By way of Fidelity.)

const TEST: usize = 0x20_5046;
const BLACK: [u8; 8] = [0x89, 0xF0, 0x83, 0xC8, 0x20, 0x83, 0xF8, 0x2B];
const SCENE: [u8; 8] = [0x8D, 0x46, 0xF5, 0x24, 0xDF, 0x40, 0x08, 0xF8];
/// What the new test rests on: the pass is kept in `esi` and the fourth argument in `edi`, and nothing behind the test reads `eax`.
const AROUND: [(usize, &[u8]); 3] = [
    (0x20_4CC0, &[0x89, 0xD6]),
    (0x20_4CD8, &[0x44, 0x89, 0xCF, 0x44, 0x89, 0xC5]),
    (0x20_504E, &[0x0F, 0x84, 0xEA, 0x02, 0x00, 0x00, 0x89, 0xE9, 0x89, 0xFA, 0x41, 0x89, 0xD8]),
];

/// # Safety
/// See [`super::install`].
pub(super) unsafe fn install(base: usize) -> Result<(), String> {
    for (at, code) in AROUND {
        // SAFETY: the program of this build.
        if unsafe { std::slice::from_raw_parts((base + at) as *const u8, code.len()) } != code {
            return Err(format!("the engine: what is behind glass at +{at:#x} is another"));
        }
    }
    // SAFETY: by contract; whole instructions for whole ones, and nothing jumps in between.
    unsafe { super::change(base, TEST, &BLACK, &SCENE, "what is behind glass") }
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows_sys::Win32::System::Memory::{MEM_COMMIT, MEM_RELEASE, MEM_RESERVE, PAGE_EXECUTE_READWRITE, VirtualAlloc, VirtualFree};

    /// Whether `test`, as the processor does it, goes to black for `pass`.
    fn black(test: &[u8; 8], pass: u32, behind_the_water: bool) -> bool {
        // push rsi; push rdi; mov esi, ecx; mov edi, edx; <test>; sete al; movzx eax, al; pop rdi; pop rsi; ret
        let mut code = vec![0x56, 0x57, 0x89, 0xCE, 0x89, 0xD7];
        code.extend(test);
        code.extend([0x0F, 0x94, 0xC0, 0x0F, 0xB6, 0xC0, 0x5F, 0x5E, 0xC3]);
        // SAFETY: a page of our own with whole instructions in it.
        unsafe {
            let page = VirtualAlloc(std::ptr::null(), 4096, MEM_COMMIT | MEM_RESERVE, PAGE_EXECUTE_READWRITE);
            assert!(!page.is_null());
            std::ptr::copy_nonoverlapping(code.as_ptr(), page.cast::<u8>(), code.len());
            let run: extern "system" fn(u32, u32) -> u32 = std::mem::transmute(page);
            // (The engine's callers set one byte of the argument.)
            let taken = run(pass, 0xA5A5_A500 | u32::from(behind_the_water));
            VirtualFree(page, 0, MEM_RELEASE);
            taken != 0
        }
    }

    #[test]
    fn only_glass_drawn_again_behind_the_water_has_the_scene() {
        for pass in 0..=0xFF {
            let glass = pass == 0x0B || pass == 0x2B;
            for behind in [false, true] {
                assert_eq!(black(&BLACK, pass, behind), glass, "the engine's, {pass:#x}");
                assert_eq!(black(&SCENE, pass, behind), glass && !behind, "ours, {pass:#x} {behind}");
            }
        }
    }
}
