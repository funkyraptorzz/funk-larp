//! Beer RR uses the stamped raw hit trace. Stock hit snapshots stay with rr::gather.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct GpuCamera {
    pub(crate) world_to_view_lh: [[f32; 4]; 4],
    pub(crate) scale: [f32; 2],
}

impl GpuCamera {
    /// Both RR routes pass a world-space eye here, after decoding their own CBV.
    pub(crate) fn from_rh_pose(rotation: [[f32; 4]; 4], position: [f32; 3], scale: [f32; 2]) -> Option<Self> {
        // Convert RH (`-Z` forward, column 2 = back) -> LH (`+Z` forward, column 2 = forward = -back),
        // then populate row 3 (`-pos * R_lh`) so `[pos, 1] * WTV_lh == [0, 0, 0, 1]`.
        let mut world_to_view_lh = rotation;
        for row in world_to_view_lh.iter_mut().take(3) {
            row[2] = -row[2];
        }
        for j in 0..3 {
            // Match the viewport inverse, which takes the dot product in f64.
            world_to_view_lh[3][j] = -(0..3)
                .map(|i| f64::from(position[i]) * f64::from(world_to_view_lh[i][j]))
                .sum::<f64>() as f32;
        }
        world_to_view_lh[3][3] = 1.0;
        if !world_to_view_lh.iter().flatten().all(|v| v.is_finite()) {
            return None;
        }
        Some(Self { world_to_view_lh, scale })
    }
}

const VIEW_DESCRIPTOR_BYTES: u64 = 32;

pub(crate) fn checked_descriptor_handle(
    base: u64,
    dwords: u64,
    heap_start: u64,
    heap_end: u64,
) -> Option<u64> {
    if heap_start == 0 || heap_end <= heap_start {
        return None;
    }
    if base < heap_start || base >= heap_end {
        return None;
    }
    if !(base - heap_start).is_multiple_of(VIEW_DESCRIPTOR_BYTES) {
        return None;
    }
    let offset = dwords.checked_mul(4)?;
    if !offset.is_multiple_of(VIEW_DESCRIPTOR_BYTES) {
        return None;
    }
    let handle = base.checked_add(offset)?;
    let record_end = handle.checked_add(VIEW_DESCRIPTOR_BYTES)?;
    (handle >= heap_start && record_end <= heap_end).then_some(handle)
}
#[cfg(test)]
mod tests {
    use super::*;
    const VIEW: (usize, u64) = (1, 16);
    const REFL_CBV: (usize, u64) = (0, 1032);
    #[test]
    fn checked_descriptor_handle_enforces_bound_heap_and_record_extent() {
        let heap_start = 0x1_0000_0000u64;
        // 256 descriptors * 32 B = 8192 B (covers VIEW +64 B and REFL_CBV +4128 B).
        let heap_end = heap_start + 256 * VIEW_DESCRIPTOR_BYTES;

        // Valid VIEW (+64 B) and REFL_CBV (+4128 B) inside bound heap.
        assert_eq!(checked_descriptor_handle(heap_start, VIEW.1, heap_start, heap_end), Some(heap_start + 64));
        assert_eq!(checked_descriptor_handle(heap_start, REFL_CBV.1, heap_start, heap_end), Some(heap_start + 4128));

        // Exact last descriptor slot (`heap_end - 32`): valid.
        let last_base_view = heap_end - VIEW_DESCRIPTOR_BYTES - VIEW.1 * 4;
        assert_eq!(
            checked_descriptor_handle(last_base_view, VIEW.1, heap_start, heap_end),
            Some(heap_end - VIEW_DESCRIPTOR_BYTES),
        );
        let last_base_cbv = heap_end - VIEW_DESCRIPTOR_BYTES - REFL_CBV.1 * 4;
        assert_eq!(
            checked_descriptor_handle(last_base_cbv, REFL_CBV.1, heap_start, heap_end),
            Some(heap_end - VIEW_DESCRIPTOR_BYTES),
        );

        // Partial record overrun (`record_end > heap_end`) MUST be rejected before read_record::<3>.
        assert_eq!(checked_descriptor_handle(last_base_view + 1, VIEW.1, heap_start, heap_end), None);
        assert_eq!(checked_descriptor_handle(last_base_view + 20, VIEW.1, heap_start, heap_end), None);
        assert_eq!(checked_descriptor_handle(last_base_cbv + 1, REFL_CBV.1, heap_start, heap_end), None);
        assert_eq!(checked_descriptor_handle(heap_end - 32, VIEW.1, heap_start, heap_end), None);

        // Small heap (e.g. 64 descriptors = 2048 B): VIEW (+64) fits, REFL_CBV (+4128) rejected cleanly.
        let small_end = heap_start + 64 * VIEW_DESCRIPTOR_BYTES;
        assert_eq!(checked_descriptor_handle(heap_start, VIEW.1, heap_start, small_end), Some(heap_start + 64));
        assert_eq!(checked_descriptor_handle(heap_start, REFL_CBV.1, heap_start, small_end), None);

        // Out-of-heap bases, null/degenerate heap, and u64 arithmetic overflow all return None.
        assert_eq!(checked_descriptor_handle(heap_start - 32, VIEW.1, heap_start, heap_end), None);
        assert_eq!(checked_descriptor_handle(heap_end, 0, heap_start, heap_end), None);
        assert_eq!(checked_descriptor_handle(heap_start, VIEW.1, 0, heap_end), None);
        assert_eq!(checked_descriptor_handle(heap_start, VIEW.1, heap_start, heap_start), None);
        assert_eq!(checked_descriptor_handle(u64::MAX - 16, VIEW.1, heap_start, heap_end), None);
        assert_eq!(checked_descriptor_handle(heap_start, u64::MAX, heap_start, heap_end), None);
    }

