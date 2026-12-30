//! PlayStation pads read straight from HID: the PS4's DualShock 4 (both
//! revisions and Sony's wireless adapter) and the PS5's DualSense and
//! DualSense Edge. They are not XInput devices, so without a remapper (Steam
//! Input, DS4Windows) XInput never lists them. Reports can be USB or
//! Bluetooth. A scan thread looks for new pads every [`SCAN`]; each pad has a
//! reader thread that keeps its latest state until the pad goes away, and
//! sends the pad the motor speeds the title last asked for. How the pads read
//! here go together with XInput's is [`crate::joined`]'s.
//!
//! Unset, `LARP_DS_TRIGGERS` defaults to on when a PlayStation controller is
//! detected (forwarding the title's PS5 adaptive-trigger effects, light bar, R2
//! vehicle notch and PS5 rumble curve); set `0` to turn them off. What the
//! player chooses on the panel ([`crate::controller`]) goes before the
//! environment's word, at once.
//!
//! A DualSense's haptics play while its motors are still (the flags in
//! [`report`]), at full power, over Bluetooth as reports of their own
//! ([`crate::bt_haptics`]); its speaker is chosen while it plays
//! ([`AudioPath`]). From Fidelity, which has these from larp-frontier
//! (cuddlyblanket/larp-frontier `main`, RC12) after larpcity/larp#3116
//! (a-elkaim), larpcity/larp#3351 (Fama Roman) and
//! Chris346logo/dualsense-ps5-parity (GPL-3.0-or-later).
//!
//! The DualShock 4 reading and the rumble reports (both pads, with the CRC
//! that Bluetooth output reports carry) are ported from
//! FrancescoGelosoEterea/VIscosity, commit d8db7a0 (`gameinput/hid.rs`, by
//! marquezini), GPL-3.0 like this crate. Its report layouts are the ones
//! Linux's `hid-playstation` and `hid-sony` drivers read and write. This
//! reader opens Sony's pads only.

use std::sync::atomic::{AtomicU8, Ordering};

use crate::pad::{
    A, B, DOWN, LEFT, LEFT_SHOULDER, LEFT_STICK, MENU, PadState, RIGHT, RIGHT_SHOULDER,
    RIGHT_STICK, UP, VIEW, X, Y,
};

const SONY: u16 = 0x054C;
/// The DualShock 4 wireless adapter: a USB device that sends the USB
/// reports of the pad paired with it, and reports while no pad is.
const DONGLE: u16 = 0x0BA0;

/// The pads we read.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Sony {
    DualShock4,
    DualSense,
}

impl Sony {
    /// The pad with this vendor and product id, `None` for anything else.
    pub(super) fn of(vendor: u16, product: u16) -> Option<Sony> {
        match (vendor, product) {
            // Both revisions, and the wireless adapter.
            (SONY, 0x05C4 | 0x09CC | DONGLE) => Some(Sony::DualShock4),
            // DualSense and DualSense Edge.
            (SONY, 0x0CE6 | 0x0DF2) => Some(Sony::DualSense),
            _ => None,
        }
    }

    /// The calibration feature report: asking for it switches a pad on
    /// Bluetooth from its short reports to the full ones.
    fn full_reports_feature(self) -> u8 {
        match self {
            Sony::DualShock4 => 0x02,
            Sony::DualSense => 0x05,
        }
    }

    /// The feature report with the pad's Bluetooth address at 1..7: the
    /// DualSense's on both transports, the DualShock 4's over USB only.
    fn pairing_feature(self) -> u8 {
        match self {
            Sony::DualShock4 => 0x12,
            Sony::DualSense => 0x09,
        }
    }

    fn name(self) -> &'static str {
        match self {
            Sony::DualShock4 => "DualShock 4",
            Sony::DualSense => "DualSense",
        }
    }
}

/// One DualSense adaptive-trigger effect: the eleven bytes Sony's output
/// report carries (mode, then ten parameters).
pub(super) type Trigger = [u8; 11];

/// The latest effect on each trigger. Zero mode means no active effect.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct Triggers {
    pub left: Trigger,
    pub right: Trigger,
}

/// Real adaptive-trigger & lightbar presets as the title's PlayStation version sets them
/// (its control settings), for the 1.0.2.1 build.
pub(super) mod title_presets {
    use super::{Trigger, encode_multi_position};

    /// 10-zone `Strength` curves (`0` = disabled, `1..=8` = resistance level).
    pub const RIFLE_SHOTGUN_SNIPER: [u8; 10] = [1, 1, 1, 1, 1, 1, 1, 2, 2, 1];
    pub const VEH_BRAKE_HEAVY: [u8; 10] = [0, 0, 0, 2, 3, 5, 5, 3, 2, 2];

    /// Lightbar RGB colors from `<Category>lightEffects</Category>`.
    pub const LIGHTBAR_MAGENTA: [u8; 3] = [0xF3, 0x30, 0xD9];
    pub const LIGHTBAR_RED: [u8; 3] = [0xFF, 0x00, 0x00];
    pub const LIGHTBAR_AMBER: [u8; 3] = [0x94, 0x4F, 0x00];
    pub const LIGHTBAR_WHITE: [u8; 3] = [0xFF, 0xFF, 0xFF];

    pub fn resistance(strengths: [u8; 10]) -> Trigger {
        encode_multi_position(0x21, strengths, 0)
    }
}

/// `LARP_DS_TRIGGERS` parsed setting (whitespace-trimmed).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum TriggerSetting {
    Off,
    Auto,
    ForceOn,
    Test,
    Demo,
}

fn parse_trigger_setting(raw: Option<&str>) -> TriggerSetting {
    let Some(val) = raw.map(str::trim) else {
        return TriggerSetting::Auto;
    };
    if val.is_empty() {
        return TriggerSetting::Auto;
    }
    if val == "0"
        || val.eq_ignore_ascii_case("off")
        || val.eq_ignore_ascii_case("false")
        || val.eq_ignore_ascii_case("no")
    {
        return TriggerSetting::Off;
    }
    match val {
        "1" => TriggerSetting::ForceOn,
        "2" => TriggerSetting::Test,
        "3" => TriggerSetting::Demo,
        _ if val.eq_ignore_ascii_case("on")
            || val.eq_ignore_ascii_case("true")
            || val.eq_ignore_ascii_case("yes") =>
        {
            TriggerSetting::ForceOn
        }
        _ => TriggerSetting::Auto,
    }
}

/// The player's choice for the triggers' effects (0 off, 1 on, 2 by itself with a PlayStation pad) and how strong they are
/// (an [`Intensity`](crate::ps5_trigger::Intensity)); [`NOT_CHOSEN`]: none, the environment's word counts.
static CHOSEN_TRIGGERS: AtomicU8 = AtomicU8::new(NOT_CHOSEN);
static CHOSEN_STRENGTH: AtomicU8 = AtomicU8::new(NOT_CHOSEN);
const NOT_CHOSEN: u8 = 0xff;

fn trigger_setting() -> TriggerSetting {
    static FROM_ENVIRONMENT: std::sync::LazyLock<TriggerSetting> = std::sync::LazyLock::new(|| {
        parse_trigger_setting(std::env::var("LARP_DS_TRIGGERS").ok().as_deref())
    });
    match CHOSEN_TRIGGERS.load(Ordering::Acquire) {
        0 => TriggerSetting::Off,
        1 => TriggerSetting::ForceOn,
        NOT_CHOSEN => *FROM_ENVIRONMENT,
        _ => TriggerSetting::Auto,
    }
}

/// The player's choice for the triggers' effects: on, off, or by itself with a PlayStation pad; `None`: none, and the environment's word counts.
pub(super) fn choose_triggers(on: Option<Option<bool>>) {
    CHOSEN_TRIGGERS.store(on.map_or(NOT_CHOSEN, |on| on.map_or(2, u8::from)), Ordering::Release);
    sync_active_hooks();
    if !enabled() {
        clear_effects();
    }
}

/// How strong the triggers' effects are; `None`: as the environment says.
pub(super) fn choose_strength(strength: Option<crate::ps5_trigger::Intensity>) {
    CHOSEN_STRENGTH.store(strength.map_or(NOT_CHOSEN, |strength| strength as u8), Ordering::Release);
}

/// Whether a PlayStation pad is currently connected (initialized from
/// [`present`] at startup and updated dynamically by the HID scan/reader
/// threads when pads connect or disconnect after launch).
static CONNECTED_NOW: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Set when the process is exiting so every open pad sends a trigger release
/// (`0x05`) and motor stop `(0, 0)` before termination.
static RELEASING: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Whether the startup trigger/notch/rumble hooks should be placed (active
/// immediately if a pad is present or forced on, otherwise in standby until a
/// PlayStation pad connects, or until the player turns them on). `false` when
/// `LARP_DUALSENSE=0` and nobody asked for them.
pub(super) fn hooks_enabled() -> bool {
    match trigger_setting() {
        TriggerSetting::ForceOn | TriggerSetting::Test | TriggerSetting::Demo => true,
        TriggerSetting::Off | TriggerSetting::Auto => mode() != Mode::Off,
    }
}

/// `LARP_DS_TRIGGERS=0`: disable adaptive triggers, title light bar, R2 notch and PS5 rumble curve.
/// `LARP_DS_TRIGGERS=1`: forward the title's DualSense effects & trigger rumble (default when a PlayStation controller is
/// connected, including pads connected after launch).
/// `LARP_DS_TRIGGERS=2`: fixed strong feedback test on both triggers.
/// `LARP_DS_TRIGGERS=3`: the title's PlayStation preset demo (left = brake curve, right = rifle break).
pub(super) fn enabled() -> bool {
    use std::sync::atomic::Ordering;
    match trigger_setting() {
        TriggerSetting::Off => false,
        TriggerSetting::ForceOn | TriggerSetting::Test | TriggerSetting::Demo => true,
        TriggerSetting::Auto => mode() != Mode::Off && CONNECTED_NOW.load(Ordering::Acquire),
    }
}

fn sync_active_hooks() {
    let active = enabled();
    larp_loader::vehicle_notch::set_active(active);
    larp_loader::ps5_rumble::set_active(active);
}

pub(super) fn clear_triggers() {
    *HOOKED
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner) = Triggers::default();
}

fn clear_effects() {
    clear_triggers();
    *TITLE_LIGHTBAR
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner) = None;
}

/// Optional DualSense lightbar override via `LARP_DS_LIGHTBAR`
/// (`#RRGGBB`, `RRGGBB`, `red`, `amber`, `magenta`, `white`).
pub(super) fn configured_lightbar() -> Option<[u8; 3]> {
    static LIGHTBAR: std::sync::LazyLock<Option<[u8; 3]>> = std::sync::LazyLock::new(|| {
        let raw = std::env::var("LARP_DS_LIGHTBAR").ok()?;
        parse_lightbar_color(&raw)
    });
    *LIGHTBAR
}

fn parse_lightbar_color(raw: &str) -> Option<[u8; 3]> {
    let s = raw.trim();
    if s.eq_ignore_ascii_case("off") {
        return Some([0, 0, 0]);
    }
    if s.eq_ignore_ascii_case("blue") {
        return Some(LIGHTBAR_DEFAULT);
    }
    if s.eq_ignore_ascii_case("red") {
        return Some(title_presets::LIGHTBAR_RED);
    }
    if s.eq_ignore_ascii_case("amber") || s.eq_ignore_ascii_case("orange") {
        return Some(title_presets::LIGHTBAR_AMBER);
    }
    if s.eq_ignore_ascii_case("magenta") || s.eq_ignore_ascii_case("pink") {
        return Some(title_presets::LIGHTBAR_MAGENTA);
    }
    if s.eq_ignore_ascii_case("white") {
        return Some(title_presets::LIGHTBAR_WHITE);
    }
    let hex = s.strip_prefix('#').unwrap_or(s);
    if hex.len() != 6 {
        return None;
    }
    let r = u8::from_str_radix(&hex[0..2], 16).ok()?;
    let g = u8::from_str_radix(&hex[2..4], 16).ok()?;
    let b = u8::from_str_radix(&hex[4..6], 16).ok()?;
    Some([r, g, b])
}

/// A strong vibration on both triggers: full force on every zone. It stays
/// until the process ends, so a pad that takes it is easy to tell from one
/// that does not.
fn test_effect() -> Triggers {
    Triggers {
        left: zone_effect(0x21, 7, 0),
        right: zone_effect(0x21, 7, 0),
    }
}

/// Sends real the title's own PlayStation presets (left = heavy brake curve, right = rifle break).
fn title_demo_effect() -> Triggers {
    Triggers {
        left: title_presets::resistance(title_presets::VEH_BRAKE_HEAVY),
        right: title_presets::resistance(title_presets::RIFLE_SHOTGUN_SNIPER),
    }
}

/// Cleanly disables an adaptive trigger motor (DualSense mode `0x05`).
pub(super) const fn effect_off() -> Trigger {
    [0x05, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0]
}

/// Encodes a 10-zone `Strength` array (`0` = zone inactive, `1..=8` = force)
/// into DualSense's 11-byte multi-position payload (`0x21` Feedback,
/// `0x25` Weapon, or `0x26` Vibration with `frequency_hz` at byte 9).
pub(super) fn encode_multi_position(mode: u8, strengths: [u8; 10], frequency_hz: u8) -> Trigger {
    let mut effect = [0u8; 11];
    let mut mask = 0u16;
    let mut packed = 0u32;
    for (zone, &strength) in strengths.iter().enumerate() {
        if strength == 0 {
            continue;
        }
        mask |= 1u16 << zone;
        let force = u32::from(strength.min(8) - 1);
        packed |= force << (3 * zone);
    }
    if mask == 0 {
        return effect_off();
    }
    effect[0] = mode;
    effect[1] = (mask & 0xFF) as u8;
    effect[2] = ((mask >> 8) & 0x03) as u8;
    effect[3..7].copy_from_slice(&packed.to_le_bytes());
    effect[9] = frequency_hz;
    effect
}

/// Sony's uniform zone-bitmask form across all 10 zones (`force` in `0..=7`).
fn zone_effect(mode: u8, force: u8, frequency: u8) -> Trigger {
    let mut effect = [0u8; 11];
    effect[0] = mode;
    effect[1] = 0xFF; // zones 0..7
    effect[2] = 0x03; // zones 8..9
    let force = u32::from(force.min(7));
    let mut bits = 0u32;
    for zone in 0..10 {
        bits |= force << (3 * zone);
    }
    effect[3..7].copy_from_slice(&bits.to_le_bytes());
    effect[9] = frequency;
    effect
}

static HOOKED: std::sync::Mutex<Triggers> = std::sync::Mutex::new(Triggers {
    left: [0; 11],
    right: [0; 11],
});

