//! Native nofilter: the title's screen filters held at their neutral
//! timecycle values (`nofilter_*` in F10 / `settings.ini`,
//! `LARP_NOFILTER_VIGNETTE` / `_COLOR` / `_GRAIN` / `_LENS`). Every group is
//! off unless asked.
//!
//! How (game build 1.0.2.1): each frame the title copies the weather's
//! timecycle values into one array of floats, one per variable, then
//! applies its timecycle modifiers on top. One detour on that update
//! (`update`) runs it, then writes each asked group's values into the
//! array, so they hold over every modifier; the next frame starts again
//! from the weather's values, so a group switched back on is the title's
//! from the next frame on. A variable's place in the array comes from the
//! title's own name table (joaat hash of the name, index).
//!
//! The values (18 in four groups, by their names in the title's timecycle
//! files) are the ones nofilter.luau (github.com/letilav0 nofilter, for
//! VISE) holds; the code addresses are found by VISE's own patterns for
//! the build (`profiles/1.0.2.1.json` `hooks.timecycle_vars`, VISE
//! `core/include/vise/timecycle_vars.hpp`): `update`, `apply` and its
//! `frame_owner` (+0x2480 the array), `register` and its `names` and
//! `name_count`.
//!
//! VISE coexistence: VISE hooks the same `update` (a near jump over its
//! first six bytes) for `VISE::_SET_TIMECYCLE_VAR_OVERRIDE`. The function
//! is found with those six bytes masked and then compared: anything but
//! the title's own prologue there (VISE's hook, another mod's) is left
//! alone with one info line, never detoured twice.

use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU32, AtomicUsize, Ordering};

use larp_game::settings::{NOFILTER_ALL, NOFILTER_COLOR, NOFILTER_GRAIN, NOFILTER_LENS, NOFILTER_VIGNETTE};

/// The timecycle update (VISE `hooks.timecycle_vars` `update`), its first six
/// bytes (`push r15; push r14; push r12`, VISE's `update_move_len`) masked:
/// they are compared with [`UPDATE_PROLOGUE`] after the function is found.
const UPDATE: &str = "?? ?? ?? ?? ?? ?? 56 57 53 48 83 EC 48 C5 F8 29 74 24 30 C5 FA 2A 05 ?? ?? ?? ?? C5 FA 59 05 ?? ?? ?? ?? C5 FA 11 05 ?? ?? ?? ?? E8 ?? ?? ?? ?? 8B 80 CC 01 00 00";
/// The title's own first instructions of the update: whole, five bytes or
/// more, no RIP-relative operand, no branch.
const UPDATE_PROLOGUE: [u8; 6] = [0x41, 0x57, 0x41, 0x56, 0x41, 0x54];
/// The modifiers' apply: `lea r9, [rip+frame_owner]` at +0x1D (its rel32 at
/// +0x20), and the loop's store `vmovss [r9+r11*4+0x2480], xmm3`.
const APPLY: &str = "56 85 C9 0F 8E ?? ?? ?? ?? C5 FA 10 05 ?? ?? ?? ?? 48 8B 05 ?? ?? ?? ?? 89 C9 45 31 C0 4C 8D 0D ?? ?? ?? ?? 4C 8D 15 ?? ?? ?? ?? C5 F0 57 C9 48 C1 E1 02 48 8D 0C 49 C5 FA 5C C2 EB ?? C5 E2 59 DA C5 DA 59 E0 C5 DA 5F DB 0F 1F 80 00 00 00 00 C4 81 7A 11 9C 99 80 24 00 00";
const APPLY_FRAME_OWNER_REL32: usize = 0x20;
const FRAME_OFFSET: usize = 0x2480;
/// The name table's fill: `movzx r8d, word [rip+name_count]` (rel32 at
/// +0x52) and `mov rax, [rip+names]` (rel32 at +0x77).
const REGISTER: &str = "56 57 53 48 83 EC 20 C6 05 ?? ?? ?? ?? 01 48 89 0D ?? ?? ?? ?? C5 F8 10 02 0F B7 15 ?? ?? ?? ?? C5 F8 11 05 ?? ?? ?? ?? 66 81 FA ?? ?? 77 ?? 0F B7 15 ?? ?? ?? ?? B9 ?? ?? ?? ?? E8 ?? ?? ?? ?? 0F B7 15 ?? ?? ?? ?? 48 8B 0D ?? ?? ?? ?? 44 0F B7 05 ?? ?? ?? ?? BE 04 00 00 00 31 FF C6 05 ?? ?? ?? ?? 00 66 41 39 D0 74 ?? 49 89 C9 45 0F B7 D0 41 FF C0 48 8B 05 ?? ?? ?? ?? 66 44 89 05 ?? ?? ?? ?? 8B 0C 31 48 83 C6 18 42 89 0C D0 42 89 7C D0 04";
const REGISTER_NAME_COUNT_REL32: usize = 0x52;
const REGISTER_NAMES_REL32: usize = 0x77;
/// The most names read from the title's table (1,407 in build 1.0.2.1;
/// VISE's `timecycle_max_vars`): a larger count is a table that isn't there.
const MAX_VARS: usize = 8192;

