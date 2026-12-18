//! Host textures for the textures the title places, cut from heaps that
//! stay.
//!
//! A committed texture is an allocation of the graphics kernel's on
//! Microsoft's runtime, and the title places textures by the thousand a
//! second while it streams: a capture of a drive had 171,774 of them in
//! 150 s at 0.31 ms each on the title's render thread, 72% of the time of
//! its long frames. A texture placed in a heap that
//! is there already asks the kernel for nothing.
//!
//! The heaps and their pieces are D3D12 Memory Allocator's (`d3d12ma/`,
//! built by `build.rs`), behind the functions here: heaps of [`BLOCK`]
//! bytes in two pools of the layer's, by what they may hold
//! (`d3d12ma/shim.cpp` has why the pools are the layer's and their heaps of
//! one size), and a piece taken back when the host destroys the texture
//! placed in it (the piece is the texture's private data).
//!
//! Whether a heap may be made for a texture is the budget's word
//! (`crate::cardmem::may_grow`): while the card's use with one more heap is
//! at or under the target, it may; from there a texture takes free space of
//! the heaps there are, which `crate::mips` holds free by dropping kept
//! textures. A texture that finds no room there has a heap made all the
//! same, counted: it is one the title shows. A texture larger than a heap
//! has a heap of its own, counted.
//!
//! A texture that takes 128 KiB or less at the default 64 KiB is placed
//! on 4 KiB instead where the host allows it and it then takes less
//! (`d3d12ma/shim.cpp` `on_4k`): the title streams tens of thousands of
//! textures smaller than 64 KiB, and at the default each takes that. They
//! have heaps of their own, so that their coming and going leaves the
//! larger textures' heaps whole spaces.
//! Counted with the budget's line (`crate::cardmem`).
//!
//! The layer lets a texture go only once the submissions that name
//! it have finished, so a piece is not taken again while the card may use
//! it. A piece holds what the texture before it held: the levels a
//! placement shows are uploaded before they are read
//! (`crate::texevents`).

use std::ffi::c_void;
use std::sync::OnceLock;

use windows::Win32::Graphics::Direct3D12::{D3D12_RESOURCE_DESC, D3D12_RESOURCE_STATES, ID3D12Resource};
use windows::Win32::Graphics::Dxgi::{CreateDXGIFactory2, DXGI_CREATE_FACTORY_FLAGS, IDXGIAdapter, IDXGIFactory4};
use windows::core::{HRESULT, Interface};

unsafe extern "C" {
    fn larp_d3d12ma_create(device: *mut c_void, adapter: *mut c_void, block: u64, heaps: *mut *mut c_void) -> HRESULT;
    fn larp_d3d12ma_texture(
        heaps: *mut c_void,
        device: *mut c_void,
        desc: *const D3D12_RESOURCE_DESC,
        state: i32,
        grow: i32,
        texture: *mut *mut c_void,
        bytes: *mut u64,
        how: *mut u32,
        saved: *mut u64,
    ) -> HRESULT;
    fn larp_d3d12ma_bytes(heaps: *mut c_void, all: *mut u64, taken: *mut u64);
    fn larp_d3d12ma_blocks(heaps: *mut c_void, count: *mut u64, bytes: *mut u64);
    fn larp_d3d12ma_tight_alignment(heaps: *mut c_void) -> i32;
    // LarpCity PR #5691 (VODKA v0.6.0 Wave 3): heap compaction.
    fn larp_d3d12ma_where(heaps: *mut c_void, texture: *mut c_void, heap: *mut u64, taken: *mut u64, size: *mut u64);
    fn larp_d3d12ma_sparse(heaps: *mut c_void, most: u64, sparse: *mut u64, cap: u64, count: *mut u64, free: *mut u64);
    fn larp_d3d12ma_relocate(
        heaps: *mut c_void,
        device: *mut c_void,
        old: *mut c_void,
        state: i32,
        texture: *mut *mut c_void,
        bytes: *mut u64,
    ) -> HRESULT;
}

