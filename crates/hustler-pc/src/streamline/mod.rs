//! NVIDIA's Reflex and DLSS frame generation, through Streamline; or Intel's XeSS frame generation in the place of both ([`xefg`]).
//!
//! Reflex holds the engine's update back until the card can take what it makes, so what the player does is read as late as can be. Frame generation
//! shows pictures between two of the engine's: it takes over the window's buffers ([`factory`]), and wants with each picture how far away everything
//! in it is and where it moved ([`describe`]), which is said where DLSS is given the same, where the camera stands ([`camera`]), and its interface apart
//! from the picture ([`apart`]). Both know a frame by its number, which has to come along from the engine's update to the present ([`numbers`]).
//!
//! `settings.ini` (F10 Picture): `reflex=off|on|boost`, `frame_generation=off|2x|3x|4x|5x|6x`; the same may be given as `LARP_REFLEX` and
//! `LARP_FRAME_GENERATION` in the environment; `frame_generator=dlss|skodar|xess` (`LARP_FRAME_GENERATOR`) says who makes them. NVIDIA's libraries lie in the folder `streamline` beside the program. Whatever is
//! missing: the game goes without, and the log says why. More than 2x is for an RTX 50, or for an RTX 40 with the [`unlock`]er.
//!
//! After skodar's work in LMB 0.8.1 (`larp-gpu`'s `slfg.rs`, `reflex.rs` and `dlssfg.rs`, GPL-3.0-or-later; larp-more-better and those it credits).
//! Other than there, the library takes its copies of depth and motion in the list DLSS is in, and none are made of ours.
mod abi;
mod apart;
pub(crate) mod camera;
mod copies;
mod delay;
mod needs;
mod numbers;
mod skodar;
mod unlock;
mod xefg;

use std::ffi::{CStr, c_char, c_void};
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering::Relaxed};
use std::sync::{Mutex, OnceLock, PoisonError};
use std::time::Instant;

use windows::Win32::Foundation::HWND;
use windows::Win32::Graphics::Direct3D12::*;
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT;
use windows::Win32::Graphics::Dxgi::{DXGI_SWAP_CHAIN_DESC1, IDXGIFactory2, IDXGISwapChain1};
use windows::core::Interface;

use larp_game::settings::Target;

use needs::Needs;

pub(crate) use apart::{Apart, INTERFACE};
pub(crate) use numbers::{built, drawn, posted, ticked, ticks};

const INTERPOSER: &str = "sl.interposer.dll";
/// Frame generation knows one picture.
const VIEW: abi::ViewportHandle = abi::ViewportHandle::new(0);

/// The most pictures between two that any card makes.
const MOST: f64 = 5.0;

/// Who makes the pictures between two, as [`Target::FrameGenerator`] says it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Maker {
    #[default]
    Streamline,
    /// Frame generation goes through Skodar's own proxy swap chain and device queue.
    Skodar,
    Intel,
}

impl Maker {
    fn of(choice: Option<f64>) -> Maker {
        match choice.map(|v| v.round() as i32) {
            Some(5) => Maker::Skodar,
            Some(6) => Maker::Intel,
            _ => Maker::Streamline,
        }
    }
}

/// What the player wants.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Wish {
    /// 0: no Reflex, 1: Reflex, 2: with the card at its highest clock.
    reflex: u32,
    /// Pictures made between two of the engine's.
    between: u32,
    maker: Maker,
}

impl Wish {
    /// What the player chose in the settings (or the environment over them).
    fn now() -> Wish {
        let between = crate::settings::wanted(Target::FrameGeneration).map_or(0, |v| v.round().clamp(0.0, MOST) as u32);
        // (Unless the player says otherwise.)
        let reflex = crate::settings::wanted(Target::Reflex).map_or(1, |v| v.round().clamp(0.0, 2.0) as u32);
        // (There is no frame generation without it.)
        let reflex = if between > 0 && reflex == 0 { 1 } else { reflex };
        let maker = if between > 0 { Maker::of(crate::settings::wanted(Target::FrameGenerator)) } else { Maker::default() };
        Wish { reflex, between, maker }
    }

    #[cfg(test)]
    fn of(reflex: Option<&str>, generation: Option<&str>) -> Wish {
        let word = |v: Option<&str>| v.map(|v| v.trim().to_ascii_lowercase()).unwrap_or_default();
        let between = match word(generation).as_str() {
            "2x" => 1,
            "3x" => 2,
            "4x" => 3,
            "5x" => 4,
            "6x" => 5,
            _ => 0,
        };
        let reflex = match word(reflex).as_str() {
            "on" | "1" => 1,
            "boost" | "2" => 2,
            // (There is no frame generation without it.)
            _ => u32::from(between > 0),
        };
        Wish { reflex, between, maker: Maker::default() }
    }
}

/// The library's own functions.
struct Library {
    set_device: abi::SlSetD3DDevice,
    function: abi::SlGetFeatureFunction,
    token: abi::SlGetNewFrameToken,
    constants: abi::SlSetConstants,
    tag: abi::SlSetTagForFrame,
    upgrade: abi::SlUpgradeInterface,
    needs: Option<Needs>,
}

/// Those of its parts.
struct Parts {
    /// (Not every card that has Reflex has this.)
    between: Option<Between>,
    reflex: abi::SlReflexSetOptions,
    sleep: abi::SlReflexSleep,
    mark: abi::SlPclSetMarker,
    /// What Reflex measured. (Only for the numbers of [`delay`].)
    measured: Option<abi::SlReflexGetState>,
}

/// Those of frame generation.
struct Between {
    options: abi::SlDlssgSetOptions,
    state: abi::SlDlssgGetState,
}

static WISH: OnceLock<Wish> = OnceLock::new();
static LIBRARY: OnceLock<Library> = OnceLock::new();
static PARTS: OnceLock<Parts> = OnceLock::new();
/// Why there is no Reflex, and why no pictures are put between two.
static MISSING: [OnceLock<String>; 2] = [const { OnceLock::new() }; 2];

/// There is none of both in this run.
fn nothing(why: String) {
    // (Reflex is asked for unless somebody says no: a PC without it is no news.)
    if WISH.get().is_some_and(|w| w.between > 0) || crate::settings::wanted(Target::Reflex).is_some() {
        tracing::warn!("Streamline: no Reflex and no frame generation in this run: {why}");
    } else {
        tracing::info!("Streamline: no Reflex in this run: {why}");
    }
    let _ = MISSING[1].set(why.clone());
    let _ = MISSING[0].set(why);
}

