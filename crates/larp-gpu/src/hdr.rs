//! HDR10 presentation (`LARP_HDR=1`): queries the host display's HDR luminance
//! via `IDXGIOutput6::GetDesc1` for `XDisplayTryEnableHdrMode` and configures
//! the swap chain color space (`DXGI_COLOR_SPACE_RGB_FULL_G2084_NONE_P2020`).
//!
//! Ported from Darner (`host/hdr.rs`, GPL-3.0-or-later).

use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::time::{Duration, Instant};

use windows::Win32::Graphics::Dxgi::Common::{
    DXGI_COLOR_SPACE_RGB_FULL_G2084_NONE_P2020, DXGI_COLOR_SPACE_RGB_FULL_G22_NONE_P709,
    DXGI_FORMAT, DXGI_FORMAT_R10G10B10A2_UNORM,
};
use windows::Win32::Graphics::Dxgi::{
    CreateDXGIFactory1, DXGI_OUTPUT_DESC1, IDXGIFactory1, IDXGIOutput6, IDXGISwapChain3,
};
use windows::core::Interface;

static HDR_ACTIVE: AtomicBool = AtomicBool::new(false);

/// Whether HDR10 output was opted in via `LARP_HDR=1`.
pub fn hdr_enabled() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        std::env::var("LARP_HDR").is_ok_and(|v| asked_on(&v))
            || std::env::var("DARNER_HDR").is_ok_and(|v| asked_on(&v))
    })
}

/// Whether a `LARP_HDR` value asks for HDR10: `1`, the spaces around it
/// left out (a cmd line's `set LARP_HDR=1 && ...` leaves `1 `, which kept
/// HDR off with nothing said), as `LARP_HDR_PAPER_WHITE` is read.
fn asked_on(value: &str) -> bool {
    value.trim() == "1"
}

/// Whether the swap chain is currently presenting in HDR10 (PQ / BT.2020).
pub fn hdr_active() -> bool {
    HDR_ACTIVE.load(Ordering::Relaxed)
}

/// How HDR10 output stands, for the settings menu: empty with HDR not asked for.
pub fn status() -> String {
    if hdr_active() {
        format!("Active: HDR10 (paper white {:.0} nits).", paper_white())
    } else if hdr_enabled() {
        "Requested, but Windows HDR is off on this display (running SDR).".into()
    } else {
        String::new()
    }
}

/// SDR UI paper white brightness in nits on an HDR10 output, 80..=500:
/// `LARP_HDR_PAPER_WHITE`, else [`ask_paper_white`]'s (the F10 menu), else
/// `DARNER_HDR_PAPER_WHITE`, else 150. Read at every use, so a change from
/// the menu shows from the next frame.
pub fn paper_white() -> f32 {
    let (larp, darner) = paper_white_env();
    let asked = match PAPER_WHITE_ASKED.load(Ordering::Relaxed) {
        0 => None,
        bits => Some(f32::from_bits(bits)),
    };
    larp.or(asked).or(darner).unwrap_or(150.0)
}

fn paper_white_env() -> (Option<f32>, Option<f32>) {
    static ENV: OnceLock<(Option<f32>, Option<f32>)> = OnceLock::new();
    *ENV.get_or_init(|| {
        let var = |name| std::env::var(name).ok().as_deref().and_then(parse_paper_white);
        (var("LARP_HDR_PAPER_WHITE"), var("DARNER_HDR_PAPER_WHITE"))
    })
}

/// The paper white of the run's start, whatever the menu asks for since: the
/// neural renderer's exposure is made from it, and a HUD brightness moved
/// live must change neither its input nor its history.
pub(crate) fn scene_paper_white() -> f32 {
    let (larp, darner) = paper_white_env();
    larp.or(darner).unwrap_or(150.0)
}

/// The paper white asked for while running, as `f32` bits (0: none).
static PAPER_WHITE_ASKED: AtomicU32 = AtomicU32::new(0);

/// Sets the paper white while running (`None`: the default).
/// `LARP_HDR_PAPER_WHITE` wins over it.
pub fn ask_paper_white(nits: Option<f32>) {
    let bits = nits.and_then(held_paper_white).map_or(0, f32::to_bits);
    PAPER_WHITE_ASKED.store(bits, Ordering::Relaxed);
}

/// A paper white given as text: a finite number of nits, held to 80..=500.
pub fn parse_paper_white(text: &str) -> Option<f32> {
    text.trim().parse::<f32>().ok().and_then(held_paper_white)
}

