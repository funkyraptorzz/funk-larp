//! NVIDIA's NGX, which has DLSS.
//!
//! Its core comes with the driver and is called by function pointers: nothing of NVIDIA's is part of this program. The model (`nvngx_dlss.dll`) lies in a
//! folder beside the program. What the core is told goes through a map of names and values, a C++ object whose table of functions has one of two
//! orders; which, is tried at the start ([`probe`]).
//!
//! From LMB 0.8.1 (`larp-gpu`'s `dlss.rs`, GPL-3.0-or-later; larp-more-better and those it credits), without ray reconstruction and other upscalers.
use std::ffi::{CStr, c_void};
use std::mem::ManuallyDrop;
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use windows::Win32::Graphics::Direct3D12::*;
use windows::core::Interface;

use super::ffx::Create;

pub(crate) const MODEL: &str = "nvngx_dlss.dll";
/// The model that takes the noise out of traced light as well, if the player has put it there too. NGX loads it itself.
pub(crate) const RECONSTRUCTION: &str = "nvngx_dlssd.dll";

/// DLSS' model "M" (`NVSDK_NGX_DLSS_Hint_Render_Preset_M`), the usual one, as in Fidelity.
pub(crate) const PRESET_M: u32 = 13;

const VERSION: u32 = 0x15;
const SUPER_SAMPLING: i32 = 1;
const RAY_RECONSTRUCTION: i32 = 13;
/// NVIDIA NGX Feature ID 15 (`NVSDK_NGX_Feature_Reserved15` = Reflex 2 Latewarp).
const LATEWARP: i32 = 15;
/// NVIDIA NGX Feature ID 18 (`NVSDK_NGX_Feature_Reserved18` = DLSS 5 Neural Rendering).
pub(super) const NEURAL_RENDERING: i32 = 18;
pub(super) const NGX_VERSION_API: u32 = VERSION;
/// Ray Reconstruction's model "F".
const PRESET_F: u32 = 6;

const IS_HDR: i32 = 1 << 0;
const MOTION_LOW_RES: i32 = 1 << 1;
const MOTION_JITTERED: i32 = 1 << 2;
const INVERTED_DEPTH: i32 = 1 << 3;
const EXPOSES_ITSELF: i32 = 1 << 6;

pub(super) fn succeeded(result: u32) -> bool {
    result & 0xFFF0_0000 != 0xBAD0_0000
}

/// A result as a message shows it, with the name `nvsdk_ngx_defs.h` has for it.
pub(super) fn said(result: u32) -> String {
    const NAMES: [&str; 19] = [
        "Fail",
        "FeatureNotSupported",
        "PlatformError",
        "FeatureAlreadyExists",
        "FeatureNotFound",
        "InvalidParameter",
        "ScratchBufferTooSmall",
        "NotInitialized",
        "UnsupportedInputFormat",
        "RWFlagMissing",
        "MissingInput",
        "UnableToInitializeFeature",
        "OutOfDate",
        "OutOfGPUMemory",
        "UnsupportedFormat",
        "UnableToWriteToAppDataPath",
        "UnsupportedParameter",
        "Denied",
        "NotImplemented",
    ];
    match NAMES.get((result ^ 0xBAD0_0000) as usize) {
        Some(name) => format!("{name}, {result:#x}"),
        None => format!("{result:#x}"),
    }
}

#[repr(C)]
pub(super) struct Params {
    table: *const usize,
}

type Init = unsafe extern "C" fn(*const u8, i32, *const u8, *const u16, *mut c_void, u32, *const Info) -> u32;
type Get = unsafe extern "C" fn(*mut *mut Params) -> u32;
type Destroy = unsafe extern "C" fn(*mut Params) -> u32;
pub(super) type Make = unsafe extern "C" fn(*mut c_void, i32, *mut Params, *mut *mut c_void) -> u32;
pub(super) type Evaluate = unsafe extern "C" fn(*mut c_void, *const c_void, *const Params, *const c_void) -> u32;
pub(super) type Release = unsafe extern "C" fn(*mut c_void) -> u32;

/// `NVSDK_NGX_FeatureCommonInfo`.
#[repr(C)]
struct Info {
    folders: *const *const u16,
    count: u32,
    internal: *mut c_void,
    log: *const c_void,
    level: u32,
    others_off: bool,
}

/// Where the functions for each kind of value are in a map's table.
#[derive(Clone, Copy, Debug)]
struct Layout {
    set_pointer: usize,
    set_u32: usize,
    set_i32: usize,
    set_f32: usize,
    set_resource: usize,
    get_u32: usize,
    get_i32: usize,
    get_f32: usize,
}

const LAYOUTS: [Layout; 2] = [
    Layout { set_pointer: 0, set_u32: 4, set_i32: 3, set_f32: 6, set_resource: 1, get_u32: 12, get_i32: 11, get_f32: 14 },
    Layout { set_pointer: 7, set_u32: 3, set_i32: 4, set_f32: 1, set_resource: 6, get_u32: 11, get_i32: 12, get_f32: 9 },
];

/// A map of the core's, destroyed at the end.
pub(super) struct Map {
    pub(super) params: *mut Params,
    layout: Layout,
    destroy: Destroy,
}

// SAFETY: only accessed under the caller's mutex and `Ngx::one_at_a_time()`.
unsafe impl Send for Map {}

impl Map {
    /// # Safety
    /// `get` and `destroy` are the core's.
    unsafe fn new(get: Get, destroy: Destroy, layout: Layout) -> Result<Map, String> {
        let mut params = std::ptr::null_mut();
        // SAFETY: the caller's.
        let result = unsafe { get(&mut params) };
        if !succeeded(result) || params.is_null() {
            return Err(format!("NGX gives no map of values ({})", said(result)));
        }
        Ok(Map { params, layout, destroy })
    }

    fn at(&self, i: usize) -> usize {
        // SAFETY: a live map; its table has 17 places, and all of `LAYOUTS` are below that.
        unsafe { (*self.params).table.add(i).read() }
    }

    pub(super) fn set_u32(&self, name: &CStr, v: u32) {
        // SAFETY: the table's function for this kind, a live map and a whole name.
        unsafe { std::mem::transmute::<usize, unsafe extern "C" fn(*mut Params, *const i8, u32)>(self.at(self.layout.set_u32))(self.params, name.as_ptr(), v) };
    }

    pub(super) fn set_i32(&self, name: &CStr, v: i32) {
        // SAFETY: as above.
        unsafe { std::mem::transmute::<usize, unsafe extern "C" fn(*mut Params, *const i8, i32)>(self.at(self.layout.set_i32))(self.params, name.as_ptr(), v) };
    }

    pub(super) fn set_f32(&self, name: &CStr, v: f32) {
        // SAFETY: as above.
        unsafe { std::mem::transmute::<usize, unsafe extern "C" fn(*mut Params, *const i8, f32)>(self.at(self.layout.set_f32))(self.params, name.as_ptr(), v) };
    }

    pub(super) fn set_resource(&self, name: &CStr, v: Option<&ID3D12Resource>) {
        let v = v.map_or(std::ptr::null_mut(), |r| r.as_raw());
        // SAFETY: as above; the map does not hold on to the resource.
        unsafe {
            std::mem::transmute::<usize, unsafe extern "C" fn(*mut Params, *const i8, *mut c_void)>(self.at(self.layout.set_resource))(self.params, name.as_ptr(), v)
        };
    }

