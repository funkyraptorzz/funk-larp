//! Intel's XeSS frame generation (`frame_generator=xess`), from Intel's own `libxess_fg.dll` and `libxell.dll` in the folder `xess` beside the program.
//!
//! It is a swap chain: the window's buffers are Intel's ([`window`]), and with each present its library makes pictures between the last two of the
//! engine's and shows all of them in their time. It wants of a frame what NVIDIA's wants: how far away everything is and where it moved (our [`copies`]
//! of it, given at the present), where the camera stands, and the picture without its interface. Nothing of NVIDIA's is loaded for it: what Reflex does
//! for theirs Intel's XeLL does here, without which it makes no pictures, and no two of the kind may run at once. XeLL holds the engine's updates back
//! ([`sleep`]) and hears of each frame's way ([`mark`]) by the same number that the present has.
//!
//! On cards that are not Intel's the library makes one picture between two and no more.
//!
//! By Intel's guides and headers (XeSS SDK 3.0.1, `xess_fg_developer_guide_english.md`, `xell_developer_guide_english.md`), and after Tempo's `xefg.rs`
//! (sethwololo/tempo) and AlchemistVI's `xess/fg.rs` (Lebrontosaur/AlchemistVI), both GPL-3.0-or-later; Tempo's is from vodka (skuza-oss), which has it from
//! jaxe (MrEikka).
use std::collections::VecDeque;
use std::ffi::{CStr, c_char, c_void};
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::Relaxed};
use std::sync::{Mutex, MutexGuard, OnceLock, PoisonError};

use windows::Win32::Foundation::HWND;
use windows::Win32::Graphics::Direct3D12::{D3D12_RESOURCE_STATE_COMMON, D3D12_RESOURCE_STATES, ID3D12CommandQueue, ID3D12Device, ID3D12GraphicsCommandList7, ID3D12Resource};
use windows::Win32::Graphics::Dxgi::Common::{DXGI_FORMAT, DXGI_FORMAT_R16G16B16A16_FLOAT};
use windows::Win32::Graphics::Dxgi::{DXGI_SWAP_CHAIN_DESC1, IDXGIFactory2, IDXGISwapChain1, IDXGISwapChain4};
use windows::core::{GUID, Interface};

use super::apart::{Apart, INTERFACE};
use super::camera::Camera;
use super::copies::{self, INPUT_STATE, Placed};
use super::{Matrix, STILL, Scene, TRIES};

const LATENCY: &str = "libxell.dll";
const GENERATION: &str = "libxess_fg.dll";

// ---- Intel's headers: `xefg_swapchain.h`, `xefg_swapchain_d3d12.h`, `xell.h` (MIT) -------------------------------------------------------------

type Handle = *mut c_void;

const INVERTED_DEPTH: u32 = 1;
/// As many pictures between two as the card makes.
const MOST: u32 = u32::MAX;
/// How the interface is laid over its pictures ([`lays_interface`]): as is best with what it was given.
const INTERFACE_BY_ITSELF: u32 = 0;
const WARNINGS: u32 = 2;
const UNTIL_NEXT_PRESENT: u32 = 0;
const WITHOUT_INTERFACE: u32 = 0;
const DEPTH: u32 = 1;
const MOTION: u32 = 2;
const INTERFACE_ALONE: u32 = 3;

#[repr(C)]
struct Beginning {
    swap_chain: *mut c_void,
    flags: u32,
    most_between: u32,
    creation_node_mask: u32,
    visible_node_mask: u32,
    buffer_heap: *mut c_void,
    buffer_heap_offset: u64,
    texture_heap: *mut c_void,
    texture_heap_offset: u64,
    pipeline_library: *mut c_void,
    interface: u32,
}

#[repr(C)]
struct Resource {
    kind: u32,
    valid: u32,
    at: [u32; 2],
    size: [u32; 2],
    resource: *mut c_void,
    state: D3D12_RESOURCE_STATES,
}

/// (Rows for vectors that stand to the left; the jitter in pixels.)
#[repr(C)]
struct Constants {
    view: Matrix,
    projection: Matrix,
    jitter: [f32; 2],
    motion_scale: [f32; 2],
    reset: u32,
    frame_ms: f32,
}

#[repr(C)]
#[derive(Default)]
struct Properties {
    descriptors: u32,
    buffer_heap: u64,
    texture_heap: u64,
    constants: u64,
    most_between: u32,
}

#[repr(C)]
#[derive(Default)]
struct Status {
    shown: u32,
    result: i32,
    on: u32,
}

#[repr(C)]
#[derive(Default)]
struct Version {
    major: u16,
    minor: u16,
    patch: u16,
    _reserved: u16,
}

