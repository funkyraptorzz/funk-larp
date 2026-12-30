//! EngineHook 3.2 Tier-1 CPU & frame-time optimizations ported for retail
//! Xbox Series build 1.0.2.1 (`game_scarlett_master.exe`, GPL-3.0-or-later):
//!
//! 1. **Cache write-back skip** (`0x4e4b670`): skips the console `clwb` cache
//!    flush loop on coherent PC memory (`LARP_NO_CLWB_SKIP=1` to disable).
//! 2. **Batch-list fill AVX2 rewrite** (`0x25d88c2`): replaces the 42-uop
//!    `vpmaskmovd` loop with plain `vmovdqu` / `vmovd` stores
//!    (`LARP_NO_BATCH_FILL=1` to disable).
//! 3. **Permanent recorder & render thread priority lift** (`0x43c397f`,
//!    `0x23cef1a`): raises recording workers and the render thread permanently
//!    to `THREAD_PRIORITY_HIGHEST` (2), matching job workers while keeping
//!    audio threads above (`LARP_NO_RECORDER_PRIO=1` to disable).
//! 4. **Wide clear skip** (`0x3355677`, `0xcf0350`, `0x577a4dc`, `0x3296527`):
//!    skips clearing and tile-sorting/shading the screen-effects visibility
//!    target when it already holds zero (`LARP_NO_WIDE_CLEAR=1` to disable).
//! 5. **High-FPS save wait fix** (`0x1420eeb`, `0x25967e7`): caps the frame
//!    counter seen by save/photo memory timeouts to 30 Hz so saves never fail
//!    at high frame rates (`LARP_NO_SAVE_WAIT=1` to disable).

use std::sync::atomic::{AtomicU32, AtomicUsize, Ordering};
use std::sync::{Mutex, PoisonError};
use std::time::Instant;

fn disabled(env: &str) -> bool {
    std::env::var(env).is_ok_and(|v| matches!(v.trim().to_ascii_lowercase().as_str(), "1" | "on" | "true" | "yes"))
}

fn far_jump(target: usize) -> [u8; 14] {
    let mut stub = [0u8; 14];
    stub[..6].copy_from_slice(&[0xFF, 0x25, 0x00, 0x00, 0x00, 0x00]);
    stub[6..].copy_from_slice(&(target as u64).to_le_bytes());
    stub
}

/// Checks `expected` bytes at `base + rva` without modifying them.
///
/// # Safety
/// `base + rva` is readable mapped code of at least `expected.len()` bytes.
unsafe fn verify(base: usize, rva: usize, expected: &[u8], what: &str) -> Result<(), String> {
    // SAFETY: by contract.
    let actual = unsafe { std::slice::from_raw_parts((base + rva) as *const u8, expected.len()) };
    if actual != expected {
        return Err(format!("enginehook-cpu: {what} at +{rva:#x}: unexpected bytes"));
    }
    Ok(())
}

// ============================================================================
// 1. policy/cache-write-back (clwb loop -> ret)
// ============================================================================

const WRITE_BACK_RVA: usize = 0x4e4_b670;
const WRITE_BACK_BYTES: [u8; 29] = [
    0x48, 0x8d, 0x44, 0x0a, 0xff, 0x48, 0x83, 0xe1, 0xc0, 0x0f, 0x1f, 0x80, 0x00, 0x00, 0x00,
    0x00, 0x66, 0x0f, 0xae, 0x31, 0x48, 0x83, 0xc1, 0x40, 0x48, 0x39, 0xc1, 0x76, 0xf3,
];
const WRITE_BACK_RET_OFFSET: usize = 5;
const WRITE_BACK_RET_LEN: usize = 4;

