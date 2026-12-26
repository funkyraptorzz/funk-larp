//! Skodar's way of DLSS frame generation: through Streamline's own DXGI proxy swap chain and proxy device queue, with frame based
//! resource tagging. The host still draws on the native queue behind Streamline's proxy of the device, and holds a proxy of the swap
//! chain factory that makes the window's buffers on Streamline's queue. Each drawn frame is copied into our own depth and motion vector
//! textures, which are tagged at present, and the driver shows the generated frames on the proxy swap chain. Reflex and its markers
//! come from the same Streamline session.

use std::ffi::{CStr, c_void};
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering::Relaxed};
use std::sync::{Mutex, OnceLock, PoisonError};

use windows::Win32::Graphics::Direct3D12::*;
use windows::Win32::Graphics::Dxgi::IDXGIFactory2;
use windows::core::Interface;

use super::abi;
use super::apart::{self, Apart};
use super::camera::Camera;
use super::copies::{self, INPUT_STATE, Placed};
use super::needs::Needs;
use super::{Scene, VIEW};

const INTERPOSER: &str = "sl.interposer.dll";
struct Sl {
    init: abi::SlInit,
    set_device: abi::SlSetD3DDevice,
    function: abi::SlGetFeatureFunction,
    token: abi::SlGetNewFrameToken,
    constants: abi::SlSetConstants,
    tag: abi::SlSetTagForFrame,
    upgrade: abi::SlUpgradeInterface,
    get_native: abi::SlGetNativeInterface,
    needs: Option<Needs>,
}

struct Functions {
    dlssg_set_options: abi::SlDlssgSetOptions,
    dlssg_get_state: abi::SlDlssgGetState,
    reflex_set_options: abi::SlReflexSetOptions,
    reflex_sleep: abi::SlReflexSleep,
    pcl_set_marker: abi::SlPclSetMarker,
    /// (Only for the numbers of [`super::delay`].)
    reflex_get_state: Option<abi::SlReflexGetState>,
}

struct Proxies {
    _device: ID3D12Device,
    queue: ID3D12CommandQueue,
}
// SAFETY: D3D12 objects are free-threaded.
unsafe impl Send for Proxies {}
unsafe impl Sync for Proxies {}

static SL: OnceLock<Sl> = OnceLock::new();
static FUNCTIONS: OnceLock<Functions> = OnceLock::new();
static PROXIES: OnceLock<Proxies> = OnceLock::new();
static DEVICE: OnceLock<ID3D12Device> = OnceLock::new();
/// Why Skodar's frame generation is not there; set once.
static MISSING: OnceLock<String> = OnceLock::new();
/// The window's swap chain was made through Streamline's factory proxy.
static SWAP_CHAIN_PROXIED: AtomicBool = AtomicBool::new(false);
static REFLEX_MODE: AtomicU32 = AtomicU32::new(0);
static SHOWN: AtomicU32 = AtomicU32::new(0);
static STATUS: AtomicU32 = AtomicU32::new(0);
static PRESENTS_ON: AtomicU64 = AtomicU64::new(0);

struct Given {
    on: bool,
    count: u32,
    /// What the options say of the interface apart (the picture's format; 0: nothing), and the frames in a row that came with it.
    apart: u32,
    row: apart::Row,
    refused: u32,
}

static GIVEN: Mutex<Given> = Mutex::new(Given { on: false, count: 0, apart: 0, row: apart::Row::NONE, refused: 0 });

fn given() -> std::sync::MutexGuard<'static, Given> {
    GIVEN.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The last sizes (render, motion vectors, back buffer) with which a frame was tagged; a change starts anew.
static SIZES: Mutex<Option<[[u32; 2]; 3]>> = Mutex::new(None);
static MOST: AtomicU32 = AtomicU32::new(1);

