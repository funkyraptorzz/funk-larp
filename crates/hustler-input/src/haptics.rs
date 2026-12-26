//! DualSense haptics (`LARP_DS_HAPTICS`, default on when a PlayStation
//! controller is detected; `0` disables): the PS5 build's haptic sounds,
//! played on the controller's actuators. Ported from lobomfz/VIctory-xmem#273
//! (`crates/victory-loader/src/haptics.rs`, f9b5585), Windows only. The
//! 1.5 kHz band, the gain, the rumble on the actuators, the PS5's layers,
//! the pad's speaker ([`crate::pad_speaker`]) and Bluetooth
//! ([`crate::bt_haptics`]) are larp-frontier's (cuddlyblanket/larp-frontier
//! `main`, RC12: 4f842f9c57, 7fef5b8d21, 53c5fa0336), after larpcity/larp#3116
//! (a-elkaim), larpcity/larp#3351 (Fama Roman) and
//! Chris346logo/dualsense-ps5-parity (GPL-3.0-or-later); from Fidelity.
//!
//! Sounds meant for the pad's actuators carry effect route 7, which both
//! builds' mixers send to the `PadHaptics` mix group. A mix group is one of
//! the title's software submixes: per channel, a buffer of 256 floats each
//! mixer frame (pointers at group+0x670, channel count at group+0x7d0). The
//! PS5 build hands that stereo submix to its pad's haptics port; the Xbox
//! build makes the same group but gives it no output (no sends, nothing at
//! group+0x7b0), so it reaches no speaker.
//!
//! A hook in front of the mixer's per-group output step (`0x144e59960`, run
//! on the title's mixer thread once per frame for each live group) copies
//! that group's channels into a ring; a thread of ours plays the ring on
//! channels 3 and 4 (the actuators) of the controller's 4-channel USB audio
//! endpoint, "Speakers (DualSense Wireless Controller)", through WASAPI in
//! shared mode, and the pad's speaker's own group on channels 1 and 2. When a
//! group has nothing to play the title skips it, and the endpoint plays
//! silence. Over Bluetooth Windows makes no such endpoint: there a thread
//! beside the pad's reader has both rings ([`Taken`]), unless a pad on USB
//! is playing them.
//!
//! Gain: the title's audio settings give haptics +14 dB on PC with a PS5
//! controller (`Haptics_PC_With_PS5_Controller_Gain`, our case: Windows
//! audio to the controller) and +20 dB on the PS5 (`Haptics_PS5_Gain`); the
//! Xbox build applies neither. The default is +20 dB: captures of the same
//! menu moves on both consoles give the PS5's haptics port exactly the Xbox
//! group x 10 (+20.0 dB), clamped to full scale; gun shots match at +20 dB
//! too. `LARP_HAPTICS_GAIN_DB` overrides it.

use std::ffi::OsString;
use std::os::windows::ffi::OsStringExt;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU32, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Condvar, LazyLock, Mutex};
use std::time::{Duration, Instant};

use windows_sys::Win32::System::LibraryLoader::{GetModuleFileNameW, GetModuleHandleW};
use windows_sys::w;

use crate::{pad_speaker, playstation};

/// The mixer's per-group output step (title offset) and its first 17 bytes
/// (`push rsi; push rdi; push rbx; sub rsp, 0xa0; mov rsi, [rcx+0x7b0]`, all
/// position independent).
const OUTPUT_STEP: usize = 0x4e5_9960;
const OUTPUT_PROLOGUE: [u8; 17] = [
    0x56, 0x57, 0x53, 0x48, 0x81, 0xec, 0xa0, 0x00, 0x00, 0x00, 0x48, 0x8b, 0xb1, 0xb0, 0x07, 0x00,
    0x00,
];
/// The mix group manager (a pointer, title offset) and the `PadHaptics`
/// group's index (u16, a field of the audio engine object at 0x14aa31d00).
const MANAGER: usize = 0xa92_4088;
const PAD_HAPTICS_ID: usize = 0xaa3_6944;
/// In the manager: group count (u32) and the groups (pointer).
pub(super) const GROUP_COUNT: usize = 0x14;
pub(super) const GROUPS: usize = 0x18;
pub(super) const GROUP_SIZE: usize = 0x820;
/// In a group: channel buffer pointers, channel count.
const GROUP_BUFFERS: usize = 0x670;
const GROUP_CHANNELS: usize = 0x7d0;

/// The PS5's haptics layers. Each frame the category update
/// (`0x14043b7d0`) sets the global audio variable `0x78271aca` to 1.0 when
/// the manager says pad haptics are active (vtable +0x40), else 0: true on
/// PS5, false on the Xbox manager. 22 "if" sounds and 17 variable curves read
/// it (the crash thump, the vehicles' wheel and surface sounds, boats on
/// water); with 0 they are the same layer at -100 dB. While the DualSense's
/// haptics play, the `jne` after the check (`75 06`) is a `jmp` (`eb 06`) to
/// the 1.0's load; otherwise it is the title's own.
const PS5_LAYERS_GATE: usize = 0x43_b9e0;
const PS5_LAYERS_GATE_BYTES: [u8; 2] = [0x75, 0x06];
const PS5_LAYERS_ON: u8 = 0xeb;

/// Samples per channel in a mixer frame.
const FRAME: usize = 256;
/// The mixer's and the controller's rate.
const RATE: u32 = 48_000;
/// Ring capacity in stereo frames (~85 ms); older audio is dropped beyond it.
const RING: usize = 4096;
/// Most frames kept waiting for the player (~43 ms).
const BACKLOG: usize = 2048;
const DEFAULT_GAIN_DB: f32 = 20.0;
/// The pad speaker's gain, linear: unity. The submix already peaks near
/// -5 dBFS, so the actuators' default (+20 dB) would clip the loudest
/// events on the speaker.
const SPEAKER_GAIN: f32 = 1.0;

/// The rumble played on the actuators (see [`RumbleSynth`]): the heavy
/// motor's wave (left actuator) and the light one's (right), in Hz, and the
/// level of a motor at full speed.
const RUMBLE_LOW_HZ: f32 = 70.0;
const RUMBLE_HIGH_HZ: f32 = 160.0;
const RUMBLE_FULL: f32 = 0.8;
/// How fast a rumble level glides to a new one: a 10 ms time constant.
const RUMBLE_GLIDE_S: f32 = 0.010;

static IMAGE: AtomicUsize = AtomicUsize::new(0);
static TRAMPOLINE: AtomicUsize = AtomicUsize::new(0);
static HOOKED: AtomicBool = AtomicBool::new(false);
static PLAYER_STARTED: AtomicBool = AtomicBool::new(false);
static ACTIVE: AtomicBool = AtomicBool::new(false);
static STOPPING: AtomicBool = AtomicBool::new(false);
/// The endpoint of a pad on USB is playing. A pad on Bluetooth then leaves
/// the ring to it.
static PLAYING: AtomicBool = AtomicBool::new(false);
/// Linear gain, as f32 bits; 0: nobody chose one, the environment's counts.
static GAIN: AtomicU32 = AtomicU32::new(0);
/// Which of the [`HapticsSetting`]s the player chose; [`NOT_CHOSEN`]: none,
/// the environment's counts.
static CHOSEN: AtomicU8 = AtomicU8::new(NOT_CHOSEN);
const NOT_CHOSEN: u8 = 0xff;

/// The motor speeds the title asks of a wired DualSense whose actuators the
/// player drives (heavy << 16 | light); 0 when it plays none.
static RUMBLE: AtomicU32 = AtomicU32::new(0);

/// Bluetooth pads that may take the rings ([`bt_attach`]): the player, looking
/// for a USB endpoint, then does not empty them.
static BT_SINKS: AtomicUsize = AtomicUsize::new(0);
/// The Bluetooth pad that streams the rings ([`bt_plays`]), by its [`bt_id`];
/// 0 while none does. One pad takes it all: two taking turns would each get
/// half the frames.
static BT_OWNER: AtomicU64 = AtomicU64::new(0);
static BT_NEXT_ID: AtomicU64 = AtomicU64::new(1);

/// The layers' gate (0: not as expected), whether it is changed, and the
/// lock that puts its changes one after the other.
static LAYERS_AT: AtomicUsize = AtomicUsize::new(0);
static LAYERS_ON: AtomicBool = AtomicBool::new(false);
static LAYERS: Mutex<()> = Mutex::new(());

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum HapticsSetting {
    Off,
    Auto,
    ForceOn,
}

/// What counts: the player's choice, else the environment's word.
fn setting() -> HapticsSetting {
    match CHOSEN.load(Ordering::Acquire) {
        0 => HapticsSetting::Off,
        1 => HapticsSetting::ForceOn,
        NOT_CHOSEN => parse_haptics_setting(std::env::var("LARP_DS_HAPTICS").ok().as_deref()),
        _ => HapticsSetting::Auto,
    }
}

fn parse_haptics_setting(raw: Option<&str>) -> HapticsSetting {
    let Some(val) = raw.map(str::trim) else {
        return HapticsSetting::Auto;
    };
    if val.is_empty() {
        return HapticsSetting::Auto;
    }
    if val == "0"
        || val.eq_ignore_ascii_case("off")
        || val.eq_ignore_ascii_case("false")
        || val.eq_ignore_ascii_case("no")
    {
        return HapticsSetting::Off;
    }
    if val == "1"
        || val.eq_ignore_ascii_case("on")
        || val.eq_ignore_ascii_case("true")
        || val.eq_ignore_ascii_case("yes")
    {
        return HapticsSetting::ForceOn;
    }
    HapticsSetting::Auto
}

/// Whether the environment's word `variable` turns something off.
pub(super) fn says_off(variable: &str) -> bool {
    parse_haptics_setting(std::env::var(variable).ok().as_deref()) == HapticsSetting::Off
}

/// Stereo frames from the mixer to the player.
struct Ring {
    data: Box<[[f32; 2]]>,
    start: usize,
    len: usize,
    /// The fewest frames that waited since then ([`Ring::settle`]).
    least: usize,
    since: Option<Instant>,
}

impl Ring {
    fn new(capacity: usize) -> Self {
        Self {
            data: vec![[0.0; 2]; capacity].into_boxed_slice(),
            start: 0,
            len: 0,
            least: usize::MAX,
            since: None,
        }
    }

    fn push(&mut self, left: &[f32], right: &[f32]) {
        let cap = self.data.len();
        for (&l, &r) in left.iter().zip(right) {
            if self.len == cap {
                self.start = (self.start + 1) % cap;
                self.len -= 1;
            }
            self.data[(self.start + self.len) % cap] = [l, r];
            self.len += 1;
        }
    }

    /// Takes up to `out.len()` frames; returns how many.
    fn pop_into(&mut self, out: &mut [[f32; 2]]) -> usize {
        let n = out.len().min(self.len);
        let cap = self.data.len();
        for (i, o) in out[..n].iter_mut().enumerate() {
            *o = self.data[(self.start + i) % cap];
        }
        self.start = (self.start + n) % cap;
        self.len -= n;
        n
    }

