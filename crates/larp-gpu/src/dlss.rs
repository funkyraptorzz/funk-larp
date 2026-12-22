//! NVIDIA DLSS or AMD FSR in place of the title's FidelityFX upscaler
//! (on by default; `LARP_UPSCALER=off` leaves the title as it is).
//!
//! The title calls FidelityFX through four imports of
//! `amd_fidelityfx_loader_xbox.dll`; `apps/larp` puts [`create_context`],
//! [`destroy_context`], [`query`] and [`dispatch`] in their slots, so the
//! console's FidelityFX code never runs. The descriptions are FidelityFX's
//! public API (`ffx_api.h`, `ffx_upscale.h`): a context is an object of
//! ours, made for DLSS or for FSR ([`crate::fsr`]) as the upscaler taken
//! when the title makes it. On a DLSS context the jitter queries are
//! answered as FSR answers them, and a dispatch is a DLSS evaluation
//! recorded into the title's host list where the dispatch stands; on an
//! FSR context both are AMD's runtime's. The title picks the FidelityFX path
//! only on a Series S; `apps/larp` detours its pick, after [`prepare`]
//! or [`crate::fsr::prepare`] said one of the two is ready.
//!
//! DittoSR ([`DITTO`]) is a third answer, on the FSR path with its own
//! FidelityFX runtime ([`crate::ffx::Library::Ditto`]).
//!
//! Which upscaler answers (the title's own, DLSS or FSR), and at what part
//! of the output size the title renders for DLSS or FSR, is asked for at any
//! time ([`ask_upscaler`], [`ask_scale`]: the layer's settings) and taken up
//! where the title takes up its own
//! settings: at its start and at its frame reset, which makes the
//! render-size targets, the upscaler and its context again from sizes it
//! asks for anew: every reset
//! destroys the title's FidelityFX context and makes it again (its callback
//! 18, "FidelityFX upscaler (FSR)"), so a change between DLSS and FSR is
//! a context of the other kind. The reset's
//! callback that sets those sizes is detoured ([`resetting`]) and what is
//! asked is taken there, so every size the reset reads is the new one and
//! none read before it is; outside a reset the title is answered as it was
//! at the last. A change asks the title for the reset by the request its
//! own settings raise, on the title's render thread as it begins a frame
//! ([`render_frame_begins`]). The thread matters: the render thread tests
//! the request twice at a frame's end, before and after it lets the update
//! thread go on. A reset found at the first test runs while the update
//! thread waits; one found only at the second runs while the update thread
//! builds the next frame, which is then recorded with pointers the reset
//! freed (the cascade shadows' shader instance, for one). Raised on the
//! render thread at its frame's begin, the request is there at the first test.
//!
//! NGX is called by function pointer from the driver's core library
//! (`_nvngx.dll`), not linked: nothing of NVIDIA's is part of this program.
//! Its parameter maps are a C++ interface, called through its table of
//! virtual functions, whose layout is checked at start ([`Layout`]).

use std::ffi::c_void;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, AtomicUsize, Ordering::Relaxed};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use windows::Win32::Graphics::Direct3D12::ID3D12Resource;
use windows::core::Interface;

use crate::object::This;

pub mod nr;

/// The title's upscaler is answered by DLSS or FSR where the host has one
/// (checked when the title loads; with neither, the title keeps its own).
/// `LARP_UPSCALER=off` (or `0`, its number) leaves the title's own, unhooked.
pub fn wanted() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| wanted_for(std::env::var("LARP_UPSCALER").ok().as_deref()))
}

/// [`wanted`] for the variable's value: every value but `off` or `0`, the
/// settings' off by its text or its number (`larp_hle::settings`).
fn wanted_for(value: Option<&str>) -> bool {
    value.is_none_or(|v| {
        let v = v.trim();
        !(v.eq_ignore_ascii_case("off") || v == "0")
    })
}

#[cfg(test)]
mod wanted_tests {
    use super::wanted_for;

    #[test]
    fn upscaler_off_by_text_or_number_is_unhooked() {
        assert!(wanted_for(None));
        for off in ["off", " OFF ", "0", " 0 "] {
            assert!(!wanted_for(Some(off)), "{off:?}");
        }
        for on in ["dlss", "fsr", "dittosr", "1", "2", "3", ""] {
            assert!(wanted_for(Some(on)), "{on:?}");
        }
    }
}

/// The upscalers: the title's own (TAA2), DLSS, FSR.
pub const OWN: u32 = 0;
pub const DLSS: u32 = 1;
pub const FSR: u32 = 2;
pub const DITTO: u32 = 3;
/// Asked for: the default ([`ask_upscaler`]).
const DEFAULT: u32 = u32::MAX;

/// What is asked for: the upscaler, and the render size as a part of the
/// output size (an `f32`'s bits).
static ASKED_UPSCALER: AtomicU32 = AtomicU32::new(DEFAULT);
static ASKED_SCALE: AtomicU32 = AtomicU32::new(DEFAULT_SCALE.to_bits());

/// The render scale when `upscaler_mode` is not set: DLSS / FSR quality
/// (two thirds of each side). v1.4.0 used native (1.0), which renders over
/// twice the pixels of quality and four times those of performance (v1.3's
/// 0.5) and made upgraders' runs much slower at 1440p and above (issue #9).
pub const DEFAULT_SCALE: f32 = 2.0 / 3.0;

/// What the title is answered with: the scale's bits, the upscaler above
/// them ([`UPSCALER_SHIFT`]); nothing until the title first asks.
static TAKEN: AtomicU64 = AtomicU64::new(NOT_TAKEN);
const NOT_TAKEN: u64 = u64::MAX;
const UPSCALER_SHIFT: u32 = 32;

/// Why DLSS and FSR, by their number less one, cannot answer in this run.
static MISSING: [OnceLock<String>; 3] = [const { OnceLock::new() }; 3];

/// The title's request for its frame reset (`g_frame_reset_request`, a
/// byte), as an address; 0 where the reset is not hooked, and what is asked
/// later than the start is then for the next start.
static RESET_REQUEST: AtomicUsize = AtomicUsize::new(0);

/// The title's render thread tells its frames' begins
/// ([`render_frame_begins`]); without them the request is not raised.
static RENDER_THREAD: AtomicBool = AtomicBool::new(false);

/// Why neither DLSS nor FSR answers in this run, where neither can.
static NOT_USED: OnceLock<String> = OnceLock::new();

/// Both sides of the title's render size are multiples of this: it makes
/// targets of a half, a quarter and a sixteenth of the size rounding down
/// and counts the 16-pixel tiles they hold rounding up.
const GRID: i32 = 16;

/// Whether `upscaler` can answer in this run.
fn ready(upscaler: u32) -> bool {
    match upscaler {
        DLSS => NGX.get().is_some(),
        FSR => crate::fsr::ready(crate::ffx::Library::Amd),
        DITTO => crate::fsr::ready(crate::ffx::Library::Ditto),
        _ => true,
    }
}

fn name(upscaler: u32) -> &'static str {
    match upscaler {
        DLSS => "DLSS",
        FSR => "FSR",
        DITTO => "DittoSR",
        _ => "the title's own",
    }
}

/// The upscaler of what is asked or taken.
fn upscaler_of(taken: u64) -> u32 {
    (taken >> UPSCALER_SHIFT) as u32
}

/// The upscaler asked for, as it can answer: the default is DLSS where it
/// is ready, else FSR where it is, else the title's own; one asked that is
/// not ready leaves the title's own ([`status`] says why).
fn asked_upscaler() -> u32 {
    match ASKED_UPSCALER.load(Relaxed) {
        DEFAULT => [DLSS, FSR].into_iter().find(|&u| ready(u)).unwrap_or(OWN),
        u if ready(u) => u,
        _ => OWN,
    }
}

fn asked_for() -> u64 {
    u64::from(ASKED_SCALE.load(Relaxed)) | u64::from(asked_upscaler()) << UPSCALER_SHIFT
}

/// Asks for an upscaler: [`OWN`], [`DLSS`] or [`FSR`]; `None` (or any other
/// number) for the default. From any thread, taken at the title's frame
/// reset (module comment).
pub fn ask_upscaler(which: Option<u32>) {
    if crate::rrraw::armed() { return; }
    let which = which.filter(|w| matches!(*w, OWN | DLSS | FSR | DITTO)).unwrap_or(DEFAULT);
    ASKED_UPSCALER.store(which, Relaxed);
}

/// `upscaler` ([`DLSS`] or [`FSR`]) cannot answer in this run: why, for
/// [`status`].
pub fn missing(upscaler: u32, why: &str) {
    if let Some(slot) = upscaler.checked_sub(1).and_then(|i| MISSING.get(i as usize)) {
        let _ = slot.set(why.to_owned());
    }
}

/// Why `upscaler` cannot answer in this run, where [`missing`] was told.
pub(crate) fn why_missing(upscaler: u32) -> Option<&'static str> {
    MISSING.get(upscaler.checked_sub(1)? as usize)?.get().map(String::as_str)
}

/// Asks for a render size of `scale` of the output size (to the title's
/// grid: [`render_size`]); from any thread, taken at the title's frame
/// reset.
pub fn ask_scale(scale: f64) {
    ASKED_SCALE.store((scale as f32).to_bits(), Relaxed);
}

/// The title's frame reset is hooked ([`resetting`] is called from it) and
/// its request is the byte at `request`.
pub fn reset_hooked(request: usize) {
    RESET_REQUEST.store(request, Relaxed);
}

/// The begin of the render thread's frames is hooked
/// ([`render_frame_begins`] is called from it).
pub fn render_thread_hooked() {
    RENDER_THREAD.store(true, Relaxed);
}

/// Neither DLSS nor FSR can answer in this run: why, for [`status`].
pub fn not_used(why: &str) {
    let _ = NOT_USED.set(why.to_owned());
}

/// What is asked for is taken while the title runs.
pub fn live() -> bool {
    NOT_USED.get().is_none() && RESET_REQUEST.load(Relaxed) != 0 && RENDER_THREAD.load(Relaxed)
}

/// For the settings menu: how the upscaler stands against what was asked
/// for: which answers (and FSR's version), why one asked is not there, or
/// when what is asked is taken; empty with nothing to say.
pub fn status() -> String {
    if let Some(why) = NOT_USED.get() {
        return larp_core::i18n::format("status.not_there", &[why]);
    }
    let mut said = Vec::new();
    let asked = ASKED_UPSCALER.load(Relaxed);
    if matches!(asked, DLSS | FSR | DITTO) && !ready(asked) {
        let why = MISSING[asked as usize - 1]
            .get()
            .map(String::as_str)
            .unwrap_or_else(|| larp_core::i18n::text("status.not_readied"));
        said.push(larp_core::i18n::format("status.upscaler_missing", &[&name(asked), &why]));
    }
    match TAKEN.load(Relaxed) {
        taken if taken != NOT_TAKEN && taken != asked_for() => {
            let key = if live() { "status.waits_frame_reset" } else { "status.taken_next_start" };
            said.push(larp_core::i18n::text(key).to_owned());
        }
        taken => match upscaler_of(if taken == NOT_TAKEN { asked_for() } else { taken }) {
            DLSS => said.push(larp_core::i18n::text("status.dlss_answers").to_owned()),
            DITTO => said.push(match crate::fsr::version(crate::ffx::Library::Ditto) {
                Some(v) => larp_core::i18n::format("status.ditto_version_answers", &[&v]),
                None => larp_core::i18n::text("status.ditto_answers").to_owned(),
            }),
            FSR => said.push(match crate::fsr::version(crate::ffx::Library::Amd) {
                Some(v) => larp_core::i18n::format("status.fsr_version_answers", &[&v]),
                None => larp_core::i18n::text("status.fsr_answers").to_owned(),
            }),
            _ => {}
        },
    }
    said.join(" ")
}

/// What the title is answered with: at its first question what is asked,
/// from then on what its last frame reset took ([`resetting`]).
fn taken() -> u64 {
    let asked = asked_for();
    match TAKEN.compare_exchange(NOT_TAKEN, asked, Relaxed, Relaxed) {
        Ok(_) => asked,
        Err(taken) => taken,
    }
}

/// The title's render thread begins a frame: while what is asked is not
/// what the title was answered with, its request for the frame reset is
/// raised, here and on this thread so that the frame's end finds it at its
/// first test (module comment), and at every frame until the reset has
/// taken it.
pub fn render_frame_begins() {
    crate::rrraw::guides::surfaces::render_frame_begins();
    let request = RESET_REQUEST.load(Relaxed);
    let taken = TAKEN.load(Relaxed);
    if request != 0 && taken != NOT_TAKEN && taken != asked_for() {
        // SAFETY: the title's global in its mapped image, a byte its own
        // code sets to 1 (`frame_reset_request`) and reads on its update
        // and render threads.
        unsafe { (request as *mut u8).write_volatile(1) };
    }
}

/// The upscaler that answers as the title was last told, or as asked
/// before it was told anything (for the settings menu): [`OWN`], [`DLSS`]
/// or [`FSR`].
pub(crate) fn upscaler() -> u32 {
    upscaler_of(match TAKEN.load(Relaxed) {
        NOT_TAKEN => asked_for(),
        taken => taken,
    })
}

/// DLSS or FSR answers as the title was last told, or as asked before it
/// was told anything (for the settings menu).
pub(crate) fn on() -> bool {
    upscaler() != OWN
}

/// The title's frame reset is about to set its output and render size, the
/// first thing it makes again: what is asked is taken from here on.
pub fn resetting() {
    if crate::rrraw::armed() {
        crate::rrraw::clear();
        *RAW_SIZES.lock().unwrap_or_else(|e| e.into_inner()) = None;
    }
    crate::slotfree::frame_reset();
    if crate::rr::asked() {
        crate::rr::reset_guides(None);
    }
    let asked = asked_for();
    let was = TAKEN.swap(asked, Relaxed);
    if upscaler_of(asked) != DLSS {
        crate::rr::release_guides();
    }
    if was != asked {
        tracing::info!(
            upscaler = name(upscaler_of(asked)),
            scale = f32::from_bits(asked as u32),
            "upscaler: the settings' choice taken at the title's frame reset"
        );
    }
}

/// DLSS or FSR answers in place of the title's own upscaler (for the
/// detour of its pick): the layer answers the title's FidelityFX path.
pub fn answers() -> bool {
    wanted() && NOT_USED.get().is_none() && upscaler_of(taken()) != OWN
}

/// The render size on the path DLSS or FSR answers for an output of `width` x
/// `height`: each side the scale taken of the output's, to the nearest
/// line of the title's grid ([`GRID`]) that is not past the output's.
pub fn render_size(width: i32, height: i32) -> (i32, i32) {
    let taken = taken();
    scaled_size(width, height, f32::from_bits(taken as u32), upscaler_of(taken))
}

/// [`render_size`] for a `scale` and `backend`. Scaled render targets keep
/// the whole number of 16x16 tiles ([`GRID`]) for every backend, DLSS too:
/// a DLSS size off the grid (3440x1440 Balanced at 1995x835) leaves partial
/// tiles that show as lines in reflections (Vodka v0.6.3, #807). Only native
/// DLSS (DLAA, scale 1.0) renders at the output rectangle itself, 1080-line
/// modes included.
fn scaled_size(width: i32, height: i32, scale: f32, backend: u32) -> (i32, i32) {
    let unit = if backend == DLSS && scale == 1.0 { 1 } else { GRID };
    let side = |output: i32| {
        let lines = (f64::from(output) * f64::from(scale) / f64::from(unit) + 0.5).floor() as i32;
        lines.min(output / unit).max(1) * unit
    };
    (side(width), side(height))
}

// FidelityFX API constants (`ffx_api.h`, `ffx_upscale.h`).
const FFX_OK: u32 = 0;
const FFX_ERROR: u32 = 1;
const FFX_UNKNOWN_DESCTYPE: u32 = 2;
const FFX_PARAMETER: u32 = 6;
const CREATE_UPSCALE: u64 = 0x0001_0000;
const DISPATCH_UPSCALE: u64 = 0x0001_0001;
const QUERY_PHASE_COUNT: u64 = 0x0001_0004;
const QUERY_JITTER_OFFSET: u64 = 0x0001_0005;
const QUERY_GPU_MEMORY: u64 = 0x0001_0008;
/// `FFX_UPSCALE_ENABLE_*` create flags.
const FFX_HDR: u32 = 1 << 0;
const FFX_DISPLAY_RESOLUTION_MV: u32 = 1 << 1;
const FFX_MV_JITTERED: u32 = 1 << 2;
pub(crate) const FFX_DEPTH_INVERTED: u32 = 1 << 3;
const FFX_AUTO_EXPOSURE: u32 = 1 << 5;

