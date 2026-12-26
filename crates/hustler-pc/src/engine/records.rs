//! Room for twice as many of the records a draw names its resources by, and no crash when even those are not enough.
//!
//! The engine keeps a record of 48 bytes for each set of resources, in a pool of 20,000 that it makes once. When all are in use its function answers 0,
//! and whoever asked writes the record there: the game ends, writing 0x10 at +0x4f3fc13, on every thread that wants a record just then.
//!
//! The pool is the last thing in a piece of the frames' data ([`crate::render`]) of which 10.5 MB are not used. Right after the engine has shared that
//! piece out, the pool's size becomes 40,000 records; the engine makes the pool, the list of those that are free and the card's view of it from the size.
//! It cannot be more: the records given back in a frame go into a list of 40,000, and nothing looks whether it is full.
//!
//! When all 40,000 are in use, whoever asks gets the engine's own record for "none", which every set begins with, and writes to memory of ours. What it
//! draws may lack its textures until the engine makes its record again.
//!
//! (Found by ExzoTikStyle and vanya890, larpcity/larp #371 `5617766a`, after sanleesam's, skuza-oss/vodka #3802; GPL-3.0-or-later. By way of Fidelity.)
use std::cell::UnsafeCell;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};

/// The call that shares the piece out, before the pool is made.
const SHARED_OUT: (usize, [u8; 5]) = (0xCB_A720, [0xE8, 0x4B, 0xDA, 0x00, 0x00]);
/// Where the pool lies (an address) and how many bytes it has (32 bits); the piece it lies in, and that one's bytes (64 bits each).
const POOL: usize = 0x77A_E2F8;
const BYTES: usize = 0x77A_E300;
const PIECE: usize = 0x77A_EB08;
const PIECE_BYTES: usize = 0x77A_EB18;
/// The size of the piece as the engine has it. (Ours is larger, see `MORE` in `crate::render`: what is larger lies before the pool.)
const OWN_BYTES: usize = 47 << 20;
const RECORD: usize = 48;
const OWN: usize = 20_000;
const MOST: usize = 40_000;
/// The end of the function that finds a free record, behind its lock: `mov [rsi], eax` (its number); `mov rax, rdi` (where it is, or 0).
const TAKEN: usize = 0x4F3_FC06;
const TAKEN_HAS: [u8; 5] = [0x89, 0x06, 0x48, 0x89, 0xF8];
/// The number of the engine's record for "none" (32 bits).
const NONE: usize = 0x6BA_7C30;

/// So many bytes the pool gets, if everything lies as it does in this build.
fn larger(pool: usize, bytes: u32, piece: usize, piece_bytes: usize) -> Option<u32> {
    let known = piece_bytes == OWN_BYTES || piece_bytes == OWN_BYTES + crate::render::pool::MORE as usize;
    if !known || piece == 0 || pool < piece || bytes as usize != OWN * RECORD {
        return None;
    }
    let wanted = MOST * RECORD;
    (pool.checked_add(wanted)? <= piece.checked_add(piece_bytes)?).then_some(wanted as u32)
}

/// The engine has just shared the piece out, and makes the pool next, on this thread.
fn shared_out(_: usize, base: usize) {
    // SAFETY: variables of the engine's, which this thread has just written.
    unsafe {
        let long = |at: usize| ((base + at) as *const usize).read_volatile();
        let bytes = (base + BYTES) as *mut u32;
        let had = bytes.read_volatile();
        match larger(long(POOL), had, long(PIECE), long(PIECE_BYTES)) {
            Some(gets) => {
                bytes.write_volatile(gets);
                tracing::info!("the engine: room for {MOST} records of draws, not {OWN}");
            }
            None => tracing::warn!("the engine: the records of draws lie elsewhere (their {had} bytes stay; the piece has {})", long(PIECE_BYTES)),
        }
    }
}

/// Where a thread writes a record there was no room for: the function gives its lock back before that, so each has its own.
struct Spare(UnsafeCell<[u8; 128]>);

impl Spare {
    /// 64 bytes in it that begin on a multiple of 64.
    fn line(&self) -> *mut u8 {
        let start = self.0.get().cast::<u8>();
        // SAFETY: at most 63 bytes in, so the 64 behind are in the 128.
        unsafe { start.add(start.addr().wrapping_neg() & 63) }
    }
}

thread_local! {
    static SPARE: Spare = const { Spare(UnsafeCell::new([0; 128])) };
}

/// How often there was none.
static REFUSED: AtomicU64 = AtomicU64::new(0);

extern "system" fn full() -> *mut u8 {
    let n = REFUSED.fetch_add(1, Relaxed) + 1;
    if n.is_power_of_two() {
        tracing::warn!("the engine: no record of a draw is free, for the {n}th time; what is drawn may lack textures for a moment");
    }
    SPARE.with(Spare::line)
}

