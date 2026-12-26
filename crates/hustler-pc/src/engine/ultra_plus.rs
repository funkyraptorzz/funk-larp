//! Room for the ray-tracing structures: for the finest quality, `bvh_quality = ultra+`, level 4, which the engine's own menus do not offer; and for the
//! two below Ultra, which have Ultra's.
//!
//! The function that sizes the structures' pool knows two levels by name, 0 and 3; every other one gets what 1 and 2 get, and so does 4, which asks for
//! more than 3 does (wider build radii, more of them a frame): objects that need a new entry past the limit get none, and the detailed models are not
//! taken for rays. With this 4 goes where 3 goes ([`LIKE_ULTRA`]), and gets twice the room of it: the numbers are in 28 places in the code, and each of
//! them reads its own now ([`SITES`]). Levels 0 to 3 have what they had.
//!
//! The pool's beginning calls that function with the level before it reads the sizes, also when it is made again: so that call says what counts, not the
//! menu, where the level may be another by then. The limits are of what is built for a frame, not of all that is seen. Numbers that are packed
//! elsewhere stay: the table of pieces of 24 bytes has ten bits for a place in it, and the one of hits a form of its own.
//!
//! Levels 1 and 2 have 384 new entries a frame and 500 MiB from the engine where Ultra has 1,024 and 700. In a full street of a large picture that is
//! close to what is asked for (340 to 379 in one player's log): what comes last has no entry, and its shadow comes late, or comes and goes. So they
//! get Ultra's numbers, unless the card has less than 9 GiB; which objects go to rays with their detailed model stays as the level has it ([`WAY`]).
//! `LARP_RT_ROOM=0` leaves them as they are, `1` gives every card the room.
//!
//! (Fidelity's, `apps/larp` `hooks/ultra_plus.rs`; what level 4 does after sov87's guide to larp-rt-ultra; GPL-3.0.)
use std::sync::atomic::{AtomicU32, AtomicUsize, Ordering};

const SETUP: usize = 0x0325_e740;
const CALL: usize = 0x00bf_b0d8;
const CALL_BYTES: [u8; 5] = [0xe8, 0x63, 0x36, 0x66, 0x02];
static IMAGE: AtomicUsize = AtomicUsize::new(0);
/// A byte the same function sets for level 3 alone: whether an object may go on to its detailed model by its own mark.
const WAY: usize = 0x0840_d8e2;

/// Whether a level gets Ultra's room, with a card of so many bytes.
fn roomy(level: u32, card: u64, asked: Option<&str>) -> bool {
    matches!(level, 1 | 2)
        && match asked.map(str::trim) {
            Some("0") => false,
            Some("1") => true,
            _ => card >= 9 << 30,
        }
}

/// Has `original` set what goes with `level`; with `roomy` what goes with level 3, but for the [`WAY`].
///
/// # Safety
/// `way` is where `original` puts that byte.
unsafe fn sized(level: u32, roomy: bool, way: *mut u8, original: impl Fn(u32)) {
    original(level);
    if roomy {
        // SAFETY: by contract.
        let own = unsafe { way.read() };
        original(3);
        // SAFETY: by contract.
        unsafe { way.write(own) };
    }
}

/// In [`SETUP`]: `cmp ecx, 3; je`, and `jge` in its place.
const LIKE_ULTRA: (usize, [u8; 5], [u8; 5]) = (0x0325_e744, [0x83, 0xf9, 0x03, 0x74, 0x3e], [0x83, 0xf9, 0x03, 0x7d, 0x3e]);

const JOBS: u32 = 1024;
const PLUS_JOBS: u32 = 2 * JOBS;
const VERTICES: u32 = 2 * 0x60_0000;
const ARENA: u64 = 1400 << 20;
const AUXILIARY: u32 = 2 * 0x10_0000;
const _: () = assert!(VERTICES <= 1 << 24 && ARENA <= i32::MAX as u64);