// NGX constants (`nvsdk_ngx_defs.h`).
const NGX_VERSION_API: u32 = 0x15;
const NGX_ENGINE_CUSTOM: i32 = 0;
const NGX_FEATURE_SUPER_SAMPLING: i32 = 1;
const NGX_FEATURE_SUPER_SAMPLING_DENOISING: i32 = 13;
const DLSS_IS_HDR: i32 = 1 << 0;
const DLSS_MV_LOW_RES: i32 = 1 << 1;
const DLSS_MV_JITTERED: i32 = 1 << 2;
const DLSS_DEPTH_INVERTED: i32 = 1 << 3;
const DLSS_AUTO_EXPOSURE: i32 = 1 << 6;
/// `NVSDK_NGX_DLSS_Hint_Render_Preset_M`: the Performance preset.
const PRESET_M: u32 = 13;

/// `NVSDK_NGX_SUCCEED`.
pub(crate) fn succeeded(result: u32) -> bool {
    result & 0xFFF0_0000 != 0xBAD0_0000
}

/// What NGX's header says of a failure.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct ResultName {
    /// The header's name for it, without the `NVSDK_NGX_Result_` or
    /// `NVSDK_NGX_Result_FAIL_` before it.
    pub name: &'static str,
    /// The header's comment on it, in short.
    pub meaning: &'static str,
}

/// The name and meaning NGX's header gives a failure (`NVSDK_NGX_Result`).
/// None: a success, or a failure the header has no name for.
///
/// From `include/nvsdk_ngx_defs.h` of NVIDIA/DLSS (commit 9981c63), lines
/// 96 to 178; each arm names the line of its value.
pub(crate) fn result_name(result: u32) -> Option<ResultName> {
    let (name, meaning) = match result {
        // Line 102.
        0xBAD0_0000 => ("Fail", "a failure of no named kind"),
        // Line 106.
        0xBAD0_0001 => (
            "FeatureNotSupported",
            "not supported by this system, card or graphics API",
        ),
        // Line 113.
        0xBAD0_0002 => (
            "PlatformError",
            "an error in the graphics API, the operating system or a library NGX uses, such as NvAPI",
        ),
        // Line 118.
        0xBAD0_0003 => (
            "FeatureAlreadyExists",
            "a feature with the same parameters exists already",
        ),
        // Line 121.
        0xBAD0_0004 => ("FeatureNotFound", "no feature of this handle was found"),
        // Line 125.
        0xBAD0_0005 => (
            "InvalidParameter",
            "a parameter had the wrong value or type, or a required one was missing",
        ),
        // Line 130.
        0xBAD0_0006 => (
            "ScratchBufferTooSmall",
            "a scratch buffer was needed, and none or too small a one was given",
        ),
        // Line 134.
        0xBAD0_0007 => ("NotInitialized", "NGX was not initialised"),
        // Line 138.
        0xBAD0_0008 => (
            "UnsupportedInputFormat",
            "an input buffer has a format that is not supported",
        ),
        // Line 143.
        0xBAD0_0009 => (
            "RWFlagMissing",
            "an output buffer does not allow unordered access",
        ),
        // Line 146.
        0xBAD0_000A => ("MissingInput", "a required input was not given"),
        // Line 150.
        0xBAD0_000B => (
            "UnableToInitializeFeature",
            "the feature could not be initialised, likely because its library was not found",
        ),
        // Line 154.
        0xBAD0_000C => ("OutOfDate", "a newer driver or feature library is needed"),
        // Line 158.
        0xBAD0_000D => ("OutOfGPUMemory", "not enough GPU memory"),
        // Line 161.
        0xBAD0_000E => (
            "UnsupportedFormat",
            "a buffer has a format that is not supported",
        ),
        // Line 165.
        0xBAD0_000F => (
            "UnableToWriteToAppDataPath",
            "NGX has no permission to write to its data folder",
        ),
        // Line 169.
        0xBAD0_0010 => (
            "UnsupportedParameter",
            "a parameter or its value is not supported by this version",
        ),
        // Line 173.
        0xBAD0_0011 => (
            "Denied",
            "NVIDIA has restricted the feature for this application",
        ),
        // Line 177.
        0xBAD0_0012 => (
            "NotImplemented",
            "not implemented in this version of NGX, the driver or the feature library",
        ),
        _ => return None,
    };
    Some(ResultName { name, meaning })
}

/// A result code as a message shows it: the number, and where the header
/// names it ([`result_name`]) the name and meaning, as in
/// `0xbad00005 (InvalidParameter: a parameter had the wrong value ...)`.
pub(crate) fn result_text(result: u32) -> String {
    match result_name(result) {
        Some(ResultName { name, meaning }) => format!("{result:#x} ({name}: {meaning})"),
        None => format!("{result:#x}"),
    }
}

/// A feature's `FeatureInitResult` capability parameter as a message shows
/// it: a result code ([`result_text`]) NGX gives as a signed integer, or
/// that NGX gave none.
pub(crate) fn init_result_text(init_result: Option<i32>) -> String {
    init_result.map_or("not given".to_owned(), |result| result_text(result as u32))
}

#[cfg(test)]
mod result_tests {
    use super::{init_result_text, result_name, result_text, succeeded};

    /// Every failure of the header's `NVSDK_NGX_Result`, in its order.
    const NAMES: [(u32, &str); 19] = [
        (0xBAD0_0000, "Fail"),
        (0xBAD0_0001, "FeatureNotSupported"),
        (0xBAD0_0002, "PlatformError"),
        (0xBAD0_0003, "FeatureAlreadyExists"),
        (0xBAD0_0004, "FeatureNotFound"),
        (0xBAD0_0005, "InvalidParameter"),
        (0xBAD0_0006, "ScratchBufferTooSmall"),
        (0xBAD0_0007, "NotInitialized"),
        (0xBAD0_0008, "UnsupportedInputFormat"),
        (0xBAD0_0009, "RWFlagMissing"),
        (0xBAD0_000A, "MissingInput"),
        (0xBAD0_000B, "UnableToInitializeFeature"),
        (0xBAD0_000C, "OutOfDate"),
        (0xBAD0_000D, "OutOfGPUMemory"),
        (0xBAD0_000E, "UnsupportedFormat"),
        (0xBAD0_000F, "UnableToWriteToAppDataPath"),
        (0xBAD0_0010, "UnsupportedParameter"),
        (0xBAD0_0011, "Denied"),
        (0xBAD0_0012, "NotImplemented"),
    ];

    #[test]
    fn every_failure_of_the_header_has_its_name() {
        for (at, (result, name)) in NAMES.into_iter().enumerate() {
            assert_eq!(result, 0xBAD0_0000 + at as u32, "{name}");
            assert!(!succeeded(result), "{name}");
            assert_eq!(
                result_name(result).map(|named| named.name),
                Some(name),
                "{result:#x}"
            );
        }
    }

    #[test]
    fn every_name_has_a_meaning_of_its_own() {
        let meanings: std::collections::BTreeSet<&str> = NAMES
            .iter()
            .filter_map(|&(result, _)| result_name(result))
            .map(|named| named.meaning)
            .collect();
        assert_eq!(meanings.len(), NAMES.len(), "{meanings:?}");
        assert!(meanings.iter().all(|meaning| !meaning.is_empty()));
    }

    #[test]
    fn a_result_the_header_names_is_shown_with_its_name_and_meaning() {
        assert_eq!(
            result_text(0xBAD0_0005),
            "0xbad00005 (InvalidParameter: a parameter had the wrong value or type, or a required one was missing)"
        );
        assert_eq!(
            result_text(0xBAD0_0000),
            "0xbad00000 (Fail: a failure of no named kind)"
        );
        assert!(result_text(0xBAD0_0012).starts_with("0xbad00012 (NotImplemented: "));
    }

    #[test]
    fn a_result_the_header_does_not_name_is_shown_as_its_number() {
        // One past the header's last, a success and a number of another library's.
        for (result, shown) in [
            (0xBAD0_0013, "0xbad00013"),
            (1, "0x1"),
            (0x8007_000E, "0x8007000e"),
        ] {
            assert_eq!(result_name(result), None, "{shown}");
            assert_eq!(result_text(result), shown);
        }
    }

    #[test]
    fn a_feature_init_result_is_shown_as_the_result_code_it_is() {
        // 0xBAD0000B as NGX gives it, in a signed integer.
        let shown = init_result_text(Some(0xBAD0_000B_u32 as i32));
        assert!(
            shown.starts_with("0xbad0000b (UnableToInitializeFeature: "),
            "{shown}"
        );
        assert_eq!(init_result_text(Some(1)), "0x1");
        assert_eq!(init_result_text(None), "not given");
    }
}

// The core's exports (`nvsdk_ngx.h`; `__cdecl`, the Win64 convention).
type InitProjectId = unsafe extern "C" fn(
    project: *const u8,
    engine: i32,
    engine_version: *const u8,
    data_path: *const u16,
    device: *mut c_void,
    version: u32,
    info: *const CommonInfo,
) -> u32;
pub(crate) type GetParams = unsafe extern "C" fn(out: *mut *mut Params) -> u32;
pub(crate) type DestroyParams = unsafe extern "C" fn(params: *mut Params) -> u32;
pub(crate) type CreateFeature =
    unsafe extern "C" fn(list: *mut c_void, feature: i32, params: *mut Params, handle: *mut *mut c_void) -> u32;
pub(crate) type EvaluateFeature =
    unsafe extern "C" fn(list: *mut c_void, handle: *const c_void, params: *const Params, progress: *const c_void) -> u32;
pub(crate) type ReleaseFeature = unsafe extern "C" fn(handle: *mut c_void) -> u32;
type LogCallback = unsafe extern "C" fn(message: *const u8, level: u32, feature: i32);

/// `NVSDK_NGX_FeatureCommonInfo`.
#[repr(C)]
struct CommonInfo {
    paths: *const *const u16,
    path_count: u32,
    internal: *mut c_void,
    log: Option<LogCallback>,
    log_level: u32,
    other_sinks_off: bool,
}

/// `NVSDK_NGX_Parameter`: a C++ object, its virtual function table first.
#[repr(C)]
pub(crate) struct Params {
    vtable: *const usize,
}

/// Where each `Set` and `Get` overload of `NVSDK_NGX_Parameter` is in its
/// table. Declared: `Set` for u64, f32, f64, u32, i32, D3D11, D3D12,
/// pointer, the same eight `Get`, then `Reset`. MSVC places the overloads
/// of one name in reverse order of declaration; which layout the core has
/// is found at start ([`probe`]).
#[derive(Clone, Copy, Debug)]
pub(crate) struct Layout {
    set_u32: usize,
    set_i32: usize,
    set_f32: usize,
    set_d3d12: usize,
    set_pointer: usize,
    get_u32: usize,
    get_i32: usize,
    get_f32: usize,
    name: &'static str,
}

const LAYOUTS: [Layout; 2] = [
    Layout {
        set_u32: 4,
        set_i32: 3,
        set_f32: 6,
        set_d3d12: 1,
        set_pointer: 0,
        get_u32: 12,
        get_i32: 11,
        get_f32: 14,
        name: "overloads in reverse order",
    },
    Layout {
        set_u32: 3,
        set_i32: 4,
        set_f32: 1,
        set_d3d12: 6,
        set_pointer: 7,
        get_u32: 11,
        get_i32: 12,
        get_f32: 9,
        name: "overloads in declared order",
    },
];

/// A parameter map of NGX's and the layout of its table.
#[derive(Clone, Copy)]
pub(crate) struct Map {
    pub(crate) params: *mut Params,
    pub(crate) layout: Layout,
}

impl Map {
    fn slot(&self, index: usize) -> usize {
        // SAFETY: a live map from the core; its table has 17 entries and
        // every index here is below that.
        unsafe { (*self.params).vtable.add(index).read() }
    }

    pub(crate) fn set_u32(&self, name: &std::ffi::CStr, value: u32) {
        // SAFETY: the table's entry for this overload ([`Layout`]).
        let f: unsafe extern "C" fn(*mut Params, *const u8, u32) =
            unsafe { std::mem::transmute(self.slot(self.layout.set_u32)) };
        // SAFETY: a live map and a terminated name.
        unsafe { f(self.params, name.as_ptr().cast(), value) };
    }

    pub(crate) fn set_i32(&self, name: &std::ffi::CStr, value: i32) {
        // SAFETY: as `set_u32`.
        let f: unsafe extern "C" fn(*mut Params, *const u8, i32) =
            unsafe { std::mem::transmute(self.slot(self.layout.set_i32)) };
        // SAFETY: as `set_u32`.
        unsafe { f(self.params, name.as_ptr().cast(), value) };
    }

    pub(crate) fn set_f32(&self, name: &std::ffi::CStr, value: f32) {
        // SAFETY: as `set_u32`.
        let f: unsafe extern "C" fn(*mut Params, *const u8, f32) =
            unsafe { std::mem::transmute(self.slot(self.layout.set_f32)) };
        // SAFETY: as `set_u32`.
        unsafe { f(self.params, name.as_ptr().cast(), value) };
    }

    pub(crate) fn set_resource(&self, name: &std::ffi::CStr, value: *mut c_void) {
        // SAFETY: as `set_u32`.
        let f: unsafe extern "C" fn(*mut Params, *const u8, *mut c_void) =
            unsafe { std::mem::transmute(self.slot(self.layout.set_d3d12)) };
        // SAFETY: as `set_u32`; NGX holds no reference to the resource.
        unsafe { f(self.params, name.as_ptr().cast(), value) };
    }

    /// A pointer the feature reads at its evaluation (a matrix): it must stay
    /// valid until then.
    pub(crate) fn set_pointer(&self, name: &std::ffi::CStr, value: *const c_void) {
        // SAFETY: as `set_u32`.
        let f: unsafe extern "C" fn(*mut Params, *const u8, *const c_void) =
            unsafe { std::mem::transmute(self.slot(self.layout.set_pointer)) };
        // SAFETY: as `set_u32`.
        unsafe { f(self.params, name.as_ptr().cast(), value) };
    }

    /// A `Get` overload into eight bytes (wider than any of the kinds read).
    fn get(&self, index: usize, name: &std::ffi::CStr) -> Option<u64> {
        let mut out = 0u64;
        // SAFETY: the table's entry; every overload takes a pointer to at
        // most eight bytes.
        let f: unsafe extern "C" fn(*const Params, *const u8, *mut u64) -> u32 =
            unsafe { std::mem::transmute(self.slot(index)) };
        // SAFETY: a live map, a terminated name and eight writable bytes.
        let result = unsafe { f(self.params, name.as_ptr().cast(), &mut out) };
        succeeded(result).then_some(out)
    }

    pub(crate) fn get_i32(&self, name: &std::ffi::CStr) -> Option<i32> {
        self.get(self.layout.get_i32, name).map(|v| v as u32 as i32)
    }

    pub(crate) fn get_u32(&self, name: &std::ffi::CStr) -> Option<u32> {
        self.get(self.layout.get_u32, name).map(|v| v as u32)
    }
}

/// The core's functions and what init gave.
pub(crate) struct Ngx {
    pub(crate) capability: GetParams,
    /// Exact search order supplied to NGX, including any latewarp directories.
    pub(crate) search_dirs: Vec<String>,
    pub(crate) allocate: GetParams,
    pub(crate) destroy: DestroyParams,
    pub(crate) create: CreateFeature,
    pub(crate) evaluate: EvaluateFeature,
    pub(crate) release: ReleaseFeature,
    pub(crate) layout: Layout,
    /// The preset asked, or `None` to choose by mode ([`sr_preset`]).
    preset: Option<u32>,
    /// The card computes presets L and M slowly.
    without_fp8: bool,
    negate_jitter: bool,
    rr_available: bool,
}

// SAFETY: function pointers into the core, and plain values.
unsafe impl Send for Ngx {}
// SAFETY: as above; calls into NGX go under [`LOCK`].
unsafe impl Sync for Ngx {}

static NGX: OnceLock<Ngx> = OnceLock::new();

/// NGX, once [`prepare`] made it ready.
pub(crate) fn ngx() -> Option<&'static Ngx> {
    NGX.get()
}

/// Whether DLSS Ray Reconstruction (`nvngx_dlssd.dll`) is supported and present.
pub fn rr_available() -> bool {
    NGX.get().is_some_and(|ngx| ngx.rr_available)
}

/// NGX's calls are not thread-safe: every one goes under this.
static LOCK: Mutex<()> = Mutex::new(());

pub(crate) fn lock() -> std::sync::MutexGuard<'static, ()> {
    LOCK.lock().unwrap_or_else(|e| e.into_inner())
}

/// A UTF-16 string, terminated.
fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(Some(0)).collect()
}