fn held_paper_white(nits: f32) -> Option<f32> {
    nits.is_finite().then(|| nits.clamp(80.0, 500.0))
}

/// SMPTE ST 2084 constants.
const PQ_M1: f64 = 2610.0 / 16384.0;
const PQ_M2: f64 = 2523.0 / 4096.0 * 128.0;
const PQ_C1: f64 = 3424.0 / 4096.0;
const PQ_C2: f64 = 2413.0 / 4096.0 * 32.0;
const PQ_C3: f64 = 2392.0 / 4096.0 * 32.0;

/// Linear BT.709 to linear BT.2020 (rows applied to a column r, g, b).
const P709_TO_P2020: [[f64; 3]; 3] = [
    [0.6274039, 0.3292830, 0.0433131],
    [0.0690973, 0.9195404, 0.0113623],
    [0.0163914, 0.0880133, 0.8955953],
];

/// SMPTE ST 2084 inverse EOTF: nits (0 to 10000) to the 0 to 1 PQ signal.
fn pq_encode(nits: f64) -> f64 {
    let y = if nits.is_finite() { nits.clamp(0.0, 10000.0) / 10000.0 } else { 0.0 };
    let p = y.powf(PQ_M1);
    ((PQ_C1 + PQ_C2 * p) / (1.0 + PQ_C3 * p)).powf(PQ_M2)
}

/// An SDR colour (8-bit, gamma 2.2, BT.709) as an R10G10B10A2 word on an
/// HDR10 output: BT.2020 in PQ, its white at `white` nits.
pub(crate) fn pq_word([r, g, b]: [u8; 3], white: f32) -> u32 {
    let lin = [r, g, b].map(|c| (f64::from(c) / 255.0).powf(2.2));
    let code = |row: &[f64; 3]| {
        let l = row[0] * lin[0] + row[1] * lin[1] + row[2] * lin[2];
        (pq_encode(l * f64::from(white)) * 1023.0).round() as u32
    };
    let [cr, cg, cb] = P709_TO_P2020.each_ref().map(code);
    cr | cg << 10 | cb << 20 | 3 << 30
}

/// The present thread classifies each frame once. Only the timestamp crosses
/// to the settings thread. Zero means no world, so a run of world frames that
/// starts at the epoch is stored as 1.
struct WorldDraws {
    last: AtomicU64,
    since_ms: AtomicU64,
    epoch: OnceLock<Instant>,
}

impl WorldDraws {
    const fn new() -> Self {
        Self { last: AtomicU64::new(0), since_ms: AtomicU64::new(0), epoch: OnceLock::new() }
    }

    fn presented(&self, drawn: u64) -> bool {
        let world = drawn.saturating_sub(self.last.swap(drawn, Ordering::Relaxed)) >= 500;
        if world != (self.since_ms.load(Ordering::Relaxed) != 0) {
            let stamp = if world {
                self.epoch.get_or_init(Instant::now).elapsed().as_millis() as u64 + 1
            } else {
                0
            };
            self.since_ms.store(stamp, Ordering::Release);
        }
        world
    }

    fn elapsed(&self) -> Option<Duration> {
        let start = self.since_ms.load(Ordering::Acquire).checked_sub(1)?;
        Some(self.epoch.get()?.elapsed().saturating_sub(Duration::from_millis(start)))
    }
}

static WORLD: WorldDraws = WorldDraws::new();

/// At each present, on the present thread alone: `drawn` is the draws run on
/// the host so far. Whether the frame drew the world (500 draws or more).
pub fn presented(drawn: u64) -> bool {
    WORLD.presented(drawn)
}

/// How long the title has drawn its world without a break: none in menus and
/// loading screens, and none while nothing calls [`presented`].
pub fn world_drawn_for() -> Option<Duration> {
    WORLD.elapsed()
}

/// The startup HDR refresh (`LARP_HDR_REFRESH=0` turns it off): the title
/// sometimes misses its first HDR settings apply and shows a dim picture.
/// After two seconds of world draws its HDR black level is given one step
/// off for one settings apply and then put back, which makes the title take
/// its HDR settings again. With HDR10 not available it never starts.
///
/// Only the decisions are here; `larp_hle::settings` reads and writes the
/// title's settings block. Nothing happens until that side calls [`look`].
pub mod refresh {
    use std::sync::OnceLock;
    use std::sync::atomic::{AtomicU8, AtomicU32, Ordering};
    use std::time::Duration;