struct Limit {
    ultra: u32,
    plus: u32,
    current: AtomicU32,
}

impl Limit {
    const fn new(ultra: u32, plus: u32) -> Self {
        Self {
            ultra,
            plus,
            current: AtomicU32::new(ultra),
        }
    }

    fn for_level(&self, level: u32) -> u32 {
        if level == 4 { self.plus } else { self.ultra }
    }
}

static WORK: Limit = Limit::new(JOBS, PLUS_JOBS);
static GEOMETRIES: Limit = Limit::new(16 * JOBS, 16 * PLUS_JOBS);
static TRANSFORM_BYTES: Limit = Limit::new(64 * JOBS, 64 * PLUS_JOBS);
static TRANSFORM_END: Limit = Limit::new(JOBS - 1, PLUS_JOBS - 1);
const LIMITS: [&Limit; 4] = [&WORK, &GEOMETRIES, &TRANSFORM_BYTES, &TRANSFORM_END];

/// Only the high side of the title's high/low selection changes. Many of
/// these MOV instructions sit between a CMP and its CMOV. Preserve flags,
/// all other registers and the zero-extension of the 32-bit destination.
#[derive(Clone, Copy)]
enum Op {
    Eax,
    Ecx,
    Edx,
    Ebp,
    R8d,
    AddEax,
}

impl Op {
    fn original(self, value: u32) -> Vec<u8> {
        let mut bytes = match self {
            Self::Eax => vec![0xb8],
            Self::Ecx => vec![0xb9],
            Self::Edx => vec![0xba],
            Self::Ebp => vec![0xbd],
            Self::R8d => vec![0x41, 0xb8],
            Self::AddEax => vec![0x05],
        };
        bytes.extend(value.to_le_bytes());
        bytes
    }

    fn stub(self, word: &AtomicU32) -> Vec<u8> {
        // Load the address in the destination, then read one aligned dword.
        // EAX uses MOV moffs32 directly. ADD borrows RCX across the add,
        // with PUSH/POP preserving the result flags. No calls into Rust.
        let (head, tail): (&[u8], &[u8]) = match self {
            Self::Eax => (&[0xa1], &[]),
            Self::Ecx => (&[0x48, 0xb9], &[0x8b, 0x09]),
            Self::Edx => (&[0x48, 0xba], &[0x8b, 0x12]),
            Self::Ebp => (&[0x48, 0xbd], &[0x8b, 0x6d, 0x00]),
            Self::R8d => (&[0x49, 0xb8], &[0x45, 0x8b, 0x00]),
            Self::AddEax => (&[0x51, 0x48, 0xb9], &[0x03, 0x01, 0x59]),
        };
        let address = (word as *const AtomicU32 as usize as u64).to_le_bytes();
        [head, &address, tail, &[0xc3]].concat()
    }
}

use Op::*;

