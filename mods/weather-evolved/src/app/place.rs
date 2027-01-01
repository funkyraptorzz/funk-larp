//! The name of the county the player is in, as the game's own Weather app has it: the nearest of the
//! scripts' areas of one kind, whose name is one of the game's texts. No script command gives a text's
//! words, so the game's own lookup is called for them, under its own lock, as PengVIn does for the names
//! of the phone's apps (`phone/title.rs`). For game 1.0.2.1 alone: elsewhere the bytes checked here
//! differ, and the app shows its own name instead.

use std::ffi::c_void;

use crate::brain::Weather;
use crate::game::{self, Natives, id};
use crate::os;
use crate::pengvin::host;

/// The kind of area that is a county.
const COUNTY: u64 = 1;
/// Where an area's name is in what the command gives: the hash of a text.
const AREA_NAME: usize = 4;

/// The game's check for a text. Right after these bytes is how far on its texts' lock is.
const TEXT_EXISTS: usize = 0x1CD_5270;
const TEXT_EXISTS_BYTES: [u8; 10] = [0x56, 0x57, 0x53, 0x48, 0x83, 0xEC, 0x30, 0x48, 0x8D, 0x3D];
/// Finds a text's entry.
const FIND_TEXT: usize = 0x375_80D0;
const FIND_TEXT_BYTES: [u8; 16] = [0x41, 0x57, 0x41, 0x56, 0x41, 0x55, 0x41, 0x54, 0x56, 0x57, 0x55, 0x53, 0x48, 0x83, 0xEC, 0x78];
const LOCK: usize = 0x4B40;
const LOCK_BYTES: [u8; 15] = [0x41, 0x57, 0x41, 0x56, 0x56, 0x57, 0x55, 0x53, 0x48, 0x83, 0xEC, 0x28, 0x8B, 0x69, 0x1C];
const UNLOCK: usize = 0x4D9_DAB0;
const UNLOCK_BYTES: [u8; 16] = [0x48, 0x8B, 0x01, 0xFF, 0x49, 0x10, 0x75, 0x2A, 0x49, 0xB8, 0, 0, 0, 0, 0xFF, 0xFF];
/// Its tables: any of them.
const ANY_TABLE: u64 = 0xFFFF_FFFF_0000_0000;
/// The second function of the class of an entry that is plain text; its words are its first field.
const TEXT_WORDS: usize = 0x375_6770;
const MOST_TEXT: usize = 64;

/// The county, as last asked for.
#[derive(Default)]
pub struct Place {
    /// The text it is named by, and its words.
    last: Option<(u32, Option<String>)>,
    /// One of the game's functions failed: it isn't asked again.
    broken: bool,
}

impl Place {
    /// The county the player is in now, in the game's language.
    ///
    /// # Safety
    /// On a game script thread.
    pub unsafe fn name(&mut self, n: &mut Natives) -> Option<String> {
        // SAFETY: as the caller vouches.
        let text = unsafe { county(n) }?;
        let base = host()?.title_base;
        if self.last.as_ref().is_none_or(|(t, _)| *t != text) {
            let words = if self.broken { None } else { words_of(base, text, &mut self.broken) };
            match &words {
                Some(words) => crate::dlog!("the county: {words} ({text:#010x})"),
                None => crate::log!("the county's name can't be read (text {text:#010x})"),
            }
            self.last = Some((text, words));
        }
        self.last.as_ref().and_then(|(_, words)| words.clone())
    }
}