/// The size of a heap of the pools' on a card of 10 GiB or more without
/// streaming headroom: textures of up to this are cut from such heaps (the
/// allocator's own default size for its heaps).
pub(crate) const BLOCK: u64 = 64 << 20;
/// Larger streaming block (`128 MiB`, Vodka `88d765f`) for `>= 10 GiB` cards
/// with at least `6 GiB` DXGI budget and `4 GiB` headroom below target,
/// amortizing driver heap creation across texture streaming bursts.
pub(crate) const BLOCK_STREAMING: u64 = 128 << 20;
/// Minimum DXGI budget and headroom below target required for [`BLOCK_STREAMING`].
const STREAMING_MIN_BUDGET: u64 = 6 << 30;
const STREAMING_MIN_HEADROOM: u64 = 4 << 30;
/// The least dedicated memory for [`BLOCK_STREAMING`]. The block is chosen
/// once, at the first texture, when a 12-16 GB card still shows plenty of
/// headroom; 45+ minutes into a drive with FG + Frame Warp the same card sits
/// near its budget, and a heap of 128 MiB goes back only when its last texture
/// does, stranding 1.5-2.1 GiB of free space against the budget. 10..20 GiB
/// cards keep [`BLOCK`] (64 MiB); 20+ GiB cards use [`BLOCK_STREAMING`].
const STREAMING_MIN_DEDICATED: u64 = 20 << 30;
/// The size of a heap on a smaller card. A heap goes back only when it is
/// empty, and the title's streamed textures come and go in pieces of a few
/// megabytes: on a 6 GB card in a drive, 20 heaps of 64 MB held 506 MB of
/// textures and 773 MB of free space, with the card past its budget by
/// 820 MB. Half the size leaves half as much stranded in a heap with one
/// texture left, and lets a heap empty twice as soon.
pub(crate) const SMALL_CARD_BLOCK: u64 = 32 << 20;
/// Cards under this have heaps of [`SMALL_CARD_BLOCK`].
const SMALL_CARD: u64 = 10 << 30;
/// The heap size on a card under [`SMALL_CARD_4K`] driving more than
/// [`PIXELS_4K`] (4K): the render targets leave such a card little room, and
/// smaller heaps strand less free space in heaps with a texture or two left
/// (an 8 GB card at 4K: 306 to 214 MB stranded, MiniXS v2.1.1 `429399a`).
/// Textures larger than a heap get heaps of their own, as before.
pub(crate) const SMALL_CARD_4K_BLOCK: u64 = 8 << 20;
/// Cards under this at 4K have heaps of [`SMALL_CARD_4K_BLOCK`].
const SMALL_CARD_4K: u64 = 9 << 30;
/// Output pixels above which the output counts as 4K (2560 x 1440 is 3.7 MP).
const PIXELS_4K: u64 = 4_000_000;

/// The heap size for a card of `dedicated` bytes of its own memory (0:
/// unknown, the default) driving `pixels` output pixels (0: unknown).
/// Cards of 10 GiB or more keep [`BLOCK`] at any resolution when live figures
/// are unavailable.
#[cfg(test)]
pub(crate) fn block_for(dedicated: u64, pixels: u64) -> u64 {
    select_block_size(None, dedicated, pixels, None)
}

/// Selects the pool heap block size from an optional `LARP_TEX_BLOCK_MB`
/// override (`8..=256`), dedicated VRAM, output pixel count, and live card
/// memory figures. Preserves the `< 9 GiB` 4K (`8 MiB`) and `< 10 GiB`
/// (`32 MiB`) tiers while promoting roomy `>= 10 GiB` cards (`budget >= 6 GiB`
/// and `target - used >= 4 GiB`) to [`BLOCK_STREAMING`] (`128 MiB`).
fn select_block_size(
    override_mb: Option<&str>,
    dedicated: u64,
    pixels: u64,
    figures: Option<crate::cardmem::Figures>,
) -> u64 {
    if let Some(raw) = override_mb
        && let Ok(mb) = raw.trim().parse::<u64>()
        && (8..=256).contains(&mb)
    {
        return mb << 20;
    }
    match dedicated {
        d if d != 0 && d < SMALL_CARD_4K && pixels > PIXELS_4K => SMALL_CARD_4K_BLOCK,
        d if d != 0 && d < SMALL_CARD => SMALL_CARD_BLOCK,
        _ => match figures {
            Some(f)
                if (dedicated == 0 || dedicated >= STREAMING_MIN_DEDICATED)
                    && f.budget >= STREAMING_MIN_BUDGET
                    && f.target().saturating_sub(f.used) >= STREAMING_MIN_HEADROOM =>
            {
                BLOCK_STREAMING
            }
            Some(f) if f.budget < STREAMING_MIN_BUDGET => SMALL_CARD_BLOCK,
            _ => BLOCK,
        },
    }
}