#[repr(C)]
struct SleepMode {
    least_us: u32,
    /// The lowest: latency is kept low.
    bits: u32,
}

const _: () = {
    assert!(size_of::<Beginning>() == 72);
    assert!(size_of::<Resource>() == 40);
    assert!(size_of::<Constants>() == 152);
    assert!(size_of::<Properties>() == 40);
    assert!(size_of::<Status>() == 12);
};

type Said = unsafe extern "C" fn(*const c_char, u32, *mut c_void);

struct Library {
    version: String,
    create: unsafe extern "C" fn(*mut c_void, *mut Handle) -> i32,
    destroy: unsafe extern "C" fn(Handle) -> i32,
    logs: unsafe extern "C" fn(Handle, u32, Said, *mut c_void) -> i32,
    latency: unsafe extern "C" fn(Handle, Handle) -> i32,
    begin: unsafe extern "C" fn(Handle, HWND, *const DXGI_SWAP_CHAIN_DESC1, *const c_void, *mut c_void, *mut c_void, *const Beginning) -> i32,
    swap_chain: unsafe extern "C" fn(Handle, *const GUID, *mut *mut c_void) -> i32,
    properties: unsafe extern "C" fn(Handle, *mut Properties) -> i32,
    between: unsafe extern "C" fn(Handle, u32) -> i32,
    enable: unsafe extern "C" fn(Handle, u32) -> i32,
    lay_interface: unsafe extern "C" fn(Handle, u32) -> i32,
    tag: unsafe extern "C" fn(Handle, *mut c_void, u32, *const Resource) -> i32,
    constants: unsafe extern "C" fn(Handle, u32, *const Constants) -> i32,
    present_id: unsafe extern "C" fn(Handle, u32) -> i32,
    status: unsafe extern "C" fn(Handle, *mut Status) -> i32,
    xell_create: unsafe extern "C" fn(*mut c_void, *mut Handle) -> i32,
    xell_destroy: unsafe extern "C" fn(Handle) -> i32,
    xell_mode: unsafe extern "C" fn(Handle, *const SleepMode) -> i32,
    xell_sleep: unsafe extern "C" fn(Handle, u32) -> i32,
    xell_mark: unsafe extern "C" fn(Handle, u32, u32) -> i32,
}

/// (What is above nought is only a warning.)
fn good(code: i32) -> bool {
    code >= 0
}

/// Its numbers in its own words; XeLL's are the same.
fn named(code: i32) -> &'static str {
    match code {
        6 => "the sizes are others than the last frame's",
        5 => "nothing is known of the last present",
        4 => "the frames came in another order",
        3 => "too few frames",
        2 => "an old driver",
        0 => "good",
        -1 => "not on this card",
        -2 => "not with this driver",
        -3 => "not begun",
        -4 => "a wrong argument",
        -5 => "no memory left on the card",
        -6 => "the card refuses",
        -7 => "not made",
        -8 => "a wrong context",
        -9 => "not done yet",
        -10 => "not in this way",
        -11 => "a library is not loaded",
        -12 => "a texture is missing",
        -13 => "wrong textures to write",
        -14 => "wrong textures to read",
        -15 => "XeLL is not on",
        -16 => "another XeLL is wanted",
        -17 => "Windows refuses",
        -18 => "DXGI refuses",
        -19 => "the swap chain is still in use",
        -20 => "a wrong descriptor heap",
        -21 => "in the wrong order",
        _ => "unknown",
    }
}

fn checked(code: i32, what: &str) -> Result<(), String> {
    if good(code) { Ok(()) } else { Err(format!("{what} ({}, {code})", named(code))) }
}

// ---- The library, and its two contexts ----------------------------------------------------------------------------------------------------------

/// XeLL's context and frame generation's. They live as long as the program.
struct Contexts {
    latency: Handle,
    generation: Handle,
}
// SAFETY: Intel's functions may be called from any thread but for those that make a context, begin it and ask for its properties, which one thread calls.
unsafe impl Send for Contexts {}
// SAFETY: as above.
unsafe impl Sync for Contexts {}

static LIBRARY: OnceLock<Library> = OnceLock::new();
static CONTEXTS: OnceLock<Contexts> = OnceLock::new();
static DEVICE: OnceLock<ID3D12Device> = OnceLock::new();
/// Why there is none in this run.
static MISSING: OnceLock<String> = OnceLock::new();
/// The window's buffers are Intel's.
static OURS: AtomicBool = AtomicBool::new(false);

fn give_up(why: String) {
    tracing::warn!("XeSS frame generation: none in this run: {why}");
    let _ = MISSING.set(why);
}

