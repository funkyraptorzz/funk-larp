//! The lit windows of the city at night, and what the programs that draw them are told (`docs/FIDELITY.md`, "Night lights"). An option of the player's,
//! off by default.
//!
//! Three programs draw the windows of near buildings, two those of far ones, and a sixth picks which far ones are drawn. With the option on they are
//! made by Fidelity's translator with crsN's rules (`larp-shader`, `emit/window_rooms.rs`), so that a room is lit near by if it is lit from afar, and
//! other rooms are lit the next night. Which night it is, and how far it has fallen, is in a word of theirs ([`word`]), which the engine's side says
//! once a frame ([`crate::engine::night_lights`]).
use std::process::Command;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicU32, Ordering::Relaxed};

use larp_game::settings::Target;

/// The option as a switch. Another process of ours is told by it.
const SWITCH: &str = "LARP_NIGHT_LIGHTS";

/// The program that picks which of the far windows are drawn. It takes places for them in the numbers of the draws that follow, in one step a wave, so
/// what cleared those numbers has to be over before it begins, and it before anybody draws by them: with the option on the recorder waits at both
/// ends ([`super::super::recorder`]).
pub(in super::super) const CULL: u64 = 0xa1f6_cdf8_8749_60a9;

/// So many of a hundred ordinary rooms are lit, in the bits of the word where the programs look for it. (crsN's number.)
const ROOMS: u32 = 15 << 17;
/// What is said once a frame: the night's number (bits 0 to 16), and how far it has fallen (24 to 31, 0 by day).
const SAID: u32 = 0xff01_ffff;

static NOW: AtomicU32 = AtomicU32::new(ROOMS);

/// Whether the player had it on when the game began. What is compiled before play is compiled for that, so it counts for the whole run. (First asked
/// for when the settings are loaded.)
pub(crate) fn on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    // (Where nobody read the settings the switch says it.)
    let said = || std::env::var(SWITCH).is_ok_and(|v| matches!(v.trim(), "1" | "on"));
    *ON.get_or_init(|| crate::settings::wanted(Target::NightLights).map_or_else(said, |v| v == 1.0))
}

/// Has another process of ours go by the same.
pub(in super::super) fn hand_on(to: &mut Command) {
    to.env(SWITCH, if on() { "1" } else { "0" });
}

/// The engine's clock says so.
pub(crate) fn say(night: u32) {
    let (now, before) = (with_rooms(night), NOW.load(Relaxed));
    if now != before {
        NOW.store(now, Relaxed);
        if (now ^ before) & 0x1_ffff != 0 {
            tracing::debug!(night = now & 0x1_ffff, "the windows: another night, other rooms");
        }
    }
}

fn with_rooms(night: u32) -> u32 {
    night & SAID | ROOMS
}

/// What the programs read. (Before the clock has said anything: the same share of rooms, by day.)
#[inline]
pub(super) fn word() -> u32 {
    NOW.load(Relaxed)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_share_of_rooms_stands_beside_what_the_clock_says() {
        assert_eq!(with_rooms(0), 0x001e_0000);
        assert_eq!(with_rooms(0x80ff_ffff), 0x801f_ffff);
        assert_eq!((with_rooms(0xff01_2345) >> 24, with_rooms(0xff01_2345) >> 17 & 0x7f, with_rooms(0xff01_2345) & 0x1_ffff), (255, 15, 0x1_2345));
        // Nobody asked for it: it is off.
        assert!(!on());
    }
}