unsafe fn install_write_back(base: usize) -> Result<(), String> {
    if disabled("LARP_NO_CLWB_SKIP") {
        tracing::info!("enginehook-cpu: cache-write-back disabled by LARP_NO_CLWB_SKIP");
        return Ok(());
    }
    // SAFETY: caller guarantees mapped title image at `base`.
    unsafe { verify(base, WRITE_BACK_RVA, &WRITE_BACK_BYTES, "write_back_loop") }?;
    let patch_bytes = [0xC3, 0xCC, 0xCC, 0xCC];
    // SAFETY: verified instruction bytes at `WRITE_BACK_RVA + 5`.
    unsafe {
        larp_loader::patch(
            base + WRITE_BACK_RVA + WRITE_BACK_RET_OFFSET,
            &WRITE_BACK_BYTES[WRITE_BACK_RET_OFFSET..WRITE_BACK_RET_OFFSET + WRITE_BACK_RET_LEN],
            &patch_bytes,
        )
    }
    .map_err(|e| format!("enginehook-cpu: write_back_loop patch failed: {e}"))?;
    tracing::info!("enginehook-cpu: cache-write-back clwb loop disabled at +{:#x}", WRITE_BACK_RVA + WRITE_BACK_RET_OFFSET);
    Ok(())
}

// ============================================================================
// 2. policy/batch-list-fill (vpmaskmovd -> plain AVX2 vmovdqu/vmovd)
// ============================================================================

const BATCH_SETUP_RVA: usize = 0x25d_8888;
const BATCH_SETUP_BYTES: [u8; 58] = [
    0x44, 0x89, 0xe1, 0xc5, 0xfe, 0x6f, 0x7c, 0x24, 0x70, 0xc4, 0xe2, 0x7d, 0x22, 0x25, 0x66,
    0xaf, 0x96, 0x03, 0xc4, 0xe2, 0x7d, 0x22, 0x2d, 0x61, 0xaf, 0x96, 0x03, 0xc4, 0x41, 0x3d,
    0x76, 0xc0, 0x4c, 0x8d, 0x41, 0xff, 0x48, 0x8d, 0x51, 0x07, 0xc4, 0xc1, 0xf9, 0x6e, 0xc0,
    0x48, 0x83, 0xe2, 0xf8, 0xc4, 0xe2, 0x7d, 0x59, 0xc8, 0xc5, 0xf9, 0x6e, 0xc0,
];
const BATCH_LOOP_RVA: usize = 0x25d_88c2;
const BATCH_LOOP_BYTES: [u8; 61] = [
    0x31, 0xc0, 0xc4, 0xe2, 0x7d, 0x58, 0xc0, 0xc5, 0xf5, 0xef, 0xcf, 0xc4, 0xe1, 0xf9, 0x6e,
    0xd0, 0xc4, 0xe2, 0x7d, 0x59, 0xd2, 0xc5, 0xed, 0xeb, 0xdc, 0xc5, 0xed, 0xeb, 0xd5, 0xc5,
    0xed, 0xef, 0xd7, 0xc5, 0xe5, 0xef, 0xdf, 0xc4, 0xe2, 0x6d, 0x37, 0xd1, 0xc4, 0xe2, 0x65,
    0x37, 0xd9, 0xc5, 0xe5, 0x6b, 0xd2, 0xc5, 0xbd, 0xef, 0xd2, 0xc4, 0xe3, 0x7d, 0x39, 0xd3,
    0x01,
];
const BATCH_END_RVA: usize = 0x25d_88ff;
const BATCH_END_BYTES: [u8; 38] = [
    0xc5, 0xe9, 0x6b, 0xd3, 0xc5, 0xf9, 0x70, 0xd2, 0xd8, 0xc4, 0xe2, 0x7d, 0x33, 0xd2, 0xc5,
    0xed, 0x72, 0xf2, 0x1f, 0xc4, 0xc2, 0x6d, 0x8e, 0x04, 0x86, 0x48, 0x83, 0xc0, 0x08, 0x48,
    0x39, 0xc2, 0x75, 0xac, 0xeb, 0x02, 0x31, 0xc9,
];
const BATCH_WRITTEN: usize = 50;
const BATCH_PLAIN: [u8; 45] = [
    0x48, 0x89, 0xCA, // mov rdx, rcx
    0x48, 0x83, 0xE2, 0xF8, // and rdx, -8
    0x74, 0x0F, // je the_rest
    0xC4, 0xC1, 0x7E, 0x7F, 0x04, 0x86, // eight: vmovdqu [r14+rax*4], ymm0
    0x48, 0x83, 0xC0, 0x08, // add rax, 8
    0x48, 0x39, 0xD0, // cmp rax, rdx
    0x75, 0xF1, // jne eight
    0x48, 0x39, 0xC8, // the_rest: cmp rax, rcx
    0x74, 0x3B, // je the_end
    0xC4, 0xC1, 0x79, 0x7E, 0x04, 0x86, // one: vmovd [r14+rax*4], xmm0
    0x48, 0xFF, 0xC0, // inc rax
    0x48, 0x39, 0xC8, // cmp rax, rcx
    0x75, 0xF2, // jne one
    0xEB, 0x2B, // jmp the_end
];

