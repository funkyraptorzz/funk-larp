//! DLSS Frame Generation and Reflex through NVIDIA Streamline: the second
//! frame generation backend, ported from Darner (`darner-gpu::streamline`,
//! its Linux/NVIDIA fork "ultimate"), where it is the path that shows
//! generated frames under Proton.
//!
//! `LARP_FG_BACKEND` picks the backend of DLSS frame generation:
//!
//! - `streamline` (opt-in, never the default): Streamline's `sl.interposer.dll`
//!   and its plugins (`sl.dlss_g.dll`, `sl.reflex.dll`, `sl.pcl.dll`,
//!   `sl.common.dll`, `nvngx_dlssg.dll`) are loaded from a folder
//!   ([`dir`]) when the host device is made; the direct queue is made through
//!   Streamline's device proxy and the swap chain through its DXGI factory
//!   proxy, so the swap chain is Streamline's and DLSS-G generates and paces
//!   the frames itself at each of our presents. Every present is tagged with
//!   the copies of the frame's depth and motion vectors that
//!   [`crate::dlssfg`] takes at the title's upscaler dispatch, and with
//!   constants made from the same camera. [`prepare`] takes them before the
//!   present's list is recorded, so Reflex 2 Frame Warp ([`crate::framewarp`])
//!   can warp the frame in it; [`before_present`] tags what was recorded, with
//!   the warp's distortion field. Reflex's sleep and PCL markers
//!   ([`crate::reflex`]) go through Streamline (DLSS-G needs them).
//! - `ngx` (the default, on Windows and under Wine alike): larp's own path, NGX's frame generation
//!   evaluated by the layer and paced by its own thread ([`crate::dlssfg`]).
//!
//! `LARP_STREAMLINE_DIR` names the folder; without it the first of
//! `<exe>\streamline` and `<exe>\dlss` that
//! holds `sl.interposer.dll`. `LARP_STREAMLINE_VERIFY=0` skips the
//! signature check of the interposer. `LARP_STREAMLINE_LOG=<folder>`:
//! Streamline's own verbose log there. `LARP_SL_BUFFERS` (2..8, default 4):
//! back buffers of the swap chain while Streamline owns it.
//!
//! How many frames are generated follows the layer's frame generation
//! setting (its menu: 2x to 6x), within what DLSS-G says this card gives.
//! Anything missing leaves our plain present as it was, with a warning.
//!
//! With MFG Unlocker asked for (`LARP_MFG_UNLOCKER`), `LARP_FG_BACKEND` not
//! set and Streamline's files found ([`find_runtime`]), `larp run` picks
//! this backend itself ([`prefer`]): the unlocker lets DLSS frame generation
//! through only once Streamline has started (`slInit`, `slSetD3DDevice`),
//! and refuses every creation on the `ngx` path (`0xBAD00001`).
//!
//! Without `LARP_FG_BACKEND=streamline` (or that pick) nothing of this module runs:
//! [`init`] is not called, nothing is loaded, and every hook in
//! `crate::host`, `crate::dlssfg` and `crate::reflex` sees it as off.

#![allow(clippy::not_unsafe_ptr_arg_deref)]

pub(crate) mod abi;

use std::ffi::{CStr, c_char, c_void};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering::*};
use std::sync::{Mutex, OnceLock};

use windows::Win32::Graphics::Direct3D12::*;
use windows::Win32::Graphics::Dxgi::*;
use windows::core::Interface;

const INTERPOSER: &str = "sl.interposer.dll";
/// The project id NGX is given (engine "custom", no NVIDIA application id).
const PROJECT_ID: &CStr = c"4e1b7a3c-52d9-4f60-8c2e-91a7d3b5f04c";
const ENGINE_VERSION: &CStr = c"larp 0.1";
/// Frame generation wants viewport 0.
const VIEWPORT_FG: u32 = 0;
/// `D3D12_RESOURCE_STATE_NON_PIXEL_SHADER_RESOURCE`: the state of rest of
/// the input copies of `crate::dlssfg`.
const INPUT_STATE: u32 = 0x40;
/// `NON_PIXEL_SHADER_RESOURCE | PIXEL_SHADER_RESOURCE`: rest state of
/// `crate::hudless` copies (`HUDLESS_REST`).
const HUDLESS_STATE: u32 = 0xC0;

macro_rules! once {
    ($level:ident, $($arg:tt)*) => {{
        static ONCE: std::sync::Once = std::sync::Once::new();
        ONCE.call_once(|| tracing::$level!($($arg)*));
    }};
}

/// Whether DLSS frame generation goes through Streamline: only with
/// `LARP_FG_BACKEND=streamline` (or `sl`), or when `larp run` picked it for
/// MFG Unlocker ([`prefer`]). Else larp's own NGX path, on Windows and
/// under Wine alike.
pub fn backend_streamline() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        if crate::dlssfg::chosen() == crate::dlssfg::Generator::Mvfg {
            return false;
        }
        let on = asks_streamline(std::env::var_os("LARP_FG_BACKEND").as_deref());
        if on {
            tracing::info!("frame generation: Streamline (Skodar) backend asked for (LARP_FG_BACKEND)");
        }
        on || PREFERRED.load(Acquire)
    })
}

/// `LARP_FG_BACKEND` names Streamline (`streamline`, `sl`, or `skodar`), as
/// [`larp_core::switch::word`] reads it.
fn asks_streamline(value: Option<&std::ffi::OsStr>) -> bool {
    // `auto`: `larp run` decides (`streamline_auto`, which calls [`prefer`]).
    let backends = [
        "auto",
        "ngx",
        "native",
        "dlss_ngx",
        "0",
        "off",
        "false",
        "no",
        "xess",
        "fsr",
        "mvfg",
        "streamline",
        "sl",
        "skodar",
    ];
    let backend = larp_core::switch::word_in("LARP_FG_BACKEND", value, &backends);
    if backend == Some("skodar") {
        once!(
            info,
            "frame generation: LARP_FG_BACKEND=skodar aliases the unified Streamline DLSS-G backend"
        );
    }
    matches!(backend, Some("streamline" | "sl" | "skodar"))
}

/// [`prefer`] was called.
static PREFERRED: AtomicBool = AtomicBool::new(false);

/// Picks the Streamline backend without `LARP_FG_BACKEND`: `larp run` does
/// when MFG Unlocker is asked for, the variable is not set and
/// [`find_runtime`] found Streamline (the unlocker lets DLSS frame
/// generation through only after Streamline's start). Call before the host
/// device is made; later it changes nothing.
pub fn prefer() {
    PREFERRED.store(true, Release);
}

struct Library(windows_sys::Win32::Foundation::HMODULE);

impl Drop for Library {
    fn drop(&mut self) {
        // SAFETY: this owns the reference LoadLibraryExW took.
        unsafe { windows_sys::Win32::Foundation::FreeLibrary(self.0) };
    }
}

// SAFETY: a module handle.
unsafe impl Send for Library {}
// SAFETY: as above.
unsafe impl Sync for Library {}

struct Sl {
    _library: Library,
    init: abi::SlInit,
    is_feature_supported: abi::SlIsFeatureSupported,
    set_tag_for_frame: abi::SlSetTagForFrame,
    get_feature_requirements: abi::SlGetFeatureRequirements,
    get_feature_version: abi::SlGetFeatureVersion,
    upgrade_interface: abi::SlUpgradeInterface,
    set_constants: abi::SlSetConstants,
    get_native_interface: abi::SlGetNativeInterface,
    get_feature_function: abi::SlGetFeatureFunction,
    get_new_frame_token: abi::SlGetNewFrameToken,
    set_d3d_device: abi::SlSetD3DDevice,
}

static SL: OnceLock<Sl> = OnceLock::new();

#[derive(Default)]
struct Functions {
    dlssg_set_options: Option<abi::SlDlssgSetOptions>,
    dlssg_get_state: Option<abi::SlDlssgGetState>,
    reflex_set_options: Option<abi::SlReflexSetOptions>,
    reflex_sleep: Option<abi::SlReflexSleep>,
    pcl_set_marker: Option<abi::SlPclSetMarker>,
}

static FUNCTIONS: OnceLock<Functions> = OnceLock::new();
/// slInit said DLSS-G and Reflex are supported on this adapter.
static SUPPORTED: AtomicBool = AtomicBool::new(false);
/// The device was handed over and the functions found.
static FG_READY: AtomicBool = AtomicBool::new(false);
static REFLEX_READY: AtomicBool = AtomicBool::new(false);
/// Our swap chain is Streamline's proxy.
static SWAP_CHAIN_PROXIED: AtomicBool = AtomicBool::new(false);
/// Why Streamline is not in, for the menu's status.
static WHY_NOT: OnceLock<String> = OnceLock::new();
/// The card Streamline's support was checked on ([`default_adapter`]).
static CHECKED_ON: OnceLock<windows::Win32::Foundation::LUID> = OnceLock::new();

struct Proxies {
    _device: ID3D12Device,
    queue: ID3D12CommandQueue,
}

// SAFETY: D3D12 objects are free-threaded.
unsafe impl Send for Proxies {}
// SAFETY: as above.
unsafe impl Sync for Proxies {}

static PROXIES: OnceLock<Proxies> = OnceLock::new();

/// Frame generation through Streamline can run: device and swap chain are
/// its proxies.
pub(crate) fn live() -> bool {
    FG_READY.load(Acquire) && SWAP_CHAIN_PROXIED.load(Acquire)
}

/// The device was handed to Streamline for frame generation (its swap chain
/// is made through it when the presenter is made).
pub(crate) fn ready() -> bool {
    FG_READY.load(Acquire)
}