/// There are no pictures between two in this run.
fn nothing_between(why: String) {
    if MISSING[1].set(why.clone()).is_ok() && WISH.get().is_some_and(|w| w.between > 0) {
        tracing::warn!("Streamline: no frame generation in this run: {why}");
    }
}

/// For the settings: why Reflex or frame generation is not there although it was asked for when the game started.
pub(crate) fn missing(of: Target) -> Option<&'static str> {
    static SAID: [OnceLock<String>; 2] = [const { OnceLock::new() }; 2];
    let wish = WISH.get()?;
    let (which, wanted) = match of {
        Target::Reflex => (0, wish.reflex > 0),
        Target::FrameGeneration => (1, wish.between > 0),
        _ => return None,
    };
    let why = match wish.maker {
        // (On a card that is not Intel's, XeLL does nothing while there are no pictures between.)
        Maker::Intel if which == 0 && xefg::there() => {
            // (What makes the picture may be changed while the game runs, and only DLSS says of it what the library wants.)
            return Some(if generates() && (cfg!(test) || crate::dlss::on()) {
                "Intel's XeLL does this for XeSS frame generation, and is always on with it."
            } else if upscales() {
                "None now: XeSS frame generation makes no pictures. Reflex is back from the next start on with frame generation off, or with another frame generator."
            } else {
                "XeSS frame generation makes no pictures now. Intel's XeLL does this all the same on Intel's own cards; with others nothing does now."
            });
        }
        Maker::Intel => xefg::missing().or_else(|| (which == 1 && !upscales()).then_some("it needs an RTX card, and DLSS as the upscaler")),
        Maker::Streamline => MISSING[which].get().map(String::as_str),
        Maker::Skodar if which == 0 && skodar::reflex_ready() => None,
        Maker::Skodar => skodar::missing(),
    };
    // (There are pictures between: whatever was said, nothing is missing.)
    let why = why.filter(|_| wanted && (which == 0 || shown_for_each().is_none()))?;
    Some(SAID[which].get_or_init(|| format!("There is none in this run: {why}.")))
}

/// Whether Reflex is there in this run, or Intel's in its place. It is from the start or never.
pub(crate) fn there() -> bool {
    match maker() {
        Maker::Skodar => skodar::reflex_ready(),
        Maker::Intel => xefg::there(),
        Maker::Streamline => PARTS.get().is_some(),
    }
}

/// Reflex and the pictures between two as the player wants them by now, as in [`Wish`]; and the Reflex the library was told of.
static REFLEX: AtomicU32 = AtomicU32::new(0);
static BETWEEN: AtomicU32 = AtomicU32::new(0);
static TOLD: AtomicU32 = AtomicU32::new(0);

/// The player chooses, also while the game runs; Reflex is on if he does not. (What was not wanted when it started is not there before it starts again:
/// [`there`], [`can_generate`].)
pub(crate) fn wants_reflex(value: Option<f64>) {
    REFLEX.store(value.map_or(1, |v| v.round().clamp(0.0, 2.0) as u32), Relaxed);
}

/// As above.
pub(crate) fn wants_between(value: Option<f64>) {
    BETWEEN.store(value.map_or(0, |v| v.round().clamp(0.0, MOST) as u32), Relaxed);
}

/// Whether pictures can be put between two: the window's buffers are the library's, which is settled at the start.
pub(crate) fn can_generate() -> bool {
    WISH.get().is_some_and(|w| w.between > 0)
        && match maker() {
            Maker::Streamline => between().is_some() && !WITHOUT.load(Relaxed),
            Maker::Skodar => there(),
            Maker::Intel => there() && upscales(),
        }
}

/// Depth and motion vectors come with DLSS alone. (Intel's library is there on every card; the others are not where DLSS is not.)
fn upscales() -> bool {
    cfg!(test) || crate::dlss::ready()
}

/// The window's buffers are Windows' own after all: the library could not make them.
static WITHOUT: AtomicBool = AtomicBool::new(false);

fn between() -> Option<&'static Between> {
    PARTS.get()?.between.as_ref()
}

/// Tells the library of another Reflex if the player wants one by now. (There are no pictures between two without it.)
fn settles_reflex() {
    if maker() == Maker::Intel {
        return;
    }
    let wanted = REFLEX.load(Relaxed).max(u32::from(generates()));
    if TOLD.load(Relaxed) == wanted {
        return;
    }
    TOLD.store(wanted, Relaxed);
    let set = if skodar_mode() { skodar::reflex_options() } else { PARTS.get().map(|parts| parts.reflex) };
    let Some(set) = set else { return };
    // SAFETY: the library's function, with a description that lives for the call.
    let code = unsafe { set(&reflex(wanted)) };
    let word = ["off", "on", "on with boost"][wanted.min(2) as usize];
    if code == 0 {
        tracing::info!("Streamline: Reflex is {word}");
    } else {
        tracing::warn!("Streamline: Reflex is not switched {word} ({}, {code})", abi::result_name(code));
    }
}

fn reflex(mode: u32) -> abi::ReflexOptions {
    abi::ReflexOptions {
        base: abi::BaseStructure::new(abi::REFLEX_OPTIONS, 1),
        mode,
        frame_limit_us: 0,
        use_markers_to_optimize: false,
        virtual_key: 0,
        id_thread: 0,
    }
}

fn maker() -> Maker {
    WISH.get().map_or(Maker::default(), |w| w.maker)
}

fn skodar_mode() -> bool {
    maker() == Maker::Skodar
}

/// Whether pictures are put between the engine's now.
pub(crate) fn generates() -> bool {
    can_generate() && BETWEEN.load(Relaxed) > 0
}

/// Whether a non-Streamline frame generator (Skodar or XeSS) is currently generating frames.
pub(crate) fn is_foreign_fg() -> bool {
    generates() && maker() != Maker::Streamline
}

/// Whether Streamline's own DLSS-G is currently generating frames (past warmup).
pub(crate) fn is_streamline_generating() -> bool {
    ON.load(Relaxed) && generates() && maker() == Maker::Streamline
}

/// Whether Streamline refused the Frame Warp distortion field since the last resize.
static FIELD_REFUSED: AtomicBool = AtomicBool::new(false);

pub(crate) fn field_refused() -> bool {
    FIELD_REFUSED.load(Relaxed)
}

/// Frames shown per rendered frame (1 when frame generation is inactive).
pub(crate) fn shown_per_frame() -> u32 {
    shown_for_each().map_or(1, |each| each.round().max(1.0) as u32)
}

/// Loads the library if the player wants something of it. Before there is a device.
pub(crate) fn start(program: &Path) {
    let wish = Wish::now();
    if wish == Wish::default() {
        return;
    }
    begin(program, wish);
}