    /// (The map keeps the address, not what is there: that has to last until the core has read it.)
    fn set_pointer(&self, name: &CStr, v: *const c_void) {
        // SAFETY: as above.
        unsafe { std::mem::transmute::<usize, unsafe extern "C" fn(*mut Params, *const i8, *const c_void)>(self.at(self.layout.set_pointer))(self.params, name.as_ptr(), v) };
    }

    fn get(&self, i: usize, name: &CStr) -> Option<u32> {
        let mut out = 0u64;
        // SAFETY: as above; every kind has eight bytes at the most.
        let result = unsafe { std::mem::transmute::<usize, unsafe extern "C" fn(*const Params, *const i8, *mut u64) -> u32>(self.at(i))(self.params, name.as_ptr(), &mut out) };
        succeeded(result).then_some(out as u32)
    }
}

impl Drop for Map {
    fn drop(&mut self) {
        // SAFETY: a map of the core's that nobody else has.
        unsafe { (self.destroy)(self.params) };
    }
}

/// The order of the maps' functions: values set and read back.
///
/// # Safety
/// The functions are the core's.
unsafe fn probe(get: Get, destroy: Destroy) -> Result<Layout, String> {
    for layout in LAYOUTS {
        // SAFETY: the caller's.
        let map = unsafe { Map::new(get, destroy, layout)? };
        map.set_u32(c"hustler.probe.u32", 0x1234_5678);
        map.set_f32(c"hustler.probe.f32", 2.5);
        if map.get(layout.get_u32, c"hustler.probe.u32") == Some(0x1234_5678) && map.get(layout.get_f32, c"hustler.probe.f32") == Some(2.5f32.to_bits()) {
            return Ok(layout);
        }
    }
    Err("NGX's maps of values have an order nobody here knows".into())
}

fn wide(s: &std::ffi::OsStr) -> Vec<u16> {
    use std::os::windows::ffi::OsStrExt;
    s.encode_wide().chain([0]).collect()
}

/// The folder a driver's key names for the core.
fn registered(key: &str, value: &str) -> Option<String> {
    use windows_sys::Win32::System::Registry::{HKEY_LOCAL_MACHINE, RRF_RT_REG_SZ, RegGetValueW};
    let (key, value) = (wide(key.as_ref()), wide(value.as_ref()));
    let mut text = [0u16; 1024];
    let mut bytes = size_of_val(&text) as u32;
    // SAFETY: whole names, and room for so many bytes.
    let failed = unsafe { RegGetValueW(HKEY_LOCAL_MACHINE, key.as_ptr(), value.as_ptr(), RRF_RT_REG_SZ, std::ptr::null_mut(), text.as_mut_ptr().cast(), &mut bytes) };
    (failed == 0).then(|| String::from_utf16_lossy(text.split(|&c| c == 0).next().unwrap_or(&[])))
}

/// The driver's core, from the folders its keys name and from nowhere else.
fn core() -> Result<usize, String> {
    use windows_sys::Win32::System::LibraryLoader::{LOAD_WITH_ALTERED_SEARCH_PATH, LoadLibraryExW};
    let keys = [
        (r"SYSTEM\CurrentControlSet\Services\nvlddmkm\Parameters\NGXCore", "NGXPath"),
        (r"SYSTEM\CurrentControlSet\Services\nvlddmkm\NGXCore", "NGXPath"),
        (r"SOFTWARE\NVIDIA Corporation\Global\NGXCore", "FullPath"),
    ];
    let mut tried = Vec::new();
    for folder in keys.into_iter().filter_map(|(key, value)| registered(key, value)) {
        let path = Path::new(&folder).join("_nvngx.dll");
        // SAFETY: a whole path.
        let library = unsafe { LoadLibraryExW(wide(path.as_os_str()).as_ptr(), std::ptr::null_mut(), LOAD_WITH_ALTERED_SEARCH_PATH) };
        if !library.is_null() {
            return Ok(library as usize);
        }
        tried.push(path.display().to_string());
    }
    Err(if tried.is_empty() { "the driver has no NGX (no NVIDIA card?)".into() } else { format!("the driver's NGX does not load: {}", tried.join(", ")) })
}

pub(super) fn export(library: usize, name: &CStr) -> Result<usize, String> {
    // SAFETY: a library that is loaded, for good, and a whole name.
    unsafe { windows_sys::Win32::System::LibraryLoader::GetProcAddress(library as _, name.as_ptr().cast()) }
        .map(|f| f as usize)
        .ok_or_else(|| format!("the driver's NGX has no {}", name.to_string_lossy()))
}

/// The core, once it is ready and has DLSS for this card.
pub(crate) struct Ngx {
    capable: Get,
    allocate: Get,
    destroy: Destroy,
    make: Make,
    evaluate: Evaluate,
    release: Release,
    layout: Layout,
    /// Whether it has Ray Reconstruction for this card, or why not.
    reconstruction: Result<(), String>,
    /// The core takes one call at a time.
    calls: Mutex<()>,
}

