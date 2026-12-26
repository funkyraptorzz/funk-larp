//! DualSense haptics and speaker over Bluetooth: the `PadHaptics` and `Pad`
//! submixes that [`crate::haptics`] plays on the pad's USB audio endpoint,
//! sent instead as HID output reports when the pad is connected over
//! Bluetooth, where Windows makes no audio endpoint for it. From Fidelity,
//! which has the haptics from larp-frontier (cuddlyblanket/larp-frontier
//! `main`, RC12) after larpcity/larp#3116 (a-elkaim), larpcity/larp#3351
//! (Fama Roman) and Chris346logo/dualsense-ps5-parity (GPL-3.0-or-later).
//! The speaker, the reports' layout, their even beat and the buffer
//! ([`buffer`]) are those of StuartVoid/dualsense-ps5-compatibility 1.2.3
//! (GPL-3.0-or-later), which has the haptics' layout from Sdore's SAxense,
//! the speaker's from awalol/DS5Dongle (MIT), and the buffer's meaning from
//! hiddengecko0451 (its issue 3) and vingt-2/dualsense-companion.
//!
//! A block is 10.67 ms: 32 stereo frames for the actuators at 3 kHz (they
//! reproduce little above 1.5 kHz; [`Decimator`] takes the submix down from
//! 48 kHz), and one 10 ms Opus frame for the speaker, into which the block's
//! 512 are squeezed ([`speaker_frame`]). It goes out as report `0x32` (142
//! bytes), or as `0x36` (398 bytes) while the speaker has something to say.
//! Sony documents neither.
//!
//! | Bytes | `0x32` | `0x36` |
//! |---|---|---|
//! | 1 | sequence in the high nibble, shared with the pad's `0x31` reports | the same |
//! | 2, 3 | packet `0x11` (bit 7 set), length 7 | the same |
//! | 4 | `0xFE` | the same |
//! | 5..9 | 0 | 48 each |
//! | 9 | the pad's haptics buffer ([`buffer`]) | 48 |
//! | 10 | block counter: +1 for each block sent | the same |
//! | 11, 12 | packet `0x12` (bit 7 set), length 64 | the same |
//! | 13..77 | the block, signed 8-bit, left first | the same |
//! | 77, 78 | | packet `0x13` (bit 7 set), length 200 |
//! | 79..279 | | the Opus frame |
//! | last 4 | CRC-32 seeded with `0xA2`, little-endian, as in `0x31` | the same |
//!
//! Silent blocks go on between sounds, as a USB stream does: a pad whose
//! reports stopped loses the start of the next sound, and a short one whole.
//!
//! A `0x31` report with `COMPATIBLE_VIBRATION | HAPTICS_SELECT` in its first
//! flags byte turns the actuators to rumble emulation and silences these
//! samples, so while they stream the reader sends its `0x31` reports without
//! those bits or motor speeds ([`for_audio_haptics`]), and the title's rumble
//! is played on the actuators instead ([`RumbleSynth`]): the heavy (low)
//! motor on the left actuator, the light (high) one on the right.

use std::sync::LazyLock;

/// Rate of the samples the pad takes.
pub(super) const RATE: u32 = 3_000;
/// The submix's rate over [`RATE`].
pub(super) const DECIMATE: usize = 16;
/// Stereo frames in one report, and the submix frames they come from.
pub(super) const REPORT_FRAMES: usize = 32;
pub(super) const SOURCE_FRAMES: usize = REPORT_FRAMES * DECIMATE;
/// How long one report plays (32 / 3000 s).
pub(super) const PERIOD_NS: u64 = REPORT_FRAMES as u64 * 1_000_000_000 / RATE as u64;
/// Report `0x32`'s length, CRC included, and report `0x36`'s.
const REPORT_LEN: usize = 142;
pub(super) const SPEAKER_REPORT_LEN: usize = 398;
/// The speaker's part of a report: 10 ms of stereo at 48 kHz, as one Opus frame.
const SPEAKER_FRAMES: usize = 480;
const OPUS_LEN: usize = 200;
const OPUS_BITS: u32 = OPUS_LEN as u32 * 8 * 100;
/// Silent blocks the speaker is still sent after its last sound.
const TAIL_BLOCKS: u32 = 3;
/// Below this a sample of the speaker's counts as silence (a step of 16 bits).
const HEARD: f32 = 1.0 / 32_768.0;