fn took(wish: Wish) {
    let _ = WISH.set(wish);
    REFLEX.store(wish.reflex, Relaxed);
    TOLD.store(wish.reflex, Relaxed);
    BETWEEN.store(wish.between, Relaxed);
}

fn begin(program: &Path, wish: Wish) {
    took(wish);
    match wish.maker {
        Maker::Skodar => skodar::start(program, wish.reflex),
        Maker::Intel => xefg::start(program),
        Maker::Streamline => load(program).unwrap_or_else(nothing),
    }
}

fn wide(path: &Path) -> Vec<u16> {
    use std::os::windows::ffi::OsStrExt;
    path.as_os_str().encode_wide().chain([0]).collect()
}

fn load(program: &Path) -> Result<(), String> {
    use windows_sys::Win32::System::LibraryLoader::{GetProcAddress, LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR, LOAD_LIBRARY_SEARCH_SYSTEM32, LoadLibraryExW};
    let folder = std::path::absolute(program.join("streamline")).map_err(|e| e.to_string())?;
    let file = folder.join(INTERPOSER);
    if !file.is_file() {
        return Err(format!("there is no {}", file.display()));
    }
    // SAFETY: a whole path; its own folder and the system's are looked in for what it needs, and no others.
    let library = unsafe { LoadLibraryExW(wide(&file).as_ptr(), std::ptr::null_mut(), LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR | LOAD_LIBRARY_SEARCH_SYSTEM32) };
    if library.is_null() {
        return Err(format!("{}: {}", file.display(), std::io::Error::last_os_error()));
    }
    // SAFETY: a library that stays, and whole names.
    let find = |name: &CStr| unsafe { GetProcAddress(library, name.as_ptr().cast()) }.map(|f| f as usize).ok_or_else(|| format!("{INTERPOSER} has no {}", name.to_string_lossy()));
    // SAFETY: the library's functions, with the signatures of its headers.
    let (init, all) = unsafe {
        (
            std::mem::transmute::<usize, abi::SlInit>(find(c"slInit")?),
            Library {
                set_device: std::mem::transmute::<usize, abi::SlSetD3DDevice>(find(c"slSetD3DDevice")?),
                function: std::mem::transmute::<usize, abi::SlGetFeatureFunction>(find(c"slGetFeatureFunction")?),
                token: std::mem::transmute::<usize, abi::SlGetNewFrameToken>(find(c"slGetNewFrameToken")?),
                constants: std::mem::transmute::<usize, abi::SlSetConstants>(find(c"slSetConstants")?),
                tag: std::mem::transmute::<usize, abi::SlSetTagForFrame>(find(c"slSetTagForFrame")?),
                upgrade: std::mem::transmute::<usize, abi::SlUpgradeInterface>(find(c"slUpgradeInterface")?),
                needs: Needs::of(find),
            },
        )
    };
    let features = [abi::FEATURE_DLSS_G, abi::FEATURE_REFLEX, abi::FEATURE_PCL];
    // (NGX is there once for all of us, and looks for DLSS too only where it is told to when it starts, which is here: [`crate::dlss`] finds none otherwise.)
    let dlss = std::path::absolute(program.join("dlss")).map_err(|e| e.to_string())?;
    let mut dirs = vec![wide(&folder), wide(&dlss)];
    if let Some(lw) = crate::render::framewarp::latewarp_search_dir() {
        let lw_path = std::path::absolute(Path::new(&lw)).unwrap_or_else(|_| Path::new(&lw).to_path_buf());
        if lw_path != folder && lw_path != dlss {
            dirs.push(wide(&lw_path));
        }
    }
    let folders: Vec<*const u16> = dirs.iter().map(|f| f.as_ptr()).collect();
    let preferences = abi::Preferences {
        base: abi::BaseStructure::new(abi::PREFERENCES, 1),
        show_console: false,
        log_level: abi::LOG_DEFAULT,
        paths_to_plugins: folders.as_ptr(),
        num_paths_to_plugins: folders.len() as u32,
        path_to_logs_and_data: std::ptr::null(),
        allocate_callback: std::ptr::null(),
        release_callback: std::ptr::null(),
        log_message_callback: Some(said),
        // (The device and the queue stay as they are; only the window's buffers become the library's.)
        flags: abi::DISABLE_CL_STATE_TRACKING | abi::USE_MANUAL_HOOKING | abi::USE_FRAME_BASED_RESOURCE_TAGGING | abi::DISABLE_DEBUG_TEXT,
        features_to_load: features.as_ptr(),
        num_features_to_load: features.len() as u32,
        application_id: 0,
        engine: abi::ENGINE_CUSTOM,
        engine_version: c"1.0".as_ptr(),
        project_id: c"0b6c8f0e-6f0f-4c39-8f5e-6a4b7f1d2c93".as_ptr(),
        render_api: abi::RENDER_API_D3D12,
    };
    // SAFETY: the library's function; what it is given lives for the call.
    checked(unsafe { init(&preferences, abi::SDK_VERSION) }, "it does not start")?;
    let _ = LIBRARY.set(all);
    Ok(())
}

fn checked(code: i32, what: &str) -> Result<(), String> {
    if code == 0 { Ok(()) } else { Err(format!("{what} ({}, {code})", abi::result_name(code))) }
}

/// What the library says of itself.
unsafe extern "C" fn said(kind: u32, message: *const c_char) {
    static TIMES: AtomicU64 = AtomicU64::new(0);
    if message.is_null() || kind == abi::LOG_INFO {
        return;
    }
    // SAFETY: a whole text for as long as the call takes.
    let text = unsafe { CStr::from_ptr(message) }.to_string_lossy();
    // (It has more parts than were asked for, and says so of each; and what it does not like it says with every frame.)
    if !text.contains("not requested by the host") && TIMES.fetch_add(1, Relaxed) < 60 {
        tracing::warn!("Streamline says: {}", text.trim_end());
    }
}

/// Makes the graphics queue for the device: through Skodar's proxy when that frame generator is chosen.
pub(crate) fn device_made(device: &ID3D12Device) -> Option<ID3D12CommandQueue> {
    if skodar_mode() {
        skodar::device_made(device)
    } else {
        None
    }
}