fn once_warn(key: &'static str, message: impl FnOnce() -> String) {
    static SAID: Mutex<Vec<&'static str>> = Mutex::new(Vec::new());
    let first = {
        let mut said = SAID.lock().unwrap_or_else(PoisonError::into_inner);
        if said.contains(&key) {
            false
        } else {
            said.push(key);
            true
        }
    };
    if first {
        tracing::warn!("Skodar: {}", message());
    }
}

/// Starts Streamline for Skodar's frame generation and Reflex. Before there is a device.
pub(super) fn start(program: &Path, reflex: u32) {
    REFLEX_MODE.store(reflex, Relaxed);
    if let Err(why) = load(program) {
        tracing::warn!("Skodar: {why}; its frame generation and Reflex are off for this run");
        let _ = MISSING.set(why);
    }
}

fn load(program: &Path) -> Result<(), String> {
    use windows_sys::Win32::System::LibraryLoader::{GetProcAddress, LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR, LOAD_LIBRARY_SEARCH_SYSTEM32, LoadLibraryExW};
    let folder = std::path::absolute(program.join("streamline")).map_err(|e| e.to_string())?;
    let file = folder.join(INTERPOSER);
    if !file.is_file() {
        return Err(format!("there is no {}", file.display()));
    }
    // SAFETY: a whole path; its own folder and the system's are looked in for what it needs, and no others.
    let library = unsafe { LoadLibraryExW(super::wide(&file).as_ptr(), std::ptr::null_mut(), LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR | LOAD_LIBRARY_SEARCH_SYSTEM32) };
    if library.is_null() {
        return Err(format!("{}: {}", file.display(), std::io::Error::last_os_error()));
    }
    // SAFETY: a library that stays, and whole names.
    let find = |name: &CStr| unsafe { GetProcAddress(library, name.as_ptr().cast()) }.map(|f| f as usize).ok_or_else(|| format!("{INTERPOSER} has no {}", name.to_string_lossy()));
    // SAFETY: the library's functions, with the signatures of its headers.
    let sl = unsafe {
        Sl {
            init: std::mem::transmute::<usize, abi::SlInit>(find(c"slInit")?),
            set_device: std::mem::transmute::<usize, abi::SlSetD3DDevice>(find(c"slSetD3DDevice")?),
            function: std::mem::transmute::<usize, abi::SlGetFeatureFunction>(find(c"slGetFeatureFunction")?),
            token: std::mem::transmute::<usize, abi::SlGetNewFrameToken>(find(c"slGetNewFrameToken")?),
            constants: std::mem::transmute::<usize, abi::SlSetConstants>(find(c"slSetConstants")?),
            tag: std::mem::transmute::<usize, abi::SlSetTagForFrame>(find(c"slSetTagForFrame")?),
            upgrade: std::mem::transmute::<usize, abi::SlUpgradeInterface>(find(c"slUpgradeInterface")?),
            get_native: std::mem::transmute::<usize, abi::SlGetNativeInterface>(find(c"slGetNativeInterface")?),
            needs: Needs::of(find),
        }
    };
    let features = [abi::FEATURE_DLSS_G, abi::FEATURE_REFLEX, abi::FEATURE_PCL];
    let dlss = std::path::absolute(program.join("dlss")).map_err(|e| e.to_string())?;
    let folders = [super::wide(&folder), super::wide(&dlss)];
    let paths = [folders[0].as_ptr(), folders[1].as_ptr()];
    let preferences = abi::Preferences {
        base: abi::BaseStructure::new(abi::PREFERENCES, 1),
        show_console: false,
        log_level: abi::LOG_DEFAULT,
        paths_to_plugins: paths.as_ptr(),
        num_paths_to_plugins: paths.len() as u32,
        path_to_logs_and_data: std::ptr::null(),
        allocate_callback: std::ptr::null(),
        release_callback: std::ptr::null(),
        log_message_callback: Some(super::said),
        flags: abi::DISABLE_CL_STATE_TRACKING | abi::DISABLE_DEBUG_TEXT | abi::USE_MANUAL_HOOKING | abi::USE_DXGI_FACTORY_PROXY | abi::USE_FRAME_BASED_RESOURCE_TAGGING,
        features_to_load: features.as_ptr(),
        num_features_to_load: features.len() as u32,
        application_id: 0,
        engine: abi::ENGINE_CUSTOM,
        engine_version: c"1.0".as_ptr(),
        project_id: c"0b6c8f0e-6f0f-4c39-8f5e-6a4b7f1d2c93".as_ptr(),
        render_api: abi::RENDER_API_D3D12,
    };
    // SAFETY: filled preferences, which the library copies what it keeps of; library paths live for the call.
    let code = unsafe { (sl.init)(&preferences, abi::SDK_VERSION) };
    if code != abi::RESULT_OK {
        return Err(format!("slInit failed: {} ({code})", abi::result_name(code)));
    }
    let _ = SL.set(sl);
    Ok(())
}