/// Reflex goes through Streamline ([`crate::reflex`]).
pub(crate) fn reflex_ready() -> bool {
    REFLEX_READY.load(Acquire)
}

/// The back buffers of a swap chain Streamline owns.
pub(crate) fn buffers() -> u32 {
    static N: OnceLock<u32> = OnceLock::new();
    *N.get_or_init(|| {
        std::env::var("LARP_SL_BUFFERS").ok().and_then(|v| v.trim().parse::<u32>().ok()).filter(|n| (2..=8).contains(n)).unwrap_or(4)
    })
}

/// The folder Streamline is loaded from: `LARP_STREAMLINE_DIR`, else the
/// first of the usual places that holds the interposer.
pub fn dir() -> Option<PathBuf> {
    if let Some(v) = std::env::var_os("LARP_STREAMLINE_DIR").filter(|v| !v.is_empty()) {
        return Some(PathBuf::from(v));
    }
    usual_dirs().into_iter().find(|d| d.join(INTERPOSER).is_file())
}

/// The usual places of Streamline's folder, in the order they are tried.
fn usual_dirs() -> Vec<PathBuf> {
    let mut candidates = Vec::new();
    if let Some(exe_dir) = std::env::current_exe().ok().and_then(|p| p.parent().map(Path::to_path_buf)) {
        candidates.push(exe_dir.join("streamline"));
        candidates.push(exe_dir.join("dlss"));
    }
    if let Some(dlss) = std::env::var_os("LARP_DLSS_PATH").filter(|v| !v.is_empty()) {
        candidates.push(PathBuf::from(dlss));
    }
    candidates
}

/// What Streamline loads from its folder for frame generation, besides the
/// interposer: the plugins of the features [`init`] asks for.
const PLUGINS: [&str; 4] = ["sl.common.dll", "sl.dlss_g.dll", "sl.reflex.dll", "sl.pcl.dll"];

/// A file of Streamline's that is not there, and the folders it was looked
/// for in.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MissingFile {
    pub file: &'static str,
    pub searched: Vec<PathBuf>,
}

/// The folder [`dir`] gives if the interposer and every plugin of frame
/// generation are in it, else the first file missing. Nothing is loaded or
/// verified here: [`init`] does both.
pub fn find_runtime() -> Result<PathBuf, MissingFile> {
    let Some(dir) = dir().filter(|d| d.join(INTERPOSER).is_file()) else {
        let searched = match std::env::var_os("LARP_STREAMLINE_DIR").filter(|v| !v.is_empty()) {
            Some(v) => vec![PathBuf::from(v)],
            None => usual_dirs(),
        };
        return Err(MissingFile { file: INTERPOSER, searched });
    };
    match PLUGINS.iter().find(|file| !dir.join(file).is_file()) {
        Some(&file) => Err(MissingFile { file, searched: vec![dir] }),
        None => Ok(dir),
    }
}

/// Loads Streamline and asks for DLSS-G, Reflex and PCL; call once, before
/// the host device is made, and only with [`backend_streamline`] (the
/// caller checks; this checks again). Fails soft: logged, and the plain
/// present stays.
pub(crate) fn init() {
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| {
        if !backend_streamline() {
            return;
        }
        match load_and_init() {
            Ok(()) => {}
            Err(why) => {
                tracing::warn!("Streamline frame generation (LARP_FG_BACKEND=streamline): {why}; larp's own present stays");
                let _ = WHY_NOT.set(why);
            }
        }
    });
}

fn load_and_init() -> Result<(), String> {
    let dir = dir().ok_or_else(|| {
        format!("no {INTERPOSER} found (LARP_STREAMLINE_DIR, <exe>\\streamline, <exe>\\dlss)")
    })?;
    let path = std::path::absolute(dir.join(INTERPOSER)).map_err(|e| e.to_string())?;
    if !path.is_file() {
        return Err(format!("no {INTERPOSER} in {}", dir.display()));
    }
    if std::env::var("LARP_STREAMLINE_VERIFY").is_ok_and(|v| v.trim() == "0") {
        tracing::warn!("Streamline: the interposer's signature is not checked (LARP_STREAMLINE_VERIFY=0)");
    } else {
        verify_signature(&path)?;
    }
    let loaded = load(&path)?;
    let _ = SL.set(loaded);
    let sl = SL.get().ok_or("Streamline was loaded twice")?;
    let dlss_dir = crate::dlss::model_folder().map(PathBuf::from).filter(|d| d.is_dir());
    let latewarp_dir = crate::framewarp::latewarp_search_dir().map(PathBuf::from);
    let search_dirs = plugin_search_paths(&dir, &[dlss_dir.as_deref(), latewarp_dir.as_deref()]);
    let wide_dirs: Vec<Vec<u16>> = search_dirs.iter().map(|p| wide(p)).collect();
    let paths: Vec<*const u16> = wide_dirs.iter().map(|w| w.as_ptr()).collect();
    let log_dir = std::env::var_os("LARP_STREAMLINE_LOG").filter(|v| !v.is_empty() && v != "0").map(PathBuf::from);
    let log_wide = log_dir.as_deref().map(wide);
    let features = [abi::FEATURE_DLSS_G, abi::FEATURE_REFLEX, abi::FEATURE_PCL];
    let preferences = abi::Preferences {
        base: abi::BaseStructure::new(abi::PREFERENCES, 1),
        show_console: false,
        log_level: if log_dir.is_some() { abi::LOG_VERBOSE } else { abi::LOG_DEFAULT },
        paths_to_plugins: paths.as_ptr(),
        num_paths_to_plugins: paths.len() as u32,
        path_to_logs_and_data: log_wide.as_ref().map_or(std::ptr::null(), |w| w.as_ptr()),
        allocate_callback: std::ptr::null(),
        release_callback: std::ptr::null(),
        log_message_callback: Some(log_message),
        // No downloads (OTA): only what is in the folder runs.
        flags: abi::DISABLE_CL_STATE_TRACKING
            | abi::DISABLE_DEBUG_TEXT
            | abi::USE_MANUAL_HOOKING
            | abi::USE_DXGI_FACTORY_PROXY
            | abi::USE_FRAME_BASED_RESOURCE_TAGGING,
        features_to_load: features.as_ptr(),
        num_features_to_load: features.len() as u32,
        application_id: 0,
        engine: abi::ENGINE_CUSTOM,
        engine_version: ENGINE_VERSION.as_ptr(),
        project_id: PROJECT_ID.as_ptr(),
        render_api: abi::RENDER_API_D3D12,
    };
    // SAFETY: a filled preferences structure; the library copies what it keeps.
    let code = unsafe { (sl.init)(&preferences, abi::SDK_VERSION) };
    if code != 0 {
        return Err(format!("slInit failed: {} ({code})", abi::result_name(code)));
    }
    let adapter = default_adapter();
    let luid = adapter.as_ref().map(|a| a.1);
    if let Some(luid) = luid {
        let _ = CHECKED_ON.set(luid);
    }
    let supported = |feature: u32, name: &str| -> bool {
        let Some(luid) = luid else { return false };
        let info = abi::AdapterInfo {
            base: abi::BaseStructure::new(abi::ADAPTER_INFO, 1),
            device_luid: std::ptr::from_ref(&luid).cast(),
            device_luid_size: size_of_val(&luid) as u32,
            vk_physical_device: std::ptr::null_mut(),
        };
        // SAFETY: an adapter description that lives through the call.
        let code = unsafe { (sl.is_feature_supported)(feature, &info) };
        let needs = requirements(sl, feature);
        if code == abi::RESULT_OK {
            tracing::info!(requirements = needs, "Streamline: {name} is supported on this GPU");
            true
        } else {
            tracing::warn!(requirements = needs, "Streamline: {name} is not supported here: {} ({code})", abi::result_name(code));
            false
        }
    };
    let framegen = supported(abi::FEATURE_DLSS_G, "DLSS Frame Generation");
    let reflex = supported(abi::FEATURE_REFLEX, "Reflex");
    tracing::info!(
        library = %path.display(),
        adapter = adapter.as_ref().map_or("?", |a| a.0.as_str()),
        framegen,
        reflex,
        "Streamline loaded (manual hooking, no downloads)"
    );
    if !(framegen && reflex) {
        return Err("DLSS Frame Generation or Reflex is not supported on this adapter (see above)".into());
    }
    SUPPORTED.store(true, Release);
    Ok(())
}

fn requirements(sl: &Sl, feature: u32) -> String {
    // SAFETY: plain data; pointers null, counts zero.
    let mut r: abi::FeatureRequirements = unsafe { std::mem::zeroed() };
    r.base = abi::BaseStructure::new(abi::FEATURE_REQUIREMENTS, 2);
    // SAFETY: a structure to fill.
    if unsafe { (sl.get_feature_requirements)(feature, &mut r) } != 0 {
        return "?".into();
    }
    format!(
        "OS {} (needs {}), driver {} (needs {}){}{}",
        r.os_version_detected,
        r.os_version_required,
        r.driver_version_detected,
        r.driver_version_required,
        if r.flags & abi::REQUIRES_HARDWARE_SCHEDULING != 0 { ", hardware GPU scheduling" } else { "" },
        if r.flags & abi::REQUIRES_VSYNC_OFF != 0 { ", v-sync off" } else { "" },
    )
}

