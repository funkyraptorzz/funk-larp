//! Hair in the sun with the lamps' ray-traced shadows on Low.
//!
//! The sun's shadow is traced in blocks of 16 x 16 pixels. Four programs do the blocks that hold hair (`CS_ShadowRenderTiledMiscHair` and its three
//! siblings), and a block comes to them only where it touches a box the engine has put around somebody's hair. It makes that box (+0x3B14B9) for hair
//! with bit 28 in its flags, and takes the bit from three bytes it sets once, as it starts, and only if `rt_local_shadows` is above Low. So with the
//! lamps' shadows on Low, which is the game's own choice, the sun's programs for hair never run: their blocks go to the program for everything with
//! holes in it, and hair with the sun behind or beside it glows all through.
//!
//! ```text
//! 80 3D ..       cmp   byte [+8D7AAE0h], 0
//! 74 1A          je    <none>
//! 8A 0D ..       mov   cl, [+8D59C29h]
//! 0A 0D ..       or    cl, [+8D59C28h]
//! 8B 45 F0       mov   eax, [rbp - 10h]    ; the flags
//! 0F B6 C9       movzx ecx, cl
//! 83 E1 01       and   ecx, 1
//! C1 E1 1C       shl   ecx, 1Ch            ; bit 28
//! EB 05          jmp   <both>
//! 8B 45 F0       mov   eax, [rbp - 10h]    ; <none>
//! 31 C9          xor   ecx, ecx
//! 25 FF FF FF EF and   eax, EFFFFFFFh      ; <both>: and then or eax, ecx
//! ```
//!
//! In the place of its first three instructions one that always has the bit:
//!
//! ```text
//! 8B 45 F0       mov   eax, [rbp - 10h]
//! B9 00 00 00 10 mov   ecx, 10000000h
//! EB 1E          jmp   <both>
//! 0F 1F 44 00 00 nop
//! ```
//!
//! The three bytes stay as they are, for the shadows of lamps go by them, too. More boxes than there is room for do no harm: the function that adds one
//! (+0x516E2D0) leaves out what is too much. With the lamps' shadows on Full nothing changes.
//!
//! `LARP_HAIR_TILE_SHADOWS=0` leaves the engine as it is.
//!
//! (Found in larp-more-better, `hair.rs`; by way of Beer, which also compares where the two ways meet; GPL-3.0.)

const SWITCH: &str = "LARP_HAIR_TILE_SHADOWS";
const AT: usize = 0x3B_10A5;
/// The engine's, whole. By larp-more-better nothing else in the program jumps into it but to its first byte.
const ASKS: [u8; 45] = [
    0x80, 0x3D, 0x34, 0x9A, 0x9C, 0x08, 0x00, 0x74, 0x1A, 0x8A, 0x0D, 0x75, 0x8B, 0x9A, 0x08, 0x0A, 0x0D, 0x6E, 0x8B, 0x9A, 0x08, 0x8B, 0x45, 0xF0, 0x0F,
    0xB6, 0xC9, 0x83, 0xE1, 0x01, 0xC1, 0xE1, 0x1C, 0xEB, 0x05, 0x8B, 0x45, 0xF0, 0x31, 0xC9, 0x25, 0xFF, 0xFF, 0xFF, 0xEF,
];
const ALWAYS: [u8; 15] = [0x8B, 0x45, 0xF0, 0xB9, 0x00, 0x00, 0x00, 0x10, 0xEB, 0x1E, 0x0F, 0x1F, 0x44, 0x00, 0x00];

/// # Safety
/// See [`super::install`].
pub(super) unsafe fn install(base: usize) -> Result<(), String> {
    if std::env::var(SWITCH).is_ok_and(|v| v.trim() == "0") {
        tracing::info!("the engine: hair in the sun has its own shadow only with the lamps' ray-traced shadows above Low ({SWITCH}=0)");
        return Ok(());
    }
    // SAFETY: by contract.
    unsafe { put(base) }
}