/// A block of a submix: stereo frames at 48 kHz.
pub(super) type Block = [[f32; 2]; SOURCE_FRAMES];

/// `LARP_DS_BT_BUFFER`: how much of the haptics the pad holds before it plays
/// them, about that many ms. Lower is felt sooner; higher rides out a link
/// that stalls for longer.
const BUFFER: u8 = 64;
const BUFFER_LEAST: u32 = 8;

fn buffer() -> u8 {
    static FROM_ENVIRONMENT: LazyLock<u8> = LazyLock::new(|| buffer_from_text(std::env::var("LARP_DS_BT_BUFFER").ok().as_deref()));
    *FROM_ENVIRONMENT
}

fn buffer_from_text(text: Option<&str>) -> u8 {
    text.and_then(|ms| ms.trim().parse::<u32>().ok()).map_or(BUFFER, |ms| ms.clamp(BUFFER_LEAST, u8::MAX.into()) as u8)
}

/// Taps of the low-pass filter in front of the decimation.
const TAPS: usize = 95;
/// Its cutoff, below the 1.5 kHz the 3 kHz samples can hold.
const CUTOFF_HZ: f32 = 1_300.0;
/// The rate it runs at.
const SOURCE_RATE: f32 = 48_000.0;

/// Rumble on the actuators: each motor as a tone, and how fast its level
/// follows the title's.
const HEAVY_HZ: f32 = 90.0;
const LIGHT_HZ: f32 = 180.0;
const ATTACK_MS: f32 = 4.0;
const RELEASE_MS: f32 = 18.0;
/// The rumble's level at full motor speed. The pad's own rumble emulation
/// drives the actuators hard, so at full speed the tones take full scale,
/// and a speed's level rises as its square root: half speed is already at
/// 71 %, as a motor at half speed is felt well above half as strong.
const RUMBLE_MIX: f32 = 1.0;

/// A low-pass FIR (windowed sinc, Blackman window) that keeps one stereo
/// frame of every [`DECIMATE`].
pub(super) struct Decimator {
    taps: [f32; TAPS],
    history: [[f32; 2]; TAPS],
    /// Where the next frame goes in `history`.
    at: usize,
    /// Frames since the last one kept.
    phase: usize,
}

impl Decimator {
    pub(super) fn new() -> Self {
        let mut taps = [0f32; TAPS];
        let middle = (TAPS - 1) as f32 / 2.0;
        let fc = CUTOFF_HZ / SOURCE_RATE;
        for (i, tap) in taps.iter_mut().enumerate() {
            let x = i as f32 - middle;
            let sinc = if x == 0.0 {
                2.0 * fc
            } else {
                (2.0 * std::f32::consts::PI * fc * x).sin() / (std::f32::consts::PI * x)
            };
            let w = 2.0 * std::f32::consts::PI * i as f32 / (TAPS - 1) as f32;
            let blackman = 0.42 - 0.5 * w.cos() + 0.08 * (2.0 * w).cos();
            *tap = sinc * blackman;
        }
        // Unity gain at 0 Hz.
        let sum: f32 = taps.iter().sum();
        for tap in &mut taps {
            *tap /= sum;
        }
        Self {
            taps,
            history: [[0.0; 2]; TAPS],
            at: 0,
            phase: 0,
        }
    }

    /// Takes one 48 kHz frame; every [`DECIMATE`]th call returns the
    /// filtered 3 kHz frame.
    pub(super) fn push(&mut self, frame: [f32; 2]) -> Option<[f32; 2]> {
        self.history[self.at] = frame;
        self.at = (self.at + 1) % TAPS;
        self.phase += 1;
        if self.phase < DECIMATE {
            return None;
        }
        self.phase = 0;
        let mut out = [0f32; 2];
        // The oldest frame is at `self.at`; the filter is symmetric, so the
        // order of the taps does not matter.
        for (k, tap) in self.taps.iter().enumerate() {
            let h = self.history[(self.at + k) % TAPS];
            out[0] += tap * h[0];
            out[1] += tap * h[1];
        }
        Some(out)
    }
}

/// The title's two motor speeds as tones at [`RATE`], their levels eased
/// toward the speeds asked for so a change does not click.
pub(super) struct RumbleSynth {
    phase: [f32; 2],
    level: [f32; 2],
}

impl RumbleSynth {
    pub(super) fn new() -> Self {
        Self {
            phase: [0.0; 2],
            level: [0.0; 2],
        }
    }

