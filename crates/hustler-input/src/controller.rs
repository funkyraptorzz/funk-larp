//! What the player chooses for a PlayStation pad on the panel. Each counts at once, and before the environment's word for the same; `None`
//! gives that its place back, and without one things are as the console has them. They may come before [`install`](crate::install): then they
//! are only kept.

use crate::ps5_trigger::Intensity;
use crate::{haptics, pad_speaker, playstation};

/// The PS5's haptic sounds in a DualSense's grips (`LARP_DS_HAPTICS`): off, on, or by themselves with a PlayStation pad (`Some(None)`).
pub fn haptics(on: Option<Option<bool>>) {
    haptics::choose(on);
}

/// How strong those are, in dB (`LARP_HAPTICS_GAIN_DB`; -24 to 24, and 20 as on the PS5).
pub fn haptics_gain(db: Option<f32>) {
    haptics::set_gain(db);
}

/// The phone, the police radio and other sounds on the speaker in the pad (`LARP_DS_SPEAKER`).
pub fn speaker(on: Option<bool>) {
    pad_speaker::choose(on);
}

/// The resistance of a DualSense's triggers, its light bar by the game, and the PS5's vibration (`LARP_DS_TRIGGERS`): off, on, or by
/// themselves with a PlayStation pad (`Some(None)`).
pub fn triggers(on: Option<Option<bool>>) {
    playstation::choose_triggers(on);
}

/// How strong the triggers' resistance is (`LARP_DS_TRIGGER_STRENGTH`): 0 strong, 1 medium, 2 weak, 3 none.
pub fn trigger_strength(strength: Option<u8>) {
    playstation::choose_strength(strength.map(Intensity::from_raw));
}

/// Fingers on the touchpad (`LARP_DS_TOUCHPAD`): 0 off, 1 on, 2 on and with a click of its right half as Menu, 3 on the map only.
pub fn touchpad(mode: Option<u8>) {
    crate::touchpad::choose(mode);
}

/// The light bar (`LARP_DS_LIGHTBAR`): a colour of red, green and blue, or the game's (`Some(None)`).
pub fn light_bar(colour: Option<Option<[u8; 3]>>) {
    playstation::choose_lightbar(colour);
}

/// Hold View (DualSense touchpad click / Xbox View) alone for 0.5 s to toggle first-person view (`LARP_PAD_VIEW_FIRST_PERSON`).
pub fn view_first_person(on: Option<bool>) {
    crate::frame::choose_view_first_person(on);
}
