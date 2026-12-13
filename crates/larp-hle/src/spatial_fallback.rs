//! Diagnostic and fallback detour for the title's spatial audio endpoint
//! initializer (`larp_game::hooks::SpatialAudioInit`, `0x1E7_F580` on 1.0.2.1).
//!
//! On setups where the default playback device is a virtual audio router (such
//! as SteelSeries GG Sonar, #2451) or rejects `ISpatialAudioClient` (#3044),
//! the title's initializer returns 0, leaving `manager+0x52C == 0` and running
//! completely silent.
//!
//! A successful default initialization clears any previous warning streak and
//! logs the success without probing the endpoint.
//!
//! Failure path (`ret == 0`):
//! 1. Probes the failed `IMMDevice` and reports changes or periodic counts,
//!    naming the failing read-only COM step and `HRESULT` when
//!    `Activate(ISpatialAudioClient)`, `GetSupportedAudioObjectFormatEnumerator`,
//!    `GetCount`, `GetFormat(0)`, or `IsAudioObjectFormatSupported` fails, or
//!    explicitly notes that failure occurred later during stream activation
//!    (`hresult = unavailable`) when all read-only probes succeed.
//! 2. If the device passed `Activate(ISpatialAudioClient)` and reported
//!    `GetCount() > 0`, retries once on the same device with `*force_stereo = 1`
//!    (restoring the previous byte on failure).
//! 3. Otherwise tries the *current* default render endpoint, if the title was
//!    handed another one (the default moved meanwhile) or a stale one
//!    (`AUDCLNT_E_DEVICE_INVALIDATED`).
//! 4. Otherwise enumerates active render endpoints, ranks working spatial
//!    physical endpoints (headphones/headsets, speakers, other physical outputs,
//!    then virtual/unknown) ahead of broken/virtual ones, and retries the
//!    title's initializer on each viable candidate until one succeeds.
//!
//! The title owns its spatial stream and calls this initializer again when the
//! playback device changes; nothing here opens a stream of its own, so an
//! output that no endpoint took stays silent until the title calls again.
//! [`Recovery`] counts those losses and returns for the log. A stereo format
//! forced by a retry is taken back before the next call, so that a new device
//! is first asked for the title's own choice.

use std::cmp::Reverse;
use std::ffi::c_void;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::time::{Duration, Instant};

/// Signature of the title's spatial audio initializer (`0x1E7_F580` on 1.0.2.1).
///
/// Register layout verified from disassembly:
/// - `rcx`: `this`
/// - `rdx`: `IMMDevice*`
/// - `r8d`: `headphones` flag (`0` or `1`)
/// - `r9d`: `device_changed` flag (`0` or `1`)
/// - `[rsp+0x28]`: `config` pointer
/// - `eax`: `1` on success, `0` on failure
pub type SpatialInitFn =
    unsafe extern "system" fn(*mut c_void, *mut c_void, u32, u32, *const c_void) -> u32;

static ORIGINAL: AtomicUsize = AtomicUsize::new(0);
static FORCE_STEREO_ADDR: AtomicUsize = AtomicUsize::new(0);
/// The title's force-stereo byte is 1 because a retry of ours set it.
static FORCED_STEREO: AtomicBool = AtomicBool::new(false);
static RECOVERY: Mutex<Recovery> = Mutex::new(Recovery::new());

/// The endpoint was removed or reconfigured under the object that names it.
const AUDCLNT_E_DEVICE_INVALIDATED: u32 = 0x8889_0004;

/// Where the spatial output was set up.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Route {
    /// On the endpoint the title gave, as it asked.
    Given,
    /// On that endpoint, forced to stereo.
    GivenStereo,
    /// On the current default endpoint, opened anew.
    CurrentDefault,
    /// On another active endpoint.
    Fallback,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Output {
    /// The initializer has not been called.
    Idle,
    Live,
    Silent { since: Instant },
}

/// Counts over the run.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct RecoveryStats {
    /// Calls of the title's initializer.
    pub inits: u32,
    /// Outputs set up anywhere but as the title asked.
    pub rerouted: u32,
    /// Calls that left the game silent.
    pub failures: u32,
    /// Returns of the output after a call that left it silent.
    pub recoveries: u32,
    /// Calls whose endpoint had been invalidated.
    pub invalidated: u32,
}

/// What one call of the initializer did to the output.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Transition {
    Started(Route),
    Reopened(Route),
    Recovered { route: Route, silent_for: Duration },
    Lost,
    StillSilent,
}

/// The state of the title's spatial output, as its initializer's results
/// show it.
#[derive(Debug)]
pub struct Recovery {
    output: Output,
    stats: RecoveryStats,
}

impl Recovery {
    pub const fn new() -> Self {
        let stats = RecoveryStats { inits: 0, rerouted: 0, failures: 0, recoveries: 0, invalidated: 0 };
        Self { output: Output::Idle, stats }
    }

    pub fn stats(&self) -> RecoveryStats {
        self.stats
    }