    /// Drops the oldest frames beyond `max`, so latency stays bounded when
    /// the mixer runs a little faster than the controller.
    fn trim(&mut self, max: usize) {
        if self.len > max {
            let extra = self.len - max;
            self.start = (self.start + extra) % self.data.len();
            self.len = max;
        }
    }

    /// Keeps the wait short, for a pad whose clock is not the mixer's (from
    /// StuartVoid/dualsense-ps5-compatibility 1.2.4): a mixer a little ahead
    /// would fill the ring up to [`BACKLOG`], and everything would come that
    /// much late from then on. Silence in front goes while more than `keep`
    /// wait; and once a second, if more than that waited all the time, so do
    /// the oldest of them.
    fn settle(&mut self, keep: usize, now: Instant) {
        while self.len > keep && self.data[self.start].iter().all(|sample| sample.abs() < 1e-5) {
            self.trim(self.len - 1);
        }
        self.least = self.least.min(self.len);
        if now.duration_since(*self.since.get_or_insert(now)) >= Duration::from_secs(1) {
            self.trim(self.len - self.least.saturating_sub(keep));
            (self.least, self.since) = (usize::MAX, Some(now));
        }
    }

    fn clear(&mut self) {
        (self.start, self.len) = (0, 0);
        (self.least, self.since) = (usize::MAX, None);
    }
}

type Shared = Mutex<Option<Ring>>;

/// The actuators' frames, and the pad's speaker's.
static RING_STATE: Shared = Mutex::new(None);
static SPEAKER_RING: Shared = Mutex::new(None);

fn locked(ring: &Shared) -> std::sync::MutexGuard<'_, Option<Ring>> {
    ring.lock().unwrap_or_else(|e| e.into_inner())
}

fn empty(ring: &Shared) {
    if let Some(ring) = locked(ring).as_mut() {
        ring.clear();
    }
}

/// Up to `out.len()` frames of `ring` that are not too old; how many.
fn pop(ring: &Shared, out: &mut [[f32; 2]]) -> usize {
    let mut guard = locked(ring);
    let Some(ring) = guard.as_mut() else { return 0 };
    ring.trim(BACKLOG);
    ring.pop_into(out)
}

/// What comes of one of the title's two groups, for the log.
struct Measured {
    frames: AtomicU64,
    /// The loudest sample, as f32 bits.
    peak: AtomicU32,
}

impl Measured {
    const fn new() -> Self {
        Self { frames: AtomicU64::new(0), peak: AtomicU32::new(0) }
    }

    fn note(&self, both: &[[f32; FRAME]; 2]) {
        let loudest = both.iter().flatten().fold(0f32, |peak, sample| peak.max(sample.abs()));
        self.frames.fetch_add(FRAME as u64, Ordering::Relaxed);
        // (Bits of floats that are not negative are in the floats' order.)
        self.peak.fetch_max(loudest.to_bits(), Ordering::Relaxed);
    }

    /// Frames a second and the loudest of them in dBFS, since this was asked last, `seconds` ago.
    fn since(&self, seconds: f32) -> (f32, f32) {
        let peak = f32::from_bits(self.peak.swap(0, Ordering::Relaxed));
        (self.frames.swap(0, Ordering::Relaxed) as f32 / seconds, 20.0 * peak.max(1e-9).log10())
    }
}

static FELT: Measured = Measured::new();
static SPOKEN: Measured = Measured::new();
/// `LARP_HAPTICS_LOG=1`: the log has the levels. They tell a game that has nothing to play from a pad that does not play it.
static LOGS: LazyLock<bool> = LazyLock::new(|| std::env::var("LARP_HAPTICS_LOG").is_ok_and(|value| value.trim() == "1"));

/// Whoever plays on a pad has given it `frames` more, with this rumble of the title's: every five seconds the log hears of it.
pub(super) fn played(frames: usize, motors: (u16, u16)) {
    const EVERY: f32 = 5.0;
    static PLAYED: AtomicU64 = AtomicU64::new(0);
    static SINCE: Mutex<Option<std::time::Instant>> = Mutex::new(None);
    if !*LOGS {
        return;
    }
    PLAYED.fetch_add(frames as u64, Ordering::Relaxed);
    let Ok(mut since) = SINCE.try_lock() else { return };
    let seconds = since.get_or_insert_with(std::time::Instant::now).elapsed().as_secs_f32();
    if seconds < EVERY {
        return;
    }
    *since = Some(std::time::Instant::now());
    let [(felt, felt_peak), (spoken, spoken_peak)] = [&FELT, &SPOKEN].map(|group| group.since(seconds));
    tracing::info!(
        haptics_frames_per_s = felt,
        haptics_peak_db = felt_peak,
        gain_db = 20.0 * gain().log10(),
        speaker_frames_per_s = spoken,
        speaker_peak_db = spoken_peak,
        rumble_heavy = motors.0,
        rumble_light = motors.1,
        played_per_s = PLAYED.swap(0, Ordering::Relaxed) as f32 / seconds,
        "haptics: levels"
    );
}

/// Fills `out`, an interleaved buffer of `channels` channels: `haptics`
/// (stereo, before gain) on channels 3 and 4 (the actuators) at `gain`,
/// `speaker` on channels 1 and 2 (the pad's speaker, or a headset plugged
/// into it) at `speaker_gain`. Frames past the end of either are silence, as
/// is every other channel.
fn interleave(haptics: &[[f32; 2]], speaker: &[[f32; 2]], gain: f32, speaker_gain: f32, channels: usize, out: &mut [f32]) {
    out.fill(0.0);
    if channels < 4 {
        return;
    }
    for (first, frames, gain) in [(0, speaker, speaker_gain), (2, haptics, gain)] {
        for (frame, o) in frames.iter().zip(out.chunks_exact_mut(channels)) {
            o[first] = (frame[0] * gain).clamp(-1.0, 1.0);
            o[first + 1] = (frame[1] * gain).clamp(-1.0, 1.0);
        }
    }
}

/// What the actuators get over USB, as the PS5 sends it (after
/// Chris346logo/dualsense-ps5-parity, GPL-3.0-or-later): the pad runs its
/// actuators from 3 kHz samples and takes every 16th sample of the 48 kHz
/// USB stream without filtering it first (DS5Dongle's measurement), so tones
/// above 1.5 kHz fold back below it as buzz. The PS5 sends 3 kHz samples,
/// which hold nothing above 1.5 kHz. So each actuator channel is clamped and
/// low-passed below 1.5 kHz ([`Band`]) at full resolution: nothing folds
/// into what the pad plays.
///
/// The filter: a Kaiser-windowed sinc (beta 5) cut at 1.3 kHz, 385 taps at
/// 48 kHz (4 ms delay). Flat to 1.1 kHz, and at least 53 dB down from
/// 1.5 kHz on.
const BAND_TAPS: usize = 385;
const BAND_CUTOFF_HZ: f64 = 1300.0;
const BAND_BETA: f64 = 5.0;

static BAND_FILTER: LazyLock<[f32; BAND_TAPS]> = LazyLock::new(|| {
    // The zeroth-order modified Bessel function of the first kind.
    let i0 = |x: f64| {
        let (mut sum, mut term, mut k) = (1.0, 1.0, 1.0);
        while term > 1e-12 * sum {
            term *= (x / (2.0 * k)).powi(2);
            sum += term;
            k += 1.0;
        }
        sum
    };
    let middle = (BAND_TAPS - 1) as f64 / 2.0;
    let cut = 2.0 * BAND_CUTOFF_HZ / f64::from(RATE);
    let taps: Vec<f64> = (0..BAND_TAPS)
        .map(|n| {
            let m = n as f64 - middle;
            let sinc = if m == 0.0 {
                1.0
            } else {
                (std::f64::consts::PI * cut * m).sin() / (std::f64::consts::PI * cut * m)
            };
            let r = m / middle;
            sinc * i0(BAND_BETA * (1.0 - r * r).sqrt()) / i0(BAND_BETA)
        })
        .collect();
    let sum: f64 = taps.iter().sum();
    std::array::from_fn(|n| (taps[n] / sum) as f32)
});

/// The actuators' stream on its way to the pad: per channel, clamped to
/// -1..1 and low-passed below 1.5 kHz.
struct Band {
    /// Each channel's last [`BAND_TAPS`] samples, twice over (a window is
    /// then one slice, oldest first).
    history: Box<[[f32; 2 * BAND_TAPS]; 2]>,
    at: usize,
    /// How many frames of silence it takes until none of this is left in it.
    left: usize,
}

impl Band {
    fn new() -> Band {
        Band { history: Box::new([[0.0; 2 * BAND_TAPS]; 2]), at: 0, left: 0 }
    }

    /// The pad's sample for the next stream frame.
    fn push(&mut self, frame: [f32; 2]) -> [f32; 2] {
        self.left = if frame == [0.0; 2] { self.left.saturating_sub(1) } else { BAND_TAPS };
        for (history, x) in self.history.iter_mut().zip(frame) {
            let x = if x.is_finite() { x.clamp(-1.0, 1.0) } else { 0.0 };
            history[self.at] = x;
            history[self.at + BAND_TAPS] = x;
        }
        self.at = (self.at + 1) % BAND_TAPS;
        let at = self.at;
        self.history.each_ref().map(|history| band_dot(&history[at..at + BAND_TAPS], &BAND_FILTER[..]).clamp(-1.0, 1.0))
    }

    /// Filters channels 3 and 4 of each `channels`-wide frame of `out`.
    fn actuators(&mut self, channels: usize, out: &mut [f32]) {
        if channels < 4 {
            return;
        }
        for o in out.chunks_exact_mut(channels) {
            let [l, r] = self.push([o[2], o[3]]);
            o[2] = l;
            o[3] = r;
        }
    }
}

/// `a . b`, in eight lanes (vectorised).
fn band_dot(a: &[f32], b: &[f32]) -> f32 {
    let mut lanes = [0f32; 8];
    let (a8, b8) = (a.chunks_exact(8), b.chunks_exact(8));
    let tail: f32 = a8.remainder().iter().zip(b8.remainder()).map(|(x, y)| x * y).sum();
    for (x, y) in a8.zip(b8) {
        for i in 0..8 {
            lanes[i] += x[i] * y[i];
        }
    }
    lanes.iter().sum::<f32>() + tail
}

/// The motor speeds for the HID reports of one pad, from what the title asks
/// of it. On the PS5 the console mixes the title's rumble
/// (`scePadSetVibration`) with the audio haptics on the actuators. A
/// DualSense can't mix them itself: its rumble emulation switches the audio
/// haptics off. So while the player plays on a wired DualSense it plays the
/// rumble too ([`RumbleSynth`]), and the motors over HID stay still;
/// otherwise the motors get it.
#[derive(Default)]
pub(super) struct ReaderRumble {
    /// What the player plays came from this pad: it takes it back, and
    /// nobody else's.
    mine: bool,
}