    /// The next frame for motor speeds `low` (heavy, left) and `high`
    /// (light, right), each `0..=65535`.
    pub(super) fn next(&mut self, low: u16, high: u16) -> [f32; 2] {
        let target = [
            (f32::from(low) / 65_535.0).sqrt(),
            (f32::from(high) / 65_535.0).sqrt(),
        ];
        let attack = 1.0 - (-1000.0 / (ATTACK_MS * RATE as f32)).exp();
        let release = 1.0 - (-1000.0 / (RELEASE_MS * RATE as f32)).exp();
        let mut out = [0f32; 2];
        for (side, hz) in [HEAVY_HZ, LIGHT_HZ].into_iter().enumerate() {
            let rate = if target[side] > self.level[side] {
                attack
            } else {
                release
            };
            self.level[side] += (target[side] - self.level[side]) * rate;
            out[side] = RUMBLE_MIX
                * self.level[side]
                * (2.0 * std::f32::consts::PI * self.phase[side]).sin();
            self.phase[side] = (self.phase[side] + hz / RATE as f32).fract();
        }
        out
    }
}

/// Above this a sample is bent toward full scale instead of cut off.
const SOFT_KNEE: f32 = 0.8;

/// `x` as is up to [`SOFT_KNEE`], then bent so it reaches full scale only
/// at infinity: the haptic sounds and the rumble add up past it.
pub(super) fn soft_clip(x: f32) -> f32 {
    let a = x.abs();
    if a <= SOFT_KNEE {
        return x;
    }
    let room = 1.0 - SOFT_KNEE;
    (SOFT_KNEE + room * ((a - SOFT_KNEE) / room).tanh()).copysign(x)
}

/// A sample as the pad takes it: signed 8 bits, clipped.
pub(super) fn to_s8(x: f32) -> i8 {
    (x * 127.0).round().clamp(-128.0, 127.0) as i8
}

/// Report `id` of `LEN` bytes with what both kinds have: the sequence `seq`
/// (0..=15), the block counter `counter`, the five bytes before that, and
/// the actuators' `frames`. Without its CRC ([`end`]).
fn begin<const LEN: usize>(id: u8, seq: u8, counter: u8, buffers: [u8; 5], frames: &[[i8; 2]; REPORT_FRAMES]) -> [u8; LEN] {
    let mut r = [0u8; LEN];
    r[0] = id;
    r[1] = (seq & 0x0F) << 4;
    r[2] = 0x11 | 0x80;
    r[3] = 7;
    r[4] = 0xFE;
    r[5..10].copy_from_slice(&buffers);
    r[10] = counter;
    r[11] = 0x12 | 0x80;
    r[12] = (REPORT_FRAMES * 2) as u8;
    for (to, frame) in r[13..].chunks_exact_mut(2).zip(frames) {
        to.copy_from_slice(&frame.map(|sample| sample as u8));
    }
    r
}

/// Puts the CRC at the end of `report`.
fn end<const LEN: usize>(mut report: [u8; LEN]) -> [u8; LEN] {
    let crc = crate::playstation::crc32(&[&[0xA2], &report[..LEN - 4]]);
    report[LEN - 4..].copy_from_slice(&crc.to_le_bytes());
    report
}

/// Report `0x32`: the actuators' `frames`, played `buffer` ms later or so.
fn haptics_report(seq: u8, counter: u8, buffer: u8, frames: &[[i8; 2]; REPORT_FRAMES]) -> [u8; REPORT_LEN] {
    end(begin(0x32, seq, counter, [0, 0, 0, 0, buffer], frames))
}

/// Report `0x36`: the same, and the speaker's Opus frame.
fn speaker_report(seq: u8, counter: u8, frames: &[[i8; 2]; REPORT_FRAMES], opus: &[u8; OPUS_LEN]) -> [u8; SPEAKER_REPORT_LEN] {
    let mut r = begin(0x36, seq, counter, [48; 5], frames);
    r[77] = 0x13 | 0x80;
    r[78] = OPUS_LEN as u8;
    r[79..79 + OPUS_LEN].copy_from_slice(opus);
    end(r)
}