fn lock_triggers(slot: &'static std::sync::Mutex<Triggers>) -> Triggers {
    *slot
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// How strong the trigger effects are: the player's choice, else `LARP_DS_TRIGGER_STRENGTH`, else `Strong`.
pub(super) fn trigger_intensity() -> crate::ps5_trigger::Intensity {
    static FROM_ENVIRONMENT: std::sync::LazyLock<crate::ps5_trigger::Intensity> =
        std::sync::LazyLock::new(|| {
            let word = larp_core::switch::word(
                "LARP_DS_TRIGGER_STRENGTH",
                &["strong", "medium", "weak", "off"],
            );
            crate::ps5_trigger::Intensity::parse(word)
        });
    match CHOSEN_STRENGTH.load(Ordering::Acquire) {
        NOT_CHOSEN => *FROM_ENVIRONMENT,
        chosen => crate::ps5_trigger::Intensity::from_raw(chosen),
    }
}

/// The effects to send: the title's own (from the hook), scaled by
/// [`trigger_intensity`]. None while another program's window is in front.
pub(super) fn triggers() -> Triggers {
    if RELEASING.load(std::sync::atomic::Ordering::Acquire)
        || !crate::frame::focused()
        || !crate::Feedback::current().enabled()
        || !enabled()
    {
        return Triggers::default();
    }
    // Debug sanity modes (`LARP_DS_TRIGGERS=2` test, `3` demo) bypass intensity
    // scaling so hardware checks stay deterministic even when strength is Off.
    match trigger_setting() {
        TriggerSetting::Test => return test_effect(),
        TriggerSetting::Demo => return title_demo_effect(),
        _ => {}
    }
    let intensity = trigger_intensity();
    if intensity == crate::ps5_trigger::Intensity::Off {
        return Triggers::default();
    }
    let raw = lock_triggers(&HOOKED);
    Triggers {
        left: crate::ps5_trigger::scale_encoded(raw.left, intensity),
        right: crate::ps5_trigger::scale_encoded(raw.right, intensity),
    }
}

/// Resolves the hardware report triggers from the previous sent state and the
/// newly desired state: if a previously active trigger (`mode != 0 && mode != 0x05`)
/// drops to zero, emit `effect_off()` (`0x05`) so the hardware releases it.
pub(super) fn resolve_trigger_transition(sent: Triggers, wanted: Triggers) -> Triggers {
    let transition = |prev: Trigger, next: Trigger| -> Trigger {
        if next[0] != 0 {
            next
        } else if prev[0] != 0 && prev[0] != 0x05 {
            effect_off()
        } else {
            [0u8; 11]
        }
    };
    Triggers {
        left: transition(sent.left, wanted.left),
        right: transition(sent.right, wanted.right),
    }
}

/// Where the title's `pad` class apply lives in the 1.0.2.1 image, and the
/// vtable slot that holds it (also the base vtable's slot 22).
const APPLY_RVA: usize = 0xc16250;
const APPLY_SLOT_RVA: usize = 0x65f1cf0;
/// Upper bound on the mapped image, for validating pointers the title passes.
const IMAGE_MAX: usize = 0xb06c200;

/// The light bar colour the title's own effects asked for last (target 4 of
/// its effect objects: type 1 sets the colour from the bytes at +0x10, type 2
/// puts the default back), as the PS5 build shows it (police lights and the
/// like). From lobomfz/VIctory-xmem#273 (`pad_effects.rs`). `None`: the pad's
/// own colour, or `LARP_DS_LIGHTBAR`'s.
static TITLE_LIGHTBAR: std::sync::Mutex<Option<[u8; 3]>> = std::sync::Mutex::new(None);

/// The player's choice for the light bar: a colour, or the title's (`Some(None)`); `None`: no choice, and `LARP_DS_LIGHTBAR` counts.
static CHOSEN_LIGHTBAR: std::sync::Mutex<Option<Option<[u8; 3]>>> = std::sync::Mutex::new(None);

/// See [`CHOSEN_LIGHTBAR`]. When a colour of the player's gives way to the title's and the title has had none so far, it is the PS5's usual one.
pub(super) fn choose_lightbar(colour: Option<Option<[u8; 3]>>) {
    let before = std::mem::replace(&mut *CHOSEN_LIGHTBAR.lock().unwrap_or_else(std::sync::PoisonError::into_inner), colour);
    if matches!(before, Some(Some(_))) && colour == Some(None) {
        TITLE_LIGHTBAR.lock().unwrap_or_else(std::sync::PoisonError::into_inner).get_or_insert(LIGHTBAR_DEFAULT);
    }
}

/// The light bar to show: the player's choice, else `LARP_DS_LIGHTBAR`'s, else
/// the title's live PS5 light bar colour.
pub(super) fn lightbar() -> Option<[u8; 3]> {
    let chosen = *CHOSEN_LIGHTBAR.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    chosen.unwrap_or_else(configured_lightbar).or_else(|| {
        *TITLE_LIGHTBAR
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    })
}

/// The light bar a connected DualSense shows: [`lightbar`], and off while
/// nothing (the game, `LARP_DS_LIGHTBAR`, the player) has set one, as on the
/// PS5; Windows' blue otherwise. The pad's own blue comes back when the game
/// exits ([`release_report`]).
pub(super) fn shown_lightbar() -> Option<[u8; 3]> {
    lightbar().or(Some([0, 0, 0]))
}

/// The player LEDs under the touchpad with the light bar: only the middle
/// one (player 1), as on the PS5.
const PLAYER_ONE_LED: u8 = 0x04;

/// The colour the PS5 build puts back with a type 2 effect on the light bar.
const LIGHTBAR_DEFAULT: [u8; 3] = [0, 0, 0x40];

/// Points the title's pad apply at [`apply_hook`], which forwards the effects
/// it builds and then runs the original, and installs the PS5 R2 vehicle notch
/// and rumble curve (ported from larpcity/larp #1525/#1380/#1672). Placed unless `LARP_DUALSENSE=0`
/// ([`hooks_enabled`]), and only when the slot still holds the expected function.
/// Hooks activate automatically when a PlayStation pad is present at startup or
/// connects later, leaving Xbox controllers untouched while none is connected.
///
/// # Safety
/// `base` is where the title's image of `size` bytes is mapped, and none of its code runs yet.
pub(super) unsafe fn install_hook(base: usize, size: usize) {
    CONNECTED_NOW.store(present(), Ordering::Release);
    if !hooks_enabled() {
        tracing::debug!("adaptive triggers: disabled (LARP_DUALSENSE=0)");
        return;
    }
    let active = enabled();
    let original = base + APPLY_RVA;
    let ours = apply_hook as *const () as usize;
    ORIGINAL.store(original, Ordering::Release);
    // SAFETY: the slot is in the mapped image's read-only data; the original is known before it is replaced.
    let placed = unsafe { larp_loader::patch(base + APPLY_SLOT_RVA, &original.to_le_bytes(), &ours.to_le_bytes()) };
    if let Err(error) = placed {
        tracing::warn!(%error, "adaptive triggers: none, the pad apply slot is not as expected");
        return;
    }
    if active {
        tracing::info!("adaptive triggers: forwarding the title's DualSense effects");
    } else {
        tracing::info!(
            "adaptive triggers: hooks ready in standby (will activate automatically when a PlayStation pad connects; LARP_DS_TRIGGERS=0 disables)"
        );
    }
    // SAFETY: `base` is the mapped title image (`size` bytes) and title
    // code is not running yet.
    unsafe {
        larp_loader::vehicle_notch::install(base, size, false, active);
        larp_loader::ps5_rumble::install(base, size, active);
        crate::ps5_drive::install(base, size);
    }
}

static ORIGINAL: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

unsafe extern "system" fn apply_hook(
    pad: *mut std::ffi::c_void,
    list: *const std::ffi::c_void,
) -> u8 {
    use std::sync::atomic::Ordering;
    larp_loader::vehicle_notch::set_pad(pad as usize);
    let original = ORIGINAL.load(Ordering::Acquire);
    if original == 0 {
        return 0;
    }
    // SAFETY: the slot held this function until [`install_hook`] replaced it.
    let apply: unsafe extern "system" fn(*mut std::ffi::c_void, *const std::ffi::c_void) -> u8 =
        unsafe { std::mem::transmute(original) };
    // SAFETY: forwarded from the title's call.
    let result = unsafe { apply(pad, list) };
    if enabled()
        && !RELEASING.load(Ordering::Acquire)
    {
        let base = original - APPLY_RVA;
        // SAFETY: the list is the title's, and `capture` checks every pointer.
        unsafe { capture(base, list) };
    }
    result
}

/// Reads the effect objects the title built and keeps the last one of each
/// trigger. The list is `{ pointer, count }` at `list`.
unsafe fn capture(base: usize, list: *const std::ffi::c_void) {
    // The title sends an effect when it changes, not every frame: a trigger
    // keeps its effect until the title sends another or releases it.
    if list.is_null() {
        return;
    }
    // SAFETY: the title passes this layout.
    let objects =
        unsafe { std::ptr::read_unaligned(list.cast::<*const *const std::ffi::c_void>()) };
    let count = unsafe { std::ptr::read_unaligned((list as *const u8).add(8).cast::<u32>()) };
    if objects.is_null() || count == 0 || count > 64 {
        return;
    }
    let in_image = |address: usize, size: usize| {
        address >= base && address.saturating_add(size) <= base.saturating_add(IMAGE_MAX)
    };
    let feedback = crate::Feedback::current();
    let mut found = lock_triggers(&HOOKED);
    for index in 0..count as usize {
        // SAFETY: checked pointer array.
        let object = unsafe { std::ptr::read_unaligned(objects.add(index)) };
        // The objects are heap allocations; only their vtable and getter
        // have to be in the title image.
        if object.is_null() {
            continue;
        }
        // SAFETY: the object starts with its vtable.
        let vtable = unsafe { std::ptr::read_unaligned(object.cast::<usize>()) };
        if !in_image(vtable, 16) {
            continue;
        }
        // SAFETY: the type getter is the object's second vtable method.
        let getter = unsafe { std::ptr::read_unaligned((vtable as *const usize).add(1)) };
        if !in_image(getter, 1) {
            continue;
        }
        let getter: unsafe extern "system" fn(*const std::ffi::c_void) -> i32 =
            unsafe { std::mem::transmute(getter) };
        // SAFETY: a method of this object's vtable.
        let ty = unsafe { getter(object) };
        // SAFETY: the object has its target at +8 and its values from +0x10.
        let target = unsafe { std::ptr::read_unaligned((object as *const u8).add(8).cast::<u32>()) };
        let values = unsafe { std::ptr::read_unaligned((object as *const u8).add(0x10).cast::<[u8; 16]>()) };
        // Targets: 0 and 1 the rumble motors (they reach the pad as rumble
        // already), 2 L2, 3 R2, 4 the light bar (lobomfz/VIctory-xmem#273).
        if target == 4 {
            let colour = match ty {
                1 => Some([values[0], values[1], values[2]]),
                2 => Some(LIGHTBAR_DEFAULT),
                _ => None,
            };
            if let Some(colour) = colour {
                *TITLE_LIGHTBAR
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(colour);
            }
            continue;
        }
        let slot = match target {
            2 => &mut found.left,
            3 => &mut found.right,
            _ => continue,
        };
        let Some(effect) = crate::ps5_trigger::decode(ty, &values) else {
            continue;
        };
        // A release is no effect: the pad loop sends the pad its release.
        let bytes = crate::ps5_trigger::encode(effect);
        *slot = if bytes[0] == 0x05 { [0; 11] } else { bytes };
    }
    keep(feedback, found);
}

/// These are the triggers' effects from now on, unless the player muted
/// them since they were asked for at the strength `feedback`.
pub(super) fn keep(feedback: crate::Feedback, effects: Triggers) {
    let mut hooked = HOOKED
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    if feedback.allows() {
        *hooked = effects;
    }
}

/// The D-pad hat (low nibble of the first button byte): 0 up, clockwise in
/// eighths, 8 and above centred.
fn hat(value: u8) -> u32 {
    match value & 0xF {
        0 => UP,
        1 => UP | RIGHT,
        2 => RIGHT,
        3 => RIGHT | DOWN,
        4 => DOWN,
        5 => DOWN | LEFT,
        6 => LEFT,
        7 => LEFT | UP,
        _ => 0,
    }
}

/// Face buttons in the first button byte, the rest in the second and third
/// (the PS button and the mute button have no console pad button). Both pads
/// lay the three bytes out alike; the DualShock 4's Share is the
/// DualSense's Create.
const BUTTONS: [(usize, u8, u32); 11] = [
    (0, 0x10, X), // square
    (0, 0x20, A), // cross
    (0, 0x40, B), // circle
    (0, 0x80, Y), // triangle
    (1, 0x01, LEFT_SHOULDER),
    (1, 0x02, RIGHT_SHOULDER),
    (1, 0x10, VIEW), // create
    (1, 0x20, MENU), // options
    (1, 0x40, LEFT_STICK),
    (1, 0x80, RIGHT_STICK),
    (2, 0x02, VIEW), // touchpad click
];

/// Offsets of `(sticks, triggers, buttons)` inside a Sony HID input report.
fn report_offsets(pad: Sony, report_id: u8, bluetooth: bool) -> Option<(usize, usize, usize)> {
    match (pad, report_id, bluetooth) {
        (Sony::DualSense, 0x01, false) => Some((1, 5, 8)),
        (Sony::DualSense, 0x31, true) => Some((2, 6, 9)),
        (Sony::DualSense, 0x01, true) => Some((1, 8, 5)),
        (Sony::DualShock4, 0x01, _) => Some((1, 8, 5)),
        (Sony::DualShock4, 0x11, _) => Some((3, 10, 7)),
        _ => None,
    }
}

/// Raw `(create_or_share_held, touchpad_click_held)` bits for a Sony HID report.
fn raw_clicks(pad: Sony, report: &[u8], bluetooth: bool) -> (bool, bool) {
    let Some(&report_id) = report.first() else {
        return (false, false);
    };
    let Some((_, _, buttons)) = report_offsets(pad, report_id, bluetooth) else {
        return (false, false);
    };
    if report.len() < buttons + 3 {
        return (false, false);
    }
    let bytes = &report[buttons..buttons + 3];
    (bytes[1] & 0x10 != 0, bytes[2] & 0x02 != 0)
}

/// A DualSense's Create as on the PS5, where it belongs to the console and
/// does nothing in the game: both it and the touchpad's click arrive as
/// `VIEW`, so `VIEW` is taken back while only Create is held. The touchpad's
/// click (the map) is left as it is, and so is Create together with Options or
/// both shoulders, which opens our settings ([`crate::frame`]).
fn create_as_on_ps5(buttons: u32, create_held: bool, click_held: bool) -> u32 {
    let chord = buttons & MENU != 0 || buttons & (LEFT_SHOULDER | RIGHT_SHOULDER) == LEFT_SHOULDER | RIGHT_SHOULDER;
    if create_held && !click_held && !chord { buttons & !VIEW } else { buttons }
}

/// Applies a split-click right-half override (`VIEW` -> `MENU`) while keeping
/// `VIEW` set if Create/Share is held simultaneously.
fn apply_split_click(state: &mut PadState, create_held: bool) {
    if !create_held {
        state.buttons &= !VIEW;
    }
    state.buttons |= MENU;
}

/// The pad in one input report, `None` for a report of another kind.
/// `bluetooth`: the pad is connected over Bluetooth, where the DualSense's
/// full report is 0x31 (one byte further in) and 0x01 is the short report
/// the pad sends before it was asked for the full one. The DualShock 4's
/// 0x01 is the same report over USB and Bluetooth (buttons before the
/// triggers, as in the DualSense's short one), and its full Bluetooth report
/// 0x11 is that two bytes further in; 0x11 is never a USB report, so it
/// needs no transport.
pub(super) fn parse(pad: Sony, report: &[u8], bluetooth: bool) -> Option<PadState> {
    // Offsets of the sticks (LX LY RX RY), the triggers (L2 R2) and the
    // three button bytes.
    let (sticks, triggers, buttons) = report_offsets(pad, *report.first()?, bluetooth)?;
    if report.len() < sticks + 4 || report.len() < triggers + 2 || report.len() < buttons + 3 {
        return None;
    }
    let bytes = &report[buttons..buttons + 3];
    // 0 to 255 with 128 centred; down is positive on the pad, up here.
    let axis = |v: u8| ((f32::from(v) - 127.5) / 127.5).clamp(-1.0, 1.0);
    Some(PadState {
        buttons: BUTTONS
            .iter()
            .filter(|&&(byte, mask, _)| bytes[byte] & mask != 0)
            .fold(hat(bytes[0]), |all, &(_, _, bit)| all | bit),
        left_trigger: f32::from(report[triggers]) / 255.0,
        right_trigger: f32::from(report[triggers + 1]) / 255.0,
        left_x: axis(report[sticks]),
        left_y: -axis(report[sticks + 1]),
        right_x: axis(report[sticks + 2]),
        right_y: -axis(report[sticks + 3]),
    })
}

/// Parses DualSense 6-axis gyro `(gx, gy, gz)` in rad/s from USB report `0x01`
/// (bytes `16..22`) or full Bluetooth report `0x31` (bytes `17..23`).
pub(super) fn parse_dualsense_gyro(pad: Sony, report: &[u8], bluetooth: bool) -> Option<[f32; 3]> {
    if pad != Sony::DualSense {
        return None;
    }
    let off = match (*report.first()?, bluetooth) {
        (0x01, false) => 16,
        (0x31, true) => 17,
        _ => return None,
    };
    if report.len() < off + 6 {
        return None;
    }
    // DualSense IMU range is +/-2000 deg/s across signed 16-bit integers.
    const SCALE: f32 = 2000.0 * std::f32::consts::PI / (180.0 * 32768.0);
    let axis = |at: usize| i16::from_le_bytes([report[at], report[at + 1]]) as f32 * SCALE;
    Some([axis(off), axis(off + 2), axis(off + 4)])
}

/// Leonida-style DualSense gyro filter: deadzone + 4-frame soft tiered smoothing.
#[derive(Default)]
struct GyroFilter {
    hy: [f32; 4],
    hp: [f32; 4],
    hi: usize,
    last: Option<std::time::Instant>,
}

impl GyroFilter {
    const DEADZONE: f32 = 0.03; // rad/s
    const SMOOTH_THR: f32 = 0.45; // rad/s

    fn dzone(w: f32) -> f32 {
        let a = w.abs();
        if a <= Self::DEADZONE {
            0.0
        } else if w > 0.0 {
            a - Self::DEADZONE
        } else {
            Self::DEADZONE - a
        }
    }

    fn soft(hist: &mut [f32; 4], idx: usize, w: f32) -> f32 {
        hist[idx & 3] = w;
        let avg = 0.25 * (hist[0] + hist[1] + hist[2] + hist[3]);
        let k = ((w.abs() - 0.5 * Self::SMOOTH_THR) / (0.5 * Self::SMOOTH_THR)).clamp(0.0, 1.0);
        w * k + avg * (1.0 - k)
    }

    fn step(&mut self, gyro_rad_s: [f32; 3], now: std::time::Instant, sens: f32) -> (f32, f32) {
        let dt = self
            .last
            .replace(now)
            .map_or(0.004, |prev| now.saturating_duration_since(prev).as_secs_f32())
            .clamp(0.001, 0.05);
        // DualSense axes: gx = pitch (+up), gy = yaw (+left), gz = roll
        let wx = Self::soft(&mut self.hp, self.hi, Self::dzone(gyro_rad_s[0]));
        let wy = Self::soft(&mut self.hy, self.hi, Self::dzone(gyro_rad_s[1]));
        self.hi = self.hi.wrapping_add(1);
        // Right turn is negative gy -> positive yaw_rad; pitch up is positive gx.
        (-wy * sens * dt, wx * sens * dt)
    }

    fn reset(&mut self) {
        self.last = None;
    }
}

/// The Bluetooth address in a pairing feature report (0x09, the address at
/// 1..7 on both transports), `None` when it is too short or all zeros.
fn mac(pairing: &[u8]) -> Option<[u8; 6]> {
    let mac: [u8; 6] = pairing.get(1..7)?.try_into().ok()?;
    (mac != [0; 6]).then_some(mac)
}

/// The Bluetooth address in the serial number Windows gives a Bluetooth HID
/// device (twelve hex digits, the first byte first as the address is
/// written; separators allowed), in the pairing report's order (last byte
/// first), `None` for anything else. A DualShock 4 on Bluetooth has no
/// pairing report to ask, and without the address its USB twin is not
/// recognised: only that is lost when this reads nothing.
fn serial_mac(serial: &str) -> Option<[u8; 6]> {
    let digits: Vec<u8> = serial
        .bytes()
        .filter(|c| !matches!(c, b':' | b'-'))
        .map(|c| char::from(c).to_digit(16).map(|d| d as u8))
        .collect::<Option<_>>()?;
    if digits.len() != 12 {
        return None;
    }
    let mut mac = [0u8; 6];
    // Last byte first.
    for (byte, pair) in mac.iter_mut().rev().zip(digits.chunks(2)) {
        *byte = pair[0] << 4 | pair[1];
    }
    (mac != [0; 6]).then_some(mac)
}

/// The DualShock 4 adapter's report while no pad is paired with it: bit 2
/// of byte 31 of its 64-byte USB report, which a pad (wired or through the
/// adapter) leaves clear (as Linux's `hid-sony` reads it).
fn dongle_empty(report: &[u8]) -> bool {
    report.len() >= 64 && report[0] == 0x01 && report[31] & 0x04 != 0
}

/// CRC-32 (IEEE) as Sony's Bluetooth output reports carry it.
pub(super) fn crc32(parts: &[&[u8]]) -> u32 {
    let mut crc = !0u32;
    for byte in parts.iter().flat_map(|p| p.iter()) {
        crc ^= u32::from(*byte);
        for _ in 0..8 {
            crc = (crc >> 1) ^ (0xEDB8_8320 & (crc & 1).wrapping_neg());
        }
    }
    !crc
}

/// The output report that sets the motors (`low` the left, heavy one;
/// `high` the right, light one) and, on a DualSense, the adaptive-trigger
/// effects in `triggers`. Over Bluetooth the report is 78 bytes ending in
/// its CRC (seeded with 0xA2, the HID output header). Windows takes a write
/// as long as the device's longest output report (`length`, 547 bytes for
/// these pads over Bluetooth), so the report is padded with zeros to that
/// after the CRC, which stays at 74.
#[cfg(test)]
pub(super) fn rumble_report(
    pad: Sony,
    bluetooth: bool,
    length: usize,
    low: u16,
    high: u16,
    triggers: Triggers,
) -> Vec<u8> {
    rumble_report_with_lightbar(pad, bluetooth, length, low, high, triggers, None)
}

pub(super) fn rumble_report_with_lightbar(
    pad: Sony,
    bluetooth: bool,
    length: usize,
    low: u16,
    high: u16,
    triggers: Triggers,
    lightbar: Option<[u8; 3]>,
) -> Vec<u8> {
    report(pad, bluetooth, length, (low, high), triggers, lightbar, false)
}

/// [`rumble_report_with_lightbar`]; `stop_motors` sets the motor flags with
/// still motors, so that the pad stops them for sure (on exit).
fn report(
    pad: Sony,
    bluetooth: bool,
    length: usize,
    (low, high): (u16, u16),
    triggers: Triggers,
    lightbar: Option<[u8; 3]>,
    stop_motors: bool,
) -> Vec<u8> {
    let (low, high) = ((low >> 8) as u8, (high >> 8) as u8);
    let min_usb = if pad == Sony::DualSense && lightbar.is_some() {
        48
    } else {
        32
    };
    let mut r = vec![0u8; if bluetooth { 78 } else { length.max(min_usb) }];
    // Where the part both transports share (flags, then the motors) starts.
    let common = match (pad, bluetooth) {
        (Sony::DualSense, false) => {
            r[0] = 0x02;
            1
        }
        (Sony::DualSense, true) => {
            r[0] = 0x31;
            r[1] = 0x00; // sequence 0
            r[2] = 0x10; // the tag Sony's driver sends
            3
        }
        (Sony::DualShock4, false) => {
            r[0] = 0x05;
            1
        }
        (Sony::DualShock4, true) => {
            r[0] = 0x11;
            r[1] = 0xC0; // a HID report, with a CRC
            3
        }
    };
    // DualSense: rumble emulation (0x01) and audio haptics off (0x02), only
    // while a motor runs, as SDL does: with both clear the pad plays the
    // audio haptics on its actuators again (larpcity/larp#3116; with them
    // set in every report the haptics stayed silent). Plus the triggers
    // that carry an effect. DualShock 4: motors, plus RGB light bar when set.
    r[common] = match pad {
        Sony::DualSense if stop_motors || low != 0 || high != 0 => 0x03,
        Sony::DualSense => 0x00,
        Sony::DualShock4 => 0x01,
    };
    let motors = match pad {
        Sony::DualSense => common + 2,
        Sony::DualShock4 => common + 3,
    };
    r[motors] = high;
    r[motors + 1] = low;
    match pad {
        Sony::DualSense => {
            if triggers.right[0] != 0 {
                r[common] |= 0x04;
                r[common + 10..common + 21].copy_from_slice(&triggers.right);
            }
            if triggers.left[0] != 0 {
                r[common] |= 0x08;
                r[common + 21..common + 32].copy_from_slice(&triggers.left);
            }
            if r.len() > common + 36 {
                // DS_OUTPUT_VALID_FLAG1_MOTOR_POWER_LEVEL (0x40); USB byte 37 /
                // Bluetooth byte 39: trigger reduction (low nibble) and rumble
                // reduction (high nibble), both 0: full power, as the PS5
                // sets it (larpcity/larp#3116). Without it the pad keeps its
                // own, lower power on PC and every effect feels softer.
                r[common + 1] |= 0x40;
                r[common + 36] = 0;
            }
            if let Some([red, green, blue]) = lightbar
                && r.len() > common + 46
            {
                // DS_OUTPUT_VALID_FLAG1_LIGHTBAR_CONTROL_ENABLE (0x04)
                r[common + 1] |= 0x04;
                r[common + 38] |= 0x02; // lightbar setup enable
                r[common + 41] = 0x02; // enable LEDs immediately
                // DS_OUTPUT_VALID_FLAG1_PLAYER_INDICATOR_CONTROL_ENABLE (0x10)
                r[common + 1] |= 0x10;
                r[common + 43] = PLAYER_ONE_LED;
                r[common + 44] = red;
                r[common + 45] = green;
                r[common + 46] = blue;
            }
        }
        Sony::DualShock4 => {
            if let Some([red, green, blue]) = lightbar
                && r.len() > common + 7
            {
                // DS4_OUTPUT_VALID_FLAG0_LED (0x02): RGB at common+5..=common+7
                // (USB bytes 6..=8, Bluetooth bytes 8..=10).
                r[common] |= 0x02;
                r[common + 5] = red;
                r[common + 6] = green;
                r[common + 7] = blue;
            }
        }
    }
    if bluetooth {
        let crc = crc32(&[&[0xA2], &r[..74]]);
        r[74..].copy_from_slice(&crc.to_le_bytes());
        r.resize(length.max(78), 0);
    }
    r
}

/// Builds the shutdown output report sent when the game exits: stops both
/// rumble motors, explicitly releases both DualSense adaptive triggers (`0x05`),
/// and optionally restores the default light bar colour if the title changed it.
pub(super) fn release_report(
    pad: Sony,
    bluetooth: bool,
    length: usize,
    reset_lightbar: bool,
) -> Vec<u8> {
    report(
        pad,
        bluetooth,
        length,
        (0, 0),
        Triggers {
            left: effect_off(),
            right: effect_off(),
        },
        reset_lightbar.then_some(LIGHTBAR_DEFAULT),
        true,
    )
}

/// Where a DualSense plays USB audio channels 1 and 2, or the sound it gets
/// over Bluetooth. The pad's own default is the headphone jack with its
/// speaker muted, headphones in or not, until an output report selects the
/// speaker (Linux `hid-playstation` does the same: `audio_control` output
/// path 0 or 3).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum AudioPath {
    Jack,
    Speaker,
}

