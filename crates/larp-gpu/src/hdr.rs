//! HDR10 presentation (`LARP_HDR=1`): queries the host display's HDR luminance
//! via `IDXGIOutput6::GetDesc1` for `XDisplayTryEnableHdrMode` and configures
//! the swap chain color space (`DXGI_COLOR_SPACE_RGB_FULL_G2084_NONE_P2020`).
//!
//! Ported from Darner (`host/hdr.rs`, GPL-3.0-or-later).
//!
//! `LARP_RENODX=1` on top of it ([`renodx_asked`]) puts the RenoDX tone map
//! of sov87/hdr-larp (GPL-3.0-or-later) in the title's last passes:
//! `shaders/replace/renodx/`, chosen by `crate::shader_replace`, its live
//! values kept here.

use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::time::{Duration, Instant};

use windows::Win32::Graphics::Direct3D12::ID3D12Resource;
use windows::Win32::Graphics::Dxgi::Common::{
    DXGI_COLOR_SPACE_RGB_FULL_G2084_NONE_P2020, DXGI_COLOR_SPACE_RGB_FULL_G22_NONE_P709,
    DXGI_FORMAT, DXGI_FORMAT_R10G10B10A2_UNORM,
};
use windows::Win32::Graphics::Dxgi::{
    CreateDXGIFactory1, DXGI_HDR_METADATA_HDR10, DXGI_HDR_METADATA_TYPE_HDR10, DXGI_OUTPUT_DESC1,
    IDXGIFactory1, IDXGIOutput6, IDXGISwapChain3, IDXGISwapChain4,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::core::{Interface, w};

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

/// Prefer the first HDR10 output across all adapters, including integrated graphics.
fn output_desc() -> Option<DXGI_OUTPUT_DESC1> {
    let mut all = Vec::new();
    // SAFETY: DXGI calls on interfaces we own.
    unsafe {
        let factory: IDXGIFactory1 = CreateDXGIFactory1().ok()?;
        for a in 0.. {
            let Ok(adapter) = factory.EnumAdapters1(a) else { break };
            for o in 0.. {
                let Ok(output) = adapter.EnumOutputs(o) else { break };
                all.extend(output.cast::<IDXGIOutput6>().ok().and_then(|o6| o6.GetDesc1().ok()));
            }
        }
    }
    let picked = pick_output(&all, |d| d.ColorSpace == DXGI_COLOR_SPACE_RGB_FULL_G2084_NONE_P2020)?;
    Some(all[picked])
}

fn pick_output<T>(all: &[T], hdr: impl Fn(&T) -> bool) -> Option<usize> {
    all.iter().position(hdr).or((!all.is_empty()).then_some(0))
}

/// BT.2020 primaries, D65 white and the display's own luminance limits.
fn metadata([min, max, max_full]: [f32; 3]) -> DXGI_HDR_METADATA_HDR10 {
    // Chromaticities in units of 0.00002.
    let xy = |x: f64, y: f64| [(x * 50000.0).round() as u16, (y * 50000.0).round() as u16];
    let nits = |n: f32| n.clamp(0.0, 10000.0).round() as u16;
    DXGI_HDR_METADATA_HDR10 {
        RedPrimary: xy(0.708, 0.292),
        GreenPrimary: xy(0.170, 0.797),
        BluePrimary: xy(0.131, 0.046),
        WhitePoint: xy(0.3127, 0.3290),
        MaxMasteringLuminance: max.clamp(0.0, 10000.0).round() as u32,
        // In units of 0.0001 nits.
        MinMasteringLuminance: (min.clamp(0.0, 1.0) * 10000.0).round() as u32,
        MaxContentLightLevel: nits(max),
        MaxFrameAverageLightLevel: nits(max_full),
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
            if let (Some(info), Ok(sc4)) = (display_info(), swap_chain.cast::<IDXGISwapChain4>()) {
                let m = metadata(info);
                // SAFETY: the C layout contains only contiguous u16 and u32 fields.
                // The metadata stays alive through the call.
                let set = unsafe {
                    let bytes = std::slice::from_raw_parts(
                        std::ptr::from_ref(&m).cast::<u8>(),
                        std::mem::size_of_val(&m),
                    );
                    sc4.SetHDRMetaData(DXGI_HDR_METADATA_TYPE_HDR10, Some(bytes))
                };
                if let Err(e) = set {
                    tracing::debug!(error = %e, "swap chain: HDR10 metadata not set");
                }
            }
            tracing::info!("swap chain: HDR10 (DXGI_COLOR_SPACE_RGB_FULL_G2084_NONE_P2020) active");
        } else {
            tracing::warn!("swap chain: SetColorSpace1(HDR10) failed; presenting SDR");
        }
    }
}