fn plain_batch_loop() -> [u8; BATCH_WRITTEN] {
    let mut new = [0xCCu8; BATCH_WRITTEN];
    new[..BATCH_PLAIN.len()].copy_from_slice(&BATCH_PLAIN);
    new
}

unsafe fn install_batch_list_fill(base: usize) -> Result<(), String> {
    if disabled("LARP_NO_BATCH_FILL") {
        tracing::info!("enginehook-cpu: batch-list-fill disabled by LARP_NO_BATCH_FILL");
        return Ok(());
    }
    // Note: EngineHook writes plain_batch_loop at BATCH_LOOP_RVA + 2? Wait: let's check!
    // At BATCH_LOOP_RVA (0x25d88c2), bytes 0..2 are `31 c0` (`xor eax, eax`), bytes 2..7 are `c4 e2 7d 58 c0` (`vpbroadcastd ymm0, xmm0`).
    // Wait: BATCH_PLAIN assumes `ymm0` has the value broadcast AND `rax = 0`!
    // Let's verify: in EngineHook's `sites/batch-list-fill.toml`, `batch_list_fill_loop` starts at `0x25d88c2` (`31 c0 c4 e2 7d 58 c0 ...`)!
    // Let's check exact offset by keeping `31 c0 c4 e2 7d 58 c0` intact? No! Look at the jump offsets in BATCH_PLAIN:
    // `je the_end` at offset 27..29 (`74 3B`, target = 29 + 0x3B = 88 = LOOP(84) + 4!)
    // `jmp the_end` at offset 43..45 (`EB 2B`, target = 45 + 0x2B = 88 = LOOP(84) + 4!)
    // And `0x25d88c2 + 7` = `0x25d88c9`! Let's check: `0x25d88ff + 38` = `0x25d8925`!
    // `0x25d8925 - 0x25d88c9` = `0x5C` = 92? Wait: `0x25d88ff + 34` (before `eb 02 31 c9`, the 4-byte `jmp +2; xor ecx, ecx`) = `0x25d8921`!
    // `0x25d8921 - 0x25d88c9` = `0x58` = 88!!
    // BINGO!! Good thing we checked the math!!
    // `0x25d88c2 + 7 = 0x25d88c9`: bytes 0..7 (`31 c0` = `xor eax, eax`, `c4 e2 7d 58 c0` = `vpbroadcastd ymm0, xmm0`) MUST stay intact,
    // and `PLAIN` (starting at `0x25d88c9`) has `je +0x3B` and `jmp +0x2B` which both land at `0x25d88c9 + 88 = 0x25d8921` (right after `eb 02 31 c9`? Wait: `0x25d88ff + 34 = 0x25d8921` is `eb 02` which jumps to `0x25d8925`, and `0x25d88c9 + 88 = 0x25d8921` IS `eb 02`, OR `0x25d88ff + 38 = 0x25d8925` = `0x25d88c9 + 92`).
    // Wait: let's check `0x25d88ff - 0x25d88c2 = 0x3D` = 61 bytes.
    // Total bytes from `0x25d88c2` to `0x25d88ff + 38` = `61 + 38 = 99`.
    // Minus the 7 bytes (`31 c0 c4 e2 7d 58 c0`) = `92` bytes (`88 + 4`!).
    // `eb 02 31 c9` is at `0x25d88ff + 34..38`, so `0x25d88ff + 34 = 0x25d8921`, `0x25d8921 + 4 = 0x25d8925`.
    // Wait: `0x25d8925 - 88 = 0x25d88cd`! Let's check what is at `0x25d88c2 + 11` (`0x25d88cd`)!
    // `31 c0` (2) + `c4 e2 7d 58 c0` (5) + `c5 f5 ef cf` (4, `vpxor ymm1, ymm1, ymm7`) = 11 bytes!
    // `0x25d88c2 + 11 = 0x25d88cd`! And `0x25d88cd + 88 = 0x25d8925` (EXACTLY past `eb 02 31 c9`, `LOOP(84) + 4 = 88`)!
    // AND `BATCH_LOOP_BYTES` is 61 bytes, `61 - 11 = 50 = BATCH_WRITTEN`!!
    const START_OFFSET: usize = 11;
    // SAFETY: caller guarantees mapped title image at `base`.
    unsafe {
        verify(base, BATCH_SETUP_RVA, &BATCH_SETUP_BYTES, "batch_list_fill_set_up")?;
        verify(base, BATCH_LOOP_RVA, &BATCH_LOOP_BYTES, "batch_list_fill_loop")?;
        verify(base, BATCH_END_RVA, &BATCH_END_BYTES, "batch_list_fill_loop_end")?;
    }
    let patch_bytes = plain_batch_loop();
    // SAFETY: verified 50 whole-instruction bytes starting at `BATCH_LOOP_RVA + 11`.
    unsafe {
        larp_loader::patch(
            base + BATCH_LOOP_RVA + START_OFFSET,
            &BATCH_LOOP_BYTES[START_OFFSET..START_OFFSET + BATCH_WRITTEN],
            &patch_bytes,
        )
    }
    .map_err(|e| format!("enginehook-cpu: batch_list_fill patch failed: {e}"))?;
    tracing::info!("enginehook-cpu: batch-list-fill vpmaskmovd replaced with plain AVX2 stores at +{:#x}", BATCH_LOOP_RVA + START_OFFSET);
    Ok(())
}