impl Ngx {
    /// `models`: the folder with [`MODEL`]. `data`: where NGX may write. An error says why there is no DLSS.
    pub(crate) fn start(device: &ID3D12Device, models: &Path, data: &Path) -> Result<Ngx, String> {
        let model = models.join(MODEL);
        if !model.is_file() {
            return Err(format!("there is no {}", model.display()));
        }
        let core = core()?;
        // SAFETY: the core's functions, with the signatures of `nvsdk_ngx.h`.
        let (init, capable, allocate, destroy, make, evaluate, release) = unsafe {
            (
                std::mem::transmute::<usize, Init>(export(core, c"NVSDK_NGX_D3D12_Init_ProjectID")?),
                std::mem::transmute::<usize, Get>(export(core, c"NVSDK_NGX_D3D12_GetCapabilityParameters")?),
                std::mem::transmute::<usize, Get>(export(core, c"NVSDK_NGX_D3D12_AllocateParameters")?),
                std::mem::transmute::<usize, Destroy>(export(core, c"NVSDK_NGX_D3D12_DestroyParameters")?),
                std::mem::transmute::<usize, Make>(export(core, c"NVSDK_NGX_D3D12_CreateFeature")?),
                std::mem::transmute::<usize, Evaluate>(export(core, c"NVSDK_NGX_D3D12_EvaluateFeature")?),
                std::mem::transmute::<usize, Release>(export(core, c"NVSDK_NGX_D3D12_ReleaseFeature")?),
            )
        };
        // (For good: the core may look there at any time.)
        let mut dir_ptrs: Vec<*const u16> = vec![Box::leak(wide(models.as_os_str()).into_boxed_slice()).as_ptr()];
        if let Some(lw) = crate::render::framewarp::latewarp_search_dir()
            && Path::new(&lw) != models
        {
            dir_ptrs.push(Box::leak(wide(std::ffi::OsStr::new(&lw)).into_boxed_slice()).as_ptr());
        }
        let folders: &'static [*const u16] = Box::leak(dir_ptrs.into_boxed_slice());
        let info: &'static Info = Box::leak(Box::new(Info {
            folders: folders.as_ptr(),
            count: folders.len() as u32,
            internal: std::ptr::null_mut(),
            log: std::ptr::null(),
            level: 0,
            others_off: false,
        }));
        const PROJECT: &CStr = c"0b6c8f0e-6f0f-4c39-8f5e-6a4b7f1d2c93";
        // SAFETY: the core's function, whole texts, and a device that lives as long as the program.
        let result = unsafe { init(PROJECT.as_ptr().cast(), 0, c"1.0".as_ptr().cast(), wide(data.as_os_str()).as_ptr(), device.as_raw(), VERSION, info) };
        if !succeeded(result) {
            return Err(format!("NGX does not start ({})", said(result)));
        }
        // SAFETY: the core's functions.
        let (layout, map) = unsafe {
            let layout = probe(allocate, destroy)?;
            (layout, Map::new(capable, destroy, layout)?)
        };
        let number = |name| map.get(layout.get_i32, name);
        if number(c"SuperSampling.NeedsUpdatedDriver").is_some_and(|v| v != 0) {
            return Err("DLSS wants a newer driver".into());
        }
        if number(c"SuperSampling.Available") != Some(1) {
            let why = number(c"SuperSampling.FeatureInitResult").map_or("no reason given".into(), said);
            return Err(format!("this card has no DLSS ({why})"));
        }
        let reconstruction = if number(c"SuperSamplingDenoising.NeedsUpdatedDriver").is_some_and(|v| v != 0) {
            Err("it wants a newer driver".into())
        } else if number(c"SuperSamplingDenoising.Available") != Some(1) {
            Err(format!("this card has none ({})", number(c"SuperSamplingDenoising.FeatureInitResult").map_or("no reason given".into(), said)))
        } else if !models.join(RECONSTRUCTION).is_file() {
            Err(format!("there is no {}", models.join(RECONSTRUCTION).display()))
        } else {
            Ok(())
        };
        drop(map);
        Ok(Ngx { capable, allocate, destroy, make, evaluate, release, layout, reconstruction, calls: Mutex::new(()) })
    }

    /// Initializes the NGX core without requiring `nvngx_dlss.dll` (for Reflex 2
    /// Frame Warp when DLSS upscaling is disabled or FSR is selected).
    pub(crate) fn start_for_latewarp(device: &ID3D12Device, search_dir: &Path, data: &Path) -> Result<Ngx, String> {
        let core = core()?;
        // SAFETY: the core's functions, with the signatures of `nvsdk_ngx.h`.
        let (init, capable, allocate, destroy, make, evaluate, release) = unsafe {
            (
                std::mem::transmute::<usize, Init>(export(core, c"NVSDK_NGX_D3D12_Init_ProjectID")?),
                std::mem::transmute::<usize, Get>(export(core, c"NVSDK_NGX_D3D12_GetCapabilityParameters")?),
                std::mem::transmute::<usize, Get>(export(core, c"NVSDK_NGX_D3D12_AllocateParameters")?),
                std::mem::transmute::<usize, Destroy>(export(core, c"NVSDK_NGX_D3D12_DestroyParameters")?),
                std::mem::transmute::<usize, Make>(export(core, c"NVSDK_NGX_D3D12_CreateFeature")?),
                std::mem::transmute::<usize, Evaluate>(export(core, c"NVSDK_NGX_D3D12_EvaluateFeature")?),
                std::mem::transmute::<usize, Release>(export(core, c"NVSDK_NGX_D3D12_ReleaseFeature")?),
            )
        };
        let folders: &'static [*const u16; 1] = Box::leak(Box::new([Box::leak(wide(search_dir.as_os_str()).into_boxed_slice()).as_ptr()]));
        let info: &'static Info = Box::leak(Box::new(Info {
            folders: folders.as_ptr(),
            count: 1,
            internal: std::ptr::null_mut(),
            log: std::ptr::null(),
            level: 0,
            others_off: false,
        }));
        const PROJECT: &CStr = c"0b6c8f0e-6f0f-4c39-8f5e-6a4b7f1d2c93";
        // SAFETY: the core's function, whole texts, and a device that lives as long as the program.
        let result = unsafe { init(PROJECT.as_ptr().cast(), 0, c"1.0".as_ptr().cast(), wide(data.as_os_str()).as_ptr(), device.as_raw(), VERSION, info) };
        if !succeeded(result) {
            return Err(format!("NGX does not start ({})", said(result)));
        }
        // SAFETY: the core's functions.
        let layout = unsafe { probe(allocate, destroy)? };
        Ok(Ngx {
            capable,
            allocate,
            destroy,
            make,
            evaluate,
            release,
            layout,
            reconstruction: Err("not initialized for Ray Reconstruction".into()),
            calls: Mutex::new(()),
        })
    }

    /// Allocates a Reflex 2 Latewarp (NGX Feature 15) handle wrapper.
    pub(crate) fn latewarp(self: &Arc<Ngx>) -> Result<Latewarp, String> {
        let _one = self.one_at_a_time();
        // SAFETY: the core's functions.
        let map = unsafe { Map::new(self.allocate, self.destroy, self.layout)? };
        Ok(Latewarp {
            ngx: self.clone(),
            map: ManuallyDrop::new(map),
            handle: std::ptr::null_mut(),
            width: 0,
            height: 0,
            frame_id: 0,
            mats: [[0.0; 16]; 4],
            failed: false,
        })
    }

    /// Whether there is Ray Reconstruction, or why not.
    pub(crate) fn reconstruction(&self) -> Result<(), String> {
        self.reconstruction.clone()
    }

    pub(super) fn one_at_a_time(&self) -> MutexGuard<'_, ()> {
        self.calls.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub(super) fn allocate_map(&self) -> Result<Map, String> {
        // SAFETY: live NGX core pointers.
        unsafe { Map::new(self.allocate, self.destroy, self.layout) }
    }

    pub(super) fn capability_map(&self) -> Result<Map, String> {
        // SAFETY: live NGX core pointers.
        unsafe { Map::new(self.capable, self.destroy, self.layout) }
    }

    /// Probes NGX core capability parameters for DLSS 5 Neural Rendering (`DLSSNR.*`).
    pub(super) fn probe_nr(&self) -> (Option<i32>, Option<i32>, Option<u32>) {
        let _one = self.one_at_a_time();
        let Ok(map) = self.capability_map() else {
            return (None, None, None);
        };
        let avail = map.get(self.layout.get_i32, c"DLSSNR.Available").map(|v| v as i32);
        let needs = map.get(self.layout.get_i32, c"DLSSNR.NeedsUpdatedDriver").map(|v| v as i32);
        let init_res = map.get(self.layout.get_i32, c"DLSSNR.FeatureInitResult");
        (avail, needs, init_res)
    }

    pub(super) fn create_feature_18(&self, list: &ID3D12GraphicsCommandList, map: &Map) -> Result<*mut c_void, u32> {
        let _one = self.one_at_a_time();
        let mut handle = std::ptr::null_mut();
        // SAFETY: valid command list, feature 18, live parameter map.
        let r = unsafe { (self.make)(list.as_raw(), NEURAL_RENDERING, map.params, &mut handle) };
        if succeeded(r) && !handle.is_null() { Ok(handle) } else { Err(r) }
    }

    pub(super) fn evaluate_feature_18(&self, list: &ID3D12GraphicsCommandList, handle: *mut c_void, map: &Map) -> Result<(), u32> {
        let _one = self.one_at_a_time();
        // SAFETY: valid command list, live feature handle, live parameter map.
        let r = unsafe { (self.evaluate)(list.as_raw(), handle, map.params, std::ptr::null()) };
        if succeeded(r) { Ok(()) } else { Err(r) }
    }

    pub(super) fn release_feature(&self, handle: *mut c_void) {
        if !handle.is_null() {
            let _one = self.one_at_a_time();
            // SAFETY: handle created by `self.make`.
            unsafe { (self.release)(handle) };
        }
    }

    /// Makes DLSS for pictures of `render` that become `output`, with the model `preset`. The work for it goes into `list`.
    pub(crate) fn feature(
        self: &Arc<Ngx>,
        list: &ID3D12GraphicsCommandList7,
        of: &Create,
        render: [u32; 2],
        output: [u32; 2],
        preset: u32,
    ) -> Result<Feature, String> {
        const PRESETS: [&CStr; 6] = [
            c"DLSS.Hint.Render.Preset.DLAA",
            c"DLSS.Hint.Render.Preset.Quality",
            c"DLSS.Hint.Render.Preset.Balanced",
            c"DLSS.Hint.Render.Preset.Performance",
            c"DLSS.Hint.Render.Preset.UltraPerformance",
            c"DLSS.Hint.Render.Preset.UltraQuality",
        ];
        self.a_feature(list, [render, output], SUPER_SAMPLING, (preset, PRESETS), |map| map.set_i32(c"DLSS.Feature.Create.Flags", flags(of, of.auto_exposure)))
    }

    /// Makes Ray Reconstruction for pictures of exactly `render` (it has no other sizes within it) that become `output`.
    pub(crate) fn reconstructing(
        self: &Arc<Ngx>,
        list: &ID3D12GraphicsCommandList7,
        of: &Create,
        render: [u32; 2],
        output: [u32; 2],
    ) -> Result<Feature, String> {
        const PRESETS: [&CStr; 6] = [
            c"RayReconstruction.Hint.Render.Preset.DLAA",
            c"RayReconstruction.Hint.Render.Preset.Quality",
            c"RayReconstruction.Hint.Render.Preset.Balanced",
            c"RayReconstruction.Hint.Render.Preset.Performance",
            c"RayReconstruction.Hint.Render.Preset.UltraPerformance",
            c"RayReconstruction.Hint.Render.Preset.UltraQuality",
        ];
        self.a_feature(list, [render, output], RAY_RECONSTRUCTION, (PRESET_F, PRESETS), |map| {
            // (It never finds the exposure itself.)
            map.set_i32(c"DLSS.Feature.Create.Flags", flags(of, false));
            // One model for all noise; the roughness beside the normals; the depth as the card has it.
            map.set_i32(c"DLSS.Denoise.Mode", 1);
            map.set_u32(c"DLSS.Roughness.Mode", 1);
            map.set_u32(c"DLSS.Use.HW.Depth", 1);
        })
    }

    fn a_feature(
        self: &Arc<Ngx>,
        list: &ID3D12GraphicsCommandList7,
        [render, output]: [[u32; 2]; 2],
        kind: i32,
        (preset, presets): (u32, [&CStr; 6]),
        more: impl FnOnce(&Map),
    ) -> Result<Feature, String> {
        let _one = self.one_at_a_time();
        // SAFETY: the core's functions.
        let map = unsafe { Map::new(self.allocate, self.destroy, self.layout)? };
        map.set_u32(c"CreationNodeMask", 1);
        map.set_u32(c"VisibilityNodeMask", 1);
        map.set_u32(c"Width", render[0]);
        map.set_u32(c"Height", render[1]);
        map.set_u32(c"OutWidth", output[0]);
        map.set_u32(c"OutHeight", output[1]);
        map.set_i32(c"PerfQualityValue", quality(render, output));
        map.set_i32(c"DLSS.Enable.Output.Subrects", 0);
        map.set_i32(c"FreeMemOnReleaseFeature", 1);
        presets.iter().for_each(|name| map.set_u32(name, preset));
        more(&map);
        let mut handle = std::ptr::null_mut();
        // SAFETY: an open list, a live map and a place for the answer.
        let result = unsafe { (self.make)(list.as_raw(), kind, map.params, &mut handle) };
        if !succeeded(result) || handle.is_null() {
            let what = if kind == RAY_RECONSTRUCTION { "Ray Reconstruction" } else { "DLSS" };
            return Err(format!("{what} is not made for {render:?} to {output:?} ({})", said(result)));
        }
        Ok(Feature { ngx: self.clone(), handle, map: ManuallyDrop::new(map), render, output, preset, next: AtomicU64::new(0) })
    }
}