/// The card the host device is made on first (`host::create_host_device`,
/// #852): the first hardware card of DXGI's high-performance order, else
/// DXGI's first card. On a hybrid laptop DXGI's first card is often the
/// integrated GPU, which Streamline was asked about before (#617).
fn default_adapter() -> Option<(String, windows::Win32::Foundation::LUID)> {
    // SAFETY: plain factory and adapter queries.
    unsafe {
        let mut listed = Vec::new();
        if let Ok(factory) = CreateDXGIFactory2::<IDXGIFactory6>(DXGI_CREATE_FACTORY_FLAGS(0)) {
            // As in create_host_device: the order ends at the first error.
            while let Ok(adapter) = factory.EnumAdapterByGpuPreference::<IDXGIAdapter1>(
                listed.len() as u32,
                DXGI_GPU_PREFERENCE_HIGH_PERFORMANCE,
            ) {
                listed.push(adapter.GetDesc1().ok());
            }
        }
        let desc = match first_tried(&listed) {
            // A card without a description is tried there too; it has no
            // LUID to check here.
            Some(at) => listed[at]?,
            None => CreateDXGIFactory1::<IDXGIFactory1>()
                .ok()?
                .EnumAdapters1(0)
                .ok()?
                .GetDesc1()
                .ok()?,
        };
        let len = desc.Description.iter().position(|&c| c == 0).unwrap_or(desc.Description.len());
        Some((String::from_utf16_lossy(&desc.Description[..len]), desc.AdapterLuid))
    }
}

/// The place of the first card of `listed` that `create_host_device` tries:
/// not a software adapter (a card without a description is tried too).
fn first_tried(listed: &[Option<DXGI_ADAPTER_DESC1>]) -> Option<usize> {
    listed.iter().position(|desc| {
        desc.is_none_or(|desc| desc.Flags & (DXGI_ADAPTER_FLAG_SOFTWARE.0 as u32) == 0)
    })
}

unsafe extern "C" fn log_message(kind: u32, message: *const c_char) {
    if message.is_null() {
        return;
    }
    // SAFETY: a NUL-terminated message for the call.
    let text = unsafe { CStr::from_ptr(message) }.to_string_lossy();
    let text = text.trim_end();
    // (Every plugin in the folder that was not asked for says so.)
    if text.contains("since it is was not requested by the host") {
        return;
    }
    static SAID: AtomicU64 = AtomicU64::new(0);
    match kind {
        abi::LOG_ERROR | abi::LOG_WARN => {
            // A bound: Streamline repeats itself every frame when unhappy.
            let n = SAID.fetch_add(1, Relaxed);
            if n < 200 || n.is_multiple_of(1000) {
                if kind == abi::LOG_ERROR {
                    tracing::error!(target: "streamline", "{text}");
                } else {
                    tracing::warn!(target: "streamline", "{text}");
                }
            }
        }
        _ => tracing::debug!(target: "streamline", "{text}"),
    }
}

fn wide(path: &Path) -> Vec<u16> {
    use std::os::windows::ffi::OsStrExt;
    path.as_os_str().encode_wide().chain([0]).collect()
}

/// Plugin and NGX feature search folders passed to `slInit`: Streamline's own
/// folder always comes first (so Streamline loads its plugins from there),
/// followed by the DLSS model folder (`LARP_DLSS_PATH` / `<exe>\dlss`) when
/// distinct. Streamline's `sl.common` forwards all `paths_to_plugins` entries
/// to `NVSDK_NGX_FeatureCommonInfo::PathListInfo` on `slSetD3DDevice`, so
/// omitting the DLSS folder causes larp's subsequent NGX DLSS Super Resolution
/// init to fail with `0xBAD00004` (`FeatureNotFound`) unless `nvngx_dlss.dll`
/// is duplicated into `<exe>\streamline` (issue #1080). The folder of
/// `nvngx_latewarp.dll` (Reflex 2 Frame Warp) is last, for the same reason.
fn plugin_search_paths(streamline_dir: &Path, others: &[Option<&Path>]) -> Vec<PathBuf> {
    let full = |path: &Path| std::path::absolute(path).unwrap_or_else(|_| path.to_path_buf());
    let mut dirs = vec![full(streamline_dir)];
    for other in others.iter().flatten() {
        let other = full(other);
        if !dirs.iter().any(|dir| same_path(dir, &other)) {
            dirs.push(other);
        }
    }
    dirs
}

fn same_path(a: &Path, b: &Path) -> bool {
    if let (Ok(ca), Ok(cb)) = (std::fs::canonicalize(a), std::fs::canonicalize(b)) {
        return ca == cb;
    }
    let norm = |p: &Path| {
        p.to_string_lossy()
            .trim_end_matches(['\\', '/'])
            .replace('/', "\\")
            .to_ascii_lowercase()
    };
    norm(a) == norm(b)
}

/// The interposer is NVIDIA's, by its Authenticode signature.
fn verify_signature(path: &Path) -> Result<(), String> {
    verify(path, None)
}

/// [`verify_signature`], and that the certificate `path` is signed with is
/// issued to `signer` (its subject's simple display name, the name Windows
/// shows under Digital Signatures): a valid signature of anyone else's is
/// refused.
pub(crate) fn verify_signed_by(path: &Path, signer: &str) -> Result<(), String> {
    verify(path, Some(signer))
}

fn verify(path: &Path, signer: Option<&str>) -> Result<(), String> {
    use windows_sys::Win32::Security::Cryptography::{CERT_NAME_SIMPLE_DISPLAY_TYPE, CertGetNameStringW};
    use windows_sys::Win32::Security::WinTrust::*;
    #[repr(C)]
    struct ProviderCert {
        cb_struct: u32,
        p_cert: *const std::ffi::c_void,
    }
    #[link(name = "wintrust")]
    unsafe extern "system" {
        fn WTHelperProvDataFromStateData(state: *mut std::ffi::c_void) -> *mut std::ffi::c_void;
        fn WTHelperGetProvSignerFromChain(
            provider: *mut std::ffi::c_void,
            signer: u32,
            counter_signer: i32,
            counter: u32,
        ) -> *mut std::ffi::c_void;
        fn WTHelperGetProvCertFromChain(signer: *mut std::ffi::c_void, cert: u32) -> *mut ProviderCert;
    }
    let file = wide(path);
    let mut info = WINTRUST_FILE_INFO {
        cbStruct: size_of::<WINTRUST_FILE_INFO>() as u32,
        pcwszFilePath: file.as_ptr(),
        hFile: std::ptr::null_mut(),
        pgKnownSubject: std::ptr::null_mut(),
    };
    let mut data = WINTRUST_DATA {
        cbStruct: size_of::<WINTRUST_DATA>() as u32,
        dwUIChoice: WTD_UI_NONE,
        fdwRevocationChecks: WTD_REVOKE_NONE,
        dwUnionChoice: WTD_CHOICE_FILE,
        Anonymous: WINTRUST_DATA_0 { pFile: &mut info },
        dwStateAction: WTD_STATEACTION_VERIFY,
        // Keep verification offline when checking a specific signer (NR).
        dwProvFlags: WTD_CACHE_ONLY_URL_RETRIEVAL | WTD_REVOCATION_CHECK_NONE,
        ..Default::default()
    };
    let mut action = WINTRUST_ACTION_GENERIC_VERIFY_V2;
    // SAFETY: filled structures that live through both calls.
    let (code, signed_by) = unsafe {
        let code = WinVerifyTrust(std::ptr::null_mut(), &mut action, (&raw mut data).cast());
        let signed_by = if code == 0 && signer.is_some() {
            let provider = WTHelperProvDataFromStateData(data.hWVTStateData);
            let first = if provider.is_null() {
                std::ptr::null_mut()
            } else {
                WTHelperGetProvSignerFromChain(provider, 0, 0, 0)
            };
            let cert = if first.is_null() {
                std::ptr::null_mut()
            } else {
                WTHelperGetProvCertFromChain(first, 0)
            };
            if cert.is_null() || (*cert).p_cert.is_null() {
                None
            } else {
                let mut name = [0u16; 256];
                let length = CertGetNameStringW(
                    (*cert).p_cert.cast(),
                    CERT_NAME_SIMPLE_DISPLAY_TYPE,
                    0,
                    std::ptr::null(),
                    name.as_mut_ptr(),
                    name.len() as u32,
                );
                (length > 1).then(|| String::from_utf16_lossy(&name[..length as usize - 1]))
            }
        } else {
            None
        };
        data.dwStateAction = WTD_STATEACTION_CLOSE;
        // SAFETY: as above; closes the state the first call opened.
        WinVerifyTrust(std::ptr::null_mut(), &mut action, (&raw mut data).cast());
        (code, signed_by)
    };
    if code != 0 {
        return Err(format!(
            "{} is not validly signed ({:#x}; LARP_STREAMLINE_VERIFY=0 skips the check)",
            path.display(),
            code as u32
        ));
    }
    match (signer, signed_by) {
        (None, _) => Ok(()),
        (Some(wanted), Some(name)) if name == wanted => Ok(()),
        (Some(wanted), Some(name)) => Err(format!("{} is signed by {name}, not {wanted}", path.display())),
        (Some(wanted), None) => {
            Err(format!("{}: who signed it could not be read (wanted {wanted})", path.display()))
        }
    }
}