/// The host device is made: Streamline is given it, the feature functions are fetched, and the graphics queue is made through
/// Streamline's proxy of the device. The native queue is returned for all the host's graphics work, or None to make it as before.
pub(super) fn device_made(device: &ID3D12Device) -> Option<ID3D12CommandQueue> {
    if MISSING.get().is_some() {
        return None;
    }
    let sl = SL.get()?;
    let failed = |why: String| -> Option<ID3D12CommandQueue> {
        tracing::warn!("Skodar: {why}; its frame generation is off for this run");
        let _ = MISSING.set(why);
        None
    };
    // SAFETY: the library's function, and a device that lives as long as the program.
    let code = unsafe { (sl.set_device)(device.as_raw()) };
    if code != abi::RESULT_OK {
        return failed(format!("Streamline does not take the card: {} ({code})", abi::result_name(code)));
    }
    // SAFETY: a plain question.
    let card = unsafe { device.GetAdapterLuid() };
    // (It tells the player why. Whether they are there is seen by their functions.)
    let unmet = sl.needs.and_then(|needs| needs.met(card, abi::FEATURE_DLSS_G).and_then(|()| needs.met(card, abi::FEATURE_REFLEX)).err());
    let functions = (|| -> Result<Functions, String> {
        let find = |feature: u32, name: &CStr| -> Result<*mut c_void, String> {
            let mut f = std::ptr::null_mut();
            // SAFETY: the library's function, and an open name.
            let code = unsafe { (sl.function)(feature, name.as_ptr(), &mut f) };
            if code != abi::RESULT_OK || f.is_null() {
                Err(format!("there is no {} ({}, {code})", name.to_string_lossy(), abi::result_name(code)))
            } else {
                Ok(f)
            }
        };
        // SAFETY: each export has the signature of its name in Streamline's headers.
        Ok(unsafe {
            Functions {
                dlssg_set_options: std::mem::transmute::<*mut c_void, abi::SlDlssgSetOptions>(find(abi::FEATURE_DLSS_G, c"slDLSSGSetOptions")?),
                dlssg_get_state: std::mem::transmute::<*mut c_void, abi::SlDlssgGetState>(find(abi::FEATURE_DLSS_G, c"slDLSSGGetState")?),
                reflex_set_options: std::mem::transmute::<*mut c_void, abi::SlReflexSetOptions>(find(abi::FEATURE_REFLEX, c"slReflexSetOptions")?),
                reflex_sleep: std::mem::transmute::<*mut c_void, abi::SlReflexSleep>(find(abi::FEATURE_REFLEX, c"slReflexSleep")?),
                pcl_set_marker: std::mem::transmute::<*mut c_void, abi::SlPclSetMarker>(find(abi::FEATURE_PCL, c"slPCLSetMarker")?),
                reflex_get_state: find(abi::FEATURE_REFLEX, c"slReflexGetState").ok().map(|f| std::mem::transmute::<*mut c_void, abi::SlReflexGetState>(f)),
            }
        })
    })();
    let functions = match functions {
        Ok(f) => f,
        Err(why) => return failed(unmet.unwrap_or(why)),
    };
    let reflex = super::reflex(REFLEX_MODE.load(Relaxed));
    // SAFETY: filled options.
    let code = unsafe { (functions.reflex_set_options)(&reflex) };
    if code != abi::RESULT_OK {
        return failed(format!("Reflex does not start: {} ({code})", abi::result_name(code)));
    }
    let proxy_device = {
        let mut raw = device.as_raw();
        // SAFETY: Streamline upgrades the device interface to its proxy, with its own reference.
        let code = unsafe { (sl.upgrade)(&mut raw) };
        if code != abi::RESULT_OK || raw.is_null() {
            return failed(format!("the device was not upgraded: {} ({code})", abi::result_name(code)));
        }
        // SAFETY: the proxy's reference, now ours.
        unsafe { ID3D12Device::from_raw(raw) }
    };
    let desc = D3D12_COMMAND_QUEUE_DESC { Type: D3D12_COMMAND_LIST_TYPE_DIRECT, ..Default::default() };
    // SAFETY: a plain queue on our proxy device.
    let proxy_queue: ID3D12CommandQueue = match unsafe { proxy_device.CreateCommandQueue(&desc) } {
        Ok(q) => q,
        Err(e) => return failed(format!("the proxy graphics queue was not made: {e}")),
    };
    let mut behind: *mut c_void = std::ptr::null_mut();
    // SAFETY: the proxy queue gives its native queue, and adds a reference for us.
    let code = unsafe { (sl.get_native)(proxy_queue.as_raw(), &mut behind) };
    if code != abi::RESULT_OK || behind.is_null() {
        return failed(format!("the proxy graphics queue has no native queue: {} ({code})", abi::result_name(code)));
    }
    // SAFETY: the reference added by slGetNativeInterface.
    let native: ID3D12CommandQueue = unsafe { ID3D12CommandQueue::from_raw(behind) };
    let _ = DEVICE.set(device.clone());
    let _ = FUNCTIONS.set(functions);
    let _ = PROXIES.set(Proxies { _device: proxy_device, queue: proxy_queue });
    tracing::info!(
        "Skodar: Streamline's proxy device and queue are made; Reflex{}, frame generation through its swap chain",
        if REFLEX_MODE.load(Relaxed) == 2 { " with boost" } else { "" }
    );
    Some(native)
}