/// The folders the registry names for NGX's core, in the order NVIDIA's
/// own loader reads them (`nvsdk_ngx_loader.h`): the driver's keys (a
/// driver installed into the driver store), then the older location, which
/// is the one Wine and Proton set. The loader's first source, a query of
/// the adapter for the same path, is not made.
fn core_folders() -> Vec<String> {
    [
        (r"SYSTEM\CurrentControlSet\Services\nvlddmkm\Parameters\NGXCore", "NGXPath"),
        (r"SYSTEM\CurrentControlSet\Services\nvlddmkm\NGXCore", "NGXPath"),
        (r"SOFTWARE\NVIDIA Corporation\Global\NGXCore", "FullPath"),
    ]
    .into_iter()
    .filter_map(|(key, value)| registry_text(key, value))
    .collect()
}

/// A text value under `HKEY_LOCAL_MACHINE`.
fn registry_text(key: &str, value: &str) -> Option<String> {
    use windows_sys::Win32::System::Registry::{HKEY_LOCAL_MACHINE, RRF_RT_REG_SZ, RegGetValueW};
    let key = wide(key);
    let value = wide(value);
    let mut buffer = vec![0u16; 1024];
    let mut bytes = (buffer.len() * 2) as u32;
    // SAFETY: terminated strings and a buffer of `bytes` bytes.
    let status = unsafe {
        RegGetValueW(
            HKEY_LOCAL_MACHINE,
            key.as_ptr(),
            value.as_ptr(),
            RRF_RT_REG_SZ,
            std::ptr::null_mut(),
            buffer.as_mut_ptr().cast(),
            &mut bytes,
        )
    };
    if status != 0 {
        return None;
    }
    let len = buffer.iter().position(|&c| c == 0).unwrap_or(buffer.len());
    Some(String::from_utf16_lossy(&buffer[..len]))
}

/// Loads NGX's core: from the registry's folders, else by name.
fn load_core() -> Result<(usize, String), String> {
    use windows_sys::Win32::System::LibraryLoader::LoadLibraryW;
    let mut tried = Vec::new();
    let named = core_folders().into_iter().map(|folder| format!(r"{}\_nvngx.dll", folder.trim_end_matches('\\')));
    for path in named.chain(["_nvngx.dll".to_owned(), "nvngx.dll".to_owned()]) {
        let w = wide(&path);
        // SAFETY: a terminated path.
        let module = unsafe { LoadLibraryW(w.as_ptr()) };
        if !module.is_null() {
            return Ok((module as usize, path));
        }
        tried.push(path);
    }
    Err(format!("no NGX core ({})", tried.join(", ")))
}

fn export(module: usize, name: &std::ffi::CStr) -> Result<usize, String> {
    use windows_sys::Win32::System::LibraryLoader::GetProcAddress;
    // SAFETY: a loaded module and a terminated name.
    match unsafe { GetProcAddress(module as _, name.as_ptr().cast()) } {
        Some(f) => Ok(f as usize),
        None => Err(format!("the NGX core has no {}", name.to_string_lossy())),
    }
}

/// The model folder (`LARP_DLSS_PATH`), or `dlss\` beside `larp.exe` if present:
/// NGX looks for its models there after the program's own folder.
pub(crate) fn model_folder() -> Option<String> {
    folder_of(std::env::var("LARP_DLSS_PATH").ok()).or_else(|| {
        std::env::current_exe()
            .ok()
            .and_then(|e| e.parent().map(|d| d.join("dlss")))
            .filter(|d| d.is_dir())
            .map(|d| d.display().to_string())
    })
}

/// The folder a variable of the value `value` names: none where it is not
/// set, empty or blank.
fn folder_of(value: Option<String>) -> Option<String> {
    value.filter(|folder| !folder.trim().is_empty())
}

#[cfg(test)]
#[test]
fn a_variable_that_is_unset_empty_or_blank_names_no_folder() {
    for value in [None, Some(""), Some("  "), Some("\t")] {
        assert_eq!(folder_of(value.map(str::to_owned)), None, "{value:?}");
    }
    let named = Some(r"C:\Larp\bin\dlss".to_owned());
    assert_eq!(folder_of(named.clone()), named);
}

/// NGX's own log lines (`LARP_DLSS_LOG=1`).
unsafe extern "C" fn ngx_log(message: *const u8, _level: u32, _feature: i32) {
    if message.is_null() {
        return;
    }
    // SAFETY: NGX passes a terminated string, valid for the call.
    let text = unsafe { std::ffi::CStr::from_ptr(message.cast()) };
    // This callback is registered only when LARP_DLSS_LOG=1. Keep it at INFO
    // so an opt-in NGX capture is available in ordinary release builds too;
    // the release logging cap intentionally filters DEBUG events.
    tracing::info!(
        "NGX: the library says: {}",
        text.to_string_lossy().trim_end()
    );
}

/// Which layout the core's parameter maps have: an integer and a float set
/// and read back on a map of its own. None if neither layout reads them.
fn probe(allocate: GetParams, destroy: DestroyParams) -> Option<Layout> {
    for layout in LAYOUTS {
        let mut params = std::ptr::null_mut();
        // SAFETY: the core's export; it writes the map's pointer.
        if !succeeded(unsafe { allocate(&mut params) }) || params.is_null() {
            return None;
        }
        let map = Map { params, layout };
        map.set_u32(c"larp.probe.u32", 0x1234_5678);
        map.set_f32(c"larp.probe.f32", 2.5);
        let whole = map.get_u32(c"larp.probe.u32") == Some(0x1234_5678)
            && map.get(layout.get_f32, c"larp.probe.f32").map(|v| v as u32) == Some(2.5f32.to_bits());
        // SAFETY: a map from `allocate`.
        unsafe { destroy(params) };
        if whole {
            return Some(layout);
        }
    }
    None
}

fn asked_preset(value: Option<&str>) -> Option<u32> {
    value.filter(|v| !v.trim().is_empty()).and_then(|v| parse_preset(Some(v)).ok())
}

const PRESET_K: u32 = 11;
const PRESET_L: u32 = 12;
/// The preset for a perf-quality value: the one asked, else NVIDIA's own choice, K up to Balanced,
/// M for Performance and L for Ultra Performance. RTX 20 and 30 cards keep K: they compute M and L
/// without FP8, which costs more than the lower render size gains.
fn sr_preset(asked: Option<u32>, without_fp8: bool, quality: i32) -> u32 {
    asked.unwrap_or(match quality {
        0 if !without_fp8 => PRESET_M,
        3 if !without_fp8 => PRESET_L,
        _ => PRESET_K,
    })
}

/// `LARP_DLSS_PRESET`'s value as NGX's preset number: `A`..`O` are 1..15,
/// and a number is taken as it is if NGX has it (0, its default, to 15).
/// Unset or blank is M; anything else is the trimmed value, refused.
fn parse_preset(value: Option<&str>) -> Result<u32, &str> {
    let v = value.unwrap_or("").trim();
    if v.is_empty() {
        return Ok(PRESET_M);
    }
    match v.parse::<u32>() {
        Ok(n @ 0..=15) => Ok(n),
        Ok(_) => Err(v),
        Err(_) => match v.to_ascii_uppercase().as_bytes() {
            [c @ b'A'..=b'O'] => Ok(u32::from(c - b'A') + 1),
            _ => Err(v),
        },
    }
}

fn preset_name(preset: u32) -> String {
    match preset {
        1..=15 => char::from(b'A' + (preset - 1) as u8).to_string(),
        n => n.to_string(),
    }
}

/// NGX searches the executable and the optional model directory (`bin/dlss/` or
/// `LARP_DLSS_PATH`). Streamline can also supply its own search directory to NGX.
fn rr_runtime_present(model: Option<&str>) -> bool {
    const DLL: &str = "nvngx_dlssd.dll";
    let name = wide(DLL);
    // SAFETY: the module name is terminated; this lookup leaves NGX in charge of loading it.
    let loaded = unsafe { windows_sys::Win32::System::LibraryLoader::GetModuleHandleW(name.as_ptr()) };
    !loaded.is_null()
        || model.is_some_and(|dir| std::path::Path::new(dir).join(DLL).is_file())
        || (crate::slfg::ready() && crate::slfg::dir().is_some_and(|dir| dir.join(DLL).is_file()))
        || std::env::current_exe().ok().is_some_and(|exe| exe.with_file_name(DLL).is_file())
        || std::path::Path::new(DLL).is_file()
}

/// Makes NGX ready on the host device, before the title runs: loads the
/// core, initialises it with a project identifier, asks whether DLSS is
/// there and checks the parameter maps' layout. Ok: the line to print;
/// Err: why DLSS is not used.
pub fn prepare() -> Result<String, String> {
    let _zone = larp_tracy::zone!("upscaler: prepare");
    let host = crate::host::host().ok_or("no host D3D12 device")?;
    let (module, core) = load_core()?;
    let init = export(module, c"NVSDK_NGX_D3D12_Init_ProjectID")?;
    let get_capability = export(module, c"NVSDK_NGX_D3D12_GetCapabilityParameters")?;
    let allocate = export(module, c"NVSDK_NGX_D3D12_AllocateParameters")?;
    let destroy = export(module, c"NVSDK_NGX_D3D12_DestroyParameters")?;
    let create = export(module, c"NVSDK_NGX_D3D12_CreateFeature")?;
    let evaluate = export(module, c"NVSDK_NGX_D3D12_EvaluateFeature")?;
    let release = export(module, c"NVSDK_NGX_D3D12_ReleaseFeature")?;
    // SAFETY: the core's exports, of these signatures (`nvsdk_ngx.h`).
    let (init, get_capability, allocate, destroy, create, evaluate, release): (
        InitProjectId,
        GetParams,
        GetParams,
        DestroyParams,
        CreateFeature,
        EvaluateFeature,
        ReleaseFeature,
    ) = unsafe {
        (
            std::mem::transmute::<usize, InitProjectId>(init),
            std::mem::transmute::<usize, GetParams>(get_capability),
            std::mem::transmute::<usize, GetParams>(allocate),
            std::mem::transmute::<usize, DestroyParams>(destroy),
            std::mem::transmute::<usize, CreateFeature>(create),
            std::mem::transmute::<usize, EvaluateFeature>(evaluate),
            std::mem::transmute::<usize, ReleaseFeature>(release),
        )
    };
    // The model's folder (plus any Reflex 2 latewarp folder), searched after
    // the program's own (or `dlss\` beside `larp.exe`).
    let model = model_folder();
    let mut search_dirs: Vec<String> = Vec::new();
    if let Some(folder) = &model {
        search_dirs.push(folder.clone());
    }
    for extra in [
        std::env::var("LARP_LATEWARP_PATH").ok(),
        std::env::var("LARP_STREAMLINE_DIR").ok(),
        crate::framewarp::latewarp_search_dir(),
    ]
    .into_iter()
    .flatten()
    {
        let t = extra.trim();
        if !t.is_empty() && !search_dirs.iter().any(|d| d.eq_ignore_ascii_case(t)) {
            search_dirs.push(t.to_owned());
        }
    }
    // Kept for the run: NGX may look in these folders after init returns.
    let paths: &'static [*const u16] = Box::leak(
        search_dirs
            .iter()
            .map(|p| Box::leak(wide(p).into_boxed_slice()).as_ptr())
            .collect::<Vec<_>>()
            .into_boxed_slice(),
    );
    let log = std::env::var_os("LARP_DLSS_LOG").is_some_and(|v| v == "1");
    let info: &'static CommonInfo = Box::leak(Box::new(CommonInfo {
        paths: if paths.is_empty() { std::ptr::null() } else { paths.as_ptr() },
        path_count: paths.len() as u32,
        internal: std::ptr::null_mut(),
        log: log.then_some(ngx_log as LogCallback),
        log_level: u32::from(log),
        other_sinks_off: false,
    }));
    // NGX writes its own files (logs) under this folder.
    let data = wide(&std::env::temp_dir().to_string_lossy());
    // A project identifier of ours (GUID form), engine "custom".
    const PROJECT: &std::ffi::CStr = c"6e0c1f52-5b0a-4c1e-9d63-2f1a7c9b4d10";
    // SAFETY: the export, with terminated strings, the live host device and
    // an information block that outlives the call.
    let result = unsafe {
        init(
            PROJECT.as_ptr().cast(),
            NGX_ENGINE_CUSTOM,
            c"1.0".as_ptr().cast(),
            data.as_ptr(),
            host.device.as_raw(),
            NGX_VERSION_API,
            info,
        )
    };
    if !succeeded(result) {
        return Err(format!(
            "NGX init refused ({}; core {core})",
            result_text(result)
        ));
    }
    let layout = probe(allocate, destroy).ok_or("NGX's parameter maps have neither known layout")?;
    let mut caps = std::ptr::null_mut();
    // SAFETY: the export; it writes the map's pointer.
    let result = unsafe { get_capability(&mut caps) };
    if !succeeded(result) || caps.is_null() {
        return Err(format!(
            "NGX gave no capability parameters ({})",
            result_text(result)
        ));
    }
    let map = Map { params: caps, layout };
    let available = map.get_i32(c"SuperSampling.Available");
    let old_driver = map.get_i32(c"SuperSampling.NeedsUpdatedDriver");
    let init_result = map.get_i32(c"SuperSampling.FeatureInitResult");
    let rr_capable = map.get_i32(c"SuperSamplingDenoising.Available") == Some(1);
    let rr_available = rr_capable && rr_runtime_present(model.as_deref());
    // SAFETY: a map from `get_capability`, which the caller destroys.
    unsafe { destroy(caps) };
    if old_driver.is_some_and(|v| v != 0) {
        return Err("DLSS needs a newer driver".to_owned());
    }
    if available != Some(1) {
        return Err(format!(
            "DLSS is not available (SuperSampling.Available {available:?}, FeatureInitResult {}; \
             model folder {})",
            init_result_text(init_result),
            model.as_deref().unwrap_or("none: LARP_DLSS_PATH unset")
        ));
    }
    let preset = asked_preset(std::env::var("LARP_DLSS_PRESET").ok().as_deref());
    let without_fp8 = !host.nr_adapter().is_some_and(|adapter| {
        let name = String::from_utf16_lossy(&adapter.Description).to_ascii_lowercase().replace(' ', "");
        adapter.VendorId == 0x10de && ["rtx40", "rtx50", "ada", "blackwell"].iter().any(|arch| name.contains(arch))
    });
    let negate_jitter = parse_negate_jitter(std::env::var("LARP_DLSS_JITTER").ok().as_deref());
    let _ = NGX.set(Ngx {
        capability: get_capability,
        search_dirs,
        allocate,
        destroy,
        create,
        evaluate,
        release,
        layout,
        preset,
        without_fp8,
        negate_jitter,
        rr_available,
    });
    Ok(format!(
        "NGX core {core}, model folder {}, preset {}, RR {}, parameter maps with {}{}",
        model.as_deref().unwrap_or("none (the program's own)"),
        preset.map_or_else(|| "by mode".to_owned(), preset_name),
        if rr_available { "available" } else { "unavailable" },
        layout.name,
        if negate_jitter { ", jitter negated (LARP_DLSS_JITTER=negate)" } else { "" }
    ))
}

/// `LARP_DLSS_JITTER=negate`, as [`larp_core::switch::word`] reads it.
fn parse_negate_jitter(value: Option<&str>) -> bool {
    let value = value.map(std::ffi::OsStr::new);
    larp_core::switch::word_in("LARP_DLSS_JITTER", value, &["negate"]).is_some()
}

/// The title's mode pick went through the detour: `picked` is what the
/// title's function gave, `answered` what the title is told.
pub fn mode_picked(picked: u32, answered: u32) {
    static SAID: AtomicBool = AtomicBool::new(false);
    if picked != answered && !SAID.swap(true, Relaxed) {
        tracing::debug!(picked, answered, "upscaler: the title's mode pick answered with FidelityFX in place of its own, run by DLSS or FSR");
    }
    FORCED.fetch_add(u64::from(picked != answered), Relaxed);
}

/// A DLSS feature and the parameter map it is evaluated with. Released
/// when the last share goes: the context's, and each host list's that
/// evaluated it ([`crate::host::HostList::hold`]), let go once it has run.
struct Feature {
    handle: usize,
    params: usize,
    history: History,
    /// Render and output size it was made for.
    render: [u32; 2],
    output: [u32; 2],
    quality: i32,
    /// Made to find the exposure itself (the context's flag, or a dispatch
    /// without an exposure texture).
    auto_exposure: bool,
    /// None for Super Resolution, or whether RR packs roughness with normals.
    packed: Option<bool>,
}

/// Only the dispatch following a successful evaluation can reproject from
/// this feature's history. The title's motion vectors span one frame.
#[derive(Default)]
struct History {
    /// Context dispatches start at one. Zero means the feature has no history.
    next_dispatch: AtomicU64,
}

impl History {
    /// Called under the NGX lock, together with the evaluation.
    fn needs_reset(&self, dispatch: u64, title_reset: bool) -> bool {
        title_reset || self.next_dispatch.load(Relaxed) != dispatch
    }