/// The device everything is drawn with is made.
pub(crate) fn device(device: &ID3D12Device) {
    match maker() {
        Maker::Skodar => return,
        Maker::Intel => return xefg::device(device),
        Maker::Streamline => {}
    }
    let (Some(library), Some(wish)) = (LIBRARY.get(), WISH.get()) else { return };
    let done = (|| {
        // SAFETY: the library's functions, and a device that lives as long as the program.
        unsafe {
            checked((library.set_device)(device.as_raw()), "it does not take the card")?;
            // (What it says is missing tells the player why. Whether there is a part is seen by its functions.)
            let has = |feature: u32| library.needs.and_then(|needs| needs.met(device.GetAdapterLuid(), feature).err());
            let find = |feature: u32, name: &CStr| {
                let mut f = std::ptr::null_mut();
                checked((library.function)(feature, name.as_ptr(), &mut f), &format!("there is no {}", name.to_string_lossy()))?;
                if f.is_null() { Err(format!("there is no {}", name.to_string_lossy())) } else { Ok(f) }
            };
            has(abi::FEATURE_DLSS_G).into_iter().for_each(nothing_between);
            let between = find(abi::FEATURE_DLSS_G, c"slDLSSGSetOptions").and_then(|options| Ok((options, find(abi::FEATURE_DLSS_G, c"slDLSSGGetState")?)));
            let between = between.map(|(options, state)| Between {
                options: std::mem::transmute::<*mut c_void, abi::SlDlssgSetOptions>(options),
                state: std::mem::transmute::<*mut c_void, abi::SlDlssgGetState>(state),
            });
            let unmet = has(abi::FEATURE_REFLEX);
            let options = find(abi::FEATURE_REFLEX, c"slReflexSetOptions").map_err(|why| unmet.unwrap_or(why))?;
            let parts = Parts {
                between: between.map_err(nothing_between).ok(),
                reflex: std::mem::transmute::<*mut c_void, abi::SlReflexSetOptions>(options),
                sleep: std::mem::transmute::<*mut c_void, abi::SlReflexSleep>(find(abi::FEATURE_REFLEX, c"slReflexSleep")?),
                mark: std::mem::transmute::<*mut c_void, abi::SlPclSetMarker>(find(abi::FEATURE_PCL, c"slPCLSetMarker")?),
                measured: find(abi::FEATURE_REFLEX, c"slReflexGetState").ok().map(|f| std::mem::transmute::<*mut c_void, abi::SlReflexGetState>(f)),
            };
            checked((parts.reflex)(&reflex(wish.reflex)), "Reflex does not start")?;
            let _ = PARTS.set(parts);
        }
        Ok::<(), String>(())
    })();
    match done {
        Ok(()) => tracing::info!("Streamline: Reflex is there{}; frame generation: {}", if wish.reflex == 2 { " with boost" } else { "" }, match wish.between {
            0 => "not wanted".to_owned(),
            _ if between().is_none() => "none".to_owned(),
            n => format!("{}x", n + 1),
        }),
        Err(why) => nothing(why),
    }
}

/// The window's buffers if somebody else makes all of them, which is Intel's library. `None`: they are made with what [`window_factory`] says.
pub(crate) fn window(usual: &IDXGIFactory2, queue: &ID3D12CommandQueue, window: HWND, desc: &DXGI_SWAP_CHAIN_DESC1) -> Option<IDXGISwapChain1> {
    if maker() == Maker::Intel { xefg::window(usual, queue, window, desc) } else { None }
}

/// The factory and queue for the window's buffers: Skodar's proxy factory and queue when it runs, else the usual factory with the
/// host's queue. The flag says whether the factory is Streamline's proxy.
pub(crate) fn window_factory(usual: &IDXGIFactory2, queue: &ID3D12CommandQueue) -> (IDXGIFactory2, ID3D12CommandQueue, bool) {
    if skodar_mode() {
        if let Some((factory, proxy_queue)) = skodar::swap_chain_factory(usual) {
            return (factory, proxy_queue, true);
        }
        return (usual.clone(), queue.clone(), false);
    }
    (factory(usual).unwrap_or_else(|| usual.clone()), queue.clone(), false)
}

/// The window's swap chain was made: Skodar learns whether it went through the proxy.
pub(crate) fn swap_chain_made(proxied: bool, error: Option<&windows::core::Error>) {
    if skodar_mode() {
        skodar::swap_chain_made(proxied, error);
    } else if let Some(e) = error.filter(|_| can_generate()) {
        WITHOUT.store(true, Relaxed);
        nothing_between(format!("it cannot make the window's buffers ({e})"));
    }
}

/// The window's buffers are about to be made again: there are no pictures between until the first frames after that.
pub(crate) fn resizing() {
    apart::again();
    FIELD_REFUSED.store(false, Relaxed);
    if skodar_mode() {
        skodar::resizing();
    } else if maker() == Maker::Intel {
        xefg::resizing();
    } else if let Some(its) = between().filter(|_| can_generate()) {
        NOW.lock().unwrap_or_else(PoisonError::into_inner).get_or_insert_default().rests(its);
    }
}

/// Whether the next present's frame is to come with its picture and its interface apart ([`before_present`]).
pub(crate) fn wants_apart() -> bool {
    generates() && apart::wanted() && numbers::waits()
}

/// What makes the window's buffers, so that pictures can be put between those shown. `None`: the usual does.
fn factory(usual: &IDXGIFactory2) -> Option<IDXGIFactory2> {
    let library = LIBRARY.get().filter(|_| can_generate())?;
    let mut raw = usual.clone().into_raw();
    // SAFETY: the library puts an object of its own there, which has the count of the one it was given.
    let code = unsafe { (library.upgrade)(&mut raw) };
    // SAFETY: as above.
    let ours = (!raw.is_null()).then(|| unsafe { IDXGIFactory2::from_raw(raw) });
    if code != 0 {
        WITHOUT.store(true, Relaxed);
        nothing_between(format!("it does not take the window ({}, {code})", abi::result_name(code)));
        return None;
    }
    ours
}

fn token(n: u64) -> Option<*mut abi::FrameToken> {
    let mut token = std::ptr::null_mut();
    // (It takes 0 for no number.)
    let index = (n as u32).max(1);
    // SAFETY: the library's function, with places that live for the call.
    let code = unsafe { (LIBRARY.get()?.token)(&mut token, &index) };
    (code == 0 && !token.is_null()).then_some(token)
}

/// Frame `n` is at this place of its way.
fn mark(n: u64, place: u32) {
    match maker() {
        Maker::Skodar => return skodar::reflex_marker(n, place),
        Maker::Intel => return xefg::mark(n, place),
        Maker::Streamline => {}
    }
    if let (Some(parts), Some(token)) = (PARTS.get(), token(n)) {
        // SAFETY: the library's function and a number of its.
        unsafe { (parts.mark)(place, token) };
    }
}

/// Waits until it is time for the update of frame `n`.
fn sleep(n: u64) {
    if !there() {
        return;
    }
    let since = Instant::now();
    if skodar_mode() {
        skodar::reflex_sleep(n);
    } else if maker() == Maker::Intel {
        xefg::sleep(n);
    } else if let (Some(parts), Some(token)) = (PARTS.get(), token(n)) {
        // SAFETY: as above.
        unsafe { (parts.sleep)(token) };
    }
    delay::held(since.elapsed());
}