/// The raw SRV `t247 space1` a RenoDX shader reads its live values from
/// (`shaders/replace/renodx/renodx_constants.hlsli`): the layer's own, below
/// the slots of `larp_shader::emit` (248 up).
pub const SLOT_RENODX: u8 = 247;

/// The curve that takes the picture to the display's peak, numbered as in
/// hdr-larp and in the shaders.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum ToneMap {
    /// The title's own curve, held to the peak.
    VanillaPlus = 0,
    RenoDrt = 1,
    Neutwo = 5,
    ExpRolloff = 6,
    /// hdr-larp's PsychoV35 perceptual curve (finite cone response).
    PsychoV35 = 7,
}

impl ToneMap {
    pub const ALL: [(ToneMap, &'static str); 5] = [
        (ToneMap::RenoDrt, "renodrt"),
        (ToneMap::Neutwo, "neutwo"),
        (ToneMap::PsychoV35, "psychov35"),
        (ToneMap::ExpRolloff, "exprolloff"),
        (ToneMap::VanillaPlus, "vanilla+"),
    ];

    pub fn parse(text: &str) -> Option<ToneMap> {
        Self::ALL.iter().find(|(_, name)| text.trim().eq_ignore_ascii_case(name)).map(|&(t, _)| t)
    }

    pub fn name(self) -> &'static str {
        Self::ALL.iter().find(|(t, _)| *t == self).map_or("", |&(_, name)| name)
    }
}

/// What a `LARP_RENODX` value asks for: `None` off, else on, with the curve
/// it names if it names one.
fn parse_renodx(value: &str) -> Option<Option<ToneMap>> {
    match value.trim().to_ascii_lowercase().as_str() {
        "1" | "on" | "true" | "yes" => Some(None),
        name => ToneMap::parse(name).map(Some),
    }
}

fn renodx_env() -> Option<Option<ToneMap>> {
    static ENV: OnceLock<Option<Option<ToneMap>>> = OnceLock::new();
    *ENV.get_or_init(|| std::env::var("LARP_RENODX").ok().as_deref().and_then(parse_renodx))
}

/// Whether the native RenoDX tone map is asked for: `LARP_RENODX=1` (or a
/// curve's name) with `LARP_HDR=1`. Fixed for the run, since it chooses
/// shaders; off unless asked for.
pub fn renodx_asked() -> bool {
    hdr_enabled() && renodx_env().is_some()
}

/// Whether the ReShade add-on hdr-larp is in the process. It hooks the same
/// three passes, so the native path then stays out of them. Looked for again
/// until found: ReShade loads its add-ons with the first device.
fn external_renodx() -> bool {
    static FOUND: AtomicBool = AtomicBool::new(false);
    if FOUND.load(Ordering::Relaxed) {
        return true;
    }
    // SAFETY: a plain query by a static name.
    let found = unsafe { GetModuleHandleW(w!("larp-hdr.addon64")) }.is_ok();
    if found && !FOUND.swap(true, Ordering::Relaxed) {
        tracing::info!("RenoDX: the ReShade add-on larp-hdr.addon64 is loaded; the native tone map stays off");
    }
    found
}

/// Whether the RenoDX shaders are to be used: asked for, on a display in HDR
/// mode, and no ReShade add-on does the same.
pub(crate) fn renodx_in_use() -> bool {
    renodx_asked() && display_info().is_some() && !external_renodx()
}