impl ReaderRumble {
    pub(super) fn motors(&mut self, wired_dualsense: bool, asked: (u16, u16)) -> (u16, u16) {
        if !wired_dualsense {
            return asked;
        }
        let plays = plays();
        let share = if plays { asked } else { (0, 0) };
        if self.mine || share != (0, 0) {
            RUMBLE.store(u32::from(share.0) << 16 | u32::from(share.1), Ordering::Relaxed);
            self.mine = share != (0, 0);
        }
        if plays { (0, 0) } else { asked }
    }
}

impl Drop for ReaderRumble {
    fn drop(&mut self) {
        if self.mine {
            RUMBLE.store(0, Ordering::Relaxed);
        }
    }
}

/// The motor speeds the player plays (heavy, light).
fn wanted_rumble() -> (u16, u16) {
    let packed = RUMBLE.load(Ordering::Relaxed);
    ((packed >> 16) as u16, packed as u16)
}

/// The title's rumble as the actuators play it: per motor a sine, the heavy
/// motor's on the left actuator (channel 3) at [`RUMBLE_LOW_HZ`], the light
/// one's on the right (channel 4) at [`RUMBLE_HIGH_HZ`], as strong as its
/// motor runs. A level glides to a change, and the waves run on from one
/// buffer to the next, so nothing clicks.
#[derive(Default)]
struct RumbleSynth {
    /// Where each wave is, in cycles.
    phase: [f32; 2],
    /// Each wave's level now.
    level: [f32; 2],
}

impl RumbleSynth {
    /// Whether the rumble is (or is still dying away) to be heard with
    /// `motors`.
    fn sounding(&self, motors: (u16, u16)) -> bool {
        motors != (0, 0) || self.level.iter().any(|&l| l > 1e-4)
    }

    /// Adds the rumble of `motors` to channels 3 and 4 of `out`, an
    /// interleaved buffer of `channels` channels, within full scale.
    fn add(&mut self, motors: (u16, u16), channels: usize, out: &mut [f32]) {
        if channels < 4 {
            return;
        }
        let target = [motors.0, motors.1].map(|m| RUMBLE_FULL * f32::from(m) / 65535.0);
        let glide = 1.0 - (-1.0 / (RUMBLE_GLIDE_S * RATE as f32)).exp();
        let step = [RUMBLE_LOW_HZ, RUMBLE_HIGH_HZ].map(|hz| hz / RATE as f32);
        for frame in out.chunks_exact_mut(channels) {
            for k in 0..2 {
                self.level[k] += (target[k] - self.level[k]) * glide;
                if self.level[k] > 1e-6 {
                    let wave = (self.phase[k] * std::f32::consts::TAU).sin() * self.level[k];
                    frame[2 + k] = (frame[2 + k] + wave).clamp(-1.0, 1.0);
                }
                self.phase[k] = (self.phase[k] + step[k]).fract();
            }
        }
    }
}

/// The actuator gain's range in dB.
const GAIN_DB_RANGE: std::ops::RangeInclusive<f32> = -24.0..=24.0;

/// The linear actuator gain for `db`, clamped to [`GAIN_DB_RANGE`]; `None`
/// for NaN or an infinity.
fn linear_gain(db: f32) -> Option<f32> {
    db.is_finite().then(|| 10f32.powf(db.clamp(*GAIN_DB_RANGE.start(), *GAIN_DB_RANGE.end()) / 20.0))
}

/// The start gain from `LARP_HAPTICS_GAIN_DB`'s text: [`DEFAULT_GAIN_DB`]
/// when it is unset or not a number, and clamped, so a
/// value such as `40` cannot turn every effect into a clipped full-strength
/// buzz.
fn gain_from_text(text: Option<&str>) -> f32 {
    let db = text.and_then(|v| v.trim().parse::<f32>().ok()).filter(|db| db.is_finite());
    if let Some(db) = db.filter(|db| !GAIN_DB_RANGE.contains(db)) {
        tracing::warn!(db, "LARP_HAPTICS_GAIN_DB is outside -24..+24 dB; clamped");
    }
    db.and_then(linear_gain).unwrap_or_else(|| 10f32.powf(DEFAULT_GAIN_DB / 20.0))
}

fn gain_from_env() -> f32 {
    gain_from_text(std::env::var("LARP_HAPTICS_GAIN_DB").ok().as_deref())
}

/// The `PadHaptics` group, once the title has made it.
///
/// # Safety
/// The title's image is mapped at `base`.
unsafe fn pad_haptics_group(base: usize) -> Option<usize> {
    // SAFETY: globals of the mapped image; the manager and its groups are the
    // title's, alive while its mixer runs.
    unsafe {
        let manager = std::ptr::read_volatile((base + MANAGER) as *const usize);
        if manager == 0 {
            return None;
        }
        let id = std::ptr::read_volatile((base + PAD_HAPTICS_ID) as *const u16);
        let count = std::ptr::read_volatile((manager + GROUP_COUNT) as *const u32);
        let groups = std::ptr::read_volatile((manager + GROUPS) as *const usize);
        (id != 0xffff && u32::from(id) < count && groups != 0)
            .then(|| groups + usize::from(id) * GROUP_SIZE)
    }
}

/// In front of the mixer's per-group output step.
unsafe extern "system" fn output_step(group: usize) -> usize {
    if ACTIVE.load(Ordering::Relaxed) {
        let base = IMAGE.load(Ordering::Relaxed);
        // SAFETY: the title's group, on its mixer thread, after the frame's mix and effects.
        unsafe {
            if pad_haptics_group(base) == Some(group) {
                let feedback = crate::Feedback::current();
                if feedback.enabled() && crate::frame::focused() {
                    take(group, &RING_STATE, &FELT, || feedback.allows());
                }
            } else if pad_speaker::is_its_group(group) {
                // (What the speaker says is no vibration: the strength of that and the window in front are nothing to it.)
                take(group, &SPEAKER_RING, &SPOKEN, || true);
            }
        }
    }
    let original = TRAMPOLINE.load(Ordering::Relaxed);
    // SAFETY: our trampoline executes the displaced prologue and jumps back.
    unsafe { std::mem::transmute::<usize, unsafe extern "system" fn(usize) -> usize>(original)(group) }
}

/// How loud channel `channel` of a group of `channels` is on the left and on
/// the right. The title lays its groups out as Windows' output is: with 5.1
/// or 7.1 (also Dolby over optical) they have 6 or 8 channels in Windows'
/// order (front left, front right, centre, LFE, back left and right, side
/// left and right), and a sound without a place, such as the phone's, sits
/// in the centre. Folded down to two: each side's channels, the centre at
/// -3 dB in both, no LFE.
fn sides(channel: usize, channels: usize) -> [f32; 2] {
    const HALF: f32 = std::f32::consts::FRAC_1_SQRT_2;
    match (channel, channels) {
        (0, 1) => [1.0, 1.0],
        (3, 3..) => [0.0, 0.0],
        (0 | 4 | 6, _) => [1.0, 0.0],
        (1 | 5 | 7, _) => [0.0, 1.0],
        _ => [HALF, HALF],
    }
}

/// Copies the group's frame into `ring`, while it `counts`.
///
/// # Safety
/// `group` is one of the title's groups, during its output step.
unsafe fn take(group: usize, ring: &Shared, measured: &Measured, counts: impl FnOnce() -> bool) {
    let mut both = [[0f32; FRAME]; 2];
    // SAFETY: fields of the title's group; its buffers hold FRAME floats each.
    unsafe {
        let channels = std::ptr::read_volatile((group + GROUP_CHANNELS) as *const u32) as usize;
        let buffers = (group + GROUP_BUFFERS) as *const *const f32;
        for channel in 0..channels.min(8) {
            let at = *buffers.add(channel);
            if at.is_null() {
                continue;
            }
            let samples = std::slice::from_raw_parts(at, FRAME);
            for (side, gain) in both.iter_mut().zip(sides(channel, channels)) {
                if gain != 0.0 {
                    side.iter_mut().zip(samples).for_each(|(sum, sample)| *sum += sample * gain);
                }
            }
        }
        if channels == 0 {
            return;
        }
    }
    if *LOGS {
        measured.note(&both);
    }
    let mut ring = locked(ring);
    if let Some(ring) = ring.as_mut()
        && counts()
    {
        ring.push(&both[0], &both[1]);
    }
}

/// Starts the WASAPI player thread and enables ring capture once (at startup
/// when a PlayStation pad is present or `LARP_DS_HAPTICS=1`, or later when a
/// PlayStation pad connects after launch).
fn start_player() {
    if STOPPING.load(Ordering::Acquire) || PLAYER_STARTED.swap(true, Ordering::AcqRel) {
        return;
    }
    for ring in [&RING_STATE, &SPEAKER_RING] {
        *locked(ring) = Some(Ring::new(RING));
    }
    ACTIVE.store(true, Ordering::Release);
    if let Err(e) = std::thread::Builder::new()
        .name("input: haptics".into())
        .spawn(player::run)
    {
        ACTIVE.store(false, Ordering::Release);
        PLAYER_STARTED.store(false, Ordering::Release);
        tracing::warn!(error = %e, "haptics: the player thread did not start");
        return;
    }
    if let Err(error) = std::thread::Builder::new().name("input: Windows' output".into()).spawn(crate::output::watch) {
        tracing::warn!(%error, "haptics: Windows' output is not looked at; the pad's speaker plays with headphones on, too");
    }
    tracing::info!(
        gain_db = format_args!("{:.1}", 20.0 * gain().log10()),
        "haptics: the PadHaptics submix goes to the DualSense's actuators, the Pad group to its speaker"
    );
}

static WAKE_SEQ: Mutex<u64> = Mutex::new(0);
static WAKE: Condvar = Condvar::new();