/// The path a DualSense should use: its speaker while the speaker plays and
/// no headphones are in the pad, else the jack.
pub(super) fn audio_path(speaker_live: bool, headphones: bool) -> AudioPath {
    if speaker_live && !headphones { AudioPath::Speaker } else { AudioPath::Jack }
}

/// Adds an audio path switch to a DualSense output report (`0x02` by USB,
/// `0x31` by Bluetooth, whose CRC is made again); any other report is left as
/// it is. Speaker: output path 3 (the right channel to the speaker, which is
/// fine since the speaker's group is much the same on both) and speaker
/// volume 100%; by USB the speaker preamp at 2 (~30%), by Bluetooth the bit
/// without which the pad turns its speaker down (as
/// StuartVoid/dualsense-ps5-compatibility sends it, after DS5Dongle's issue
/// 263). Jack: path 0, the pad's default.
pub(super) fn with_audio_path(report: &mut [u8], pad: Sony, bluetooth: bool, path: AudioPath) {
    // Where the shared block starts.
    let common = match (report.first(), bluetooth) {
        (Some(0x02), false) if report.len() > 1 + 37 => 1,
        (Some(0x31), true) if report.len() >= 78 => 3,
        _ => return,
    };
    if pad != Sony::DualSense {
        return;
    }
    // DS_OUTPUT_VALID_FLAG0_AUDIO_CONTROL_ENABLE
    report[common] |= 0x80;
    match path {
        AudioPath::Speaker => {
            // DS_OUTPUT_VALID_FLAG0_SPEAKER_VOLUME_ENABLE
            report[common] |= 0x20;
            report[common + 5] = 0x64; // speaker volume (pad range ~0x3d..0x64)
            report[common + 7] = 3 << 4; // audio_control: output path 3
            if bluetooth {
                report[common + 7] |= 0x08;
            } else {
                // DS_OUTPUT_VALID_FLAG1_AUDIO_CONTROL2_ENABLE
                report[common + 1] |= 0x80;
                report[common + 37] = 0x02; // audio_control2: speaker preamp gain 2
            }
        }
        AudioPath::Jack => report[common + 7] = 0,
    }
    if bluetooth {
        let crc = crc32(&[&[0xA2], &report[..74]]);
        report[74..78].copy_from_slice(&crc.to_le_bytes());
    }
}

/// Whether headphones are plugged into a DualSense, from one of its input
/// reports (`DS_STATUS1_HP_DETECT`: bit 0 of byte 54 of report `0x01` over
/// USB, byte 55 of report `0x31` over Bluetooth). `false` for anything else.
pub(super) fn headphones_in(pad: Sony, report: &[u8], bluetooth: bool) -> bool {
    let at = match (pad, report.first(), bluetooth) {
        (Sony::DualSense, Some(0x01), false) => 54,
        (Sony::DualSense, Some(0x31), true) => 55,
        _ => return false,
    };
    report.get(at).is_some_and(|status| status & 0x01 != 0)
}

pub(super) use host::{pads_into, rumble, stop_rumble};
use host::hid_paths;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Mode {
    Off,
    Auto,
    Both,
    Native,
}

fn parse_dualsense_mode(raw: Option<&str>) -> Mode {
    let Some(val) = raw.map(str::trim) else {
        return Mode::Auto;
    };
    if val == "0"
        || val.eq_ignore_ascii_case("off")
        || val.eq_ignore_ascii_case("false")
        || val.eq_ignore_ascii_case("no")
    {
        return Mode::Off;
    }
    if val == "1" {
        return Mode::Both;
    }
    if val.eq_ignore_ascii_case("native") {
        return Mode::Native;
    }
    Mode::Auto
}

/// `LARP_DUALSENSE`, named before the DualShock 4 was read and kept for
/// both: 0 disables HID, 1 combines it with host pads, native prefers
/// reporting HID pads exclusively. Auto allows HID beside idle host pads
/// and defers to nearby host button and trigger changes.
pub(super) fn mode() -> Mode {
    static MODE: std::sync::LazyLock<Mode> = std::sync::LazyLock::new(|| {
        parse_dualsense_mode(std::env::var("LARP_DUALSENSE").ok().as_deref())
    });
    *MODE
}

/// Whether a PlayStation pad (DualSense, DualSense Edge or DualShock 4) is
/// connected, read from the HID device paths alone, without opening one:
/// the prompts begin as PlayStation's when it is (unless `LARP_PROMPTS=xbox`).
/// None with `LARP_DUALSENSE=0`, which reads no PlayStation pad.
pub(super) fn present() -> bool {
    mode() != Mode::Off && hid_paths().iter().any(|path| in_path(&String::from_utf16_lossy(path)).is_some())
}

/// The PlayStation pad a HID device path names by its vendor and product
/// id: `vid_054c&pid_0ce6` on USB, `vid&0002054c_pid&0ce6` on Bluetooth.
pub(super) fn in_path(path: &str) -> Option<Sony> {
    let path = path.to_ascii_lowercase();
    let hex = |key: &str| -> Option<u16> {
        let at = path.find(key)? + key.len();
        u16::from_str_radix(path.get(at..at + 4)?, 16).ok()
    };
    let vendor = hex("vid_").or_else(|| hex("vid&0002"))?;
    let product = hex("pid_").or_else(|| hex("pid&"))?;
    Sony::of(vendor, product)
}

mod host {
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::sync::{Arc, Condvar, LazyLock, Mutex, PoisonError};
    use std::time::{Duration, Instant};

    use windows_sys::Win32::Devices::DeviceAndDriverInstallation::{
        DIGCF_DEVICEINTERFACE, DIGCF_PRESENT, SP_DEVICE_INTERFACE_DATA,
        SP_DEVICE_INTERFACE_DETAIL_DATA_W, SetupDiDestroyDeviceInfoList,
        SetupDiEnumDeviceInterfaces, SetupDiGetClassDevsW, SetupDiGetDeviceInterfaceDetailW,
    };
    use windows_sys::Win32::Devices::HumanInterfaceDevice::{
        HIDD_ATTRIBUTES, HIDP_CAPS, HIDP_STATUS_SUCCESS, HidD_FreePreparsedData,
        HidD_GetAttributes, HidD_GetFeature, HidD_GetHidGuid, HidD_GetPreparsedData,
        HidD_GetSerialNumberString, HidP_GetCaps,
    };
    use windows_sys::Win32::Foundation::{
        CloseHandle, ERROR_IO_PENDING, GENERIC_READ, GENERIC_WRITE, GetLastError, HANDLE,
        INVALID_HANDLE_VALUE, WAIT_TIMEOUT,
    };
    use windows_sys::Win32::Storage::FileSystem::{
        CreateFileW, FILE_FLAG_OVERLAPPED, FILE_SHARE_READ, FILE_SHARE_WRITE, OPEN_EXISTING,
        ReadFile, WriteFile,
    };
    use windows_sys::Win32::System::IO::{
        CancelIoEx, GetOverlappedResult, GetOverlappedResultEx, OVERLAPPED,
    };
    use windows_sys::Win32::System::Threading::CreateEventW;

    use crate::feedback::Motors;
    use crate::{bt_haptics, bt_link, haptics, pad_speaker};
    use super::{
        AudioPath, CONNECTED_NOW, DONGLE, PadState, RELEASING, SONY, Sony, Triggers, apply_split_click,
        audio_path, clear_effects, create_as_on_ps5, dongle_empty, effect_off, enabled, headphones_in,
        lightbar, mac, parse, raw_clicks, release_report, resolve_trigger_transition,
        rumble_report_with_lightbar, serial_mac, shown_lightbar, sync_active_hooks, triggers, with_audio_path,
    };

    /// How often to look for newly connected pads.
    const SCAN: Duration = Duration::from_secs(2);

    /// A pad in full-report mode sends reports all the time (hundreds a
    /// second); this long without one and we ask it whether it is still
    /// there. Over Bluetooth Windows can keep the device after the pad is
    /// switched off or out of range, and a read then waits for ever.
    const QUIET_MS: u32 = 500;

    /// The longest a reader waits for a rumble report to go out before it
    /// gives up on it and reads on.
    const WRITE_MS: u32 = 100;

    /// One that did not go out is sent again after this, and each time after twice as long, up to a second: it may be the one that stops the motors.
    /// (Nothing is read while it is being sent.)
    const AGAIN: Duration = Duration::from_millis(100);