pub(super) fn missing() -> Option<&'static str> {
    MISSING.get().map(String::as_str)
}

fn all() -> Option<(&'static Library, &'static Contexts)> {
    Some((LIBRARY.get()?, CONTEXTS.get()?)).filter(|_| MISSING.get().is_none())
}

/// It has what it needs, and nothing went wrong so far.
pub(super) fn there() -> bool {
    all().is_some()
}

/// Loads Intel's files. Before there is a device.
pub(super) fn start(program: &Path) {
    match load(program) {
        Ok(library) => {
            tracing::info!("XeSS frame generation: Intel's library is there, version {}", library.version);
            let _ = LIBRARY.set(library);
        }
        Err(why) => give_up(why),
    }
}

/// `LARP_XESS_PATH`: another folder than `xess` beside the program.
fn folder(program: &Path) -> std::path::PathBuf {
    std::env::var_os("LARP_XESS_PATH").filter(|v| !v.is_empty()).map_or_else(|| program.join("xess"), Into::into)
}

// (Each function's type is its field's.)
#[allow(clippy::missing_transmute_annotations)]
fn load(program: &Path) -> Result<Library, String> {
    use windows_sys::Win32::System::LibraryLoader::{GetProcAddress, LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR, LOAD_LIBRARY_SEARCH_SYSTEM32, LoadLibraryExW};
    let folder = std::path::absolute(folder(program)).map_err(|e| e.to_string())?;
    let open = |name: &str| {
        let file = folder.join(name);
        if !file.is_file() {
            return Err(format!("there is no {}", file.display()));
        }
        // SAFETY: a whole path; its own folder and the system's are looked in for what it needs, and no others.
        let library = unsafe { LoadLibraryExW(super::wide(&file).as_ptr(), std::ptr::null_mut(), LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR | LOAD_LIBRARY_SEARCH_SYSTEM32) };
        // (What it may lack is Microsoft's Visual C++ runtime.)
        if library.is_null() { Err(format!("{}: {}", file.display(), std::io::Error::last_os_error())) } else { Ok((library, name.to_owned())) }
    };
    // (The one looks for the other among what is loaded.)
    let latency = open(LATENCY)?;
    let generation = open(GENERATION)?;
    macro_rules! find {
        ($of:expr, $name:literal) => {{
            let (library, file) = &$of;
            // SAFETY: a library that stays, a whole name, and a function with the signature of its header.
            unsafe {
                let f = GetProcAddress(*library, $name.as_ptr().cast()).ok_or_else(|| format!("{file} has no {}", $name.to_string_lossy()))?;
                std::mem::transmute(f)
            }
        }};
    }
    let ask: unsafe extern "C" fn(*mut Version) -> i32 = find!(generation, c"xefgSwapChainGetVersion");
    let mut v = Version::default();
    // SAFETY: the library's function, with a place for the answer.
    checked(unsafe { ask(&mut v) }, "it does not say its version")?;
    Ok(Library {
        version: format!("{}.{}.{}", v.major, v.minor, v.patch),
        create: find!(generation, c"xefgSwapChainD3D12CreateContext"),
        destroy: find!(generation, c"xefgSwapChainDestroy"),
        logs: find!(generation, c"xefgSwapChainSetLoggingCallback"),
        latency: find!(generation, c"xefgSwapChainSetLatencyReduction"),
        begin: find!(generation, c"xefgSwapChainD3D12InitFromSwapChainDesc"),
        swap_chain: find!(generation, c"xefgSwapChainD3D12GetSwapChainPtr"),
        properties: find!(generation, c"xefgSwapChainGetProperties"),
        between: find!(generation, c"xefgSwapChainSetNumInterpolatedFrames"),
        enable: find!(generation, c"xefgSwapChainSetEnabled"),
        lay_interface: find!(generation, c"xefgSwapChainSetUiCompositionState"),
        tag: find!(generation, c"xefgSwapChainD3D12TagFrameResource"),
        constants: find!(generation, c"xefgSwapChainTagFrameConstants"),
        present_id: find!(generation, c"xefgSwapChainSetPresentId"),
        status: find!(generation, c"xefgSwapChainGetLastPresentStatus"),
        xell_create: find!(latency, c"xellD3D12CreateContext"),
        xell_destroy: find!(latency, c"xellDestroyContext"),
        xell_mode: find!(latency, c"xellSetSleepMode"),
        xell_sleep: find!(latency, c"xellSleep"),
        xell_mark: find!(latency, c"xellAddMarkerData"),
    })
}