/// `DLSS.Feature.Create.Flags` for what the engine makes its upscaler for.
fn flags(of: &Create, exposes_itself: bool) -> i32 {
    let flags = [
        (of.hdr, IS_HDR),
        (!of.full_size_motion, MOTION_LOW_RES),
        (of.jittered_motion, MOTION_JITTERED),
        (of.depth_inverted, INVERTED_DEPTH),
        (exposes_itself, EXPOSES_ITSELF),
    ];
    flags.iter().filter(|(on, _)| *on).map(|(_, flag)| flag).sum()
}

/// `NVSDK_NGX_PerfQuality_Value` for two sizes. The one without scaling is only right if nothing is scaled: it leaves an edge black otherwise.
fn quality(render: [u32; 2], output: [u32; 2]) -> i32 {
    if render == output {
        return 5;
    }
    let ratio = (0..2).map(|i| render[i] as f32 / output[i].max(1) as f32).fold(f32::MAX, f32::min);
    match ratio {
        r if r >= 0.65 => 2,
        r if r >= 0.57 => 1,
        r if r >= 0.49 => 0,
        _ => 3,
    }
}

/// What one picture is made from.
pub(crate) struct Picture<'a> {
    pub(crate) colour: &'a ID3D12Resource,
    pub(crate) depth: &'a ID3D12Resource,
    pub(crate) motion: &'a ID3D12Resource,
    pub(crate) exposure: Option<&'a ID3D12Resource>,
    pub(crate) output: &'a ID3D12Resource,
    pub(crate) jitter: [f32; 2],
    pub(crate) motion_scale: [f32; 2],
    pub(crate) render: [u32; 2],
    pub(crate) pre_exposure: f32,
    pub(crate) frame_ms: f32,
    pub(crate) reset: bool,
}