fn load(path: &Path) -> Result<Sl, String> {
    use windows_sys::Win32::System::LibraryLoader::{
        GetProcAddress, LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR, LOAD_LIBRARY_SEARCH_SYSTEM32, LoadLibraryExW,
    };
    let file = wide(path);
    // Its own folder and System32 only, never the current folder.
    // SAFETY: a NUL-terminated full path.
    let module =
        unsafe { LoadLibraryExW(file.as_ptr(), std::ptr::null_mut(), LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR | LOAD_LIBRARY_SEARCH_SYSTEM32) };
    if module.is_null() {
        return Err(format!("{INTERPOSER} did not load ({})", std::io::Error::last_os_error()));
    }
    let library = Library(module);
    let find = |name: &CStr| {
        // SAFETY: a loaded module and a NUL-terminated name.
        unsafe { GetProcAddress(module, name.as_ptr().cast()) }
            .map(|f| f as *const c_void)
            .ok_or_else(|| format!("{INTERPOSER} has no {}", name.to_string_lossy()))
    };
    macro_rules! get {
        ($name:literal, $t:ty) => {
            // SAFETY: the export of that name has the header's signature.
            unsafe { std::mem::transmute::<*const c_void, $t>(find($name)?) }
        };
    }
    Ok(Sl {
        init: get!(c"slInit", abi::SlInit),
        is_feature_supported: get!(c"slIsFeatureSupported", abi::SlIsFeatureSupported),
        set_tag_for_frame: get!(c"slSetTagForFrame", abi::SlSetTagForFrame),
        get_feature_requirements: get!(c"slGetFeatureRequirements", abi::SlGetFeatureRequirements),
        get_feature_version: get!(c"slGetFeatureVersion", abi::SlGetFeatureVersion),
        upgrade_interface: get!(c"slUpgradeInterface", abi::SlUpgradeInterface),
        set_constants: get!(c"slSetConstants", abi::SlSetConstants),
        get_native_interface: get!(c"slGetNativeInterface", abi::SlGetNativeInterface),
        get_feature_function: get!(c"slGetFeatureFunction", abi::SlGetFeatureFunction),
        get_new_frame_token: get!(c"slGetNewFrameToken", abi::SlGetNewFrameToken),
        set_d3d_device: get!(c"slSetD3DDevice", abi::SlSetD3DDevice),
        _library: library,
    })
}

fn log_version(sl: &Sl, feature: u32, name: &str) {
    let mut version = abi::FeatureVersion {
        base: abi::BaseStructure::new(abi::FEATURE_VERSION, 1),
        version_sl: abi::Version::default(),
        version_ngx: abi::Version::default(),
    };
    // SAFETY: a structure to fill.
    let code = unsafe { (sl.get_feature_version)(feature, &mut version) };
    if code == 0 {
        tracing::info!(streamline = %version.version_sl, ngx = %version.version_ngx, "Streamline: {name} loaded");
    }
}

/// Why Streamline stays out: the host device was made on another card than
/// its support was checked on (that card could not make the device the
/// layer needs, and `create_host_device` went on to the next one).
fn another_card(
    checked: Option<windows::Win32::Foundation::LUID>,
    made: windows::Win32::Foundation::LUID,
) -> Option<String> {
    let checked = checked?;
    (checked != made)
        .then(|| "the device was made on a different card from the one checked".to_owned())
}

#[cfg(test)]
mod card_tests {
    use super::{another_card, first_tried};
    use windows::Win32::Foundation::LUID;
    use windows::Win32::Graphics::Dxgi::{DXGI_ADAPTER_DESC1, DXGI_ADAPTER_FLAG_SOFTWARE};

    fn luid(low: u32) -> LUID {
        LUID {
            LowPart: low,
            HighPart: 0,
        }
    }

    fn card(low: u32, software: bool) -> DXGI_ADAPTER_DESC1 {
        DXGI_ADAPTER_DESC1 {
            AdapterLuid: luid(low),
            Flags: if software {
                DXGI_ADAPTER_FLAG_SOFTWARE.0 as u32
            } else {
                0
            },
            ..Default::default()
        }
    }

    /// #617: checked on the integrated GPU, device made on the dedicated one.
    #[test]
    fn streamline_stays_out_when_the_device_is_on_another_card() {
        assert_eq!(another_card(Some(luid(1)), luid(1)), None);
        assert_eq!(another_card(None, luid(1)), None);
        assert!(
            another_card(Some(luid(2)), luid(1)).is_some_and(|why| why.contains("different card"))
        );
    }

    #[test]
    fn the_first_hardware_card_of_the_order_is_checked() {
        let order = [
            Some(card(9, true)),
            Some(card(1, false)),
            Some(card(2, false)),
        ];
        assert_eq!(first_tried(&order), Some(1));
        // A card without a description is tried, as create_host_device does.
        assert_eq!(first_tried(&[Some(card(9, true)), None]), Some(1));
        assert_eq!(first_tried(&[Some(card(9, true))]), None);
        assert_eq!(first_tried(&[]), None);
    }
}

/// The host device is made: it is handed to Streamline, and the direct
/// queue is made through Streamline's device proxy. The native queue behind
/// that proxy is returned for the host's own submissions (the swap chain is
/// made on the proxy, [`swap_chain_factory`]); `None`: the host makes its
/// queue as before.
pub(crate) fn device_made(device: &ID3D12Device) -> Option<ID3D12CommandQueue> {
    if !SUPPORTED.load(Acquire) {
        return None;
    }
    // SAFETY: a plain query of the device.
    let made = unsafe { device.GetAdapterLuid() };
    if let Some(why) = another_card(CHECKED_ON.get().copied(), made) {
        SUPPORTED.store(false, Release);
        tracing::warn!("Streamline frame generation: {why}; larp's own present stays");
        let _ = WHY_NOT.set(why);
        return None;
    }
    let sl = SL.get()?;
    // SAFETY: the native device.
    let code = unsafe { (sl.set_d3d_device)(device.as_raw()) };
    if code != 0 {
        tracing::warn!("Streamline: slSetD3DDevice failed: {} ({code}); frame generation through it stays off", abi::result_name(code));
        return None;
    }
    let function = |feature: u32, name: &CStr| -> Option<*mut c_void> {
        let mut f = std::ptr::null_mut();
        // SAFETY: a NUL-terminated name and an out pointer.
        let code = unsafe { (sl.get_feature_function)(feature, name.as_ptr(), &mut f) };
        if code != 0 || f.is_null() {
            tracing::warn!("Streamline: no {} ({}, {code})", name.to_string_lossy(), abi::result_name(code));
            return None;
        }
        Some(f)
    };
    macro_rules! f {
        ($feature:expr, $name:literal, $t:ty) => {
            // SAFETY: the function of that name has the header's signature.
            function($feature, $name).map(|f| unsafe { std::mem::transmute::<*mut c_void, $t>(f) })
        };
    }
    let functions = Functions {
        dlssg_set_options: f!(abi::FEATURE_DLSS_G, c"slDLSSGSetOptions", abi::SlDlssgSetOptions),
        dlssg_get_state: f!(abi::FEATURE_DLSS_G, c"slDLSSGGetState", abi::SlDlssgGetState),
        reflex_set_options: f!(abi::FEATURE_REFLEX, c"slReflexSetOptions", abi::SlReflexSetOptions),
        reflex_sleep: f!(abi::FEATURE_REFLEX, c"slReflexSleep", abi::SlReflexSleep),
        pcl_set_marker: f!(abi::FEATURE_PCL, c"slPCLSetMarker", abi::SlPclSetMarker),
    };
    log_version(sl, abi::FEATURE_DLSS_G, "DLSS Frame Generation");
    log_version(sl, abi::FEATURE_REFLEX, "Reflex");
    let reflex = functions.reflex_set_options.is_some() && functions.reflex_sleep.is_some() && functions.pcl_set_marker.is_some();
    let have = reflex && functions.dlssg_set_options.is_some() && functions.dlssg_get_state.is_some();
    let _ = FUNCTIONS.set(functions);
    REFLEX_READY.store(reflex, Release);
    let queue = if have { proxied_queue(sl, device) } else { None };
    FG_READY.store(queue.is_some(), Release);
    if queue.is_none() {
        tracing::warn!("Streamline: DLSS Frame Generation stays off: the device hand-over did not complete");
    }
    queue
}

fn proxied_queue(sl: &Sl, device: &ID3D12Device) -> Option<ID3D12CommandQueue> {
    let mut raw = device.as_raw();
    // SAFETY: an owned reference of ours; on success `raw` is a new proxy
    // that holds its own reference to the device.
    let code = unsafe { (sl.upgrade_interface)(&mut raw) };
    if code != 0 || raw.is_null() || raw == device.as_raw() {
        tracing::warn!("Streamline: the device was not upgraded: {} ({code})", abi::result_name(code));
        return None;
    }
    // SAFETY: the proxy's one reference, now ours.
    let proxy_device = unsafe { ID3D12Device::from_raw(raw) };
    let desc = D3D12_COMMAND_QUEUE_DESC { Type: D3D12_COMMAND_LIST_TYPE_DIRECT, ..Default::default() };
    // SAFETY: plain queue creation through the proxy.
    let proxy_queue: ID3D12CommandQueue = match unsafe { proxy_device.CreateCommandQueue(&desc) } {
        Ok(q) => q,
        Err(e) => {
            tracing::warn!(error = %e, "Streamline: no queue from the device proxy");
            return None;
        }
    };
    let mut native = std::ptr::null_mut();
    // SAFETY: a proxy queue; the native one comes back with a reference.
    let code = unsafe { (sl.get_native_interface)(proxy_queue.as_raw(), &mut native) };
    if code != 0 || native.is_null() {
        tracing::warn!("Streamline: no native queue behind the proxy: {} ({code})", abi::result_name(code));
        return None;
    }
    // SAFETY: the reference slGetNativeInterface added.
    let native = unsafe { ID3D12CommandQueue::from_raw(native) };
    tracing::info!("Streamline: the direct queue was made through the device proxy (frame generation)");
    let _ = PROXIES.set(Proxies { _device: proxy_device, queue: proxy_queue });
    Some(native)
}