// Instruction RVAs, not addresses of the four-byte immediate within them.
const SITES: &[(usize, Op, &Limit)] = &[
    // Per-fill build and vertex-work admissions, including the shared gate
    // at 515fa73. A previous-fill record may still need a current-fill slot.
    (0x0007_51e5, Ecx, &WORK),
    (0x006a_8a37, Eax, &WORK),
    (0x006a_8e95, Eax, &WORK),
    (0x0326_6df8, Edx, &WORK),
    (0x0326_6f2c, Edx, &WORK),
    (0x0326_8ee6, Eax, &WORK),
    (0x0326_96c4, Eax, &WORK),
    (0x0326_a127, Eax, &WORK),
    (0x0326_b463, Eax, &WORK),
    (0x0503_b5ef, Eax, &WORK),
    (0x0515_fa73, Ecx, &WORK),
    (0x0536_d731, Eax, &WORK),
    (0x0552_dc4a, Eax, &WORK),
    (0x0557_5ad8, Ecx, &WORK),
    // Both map and queue reservations, the two metadata buffers, the
    // compaction queue limit and the post-build size slots.
    (0x00bf_b524, Eax, &WORK),
    (0x00bf_b576, AddEax, &WORK),
    (0x00bf_b5c9, Eax, &WORK),
    (0x00bf_b622, AddEax, &WORK),
    (0x00bf_ba49, Edx, &WORK),
    (0x0007_5276, R8d, &WORK),
    (0x00bf_bc54, Ecx, &WORK),
    // 176-byte and 72-byte geometry tables. The first count doubles as
    // the resize key at bfb4a4 for both map and queue reservations.
    (0x00bf_b48f, Ebp, &GEOMETRIES),
    (0x00bf_b4d5, Eax, &GEOMETRIES),
    (0x0325_f25d, Eax, &GEOMETRIES),
    (0x0325_f2a3, Eax, &GEOMETRIES),
    // Reserve the last transform as before. Allocation and binding use
    // the same byte size per plane before the game's plane multiplier.
    (0x016f_1779, Edx, &TRANSFORM_END),
    (0x0325_f212, Eax, &TRANSFORM_BYTES),
    (0x0326_0e8c, Eax, &TRANSFORM_BYTES),
];

/// In the place of [`SETUP`] in that one call, before anything of the pool is made. The engine's own also chooses the way to the detailed models.
unsafe extern "system" fn setup(level: u32) {
    let base = IMAGE.load(Ordering::Acquire);
    // SAFETY: the function whose call this took, which gives nothing back.
    let original: unsafe extern "system" fn(u32) = unsafe { std::mem::transmute(base + SETUP) };
    let roomy = roomy(level, crate::render::card_memory(), std::env::var("LARP_RT_ROOM").ok().as_deref());
    // SAFETY: ... which puts that byte there.
    unsafe { sized(level, roomy, (base + WAY) as *mut u8, |level| original(level)) };
    if roomy {
        tracing::info!("the engine: level {level} of the ray-tracing structures has the room of level 3: {JOBS} new ones a frame, 700 MiB");
    }
    if level == 4 {
        // SAFETY: where that function has just put its own. (The size in use, at +0x84207f0, stays: with it the engine finds out whether it has to
        // make the memory anew.)
        unsafe {
            ((base + 0x0842_07dc) as *mut u32).write(VERTICES);
            ((base + 0x0842_07e0) as *mut u64).write(ARENA);
            ((base + 0x0842_07e8) as *mut u32).write(AUXILIARY);
            ((base + 0x0842_07ec) as *mut u32).write(AUXILIARY);
        }
    }
    for limit in LIMITS {
        limit
            .current
            .store(limit.for_level(level), Ordering::Release);
    }
    if level == 4 {
        tracing::info!(
            "the engine: room for ultra+ ray-tracing structures: {} a frame, {} vertices, {} MiB, {} parts",
            PLUS_JOBS,
            VERTICES,
            ARENA >> 20,
            GEOMETRIES.plus
        );
    }
}