/// For the swap chain: Streamline's proxy of `factory` and the proxy queue to make it on; None to make it as before.
pub(super) fn swap_chain_factory(factory: &IDXGIFactory2) -> Option<(IDXGIFactory2, ID3D12CommandQueue)> {
    if MISSING.get().is_some() {
        return None;
    }
    let sl = SL.get()?;
    FUNCTIONS.get()?;
    let proxies = PROXIES.get()?;
    let mut raw = factory.as_raw();
    // SAFETY: as for the device: a new proxy with its own reference.
    let code = unsafe { (sl.upgrade)(&mut raw) };
    if code != abi::RESULT_OK || raw.is_null() || raw == factory.as_raw() {
        let why = format!("the DXGI factory was not upgraded: {} ({code})", abi::result_name(code));
        swap_chain_failed(why);
        return None;
    }
    // SAFETY: the proxy's reference, now ours.
    Some((unsafe { IDXGIFactory2::from_raw(raw) }, proxies.queue.clone()))
}

fn swap_chain_failed(why: String) {
    tracing::warn!("Skodar: {why}; its frame generation is off for this run");
    let _ = MISSING.set(why);
}

/// The window's swap chain was made through the factory proxy (or not).
pub(super) fn swap_chain_made(proxied: bool, error: Option<&windows::core::Error>) {
    SWAP_CHAIN_PROXIED.store(proxied, Relaxed);
    if proxied {
        tracing::info!("Skodar: the swap chain is Streamline's proxy; its frame generation can run on the host's presents");
    } else {
        let why = format!(
            "the swap chain could not be made through Streamline's proxy ({})",
            error.map(|e| e.to_string()).unwrap_or_else(|| "the factory was not upgraded".into())
        );
        swap_chain_failed(why);
    }
}