/// Streamline's proxy of `factory` and its proxy of the direct queue, for
/// the swap chain; `None` where frame generation through it is not ready.
pub(crate) fn swap_chain_factory(factory: &IDXGIFactory2) -> Option<(IDXGIFactory2, ID3D12CommandQueue)> {
    if !FG_READY.load(Acquire) {
        return None;
    }
    let sl = SL.get()?;
    let queue = PROXIES.get()?.queue.clone();
    let mut raw = factory.as_raw();
    // SAFETY: as for the device: a new proxy with its own reference.
    let code = unsafe { (sl.upgrade_interface)(&mut raw) };
    if code != 0 || raw.is_null() || raw == factory.as_raw() {
        tracing::warn!("Streamline: the DXGI factory was not upgraded: {} ({code})", abi::result_name(code));
        FG_READY.store(false, Release);
        return None;
    }
    // SAFETY: the proxy's reference, now ours.
    Some((unsafe { IDXGIFactory2::from_raw(raw) }, queue))
}

pub(crate) fn swap_chain_made(proxied: bool, error: Option<&windows::core::Error>) {
    SWAP_CHAIN_PROXIED.store(proxied, Release);
    if proxied {
        tracing::info!(buffers = buffers(), "Streamline: our swap chain is Streamline's proxy; DLSS Frame Generation runs on its presents");
    } else {
        FG_READY.store(false, Release);
        tracing::warn!(
            error = error.map(|e| e.to_string()).unwrap_or_default(),
            "Streamline: the swap chain could not be made through the proxy; made as before, frame generation off"
        );
    }
}

fn frame_token(sl: &Sl, index: u32) -> Option<*mut abi::FrameToken> {
    let mut token = std::ptr::null_mut();
    // SAFETY: an out pointer and an index.
    let code = unsafe { (sl.get_new_frame_token)(&mut token, &index) };
    (code == 0 && !token.is_null()).then_some(token)
}

/// Frame numbers given to Streamline are 32-bit and never 0.
fn index(frame: u64) -> u32 {
    (frame as u32).max(1)
}

// Reflex through Streamline, for `crate::reflex` (same frame numbers, same
// marker kinds: SL's PCL markers are NVAPI's).

/// `slReflexSetOptions`: 0 off, 1 low latency, 2 with boost. The SL result.
pub(crate) fn reflex_set(mode: u32) -> i32 {
    let Some(set) = FUNCTIONS.get().and_then(|f| f.reflex_set_options) else { return -1 };
    let options = abi::ReflexOptions {
        base: abi::BaseStructure::new(abi::REFLEX_OPTIONS, 1),
        mode,
        frame_limit_us: 0,
        use_markers_to_optimize: false,
        virtual_key: 0,
        id_thread: 0,
    };
    // SAFETY: filled options.
    unsafe { set(&options) }
}

/// `slReflexSleep` for frame `frame`.
pub(crate) fn reflex_sleep(frame: u64) -> i32 {
    let (Some(sl), Some(sleep)) = (SL.get(), FUNCTIONS.get().and_then(|f| f.reflex_sleep)) else { return -1 };
    let Some(token) = frame_token(sl, index(frame)) else { return -1 };
    // SAFETY: a live frame token.
    unsafe { sleep(token) }
}

/// `slPCLSetMarker` of `kind` (NVAPI's numbering) for frame `frame`.
pub(crate) fn pcl_marker(frame: u64, kind: u32) -> i32 {
    let (Some(sl), Some(marker)) = (SL.get(), FUNCTIONS.get().and_then(|f| f.pcl_set_marker)) else { return -1 };
    let Some(token) = frame_token(sl, index(frame)) else { return -1 };
    // SAFETY: a live frame token.
    unsafe { marker(kind, token) }
}

// Frame generation at the present.

#[derive(Default)]
struct State {
    /// Frame generation on, and the frames generated to each it was asked.
    on: bool,
    generated: u32,
    /// The most the card generates natively, as DLSS-G reported (0 not asked yet).
    native_most: u32,
    /// The most the card generates, within DLSS-G and MFG unlocker limits (0 not asked yet).
    most: u32,
    /// True after `slDLSSGSetOptions` stepped down from a rejected higher count.
    stepped_down: bool,
    /// Whether `BUFFER_HUDLESS_COLOR` was tagged on the previous frame.
    hudless_tagged: bool,
    /// Frame Warp's distortion field.
    field: FieldState,
    /// The frame last tagged, whose token a resize clears the field with.
    last_frame: u64,
    /// The inputs, hudless copies and fields tagged last: kept until later presents finish.
    kept: Vec<Box<dyn std::any::Any + Send>>,
    /// Render, motion-vector and output sizes of the last usable present.
    previous_sizes: Option<[[u32; 2]; 3]>,
}

/// The distortion field's tag. Streamline holds a `VALID_UNTIL_PRESENT` tag
/// until it is given another, so a frame no field describes has to clear it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct FieldState {
    /// Streamline may hold a field.
    field_tagged: bool,
    /// The field could not be recorded or was refused: no warp with
    /// generated frames until a resize.
    field_refused: bool,
}

/// What a present's tags say of the distortion field.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum FieldTag {
    /// The frame's own field.
    Set,
    /// A null tag: the field held is an earlier frame's.
    Clear,
    /// Nothing: none is held.
    Leave,
}

impl FieldState {
    /// The tag of a frame, `recorded`: with a field of its own.
    fn tag(&self, recorded: bool) -> FieldTag {
        if recorded {
            FieldTag::Set
        } else if self.field_tagged {
            FieldTag::Clear
        } else {
            FieldTag::Leave
        }
    }

    /// `tag` was given to Streamline, which took it or not (`ok`).
    fn sent(&mut self, tag: FieldTag, ok: bool) {
        match tag {
            FieldTag::Set => {
                // Held or not after a refusal: cleared at the next chance.
                self.field_tagged = true;
                self.field_refused |= !ok;
            }
            FieldTag::Clear if ok => self.field_tagged = false,
            FieldTag::Clear | FieldTag::Leave => {}
        }
    }
}

static STATE: Mutex<Option<State>> = Mutex::new(None);
static FG_PER: AtomicU32 = AtomicU32::new(1);
static FG_STATUS: AtomicU32 = AtomicU32::new(0);
static TAGGED: AtomicU64 = AtomicU64::new(0);
static UNTAGGED: AtomicU64 = AtomicU64::new(0);
static SHOWN: AtomicU64 = AtomicU64::new(0);
static PRESENTS: AtomicU64 = AtomicU64::new(0);

/// How many tagged frames' textures are kept for DLSS-G.
pub(crate) fn kept_frames() -> usize {
    buffers().max(4) as usize + 2
}

/// A present's frame between [`prepare`] and [`before_present`].
pub(crate) struct Prepared {
    frame: u64,
    size: [u32; 2],
    /// The frames asked to be generated to it, read once for the whole present.
    wanted: u32,
    token: Option<*mut abi::FrameToken>,
    inputs: Option<crate::dlssfg::ForStreamline>,
    /// The constants Streamline took for the frame.
    constants: Option<abi::Constants>,
    sizes: Option<[[u32; 2]; 3]>,
    field_refused: bool,
}

impl Prepared {
    /// Frames are asked to be generated (else this presents like a plain
    /// swap chain, and the frame's inputs are left to Frame Warp).
    pub(crate) fn generating(&self) -> bool {
        self.wanted != 0
    }

    /// The frame can be tagged: Streamline has its constants.
    pub(crate) fn usable(&self) -> bool {
        self.constants.is_some()
    }

    /// DLSS-G refused the distortion field since the last resize.
    pub(crate) fn field_refused(&self) -> bool {
        self.field_refused
    }

    /// The scale of the motion vectors, as in the frame's constants.
    pub(crate) fn mvec_scale(&self) -> [f32; 2] {
        self.constants.map_or([0.0; 2], |c| c.mvec_scale)
    }

    /// The frame's inputs for Frame Warp, if it has the title's camera.
    pub(crate) fn for_framewarp(&self) -> Option<crate::framewarp::WarpFrameInputs> {
        let constants = self.constants.as_ref()?;
        self.inputs.as_ref()?.for_framewarp(constants.reset == abi::TRUE)
    }
}

/// What Frame Warp recorded for a present, for its tags.
pub(crate) struct Warped {
    /// How it was asked to warp (`None`: paused or refused).
    pub(crate) path: Option<crate::framewarp::WarpPath>,
    /// The back buffer and the HUD-less tag are the warped picture.
    pub(crate) warped: bool,
    pub(crate) field: Option<crate::framewarp::field::Field>,
    pub(crate) field_failed: bool,
    /// Where the title's interface is, for the log.
    pub(crate) hud: &'static str,
}