/// # Safety
/// `base + AT` is the engine's code, or as many bytes of ours, and nobody runs it now.
unsafe fn put(base: usize) -> Result<(), String> {
    // SAFETY: by contract.
    if unsafe { std::slice::from_raw_parts((base + AT) as *const u8, ASKS.len()) } != ASKS {
        return Err(format!("the engine: the shadow of hair in the sun at +{AT:#x} is another"));
    }
    // SAFETY: by contract; whole instructions for whole ones, and nothing jumps in between (see `ASKS`).
    unsafe { super::change(base, AT, &ASKS[..ALWAYS.len()], &ALWAYS, "the shadow of hair in the sun") }
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows_sys::Win32::System::Memory::{MEM_COMMIT, MEM_RELEASE, MEM_RESERVE, PAGE_EXECUTE_READWRITE, VirtualAlloc, VirtualFree};

    const BIT: u32 = 1 << 28;

    /// A page of our own with `bytes` in it, which can be run.
    fn page(bytes: &[u8]) -> *mut u8 {
        // SAFETY: as many bytes as there are, into a page of our own.
        unsafe {
            let at = VirtualAlloc(std::ptr::null(), 4096, MEM_COMMIT | MEM_RESERVE, PAGE_EXECUTE_READWRITE).cast::<u8>();
            assert!(!at.is_null() && bytes.len() <= 4096);
            std::ptr::copy_nonoverlapping(bytes.as_ptr(), at, bytes.len());
            at
        }
    }

    /// `code`, after [`put`] has been at it.
    fn after(code: [u8; 45]) -> (Result<(), String>, [u8; 45]) {
        let at = page(&code);
        // SAFETY: a page of our own, as if the program were mapped so that the place is at its beginning.
        unsafe {
            let done = put(at as usize - AT);
            let is = at.cast::<[u8; 45]>().read();
            VirtualFree(at.cast(), 0, MEM_RELEASE);
            (done, is)
        }
    }

    /// What the processor makes of `flags` in `code` (the engine's, or with ours in it), with `said` in the three bytes: +0x8D59C28, the one behind it,
    /// and +0x8D7AAE0.
    fn flags(code: [u8; 45], flags: u32, said: [u8; 3]) -> u32 {
        /// Where the three bytes are in our page.
        const SAID: usize = 0x200;
        // push rbp; lea rbp, [rsp + 20h]; mov [rbp - 10h], ecx (the caller's room for the argument); <code>; or eax, ecx; pop rbp; ret
        let mut all = vec![0x55, 0x48, 0x8D, 0x6C, 0x24, 0x20, 0x89, 0x4D, 0xF0];
        let start = all.len();
        all.extend(code);
        all.extend([0x09, 0xC8, 0x5D, 0xC3]);
        // The three bytes are counted from the end of the instruction that reads them, and are elsewhere here. (Ours has none in its own bytes.)
        for (word, end, byte) in [(2, 7, 2), (11, 15, 1), (17, 21, 0)] {
            if code == ASKS || word >= ALWAYS.len() {
                all[start + word..][..4].copy_from_slice(&((SAID + byte - start - end) as u32).to_le_bytes());
            }
        }
        all.resize(SAID, 0xCC);
        all.extend(said);
        let at = page(&all);
        // SAFETY: whole instructions, in a page of our own.
        unsafe {
            let run: extern "system" fn(u32) -> u32 = std::mem::transmute(at);
            let made = run(flags);
            VirtualFree(at.cast(), 0, MEM_RELEASE);
            made
        }
    }

    #[test]
    fn hair_has_its_box_whatever_the_lamps_shadows_are() {
        let (done, ours) = after(ASKS);
        assert_eq!(done, Ok(()));
        assert!(ours.starts_with(&ALWAYS) && ours[ALWAYS.len()..] == ASKS[ALWAYS.len()..]);
        for before in [0, BIT, 0x0123_4567, 0xFFFF_FFFF, !BIT] {
            for n in 0..8u8 {
                let said = [n & 1, n >> 1 & 1, n >> 2];
                let above_low = said[2] != 0 && (said[0] | said[1]) != 0;
                assert_eq!(flags(ASKS, before, said), if above_low { before | BIT } else { before & !BIT }, "the engine's, {before:#x} {said:?}");
                assert_eq!(flags(ours, before, said), before | BIT, "ours, {before:#x} {said:?}");
            }
        }
    }

    #[test]
    fn the_three_bytes_are_the_ones_named() {
        let read = |word: usize, end: usize| AT + end + u32::from_le_bytes(ASKS[word..][..4].try_into().unwrap()) as usize;
        assert_eq!([read(2, 7), read(11, 15), read(17, 21)], [0x8D7_AAE0, 0x8D5_9C29, 0x8D5_9C28]);
    }

    #[test]
    fn code_that_is_another_stays() {
        // (All of it is looked at, also where the two ways meet.)
        for wrong in 0..ASKS.len() {
            let mut code = ASKS;
            code[wrong] ^= 1;
            let (done, is) = after(code);
            assert!(done.is_err() && is == code, "{wrong}");
        }
    }
}