// ============================================================================
// 3. policy/recorder-priority (permanent priority 2 for recorders + render)
// ============================================================================

const RECORDER_CALL_RVA: usize = 0x43c_397f;
const RECORDER_CALL_BYTES: [u8; 5] = [0xe8, 0x4c, 0xd6, 0x70, 0xfd];
const RECORDER_TARGET_RVA: usize = 0x1ad_0fd0;

const RENDER_CALL_RVA: usize = 0x23c_ef1a;
const RENDER_CALL_BYTES: [u8; 5] = [0xe8, 0xd1, 0x1f, 0x70, 0xff];
const RENDER_TARGET_RVA: usize = 0x1ad_0ef0;

const PRIORITY_HIGHEST: i32 = 2;

type ThreadCreateFn = extern "system" fn(usize, usize, u32, i32, u32, u32, u32) -> isize;
static CREATE_FN: [AtomicUsize; 2] = [const { AtomicUsize::new(0) }; 2];

#[link(name = "kernel32")]
unsafe extern "system" {
    fn GetThreadPriority(thread: isize) -> i32;
    fn SetThreadPriority(thread: isize, priority: i32) -> i32;
}

extern "system" fn create_raised<const KIND: usize>(
    function: usize,
    argument: usize,
    stack: u32,
    priority: i32,
    processors: u32,
    name: u32,
    last: u32,
) -> isize {
    // SAFETY: verified title helper stored before call_site retargeting.
    let title: ThreadCreateFn = unsafe { std::mem::transmute(CREATE_FN[KIND].load(Ordering::Acquire)) };
    let thread = title(function, argument, stack, priority, processors, name, last);
    if thread != -1 && thread != 0 {
        // SAFETY: live thread handle returned by the title's thread helper.
        let own = unsafe { GetThreadPriority(thread) };
        if PRIORITY_HIGHEST > own {
            // SAFETY: as above.
            let ok = unsafe { SetThreadPriority(thread, PRIORITY_HIGHEST) } != 0;
            if ok {
                if KIND == 0 {
                    static ONCE: std::sync::Once = std::sync::Once::new();
                    ONCE.call_once(|| {
                        tracing::info!("enginehook-cpu: recording workers permanently raised from priority {own} to {PRIORITY_HIGHEST}");
                    });
                } else {
                    tracing::info!("enginehook-cpu: render thread permanently raised from priority {own} to {PRIORITY_HIGHEST}");
                }
            }
        }
    }
    thread
}