/// Before the list of the present of frame `frame` (its Reflex number) of a
/// picture of `size` (the back buffer's) is recorded: the frame's inputs are
/// taken and its constants given to Streamline, as it was rendered. `None`
/// on a swap chain that is not Streamline's ([`live`]).
pub(crate) fn prepare(frame: u64, size: [u32; 2]) -> Option<Prepared> {
    if !live() {
        return None;
    }
    let sl = SL.get()?;
    PRESENTS.fetch_add(1, Relaxed);
    // Pause Streamline FG while the F10 settings menu (middle overlay) is open
    // so menu text stays crisp without frame-gen interpolation ghosting.
    let wanted = if crate::overlay::menu_shown() { 0 } else { crate::dlssfg::asked_count() };
    // With generation off the inputs stay for `take_for_framewarp`;
    // [`before_present`] drops what it leaves.
    let inputs = if wanted != 0 { crate::dlssfg::for_streamline(frame != 0) } else { None };
    let (previous_sizes, field_refused) = {
        let mut state = STATE.lock().unwrap_or_else(|e| e.into_inner());
        let state = state.get_or_insert_with(State::default);
        (state.previous_sizes.take(), state.field.field_refused)
    };
    let token = if frame == 0 { None } else { frame_token(sl, index(frame)) };
    if frame == 0 {
        // Reflex is not active: no frame number, no markers, no generation.
        if wanted != 0 {
            once!(warn, "Streamline: a present without a Reflex frame number (Reflex refused?): frame generation needs Reflex");
        }
    } else if token.is_none() {
        once!(warn, frame, "Streamline: no frame token");
    }
    let sizes = inputs.as_ref().map(|f| [f.render, f.vectors_size, size]);
    let constants = token.zip(inputs.as_ref()).and_then(|(token, f)| {
        let constants = f.constants(previous_sizes != sizes);
        let viewport = abi::ViewportHandle::new(VIEWPORT_FG);
        // SAFETY: constants for this frame and viewport.
        let code = unsafe { (sl.set_constants)(&constants, token, &viewport) };
        if code != 0 {
            once!(warn, "Streamline: slSetConstants: {} ({code})", abi::result_name(code));
            return None;
        }
        Some(constants)
    });
    Some(Prepared { frame, size, wanted, token, inputs, constants, sizes, field_refused })
}

/// Before the present of `prepared`, its list submitted: the frame's tags
/// (depth, motion vectors, and optional HUD-less color buffer and distortion
/// field, both of the picture in the back buffer), and frame generation
/// switched as the layer's setting asks.
pub(crate) fn before_present(prepared: Prepared, hudless: Option<ID3D12Resource>, warp: Option<Warped>) {
    let (Some(sl), Some(functions)) = (SL.get(), FUNCTIONS.get()) else { return };
    let Prepared { frame, size, wanted, token, inputs, constants, sizes, .. } = prepared;
    if wanted == 0 {
        // The frame is consumed even with generation off.
        drop(crate::dlssfg::for_streamline(false));
    }
    let mut state = STATE.lock().unwrap_or_else(|e| e.into_inner());
    let state = state.get_or_insert_with(State::default);
    let Some(token) = token else {
        switch(functions, state, false, wanted, size);
        return;
    };
    let was_refused = state.field.field_refused;
    state.field.field_refused |= warp.as_ref().is_some_and(|w| w.field_failed);
    let field = warp.as_ref().and_then(|w| w.field.clone());
    let viewport = abi::ViewportHandle::new(VIEWPORT_FG);
    let hudless = hudless.filter(|h| {
        // Streamline requires BUFFER_HUDLESS_COLOR to match the back buffer dimensions.
        // SAFETY: a live D3D12 texture.
        let desc = unsafe { h.GetDesc() };
        desc.Width as u32 == size[0] && desc.Height == size[1]
    });
    let tagged = inputs.as_ref().zip(constants.as_ref()).is_some_and(|(f, constants)| {
        let mut depth = abi::Resource::texture(f.depth.as_raw(), INPUT_STATE);
        let mut vectors = abi::Resource::texture(f.vectors.as_raw(), INPUT_STATE);
        let mut hud_res = hudless.as_ref().map(|h| abi::Resource::texture(h.as_raw(), HUDLESS_STATE));
        let mut field_res = field
            .as_ref()
            .map(|f| abi::Resource::texture(f.texture.as_raw(), crate::framewarp::field::REST.0 as u32));
        let mut tags = Vec::with_capacity(4);
        tags.push(abi::ResourceTag::new(&mut depth, abi::BUFFER_DEPTH, abi::VALID_UNTIL_PRESENT, abi::Extent::sized(f.render)));
        tags.push(abi::ResourceTag::new(&mut vectors, abi::BUFFER_MOTION_VECTORS, abi::VALID_UNTIL_PRESENT, abi::Extent::sized(f.vectors_size)));
        if let Some(ref mut hud) = hud_res {
            tags.push(abi::ResourceTag::new(hud, abi::BUFFER_HUDLESS_COLOR, abi::VALID_UNTIL_PRESENT, abi::Extent::sized(size)));
            state.hudless_tagged = true;
            once!(info, size = ?size, "Streamline: HUD-less color buffer tagged for UI exclusion");
        } else if state.hudless_tagged {
            tags.push(abi::ResourceTag::new(std::ptr::null_mut(), abi::BUFFER_HUDLESS_COLOR, abi::VALID_UNTIL_PRESENT, abi::Extent::sized(size)));
            state.hudless_tagged = false;
        }
        let field_tag = state.field.tag(field_res.is_some());
        if field_tag != FieldTag::Leave {
            tags.push(abi::ResourceTag::new(
                field_res.as_mut().map_or(std::ptr::null_mut(), std::ptr::from_mut),
                abi::BUFFER_BIDIRECTIONAL_DISTORTION_FIELD,
                abi::VALID_UNTIL_PRESENT,
                abi::Extent::sized(field.as_ref().map_or(size, |f| f.size)),
            ));
        }
        // SAFETY: tags of live textures of ours in their state of rest;
        // the lists that wrote them were submitted before this present.
        let code = unsafe { (sl.set_tag_for_frame)(token, &viewport, tags.as_ptr(), tags.len() as u32, std::ptr::null_mut()) };
        state.field.sent(field_tag, code == 0);
        state.last_frame = frame;
        if code != 0 {
            once!(warn, "Streamline: slSetTagForFrame: {} ({code})", abi::result_name(code));
            return false;
        }
        once!(
            info,
            render = ?f.render,
            motion_vectors = ?f.vectors_size,
            back_buffer = ?size,
            hudless = hud_res.is_some(),
            camera = f.has_camera(),
            near = constants.camera_near,
            far = constants.camera_far,
            fov = constants.camera_fov,
            depth_inverted = constants.depth_inverted,
            jitter = ?constants.jitter_offset,
            mvec_scale = ?constants.mvec_scale,
            "Streamline: the first frame with depth and motion vectors tagged"
        );
        true
    });
    if !tagged && (state.on || state.field.field_tagged) {
        // A menu, load or rejected input invalidates the previous tags.
        let mut kinds = vec![abi::BUFFER_DEPTH, abi::BUFFER_MOTION_VECTORS, abi::BUFFER_HUDLESS_COLOR];
        let field_tag = state.field.tag(false);
        if field_tag == FieldTag::Clear {
            kinds.push(abi::BUFFER_BIDIRECTIONAL_DISTORTION_FIELD);
        }
        let tags: Vec<_> = kinds
            .into_iter()
            .map(|kind| abi::ResourceTag::new(std::ptr::null_mut(), kind, abi::VALID_UNTIL_PRESENT, abi::Extent::sized(size)))
            .collect();
        // SAFETY: null tags.
        let code = unsafe { (sl.set_tag_for_frame)(token, &viewport, tags.as_ptr(), tags.len() as u32, std::ptr::null_mut()) };
        state.field.sent(field_tag, code == 0);
        state.hudless_tagged = false;
    }
    if let Some(w) = warp.as_ref().filter(|w| w.warped || w.field_failed) {
        let field_status = if w.field_failed {
            "not recorded"
        } else if field.is_none() {
            "off (LARP_FRAME_WARP_FG_FIELD=0)"
        } else if tagged {
            "tagged"
        } else {
            "refused"
        };
        once!(
            info,
            path = ?w.path,
            hud = w.hud,
            mvec_scale = ?constants.map(|c| c.mvec_scale),
            field = field_status,
            field_size = ?field.as_ref().map(|f| f.size),
            hudless = hudless.is_some(),
            generated = wanted,
            "frame warp: the first warped frame given to Streamline's DLSS Frame Generation"
        );
    }
    if state.field.field_refused && !was_refused {
        // Later presents say so themselves (`framewarp::present_path`), and
        // not while generation is off.
        crate::framewarp::note(crate::framewarp::WarpState::FieldRefused);
        tracing::warn!("frame warp: distortion field unavailable, frames are generated without the warp until a resize");
    }
    if tagged { &TAGGED } else { &UNTAGGED }.fetch_add(1, Relaxed);
    if let Some(f) = inputs {
        state.kept.push(Box::new((f.keep, hudless, field)));
        if state.kept.len() > kept_frames() {
            state.kept.remove(0);
        }
    }
    switch(functions, state, tagged, wanted, size);
    if tagged && state.on {
        state.previous_sizes = sizes;
    }
}