/// Whether RenoDX shapes the frames presented now.
fn renodx_live() -> bool {
    hdr_active() && renodx_in_use()
}

/// How the native RenoDX tone map stands, for the settings menu: empty when
/// it is not asked for.
pub fn renodx_status() -> String {
    if !renodx_asked() {
        String::new()
    } else if external_renodx() {
        "Off: the ReShade add-on larp-hdr.addon64 does it.".into()
    } else if !renodx_live() {
        "No effect while HDR10 is inactive.".into()
    } else {
        format!("Active: {}.", tone_map().name())
    }
}

/// A live RenoDX value. Each is `(default, least, most)` in [`RenoDx::range`];
/// a default of 0 for nits, `WhiteClip` and `ShoulderStart` means automatic.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(usize)]
pub enum RenoDx {
    /// The display's peak in nits (automatic: what Windows reports, or
    /// `LARP_HDR_MAX_NITS`).
    PeakNits,
    /// The scene's paper white in nits.
    GameNits,
    /// The interface's white in nits (automatic: [`paper_white`]).
    UiNits,
    Exposure,
    Highlights,
    Shadows,
    Contrast,
    Saturation,
    HighlightSaturation,
    Blowout,
    /// The black floor: how far the darkest values are pulled to black.
    Flare,
    HueCorrection,
    /// How much of the title's own colour grade is kept.
    GradeStrength,
    Vignette,
    /// The title's dark screen edges.
    Gradient,
    /// In paper whites.
    WhiteClip,
    /// As a share of the peak.
    ShoulderStart,
    /// PsychoV35's cone response exponent.
    PsychovConeExponent,
    /// PsychoV35's knee, as a share of the peak.
    PsychovAdaptiveAnchor,
    /// PsychoV35's gamut compression (0..1).
    PsychovGamutCompression,
    /// PsychoV35's target gamut (0 BT.709, 1 BT.2020).
    PsychovTargetGamut,
}

const RENODX_VALUES: usize = RenoDx::PsychovTargetGamut as usize + 1;

impl RenoDx {
    /// hdr-larp's defaults and sliders, but for the vignette and the screen
    /// gradient, which it takes out: here the title's stay, and
    /// `LARP_NO_VIGNETTE` and `LARP_NO_SCREEN_GRADIENT` take them out.
    pub const fn range(self) -> (f32, f32, f32) {
        match self {
            RenoDx::PeakNits => (0.0, 200.0, 4000.0),
            RenoDx::GameNits => (203.0, 80.0, 500.0),
            RenoDx::UiNits => (0.0, 50.0, 500.0),
            RenoDx::Exposure
            | RenoDx::Highlights
            | RenoDx::Shadows
            | RenoDx::Contrast
            | RenoDx::Saturation
            | RenoDx::HighlightSaturation => (1.0, 0.0, 2.0),
            RenoDx::Blowout | RenoDx::Flare => (0.0, 0.0, 1.0),
            RenoDx::HueCorrection => (0.75, 0.0, 1.0),
            RenoDx::GradeStrength | RenoDx::Vignette | RenoDx::Gradient => (1.0, 0.0, 1.0),
            RenoDx::WhiteClip => (0.0, 4.0, 50.0),
            RenoDx::ShoulderStart => (0.0, 0.15, 0.80),
            RenoDx::PsychovConeExponent => (2.0, 0.1, 4.0),
            RenoDx::PsychovAdaptiveAnchor => (0.18, 0.0, 1.0),
            RenoDx::PsychovGamutCompression | RenoDx::PsychovTargetGamut => (1.0, 0.0, 1.0),
        }
    }

    fn held(self, value: f32) -> Option<f32> {
        let (_, least, most) = self.range();
        value.is_finite().then(|| value.clamp(least, most))
    }
}

