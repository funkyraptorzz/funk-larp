//! The phone's own sounds for what the player does in the app. The phone gives a mod's app none, so they
//! are asked of the game, with the commands that its scripts play theirs with.
//!
//! Which ones they are is in the game's data (`data.rpf`): each part of the phone has a list of what it
//! plays (`phone/root/feedback_contexts/phone_app_feedback` for the home screen,
//! `phone/app_weather/feedback_contexts/phone_app_weather_feedback` for the Weather app).

use std::collections::VecDeque;

use crate::brain::joaat;
use crate::game::{Natives, id, u32_arg};
use crate::log;

/// What a sound is for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sound {
    /// Up or left to the one before, and down or right to the next one.
    Previous,
    Next,
    /// What was chosen opens.
    Open,
    /// Back, and an app closing by it.
    Back,
    /// A notification comes up.
    Alert,
}

impl Sound {
    const ALL: [Sound; 5] = [Sound::Previous, Sound::Next, Sound::Open, Sound::Back, Sound::Alert];

    const fn name(self) -> &'static str {
        match self {
            Sound::Previous => "nav_up",
            Sound::Next => "nav_down",
            Sound::Open => "accept",
            Sound::Back => "back",
            Sound::Alert => "notification",
        }
    }

    /// The sets that have it, the one to take first. Moving and opening are as on the home screen, and
    /// an app closes with the sound of its own set.
    const fn sets(self) -> [Set; 2] {
        match self {
            Sound::Back => [Set::Weather, Set::Home],
            Sound::Alert => [Set::Phone; 2],
            _ => [Set::Home, Set::Weather],
        }
    }
}

/// The game's sets of sounds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Set {
    Home,
    Weather,
    /// What the phone plays by itself.
    Phone,
}

impl Set {
    const ALL: [Set; 3] = [Set::Home, Set::Weather, Set::Phone];

    const fn name(self) -> &'static str {
        match self {
            Set::Home => "phone_app_soundset",
            Set::Weather => "phone_app_weather_soundset",
            Set::Phone => "phone_soundset_default",
        }
    }
}

/// What a sound is made and played with: all as it is by default. The game reads aligned vectors after
/// the first eight bytes, which are the scripts' own.
#[repr(C, align(16))]
struct Options([u64; 18]);

impl Options {
    fn new() -> Self {
        Options([0; 18])
    }

    fn arg(&mut self) -> u64 {
        &raw mut self.0[1] as u64
    }
}

/// How many sounds are left to ring out: one more ends the oldest.
const MOST: usize = 4;

/// How often in a row a set is made without the game having a sound of it: then it has no such set.
const TRIES: u32 = 3;

#[derive(Default)]
pub struct Sounds {
    /// The sets, by [`Set::ALL`], from the first time the app was opened or an alert was near.
    sets: [Option<u32>; 3],
    /// The sounds made last, the oldest first.
    made: VecDeque<u32>,
    /// Times each set was made since the game last had it.
    tries: [u32; 3],
    /// Where the sounds come from, as last logged.
    logged: String,
    /// Which ones the game didn't make when asked, for the log.
    refused: Vec<Sound>,
}

/// A handle from a command's answer: below zero is none.
fn handle(r: Option<[u64; 4]>) -> Option<u32> {
    r.map(|r| r[0] as u32).filter(|&h| h as i32 >= 0)
}

/// # Safety
/// On a game script thread.
unsafe fn has(n: &mut Natives, set: u32, sound: Sound) -> bool {
    // SAFETY: as the caller vouches; (i32 set, u32 name) -> bool.
    unsafe { n.ask(id::SOUND_SET_HAS_SOUND, &[u32_arg(set), u32_arg(joaat(sound.name()))]) }.is_some_and(|r| r[0] & 0xFF != 0)
}