/// Streamline's frame generation has its functions, and the swap chain its proxy.
pub(super) fn ready() -> bool {
    FUNCTIONS.get().is_some() && SWAP_CHAIN_PROXIED.load(Relaxed)
}

/// Why its frame generation is not there.
pub(super) fn missing() -> Option<&'static str> {
    MISSING.get().map(String::as_str)
}

pub(super) fn reflex_ready() -> bool {
    FUNCTIONS.get().is_some()
}

pub(super) fn reflex_options() -> Option<abi::SlReflexSetOptions> {
    FUNCTIONS.get().map(|functions| functions.reflex_set_options)
}

pub(super) fn reflex_measured() -> Option<abi::SlReflexGetState> {
    FUNCTIONS.get()?.reflex_get_state
}

fn token(n: u64) -> Option<*mut abi::FrameToken> {
    let sl = SL.get()?;
    let mut token = std::ptr::null_mut();
    let index = (n as u32).max(1);
    // SAFETY: the library's function, with places that live for the call.
    let code = unsafe { (sl.token)(&mut token, &index) };
    (code == abi::RESULT_OK && !token.is_null()).then_some(token)
}

/// Reflex's sleep for frame `n`.
pub(super) fn reflex_sleep(n: u64) {
    let Some(functions) = FUNCTIONS.get() else { return };
    let Some(token) = token(n) else { return };
    // SAFETY: an open frame token of ours.
    unsafe { (functions.reflex_sleep)(token) };
}

/// A Reflex marker for frame `n` at `place`.
pub(super) fn reflex_marker(n: u64, place: u32) {
    let Some(functions) = FUNCTIONS.get() else { return };
    let Some(token) = token(n) else { return };
    // SAFETY: an open frame token of ours.
    unsafe { (functions.pcl_set_marker)(place, token) };
}

/// Copies the frame's depth and motion vectors into our own textures in `list`, for the present of the drawn frame. `false`: it did not.
pub(super) fn describe(list: &ID3D12GraphicsCommandList7, depth: &ID3D12Resource, motion: &ID3D12Resource, scene: &Scene, camera: Option<Camera>) -> bool {
    let Some(device) = DEVICE.get().filter(|_| ready()) else { return false };
    let n = super::drawn();
    if n == 0 {
        return false;
    }
    if let Err(why) = copies::keep(device, n, list, depth, motion, scene, camera) {
        once_warn("no copies", || format!("no copies of depth and motion vectors: {why}; frame generation is off"));
        return false;
    }
    super::numbers::described(n);
    true
}

const IDENTITY: abi::Float4x4 = [[1.0, 0.0, 0.0, 0.0], [0.0, 1.0, 0.0, 0.0], [0.0, 0.0, 1.0, 0.0], [0.0, 0.0, 0.0, 1.0]];

fn projection(near: f32, far: f32, fov_y: f32, aspect: f32, inverted: bool) -> abi::Float4x4 {
    if far.is_nan() || !(near > 0.0 && near.is_finite() && fov_y > 0.0 && fov_y < std::f32::consts::PI && aspect > 0.0) {
        return IDENTITY;
    }
    let y = 1.0 / (fov_y * 0.5).tan();
    let x = y / aspect;
    let infinite = !far.is_finite() || far > 1e30 || far <= near;
    let (a, b) = match (infinite, inverted) {
        (false, false) => (far / (far - near), -near * far / (far - near)),
        (false, true) => (near / (near - far), far * near / (far - near)),
        (true, false) => (1.0, -near),
        (true, true) => (0.0, near),
    };
    [[x, 0.0, 0.0, 0.0], [0.0, y, 0.0, 0.0], [0.0, 0.0, a, 1.0], [0.0, 0.0, b, 0.0]]
}