/// The bits of no value asked for (a NaN, which [`RenoDx::held`] never gives).
const UNASKED: u32 = u32::MAX;
static RENODX_ASKED: [AtomicU32; RENODX_VALUES] = [const { AtomicU32::new(UNASKED) }; RENODX_VALUES];
/// The curve asked for while running (`UNASKED`: none).
static TONE_MAP_ASKED: AtomicU32 = AtomicU32::new(UNASKED);

/// Sets a live RenoDX value, held to its range (`None`: its default). Shows
/// from the next frame; does nothing while the tone map is not in use.
pub fn ask_renodx(which: RenoDx, value: Option<f32>) {
    let bits = value.and_then(|v| which.held(v)).map_or(UNASKED, f32::to_bits);
    RENODX_ASKED[which as usize].store(bits, Ordering::Relaxed);
}

/// Sets the curve while running (`None`: RenoDRT). One named by
/// `LARP_RENODX` wins over it.
pub fn ask_tone_map(curve: Option<ToneMap>) {
    TONE_MAP_ASKED.store(curve.map_or(UNASKED, |t| t as u32), Ordering::Relaxed);
}

fn tone_map() -> ToneMap {
    let asked = TONE_MAP_ASKED.load(Ordering::Relaxed);
    renodx_env()
        .flatten()
        .or_else(|| ToneMap::ALL.iter().find(|(t, _)| *t as u32 == asked).map(|&(t, _)| t))
        .unwrap_or(ToneMap::RenoDrt)
}

fn renodx_value(which: RenoDx) -> f32 {
    match RENODX_ASKED[which as usize].load(Ordering::Relaxed) {
        UNASKED => which.range().0,
        bits => f32::from_bits(bits),
    }
}

/// The white of the title's interface plane on an HDR10 output: RenoDX's own
/// when it is set and in use, else [`paper_white`].
pub(crate) fn ui_white() -> f32 {
    let asked = renodx_value(RenoDx::UiNits);
    if asked > 0.0 && renodx_live() { asked } else { paper_white() }
}

/// What became of the two programs that share the output's black point: the
/// display output (`6c948c6e56430fb7`) has ours, the interface's
/// (`886e627be0526323`) kept the title's.
static OUTPUT_OURS: AtomicBool = AtomicBool::new(false);
static INTERFACE_TITLES: AtomicBool = AtomicBool::new(false);

/// Whether our shader went in for one of those two programs (`output`, else
/// the interface's).
pub(crate) fn renodx_pass_made(output: bool, ours: bool) {
    if output {
        OUTPUT_OURS.store(ours, Ordering::Relaxed);
    } else if !ours {
        INTERFACE_TITLES.store(true, Ordering::Relaxed);
    }
}

/// Dwords of the live values' buffer; the shaders' list names 25.
const RENODX_WORDS: usize = 26;

/// The live values as `renodx_constants.hlsli` lists them. All zeros when not
/// `live`, which the shaders take as off.
fn renodx_words(live: bool, true_black: bool, strip: u32, display_peak: f32) -> [u32; RENODX_WORDS] {
    let mut words = [0; RENODX_WORDS];
    // The strips stand with the tone map off too: the programs they were
    // patched into are replaced either way.
    words[19] = strip;
    if !live {
        return words;
    }
    let value = |which| renodx_value(which);
    let peak = match value(RenoDx::PeakNits) {
        0.0 => RenoDx::PeakNits.held(display_peak).unwrap_or(1000.0),
        asked => asked,
    };
    let ui = match value(RenoDx::UiNits) {
        0.0 => paper_white(),
        asked => asked,
    };
    words[0] = 1;
    words[1] = tone_map() as u32;
    let floats = [
        (2, peak),
        (3, value(RenoDx::GameNits)),
        (4, value(RenoDx::Exposure)),
        (5, value(RenoDx::Highlights)),
        (6, value(RenoDx::Shadows)),
        (7, value(RenoDx::Contrast)),
        (8, value(RenoDx::Saturation)),
        (9, value(RenoDx::HighlightSaturation)),
        (10, value(RenoDx::Blowout)),
        (11, value(RenoDx::Flare)),
        (12, value(RenoDx::HueCorrection)),
        (13, value(RenoDx::GradeStrength)),
        (14, value(RenoDx::Vignette)),
        (15, value(RenoDx::Gradient)),
        (16, ui),
        (17, value(RenoDx::WhiteClip)),
        (18, value(RenoDx::ShoulderStart)),
        (21, value(RenoDx::PsychovConeExponent)),
        (22, value(RenoDx::PsychovAdaptiveAnchor)),
        (23, value(RenoDx::PsychovGamutCompression)),
        (24, value(RenoDx::PsychovTargetGamut)),
    ];
    for (at, v) in floats {
        words[at] = v.to_bits();
    }
    words[20] = u32::from(true_black);
    words
}

