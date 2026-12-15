//! The card's memory held under the budget the system gives, by the two
//! means that change no picture. Ported from LarpCity Neo
//! (`larpcity/larpcity-neo`, `patches/rust/common/0002-card-memory-reserve-trim.patch`,
//! GPL-3.0), there opt-in as `LARP_NEO_CARD_RESERVE` / `LARP_NEO_CARD_TRIM`;
//! here on by default.
//!
//! `LARP_CARD_RESERVE` (on by default; `0`/`off` to opt out): the layer
//! tells the system what of the card's memory it needs to run
//! (`IDXGIAdapter3::SetVideoMemoryReservation`). The system counts a
//! reservation when it shares the card among programs, so the budget falls
//! less far while another program takes memory (it fell 350 to 800 MB in
//! every measured run with no reservation). Unset or `1`: the layer's own
//! target ([`super::Figures::target`]); a number above 1: that many MB.
//! Either way never more than the system says this process may reserve
//! (`AvailableForReservation`) nor more than its budget, so the call is never
//! refused for its size and takes nothing the system did not offer. Set again
//! when the budget moved by 256 MB or more; after a refusal never asked again.
//! It changes no decision of the layer's: the figures it goes by are the
//! system's as before.
//!
//! `LARP_CARD_TRIM` (on by default; `0`/`off` to opt out): while the use is
//! over the target, no streamed texture is kept for a later use
//! (`crate::mips` `Store::trim` keeps up to a twenty-fourth of the target
//! otherwise). A kept texture is a cache of what the title's own memory
//! still holds, read again when next asked for, so the picture is the same;
//! what is given up is the work of reading it again. An explicit
//! `LARP_KEPT_MIPS_MB` stays as it is.

use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::Relaxed};

/// What `LARP_CARD_RESERVE` asks for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Reserve {
    Off,
    /// The layer's target.
    Target,
    /// This many bytes.
    Bytes(u64),
}

/// Whether a switch's value turns it off: `0`, `off`, `false` or `no`,
/// trimmed and in any case (a `.cmd`'s `set X=0 ` keeps the space).
fn asked_off(value: &str) -> bool {
    let v = value.trim();
    v == "0" || ["off", "false", "no"].iter().any(|w| v.eq_ignore_ascii_case(w))
}

/// Unset, empty, `1`, `on` or a word not understood: the target (the
/// default). Off words: off. A number of MB above 1: that many MB (at most
/// 1 TB; the system's limit clamps it further).
fn parse_reserve(value: Option<&str>) -> Reserve {
    let Some(v) = value.map(str::trim) else {
        return Reserve::Target;
    };
    if asked_off(v) {
        return Reserve::Off;
    }
    match v.parse::<u64>() {
        Ok(mb) if mb > 1 => Reserve::Bytes(mb.min(1 << 20) << 20),
        _ => Reserve::Target,
    }
}

fn reserve() -> Reserve {
    static ASKED: OnceLock<Reserve> = OnceLock::new();
    *ASKED.get_or_init(|| {
        let value = std::env::var("LARP_CARD_RESERVE").ok();
        let asked = parse_reserve(value.as_deref());
        tracing::info!(
            ?asked,
            "card memory: the layer reserves its share of the card's memory with the system (LARP_CARD_RESERVE, \
             on unless 0; or a number of MB)"
        );
        asked
    })
}

/// The bytes to reserve: what is asked, no more than the system lets this
/// process reserve (`available`, which counts what it reserved already) and
/// no more than its budget.
fn reserve_bytes(asked: Reserve, target: u64, available: u64, budget: u64) -> u64 {
    let room = available.min(budget);
    match asked {
        Reserve::Off => 0,
        Reserve::Target => target.min(room),
        Reserve::Bytes(b) => b.min(room),
    }
}

/// Whether the reservation is set again: never set yet, or the budget moved
/// by 256 MB or more since it was.
fn sets_again(budget_at_last: u64, budget: u64) -> bool {
    budget_at_last == 0 || budget_at_last.abs_diff(budget) >= (256 << 20)
}

/// The system's budget when the reservation was last set; 0: never.
static RESERVED_AT: AtomicU64 = AtomicU64::new(0);
/// The system refused a reservation: not asked again this run.
static REFUSED: AtomicBool = AtomicBool::new(false);

/// The frame's look at the card's memory (`super::refresh_look`): the
/// system's budget and the layer's target, in bytes.
pub(crate) fn looked(host: &crate::host::Host, system_budget: u64, target: u64) {
    let asked = reserve();
    if asked == Reserve::Off || REFUSED.load(Relaxed) || !sets_again(RESERVED_AT.load(Relaxed), system_budget) {
        return;
    }
    RESERVED_AT.store(system_budget.max(1), Relaxed);
    let Some([budget, _, available, reserved]) = host.video_memory_local() else {
        return;
    };
    // What may be reserved in all: what still can be, and what is already.
    let bytes = reserve_bytes(asked, target, available.max(reserved), budget);
    if bytes == reserved {
        return;
    }
    let Some(set) = host.set_video_memory_reservation(bytes) else {
        return;
    };
    let after = host.video_memory_local();
    match set {
        Ok(()) => tracing::info!(
            asked_mb = bytes >> 20,
            could_be_reserved_mb = available >> 20,
            reserved_before_mb = reserved >> 20,
            reserved_now_mb = after.map_or(0, |a| a[3]) >> 20,
            budget_before_mb = budget >> 20,
            budget_now_mb = after.map_or(0, |a| a[0]) >> 20,
            "card memory: reservation set with the system (LARP_CARD_RESERVE)"
        ),
        Err(e) => {
            REFUSED.store(true, Relaxed);
            tracing::warn!(
                error = %e,
                asked_mb = bytes >> 20,
                could_be_reserved_mb = available >> 20,
                "card memory: the system refused the reservation; not asked again (LARP_CARD_RESERVE)"
            );
        }
    }
}