/// In place of the function's end: the same, but where there is no record ([`full`]'s answer is one then, and the number is that of "none"). Of the
/// registers only `rcx` is another, and the function sets it again before it reads it.
fn end(none: usize, full: usize) -> Vec<u8> {
    // pushfq; test rdi, rdi; jnz to popfq
    let mut code = vec![0x9C, 0x48, 0x85, 0xFF, 0x75, 0];
    // (The stack is on a multiple of 16 there; the call here, the flags and these 32 bytes keep it so.) sub rsp, 20h; mov rax, full
    code.extend([0x48, 0x83, 0xEC, 0x20, 0x48, 0xB8]);
    code.extend(full.to_le_bytes());
    // call rax; add rsp, 20h; mov rdi, rax; mov rcx, none
    code.extend([0xFF, 0xD0, 0x48, 0x83, 0xC4, 0x20, 0x48, 0x89, 0xC7, 0x48, 0xB9]);
    code.extend(none.to_le_bytes());
    // mov eax, [rcx]
    code.extend([0x8B, 0x01]);
    code[5] = (code.len() - 6) as u8;
    code.push(0x9D);
    code.extend(TAKEN_HAS);
    code.push(0xC3);
    code
}

/// The end goes in first: without it the pool stays as it is.
///
/// # Safety
/// See [`super::install`].
pub(super) unsafe fn install(base: usize) -> Result<(), String> {
    let why = |at: usize| move |e: larp_loader::DetourError| format!("the engine: the records of draws at +{at:#x}: {e}");
    // SAFETY: by contract. Two whole instructions, which nothing jumps in between; and a call of a function that returns.
    unsafe {
        larp_loader::call_stub(base + TAKEN, &TAKEN_HAS, &end(base + NONE, full as *const () as usize)).map_err(why(TAKEN))?;
        larp_loader::call_after(base + SHARED_OUT.0, &SHARED_OUT.1, shared_out, base).map_err(why(SHARED_OUT.0))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows_sys::Win32::System::Memory::{MEM_COMMIT, MEM_RELEASE, MEM_RESERVE, PAGE_EXECUTE_READWRITE, VirtualAlloc, VirtualFree};

    #[test]
    fn the_pool_grows_where_there_is_room_and_nowhere_else() {
        const PIECE: usize = 0x436F_0000;
        let more = crate::render::pool::MORE as usize;
        for (before, piece) in [(0, OWN_BYTES), (more, OWN_BYTES + more)] {
            let pool = PIECE + 37_748_736 + before;
            assert_eq!(larger(pool, 960_000, PIECE, piece), Some(1_920_000));
            let last = PIECE + piece - 1_920_000;
            assert_eq!([larger(last, 960_000, PIECE, piece), larger(last + 1, 960_000, PIECE, piece)], [Some(1_920_000), None]);
            for bytes in [0, 959_999, 1_920_000] {
                assert_eq!(larger(pool, bytes, PIECE, piece), None);
            }
            assert_eq!(larger(pool, 960_000, PIECE, piece + 1), None);
            assert_eq!([larger(pool, 960_000, 0, piece), larger(PIECE - 1, 960_000, PIECE, piece), larger(usize::MAX - 8, 960_000, PIECE, piece)], [None; 3]);
        }
    }

    #[test]
    fn whoever_gets_no_record_gets_the_one_for_none_and_memory_of_ours() {
        static NUMBER: u32 = 77;
        // `(number out, record, number, flags) -> record`; the flags behind the place go to number out + 8.
        type End = extern "system" fn(*mut u64, *mut u8, u32, u64) -> *mut u8;
        let mut code = vec![
            0x56, 0x57, 0x48, 0x83, 0xEC, 0x28, // push rsi; push rdi; sub rsp, 28h
            0x48, 0x89, 0xCE, 0x48, 0x89, 0xD7, 0x44, 0x89, 0xC0, // mov rsi, rcx; mov rdi, rdx; mov eax, r8d
            0x41, 0x51, 0x9D, // push r9; popfq
        ];
        let at = code.len();
        code.extend(TAKEN_HAS);
        code.extend([
            0x9C, 0x59, 0x48, 0x89, 0x4E, 0x08, // pushfq; pop rcx; mov [rsi+8], rcx
            0x48, 0x83, 0xC4, 0x28, 0x5F, 0x5E, 0xC3, // add rsp, 28h; pop rdi; pop rsi; ret
        ]);
        // CF, PF, AF, ZF, SF and OF.
        const STATUS: u64 = 0x8D5;
        // SAFETY: a page of this test's own with whole instructions in it.
        unsafe {
            let page = VirtualAlloc(std::ptr::null(), code.len(), MEM_COMMIT | MEM_RESERVE, PAGE_EXECUTE_READWRITE);
            assert!(!page.is_null());
            std::ptr::copy_nonoverlapping(code.as_ptr(), page.cast(), code.len());
            let ours = end(&raw const NUMBER as usize, full as *const () as usize);
            assert!(ours.len() <= 48);
            larp_loader::call_stub(page as usize + at, &TAKEN_HAS, &ours).unwrap();
            let run: End = std::mem::transmute(page);
            for flags in [0, STATUS, 0x081, 0x840] {
                let (mut out, mut record) = ([0u64; 2], [0u8; 48]);
                assert_eq!(run(out.as_mut_ptr(), record.as_mut_ptr(), 42, flags | 2), record.as_mut_ptr());
                assert_eq!((out[0], out[1] & STATUS), (42, flags));
                let mut out = [0u64; 2];
                let given = run(out.as_mut_ptr(), std::ptr::null_mut(), 42, flags | 2);
                assert_eq!((given, out[0], out[1] & STATUS), (SPARE.with(Spare::line), u64::from(NUMBER), flags));
                given.write_bytes(1, RECORD);
            }
            VirtualFree(page, 0, MEM_RELEASE);
        }
    }
}