/// A block of the speaker's sound as the 10 ms that the pad plays in that
/// time: its 512 frames squeezed into 480, interleaved.
fn speaker_frame(block: &Block) -> [f32; 2 * SPEAKER_FRAMES] {
    std::array::from_fn(|i| {
        let at = (i / 2) as f32 * (SOURCE_FRAMES - 1) as f32 / (SPEAKER_FRAMES - 1) as f32;
        let (from, part) = (at as usize, at.fract());
        let [a, b] = [from, (from + 1).min(SOURCE_FRAMES - 1)].map(|frame| block[frame][i % 2]);
        (a + (b - a) * part).clamp(-1.0, 1.0)
    })
}

/// What a pad is sent while it plays: a report for each block.
pub(super) struct Stream {
    decimator: Decimator,
    synth: RumbleSynth,
    encoder: larp_opus::Encoder,
    counter: u8,
    /// Blocks since the speaker's last sound.
    hushed: u32,
}

impl Stream {
    pub(super) fn new() -> Result<Self, larp_opus::Error> {
        Ok(Self {
            decimator: Decimator::new(),
            synth: RumbleSynth::new(),
            encoder: larp_opus::Encoder::new(48_000, 2, OPUS_BITS)?,
            counter: 0,
            hushed: TAIL_BLOCKS + 1,
        })
    }

    /// Writes the next report into `out` ([`SPEAKER_REPORT_LEN`] bytes or
    /// more, those behind the report 0): what is `felt`, at `gain`, with the
    /// title's `motors` (heavy, light), and what is `heard` from the speaker.
    pub(super) fn next(&mut self, seq: u8, felt: &Block, gain: f32, motors: (u16, u16), heard: &Block, out: &mut [u8]) {
        let mut frames = [[0i8; 2]; REPORT_FRAMES];
        let mut to = frames.iter_mut();
        for frame in felt {
            if let Some(shaped) = self.decimator.push(frame.map(|sample| sample * gain))
                && let Some(to) = to.next()
            {
                let tones = self.synth.next(motors.0, motors.1);
                *to = [0, 1].map(|side| to_s8(soft_clip(shaped[side] + tones[side])));
            }
        }
        self.hushed = if heard.iter().flatten().any(|sample| sample.abs() > HEARD) { 0 } else { self.hushed.saturating_add(1) };
        let mut opus = [0u8; OPUS_LEN];
        let speaks = self.hushed <= TAIL_BLOCKS && self.encoder.encode(&speaker_frame(heard), &mut opus) == Ok(OPUS_LEN);
        out.fill(0);
        if speaks {
            out[..SPEAKER_REPORT_LEN].copy_from_slice(&speaker_report(seq, self.counter, &frames, &opus));
        } else {
            out[..REPORT_LEN].copy_from_slice(&haptics_report(seq, self.counter, buffer(), &frames));
        }
        self.counter = self.counter.wrapping_add(1);
    }
}

/// A DualSense Bluetooth `0x31` report rewritten for streamed haptics: the
/// rumble-emulation bits (`COMPATIBLE_VIBRATION | HAPTICS_SELECT`) and the
/// motor speeds cleared, sequence `seq`, and the CRC made again. Anything
/// else (a USB report, a DualShock 4's) is left as it is.
pub(super) fn for_audio_haptics(report: &mut [u8], seq: u8) {
    if report.len() < 78 || report[0] != 0x31 {
        return;
    }
    report[1] = (seq & 0x0F) << 4;
    report[3] &= !0x03;
    report[5] = 0;
    report[6] = 0;
    let crc = crate::playstation::crc32(&[&[0xA2], &report[..74]]);
    report[74..78].copy_from_slice(&crc.to_le_bytes());
}

#[cfg(test)]
mod tests {
    use super::*;

    fn is_ended(r: &[u8], len: usize) {
        let crc = crate::playstation::crc32(&[&[0xA2], &r[..len - 4]]);
        assert_eq!(r[len - 4..len], crc.to_le_bytes());
        assert!(r[len..].iter().all(|&byte| byte == 0));
    }

    #[test]
    fn a_haptics_report_is_laid_out_as_the_pad_reads_it() {
        let mut frames = [[0i8; 2]; REPORT_FRAMES];
        (frames[0], frames[31]) = ([1, 2], [3, -1]);
        let r = haptics_report(0x17, 200, 64, &frames);
        assert_eq!(r[..13], [0x32, 0x70, 0x91, 7, 0xFE, 0, 0, 0, 0, 64, 200, 0x92, 64]);
        assert_eq!((r[13], r[14], r[75], r[76], r[77]), (1, 2, 3, 0xFF, 0));
        assert_eq!(r.len(), 142);
        is_ended(&r, 142);
    }