/// The game's own words for the weathers in its Weather app, in its language, for the log: what the
/// app's own could be told by.
///
/// # Safety
/// On a game script thread.
pub unsafe fn weather_words(n: &mut Natives, all: impl Iterator<Item = Weather>) -> Option<String> {
    let (base, mut broken) = (host()?.title_base, false);
    let mut list: Vec<(String, Vec<String>)> = Vec::new();
    for w in all {
        // SAFETY: as the caller vouches; (u32 weather) -> u32, a lookup.
        let text = unsafe { n.u32(id::GET_WEATHER_WORDS, &[w.hash as u64]) }?;
        let words = if text == 0 || broken { None } else { words_of(base, text, &mut broken) };
        let words = words.unwrap_or_else(|| "?".into());
        match list.iter_mut().find(|(said, _)| *said == words) {
            Some((_, names)) => names.push(w.name()),
            None => list.push((words, vec![w.name()])),
        }
    }
    Some(list.iter().map(|(words, names)| format!("\"{words}\" {}", names.join(", "))).collect::<Vec<_>>().join("; "))
}

/// The hash of the county's text.
///
/// # Safety
/// On a game script thread.
unsafe fn county(n: &mut Natives) -> Option<u32> {
    // SAFETY: as the caller vouches: no arguments, a character of two slots; that and "even if dead",
    // a position of two slots; that, the kind, and room for the area (16 bytes, given far more).
    unsafe {
        let player = n.ask(id::PLAYER_PED_ID, &[])?;
        let at = n.ask(id::GET_ENTITY_COORDS, &[player[0], player[1], 0])?;
        let mut area = [0u64; 32];
        let found = n.ask(id::READ_NEAREST_SCRIPT_AREA, &[at[0], at[1], COUNTY, area.as_mut_ptr() as u64])?;
        let name = (area[AREA_NAME / 8] >> (AREA_NAME % 8 * 8)) as u32;
        (found[0] & 0xFF != 0 && name != 0).then_some(name)
    }
}

fn has(base: usize, at: usize, bytes: &[u8]) -> bool {
    let mut seen = vec![0; bytes.len()];
    // SAFETY: the host checks the address; the room is ours.
    host().is_some_and(|h| unsafe { (h.memory.read)(base + at, seen.as_mut_ptr(), seen.len()) }) && seen == bytes
}

fn words_of(base: usize, text: u32, broken: &mut bool) -> Option<String> {
    let known = has(base, TEXT_EXISTS, &TEXT_EXISTS_BYTES)
        && has(base, FIND_TEXT, &FIND_TEXT_BYTES)
        && has(base, LOCK, &LOCK_BYTES)
        && has(base, UNLOCK, &UNLOCK_BYTES);
    if !known {
        *broken = true;
        return None;
    }
    let next = base + TEXT_EXISTS + TEXT_EXISTS_BYTES.len();
    let lock = (next + 4).wrapping_add_signed(game::read::<i32>(next)? as isize);
    let mut table = ANY_TABLE;
    // SAFETY: functions of the game, checked by their bytes, with the arguments they take, guarded by
    // the host. Other threads of the game change the tables, so its lock is held meanwhile.
    let (entry, words, freed) = unsafe {
        let call = |at: usize, args: &[u64]| os::call((base + at) as *mut c_void, args).ok();
        if call(LOCK, &[lock as u64]).is_none() {
            *broken = true;
            return None;
        }
        let entry = call(FIND_TEXT, &[(&raw mut table) as u64, text as u64, 1]);
        let words = entry.and_then(|e| plain_words(base, e as usize));
        (entry, words, call(UNLOCK, &[lock as u64]))
    };
    *broken = entry.is_none() || freed.is_none();
    words
}

/// The words of a text's entry.
fn plain_words(base: usize, entry: usize) -> Option<String> {
    let class = game::read::<u64>(entry).filter(|&c| entry != 0 && c != 0)? as usize;
    if game::read::<u64>(class + 8)? as usize != base + TEXT_WORDS {
        return None;
    }
    let words = game::read::<u64>(entry + 8).filter(|&w| w != 0)? as usize;
    let bytes: Vec<u8> = (0..MOST_TEXT).map_while(|i| game::read::<u8>(words + i).filter(|&b| b != 0)).collect();
    String::from_utf8(bytes).ok().map(|s| s.trim().to_string()).filter(|s| !s.is_empty() && !s.contains(char::is_control))
}