impl Sounds {
    /// The app opens: the sets are made ready, as the phone's scripts do it. Those from the last time
    /// stay while the game still has them (a loaded save may have cleared them away, and the sounds made
    /// with them: those are no longer ours to end then).
    ///
    /// # Safety
    /// On a game script thread.
    pub unsafe fn ready(&mut self, n: &mut Natives) {
        // SAFETY: as the caller vouches.
        let there = self.sets.map(|kept| kept.is_some_and(|set| Sound::ALL.iter().any(|&s| unsafe { has(n, set, s) })));
        if there == [false; 3] {
            self.made.clear();
        }
        for (((kept, set), tries), there) in self.sets.iter_mut().zip(Set::ALL).zip(&mut self.tries).zip(there) {
            if there || *tries >= TRIES {
                *tries = if there { 0 } else { *tries };
                continue;
            }
            *tries += 1;
            // SAFETY: as the caller vouches; (u32 name, i32 0) -> i32, and (i32 set).
            unsafe {
                *kept = handle(n.ask(id::SOUND_SET_CREATE, &[u32_arg(joaat(set.name())), 0]));
                if let Some(set) = *kept {
                    n.ask(id::SOUND_SET_LOAD, &[u32_arg(set)]);
                }
            }
        }
    }

    /// Logs where the sounds come from, when it isn't as last time. (Asked when one is played: the sets
    /// may still be loading when the app opens.)
    ///
    /// # Safety
    /// On a game script thread.
    unsafe fn log_found(&mut self, n: &mut Natives) {
        // SAFETY: as the caller vouches.
        let found = Sound::ALL.map(|s| match unsafe { self.set_of(n, s) } {
            Some((of, _)) => format!("{s:?} {} of {}", s.name(), of.name()),
            None => format!("{s:?} not there"),
        });
        let found = found.join(", ");
        if found != self.logged {
            log!("the phone's sounds for the app: {found}");
            self.logged = found;
        }
    }

    /// The set to take a sound from.
    ///
    /// # Safety
    /// On a game script thread.
    unsafe fn set_of(&self, n: &mut Natives, sound: Sound) -> Option<(Set, u32)> {
        let handles = sound.sets().map(|set| (set, self.sets[set as usize]));
        // SAFETY: as the caller vouches.
        handles.into_iter().filter_map(|(set, h)| Some((set, h?))).find(|&(_, h)| unsafe { has(n, h, sound) })
    }

    /// Plays one.
    ///
    /// # Safety
    /// On a game script thread.
    pub unsafe fn play(&mut self, n: &mut Natives, sound: Sound) {
        // SAFETY: as the caller vouches: (i32 sound, i32 0) and (i32 sound), of a sound of ours; then
        // (i32 set, u32 name, options) -> i32, (i32 sound) and (i32 sound, options), the options being
        // longer than what the game reads of them.
        unsafe {
            self.log_found(n);
            let Some((_, set)) = self.set_of(n, sound) else { return };
            while self.made.len() >= MOST {
                let oldest = self.made.pop_front().unwrap_or_default();
                n.ask(id::SOUND_STOP, &[u32_arg(oldest), 0]);
                n.ask(id::SOUND_CLEANUP, &[u32_arg(oldest)]);
            }
            let mut options = Options::new();
            let name = joaat(sound.name());
            let Some(made) = handle(n.ask(id::SOUND_CREATE, &[u32_arg(set), u32_arg(name), options.arg()])) else {
                if !self.refused.contains(&sound) {
                    self.refused.push(sound);
                    log!("the game didn't make the phone's sound {}", sound.name());
                }
                return;
            };
            self.made.push_back(made);
            n.ask(id::SOUND_PREPARE, &[u32_arg(made)]);
            n.ask(id::SOUND_PLAY, &[u32_arg(made), options.arg()]);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_sets_and_sounds_are_the_ones_in_the_games_data() {
        // As the game hashes `PHONE_APP_SOUNDSET`, `PHONE_APP_WEATHER_SOUNDSET`, `NAV_UP`, `NAV_DOWN`,
        // `ACCEPT` and `BACK`; and `PHONE_SOUNDSET_DEFAULT` with `NOTIFICATION`, which its scripts play for
        // a message.
        assert_eq!(Set::ALL.map(|s| joaat(s.name())), [0xC396_9573, 0x0C58_C644, 0x028C_8633]);
        assert_eq!(Sound::ALL.map(|s| joaat(s.name())), [0xDCC5_58BB, 0xABA6_8430, 0x5DAF_DC72, 0x3741_8674, 0x175D_347A]);
        assert_eq!(Set::ALL.map(|s| s as usize), [0, 1, 2]);
    }

    #[test]
    fn the_options_are_aligned_as_the_game_reads_them() {
        let mut options = Options::new();
        assert_eq!((options.arg() + 8) % 16, 0);
        assert!(size_of::<Options>() >= 8 + 8 + 0x60);
    }
}