const HOOK_NONE: u8 = 0;
const HOOK_PLACED: u8 = 1;
const HOOK_OTHER_CODE: u8 = 2;

/// Native nofilter's groups held at neutral (`NOFILTER_*` bits).
static MASK: AtomicU8 = AtomicU8::new(0);
static HOOK_STATE: AtomicU8 = AtomicU8::new(HOOK_NONE);

/// Sets or clears one `NOFILTER_*` group bit live.
pub fn set(bit: u8, on: bool) {
    if on {
        MASK.fetch_or(bit & NOFILTER_ALL, Ordering::Relaxed);
    } else {
        MASK.fetch_and(!(bit & NOFILTER_ALL), Ordering::Relaxed);
    }
}

/// The nofilter groups held at neutral this frame.
pub fn mask() -> u8 {
    MASK.load(Ordering::Relaxed) & NOFILTER_ALL
}

/// Whether another mod (such as VISE) already hooked timecycle `update`.
pub fn other_code() -> bool {
    HOOK_STATE.load(Ordering::Relaxed) == HOOK_OTHER_CODE
}

/// One value a group holds: the variable's name in the title's timecycle
/// files, its neutral value, and its group's bit.
#[derive(Debug, Clone, Copy)]
pub struct Hold {
    pub name: &'static str,
    pub value: f32,
    pub group: u8,
}

const fn h(name: &'static str, value: f32, group: u8) -> Hold {
    Hold { name, value, group }
}

/// nofilter.luau's 18 values: vignette 11, colour filter 2, film grain 1,
/// lens effects 4.
pub const HOLDS: [Hold; 18] = [
    // The vignette, and the screen gradient: a colour multiplier for the
    // top, middle and bottom of the screen (1 none) and the dynamic edge
    // darkening the title's effects switch on (0 none).
    h("postfx_vignette_intensity", 0.0, NOFILTER_VIGNETTE),
    h("postfx_grad_top_col_mult", 1.0, NOFILTER_VIGNETTE),
    h("postfx_grad_middle_col_mult", 1.0, NOFILTER_VIGNETTE),
    h("postfx_grad_bottom_col_mult", 1.0, NOFILTER_VIGNETTE),
    h("postfx_grad_top_dynamic_mult", 0.0, NOFILTER_VIGNETTE),
    h("postfx_grad_middle_dynamic_mult", 0.0, NOFILTER_VIGNETTE),
    h("postfx_grad_bot_dynamic_mult", 0.0, NOFILTER_VIGNETTE),
    h("postfx_grad_left_dynamic_mult", 0.0, NOFILTER_VIGNETTE),
    h("postfx_grad_center_dynamic_mult", 0.0, NOFILTER_VIGNETTE),
    h("postfx_grad_right_dynamic_mult", 0.0, NOFILTER_VIGNETTE),
    h("postfx_grad_dynamic_contrast_heuristic_enable", 0.0, NOFILTER_VIGNETTE),
    // The warm yellow/green tint of the colour temperature.
    h("color_temperature_target", 0.0, NOFILTER_COLOR),
    h("color_temperature_tint", 0.0, NOFILTER_COLOR),
    // Film grain.
    h("postfx_noise", 0.0, NOFILTER_GRAIN),
    // Chromatic aberration and lens distortion.
    h("chrom_aberration_coeff", 0.0, NOFILTER_LENS),
    h("chrom_aberration_coeff2", 0.0, NOFILTER_LENS),
    h("lens_dist_coeff", 0.0, NOFILTER_LENS),
    h("lens_dist_cube_coeff", 0.0, NOFILTER_LENS),
];

