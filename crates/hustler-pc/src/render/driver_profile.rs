//! NVIDIA's driver and this program: whether it keeps enough room for the program's programs, and how busy the card is.
//!
//! The room is a setting of the driver's ([`super::nvidia`]), which only an administrator may change. The launcher sees to it before the game starts, once,
//! by asking Windows for an administrator for that alone (`launcher/src/heap.rs`). For whoever starts the game without the launcher it is looked at here,
//! once at the start, and written if the driver lets us. If it does not, the line in the log says what to do.
use std::sync::OnceLock;

use super::nvidia::{self, Driver, Handle, Refused, SETTING, good};

/// How busy the card was in the last moments, in percent: with everything that draws, not only the game.
pub(super) fn busy() -> Option<f32> {
    #[repr(C)]
    struct States {
        version: u32,
        flags: u32,
        /// For the card's parts, the one that draws first: whether there is a number, and the number.
        parts: [[u32; 2]; 8],
    }
    type Ask = unsafe extern "C" fn(Handle, *mut States) -> i32;
    /// (A card of the driver's is a place in memory.)
    static CARD: OnceLock<Option<(Ask, usize)>> = OnceLock::new();
    let card = || -> Result<(Ask, usize), Refused> {
        let driver = Driver::load()?;
        // SAFETY: the driver's functions as its header has them, with room for as many cards as there can be.
        unsafe {
            let cards: unsafe extern "C" fn(*mut [Handle; 64], *mut u32) -> i32 = driver.get(0xe5ac_921f)?;
            let (mut all, mut n) = ([std::ptr::null_mut(); 64], 0);
            good(cards(&mut all, &mut n), "NvAPI_EnumPhysicalGPUs")?;
            if n == 0 { Err("no card of NVIDIA's".into()) } else { Ok((driver.get::<Ask>(0x60de_d2ed)?, all[0] as usize)) }
        }
    };
    let &(ask, of) = CARD.get_or_init(|| card().ok()).as_ref()?;
    let mut states = States { version: size_of::<States>() as u32 | 1 << 16, flags: 0, parts: [[0; 2]; 8] };
    // SAFETY: as above; the structure says its size.
    let answer = unsafe { ask(of as Handle, &mut states) };
    (answer == 0 && states.parts[0][0] & 1 != 0).then_some(states.parts[0][1] as f32)
}

/// Before the device is made: the setting is there from here on. If it cannot be, the game runs all the same, and the log says what to do. (Test
/// programs leave the driver's settings alone.)
pub(super) fn ask_for_room(card: u64) {
    if cfg!(test) {
        return;
    }
    let enough = nvidia::enough(card);
    let there = std::env::current_exe().map_err(|e| Refused::from(e.to_string())).and_then(|program| nvidia::at_least(&program, enough));
    if let Ok((before, _)) = &there {
        crate::session::room_for_programs(if *before == 0 { nvidia::UNTOLD } else { *before });
    }
    match there {
        Ok((before, now)) if before == now => tracing::info!("PC renderer: the driver keeps {} MiB for this program's programs", now >> 20),
        Ok((before, now)) => {
            tracing::info!("PC renderer: the driver is to keep {} MiB for this program's programs ({} MiB before); from the next start on for certain", now >> 20, before >> 20);
        }
        Err(why) if why.wants_administrator() => tracing::warn!(
            "PC renderer: the driver should keep more room for this program's programs, and only an administrator may say so ({why}): the launcher asks Windows for one (page \
             This PC), or start the game as administrator once, or put {enough:#010x} into setting {SETTING:#010x} of its profile"
        ),
        Err(why) => tracing::warn!("PC renderer: the driver could not be asked to keep more room for this program's programs: {why}"),
    }
}