    /// One finished call: `route` is where the output was set up, `None` if
    /// nowhere; `invalidated`, that the title's endpoint was invalidated.
    pub fn finish(&mut self, route: Option<Route>, invalidated: bool, now: Instant) -> Transition {
        self.stats.inits = self.stats.inits.saturating_add(1);
        self.stats.invalidated = self.stats.invalidated.saturating_add(u32::from(invalidated));
        let Some(route) = route else {
            self.stats.failures = self.stats.failures.saturating_add(1);
            if matches!(self.output, Output::Silent { .. }) {
                return Transition::StillSilent;
            }
            self.output = Output::Silent { since: now };
            return Transition::Lost;
        };
        if route != Route::Given {
            self.stats.rerouted = self.stats.rerouted.saturating_add(1);
        }
        match std::mem::replace(&mut self.output, Output::Live) {
            Output::Idle => Transition::Started(route),
            Output::Live => Transition::Reopened(route),
            Output::Silent { since } => {
                self.stats.recoveries = self.stats.recoveries.saturating_add(1);
                Transition::Recovered { route, silent_for: now.saturating_duration_since(since) }
            }
        }
    }
}

impl Default for Recovery {
    fn default() -> Self {
        Self::new()
    }
}

/// Whether the current default endpoint is worth a call of its own after the
/// title's endpoint failed: it is another endpoint, or the title's object was
/// invalidated (a new object of the same endpoint may work).
fn try_current_default(failed_id: Option<&str>, current_id: Option<&str>, invalidated: bool) -> bool {
    invalidated
        || matches!((failed_id, current_id), (Some(failed), Some(current)) if !failed.eq_ignore_ascii_case(current))
}

/// Records one call's result and says what changed.
fn record(route: Option<Route>, invalidated: bool) {
    let (transition, stats) = {
        let mut recovery = RECOVERY.lock().unwrap_or_else(|e| e.into_inner());
        (recovery.finish(route, invalidated, Instant::now()), recovery.stats())
    };
    match transition {
        Transition::Started(_) => {}
        Transition::Reopened(route) => tracing::info!(?route, ?stats, "audio: spatial output opened again"),
        Transition::Recovered { route, silent_for } => tracing::info!(
            ?route,
            silent_s = silent_for.as_secs_f32(),
            ?stats,
            "audio: spatial output is back"
        ),
        Transition::Lost | Transition::StillSilent => tracing::warn!(
            ?stats,
            "audio: no endpoint took the spatial output; silent until the title sets it up again (a change of playback device)"
        ),
    }
}

/// Takes back a stereo format an earlier retry forced.
///
/// # Safety
/// If non-null, `force_stereo_ptr` must point to a valid, writable `u8`.
unsafe fn take_back_stereo(forced: &AtomicBool, force_stereo_ptr: *mut u8) {
    if forced.swap(false, Ordering::AcqRel) && !force_stereo_ptr.is_null() {
        // SAFETY: the caller's.
        unsafe { force_stereo_ptr.write_volatile(0) };
    }
}

/// Installs the detour for [`larp_game::hooks::SpatialAudioInit`] before any
/// title thread runs.
///
/// # Safety
/// `base` is the mapped title image matching `spec`, and no title thread is
/// running yet.
pub unsafe fn install(
    base: usize,
    spec: &larp_game::hooks::SpatialAudioInit,
) -> Result<(), larp_loader::DetourError> {
    FORCE_STEREO_ADDR.store(base + spec.force_stereo_rva, Ordering::Release);
    // SAFETY: caller guarantees `base` matches `spec` and no title code runs yet.
    unsafe {
        larp_loader::detour(
            base + spec.init.rva,
            spec.init.entry,
            spec.init.rip_relative,
            hook_spatial_init as *const () as usize,
            &ORIGINAL,
        )
    }
}

/// Summary of an active render endpoint used by the pure candidate selector.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CandidateInfo {
    /// Enumeration index in the `IMMDeviceCollection`.
    pub index: usize,
    /// Endpoint ID (`IMMDevice::GetId`), if readable.
    pub id: Option<String>,
    /// Friendly name (`PKEY_Device_FriendlyName`), if readable.
    pub friendly_name: Option<String>,
    /// `EndpointFormFactor` (`PKEY_AudioEndpoint_FormFactor`), if readable.
    pub form_factor: Option<u32>,
    /// Whether `Activate(ISpatialAudioClient)` and format enumeration succeeded.
    pub spatial_ok: bool,
    /// Number of formats returned by `IAudioFormatEnumerator::GetCount`.
    pub format_count: u32,
}

/// Priority tier for Windows `EndpointFormFactor` values.
///
/// Lower values are preferred:
/// - `0`: `Headphones` (3), `Headset` (5)
/// - `1`: `Speakers` (1)
/// - `2`: Other known physical outputs (`LineLevel` 2, `Handset` 6,
///   `UnknownDigitalPassthrough` 7, `SPDIF` 8, `DigitalAudioDisplayDevice` 9)
/// - `3`: `RemoteNetworkDevice` (0), `UnknownFormFactor` (10), unreadable, or
///   virtual endpoints
pub fn form_factor_rank(form_factor: Option<u32>) -> u8 {
    match form_factor {
        Some(3 | 5) => 0,
        Some(1) => 1,
        Some(2 | 6 | 7 | 8 | 9) => 2,
        _ => 3,
    }
}

/// Maps `EndpointFormFactor` to the title's `headphones` argument (`r8d`),
/// preserving `original_headphones` when the form factor is unknown/unreadable.
pub fn headphones_flag_for_form_factor(form_factor: Option<u32>, original_headphones: u32) -> u32 {
    match form_factor {
        Some(3 | 5) => 1,
        Some(1 | 2 | 7 | 8 | 9) => 0,
        _ => original_headphones,
    }
}