/// # Safety
/// See [`super::install`].
pub(super) unsafe fn install(base: usize) -> Result<(), String> {
    const WHAT: &str = "the room for ray-tracing structures";
    // All of them are looked at before the first is changed; and what chooses the sizes comes last: until then every place reads what it had.
    let is = |rva: usize, bytes: &[u8]| {
        // SAFETY: in the program's code, by contract.
        let there = unsafe { std::slice::from_raw_parts((base + rva) as *const u8, bytes.len()) };
        if there == bytes { Ok(()) } else { Err(format!("the engine: {WHAT} at +{rva:#x} is another")) }
    };
    is(CALL, &CALL_BYTES)?;
    is(SETUP, &[0x48, 0x83, 0xec, 0x28])?;
    for &(rva, op, limit) in SITES {
        is(rva, &op.original(limit.ultra))?;
    }
    let (rva, old, new) = LIKE_ULTRA;
    // SAFETY: by contract; the same comparison, and the jump to the same place for one level more.
    unsafe { super::change(base, rva, &old, &new, WHAT)? };
    for &(rva, op, limit) in SITES {
        // SAFETY: one whole instruction each, which was compared; in its place the same number is read from a word that lives as long as the process.
        unsafe { larp_loader::call_stub(base + rva, &op.original(limit.ultra), &op.stub(&limit.current)) }.map_err(|e| format!("the engine: {WHAT} at +{rva:#x}: {e}"))?;
    }
    IMAGE.store(base, Ordering::Release);
    // SAFETY: a call of a function with this signature.
    unsafe { larp_loader::call_site(base + CALL, &CALL_BYTES, setup as *const () as usize) }.map_err(|e| format!("the engine: {WHAT} at +{CALL:#x}: {e}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_four_expands_and_switching_back_resets_every_limit() {
        for level in [0, 1, 2, 3, 4, 3, 5, 4, 0] {
            let jobs = if level == 4 { 2048 } else { 1024 };
            assert_eq!(WORK.for_level(level), jobs);
            assert_eq!(GEOMETRIES.for_level(level), 16 * jobs);
            assert_eq!(TRANSFORM_BYTES.for_level(level), 64 * jobs);
            assert_eq!(TRANSFORM_END.for_level(level), jobs - 1);
        }
        assert_eq!(VERTICES, 12_582_912);
        assert_eq!(ARENA, 1400 * 1024 * 1024);
        assert_eq!(AUXILIARY, 2_097_152);
    }

    #[test]
    fn the_levels_below_ultra_have_its_room_and_their_own_way() {
        const GIB: u64 = 1 << 30;
        assert_eq!([0, 1, 2, 3, 4].map(|level| roomy(level, 16 * GIB, None)), [false, true, true, false, false]);
        assert_eq!([None, Some("0"), Some(" 1 ")].map(|asked| roomy(2, 8 * GIB, asked)), [false, false, true]);
        assert!(!roomy(2, 24 * GIB, Some("0")));
        for (level, roomy, sizes, way) in [(2, false, 500, 0u8), (2, true, 700, 0), (3, false, 700, 1)] {
            let (size, mut byte) = (std::cell::Cell::new(0), 9u8);
            let at = &raw mut byte;
            // SAFETY: this byte, which lives as long.
            unsafe {
                sized(level, roomy, at, |level| {
                    size.set(if level == 3 { 700 } else { 500 });
                    at.write(u8::from(level == 3));
                })
            };
            assert_eq!((size.get(), byte), (sizes, way), "level {level}");
        }
    }

    #[test]
    fn level_four_goes_where_level_three_goes() {
        let (rva, old, new) = LIKE_ULTRA;
        // The comparison is the second instruction of the function; only what the jump asks is another.
        assert_eq!((rva, old[..3] == new[..3], old[4] == new[4]), (SETUP + 4, true, true));
        assert_eq!((old[3], new[3], rva + 5 + usize::from(new[4])), (0x74, 0x7d, 0x0325_e787));
    }

    #[test]
    fn sites_are_disjoint_and_cover_both_sides_of_each_resize() {
        let mut ranges = vec![CALL..CALL + 5];
        let mut counts = [0; 4];
        for &(rva, op, limit) in SITES {
            let index = LIMITS
                .iter()
                .position(|&other| std::ptr::eq(limit, other))
                .unwrap();
            counts[index] += 1;
            let end = rva + op.original(limit.ultra).len();
            assert!(
                ranges
                    .iter()
                    .all(|other| end <= other.start || other.end <= rva)
            );
            ranges.push(rva..end);
            assert!(op.stub(&limit.current).len() <= 48);
        }
        assert_eq!(counts, [21, 4, 2, 1]);
        assert_eq!(
            CALL + 5 + u32::from_le_bytes(CALL_BYTES[1..].try_into().unwrap()) as usize,
            SETUP
        );
    }
}