/// The live values' buffer, mapped for good.
struct Live {
    resource: ID3D12Resource,
    data: *const AtomicU32,
}
// SAFETY: D3D12 resources are free-threaded, and the mapping is written only
// through atomics.
unsafe impl Send for Live {}
unsafe impl Sync for Live {}

/// The address of the live values, brought up to date, for the root SRV
/// [`SLOT_RENODX`] of a draw. `None` without a buffer: zeros are then to be
/// bound. A value moved while the card draws shows in part of that frame.
pub(crate) fn renodx_constants() -> Option<u64> {
    static LIVE: OnceLock<Option<Live>> = OnceLock::new();
    static WRITTEN: [AtomicU32; RENODX_WORDS] = [const { AtomicU32::new(0) }; RENODX_WORDS];
    let live = LIVE
        .get_or_init(|| {
            let (resource, data) =
                crate::host::host()?.upload_buffer(crate::hostmem::Pool::Upload, (RENODX_WORDS * 4) as u64)?;
            // SAFETY: a mapping of that many bytes; nothing reads it yet.
            unsafe { std::ptr::write_bytes(data, 0, RENODX_WORDS * 4) };
            Some(Live { resource, data: data.cast_const().cast() })
        })
        .as_ref()?;
    let strips = crate::postfx::asked();
    let strip = u32::from(strips.gradient) | u32::from(strips.overlay) << 1 | u32::from(strips.vignette) << 2;
    let true_black = OUTPUT_OURS.load(Ordering::Relaxed) && !INTERFACE_TITLES.load(Ordering::Relaxed);
    let peak = display_info().map_or(0.0, |[_, max, _]| max);
    for (at, word) in renodx_words(renodx_live(), true_black, strip, peak).into_iter().enumerate() {
        if WRITTEN[at].swap(word, Ordering::Relaxed) != word {
            // SAFETY: inside the mapping, aligned for a dword, live as long as the process.
            unsafe { (*live.data.add(at)).store(word, Ordering::Relaxed) };
        }
    }
    // SAFETY: a plain query of a live resource.
    Some(unsafe { live.resource.GetGPUVirtualAddress() })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_hdr_display_is_picked_before_the_first() {
        assert_eq!(pick_output(&[false, true, true], |&h| h), Some(1));
        assert_eq!(pick_output(&[false, false], |&h| h), Some(0));
        assert_eq!(pick_output::<bool>(&[], |&h| h), None);
    }

    #[test]
    fn metadata_is_bt2020_d65_at_the_display_peak() {
        let m = metadata([0.005, 1000.0, 600.0]);
        assert_eq!(m.RedPrimary, [35400, 14600]);
        assert_eq!(m.WhitePoint, [15635, 16450]);
        assert_eq!((m.MaxMasteringLuminance, m.MinMasteringLuminance), (1000, 50));
        assert_eq!((m.MaxContentLightLevel, m.MaxFrameAverageLightLevel), (1000, 600));
    }

    #[test]
    fn renodx_is_off_unless_asked_for() {
        for v in ["", "0", " 0 ", "off", "false", "aces", "2"] {
            assert_eq!(parse_renodx(v), None, "{v:?}");
        }
        for v in ["1", "1 ", "on", "TRUE"] {
            assert_eq!(parse_renodx(v), Some(None), "{v:?}");
        }
        for (t, name) in ToneMap::ALL {
            assert_eq!(parse_renodx(name), Some(Some(t)));
            assert_eq!(t.name(), name);
        }
        // Neither does it run without HDR10.
        if std::env::var_os("LARP_RENODX").is_none() {
            assert!(!renodx_asked() && !renodx_in_use() && !renodx_live());
            assert_eq!(renodx_status(), "");
        }
    }

    /// The one test of the live values: they are the process's.
    #[test]
    fn renodx_words_are_zero_when_off_and_hold_their_ranges_when_on() {
        let mut off = [0; RENODX_WORDS];
        assert_eq!(renodx_words(false, true, 0, 1000.0), off);
        off[19] = 0b101;
        assert_eq!(renodx_words(false, true, 0b101, 1000.0), off);

        let at = |w: &[u32; RENODX_WORDS], i: usize| f32::from_bits(w[i]);
        let on = renodx_words(true, true, 0b010, 1500.0);
        assert_eq!((on[0], on[19], on[20], on[25..].iter().sum::<u32>()), (1, 0b010, 1, 0));
        assert_eq!((at(&on, 2), at(&on, 3), at(&on, 12)), (1500.0, 203.0, 0.75));
        assert!((4..10).chain(13..16).all(|i| at(&on, i) == 1.0));
        assert!([10, 11, 17, 18].iter().all(|&i| at(&on, i) == 0.0));
        // PsychoV35's defaults (cone exponent, anchor, gamut, target gamut).
        assert_eq!(
            (at(&on, 21), at(&on, 22), at(&on, 23), at(&on, 24)),
            (2.0, 0.18, 1.0, 1.0)
        );
        // The display's peak is held to what the curves take.
        assert_eq!(at(&renodx_words(true, false, 0, 10_000.0), 2), 4000.0);
        assert_eq!(at(&renodx_words(true, false, 0, 0.0), 2), 200.0);
        assert_eq!(at(&renodx_words(true, false, 0, f32::NAN), 2), 1000.0);

        ask_renodx(RenoDx::PeakNits, Some(800.0));
        ask_renodx(RenoDx::UiNits, Some(9000.0));
        ask_renodx(RenoDx::Flare, Some(f32::NAN));
        ask_tone_map(Some(ToneMap::Neutwo));
        let asked = renodx_words(true, false, 0, 1500.0);
        assert_eq!((at(&asked, 2), at(&asked, 16), at(&asked, 11), asked[20]), (800.0, 500.0, 0.0, 0));
        if renodx_env().flatten().is_none() {
            assert_eq!((on[1], asked[1]), (ToneMap::RenoDrt as u32, ToneMap::Neutwo as u32));
        }
        ask_renodx(RenoDx::PeakNits, None);
        ask_renodx(RenoDx::UiNits, None);
        ask_tone_map(None);
        assert_eq!(renodx_words(true, true, 0b010, 1500.0)[..16], on[..16]);
    }

    #[test]
    fn the_shaders_list_the_live_values_at_our_dwords() {
        let source = include_str!("../../../shaders/replace/renodx/renodx_constants.hlsli");
        assert!(source.contains(&format!("register(t{SLOT_RENODX}, space1)")));
        let listed: Vec<usize> = source
            .lines()
            .filter(|l| l.starts_with("static "))
            .map(|l| l.split_once("// [").unwrap().1.split_once(']').unwrap().0.parse().unwrap())
            .collect();
        assert_eq!(listed, (0..25).collect::<Vec<_>>());
        for (which, name) in [("rdx_peak_nits;", 2), ("rdx_hue_correction;", 12), ("rdx_ui_nits;", 16), ("rdx_strip;", 19), ("rdx_psychov_cone_exponent;", 21), ("rdx_psychov_target_gamut;", 24)] {
            assert!(source.lines().any(|l| l.contains(which) && l.contains(&format!("// [{name}]"))), "{which}");
        }
    }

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