/// What the library says of itself.
unsafe extern "C" fn said(message: *const c_char, _level: u32, _ours: *mut c_void) {
    static TIMES: AtomicU64 = AtomicU64::new(0);
    // (What it does not like it says with every frame.)
    if message.is_null() || TIMES.fetch_add(1, Relaxed) >= 60 {
        return;
    }
    // SAFETY: a whole text for as long as the call takes.
    let text = unsafe { CStr::from_ptr(message) }.to_string_lossy();
    tracing::warn!("XeSS frame generation says: {}", text.trim_end());
}

/// The device everything is drawn with is made: whether the card can do it is known from here on.
pub(super) fn device(device: &ID3D12Device) {
    let Some(library) = LIBRARY.get() else { return };
    match contexts(library, device) {
        Ok(contexts) => {
            let _ = DEVICE.set(device.clone());
            let _ = CONTEXTS.set(contexts);
        }
        Err(why) => give_up(why),
    }
}

fn contexts(library: &Library, device: &ID3D12Device) -> Result<Contexts, String> {
    let mut c = Contexts { latency: std::ptr::null_mut(), generation: std::ptr::null_mut() };
    // SAFETY: the library's functions, a device that lives as long as the program, and places that live for the calls.
    let made = unsafe {
        (|| {
            checked((library.xell_create)(device.as_raw(), &mut c.latency), "Intel's XeLL does not take the card")?;
            // (Frame generation makes nothing while this is off.)
            checked((library.xell_mode)(c.latency, &SleepMode { least_us: 0, bits: 1 }), "Intel's XeLL is not switched on")?;
            checked((library.create)(device.as_raw(), &mut c.generation), "it does not take the card")?;
            (library.logs)(c.generation, WARNINGS, said, std::ptr::null_mut());
            checked((library.latency)(c.generation, c.latency), "it does not take XeLL")
        })()
    };
    if let Err(why) = made {
        // SAFETY: contexts of the library's that nobody else has; the other one goes first.
        unsafe {
            if !c.generation.is_null() {
                (library.destroy)(c.generation);
            }
            if !c.latency.is_null() {
                (library.xell_destroy)(c.latency);
            }
        }
        return Err(why);
    }
    Ok(c)
}

/// The window's buffers, made by Intel's library in the place of Windows'. `None`: Windows is to make them.
pub(super) fn window(factory: &IDXGIFactory2, queue: &ID3D12CommandQueue, window: HWND, desc: &DXGI_SWAP_CHAIN_DESC1) -> Option<IDXGISwapChain1> {
    let (library, contexts) = all()?;
    match begin(library, contexts.generation, factory, queue, window, desc) {
        Ok((swap, most)) => {
            tracing::info!("XeSS frame generation: the window's buffers are Intel's; this card makes up to {most} pictures between two");
            let mut now = now();
            (now.most, now.laid) = (most, None);
            OURS.store(true, Relaxed);
            Some(swap)
        }
        Err(why) => {
            // (XeLL's context stays: another thread may be in it. Nobody calls it any more.)
            // SAFETY: a context nobody else uses before it has begun. What it made for the window goes with it.
            unsafe { (library.destroy)(contexts.generation) };
            give_up(why);
            None
        }
    }
}

fn begin(library: &Library, generation: Handle, factory: &IDXGIFactory2, queue: &ID3D12CommandQueue, window: HWND, desc: &DXGI_SWAP_CHAIN_DESC1) -> Result<(IDXGISwapChain1, u32), String> {
    if desc.Format == DXGI_FORMAT_R16G16B16A16_FLOAT {
        return Err(format!("it does not show pictures of format {}", desc.Format.0));
    }
    let beginning = Beginning {
        swap_chain: std::ptr::null_mut(),
        // (The engine's depth is the other way round, and its motion without the place within a pixel. [`give`] looks.)
        flags: INVERTED_DEPTH,
        most_between: MOST,
        creation_node_mask: 0,
        visible_node_mask: 0,
        buffer_heap: std::ptr::null_mut(),
        buffer_heap_offset: 0,
        texture_heap: std::ptr::null_mut(),
        texture_heap_offset: 0,
        pipeline_library: std::ptr::null_mut(),
        interface: INTERFACE_BY_ITSELF,
    };
    let mut swap = std::ptr::null_mut();
    let mut properties = Properties::default();
    // SAFETY: the library's functions; what they are given lives for the calls, and the queue as long as the program.
    unsafe {
        checked((library.begin)(generation, window, desc, std::ptr::null(), queue.as_raw(), factory.as_raw(), &beginning), "it does not take the window")?;
        checked((library.properties)(generation, &mut properties), "it does not say what it makes")?;
        checked((library.swap_chain)(generation, &IDXGISwapChain4::IID, &mut swap), "it has no swap chain")?;
        if swap.is_null() {
            return Err("it has no swap chain".into());
        }
        let swap = IDXGISwapChain4::from_raw(swap).cast::<IDXGISwapChain1>().map_err(|e| format!("its swap chain is none: {e}"))?;
        Ok((swap, properties.most_between.max(1)))
    }
}