/// What frame generation wants to know of a picture.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Scene {
    /// The size it was drawn in.
    pub(crate) drawn: [u32; 2],
    pub(crate) jitter: [f32; 2],
    /// From what the motion texture says to pixels of that size.
    pub(crate) motion_scale: [f32; 2],
    /// The nearest and the farthest that is seen, in either order.
    pub(crate) planes: [f32; 2],
    /// How far one sees from top to bottom, in radians.
    pub(crate) angle: f32,
    pub(crate) depth_inverted: bool,
    pub(crate) motion_jittered: bool,
    /// Nothing of the pictures before is of use.
    pub(crate) reset: bool,
}

type Matrix = [[f32; 4]; 4];
const STILL: Matrix = [[1.0, 0.0, 0.0, 0.0], [0.0, 1.0, 0.0, 0.0], [0.0, 0.0, 1.0, 0.0], [0.0, 0.0, 0.0, 1.0]];

/// From the camera's space to the picture and back, for rows of four; forward is +z. And the farthest, as a number.
fn projection([a, b]: [f32; 2], angle: f32, [width, height]: [u32; 2], inverted: bool) -> Option<(Matrix, Matrix, f32)> {
    const ENDLESS: f64 = 1e30;
    let (near, far) = (f64::from(a.min(b)), f64::from(a.max(b)));
    let aspect = f64::from(width) / f64::from(height.max(1));
    let angle = f64::from(angle);
    if !(near.is_finite() && !far.is_nan() && near > 0.0 && near < far.min(ENDLESS) && angle > 0.01 && angle < 3.1 && aspect > 0.1 && aspect < 10.0) {
        return None;
    }
    let y = 1.0 / (angle * 0.5).tan();
    let x = y / aspect;
    let (p, q) = match (far >= ENDLESS, inverted) {
        (false, false) => (far / (far - near), -near * far / (far - near)),
        (false, true) => (-near / (far - near), near * far / (far - near)),
        (true, false) => (1.0, -near),
        (true, true) => (0.0, near),
    };
    let to = [[x, 0.0, 0.0, 0.0], [0.0, y, 0.0, 0.0], [0.0, 0.0, p, 1.0], [0.0, 0.0, q, 0.0]];
    let from = [[1.0 / x, 0.0, 0.0, 0.0], [0.0, 1.0 / y, 0.0, 0.0], [0.0, 0.0, 0.0, 1.0 / q], [0.0, 0.0, 1.0, -p / q]];
    let short = |m: [[f64; 4]; 4]| m.map(|row| row.map(|v| v as f32));
    Some((short(to), short(from), far.min(ENDLESS) as f32))
}

/// The number of the last frame that was described.
static DESCRIBED: AtomicU64 = AtomicU64::new(0);

/// Says of the frame being drawn how far away everything is and where it moved. The library copies both textures in `list`; they are in the layout
/// `COMMON` before and after it.
pub(crate) fn describe(list: &ID3D12GraphicsCommandList7, depth: &ID3D12Resource, motion: &ID3D12Resource, scene: &Scene) {
    let n = drawn();
    if !generates() || n == 0 {
        return;
    }
    // (One that was not described lies between the last one and this.)
    let missed = DESCRIBED.load(Relaxed) + 1 != n;
    let (camera, reset) = camera::next(scene, scene.reset || missed);
    let scene = &Scene { reset, ..*scene };
    let kept = match maker() {
        Maker::Skodar => Some(skodar::describe(list, depth, motion, scene, camera)),
        Maker::Intel => Some(xefg::describe(list, depth, motion, scene, camera)),
        Maker::Streamline => None,
    };
    if let Some(kept) = kept {
        if kept {
            DESCRIBED.store(n, Relaxed);
        }
        return;
    }
    if let Err(why) = tell(n, list, depth, motion, scene, camera) {
        static SAID: std::sync::Once = std::sync::Once::new();
        SAID.call_once(|| tracing::warn!("Streamline: a frame without frame generation: {why}; {scene:?}"));
    }
}

/// Puts the engine's camera in the place of one that stands still.
fn seen_by(camera: Option<camera::Camera>, constants: &mut abi::Constants) {
    let Some(c) = camera else { return };
    (constants.camera_view_to_clip, constants.clip_to_camera_view) = (c.to_clip, c.from_clip);
    (constants.clip_to_prev_clip, constants.prev_clip_to_clip) = (c.to_before, c.from_before);
    (constants.camera_pos, constants.camera_up, constants.camera_right, constants.camera_fwd) = (c.at, c.up, c.right, c.forward);
    (constants.camera_near, constants.camera_far, constants.camera_fov, constants.camera_aspect_ratio) = (c.near, c.far, c.angle, c.aspect);
}

fn tell(
    n: u64,
    list: &ID3D12GraphicsCommandList7,
    depth: &ID3D12Resource,
    motion: &ID3D12Resource,
    scene: &Scene,
    camera: Option<camera::Camera>,
) -> Result<(), String> {
    let library = LIBRARY.get().ok_or("it is not there")?;
    let (to_clip, from_clip, far) = projection(scene.planes, scene.angle, scene.drawn, scene.depth_inverted).ok_or("no camera is like this")?;
    let token = token(n).ok_or("there is no number for it")?;
    let mut constants = abi::Constants {
        base: abi::BaseStructure::new(abi::CONSTANTS, 2),
        camera_view_to_clip: to_clip,
        clip_to_camera_view: from_clip,
        clip_to_lens_clip: STILL,
        // (What the camera did is in the motion texture, too: this is for when the engine's is not known.)
        clip_to_prev_clip: STILL,
        prev_clip_to_clip: STILL,
        jitter_offset: scene.jitter,
        mvec_scale: std::array::from_fn(|i| scene.motion_scale[i] / scene.drawn[i].max(1) as f32),
        camera_pinhole_offset: [0.0; 2],
        camera_pos: [0.0; 3],
        camera_up: [0.0, 1.0, 0.0],
        camera_right: [1.0, 0.0, 0.0],
        camera_fwd: [0.0, 0.0, 1.0],
        camera_near: scene.planes[0].min(scene.planes[1]),
        camera_far: far,
        camera_fov: scene.angle,
        camera_aspect_ratio: scene.drawn[0] as f32 / scene.drawn[1].max(1) as f32,
        motion_vectors_invalid_value: abi::INVALID_FLOAT,
        depth_inverted: abi::boolean(scene.depth_inverted),
        camera_motion_included: abi::TRUE,
        motion_vectors_3d: abi::FALSE,
        // (It is switched on some frames after the last break ([`Now::turn`]), and what it kept from before that is of no use for the first picture then.)
        reset: abi::boolean(scene.reset || !ON.load(Relaxed)),
        orthographic_projection: abi::FALSE,
        motion_vectors_dilated: abi::FALSE,
        motion_vectors_jittered: abi::boolean(scene.motion_jittered),
        min_relative_linear_depth_object_separation: 40.0,
    };
    seen_by(camera, &mut constants);
    let state = D3D12_RESOURCE_STATE_COMMON.0 as u32;
    let mut depth = abi::Resource::from_d3d12_texture(depth, state);
    let mut motion = abi::Resource::from_d3d12_texture(motion, state);
    let part = abi::Extent::sized(scene.drawn);
    let tags = [
        abi::ResourceTag::new(&mut depth, abi::BUFFER_DEPTH, abi::ONLY_VALID_NOW, part),
        abi::ResourceTag::new(&mut motion, abi::BUFFER_MOTION_VECTORS, abi::ONLY_VALID_NOW, part),
    ];
    // SAFETY: the library's functions; an open list, textures that live until it has run, and descriptions that live for the calls.
    unsafe {
        checked((library.constants)(&constants, token, &VIEW), "its camera is not taken")?;
        checked((library.tag)(token, &VIEW, tags.as_ptr(), tags.len() as u32, list.as_raw()), "its textures are not taken")?;
    }
    DESCRIBED.store(n, Relaxed);
    numbers::described(n);
    Ok(())
}