    /// Whether the feature has a history that `dispatch` does not follow:
    /// one or more dispatches since its last evaluation never reached NGX.
    fn skipped(&self, dispatch: u64) -> bool {
        let next = self.next_dispatch.load(Relaxed);
        next != 0 && next != dispatch
    }

    fn evaluated(&self, dispatch: u64, result: u32) {
        self.next_dispatch.store(if succeeded(result) { dispatch.wrapping_add(1) } else { 0 }, Relaxed);
    }
}

impl Drop for Feature {
    fn drop(&mut self) {
        let Some(ngx) = NGX.get() else { return };
        let _held = lock();
        // SAFETY: a handle and a map from the core, used by nothing that is
        // still to run (every list that evaluated it held a share).
        unsafe {
            let result = (ngx.release)(self.handle as *mut c_void);
            if !succeeded(result) {
                tracing::warn!(result = %result_text(result), "DLSS: a feature could not be released");
            }
            (ngx.destroy)(self.params as *mut Params);
        }
        RELEASED.fetch_add(1, Relaxed);
    }
}

/// A context the title made.
type RawSizes = ([u32; 2], [u32; 2]);
static RAW_SIZES: Mutex<Option<RawSizes>> = Mutex::new(None);

pub(crate) fn live_sizes() -> Option<RawSizes> {
    *RAW_SIZES.lock().unwrap_or_else(|e| e.into_inner())
}

struct Context {
    flags: u32,
    max_render: [u32; 2],
    max_upscale: [u32; 2],
    feature: Mutex<FeatureSlot>,
    rr_feature: Mutex<FeatureSlot>,
    /// RR has gathered guides on this context and may need cleanup after it is disabled.
    rr_used: AtomicBool,
    raw_camera: Mutex<Option<(u64, u64, [u32; 2], crate::rrraw::hit::Camera)>>,
    /// Includes dispatches for which the title's list or inputs were unavailable.
    dispatches: AtomicU64,
    /// Made for FSR: the runtime's side ([`crate::fsr`]); none, for DLSS.
    fsr: Option<crate::fsr::Context>,
}

/// Since the start: features made and released, the detour's answers that
/// were not the title's.
static CREATED: AtomicU64 = AtomicU64::new(0);
static RELEASED: AtomicU64 = AtomicU64::new(0);
static FORCED: AtomicU64 = AtomicU64::new(0);
/// Since the last report: evaluations, failed evaluations or creations,
/// resets asked, dispatches with nothing recorded (no host list or
/// resource), dispatches without an exposure texture, queries by type
/// (phase count, jitter, memory, other), and descriptions not known.
static EVALUATED: AtomicU64 = AtomicU64::new(0);
static FAILED: AtomicU64 = AtomicU64::new(0);
static RESETS: AtomicU64 = AtomicU64::new(0);
static SKIPPED: AtomicU64 = AtomicU64::new(0);
static NO_EXPOSURE: AtomicU64 = AtomicU64::new(0);
static QUERIES: [AtomicU64; 4] = [const { AtomicU64::new(0) }; 4];
/// The last dispatch's render and output size.
static SIZES: [AtomicU32; 4] = [const { AtomicU32::new(0) }; 4];
/// The jitter passed since the last report: x and y, least and most.
static JITTER: Mutex<Option<[f32; 4]>> = Mutex::new(None);
/// Diagnostics: the pre-exposure passed since the last report, least and
/// most, and how many were not finite.
#[cfg(feature = "diagnostics")]
static PRE_EXPOSURE: Mutex<Option<([f32; 2], u64)>> = Mutex::new(None);

/// Diagnostics: what a dispatch asks, as far as it stays the same from
/// frame to frame: the five resources (colour, depth, motion vectors,
/// exposure, output), the render and output sizes, a reset, and whether
/// the pre-exposure and the frame's time are finite and above 0.
#[cfg(feature = "diagnostics")]
#[derive(Clone, Copy, PartialEq, Eq)]
struct Asked {
    resources: [usize; 5],
    sizes: [u32; 4],
    reset: bool,
    sound: [bool; 2],
}

/// Diagnostics: a line at each dispatch that asks something other than the
/// one before it ([`Asked`]), the first 200: the log then has the frame at
/// which the title changed a resource, asked a reset or passed a value no
/// evaluation can use (a picture that goes black and stays so after a
/// change of scene is one of these, or is not the upscaler's).
#[cfg(feature = "diagnostics")]
fn asked(now: Asked, pre_exposure: f32, frame_ms: f32) {
    static LAST: Mutex<Option<Asked>> = Mutex::new(None);
    static SAID: AtomicU64 = AtomicU64::new(0);
    {
        let mut p = PRE_EXPOSURE.lock().unwrap_or_else(|e| e.into_inner());
        let p = p.get_or_insert(([f32::MAX, f32::MIN], 0));
        if pre_exposure.is_finite() {
            p.0 = [p.0[0].min(pre_exposure), p.0[1].max(pre_exposure)];
        } else {
            p.1 += 1;
        }
    }
    let mut last = LAST.lock().unwrap_or_else(|e| e.into_inner());
    if *last == Some(now) {
        return;
    }
    let first = last.is_none();
    *last = Some(now);
    drop(last);
    if first || SAID.fetch_add(1, Relaxed) >= 200 {
        return;
    }
    let [colour, depth, vectors, exposure, output] = now.resources;
    tracing::debug!(
        frame = crate::frame::current(),
        colour = format_args!("{colour:#x}"),
        depth = format_args!("{depth:#x}"),
        motion_vectors = format_args!("{vectors:#x}"),
        exposure = format_args!("{exposure:#x}"),
        output = format_args!("{output:#x}"),
        render = format_args!("{}x{}", now.sizes[0], now.sizes[1]),
        upscale = format_args!("{}x{}", now.sizes[2], now.sizes[3]),
        reset = now.reset,
        pre_exposure,
        frame_ms,
        "upscaler: a dispatch asks other than the one before it"
    );
}

fn header_type(desc: *const u8) -> u64 {
    // SAFETY: the title passes a description, its type first.
    unsafe { desc.cast::<u64>().read_unaligned() }
}

fn read<T: Copy>(desc: *const u8, offset: usize) -> T {
    // SAFETY: a field of the description the title passed, by the layout
    // of `ffx_upscale.h`.
    unsafe { desc.add(offset).cast::<T>().read_unaligned() }
}

/// `ffxCreateContext(context, description, allocator)`: a context for the
/// upscaler taken ([`upscaler_of`]), fixed for its life; with the title's
/// own taken (the title took the FidelityFX path itself), for the default.
/// A context is written whatever the runtime answered: the title does not
/// test the result (`gctx_ffx_fsr_create_context_q`).
pub extern "system" fn create_context(context: *mut *mut c_void, desc: *const u8, _alloc: *const c_void) -> u32 {
    let _zone = larp_tracy::zone!("upscaler: create context");
    if context.is_null() || desc.is_null() {
        return FFX_PARAMETER;
    }
    if header_type(desc) != CREATE_UPSCALE {
        once_unknown("create", header_type(desc));
        return FFX_UNKNOWN_DESCTYPE;
    }
    let upscaler = match upscaler_of(taken()) {
        OWN => [DLSS, FSR, DITTO].into_iter().find(|&u| ready(u)).unwrap_or(DLSS),
        u => u,
    };
    let (fsr, code) = match upscaler {
        FSR | DITTO => {
            let library = if upscaler == DITTO { crate::ffx::Library::Ditto } else { crate::ffx::Library::Amd };
            let (fsr, code) = crate::fsr::create(library, desc);
            (Some(fsr), code)
        }
        _ => (None, FFX_OK),
    };
    let ctx = Context {
        flags: read(desc, 0x10),
        max_render: [read(desc, 0x14), read(desc, 0x18)],
        max_upscale: [read(desc, 0x1C), read(desc, 0x20)],
        feature: Mutex::default(),
        rr_feature: Mutex::default(),
        rr_used: AtomicBool::new(false),
        raw_camera: Mutex::new(None),
        dispatches: AtomicU64::new(0),
        fsr,
    };
    if crate::rrraw::armed() {
        *RAW_SIZES.lock().unwrap_or_else(|e| e.into_inner()) = Some((ctx.max_render, ctx.max_upscale));
    }
    tracing::info!(
        upscaler = name(upscaler),
        flags = format_args!("{:#x}", ctx.flags),
        hdr = ctx.flags & FFX_HDR != 0,
        depth_inverted = ctx.flags & FFX_DEPTH_INVERTED != 0,
        auto_exposure = ctx.flags & FFX_AUTO_EXPOSURE != 0,
        max_render = format_args!("{}x{}", ctx.max_render[0], ctx.max_render[1]),
        max_upscale = format_args!("{}x{}", ctx.max_upscale[0], ctx.max_upscale[1]),
        "upscaler: the title made its FidelityFX context"
    );
    // SAFETY: the title's slot for the context.
    unsafe { context.write(Box::into_raw(Box::new(ctx)).cast()) };
    code
}

/// `ffxDestroyContext(context, allocator)`.
pub extern "system" fn destroy_context(context: *mut *mut c_void, _alloc: *const c_void) -> u32 {
    if context.is_null() {
        return FFX_PARAMETER;
    }
    // SAFETY: the title's slot, holding what `create_context` wrote.
    let ctx = unsafe { context.read() };
    if ctx.is_null() {
        return FFX_PARAMETER;
    }
    // SAFETY: made by `create_context`; the title destroys it once.
    drop(unsafe { Box::from_raw(ctx.cast::<Context>()) });
    // SAFETY: the title's slot.
    unsafe { context.write(std::ptr::null_mut()) };
    tracing::debug!("upscaler: the title destroyed its FidelityFX context");
    FFX_OK
}

const SR_MIN_PHASES: i32 = 16;
const RR_MIN_PHASES: i32 = 32;

/// DLSS takes `ceil(8 * area ratio)` phases with a floor of 16 (32 while Ray
/// Reconstruction is active, NVIDIA DLSS-RR Programming Guide §3.6);
/// `LARP_DLSS_JITTER_32=0|1` pins the 32-phase floor off or on.
fn jitter_phase_count_with(render: u32, display: u32, floor_32: bool) -> i32 {
    let ratio = display as f32 / render.max(1) as f32;
    let area = 8.0f32 * ratio * ratio;
    (area.ceil() as i32).max(if floor_32 { RR_MIN_PHASES } else { SR_MIN_PHASES })
}

fn parse_jitter_32(value: Option<&str>) -> Option<bool> {
    match value?.trim().to_ascii_lowercase().as_str() {
        "1" | "on" | "true" => Some(true),
        "0" | "off" | "false" => Some(false),
        _ => None,
    }
}

fn jitter_32_override() -> Option<bool> {
    static ASKED: OnceLock<Option<bool>> = OnceLock::new();
    *ASKED.get_or_init(|| parse_jitter_32(std::env::var("LARP_DLSS_JITTER_32").ok().as_deref()))
}

/// FSR's Halton number (`ffx_fsr3upscaler.cpp` `halton`).
fn halton(index: i32, base: i32) -> f32 {
    let (mut f, mut result) = (1.0f32, 0.0f32);
    let mut current = index;
    while current > 0 {
        f /= base as f32;
        result += f * (current % base) as f32;
        current = (current as f32 / base as f32).floor() as i32;
    }
    result
}

/// `ffxQuery(context, description)`: on an FSR context the runtime's
/// answer ([`crate::fsr::query`]), else answered here.
pub extern "system" fn query(context: *mut *mut c_void, desc: *mut u8) -> u32 {
    if desc.is_null() {
        return FFX_PARAMETER;
    }
    // SAFETY: the title's slot, holding what `create_context` wrote.
    let ctx = if context.is_null() { std::ptr::null_mut() } else { unsafe { context.read() } };
    if !ctx.is_null() {
        // SAFETY: made by `create_context`, alive until the title destroys
        // it.
        let ctx = unsafe { &*ctx.cast::<Context>() };
        if let Some(fsr) = &ctx.fsr
            && let Some(code) = crate::fsr::query(fsr, desc)
        {
            let i = match header_type(desc) {
                QUERY_PHASE_COUNT => 0,
                QUERY_JITTER_OFFSET => 1,
                _ => 2,
            };
            QUERIES[i].fetch_add(1, Relaxed);
            return code;
        }
    }
    let desc = desc.cast_const();
    match header_type(desc) {
        QUERY_PHASE_COUNT => {
            QUERIES[0].fetch_add(1, Relaxed);
            let render: u32 = read(desc, 0x10);
            let display: u32 = read(desc, 0x14);
            let out: *mut i32 = read(desc, 0x18);
            if render == 0 || out.is_null() {
                return FFX_PARAMETER;
            }
            // NVIDIA DLSS-RR Guide §3.6: >= 32 Halton phases under Ray Reconstruction, >= 16 under DLSS SR.
            let floor_32 = jitter_32_override().unwrap_or_else(|| crate::rr::asked() && crate::rr::available());
            let count = jitter_phase_count_with(render, display, floor_32);
            // SAFETY: the title's out pointer.
            unsafe { out.write(count) };
            FFX_OK
        }
        QUERY_JITTER_OFFSET => {
            QUERIES[1].fetch_add(1, Relaxed);
            let index: i32 = read(desc, 0x10);
            let count: i32 = read(desc, 0x14);
            let (x, y): (*mut f32, *mut f32) = (read(desc, 0x18), read(desc, 0x20));
            if count <= 0 || x.is_null() || y.is_null() {
                return FFX_PARAMETER;
            }
            let i = index.rem_euclid(count) + 1;
            // SAFETY: the title's out pointers.
            unsafe {
                x.write(halton(i, 2) - 0.5);
                y.write(halton(i, 3) - 0.5);
            }
            FFX_OK
        }
        QUERY_GPU_MEMORY => {
            QUERIES[2].fetch_add(1, Relaxed);
            let out: *mut u64 = read(desc, 0x10);
            if out.is_null() {
                return FFX_PARAMETER;
            }
            // SAFETY: `FfxApiEffectMemoryUsage`: total, aliasable.
            unsafe {
                out.write_unaligned(0);
                out.add(1).write_unaligned(0);
            }
            FFX_OK
        }
        other => {
            QUERIES[3].fetch_add(1, Relaxed);
            once_unknown("query", other);
            FFX_UNKNOWN_DESCTYPE
        }
    }
}

fn once_unknown(call: &str, kind: u64) {
    static SAID: AtomicBool = AtomicBool::new(false);
    if !SAID.swap(true, Relaxed) {
        tracing::warn!(call, kind = format_args!("{kind:#x}"), "DLSS: a FidelityFX description of a kind not answered (said once)");
    }
}

fn once_failed(what: &str, result: u32) {
    FAILED.fetch_add(1, Relaxed);
    static SAID: AtomicBool = AtomicBool::new(false);
    if !SAID.swap(true, Relaxed) {
        tracing::error!(
            what,
            result = %result_text(result),
            "DLSS: a call failed; the title's upscaled picture is not written (said once; counted)"
        );
    }
}

/// The perf-quality value for a render-to-output ratio. A size on the
/// title's grid ([`GRID`]) lies a little to either side of its mode's
/// ratio.
fn perf_quality(ratio: f32) -> i32 {
    match ratio {
        r if r >= 0.98 => 5,  // DLAA
        r if r >= 0.65 => 2,  // MaxQuality (0.667)
        r if r >= 0.57 => 1,  // Balanced (0.58)
        r if r >= 0.49 => 0,  // MaxPerf (0.5)
        _ => 3,               // UltraPerformance (0.333)
    }
}