/// The title's hash of a name (Jenkins one-at-a-time, ASCII lowercased).
pub const fn joaat(name: &str) -> u32 {
    let bytes = name.as_bytes();
    let mut hash: u32 = 0;
    let mut i = 0;
    while i < bytes.len() {
        hash = hash.wrapping_add(bytes[i].to_ascii_lowercase() as u32);
        hash = hash.wrapping_add(hash << 10);
        hash ^= hash >> 6;
        i += 1;
    }
    hash = hash.wrapping_add(hash << 3);
    hash ^= hash >> 11;
    hash.wrapping_add(hash << 15)
}

/// The holds of the groups in `mask`.
pub fn held(mask: u8) -> impl Iterator<Item = &'static Hold> {
    HOLDS.iter().filter(move |h| h.group & mask != 0)
}

/// Where the title keeps what the hook reads and writes.
struct At {
    /// The frame's array of floats.
    frame: usize,
    /// How many floats from `frame` on lie in the image.
    capacity: usize,
    /// The pointer to the name table (`{ hash: u32, index: u32 }` entries).
    names: usize,
    /// Its entry count, a u16.
    name_count: usize,
}

static AT: OnceLock<At> = OnceLock::new();
/// Each hold's index in the frame's array (`u32::MAX`: the title has no such
/// variable), once the title's name table is filled.
static INDICES: OnceLock<[u32; HOLDS.len()]> = OnceLock::new();
/// Calls of the hook while the name table was not there yet: it is looked
/// at again every 64th.
static WAITING: AtomicU32 = AtomicU32::new(0);
static ORIG_UPDATE: AtomicUsize = AtomicUsize::new(0);
static PLACED: AtomicBool = AtomicBool::new(false);

/// A pattern as VISE writes them: hex bytes, `??` any byte.
fn pattern(text: &str) -> Vec<Option<u8>> {
    text.split_whitespace()
        .map(|t| if t == "??" { None } else { Some(u8::from_str_radix(t, 16).expect("a hex byte")) })
        .collect()
}

/// The offset of the one match of `pat` in `hay`; `None` for none or more than one.
fn find_unique(hay: &[u8], pat: &[Option<u8>]) -> Option<usize> {
    let (anchor, first) = pat.iter().enumerate().find_map(|(i, b)| b.map(|b| (i, b)))?;
    if hay.len() < pat.len() {
        return None;
    }
    let matches = |at: usize| pat.iter().zip(&hay[at..at + pat.len()]).all(|(p, &b)| p.is_none_or(|p| p == b));
    let mut found = None;
    let last = hay.len() - pat.len();
    let mut from = 0;
    while from <= last {
        let Some(step) = hay[from + anchor..=last + anchor].iter().position(|&b| b == first) else { break };
        let at = from + step;
        if matches(at) {
            if found.is_some() {
                return None;
            }
            found = Some(at);
        }
        from = at + 1;
    }
    found
}

/// The address a rel32 at `at` points to (the instruction ends with it).
///
/// # Safety
/// `at` must be readable for four bytes.
unsafe fn rel32_target(at: usize) -> usize {
    // SAFETY: by contract.
    let rel = unsafe { (at as *const i32).read_unaligned() };
    (at + 4).wrapping_add_signed(rel as isize)
}