unsafe fn install_recorder_priority(base: usize) -> Result<(), String> {
    if disabled("LARP_NO_RECORDER_PRIO") {
        tracing::info!("enginehook-cpu: recorder-priority disabled by LARP_NO_RECORDER_PRIO");
        return Ok(());
    }
    CREATE_FN[0].store(base + RECORDER_TARGET_RVA, Ordering::Release);
    CREATE_FN[1].store(base + RENDER_TARGET_RVA, Ordering::Release);
    // SAFETY: verified 5-byte call sites in mapped image before title starts.
    unsafe {
        larp_loader::call_site(base + RECORDER_CALL_RVA, &RECORDER_CALL_BYTES, create_raised::<0> as *const () as usize)
            .map_err(|e| format!("enginehook-cpu: recorder create hook failed: {e}"))?;
        larp_loader::call_site(base + RENDER_CALL_RVA, &RENDER_CALL_BYTES, create_raised::<1> as *const () as usize)
            .map_err(|e| format!("enginehook-cpu: render create hook failed: {e}"))?;
    }
    tracing::info!("enginehook-cpu: recorder & render thread permanent priority lift installed");
    Ok(())
}

// ============================================================================
// 4. policy/wide-clear (skip empty screen-effects visibility clear & read)
// ============================================================================

const WC_BEGIN_RVA: usize = 0x335_5677;
const WC_BEGIN_BYTES: [u8; 5] = [0xe8, 0x24, 0x01, 0xcc, 0xfe];
const WC_BEGIN_TARGET: usize = 0x201_57a0;

const WC_CLEAR_RVA: usize = 0x0cf_0350;
const WC_CLEAR_BYTES: [u8; 5] = [0xe8, 0x9b, 0x00, 0x00, 0x00];
const WC_CLEAR_TARGET: usize = 0x0cf_03f0;

const WC_MAKE_RVA: usize = 0x577_a4dc;
const WC_MAKE_BYTES: [u8; 5] = [0xe8, 0xdf, 0xa8, 0x03, 0xfb];
const WC_MAKE_TARGET: usize = 0x07b_4dc0;

const WC_READ_RVA: usize = 0x329_6527;
const WC_READ_BYTES: [u8; 5] = [0xe8, 0x24, 0x88, 0x27, 0xfe];
const WC_READ_TARGET: usize = 0x150_ed50;

const WC_ENTRIES_SITE: (usize, [u8; 6]) = (0x044_5aa0, [0xff, 0x05, 0x26, 0x31, 0xd4, 0x08]);
const WC_ENTRIES_GLOBAL: usize = 0x918_8bcc;
const WC_DRAWN_MAIN_SITE: (usize, [u8; 7]) = (0x4f8_0411, [0x44, 0x8b, 0x35, 0xc4, 0x87, 0x20, 0x04]);
const WC_DRAWN_MAIN_GLOBAL: usize = 0x918_8bdc;
const WC_DRAWN_OTHER_SITE: (usize, [u8; 7]) = (0x4f8_0520, [0x44, 0x8b, 0x35, 0xb9, 0x86, 0x20, 0x04]);
const WC_DRAWN_OTHER_GLOBAL: usize = 0x918_8be0;

const TARGET_TEXTURE: usize = 0x8;