fn unprojection(m: &abi::Float4x4) -> abi::Float4x4 {
    let (x, y, a, b) = (m[0][0], m[1][1], m[2][2], m[3][2]);
    if x == 0.0 || y == 0.0 || b == 0.0 {
        return IDENTITY;
    }
    [[1.0 / x, 0.0, 0.0, 0.0], [0.0, 1.0 / y, 0.0, 0.0], [0.0, 0.0, 0.0, 1.0 / b], [0.0, 0.0, 1.0, -a / b]]
}

fn constants(f: &Placed) -> abi::Constants {
    let scale = |i: usize| {
        let s = if f.vectors_scale[i] == 0.0 { f.vectors_size[i] as f32 } else { f.vectors_scale[i] };
        s / f.vectors_size[i].max(1) as f32
    };
    let (near, far) = (f.planes[0].min(f.planes[1]), f.planes[0].max(f.planes[1]));
    let aspect = f.render[0].max(1) as f32 / f.render[1].max(1) as f32;
    let to_clip = projection(near, far, f.fov, aspect, f.depth_inverted);
    let mut constants = abi::Constants {
        base: abi::BaseStructure::new(abi::CONSTANTS, 2),
        camera_view_to_clip: to_clip,
        clip_to_camera_view: unprojection(&to_clip),
        clip_to_lens_clip: IDENTITY,
        clip_to_prev_clip: IDENTITY,
        prev_clip_to_clip: IDENTITY,
        jitter_offset: f.jitter,
        mvec_scale: [scale(0), scale(1)],
        camera_pinhole_offset: [0.0, 0.0],
        camera_pos: [0.0, 0.0, 0.0],
        camera_up: [0.0, 1.0, 0.0],
        camera_right: [1.0, 0.0, 0.0],
        camera_fwd: [0.0, 0.0, 1.0],
        camera_near: near,
        camera_far: far,
        camera_fov: f.fov,
        camera_aspect_ratio: aspect,
        motion_vectors_invalid_value: 0.0,
        depth_inverted: abi::boolean(f.depth_inverted),
        camera_motion_included: abi::TRUE,
        motion_vectors_3d: abi::FALSE,
        reset: abi::boolean(f.reset),
        orthographic_projection: abi::FALSE,
        motion_vectors_dilated: abi::FALSE,
        motion_vectors_jittered: abi::boolean(f.vectors_jittered),
        min_relative_linear_depth_object_separation: 40.0,
    };
    super::seen_by(f.camera, &mut constants);
    constants
}

unsafe extern "C" fn present_error(error: *const i32) {
    // SAFETY: the error for the call.
    let code = unsafe { error.as_ref() }.copied().unwrap_or(0);
    once_warn("present failed", || format!("a present failed ({:#x})", code as u32));
}