/// Reads `SizeOfImage` and the executable sections `(rva, size)` from the mapped PE32+ headers at `base`.
///
/// # Safety
/// `base` is the base address of a mapped PE32+ image.
unsafe fn pe_code_sections(base: usize) -> Option<(usize, Vec<(usize, usize)>)> {
    const IMAGE_SCN_MEM_EXECUTE: u32 = 0x2000_0000;
    // SAFETY: mapped PE headers at `base`.
    unsafe {
        if (base as *const u16).read_unaligned() != 0x5A4D {
            return None;
        }
        let lfanew = ((base + 0x3C) as *const u32).read_unaligned() as usize;
        if lfanew == 0 || lfanew > 0x1000 {
            return None;
        }
        let nt = base + lfanew;
        if (nt as *const u32).read_unaligned() != 0x0000_4550 {
            return None;
        }
        let num_sections = ((nt + 6) as *const u16).read_unaligned() as usize;
        let opt_size = ((nt + 20) as *const u16).read_unaligned() as usize;
        let opt = nt + 24;
        if opt_size < 0x40 || (opt as *const u16).read_unaligned() != 0x020B {
            return None;
        }
        let image_size = ((opt + 0x38) as *const u32).read_unaligned() as usize;
        let mut sections = Vec::new();
        let table = opt + opt_size;
        for i in 0..num_sections {
            let hdr = table + i * 40;
            let vsize = ((hdr + 8) as *const u32).read_unaligned() as usize;
            let rva = ((hdr + 12) as *const u32).read_unaligned() as usize;
            let raw_size = ((hdr + 16) as *const u32).read_unaligned() as usize;
            let chars = ((hdr + 36) as *const u32).read_unaligned();
            let size = vsize.max(raw_size);
            if chars & IMAGE_SCN_MEM_EXECUTE != 0 && size > 0 {
                sections.push((rva, size));
            }
        }
        Some((image_size, sections))
    }
}