/// Whether the library makes its pictures out of the one without the interface, and lays the interface over them. By itself it does not: it moves what is
/// written on the screen along with whatever lies behind it, and does nothing with the two textures ([`Apart`]) it is given. Seen with Intel's own files
/// (1.3.1) while the camera turned: torn letters, a blotch around the crosshair and streaks in the bars of a film in each picture between two; with it,
/// the same letters as in the engine's. A frame that comes without the two textures is made as before.
///
/// Not in HDR: the interface alone is of another format than the window there, so the library would get only the picture without it ([`give`]), and find out
/// by itself what is interface. All that lies behind a part the light comes through would count as such: it stood where the engine's next picture has it, the
/// whole picture while the engine fades. (Measured with the same files. What may be better in HDR: both textures, and their mode 5.)
fn lays_interface(asked: Option<&str>, format: DXGI_FORMAT) -> bool {
    format == INTERFACE && !asked.is_some_and(|v| v.trim().eq_ignore_ascii_case("moved"))
}

// ---- The way of a frame -------------------------------------------------------------------------------------------------------------------------

/// The last frames XeLL has heard of, and the place each has to come to next.
struct Ways(VecDeque<(u64, u32)>);

static WAYS: Mutex<Ways> = Mutex::new(Ways(VecDeque::new()));

impl Ways {
    const MANY: usize = 16;

    /// Frame `n` comes to `place`: whether XeLL has not heard of it at all, and all the places it is to be told of now. It wants every one of them of
    /// every frame, in their order and once; not every picture has an update of the engine's, and two threads may say the end of one.
    fn comes(&mut self, n: u64, place: u32) -> (bool, std::ops::Range<u32>) {
        if let Some((_, next)) = self.0.iter_mut().find(|(of, _)| *of == n) {
            let first = std::mem::replace(next, (*next).max(place + 1));
            return (false, first..place + 1);
        }
        self.add(n, place + 1);
        (true, 0..place + 1)
    }

    fn add(&mut self, n: u64, next: u32) {
        self.0.push_back((n, next));
        while self.0.len() > Self::MANY {
            self.0.pop_front();
        }
    }

    /// Frame `n` begins, if it has not.
    fn begins(&mut self, n: u64) -> bool {
        let new = self.0.iter().all(|&(of, _)| of != n);
        if new {
            self.add(n, 0);
        }
        new
    }
}

fn ways() -> MutexGuard<'static, Ways> {
    WAYS.lock().unwrap_or_else(PoisonError::into_inner)
}

fn heard(code: i32) {
    static SAID: std::sync::Once = std::sync::Once::new();
    if !good(code) {
        SAID.call_once(|| tracing::warn!("XeSS frame generation: XeLL does not follow the frames ({}, {code})", named(code)));
    }
}

/// XeLL waits until it is time for the update of frame `n`. That is the first it hears of a frame.
pub(super) fn sleep(n: u64) {
    let Some((library, contexts)) = all() else { return };
    if ways().begins(n) {
        // SAFETY: the library's function and context. (No lock is held: others go on meanwhile.)
        heard(unsafe { (library.xell_sleep)(contexts.latency, n as u32) });
    }
}

/// Frame `n` is at this place of its way. (Streamline's numbers for them are Intel's too.)
pub(super) fn mark(n: u64, place: u32) {
    let Some((library, contexts)) = all() else { return };
    let (new, places) = ways().comes(n, place);
    // SAFETY: as above.
    unsafe {
        if new {
            heard((library.xell_sleep)(contexts.latency, n as u32));
        }
        places.for_each(|place| heard((library.xell_mark)(contexts.latency, n as u32, place)));
    }
}

/// Copies the frame's depth and motion vectors in `list`, for its present. `false`: it did not.
pub(super) fn describe(list: &ID3D12GraphicsCommandList7, depth: &ID3D12Resource, motion: &ID3D12Resource, scene: &Scene, camera: Option<Camera>) -> bool {
    let (Some(device), true) = (DEVICE.get(), there()) else { return false };
    let n = super::drawn();
    match copies::keep(device, n, list, depth, motion, scene, camera) {
        Ok(()) => {
            super::numbers::described(n);
            true
        }
        Err(why) => {
            static SAID: std::sync::Once = std::sync::Once::new();
            SAID.call_once(|| tracing::warn!("XeSS frame generation: a frame without it: {why}; {scene:?}"));
            false
        }
    }
}