/// Makes a feature on `list` for `request`.
fn make_feature(
    ngx: &Ngx,
    ctx: &Context,
    list: *mut c_void,
    request: FeatureRequest,
) -> Option<Feature> {
    let FeatureRequest { render, output, quality, auto_exposure, packed } = request;
    let started = Instant::now();
    let _zone = larp_tracy::zone!("upscaler: make the feature");
    let mut params = std::ptr::null_mut();
    // SAFETY: the export; it writes the map's pointer.
    let result = unsafe { (ngx.allocate)(&mut params) };
    if !succeeded(result) || params.is_null() {
        once_failed("allocating a parameter map", result);
        return None;
    }
    let map = Map { params, layout: ngx.layout };
    let mut flags = 0;
    if ctx.flags & FFX_HDR != 0 {
        flags |= DLSS_IS_HDR;
    }
    if ctx.flags & FFX_DISPLAY_RESOLUTION_MV == 0 {
        flags |= DLSS_MV_LOW_RES;
    }
    if ctx.flags & FFX_MV_JITTERED != 0 {
        flags |= DLSS_MV_JITTERED;
    }
    if ctx.flags & FFX_DEPTH_INVERTED != 0 {
        flags |= DLSS_DEPTH_INVERTED;
    }
    if auto_exposure {
        flags |= DLSS_AUTO_EXPOSURE;
    }
    map.set_u32(c"CreationNodeMask", 1);
    map.set_u32(c"VisibilityNodeMask", 1);
    map.set_u32(c"Width", render[0]);
    map.set_u32(c"Height", render[1]);
    map.set_u32(c"OutWidth", output[0]);
    map.set_u32(c"OutHeight", output[1]);
    map.set_i32(c"PerfQualityValue", quality);
    map.set_i32(c"DLSS.Feature.Create.Flags", flags);
    map.set_i32(c"DLSS.Enable.Output.Subrects", 0);
    map.set_i32(c"FreeMemOnReleaseFeature", 1);
    let (feature_id, hints, preset_val) = if let Some(is_packed) = packed {
        map.set_i32(c"DLSS.Denoise.Mode", 1);
        map.set_i32(c"DLSS.Roughness.Mode", i32::from(is_packed));
        map.set_i32(c"DLSS.Use.HW.Depth", 1);
        (
            NGX_FEATURE_SUPER_SAMPLING_DENOISING,
            [
                c"RayReconstruction.Hint.Render.Preset.DLAA",
                c"RayReconstruction.Hint.Render.Preset.Quality",
                c"RayReconstruction.Hint.Render.Preset.Balanced",
                c"RayReconstruction.Hint.Render.Preset.Performance",
                c"RayReconstruction.Hint.Render.Preset.UltraPerformance",
                c"RayReconstruction.Hint.Render.Preset.UltraQuality",
            ],
            crate::rr::preset(),
        )
    } else {
        (
            NGX_FEATURE_SUPER_SAMPLING,
            [
                c"DLSS.Hint.Render.Preset.DLAA",
                c"DLSS.Hint.Render.Preset.Quality",
                c"DLSS.Hint.Render.Preset.Balanced",
                c"DLSS.Hint.Render.Preset.Performance",
                c"DLSS.Hint.Render.Preset.UltraPerformance",
                c"DLSS.Hint.Render.Preset.UltraQuality",
            ],
            sr_preset(ngx.preset, ngx.without_fp8, quality),
        )
    };
    for hint in hints {
        map.set_u32(hint, preset_val);
    }
    let mut handle = std::ptr::null_mut();
    // (What the feature takes of the card is in no pool of the account:
    // the system's figures around its making say it.)
    let memory = |when| {
        if let Some(host) = crate::host::host() {
            host.log_video_memory(when);
        }
    };
    memory(if packed.is_some() {
        "right before the DLSS Ray Reconstruction feature is made"
    } else {
        "right before the DLSS feature is made"
    });
    // SAFETY: an open host list, a map of the core's and its out pointer.
    let result = unsafe { (ngx.create)(list, feature_id, params, &mut handle) };
    memory(if packed.is_some() {
        "right after the DLSS Ray Reconstruction feature is made"
    } else {
        "right after the DLSS feature is made"
    });
    if !succeeded(result) || handle.is_null() {
        // SAFETY: a map from `allocate`.
        unsafe { (ngx.destroy)(params) };
        once_failed(if packed.is_some() { "creating Ray Reconstruction feature" } else { "creating the feature" }, result);
        return None;
    }
    CREATED.fetch_add(1, Relaxed);
    if packed.is_none() {
        // Count successful SR creation (including standby) from the start
        // of the request, so a slow NGX call cannot hide a quick fallback.
        SR_BACKOFF.lock().unwrap_or_else(|e| e.into_inner()).created(started);
    }
    tracing::info!(
        render = format_args!("{}x{}", render[0], render[1]),
        output = format_args!("{}x{}", output[0], output[1]),
        perf_quality = quality,
        preset = preset_name(preset_val),
        flags = format_args!("{flags:#x}"),
        ray_reconstruction = packed.is_some(),
        packed_roughness = packed,
        "DLSS: feature made"
    );
    Some(Feature {
        handle: handle as usize,
        params: params as usize,
        history: History::default(),
        render,
        output,
        quality,
        auto_exposure,
        packed,
    })
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct FeatureRequest {
    render: [u32; 2],
    output: [u32; 2],
    quality: i32,
    auto_exposure: bool,
    packed: Option<bool>,
}

fn feature_request(
    wanted_render: [u32; 2],
    render: [u32; 2],
    output: [u32; 2],
    auto_exposure: bool,
) -> FeatureRequest {
    FeatureRequest {
        render: wanted_render,
        output,
        quality: perf_quality(render[0] as f32 / output[0].max(1) as f32),
        auto_exposure,
        packed: None,
    }
}

struct FeatureSlot<T = Feature> {
    feature: Option<Arc<T>>,
    /// A refused creation is only retried with a different request.
    refused: Option<FeatureRequest>,
    /// Ray Reconstruction's run while this (Super Resolution) feature idles.
    idle: SrIdle,
}

impl<T> Default for FeatureSlot<T> {
    fn default() -> Self {
        Self { feature: None, refused: None, idle: SrIdle::default() }
    }
}

fn ensure_feature(
    ngx: &Ngx,
    ctx: &Context,
    slot: &Mutex<FeatureSlot>,
    list: &crate::host::HostList,
    raw: *mut c_void,
    render: [u32; 2],
    request: FeatureRequest,
) -> (Option<Arc<Feature>>, bool) {
    let mut slot = slot.lock().unwrap_or_else(|e| e.into_inner());
    slot.idle = SrIdle::default();
    if slot.feature.as_ref().is_some_and(|f| {
        f.output == request.output
            && f.quality == request.quality
            && render[0] <= f.render[0]
            && render[1] <= f.render[1]
            && (f.auto_exposure || !request.auto_exposure)
            && f.packed == request.packed
    }) {
        return (slot.feature.clone(), false);
    }
    // A refused request can coexist with a different, prewarmed SR
    // feature. A cache hit on the refusal must leave that fallback intact.
    if slot.refused == Some(request) {
        return (None, false);
    }
    crate::cardzones::own(list, CARD_UPSCALING);
    let feature = {
        let _held = lock();
        make_feature(ngx, ctx, raw, request).map(Arc::new)
    };
    slot.refused = feature.is_none().then_some(request);
    let old = std::mem::replace(&mut slot.feature, feature.clone());
    // Dropping the last share calls NGX and takes its lock.
    drop(slot);
    drop(old);
    (feature, true)
}

/// Lets the slot's feature go where `release` says so, deciding and
/// detaching under the same lock as [`ensure_feature`]; the share is dropped
/// outside it (the last share calls NGX; submitted lists hold their own).
/// Whether one was let go (VODKA 90aeb8ff).
fn release_idle<T>(slot: &Mutex<FeatureSlot<T>>, release: impl FnOnce(&mut SrIdle) -> bool) -> bool {
    let mut slot = slot.lock().unwrap_or_else(|e| e.into_inner());
    if slot.feature.is_none() || !release(&mut slot.idle) {
        return false;
    }
    let feature = slot.feature.take();
    drop(slot);
    drop(feature);
    true
}

fn sr_override(value: &str) -> Option<bool> {
    match value.trim().to_ascii_lowercase().as_str() {
        "1" | "true" | "on" | "yes" => Some(true),
        "0" | "false" | "off" | "no" => Some(false),
        _ => None,
    }
}

/// The DLSS Super Resolution feature while DLSS Ray Reconstruction is
/// active (`LARP_DLSS_KEEP_SR`, an existing switch): `1`/`on` keeps it
/// resident in VRAM, `0`/`off` lets it go at RR's first success; unset or
/// anything else is auto: kept on cards with a budget of 10 GiB or more and
/// 1 GiB free, let go on smaller ones after 3 s of consecutive RR
/// evaluations ([`SrIdle::after_rr`]), and kept for the session once it was
/// needed again within 15 s of a release ([`SrBackoff`]). Keeping it avoids
/// synchronous NGX re-creation freezes on fades that briefly drop back from
/// RR to SR (credit: Xmarc / @recompdev).
fn keep_sr_with_rr() -> Option<bool> {
    static KEEP: OnceLock<Option<bool>> = OnceLock::new();
    *KEEP.get_or_init(|| std::env::var("LARP_DLSS_KEEP_SR").ok().and_then(|s| sr_override(&s)))
}

/// A context can be replaced during a settings change: the backoff holds for
/// the whole session, apart from each slot's run of RR frames.
enum SrBackoff {
    Armed,
    Released(Instant),
    Disabled,
}

static SR_BACKOFF: Mutex<SrBackoff> = Mutex::new(SrBackoff::Armed);

impl SrBackoff {
    fn created(&mut self, started: Instant) {
        if let Self::Released(released) = *self
            && let Some(elapsed) = started.checked_duration_since(released)
        {
            if elapsed < Duration::from_secs(15) {
                *self = Self::Disabled;
                tracing::info!("DLSS: SR needed again soon after release, keeping it resident for this session");
            } else {
                *self = Self::Armed;
            }
        }
    }
}

#[derive(Default)]
struct SrIdle {
    last_rr: u64,
    clean: u32,
    since: Option<Instant>,
}

impl SrIdle {
    /// One RR success at `dispatch`: whether the idle SR feature goes now.
    /// Brief fades can alternate RR and SR (Xmarc / @recompdev): both 3 s
    /// and 4 consecutive successes are needed before `room` (a DXGI look)
    /// is asked, at most once per such interval.
    fn after_rr(
        &mut self,
        dispatch: u64,
        keep: Option<bool>,
        now: Instant,
        backoff: &Mutex<SrBackoff>,
        room: impl FnOnce() -> bool,
    ) -> bool {
        if let Some(keep) = keep {
            return !keep;
        }
        if self.last_rr.checked_add(1) != Some(dispatch) {
            *self = Self::default();
        }
        self.last_rr = dispatch;
        self.clean = self.clean.saturating_add(1);
        let since = *self.since.get_or_insert(now);
        if self.clean < 4 || now.duration_since(since) < Duration::from_secs(3) {
            return false;
        }
        *self = Self::default();
        let mut backoff = backoff.lock().unwrap_or_else(|e| e.into_inner());
        if matches!(*backoff, SrBackoff::Disabled) || room() {
            return false;
        }
        *backoff = SrBackoff::Released(now);
        true
    }
}

/// Room to keep a resident SR feature: less than a speculative creation
/// needs ([`prewarm_room`]).
fn keep_sr_room(budget: u64, used: u64) -> bool {
    budget >= 10 << 30 && budget.saturating_sub(used) >= 1 << 30
}

#[cfg(test)]
mod sr_idle_tests {
    use super::{Arc, Duration, FeatureSlot, Instant, Mutex, SrBackoff, SrIdle, keep_sr_room, prewarm_room, release_idle};

    #[test]
    fn sr_on_8gb_requires_three_seconds_of_consecutive_rr_before_release() {
        let in_flight = Arc::new(());
        let slot = Mutex::new(FeatureSlot { feature: Some(in_flight.clone()), ..Default::default() });
        let backoff = Mutex::new(SrBackoff::Armed);
        let start = Instant::now();
        let rr = |dispatch: u64, ms: u64| {
            release_idle(&slot, |idle| {
                idle.after_rr(dispatch, None, start + Duration::from_millis(ms), &backoff, || keep_sr_room(7 << 30, 5 << 30))
            })
        };
        assert!(!rr(1, 0));
        assert!(!rr(2, 3000)); // A pause alone is not enough.
        // Missing dispatches stand for SR fallbacks or skipped evaluations.
        assert!(!rr(4, 4000));
        assert!(!rr(5, 4022));
        assert!(!rr(6, 4044));
        assert!(!rr(7, 4066));
        assert!(!rr(8, 6999));
        assert_eq!(Arc::strong_count(&in_flight), 2);
        assert!(rr(9, 7000));
        assert_eq!(Arc::strong_count(&in_flight), 1);
        assert!(!rr(10, 7016));
    }

    #[test]
    fn sr_on_12gb_stays_until_headroom_changes() {
        let gb = 1u64 << 30;
        let (budget, used) = (101 * gb / 10, 88 * gb / 10);
        assert!(keep_sr_room(budget, used));
        assert!(!prewarm_room(budget, used));
        assert!(keep_sr_room(10 * gb, 9 * gb));
        assert!(!keep_sr_room(10 * gb - 1, 0));
        assert!(!keep_sr_room(budget, budget + 1));
        let mut idle = SrIdle::default();
        let backoff = Mutex::new(SrBackoff::Armed);
        let start = Instant::now();
        let mut queries = 0;
        for dispatch in 0..=60u64 {
            let now = start + Duration::from_millis(dispatch * 100);
            assert!(!idle.after_rr(dispatch + 1, None, now, &backoff, || {
                queries += 1;
                keep_sr_room(budget, used)
            }));
        }
        assert_eq!(queries, 1);
        assert!(idle.after_rr(62, None, start + Duration::from_millis(6100), &backoff, || {
            keep_sr_room(budget, budget - gb + 1)
        }));
    }

    #[test]
    fn quick_sr_recreation_disables_auto_release_across_contexts_for_the_session() {
        let start = Instant::now();
        for (delay_ms, release_again) in [(14_999u64, false), (15_000, true)] {
            let mut backoff = Mutex::new(SrBackoff::Armed);
            let run = |now: Instant, backoff: &Mutex<SrBackoff>| {
                let mut idle = SrIdle::default();
                (1..=4u64).any(|n| idle.after_rr(n, None, now + Duration::from_secs(n - 1), backoff, || false))
            };
            assert!(run(start, &backoff));
            let released = start + Duration::from_secs(3);
            backoff.get_mut().unwrap().created(released + Duration::from_millis(delay_ms));
            assert_eq!(run(released + Duration::from_secs(30), &backoff), release_again);
            if !release_again {
                backoff.get_mut().unwrap().created(released + Duration::from_secs(60));
                assert!(!run(released + Duration::from_secs(120), &backoff));
            }
        }
    }

    #[test]
    fn sr_explicit_overrides_bypass_the_budget_and_grace_period() {
        let backoff = Mutex::new(SrBackoff::Disabled);
        for (value, keep) in [
            ("1", true),
            (" true ", true),
            ("ON", true),
            ("Yes", true),
            ("0", false),
            ("False", false),
            ("off", false),
            (" no ", false),
        ] {
            let mut idle = SrIdle::default();
            let setting = super::sr_override(value);
            assert_eq!(setting, Some(keep));
            for dispatch in 1..=5u64 {
                assert_eq!(idle.after_rr(dispatch, setting, Instant::now(), &backoff, || panic!("unexpected query")), !keep);
            }
        }
        assert_eq!(super::sr_override(""), None);
        assert_eq!(super::sr_override("auto"), None);
    }
}

// Tequila 94e3ef8: RR can first succeed well after dispatch one. Prepare
// SR on that creation if there's room and the fallback slot is vacant.
// Check vacancy under the same lock as creation so a concurrent SR
// evaluation can never lose its feature or its refusal history.
fn standby_request(rr: FeatureRequest, resident: bool, refused: Option<FeatureRequest>) -> Option<FeatureRequest> {
    let sr = FeatureRequest { packed: None, ..rr };
    (!resident && refused != Some(sr)).then_some(sr)
}

fn prewarm_room(budget: u64, used: u64) -> bool {
    budget >= 10 << 30 && budget.saturating_sub(used) >= 2 << 30
}

// Only the feature changes on success. A prior refusal belongs to the
// real SR request and must survive either outcome of this speculative one.
impl<T> FeatureSlot<T> {
    fn install_standby(&mut self, standby: &Option<Arc<T>>) {
        debug_assert!(self.feature.is_none());
        self.feature.clone_from(standby);
    }
}

pub(crate) fn raw_trace_camera_matrices(
    camera: crate::rrraw::hit::Camera,
    render: [u32; 2],
    planes: [f32; 2],
    fov: f32,
    depth_inverted: bool,
) -> Option<[[[f32; 4]; 4]; 2]> {
    if render.contains(&0) || (camera.projection[3][2] > 0.0) != depth_inverted {
        return None;
    }
    let scale = [camera.projection[0][0], camera.projection[1][1]];
    let pose = crate::rrhit::GpuCamera::from_rh_pose(camera.world_to_view, camera.position, scale)?;
    let mut clip = view_to_clip(planes, fov, pose.scale[1] / pose.scale[0], depth_inverted)?;
    clip[2] = clip[2].map(|v| -v);
    Some([pose.world_to_view_lh, clip])
}

fn view_to_clip(planes: [f32; 2], fov: f32, aspect: f32, depth_inverted: bool) -> Option<[[f32; 4]; 4]> {
    let near = planes[0].min(planes[1]);
    let far = planes[0].max(planes[1]);
    if !(near > 0.0 && far > near && far.is_finite() && fov > 0.01 && fov < 3.1 && aspect > 0.1 && aspect < 10.0) {
        return None;
    }
    let sx = 1.0 / ((fov / 2.0).tan() * aspect);
    let sy = 1.0 / (fov / 2.0).tan();
    let (a, b) = if depth_inverted {
        (near / (far - near), near * far / (far - near))
    } else {
        (far / (near - far), near * far / (near - far))
    };
    Some([[sx, 0.0, 0.0, 0.0], [0.0, sy, 0.0, 0.0], [0.0, 0.0, a, -1.0], [0.0, 0.0, b, 0.0]])
}

#[allow(clippy::too_many_arguments)]
fn set_eval_common(
    map: &Map,
    color: *mut c_void,
    out: *mut c_void,
    depth: *mut c_void,
    vectors: *mut c_void,
    exposure: Option<*mut c_void>,
    jitter: [f32; 2],
    scale: [f32; 2],
    render: [u32; 2],
    frame_ms: f32,
    pre_exposure: f32,
    reset: bool,
) {
    map.set_resource(c"Color", color);
    map.set_resource(c"Output", out);
    map.set_resource(c"Depth", depth);
    map.set_resource(c"MotionVectors", vectors);
    map.set_resource(c"ExposureTexture", exposure.unwrap_or(std::ptr::null_mut()));
    // ZerefDragnee1l 3c88d8940 / 1fd05bbf0: no NaN or infinity reaches NGX (one spreads as pink/white blobs).
    let safe_jitter = sanitize_jitter(jitter);
    let safe_scale = sanitize_mv_scale(scale);
    let (safe_pre_exposure, safe_frame_ms) = sanitize_scalars(pre_exposure, frame_ms);
    map.set_f32(c"Jitter.Offset.X", safe_jitter[0]);
    map.set_f32(c"Jitter.Offset.Y", safe_jitter[1]);
    map.set_f32(c"MV.Scale.X", safe_scale[0]);
    map.set_f32(c"MV.Scale.Y", safe_scale[1]);
    map.set_i32(c"Reset", i32::from(reset));
    map.set_f32(c"Sharpness", 0.0);
    map.set_u32(c"DLSS.Render.Subrect.Dimensions.Width", render[0]);
    map.set_u32(c"DLSS.Render.Subrect.Dimensions.Height", render[1]);
    map.set_f32(c"DLSS.Pre.Exposure", safe_pre_exposure);
    map.set_f32(c"DLSS.Exposure.Scale", 1.0);
    map.set_f32(c"FrameTimeDeltaInMsec", safe_frame_ms);
}

/// A title resource's host copy, made readable as a draw's shader view is
/// (`draw.rs` `readable`): the title hands its upscaler inputs in a layout
/// shaders read them in.
fn input(list: &crate::host::HostList, resource: This) -> Option<*mut c_void> {
    input_resource(list, resource).map(ID3D12Resource::as_raw)
}

/// As [`input`], the host copy itself (for [`crate::fsr`]).
pub(crate) fn input_resource<'a>(list: &crate::host::HostList, resource: This) -> Option<&'a ID3D12Resource> {
    resolved_input(list, resource, crate::resource::alias_of(resource))
}

fn resolved_input<'a>(
    list: &crate::host::HostList,
    resource: This,
    source: Option<This>,
) -> Option<&'a ID3D12Resource> {
    const NON_PIXEL_SHADER_RESOURCE: u32 = 0x40;
    if resource.is_null() {
        return None;
    }
    let aliased = source.is_some_and(|source| crate::texture::alias(list, resource, source));
    #[cfg(feature = "diagnostics")]
    if !aliased
        && let Some(t) = crate::resource::host_resource(resource)
        && crate::texture::title_written(t)
    {
        crate::texture::used(resource);
    }
    #[cfg(not(feature = "diagnostics"))]
    let _ = aliased;
    crate::list::uses(list, resource, NON_PIXEL_SHADER_RESOURCE);
    crate::resource::host_resource(resource)
}