    #[test]
    fn a_speaker_report_has_the_haptics_and_one_opus_frame() {
        let r = speaker_report(1, 17, &[[5; 2]; REPORT_FRAMES], &[0xAB; OPUS_LEN]);
        assert_eq!(r[..13], [0x36, 0x10, 0x91, 7, 0xFE, 48, 48, 48, 48, 48, 17, 0x92, 64]);
        assert_eq!((r[13], r[76], r[77], r[78]), (5, 5, 0x93, 200));
        assert_eq!((r[79], r[278], r[279]), (0xAB, 0xAB, 0));
        assert_eq!(r.len(), 398);
        is_ended(&r, 398);
    }

    #[test]
    fn the_speakers_frame_spans_the_block() {
        let block: Block = std::array::from_fn(|i| [i as f32 / 511.0, -(i as f32) / 511.0]);
        let f = speaker_frame(&block);
        assert_eq!([f[0], f[1], f[958], f[959]], [0.0, 0.0, 1.0, -1.0]);
        assert!(f.chunks_exact(2).all(|side| side[0] == -side[1]));
        assert_eq!(speaker_frame(&[[3.0, -3.0]; SOURCE_FRAMES])[..2], [1.0, -1.0]);
    }

    /// Haptics alone go out as 0x32, whether there is something to feel or not; while the speaker has a sound, and three blocks more, as 0x36.
    #[test]
    fn the_stream_goes_on_in_silence_and_speaks_while_there_is_something_to_say() {
        let (silence, loud) = ([[0f32; 2]; SOURCE_FRAMES], [[0.5f32, -0.5]; SOURCE_FRAMES]);
        let mut stream = Stream::new().unwrap();
        let mut decoder = larp_opus::Decoder::new(48_000, 2).unwrap();
        let mut out = vec![0xEE_u8; 547];
        let mut ids = Vec::new();
        for (turn, heard) in [&silence, &loud, &loud, &silence, &silence, &silence, &silence].into_iter().enumerate() {
            stream.next(turn as u8, &silence, 10.0, (0, 0), heard, &mut out);
            assert_eq!((out[1], out[10]), ((turn as u8) << 4, turn as u8));
            assert!(out[13..77].iter().all(|&sample| sample == 0), "nothing to feel");
            is_ended(&out, if out[0] == 0x36 { 398 } else { 142 });
            if out[0] == 0x36 {
                assert_eq!(decoder.decode(&out[79..279], 480, &mut [0.0; 960]), Ok(480));
            }
            ids.push(out[0]);
        }
        assert_eq!(ids, [0x32, 0x36, 0x36, 0x36, 0x36, 0x36, 0x32]);
        // The gain, on both sides; and the heavy motor on the left one alone.
        for _ in 0..3 {
            stream.next(0, &[[0.04, -0.04]; SOURCE_FRAMES], 10.0, (0, 0), &silence, &mut out);
        }
        assert_eq!([out[75] as i8, out[76] as i8], [51, -51]);
        let mut stream = Stream::new().unwrap();
        let mut peak = [0i8; 2];
        for _ in 0..20 {
            stream.next(0, &silence, 10.0, (65_535, 0), &silence, &mut out);
            for pair in out[13..77].chunks_exact(2) {
                peak = [0, 1].map(|side| peak[side].max((pair[side] as i8).saturating_abs()));
            }
        }
        assert!(peak[0] > 100 && peak[1] == 0, "{peak:?}");
    }

    #[test]
    fn the_buffer_is_8_to_255_and_64_by_itself() {
        let all = [(None, 64), (Some(""), 64), (Some("x"), 64), (Some(" 32 "), 32), (Some("16"), 16), (Some("0"), 8), (Some("1000"), 255), (Some("-1"), 64)];
        for (text, want) in all {
            assert_eq!(buffer_from_text(text), want, "{text:?}");
        }
    }

    #[test]
    fn the_crc_matches_the_one_sony_s_reports_carry() {
        // The CRC-32 state after the header byte 0xA2 alone is 0xEADA2D49
        // inverted (the seed ds5-bt-haptics starts from).
        let mut crc = !0u32;
        crc ^= 0xA2;
        for _ in 0..8 {
            crc = (crc >> 1) ^ (0xEDB8_8320 & (crc & 1).wrapping_neg());
        }
        assert_eq!(crc, !0xEADA_2D49);
    }

