//! Frame-job context pool expansion (3 -> 12 contexts, ~462 KB total) from Vodka/Vilocity.
//! Prevents `int3` crashes at `title+0x8f67e7` under higher CPU/FPS throughput.
//! Override with `LARP_FRAME_BATCH_POOL=<3..=32>` (default: 4x original = 12).
use std::sync::atomic::{AtomicUsize, Ordering};

const CALL: usize = 0x5ad_a160;
const ORIGINAL: [u8; 5] = [0xe8, 0xdb, 0x4d, 0x5f, 0xff];
const POOL_SIZE: usize = 0x50c_ef40;

static LOOKUP: AtomicUsize = AtomicUsize::new(0);

fn pool_count(count: u32, raw: Option<&str>) -> u32 {
    if let Some(size) = raw
        .and_then(|s| s.trim().parse::<u32>().ok())
        .filter(|n| (3..=32).contains(n))
        && count != 0
    {
        return count.max(size);
    }
    count.saturating_mul(4).min(4096).max(count)
}

extern "system" fn batch_count(table: usize, buckets: u32, pool: u32, default: u32) -> u32 {
    // SAFETY: install publishes the original target with this ABI before redirecting the call.
    let lookup: extern "system" fn(usize, u32, u32, u32) -> u32 =
        unsafe { std::mem::transmute(LOOKUP.load(Ordering::Acquire)) };
    let original = lookup(table, buckets, pool, default);
    let raw = std::env::var("LARP_FRAME_BATCH_POOL").ok();
    let contexts = pool_count(original, raw.as_deref());
    tracing::info!(original, contexts, "the engine: frame batch context pool size");
    contexts
}

/// # Safety
/// See [`super::install`].
pub(super) unsafe fn install(base: usize) -> Result<(), String> {
    LOOKUP.store(base + POOL_SIZE, Ordering::Release);
    // SAFETY: byte-verified call site matching `POOL_SIZE`.
    unsafe { larp_loader::call_site(base + CALL, &ORIGINAL, batch_count as *const () as usize) }
        .map_err(|e| format!("the engine: frame batch pool expansion at +{CALL:#x}: {e}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn startup_call_targets_the_pool_size_lookup() {
        assert_eq!(ORIGINAL[0], 0xe8);
        let displacement = i32::from_le_bytes(ORIGINAL[1..].try_into().unwrap());
        assert_eq!((CALL + 5).wrapping_add_signed(displacement as isize), POOL_SIZE);
    }

    #[test]
    fn expands_three_to_twelve_and_respects_override() {
        assert_eq!(pool_count(3, None), 12);
        assert_eq!(pool_count(3, Some("16")), 16);
        assert_eq!(pool_count(0, Some("16")), 0);
    }
}