/// So often the library may refuse to put pictures between two before it is not asked any more.
const TRIES: u32 = 3;

/// The distortion field's tag. Streamline holds a `VALID_UNTIL_PRESENT` tag
/// until it is given another, so a frame no field describes has to clear it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct FieldState {
    field_tagged: bool,
    field_refused: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum FieldTag {
    Set,
    Clear,
    Leave,
}

impl FieldState {
    fn tag(&self, recorded: bool) -> FieldTag {
        if recorded {
            FieldTag::Set
        } else if self.field_tagged {
            FieldTag::Clear
        } else {
            FieldTag::Leave
        }
    }

    fn sent(&mut self, tag: FieldTag, ok: bool) {
        match tag {
            FieldTag::Set => {
                self.field_tagged = true;
                self.field_refused |= !ok;
            }
            FieldTag::Clear if ok => self.field_tagged = false,
            FieldTag::Clear | FieldTag::Leave => {}
        }
    }
}

/// What frame generation does now, and what came of it since the log heard of it last.
#[derive(Default)]
struct Now {
    on: bool,
    /// Frames in a row that were described.
    row: u32,
    /// The most the card makes between two; 0: nobody asked yet.
    most: u32,
    refused: u32,
    frames: u64,
    shown: u64,
    status: u32,
    /// The options it has: pictures between two, the window's size and format, the picture's without the interface.
    has: (u32, [u32; 2], i32, u32),
    apart: apart::Row,
    /// The last frame came with both.
    had: bool,
    /// Frame Warp's distortion field tag state.
    field: FieldState,
    /// Recently tagged distortion fields kept alive until DLSS-G finishes reading them.
    kept_fields: std::collections::VecDeque<crate::render::framewarp::field::Field>,
}

static NOW: Mutex<Option<Now>> = Mutex::new(None);
/// [`Now::on`], for whoever describes a frame.
static ON: AtomicBool = AtomicBool::new(false);
/// What the last report counted, for tests: frames of the engine's, and pictures shown.
static LAST: [AtomicU32; 2] = [const { AtomicU32::new(0) }; 2];

fn counted(frames: u64, shown: u64) {
    LAST[0].store(frames as u32, Relaxed);
    LAST[1].store(shown as u32, Relaxed);
}

/// How many pictures the window shows for each of the engine's frames lately (the bits of an f32; nought: nothing is put between them).
static EACH: AtomicU32 = AtomicU32::new(0);

/// Exact SDK shown-frame samples `(when, num_frames_actually_presented)` over the last 1 second.
static SHOWN_WINDOW: std::sync::LazyLock<std::sync::Mutex<std::collections::VecDeque<(Instant, u32)>>> =
    std::sync::LazyLock::new(|| std::sync::Mutex::new(std::collections::VecDeque::with_capacity(256)));

/// The window has shown so many for the engine's last frame (exact SDK count; nought: nothing is put between).
fn showed(pictures: u32) {
    EACH.store((pictures as f32).to_bits(), Relaxed);
    let now = Instant::now();
    let mut win = SHOWN_WINDOW.lock().unwrap_or_else(|e| e.into_inner());
    if pictures == 0 {
        win.clear();
    } else {
        win.push_back((now, pictures));
        while win.front().is_some_and(|&(t, _)| now.saturating_duration_since(t) > std::time::Duration::from_secs(1)) {
            win.pop_front();
        }
    }
}

/// How many pictures the window shows for each of the engine's frames; none: only those.
pub(crate) fn shown_for_each() -> Option<f32> {
    Some(f32::from_bits(EACH.load(Relaxed))).filter(|&each| each > 1.0)
}

/// Exact sum of SDK shown frames over the last 1 second (only when FG actually generated extra frames in that second).
pub(crate) fn shown_over_second() -> Option<f32> {
    let now = Instant::now();
    let mut win = SHOWN_WINDOW.lock().unwrap_or_else(|e| e.into_inner());
    while win.front().is_some_and(|&(t, _)| now.saturating_duration_since(t) > std::time::Duration::from_secs(1)) {
        win.pop_front();
    }
    let frames = win.len() as u64;
    if frames == 0 {
        return None;
    }
    let total: u64 = win.iter().map(|&(_, n)| u64::from(n)).sum();
    (total > frames).then_some(total as f32)
}