fn wake_seq() -> u64 {
    *WAKE_SEQ
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

fn wake_player() {
    let mut seq = WAKE_SEQ
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    *seq = seq.wrapping_add(1);
    WAKE.notify_all();
}

fn wait_for_retry(since_seq: u64, timeout: std::time::Duration) {
    let guard = WAKE_SEQ
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let _ = WAKE.wait_timeout_while(guard, timeout, |seq| {
        *seq == since_seq && !STOPPING.load(Ordering::Acquire)
    });
}

/// Called by [`playstation`] when a PlayStation pad connects after
/// launch so USB PadHaptics starts automatically even if the pad was asleep or
/// unplugged at startup, and wakes an already-running player thread immediately
/// on USB replug instead of waiting out the 3-second retry sleep.
pub(super) fn on_playstation_connected() {
    if is_hooked() && !STOPPING.load(Ordering::Acquire) && setting() != HapticsSetting::Off {
        begin();
        wake_player();
    }
}

/// The player's thread is there, and has something to play from now on.
fn begin() {
    start_player();
    if PLAYER_STARTED.load(Ordering::Acquire) && !STOPPING.load(Ordering::Acquire) {
        ACTIVE.store(true, Ordering::Release);
    }
}

/// The player's choice: on, off, or by itself with a PlayStation pad; `None`: none, and the
/// environment's word counts. At once, once the hook is in.
pub(super) fn choose(on: Option<Option<bool>>) {
    let chosen = on.map_or(NOT_CHOSEN, |on| on.map_or(2, u8::from));
    CHOSEN.store(chosen, Ordering::Release);
    if !is_hooked() || STOPPING.load(Ordering::Acquire) {
        return;
    }
    let plays = match setting() {
        HapticsSetting::Off => false,
        HapticsSetting::ForceOn => true,
        HapticsSetting::Auto => playstation::present(),
    };
    if plays {
        begin();
        wake_player();
    } else {
        ACTIVE.store(false, Ordering::Release);
        empty(&RING_STATE);
        empty(&SPEAKER_RING);
    }
    changed();
}

/// The actuators' gain in dB; `None`: the environment's, else the usual one.
pub(super) fn set_gain(db: Option<f32>) {
    GAIN.store(db.and_then(linear_gain).map_or(0, f32::to_bits), Ordering::Relaxed);
}

/// The actuators' gain, linear.
pub(super) fn gain() -> f32 {
    static FROM_ENVIRONMENT: LazyLock<f32> = LazyLock::new(gain_from_env);
    match GAIN.load(Ordering::Relaxed) {
        0 => *FROM_ENVIRONMENT,
        bits => f32::from_bits(bits),
    }
}

/// The player plays on a pad on USB.
pub(super) fn plays() -> bool {
    ACTIVE.load(Ordering::Acquire) && PLAYING.load(Ordering::Acquire) && !STOPPING.load(Ordering::Acquire)
}

/// The program ends.
pub(super) fn ends() -> bool {
    STOPPING.load(Ordering::Acquire)
}

/// A pad plays the title's sounds for it: one on USB, by the player, or one on Bluetooth.
pub(super) fn streams() -> bool {
    ACTIVE.load(Ordering::Acquire)
        && !STOPPING.load(Ordering::Acquire)
        && (PLAYING.load(Ordering::Acquire) || BT_OWNER.load(Ordering::Acquire) != 0)
}

/// Whether a pad plays may be another than before: the title's sounds for the pad go
/// there or stay where they were.
pub(super) fn changed() {
    pad_speaker::refresh();
    sync_layers();
}

/// The layers' gate as [`streams`] has it.
fn sync_layers() {
    let at = LAYERS_AT.load(Ordering::Acquire);
    if at == 0 || LAYERS_ON.load(Ordering::Acquire) == streams() {
        return;
    }
    let _one = LAYERS.lock().unwrap_or_else(|e| e.into_inner());
    // (Asked again: whoever had the lock before may have been told something newer.)
    let want = streams();
    if LAYERS_ON.load(Ordering::Acquire) == want {
        return;
    }
    let mut both = [&PS5_LAYERS_GATE_BYTES[..1], &[PS5_LAYERS_ON][..]];
    if !want {
        both.reverse();
    }
    // SAFETY: the one byte that tells the two jumps apart, in the program's own code; whoever runs it meanwhile sees the one or the other.
    match unsafe { larp_loader::patch(at, both[0], both[1]) } {
        Ok(()) => {
            LAYERS_ON.store(want, Ordering::Release);
            tracing::debug!(on = want, "haptics: the PS5's layers");
        }
        Err(error) => {
            LAYERS_AT.store(0, Ordering::Release);
            tracing::warn!(%error, "haptics: the PS5's layers stay as they are");
        }
    }
}

/// Whether a pad on Bluetooth is to stream the rings: the hook is in, there is something to
/// play, and the program does not end.
fn bt_enabled() -> bool {
    is_hooked() && ACTIVE.load(Ordering::Acquire) && !STOPPING.load(Ordering::Acquire)
}

/// A Bluetooth pad may take the rings from now on; [`bt_detach`] when it stops.
pub(super) fn bt_attach() {
    BT_SINKS.fetch_add(1, Ordering::AcqRel);
}

/// The Bluetooth pad `id` takes the rings no more, and gives up the stream
/// if it had it.
pub(super) fn bt_detach(id: u64) {
    let _ = BT_SINKS.fetch_update(Ordering::AcqRel, Ordering::Acquire, |n| n.checked_sub(1));
    bt_yield(id);
}

/// The Bluetooth pad `id` gives up the stream if it had it: its link does not carry it.
pub(super) fn bt_yield(id: u64) {
    if BT_OWNER.compare_exchange(id, 0, Ordering::AcqRel, Ordering::Acquire).is_ok() {
        changed();
    }
}

/// A new id for a Bluetooth pad's connection (never 0).
pub(super) fn bt_id() -> u64 {
    BT_NEXT_ID.fetch_add(1, Ordering::Relaxed)
}

/// Whether the Bluetooth pad `id` streams the rings now: [`bt_enabled`], no
/// USB pad is playing them, and no other Bluetooth pad has the stream (the
/// first to ask takes it). A pad that does not stream keeps its own rumble.
pub(super) fn bt_plays(id: u64) -> bool {
    bt_enabled() && !PLAYING.load(Ordering::Acquire) && take_turn(&BT_OWNER, id)
}

/// Whether `id` holds `owner`, taking it when no one does.
fn take_turn(owner: &AtomicU64, id: u64) -> bool {
    match owner.compare_exchange(0, id, Ordering::AcqRel, Ordering::Acquire) {
        Ok(_) => true,
        Err(held) => held == id,
    }
}

/// One of the two rings, taken a block at a time: once it runs, whatever
/// there is of the next, silence behind it.
#[derive(Default)]
struct Blocks {
    runs: bool,
    /// How many frames waited at the last look, and for how many looks that has been so.
    waited: usize,
    looks: u32,
}

impl Blocks {
    /// It begins with a block and a half, so that a frame of the mixer's that comes late
    /// leaves no gap; or with less, if nothing more came for two blocks (a short sound).
    fn take(&mut self, ring: &Shared, out: &mut [[f32; 2]], now: Instant) {
        let enough = out.len() * 3 / 2;
        let mut got = 0;
        if let Some(ring) = locked(ring).as_mut() {
            ring.trim(BACKLOG);
            ring.settle(enough, now);
            self.looks = if ring.len == self.waited { self.looks + 1 } else { 0 };
            self.runs = ring.len > 0 && (self.runs || ring.len >= enough || self.looks >= 2);
            if self.runs {
                got = ring.pop_into(out);
            }
            self.waited = ring.len;
        }
        out[got..].fill([0.0; 2]);
    }
}

/// What a Bluetooth pad that streams has of the two rings.
#[derive(Default)]
pub(super) struct Taken {
    felt: Blocks,
    heard: Blocks,
}

impl Taken {
    /// A pad begins to stream: with what comes from now on.
    pub(super) fn begin() -> Self {
        clear_pending();
        empty(&SPEAKER_RING);
        Self::default()
    }

    /// The next block for the actuators, and for the speaker.
    pub(super) fn next(&mut self, felt: &mut [[f32; 2]], heard: &mut [[f32; 2]]) {
        let now = Instant::now();
        self.felt.take(&RING_STATE, felt, now);
        self.heard.take(&SPEAKER_RING, heard, now);
    }
}

/// Whether the mixer's hook is in.
pub(super) fn is_hooked() -> bool {
    HOOKED.load(Ordering::Acquire)
}

/// Drop mixed audio without tearing down the controller or overriding the
/// user's choice of haptics backend. (The pad's speaker keeps what it has.)
pub(super) fn clear_pending() {
    empty(&RING_STATE);
}

/// Stops ring capture and signals the WASAPI player thread to stop on exit.
/// Safe and idempotent when called repeatedly or when haptics was never started.
pub(super) fn stop() {
    STOPPING.store(true, Ordering::Release);
    ACTIVE.store(false, Ordering::Release);
    changed();
    clear_pending();
    empty(&SPEAKER_RING);
    wake_player();
}

#[cfg(test)]
pub(super) fn player_started_for_test() -> bool {
    PLAYER_STARTED.load(Ordering::Acquire)
}

/// For tests: as if the player played on a pad on USB, or did not. They have what it changes in turns ([`one_at_a_time`]).
#[cfg(test)]
pub(super) fn show_player(plays: bool) {
    ACTIVE.store(plays, Ordering::Release);
    PLAYING.store(plays, Ordering::Release);
    changed();
}

/// For tests: as if the pad of this id had the stream over Bluetooth; `None`: none has. In turns, too.
#[cfg(test)]
pub(super) fn show_bluetooth(id: Option<u64>) {
    ACTIVE.store(id.is_some(), Ordering::Release);
    BT_OWNER.store(id.unwrap_or(0), Ordering::Release);
    changed();
}

/// For a test in a process of its own: the haptics are on, and no player looks for a pad on USB.
#[cfg(test)]
pub(super) fn begin_for_test() {
    for ring in [&RING_STATE, &SPEAKER_RING] {
        *locked(ring) = Some(Ring::new(RING));
    }
    HOOKED.store(true, Ordering::Release);
    ACTIVE.store(true, Ordering::Release);
}

/// For tests: what the title's mixer would bring of its two groups.
#[cfg(test)]
pub(super) fn mix_for_test(felt: &[f32], heard: &[f32]) {
    for (ring, side) in [(&RING_STATE, felt), (&SPEAKER_RING, heard)] {
        if let Some(ring) = locked(ring).as_mut() {
            ring.push(side, side);
        }
    }
}

#[cfg(test)]
pub(super) fn one_at_a_time() -> std::sync::MutexGuard<'static, ()> {
    static ONE: Mutex<()> = Mutex::new(());
    ONE.lock().unwrap_or_else(|e| e.into_inner())
}

#[cfg(test)]
pub(super) fn reset_for_test() {
    STOPPING.store(false, Ordering::Release);
    ACTIVE.store(false, Ordering::Release);
}

/// Whether StuartVoid's mod "DualSense PS5" is loaded and plays one of these `parts` (their names in its
/// `dualsense-ps5.ini`). It has the haptics and the pad's speaker, the PS5's layers, engine haptics and motor
/// levels by hooks at the same places: with ours as well everything would play twice, or as whoever came first
/// has it. What is switched off there stays ours.
pub(super) fn in_a_mod(parts: &[&str]) -> bool {
    [w!("dualsense-ps5.dll"), w!("dualsense_ps5.dll")].into_iter().any(|name| {
        // SAFETY: a name that ends.
        let module = unsafe { GetModuleHandleW(name) };
        if module.is_null() {
            return false;
        }
        let mut path = [0u16; 1024];
        // SAFETY: a module that stays loaded, and a buffer of ours with its length.
        let len = unsafe { GetModuleFileNameW(module, path.as_mut_ptr(), path.len() as u32) } as usize;
        let ini = PathBuf::from(OsString::from_wide(&path[..len])).with_file_name("dualsense-ps5.ini");
        let ini = std::fs::read_to_string(ini).unwrap_or_default();
        parts.iter().any(|part| on_in_the_mod(&ini, part))
    })
}

/// Whether the mod has `part` on, read from its ini as it does: on, unless the last line about it says otherwise.
fn on_in_the_mod(ini: &str, part: &str) -> bool {
    ini.lines()
        .map(str::trim)
        .filter(|line| !line.starts_with([';', '#']))
        .filter_map(|line| line.split_once('='))
        .filter(|(key, _)| key.trim() == part)
        .last()
        .is_none_or(|(_, value)| ["1", "true", "on"].iter().any(|on| value.trim().eq_ignore_ascii_case(on)))
}