/// The output's pixels as chosen at start (`larp_core::NATIVE_OUTPUT`); 0 when
/// none was set.
fn output_pixels() -> u64 {
    larp_core::NATIVE_OUTPUT.get().map_or(0, |&(w, h)| u64::from(w) * u64::from(h))
}

/// The heap size chosen at the allocator's making ([`block_for`]).
static CHOSEN: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(BLOCK);

/// The heap size of the pools now.
pub(crate) fn block() -> u64 {
    CHOSEN.load(std::sync::atomic::Ordering::Relaxed)
}

/// The allocator and its pools (the shim's `Heaps`), kept for the run.
struct Allocator(*mut c_void);
// SAFETY: D3D12 Memory Allocator's allocator is made for use from any
// thread (its own locks).
unsafe impl Send for Allocator {}
// SAFETY: as above.
unsafe impl Sync for Allocator {}

static ALLOCATOR: OnceLock<Option<Allocator>> = OnceLock::new();

fn allocator(host: &crate::host::Host) -> Option<&'static Allocator> {
    if let Some(existing) = ALLOCATOR.get() {
        return existing.as_ref();
    }
    // Query budget before entering `OnceLock::get_or_init` to avoid re-entrancy
    // through `cardmem::refresh_look() -> texheap::bytes()`.
    let override_mb = std::env::var("LARP_TEX_BLOCK_MB").ok();
    let figures = crate::cardmem::figures();
    ALLOCATOR
        .get_or_init(|| {
            // SAFETY: plain queries and object creation; the allocator
            // holds the device and the adapter it is given.
            let made = unsafe {
                (|| -> windows::core::Result<Allocator> {
                    let adapter: IDXGIAdapter = CreateDXGIFactory2::<IDXGIFactory4>(DXGI_CREATE_FACTORY_FLAGS(0))?
                        .EnumAdapterByLuid(host.device.GetAdapterLuid())?;
                    let dedicated = adapter.GetDesc().map_or(0, |d| d.DedicatedVideoMemory as u64);
                    let block = select_block_size(override_mb.as_deref(), dedicated, output_pixels(), figures);
                    CHOSEN.store(block, std::sync::atomic::Ordering::Relaxed);
                    let mut allocator = std::ptr::null_mut();
                    larp_d3d12ma_create(host.device.as_raw(), adapter.as_raw(), block, &mut allocator).ok()?;
                    Ok(Allocator(allocator))
                })()
            };
            match made {
                Ok(allocator) => {
                    // SAFETY: the allocator was just made and lives for the run.
                    let tight_alignment = unsafe { larp_d3d12ma_tight_alignment(allocator.0) != 0 };
                    tracing::info!(
                        tight_alignment,
                        "placed textures: host textures cut from D3D12 Memory Allocator's heaps of {} MB in the \
                         layer's pools, a heap made while the card's budget allows (best fit unless \
                         LARP_TEXHEAP_FIT=0; tight alignment where the driver has it unless LARP_TIGHT_ALIGNMENT=0)",
                        block() >> 20
                    );
                    Some(allocator)
                }
                Err(e) => {
                    tracing::error!(error = %e, "placed textures: no allocator for their host textures: none is made");
                    None
                }
            }
        })
        .as_ref()
}