fn switch(functions: &Functions, state: &mut State, on: bool, wanted: u32, size: [u32; 2]) {
    let Some(set_options) = functions.dlssg_set_options else { return };
    let viewport = abi::ViewportHandle::new(VIEWPORT_FG);
    let on = on && wanted != 0;
    if on && state.native_most == 0 {
        crate::mfg::try_unlock_loaded_providers();
        let mut options = abi::DlssgOptions::new(abi::DLSSG_ON);
        options.num_back_buffers = buffers();
        options.color_width = size[0];
        options.color_height = size[1];
        let mut s = abi::DlssgState::default();
        // SAFETY: a structure to fill, options informing the estimate.
        let code = functions.dlssg_get_state.map_or(-1, |get| unsafe { get(&viewport, &mut s, &options) });
        crate::mfg::try_unlock_loaded_providers();
        let native_most = if code == 0 { s.num_frames_to_generate_max.clamp(1, 5) } else { 1 };
        state.native_most = native_most;
        state.most = crate::mfg::effective_max_generated(native_most).clamp(1, 5);
        tracing::info!(most = state.most, native_most, code, "Streamline: DLSS Frame Generation: most frames generated to each on this card");
    } else if on && state.native_most != 0 && !state.stepped_down {
        let refreshed = crate::mfg::effective_max_generated(state.native_most).clamp(1, 5);
        if refreshed != state.most {
            state.most = refreshed;
        }
    }
    let generated = if on { wanted.min(state.most.max(1)) } else { 0 };
    if on == state.on && generated == state.generated {
        return;
    }
    if on {
        crate::mfg::try_unlock_loaded_providers();
    }
    let try_set = |enable: bool, gen_count: u32| -> i32 {
        let mut options = abi::DlssgOptions::new(if enable { abi::DLSSG_ON } else { abi::DLSSG_OFF });
        options.num_frames_to_generate = gen_count.max(1);
        options.flags = abi::DLSSG_RETAIN_RESOURCES_WHEN_OFF;
        options.num_back_buffers = buffers();
        options.color_width = size[0];
        options.color_height = size[1];
        options.on_error_callback = Some(present_error);
        // SAFETY: filled options for viewport 0, on the presenting thread.
        unsafe { set_options(&viewport, &options) }
    };
    let was_on = state.on;
    let code = try_set(on, generated);
    tracing::info!(on, times = if on { generated + 1 } else { 1 }, code, result = abi::result_name(code), "Streamline: DLSS Frame Generation switched");
    if code == abi::RESULT_OK || code == abi::RESULT_WARN_OUT_OF_VRAM {
        if on && !was_on {
            crate::mfg::try_unlock_loaded_providers();
        }
        state.on = on;
        state.generated = generated;
        if on && !crate::mfg::gate_patched() {
            crate::mfg::try_unlock_loaded_providers();
            let unlocked = crate::mfg::effective_max_generated(state.native_most.max(1)).clamp(1, 5);
            if unlocked > state.most {
                state.most = unlocked;
                tracing::info!(most = state.most, "Streamline: DLSS Frame Generation: Ada MFG gate unlocked after provider load");
            }
        }
        if !on {
            FG_PER.store(1, Relaxed);
        }
        return;
    }
    if on && generated > 1 {
        let mut fallbacks = Vec::with_capacity(2);
        let native = state.native_most.clamp(1, 5);
        if generated > native {
            fallbacks.push(native);
        }
        let last = fallbacks.last().copied().unwrap_or(generated);
        if last > 1 {
            fallbacks.push(1);
        }
        for fallback in fallbacks {
            let code = try_set(true, fallback);
            tracing::warn!(
                requested_times = generated + 1,
                fallback_times = fallback + 1,
                code,
                result = abi::result_name(code),
                "Streamline: slDLSSGSetOptions stepped down generated frames"
            );
            if code == abi::RESULT_OK || code == abi::RESULT_WARN_OUT_OF_VRAM {
                state.on = true;
                state.generated = fallback;
                state.most = state.most.min(fallback);
                state.stepped_down = true;
                return;
            }
        }
    }
}

unsafe extern "C" fn present_error(error: *const i32) {
    // SAFETY: the error for the call.
    let code = unsafe { error.as_ref() }.copied().unwrap_or(0);
    once!(warn, hresult = format_args!("{:#x}", code as u32), "Streamline: DLSS Frame Generation: a present failed");
}

/// After the present: what DLSS-G says it showed, and the stuck / focus
/// recovery ([`Stuck`]).
pub(crate) fn after_present() {
    if !live() {
        return;
    }
    let Some(functions) = FUNCTIONS.get() else { return };
    let Some(get_state) = functions.dlssg_get_state else { return };
    let mut guard = STATE.lock().unwrap_or_else(|e| e.into_inner());
    let Some(fg) = guard.as_mut().filter(|s| s.on) else {
        // Off (a menu, a load, untagged frames): nothing to recover, and a
        // focus change seen meanwhile needs no re-arm (the next switch on
        // is a fresh one).
        held_stuck().was_focused = window_focused();
        return;
    };
    let mut state = abi::DlssgState::default();
    let viewport = abi::ViewportHandle::new(VIEWPORT_FG);
    // SAFETY: a structure to fill, no options.
    let code = unsafe { get_state(&viewport, &mut state, std::ptr::null()) };
    // A failing slDLSSGGetState still feeds the stuck recovery (as one frame
    // shown), rather than silently bypassing it (VODKA #205).
    let presented = if code == 0 { state.num_frames_actually_presented } else { 1 };
    if code == 0 {
        FG_PER.store(state.num_frames_actually_presented.max(1), Relaxed);
        SHOWN.fetch_add(u64::from(state.num_frames_actually_presented), Relaxed);
        let before = FG_STATUS.swap(state.status, Relaxed);
        if state.status != before {
            tracing::warn!(
                status = format_args!("{:#x}", state.status),
                "Streamline: DLSS Frame Generation status changed (0 ok, 1 output too small, 2 Reflex not seen, 4 HDR format, 8 constants invalid, 16 back buffer index not asked)"
            );
        }
    }
    let rearm = held_stuck().step(window_focused(), presented, std::time::Instant::now());
    let Some(why) = rearm else { return };
    let Some(set_options) = functions.dlssg_set_options else { return };
    // Off now; the next tagged present's `switch` sees `on != state.on` and
    // switches DLSS-G on again a frame later, so slDLSSGSetOptions is never
    // given twice on one frame (VODKA #227).
    let mut options = abi::DlssgOptions::new(abi::DLSSG_OFF);
    options.flags = abi::DLSSG_RETAIN_RESOURCES_WHEN_OFF;
    // SAFETY: filled options for viewport 0, on the presenting thread.
    let code = unsafe { set_options(&viewport, &options) };
    let ok = code == abi::RESULT_OK || code == abi::RESULT_WARN_OUT_OF_VRAM;
    if ok {
        fg.on = false;
        fg.generated = 0;
        fg.previous_sizes = None;
        FG_PER.store(1, Relaxed);
    }
    tracing::warn!(
        reason = why.name(),
        status = format_args!("{:#x}", state.status),
        presented,
        code,
        result = abi::result_name(code),
        "Streamline: DLSS Frame Generation {}",
        if ok { "re-armed (on again at the next tagged present)" } else { "re-arm refused" }
    );
}

/// Whether the foreground window is one of this process's (true where none
/// is reported, as DWM does around Alt-Tab and the secure desktop).
fn window_focused() -> bool {
    use windows::Win32::UI::WindowsAndMessaging::{GetForegroundWindow, GetWindowThreadProcessId};
    let mut pid = 0u32;
    // SAFETY: plain queries of the foreground window.
    unsafe {
        let window = GetForegroundWindow();
        window.is_invalid() || (GetWindowThreadProcessId(window, Some(&mut pid)) != 0 && pid == std::process::id())
    }
}

/// Presents in a row with DLSS-G on (and focused) that show one frame each
/// before it is switched off to be switched on again.
const STUCK_AFTER: u32 = 90;
/// Such re-arms before waiting [`STUCK_COOLDOWN`] for the next.
const STUCK_TRIES: u32 = 3;
/// After [`STUCK_TRIES`], the wait before re-arming again: 30 fps map and
/// pause screens, or transient SDK errors, otherwise leave DLSS-G stuck at
/// one frame a present until an Alt-Tab (VODKA #67 / #205).
const STUCK_COOLDOWN: std::time::Duration = std::time::Duration::from_secs(15);

/// Why DLSS-G is re-armed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Rearm {
    /// The window has focus again (DWM pauses DLSS-G pacing while it has not).
    FocusRegained,
    /// [`STUCK_AFTER`] presents showed one frame each.
    Stuck,
    /// [`STUCK_COOLDOWN`] passed since the last of [`STUCK_TRIES`].
    Cooldown,
}

impl Rearm {
    fn name(self) -> &'static str {
        match self {
            Rearm::FocusRegained => "window focus regained",
            Rearm::Stuck => "one frame shown a present for too long",
            Rearm::Cooldown => "cooldown elapsed after stuck re-arms",
        }
    }
}

/// The stuck DLSS-G recovery of VODKA's Streamline path (`4da4a90`,
/// `bc10254`): on, yet showing one frame a present for [`STUCK_AFTER`]
/// presents in a row while focused, it is re-armed, at most [`STUCK_TRIES`]
/// times, then again each [`STUCK_COOLDOWN`]; and re-armed when the window
/// regains focus.
struct Stuck {
    count: u32,
    tries: u32,
    last_retry: Option<std::time::Instant>,
    was_focused: bool,
}

impl Stuck {
    const fn new() -> Self {
        Stuck { count: 0, tries: 0, last_retry: None, was_focused: true }
    }

    /// One present with DLSS-G on, `presented` frames shown for it.
    fn step(&mut self, focused: bool, presented: u32, now: std::time::Instant) -> Option<Rearm> {
        let regained = focused && !self.was_focused;
        self.was_focused = focused;
        if regained {
            self.count = 0;
            self.tries = 0;
            self.last_retry = None;
            return Some(Rearm::FocusRegained);
        }
        if presented >= 2 {
            self.count = 0;
            self.tries = 0;
            self.last_retry = None;
            return None;
        }
        if !focused {
            // Never burn tries while DWM pauses the pacing.
            self.count = 0;
            return None;
        }
        if self.tries < STUCK_TRIES {
            self.count += 1;
            if self.count >= STUCK_AFTER {
                self.count = 0;
                self.tries += 1;
                self.last_retry = Some(now);
                return Some(Rearm::Stuck);
            }
            return None;
        }
        if self.last_retry.is_none_or(|t| now.saturating_duration_since(t) >= STUCK_COOLDOWN) {
            self.count = 0;
            self.tries = 0;
            self.last_retry = Some(now);
            return Some(Rearm::Cooldown);
        }
        None
    }
}