/// Whether the hook is to be there: also with the haptics off, since they can be chosen while the
/// game runs. Only without PlayStation pads (`LARP_DUALSENSE=0`) it is not, unless the haptics are
/// asked for: they can use USB audio without HID.
fn hook_wanted(setting: HapticsSetting, mode: impl FnOnce() -> playstation::Mode) -> bool {
    setting == HapticsSetting::ForceOn || mode() != playstation::Mode::Off
}

/// Puts the hook in front of the mixer's output step and starts the player
/// when enabled (on by default when a PlayStation controller is detected or
/// connects later; `LARP_DS_HAPTICS=0` disables it).
///
/// # Safety
/// `base` is where the title's image is mapped, and nothing of it runs yet.
pub(super) unsafe fn install(base: usize) {
    let setting = setting();
    if !hook_wanted(setting, playstation::mode) {
        tracing::debug!("haptics: skipped because LARP_DUALSENSE=0");
        return;
    }
    // Either of the two taps the mixer where ours does.
    if in_a_mod(&["haptics", "speaker"]) {
        tracing::info!("haptics: dualsense-ps5.dll is among the mods: its haptics and pad speaker play, not ours");
        return;
    }
    IMAGE.store(base, Ordering::Relaxed);
    let ours: unsafe extern "system" fn(usize) -> usize = output_step;
    // SAFETY: whole instructions of a function in mapped code, none relative; the hook has its signature.
    let placed = unsafe { larp_loader::detour(base + OUTPUT_STEP, &OUTPUT_PROLOGUE, &[], ours as usize, &TRAMPOLINE) };
    if let Err(error) = placed {
        tracing::warn!(%error, "haptics: none, the mixer's output step is not as expected");
        return;
    }
    // SAFETY: the caller's promise.
    if let Err(why) = unsafe { pad_speaker::install(base) } {
        tracing::warn!("haptics: the pad's speaker is silent, and its sounds stay where the others are: {why}");
    }
    // SAFETY: mapped code.
    let gate = unsafe { std::slice::from_raw_parts((base + PS5_LAYERS_GATE) as *const u8, PS5_LAYERS_GATE_BYTES.len()) };
    if gate == PS5_LAYERS_GATE_BYTES {
        LAYERS_AT.store(base + PS5_LAYERS_GATE, Ordering::Release);
    } else {
        tracing::warn!("haptics: the PS5's layers are not there, their gate is not as expected");
    }
    HOOKED.store(true, Ordering::Release);
    if setting == HapticsSetting::ForceOn || setting == HapticsSetting::Auto && playstation::present() {
        begin();
    } else {
        tracing::info!(
            "haptics: mixer hook ready in standby (will start automatically when a PlayStation pad connects; LARP_DS_HAPTICS=0 disables)"
        );
    }
}

/// Plays the ring on the controller's audio endpoint.
mod player {
    use super::{BAND_TAPS, BT_SINKS, Band, PLAYING, RATE, RING_STATE, RumbleSynth, SPEAKER_GAIN, SPEAKER_RING, STOPPING, interleave, pop};
    use crate::Feedback;
    use std::sync::atomic::Ordering;
    use std::time::Duration;

    use windows::Win32::Foundation::{E_POINTER, PROPERTYKEY};
    use windows::Win32::Media::Audio::{
        AUDCLNT_E_UNSUPPORTED_FORMAT, AUDCLNT_SHAREMODE_SHARED, DEVICE_STATE_ACTIVE, IAudioClient, IAudioRenderClient,
        IMMDevice, IMMDeviceEnumerator, MMDeviceEnumerator, eRender,
    };
    use windows::Win32::System::Com::StructuredStorage::PropVariantClear;
    use windows::Win32::System::Com::{
        CLSCTX_ALL, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx, CoTaskMemFree,
        STGM_READ,
    };
    use windows::Win32::System::Variant::VT_LPWSTR;
    use windows::core::GUID;

    /// `PKEY_Device_FriendlyName`.
    const FRIENDLY_NAME: PROPERTYKEY = PROPERTYKEY {
        fmtid: GUID::from_u128(0xa45c254e_df1c_4efd_8020_67d146a850e0),
        pid: 14,
    };
    /// Buffer asked of WASAPI and how full we keep it (100 ns units / frames).
    const BUFFER_HNS: i64 = 400_000;
    const TARGET_FRAMES: u32 = RATE / 1000 * 25;
    /// With less than this left to play and nothing new, a sound is over: what the filter still has of it follows.
    const ENDS: u32 = RATE / 1000 * 5;
    /// `WAVE_FORMAT_IEEE_FLOAT` and `WAVE_FORMAT_EXTENSIBLE`.
    const FLOAT_TAG: u16 = 3;
    const EXTENSIBLE_TAG: u16 = 0xfffe;
    /// `KSDATAFORMAT_SUBTYPE_IEEE_FLOAT`.
    const FLOAT_SUBTYPE: GUID = GUID::from_u128(0x00000003_0000_0010_8000_00aa00389b71);