/// Filters and orders active render endpoint candidates for spatial fallback.
///
/// Skips:
/// - the already-failed default endpoint ID (if known)
/// - any endpoint that failed `ISpatialAudioClient` activation or reported 0
///   supported audio object formats
///
/// Orders viable endpoints by:
/// 1. Physical form factor tier (`Headphones`/`Headset` -> `Speakers` ->
///    other physical outputs -> `UnknownFormFactor`/virtual)
/// 2. Higher supported spatial format count first
/// 3. Original enumeration index as a deterministic tie-breaker
pub fn rank_fallback_candidates(
    candidates: &[CandidateInfo],
    failed_id: Option<&str>,
) -> Vec<usize> {
    let mut viable: Vec<&CandidateInfo> = candidates
        .iter()
        .filter(|c| c.spatial_ok && c.format_count > 0)
        .filter(|c| match (failed_id, c.id.as_deref()) {
            (Some(bad), Some(id)) => !id.eq_ignore_ascii_case(bad),
            _ => true,
        })
        .collect();
    viable.sort_by_key(|c| (form_factor_rank(c.form_factor), Reverse(c.format_count), c.index));
    viable.into_iter().map(|c| c.index).collect()
}

/// Temporarily sets `*force_stereo_ptr = 1` when it is currently `0`, runs
/// `call`, and restores the previous byte if `call` fails (`ret & 0xFF == 0`).
///
/// Returns `0` without calling `call` if `force_stereo_ptr` is null or already
/// non-zero.
///
/// # Safety
/// If non-null, `force_stereo_ptr` must point to a valid, writable `u8`.
pub unsafe fn retry_with_force_stereo<F>(force_stereo_ptr: *mut u8, call: F) -> u32
where
    F: FnOnce() -> u32,
{
    if force_stereo_ptr.is_null() {
        return 0;
    }
    // SAFETY: caller guarantees `force_stereo_ptr` is valid and writable.
    let prev = unsafe { force_stereo_ptr.read_volatile() };
    if prev != 0 {
        return 0;
    }
    // SAFETY: as above.
    unsafe { force_stereo_ptr.write_volatile(1) };
    let ret = call();
    if ret & 0xFF == 0 {
        // SAFETY: as above.
        unsafe { force_stereo_ptr.write_volatile(prev) };
    }
    ret
}

unsafe extern "system" fn hook_spatial_init(
    this: *mut c_void,
    device: *mut c_void,
    headphones: u32,
    device_changed: u32,
    config: *const c_void,
) -> u32 {
    let orig_addr = ORIGINAL.load(Ordering::Acquire);
    if orig_addr == 0 {
        return 0;
    }
    // SAFETY: `ORIGINAL` holds the trampoline created by `larp_loader::detour`
    // for `SpatialInitFn`.
    let orig: SpatialInitFn = unsafe { std::mem::transmute(orig_addr) };

    // SAFETY: the title's own flag byte in its mapped image, or null.
    unsafe { take_back_stereo(&FORCED_STEREO, FORCE_STEREO_ADDR.load(Ordering::Acquire) as *mut u8) };

    // Fast path (99% of users): run the title's initializer untouched.
    // SAFETY: forwarding the title's exact arguments to the original function.
    let ret = unsafe { orig(this, device, headphones, device_changed, config) };
    #[cfg(windows)]
    let ret = win_probe::DEFAULT_WARNINGS.finish_init(ret);
    if ret & 0xFF != 0 {
        // Said each time (the start, and each change of playback device): a
        // report of missing sounds otherwise cannot tell this path from the
        // fallback below (#3794).
        let force_stereo_ptr = FORCE_STEREO_ADDR.load(Ordering::Acquire) as *const u8;
        // SAFETY: the title's own flag byte in its mapped image, or null.
        let force_stereo = (!force_stereo_ptr.is_null()).then(|| unsafe { force_stereo_ptr.read_volatile() });
        tracing::info!(
            headphones,
            device_changed,
            force_stereo = ?force_stereo,
            "audio: the title set up its spatial output on the default endpoint (no fallback)"
        );
        record(Some(Route::Given), false);
        return ret;
    }

    // Failure path: guard against any panic unwinding across the FFI boundary.
    #[cfg(windows)]
    {
        match std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            // SAFETY: inside the title's audio init call with valid arguments.
            unsafe { recover_spatial_init(orig, this, device, headphones, device_changed, config) }
        })) {
            Ok(recovered) => {
                record(recovered.route, recovered.invalidated);
                win_probe::DEFAULT_WARNINGS.finish_init(recovered.ret)
            }
            Err(_) => {
                tracing::warn!("audio: panic during spatial audio fallback recovery");
                record(None, false);
                0
            }
        }
    }
    #[cfg(not(windows))]
    {
        record(None, false);
        0
    }
}

/// How the failure path ended.
struct Recovered {
    ret: u32,
    route: Option<Route>,
    invalidated: bool,
}

/// Outcome of the read-only `ISpatialAudioClient` diagnostic probe.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SpatialStep {
    ActivateFailed(u32),
    EnumeratorFailed(u32),
    GetCountFailed(u32),
    EmptyFormats,
    GetFormatFailed(u32),
    FormatUnsupported(u32),
    PostFormatStage { format_count: u32 },
}