    /// For the world to draw.
    const WAITING: u8 = 0;
    /// Given one step off; the title's apply is to keep the step.
    const GIVEN: u8 = 1;
    /// Applied; the level goes back at the next pass.
    const BACK: u8 = 2;
    const DONE: u8 = 3;

    pub(super) struct Refresh {
        step: AtomicU8,
        /// The black level the step went from.
        from: AtomicU32,
    }

    /// The black level one step off, within 0 to 100.
    fn stepped(level: u32) -> u32 {
        if level < 100 { level + 1 } else { level - 1 }
    }

    impl Refresh {
        pub(super) const fn new() -> Self {
            Self { step: AtomicU8::new(WAITING), from: AtomicU32::new(0) }
        }

        pub(super) fn done(&self) -> bool {
            self.step.load(Ordering::Acquire) == DONE
        }

        fn finish(&self) {
            self.step.store(DONE, Ordering::Release);
        }

        /// `available` is fixed for the run; `active` may go off for a
        /// while (a resize, Alt+Enter), which only waits. A step already
        /// given is seen through even with HDR inactive.
        pub(super) fn look(&self, available: bool, active: bool, world: bool) -> bool {
            match self.step.load(Ordering::Acquire) {
                DONE => false,
                WAITING if !available => {
                    self.finish();
                    false
                }
                WAITING => active && world,
                _ => true,
            }
        }

        pub(super) fn next(&self, level: u32) -> Option<u32> {
            let from = self.from.load(Ordering::Relaxed);
            match self.step.load(Ordering::Acquire) {
                WAITING => {
                    self.from.store(level, Ordering::Relaxed);
                    // Before the level is given: the title may apply it inside the call.
                    self.step.store(GIVEN, Ordering::Release);
                    Some(stepped(level))
                }
                // The apply was not seen, but the title holds the step: back at the next pass.
                GIVEN if level == stepped(from) => {
                    self.step.store(BACK, Ordering::Release);
                    None
                }
                BACK if level == stepped(from) => {
                    self.finish();
                    Some(from)
                }
                // Not taken, or changed by the title since: left as it stands.
                _ => {
                    self.finish();
                    None
                }
            }
        }

        pub(super) fn applying(&self, level: u32) -> Option<u32> {
            if self.step.load(Ordering::Acquire) != GIVEN {
                return None;
            }
            let from = self.from.load(Ordering::Relaxed);
            let to = stepped(from);
            if level == from || level == to {
                self.step.store(BACK, Ordering::Release);
                Some(to)
            } else {
                self.finish();
                None
            }
        }

        pub(super) fn title_level(&self, was: u32) -> u32 {
            let from = self.from.load(Ordering::Relaxed);
            let given = matches!(self.step.load(Ordering::Acquire), GIVEN | BACK);
            if given && was == stepped(from) { from } else { was }
        }
    }

    static REFRESH: Refresh = Refresh::new();

    /// Whether an `LARP_HDR_REFRESH` value leaves the refresh on.
    pub(super) fn asked_on(value: &str) -> bool {
        !matches!(value.trim().to_ascii_lowercase().as_str(), "0" | "off" | "false" | "no")
    }

    fn enabled() -> bool {
        static ON: OnceLock<bool> = OnceLock::new();
        *ON.get_or_init(|| std::env::var("LARP_HDR_REFRESH").map_or(true, |v| asked_on(&v)))
    }

    /// At each settings pass of the title: whether [`next`] is to be asked,
    /// once the settings manager has nothing pending.
    pub fn look() -> bool {
        if REFRESH.done() {
            return false;
        }
        let available = enabled() && super::display_info().is_some();
        let world = super::world_drawn_for().is_some_and(|t| t >= Duration::from_secs(2));
        REFRESH.look(available, super::hdr_active(), world)
    }

    /// The HDR black level to give the title's settings manager now, from the
    /// one it holds. Call [`no_change`] if the manager took no change.
    pub fn next(level: u32) -> Option<u32> {
        REFRESH.next(level)
    }

    /// The manager took no change, so no apply comes.
    pub fn no_change() {
        REFRESH.finish();
    }

    /// In the title's settings apply, after the layer's own options are
    /// written: the black level to write over `level`, which would undo the step.
    pub fn applying(level: u32) -> Option<u32> {
        REFRESH.applying(level)
    }