    pub fn run() {
        // SAFETY: COM on this thread of ours.
        if let Err(e) = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }.ok() {
            tracing::warn!(error = %e, "haptics: no COM; not played");
            return;
        }
        let mut announced = false;
        while !STOPPING.load(Ordering::Acquire) {
            let before_probe = super::wake_seq();
            // SAFETY: COM calls with parameters built here.
            match unsafe { find() } {
                Ok(Some((opened, name))) => {
                    announced = false;
                    // SAFETY: as above.
                    if let Err(e) = unsafe { play(&opened, &name) }
                        && !STOPPING.load(Ordering::Acquire)
                    {
                        tracing::warn!(error = %e, "haptics: playback stopped; looking for the controller again");
                    }
                }
                Ok(None) if !announced => {
                    tracing::warn!(
                        "haptics: no 4-channel DualSense audio endpoint that starts (connect it by USB); looking again every few seconds"
                    );
                    announced = true;
                }
                Ok(None) => {}
                Err(e) => tracing::warn!(error = %e, "haptics: could not list audio endpoints"),
            }
            // (A pad on Bluetooth may be taking them meanwhile.)
            if BT_SINKS.load(Ordering::Acquire) == 0 {
                super::empty(&RING_STATE);
                super::empty(&SPEAKER_RING);
            }
            if STOPPING.load(Ordering::Acquire) {
                break;
            }
            super::wait_for_retry(before_probe, Duration::from_secs(3));
        }
    }

    /// Whether an endpoint name is the controller's.
    pub(super) fn is_dualsense(name: &str) -> bool {
        name.contains("DualSense") || name.contains("Wireless Controller")
    }

    /// Starts the first DualSense candidate whose probed channel count is 4
    /// and whose start succeeds. Other endpoints are passed over, and so is a
    /// candidate whose probe fails or reports another channel count, or whose
    /// start fails (e.g. a stale or asleep Bluetooth "Wireless Controller"
    /// endpoint that still reports a 4-channel format): the next one is tried
    /// in the same pass, so a failing first one cannot hide a working one.
    pub(super) fn select_endpoint<D, S, E, I, P, T>(candidates: I, mut probe_channels: P, mut start: T) -> Option<(S, String)>
    where
        I: IntoIterator<Item = (D, String)>,
        P: FnMut(&D, &str) -> Result<u16, E>,
        T: FnMut(&D, &str) -> Result<S, E>,
        E: std::fmt::Display,
    {
        for (device, name) in candidates {
            if !is_dualsense(&name) {
                continue;
            }
            match probe_channels(&device, &name) {
                Ok(4) => match start(&device, &name) {
                    Ok(started) => return Some((started, name)),
                    Err(error) => {
                        tracing::debug!(name, %error, "haptics: skipping controller endpoint that did not start");
                    }
                },
                Ok(channels) => {
                    tracing::debug!(name, channels, "haptics: skipping non-4-channel controller endpoint");
                }
                Err(error) => {
                    tracing::debug!(name, %error, "haptics: skipping unavailable controller endpoint");
                }
            }
        }
        None
    }

    /// The controller's endpoint, started: a render endpoint by its name, with
    /// 4 channels, the first of them whose stream starts.
    unsafe fn find() -> windows::core::Result<Option<(Opened, String)>> {
        // SAFETY: COM calls with parameters built here; the property and the
        // mix format are read, then freed.
        unsafe {
            let devices: IMMDeviceEnumerator =
                CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?;
            let list = devices.EnumAudioEndpoints(eRender, DEVICE_STATE_ACTIVE)?;
            let count = list.GetCount()?;
            let mut candidates = Vec::with_capacity(count as usize);
            for i in 0..count {
                let Ok(device) = list.Item(i) else {
                    continue;
                };
                let Ok(store) = device.OpenPropertyStore(STGM_READ) else {
                    continue;
                };
                let Ok(mut value) = store.GetValue(&FRIENDLY_NAME) else {
                    continue;
                };
                let inner = &value.Anonymous.Anonymous;
                let name = if inner.vt == VT_LPWSTR && !inner.Anonymous.pwszVal.is_null() {
                    inner.Anonymous.pwszVal.to_string().unwrap_or_default()
                } else {
                    String::new()
                };
                let _ = PropVariantClear(&mut value);
                candidates.push((device, name));
            }
            let probe = |device: &IMMDevice, _: &str| {
                let client: IAudioClient = device.Activate(CLSCTX_ALL, None)?;
                let format = client.GetMixFormat()?;
                if format.is_null() {
                    return Ok(0);
                }
                let channels = (*format).nChannels;
                CoTaskMemFree(Some(format as *const _));
                Ok::<u16, windows::core::Error>(channels)
            };
            Ok(select_endpoint(candidates, probe, |device, name| open(device, name)))
        }
    }

    /// A controller's endpoint whose shared stream has started.
    struct Opened {
        client: IAudioClient,
        render: IAudioRenderClient,
        size: u32,
        channels: usize,
        float: bool,
    }

    /// Starts the endpoint's stream in its mix format; an error if any step
    /// fails or the format is one this player does not write.
    unsafe fn open(device: &IMMDevice, name: &str) -> windows::core::Result<Opened> {
        // SAFETY: COM calls with parameters built here; the mix format is read, then freed.
        unsafe {
            let client: IAudioClient = device.Activate(CLSCTX_ALL, None)?;
            let format = client.GetMixFormat()?;
            if format.is_null() {
                return Err(E_POINTER.into());
            }
            let f = *format;
            let float = f.wFormatTag == FLOAT_TAG
                || (f.wFormatTag == EXTENSIBLE_TAG && f.cbSize >= 22 && {
                    // WAVEFORMATEXTENSIBLE: SubFormat after the 18-byte header and 6 more bytes.
                    let sub = (format as *const u8)
                        .add(24)
                        .cast::<GUID>()
                        .read_unaligned();
                    sub == FLOAT_SUBTYPE
                });
            let channels = usize::from(f.nChannels);
            let rate = f.nSamplesPerSec;
            let bits = f.wBitsPerSample;
            let result =
                client.Initialize(AUDCLNT_SHAREMODE_SHARED, 0, BUFFER_HNS, 0, format, None);
            CoTaskMemFree(Some(format as *const _));
            result?;
            if !(float && bits == 32 || !float && bits == 16) {
                tracing::warn!(
                    name,
                    bits,
                    float,
                    "haptics: the controller's mix format is not 32-bit float or 16-bit; not played"
                );
                return Err(AUDCLNT_E_UNSUPPORTED_FORMAT.into());
            }
            if rate != RATE {
                tracing::warn!(
                    rate,
                    "haptics: the controller's rate is not 48 kHz; haptics will play off pitch"
                );
            }
            let size = client.GetBufferSize()?;
            let render: IAudioRenderClient = client.GetService()?;
            client.Start()?;
            tracing::info!(
                name,
                channels,
                rate,
                bits,
                buffer = size,
                "haptics: playing on the controller: the actuators on channels 3 and 4, its speaker on 1 and 2"
            );
            Ok(Opened { client, render, size, channels, float })
        }
    }

    /// While this is there the pad plays. However playing ends, the title's sounds for
    /// the pad go back to where the others are, and a pad on Bluetooth may have the haptics.
    struct Plays;

    impl Plays {
        fn begin() -> Self {
            PLAYING.store(true, Ordering::Release);
            super::changed();
            Self
        }
    }

    impl Drop for Plays {
        fn drop(&mut self) {
            PLAYING.store(false, Ordering::Release);
            super::changed();
        }
    }

    unsafe fn play(opened: &Opened, name: &str) -> windows::core::Result<()> {
        let &Opened { ref client, ref render, size, channels, float } = opened;
        let _plays = Plays::begin();
        let mut applied = Feedback::current();
        let target = TARGET_FRAMES.min(size);
        let mut frames = vec![[0f32; 2]; size as usize];
        let mut spoken = vec![[0f32; 2]; size as usize];
        let mut mixed = vec![0f32; size as usize * channels];
        let (mut rumble, mut band) = (RumbleSynth::default(), Band::new());
        // SAFETY: COM calls on the stream that has started; the render buffer is
        // written only between `GetBuffer` and `ReleaseBuffer`.
        unsafe {
            while !STOPPING.load(Ordering::Acquire) {
                std::thread::sleep(Duration::from_millis(3));
                // (What the player chooses on the panel changes who has the pad's sounds.)
                super::changed();
                if STOPPING.load(Ordering::Acquire) {
                    break;
                }
                // Reset the dedicated controller stream to discard samples
                // already submitted to WASAPI, including a fast mute/unmute.
                // (The speaker's go with them, 25 ms at most; it goes on with the next.)
                let now = Feedback::current();
                if now != applied {
                    client.Stop()?;
                    client.Reset()?;
                    client.Start()?;
                    (rumble, band) = (RumbleSynth::default(), Band::new());
                    applied = now;
                }
                let padding = client.GetCurrentPadding()?;
                if padding >= target {
                    continue;
                }
                let want = (target - padding) as usize;
                // Each on its own: a group the title skips (nothing to play)
                // leaves its ring empty, and its channels play silence.
                let felt = pop(&RING_STATE, &mut frames[..want]);
                let heard = pop(&SPEAKER_RING, &mut spoken[..want]);
                // The title's rumble plays on as long as it runs, haptics or not.
                let motors = if applied.enabled() { super::wanted_rumble() } else { (0, 0) };
                let got = if rumble.sounding(motors) {
                    want
                } else if felt.max(heard) == 0 && padding < ENDS && band.left > 0 {
                    BAND_TAPS.min(want)
                } else {
                    felt.max(heard)
                };
                // Nothing to play: let the endpoint run dry (it plays silence)
                // rather than add latency ahead of the next haptic sound.
                if got == 0 || applied != Feedback::current() {
                    super::played(0, motors);
                    continue;
                }
                let data = render.GetBuffer(got as u32)?;
                let out = &mut mixed[..got * channels];
                interleave(&frames[..felt], &spoken[..heard], super::gain(), SPEAKER_GAIN, channels, out);
                rumble.add(motors, channels, out);
                band.actuators(channels, out);
                if float {
                    std::ptr::copy_nonoverlapping(out.as_ptr(), data.cast::<f32>(), out.len());
                } else {
                    let data = std::slice::from_raw_parts_mut(data.cast::<i16>(), out.len());
                    for (d, &s) in data.iter_mut().zip(out.iter()) {
                        *d = (s * 32767.0) as i16;
                    }
                }
                render.ReleaseBuffer(got as u32, 0)?;
                super::played(got, motors);
            }
            let _ = client.Stop();
        }
        tracing::debug!(name, "haptics: the player ends");
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_mod_plays_what_its_ini_leaves_on() {
        if !crate::alone(concat!(module_path!(), "::the_mod_plays_what_its_ini_leaves_on"), &[]) {
            return;
        }
        let both = ["haptics", "speaker"];
        assert!(!in_a_mod(&both), "it is not there");
        // Any library will do under its name.
        let dir = std::env::temp_dir().join(format!("dualsense-ps5 {}", std::process::id()));
        // (An earlier run may have had the same number, and has left its ini there.)
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let (dll, ini) = (dir.join("dualsense-ps5.dll"), dir.join("dualsense-ps5.ini"));
        std::fs::copy(PathBuf::from(std::env::var_os("SystemRoot").unwrap()).join("system32/version.dll"), &dll).unwrap();
        let name: Vec<u16> = std::os::windows::ffi::OsStrExt::encode_wide(dll.as_os_str()).chain([0]).collect();
        // SAFETY: a name that ends.
        assert!(!unsafe { windows_sys::Win32::System::LibraryLoader::LoadLibraryW(name.as_ptr()) }.is_null());
        assert!(in_a_mod(&both) && in_a_mod(&["ps5_feel"]), "all of it is on without an ini");
        std::fs::write(&ini, "[dualsense-ps5]\r\nhaptics=0\r\n; ps5_feel=0\r\nspeaker = On\r\n").unwrap();
        assert!(in_a_mod(&both) && in_a_mod(&["ps5_feel"]) && !in_a_mod(&["haptics"]));
        std::fs::write(&ini, "speaker=1\nhaptics=0\nspeaker=0\nps5_feel=off\n").unwrap();
        assert!(!in_a_mod(&both) && !in_a_mod(&["ps5_feel"]));
    }

    #[test]
    fn title_slider_mutes_all_feedback_and_discards_pending_data() {
        use crate::Feedback;
        use crate::feedback::set_strength as apply;

        // The settings, the audio ring and the triggers' gate are the process's. This opens no pad.
        if !crate::alone(concat!(module_path!(), "::title_slider_mutes_all_feedback_and_discards_pending_data"), &[("LARP_DS_TRIGGERS", &"1")]) {
            return;
        }

        apply(10);
        let original = Feedback::current();
        let motors = original.motors(10, 20);
        assert_eq!(motors.speeds(), (10, 20));
        let mut ring = Ring::new(8);
        ring.push(&[1.0], &[1.0]);
        *locked(&RING_STATE) = Some(ring);
        let active = playstation::Triggers { left: [0x21; 11], right: [0; 11] };
        playstation::keep(original, active);
        assert_eq!(playstation::triggers(), active);

        apply(0);
        assert_eq!(motors.speeds(), (0, 0));
        assert_eq!(locked(&RING_STATE).as_ref().unwrap().len, 0);
        assert_eq!(playstation::triggers(), playstation::Triggers::default());
        playstation::keep(Feedback::current(), active);
        apply(1);
        // A late event from before the mute must also stay silent.
        playstation::keep(original, active);
        assert_eq!(playstation::triggers(), playstation::Triggers::default());
        assert_eq!(motors.speeds(), (0, 0));
        let resumed = Feedback::current();
        assert_eq!(resumed.motors(10, 20).speeds(), (10, 20));
        playstation::keep(resumed, active);
        assert_eq!(playstation::triggers(), active);
    }

    #[test]
    fn ring_keeps_order_and_drops_oldest() {
        let mut r = Ring::new(4);
        r.push(&[1.0, 2.0, 3.0], &[-1.0, -2.0, -3.0]);
        r.push(&[4.0, 5.0], &[-4.0, -5.0]);
        let mut out = [[0.0; 2]; 8];
        assert_eq!(r.pop_into(&mut out), 4);
        assert_eq!(
            out[..4],
            [[2.0, -2.0], [3.0, -3.0], [4.0, -4.0], [5.0, -5.0]]
        );
        assert_eq!(r.pop_into(&mut out), 0);
        r.push(&[1.0, 2.0, 3.0], &[0.0; 3]);
        r.trim(1);
        assert_eq!(r.pop_into(&mut out), 1);
        assert_eq!(out[0], [3.0, 0.0]);
    }

    #[test]
    fn the_log_hears_how_much_there_was_and_how_loud() {
        let group = Measured::new();
        let mut both = [[0.0; FRAME]; 2];
        both[1][7] = -0.5;
        group.note(&both);
        both[1][7] = 0.25;
        group.note(&both);
        let (frames, peak) = group.since(2.0);
        assert!(frames == FRAME as f32 && (peak + 6.0206).abs() < 1e-3, "{frames} {peak}");
        // From then on it begins anew.
        assert_eq!(group.since(2.0), (0.0, -180.0));
    }

    #[test]
    fn interleaves_on_channels_3_and_4() {
        let mut out = [9.0f32; 8];
        interleave(&[[0.1, -0.2], [0.5, 0.9]], &[], 2.0, 1.0, 4, &mut out);
        assert_eq!(out, [0.0, 0.0, 0.2, -0.4, 0.0, 0.0, 1.0, 1.0]);
        // Fewer than 4 channels: nothing is played.
        let mut out = [9.0f32; 4];
        interleave(&[[0.1, 0.2], [0.3, 0.4]], &[[0.1, 0.2]], 1.0, 1.0, 2, &mut out);
        assert_eq!(out, [0.0; 4]);
    }

    #[test]
    fn the_speaker_plays_its_own_group_on_channels_1_and_2() {
        // The speaker's frames, not the haptics', go to channels 1 and 2.
        let mut out = [9.0f32; 8];
        interleave(&[[0.1, -0.2], [0.5, 0.9]], &[[0.25, 0.25]], 1.0, 2.0, 4, &mut out);
        assert_eq!(out, [0.5, 0.5, 0.1, -0.2, 0.0, 0.0, 0.5, 0.9]);
        // Speaker only: the actuators stay still.
        let mut out = [9.0f32; 8];
        interleave(&[], &[[0.3, 0.3], [-0.6, -0.6]], 8.0, 1.0, 4, &mut out);
        assert_eq!(out, [0.3, 0.3, 0.0, 0.0, -0.6, -0.6, 0.0, 0.0]);
    }

    /// With 5.1 or 7.1 the title's groups have six or eight channels: nothing but the LFE is lost, and what sits in the centre is on both sides.
    #[test]
    fn a_group_of_any_layout_is_folded_down_to_two() {
        let folded = |channels: usize, loud: usize| {
            let samples: Vec<[f32; FRAME]> = (0..channels).map(|channel| [if channel == loud { 1.0 } else { 0.0 }; FRAME]).collect();
            let mut group = vec![0u64; GROUP_SIZE / 8];
            for (channel, samples) in samples.iter().enumerate() {
                group[GROUP_BUFFERS / 8 + channel] = samples.as_ptr() as u64;
            }
            group[GROUP_CHANNELS / 8] = channels as u64;
            let ring: Shared = Mutex::new(Some(Ring::new(2 * FRAME)));
            // SAFETY: as much of a group as is read, with its samples.
            unsafe { take(group.as_ptr() as usize, &ring, &FELT, || true) };
            let mut out = vec![[9.0; 2]; 2 * FRAME];
            assert_eq!(pop(&ring, &mut out), FRAME);
            assert!(out[..FRAME].iter().all(|frame| *frame == out[0]));
            // SAFETY: as above.
            unsafe { take(group.as_ptr() as usize, &ring, &FELT, || false) };
            assert_eq!(pop(&ring, &mut out), 0, "what does not count is left out");
            out[0]
        };
        let half = std::f32::consts::FRAC_1_SQRT_2;
        assert_eq!(folded(1, 0), [1.0, 1.0]);
        assert_eq!([folded(2, 0), folded(2, 1)], [[1.0, 0.0], [0.0, 1.0]]);
        for channels in [6, 8] {
            let all: Vec<_> = (0..channels).map(|loud| folded(channels, loud)).collect();
            assert_eq!(all[..6], [[1.0, 0.0], [0.0, 1.0], [half, half], [0.0, 0.0], [1.0, 0.0], [0.0, 1.0]]);
            assert!(channels == 6 || all[6..] == [[1.0, 0.0], [0.0, 1.0]]);
        }
    }

    /// The gain at `hz` of what [`Band`] gives the pad, read the way the
    /// pad reads it (every 16th sample), against the input's.
    fn band_gain_db(hz: f64) -> f64 {
        let mut band = Band::new();
        let tone = |i: usize| 0.5 * (2.0 * std::f64::consts::PI * hz * i as f64 / 48_000.0).sin();
        let picked: Vec<f64> = (0..48_000).map(|i| f64::from(band.push([tone(i) as f32; 2])[0])).step_by(16).collect();
        let tail = &picked[picked.len() / 2..];
        let power = tail.iter().map(|x| x * x).sum::<f64>() / tail.len() as f64;
        10.0 * (power / 0.125).log10()
    }

    #[test]
    fn band_passes_the_haptics_and_folds_nothing_back() {
        for hz in [30.0, 100.0, 250.0, 500.0, 1000.0] {
            let db = band_gain_db(hz);
            assert!(db.abs() < 0.3, "{hz} Hz: {db:.2} dB");
        }
        for hz in [1600.0, 2000.0, 2700.0, 3100.0, 4500.0, 9000.0] {
            let db = band_gain_db(hz);
            assert!(db < -38.0, "{hz} Hz folds back at {db:.1} dB");
        }
        let mut band = Band::new();
        let last = (0..2000).map(|_| band.push([0.003, -0.25])).last().unwrap();
        assert!((last[0] - 0.003).abs() < 1e-5 && (last[1] + 0.25).abs() < 1e-5, "{last:?}");
    }

    /// The end of a sound is still in the filter when the sound is over: so many frames of silence bring it out, and then nothing is left.
    #[test]
    fn the_band_says_when_a_sound_has_left_it() {
        let mut band = Band::new();
        assert_eq!(band.left, 0);
        let mut out = [0.0; 4 * BAND_TAPS];
        out[3] = 1.0;
        band.actuators(4, &mut out);
        assert_eq!(band.left, 1);
        let heard = out.chunks_exact(4).map(|frame| f64::from(frame[3])).sum::<f64>();
        assert!((heard - 1.0).abs() < 1e-4, "all of it but its last trace: {heard}");
        assert!(out.chunks_exact(4).all(|frame| frame[..3] == [0.0; 3]));
        band.push([0.0; 2]);
        assert_eq!((band.left, band.push([0.0; 2])), (0, [0.0; 2]));
    }

    /// Over USB, while the player plays on the pad, the title's rumble is
    /// played by it (the motors over HID stay still); otherwise, or over
    /// Bluetooth, the motors get it as before.
    #[test]
    fn rumble_goes_to_the_player_while_it_plays_on_the_pad() {
        let _one = one_at_a_time();
        let (mut wired, mut wireless) = (ReaderRumble::default(), ReaderRumble::default());
        show_player(true);
        assert_eq!(wired.motors(true, (0x8000, 0x4000)), (0, 0));
        assert_eq!(wanted_rumble(), (0x8000, 0x4000));
        assert_eq!(wireless.motors(false, (0x1000, 0)), (0x1000, 0), "Bluetooth keeps the motors");
        assert_eq!(wanted_rumble(), (0x8000, 0x4000), "a Bluetooth pad's rumble isn't played");
        let mut still = ReaderRumble::default();
        assert_eq!(still.motors(true, (0, 0)), (0, 0));
        assert_eq!(wanted_rumble(), (0x8000, 0x4000), "nor does another pad at rest stop it");
        show_player(false);
        assert_eq!(wired.motors(true, (0x2000, 0)), (0x2000, 0), "no player: the motors");
        assert_eq!(wanted_rumble(), (0, 0), "and the player plays none");
        show_player(true);
        assert_eq!(wired.motors(true, (0x2000, 0)), (0, 0));
        assert_eq!(wanted_rumble(), (0x2000, 0));
        drop(wired);
        assert_eq!(wanted_rumble(), (0, 0), "a pad that goes takes its rumble along");
        show_player(false);
    }

    fn zero_crossings(samples: impl Iterator<Item = f32>) -> usize {
        let mut last = 0f32;
        let mut n = 0;
        for s in samples {
            if (last < 0.0 && s >= 0.0) || (last > 0.0 && s <= 0.0) {
                n += 1;
            }
            if s != 0.0 {
                last = s;
            }
        }
        n
    }

    const HEAVY_ONLY: (u16, u16) = (0xFFFF, 0);

    /// The heavy motor shakes the left actuator at a low frequency, the
    /// light one the right actuator at a higher one, each as strong as its
    /// motor; the level glides to a change rather than click.
    #[test]
    fn the_rumble_is_played_as_a_wave_per_motor() {
        let mut synth = RumbleSynth::default();
        let channels = 4;
        let mut out = vec![0f32; RATE as usize * channels];
        synth.add(HEAVY_ONLY, channels, &mut out);
        let left = || out.chunks_exact(channels).map(|f| f[2]);
        let right = out.chunks_exact(channels).map(|f| f[3]);
        assert!(right.clone().all(|s| s == 0.0), "the light motor is still");
        assert!(out[2].abs() < 0.05, "the level glides in");
        let crossings = zero_crossings(left());
        let want = 2 * RUMBLE_LOW_HZ as usize;
        assert!(crossings.abs_diff(want) <= 2, "{crossings} crossings, want {want}");
        let peak = left().skip(RATE as usize / 2).fold(0f32, |m, s| m.max(s.abs()));
        assert!((peak - RUMBLE_FULL).abs() < 0.01, "peak {peak}");
        assert!(!out.chunks_exact(channels).any(|f| f[0] != 0.0 || f[1] != 0.0), "speaker untouched");
        // The light motor at half: the right actuator, faster, half as strong.
        let mut synth = RumbleSynth::default();
        let mut out = vec![0f32; RATE as usize * channels];
        synth.add((0, 0x8000), channels, &mut out);
        let right: Vec<f32> = out.chunks_exact(channels).map(|f| f[3]).collect();
        let crossings = zero_crossings(right.iter().copied());
        assert!(crossings.abs_diff(2 * RUMBLE_HIGH_HZ as usize) <= 2, "{crossings}");
        let peak = right[RATE as usize / 2..].iter().fold(0f32, |m, s| m.max(s.abs()));
        assert!((peak - RUMBLE_FULL * 0.5).abs() < 0.01, "peak {peak}");
    }

    /// A wave in two calls is the wave in one: no click between buffers.
    #[test]
    fn the_rumble_wave_runs_on_between_buffers() {
        let (mut one, mut two) = (RumbleSynth::default(), RumbleSynth::default());
        let mut whole = vec![0f32; 2000 * 4];
        one.add(HEAVY_ONLY, 4, &mut whole);
        let mut parts = vec![0f32; 2000 * 4];
        let (a, b) = parts.split_at_mut(777 * 4);
        two.add(HEAVY_ONLY, 4, a);
        two.add(HEAVY_ONLY, 4, b);
        assert!(whole.iter().zip(&parts).all(|(x, y)| (x - y).abs() < 1e-4));
    }

    /// The rumble adds to the haptics sound already there, within full scale,
    /// and dies away when the motors stop.
    #[test]
    fn the_rumble_mixes_with_the_haptics_and_stops() {
        let mut synth = RumbleSynth::default();
        let mut out = vec![0.9f32; RATE as usize * 4];
        synth.add(HEAVY_ONLY, 4, &mut out);
        assert!(out.iter().all(|s| (-1.0..=1.0).contains(s)));
        assert!(out.chunks_exact(4).any(|f| f[2] == 1.0), "clipped, not wrapped");
        assert!(synth.sounding(HEAVY_ONLY));
        let mut out = vec![0f32; RATE as usize / 10 * 4];
        synth.add((0, 0), 4, &mut out);
        assert!(out[out.len() - 4 + 2].abs() < 1e-3, "faded out");
        assert!(!synth.sounding((0, 0)));
    }

    #[test]
    fn one_bluetooth_pad_takes_the_stream_until_it_lets_go() {
        let owner = AtomicU64::new(0);
        assert!(take_turn(&owner, 7), "the first pad takes it");
        assert!(take_turn(&owner, 7), "and keeps it");
        assert!(!take_turn(&owner, 9), "a second pad does not share it");
        let _ = owner.compare_exchange(7, 0, Ordering::AcqRel, Ordering::Acquire);
        assert!(take_turn(&owner, 9), "the second takes it once the first lets go");
    }

    /// What waits in a ring of its own: `frames` pushed to it, of this loudness.
    fn pushed(ring: &Shared, frames: usize, level: f32) {
        let side = vec![level; frames];
        locked(ring).get_or_insert_with(|| Ring::new(RING)).push(&side, &side);
    }

    #[test]
    fn a_block_waits_for_a_half_more_and_a_short_sound_for_two_looks() {
        static TEST: Shared = Mutex::new(None);
        let (mut blocks, now) = (Blocks::default(), Instant::now());
        let mut look = |frames: usize| {
            pushed(&TEST, frames, 0.5);
            let mut out = [[9.0; 2]; 512];
            blocks.take(&TEST, &mut out, now);
            assert!(out.iter().all(|frame| *frame == [0.5; 2] || *frame == [0.0; 2]));
            out.iter().filter(|frame| frame[0] != 0.0).count()
        };
        // Two frames of the mixer's are not enough, three are; then what there is, to the last of it.
        assert_eq!([look(0), look(512), look(256), look(512), look(0), look(0)], [0, 0, 512, 512, 256, 0]);
        // It has run dry: it waits again. A sound of two frames and no more comes after two looks.
        assert_eq!([look(512), look(0), look(0), look(0)], [0, 0, 512, 0]);
    }

    #[test]
    fn the_wait_stays_short() {
        let start = Instant::now();
        let mut ring = Ring::new(64);
        // Silence in front of a sound goes, but for `keep` frames in all; the sound does not.
        ring.push(&[0.0; 20], &[0.0; 20]);
        ring.push(&[0.5; 4], &[0.5; 4]);
        ring.settle(8, start);
        assert_eq!(ring.len, 8);
        ring.settle(2, start);
        assert_eq!(ring.len, 4);
        // 30 frames that waited for all of a second: the newest `keep` of them stay.
        let mut ring = Ring::new(64);
        let loud: Vec<f32> = (1..=30).map(|i| i as f32).collect();
        ring.push(&loud, &loud);
        ring.settle(10, start);
        ring.settle(10, start + Duration::from_millis(500));
        assert_eq!(ring.len, 30);
        ring.settle(10, start + Duration::from_secs(1));
        let mut out = [[0.0; 2]; 10];
        assert_eq!((ring.pop_into(&mut out), ring.len, out[0][0]), (10, 0, 21.0));
        // One that ran low in that second keeps what it has.
        ring.settle(10, start + Duration::from_millis(1500));
        ring.push(&loud, &loud);
        ring.settle(10, start + Duration::from_secs(2));
        assert_eq!(ring.len, 30);
    }

    /// A pad on Bluetooth that has the stream counts as one that plays; while one on USB does, it does not get it.
    #[test]
    fn a_pad_on_bluetooth_streams_unless_one_on_usb_plays() {
        // Who plays, and whether the hook is in, are the process's.
        if !crate::alone(concat!(module_path!(), "::a_pad_on_bluetooth_streams_unless_one_on_usb_plays"), &[]) {
            return;
        }
        let (first, second) = (bt_id(), bt_id());
        HOOKED.store(true, Ordering::Release);
        assert!(!bt_plays(first) && !streams(), "the haptics are off");
        ACTIVE.store(true, Ordering::Release);
        assert!(!streams());
        assert!(bt_plays(first) && !bt_plays(second));
        assert!(streams() && !plays());
        show_player(true);
        assert!(!bt_plays(first) && streams() && plays());
        PLAYING.store(false, Ordering::Release);
        assert!(bt_plays(first));
        bt_yield(second);
        assert!(streams(), "it is not the second's to give up");
        bt_yield(first);
        assert!(!streams());
        assert!(bt_plays(second));
        bt_attach();
        bt_detach(second);
        assert!(!streams());
    }

    /// What the player chooses counts before the environment's word, and nothing chosen gives that its place back.
    #[test]
    fn the_players_choice_goes_first() {
        let _one = one_at_a_time();
        let db = |db: f32| 10f32.powf(db / 20.0);
        let close = |a: f32, b: f32| (a - b).abs() < 1e-4;
        for (chosen, plays) in [(0.0, 0.0), (6.0, 6.0), (100.0, 24.0), (-100.0, -24.0)] {
            set_gain(Some(chosen));
            assert!(close(gain(), db(plays)), "{chosen}");
        }
        set_gain(Some(f32::NAN));
        assert!(close(gain(), gain_from_env()));
        set_gain(None);
        assert!(close(gain(), gain_from_env()));
        for (chosen, setting) in [
            (Some(Some(false)), HapticsSetting::Off),
            (Some(Some(true)), HapticsSetting::ForceOn),
            (Some(None), HapticsSetting::Auto),
        ] {
            // (Without the hook a choice is only kept.)
            choose(chosen);
            assert_eq!(super::setting(), setting);
        }
        choose(None);
        assert_eq!(super::setting(), parse_haptics_setting(std::env::var("LARP_DS_HAPTICS").ok().as_deref()));
        assert!(!player_started_for_test());
    }

    /// The byte of the layers' gate is the title's own again whenever nothing plays.
    #[test]
    fn the_ps5s_layers_are_there_while_the_pad_plays() {
        let _one = one_at_a_time();
        // (Memory with a protection of its own: `patch` gives it that back.)
        let gate: &'static mut [u8; 2] = Box::leak(Box::new(PS5_LAYERS_GATE_BYTES));
        let at = gate.as_ptr() as usize;
        // SAFETY: that memory, which nobody else has.
        let is = || unsafe { std::ptr::read_volatile(at as *const [u8; 2]) };
        LAYERS_AT.store(at, Ordering::Release);
        for plays in [true, false, true, true, false, false] {
            show_player(plays);
            assert_eq!(is(), [if plays { PS5_LAYERS_ON } else { PS5_LAYERS_GATE_BYTES[0] }, 0x06]);
        }
        LAYERS_AT.store(0, Ordering::Release);
    }

    #[test]
    fn endpoint_names() {
        assert!(player::is_dualsense(
            "Speakers (DualSense Wireless Controller)"
        ));
        assert!(player::is_dualsense("Speakers (Wireless Controller)"));
        assert!(!player::is_dualsense("Speakers (Realtek(R) Audio)"));
    }

    #[test]
    fn endpoint_selection_skips_failing_and_stereo_endpoints_to_reach_usb_4ch() {
        let candidates = vec![
            (0u32, "Speakers (Realtek(R) Audio)".to_owned()),
            (1u32, "Speakers (Wireless Controller)".to_owned()),
            (2u32, "Headset (Wireless Controller)".to_owned()),
            (3u32, "Speakers (DualSense Wireless Controller)".to_owned()),
        ];
        let picked = player::select_endpoint(
            candidates,
            |&id, _| match id {
                1 => Err("AUDCLNT_E_DEVICE_INVALIDATED"),
                2 => Ok(2),
                3 => Ok(4),
                other => panic!("non-DualSense endpoint {other} should not be probed"),
            },
            |&id, _| Ok(id),
        );
        assert_eq!(
            picked,
            Some((3u32, "Speakers (DualSense Wireless Controller)".to_owned()))
        );

        // When every matching candidate fails or is non-4-channel, returns None cleanly.
        let none = player::select_endpoint(
            vec![
                (10u32, "Speakers (Wireless Controller)".to_owned()),
                (11u32, "Headset (DualSense Wireless Controller)".to_owned()),
            ],
            |&id, _| if id == 10 { Err("unavailable") } else { Ok(2) },
            |&id, _| -> Result<u32, &str> { panic!("endpoint {id} should not be started") },
        );
        assert_eq!(none, None);
    }

    #[test]
    fn endpoint_selection_tries_the_next_4ch_endpoint_when_the_first_fails_to_start() {
        let candidates = vec![
            (1u32, "Speakers (Wireless Controller)".to_owned()),
            (2u32, "Speakers (DualSense Wireless Controller)".to_owned()),
            (3u32, "Headset (DualSense Wireless Controller)".to_owned()),
        ];
        let mut started = Vec::new();
        let picked = player::select_endpoint(
            candidates,
            |_, _| Ok::<u16, &str>(4),
            |&id, _| {
                started.push(id);
                if id == 1 { Err("AUDCLNT_E_DEVICE_INVALIDATED") } else { Ok(id * 10) }
            },
        );
        assert_eq!(picked, Some((20u32, "Speakers (DualSense Wireless Controller)".to_owned())));
        assert_eq!(started, [1, 2], "none is started after one plays");

        // Every 4-channel endpoint failing to start leaves none, each tried once.
        let mut tried = Vec::new();
        let none = player::select_endpoint(
            vec![
                (5u32, "Speakers (Wireless Controller)".to_owned()),
                (6u32, "Speakers (DualSense Wireless Controller)".to_owned()),
            ],
            |_, _| Ok::<u16, &str>(4),
            |&id, _| -> Result<u32, &str> {
                tried.push(id);
                Err("AUDCLNT_E_DEVICE_IN_USE")
            },
        );
        assert_eq!(none, None);
        assert_eq!(tried, [5, 6]);
    }

    #[test]
    fn wake_player_interrupts_reconnect_wait_promptly() {
        use std::time::{Duration, Instant};

        let seq = wake_seq();
        let waker = std::thread::spawn(|| {
            std::thread::sleep(Duration::from_millis(20));
            wake_player();
        });
        let started = Instant::now();
        wait_for_retry(seq, Duration::from_secs(3));
        assert!(
            started.elapsed() < Duration::from_millis(500),
            "retry wait should wake promptly on USB reconnect or shutdown"
        );
        waker.join().unwrap();
    }

    /// They can be chosen while the game runs, so the hook is there with the haptics off too.
    #[test]
    fn the_mixers_hook_is_left_out_only_without_playstation_pads() {
        use playstation::Mode;

        for mode in [Mode::Off, Mode::Auto, Mode::Both, Mode::Native] {
            for (raw, wanted) in [("0", mode != Mode::Off), ("auto", mode != Mode::Off), ("1", true)] {
                assert_eq!(hook_wanted(parse_haptics_setting(Some(raw)), || mode), wanted, "{raw} {mode:?}");
            }
        }
        assert!(hook_wanted(HapticsSetting::ForceOn, || panic!("asked for: that is enough")));
    }

    #[test]
    fn haptics_env_parser_trims_whitespace() {
        assert_eq!(parse_haptics_setting(None), HapticsSetting::Auto);
        assert_eq!(parse_haptics_setting(Some("")), HapticsSetting::Auto);
        assert_eq!(parse_haptics_setting(Some("   ")), HapticsSetting::Auto);
        assert_eq!(parse_haptics_setting(Some("0")), HapticsSetting::Off);
        // Windows cmd `set LARP_DS_HAPTICS=0 && ...` leaves a trailing space.
        assert_eq!(parse_haptics_setting(Some("0 ")), HapticsSetting::Off);
        assert_eq!(parse_haptics_setting(Some(" off ")), HapticsSetting::Off);
        assert_eq!(parse_haptics_setting(Some("FALSE")), HapticsSetting::Off);
        assert_eq!(parse_haptics_setting(Some("1")), HapticsSetting::ForceOn);
        assert_eq!(parse_haptics_setting(Some("1 ")), HapticsSetting::ForceOn);
        assert_eq!(parse_haptics_setting(Some(" true ")), HapticsSetting::ForceOn);
    }

    #[test]
    fn the_gain_is_clamped() {
        let db = |db: f32| 10f32.powf(db / 20.0);
        let close = |a: f32, b: f32| (a - b).abs() < 1e-4;
        assert!(close(gain_from_text(Some("40")), db(24.0)));
        assert!(close(gain_from_text(Some("-100")), db(-24.0)));
        assert!(close(gain_from_text(Some(" 8 ")), db(8.0)));
        assert!(close(gain_from_text(Some("0")), 1.0));
        for junk in [None, Some(""), Some("x"), Some("NaN"), Some("inf")] {
            assert!(close(gain_from_text(junk), db(DEFAULT_GAIN_DB)), "{junk:?}");
        }
    }
}