/// The output's host copy: the title hands its upscaler an output in the
/// unordered access layout.
fn output(list: &crate::host::HostList, resource: This) -> Option<*mut c_void> {
    output_resource(list, resource).map(ID3D12Resource::as_raw)
}

/// As [`output`], the host copy itself (for [`crate::fsr`]).
pub(crate) fn output_resource<'a>(list: &crate::host::HostList, resource: This) -> Option<&'a ID3D12Resource> {
    const UNORDERED_ACCESS: u32 = 0x8;
    if resource.is_null() {
        return None;
    }
    crate::list::uses(list, resource, UNORDERED_ACCESS);
    crate::resource::host_resource(resource)
}

// Adapted from ZerefDragnee1l's LarpCity #1558 (via VODKA 0585b408). The title
// can leave the reactive mask in its producer's UAV layout. input() tracks
// use, while transitions on title textures must be recorded as enhanced barriers.
const MASK_READ: u32 = 0x40; // D3D12_RESOURCE_STATE_NON_PIXEL_SHADER_RESOURCE
const MASK_OFFSET: usize = 0xD8;
const MASK_STATE: usize = MASK_OFFSET + std::mem::offset_of!(crate::ffx::Resource, state);
const _: () = assert!(MASK_STATE == 0x100);
const TRANSPARENCY_OFFSET: usize = 0x108;
const TRANSPARENCY_STATE: usize = TRANSPARENCY_OFFSET + std::mem::offset_of!(crate::ffx::Resource, state);
const _: () = assert!(TRANSPARENCY_STATE == 0x130);

/// `LARP_DLSS_RR_MASK=bias|firefly|off` (default `bias`): controls `DLSS.Input.Bias.Current.Color.Mask` for RR.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum RrMaskMode {
    Bias,
    Firefly,
    Off,
}

fn rr_mask_mode() -> RrMaskMode {
    static MODE: OnceLock<RrMaskMode> = OnceLock::new();
    *MODE.get_or_init(|| match std::env::var("LARP_DLSS_RR_MASK").ok().as_deref().map(str::trim) {
        Some(v) if v.eq_ignore_ascii_case("off") || v == "0" || v.eq_ignore_ascii_case("false") || v.eq_ignore_ascii_case("none") => {
            RrMaskMode::Off
        }
        Some(v) if v.eq_ignore_ascii_case("firefly") => RrMaskMode::Firefly,
        _ => RrMaskMode::Bias,
    })
}

fn rr_mask_srv_format(
    texture: &ID3D12Resource,
    render: [u32; 2],
) -> Option<windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT> {
    use windows::Win32::Graphics::Direct3D12::{
        D3D12_RESOURCE_DIMENSION_TEXTURE2D, D3D12_RESOURCE_FLAG_DENY_SHADER_RESOURCE, D3D12_RESOURCE_FLAG_NONE,
    };
    use windows::Win32::Graphics::Dxgi::Common::*;
    // SAFETY: live D3D12 resource.
    let desc = unsafe { texture.GetDesc() };
    if desc.Dimension != D3D12_RESOURCE_DIMENSION_TEXTURE2D
        || desc.DepthOrArraySize == 0
        || desc.SampleDesc.Count != 1
        || (desc.Flags & D3D12_RESOURCE_FLAG_DENY_SHADER_RESOURCE) != D3D12_RESOURCE_FLAG_NONE
        || desc.Width < u64::from(render[0])
        || desc.Height < render[1]
    {
        return None;
    }
    Some(match desc.Format {
        DXGI_FORMAT_R8_TYPELESS | DXGI_FORMAT_R8_UNORM => DXGI_FORMAT_R8_UNORM,
        DXGI_FORMAT_R16_TYPELESS | DXGI_FORMAT_R16_FLOAT => DXGI_FORMAT_R16_FLOAT,
        DXGI_FORMAT_R16_UNORM => DXGI_FORMAT_R16_UNORM,
        DXGI_FORMAT_R32_TYPELESS | DXGI_FORMAT_R32_FLOAT => DXGI_FORMAT_R32_FLOAT,
        DXGI_FORMAT_R8G8_TYPELESS | DXGI_FORMAT_R8G8_UNORM => DXGI_FORMAT_R8G8_UNORM,
        DXGI_FORMAT_R16G16_TYPELESS | DXGI_FORMAT_R16G16_FLOAT => DXGI_FORMAT_R16G16_FLOAT,
        DXGI_FORMAT_R8G8B8A8_TYPELESS | DXGI_FORMAT_R8G8B8A8_UNORM | DXGI_FORMAT_R8G8B8A8_UNORM_SRGB => {
            DXGI_FORMAT_R8G8B8A8_UNORM
        }
        DXGI_FORMAT_R16G16B16A16_TYPELESS | DXGI_FORMAT_R16G16B16A16_FLOAT => DXGI_FORMAT_R16G16B16A16_FLOAT,
        _ => return None,
    })
}

/// RR and its SR fallback borrow the same title texture. Restore the
/// producer's layout once, including on a failed fallback's early return.
struct RestoreMask<F: Fn(u32, u32)> {
    transition: F,
    before: u32,
}

impl<F: Fn(u32, u32)> Drop for RestoreMask<F> {
    fn drop(&mut self) {
        (self.transition)(MASK_READ, self.before);
    }
}

fn reactive_input<T, F: Fn(u32, u32)>(
    state: Option<u32>,
    placed_alias: bool,
    transition: F,
    input: impl FnOnce() -> Option<T>,
) -> (Option<T>, Option<RestoreMask<F>>) {
    let Some(state) = state else { return (None, None) };
    let Some(before) = crate::ffx::texture_legacy_state(state) else {
        static SAID: AtomicBool = AtomicBool::new(false);
        if !SAID.swap(true, Relaxed) {
            tracing::warn!(
                state = format_args!("{state:#x}"),
                "DLSS: skipping title reactive mask with unsupported texture state (said once)"
            );
        }
        return (None, None);
    };
    // For a format alias the input path copies into an untracked placed
    // texture in COMMON. The producer layout does not describe that copy.
    let restore = (!placed_alias && before & MASK_READ == 0).then(|| {
        transition(before, MASK_READ);
        RestoreMask { transition, before }
    });
    match input() {
        Some(resource) => (Some(resource), restore),
        None => (None, None), // drop any restore guard before returning
    }
}

/// What the card's time in the feature's making and evaluation goes under
/// (`crate::cardzones`).
pub(crate) const CARD_UPSCALING: &str = "layer: DLSS upscaling";