    #[test]
    fn checked_descriptor_handle_rejects_misaligned_and_reaches_both_overflow_branches() {
        let heap_start = 0x1_0000_0000u64;
        let heap_end = heap_start + 256 * VIEW_DESCRIPTOR_BYTES;

        // Interior / misaligned base (`heap_start + 4`, `+16`, `+28`) MUST be rejected (P1-1).
        for skew in [1u64, 4, 8, 16, 28, 31] {
            assert_eq!(checked_descriptor_handle(heap_start + skew, VIEW.1, heap_start, heap_end), None);
            assert_eq!(checked_descriptor_handle(heap_start + skew, REFL_CBV.1, heap_start, heap_end), None);
        }
        // Misaligned dword offset (not a multiple of 8 dwords = 32 bytes) MUST be rejected.
        assert_eq!(checked_descriptor_handle(heap_start, 1, heap_start, heap_end), None);
        assert_eq!(checked_descriptor_handle(heap_start, 7, heap_start, heap_end), None);

        // Explicitly reach both `checked_add` overflow branches with a valid in-heap aligned base (P3-3).
        let hi_start = u64::MAX - 255; // aligned span: 7 * 32 = 224 bytes fits; base near u64::MAX
        let hi_end = u64::MAX;
        let aligned_near_max = hi_start + 7 * VIEW_DESCRIPTOR_BYTES; // u64::MAX - 31 (in [hi_start, hi_end))
        assert!(aligned_near_max >= hi_start && aligned_near_max < hi_end);
        // 1) `base.checked_add(offset)` overflow (`aligned_near_max + 64` overflows u64).
        assert_eq!(checked_descriptor_handle(aligned_near_max, VIEW.1, hi_start, hi_end), None);
        // 2) `handle.checked_add(VIEW_DESCRIPTOR_BYTES)` overflow (`aligned_near_max + 0 + 32` overflows u64).
        assert_eq!(checked_descriptor_handle(aligned_near_max, 0, hi_start, hi_end), None);
    }
}