/// What Ray Reconstruction is told besides, all of the size that is drawn.
pub(crate) struct Guides<'a> {
    pub(crate) colours: &'a ID3D12Resource,
    pub(crate) reflected: &'a ID3D12Resource,
    /// With the roughness beside them.
    pub(crate) normals: &'a ID3D12Resource,
    pub(crate) hit: Option<&'a ID3D12Resource>,
    pub(crate) specular_motion: Option<&'a ID3D12Resource>,
    pub(crate) responsivity: Option<&'a ID3D12Resource>,
    pub(crate) skin: Option<&'a ID3D12Resource>,
    /// Where the engine wants the new picture more than the old ones.
    pub(crate) bias: Option<&'a ID3D12Resource>,
    /// From the world to the camera, and from there to the picture; vectors are rows to the left of them.
    pub(crate) matrices: Option<[&'a [[f32; 4]; 4]; 2]>,
}

impl<'a> Guides<'a> {
    /// All it takes, by NVIDIA's names, those there are none of too: the map keeps what it was given before.
    fn named(&self) -> [(&'static CStr, Option<&'a ID3D12Resource>); 13] {
        [
            (c"DLSS.Input.DiffuseAlbedo", Some(self.colours)),
            (c"DLSS.Input.SpecularAlbedo", Some(self.reflected)),
            (c"GBuffer.Normals", Some(self.normals)),
            (c"GBuffer.Roughness", None),
            // (Only if it has to work out the reflections' motion itself: DLSS-RR guide, 3.4.8 and 3.4.9.)
            (c"DLSSD.SpecularHitDistance", self.hit.filter(|_| self.specular_motion.is_none())),
            (c"GBuffer.SpecularMvec", self.specular_motion),
            (c"DLSSD.ResponsivityMask", self.responsivity),
            (c"DLSSD.ScreenSpaceSubsurfaceScatteringGuide", self.skin),
            (c"DLSS.Input.Bias.Current.Color.Mask", self.bias),
            (c"TransparencyMask", None),
            (c"DLSS.DisocclusionMask", None),
            (c"GBuffer.Emissive", None),
            (c"DLSS.TransparencyLayer", None),
        ]
    }
}

/// DLSS for one pair of sizes, with its memory of earlier pictures. It must not go before the card is through with the lists it is in.
pub(crate) struct Feature {
    ngx: Arc<Ngx>,
    handle: *mut c_void,
    /// (It goes under the lock that everything of the core's goes under.)
    map: ManuallyDrop<Map>,
    pub(crate) render: [u32; 2],
    pub(crate) output: [u32; 2],
    pub(crate) preset: u32,
    /// The number of the call that goes on from what it remembers (0: it remembers nothing). The engine's motion is from one frame to the next.
    next: AtomicU64,
}

// SAFETY: every call goes to the core one at a time, whichever thread makes it.
unsafe impl Send for Feature {}
// SAFETY: as above; the map is only used under the same lock.
unsafe impl Sync for Feature {}

impl Feature {
    /// Records the work for one picture. All textures are in the layout `COMMON` before and after it. The list's state is anybody's afterwards.
    /// `guides`: for Ray Reconstruction. `call`: the number of the engine's call; whether it began anew.
    pub(crate) fn evaluate(&self, list: &ID3D12GraphicsCommandList7, of: &Picture, guides: Option<&Guides>, call: u64) -> Result<bool, String> {
        let _one = self.ngx.one_at_a_time();
        let anew = of.reset || self.next.load(Relaxed) != call;
        let read = tell(&self.map, of, guides, anew);
        let turn = |there: bool| {
            let mut all: Vec<_> = read.iter().map(|r| barrier(r, D3D12_BARRIER_LAYOUT_SHADER_RESOURCE, D3D12_BARRIER_ACCESS_SHADER_RESOURCE, there)).collect();
            all.push(barrier(of.output, D3D12_BARRIER_LAYOUT_UNORDERED_ACCESS, D3D12_BARRIER_ACCESS_UNORDERED_ACCESS, there));
            let group = D3D12_BARRIER_GROUP {
                Type: D3D12_BARRIER_TYPE_TEXTURE,
                NumBarriers: all.len() as u32,
                Anonymous: D3D12_BARRIER_GROUP_0 { pTextureBarriers: all.as_ptr() },
            };
            // SAFETY: an open list, and barriers that live for the call.
            unsafe { list.Barrier(&[group]) };
        };
        turn(true);
        // SAFETY: an open list, a feature and a map that live, and textures in the layouts it wants.
        let result = unsafe { (self.ngx.evaluate)(list.as_raw(), self.handle, self.map.params, std::ptr::null()) };
        turn(false);
        self.next.store(if succeeded(result) { call + 1 } else { 0 }, Relaxed);
        if succeeded(result) { Ok(anew) } else { Err(format!("DLSS makes no picture ({})", said(result))) }
    }
}

/// Puts everything about one picture into the map: the textures the core reads.
fn tell<'a>(map: &Map, of: &Picture<'a>, guides: Option<&Guides<'a>>, anew: bool) -> Vec<&'a ID3D12Resource> {
    map.set_resource(c"Color", Some(of.colour));
    map.set_resource(c"Output", Some(of.output));
    map.set_resource(c"Depth", Some(of.depth));
    map.set_resource(c"MotionVectors", Some(of.motion));
    // (Ray Reconstruction takes none: DLSS-RR guide, 3.7.)
    let exposure = of.exposure.filter(|_| guides.is_none());
    map.set_resource(c"ExposureTexture", exposure);
    map.set_f32(c"Jitter.Offset.X", of.jitter[0]);
    map.set_f32(c"Jitter.Offset.Y", of.jitter[1]);
    map.set_f32(c"MV.Scale.X", of.motion_scale[0]);
    map.set_f32(c"MV.Scale.Y", of.motion_scale[1]);
    map.set_i32(c"Reset", i32::from(anew));
    map.set_u32(c"DLSS.Render.Subrect.Dimensions.Width", of.render[0]);
    map.set_u32(c"DLSS.Render.Subrect.Dimensions.Height", of.render[1]);
    map.set_f32(c"DLSS.Pre.Exposure", of.pre_exposure);
    map.set_f32(c"DLSS.Exposure.Scale", 1.0);
    map.set_f32(c"FrameTimeDeltaInMsec", of.frame_ms);
    let mut read: Vec<&ID3D12Resource> = [Some(of.colour), Some(of.depth), Some(of.motion), exposure].into_iter().flatten().collect();
    if let Some(g) = guides {
        map.set_f32(c"Sharpness", 0.0);
        for (name, resource) in g.named() {
            map.set_resource(name, resource);
            read.extend(resource);
        }
        let [view, clip] = g.matrices.map_or([std::ptr::null(); 2], |m| m.map(|m| m.as_ptr().cast()));
        map.set_pointer(c"WorldToViewMatrix", view);
        map.set_pointer(c"ViewToClipMatrix", clip);
    }
    read
}

impl Drop for Feature {
    fn drop(&mut self) {
        let _one = self.ngx.one_at_a_time();
        // SAFETY: a feature of the core's that nobody else has, and its map, once; the card is through with it.
        unsafe {
            (self.ngx.release)(self.handle);
            ManuallyDrop::drop(&mut self.map);
        }
    }
}

/// NVIDIA Reflex 2 Latewarp (NGX Feature ID 15, `nvngx_latewarp.dll`).
pub(crate) struct Latewarp {
    ngx: Arc<Ngx>,
    map: ManuallyDrop<Map>,
    handle: *mut c_void,
    width: u32,
    height: u32,
    frame_id: u32,
    /// Stable storage for the 4 camera matrices passed by pointer to NGX Evaluate.
    mats: [[f32; 16]; 4],
    failed: bool,
}