/// `ffxDispatch(context, description)`: on an FSR context the runtime's
/// dispatch ([`crate::fsr::dispatch`]), else DLSS evaluated where the
/// title's list stands.
pub extern "system" fn dispatch(context: *mut *mut c_void, desc: *const u8) -> u32 {
    let _zone = larp_tracy::zone!("upscaler: evaluate");
    if context.is_null() || desc.is_null() {
        return FFX_PARAMETER;
    }
    if header_type(desc) != DISPATCH_UPSCALE {
        once_unknown("dispatch", header_type(desc));
        return FFX_UNKNOWN_DESCTYPE;
    }
    // SAFETY: the title's slot, holding what `create_context` wrote.
    let ctx = unsafe { context.read() };
    if ctx.is_null() {
        return FFX_PARAMETER;
    }
    // SAFETY: made by `create_context`, alive until the title destroys it.
    let ctx = unsafe { &*ctx.cast::<Context>() };
    let title_list = read::<usize>(desc, 0x10) as This;
    // `FfxApiResource`: the resource first, 0x30 bytes each.
    let resource = |offset: usize| read::<usize>(desc, offset) as This;
    let (color, depth, vectors, exposure, out) =
        (resource(0x18), resource(0x48), resource(0x78), resource(0xA8), resource(0x138));
    let title_mask = resource(MASK_OFFSET);
    let raw_transparency = resource(TRANSPARENCY_OFFSET);
    let title_transparency = if raw_transparency == title_mask { std::ptr::null_mut() } else { raw_transparency };
    let mut jitter: [f32; 2] = [read(desc, 0x168), read(desc, 0x16C)];
    let title_jitter = jitter;
    if ctx.fsr.is_none() && NGX.get().is_some_and(|ngx| ngx.negate_jitter) {
        jitter = [-jitter[0], -jitter[1]];
    }
    let scale: [f32; 2] = [read(desc, 0x170), read(desc, 0x174)];
    let render: [u32; 2] = [read(desc, 0x178), read(desc, 0x17C)];
    let upscale: [u32; 2] = [read(desc, 0x180), read(desc, 0x184)];
    let frame_ms: f32 = read(desc, 0x190);
    let pre_exposure: f32 = read(desc, 0x194);
    let reset = read::<u8>(desc, 0x198) != 0;
    let dispatch_flags: u32 = read(desc, 0x1AC);
    if dispatch_flags != 0 && ctx.fsr.is_none() {
        static SAID: AtomicBool = AtomicBool::new(false);
        if !SAID.swap(true, Relaxed) {
            tracing::warn!(flags = format_args!("{dispatch_flags:#x}"), "DLSS: a dispatch has FidelityFX flags DLSS has no input for (said once)");
        }
    }
    for (i, v) in render.iter().chain(&upscale).enumerate() {
        SIZES[i].store(*v, Relaxed);
    }
    {
        let mut j = JITTER.lock().unwrap_or_else(|e| e.into_inner());
        let j = j.get_or_insert([f32::MAX, f32::MIN, f32::MAX, f32::MIN]);
        *j = [j[0].min(jitter[0]), j[1].max(jitter[0]), j[2].min(jitter[1]), j[3].max(jitter[1])];
    }
    {
        static SAID: AtomicBool = AtomicBool::new(false);
        if !SAID.swap(true, Relaxed) {
            tracing::debug!(
                render = format_args!("{}x{}", render[0], render[1]),
                upscale = format_args!("{}x{}", upscale[0], upscale[1]),
                jitter = format_args!("{} {}", jitter[0], jitter[1]),
                motion_scale = format_args!("{} {}", scale[0], scale[1]),
                frame_ms,
                pre_exposure,
                reset,
                exposure_given = !exposure.is_null(),
                upscaler = if ctx.fsr.is_some() { "FSR" } else { "DLSS" },
                "upscaler: the title's first upscaler dispatch"
            );
        }
    }
    #[cfg(feature = "diagnostics")]
    asked(
        Asked {
            resources: [color, depth, vectors, exposure, out].map(|r| r as usize),
            sizes: [render[0], render[1], upscale[0], upscale[1]],
            reset,
            sound: [pre_exposure.is_finite() && pre_exposure > 0.0, frame_ms.is_finite() && frame_ms > 0.0],
        },
        pre_exposure,
        frame_ms,
    );
    if let Some(fsr) = &ctx.fsr {
        return crate::fsr::dispatch(fsr, ctx.flags, desc, title_list);
    }
    let Some(ngx) = NGX.get() else { return FFX_ERROR };
    let dispatch = ctx.dispatches.fetch_add(1, Relaxed).wrapping_add(1);
    let mut code = FFX_ERROR;
    let mut ran = false;
    let (title_color, title_depth, title_vectors) = (color, depth, vectors);
    let rr_requested = crate::rr::asked();
    if crate::rrraw::armed() {
        *RAW_SIZES.lock().unwrap_or_else(|e| e.into_inner()) = Some((render, upscale));
    }
    let rr_ready = rr_requested && crate::rr::available();
    if reset && rr_ready {
        crate::rr::reset_guides(Some(crate::queue::presented() + 1));
    }
    crate::list::with_state(title_list, |list, state| {
        ran = true;
        if list.is_compute() {
            // (NGX records into the title's list as it is: said once, so a
            // run tells where the upscaler went with async compute.)
            static SAID: AtomicBool = AtomicBool::new(false);
            if !SAID.swap(true, Relaxed) {
                tracing::info!("DLSS: the title's upscaler dispatch is on a compute list (async compute)");
            }
        }
        // The colour's host copy once, for the upscaler and Ray Reconstruction both.
        let color_res = input_resource(list, title_color);
        let depth_res = input_resource(list, depth);
        let motion_res = input_resource(list, vectors);
        let found = (color_res.map(Interface::as_raw), depth_res.map(Interface::as_raw), motion_res.map(Interface::as_raw), output(list, out));
        let (Some(color), Some(depth), Some(vectors), Some(out)) = found else {
            SKIPPED.fetch_add(1, Relaxed);
            static SAID: AtomicBool = AtomicBool::new(false);
            if !SAID.swap(true, Relaxed) {
                tracing::warn!(
                    colour = found.0.is_some(),
                    depth = found.1.is_some(),
                    motion_vectors = found.2.is_some(),
                    output = found.3.is_some(),
                    "DLSS: a dispatch recorded nothing; a resource the title named has no host copy (false), and the \
                     output keeps what it had (said once; counted)"
                );
            }
            return;
        };
        let exposure = input(list, exposure);
        let mask_state = (!title_mask.is_null() && crate::resource::host_side(title_mask).is_some())
            .then(|| read::<u32>(desc, MASK_STATE));
        let mask_alias = mask_state.and_then(|_| crate::resource::alias_of(title_mask));
        let (reactive_res, restore_mask) = reactive_input(
            mask_state,
            mask_alias.is_some(),
            |from, to| crate::barriers::title_transition(list, title_mask as usize, u32::MAX, from, to),
            || resolved_input(list, title_mask, mask_alias),
        );
        let reactive = reactive_res.map(ID3D12Resource::as_raw);
        let transparency_state = (rr_ready
            && rr_mask_mode() == RrMaskMode::Bias
            && !title_transparency.is_null()
            && crate::resource::host_side(title_transparency).is_some())
        .then(|| read::<u32>(desc, TRANSPARENCY_STATE));
        let transparency_alias = transparency_state.and_then(|_| crate::resource::alias_of(title_transparency));
        let (transparency_res, restore_transparency) = reactive_input(
            transparency_state,
            transparency_alias.is_some(),
            |from, to| crate::barriers::title_transition(list, title_transparency as usize, u32::MAX, from, to),
            || resolved_input(list, title_transparency, transparency_alias),
        );
        if exposure.is_none() {
            NO_EXPOSURE.fetch_add(1, Relaxed);
        }
        let raw = list.list.as_raw();
        let wanted_render = [ctx.max_render[0].max(render[0]), ctx.max_render[1].max(render[1])];
        // With no exposure texture the feature finds the exposure.
        let auto_exposure = ctx.flags & FFX_AUTO_EXPOSURE != 0 || exposure.is_none();
        let request = feature_request(wanted_render, render, upscale, auto_exposure);
        let planes = [read(desc, 0x19C), read(desc, 0x1A0)];
        let fov = read(desc, 0x1A4);
        let depth_inverted = ctx.flags & FFX_DEPTH_INVERTED != 0;

        let raw_eval = crate::rrraw::begin_eval(rr_ready);
        let boot = crate::rrraw::state::boot_frame();
        // Fetch the Beer RR camera before `rr::gather` so `rr::convert` has real per-pixel
        // view rays (N.V) for EnvBRDFApprox2 instead of falling back to hardcoded nov = 0.5.
        // When `ffxDispatch` records ahead of `boot_trace` on another worker thread, fall back
        // to the live CPU viewport camera (`dlssfg::rr_view`) so `WorldToViewMatrix`, `rr::convert`,
        // and `rrraw::boot_hit_trace` never lose their camera or falsely reset RR history.
        let trace_camera = boot.and_then(|frame| {
            depth_res.and_then(|depth| crate::rrraw::boot_trace_camera(frame, depth, render, title_jitter))
        });
        let override_view = trace_camera
            .map(crate::rr::View::from_raw_camera)
            .or_else(|| boot.and_then(|_| crate::dlssfg::rr_view(planes, fov, depth_inverted)));
        let mask_mode = rr_mask_mode();
        let rr_masks = if mask_mode == RrMaskMode::Bias {
            [
                reactive_res.and_then(|t| rr_mask_srv_format(t, render).map(|f| (t, f))),
                transparency_res.and_then(|t| rr_mask_srv_format(t, render).map(|f| (t, f))),
            ]
        } else {
            [None, None]
        };
        let mut reconstructed = None;
        let mut hit_recorded = false;
        let gathered = if rr_ready {
            crate::rr::gather(
                list,
                render,
                ctx.flags,
                color_res,
                depth_res,
                override_view,
                mask_mode != RrMaskMode::Off,
                rr_masks,
            )
        } else {
            None
        };
        // Only the conversion reads the transparency texture.
        drop(restore_transparency);
        if let Some(mut guides) = gathered {
            // NGX DLSS-RR contract (LMB v0.8.1): never set DLSS_AUTO_EXPOSURE on RR;
            // ExposureTexture is bound when present and NULL when absent.
            let rr_request = FeatureRequest { packed: Some(guides.packed), auto_exposure: false, ..request };
            let (feature, made) = ensure_feature(ngx, ctx, &ctx.rr_feature, list, raw, render, rr_request);
            if let Some(feature) = feature {
                crate::cardzones::own(list, "layer: DLSS Ray Reconstruction");
                let map = Map { params: feature.params as *mut Params, layout: ngx.layout };
                let mut wtv = guides.view.map(|v| v.world_to_view);
                let mut vtc = view_to_clip(planes, fov, render[0] as f32 / render[1].max(1) as f32, depth_inverted);

                if let Some(frame) = boot {
                    // VODKA's stock matrices are right-handed. The Beer interface
                    // and its fallback camera use left-handed matrices.
                    if let Some([view, clip]) = trace_camera.and_then(|camera| {
                        raw_trace_camera_matrices(camera, render, planes, fov, depth_inverted)
                    }) {
                        wtv = Some(view);
                        vtc = Some(clip);
                    } else {
                        if let Some(view) = &mut wtv {
                            for row in view { row[2] = -row[2]; }
                        }
                        if let Some(clip) = &mut vtc { clip[2] = clip[2].map(|v| -v); }
                    }
                    let record = || {
                        use crate::rrraw::{self, guides};
                        let depth = depth_res.ok_or("no raw scene depth")?;
                        let hit = guides.hit.as_ref().ok_or("no raw hit target")?;
                        let camera = trace_camera
                            .or_else(|| Some(rrraw::hit::Camera::from_lh([wtv?, vtc?])))
                            .ok_or("no raw camera")?;
                        let trace = rrraw::boot_hit_trace(frame, depth, render, camera)?;
                        let targets = guides::Targets { specular: &guides.specular, normals: &guides.normals, hit };
                        rrraw::record_surface_chain(list, &trace, depth, &guides.albedo, targets,
                            title_jitter, frame.token, guides::surfaces::capture_key()).map(|reflector| (trace.camera, reflector))
                    };
                    match record() {
                        Ok((camera, reflector)) => {
                            hit_recorded = true;
                            // Never reuse a camera across a reset, resize, skipped frame or context.
                            if frame.token.knobs.specmv && ctx.flags & FFX_DISPLAY_RESOLUTION_MV == 0 {
                                use crate::rrraw::guides::specular_motion as motion;
                                let prior = ctx.raw_camera.lock().unwrap_or_else(|e| e.into_inner())
                                    .replace((frame.generation, dispatch, render, camera));
                                if !reset && let Some((generation, seq, size, previous)) = prior
                                    && (generation, seq.wrapping_add(1), size) == (frame.generation, dispatch, render)
                                    && let (Some(scene_depth), Some(primary_motion), Some(hit_distance)) =
                                        (depth_res, motion_res, guides.hit.as_ref())
                                {
                                    let inputs = motion::Inputs {
                                        scene_depth, primary_motion, hit_distance,
                                        reflector: reflector.as_ref(), normals: &guides.normals,
                                    };
                                    let params = motion::Params {
                                        current: &camera, previous: &previous,
                                        motion_scale_uv: [scale[0] / render[0] as f32, scale[1] / render[1] as f32],
                                        hit_binding: if crate::rr::hit_off() { motion::HitBinding::Null } else { motion::HitBinding::Keep },
                                    };
                                    if let Ok(binding) = motion::record(list, inputs, render, params) {
                                        guides.specular_mv = Some(binding.motion);
                                        if binding.hit_distance.is_none() { guides.hit = None; }
                                    }
                                }
                            }
                        }
                        Err(why) => {
                            crate::rrraw::state::boot_refused(frame, why);
                            guides.hit = None;
                        }
                    }
                } else if raw_eval.raw {
                    use crate::rrraw::guides::Targets;
                    if !guides.hit.as_ref().is_some_and(|hit| crate::rrraw::guide_hit(
                        list, depth_res, &guides.albedo,
                        Targets { specular: &guides.specular, normals: &guides.normals, hit },
                        render, title_jitter,
                    )) {
                        guides.hit = None;
                    }
                }
                let rr_reset = reset || raw_eval.reset || crate::rr::switching(true)
                    || (boot.is_some() && crate::rrraw::state::boot_eval_reset());
                let rr_reactive = match mask_mode {
                    RrMaskMode::Off => None,
                    RrMaskMode::Firefly => guides.reactive.as_ref().map(Interface::as_raw),
                    RrMaskMode::Bias => guides.reactive.as_ref().map(Interface::as_raw).or(reactive),
                };
                let rr_color = guides.color.as_ref().map_or(color, Interface::as_raw);
                {
                    static LOGGED_RR_INPUTS: AtomicBool = AtomicBool::new(false);
                    if !LOGGED_RR_INPUTS.swap(true, Relaxed) {
                        tracing::info!(
                            ?mask_mode,
                            reactive_given = reactive_res.is_some(),
                            transparency_given = transparency_res.is_some(),
                            rr_mask_bound = rr_reactive.is_some(),
                            rr_color_sanitized = guides.color.is_some(),
                            rr_camera_valid = guides.view.is_some(),
                            trace_camera_valid = trace_camera.is_some(),
                            wtv_valid = wtv.is_some(),
                            vtc_valid = vtc.is_some(),
                            hit_bound = guides.hit.is_some(),
                            "DLSS Ray Reconstruction: evaluation inputs active"
                        );
                    }
                    if boot.is_some() {
                        static TRACE_HITS: AtomicU64 = AtomicU64::new(0);
                        static CPU_FALLBACKS: AtomicU64 = AtomicU64::new(0);
                        let hits = if trace_camera.is_some() {
                            TRACE_HITS.fetch_add(1, Relaxed) + 1
                        } else {
                            TRACE_HITS.load(Relaxed)
                        };
                        let fallbacks = if trace_camera.is_none() {
                            CPU_FALLBACKS.fetch_add(1, Relaxed) + 1
                        } else {
                            CPU_FALLBACKS.load(Relaxed)
                        };
                        let total = hits + fallbacks;
                        if total == 120 || total == 600 {
                            tracing::info!(
                                trace_cam_hits = hits,
                                cpu_cam_fallbacks = fallbacks,
                                "Beer RR: camera source breakdown"
                            );
                        }
                    }
                }
                // Flush any held/folded barriers on the host command list before NGX runs.
                list.list.flush();
                crate::cardzones::own(list, CARD_UPSCALING);
                let (result, rr_reset) = {
                    let _held = lock();
                    let rr_reset = feature.history.needs_reset(dispatch, rr_reset);
                    set_eval_common(&map, rr_color, out, depth, vectors, exposure, jitter, scale, render, frame_ms, pre_exposure, rr_reset);
                    map.set_resource(c"DLSS.Input.DiffuseAlbedo", guides.albedo.as_raw());
                    map.set_resource(c"DLSS.Input.SpecularAlbedo", guides.specular.as_raw());
                    map.set_resource(c"GBuffer.Normals", guides.normals.as_raw());
                    map.set_resource(c"GBuffer.Roughness", guides.roughness.as_ref().map_or(std::ptr::null_mut(), Interface::as_raw));
                    map.set_resource(c"DLSSD.SpecularHitDistance", guides.hit.as_ref().map_or(std::ptr::null_mut(), Interface::as_raw));
                    map.set_resource(c"DLSS.Input.Bias.Current.Color.Mask", rr_reactive.unwrap_or(std::ptr::null_mut()));
                    map.set_resource(c"GBuffer.SpecularMvec", guides.specular_mv.as_ref().map_or(std::ptr::null_mut(), Interface::as_raw));
                    map.set_pointer(c"WorldToViewMatrix", wtv.as_ref().map_or(std::ptr::null(), |m| m.as_ptr().cast()));
                    map.set_pointer(c"ViewToClipMatrix", vtc.as_ref().map_or(std::ptr::null(), |m| m.as_ptr().cast()));
                    // SAFETY: open host list, live RR feature, guide textures and parameter map.
                    let result = unsafe { (ngx.evaluate)(raw, feature.handle as *const c_void, map.params, std::ptr::null()) };
                    feature.history.evaluated(dispatch, result);
                    (result, rr_reset)
                };
                state.after_foreign(list);
                list.hold(Box::new(feature));
                reconstructed = Some(succeeded(result));
                if succeeded(result) {
                    let keep = keep_sr_with_rr();
                    if keep != Some(true)
                        && release_idle(&ctx.feature, |idle| {
                            idle.after_rr(dispatch, keep, Instant::now(), &SR_BACKOFF, || {
                                crate::cardmem::fresh_figures().is_some_and(|m| keep_sr_room(m.budget, m.used))
                            })
                        })
                    {
                        tracing::info!("DLSS: released idle SR while RR is active");
                    } else if keep != Some(false) && made && crate::enabled_by_default("LARP_RR_PREWARM_SR") {
                        let mut slot = ctx.feature.lock().unwrap_or_else(|e| e.into_inner());
                        if let Some(sr) = standby_request(rr_request, slot.feature.is_some(), slot.refused)
                            && crate::cardmem::fresh_figures().is_some_and(|m| prewarm_room(m.budget, m.used))
                        {
                            crate::cardzones::own(list, CARD_UPSCALING);
                            let standby = {
                                let _held = lock();
                                make_feature(ngx, ctx, raw, sr).map(Arc::new)
                            };
                            // A speculative failure must not poison a real SR request.
                            slot.install_standby(&standby);
                            drop(slot);
                            state.after_foreign(list);
                            if let Some(feature) = standby {
                                list.hold(Box::new(feature));
                            }
                        }
                    }
                    crate::rr::took(true);
                    crate::rr::eval_succeeded();
                    EVALUATED.fetch_add(1, Relaxed);
                    RESETS.fetch_add(u64::from(rr_reset), Relaxed);
                    code = FFX_OK;
                } else {
                    crate::rr::eval_failed(result);
                }
            } else {
                if made || guides.converted {
                    state.after_foreign(list);
                }
                crate::rr::creation_failed();
            }
        }

        if let Some(frame) = boot {
            list.after_signal(move |fence| {
                let submitted = fence.queue == crate::queues::GRAPHICS && fence.value != u64::MAX;
                crate::rrraw::state::boot_evaluated(frame, hit_recorded && submitted, reconstructed == Some(true) && submitted, submitted);
            });
        } else if crate::rrraw::armed() {
            crate::rrraw::evaluated(reconstructed);
        }
        if rr_ready {
            ctx.rr_used.store(true, Relaxed);
        } else if ctx.rr_used.load(Relaxed) && ctx.rr_used.swap(false, Relaxed) {
            release_idle(&ctx.rr_feature, |_| true);
            crate::rr::release_guides();
        }

        if code != FFX_OK {
            // The feature for these sizes, made on this list if it is not yet.
            // NGX's creation records into the list (`make_feature`), failed or
            // not: the list's state is NGX's from then on.
            let (feature, made) = ensure_feature(ngx, ctx, &ctx.feature, list, raw, render, request);
            let Some(feature) = feature else {
                if made {
                    // A failed creation may have set heaps, a root signature or
                    // a pipeline of NGX's: the title's next draw sets its own.
                    state.after_foreign(list);
                    crate::cardzones::own(list, crate::cardzones::AFTER_UPSCALER);
                }
                return;
            };
            crate::cardzones::own(list, "layer: upscaler (DLSS)");
            let map = Map { params: feature.params as *mut Params, layout: ngx.layout };
            crate::cardzones::own(list, CARD_UPSCALING);
            let switched_to_sr = crate::rr::switching(false);
            let sr_reset = reset || switched_to_sr;
            let (result, sr_reset) = {
                let _held = lock();
                if feature.history.skipped(dispatch) && !sr_reset {
                    // Said for the first few: a release build counts resets nowhere else.
                    static SAID: AtomicU64 = AtomicU64::new(0);
                    if SAID.fetch_add(1, Relaxed) < 3 {
                        tracing::info!(
                            dispatch,
                            "DLSS: history restarted, the upscaler did not get the dispatch before this one (said 3 times at most)"
                        );
                    }
                }
                let sr_reset = feature.history.needs_reset(dispatch, sr_reset);
                set_eval_common(&map, color, out, depth, vectors, exposure, jitter, scale, render, frame_ms, pre_exposure, sr_reset);
                map.set_resource(c"DLSS.Input.Bias.Current.Color.Mask", reactive.unwrap_or(std::ptr::null_mut()));
                // SAFETY: an open host list, a live feature and its map.
                let result = unsafe { (ngx.evaluate)(raw, feature.handle as *const c_void, map.params, std::ptr::null()) };
                feature.history.evaluated(dispatch, result);
                (result, sr_reset)
            };
            // NGX left the list in a state of its own.
            state.after_foreign(list);
            // The list's run needs the feature: released only after it.
            list.hold(Box::new(feature));
            if succeeded(result) {
                if rr_requested || switched_to_sr {
                    crate::rr::took(false);
                }
                EVALUATED.fetch_add(1, Relaxed);
                RESETS.fetch_add(u64::from(sr_reset), Relaxed);
                code = FFX_OK;
            } else {
                once_failed("evaluating", result);
            }
        }

        drop(restore_mask);
        if code == FFX_OK {
            crate::sharpen::record(list, state, out, ctx.flags & FFX_HDR != 0);
            // The frame's depth, motion vectors and camera, for the frame
            // generated at its present.
            crate::dlssfg::dispatched(
                list,
                title_list,
                &crate::dlssfg::Dispatched {
                    depth: title_depth,
                    vectors: title_vectors,
                    render,
                    upscale,
                    vectors_scale: scale,
                    jitter,
                    reset,
                    planes,
                    fov,
                    depth_inverted,
                    vectors_jittered: ctx.flags & FFX_MV_JITTERED != 0,
                    vectors_at_output: ctx.flags & FFX_DISPLAY_RESOLUTION_MV != 0,
                },
            );
        }
        crate::cardzones::own(list, crate::cardzones::AFTER_UPSCALER);
    });
    if !ran {
        SKIPPED.fetch_add(1, Relaxed);
        static SAID: AtomicBool = AtomicBool::new(false);
        if !SAID.swap(true, Relaxed) {
            tracing::warn!(
                list = format_args!("{:#x}", title_list as usize),
                "DLSS: a dispatch recorded nothing; the list the title named has no host list, and the output keeps \
                 what it had (said once; counted)"
            );
        }
    }
    code
}