    /// What a Bluetooth DualSense's reader and its haptics writer
    /// ([`bt_haptics_writer`]) share.
    #[derive(Default)]
    struct BtShared {
        /// The 4-bit sequence of the pad's output reports, `0x31`, `0x32` and
        /// `0x36`.
        seq: std::sync::atomic::AtomicU8,
        /// The motor speeds the title wants, low in the high half.
        rumble: std::sync::atomic::AtomicU32,
        /// The input reports that came (the count may run over).
        inputs: std::sync::atomic::AtomicU32,
        /// The writer streams: the actuators and the rumble are its.
        streams: std::sync::atomic::AtomicBool,
        stop: std::sync::atomic::AtomicBool,
        /// This connection's id for the stream (`haptics::bt_plays`).
        id: u64,
    }

    impl BtShared {
        fn next_seq(&self) -> u8 {
            self.seq.fetch_add(1, Ordering::AcqRel) & 0x0F
        }
    }

    /// Streams the title's haptic sounds, its rumble on the actuators, and the
    /// sounds for the speaker in the pad, to a DualSense on Bluetooth
    /// ([`bt_haptics`]): a report every 10.67 ms while the haptics are on and
    /// the link carries it ([`bt_link`]), until the reader stops it. `handle`
    /// stays open until then.
    fn bt_haptics_writer(handle: usize, output_len: usize, shared: &BtShared) {
        use bt_haptics as bt;
        let handle = handle as HANDLE;
        // SAFETY: an unnamed manual-reset event; no security attributes.
        let event = unsafe { CreateEventW(std::ptr::null(), 1, 0, std::ptr::null()) };
        if event.is_null() {
            return;
        }
        haptics::bt_attach();
        let (mut felt, mut heard) = ([[0f32; 2]; bt::SOURCE_FRAMES], [[0f32; 2]; bt::SOURCE_FRAMES]);
        let mut out = vec![0u8; output_len.max(bt::SPEAKER_REPORT_LEN)];
        let mut link = bt_link::Link::new(bt_link::min_rate());
        let mut stream: Option<(bt::Stream, haptics::Taken)> = None;
        let period = Duration::from_nanos(bt::PERIOD_NS);
        let mut next = Instant::now();
        let (mut sent, mut failed) = (0u64, 0u64);
        while !shared.stop.load(Ordering::Acquire) && !RELEASING.load(Ordering::Acquire) {
            let now = Instant::now();
            if next > now {
                std::thread::sleep(next - now);
            }
            next += period;
            let now = Instant::now();
            if now > next + period * 4 {
                // Fell behind (a write that waited): start the beat again.
                next = now;
            }
            match link.look(shared.inputs.load(Ordering::Relaxed), stream.is_some(), now) {
                None => {}
                Some(bt_link::Found::Fast(rate)) => {
                    tracing::info!(reports_per_s = rate as u32, "haptics: the Bluetooth link carries them");
                }
                Some(bt_link::Found::Slow(rate)) => tracing::warn!(
                    reports_per_s = rate as u32,
                    least = bt_link::min_rate(),
                    "haptics: the Bluetooth link is too slow for them, the pad keeps its own rumble (LARP_DS_BT_MIN_RATE); USB or another adapter would carry them"
                ),
                Some(bt_link::Found::Stalled(waits)) => {
                    tracing::info!(waits, "haptics: the pad's input stopped under them; the Bluetooth link is counted again");
                }
            }
            if !link.carries() {
                haptics::bt_yield(shared.id);
            }
            if !(link.carries() && haptics::bt_plays(shared.id)) {
                // The reader sends the rumble in its own reports meanwhile.
                stream = None;
                shared.streams.store(false, Ordering::Release);
                continue;
            }
            if stream.is_none() {
                match bt::Stream::new() {
                    Ok(begun) => stream = Some((begun, haptics::Taken::begin())),
                    Err(error) => {
                        tracing::warn!(?error, "haptics: none over Bluetooth, there is no encoder for the speaker");
                        break;
                    }
                }
                shared.streams.store(true, Ordering::Release);
            }
            let Some((stream, taken)) = &mut stream else { continue };
            // (What the player chooses on the panel changes who has the pad's sounds.)
            haptics::changed();
            taken.next(&mut felt, &mut heard);
            let rumble = shared.rumble.load(Ordering::Relaxed);
            let motors = ((rumble >> 16) as u16, rumble as u16);
            stream.next(shared.next_seq(), &felt, haptics::gain(), motors, &heard, &mut out);
            if write(handle, event, &out) {
                if sent == 0 {
                    tracing::info!("haptics: streaming to a DualSense over Bluetooth, and what its speaker is to play");
                }
                sent += 1;
                haptics::played(bt::SOURCE_FRAMES, motors);
            } else {
                failed += 1;
            }
        }
        shared.streams.store(false, Ordering::Release);
        haptics::bt_detach(shared.id);
        // SAFETY: ours, and no write uses it any more.
        unsafe { CloseHandle(event) };
        if sent > 0 || failed > 0 {
            tracing::info!(sent, failed, "haptics: the stream over Bluetooth ends");
        }
    }

    struct Pad {
        /// This connection's: a pad that reconnects gets a new one.
        id: u64,
        /// The open HID handle (`HANDLE` as `usize`); valid while listed in [`PADS`].
        handle: usize,
        path: Vec<u16>,
        /// The pad's Bluetooth address, the same over USB and Bluetooth:
        /// one pad seen through both is opened once.
        mac: Option<[u8; 6]>,
        /// `None` until the first report, and while the pad is silent.
        state: Option<PadState>,
        /// Active virtual D-pad button pulse emitted by a touchpad swipe, merged
        /// on poll until its expiration so it never sticks if HID reports pause.
        touch_pulse: Option<(u32, Instant)>,
        /// The motor speeds (low, high) the title asked for last; the
        /// reader sends them when they change.
        rumble: Motors,
        /// Set by the reader once it leaves the read loop to send its final
        /// exit release report, so a retry cancel cannot abort that write.
        releasing: bool,
    }

    /// The open pads, in the order they were found.
    static PADS: Mutex<Vec<Pad>> = Mutex::new(Vec::new());
    /// Notified whenever a pad reader finishes releasing and leaves [`PADS`].
    static RELEASED: Condvar = Condvar::new();

    fn lock() -> std::sync::MutexGuard<'static, Vec<Pad>> {
        PADS.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Paths found to be a pad already open over its other transport, with
    /// its address: not opened again on every scan (two feature reports
    /// and a log line each time) while that pad stays open.
    static TWINS: Mutex<Vec<(Vec<u16>, [u8; 6])>> = Mutex::new(Vec::new());

    fn fill_states_at(pads: &[Pad], now: Instant, out: &mut Vec<(u64, PadState)>) {
        out.clear();
        out.extend(pads.iter().filter_map(|pad| {
            let mut state = pad.state?;
            if let Some((buttons, expires)) = pad.touch_pulse
                && now < expires
            {
                state.buttons |= buttons;
            }
            Some((pad.id, state))
        }));
    }

    fn fill_states(pads: &[Pad], out: &mut Vec<(u64, PadState)>) {
        fill_states_at(pads, Instant::now(), out);
    }

    /// Fills `out` with the open pads' latest states and connection ids, oldest
    /// connection first, without the pads that are silent or yet to report;
    /// the first call starts looking for them.
    pub(in super::super) fn pads_into(out: &mut Vec<(u64, PadState)>) {
        static STARTED: LazyLock<()> = LazyLock::new(|| {
            let looking = std::thread::Builder::new().name("input: PlayStation pads".into()).spawn(|| {
                while !RELEASING.load(Ordering::Acquire) {
                    scan();
                    std::thread::sleep(SCAN);
                }
            });
            if let Err(error) = looking {
                tracing::warn!(%error, "PlayStation pads: not looked for");
            }
        });
        LazyLock::force(&STARTED);
        let pads = lock();
        fill_states(&pads, out)
    }

    /// Asks pad `id` (a connection id from [`pads_into`]) to run its motors at
    /// these speeds; its reader sends them with the next report. A pad that
    /// went away is ignored.
    pub(in super::super) fn rumble(id: u64, request: Motors) {
        if let Some(pad) = lock().iter_mut().find(|pad| pad.id == id) {
            pad.rumble = request;
        }
    }

    /// Stops rumble motors and releases DualSense adaptive triggers (`0x05`) on
    /// every open PlayStation pad before the process exits. Safe
    /// and idempotent when called repeatedly or before the PlayStation HID
    /// backend was ever initialized (does not start the scan thread). Cancels
    /// pending HID reads so each reader writes its release report immediately,
    /// and waits up to 250 ms for the writes to finish.
    pub(in super::super) fn stop_rumble() -> bool {
        RELEASING.store(true, Ordering::Release);
        CONNECTED_NOW.store(false, Ordering::Release);
        sync_active_hooks();
        clear_effects();
        let deadline = Instant::now() + Duration::from_millis(250);
        let mut pads = lock();
        if pads.is_empty() {
            return false;
        }
        let cancel_waiting = |pads: &mut Vec<Pad>| {
            for pad in pads.iter_mut() {
                pad.rumble = Motors::default();
                if !pad.releasing {
                    // SAFETY: `pad.handle` stays open until `read` removes it from `PADS`.
                    unsafe { CancelIoEx(pad.handle as HANDLE, std::ptr::null()) };
                }
            }
        };
        cancel_waiting(&mut pads);
        while !pads.is_empty() {
            let Some(left) = deadline.checked_duration_since(Instant::now()) else {
                break;
            };
            let step = left.min(Duration::from_millis(50));
            let (guard, wait_result) = RELEASED
                .wait_timeout(pads, step)
                .unwrap_or_else(PoisonError::into_inner);
            pads = guard;
            if wait_result.timed_out() && !pads.is_empty() {
                // Covers a reader that entered `ReadFile` just after the first cancel.
                cancel_waiting(&mut pads);
            }
        }
        true
    }

    /// Removes pad `id` from [`PADS`], updates [`CONNECTED_NOW`], wakes any
    /// waiting [`stop_rumble`] call, and deactivates PS5-only hooks when no
    /// PlayStation pad remains connected.
    pub(super) fn on_pad_disconnected(id: u64) {
        let any_open = {
            let mut pads = lock();
            pads.retain(|pad| pad.id != id);
            let any = !pads.is_empty();
            CONNECTED_NOW.store(any, Ordering::Release);
            RELEASED.notify_all();
            any
        };
        if !any_open {
            sync_active_hooks();
            if !enabled() {
                clear_effects();
            }
        }
    }

    #[cfg(test)]
    pub(super) fn insert_test_pad(id: u64, releasing: bool) {
        lock().push(Pad {
            id,
            handle: 0,
            path: Vec::new(),
            mac: None,
            state: None,
            touch_pulse: None,
            rumble: crate::Feedback::current().motors(0x8000, 0x4000),
            releasing,
        });
        CONNECTED_NOW.store(true, Ordering::Release);
        sync_active_hooks();
    }

    /// A DualSense on Bluetooth, played by a pipe: its reader and its writer do what they do with a pad, and what they send is looked at.
    #[cfg(test)]
    #[test]
    fn a_dualsense_on_bluetooth_gets_its_haptics_and_its_speaker() {
        use std::sync::mpsc;
        use windows_sys::Win32::Storage::FileSystem::PIPE_ACCESS_DUPLEX;
        use windows_sys::Win32::System::Pipes::{
            CreateNamedPipeW, PIPE_READMODE_MESSAGE, PIPE_TYPE_MESSAGE, SetNamedPipeHandleState,
        };

        // The pads, the rings and who plays are the process's.
        if !crate::alone(concat!(module_path!(), "::a_dualsense_on_bluetooth_gets_its_haptics_and_its_speaker"), &[("LARP_DS_BT_BUFFER", &"32")]) {
            return;
        }
        haptics::begin_for_test();
        pad_speaker::show_group();
        let name: Vec<u16> = format!("\\\\.\\pipe\\hustler-pad-{}", std::process::id()).encode_utf16().chain([0]).collect();
        // SAFETY: a pipe of our own, and both its ends, by a name that ends.
        let (pad, ours) = unsafe {
            let how = PIPE_TYPE_MESSAGE | PIPE_READMODE_MESSAGE;
            let pad = CreateNamedPipeW(name.as_ptr(), PIPE_ACCESS_DUPLEX | FILE_FLAG_OVERLAPPED, how, 1, 1 << 16, 1 << 16, 0, std::ptr::null());
            assert_ne!(pad, INVALID_HANDLE_VALUE);
            let access = GENERIC_READ | GENERIC_WRITE;
            let ours = CreateFileW(name.as_ptr(), access, 0, std::ptr::null(), OPEN_EXISTING, FILE_FLAG_OVERLAPPED, std::ptr::null_mut());
            assert_ne!(ours, INVALID_HANDLE_VALUE);
            assert_ne!(SetNamedPipeHandleState(ours, &PIPE_READMODE_MESSAGE, std::ptr::null(), std::ptr::null()), 0);
            (pad as usize, ours as usize)
        };
        // What the pad hears.
        let (tell, told) = mpsc::channel::<(Instant, Vec<u8>)>();
        let hears = std::thread::spawn(move || {
            let mut report = [0u8; 1024];
            // SAFETY: the pipe stays open until this ends; the buffer and `overlapped` outlive each read, which is waited for.
            unsafe {
                let event = CreateEventW(std::ptr::null(), 1, 0, std::ptr::null());
                loop {
                    let mut overlapped: OVERLAPPED = std::mem::zeroed();
                    overlapped.hEvent = event;
                    let mut got = 0;
                    ReadFile(pad as HANDLE, report.as_mut_ptr(), report.len() as u32, std::ptr::null_mut(), &mut overlapped);
                    if GetOverlappedResult(pad as HANDLE, &overlapped, &mut got, 1) == 0 || tell.send((Instant::now(), report[..got as usize].to_vec())).is_err() {
                        break CloseHandle(event);
                    }
                }
            }
        });
        insert_test_pad(1, false);
        let reports = Reports { input: vec![0; 78], feature: vec![0; 64], output: 547 };
        let link = Link { pad: Sony::DualSense, dongle: false, bluetooth: true };
        let reader = std::thread::spawn(move || read(ours as HANDLE, 1, link, reports));
        // The pad for so long: an input report every 4 ms, and the mixer beside it, with this for the grips and for the speaker.
        let play = |ms: u64, felt: f32, heard: f32| {
            // SAFETY: as above.
            let event = unsafe { CreateEventW(std::ptr::null(), 1, 0, std::ptr::null()) };
            let mut input = [0u8; 78];
            input[0] = 0x31;
            let (began, mut mixed) = (Instant::now(), 0);
            let mut beat = 0;
            while began.elapsed() < Duration::from_millis(ms) {
                assert!(write(pad as HANDLE, event, &input));
                let due = (began.elapsed().as_micros() * 48 / 1000 / 256) as usize;
                while mixed < due {
                    let tone = |level: f32| std::array::from_fn::<f32, 256, _>(|i| level * (std::f32::consts::TAU * 187.5 * i as f32 / 48_000.0).sin());
                    haptics::mix_for_test(&tone(felt), &tone(heard));
                    mixed += 1;
                }
                beat += 4;
                std::thread::sleep((began + Duration::from_millis(beat)).saturating_duration_since(Instant::now()));
            }
            // SAFETY: ours, and no write uses it any more.
            unsafe { CloseHandle(event) };
            told.try_iter().collect::<Vec<_>>()
        };
        let of = |all: &[(Instant, Vec<u8>)], id: u8| all.iter().filter(|(_, r)| r[0] == id).map(|(_, r)| r.clone()).collect::<Vec<_>>();

        // While the link is counted, the pad has its own rumble.
        let all = play(1800, 0.05, 0.5);
        assert!(all.iter().all(|(_, r)| r[0] == 0x31 && r.len() == 547), "no stream yet");
        let last = of(&all, 0x31).pop().unwrap();
        assert_eq!((last[3] & 0x03, last[5], last[6]), (0x03, 0x40, 0x80));
        // Then it is let go of, and the haptics go out, a report every 10.67 ms, with the rumble in them.
        play(400, 0.0, 0.0);
        let all = play(500, 0.0, 0.0);
        assert!((40..=52).contains(&all.len()), "{}", all.len());
        for (turn, (_, r)) in all.iter().enumerate() {
            assert_eq!((r[0], r[9], r[10]), (0x32, 32, all[0].1[10].wrapping_add(turn as u8)));
        }
        assert!(all.iter().any(|(_, r)| r[13..77].iter().any(|&sample| sample != 0)), "the rumble");
        // Somebody calls.
        let all = play(500, 0.05, 0.5);
        let path = of(&all, 0x31);
        assert!(path.is_empty(), "the speaker was chosen as the stream began: {path:?}");
        let calls = of(&all, 0x36);
        assert!(calls.len() >= 35, "{}", calls.len());
        let mut decoder = larp_opus::Decoder::new(48_000, 2).unwrap();
        let mut loudest = 0f32;
        for r in &calls {
            let mut pcm = [0f32; 960];
            assert_eq!(decoder.decode(&r[79..279], 480, &mut pcm), Ok(480));
            loudest = pcm.iter().fold(loudest, |peak, s| peak.max(s.abs()));
        }
        assert!((0.4..0.65).contains(&loudest), "{loudest}");
        // With headphones on they stay in them: the pad's own path again. And back.
        pad_speaker::headphones(true);
        let path = of(&play(100, 0.0, 0.0), 0x31);
        assert!(path.iter().any(|r| r[3] & 0xA0 == 0x80 && r[10] == 0 && r[3] & 0x03 == 0), "{path:?}");
        pad_speaker::headphones(false);
        let path = of(&play(100, 0.0, 0.0), 0x31);
        assert!(path.iter().any(|r| r[3] & 0xA0 == 0xA0 && r[10] == 0x38), "{path:?}");
        // The input stops for a moment: so does the stream, and the pad has its rumble back.
        std::thread::sleep(Duration::from_millis(300));
        let all = play(300, 0.0, 0.0);
        let last = of(&all, 0x31).pop().unwrap();
        assert_eq!((last[3] & 0x83, last[5], last[6], last[10]), (0x83, 0x40, 0x80, 0));
        assert!(!pad_speaker::live() && !haptics::streams());
        let all = play(200, 0.0, 0.0);
        assert!(all.is_empty(), "{}", all.len());
        // Gone.
        // SAFETY: the pad's end, which nobody uses any more but the thread whose read this ends.
        unsafe {
            CancelIoEx(pad as HANDLE, std::ptr::null());
            hears.join().unwrap();
            CloseHandle(pad as HANDLE);
        }
        reader.join().unwrap();
        assert!(lock().is_empty());
    }