static WC_BEGIN_FN: AtomicUsize = AtomicUsize::new(0);
static WC_CLEAR_FN: AtomicUsize = AtomicUsize::new(0);
static WC_MAKE_FN: AtomicUsize = AtomicUsize::new(0);
static WC_READ_FN: AtomicUsize = AtomicUsize::new(0);
static WC_ENTRIES_ADDR: AtomicUsize = AtomicUsize::new(0);
static WC_DRAWN_ADDR: [AtomicUsize; 2] = [const { AtomicUsize::new(0) }; 2];
static WC_ZERO_TEX: AtomicUsize = AtomicUsize::new(0);
static WC_ZERO_EFFECTS: AtomicU32 = AtomicU32::new(0);

type WcPassFn = extern "system" fn(usize, usize, usize, usize) -> usize;
type WcClearFn = extern "system" fn(usize, u32, *const usize, usize, u8, u8, u8) -> usize;

fn wc_global(slot: &AtomicUsize) -> u32 {
    // SAFETY: verified title global stored before call sites are retargeted.
    unsafe { (slot.load(Ordering::Relaxed) as *const u32).read_volatile() }
}

fn wc_drew() -> bool {
    WC_DRAWN_ADDR.iter().any(|g| wc_global(g) != 0)
}

extern "system" fn wc_pass_begins(a1: usize, a2: usize, a3: usize, a4: usize) -> usize {
    let drew = wc_drew();
    let before = WC_ZERO_EFFECTS.swap(wc_global(&WC_ENTRIES_ADDR), Ordering::Relaxed);
    if drew || before != 0 {
        WC_ZERO_TEX.store(0, Ordering::Relaxed);
    }
    // SAFETY: verified target stored before retarget.
    let run: WcPassFn = unsafe { std::mem::transmute(WC_BEGIN_FN.load(Ordering::Acquire)) };
    run(a1, a2, a3, a4)
}

extern "system" fn wc_bind_and_clear(
    list: usize,
    count: u32,
    targets: *const usize,
    depth: usize,
    colour: u8,
    clear_depth: u8,
    read_only: u8,
) -> usize {
    // SAFETY: title's array of one render target (null when none).
    let texture = match unsafe { targets.read() } {
        0 => 0,
        target => unsafe { ((target + TARGET_TEXTURE) as *const usize).read() },
    };
    let leave_out = WC_ZERO_TEX.swap(texture, Ordering::Relaxed) == texture && texture != 0;
    // SAFETY: verified target stored before retarget.
    let run: WcClearFn = unsafe { std::mem::transmute(WC_CLEAR_FN.load(Ordering::Acquire)) };
    run(list, count, targets, depth, if leave_out { 0 } else { colour }, clear_depth, read_only)
}

extern "system" fn wc_target_made(a1: usize, a2: usize, a3: usize, a4: usize) -> usize {
    WC_ZERO_TEX.store(0, Ordering::Relaxed);
    // SAFETY: verified target stored before retarget.
    let run: WcPassFn = unsafe { std::mem::transmute(WC_MAKE_FN.load(Ordering::Acquire)) };
    run(a1, a2, a3, a4)
}

extern "system" fn wc_target_read(a1: usize, a2: usize, a3: usize, a4: usize) -> usize {
    if !wc_drew() && WC_ZERO_EFFECTS.load(Ordering::Relaxed) == 0 && WC_ZERO_TEX.load(Ordering::Relaxed) != 0 {
        return 0;
    }
    // SAFETY: verified target stored before retarget.
    let run: WcPassFn = unsafe { std::mem::transmute(WC_READ_FN.load(Ordering::Acquire)) };
    run(a1, a2, a3, a4)
}