static STUCK: Mutex<Stuck> = Mutex::new(Stuck::new());

fn held_stuck() -> std::sync::MutexGuard<'static, Stuck> {
    STUCK.lock().unwrap_or_else(|e| e.into_inner())
}

/// Before the swap chain's buffers are made again: frame generation off
/// (asked on again at the next present), and a refused distortion field
/// may be tried again.
pub(crate) fn resizing() {
    if !live() {
        return;
    }
    let mut state = STATE.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(s) = state.as_mut() {
        if s.field.field_tagged
            && let Some(sl) = SL.get()
            && let Some(token) = frame_token(sl, index(s.last_frame))
        {
            // Of the old size: not left for the next frames.
            let viewport = abi::ViewportHandle::new(VIEWPORT_FG);
            let tag = abi::ResourceTag::new(
                std::ptr::null_mut(),
                abi::BUFFER_BIDIRECTIONAL_DISTORTION_FIELD,
                abi::VALID_UNTIL_PRESENT,
                abi::Extent::default(),
            );
            // SAFETY: one null tag.
            unsafe { (sl.set_tag_for_frame)(token, &viewport, &tag, 1, std::ptr::null_mut()) };
        }
        s.field = FieldState::default();
    }
    let Some(set_options) = FUNCTIONS.get().and_then(|f| f.dlssg_set_options) else { return };
    if let Some(s) = state.as_mut().filter(|s| s.on) {
        let options = abi::DlssgOptions::new(abi::DLSSG_OFF);
        let viewport = abi::ViewportHandle::new(VIEWPORT_FG);
        // SAFETY: filled options.
        unsafe { set_options(&viewport, &options) };
        s.on = false;
        s.generated = 0;
        s.previous_sizes = None;
        FG_PER.store(1, Relaxed);
    }
}

/// Frames shown for each of the title's, as DLSS-G last said (1: none
/// generated).
pub fn shown_per_frame() -> u32 {
    if live() { FG_PER.load(Relaxed) } else { 1 }
}

/// For the layer's menu: what Streamline does, or why it does not.
pub(crate) fn status() -> Option<String> {
    if !backend_streamline() {
        return None;
    }
    if let Some(why) = WHY_NOT.get() {
        return Some(format!("Streamline: {why}."));
    }
    if !live() {
        return Some("Streamline: not in (see the log).".to_owned());
    }
    let state = STATE.lock().unwrap_or_else(|e| e.into_inner());
    let mut said = match state.as_ref() {
        Some(s) if s.on => {
            let hud = if s.hudless_tagged { ", HUD-less" } else { "" };
            format!("DLSS-G through Streamline: {}x (shown {}x{hud}).", s.generated + 1, FG_PER.load(Relaxed))
        }
        _ => "DLSS-G through Streamline: off (on at the next frame with the upscaler's inputs).".to_owned(),
    };
    drop(state);
    if let Some(note) = crate::mfg::status_note() {
        said.push(' ');
        said.push_str(&note);
    }
    Some(said)
}

/// A line for the frame-rate report.
#[allow(dead_code)]
pub(crate) fn line(frames: f64) {
    if !live() {
        return;
    }
    let presents = PRESENTS.swap(0, Relaxed);
    if presents == 0 {
        return;
    }
    tracing::debug!(
        "  Streamline frame generation: {presents} presents ({:.2} per title frame), {} tagged, {} without inputs, {} frames shown by DLSS-G, status {:#x}",
        presents as f64 / frames.max(1.0),
        TAGGED.swap(0, Relaxed),
        UNTAGGED.swap(0, Relaxed),
        SHOWN.swap(0, Relaxed),
        FG_STATUS.load(Relaxed),
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn backend_variable_asks_streamline_only_by_its_names() {
        let asks = |v: &str| asks_streamline(Some(std::ffi::OsStr::new(v)));
        assert!(asks("streamline"));
        assert!(asks("sl"));
        assert!(asks("SL"));
        assert!(asks(" Streamline\r"));
        assert!(!asks_streamline(None), "unset");
        for v in ["ngx", "NGX", "", "streamlin", "1"] {
            assert!(!asks(v), "{v:?}");
        }
    }

    #[test]
    fn plugin_search_paths_includes_distinct_dlss_folder_second() {
        let sl = Path::new(r"C:\Larp\bin\streamline");
        let dlss = Path::new(r"C:\Larp\bin\dlss");
        // `nvngx_latewarp.dll` beside the DLSS models: no third folder.
        let paths = plugin_search_paths(sl, &[Some(dlss), Some(dlss)]);
        assert_eq!(paths.len(), 2);
        assert!(same_path(&paths[0], sl));
        assert!(same_path(&paths[1], dlss));
        // Elsewhere (`LARP_LATEWARP_PATH`, NVIDIA's downloads): after them.
        let latewarp = Path::new(r"D:\latewarp");
        let paths = plugin_search_paths(sl, &[Some(dlss), Some(latewarp)]);
        assert_eq!(paths.len(), 3);
        assert!(same_path(&paths[2], latewarp));
        assert_eq!(plugin_search_paths(sl, &[None, Some(latewarp)]).len(), 2);
    }

    #[test]
    fn a_field_no_frame_renews_is_cleared_once() {
        let mut field = FieldState::default();
        // Never warped: Streamline hears nothing of a field.
        assert_eq!(field.tag(false), FieldTag::Leave);
        // Warped frames, then one without a field.
        for _ in 0..3 {
            assert_eq!(field.tag(true), FieldTag::Set);
            field.sent(FieldTag::Set, true);
        }
        assert_eq!(field.tag(false), FieldTag::Clear);
        // A null tag that did not go through is sent again.
        field.sent(FieldTag::Clear, false);
        assert_eq!(field.tag(false), FieldTag::Clear);
        field.sent(FieldTag::Clear, true);
        assert_eq!(field.tag(false), FieldTag::Leave);
        assert_eq!(field, FieldState::default(), "clearing refuses nothing");
    }

    #[test]
    fn a_refused_field_is_cleared_and_stays_refused_until_a_resize() {
        // STATE's, as `resizing` resets it (no Streamline in unit tests).
        let mut field = FieldState::default();
        field.sent(field.tag(true), false);
        assert!(field.field_refused);
        // Streamline may have kept it all the same.
        assert_eq!(field.tag(false), FieldTag::Clear);
        field.sent(FieldTag::Clear, true);
        assert_eq!(field, FieldState { field_tagged: false, field_refused: true });
        // Later frames without a field do not lift it.
        field.sent(field.tag(false), true);
        assert!(field.field_refused);
        field = FieldState::default();
        assert_eq!(field.tag(false), FieldTag::Leave);
        assert!(!field.field_refused);
    }

    #[test]
    fn stuck_dlssg_rearms_after_90_single_frame_presents_then_after_cooldown() {
        let t0 = std::time::Instant::now();
        let mut s = Stuck::new();
        for tries in 1..=STUCK_TRIES {
            for _ in 1..STUCK_AFTER {
                assert_eq!(s.step(true, 1, t0), None);
            }
            assert_eq!(s.step(true, 1, t0), Some(Rearm::Stuck), "try {tries}");
        }
        // Tries spent: nothing until the cooldown has passed (the 30 fps map).
        for _ in 0..STUCK_AFTER * 2 {
            assert_eq!(s.step(true, 1, t0 + STUCK_COOLDOWN / 2), None);
        }
        assert_eq!(s.step(true, 1, t0 + STUCK_COOLDOWN), Some(Rearm::Cooldown));
        // Re-armed with fresh tries.
        for _ in 1..STUCK_AFTER {
            assert_eq!(s.step(true, 0, t0 + STUCK_COOLDOWN), None);
        }
        assert_eq!(s.step(true, 0, t0 + STUCK_COOLDOWN), Some(Rearm::Stuck));
    }

    #[test]
    fn stuck_dlssg_counter_resets_on_generated_frames_and_ignores_unfocused_presents() {
        let t0 = std::time::Instant::now();
        let mut s = Stuck::new();
        for _ in 1..STUCK_AFTER {
            assert_eq!(s.step(true, 1, t0), None);
        }
        assert_eq!(s.step(true, 3, t0), None, "3x shown: healthy");
        for _ in 1..STUCK_AFTER {
            assert_eq!(s.step(true, 1, t0), None);
        }
        // Unfocused (Alt-Tab): DWM pauses pacing, never a try burnt.
        for _ in 0..STUCK_AFTER * 3 {
            assert_eq!(s.step(false, 1, t0), None);
        }
        assert_eq!(s.tries, 0);
        // Focus back: re-armed at once.
        assert_eq!(s.step(true, 1, t0), Some(Rearm::FocusRegained));
        assert_eq!(s.step(true, 1, t0), None);
    }

    #[test]
    fn plugin_search_paths_deduplicates_same_folder_and_omits_none() {
        let sl = Path::new(r"C:\Larp\bin\streamline");
        let sl_variant = Path::new(r"c:/larp/bin/streamline/");
        assert_eq!(plugin_search_paths(sl, &[Some(sl_variant)]).len(), 1);
        assert_eq!(plugin_search_paths(sl, &[None, None]).len(), 1);
    }
}