impl SpatialStep {
    /// Returns `(failing_step, optional_hresult, spatial_format_count)`.
    /// `None` for `optional_hresult` means all read-only COM probes succeeded and
    /// failure occurred in a later unprobed stage (e.g. `ActivateSpatialAudioStream`).
    fn summary(&self) -> (&'static str, Option<u32>, u32) {
        match *self {
            Self::ActivateFailed(hr) => ("Activate(ISpatialAudioClient)", Some(hr), 0),
            Self::EnumeratorFailed(hr) => ("GetSupportedAudioObjectFormatEnumerator", Some(hr), 0),
            Self::GetCountFailed(hr) => ("IAudioFormatEnumerator::GetCount", Some(hr), 0),
            Self::EmptyFormats => ("IAudioFormatEnumerator::GetCount(0)", None, 0),
            Self::GetFormatFailed(hr) => ("IAudioFormatEnumerator::GetFormat(0)", Some(hr), 0),
            Self::FormatUnsupported(hr) => ("ISpatialAudioClient::IsAudioObjectFormatSupported", Some(hr), 0),
            Self::PostFormatStage { format_count } => (
                "ActivateSpatialAudioStream or post-format setup (exact step/HRESULT unavailable)",
                None,
                format_count,
            ),
        }
    }

    fn ready(&self) -> bool {
        matches!(self, Self::PostFormatStage { format_count } if *format_count > 0)
    }

    fn format_count(&self) -> u32 {
        match *self {
            Self::PostFormatStage { format_count } => format_count,
            _ => 0,
        }
    }
}

#[cfg(windows)]
mod win_probe {
    use std::ffi::c_void;
    use std::mem::ManuallyDrop;
    use std::sync::{Mutex, OnceLock};
    use std::sync::atomic::Ordering;
    use std::time::{Duration, Instant};

    use windows::Win32::Foundation::PROPERTYKEY;
    use windows::Win32::Media::Audio::{
        DEVICE_STATE_ACTIVE, IAudioClient, IMMDevice, IMMDeviceEnumerator, ISpatialAudioClient,
        MMDeviceEnumerator, eConsole, eRender,
    };
    use windows::Win32::System::Com::StructuredStorage::PropVariantClear;
    use windows::Win32::System::Com::{CLSCTX_ALL, CoCreateInstance, CoTaskMemFree, STGM_READ};
    use windows::Win32::System::Variant::{VT_LPWSTR, VT_UI4};
    use windows::core::{GUID, Interface};

    use super::{
        AUDCLNT_E_DEVICE_INVALIDATED, CandidateInfo, FORCE_STEREO_ADDR, FORCED_STEREO, Recovered, Route,
        SpatialInitFn, SpatialStep, headphones_flag_for_form_factor, rank_fallback_candidates,
        retry_with_force_stereo, try_current_default,
    };

    /// `PKEY_Device_FriendlyName`.
    const PKEY_DEVICE_FRIENDLY_NAME: PROPERTYKEY = PROPERTYKEY {
        fmtid: GUID::from_u128(0xa45c254e_df1c_4efd_8020_67d146a850e0),
        pid: 14,
    };

    /// `PKEY_AudioEndpoint_FormFactor`.
    const PKEY_AUDIO_ENDPOINT_FORM_FACTOR: PROPERTYKEY = PROPERTYKEY {
        fmtid: GUID::from_u128(0x1da5d803_d492_4edd_8c23_e0c0ffee7f0e),
        pid: 0,
    };

    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    struct MixFormatInfo {
        channels: u16,
        sample_rate: u32,
        bits_per_sample: u16,
        format_tag: u16,
    }

    #[derive(Clone, PartialEq, Eq)]
    struct DeviceProbe {
        id: Option<String>,
        friendly_name: Option<String>,
        form_factor: Option<u32>,
        mix_format: Option<MixFormatInfo>,
        spatial: SpatialStep,
    }

    struct LastWarning {
        probe: DeviceProbe,
        emitted_at: Instant,
        pending: u32,
    }

    #[derive(Default)]
    pub(super) struct FailureWarnings(OnceLock<Mutex<Option<LastWarning>>>);

    pub(super) static DEFAULT_WARNINGS: FailureWarnings = FailureWarnings(OnceLock::new());

    impl FailureWarnings {
        fn count(&self, probe: &DeviceProbe, now: Instant) -> Option<u32> {
            let state = self.0.get_or_init(Mutex::default);
            let mut state = state.lock().unwrap_or_else(|err| err.into_inner());
            if let Some(last) = state.as_mut()
                && last.probe == *probe
            {
                last.pending = last.pending.saturating_add(1);
                if now.saturating_duration_since(last.emitted_at) < Duration::from_secs(30) {
                    return None;
                }
                last.emitted_at = now;
                return Some(std::mem::take(&mut last.pending));
            }
            *state = Some(LastWarning {
                probe: probe.clone(),
                emitted_at: now,
                pending: 0,
            });
            Some(1)
        }

        pub(super) fn finish_init(&self, result: u32) -> u32 {
            if result & 0xFF != 0
                && let Some(state) = self.0.get()
            {
                state.lock().unwrap_or_else(|err| err.into_inner()).take();
            }
            result
        }
    }

    fn warn_default_failure(probe: &DeviceProbe) {
        let Some(attempts) = DEFAULT_WARNINGS.count(probe, Instant::now()) else {
            return;
        };
        let (failing_step, hr, fmt_count) = probe.spatial.summary();
        let mix_desc = match probe.mix_format {
            Some(m) => format!(
                "{}ch {}Hz {}bit tag=0x{:04x}",
                m.channels, m.sample_rate, m.bits_per_sample, m.format_tag
            ),
            None => "unavailable".to_string(),
        };
        let hr_desc = match hr {
            Some(code) => format!("0x{code:08x}"),
            None => "unavailable".to_string(),
        };
        tracing::warn!(
            endpoint = probe.friendly_name.as_deref().unwrap_or("<unknown>"),
            endpoint_id = probe.id.as_deref().unwrap_or("<unknown>"),
            form_factor = ?probe.form_factor,
            mix_format = %mix_desc,
            failing_step,
            hresult = %hr_desc,
            spatial_formats = fmt_count,
            attempts_since_report = attempts,
            "audio: spatial init failed on default endpoint"
        );
    }