// ---- The present --------------------------------------------------------------------------------------------------------------------------------

/// What it does now, and what came of it since the log heard of it last.
struct Now {
    on: bool,
    /// Frames in a row that were described.
    row: u32,
    /// The most the card makes between two, and how many it was told to make.
    most: u32,
    between: u32,
    /// The sizes of the last frame it was given: what was drawn, and the window's.
    sizes: [[u32; 2]; 2],
    /// Whether it was told to lay the interface over its pictures, if it was told at all.
    laid: Option<bool>,
    refused: u32,
    /// Frames in a row that it was to make pictures for and could not.
    failed: u32,
    /// The last thing that kept it from that.
    result: i32,
    told: u32,
    frames: u64,
    shown: u64,
}

static NOW: Mutex<Now> = Mutex::new(Now { on: false, row: 0, most: 1, between: 0, sizes: [[0; 2]; 2], laid: None, refused: 0, failed: 0, result: 0, told: 0, frames: 0, shown: 0 });

fn now() -> MutexGuard<'static, Now> {
    NOW.lock().unwrap_or_else(PoisonError::into_inner)
}

/// From the world to the camera's space (forward is +z) and from there to the picture, for rows of four.
fn views(f: &Placed) -> Option<(Matrix, Matrix)> {
    match &f.camera {
        Some(camera) => Some(seen_by(camera)),
        None => super::projection(f.planes, f.fov, f.render, f.depth_inverted).map(|(to, ..)| (STILL, to)),
    }
}

fn seen_by(c: &Camera) -> (Matrix, Matrix) {
    let axes = [c.right, c.up, c.forward];
    let mut view = STILL;
    for (i, axis) in axes.iter().enumerate() {
        (0..3).for_each(|k| view[k][i] = axis[k]);
        view[3][i] = -(0..3).map(|k| f64::from(c.at[k]) * f64::from(axis[k])).sum::<f64>() as f32;
    }
    // (The engine's camera looks along its third axis backwards.)
    let mut to = c.to_clip;
    to[2] = to[2].map(|v| 0.0 - v);
    (view, to)
}

/// Gives the library frame `n` of the window's `size`: how far away everything is and where it moved, the camera, and the picture without its
/// interface if there is one.
fn give(library: &Library, generation: Handle, n: u64, f: &Placed, reset: bool, size: [u32; 2], format: DXGI_FORMAT, both: Option<&Apart>) -> Result<(), String> {
    if !f.depth_inverted || f.vectors_jittered {
        return Err("its depth or its motion is of another kind than the window's buffers were made for".into());
    }
    // (It wants both of the same size: what was drawn, which may be a part of them.)
    let sizes = copies::sizes(f);
    if !copies::fit(f.jitter, f.vectors_scale, f.planes, [f.render; 2], sizes) {
        return Err(format!("numbers that do not fit: drawn {:?} of {sizes:?}, jitter {:?}, scale {:?}, planes {:?}", f.render, f.jitter, f.vectors_scale, f.planes));
    }
    let (view, projection) = views(f).ok_or("no camera is like this")?;
    let constants = Constants { view, projection, jitter: f.jitter, motion_scale: f.vectors_scale, reset: u32::from(reset), frame_ms: 0.0 };
    // SAFETY: the library's functions. The textures live and stay as they are until the present after this is over, whose work the library sends to our own
    // queue, before any list that writes into them again.
    unsafe {
        let tag = |kind: u32, texture: &ID3D12Resource, size: [u32; 2], state: D3D12_RESOURCE_STATES| {
            let resource = Resource { kind, valid: UNTIL_NEXT_PRESENT, at: [0; 2], size, resource: texture.as_raw(), state };
            (library.tag)(generation, std::ptr::null_mut(), n as u32, &resource)
        };
        checked(tag(DEPTH, &f.depth, f.render, INPUT_STATE), "its depth is not taken")?;
        checked(tag(MOTION, &f.vectors, f.render, INPUT_STATE), "its motion is not taken")?;
        // (Both have to have the format of the window's buffers.)
        if let Some(both) = both.filter(|both| both.format == format) {
            checked(tag(WITHOUT_INTERFACE, &both.picture, size, D3D12_RESOURCE_STATE_COMMON), "its picture without the interface is not taken")?;
            if format == INTERFACE {
                checked(tag(INTERFACE_ALONE, &both.interface, size, D3D12_RESOURCE_STATE_COMMON), "its interface is not taken")?;
            }
        }
        checked((library.constants)(generation, n as u32, &constants), "its camera is not taken")
    }
}