// SAFETY: accessed under the caller's mutex and `ngx.one_at_a_time()`.
unsafe impl Send for Latewarp {}

impl Latewarp {
    pub(crate) fn failed(&self) -> bool {
        self.failed
    }

    pub(crate) fn release_feature(&mut self) {
        if !self.handle.is_null() {
            let _one = self.ngx.one_at_a_time();
            // SAFETY: handle created by `self.ngx.make`.
            unsafe { (self.ngx.release)(self.handle) };
        }
        self.handle = std::ptr::null_mut();
        self.width = 0;
        self.height = 0;
    }

    #[expect(clippy::too_many_arguments, reason = "NGX Latewarp evaluate inputs")]
    pub(crate) fn evaluate(
        &mut self,
        list: &ID3D12GraphicsCommandList,
        hudless: &ID3D12Resource,
        depth: &ID3D12Resource,
        output: &ID3D12Resource,
        out_size: [u32; 2],
        depth_size: [u32; 2],
        depth_inverted: bool,
        mats: [[f32; 16]; 4],
    ) -> bool {
        if self.failed {
            return false;
        }
        let _one = self.ngx.one_at_a_time();
        let map = &*self.map;

        if self.handle.is_null() || self.width != out_size[0] || self.height != out_size[1] {
            if !self.handle.is_null() {
                // SAFETY: caller ensures GPU idle on resize.
                unsafe { (self.ngx.release)(self.handle) };
                self.handle = std::ptr::null_mut();
            }
            map.set_u32(c"Latewarp.Output.Width", out_size[0]);
            map.set_u32(c"Latewarp.Output.Height", out_size[1]);
            let mut handle = std::ptr::null_mut();
            // SAFETY: valid command list, feature ID 15, live params.
            let r = unsafe { (self.ngx.make)(list.as_raw(), LATEWARP, map.params, &mut handle) };
            if !succeeded(r) || handle.is_null() {
                tracing::warn!(
                    result = said(r),
                    width = out_size[0],
                    height = out_size[1],
                    "frame warp (Reflex 2): CreateFeature(15) failed"
                );
                self.failed = true;
                return false;
            }
            self.handle = handle;
            self.width = out_size[0];
            self.height = out_size[1];
            tracing::info!(width = out_size[0], height = out_size[1], "frame warp (Reflex 2): NGX feature 15 created");
        }

        // Populate the 4 row-major camera matrices and leave `Latewarp.MatrixBuffer`
        // null so `nvngx_latewarp.dll` selects Kernel D (clean single-pass gather,
        // no scatter holes or blue-noise dither) whenever rotation < 2.0 deg.
        self.mats = mats;

        map.set_resource(c"Latewarp.HudlessColor", Some(hudless));
        map.set_resource(c"Depth", Some(depth));
        map.set_resource(c"Output", Some(output));
        map.set_resource(c"Latewarp.Backbuffer", None);
        map.set_resource(c"Latewarp.UIColorAlpha", None);
        map.set_resource(c"MotionVectors", None);
        map.set_resource(c"Latewarp.NoWarpMask", None);
        map.set_resource(c"Latewarp.MatrixBuffer", None);

        map.set_pointer(c"Latewarp.WorldToViewMatrix", self.mats[0].as_ptr().cast());
        map.set_pointer(c"Latewarp.ViewToClipMatrix", self.mats[1].as_ptr().cast());
        map.set_pointer(c"Latewarp.PrevRenderedWorldToViewMatrix", self.mats[2].as_ptr().cast());
        map.set_pointer(c"Latewarp.PrevRenderedViewToClipMatrix", self.mats[3].as_ptr().cast());

        let set_rect = |bx: &CStr, by: &CStr, bw: &CStr, bh: &CStr, w: u32, h: u32| {
            map.set_u32(bx, 0);
            map.set_u32(by, 0);
            map.set_u32(bw, w);
            map.set_u32(bh, h);
        };
        set_rect(
            c"Latewarp.HudlessColor.Subrect.Base.X",
            c"Latewarp.HudlessColor.Subrect.Base.Y",
            c"Latewarp.HudlessColor.Subrect.Width",
            c"Latewarp.HudlessColor.Subrect.Height",
            out_size[0],
            out_size[1],
        );
        set_rect(
            c"Latewarp.Output.Subrect.Base.X",
            c"Latewarp.Output.Subrect.Base.Y",
            c"Latewarp.Output.Subrect.Width",
            c"Latewarp.Output.Subrect.Height",
            out_size[0],
            out_size[1],
        );
        set_rect(
            c"Latewarp.Depth.Subrect.Base.X",
            c"Latewarp.Depth.Subrect.Base.Y",
            c"Latewarp.Depth.Subrect.Width",
            c"Latewarp.Depth.Subrect.Height",
            depth_size[0],
            depth_size[1],
        );

        map.set_i32(c"Latewarp.DepthInverted", i32::from(depth_inverted));
        map.set_i32(c"Latewarp.IsRenderedFrame", 0);
        map.set_u32(c"Latewarp.EvalFlags", 0);
        map.set_u32(c"Latewarp.UsePremultiplyUIAlpha", 0);
        self.frame_id = self.frame_id.wrapping_add(1);
        map.set_u32(c"Latewarp.FrameID", self.frame_id);

        // SAFETY: inputs in NON_PIXEL_SHADER_RESOURCE, output in UNORDERED_ACCESS,
        // `self.mats` lives throughout the evaluate call.
        let r = unsafe { (self.ngx.evaluate)(list.as_raw(), self.handle, map.params, std::ptr::null()) };
        if !succeeded(r) {
            tracing::warn!(result = said(r), "frame warp (Reflex 2): EvaluateFeature failed");
            self.failed = true;
            return false;
        }
        true
    }
}

impl Drop for Latewarp {
    fn drop(&mut self) {
        self.release_feature();
        let _one = self.ngx.one_at_a_time();
        // SAFETY: map allocated by `self.ngx.allocate`.
        unsafe { ManuallyDrop::drop(&mut self.map) };
    }
}

/// `there`: from `COMMON` to `layout`; otherwise back.
fn barrier(texture: &ID3D12Resource, layout: D3D12_BARRIER_LAYOUT, access: D3D12_BARRIER_ACCESS, there: bool) -> D3D12_TEXTURE_BARRIER {
    let home = (D3D12_BARRIER_SYNC_ALL, D3D12_BARRIER_ACCESS_COMMON, D3D12_BARRIER_LAYOUT_COMMON);
    let away = (D3D12_BARRIER_SYNC_COMPUTE_SHADING, access, layout);
    let (before, after) = if there { (home, away) } else { (away, home) };
    D3D12_TEXTURE_BARRIER {
        SyncBefore: before.0,
        SyncAfter: after.0,
        AccessBefore: before.1,
        AccessAfter: after.1,
        LayoutBefore: before.2,
        LayoutAfter: after.2,
        // SAFETY: the barrier is gone before the texture, and does not count it.
        pResource: unsafe { std::mem::transmute_copy(texture) },
        Subresources: D3D12_BARRIER_SUBRESOURCE_RANGE { IndexOrFirstMipLevel: u32::MAX, ..Default::default() },
        Flags: D3D12_TEXTURE_BARRIER_FLAG_NONE,
    }
}