/// Places the timecycle hook for build 1.0.2.1. Call before the title runs.
///
/// # Safety
/// The program of this build (`crate::title::BUILD`) is mapped at `base` and nothing of it runs yet.
pub(super) unsafe fn install(base: usize) {
    if PLACED.load(Ordering::Acquire) {
        return;
    }
    // SAFETY: by contract, `base` is the mapped PE32+ image.
    let Some((image_size, code)) = (unsafe { pe_code_sections(base) }) else {
        tracing::warn!("nofilter: could not read PE executable sections at {base:#x}; nothing placed");
        return;
    };
    let (update, apply, register) = (pattern(UPDATE), pattern(APPLY), pattern(REGISTER));
    let (mut at_update, mut at_apply, mut at_register) = (None, None, None);
    for &(rva, size) in &code {
        if rva.checked_add(size).is_none_or(|end| end > image_size) {
            continue;
        }
        // SAFETY: an executable section of the mapped image, inside it.
        let hay = unsafe { std::slice::from_raw_parts((base + rva) as *const u8, size) };
        let found = |pat: &[Option<u8>]| find_unique(hay, pat).map(|at| base + rva + at);
        at_update = at_update.or_else(|| found(&update));
        at_apply = at_apply.or_else(|| found(&apply));
        at_register = at_register.or_else(|| found(&register));
    }
    let (Some(update), Some(apply), Some(register)) = (at_update, at_apply, at_register) else {
        tracing::warn!(
            update = at_update.is_some(),
            apply = at_apply.is_some(),
            register = at_register.is_some(),
            "nofilter: the timecycle code was not found once each; nothing placed"
        );
        return;
    };
    // SAFETY: the rel32 fields lie inside the matched patterns, in the image.
    let (frame, names, name_count) = unsafe {
        (
            rel32_target(apply + APPLY_FRAME_OWNER_REL32).wrapping_add(FRAME_OFFSET),
            rel32_target(register + REGISTER_NAMES_REL32),
            rel32_target(register + REGISTER_NAME_COUNT_REL32),
        )
    };
    let end = base + image_size;
    let inside = |at: usize, len: usize| at >= base && at.checked_add(len).is_some_and(|e| e <= end);
    if !inside(frame, 4) || frame % 4 != 0 || !inside(names, 8) || !inside(name_count, 2) {
        tracing::warn!(frame, names, name_count, "nofilter: a timecycle address lies outside the title; nothing placed");
        return;
    }
    // SAFETY: the update's start, found in the mapped image.
    let prologue = unsafe { std::slice::from_raw_parts(update as *const u8, UPDATE_PROLOGUE.len()) };
    if prologue != UPDATE_PROLOGUE {
        tracing::info!(
            prologue = ?prologue,
            "nofilter: the timecycle update is hooked already (VISE's timecycle overrides or another mod); left to it, nothing placed"
        );
        HOOK_STATE.store(HOOK_OTHER_CODE, Ordering::Relaxed);
        return;
    }
    let _ = AT.set(At { frame, capacity: (end - frame) / 4, names, name_count });
    // SAFETY: build 1.0.2.1's timecycle update, its first six bytes whole
    // instructions without a branch or RIP-relative operand (compared by
    // `detour` before it writes), before any title thread runs.
    match unsafe { larp_loader::detour(update, &UPDATE_PROLOGUE, &[], hook_update as *const () as usize, &ORIG_UPDATE) } {
        Ok(()) => {
            PLACED.store(true, Ordering::Release);
            HOOK_STATE.store(HOOK_PLACED, Ordering::Relaxed);
            let m = mask();
            let (update_at, frame_at) = (format!("title+{:#x}", update - base), format!("title+{:#x}", frame - base));
            tracing::info!(
                update = %update_at,
                frame = %frame_at,
                mask = m,
                values = held(m).count(),
                "nofilter: timecycle hook placed (the nofilter_* rows apply live)"
            );
        }
        Err(e) => tracing::warn!("nofilter: timecycle update at title+{:#x} not detoured: {e}", update - base),
    }
}

/// The title's timecycle update, then the asked groups' neutral values over
/// what its modifiers left.
extern "system" fn hook_update(a: usize, b: usize, c: usize, d: usize) -> u64 {
    // SAFETY: set by `detour` before the hook can be reached; the title's
    // update, whose arguments are passed through as they came.
    let orig: extern "system" fn(usize, usize, usize, usize) -> u64 =
        unsafe { std::mem::transmute(ORIG_UPDATE.load(Ordering::Acquire)) };
    let result = orig(a, b, c, d);
    let m = mask();
    if m != 0
        && let Some(at) = AT.get()
        && let Some(indices) = indices(at)
    {
        for (hold, &index) in HOLDS.iter().zip(indices) {
            if hold.group & m != 0 && index != u32::MAX {
                // SAFETY: `index` is below `capacity`, so inside the image's
                // frame array, which only this thread writes during the update.
                unsafe { ((at.frame as *mut f32).add(index as usize)).write_volatile(hold.value) };
            }
        }
    }
    result
}

/// The holds' indices, from the title's name table once it is filled.
fn indices(at: &At) -> Option<&'static [u32; HOLDS.len()]> {
    if let Some(found) = INDICES.get() {
        return Some(found);
    }
    if WAITING.fetch_add(1, Ordering::Relaxed) % 64 != 0 {
        return None;
    }
    // SAFETY: both lie in the image (checked at install).
    let (table, count) = unsafe {
        (
            (at.names as *const usize).read_volatile(),
            usize::from((at.name_count as *const u16).read_volatile()),
        )
    };
    if table == 0 || count == 0 || count > MAX_VARS || !readable(table, count * 8) {
        return None;
    }
    // SAFETY: `count` entries of two u32 each, committed and readable (just checked).
    let entries = unsafe { std::slice::from_raw_parts(table as *const [u32; 2], count) };
    let mut found = [u32::MAX; HOLDS.len()];
    for (slot, hold) in found.iter_mut().zip(&HOLDS) {
        let hash = joaat(hold.name);
        if let Some(&[_, index]) = entries.iter().find(|e| e[0] == hash)
            && (index as usize) < at.capacity
        {
            *slot = index;
        }
    }
    let missing: Vec<&str> =
        HOLDS.iter().zip(&found).filter(|&(_, &i)| i == u32::MAX).map(|(h, _)| h.name).collect();
    tracing::info!(
        names = count,
        held = HOLDS.len() - missing.len(),
        of = HOLDS.len(),
        missing = ?missing,
        "nofilter: timecycle values found in the title's name table"
    );
    Some(INDICES.get_or_init(|| found))
}