    /// Probes an `IMMDevice` for diagnostics and spatial capability.
    ///
    /// # Safety
    /// `device` must be a valid COM `IMMDevice` interface pointer.
    unsafe fn probe_device(device: &IMMDevice) -> DeviceProbe {
        // SAFETY: valid COM interface; `GetId` allocates with CoTaskMemAlloc.
        let id = unsafe {
            device.GetId().ok().map(|pwstr| {
                let s = pwstr.to_string().unwrap_or_default();
                CoTaskMemFree(Some(pwstr.0 as *const c_void));
                s
            })
        };

        let mut friendly_name = None;
        let mut form_factor = None;
        // SAFETY: read-only property store; PROPVARIANTs cleared after reading.
        if let Ok(store) = unsafe { device.OpenPropertyStore(STGM_READ) } {
            if let Ok(mut val) = unsafe { store.GetValue(&PKEY_DEVICE_FRIENDLY_NAME) } {
                // SAFETY: `val` is an initialized PROPVARIANT returned by `GetValue`.
                unsafe {
                    let inner = &val.Anonymous.Anonymous;
                    if inner.vt == VT_LPWSTR && !inner.Anonymous.pwszVal.is_null() {
                        friendly_name = inner.Anonymous.pwszVal.to_string().ok();
                    }
                    let _ = PropVariantClear(&mut val);
                }
            }
            if let Ok(mut val) = unsafe { store.GetValue(&PKEY_AUDIO_ENDPOINT_FORM_FACTOR) } {
                // SAFETY: `val` is an initialized PROPVARIANT returned by `GetValue`.
                unsafe {
                    let inner = &val.Anonymous.Anonymous;
                    if inner.vt == VT_UI4 {
                        form_factor = Some(inner.Anonymous.ulVal);
                    }
                    let _ = PropVariantClear(&mut val);
                }
            }
        }

        // SAFETY: `GetMixFormat` allocates with CoTaskMemAlloc; freed immediately.
        let mix_format = unsafe {
            device
                .Activate::<IAudioClient>(CLSCTX_ALL, None)
                .ok()
                .and_then(|client| client.GetMixFormat().ok())
                .and_then(|fmt| {
                    if fmt.is_null() {
                        return None;
                    }
                    let info = MixFormatInfo {
                        channels: (*fmt).nChannels,
                        sample_rate: (*fmt).nSamplesPerSec,
                        bits_per_sample: (*fmt).wBitsPerSample,
                        format_tag: (*fmt).wFormatTag,
                    };
                    CoTaskMemFree(Some(fmt as *const c_void));
                    Some(info)
                })
        };

        // SAFETY: probing ISpatialAudioClient on the endpoint.
        let spatial = unsafe {
            match device.Activate::<ISpatialAudioClient>(CLSCTX_ALL, None) {
                Err(e) => SpatialStep::ActivateFailed(e.code().0 as u32),
                Ok(client) => match client.GetSupportedAudioObjectFormatEnumerator() {
                    Err(e) => SpatialStep::EnumeratorFailed(e.code().0 as u32),
                    Ok(enumerator) => match enumerator.GetCount() {
                        Err(e) => SpatialStep::GetCountFailed(e.code().0 as u32),
                        Ok(0) => SpatialStep::EmptyFormats,
                        Ok(format_count) => match enumerator.GetFormat(0) {
                            Err(e) => SpatialStep::GetFormatFailed(e.code().0 as u32),
                            Ok(fmt) => {
                                let support = if fmt.is_null() {
                                    Err(windows::core::Error::from(
                                        windows::Win32::Foundation::E_POINTER,
                                    ))
                                } else {
                                    // `GetFormat` returns a pointer owned by `enumerator` (do not CoTaskMemFree).
                                    client.IsAudioObjectFormatSupported(fmt)
                                };
                                match support {
                                    Err(e) => SpatialStep::FormatUnsupported(e.code().0 as u32),
                                    Ok(()) => SpatialStep::PostFormatStage { format_count },
                                }
                            }
                        },
                    },
                },
            }
        };

        DeviceProbe {
            id,
            friendly_name,
            form_factor,
            mix_format,
            spatial,
        }
    }

    /// Looks up the current default render endpoint and probes it, again
    /// shortly while the title's endpoint was invalidated and the new default
    /// is not ready yet (the device is still switching).
    fn current_default(enumerator: &IMMDeviceEnumerator, invalidated: bool) -> Option<(IMMDevice, DeviceProbe)> {
        let tries = if invalidated { 4 } else { 1 };
        let mut last = None;
        for i in 0..tries {
            if i != 0 {
                std::thread::sleep(Duration::from_millis(100));
            }
            // SAFETY: a live enumerator.
            let Ok(device) = (unsafe { enumerator.GetDefaultAudioEndpoint(eRender, eConsole) }) else {
                continue;
            };
            // SAFETY: a live `IMMDevice`.
            let probe = unsafe { probe_device(&device) };
            let ready = probe.spatial.ready();
            last = Some((device, probe));
            if ready {
                break;
            }
        }
        last
    }