#[cfg(test)]
mod tests {
    use windows::Win32::Graphics::Dxgi::Common::*;

    use super::*;
    use crate::render::testgpu::{Gpu, committed};

    #[test]
    fn sizes_have_their_quality() {
        let to = [3840, 2160];
        for (render, want) in [([3840, 2160], 5), ([2560, 1440], 2), ([2227, 1253], 1), ([1920, 1080], 0), ([1280, 720], 3), ([3840, 2144], 2)] {
            assert_eq!(quality(render, to), want, "{render:?}");
        }
    }

    #[test]
    fn a_result_has_its_name() {
        assert_eq!(said(0xBAD0_0005), "InvalidParameter, 0xbad00005");
        assert_eq!(said(0xBAD0_0012), "NotImplemented, 0xbad00012");
        assert_eq!(said(0xBAD0_0013), "0xbad00013");
        assert!(succeeded(1) && !succeeded(0xBAD0_0000));
    }

    #[test]
    fn no_library_is_an_error_and_not_a_crash() {
        let Some(gpu) = Gpu::get() else { return };
        let nowhere = std::env::temp_dir().join("hustler-no-dlss-here");
        let why = Ngx::start(&gpu.device, &nowhere, &std::env::temp_dir()).err().expect("there is none");
        assert!(why.contains(MODEL), "{why}");
    }

    /// A map that only writes down what it is told.
    #[repr(C)]
    struct Told {
        table: *const usize,
        all: std::cell::RefCell<Vec<(String, String)>>,
    }

    impl Told {
        /// SAFETY: a `Told`, and a whole name.
        unsafe fn add(to: *mut Params, name: *const i8, what: String) {
            unsafe { (*to.cast::<Told>()).all.borrow_mut().push((CStr::from_ptr(name.cast()).to_str().unwrap().to_owned(), what)) };
        }
        unsafe extern "C" fn number(to: *mut Params, name: *const i8, v: u32) {
            unsafe { Told::add(to, name, format!("u32 {v}")) };
        }
        unsafe extern "C" fn signed(to: *mut Params, name: *const i8, v: i32) {
            unsafe { Told::add(to, name, format!("i32 {v}")) };
        }
        unsafe extern "C" fn decimal(to: *mut Params, name: *const i8, v: f32) {
            unsafe { Told::add(to, name, format!("f32 {v}")) };
        }
        unsafe extern "C" fn resource(to: *mut Params, name: *const i8, v: usize) {
            unsafe { Told::add(to, name, format!("resource {v:x}")) };
        }
        unsafe extern "C" fn pointer(to: *mut Params, name: *const i8, v: usize) {
            unsafe { Told::add(to, name, if v == 0 { "no pointer" } else { "a pointer" }.to_owned()) };
        }
        unsafe extern "C" fn other() {
            panic!("a function nobody here calls");
        }
        unsafe extern "C" fn nothing(_: *mut Params) -> u32 {
            1
        }
    }

    #[test]
    fn the_core_is_told_every_name_with_its_kind() {
        use std::mem::ManuallyDrop;
        // SAFETY: never called through: only the addresses are looked at.
        let all: Vec<ManuallyDrop<ID3D12Resource>> = (1..=9usize).map(|n| unsafe { std::mem::transmute(n * 0x10) }).collect();
        let r = |n: usize| -> &ID3D12Resource { &all[n - 1] };
        for layout in LAYOUTS {
            let mut table = [Told::other as unsafe extern "C" fn() as usize; 17];
            table[layout.set_u32] = Told::number as unsafe extern "C" fn(_, _, _) as usize;
            table[layout.set_i32] = Told::signed as unsafe extern "C" fn(_, _, _) as usize;
            table[layout.set_f32] = Told::decimal as unsafe extern "C" fn(_, _, _) as usize;
            table[layout.set_resource] = Told::resource as unsafe extern "C" fn(_, _, _) as usize;
            table[layout.set_pointer] = Told::pointer as unsafe extern "C" fn(_, _, _) as usize;
            let told = Told { table: table.as_ptr(), all: Default::default() };
            let map = Map { params: std::ptr::from_ref(&told).cast_mut().cast(), layout, destroy: Told::nothing };
            let picture = Picture {
                colour: r(1),
                depth: r(2),
                motion: r(3),
                exposure: Some(r(4)),
                output: r(5),
                jitter: [0.25, -0.5],
                motion_scale: [2.0, 3.0],
                render: [100, 50],
                pre_exposure: 1.5,
                frame_ms: 16.0,
                reset: false,
            };
            let matrix = [[0.0; 4]; 4];
            let guides = Guides {
                colours: r(6),
                reflected: r(7),
                normals: r(8),
                hit: Some(r(9)),
                specular_motion: None,
                responsivity: None,
                skin: None,
                bias: None,
                matrices: Some([&matrix, &matrix]),
            };
            assert_eq!(tell(&map, &picture, None, true).len(), 4);
            let of = |name: &str| told.all.borrow().iter().rev().find(|a| a.0 == name).map(|a| a.1.clone()).unwrap_or_default();
            assert_eq!([of("ExposureTexture"), of("Reset"), of("GBuffer.Normals")], ["resource 40", "i32 1", ""]);
            // Colour, depth, motion and four guides; no exposure.
            assert_eq!(tell(&map, &picture, Some(&guides), false).len(), 7);
            assert_eq!([of("ExposureTexture"), of("Reset"), of("GBuffer.Normals"), of("GBuffer.Roughness")], ["resource 0", "i32 0", "resource 80", "resource 0"]);
            assert_eq!([of("DLSSD.SpecularHitDistance"), of("GBuffer.SpecularMvec"), of("WorldToViewMatrix")], ["resource 90", "resource 0", "a pointer"]);
            // With the reflections' motion NVIDIA wants no distance.
            tell(&map, &picture, Some(&Guides { specular_motion: Some(r(4)), matrices: None, ..guides }), false);
            assert_eq!([of("DLSSD.SpecularHitDistance"), of("GBuffer.SpecularMvec"), of("ViewToClipMatrix")], ["resource 0", "resource 40", "no pointer"]);
            assert_eq!([of("DLSS.Pre.Exposure"), of("Jitter.Offset.Y"), of("DLSS.Render.Subrect.Dimensions.Width")], ["f32 1.5", "f32 -0.5", "u32 100"]);
        }
    }

    fn texture(gpu: &Gpu, [w, h]: [u32; 2], format: DXGI_FORMAT, flags: D3D12_RESOURCE_FLAGS) -> ID3D12Resource {
        let device: ID3D12Device10 = gpu.device.cast().expect("a device of today");
        let desc = D3D12_RESOURCE_DESC1 {
            Dimension: D3D12_RESOURCE_DIMENSION_TEXTURE2D,
            Width: u64::from(w),
            Height: h,
            DepthOrArraySize: 1,
            MipLevels: 1,
            Format: format,
            SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
            Flags: flags,
            ..Default::default()
        };
        let heap = D3D12_HEAP_PROPERTIES { Type: D3D12_HEAP_TYPE_DEFAULT, ..Default::default() };
        let mut r: Option<ID3D12Resource> = None;
        // SAFETY: a plain creation.
        unsafe { device.CreateCommittedResource3(&heap, D3D12_HEAP_FLAG_NONE, &desc, D3D12_BARRIER_LAYOUT_COMMON, None, None, None, &mut r) }.expect("a texture");
        r.expect("a texture")
    }