impl Now {
    fn turn(&mut self, library: &Library, generation: Handle, on: bool) {
        if self.on == on {
            return;
        }
        // SAFETY: the library's function and context.
        let code = unsafe { (library.enable)(generation, u32::from(on)) };
        if good(code) {
            (self.on, self.failed) = (on, 0);
            tracing::info!("XeSS frame generation is {}", if on { format!("on, {}x", self.between + 1) } else { "off".into() });
        } else {
            self.refuses(library, generation, &format!("it is not switched {} ({}, {code})", if on { "on" } else { "off" }, named(code)));
        }
    }

    /// Something went wrong. It is tried again some frames later, but not for ever.
    fn refuses(&mut self, library: &Library, generation: Handle, why: &str) {
        self.refused += 1;
        (self.row, self.failed) = (0, 0);
        if self.refused < TRIES {
            tracing::warn!("XeSS frame generation: {why}");
            return;
        }
        // SAFETY: as above. (Its window shows the engine's pictures from here on, and no others.)
        unsafe { (library.enable)(generation, 0) };
        self.on = false;
        super::showed(0);
        give_up(why.to_owned());
    }

    /// (It may be told at any time, and goes by it from the next picture on.)
    fn lays(&mut self, library: &Library, generation: Handle, over: bool) {
        if self.laid.replace(over) == Some(over) {
            return;
        }
        // SAFETY: as above.
        let code = unsafe { (library.lay_interface)(generation, u32::from(over)) };
        let how = if over { "laid over the pictures between two" } else { "moved along with the picture" };
        if good(code) {
            tracing::info!("XeSS frame generation: the interface is {how}");
        } else {
            tracing::warn!("XeSS frame generation: the interface is not {how} ({}, {code})", named(code));
        }
    }

    /// As many pictures between two as the player wants, if the card makes them.
    fn wants(&mut self, library: &Library, generation: Handle, wanted: u32) {
        let between = wanted.clamp(1, self.most);
        if between == self.between {
            return;
        }
        // SAFETY: as above.
        let code = unsafe { (library.between)(generation, between) };
        self.between = between;
        if !good(code) {
            tracing::warn!("XeSS frame generation: it does not make {between} between two ({}, {code})", named(code));
        } else if wanted > between {
            tracing::info!("XeSS frame generation: {}x and not {}x: Intel's library makes no more on this card", between + 1, wanted + 1);
        }
    }
}

/// Before frame `n` is presented: gives the library what was kept of it (`described`: something was), and has it make `between` pictures (0: none).
pub(super) fn present(n: u64, described: bool, size: [u32; 2], format: DXGI_FORMAT, between: u32, both: Option<&Apart>) {
    /// So many frames in a row were described before it is switched on: a menu comes and goes.
    const ENOUGH: u32 = 4;
    static ASKED: OnceLock<Option<String>> = OnceLock::new();
    let asked = ASKED.get_or_init(|| std::env::var("LARP_XESS_INTERFACE").ok()).as_deref();
    let frame = copies::of(n, described);
    let Some((library, contexts)) = all().filter(|_| OURS.load(Relaxed)) else { return };
    let mut now = now();
    now.row = if frame.is_some() && between > 0 { now.row + 1 } else { 0 };
    let frame = frame.filter(|_| now.row >= ENOUGH && now.refused < TRIES);
    let given = frame.is_some_and(|f| {
        now.wants(library, contexts.generation, between);
        now.lays(library, contexts.generation, lays_interface(asked, format));
        let sizes = [f.render, size];
        // (Switched on it begins with nothing.)
        let reset = f.reset || !now.on || now.sizes != sizes;
        now.sizes = sizes;
        let given = give(library, contexts.generation, n, &f, reset, size, format, both);
        if let Err(why) = &given {
            now.refuses(library, contexts.generation, &format!("a frame is not taken: {why}"));
        }
        given.is_ok()
    });
    now.turn(library, contexts.generation, given);
    // SAFETY: the library's function and context.
    unsafe { (library.present_id)(contexts.generation, n as u32) };
}