    /// Calls the title's initializer on `device`, then once more forced to
    /// stereo. Returns its result and whether stereo was forced.
    ///
    /// # Safety
    /// As [`recover_spatial_init`]; `device` is a live `IMMDevice*`.
    unsafe fn try_endpoint(
        orig: SpatialInitFn,
        this: *mut c_void,
        device: *mut c_void,
        headphones: u32,
        device_changed: u32,
        config: *const c_void,
    ) -> Option<(u32, bool)> {
        // SAFETY: the title's arguments, a live device.
        let ret = unsafe { orig(this, device, headphones, device_changed, config) };
        if ret & 0xFF != 0 {
            return Some((ret, false));
        }
        let force_stereo_ptr = FORCE_STEREO_ADDR.load(Ordering::Acquire) as *mut u8;
        // SAFETY: the title's flag byte or null; the arguments as above.
        let ret = unsafe {
            retry_with_force_stereo(force_stereo_ptr, || orig(this, device, headphones, device_changed, config))
        };
        (ret & 0xFF != 0).then(|| {
            FORCED_STEREO.store(true, Ordering::Release);
            (ret, true)
        })
    }

    /// Diagnoses the failed endpoint and attempts recovery: force-stereo
    /// retry, the current default endpoint, then other active endpoints.
    ///
    /// # Safety
    /// Called from `hook_spatial_init` with the title's live arguments.
    pub(super) unsafe fn recover_spatial_init(
        orig: SpatialInitFn,
        this: *mut c_void,
        device: *mut c_void,
        headphones: u32,
        device_changed: u32,
        config: *const c_void,
    ) -> Recovered {
        let force_stereo_ptr = FORCE_STEREO_ADDR.load(Ordering::Acquire) as *mut u8;
        let mut failed_id: Option<String> = None;
        let mut invalidated = false;

        // (a) Probe the failed device without altering the title's COM refcount.
        if !device.is_null() {
            // SAFETY: `device` is a live `IMMDevice*` owned by the caller;
            // `ManuallyDrop` guarantees we never call `Release` on it.
            let borrowed: ManuallyDrop<IMMDevice> =
                ManuallyDrop::new(unsafe { IMMDevice::from_raw(device) });
            let probe = unsafe { probe_device(&borrowed) };
            warn_default_failure(&probe);
            invalidated = probe.spatial.summary().1 == Some(AUDCLNT_E_DEVICE_INVALIDATED);

            // (b) Same-device stereo retry if ISpatialAudioClient itself works.
            if probe.spatial.ready() {
                let ret = unsafe {
                    retry_with_force_stereo(force_stereo_ptr, || {
                        orig(this, device, headphones, device_changed, config)
                    })
                };
                if ret & 0xFF != 0 {
                    FORCED_STEREO.store(true, Ordering::Release);
                    tracing::info!(
                        endpoint = probe.friendly_name.as_deref().unwrap_or("<unknown>"),
                        "audio: recovered spatial audio on default endpoint with force_stereo=1"
                    );
                    return Recovered { ret, route: Some(Route::GivenStereo), invalidated };
                }
            }

            failed_id = probe.id;
        } else {
            tracing::warn!("audio: spatial init failed with null IMMDevice");
        }
        let lost = Recovered { ret: 0, route: None, invalidated };

        let Ok(enumerator) = (unsafe {
            CoCreateInstance::<_, IMMDeviceEnumerator>(&MMDeviceEnumerator, None, CLSCTX_ALL)
        }) else {
            tracing::warn!("audio: spatial fallback could not create IMMDeviceEnumerator");
            return lost;
        };

        // (c) The current default endpoint, as a new object.
        let mut tried_default: Option<String> = None;
        if let Some((dev, probe)) = current_default(&enumerator, invalidated)
            && probe.spatial.ready()
            && try_current_default(failed_id.as_deref(), probe.id.as_deref(), invalidated)
        {
            let flag = headphones_flag_for_form_factor(probe.form_factor, headphones);
            // SAFETY: `dev` stays alive for the call; a title that keeps it
            // takes its own reference.
            if let Some((ret, stereo)) =
                unsafe { try_endpoint(orig, this, dev.as_raw(), flag, device_changed, config) }
            {
                tracing::info!(
                    endpoint = probe.friendly_name.as_deref().unwrap_or("<unknown>"),
                    headphones = flag,
                    force_stereo = stereo,
                    "audio: spatial output opened on the current default endpoint"
                );
                return Recovered { ret, route: Some(Route::CurrentDefault), invalidated };
            }
            tried_default = probe.id;
        }

        // (d) Enumerate active render endpoints and try viable spatial fallbacks.
        let Ok(collection) =
            (unsafe { enumerator.EnumAudioEndpoints(eRender, DEVICE_STATE_ACTIVE) })
        else {
            tracing::warn!("audio: spatial fallback could not enumerate active render endpoints");
            return lost;
        };
        let count = unsafe { collection.GetCount() }.unwrap_or(0);
        if count == 0 {
            return lost;
        }

        let mut devices: Vec<Option<IMMDevice>> = Vec::with_capacity(count as usize);
        let mut candidates: Vec<CandidateInfo> = Vec::with_capacity(count as usize);
        for i in 0..count {
            let Ok(dev) = (unsafe { collection.Item(i) }) else {
                devices.push(None);
                continue;
            };
            let probe = unsafe { probe_device(&dev) };
            let index = devices.len();
            candidates.push(CandidateInfo {
                index,
                id: probe.id,
                friendly_name: probe.friendly_name,
                form_factor: probe.form_factor,
                spatial_ok: probe.spatial.ready(),
                format_count: probe.spatial.format_count(),
            });
            devices.push(Some(dev));
        }

        let order = rank_fallback_candidates(&candidates, failed_id.as_deref());
        for idx in order {
            let Some(dev) = devices.get(idx).and_then(|d| d.as_ref()) else {
                continue;
            };
            let Some(info) = candidates.iter().find(|c| c.index == idx) else {
                continue;
            };
            if tried_default.is_some() && info.id == tried_default {
                continue;
            }
            let fallback_headphones =
                headphones_flag_for_form_factor(info.form_factor, headphones);
            // SAFETY: `dev` stays alive for the duration of `orig`; if the
            // title retains it, COM AddRef owns its reference.
            if let Some((ret, stereo)) =
                unsafe { try_endpoint(orig, this, dev.as_raw(), fallback_headphones, device_changed, config) }
            {
                tracing::info!(
                    endpoint = info.friendly_name.as_deref().unwrap_or("<unknown>"),
                    endpoint_id = info.id.as_deref().unwrap_or("<unknown>"),
                    form_factor = ?info.form_factor,
                    headphones = fallback_headphones,
                    force_stereo = stereo,
                    "audio: recovered spatial audio using fallback endpoint"
                );
                return Recovered { ret, route: Some(Route::Fallback), invalidated };
            }
        }

        lost
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn counts_identical_warnings_and_reports_changed_probes_immediately() {
            let warnings = FailureWarnings::default();
            let start = Instant::now();
            let mut probe = DeviceProbe {
                id: Some("headset".into()),
                friendly_name: None,
                form_factor: None,
                mix_format: None,
                spatial: SpatialStep::PostFormatStage { format_count: 1 },
            };
            assert_eq!(warnings.count(&probe, start), Some(1));
            let before = start + Duration::from_secs(29);
            for _ in 0..99 {
                assert_eq!(warnings.count(&probe, before), None);
            }
            let next = start + Duration::from_secs(30);
            assert_eq!(warnings.count(&probe, next), Some(100));
            assert_eq!(warnings.count(&probe, next), None);
            let later = next + Duration::from_secs(60);
            assert_eq!(warnings.count(&probe, later), Some(2));
            probe.id = Some("speakers".into());
            assert_eq!(warnings.count(&probe, later), Some(1));
            probe.spatial = SpatialStep::ActivateFailed(1);
            assert_eq!(warnings.count(&probe, later), Some(1));
            probe.spatial = SpatialStep::ActivateFailed(2);
            assert_eq!(warnings.count(&probe, later), Some(1));
            probe.mix_format = Some(MixFormatInfo {
                channels: 2,
                sample_rate: 48000,
                bits_per_sample: 32,
                format_tag: 3,
            });
            assert_eq!(warnings.count(&probe, later), Some(1));
            assert_eq!(warnings.finish_init(0x100), 0x100);
            assert_eq!(warnings.count(&probe, later), None);
            assert_eq!(warnings.finish_init(0x101), 0x101);
            assert_eq!(warnings.count(&probe, later), Some(1));
        }

        #[test]
        fn successful_default_init_does_not_create_warning_state() {
            let warnings = FailureWarnings::default();
            assert_eq!(warnings.finish_init(1), 1);
            assert!(warnings.0.get().is_none());
        }
    }
}