unsafe fn install_wide_clear(base: usize) -> Result<(), String> {
    if disabled("LARP_NO_WIDE_CLEAR") {
        tracing::info!("enginehook-cpu: wide-clear disabled by LARP_NO_WIDE_CLEAR");
        return Ok(());
    }
    // SAFETY: verify global reference sites before installing any hooks.
    unsafe {
        verify(base, WC_ENTRIES_SITE.0, &WC_ENTRIES_SITE.1, "wide_clear.entries")?;
        verify(base, WC_DRAWN_MAIN_SITE.0, &WC_DRAWN_MAIN_SITE.1, "wide_clear.drawn_main")?;
        verify(base, WC_DRAWN_OTHER_SITE.0, &WC_DRAWN_OTHER_SITE.1, "wide_clear.drawn_other")?;
    }
    WC_BEGIN_FN.store(base + WC_BEGIN_TARGET, Ordering::Release);
    WC_CLEAR_FN.store(base + WC_CLEAR_TARGET, Ordering::Release);
    WC_MAKE_FN.store(base + WC_MAKE_TARGET, Ordering::Release);
    WC_READ_FN.store(base + WC_READ_TARGET, Ordering::Release);
    WC_ENTRIES_ADDR.store(base + WC_ENTRIES_GLOBAL, Ordering::Release);
    WC_DRAWN_ADDR[0].store(base + WC_DRAWN_MAIN_GLOBAL, Ordering::Release);
    WC_DRAWN_ADDR[1].store(base + WC_DRAWN_OTHER_GLOBAL, Ordering::Release);
    // SAFETY: verified 5-byte call sites before title runs.
    unsafe {
        larp_loader::call_site(base + WC_BEGIN_RVA, &WC_BEGIN_BYTES, wc_pass_begins as *const () as usize)
            .map_err(|e| format!("enginehook-cpu: wide_clear.pass_begins failed: {e}"))?;
        larp_loader::call_site(base + WC_CLEAR_RVA, &WC_CLEAR_BYTES, wc_bind_and_clear as *const () as usize)
            .map_err(|e| format!("enginehook-cpu: wide_clear.clear failed: {e}"))?;
        larp_loader::call_site(base + WC_MAKE_RVA, &WC_MAKE_BYTES, wc_target_made as *const () as usize)
            .map_err(|e| format!("enginehook-cpu: wide_clear.target_made failed: {e}"))?;
        larp_loader::call_site(base + WC_READ_RVA, &WC_READ_BYTES, wc_target_read as *const () as usize)
            .map_err(|e| format!("enginehook-cpu: wide_clear.target_read failed: {e}"))?;
    }
    tracing::info!("enginehook-cpu: wide-clear empty-visibility skip installed");
    Ok(())
}

// ============================================================================
// 5. policy/title-fixes: fix_save_wait (30 Hz ceiling on save memory timeout)
// ============================================================================

const SAVE_WAIT_BEGIN_RVA: usize = 0x142_0eeb;
const SAVE_WAIT_BEGIN_BYTES: [u8; 6] = [0x8b, 0x05, 0x53, 0xe0, 0x79, 0x09];
const SAVE_WAIT_OVER_RVA: usize = 0x259_67e7;
const SAVE_WAIT_OVER_BYTES: [u8; 6] = [0x8b, 0x05, 0x57, 0x87, 0x62, 0x08];
const SAVE_WAIT_COUNTER_RVA: usize = 0x0ab_bef44;

static SAVE_COUNTER_ADDR: AtomicUsize = AtomicUsize::new(0);

struct SaveClock {
    last: Option<(u32, Instant)>,
    ticks: f64,
}

impl SaveClock {
    const fn new() -> Self {
        Self { last: None, ticks: 0.0 }
    }

    fn at(&mut self, frame: u32, now: Instant) -> u32 {
        if let Some((before_frame, before_time)) = self.last {
            let frames = f64::from(frame.wrapping_sub(before_frame));
            self.ticks += frames.min(now.saturating_duration_since(before_time).as_secs_f64() * 30.0);
        }
        self.last = Some((frame, now));
        self.ticks as u32
    }
}

static SAVE_CLOCK: Mutex<SaveClock> = Mutex::new(SaveClock::new());

extern "system" fn save_wait_ticks() -> u32 {
    let mut clock = SAVE_CLOCK.lock().unwrap_or_else(PoisonError::into_inner);
    // SAFETY: verified title frame counter global.
    let frame = unsafe { (SAVE_COUNTER_ADDR.load(Ordering::Relaxed) as *const u32).read_volatile() };
    clock.at(frame, Instant::now())
}