    /// The title's own black level, given the one read from its block: the
    /// step is never to be remembered as the title's default.
    pub fn title_level(was: u32) -> u32 {
        REFRESH.title_level(was)
    }
}

fn output_desc() -> Option<DXGI_OUTPUT_DESC1> {
    unsafe {
        let factory: IDXGIFactory1 = CreateDXGIFactory1().ok()?;
        let adapter = factory.EnumAdapters1(0).ok()?;
        let output = adapter.EnumOutputs(0).ok()?;
        let output6: IDXGIOutput6 = output.cast().ok()?;
        output6.GetDesc1().ok()
    }
}

/// Host display HDR luminance `[min, max, max_full_frame]` in nits when
/// `LARP_HDR=1` and the Windows display is in HDR mode.
pub fn display_info() -> Option<[f32; 3]> {
    static INFO: OnceLock<Option<[f32; 3]>> = OnceLock::new();
    *INFO.get_or_init(|| {
        if !hdr_enabled() {
            return None;
        }
        let Some(d) = output_desc() else {
            tracing::warn!("HDR: could not query DXGI output; falling back to SDR");
            return None;
        };
        tracing::info!(
            color_space = d.ColorSpace.0,
            min_nits = d.MinLuminance,
            max_nits = d.MaxLuminance,
            max_full_nits = d.MaxFullFrameLuminance,
            "HDR display output queried via DXGI"
        );
        if d.ColorSpace != DXGI_COLOR_SPACE_RGB_FULL_G2084_NONE_P2020 {
            tracing::warn!(
                color_space = d.ColorSpace.0,
                "HDR: Windows display is not in HDR mode; falling back to SDR"
            );
            return None;
        }
        let override_max = std::env::var("LARP_HDR_MAX_NITS")
            .or_else(|_| std::env::var("DARNER_HDR_MAX_NITS"))
            .ok()
            .and_then(|v| v.trim().parse::<f32>().ok())
            .map(|n| n.clamp(200.0, 10_000.0));
        let min = if d.MinLuminance > 0.0 && d.MinLuminance.is_finite() {
            d.MinLuminance
        } else {
            0.001
        };
        let mut max = if d.MaxLuminance > 100.0 && d.MaxLuminance.is_finite() {
            d.MaxLuminance
        } else {
            1000.0
        };
        let mut max_full = if d.MaxFullFrameLuminance > 100.0 && d.MaxFullFrameLuminance.is_finite() {
            d.MaxFullFrameLuminance
        } else {
            max
        };
        if let Some(m) = override_max {
            max = m;
            max_full = max_full.min(m);
        }
        Some([min, max, max_full])
    })
}