/// Before the host presents frame `number` of `size` through Streamline's proxy swap chain: tags the frame's copies, gives its
/// constants, and switches frame generation on or off for `count` frames between the engine's (0 off). True if frames are generated. `both`: the
/// picture and the interface apart, if there are both.
pub(super) fn present(number: u64, described: bool, size: [u32; 2], buffers: u32, count: u32, both: Option<&Apart>) -> bool {
    if !ready() {
        return false;
    }
    let (Some(sl), Some(functions)) = (SL.get(), FUNCTIONS.get()) else { return false };
    let scene = copies::of(number, described);
    if described && scene.is_none() {
        once_warn("no scene", || "a frame came to its present without copies; it is presented as it is".into());
    }
    let Some(token) = token(number) else {
        once_warn("no token", || "Streamline gave no frame token; frames are presented as they are".into());
        return false;
    };
    let mut given = given();
    let frame = scene.filter(|f| {
        let copies = copies::sizes(f);
        let ok = copies::fit(f.jitter, f.vectors_scale, f.planes, [f.render, f.vectors_size], copies);
        if !ok {
            once_warn("unfit", || format!("a frame is not fit for Streamline: render {:?}, motion {:?}, copies {copies:?}, jitter {:?}, scale {:?}, planes {:?}; it is presented as it is", f.render, f.vectors_size, f.jitter, f.vectors_scale, f.planes));
        }
        ok
    });
    let (mut taken, mut format) = (false, 0);
    if let Some(f) = &frame {
        let sizes = [f.render, f.vectors_size, size];
        let mut constants = constants(f);
        let mut last = SIZES.lock().unwrap_or_else(PoisonError::into_inner);
        if last.as_ref() != Some(&sizes) {
            constants.reset = abi::TRUE;
        }
        let mut depth = abi::Resource::texture(f.depth.as_raw(), INPUT_STATE.0 as u32);
        let mut motion = abi::Resource::texture(f.vectors.as_raw(), INPUT_STATE.0 as u32);
        let depth_extent = abi::Extent::sized(f.render);
        let vector_extent = abi::Extent::sized(f.vectors_size);
        let tags = [
            abi::ResourceTag::new(&mut depth, abi::BUFFER_DEPTH, abi::VALID_UNTIL_PRESENT, depth_extent),
            abi::ResourceTag::new(&mut motion, abi::BUFFER_MOTION_VECTORS, abi::VALID_UNTIL_PRESENT, vector_extent),
        ];
        // SAFETY: the library's functions, with structures and resources that live for the calls and until the present.
        let set = unsafe { (sl.constants)(&constants, token, &VIEW) };
        let tagged = unsafe { (sl.tag)(token, &VIEW, tags.as_ptr(), tags.len() as u32, std::ptr::null_mut()) };
        if set != abi::RESULT_OK || tagged != abi::RESULT_OK {
            once_warn("tag failed", || format!("its camera or textures were not taken ({} {} / {} {})", set, abi::result_name(set), tagged, abi::result_name(tagged)));
        } else {
            // (Without both the window's buffer is the picture, and there are no pictures of another frame's: empty tags.)
            format = apart::give(sl.tag, token, both, size);
            taken = true;
        }
        *last = taken.then_some(sizes);
    }
    if !taken && given.on {
        // The previous frame's tags no longer hold what they did.
        let empty = [
            abi::ResourceTag::new(std::ptr::null_mut(), abi::BUFFER_DEPTH, abi::VALID_UNTIL_PRESENT, abi::Extent::sized(size)),
            abi::ResourceTag::new(std::ptr::null_mut(), abi::BUFFER_MOTION_VECTORS, abi::VALID_UNTIL_PRESENT, abi::Extent::sized(size)),
            abi::ResourceTag::new(std::ptr::null_mut(), abi::BUFFER_HUDLESS_COLOR, abi::VALID_UNTIL_PRESENT, abi::Extent::sized(size)),
            abi::ResourceTag::new(std::ptr::null_mut(), abi::BUFFER_UI_COLOR_AND_ALPHA, abi::VALID_UNTIL_PRESENT, abi::Extent::sized(size)),
        ];
        // SAFETY: the library's function, with structures that live for the call.
        unsafe { (sl.tag)(token, &VIEW, empty.as_ptr(), empty.len() as u32, std::ptr::null_mut()) };
    }
    // (A frame it did not take has none between: it would make them of another frame's textures.)
    let on = taken && count > 0 && given.refused < super::TRIES;
    let wanted = count.max(1);
    let apart = given.row.next(if on { format } else { 0 });
    if on != given.on || (on && (given.count, given.apart) != (wanted, apart)) {
        let mut options = abi::DlssgOptions::new(if on { abi::DLSSG_ON } else { abi::DLSSG_OFF });
        options.num_frames_to_generate = wanted;
        options.flags = abi::DLSSG_RETAIN_RESOURCES_WHEN_OFF;
        options.num_back_buffers = buffers;
        (options.color_width, options.color_height) = (size[0], size[1]);
        options.on_error_callback = Some(present_error);
        if on {
            super::unlock::open();
            let mut state = abi::DlssgState::default();
            // SAFETY: a structure to fill, with the options it reads.
            let code = unsafe { (functions.dlssg_get_state)(&VIEW, &mut state, &options) };
            let says = if code == abi::RESULT_OK { state.num_frames_to_generate_max.max(1) } else { 1 };
            // (What makes them may be there only since it was asked.)
            let most = super::unlock::open().unwrap_or(0).max(says);
            MOST.store(most, Relaxed);
            // (Where several between two were refused, one may be taken.)
            options.num_frames_to_generate = if given.refused == 0 { wanted.min(most) } else { 1 };
        }
        let (code, laid) = apart::ask(apart, |apart| {
            apart::tell(&mut options, apart);
            // SAFETY: filled options for the viewport, on the presenting thread.
            unsafe { (functions.dlssg_set_options)(&VIEW, &options) }
        });
        tracing::info!(
            on,
            interface_apart = laid != 0,
            generated_each = if on { options.num_frames_to_generate } else { 0 },
            code,
            result = abi::result_name(code),
            "Skodar: Streamline frame generation switched"
        );
        if code == abi::RESULT_OK || code == abi::RESULT_WARN_OUT_OF_VRAM {
            given.on = on;
            given.count = wanted;
            given.apart = apart;
            if !on {
                SHOWN.store(0, Relaxed);
            }
        } else {
            given.refused += 1;
            if given.refused == super::TRIES {
                let _ = MISSING.set(format!("NVIDIA's library refuses frame generation ({}, {code})", abi::result_name(code)));
            }
        }
    }
    if given.on {
        PRESENTS_ON.fetch_add(1, Relaxed);
    }
    given.on
}