unsafe fn install_save_wait(base: usize) -> Result<(), String> {
    if disabled("LARP_NO_SAVE_WAIT") {
        tracing::info!("enginehook-cpu: save-wait fix disabled by LARP_NO_SAVE_WAIT");
        return Ok(());
    }
    SAVE_COUNTER_ADDR.store(base + SAVE_WAIT_COUNTER_RVA, Ordering::Release);
    let stub = far_jump(save_wait_ticks as *const () as usize);
    // SAFETY: verified 6-byte `mov eax, [rip+disp32]` sites before title starts.
    unsafe {
        larp_loader::call_stub(base + SAVE_WAIT_BEGIN_RVA, &SAVE_WAIT_BEGIN_BYTES, &stub)
            .map_err(|e| format!("enginehook-cpu: save_wait_begin stub failed: {e}"))?;
        larp_loader::call_stub(base + SAVE_WAIT_OVER_RVA, &SAVE_WAIT_OVER_BYTES, &stub)
            .map_err(|e| format!("enginehook-cpu: save_wait_over stub failed: {e}"))?;
    }
    tracing::info!("enginehook-cpu: high-FPS save-wait timeout fix installed");
    Ok(())
}

/// Installs all EngineHook Tier-1 CPU & stability patches. Each patch verifies
/// its exact 1.0.2.1 instruction bytes first and logs/skips individually on mismatch.
///
/// # Safety
/// The retail 1.0.2.1 image is mapped at `base` and no title thread runs yet.
pub(super) unsafe fn install(base: usize) {
    // SAFETY: forwarded from contract.
    unsafe {
        super::or_without(install_write_back(base));
        super::or_without(install_batch_list_fill(base));
        super::or_without(install_recorder_priority(base));
        super::or_without(install_wide_clear(base));
        super::or_without(install_save_wait(base));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn batch_list_fill_plain_loop_has_valid_jump_targets() {
        let code = plain_batch_loop();
        assert_eq!(code.len(), BATCH_WRITTEN);
        assert_eq!(code[BATCH_PLAIN.len()..], [0xCC; BATCH_WRITTEN - BATCH_PLAIN.len()]);
        // je the_end at 27..29 -> 29 + 0x3B = 88
        assert_eq!(29 + code[28] as usize, 88);
        // jmp the_end at 43..45 -> 45 + 0x2B = 88
        assert_eq!(45 + code[44] as usize, 88);
    }

    #[test]
    fn save_wait_clock_caps_at_30hz_and_pauses_with_frames() {
        let mut c = SaveClock::new();
        let t0 = Instant::now();
        assert_eq!(c.at(100, t0), 0);
        // 120 frames in 1 second -> capped to 30 ticks
        assert_eq!(c.at(220, t0 + Duration::from_secs(1)), 30);
        // 0 frames in 5 seconds (paused) -> stays at 30 ticks
        assert_eq!(c.at(220, t0 + Duration::from_secs(6)), 30);
        // 10 frames in 1 second (10 FPS) -> advances by 10 ticks
        assert_eq!(c.at(230, t0 + Duration::from_secs(7)), 40);
    }

    #[test]
    fn save_wait_rip_targets_match_counter_rva() {
        let disp_begin = i32::from_le_bytes(SAVE_WAIT_BEGIN_BYTES[2..6].try_into().unwrap()) as isize;
        let disp_over = i32::from_le_bytes(SAVE_WAIT_OVER_BYTES[2..6].try_into().unwrap()) as isize;
        assert_eq!((SAVE_WAIT_BEGIN_RVA + 6).wrapping_add_signed(disp_begin), SAVE_WAIT_COUNTER_RVA);
        assert_eq!((SAVE_WAIT_OVER_RVA + 6).wrapping_add_signed(disp_over), SAVE_WAIT_COUNTER_RVA);
    }
}