    /// Copies between a buffer and a texture of 8 bytes a texel.
    fn copy(gpu: &Gpu, texture: &ID3D12Resource, buffer: &ID3D12Resource, [w, h]: [u32; 2], row: u32, into_texture: bool) {
        use std::mem::ManuallyDrop;
        let t = D3D12_TEXTURE_COPY_LOCATION {
            pResource: ManuallyDrop::new(Some(texture.clone())),
            Type: D3D12_TEXTURE_COPY_TYPE_SUBRESOURCE_INDEX,
            Anonymous: D3D12_TEXTURE_COPY_LOCATION_0 { SubresourceIndex: 0 },
        };
        let b = D3D12_TEXTURE_COPY_LOCATION {
            pResource: ManuallyDrop::new(Some(buffer.clone())),
            Type: D3D12_TEXTURE_COPY_TYPE_PLACED_FOOTPRINT,
            Anonymous: D3D12_TEXTURE_COPY_LOCATION_0 {
                PlacedFootprint: D3D12_PLACED_SUBRESOURCE_FOOTPRINT {
                    Offset: 0,
                    Footprint: D3D12_SUBRESOURCE_FOOTPRINT { Format: DXGI_FORMAT_R16G16B16A16_FLOAT, Width: w, Height: h, Depth: 1, RowPitch: row },
                },
            },
        };
        let (to, from) = if into_texture { (t, b) } else { (b, t) };
        // SAFETY: a copy within both; it has run when this returns.
        gpu.run(|list| unsafe { list.CopyTextureRegion(&to, 0, 0, 0, &from, None) });
        for side in [to, from] {
            drop(ManuallyDrop::into_inner(side.pResource));
        }
    }

    /// With `HUSTLER_STREAMLINE=<a folder with `streamline` and `dlss`>`: DLSS is there although Streamline had NGX first. (Alone in its process.)
    #[test]
    fn dlss_is_there_beside_frame_generation() {
        let Some(folder) = std::env::var_os("HUSTLER_STREAMLINE") else { return };
        let folder = Path::new(&folder);
        crate::streamline::tests::begin_for_test(folder, 1);
        let gpu = Gpu::get().expect("a card");
        crate::streamline::device(&gpu.device);
        assert!(crate::streamline::there());
        Ngx::start(&gpu.device, &folder.join("dlss"), &std::env::temp_dir()).map(drop).expect("DLSS");
    }

    /// With `HUSTLER_DLSS=<folder with the model>`: a picture dark on the left and bright on the right comes out large, and the same.
    #[test]
    fn the_card_makes_a_picture_large() {
        let Some(models) = std::env::var_os("HUSTLER_DLSS") else { return };
        let Some(gpu) = Gpu::get() else { return };
        let ngx = Arc::new(Ngx::start(&gpu.device, models.as_ref(), &std::env::temp_dir()).expect("DLSS"));
        let (small, large) = ([1280u32, 720u32], [1920u32, 1080u32]);
        let (dark, bright) = (0x3400u16, 0x3A00u16); // 0.25 and 0.75
        let colour = texture(&gpu, small, DXGI_FORMAT_R16G16B16A16_FLOAT, D3D12_RESOURCE_FLAG_NONE);
        let row = (small[0] * 8).next_multiple_of(256);
        let mut bytes = vec![0u8; (row * small[1]) as usize];
        for (i, texel) in bytes.chunks_exact_mut(8).enumerate() {
            let v = if (i as u32 % (row / 8)) < small[0] / 2 { dark } else { bright };
            texel.copy_from_slice(&[v, v, v, 0x3C00].map(u16::to_le_bytes).concat());
        }
        let up = committed(&gpu.device, D3D12_HEAP_TYPE_DEFAULT, bytes.len() as u64, D3D12_RESOURCE_FLAG_NONE);
        gpu.write_buffer(&up, 0, &bytes);
        copy(&gpu, &colour, &up, small, row, true);
        let motion = texture(&gpu, small, DXGI_FORMAT_R16G16_FLOAT, D3D12_RESOURCE_FLAG_NONE);
        let output = texture(&gpu, large, DXGI_FORMAT_R16G16B16A16_FLOAT, D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS);
        let of = Create {
            hdr: true,
            full_size_motion: false,
            jittered_motion: false,
            depth_inverted: true,
            auto_exposure: false,
            most_render: small,
            most_output: large,
        };
        // (A plain one, and the two an engine draws into.)
        for (format, flags) in [
            (DXGI_FORMAT_R32_FLOAT, D3D12_RESOURCE_FLAG_NONE),
            (DXGI_FORMAT_R32_TYPELESS, D3D12_RESOURCE_FLAG_ALLOW_DEPTH_STENCIL),
            (DXGI_FORMAT_R32G8X24_TYPELESS, D3D12_RESOURCE_FLAG_ALLOW_DEPTH_STENCIL),
        ] {
            let depth = texture(&gpu, small, format, flags);
            let mut feature = None;
            gpu.run(|list| feature = Some(ngx.feature(list, &of, small, large, PRESET_M).expect("a feature")));
            let feature = feature.expect("a feature");
            for i in 0..8 {
                let picture = Picture {
                    colour: &colour,
                    depth: &depth,
                    motion: &motion,
                    exposure: None,
                    output: &output,
                    jitter: [0.0; 2],
                    motion_scale: [1.0; 2],
                    render: small,
                    pre_exposure: 1.0,
                    frame_ms: 16.0,
                    reset: i == 0,
                };
                gpu.run(|list| _ = feature.evaluate(list, &picture, None, i + 1).expect("a picture"));
            }
            let row = (large[0] * 8).next_multiple_of(256);
            let back = committed(&gpu.device, D3D12_HEAP_TYPE_DEFAULT, u64::from(row * large[1]), D3D12_RESOURCE_FLAG_NONE);
            copy(&gpu, &output, &back, large, row, false);
            let out = gpu.read_buffer(&back, 0, u64::from(row * large[1]));
            let red = |x: u32, y: u32| {
                let at = (y * row + x * 8) as usize;
                let half = u16::from_le_bytes([out[at], out[at + 1]]);
                // (No number here is so small that it has no exponent.)
                f32::from_bits((u32::from(half & 0x7FFF) << 13) + (112 << 23))
            };
            let seen = [red(400, 200), red(400, 900), red(1500, 200), red(1500, 900)];
            println!("{format:?}: left {:?}, right {:?}", &seen[..2], &seen[2..]);
            assert!(seen[..2].iter().all(|v| (v - 0.25).abs() < 0.03) && seen[2..].iter().all(|v| (v - 0.75).abs() < 0.05), "{seen:?}");
        }
        assert_eq!(gpu.complaints(), Vec::<String>::new());
    }
}