/// A present of the window's comes next: its frame's number (0: there is none). `apart`: if [`wants_apart`] asked for it, and there is an interface.
pub(crate) fn before_present(
    size: [u32; 2],
    format: DXGI_FORMAT,
    buffers: u32,
    apart: Option<&Apart>,
    warp_field: Option<crate::render::framewarp::field::Field>,
    warp_field_failed: bool,
) -> u64 {
    settles_reflex();
    if skodar_mode() {
        let (n, described) = numbers::presents();
        mark(n, abi::RENDER_SUBMIT_END);
        skodar::present(n, described, size, buffers, BETWEEN.load(Relaxed), apart);
        mark(n, abi::PRESENT_START);
        return n;
    }
    if maker() == Maker::Intel {
        if !there() {
            return 0;
        }
        let (n, described) = numbers::presents();
        mark(n, abi::RENDER_SUBMIT_END);
        xefg::present(n, described, size, format, BETWEEN.load(Relaxed), apart);
        mark(n, abi::PRESENT_START);
        return n;
    }
    if PARTS.get().is_none() {
        return 0;
    }
    let (n, described) = numbers::presents();
    mark(n, abi::RENDER_SUBMIT_END);
    if let Some(its) = between().filter(|_| can_generate()) {
        let mut now = NOW.lock().unwrap_or_else(PoisonError::into_inner);
        let now = now.get_or_insert_default();
        if generates() {
            let apart = now.gives(n, apart.filter(|_| described), size);
            now.tag_field(n, warp_field.filter(|_| described), warp_field_failed, size);
            now.turn(its, described, size, format, buffers, apart);
        } else {
            now.rests(its);
        }
    }
    mark(n, abi::PRESENT_START);
    n
}

/// It is over.
pub(crate) fn after_present(n: u64) {
    if n == 0 {
        return;
    }
    if skodar_mode() {
        skodar::presented();
        mark(n, abi::PRESENT_END);
    } else if maker() == Maker::Intel {
        mark(n, abi::PRESENT_END);
        xefg::presented();
        return;
    } else {
        mark(n, abi::PRESENT_END);
        if let Some(its) = between().filter(|_| can_generate()) {
            let mut now = NOW.lock().unwrap_or_else(PoisonError::into_inner);
            now.get_or_insert_default().count(its);
        }
    }
    let measured = if skodar_mode() { skodar::reflex_measured() } else { PARTS.get().and_then(|parts| parts.measured) };
    if let Some(measured) = measured {
        delay::asks(measured, shown_for_each(), Instant::now());
    }
}

/// How long what the player does is on its way to the finished picture, and to the screen (milliseconds). None: Reflex is not there, or said nothing lately.
pub(crate) fn input_delay() -> Option<[f32; 2]> {
    delay::lately(Instant::now())
}

impl Now {
    /// Gives the library the frame's picture and interface apart, or takes away the last frame's. What the options are to say of it.
    fn gives(&mut self, n: u64, both: Option<&Apart>, size: [u32; 2]) -> u32 {
        let format = match (LIBRARY.get(), both.is_some() || self.had) {
            (Some(library), true) => token(n).map_or(0, |token| apart::give(library.tag, token, both, size)),
            _ => 0,
        };
        self.had = format != 0;
        self.apart.next(format)
    }

    /// Tags or clears Frame Warp's bidirectional distortion field for DLSS-G.
    fn tag_field(
        &mut self,
        n: u64,
        field: Option<crate::render::framewarp::field::Field>,
        failed: bool,
        size: [u32; 2],
    ) {
        let was_refused = self.field.field_refused;
        self.field.field_refused |= failed;
        let field_tag = self.field.tag(field.is_some());
        if field_tag != FieldTag::Leave
            && let (Some(library), Some(tok)) = (LIBRARY.get(), token(n))
        {
            let mut field_res = field.as_ref().map(|f| {
                abi::Resource::from_d3d12_texture(&f.texture, crate::render::framewarp::field::REST.0 as u32)
            });
            let extent = abi::Extent::sized(field.as_ref().map_or(size, |f| f.size));
            let tag = abi::ResourceTag::new(
                field_res.as_mut().map_or(std::ptr::null_mut(), std::ptr::from_mut),
                abi::BUFFER_BIDIRECTIONAL_DISTORTION_FIELD,
                abi::VALID_UNTIL_PRESENT,
                extent,
            );
            // SAFETY: live distortion field texture (or null to clear), open frame token.
            let code = unsafe { (library.tag)(tok, &VIEW, &tag, 1, std::ptr::null_mut()) };
            self.field.sent(field_tag, code == abi::RESULT_OK);
            if code != abi::RESULT_OK && !was_refused {
                tracing::warn!(
                    "Streamline: refused Frame Warp distortion field ({}, {code}); pausing Frame Warp with FG until resize",
                    abi::result_name(code)
                );
            }
            if let Some(f) = field {
                while self.kept_fields.len() >= 6 {
                    self.kept_fields.pop_front();
                }
                self.kept_fields.push_back(f);
            }
        }
        if self.field.field_refused {
            FIELD_REFUSED.store(true, Relaxed);
        }
    }

    /// No pictures between until so many frames in a row were described again.
    fn rests(&mut self, its: &Between) {
        (self.row, self.had, self.apart) = (0, false, apart::Row::default());
        self.field = FieldState::default();
        self.kept_fields.clear();
        FIELD_REFUSED.store(false, Relaxed);
        ON.store(false, Relaxed);
        if std::mem::take(&mut self.on) {
            // SAFETY: the library's function, with a description that lives for the call.
            unsafe { (its.options)(&VIEW, &abi::DlssgOptions::new(abi::DLSSG_OFF)) };
        }
    }

    fn options(&self, on: bool, between: u32, [width, height]: [u32; 2], format: DXGI_FORMAT, buffers: u32) -> abi::DlssgOptions {
        let mut o = abi::DlssgOptions::new(if on { abi::DLSSG_ON } else { abi::DLSSG_OFF });
        o.num_frames_to_generate = between.max(1);
        // (Menus come and go; its memory stays.)
        o.flags = abi::DLSSG_RETAIN_RESOURCES_WHEN_OFF;
        o.num_back_buffers = buffers;
        (o.color_width, o.color_height, o.color_buffer_format) = (width, height, format.0 as u32);
        o
    }