/// After the host's present through Streamline's proxy swap chain: what the driver showed for it, and a change of its status.
pub(super) fn presented() {
    if !ready() || !given().on {
        super::showed(0);
        return;
    }
    let Some(functions) = FUNCTIONS.get() else { return };
    let mut state = abi::DlssgState::default();
    // SAFETY: a structure to fill, no options.
    let code = unsafe { (functions.dlssg_get_state)(&VIEW, &mut state, std::ptr::null()) };
    if code != abi::RESULT_OK {
        return;
    }
    SHOWN.store(state.num_frames_actually_presented, Relaxed);
    super::showed(state.num_frames_actually_presented.max(1));
    if state.num_frames_to_generate_max > 0 {
        MOST.store(state.num_frames_to_generate_max, Relaxed);
    }
    let before = STATUS.swap(state.status, Relaxed);
    if state.status != before {
        tracing::warn!(
            status = format_args!("{:#x}", state.status),
            "Skodar: frame generation status changed (0 fine, 1 picture too small, 2 Reflex not seen, 4 HDR format, 8 constants not valid, 16 back buffer index not asked)"
        );
    }
}

/// The window's buffers are about to be made again: frame generation is off until the next present that tags a frame.
pub(super) fn resizing() {
    *SIZES.lock().unwrap_or_else(PoisonError::into_inner) = None;
    if !ready() {
        return;
    }
    let Some(functions) = FUNCTIONS.get() else { return };
    let mut given = given();
    if given.on {
        let options = abi::DlssgOptions::new(abi::DLSSG_OFF);
        // SAFETY: filled options.
        unsafe { (functions.dlssg_set_options)(&VIEW, &options) };
        given.on = false;
        given.count = 0;
        SHOWN.store(0, Relaxed);
    }
    (given.apart, given.row) = (0, apart::Row::NONE);
}