/// A host texture of `desc` (the host's layout) in `state`, placed in a
/// piece of a heap of the allocator's (module comment: whether one may be
/// made for it). `None`, said once, if the allocator or the host refuses
/// it.
#[track_caller]
pub(crate) fn texture(
    host: &crate::host::Host,
    desc: *const D3D12_RESOURCE_DESC,
    state: D3D12_RESOURCE_STATES,
) -> Option<ID3D12Resource> {
    let allocator = allocator(host)?;
    let mut texture = std::ptr::null_mut();
    let (mut bytes, mut how, mut saved) = (0u64, 0u32, 0u64);
    let grow = crate::cardmem::may_grow(block());
    // SAFETY: the allocator and the device are live; `desc` is a whole
    // description the caller holds; the out pointers are ours.
    let made = unsafe {
        larp_d3d12ma_texture(
            allocator.0,
            host.device.as_raw(),
            desc,
            state.0,
            grow.into(),
            &mut texture,
            &mut bytes,
            &mut how,
            &mut saved,
        )
    };
    if made.is_err() || texture.is_null() {
        static SAID: std::sync::Once = std::sync::Once::new();
        SAID.call_once(|| {
            tracing::error!(
                error = %windows::core::Error::from(made),
                bytes,
                "placed textures: a host texture could not be placed in a heap: none is made (said once)"
            );
        });
        return None;
    }
    match how & 3 {
        1 => crate::cardmem::add(crate::cardmem::PAST_TARGET, 1),
        2 => crate::cardmem::add(crate::cardmem::OWN_HEAP, 1),
        _ => {}
    }
    crate::cardmem::add(crate::cardmem::PLACED, 1);
    if how & 4 != 0 {
        crate::cardmem::add(crate::cardmem::PLACED_SMALL, 1);
        crate::cardmem::add(crate::cardmem::PLACED_SMALL_SAVED, saved);
    }
    crate::made::at("texture placed in a heap", bytes);
    // SAFETY: a reference the call gave us.
    Some(unsafe { ID3D12Resource::from_raw(texture) })
}

/// The bytes of the heaps on the card and, of them, those in pieces taken
/// (the allocator's own counts); `None` before the first texture. A piece
/// given back is free space of its heap, for the next texture: the heap
/// itself goes back to the system only when it is empty, so letting
/// textures go lowers the second figure and, as a rule, not the card's
/// memory in use.
pub(crate) fn bytes() -> Option<[u64; 2]> {
    let allocator = ALLOCATOR.get()?.as_ref()?;
    let (mut heaps, mut taken) = (0u64, 0u64);
    // SAFETY: the allocator is live for the run; the out pointers are ours.
    unsafe { larp_d3d12ma_bytes(allocator.0, &mut heaps, &mut taken) };
    Some([heaps, taken])
}

/// The pools' heaps, their count and bytes, and the bytes of all the
/// allocator's heaps (the rest are heaps of one texture); `None` before
/// the first texture. A pass over the heaps: for a line, not a frame.
pub(crate) fn blocks() -> Option<[u64; 3]> {
    block_usage().map(|[count, pooled, all, _]| [count, pooled, all])
}

/// [`blocks`], with the bytes taken in all the allocator's heaps last (for
/// the compaction, `crate::mips` `compact`).
pub(crate) fn block_usage() -> Option<[u64; 4]> {
    let allocator = ALLOCATOR.get()?.as_ref()?;
    let (mut count, mut pooled, mut all, mut taken) = (0u64, 0u64, 0u64, 0u64);
    // SAFETY: the allocator is live for the run; the out pointers are ours.
    unsafe {
        larp_d3d12ma_blocks(allocator.0, &mut count, &mut pooled);
        larp_d3d12ma_bytes(allocator.0, &mut all, &mut taken);
    }
    Some([count, pooled, all, taken])
}

/// The heap `texture` was placed in, as a number (never 0); `None` for a
/// texture with a heap of its own, or one not placed here.
/// (LarpCity PR #5691: heap compaction.)
pub(crate) fn heap_of(texture: &ID3D12Resource) -> Option<u64> {
    let allocator = ALLOCATOR.get()?.as_ref()?;
    let (mut heap, mut taken, mut size) = (0u64, 0u64, 0u64);
    // SAFETY: the allocator is live for the run, the texture is the caller's
    // live reference; the out pointers are ours.
    unsafe { larp_d3d12ma_where(allocator.0, texture.as_raw(), &mut heap, &mut taken, &mut size) };
    (heap != 0).then_some(heap)
}

/// The heaps of the pools for textures that are no targets that hold at
/// most `most_milli` thousandths of their size, those that hold least first
/// (at most `cap`), and the free bytes of the other heaps of those pools.
/// (LarpCity PR #5691: heap compaction.)
pub(crate) fn sparse(most_milli: u64, cap: usize) -> Option<(Vec<u64>, u64)> {
    let allocator = ALLOCATOR.get()?.as_ref()?;
    let mut heaps = vec![0u64; cap];
    let (mut count, mut free) = (0u64, 0u64);
    // SAFETY: the allocator is live for the run; `heaps` has room for `cap`
    // numbers; the out pointers are ours.
    unsafe { larp_d3d12ma_sparse(allocator.0, most_milli, heaps.as_mut_ptr(), cap as u64, &mut count, &mut free) };
    heaps.truncate((count as usize).min(cap));
    Some((heaps, free))
}