    #[cfg(test)]
    #[test]
    fn fill_states_reuses_capacity_and_skips_silent_pads() {
        let state = PadState {
            buttons: 0x4,
            ..Default::default()
        };
        let pad = |id, state, touch_pulse| Pad {
            id,
            handle: 0,
            path: Vec::new(),
            mac: None,
            state,
            touch_pulse,
            rumble: Motors::default(),
            releasing: false,
        };
        let t0 = Instant::now();
        let pads = [
            pad(1, Some(state), Some((super::UP, t0 + Duration::from_millis(80)))),
            pad(2, None, Some((super::DOWN, t0 + Duration::from_millis(80)))),
        ];
        let mut out = Vec::with_capacity(2);
        out.push((99, PadState::default()));
        let pointer = out.as_ptr();
        let capacity = out.capacity();

        fill_states_at(&pads, t0 + Duration::from_millis(20), &mut out);
        assert_eq!(
            out,
            [(
                1,
                PadState {
                    buttons: 0x4 | super::UP,
                    ..Default::default()
                }
            )]
        );
        assert_eq!(out.capacity(), capacity);
        assert_eq!(out.as_ptr(), pointer);

        // Once expired, the swipe pulse stops merging automatically even without new HID reports.
        fill_states_at(&pads, t0 + Duration::from_millis(80), &mut out);
        assert_eq!(out, [(1, state)]);
    }

    #[cfg(test)]
    #[test]
    fn split_click_override_keeps_create_view_bit_when_both_held() {
        let mut only_touchpad = PadState {
            buttons: super::VIEW,
            ..Default::default()
        };
        apply_split_click(&mut only_touchpad, false);
        assert_eq!(only_touchpad.buttons, super::MENU);

        let mut with_create = PadState {
            buttons: super::VIEW,
            ..Default::default()
        };
        apply_split_click(&mut with_create, true);
        assert_eq!(with_create.buttons, super::VIEW | super::MENU);
    }

    /// Windows sizes each report buffer for its top-level HID collection.
    /// The calibration and pairing reports use the same feature buffer; an
    /// output report is written as long as `output`, 0 when the pad
    /// declares none (then it does not rumble).
    struct Reports {
        input: Vec<u8>,
        feature: Vec<u8>,
        output: usize,
    }

    impl Reports {
        fn for_device(handle: HANDLE) -> Option<Self> {
            let mut data = 0;
            // SAFETY: the device is open and the output is writable.
            if !unsafe { HidD_GetPreparsedData(handle, &mut data) } {
                return None;
            }
            let mut caps = HIDP_CAPS::default();
            // SAFETY: `data` was obtained above and is released after its last use.
            let status = unsafe { HidP_GetCaps(data, &mut caps) };
            unsafe { HidD_FreePreparsedData(data) };
            if status != HIDP_STATUS_SUCCESS
                || caps.InputReportByteLength == 0
                || caps.FeatureReportByteLength == 0
            {
                return None;
            }
            Some(Self {
                input: vec![0; usize::from(caps.InputReportByteLength)],
                feature: vec![0; usize::from(caps.FeatureReportByteLength)],
                output: usize::from(caps.OutputReportByteLength),
            })
        }
    }

    /// Feature report `id` into `buffer` (its first byte), `false` when the
    /// pad did not answer. A round trip to the pad, so over Bluetooth it also
    /// tells whether the pad is still there.
    fn feature(handle: HANDLE, id: u8, buffer: &mut [u8]) -> bool {
        buffer.fill(0);
        buffer[0] = id;
        // SAFETY: the buffer is as long as we say.
        unsafe { HidD_GetFeature(handle, buffer.as_mut_ptr().cast(), buffer.len() as u32) }
    }

    /// Asks for the calibration report: it switches a pad on Bluetooth to
    /// full reports (DualSense 0x31, DualShock 4 0x11), again after it
    /// reconnected; over USB it changes nothing. `false` when the pad did
    /// not answer.
    fn full_reports(handle: HANDLE, pad: Sony, buffer: &mut [u8]) -> bool {
        feature(handle, pad.full_reports_feature(), buffer)
    }

    /// The pad's Bluetooth address, `None` when it does not tell: from its
    /// pairing report, or for a DualShock 4 on Bluetooth (no pairing report
    /// there) from the serial number Windows gives the device.
    fn address(handle: HANDLE, pad: Sony, bluetooth: bool, buffer: &mut [u8]) -> Option<[u8; 6]> {
        if pad == Sony::DualShock4 && bluetooth {
            let mut serial = [0u16; 128];
            // SAFETY: the buffer is as long as we say, in bytes.
            let ok = unsafe {
                HidD_GetSerialNumberString(
                    handle,
                    serial.as_mut_ptr().cast(),
                    size_of_val(&serial) as u32,
                )
            };
            let end = serial.iter().position(|&c| c == 0).unwrap_or(serial.len());
            return ok
                .then(|| serial_mac(&String::from_utf16_lossy(&serial[..end])))
                .flatten();
        }
        feature(handle, pad.pairing_feature(), buffer)
            .then(|| mac(buffer))
            .flatten()
    }

    /// Writes one output report, waiting at most [`WRITE_MS`] for it;
    /// `false` when it did not go out (the reader then notices a pad that
    /// went away on its own).
    fn write(handle: HANDLE, event: HANDLE, report: &[u8]) -> bool {
        // SAFETY: plain data; only the event is set.
        let mut overlapped: OVERLAPPED = unsafe { std::mem::zeroed() };
        overlapped.hEvent = event;
        let mut put = 0;
        // SAFETY: the report and `overlapped` outlive the write: every way
        // out below waits for it to end first.
        let started = unsafe {
            WriteFile(
                handle,
                report.as_ptr(),
                report.len() as u32,
                std::ptr::null_mut(),
                &mut overlapped,
            )
        };
        // SAFETY: plain query.
        if started == 0 && unsafe { GetLastError() } != ERROR_IO_PENDING {
            return false;
        }
        // SAFETY: the write started above.
        if unsafe { GetOverlappedResultEx(handle, &overlapped, &mut put, WRITE_MS, 0) } != 0 {
            return true;
        }
        // SAFETY: cancel the write and wait for it to end, so nothing reads
        // the report once we return.
        unsafe {
            CancelIoEx(handle, &overlapped);
            GetOverlappedResult(handle, &overlapped, &mut put, 1);
        }
        false
    }

    /// Opens the pads not open yet, each with a reader thread.
    fn scan() {
        if RELEASING.load(Ordering::Acquire) {
            return;
        }
        let paths = hid_paths();
        {
            let pads = lock();
            // A twin whose pad went away is opened again: over USB, say,
            // after the Bluetooth link dropped with the cable still in.
            TWINS
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .retain(|(path, mac)| {
                    paths.contains(path) && pads.iter().any(|pad| pad.mac == Some(*mac))
                });
        }
        for path in paths {
            if RELEASING.load(Ordering::Acquire) {
                return;
            }
            // Cheap filter before opening anything: Sony's vendor id is in
            // the path, as `vid_054c` (USB) or `vid&0002054c` (Bluetooth).
            let lower = String::from_utf16_lossy(&path).to_ascii_lowercase();
            if !lower.contains("054c") {
                continue;
            }
            if lock().iter().any(|pad| pad.path == path)
                || TWINS
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .iter()
                    .any(|(twin, _)| *twin == path)
            {
                continue;
            }
            let Some((handle, mut reports, pad, dongle)) = open(&path) else {
                continue;
            };
            // The Bluetooth HID service in the path; reports longer than USB's
            // 64 bytes are Bluetooth's too.
            let bluetooth = lower.contains("{00001124-") || reports.input.len() > 64;
            let link = Link {
                pad,
                dongle,
                bluetooth,
            };
            let name = pad.name();
            // A paired pad that is switched off can still be listed over
            // Bluetooth, and the DualShock 4 adapter without a pad: it does
            // not answer.
            if !full_reports(handle, pad, &mut reports.feature) {
                tracing::debug!(path = %lower, pad = name, "PlayStation pad listed but not answering");
                // SAFETY: just opened, nothing else has it.
                unsafe { CloseHandle(handle) };
                continue;
            }
            let mac = address(handle, pad, bluetooth, &mut reports.feature);
            static NEXT_ID: AtomicU64 = AtomicU64::new(0);
            let raw = handle as usize;
            let id = {
                let mut pads = lock();
                if RELEASING.load(Ordering::Acquire) {
                    None
                } else {
                    let twin = mac.is_some() && pads.iter().any(|pad| pad.mac == mac);
                    (!twin).then(|| {
                        let id = NEXT_ID.fetch_add(1, Ordering::Relaxed);
                        pads.push(Pad {
                            id,
                            handle: raw,
                            path: path.clone(),
                            mac,
                            state: None,
                            touch_pulse: None,
                            rumble: Motors::default(),
                            releasing: false,
                        });
                        id
                    })
                }
            };
            let Some(id) = id else {
                if !RELEASING.load(Ordering::Acquire) {
                    tracing::info!(path = %lower, pad = name, bluetooth, "PlayStation pad already open over the other transport");
                    if let Some(mac) = mac {
                        TWINS
                            .lock()
                            .unwrap_or_else(PoisonError::into_inner)
                            .push((path, mac));
                    }
                }
                // SAFETY: just opened, nothing else has it.
                unsafe { CloseHandle(handle) };
                continue;
            };
            tracing::info!(path = %lower, pad = name, bluetooth, "PlayStation pad connected");
            let was_connected = CONNECTED_NOW.swap(true, Ordering::AcqRel);
            sync_active_hooks();
            crate::haptics::on_playstation_connected();
            if !was_connected && enabled() {
                tracing::info!(
                    "PlayStation pad active: DualSense adaptive triggers, light bar, R2 notch, and PS5 rumble curve enabled"
                );
            }
            if let Err(error) = std::thread::Builder::new()
                .name("input: PlayStation pad".into())
                .spawn(move || read(raw as HANDLE, id, link, reports))
            {
                on_pad_disconnected(id);
                // SAFETY: just opened, and no reader has it.
                unsafe { CloseHandle(handle) };
                tracing::warn!(%error, "could not start a PlayStation pad reader");
            }
        }
        // If a paired-but-asleep Bluetooth pad was listed at startup without
        // answering, keep `CONNECTED_NOW` synced to actually open pads so Xbox
        // controllers keep their stock rumble curve while no PS pad is awake.
        let any_open = !lock().is_empty();
        if CONNECTED_NOW.swap(any_open, Ordering::AcqRel) != any_open {
            sync_active_hooks();
        }
    }

    /// What a reader needs to know about its pad.
    #[derive(Clone, Copy)]
    struct Link {
        pad: Sony,
        /// The DualShock 4 adapter, which reports while no pad is paired.
        dongle: bool,
        bluetooth: bool,
    }