#[cfg(windows)]
use win_probe::recover_spatial_init;

#[cfg(test)]
mod tests {
    use super::*;

    fn cand(
        index: usize,
        id: &str,
        name: &str,
        form_factor: Option<u32>,
        spatial_ok: bool,
        format_count: u32,
    ) -> CandidateInfo {
        CandidateInfo {
            index,
            id: Some(id.to_string()),
            friendly_name: Some(name.to_string()),
            form_factor,
            spatial_ok,
            format_count,
        }
    }

    #[test]
    fn skips_failed_virtual_sonar_and_ranks_physical_endpoints_first() {
        let candidates = vec![
            // Default virtual Sonar endpoint that failed.
            cand(0, "{sonar-game}", "SteelSeries Sonar - Gaming", Some(10), true, 4),
            // Broken virtual cable (no spatial support).
            cand(1, "{vb-cable}", "CABLE Input (VB-Audio)", Some(10), false, 0),
            // Unknown virtual endpoint that supports spatial.
            cand(2, "{sonar-chat}", "SteelSeries Sonar - Chat", Some(10), true, 8),
            // HDMI monitor audio.
            cand(3, "{hdmi}", "NVIDIA High Definition Audio", Some(9), true, 4),
            // Desktop speakers.
            cand(4, "{speakers}", "Speakers (Realtek Audio)", Some(1), true, 2),
            // Physical headset (highest priority).
            cand(5, "{headset}", "Headphones (Arctis Nova Pro)", Some(3), true, 2),
            // Endpoint with 0 formats must be excluded.
            cand(6, "{empty}", "Empty Spatial", Some(5), true, 0),
        ];

        let order = rank_fallback_candidates(&candidates, Some("{SONAR-GAME}"));
        assert_eq!(order, vec![5, 4, 3, 2]);
    }

    #[test]
    fn ties_within_same_form_factor_prefer_higher_format_count_then_index() {
        let candidates = vec![
            cand(0, "{hp-a}", "Headphones A", Some(3), true, 2),
            cand(1, "{hp-b}", "Headset B", Some(5), true, 6),
            cand(2, "{hp-c}", "Headphones C", Some(3), true, 6),
        ];
        let order = rank_fallback_candidates(&candidates, None);
        assert_eq!(order, vec![1, 2, 0]);
    }

