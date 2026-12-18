//! Fixed-capacity root argument tracking from larp-more-better v0.6.3 (GPL-3.0).
#![deny(unsafe_code)]

use std::sync::OnceLock;

pub(crate) fn enabled() -> bool {
    static ENABLED: OnceLock<bool> = OnceLock::new();
    *ENABLED.get_or_init(|| {
        let enabled = !std::env::var("LARP_V2_BIND_DEDUP").is_ok_and(|value| {
            let value = value.trim();
            ["0", "false", "off", "no"].iter().any(|off| value.eq_ignore_ascii_case(off))
        });
        tracing::info!(enabled, "command lists: v2 redundant bind dedup (LARP_V2_BIND_DEDUP)");
        enabled
    })
}

const MAX_ROOT_PARAMS: usize = 64;
const MAX_ROOT_DWORDS: usize = 64;

fn range_mask(base: usize, len: usize) -> u64 {
    match len {
        0 => 0,
        64 => u64::MAX,
        _ => ((1 << len) - 1) << base,
    }
}

#[derive(Clone, Copy)]
pub(crate) struct SentPoint {
    param_valid: u64,
    const_alloc: u64,
    slot_kinds: [u8; MAX_ROOT_PARAMS],
    slot_values: [u64; MAX_ROOT_PARAMS],
    const_values: [u32; MAX_ROOT_DWORDS],
    const_valid: u64,
    const_base: [u8; MAX_ROOT_PARAMS],
    const_len: [u8; MAX_ROOT_PARAMS],
    const_cursor: u8,
}

impl SentPoint {
    pub(crate) const EMPTY: Self = Self {
        param_valid: 0,
        const_alloc: 0,
        slot_kinds: [0; MAX_ROOT_PARAMS],
        slot_values: [0; MAX_ROOT_PARAMS],
        const_values: [0; MAX_ROOT_DWORDS],
        const_valid: 0,
        const_base: [0; MAX_ROOT_PARAMS],
        const_len: [0; MAX_ROOT_PARAMS],
        const_cursor: 0,
    };

    pub(crate) fn clear(&mut self) {
        self.param_valid = 0;
        self.const_alloc = 0;
        self.const_valid = 0;
        self.const_cursor = 0;
    }

    pub(crate) fn forget(&mut self, param: u32, const_kind: u8) {
        let p = param as usize;
        if p < MAX_ROOT_PARAMS && self.param_valid & (1 << p) != 0 {
            self.param_valid &= !(1 << p);
            if self.slot_kinds[p] == const_kind && self.const_alloc & (1 << p) != 0 {
                // Keep const_base/const_len allocated so repeated forget + re-set
                // reuses the same slice instead of advancing const_cursor.
                self.const_valid &= !range_mask(self.const_base[p] as usize, self.const_len[p] as usize);
            }
        }
    }

    fn clear_constants(&mut self, p: usize) {
        if self.const_alloc & (1 << p) != 0 {
            self.const_valid &= !range_mask(self.const_base[p] as usize, self.const_len[p] as usize);
        }
    }

    pub(crate) fn check_and_update_slot(&mut self, param: u32, kind: u8, value: u64) -> bool {
        let p = param as usize;
        if p >= MAX_ROOT_PARAMS {
            return true;
        }
        let bit = 1 << p;
        if self.param_valid & bit != 0 {
            if self.slot_kinds[p] == kind && self.slot_values[p] == value {
                return false;
            }
            self.clear_constants(p);
        }
        self.param_valid |= bit;
        self.slot_kinds[p] = kind;
        self.slot_values[p] = value;
        true
    }

    pub(crate) fn check_and_update_constants(
        &mut self,
        param: u32,
        const_kind: u8,
        values: &[u32],
    ) -> Option<(usize, usize)> {
        let p = param as usize;
        let len = values.len();
        if len == 0 {
            return None;
        }
        if p >= MAX_ROOT_PARAMS {
            return Some((0, len));
        }
        let bit = 1u64 << p;
        let valid = self.param_valid & bit != 0;
        let allocated = self.const_alloc & bit != 0;
        if valid && allocated && self.slot_kinds[p] == const_kind && self.const_len[p] as usize == len {
            let base = self.const_base[p] as usize;
            let known = self.const_valid >> base;
            let mut diff = 0u64;
            for (i, (&old, &value)) in self.const_values[base..base + len].iter().zip(values).enumerate() {
                if known & (1 << i) == 0 || old != value {
                    diff |= 1 << i;
                }
            }
            if diff == 0 {
                return None;
            }
            let first = diff.trailing_zeros() as usize;
            let last = 63 - diff.leading_zeros() as usize;
            let count = last - first + 1;
            self.const_values[base + first..=base + last].copy_from_slice(&values[first..=last]);
            self.const_valid |= range_mask(base + first, count);
            return Some((first, count));
        }

        if allocated && self.const_len[p] as usize == len {
            let base = self.const_base[p] as usize;
            self.param_valid |= bit;
            self.slot_kinds[p] = const_kind;
            self.slot_values[p] = 0;
            self.const_values[base..base + len].copy_from_slice(values);
            self.const_valid |= range_mask(base, len);
            return Some((0, len));
        }

        if allocated {
            self.clear_constants(p);
            self.const_alloc &= !bit;
        }
        let base = self.const_cursor as usize;
        if len > MAX_ROOT_DWORDS - base {
            self.param_valid &= !bit;
            return Some((0, len));
        }
        self.const_cursor = (base + len) as u8;
        self.const_base[p] = base as u8;
        self.const_len[p] = len as u8;
        self.const_alloc |= bit;
        self.param_valid |= bit;
        self.slot_kinds[p] = const_kind;
        self.slot_values[p] = 0;
        self.const_values[base..base + len].copy_from_slice(values);
        self.const_valid |= range_mask(base, len);
        Some((0, len))
    }
}

#[cfg(test)]
mod tests {
    use super::SentPoint;

    #[test]
    fn root_arguments_reemit_after_forget_and_invalidation() {
        let mut point = SentPoint::EMPTY;
        let (table, constants) = (4, 5);
        assert!(point.check_and_update_slot(0, table, 128));
        assert!(!point.check_and_update_slot(0, table, 128));

        let mut words = [7; 64];
        assert_eq!(point.check_and_update_constants(1, constants, &words), Some((0, 64)));
        assert_eq!(point.check_and_update_constants(1, constants, &words), None);
        words[63] = 3;
        assert_eq!(point.check_and_update_constants(1, constants, &words), Some((63, 1)));
        for _ in 0..2 {
            point.forget(1, constants);
            assert_eq!(point.check_and_update_constants(1, constants, &words), Some((0, 64)));
        }

        point.clear();
        assert!(point.check_and_update_slot(0, table, 128));
        assert_eq!(point.check_and_update_constants(1, constants, &words), Some((0, 64)));
    }
}