/// Whether `len` bytes at `addr` are committed and readable (one region).
fn readable(addr: usize, len: usize) -> bool {
    #[repr(C)]
    struct MemoryBasicInformation {
        base_address: usize,
        allocation_base: usize,
        allocation_protect: u32,
        partition_id: u16,
        region_size: usize,
        state: u32,
        protect: u32,
        kind: u32,
    }
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn VirtualQuery(address: *const core::ffi::c_void, buffer: *mut MemoryBasicInformation, length: usize) -> usize;
    }
    const MEM_COMMIT: u32 = 0x1000;
    const PAGE_GUARD: u32 = 0x100;
    const PAGE_NOACCESS: u32 = 0x01;
    const READ: u32 = 0x02 | 0x04 | 0x08 | 0x20 | 0x40 | 0x80;
    let Some(end) = addr.checked_add(len) else { return false };
    if addr < 0x10000 {
        return false;
    }
    let mut info = std::mem::MaybeUninit::<MemoryBasicInformation>::uninit();
    let size = size_of::<MemoryBasicInformation>();
    // SAFETY: VirtualQuery only probes the address; the buffer has the Win64 layout.
    if unsafe { VirtualQuery(addr as *const _, info.as_mut_ptr(), size) } != size {
        return false;
    }
    // SAFETY: the whole structure was written.
    let info = unsafe { info.assume_init() };
    info.state == MEM_COMMIT
        && info.protect & (PAGE_GUARD | PAGE_NOACCESS) == 0
        && info.protect & READ != 0
        && info.base_address.checked_add(info.region_size).is_some_and(|limit| end <= limit)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn joaat_matches_the_titles_hashes() {
        assert_eq!(joaat("pause_menu"), 0x01c4_6ad2);
        assert_eq!(joaat("hud_quick_select"), 0x2c79_0e9c);
        assert_eq!(joaat("shop_menu"), 0x4ce0_2008);
        assert_eq!(joaat("postfx_vignette_intensity"), 0xc51c_8494);
        assert_eq!(joaat("color_temperature_target"), 0x9130_f059);
        assert_eq!(joaat("postfx_noise"), 0xaa4d_2860);
        assert_eq!(joaat("lens_dist_coeff"), 0xafa3_5938);
        assert_eq!(joaat("POSTFX_NOISE"), joaat("postfx_noise"), "lowercased");
        assert_eq!(joaat(""), 0);
    }

    #[test]
    fn the_four_groups_hold_eleven_two_one_and_four_values() {
        let count = |bit| HOLDS.iter().filter(|h| h.group == bit).count();
        assert_eq!(count(NOFILTER_VIGNETTE), 11);
        assert_eq!(count(NOFILTER_COLOR), 2);
        assert_eq!(count(NOFILTER_GRAIN), 1);
        assert_eq!(count(NOFILTER_LENS), 4);
        assert!(HOLDS.iter().all(|h| h.group.count_ones() == 1 && h.group & NOFILTER_ALL == h.group));
        assert_eq!(held(0).count(), 0, "nothing held when every group is off");
        assert_eq!(held(NOFILTER_ALL).count(), 18);
        assert_eq!(held(NOFILTER_COLOR | NOFILTER_GRAIN).count(), 3);
        let mut hashes: Vec<u32> = HOLDS.iter().map(|h| joaat(h.name)).collect();
        hashes.sort_unstable();
        hashes.dedup();
        assert_eq!(hashes.len(), 18, "no two names share a hash");
    }

    #[test]
    fn the_neutral_values_are_nofilters() {
        for h in &HOLDS {
            let want = if h.name.ends_with("_col_mult") { 1.0 } else { 0.0 };
            assert_eq!(h.value, want, "{}", h.name);
        }
        assert_eq!(HOLDS.iter().filter(|h| h.value == 1.0).count(), 3, "top, middle and bottom gradient");
    }

    #[test]
    fn the_patterns_parse_and_their_rel32_fields_are_wildcards() {
        let update = pattern(UPDATE);
        assert!(update[..UPDATE_PROLOGUE.len()].iter().all(Option::is_none), "the prologue is compared, not scanned");
        assert_eq!(update[UPDATE_PROLOGUE.len()], Some(0x56));
        let apply = pattern(APPLY);
        assert_eq!(apply[APPLY_FRAME_OWNER_REL32 - 3..APPLY_FRAME_OWNER_REL32], [Some(0x4C), Some(0x8D), Some(0x0D)]);
        assert!(apply[APPLY_FRAME_OWNER_REL32..APPLY_FRAME_OWNER_REL32 + 4].iter().all(Option::is_none));
        assert_eq!(&apply[apply.len() - 4..], &[Some(0x80), Some(0x24), Some(0x00), Some(0x00)], "+0x2480");
        let register = pattern(REGISTER);
        assert_eq!(register[REGISTER_NAME_COUNT_REL32 - 4..REGISTER_NAME_COUNT_REL32], [Some(0x44), Some(0x0F), Some(0xB7), Some(0x05)]);
        assert_eq!(register[REGISTER_NAMES_REL32 - 3..REGISTER_NAMES_REL32], [Some(0x48), Some(0x8B), Some(0x05)]);
        for at in [REGISTER_NAME_COUNT_REL32, REGISTER_NAMES_REL32] {
            assert!(register[at..at + 4].iter().all(Option::is_none));
        }
    }

    #[test]
    fn a_pattern_is_found_only_when_it_matches_once() {
        let pat = pattern("?? 57 ?? 56");
        assert_eq!(find_unique(&[0x00, 0x57, 0x11, 0x56, 0x99], &pat), Some(0));
        assert_eq!(find_unique(&[0x99, 0x41, 0x57, 0x41, 0x56], &pat), Some(1));
        assert_eq!(find_unique(&[0x41, 0x57, 0x41, 0x56, 0x41, 0x57, 0x41, 0x56], &pat), None, "twice");
        assert_eq!(find_unique(&[0x41, 0x57, 0x41, 0x55], &pat), None);
        assert_eq!(find_unique(&[0x57], &pat), None, "shorter than the pattern");
    }

    #[test]
    fn a_hooked_prologue_is_not_the_titles() {
        let hooked = [0xE9, 0x10, 0x20, 0x30, 0x40, 0x54];
        assert_ne!(hooked, UPDATE_PROLOGUE);
    }

    #[test]
    fn mask_sets_and_clears_individual_bits_live() {
        let before = MASK.swap(0, Ordering::Relaxed);
        assert_eq!(mask(), 0);
        set(NOFILTER_VIGNETTE, true);
        set(NOFILTER_LENS, true);
        assert_eq!(mask(), NOFILTER_VIGNETTE | NOFILTER_LENS);
        set(NOFILTER_VIGNETTE, false);
        set(NOFILTER_COLOR, true);
        set(NOFILTER_GRAIN, true);
        assert_eq!(mask(), NOFILTER_COLOR | NOFILTER_GRAIN | NOFILTER_LENS);
        set(NOFILTER_ALL, false);
        assert_eq!(mask(), 0);
        MASK.store(before, Ordering::Relaxed);
    }
}