    #[test]
    fn headphones_flag_matches_form_factor_or_preserves_original() {
        assert_eq!(headphones_flag_for_form_factor(Some(3), 0), 1);
        assert_eq!(headphones_flag_for_form_factor(Some(5), 0), 1);
        assert_eq!(headphones_flag_for_form_factor(Some(1), 1), 0);
        assert_eq!(headphones_flag_for_form_factor(Some(9), 1), 0);
        assert_eq!(headphones_flag_for_form_factor(Some(10), 1), 1);
        assert_eq!(headphones_flag_for_form_factor(None, 0), 0);
    }

    #[test]
    fn force_stereo_retry_restores_on_failure_and_keeps_on_success() {
        let mut flag: u8 = 0;

        // Failed retry must restore flag back to 0.
        let r_fail = unsafe {
            retry_with_force_stereo(&mut flag, || {
                assert_eq!(flag, 1);
                0
            })
        };
        assert_eq!(r_fail, 0);
        assert_eq!(flag, 0);

        // Successful retry returns non-zero and keeps flag at 1.
        let r_ok = unsafe {
            retry_with_force_stereo(&mut flag, || {
                assert_eq!(flag, 1);
                1
            })
        };
        assert_eq!(r_ok, 1);
        assert_eq!(flag, 1);

        // When flag is already non-zero, retry is skipped.
        let mut called = false;
        let r_skip = unsafe {
            retry_with_force_stereo(&mut flag, || {
                called = true;
                1
            })
        };
        assert_eq!(r_skip, 0);
        assert!(!called);
        assert_eq!(flag, 1);

        // Null pointer is a safe no-op.
        let r_null = unsafe { retry_with_force_stereo(std::ptr::null_mut(), || 1) };
        assert_eq!(r_null, 0);
    }

    #[test]
    fn recovery_follows_loss_and_return_and_times_the_silence() {
        let start = Instant::now();
        let at = |s| start + Duration::from_secs(s);
        let mut r = Recovery::new();
        assert_eq!(r.finish(Some(Route::Given), false, at(0)), Transition::Started(Route::Given));
        assert_eq!(r.finish(Some(Route::CurrentDefault), true, at(1)), Transition::Reopened(Route::CurrentDefault));
        assert_eq!(r.finish(None, true, at(2)), Transition::Lost);
        assert_eq!(r.finish(None, false, at(5)), Transition::StillSilent);
        // The silence counts from the first failure.
        assert_eq!(
            r.finish(Some(Route::Fallback), false, at(9)),
            Transition::Recovered { route: Route::Fallback, silent_for: Duration::from_secs(7) }
        );
        assert_eq!(r.finish(Some(Route::Given), false, at(10)), Transition::Reopened(Route::Given));
        assert_eq!(
            r.stats(),
            RecoveryStats { inits: 6, rerouted: 2, failures: 2, recoveries: 1, invalidated: 2 }
        );
    }

    #[test]
    fn a_first_call_that_fails_is_a_loss() {
        let now = Instant::now();
        let mut r = Recovery::new();
        assert_eq!(r.finish(None, false, now), Transition::Lost);
        assert!(matches!(r.finish(Some(Route::Given), false, now), Transition::Recovered { .. }));
    }

    #[test]
    fn current_default_is_tried_when_it_moved_or_the_given_one_is_stale() {
        assert!(try_current_default(Some("{old}"), Some("{new}"), false));
        assert!(!try_current_default(Some("{A}"), Some("{a}"), false));
        assert!(try_current_default(Some("{a}"), Some("{a}"), true));
        assert!(!try_current_default(None, Some("{a}"), false));
        assert!(try_current_default(None, None, true));
    }

    #[test]
    fn only_a_stereo_format_we_forced_is_taken_back() {
        let ours = AtomicBool::new(true);
        let mut flag = 1u8;
        // SAFETY: a local byte.
        unsafe { take_back_stereo(&ours, &mut flag) };
        assert_eq!(flag, 0);
        // The title's own 1 stays.
        flag = 1;
        // SAFETY: as above.
        unsafe { take_back_stereo(&ours, &mut flag) };
        assert_eq!(flag, 1);
    }

    #[test]
    fn spatial_step_summary_never_reports_fake_zero_hresult_for_post_format_stage() {
        assert_eq!(
            SpatialStep::ActivateFailed(0x8889_0008).summary(),
            ("Activate(ISpatialAudioClient)", Some(0x8889_0008), 0)
        );
        assert_eq!(
            SpatialStep::GetFormatFailed(0x8007_0057).summary(),
            ("IAudioFormatEnumerator::GetFormat(0)", Some(0x8007_0057), 0)
        );
        assert_eq!(
            SpatialStep::FormatUnsupported(0x8889_0008).summary(),
            ("ISpatialAudioClient::IsAudioObjectFormatSupported", Some(0x8889_0008), 0)
        );
        assert_eq!(
            SpatialStep::EmptyFormats.summary(),
            ("IAudioFormatEnumerator::GetCount(0)", None, 0)
        );
        let (step, hr, count) = SpatialStep::PostFormatStage { format_count: 4 }.summary();
        assert_eq!(hr, None);
        assert_eq!(count, 4);
        assert!(step.contains("unavailable"));
        assert!(SpatialStep::PostFormatStage { format_count: 4 }.ready());
        assert!(!SpatialStep::EmptyFormats.ready());
    }
}