    #[test]
    fn a_0x31_report_loses_its_rumble_bits_and_motors_and_keeps_the_rest() {
        let mut r = crate::playstation::rumble_report_with_lightbar(
            crate::playstation::Sony::DualSense,
            true,
            547,
            0xFFFF,
            0x8000,
            Default::default(),
            Some([1, 2, 3]),
        );
        assert_eq!(r[3] & 0x03, 0x03);
        for_audio_haptics(&mut r, 5);
        assert_eq!(r[1], 0x50);
        assert_eq!(r[3] & 0x03, 0);
        assert_eq!((r[5], r[6]), (0, 0));
        assert_eq!(r[4] & 0x04, 0x04, "the light bar stays");
        let crc = crate::playstation::crc32(&[&[0xA2], &r[..74]]);
        assert_eq!(&r[74..78], &crc.to_le_bytes());
        assert_eq!(r.len(), 547);
        let mut usb = vec![0x02u8; 48];
        for_audio_haptics(&mut usb, 5);
        assert!(usb.iter().all(|&b| b == 0x02), "a USB report is left alone");
    }

    #[test]
    fn the_decimator_keeps_one_frame_in_sixteen_and_passes_low_tones() {
        let mut d = Decimator::new();
        let mut kept = Vec::new();
        // 200 Hz at 48 kHz, one second.
        for n in 0..48_000 {
            let s = (2.0 * std::f32::consts::PI * 200.0 * n as f32 / SOURCE_RATE).sin();
            if let Some(f) = d.push([s, -s]) {
                kept.push(f);
            }
        }
        assert_eq!(kept.len(), 3_000);
        let peak = kept[100..].iter().map(|f| f[0].abs()).fold(0.0, f32::max);
        assert!((0.95..=1.05).contains(&peak), "200 Hz kept at {peak}");
        assert!(
            kept[100..].iter().all(|f| (f[0] + f[1]).abs() < 1e-5),
            "channels stay apart"
        );
    }

    #[test]
    fn the_decimator_stops_tones_the_pad_cannot_hold() {
        let mut d = Decimator::new();
        let mut peak = 0f32;
        // 2.9 kHz would fold to 100 Hz at 3 kHz.
        for n in 0..48_000 {
            let s = (2.0 * std::f32::consts::PI * 2_900.0 * n as f32 / SOURCE_RATE).sin();
            if let Some(f) = d.push([s, s]) {
                if n > 4_800 {
                    peak = peak.max(f[0].abs());
                }
            }
        }
        assert!(peak < 0.01, "2.9 kHz left at {peak}");
    }

    #[test]
    fn soft_clip_bends_only_near_full_scale() {
        assert_eq!(soft_clip(0.5), 0.5);
        assert_eq!(soft_clip(-0.8), -0.8);
        assert!(soft_clip(1.0) > 0.9 && soft_clip(1.0) < 1.0);
        assert!(soft_clip(-100.0) >= -1.0);
        assert!(soft_clip(0.9) < soft_clip(1.2));
    }

    #[test]
    fn samples_are_clipped_to_eight_bits() {
        assert_eq!(to_s8(0.0), 0);
        assert_eq!(to_s8(1.0), 127);
        assert_eq!(to_s8(-1.0), -127);
        assert_eq!(to_s8(4.0), 127);
        assert_eq!(to_s8(-4.0), -128);
        assert_eq!(to_s8(0.5), 64);
    }

    #[test]
    fn rumble_eases_in_and_out_and_puts_each_motor_on_its_side() {
        let mut s = RumbleSynth::new();
        let first = s.next(65_535, 0);
        assert!(first[0].abs() < 0.2, "no click at the start: {first:?}");
        let mut peak = [0f32; 2];
        for _ in 0..300 {
            let f = s.next(65_535, 0);
            peak = [peak[0].max(f[0].abs()), peak[1].max(f[1].abs())];
        }
        assert!(
            peak[0] > 0.6 && peak[0] <= RUMBLE_MIX + 1e-3,
            "heavy motor on the left: {peak:?}"
        );
        assert_eq!(peak[1], 0.0, "nothing on the right");
        for _ in 0..3_000 {
            s.next(0, 0);
        }
        assert_eq!(to_s8(s.next(0, 0)[0]), 0, "it stops once the motors do");
    }

    #[test]
    fn a_report_lasts_its_frames() {
        assert_eq!(SOURCE_FRAMES, 512);
        assert_eq!(PERIOD_NS, 10_666_666);
    }
}