fn trim_on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = std::env::var("LARP_CARD_TRIM")
            .ok()
            .is_some_and(|v| !v.trim().is_empty() && !asked_off(&v));
        tracing::info!(
            on,
            "card memory: no streamed texture is kept for later while the card's use is over the target \
             (LARP_CARD_TRIM, opt-in)"
        );
        on
    })
}

/// Submissions at which the kept textures were given up whole.
static TRIMMED: AtomicU64 = AtomicU64::new(0);

/// The most bytes of streamed textures kept for a later use
/// (`crate::mips` `Store::trim`): `limit` as before, or none while the use
/// is over the target and the switch is on. `explicit`: the launch named
/// the limit (`LARP_KEPT_MIPS_MB`), which then stands.
pub(crate) fn kept_limit(limit: u64, explicit: bool, used: u64, target: u64) -> u64 {
    if explicit || used <= target || limit == 0 || !trim_on() {
        return limit;
    }
    let n = TRIMMED.fetch_add(1, Relaxed) + 1;
    if n == 1 || n.is_power_of_two() {
        tracing::info!(
            used_mb = used >> 20,
            target_mb = target >> 20,
            nth = n,
            "card memory: the use is over the target, no streamed texture is kept for later (LARP_CARD_TRIM; said at \
             each power of two)"
        );
    }
    kept_limit_over(limit, used, target)
}

/// [`kept_limit`] with the switch on and no explicit limit.
fn kept_limit_over(limit: u64, used: u64, target: u64) -> u64 {
    if used > target { 0 } else { limit }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_reservation_is_on_unless_turned_off() {
        assert_eq!(parse_reserve(None), Reserve::Target);
        assert_eq!(parse_reserve(Some("")), Reserve::Target);
        assert_eq!(parse_reserve(Some("0")), Reserve::Off);
        assert_eq!(parse_reserve(Some(" 0 ")), Reserve::Off);
        assert_eq!(parse_reserve(Some("off")), Reserve::Off);
        assert_eq!(parse_reserve(Some("OFF")), Reserve::Off);
        assert_eq!(parse_reserve(Some("no")), Reserve::Off);
        assert_eq!(parse_reserve(Some(" 1 ")), Reserve::Target);
        assert_eq!(parse_reserve(Some("on")), Reserve::Target);
        assert_eq!(parse_reserve(Some("3000")), Reserve::Bytes(3000 << 20));
        assert_eq!(parse_reserve(Some(&u64::MAX.to_string())), Reserve::Bytes(1 << 40));
    }

    #[test]
    fn no_more_is_reserved_than_the_system_lets() {
        let mb = |n: u64| n << 20;
        let budget = mb(7249);
        assert_eq!(reserve_bytes(Reserve::Off, mb(6796), mb(3600), budget), 0);
        assert_eq!(reserve_bytes(Reserve::Target, mb(6796), mb(3600), budget), mb(3600));
        assert_eq!(reserve_bytes(Reserve::Target, mb(2000), mb(3600), budget), mb(2000));
        assert_eq!(reserve_bytes(Reserve::Bytes(mb(9000)), mb(6796), mb(3600), budget), mb(3600));
        assert_eq!(reserve_bytes(Reserve::Bytes(mb(1000)), mb(6796), mb(3600), budget), mb(1000));
        // Never past the budget, whatever the system reports may be reserved.
        assert_eq!(reserve_bytes(Reserve::Bytes(mb(9000)), mb(6796), mb(12000), budget), budget);
        assert_eq!(reserve_bytes(Reserve::Target, mb(6796), mb(12000), budget), mb(6796));
        // Nothing may be reserved: nothing is asked.
        assert_eq!(reserve_bytes(Reserve::Target, mb(6796), 0, budget), 0);
    }

    #[test]
    fn set_once_and_again_when_the_budget_moved() {
        let mb = |n: u64| n << 20;
        assert!(sets_again(0, mb(7249)));
        assert!(!sets_again(mb(7249), mb(7249)));
        assert!(!sets_again(mb(7249), mb(7100)));
        assert!(sets_again(mb(7249), mb(6900)));
        assert!(sets_again(mb(6900), mb(7249)));
    }

    #[test]
    fn nothing_is_kept_only_while_the_use_is_over_the_target() {
        assert_eq!(kept_limit_over(320 << 20, 6000 << 20, 6796 << 20), 320 << 20);
        assert_eq!(kept_limit_over(320 << 20, 6796 << 20, 6796 << 20), 320 << 20);
        assert_eq!(kept_limit_over(320 << 20, 6797 << 20, 6796 << 20), 0);
        // An explicit limit and a use under the target never reach the switch.
        assert_eq!(kept_limit(512 << 20, true, 7000 << 20, 6796 << 20), 512 << 20);
        assert_eq!(kept_limit(320 << 20, false, 6000 << 20, 6796 << 20), 320 << 20);
        assert_eq!(kept_limit(0, false, 7000 << 20, 6796 << 20), 0);
    }
}