#[cfg(test)]
mod tests {
    use super::{DLSS, FSR, History, parse_negate_jitter, parse_preset, perf_quality, scaled_size};

    #[test]
    fn scaled_render_sizes_have_no_partial_tiles() {
        assert_eq!(scaled_size(3440, 1440, 0.58, DLSS), (2000, 832));
        assert_eq!(scaled_size(2560, 1440, 0.58, DLSS), (1488, 832));
        assert_eq!(scaled_size(3440, 1440, 0.6003, DLSS), (2064, 864));
        for (scale, expected, mode) in [
            (1.0, (1920, 1080), 5),
            (0.77, (1472, 832), 2),
            (2.0 / 3.0, (1280, 720), 2),
            (0.58, (1120, 624), 1),
            (0.5, (960, 544), 0),
            (1.0 / 3.0, (640, 368), 3),
        ] {
            let (w, h) = scaled_size(1920, 1080, scale, DLSS);
            assert_eq!((w, h), expected);
            assert_eq!(perf_quality(w as f32 / 1920.0), mode);
        }
        for (width, height) in [(1920, 1080), (2560, 1440), (3440, 1440), (3840, 2160)] {
            for scale in [0.77, 2.0 / 3.0, 0.58, 0.5, 1.0 / 3.0] {
                for backend in [DLSS, FSR] {
                    let (w, h) = scaled_size(width, height, scale, backend);
                    assert_eq!((w % 16, h % 16), (0, 0));
                    assert!(w <= width && h <= height);
                }
            }
            // Native DLSS (DLAA) is the output rectangle itself.
            assert_eq!(scaled_size(width, height, 1.0, DLSS), (width, height));
        }
        // Other backends at native keep the grid (1080 lines: 67 whole tiles).
        assert_eq!(scaled_size(1920, 1080, 1.0, FSR), (1920, 1072));
    }

    const NGX_SUCCESS: u32 = 1;
    const NGX_FAIL: u32 = 0xBAD0_0000;

    #[test]
    fn negate_jitter_flag_trims_environment_whitespace() {
        assert!(parse_negate_jitter(Some("negate")));
        assert!(parse_negate_jitter(Some(" negate \r\n")));
        assert!(!parse_negate_jitter(None));
        assert!(!parse_negate_jitter(Some("")));
        assert!(!parse_negate_jitter(Some("on")));
        assert!(!parse_negate_jitter(Some("negated")));
    }

    #[test]
    fn negate_jitter_word_ignores_case() {
        assert!(parse_negate_jitter(Some("NEGATE")));
        assert!(parse_negate_jitter(Some(" Negate\r")));
    }

    #[test]
    fn a_missed_dispatch_resets_history_once() {
        let history = History::default();
        assert!(history.needs_reset(1, false));
        history.evaluated(1, NGX_SUCCESS);
        assert!(!history.needs_reset(2, false));
        // Dispatch 2 has no host list or input, so NGX never sees it.
        assert!(history.needs_reset(3, false));
        history.evaluated(3, NGX_SUCCESS);
        assert!(!history.needs_reset(4, false));
    }

    #[test]
    fn a_failed_camera_cut_is_retried_on_the_next_evaluation() {
        let history = History::default();
        history.evaluated(1, NGX_SUCCESS);
        assert!(history.needs_reset(2, true));
        history.evaluated(2, NGX_FAIL);
        assert!(history.needs_reset(3, false));
        history.evaluated(3, NGX_FAIL);
        assert!(history.needs_reset(4, false));
        history.evaluated(4, NGX_SUCCESS);
        assert!(!history.needs_reset(5, false));
        assert!(History::default().needs_reset(5, false));
    }

    #[test]
    fn only_a_history_a_dispatch_does_not_follow_counts_as_skipped() {
        let history = History::default();
        // A new feature and one whose evaluation failed have no history to skip from.
        assert!(!history.skipped(1));
        history.evaluated(1, NGX_SUCCESS);
        assert!(!history.skipped(2));
        assert!(history.skipped(3));
        history.evaluated(3, NGX_FAIL);
        assert!(!history.skipped(4));
    }

    #[test]
    fn dlss_jitter_phases_use_16_floor_for_sr_and_32_for_rr() {
        for (render, display, sr, rr) in [
            (2560, 2560, 16, 32),
            (1968, 2560, 16, 32),
            (1712, 2560, 18, 32),
            (1280, 2560, 32, 32),
            (848, 2560, 73, 73),
        ] {
            assert_eq!(super::jitter_phase_count_with(render, display, false), sr, "{render}->{display} sr");
            assert_eq!(super::jitter_phase_count_with(render, display, true), rr, "{render}->{display} rr");
        }
        assert_eq!(super::parse_jitter_32(None), None);
        assert_eq!(super::parse_jitter_32(Some("1")), Some(true));
        assert_eq!(super::parse_jitter_32(Some("0")), Some(false));
    }

    #[test]
    fn the_default_preset_follows_the_mode_and_the_card() {
        let name = |asked: Option<&str>, without_fp8, scale| {
            super::preset_name(super::sr_preset(super::asked_preset(asked), without_fp8, perf_quality(scale)))
        };
        for (scale, newer) in [(1.0, "K"), (2.0 / 3.0, "K"), (0.58, "K"), (0.5, "M"), (1.0 / 3.0, "L")] {
            assert_eq!(name(None, false, scale), newer, "{scale}");
            assert_eq!(name(None, true, scale), "K", "{scale} without FP8");
            // One asked for holds in every mode and on every card.
            for (asked, preset) in [("M", "M"), (" l ", "L"), ("5", "E")] {
                assert_eq!((name(Some(asked), false, scale), name(Some(asked), true, scale)), (preset.into(), preset.into()));
            }
            assert_eq!(name(Some("default"), false, scale), newer, "not a preset: as if unset");
        }
    }

    #[test]
    fn the_dlss_preset_is_a_letter_or_a_number_ngx_knows_else_refused() {
        // Unset or blank: M, nothing to say.
        for value in [None, Some(""), Some("  "), Some("\t")] {
            assert_eq!(parse_preset(value), Ok(13), "{value:?}");
        }
        assert_eq!(parse_preset(Some("L")), Ok(12));
        assert_eq!(parse_preset(Some(" k ")), Ok(11));
        assert_eq!(parse_preset(Some("13")), Ok(13));
        assert_eq!(parse_preset(Some("0")), Ok(0));
        assert_eq!(parse_preset(Some("15")), Ok(15));
        // Refused, with the trimmed value for the warning: the caller asks M.
        assert_eq!(parse_preset(Some("Z")), Err("Z"));
        assert_eq!(parse_preset(Some(" z ")), Err("z"));
        assert_eq!(parse_preset(Some("KL")), Err("KL"));
        assert_eq!(parse_preset(Some("16")), Err("16"));
        assert_eq!(parse_preset(Some("99")), Err("99"));
        assert_eq!(parse_preset(Some("-1")), Err("-1"));
        assert_eq!(parse_preset(Some("1.5")), Err("1.5"));
    }

    #[test]
    fn late_rr_creation_only_prepares_a_vacant_non_refused_sr_request() {
        let output = [1920, 1080];
        let sr = super::feature_request(output, [1280, 720], output, true);
        for packed in [true, false] {
            let rr = super::FeatureRequest { packed: Some(packed), ..sr };
            assert!(super::standby_request(rr, false, None) == Some(sr));
            assert!(super::standby_request(rr, true, None).is_none());
            assert!(super::standby_request(rr, false, Some(sr)).is_none());
            let other = super::FeatureRequest { quality: 0, ..sr };
            let refused = Some(other);
            assert!(super::standby_request(rr, false, refused) == Some(sr));
            let mut slot = super::FeatureSlot { refused, ..Default::default() };
            slot.install_standby(&None);
            assert!(slot.feature.is_none() && slot.refused == refused);
            slot.install_standby(&Some(std::sync::Arc::new(sr)));
            assert!(slot.feature.as_deref() == Some(&sr));
            assert!(super::standby_request(other, false, slot.refused).is_none());
        }
    }

    #[test]
    fn sr_prewarm_respects_budget_and_available_room() {
        assert!(!super::prewarm_room(8 << 30, 1 << 30));
        assert!(!super::prewarm_room(11 << 30, 10 << 30));
        assert!(!super::prewarm_room(11 << 30, 12 << 30));
        assert!(super::prewarm_room(11 << 30, 9 << 30));
    }
}

/// The report's line (diagnostics builds): what was counted since the last.
#[cfg(feature = "diagnostics")]
pub(crate) fn report(frames: f64) {
    if NGX.get().is_none() && !crate::fsr::ready(crate::ffx::Library::Amd) && !crate::fsr::ready(crate::ffx::Library::Ditto) {
        return;
    }
    let per = |v: &AtomicU64| v.swap(0, Relaxed) as f64 / frames;
    let jitter = JITTER.lock().unwrap_or_else(|e| e.into_inner()).take();
    let jitter = jitter.map_or("none".to_owned(), |j| format!("x {:.3}..{:.3}, y {:.3}..{:.3}", j[0], j[1], j[2], j[3]));
    let s: Vec<u32> = SIZES.iter().map(|v| v.load(Relaxed)).collect();
    let pre = PRE_EXPOSURE.lock().unwrap_or_else(|e| e.into_inner()).take();
    let pre = pre.map_or("none".to_owned(), |(p, bad)| format!("{}..{}, {bad} not finite", p[0], p[1]));
    let fsr = crate::fsr::report(frames);
    tracing::debug!(
        "  upscaler (LARP_UPSCALER) per frame: DLSS {:.2} evaluated, {:.2} failed, {:.2} resets, {:.2} dispatches \
         with nothing recorded (no host list or resource), {:.2} without an exposure texture; {fsr}; queries {:.2} \
         phase counts, {:.2} jitters, {:.2} memory, {:.2} other; jitter passed {jitter}; pre-exposure passed {pre}; \
         last render {}x{}, output {}x{}; since the start {} DLSS features made, {} released, {} mode picks answered \
         with FidelityFX",
        per(&EVALUATED),
        per(&FAILED),
        per(&RESETS),
        per(&SKIPPED),
        per(&NO_EXPOSURE),
        per(&QUERIES[0]),
        per(&QUERIES[1]),
        per(&QUERIES[2]),
        per(&QUERIES[3]),
        s[0],
        s[1],
        s[2],
        s[3],
        CREATED.load(Relaxed),
        RELEASED.load(Relaxed),
        FORCED.load(Relaxed),
    );
}

/// Non-finite jitter offsets become 0 before NGX (ZerefDragnee1l 3c88d8940).
fn sanitize_jitter(jitter: [f32; 2]) -> [f32; 2] {
    jitter.map(|v| if v.is_finite() { v } else { 0.0 })
}

/// Zero or non-finite motion-vector scales become 1, valid negative ones stay (ZerefDragnee1l 1fd05bbf0).
fn sanitize_mv_scale(scale: [f32; 2]) -> [f32; 2] {
    scale.map(|v| if v.is_finite() && v != 0.0 { v } else { 1.0 })
}

/// A non-positive or non-finite pre-exposure becomes 1, a negative or non-finite frame delta 16.667 ms (3c88d8940).
fn sanitize_scalars(pre_exposure: f32, frame_ms: f32) -> (f32, f32) {
    let pre = if pre_exposure.is_finite() && pre_exposure > 0.0 { pre_exposure } else { 1.0 };
    let delta = if frame_ms.is_finite() && frame_ms >= 0.0 { frame_ms } else { 16.667 };
    (pre, delta)
}

#[cfg(test)]
mod nan_guard_tests {
    use super::{sanitize_jitter, sanitize_mv_scale, sanitize_scalars};

    #[test]
    fn sanitizes_nonfinite_and_out_of_range_dlss_scalars() {
        assert_eq!(sanitize_jitter([0.25, -0.5]), [0.25, -0.5]);
        assert_eq!(sanitize_jitter([f32::NAN, f32::INFINITY]), [0.0, 0.0]);
        assert_eq!(sanitize_mv_scale([-1.0, -0.5]), [-1.0, -0.5]);
        assert_eq!(sanitize_mv_scale([0.0, -0.0]), [1.0, 1.0]);
        assert_eq!(sanitize_mv_scale([f32::NAN, f32::INFINITY]), [1.0, 1.0]);
        assert_eq!(sanitize_scalars(2.5, 8.3), (2.5, 8.3));
        assert_eq!(sanitize_scalars(0.0, -1.0), (1.0, 16.667));
        assert_eq!(sanitize_scalars(f32::NAN, f32::INFINITY), (1.0, 16.667));
    }
}

#[cfg(test)]
mod reactive_mask_tests {
    #[test]
    fn reactive_mask_missing_or_invalid_does_not_bind_or_transition() {
        // None covers a null resource or absent host copy. The unsupported
        // state must not accidentally turn into COMMON.
        for state in [None, Some(0), Some(1 << 7), Some(1 << 6), Some(0x8000_0004), Some(2 | 4)] {
            let (input, restore) = super::reactive_input::<u32, _>(
                state,
                false,
                |_, _| panic!("unexpected barrier"),
                || panic!("unexpected input"),
            );
            assert_eq!(input, None);
            assert!(restore.is_none());
        }
    }

    #[test]
    fn reactive_mask_alias_keeps_the_copy_destination_in_common() {
        let (input, restore) = super::reactive_input(
            Some(crate::ffx::STATE_UNORDERED_ACCESS),
            true,
            |_, _| panic!("producer state does not apply to the alias"),
            || Some(7),
        );
        assert_eq!(input, Some(7));
        assert!(restore.is_none());
    }

    #[test]
    fn reactive_mask_compute_read_needs_no_transition() {
        for state in [4, 4 | 8, 4 | 16] {
            let (input, restore) = super::reactive_input(
                Some(state),
                false,
                |_, _| panic!("unexpected barrier"),
                || Some(7),
            );
            assert_eq!(input, Some(7));
            assert!(restore.is_none());
        }
    }

    #[test]
    fn reactive_mask_scopes_both_evaluations_and_restores_on_early_exit() {
        use std::cell::RefCell;
        #[derive(Clone, Copy, Debug, PartialEq, Eq)]
        enum Step { Barrier(u32, u32), Lookup, Rr, Sr }
        use Step::*;
        for (state, before) in [(1, 0), (2, 8), (8, 0x80), (16, 0x800), (32, 0x400), (256, 4), (512, 0x10)] {
            for (found, rr_ok, sr_ready) in [(false, false, false), (true, true, false), (true, false, false), (true, false, true)] {
                let trace = RefCell::new(Vec::new());
                let execute = || {
                    let (input, restore) = super::reactive_input(
                        Some(state),
                        false,
                        |from, to| trace.borrow_mut().push(Barrier(from, to)),
                        || {
                            trace.borrow_mut().push(Lookup);
                            found.then_some(7)
                        },
                    );
                    if !found {
                        assert_eq!(input, None);
                        assert!(restore.is_none());
                        return;
                    }
                    assert_eq!(input, Some(7));
                    trace.borrow_mut().push(Rr);
                    if !rr_ok {
                        if !sr_ready {
                            return; // failure to create the fallback feature
                        }
                        trace.borrow_mut().push(Sr);
                    }
                    drop(restore);
                };
                execute();
                let mut expected = vec![Barrier(before, 0x40), Lookup];
                if found { expected.push(Rr); }
                if sr_ready { expected.push(Sr); }
                expected.push(Barrier(0x40, before));
                assert_eq!(trace.into_inner(), expected);
            }
        }
    }
}