/// A texture like `old` (its description, in the copy-destination state),
/// placed in the free space of a heap that holds at least as much as
/// `old`'s heap: no heap is made for it. `None` where there is no such
/// room, or `old` was not placed in a pool's heap. `old` is left as it is:
/// the caller copies it into the new texture and lets it go, and its heap
/// empties with the last. (LarpCity PR #5691: heap compaction.)
pub(crate) fn relocate(host: &crate::host::Host, old: &ID3D12Resource) -> Option<(ID3D12Resource, u64)> {
    use windows::Win32::Graphics::Direct3D12::D3D12_RESOURCE_STATE_COPY_DEST;
    let allocator = ALLOCATOR.get()?.as_ref()?;
    let mut texture = std::ptr::null_mut();
    let mut bytes = 0u64;
    // SAFETY: the allocator, the device and `old` are live; the out pointers
    // are ours.
    let made = unsafe {
        larp_d3d12ma_relocate(
            allocator.0,
            host.device.as_raw(),
            old.as_raw(),
            D3D12_RESOURCE_STATE_COPY_DEST.0,
            &mut texture,
            &mut bytes,
        )
    };
    if made.is_err() || texture.is_null() {
        return None;
    }
    crate::made::at("texture moved to a fuller heap", bytes);
    // SAFETY: a reference the call gave us.
    Some((unsafe { ID3D12Resource::from_raw(texture) }, bytes))
}

/// Whether the pools' heaps hold enough free space for their textures to be
/// moved together ([`sparse`], `crate::mips` `compact`): `heaps` bytes of
/// heaps, `taken` of them in pieces. Past [`COMPACT_SLACK_BLOCKS`] heaps'
/// worth and a quarter of the heaps, the free space is stranded in heaps
/// that hold a few textures each. With the card past its target
/// (`card_over`), the quarter is not waited for.
/// (LarpCity PR #5691: heap compaction.)
pub(crate) fn compaction_wanted(heaps: u64, taken: u64, block: u64, card_over: bool) -> bool {
    let free = heaps.saturating_sub(taken);
    block != 0 && free >= block.saturating_mul(COMPACT_SLACK_BLOCKS) && (card_over || free.saturating_mul(4) >= heaps)
}