/// It is over: what the window showed for it.
pub(super) fn presented() {
    /// So many frames in a row that came to nothing are no accident.
    const MANY: u32 = 240;
    const EVERY: u64 = 600;
    let Some((library, contexts)) = all().filter(|_| OURS.load(Relaxed)) else { return };
    let mut now = now();
    if !now.on {
        super::showed(0);
        return;
    }
    let mut status = Status::default();
    // SAFETY: the library's function and context, and a place for the answer.
    if !good(unsafe { (library.status)(contexts.generation, &mut status) }) {
        return;
    }
    if status.result != std::mem::replace(&mut now.result, status.result) && now.told < 20 {
        // (The first after a new beginning has none between: that is as it should be.)
        now.told += 1;
        tracing::info!("XeSS frame generation says of its last frame: {} ({})", named(status.result), status.result);
    }
    now.frames += 1;
    now.shown += u64::from(status.shown);
    super::showed(status.shown.max(1));
    super::counted(now.frames, now.shown);
    if now.frames == EVERY / 5 || now.frames.is_multiple_of(EVERY) {
        tracing::info!("XeSS frame generation: {} pictures shown for the last {} frames ({:.2} for each)", now.shown, now.frames, now.shown as f64 / now.frames as f64);
        if now.frames.is_multiple_of(EVERY) {
            (now.frames, now.shown) = (0, 0);
            // (What went wrong so long ago is over.)
            now.refused = 0;
        }
    }
    now.failed = if good(status.result) { 0 } else { now.failed + 1 };
    if now.failed >= MANY {
        now.turn(library, contexts.generation, false);
        now.refuses(library, contexts.generation, &format!("it makes no pictures ({}, {})", named(status.result), status.result));
    }
}

/// The window's buffers are about to be made again.
pub(super) fn resizing() {
    let Some((library, contexts)) = all().filter(|_| OURS.load(Relaxed)) else { return };
    let mut now = now();
    (now.row, now.sizes) = (0, [[0; 2]; 2]);
    now.turn(library, contexts.generation, false);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_place_of_a_frame_is_said_once_and_in_order() {
        let mut w = Ways(VecDeque::new());
        assert!(w.begins(1));
        assert!(!w.begins(1), "it sleeps once");
        assert_eq!(w.comes(1, 0), (false, 0..1));
        // The thread that draws has it before the update's end was said, which comes too late then.
        assert_eq!(w.comes(1, 2), (false, 1..3));
        assert!(w.comes(1, 1).1.is_empty());
        // The next one's update begins while the first is on its way.
        assert!(w.begins(2));
        assert_eq!((w.comes(1, 3), w.comes(1, 4), w.comes(1, 5)), ((false, 3..4), (false, 4..5), (false, 5..6)));
        assert!(w.comes(1, 5).1.is_empty());
        // A picture no update made: it is heard of when it is drawn, or only when it is shown.
        assert_eq!(w.comes(3, 2), (true, 0..3));
        assert_eq!(w.comes(4, 3), (true, 0..4));
        assert_eq!(w.comes(2, 0), (false, 0..1));
        (5..40).for_each(|n| assert!(w.begins(n)));
        assert_eq!(w.0.len(), Ways::MANY);
    }

    #[test]
    fn the_camera_is_told_as_it_stands() {
        let times = |a: Matrix, b: Matrix| -> Matrix { std::array::from_fn(|r| std::array::from_fn(|c| (0..4).map(|k| a[r][k] * b[k][c]).sum())) };
        let (near, far) = (0.2f32, 900.0f32);
        let (s, c) = 0.7f32.sin_cos();
        let axes = [[c, 0.0, -s, 0.0], [0.0, 1.0, 0.0, 0.0], [s, 0.0, c, 0.0], [30.0, -4.0, 12.0, 1.0]];
        let seen = super::super::camera::tests::sight(axes, [near, far, 60.0, 16.0 / 9.0], true);
        let camera = super::super::camera::tests::told(&seen);
        let (view, to) = seen_by(&camera);
        // The engine's own way from the world to the picture.
        let whole = times(super::super::camera::short(&seen.from_world), super::super::camera::short(&seen.to_clip));
        for (a, b) in times(view, to).iter().flatten().zip(whole.iter().flatten()) {
            assert!((a - b).abs() < 1e-3, "{a} {b}");
        }
        // What lies before it has a depth above nought there.
        let before: [f32; 4] = std::array::from_fn(|k| camera.at[k.min(2)] + camera.forward[k.min(2)] * 5.0);
        let z: f32 = (0..3).map(|k| before[k] * view[k][2]).sum::<f32>() + view[3][2];
        assert!((z - 5.0).abs() < 1e-3, "{z}");
        assert!(to[2][3] == 1.0 && to[3][2] > 0.0);
    }

    #[test]
    fn the_interface_is_laid_over_unless_somebody_says_otherwise() {
        assert!([None, Some(""), Some("apart"), Some("1")].iter().all(|&asked| lays_interface(asked, INTERFACE)));
        assert!(!lays_interface(Some(" Moved "), INTERFACE));
        // In HDR.
        assert!(!lays_interface(None, windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_R10G10B10A2_UNORM));
    }

    #[test]
    fn numbers_have_words() {
        assert!(good(0) && good(3) && !good(-4));
        assert_eq!(checked(-15, "it"), Err("it (XeLL is not on, -15)".to_owned()));
    }
}