    /// On as long as frames are described, but for the first few, and off at once without.
    fn turn(&mut self, its: &Between, described: bool, size: [u32; 2], format: DXGI_FORMAT, buffers: u32, apart: u32) {
        const ENOUGH: u32 = 4;
        self.row = if described { self.row + 1 } else { 0 };
        let on = self.row >= ENOUGH && self.refused < TRIES;
        let wanted = BETWEEN.load(Relaxed);
        let has = (wanted.min(self.most.max(1)), size, format.0, apart);
        if on == self.on && (!on || has == self.has) {
            return;
        }
        if on && self.most == 0 {
            unlock::open();
            let mut state = abi::DlssgState::default();
            // SAFETY: the library's function, with places that live for the call.
            let code = unsafe { (its.state)(&VIEW, &mut state, &self.options(true, wanted, size, format, buffers)) };
            let says = if code == 0 { state.num_frames_to_generate_max.max(1) } else { 1 };
            // (What makes them may be there only since it was asked.)
            self.most = unlock::open().unwrap_or(0).max(says);
            tracing::info!(
                "Streamline: this card makes up to {} pictures between two; about {} MiB of its memory",
                self.most,
                state.estimated_vram_usage_in_bytes >> 20
            );
        }
        let between = wanted.min(self.most.max(1));
        let mut options = self.options(on, between, size, format, buffers);
        let (code, laid) = apart::ask(if on { apart } else { 0 }, |apart| {
            apart::tell(&mut options, apart);
            // SAFETY: as above.
            unsafe { (its.options)(&VIEW, &options) }
        });
        // (The one is only a warning: it is close to the end of the card's memory.)
        if code == 0 || code == abi::RESULT_WARN_OUT_OF_VRAM {
            (self.on, self.has) = (on, (between, size, format.0, apart));
            ON.store(on, Relaxed);
            // (... or only now. The next frame asks for more then, unless more were refused before.)
            if on && self.refused == 0 {
                self.most = unlock::open().unwrap_or(0).max(self.most);
            }
            let over = if laid == 0 { "" } else { ", with the interface laid over its pictures" };
            let less = if wanted > between { format!(" (and not {}x: this card makes no more)", wanted + 1) } else { String::new() };
            tracing::info!("Streamline: frame generation is {}", if on { format!("on, {}x{less}{over}", between + 1) } else { "off".into() });
        } else {
            self.refused += 1;
            tracing::warn!("Streamline: frame generation is not switched {} ({}, {code})", if on { "on" } else { "off" }, abi::result_name(code));
            // (Where several between two are refused, one may be taken.)
            self.most = 1;
            if self.refused == TRIES {
                nothing_between(format!("NVIDIA's library refuses it ({}, {code})", abi::result_name(code)));
            }
        }
    }

    fn count(&mut self, its: &Between) {
        const EVERY: u64 = 600;
        if !self.on {
            showed(0);
            return;
        }
        let mut state = abi::DlssgState::default();
        // SAFETY: the library's function; without options it says what was shown since it was asked last.
        if unsafe { (its.state)(&VIEW, &mut state, std::ptr::null()) } != 0 {
            return;
        }
        self.frames += 1;
        self.shown += u64::from(state.num_frames_actually_presented);
        showed(state.num_frames_actually_presented);
        if state.status != self.status {
            self.status = state.status;
            tracing::warn!("Streamline: frame generation says {}", abi::dlssg_status_text(state.status));
        }
        counted(self.frames, self.shown);
        if self.frames == EVERY / 5 || self.frames.is_multiple_of(EVERY) {
            tracing::info!("Streamline: {} pictures shown for the last {} frames ({:.2} for each)", self.shown, self.frames, self.shown as f64 / self.frames as f64);
            if self.frames.is_multiple_of(EVERY) {
                (self.frames, self.shown) = (0, 0);
            }
        }
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// For a test with a card: everything as in a game that wants `between` pictures.
    pub(crate) fn begin_for_test(program: &Path, between: u32) {
        begin(program, Wish { reflex: 1, between, maker: Maker::default() });
    }

    /// ... from Intel's library.
    pub(crate) fn begin_with_intel(program: &Path, between: u32) {
        begin(program, Wish { reflex: 1, between, maker: Maker::Intel });
    }

    /// Frames of the engine's and pictures shown, since the last report.
    pub(crate) fn seen() -> [u32; 2] {
        LAST.each_ref().map(|n| n.load(Relaxed))
    }

    #[test]
    fn the_player_is_understood() {
        let wish = |r, g| {
            let w = Wish::of(r, g);
            (w.reflex, w.between)
        };
        assert_eq!(wish(None, None), (0, 0));
        assert_eq!(wish(Some("on"), None), (1, 0));
        assert_eq!(wish(Some(" BOOST "), Some("2x")), (2, 1));
        assert_eq!(wish(Some("off"), Some("4x")), (1, 3), "there is none without Reflex");
        assert_eq!(wish(None, Some("6x")), (1, MOST as u32));
        assert_eq!(wish(Some("off"), Some("off")), (0, 0));
        assert_eq!(wish(None, Some("9x")), (0, 0));
    }

    #[test]
    fn every_choice_has_its_maker() {
        let generator = larp_game::settings::SETTINGS.iter().find(|s| s.target == Target::FrameGenerator).unwrap();
        let makers: Vec<_> = generator.choices.iter().map(|c| (c.text, Maker::of(Some(c.value as f64)))).collect();
        assert_eq!(makers, [("dlss", Maker::Streamline), ("skodar", Maker::Skodar), ("xess", Maker::Intel)]);
        assert_eq!(Maker::of(None), Maker::Streamline);
    }

    #[test]
    fn pictures_shown_are_counted_for_each_frame() {
        showed(0);
        assert_eq!(shown_for_each(), None);
        (0..200).for_each(|_| showed(2));
        assert_eq!(shown_for_each(), Some(2.0));
        // Exact SDK count: a frame with 1 shown picture immediately reports no FG multiplier.
        showed(1);
        assert_eq!(shown_for_each(), None, "only the engine's");
        showed(4);
        assert_eq!(shown_for_each(), Some(4.0));
        showed(0);
        assert_eq!(shown_for_each(), None);
    }

    #[test]
    fn a_camera_goes_to_the_picture_and_back() {
        let times = |a: Matrix, b: Matrix| -> [[f64; 4]; 4] {
            std::array::from_fn(|r| std::array::from_fn(|c| (0..4).map(|k| f64::from(a[r][k]) * f64::from(b[k][c])).sum()))
        };
        for (planes, inverted) in [([0.15, 7000.0], true), ([7000.0, 0.15], true), ([0.2, f32::INFINITY], true), ([0.2, 900.0], false), ([0.2, f32::MAX], false)] {
            let (to, from, far) = projection(planes, 0.9, [2560, 1440], inverted).unwrap();
            assert!(far.is_finite());
            for (r, row) in times(to, from).iter().enumerate() {
                for (c, v) in row.iter().enumerate() {
                    assert!((v - f64::from(u8::from(r == c))).abs() < 1e-4, "{planes:?} {inverted}: {row:?}");
                }
            }
            // What is nearest has the depth 1 if that is the other way round, else 0.
            let near = planes[0].min(planes[1]);
            assert!((to[2][2] + to[3][2] / near - f32::from(u8::from(inverted))).abs() < 1e-3);
        }
        for (planes, angle) in [([0.0, 10.0], 1.0), ([f32::NAN, 10.0], 1.0), ([0.1, 10.0], 0.0), ([0.1, 10.0], f32::NAN), ([5.0, 5.0], 1.0)] {
            assert!(projection(planes, angle, [16, 9], true).is_none(), "{planes:?} {angle}");
        }
    }
}