/// [`compaction_wanted`]'s free space, in heaps. (LarpCity PR #5691.)
const COMPACT_SLACK_BLOCKS: u64 = 3;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn small_cards_get_smaller_heaps() {
        const UHD: u64 = 3840 * 2160;
        const QHD: u64 = 2560 * 1440;
        const FHD: u64 = 1920 * 1080;
        for pixels in [0, FHD, QHD] {
            assert_eq!(block_for(6 << 30, pixels), SMALL_CARD_BLOCK);
            assert_eq!(block_for(8 << 30, pixels), SMALL_CARD_BLOCK);
        }
        // Under 9 GiB at 4K: the tightest heaps.
        assert_eq!(block_for(6 << 30, UHD), SMALL_CARD_4K_BLOCK);
        assert_eq!(block_for(8 << 30, UHD), SMALL_CARD_4K_BLOCK);
        // 9..10 GiB keeps 32 MiB at 4K; 10 GiB and more, and unknown cards, are untouched.
        assert_eq!(block_for(9 << 30, UHD), SMALL_CARD_BLOCK);
        for pixels in [0, FHD, UHD] {
            assert_eq!(block_for(10 << 30, pixels), BLOCK);
            assert_eq!(block_for(16 << 30, pixels), BLOCK);
            assert_eq!(block_for(0, pixels), BLOCK);
        }
        for block in [BLOCK_STREAMING, SMALL_CARD_BLOCK, SMALL_CARD_4K_BLOCK] {
            assert_eq!(block & 0xFFFF, 0);
        }
    }

    #[test]
    fn streaming_blocks_require_headroom_and_preserve_small_card_tiers() {
        const UHD: u64 = 3840 * 2160;
        const FHD: u64 = 1920 * 1080;
        let card = |budget, used| Some(crate::cardmem::Figures { budget, used, system: budget });
        let roomy = card(14 << 30, 1 << 30);
        let tight_headroom = card(7 << 30, 4 << 30);
        let capped_small = card(5 << 30, 0);

        // Roomy >= 20 GiB cards (and unknown dedicated) upgrade to 128 MiB streaming blocks;
        // 12-16 GiB cards stay on 64 MiB BLOCK to avoid multi-GiB stranded heap fragmentation.
        assert_eq!(select_block_size(None, 24 << 30, UHD, roomy), BLOCK_STREAMING);
        assert_eq!(select_block_size(None, 20 << 30, FHD, card(10 << 30, 2 << 30)), BLOCK_STREAMING);
        assert_eq!(select_block_size(None, 16 << 30, UHD, roomy), BLOCK);
        assert_eq!(select_block_size(None, 12 << 30, FHD, card(10 << 30, 2 << 30)), BLOCK);
        assert_eq!(select_block_size(None, 0, FHD, roomy), BLOCK_STREAMING);
        // Insufficient headroom stays at 64 MiB; low --card-budget (< 6 GiB) drops to 32 MiB.
        assert_eq!(select_block_size(None, 24 << 30, FHD, tight_headroom), BLOCK);
        assert_eq!(select_block_size(None, 16 << 30, FHD, capped_small), SMALL_CARD_BLOCK);
        // Existing < 9 GiB 4K (8 MiB) and < 10 GiB (32 MiB) tiers are preserved even with headroom.
        assert_eq!(select_block_size(None, 8 << 30, UHD, card(7 << 30, 1 << 30)), SMALL_CARD_4K_BLOCK);
        assert_eq!(select_block_size(None, 8 << 30, FHD, card(7 << 30, 1 << 30)), SMALL_CARD_BLOCK);
        assert_eq!(select_block_size(None, 9 << 30, UHD, card(8 << 30, 1 << 30)), SMALL_CARD_BLOCK);
        // Explicit LARP_TEX_BLOCK_MB override is bounded to 8..=256 MiB.
        assert_eq!(select_block_size(Some(" 8 "), 16 << 30, FHD, roomy), 8 << 20);
        assert_eq!(select_block_size(Some("256"), 8 << 30, FHD, capped_small), 256 << 20);
        assert_eq!(select_block_size(Some("7"), 8 << 30, FHD, roomy), SMALL_CARD_BLOCK);
        assert_eq!(select_block_size(Some("257"), 24 << 30, FHD, roomy), BLOCK_STREAMING);
    }

    /// 10-16 GB cards show streaming headroom at their first texture
    /// but sit near their budget later: they keep 64 MiB heaps.
    #[test]
    fn ten_gb_cards_keep_the_default_block_despite_early_headroom() {
        const FHD: u64 = 1920 * 1080;
        let early = Some(crate::cardmem::Figures { budget: 9 << 30, used: 1 << 30, system: 9 << 30 });
        assert_eq!(select_block_size(None, 10 << 30, FHD, early), BLOCK);
        assert_eq!(select_block_size(None, 16 << 30, FHD, early), BLOCK);
        assert_eq!(select_block_size(None, (20 << 30) - 1, FHD, early), BLOCK);
        assert_eq!(select_block_size(None, 20 << 30, FHD, early), BLOCK_STREAMING);
        // The override still wins.
        assert_eq!(select_block_size(Some("128"), 10 << 30, FHD, early), BLOCK_STREAMING);
    }

    // LarpCity PR #5691: heap compaction.
    #[test]
    fn compaction_waits_for_stranded_space() {
        const B: u64 = 32 << 20;
        // Full heaps, or one heap's worth free: nothing to gain.
        assert!(!compaction_wanted(20 * B, 20 * B, B, false));
        assert!(!compaction_wanted(20 * B, 19 * B, B, false));
        // A drive on a 6 GB card: 37 heaps holding 16 heaps' worth.
        assert!(compaction_wanted(37 * B, 16 * B, B, false));
        // Three heaps free of forty: under a quarter.
        assert!(!compaction_wanted(40 * B, 37 * B, B, false));
        // No heaps, or an allocator not made.
        assert!(!compaction_wanted(0, 0, B, false));
        assert!(!compaction_wanted(10 * B, 0, 0, false));
        // Never overflows.
        assert!(!compaction_wanted(u64::MAX, u64::MAX, u64::MAX, true));
    }

    // LarpCity PR #5691: heap compaction.
    #[test]
    fn past_the_cards_target_the_slack_alone_decides() {
        const B: u64 = 32 << 20;
        // 31 heaps with 182 MB free: under a quarter, taken only when the card is over.
        let (heaps, taken) = (31 * B, 31 * B - (182 << 20));
        assert!(!compaction_wanted(heaps, taken, B, false));
        assert!(compaction_wanted(heaps, taken, B, true));
        // The allocator's own slack is never moved for.
        assert!(!compaction_wanted(40 * B, 38 * B, B, true));
        assert!(!compaction_wanted(10 * B, 0, 0, true));
    }

    /// The shim's heap counts and compaction calls on a real allocator (WARP,
    /// which every Windows has): a placed texture is found in a pool's heap
    /// and counted there, a lone texture's heap is sparse, a relocation never
    /// makes a heap (so with one heap it is refused), and once the texture is
    /// gone nothing is counted.
    #[test]
    fn the_shim_counts_pieces_by_heap_and_relocation_never_makes_a_heap() {
        use windows::Win32::Graphics::Direct3D::D3D_FEATURE_LEVEL_11_0;
        use windows::Win32::Graphics::Direct3D12::*;
        use windows::Win32::Graphics::Dxgi::Common::{DXGI_FORMAT_R8G8B8A8_UNORM, DXGI_SAMPLE_DESC};
        use windows::Win32::Graphics::Dxgi::CreateDXGIFactory1;
        // SAFETY: plain DXGI and D3D12 calls; the shim's on a device and
        // allocator made here, with pointers to live locals.
        unsafe {
            let Ok(adapter) = CreateDXGIFactory1::<IDXGIFactory4>().and_then(|f| f.EnumWarpAdapter::<IDXGIAdapter>()) else {
                eprintln!("no WARP adapter: skipped");
                return;
            };
            let mut device: Option<ID3D12Device> = None;
            if D3D12CreateDevice(&adapter, D3D_FEATURE_LEVEL_11_0, &mut device).is_err() {
                eprintln!("no WARP device: skipped");
                return;
            }
            let device = device.expect("device");
            let mut heaps = std::ptr::null_mut();
            larp_d3d12ma_create(device.as_raw(), adapter.as_raw(), SMALL_CARD_BLOCK, &mut heaps).ok().expect("allocator");
            let desc = D3D12_RESOURCE_DESC {
                Dimension: D3D12_RESOURCE_DIMENSION_TEXTURE2D,
                Width: 512,
                Height: 512,
                DepthOrArraySize: 1,
                MipLevels: 1,
                Format: DXGI_FORMAT_R8G8B8A8_UNORM,
                SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
                ..Default::default()
            };
            let (mut raw, mut bytes, mut how, mut saved) = (std::ptr::null_mut(), 0, 0, 0);
            larp_d3d12ma_texture(heaps, device.as_raw(), &desc, D3D12_RESOURCE_STATE_COMMON.0, 1, &mut raw, &mut bytes, &mut how, &mut saved)
                .ok()
                .expect("placed");
            let texture = ID3D12Resource::from_raw(raw);
            let (mut heap, mut taken, mut size) = (0, 0, 0);
            larp_d3d12ma_where(heaps, texture.as_raw(), &mut heap, &mut taken, &mut size);
            assert_ne!(heap, 0, "in a pool's heap");
            assert_eq!(size, SMALL_CARD_BLOCK);
            assert!(taken > 0 && taken <= size);

            let (mut sparse, mut count, mut free) = ([0u64; 4], 0, 7);
            larp_d3d12ma_sparse(heaps, 500, sparse.as_mut_ptr(), 4, &mut count, &mut free);
            assert_eq!((count, sparse[0], free), (1, heap, 0), "a lone texture's heap is sparse, nothing free elsewhere");

            // Its own heap is the only one: no fuller heap to go to, and none is made.
            let (mut moved, mut moved_bytes) = (std::ptr::null_mut(), 7);
            let hr = larp_d3d12ma_relocate(heaps, device.as_raw(), texture.as_raw(), D3D12_RESOURCE_STATE_COPY_DEST.0, &mut moved, &mut moved_bytes);
            assert!(hr.is_err());
            assert!(moved.is_null());
            assert_eq!(moved_bytes, 0);

            drop(texture);
            larp_d3d12ma_sparse(heaps, 500, sparse.as_mut_ptr(), 4, &mut count, &mut free);
            assert_eq!(count, 0, "nothing counted once the texture is gone");
        }
    }
}