/// Configures the swap chain color space for HDR10 when `LARP_HDR=1` is active
/// and the back buffer is 10-bit (`DXGI_FORMAT_R10G10B10A2_UNORM`).
pub(crate) fn apply_swap_chain(swap_chain: &IDXGISwapChain3, format: DXGI_FORMAT) {
    let want_hdr = display_info().is_some() && format == DXGI_FORMAT_R10G10B10A2_UNORM;
    let cs = if want_hdr {
        DXGI_COLOR_SPACE_RGB_FULL_G2084_NONE_P2020
    } else {
        DXGI_COLOR_SPACE_RGB_FULL_G22_NONE_P709
    };
    let ok = unsafe { swap_chain.SetColorSpace1(cs) }.is_ok();
    HDR_ACTIVE.store(want_hdr && ok, Ordering::Relaxed);
    if want_hdr {
        if ok {
            tracing::info!("swap chain: HDR10 (DXGI_COLOR_SPACE_RGB_FULL_G2084_NONE_P2020) active");
        } else {
            tracing::warn!("swap chain: SetColorSpace1(HDR10) failed; presenting SDR");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hdr_is_asked_for_by_1_with_spaces_around_it() {
        // `set LARP_HDR=1 && larp.exe ...` in cmd leaves `1 `.
        for v in ["1", "1 ", " 1", "\t1\r\n"] {
            assert!(asked_on(v), "{v:?} asks for HDR");
        }
        for v in ["", "0", " 0 ", "10", "on"] {
            assert!(!asked_on(v), "{v:?} does not");
        }
    }

    #[test]
    fn pq_matches_st_2084() {
        for (nits, code) in [(0.0, 0), (80.0, 497), (100.0, 520), (203.0, 594), (1000.0, 769), (10000.0, 1023)] {
            assert_eq!((pq_encode(nits) * 1023.0).round() as u32, code, "{nits} nits");
        }
        assert_eq!(pq_encode(f64::NAN), pq_encode(0.0));
        assert_eq!(pq_encode(20000.0), pq_encode(10000.0));
    }

    #[test]
    fn panel_white_is_paper_white_and_black_is_black() {
        let white = pq_word([255, 255, 255], 203.0);
        assert_eq!(white >> 30, 3);
        for channel in [white & 1023, (white >> 10) & 1023, (white >> 20) & 1023] {
            assert_eq!(channel, 594);
        }
        assert_eq!(pq_word([0, 0, 0], 203.0), 3 << 30);
    }

    #[test]
    fn paper_white_follows_the_menu_and_is_held_in_range() {
        for (text, nits) in [("203", Some(203.0)), (" 40 ", Some(80.0)), ("1000", Some(500.0))] {
            assert_eq!(parse_paper_white(text), nits, "{text:?}");
        }
        for text in ["", "bright", "NaN", "inf"] {
            assert_eq!(parse_paper_white(text), None, "{text:?}");
        }
        if std::env::var_os("LARP_HDR_PAPER_WHITE").is_some() || std::env::var_os("DARNER_HDR_PAPER_WHITE").is_some() {
            return;
        }
        for (asked, nits) in [(Some(203.0), 203.0), (Some(1e9), 500.0), (Some(f32::NAN), 150.0), (None, 150.0)] {
            ask_paper_white(asked);
            assert_eq!(paper_white(), nits, "{asked:?}");
            assert_eq!(scene_paper_white(), 150.0);
        }
    }

    #[test]
    fn world_draws_track_continuous_frames_and_reset_on_a_light_frame() {
        let world = WorldDraws::new();
        assert_eq!(world.elapsed(), None);
        assert!(!world.presented(499));
        assert!(world.presented(999));
        let start = world.since_ms.load(Ordering::Relaxed);
        assert_ne!(start, 0);
        assert!(world.elapsed().is_some());
        assert!(world.presented(1600));
        assert_eq!(world.since_ms.load(Ordering::Relaxed), start);
        assert!(!world.presented(2099));
        assert_eq!(world.elapsed(), None);
        assert!(world.presented(2599));
        assert!(!world.presented(0));
        assert_eq!(world.elapsed(), None);
    }

    #[test]
    fn hdr_refresh_steps_once_and_goes_back() {
        for (from, off) in [(50, 51), (0, 1), (100, 99)] {
            let r = refresh::Refresh::new();
            assert!(!r.look(true, false, true), "HDR off for a while only waits");
            assert!(!r.look(true, true, false));
            assert!(r.look(true, true, true));
            assert_eq!(r.next(from), Some(off));
            assert_eq!(r.title_level(off), from);
            assert_eq!(r.applying(from), Some(off));
            assert!(r.look(true, false, false), "a step given is seen through");
            assert_eq!(r.next(off), Some(from));
            assert!(r.done());
            assert_eq!(r.title_level(off), off);
            assert_eq!(r.applying(from), None);
        }
    }

    #[test]
    fn hdr_refresh_keeps_the_titles_own_changes() {
        // Never available: never starts.
        let r = refresh::Refresh::new();
        assert!(!r.look(false, false, true));
        assert!(r.done());
        // Changed in the apply itself.
        let r = refresh::Refresh::new();
        assert_eq!(r.next(50), Some(51));
        assert_eq!(r.applying(55), None);
        assert!(r.done());
        // Changed after it.
        let r = refresh::Refresh::new();
        assert_eq!(r.next(50), Some(51));
        assert_eq!(r.applying(50), Some(51));
        assert_eq!(r.title_level(55), 55);
        assert_eq!(r.next(55), None);
        assert!(r.done());
        // The apply hook did not run: taken, then back; or not taken at all.
        let r = refresh::Refresh::new();
        assert_eq!(r.next(50), Some(51));
        assert_eq!(r.next(51), None);
        assert_eq!(r.next(51), Some(50));
        let r = refresh::Refresh::new();
        assert_eq!(r.next(50), Some(51));
        assert_eq!(r.next(50), None);
        assert!(r.done());
    }

    #[test]
    fn hdr_refresh_is_on_unless_turned_off() {
        for v in ["0", " off ", "FaLsE", "NO"] {
            assert!(!refresh::asked_on(v), "{v:?}");
        }
        for v in ["", "1", "on", "invalid"] {
            assert!(refresh::asked_on(v), "{v:?}");
        }
    }
}