    /// Reads reports until the pad goes away, then forgets it. Between
    /// reports it sends the pad the motor speeds the title asked for, when
    /// they changed: here rather than on the title's thread, which a write
    /// to a pad that went quiet would hold up.
    fn read(handle: HANDLE, id: u64, link: Link, mut reports: Reports) {
        let Link {
            pad: kind,
            dongle,
            bluetooth,
        } = link;
        // Sets the state (and optional touchpad pulse update), returning the
        // motor speeds the title wants.
        let set = |state: Option<PadState>, pulse: Option<Option<(u32, Instant)>>| {
            lock().iter_mut().find(|pad| pad.id == id).map(|pad| {
                pad.state = state;
                if let Some(pulse) = pulse {
                    pad.touch_pulse = pulse;
                }
                pad.rumble
            })
        };
        let mut touchpad = crate::touchpad::TouchpadTracker::new();
        let mut gyro = super::GyroFilter::default();
        // SAFETY: unnamed manual-reset events; no security attributes.
        let (event, wrote) = unsafe {
            (
                CreateEventW(std::ptr::null(), 1, 0, std::ptr::null()),
                CreateEventW(std::ptr::null(), 1, 0, std::ptr::null()),
            )
        };
        // The speeds and effects the pad was sent last (a new connection's
        // motors are still) and the ones the title wants.
        let mut sent = (0, 0);
        let mut request = Motors::default();
        let mut reader_rumble = haptics::ReaderRumble::default();
        // A pad keeps the last trigger effect it was sent (a run that ended,
        // or crashed, with one set leaves it stiff); as if one were set, so
        // the first report releases both triggers.
        let mut sent_triggers = Triggers {
            left: [0xFF; 11],
            right: [0xFF; 11],
        };
        let mut sent_lightbar: Option<[u8; 3]> = None;
        // Where a DualSense plays USB channels 1 and 2, or the sound that
        // comes over Bluetooth: the jack, the pad's own default, until a
        // report selects the speaker; and whether headphones are in a wired
        // one (from its input reports). What goes out over Bluetooth is for
        // the speaker alone.
        let mut sent_path = AudioPath::Jack;
        let mut headphones = false;
        let wired_dualsense = kind == Sony::DualSense && !bluetooth;
        let mut write_failed = false;
        let (mut not_before, mut pause) = (Instant::now(), AGAIN);
        // A DualSense on Bluetooth gets the haptic sounds as reports of their
        // own (no audio endpoint there), with the rumble mixed in.
        let bt = (kind == Sony::DualSense
            && bluetooth
            && reports.output >= bt_haptics::SPEAKER_REPORT_LEN
            && !wrote.is_null()
            && haptics::is_hooked())
        .then(|| Arc::new(BtShared { id: haptics::bt_id(), ..BtShared::default() }));
        let bt_thread = bt.as_ref().and_then(|shared| {
            let (shared, raw, len) = (shared.clone(), handle as usize, reports.output);
            std::thread::Builder::new()
                .name("input: DualSense over Bluetooth".into())
                .spawn(move || bt_haptics_writer(raw, len, &shared))
                .map_err(|error| tracing::warn!(%error, "could not start the haptics of a DualSense over Bluetooth"))
                .ok()
        });
        let bt = bt.filter(|_| bt_thread.is_some());
        // Whether the pad's reports leave the actuators to the stream now.
        let audio = || bt.as_deref().filter(|s| s.streams.load(Ordering::Acquire));
        let mut sent_audio = false;
        // Clear any leftover adaptive-trigger resistance from a previous
        // session before the title sets new effects.
        release_adaptive_triggers(handle, wrote, kind, bluetooth, reports.output, audio());
        let why = 'pad: loop {
            if RELEASING.load(Ordering::Acquire) {
                break 'pad "exiting";
            }
            if event.is_null() {
                break 'pad "no event";
            }
            // A wired DualSense whose actuators the haptics' player drives
            // gets the rumble from it, mixed with the haptics (as the PS5
            // does); its motors over HID stay still.
            let wanted = reader_rumble.motors(wired_dualsense, request.speeds());
            let wanted_triggers = triggers();
            // A DualSense's light bar is off until something sets a colour,
            // as on the PS5; a DualShock 4 keeps its own.
            let lightbar = if kind == Sony::DualSense { shown_lightbar() } else { lightbar() };
            let need_lightbar = lightbar.is_some() && lightbar != sent_lightbar;
            let streaming = audio();
            if let Some(shared) = &bt {
                shared.rumble.store(u32::from(wanted.0) << 16 | u32::from(wanted.1), Ordering::Relaxed);
            }
            // While the stream over Bluetooth plays the rumble, a new speed
            // needs no report.
            let need_motors = wanted != sent && streaming.is_none();
            let plays = streaming.is_some() || wired_dualsense && haptics::plays();
            let wanted_path = audio_path(plays && pad_speaker::live(), headphones);
            if (need_motors
                || wanted_triggers != sent_triggers
                || need_lightbar
                || wanted_path != sent_path
                || streaming.is_some() != sent_audio)
                && reports.output > 0
                && !wrote.is_null()
                && Instant::now() >= not_before
            {
                let outgoing_triggers = resolve_trigger_transition(sent_triggers, wanted_triggers);
                let mut report = rumble_report_with_lightbar(
                    kind,
                    bluetooth,
                    reports.output,
                    wanted.0,
                    wanted.1,
                    outgoing_triggers,
                    lightbar,
                );
                if let Some(shared) = streaming {
                    bt_haptics::for_audio_haptics(&mut report, shared.next_seq());
                }
                if wanted_path != sent_path {
                    with_audio_path(&mut report, kind, bluetooth, wanted_path);
                }
                if write(handle, wrote, &report) {
                    if wanted_path != sent_path {
                        tracing::debug!(to = ?wanted_path, headphones, "a DualSense's sound");
                    }
                    (sent, sent_triggers, sent_lightbar) = (wanted, wanted_triggers, lightbar);
                    (sent_path, sent_audio) = (wanted_path, streaming.is_some());
                    pause = AGAIN;
                } else {
                    not_before = Instant::now() + pause;
                    pause = (pause * 2).min(Duration::from_secs(1));
                    if !write_failed && !RELEASING.load(Ordering::Acquire) {
                        write_failed = true;
                        tracing::info!(
                            pad = kind.name(),
                            bluetooth,
                            "a PlayStation pad rumble report did not go out"
                        );
                    }
                }
            }
            if RELEASING.load(Ordering::Acquire) {
                break 'pad "exiting";
            }
            // SAFETY: plain data; only the event is set.
            let mut overlapped: OVERLAPPED = unsafe { std::mem::zeroed() };
            overlapped.hEvent = event;
            let mut got = 0;
            // SAFETY: the buffer and `overlapped` outlive the read: every way
            // out below waits for it to end first.
            let started = unsafe {
                ReadFile(
                    handle,
                    reports.input.as_mut_ptr(),
                    reports.input.len() as u32,
                    std::ptr::null_mut(),
                    &mut overlapped,
                )
            };
            // SAFETY: plain query.
            if started == 0 && unsafe { GetLastError() } != ERROR_IO_PENDING {
                break 'pad if RELEASING.load(Ordering::Acquire) {
                    "exiting"
                } else {
                    "read failed"
                };
            }
            loop {
                // SAFETY: the read started above.
                let done =
                    unsafe { GetOverlappedResultEx(handle, &overlapped, &mut got, QUIET_MS, 0) };
                if done != 0 {
                    if got == 0 {
                        break 'pad "read nothing";
                    }
                    break;
                }
                // SAFETY: plain query.
                if unsafe { GetLastError() } != WAIT_TIMEOUT {
                    break 'pad if RELEASING.load(Ordering::Acquire) {
                        "exiting"
                    } else {
                        "read failed"
                    };
                }
                if RELEASING.load(Ordering::Acquire) {
                    // SAFETY: cancel the read and wait for it to end before leaving.
                    unsafe {
                        CancelIoEx(handle, &overlapped);
                        GetOverlappedResult(handle, &overlapped, &mut got, 1);
                    }
                    break 'pad "exiting";
                }
                // Silent: whatever was held is not held any more, and the
                // pad may be gone without the read failing.
                touchpad.reset();
                set(None, Some(None));
                if !full_reports(handle, kind, &mut reports.feature) {
                    // SAFETY: cancel the read and wait for it to end, so
                    // nothing writes into the input buffer once we return.
                    unsafe {
                        CancelIoEx(handle, &overlapped);
                        GetOverlappedResult(handle, &overlapped, &mut got, 1);
                    }
                    break 'pad "not answering";
                }
            }
            let report = &reports.input[..got as usize];
            if let Some(shared) = &bt {
                shared.inputs.fetch_add(1, Ordering::Relaxed);
            }
            if wired_dualsense {
                headphones = headphones_in(kind, report, bluetooth);
            }
            // The adapter without a pad: nothing held, and no pad listed.
            let mut pulse_update: Option<Option<(u32, Instant)>> = None;
            let state = if dongle && dongle_empty(report) {
                touchpad.reset();
                pulse_update = Some(None);
                Some(None)
            } else {
                parse(kind, report, bluetooth).map(|mut state| {
                    let (create_held, click_held) = raw_clicks(kind, report, bluetooth);
                    let touchpad_mode = crate::touchpad::mode();
                    if touchpad_mode != crate::touchpad::TouchpadMode::Off {
                        let packets =
                            crate::touchpad::parse_report(kind, report, bluetooth);
                        let now = Instant::now();
                        let out = touchpad.update(
                            touchpad_mode,
                            &packets,
                            click_held,
                            crate::mouselook::map_active(),
                            crate::held_out(),
                            now,
                        );
                        if out.click_as_menu {
                            apply_split_click(&mut state, create_held);
                        }
                        if crate::frame::focused() {
                            crate::menumouse::on_fingers(out.map_pan, out.map_zoom);
                        }
                        if out.clear_pulse {
                            pulse_update = Some(None);
                        }
                        if out.pulse_buttons != 0 {
                            pulse_update = Some(Some((
                                out.pulse_buttons,
                                now + crate::touchpad::PULSE_DURATION,
                            )));
                        }
                    }
                    if kind == Sony::DualSense {
                        state.buttons = create_as_on_ps5(state.buttons, create_held, click_held);
                        if crate::gyro_aim_enabled()
                            && crate::frame::focused()
                            && !crate::held_out()
                            && state.left_trigger > 0.25
                            && !crate::in_vehicle()
                        {
                            if let Some(g) = super::parse_dualsense_gyro(kind, report, bluetooth) {
                                let (dyaw, dpitch) = gyro.step(g, Instant::now(), crate::gyro_sensitivity());
                                if dyaw != 0.0 || dpitch != 0.0 {
                                    crate::mouselook::add_gyro_delta(dyaw, dpitch);
                                }
                            }
                        } else {
                            gyro.reset();
                        }
                    }
                    Some(state)
                })
            };
            if let Some(state) = state
                && let Some(asked) = set(state, pulse_update)
            {
                request = asked;
            }
        };
        // The haptics' writer stops before the last reports, and before the
        // handle it writes to closes.
        let streamed = audio().is_some();
        if let Some(shared) = &bt {
            shared.stop.store(true, Ordering::Release);
        }
        if let Some(thread) = bt_thread {
            let _ = thread.join();
        }
        let last_audio = bt.as_deref().filter(|_| streamed);
        if RELEASING.load(Ordering::Acquire) {
            if let Some(pad) = lock().iter_mut().find(|pad| pad.id == id) {
                pad.releasing = true;
            }
            if reports.output > 0 && !wrote.is_null() {
                let mut report =
                    release_report(kind, bluetooth, reports.output, sent_lightbar.is_some());
                if let Some(shared) = last_audio {
                    bt_haptics::for_audio_haptics(&mut report, shared.next_seq());
                }
                // Leave the pad as it was found: its jack.
                if sent_path != AudioPath::Jack {
                    with_audio_path(&mut report, kind, bluetooth, AudioPath::Jack);
                }
                let _ = write(handle, wrote, &report);
            }
        }
        tracing::info!(
            why,
            pad = kind.name(),
            bluetooth,
            "PlayStation pad disconnected"
        );
        // Release adaptive triggers before closing the HID handle so resistance
        // does not stick until the pad is power-cycled.
        release_adaptive_triggers(handle, wrote, kind, bluetooth, reports.output, last_audio);
        on_pad_disconnected(id);
        // SAFETY: ours, and nothing uses them any more.
        unsafe {
            for event in [event, wrote] {
                if !event.is_null() {
                    CloseHandle(event);
                }
            }
            CloseHandle(handle);
        }
    }

    /// Writes DualSense `effect_off` (mode `0x05`) on both triggers. No-op for
    /// DualShock 4 or when output reports / write event are unavailable.
    /// `audio`: the pad's haptics over Bluetooth, while they play (the
    /// report then leaves the actuators to them).
    fn release_adaptive_triggers(
        handle: HANDLE,
        wrote: HANDLE,
        kind: Sony,
        bluetooth: bool,
        output_len: usize,
        audio: Option<&BtShared>,
    ) {
        if kind != Sony::DualSense || output_len == 0 || wrote.is_null() {
            return;
        }
        let off = Triggers {
            left: effect_off(),
            right: effect_off(),
        };
        let mut report = rumble_report_with_lightbar(kind, bluetooth, output_len, 0, 0, off, None);
        if let Some(shared) = audio {
            bt_haptics::for_audio_haptics(&mut report, shared.next_seq());
        }
        if !write(handle, wrote, &report) {
            tracing::debug!(
                pad = kind.name(),
                bluetooth,
                "DualSense adaptive-trigger release report did not go out"
            );
        }
    }

    /// The pad at `path` opened for reading and writing, which pad it is and
    /// whether it is the DualShock 4 adapter; `None` when it is something
    /// else or cannot be opened.
    fn open(path: &[u16]) -> Option<(HANDLE, Reports, Sony, bool)> {
        let mut name = path.to_vec();
        name.push(0);
        // SAFETY: a terminated path; no security attributes or template.
        let handle = unsafe {
            CreateFileW(
                name.as_ptr(),
                GENERIC_READ | GENERIC_WRITE,
                FILE_SHARE_READ | FILE_SHARE_WRITE,
                std::ptr::null(),
                OPEN_EXISTING,
                FILE_FLAG_OVERLAPPED,
                std::ptr::null_mut(),
            )
        };
        if handle == INVALID_HANDLE_VALUE {
            return None;
        }
        let mut attributes = HIDD_ATTRIBUTES {
            Size: size_of::<HIDD_ATTRIBUTES>() as u32,
            ..Default::default()
        };
        // SAFETY: an open device and room for its attributes.
        let ours = unsafe { HidD_GetAttributes(handle, &mut attributes) }
            .then(|| Sony::of(attributes.VendorID, attributes.ProductID))
            .flatten();
        if let Some(pad) = ours
            && let Some(reports) = Reports::for_device(handle)
        {
            let dongle = attributes.VendorID == SONY && attributes.ProductID == DONGLE;
            return Some((handle, reports, pad, dongle));
        }
        // SAFETY: just opened.
        unsafe { CloseHandle(handle) };
        None
    }

    /// The device paths of the HID devices present, without terminators.
    pub(super) fn hid_paths() -> Vec<Vec<u16>> {
        let mut paths = Vec::new();
        // SAFETY: plain queries into buffers we own; the list is destroyed
        // before returning.
        unsafe {
            let mut guid = std::mem::zeroed();
            HidD_GetHidGuid(&mut guid);
            let set = SetupDiGetClassDevsW(
                &guid,
                std::ptr::null(),
                std::ptr::null_mut(),
                DIGCF_PRESENT | DIGCF_DEVICEINTERFACE,
            );
            if set == INVALID_HANDLE_VALUE as isize {
                return paths;
            }
            for index in 0.. {
                let mut interface = SP_DEVICE_INTERFACE_DATA {
                    cbSize: size_of::<SP_DEVICE_INTERFACE_DATA>() as u32,
                    ..std::mem::zeroed()
                };
                if SetupDiEnumDeviceInterfaces(set, std::ptr::null(), &guid, index, &mut interface)
                    == 0
                {
                    break;
                }
                let mut size = 0;
                SetupDiGetDeviceInterfaceDetailW(
                    set,
                    &interface,
                    std::ptr::null_mut(),
                    0,
                    &mut size,
                    std::ptr::null_mut(),
                );
                if size == 0 {
                    continue;
                }
                // u64s keep the detail's alignment.
                let mut buffer = vec![0u64; (size as usize).div_ceil(8)];
                let detail = buffer
                    .as_mut_ptr()
                    .cast::<SP_DEVICE_INTERFACE_DETAIL_DATA_W>();
                (*detail).cbSize = size_of::<SP_DEVICE_INTERFACE_DETAIL_DATA_W>() as u32;
                if SetupDiGetDeviceInterfaceDetailW(
                    set,
                    &interface,
                    detail,
                    size,
                    std::ptr::null_mut(),
                    std::ptr::null_mut(),
                ) == 0
                {
                    continue;
                }
                let start = std::ptr::addr_of!((*detail).DevicePath).cast::<u16>();
                let room = (size as usize
                    - std::mem::offset_of!(SP_DEVICE_INTERFACE_DETAIL_DATA_W, DevicePath))
                    / 2;
                let wide = std::slice::from_raw_parts(start, room);
                let end = wide.iter().position(|&c| c == 0).unwrap_or(room);
                paths.push(wide[..end].to_vec());
            }
            SetupDiDestroyDeviceInfoList(set);
        }
        paths
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_playstation_pad_is_found_by_its_device_path() {
        use super::{Sony, in_path};
        let usb = r"\\?\HID#VID_054C&PID_0CE6&MI_03#8&1a2b3c&0&0000#{4d1e55b2-f16f-11cf-88cb-001111000030}";
        let bluetooth = concat!(
            r"\\?\hid#{00001124-0000-1000-8000-00805f9b34fb}_vid&0002054c_pid&0ce6",
            "#9&2b3c4d&0&0000#{4d1e55b2-f16f-11cf-88cb-001111000030}",
        );
        let edge = r"\\?\HID#VID_054C&PID_0DF2#7&aa&0&0000#{4d1e55b2-f16f-11cf-88cb-001111000030}";
        let ds4 = r"\\?\HID#VID_054C&PID_09CC#7&bb&0&0000#{4d1e55b2-f16f-11cf-88cb-001111000030}";
        let xbox = r"\\?\HID#VID_045E&PID_0B13&IG_00#7&cc&0&0000#{4d1e55b2-f16f-11cf-88cb-001111000030}";
        let sony_other = r"\\?\HID#VID_054C&PID_1234#7&dd&0&0000#{4d1e55b2-f16f-11cf-88cb-001111000030}";
        assert_eq!(in_path(usb), Some(Sony::DualSense));
        assert_eq!(in_path(bluetooth), Some(Sony::DualSense));
        assert_eq!(in_path(edge), Some(Sony::DualSense));
        assert_eq!(in_path(ds4), Some(Sony::DualShock4));
        assert_eq!(in_path(xbox), None);
        assert_eq!(in_path(sony_other), None);
        // Sony headphones share the vendor id: not a pad.
        let headphones = r"\\?\hid#{0000111e-0000-1000-8000-00805f9b34fb}_vid&0002054c_pid&0d58#a&2&0&0000#{4d1e55b2-f16f-11cf-88cb-001111000030}";
        assert_eq!(in_path(headphones), None);
        assert_eq!(in_path("no ids here"), None);
    }

    use super::*;

    #[test]
    fn the_speaker_path_report_selects_the_pad_speaker_like_linux() {
        let mut r = release_report(Sony::DualSense, false, 48, false);
        let before = r.clone();
        with_audio_path(&mut r, Sony::DualSense, false, AudioPath::Speaker);
        // valid_flag0: audio control (0x80) and speaker volume (0x20), on
        // top of what the report already carried.
        assert_eq!(r[1], before[1] | 0x80 | 0x20);
        assert_eq!(r[1 + 5], 0x64, "speaker volume");
        assert_eq!(r[1 + 7], 0x30, "audio_control: output path 3");
        // valid_flag1: audio_control2, with the speaker preamp at 2.
        assert_eq!(r[2], before[2] | 0x80);
        assert_eq!(r[1 + 37], 0x02);
        // Motors and trigger effects untouched.
        assert_eq!(&r[3..5], &before[3..5]);
        assert_eq!(&r[11..33], &before[11..33]);
    }

    #[test]
    fn the_jack_path_report_puts_the_pad_back_to_its_default() {
        let mut back = release_report(Sony::DualSense, false, 48, false);
        with_audio_path(&mut back, Sony::DualSense, false, AudioPath::Jack);
        assert_eq!(back[1] & 0x80, 0x80, "audio control applied");
        assert_eq!(back[1] & 0x20, 0, "speaker volume not touched");
        assert_eq!(back[1 + 7], 0, "audio_control: output path 0");
        assert_eq!(back[2] & 0x80, 0);
    }

    #[test]
    fn only_a_dualsense_report_gets_an_audio_path() {
        for (pad, bluetooth, length) in [
            (Sony::DualShock4, false, 32),
            (Sony::DualShock4, true, 547),
        ] {
            let before = release_report(pad, bluetooth, length, false);
            let mut r = before.clone();
            with_audio_path(&mut r, pad, bluetooth, AudioPath::Speaker);
            assert_eq!(r, before, "{pad:?} bluetooth={bluetooth}");
        }
        // A USB report too short to carry audio_control2 is left alone.
        let mut short = vec![0x02; 32];
        with_audio_path(&mut short, Sony::DualSense, false, AudioPath::Speaker);
        assert_eq!(short, vec![0x02; 32]);
        // Over Bluetooth: by the report's own kind, and with its CRC.
        let before = rumble_report_with_lightbar(Sony::DualSense, true, 547, 9, 9, Triggers::default(), Some([1, 2, 3]));
        for (path, volume, control) in [(AudioPath::Speaker, 0x64, 0x38), (AudioPath::Jack, 0, 0)] {
            let mut r = before.clone();
            with_audio_path(&mut r, Sony::DualSense, false, path);
            assert_eq!(r, before);
            with_audio_path(&mut r, Sony::DualSense, true, path);
            let mut want = before.clone();
            want[3] |= if path == AudioPath::Speaker { 0xA0 } else { 0x80 };
            (want[8], want[10]) = (volume, control);
            let crc = crc32(&[&[0xA2], &want[..74]]);
            want[74..78].copy_from_slice(&crc.to_le_bytes());
            assert_eq!(r, want, "{path:?}");
        }
    }

    #[test]
    fn headphones_in_the_pad_keep_its_jack() {
        let mut usb = vec![0u8; 64];
        usb[0] = 0x01;
        assert!(!headphones_in(Sony::DualSense, &usb, false));
        usb[54] = 0x01;
        assert!(headphones_in(Sony::DualSense, &usb, false));
        let mut bt = vec![0u8; 78];
        bt[0] = 0x31;
        bt[55] = 0x03;
        assert!(headphones_in(Sony::DualSense, &bt, true));
        // Not a DualSense status: never headphones.
        assert!(!headphones_in(Sony::DualShock4, &usb, false));
        assert!(!headphones_in(Sony::DualSense, &usb[..40], false));

        assert_eq!(audio_path(true, false), AudioPath::Speaker);
        assert_eq!(audio_path(true, true), AudioPath::Jack);
        assert_eq!(audio_path(false, false), AudioPath::Jack);
    }

    /// What the player chooses on the panel counts at once, and before the environment's word; without a choice that counts again.
    #[test]
    fn the_players_choices_go_first() {
        use crate::ps5_trigger::Intensity;
        if !crate::alone(concat!(module_path!(), "::the_players_choices_go_first"), &[("LARP_DS_TRIGGERS", &"0"), ("LARP_DS_TRIGGER_STRENGTH", &"weak"), ("LARP_DS_LIGHTBAR", &"amber")]) {
            return;
        }
        assert_eq!((enabled(), trigger_intensity(), lightbar()), (false, Intensity::Weak, Some(title_presets::LIGHTBAR_AMBER)));
        assert!(hooks_enabled(), "they are there for the panel");
        choose_triggers(Some(Some(true)));
        assert!(enabled());
        choose_triggers(Some(None));
        assert!(!enabled(), "no pad is connected");
        CONNECTED_NOW.store(true, Ordering::Release);
        assert!(enabled());
        for strength in [Intensity::Strong, Intensity::Medium, Intensity::Weak, Intensity::Off] {
            choose_strength(Some(strength));
            assert_eq!((trigger_intensity(), Intensity::from_raw(strength as u8)), (strength, strength));
        }
        *HOOKED.lock().unwrap() = Triggers { left: zone_effect(0x21, 7, 0), right: [0; 11] };
        assert_eq!(triggers(), Triggers::default(), "strength: off");
        choose_strength(Some(Intensity::Strong));
        assert_ne!(triggers(), Triggers::default());
        choose_triggers(Some(Some(false)));
        assert_eq!((triggers(), lock_triggers(&HOOKED)), (Triggers::default(), Triggers::default()), "and none is left for later");

        choose_lightbar(Some(None));
        assert_eq!((lightbar(), shown_lightbar()), (None, Some([0, 0, 0])), "the game has not asked for any");
        choose_lightbar(Some(Some([1, 2, 3])));
        assert_eq!(shown_lightbar(), Some([1, 2, 3]));
        choose_lightbar(Some(None));
        assert_eq!(lightbar(), Some(LIGHTBAR_DEFAULT), "not the colour the player just gave up");
        *TITLE_LIGHTBAR.lock().unwrap() = Some([4, 5, 6]);
        assert_eq!(lightbar(), Some([4, 5, 6]));

        choose_triggers(None);
        choose_strength(None);
        choose_lightbar(None);
        assert_eq!((enabled(), trigger_intensity(), lightbar()), (false, Intensity::Weak, Some(title_presets::LIGHTBAR_AMBER)));
    }

    #[test]
    fn the_pairing_report_holds_the_address() {
        let mut pairing = [0u8; 20];
        pairing[0] = 0x09;
        pairing[1..7].copy_from_slice(&[1, 2, 3, 4, 5, 6]);
        assert_eq!(mac(&pairing), Some([1, 2, 3, 4, 5, 6]));
        // a pad that answered with nothing cannot be told apart
        assert_eq!(mac(&[0x09; 1]), None);
        assert_eq!(mac(&[0x09, 0, 0, 0, 0, 0, 0]), None);
    }

    #[test]
    fn a_usb_report_reads_as_a_pad() {
        let mut report = [0u8; 64];
        report[0] = 0x01;
        report[1..5].copy_from_slice(&[0, 255, 128, 128]); // left stick: left, down
        report[5] = 255; // L2
        report[8] = 0x20 | 2; // cross, D-pad right
        report[9] = 0x20 | 0x01; // options, L1
        let pad = parse(Sony::DualSense, &report, false).unwrap();
        assert_eq!(pad.buttons, A | RIGHT | MENU | LEFT_SHOULDER);
        assert_eq!(
            (pad.left_x, pad.left_y, pad.left_trigger),
            (-1.0, -1.0, 1.0)
        );
        assert!(pad.right_x.abs() < 0.01 && pad.right_y.abs() < 0.01);
    }

    #[test]
    fn bluetooth_reports_read_one_byte_further_in() {
        let mut report = [0u8; 78];
        report[0] = 0x31;
        report[2..6].copy_from_slice(&[128, 0, 255, 128]); // left up, right right
        report[7] = 255; // R2
        report[9] = 0x80 | 8; // triangle, D-pad centred
        let pad = parse(Sony::DualSense, &report, true).unwrap();
        assert_eq!(pad.buttons, Y);
        assert_eq!(
            (pad.left_y, pad.right_x, pad.right_trigger),
            (1.0, 1.0, 1.0)
        );
        // the same bytes over USB are not a pad report
        assert_eq!(parse(Sony::DualSense, &report, false), None);
    }

    #[test]
    fn the_short_bluetooth_report_reads_too() {
        let mut report = [0u8; 78];
        report[0] = 0x01;
        report[1..5].copy_from_slice(&[128; 4]);
        report[5] = 0x40 | 4; // circle, D-pad down
        report[7] = 0x02; // touchpad click
        report[8] = 128; // L2 halfway
        let pad = parse(Sony::DualSense, &report, true).unwrap();
        assert_eq!(pad.buttons, B | DOWN | VIEW);
        assert!((pad.left_trigger - 0.5).abs() < 0.01);
    }

    // Ported from VIscosity's hid.rs tests (commit d8db7a0), adapted to
    // this reader: sticks centre at 127.5 here, so 128 reads as nearly 0.

    /// A DualSense USB report: sticks, triggers, counter, three button
    /// bytes, the rest zero.
    fn dualsense_usb(sticks: [u8; 4], triggers: [u8; 2], buttons: [u8; 3]) -> Vec<u8> {
        let mut r = vec![0u8; 64];
        r[0] = 0x01;
        r[1..5].copy_from_slice(&sticks);
        r[5..7].copy_from_slice(&triggers);
        r[8..11].copy_from_slice(&buttons);
        r
    }

    fn at_rest(v: f32) -> bool {
        v.abs() < 0.01
    }

    #[test]
    fn a_dualsense_on_usb_reads_as_a_console_pad() {
        // Cross, R1, Options, D-pad down-left; left stick fully up and
        // left, right stick at rest, L2 full.
        let r = dualsense_usb([0, 0, 128, 128], [255, 0], [0x20 | 5, 0x02 | 0x20, 0]);
        let pad = parse(Sony::DualSense, &r, false).unwrap();
        assert_eq!(pad.buttons, A | RIGHT_SHOULDER | MENU | DOWN | LEFT);
        assert_eq!((pad.left_x, pad.left_y), (-1.0, 1.0));
        assert!(at_rest(pad.right_x) && at_rest(pad.right_y));
        assert_eq!((pad.left_trigger, pad.right_trigger), (1.0, 0.0));
    }

    #[test]
    fn a_dualsense_on_bluetooth_reads_in_both_report_forms() {
        // The full report: the USB layout one byte later.
        let usb = dualsense_usb([255, 255, 0, 255], [0, 128], [0x80 | 8, 0x40, 0x02]);
        let mut full = vec![0x31, 0x00];
        full.extend(&usb[1..]);
        full.resize(78, 0);
        let pad = parse(Sony::DualSense, &full, true).unwrap();
        assert_eq!(pad, parse(Sony::DualSense, &usb, false).unwrap());
        assert_eq!(pad.buttons, Y | LEFT_STICK | VIEW);
        assert_eq!(
            (pad.left_x, pad.left_y, pad.right_x, pad.right_y),
            (1.0, -1.0, -1.0, -1.0)
        );
        // The short report before the full ones are asked for: buttons
        // before triggers.
        let short = [0x01, 128, 128, 128, 128, 0x10, 0x01, 0, 0, 255];
        let pad = parse(Sony::DualSense, &short, true).unwrap();
        assert_eq!(pad.buttons, X | UP | LEFT_SHOULDER);
        assert_eq!(pad.right_trigger, 1.0);
    }

    #[test]
    fn a_dualshock_4_reads_on_usb_and_bluetooth() {
        let mut usb = vec![0u8; 64];
        usb[0] = 0x01;
        usb[1..5].copy_from_slice(&[128, 128, 255, 0]);
        usb[5] = 0x40 | 2; // circle, D-pad right
        usb[6] = 0x10 | 0x80; // share, R3
        usb[7] = 0x02; // touchpad click
        usb[8] = 0;
        usb[9] = 255;
        let pad = parse(Sony::DualShock4, &usb, false).unwrap();
        assert_eq!(pad.buttons, B | RIGHT | VIEW | RIGHT_STICK);
        assert_eq!(
            (pad.right_x, pad.right_y, pad.right_trigger),
            (1.0, 1.0, 1.0)
        );
        assert!(at_rest(pad.left_x) && at_rest(pad.left_y) && pad.left_trigger == 0.0);
        // The same 0x01 report on Bluetooth, before the full ones: the 10
        // bytes the pad sends then.
        assert_eq!(parse(Sony::DualShock4, &usb[..10], true), Some(pad));
        // The full Bluetooth report: two bytes further in.
        let mut bt = vec![0x11, 0xC0, 0x00];
        bt.extend(&usb[1..]);
        bt.resize(547, 0);
        assert_eq!(parse(Sony::DualShock4, &bt, true), Some(pad));
        // Reports that are not input state, or too short.
        assert_eq!(parse(Sony::DualShock4, &[0x05, 0, 0], false), None);
        assert_eq!(parse(Sony::DualShock4, &usb[..9], false), None);
        assert_eq!(parse(Sony::DualSense, &[], false), None);
        // A DualShock 4 report is not a DualSense's, nor the other way.
        assert_eq!(parse(Sony::DualSense, &bt, true), None);
        assert_eq!(parse(Sony::DualShock4, &[0x31; 78], true), None);
    }

    #[test]
    fn the_adapter_without_a_pad_reads_as_no_pad() {
        let mut report = [0u8; 64];
        report[0] = 0x01;
        assert!(!dongle_empty(&report));
        report[31] = 0x04;
        assert!(dongle_empty(&report));
        // only the 64-byte USB report says so
        assert!(!dongle_empty(&report[..32]));
    }

    #[test]
    fn a_bluetooth_serial_number_holds_the_address_last_byte_first() {
        let pairing = Some([0x56, 0x34, 0x12, 0xEF, 0xCD, 0xAB]);
        assert_eq!(serial_mac("abcdef123456"), pairing);
        assert_eq!(serial_mac("AB:CD:EF:12:34:56"), pairing);
        assert_eq!(serial_mac("ab-cd-ef-12-34-56"), pairing);
        assert_eq!(serial_mac("000000000000"), None);
        assert_eq!(serial_mac("abcdef12345"), None);
        assert_eq!(serial_mac("abcdef1234567"), None);
        assert_eq!(serial_mac("Wireless Controller"), None);
        assert_eq!(serial_mac(""), None);
    }

    #[test]
    fn the_crc_is_ieee_crc_32() {
        assert_eq!(crc32(&[b"1234", b"56789"]), 0xCBF4_3926);
    }

    /// A DualSense report turns on rumble emulation, and with it switches off
    /// the audio haptics, only while a motor runs (as SDL does): a report for
    /// the triggers or the light bar with still motors leaves the audio
    /// haptics playing.
    #[test]
    fn still_motors_leave_the_audio_haptics_on() {
        let still = rumble_report(Sony::DualSense, false, 48, 0, 0, Triggers::default());
        assert_eq!(still[1] & 0x03, 0, "no rumble emulation, audio haptics on");
        let still_bt = rumble_report(Sony::DualSense, true, 78, 0, 0, Triggers::default());
        assert_eq!(still_bt[3] & 0x03, 0);
        let running = rumble_report(Sony::DualSense, false, 48, 0x4000, 0, Triggers::default());
        assert_eq!(running[1] & 0x03, 0x03);
        // A DualShock 4 has no audio haptics: its motor flag stays.
        let ds4 = rumble_report(Sony::DualShock4, false, 32, 0, 0, Triggers::default());
        assert_eq!(ds4[1] & 0x01, 0x01);
    }

    /// A DualSense's Create held alone does nothing in the game, as on the
    /// PS5; the touchpad's click stays `VIEW` (the map).
    #[test]
    fn create_alone_does_nothing_and_the_click_stays_view() {
        assert_eq!(create_as_on_ps5(VIEW | A, true, false), A, "Create alone: nothing");
        assert_eq!(create_as_on_ps5(VIEW, true, true), VIEW, "the click held too: View");
        let shoulders = LEFT_SHOULDER | RIGHT_SHOULDER;
        for chord in [VIEW | MENU, VIEW | shoulders] {
            assert_eq!(create_as_on_ps5(chord, true, false), chord, "it opens our settings");
        }
        assert_eq!(create_as_on_ps5(VIEW | LEFT_SHOULDER, true, false), LEFT_SHOULDER);
        assert_eq!(create_as_on_ps5(VIEW, false, true), VIEW, "the click: View (the map)");
        assert_eq!(create_as_on_ps5(A, false, false), A);
    }

    /// A light bar colour goes out with the middle player LED only, as on
    /// the PS5; the idle light bar (nothing set) is off, not Windows' blue.
    #[test]
    fn the_light_bar_goes_out_with_the_player_one_led() {
        let with = |bluetooth, length, colour| rumble_report_with_lightbar(Sony::DualSense, bluetooth, length, 0, 0, Triggers::default(), Some(colour));
        let usb = with(false, 48, [0, 0, 0]);
        assert_eq!(usb[2] & (0x04 | 0x10), 0x04 | 0x10, "light bar and player LEDs");
        assert_eq!(usb[1 + 43], PLAYER_ONE_LED);
        assert_eq!(&usb[1 + 44..1 + 47], &[0, 0, 0], "off");
        let bt = with(true, 78, [0xFF, 0, 0]);
        assert_eq!(bt[4] & 0x10, 0x10);
        assert_eq!(bt[3 + 43], PLAYER_ONE_LED);
        assert_eq!(&bt[3 + 44..3 + 47], &[0xFF, 0, 0]);
        // Exit puts the PS5 build's blue back, with the same LED.
        let reset = release_report(Sony::DualSense, false, 48, true);
        assert_eq!(reset[1 + 43], PLAYER_ONE_LED);
        assert_eq!(&reset[1 + 44..1 + 47], &LIGHTBAR_DEFAULT);
        // Nothing set: no colour in the report.
        let none = rumble_report(Sony::DualSense, false, 48, 0, 0, Triggers::default());
        assert_eq!(none[2] & (0x04 | 0x10), 0);
    }

    #[test]
    fn dualsense_reports_set_full_motor_power() {
        let usb = rumble_report(Sony::DualSense, false, 48, 0, 0, Triggers::default());
        assert_eq!(usb[2] & 0x40, 0x40);
        assert_eq!(usb[37], 0);
        let bt = rumble_report(Sony::DualSense, true, 78, 0, 0, Triggers::default());
        assert_eq!(bt[4] & 0x40, 0x40);
        assert_eq!(bt[39], 0);
        let crc = crc32(&[&[0xA2], &bt[..74]]);
        assert_eq!(&bt[74..78], &crc.to_le_bytes());
        // DualShock 4 reports carry no such field.
        let ds4 = rumble_report(Sony::DualShock4, false, 32, 0, 0, Triggers::default());
        assert!(ds4.iter().skip(1).all(|&b| b == 0 || b == 0x01));
    }

    #[test]
    fn rumble_reports_put_the_motors_where_sony_reads_them() {
        let r = rumble_report(Sony::DualSense, false, 48, 0xFF00, 0x8000, Triggers::default());
        assert_eq!(r.len(), 48);
        assert_eq!(&r[..5], &[0x02, 0x03, 0x40, 0x80, 0xFF]); // 0x40: full motor power
        let r = rumble_report(Sony::DualShock4, false, 32, 0x1000, 0x2000, Triggers::default());
        assert_eq!(r.len(), 32);
        assert_eq!(&r[..6], &[0x05, 0x01, 0x00, 0x00, 0x20, 0x10]);
        // Over Bluetooth the CRC ends the 78-byte report however long the
        // write is.
        for pad in [Sony::DualSense, Sony::DualShock4] {
            for length in [78, 547] {
                let r = rumble_report(pad, true, length, 0xFFFF, 0, Triggers::default());
                assert_eq!(r.len(), length);
                let crc = crc32(&[&[0xA2], &r[..74]]);
                assert_eq!(&r[74..78], &crc.to_le_bytes());
                assert!(r[78..].iter().all(|&b| b == 0));
            }
        }
        let r = rumble_report(Sony::DualSense, true, 547, 0xFFFF, 0, Triggers::default());
        assert_eq!(&r[..7], &[0x31, 0x00, 0x10, 0x03, 0x40, 0x00, 0xFF]);
        let r = rumble_report(Sony::DualShock4, true, 547, 0xFFFF, 0, Triggers::default());
        assert_eq!(&r[..8], &[0x11, 0xC0, 0x00, 0x01, 0x00, 0x00, 0x00, 0xFF]);
    }

    #[test]
    fn dualsense_reports_carry_trigger_effects() {
        let triggers = Triggers {
            right: [0x06, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10],
            left: [0x03, 11, 12, 13, 14, 15, 16, 17, 18, 19, 20],
        };
        // Still motors: no rumble emulation, so the audio haptics play on.
        let r = rumble_report(Sony::DualSense, false, 48, 0, 0, triggers);
        assert_eq!(r[1], 0x04 | 0x08);
        assert_eq!(&r[11..22], &triggers.right);
        assert_eq!(&r[22..33], &triggers.left);

        // Bluetooth moves the shared part three bytes in, so the effects do
        // too.
        let r = rumble_report(Sony::DualSense, true, 547, 0, 0, triggers);
        assert_eq!(r[3], 0x04 | 0x08);
        assert_eq!(&r[13..24], &triggers.right);
        assert_eq!(&r[24..35], &triggers.left);

        // The DualShock 4 has no adaptive triggers; only the motors.
        let r = rumble_report(Sony::DualShock4, false, 32, 0, 0, triggers);
        assert_eq!(r[1], 0x01);
        assert!(r[2..].iter().all(|&b| b == 0));
    }

    #[test]
    fn title_presets_encode_multi_position_and_lightbar() {
        let pistol = title_presets::resistance([1, 1, 1, 1, 1, 1, 1, 1, 2, 1]);
        assert_eq!(pistol[0], 0x21);
        assert_eq!(&pistol[1..3], &[0xFF, 0x03]);
        // Zone 8 has strength 2 (encoded 1), others have strength 1 (encoded 0).
        let packed = u32::from_le_bytes(pistol[3..7].try_into().unwrap());
        assert_eq!((packed >> (3 * 8)) & 0x7, 1);
        assert_eq!((packed >> (3 * 7)) & 0x7, 0);

        let brake = title_presets::resistance(title_presets::VEH_BRAKE_HEAVY);
        assert_eq!(brake[0], 0x21);
        // Zones 0..=2 disabled (0), zones 3..=9 enabled -> 0b11_1111_1000 = 0x03F8.
        assert_eq!(&brake[1..3], &[0xF8, 0x03]);

        let usb = rumble_report_with_lightbar(
            Sony::DualSense,
            false,
            48,
            0,
            0,
            Triggers::default(),
            Some(title_presets::LIGHTBAR_MAGENTA),
        );
        assert_eq!(usb[2] & 0x04, 0x04);
        assert_eq!(&usb[45..48], &[0xF3, 0x30, 0xD9]);

        let bt = rumble_report_with_lightbar(
            Sony::DualSense,
            true,
            547,
            0,
            0,
            Triggers::default(),
            Some(title_presets::LIGHTBAR_RED),
        );
        assert_eq!(bt[4] & 0x04, 0x04);
        assert_eq!(&bt[47..50], &[0xFF, 0x00, 0x00]);
    }

    #[test]
    fn dualshock4_lightbar_report_sets_rgb_over_usb_and_bluetooth_and_resets_on_exit() {
        // USB report 0x05: flags at [1] (0x01 rumble | 0x02 LED = 0x03), RGB at [6..9].
        let usb = rumble_report_with_lightbar(
            Sony::DualShock4,
            false,
            32,
            0x8000,
            0x4000,
            Triggers::default(),
            Some(title_presets::LIGHTBAR_MAGENTA),
        );
        assert_eq!(usb[0], 0x05);
        assert_eq!(usb[1], 0x03);
        assert_eq!((usb[4], usb[5]), (0x40, 0x80));
        assert_eq!(&usb[6..9], &title_presets::LIGHTBAR_MAGENTA);

        // Bluetooth report 0x11: flags at [3] (0x03), RGB at [8..11], valid CRC-32 at [74..78].
        let bt = rumble_report_with_lightbar(
            Sony::DualShock4,
            true,
            547,
            0x2000,
            0x1000,
            Triggers::default(),
            Some(title_presets::LIGHTBAR_RED),
        );
        assert_eq!(bt[0], 0x11);
        assert_eq!(bt[1], 0xC0);
        assert_eq!(bt[3], 0x03);
        assert_eq!((bt[6], bt[7]), (0x10, 0x20));
        assert_eq!(&bt[8..11], &title_presets::LIGHTBAR_RED);
        let crc = crc32(&[&[0xA2], &bt[..74]]);
        assert_eq!(&bt[74..78], &crc.to_le_bytes());

        // Exit release with reset_lightbar = true restores default PlayStation blue.
        let reset_usb = release_report(Sony::DualShock4, false, 32, true);
        assert_eq!(reset_usb[1], 0x03);
        assert_eq!((reset_usb[4], reset_usb[5]), (0, 0));
        assert_eq!(&reset_usb[6..9], &LIGHTBAR_DEFAULT);

        // Without a lightbar colour, LED flag stays clear (0x01).
        let no_led = rumble_report(Sony::DualShock4, false, 32, 0x8000, 0, Triggers::default());
        assert_eq!(no_led[1], 0x01);
        assert_eq!(&no_led[6..9], &[0, 0, 0]);
    }

    #[test]
    fn sony_pads_are_known_by_vendor_and_product() {
        assert_eq!(Sony::of(0x054C, 0x0CE6), Some(Sony::DualSense));
        assert_eq!(Sony::of(0x054C, 0x0DF2), Some(Sony::DualSense));
        assert_eq!(Sony::of(0x054C, 0x05C4), Some(Sony::DualShock4));
        assert_eq!(Sony::of(0x054C, 0x09CC), Some(Sony::DualShock4));
        assert_eq!(Sony::of(0x054C, 0x0BA0), Some(Sony::DualShock4));
        assert_eq!(Sony::of(0x054C, 0x0268), None); // DualShock 3
        assert_eq!(Sony::of(0x045E, 0x0B12), None);
    }

    #[test]
    fn env_parsers_trim_cmd_trailing_spaces() {
        // Windows cmd `set VAR=0 && ...` leaves a trailing space on the value.
        assert_eq!(parse_trigger_setting(None), TriggerSetting::Auto);
        assert_eq!(parse_trigger_setting(Some("")), TriggerSetting::Auto);
        assert_eq!(parse_trigger_setting(Some("   ")), TriggerSetting::Auto);
        assert_eq!(parse_trigger_setting(Some("0")), TriggerSetting::Off);
        assert_eq!(parse_trigger_setting(Some("0 ")), TriggerSetting::Off);
        assert_eq!(parse_trigger_setting(Some(" off ")), TriggerSetting::Off);
        assert_eq!(parse_trigger_setting(Some("FALSE")), TriggerSetting::Off);
        assert_eq!(parse_trigger_setting(Some("1 ")), TriggerSetting::ForceOn);
        assert_eq!(parse_trigger_setting(Some(" true ")), TriggerSetting::ForceOn);
        assert_eq!(parse_trigger_setting(Some("2 ")), TriggerSetting::Test);
        assert_eq!(parse_trigger_setting(Some(" 3 ")), TriggerSetting::Demo);

        assert_eq!(parse_dualsense_mode(None), Mode::Auto);
        assert_eq!(parse_dualsense_mode(Some("0 ")), Mode::Off);
        assert_eq!(parse_dualsense_mode(Some(" off ")), Mode::Off);
        assert_eq!(parse_dualsense_mode(Some("1 ")), Mode::Both);
        assert_eq!(parse_dualsense_mode(Some(" Native ")), Mode::Native);
        assert_eq!(parse_dualsense_mode(Some("oops")), Mode::Auto);

    }

    #[test]
    fn exit_release_report_releases_both_triggers_and_stops_motors() {
        let usb = release_report(Sony::DualSense, false, 48, false);
        assert_eq!(usb[0], 0x02);
        assert_eq!(usb[1], 0x03 | 0x04 | 0x08);
        assert_eq!(usb[2] & 0x04, 0); // lightbar untouched
        assert_eq!((usb[3], usb[4]), (0, 0)); // motors off
        assert_eq!(&usb[11..22], &effect_off()); // R2 off (0x05)
        assert_eq!(&usb[22..33], &effect_off()); // L2 off (0x05)

        let bt = release_report(Sony::DualSense, true, 547, true);
        assert_eq!(bt[0], 0x31);
        assert_eq!(bt[3], 0x03 | 0x04 | 0x08);
        assert_eq!(bt[4] & 0x04, 0x04); // lightbar reset requested
        assert_eq!((bt[5], bt[6]), (0, 0));
        assert_eq!(&bt[13..24], &effect_off());
        assert_eq!(&bt[24..35], &effect_off());
        assert_eq!(&bt[47..50], &LIGHTBAR_DEFAULT);
        let crc = crc32(&[&[0xA2], &bt[..74]]);
        assert_eq!(&bt[74..78], &crc.to_le_bytes());

        let ds4 = release_report(Sony::DualShock4, false, 32, false);
        assert_eq!(&ds4[..6], &[0x05, 0x01, 0x00, 0x00, 0x00, 0x00]);
    }

    fn pads() -> Vec<(u64, PadState)> {
        let mut out = Vec::new();
        pads_into(&mut out);
        out
    }

    /// With a pad connected: sends the fixed test effect (feedback on the
    /// right trigger, a weapon stop on the left) for a few seconds. A pad that
    /// takes it is easy to tell from one that does not.
    #[test]
    #[ignore = "needs a pad: cargo test -p hustler-input connected_playstation_triggers -- --ignored --nocapture"]
    fn connected_playstation_triggers() {
        use std::time::{Duration, Instant};
        // The setting is read once, and nothing else has asked yet.
        // SAFETY: this test runs by itself; no other thread reads the environment.
        unsafe { std::env::set_var("LARP_DS_TRIGGERS", "2") };
        let found = Instant::now();
        while pads().is_empty() && found.elapsed() < Duration::from_secs(5) {
            std::thread::sleep(Duration::from_millis(100));
        }
        eprintln!("sending the fixed trigger effect for 8 seconds");
        std::thread::sleep(Duration::from_secs(8));
    }

    #[test]
    fn zero_strength_vibration_releases_trigger_off() {
        // Mode 0x26 with strength 0 must emit effect_off (0x05), not an
        // all-zones-enabled payload with force=0 (which DualSense latches stiff).
        let zero_vib = crate::ps5_trigger::encode(crate::ps5_trigger::Trigger::Vibration {
            position: 0,
            amplitude: 0,
            frequency: 40,
        });
        assert_eq!(zero_vib, effect_off());
        let active = Triggers {
            left: [0; 11],
            right: zone_effect(0x26, 4, 54),
        };
        let released = resolve_trigger_transition(active, Triggers::default());
        assert_eq!(released.right, effect_off());
    }

    #[test]
    fn lightbar_color_parser_supports_off_and_named_presets() {
        assert_eq!(parse_lightbar_color("off"), Some([0, 0, 0]));
        assert_eq!(parse_lightbar_color(" OFF "), Some([0, 0, 0]));
        assert_eq!(parse_lightbar_color("blue"), Some(LIGHTBAR_DEFAULT));
        assert_eq!(parse_lightbar_color("#FF0080"), Some([0xFF, 0x00, 0x80]));
        assert_eq!(parse_lightbar_color("red "), Some(title_presets::LIGHTBAR_RED));
        assert_eq!(parse_lightbar_color("invalid"), None);
    }

    #[test]
    fn shutdown_is_idempotent_uninitialized_and_through_disconnect_with_active_trigger() {
        use std::sync::atomic::Ordering;
        use std::time::{Duration, Instant};

        let this = concat!(module_path!(), "::shutdown_is_idempotent_uninitialized_and_through_disconnect_with_active_trigger");
        if !crate::alone(this, &[]) {
            return;
        }

        // 1. Repeated shutdown when the PS5 backend was never initialized:
        //    idempotent, returns false, and never spawns the haptics thread.
        crate::shut_down();
        crate::shut_down();
        assert!(!stop_rumble());
        assert!(!crate::haptics::player_started_for_test());
        assert_eq!(triggers(), Triggers::default());

        // Reset releasing flag for the active-trigger disconnect & shutdown scenarios.
        RELEASING.store(false, Ordering::Release);
        crate::haptics::reset_for_test();

        // 2. Pad connects (partial init: state = None) while an adaptive trigger
        //    and dynamic lightbar are active, then disconnects mid-effect.
        let weapon = crate::ps5_trigger::encode(crate::ps5_trigger::Trigger::Weapon {
            start: 2,
            end: 6,
            strength: 8,
        });
        let active = Triggers {
            left: [0; 11],
            right: weapon,
        };
        host::insert_test_pad(9001, true);
        *HOOKED
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = active;
        *TITLE_LIGHTBAR
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) =
            Some(title_presets::LIGHTBAR_RED);
        assert_eq!(triggers(), active);
        assert_eq!(lightbar(), Some(title_presets::LIGHTBAR_RED));

        host::on_pad_disconnected(9001);
        assert!(!CONNECTED_NOW.load(Ordering::Acquire));
        assert_eq!(triggers(), Triggers::default());
        assert_eq!(lightbar(), None);
        // Any active trigger transitions cleanly to DualSense mode 0x05 (off).
        let transition = resolve_trigger_transition(active, triggers());
        assert_eq!(transition.right, effect_off());

        // Repeated shutdown after disconnect must remain a fast no-op.
        crate::shut_down();
        crate::shut_down();
        assert!(!stop_rumble());

        // 3. Concurrent disconnect during shutdown while a trigger is active
        //    (e.g. host_gpu_failed + PadReleaseGuard unwinding simultaneously):
        //    first shutdown wakes promptly on disconnect, second is a no-op.
        RELEASING.store(false, Ordering::Release);
        crate::haptics::reset_for_test();
        host::insert_test_pad(9002, true);
        *HOOKED
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = active;
        let disconnector = std::thread::spawn(|| {
            std::thread::sleep(Duration::from_millis(15));
            let rel = release_report(Sony::DualSense, false, 48, true);
            assert_eq!(&rel[11..22], &effect_off());
            assert_eq!(&rel[22..33], &effect_off());
            host::on_pad_disconnected(9002);
        });
        let started = Instant::now();
        assert!(stop_rumble());
        assert!(
            started.elapsed() < Duration::from_millis(200),
            "shutdown should wake promptly when the pad finishes releasing"
        );
        disconnector.join().unwrap();
        // Second and third shutdown calls (e.g. PadReleaseGuard drop) are idempotent.
        crate::shut_down();
        assert!(!stop_rumble());
        assert_eq!(triggers(), Triggers::default());
    }

    /// With a pad connected: rumbles each PlayStation pad for a second, then
    /// prints every change of state for `LARP_PAD_SECONDS` (default 20).
    #[test]
    #[ignore = "needs a pad: cargo test -p hustler-input connected_playstation_pads -- --ignored --nocapture"]
    fn connected_playstation_pads() {
        use std::time::{Duration, Instant};
        let found = Instant::now();
        while pads().is_empty() && found.elapsed() < Duration::from_secs(5) {
            std::thread::sleep(Duration::from_millis(100));
        }
        let ids: Vec<u64> = pads().iter().map(|&(id, _)| id).collect();
        eprintln!("PlayStation pads: {ids:?}");
        for &id in &ids {
            rumble(id, crate::Feedback::current().motors(0xFFFF, 0x8000));
        }
        std::thread::sleep(Duration::from_secs(1));
        for &id in &ids {
            rumble(id, crate::feedback::Motors::default());
        }
        let seconds = std::env::var("LARP_PAD_SECONDS")
            .ok()
            .and_then(|s| s.trim().parse().ok())
            .unwrap_or(20);
        let end = Instant::now() + Duration::from_secs(seconds);
        let mut last = Vec::new();
        while Instant::now() < end {
            let now = pads();
            if now != last {
                for (id, pad) in &now {
                    eprintln!(
                        "pad {id}: buttons {:#06x} lt {:.2} rt {:.2} left ({:.2}, {:.2}) right ({:.2}, {:.2})",
                        pad.buttons,
                        pad.left_trigger,
                        pad.right_trigger,
                        pad.left_x,
                        pad.left_y,
                        pad.right_x,
                        pad.right_y
                    );
                }
                last = now;
            }
            std::thread::sleep(Duration::from_millis(8));
        }
    }
}
