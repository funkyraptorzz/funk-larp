//! AMD FidelityFX Super Resolution (FSR 3.1 / FSR 4) via `amd_fidelityfx_loader_dx12.dll`.
//!
//! Loaded dynamically by function pointer from `bin\fsr\amd_fidelityfx_loader_dx12.dll`
//! (or `LARP_FSR_PATH`), following the public FFX v2 API (`ffx_api.h`, `ffx_api_dx12.h`,
//! `ffx_upscale.h`). The loader automatically selects the newest provider supported by the
//! GPU (FSR 4 on RDNA 4, FSR 3.1 on RDNA 2/3, Intel Arc, and NVIDIA).
use std::ffi::{CStr, c_void};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::sync::{Arc, Mutex, OnceLock, PoisonError};

use windows::Win32::Graphics::Direct3D12::*;
use windows::Win32::Graphics::Dxgi::Common::*;
use windows::core::Interface;

use super::ffx::Create;

pub(crate) const LOADER: &str = "amd_fidelityfx_loader_dx12.dll";

const OK: u32 = 0;

const QUERY_GET_VERSIONS: u64 = 4;
const QUERY_GET_PROVIDER_VERSION: u64 = 6;
const CREATE_BACKEND_DX12: u64 = 0x0000_0002;
const CREATE_UPSCALE: u64 = 0x0001_0000;
const DISPATCH_UPSCALE: u64 = 0x0001_0001;

const STATE_UNORDERED_ACCESS: u32 = 1 << 1;
const STATE_COMPUTE_READ: u32 = 1 << 2;

const AUTO_EXPOSURE: u32 = 1 << 5;

/// `ffxApiHeader`.
#[repr(C)]
#[derive(Debug, Clone, Copy)]
struct Header {
    kind: u64,
    next: *mut Header,
}

impl Header {
    const fn new(kind: u64) -> Self {
        Self { kind, next: std::ptr::null_mut() }
    }
}

/// `ffxCreateBackendDX12Desc`.
#[repr(C)]
#[derive(Debug, Clone, Copy)]
struct BackendDx12 {
    header: Header,
    device: *mut c_void,
}

/// `ffxQueryDescGetVersions`.
#[repr(C)]
struct GetVersions {
    header: Header,
    create_desc_type: u64,
    device: *mut c_void,
    count: *mut u64,
    ids: *mut u64,
    names: *mut *const u8,
}

/// `ffxQueryGetProviderVersion`.
#[repr(C)]
struct ProviderVersion {
    header: Header,
    id: u64,
    name: *const u8,
}

/// `FfxApiResourceDescription`.
#[repr(C)]
#[derive(Debug, Clone, Copy)]
struct ResourceDescription {
    kind: u32,
    format: u32,
    width: u32,
    height: u32,
    depth: u32,
    mip_count: u32,
    flags: u32,
    usage: u32,
}

/// `FfxApiResource`.
#[repr(C)]
#[derive(Debug, Clone, Copy)]
struct Resource {
    resource: *mut c_void,
    description: ResourceDescription,
    state: u32,
}

impl Resource {
    const NONE: Resource = Resource {
        resource: std::ptr::null_mut(),
        description: ResourceDescription { kind: 0, format: 0, width: 0, height: 0, depth: 0, mip_count: 0, flags: 0, usage: 0 },
        state: 0,
    };
}

/// `ffxApiMessage`.
type Message = unsafe extern "C" fn(kind: u32, text: *const u16);

/// `ffxCreateContextDescUpscale`.
#[repr(C)]
#[derive(Clone, Copy)]
struct CreateUpscale {
    header: Header,
    flags: u32,
    max_render: [u32; 2],
    max_upscale: [u32; 2],
    message: Option<Message>,
}

/// `ffxDispatchDescUpscale`.
#[repr(C)]
#[derive(Clone, Copy)]
struct DispatchUpscale {
    header: Header,
    command_list: *mut c_void,
    /// Colour, depth, motion vectors, exposure, reactive, transparency & composition, output.
    resources: [Resource; 7],
    jitter: [f32; 2],
    vectors_scale: [f32; 2],
    render: [u32; 2],
    upscale: [u32; 2],
    sharpen: u8,
    sharpness: f32,
    frame_ms: f32,
    pre_exposure: f32,
    reset: u8,
    planes: [f32; 2],
    fov: f32,
    meters: f32,
    flags: u32,
}

const _: () = {
    assert!(std::mem::size_of::<Resource>() == 0x30);
    assert!(std::mem::size_of::<CreateUpscale>() == 0x30);
    assert!(std::mem::offset_of!(DispatchUpscale, jitter) == 0x168);
    assert!(std::mem::offset_of!(DispatchUpscale, sharpness) == 0x18C);
    assert!(std::mem::offset_of!(DispatchUpscale, reset) == 0x198);
    assert!(std::mem::size_of::<DispatchUpscale>() == 0x1B0);
};

type FfxContext = *mut c_void;
type FfxCreate = unsafe extern "C" fn(*mut FfxContext, *mut Header, *const c_void) -> u32;
type FfxDestroy = unsafe extern "C" fn(*mut FfxContext, *const c_void) -> u32;
type FfxQuery = unsafe extern "C" fn(*mut FfxContext, *mut Header) -> u32;
type FfxDispatch = unsafe extern "C" fn(*mut FfxContext, *const Header) -> u32;

fn wide(s: &std::ffi::OsStr) -> Vec<u16> {
    use std::os::windows::ffi::OsStrExt;
    s.encode_wide().chain([0]).collect()
}

fn export(library: usize, name: &CStr) -> Result<usize, String> {
    // SAFETY: a loaded module (kept for the lifetime of the process) and a NUL-terminated name.
    unsafe { windows_sys::Win32::System::LibraryLoader::GetProcAddress(library as _, name.as_ptr().cast()) }
        .map(|f| f as usize)
        .ok_or_else(|| format!("the FidelityFX loader has no {}", name.to_string_lossy()))
}

/// The runtime's diagnostic messages (first 50).
unsafe extern "C" fn message(kind: u32, text: *const u16) {
    static SAID: AtomicU64 = AtomicU64::new(0);
    if text.is_null() || SAID.fetch_add(1, Relaxed) >= 50 {
        return;
    }
    let mut len = 0;
    // SAFETY: the runtime passes a NUL-terminated UTF-16 string valid for the call.
    while unsafe { text.add(len).read() } != 0 {
        len += 1;
    }
    // SAFETY: `len` UTF-16 code units read above.
    let text = String::from_utf16_lossy(unsafe { std::slice::from_raw_parts(text, len) });
    let kind = if kind == 0 { "error" } else { "warning" };
    tracing::warn!("FSR ({kind}): {}", text.trim_end());
}

fn parse_without_auto_exposure(value: Option<&str>) -> bool {
    value.is_some_and(|v| matches!(v.trim().to_ascii_lowercase().as_str(), "0" | "off" | "false" | "no"))
}

fn without_auto_exposure() -> bool {
    static VALUE: OnceLock<bool> = OnceLock::new();
    *VALUE.get_or_init(|| parse_without_auto_exposure(std::env::var("LARP_FSR_AUTO_EXPOSURE").ok().as_deref()))
}

fn parse_pre_exposure(value: Option<&str>) -> Option<f32> {
    value?.trim().parse::<f32>().ok().filter(|v| v.is_finite() && *v > 0.0)
}

fn pre_exposure_override() -> Option<f32> {
    static VALUE: OnceLock<Option<f32>> = OnceLock::new();
    *VALUE.get_or_init(|| parse_pre_exposure(std::env::var("LARP_FSR_PRE_EXPOSURE").ok().as_deref()))
}

/// `ffxApiGetSurfaceFormatDX12`: maps a `DXGI_FORMAT` to `FfxApiSurfaceFormat`.
fn surface_format(format: DXGI_FORMAT) -> u32 {
    match format {
        DXGI_FORMAT_R32G32B32A32_TYPELESS => 1,
        DXGI_FORMAT_R32G32B32A32_UINT => 2,
        DXGI_FORMAT_R32G32B32A32_FLOAT => 3,
        DXGI_FORMAT_R16G16B16A16_FLOAT => 4,
        DXGI_FORMAT_R32G32_FLOAT => 6,
        DXGI_FORMAT_X32_TYPELESS_G8X24_UINT | DXGI_FORMAT_X24_TYPELESS_G8_UINT | DXGI_FORMAT_R8_UINT => 7,
        DXGI_FORMAT_R24G8_TYPELESS | DXGI_FORMAT_D24_UNORM_S8_UINT | DXGI_FORMAT_R24_UNORM_X8_TYPELESS | DXGI_FORMAT_R32_UINT => 8,
        DXGI_FORMAT_R8G8B8A8_TYPELESS => 9,
        DXGI_FORMAT_R8G8B8A8_UNORM => 10,
        DXGI_FORMAT_R8G8B8A8_SNORM => 11,
        DXGI_FORMAT_R8G8B8A8_UNORM_SRGB => 12,
        DXGI_FORMAT_B8G8R8A8_TYPELESS => 13,
        DXGI_FORMAT_B8G8R8A8_UNORM => 14,
        DXGI_FORMAT_B8G8R8A8_UNORM_SRGB => 15,
        DXGI_FORMAT_R11G11B10_FLOAT => 16,
        DXGI_FORMAT_R10G10B10A2_UNORM => 17,
        DXGI_FORMAT_R16G16_FLOAT => 18,
        DXGI_FORMAT_R16G16_UINT => 19,
        DXGI_FORMAT_R16_FLOAT => 21,
        DXGI_FORMAT_R16_UINT => 22,
        DXGI_FORMAT_D16_UNORM | DXGI_FORMAT_R16_UNORM => 23,
        DXGI_FORMAT_R16_SNORM => 24,
        DXGI_FORMAT_R8_UNORM | DXGI_FORMAT_A8_UNORM => 25,
        DXGI_FORMAT_R8G8_UNORM => 26,
        DXGI_FORMAT_R8G8_UINT => 27,
        DXGI_FORMAT_R32G8X24_TYPELESS
        | DXGI_FORMAT_D32_FLOAT_S8X24_UINT
        | DXGI_FORMAT_R32_FLOAT_X8X24_TYPELESS
        | DXGI_FORMAT_D32_FLOAT
        | DXGI_FORMAT_R32_FLOAT => 28,
        DXGI_FORMAT_R9G9B9E5_SHAREDEXP => 29,
        DXGI_FORMAT_R16G16B16A16_TYPELESS => 30,
        DXGI_FORMAT_R32G32_TYPELESS => 31,
        DXGI_FORMAT_R10G10B10A2_TYPELESS => 32,
        DXGI_FORMAT_R16G16_TYPELESS => 33,
        DXGI_FORMAT_R16_TYPELESS => 34,
        DXGI_FORMAT_R8_TYPELESS => 35,
        DXGI_FORMAT_R8G8_TYPELESS => 36,
        DXGI_FORMAT_R32_TYPELESS => 37,
        DXGI_FORMAT_R8_SNORM => 39,
        _ => 0,
    }
}

/// `ffxApiGetResourceDX12`: wraps an `ID3D12Resource` in `FfxApiResource`.
fn resource(texture: &ID3D12Resource, state: u32) -> Resource {
    // SAFETY: a live D3D12 resource.
    let desc = unsafe { texture.GetDesc() };
    const UAV: u32 = 1 << 1;
    const DEPTH_TARGET: u32 = 1 << 2;
    const STENCIL_TARGET: u32 = 1 << 5;
    let mut usage = match desc.Format {
        DXGI_FORMAT_D16_UNORM | DXGI_FORMAT_D32_FLOAT => DEPTH_TARGET,
        DXGI_FORMAT_D24_UNORM_S8_UINT
        | DXGI_FORMAT_D32_FLOAT_S8X24_UINT
        | DXGI_FORMAT_R24G8_TYPELESS
        | DXGI_FORMAT_R32G8X24_TYPELESS => DEPTH_TARGET | STENCIL_TARGET,
        _ => 0,
    };
    if desc.Flags.contains(D3D12_RESOURCE_FLAG_ALLOW_DEPTH_STENCIL) {
        usage |= DEPTH_TARGET;
    }
    if desc.Flags.contains(D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS) {
        usage |= UAV;
    }
    let kind = match (desc.Dimension, desc.DepthOrArraySize) {
        (D3D12_RESOURCE_DIMENSION_TEXTURE1D, _) => 1,
        (D3D12_RESOURCE_DIMENSION_TEXTURE2D, 6) => 3,
        (D3D12_RESOURCE_DIMENSION_TEXTURE2D, _) => 2,
        (D3D12_RESOURCE_DIMENSION_TEXTURE3D, _) => 4,
        _ => 0,
    };
    Resource {
        resource: texture.as_raw(),
        description: ResourceDescription {
            kind,
            format: surface_format(desc.Format),
            width: desc.Width as u32,
            height: desc.Height,
            depth: u32::from(desc.DepthOrArraySize),
            mip_count: u32::from(desc.MipLevels),
            flags: 0,
            usage,
        },
        state,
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
        // SAFETY: the barrier is consumed before the texture drops and does not add a refcount.
        pResource: unsafe { std::mem::transmute_copy(texture) },
        Subresources: D3D12_BARRIER_SUBRESOURCE_RANGE { IndexOrFirstMipLevel: u32::MAX, ..Default::default() },
        Flags: D3D12_TEXTURE_BARRIER_FLAG_NONE,
    }
}

/// Loaded AMD FidelityFX loader ready to create FSR 3.1 / FSR 4 upscaler contexts.
pub(crate) struct Fsr {
    device: ID3D12Device,
    create: FfxCreate,
    destroy: FfxDestroy,
    query: FfxQuery,
    dispatch: FfxDispatch,
    /// Newest version reported at startup, updated with the running provider version once a context is made.
    version: Mutex<String>,
}

// SAFETY: D3D12 device is free-threaded and FFX function pointers are process-wide.
unsafe impl Send for Fsr {}
// SAFETY: as above; each context has its own lock.
unsafe impl Sync for Fsr {}

impl Fsr {
    /// Loads `amd_fidelityfx_loader_dx12.dll` from `LARP_FSR_PATH` (if set) or `folder` (`bin\fsr`),
    /// and verifies that at least one upscaler provider is available on `device`.
    pub(crate) fn start(device: &ID3D12Device, folder: &Path) -> Result<Fsr, String> {
        use windows_sys::Win32::System::LibraryLoader::{LOAD_WITH_ALTERED_SEARCH_PATH, LoadLibraryExW};
        let dir = std::env::var("LARP_FSR_PATH")
            .ok()
            .map(|s| s.trim().to_owned())
            .filter(|s| !s.is_empty())
            .map(PathBuf::from)
            .unwrap_or_else(|| folder.to_path_buf());
        let dll = dir.join(LOADER);
        if !dll.is_file() {
            return Err(format!("there is no {}", dll.display()));
        }
        // SAFETY: a NUL-terminated path; altered search finds sibling effect DLLs in the same folder.
        let module = unsafe { LoadLibraryExW(wide(dll.as_os_str()).as_ptr(), std::ptr::null_mut(), LOAD_WITH_ALTERED_SEARCH_PATH) };
        if module.is_null() {
            return Err(format!("{} could not be loaded", dll.display()));
        }
        let module = module as usize;
        // SAFETY: exports of `amd_fidelityfx_loader_dx12.dll` matching `ffx_api.h`.
        let (create, destroy, query, dispatch) = unsafe {
            (
                std::mem::transmute::<usize, FfxCreate>(export(module, c"ffxCreateContext")?),
                std::mem::transmute::<usize, FfxDestroy>(export(module, c"ffxDestroyContext")?),
                std::mem::transmute::<usize, FfxQuery>(export(module, c"ffxQuery")?),
                std::mem::transmute::<usize, FfxDispatch>(export(module, c"ffxDispatch")?),
            )
        };
        let versions = Self::query_versions(query, device);
        if versions.is_empty() {
            return Err(format!("the FidelityFX runtime at {} offers no upscaler on this device", dll.display()));
        }
        let newest = versions[0].clone();
        tracing::info!("FSR: loaded {}; available upscaler versions: {}", dll.display(), versions.join(", "));
        Ok(Fsr { device: device.clone(), create, destroy, query, dispatch, version: Mutex::new(newest) })
    }

    fn query_versions(query: FfxQuery, device: &ID3D12Device) -> Vec<String> {
        let mut count = 0u64;
        let mut q = GetVersions {
            header: Header::new(QUERY_GET_VERSIONS),
            create_desc_type: CREATE_UPSCALE,
            device: device.as_raw(),
            count: &mut count,
            ids: std::ptr::null_mut(),
            names: std::ptr::null_mut(),
        };
        // SAFETY: query without context; writes `count`.
        if unsafe { query(std::ptr::null_mut(), &mut q.header) } != OK || count == 0 {
            return Vec::new();
        }
        let mut ids = vec![0u64; count as usize];
        let mut names = vec![std::ptr::null::<u8>(); count as usize];
        q.ids = ids.as_mut_ptr();
        q.names = names.as_mut_ptr();
        // SAFETY: arrays sized to `count`.
        if unsafe { query(std::ptr::null_mut(), &mut q.header) } != OK {
            return Vec::new();
        }
        names
            .into_iter()
            .take(count as usize)
            .map(|name| {
                if name.is_null() {
                    "?".to_owned()
                } else {
                    // SAFETY: NUL-terminated string owned by the runtime.
                    unsafe { CStr::from_ptr(name.cast()) }.to_string_lossy().into_owned()
                }
            })
            .collect()
    }

    fn provider_version(&self, context: &mut FfxContext) -> Option<String> {
        let mut q = ProviderVersion { header: Header::new(QUERY_GET_PROVIDER_VERSION), id: 0, name: std::ptr::null() };
        // SAFETY: a live context; writes `q.name`.
        if unsafe { (self.query)(context, &mut q.header) } != OK || q.name.is_null() {
            return None;
        }
        // SAFETY: NUL-terminated string owned by the runtime.
        Some(unsafe { CStr::from_ptr(q.name.cast()) }.to_string_lossy().into_owned())
    }

    /// The running (or newest available) FSR version string, e.g. `"3.1.4"` or `"4.0.0"`.
    pub(crate) fn version(&self) -> String {
        self.version.lock().unwrap_or_else(PoisonError::into_inner).clone()
    }

    /// Creates an FSR upscaler context for up to `max_render` -> `max_output`.
    pub(crate) fn feature(self: &Arc<Fsr>, of: &Create, max_render: [u32; 2], max_output: [u32; 2]) -> Result<Feature, String> {
        let mut backend = BackendDx12 { header: Header::new(CREATE_BACKEND_DX12), device: self.device.as_raw() };
        let mut flags = of.ffx_flags();
        if without_auto_exposure() {
            flags &= !AUTO_EXPOSURE;
        }
        let mut desc = CreateUpscale {
            header: Header { kind: CREATE_UPSCALE, next: &mut backend.header },
            flags,
            max_render,
            max_upscale: max_output,
            message: Some(message as Message),
        };
        let mut handle: FfxContext = std::ptr::null_mut();
        // SAFETY: valid description chain alive for the call.
        let result = unsafe { (self.create)(&mut handle, &mut desc.header, std::ptr::null()) };
        if result != OK || handle.is_null() {
            return Err(format!("FSR is not made for {max_render:?} to {max_output:?} (code {result})"));
        }
        if let Some(running) = self.provider_version(&mut handle) {
            *self.version.lock().unwrap_or_else(PoisonError::into_inner) = running;
        }
        Ok(Feature { fsr: self.clone(), handle: Mutex::new(handle), max_render, output: max_output, next: AtomicU64::new(0) })
    }
}

/// Inputs for one FSR dispatch.
pub(crate) struct Frame<'a> {
    pub(crate) colour: &'a ID3D12Resource,
    pub(crate) depth: &'a ID3D12Resource,
    pub(crate) motion: &'a ID3D12Resource,
    pub(crate) exposure: Option<&'a ID3D12Resource>,
    pub(crate) reactive: Option<&'a ID3D12Resource>,
    pub(crate) transparency: Option<&'a ID3D12Resource>,
    pub(crate) output: &'a ID3D12Resource,
    pub(crate) jitter: [f32; 2],
    pub(crate) motion_scale: [f32; 2],
    pub(crate) render: [u32; 2],
    pub(crate) upscale: [u32; 2],
    pub(crate) frame_ms: f32,
    pub(crate) pre_exposure: f32,
    pub(crate) reset: bool,
    pub(crate) planes: [f32; 2],
    pub(crate) angle: f32,
    pub(crate) meters: f32,
    pub(crate) flags: u32,
}

/// One live FSR upscaler context. Must not be dropped until the GPU has finished all command lists that used it.
pub(crate) struct Feature {
    fsr: Arc<Fsr>,
    handle: Mutex<FfxContext>,
    pub(crate) max_render: [u32; 2],
    pub(crate) output: [u32; 2],
    next: AtomicU64,
}

// SAFETY: the FFX context handle is accessed exclusively under `self.handle`.
unsafe impl Send for Feature {}
// SAFETY: as above.
unsafe impl Sync for Feature {}

impl Feature {
    /// Records one FSR upscale dispatch into `list`. All textures must be in `COMMON` before and are returned to `COMMON` after.
    /// Returns whether temporal history was reset (`anew`).
    pub(crate) fn evaluate(&self, list: &ID3D12GraphicsCommandList7, of: &Frame, call: u64) -> Result<bool, String> {
        let mut handle = self.handle.lock().unwrap_or_else(PoisonError::into_inner);
        let anew = of.reset || self.next.load(Relaxed) != call;
        let reads: Vec<&ID3D12Resource> = [Some(of.colour), Some(of.depth), Some(of.motion), of.exposure, of.reactive, of.transparency]
            .into_iter()
            .flatten()
            .collect();
        let turn = |there: bool| {
            let mut all: Vec<_> = reads.iter().map(|r| barrier(r, D3D12_BARRIER_LAYOUT_SHADER_RESOURCE, D3D12_BARRIER_ACCESS_SHADER_RESOURCE, there)).collect();
            all.push(barrier(of.output, D3D12_BARRIER_LAYOUT_UNORDERED_ACCESS, D3D12_BARRIER_ACCESS_UNORDERED_ACCESS, there));
            let group = D3D12_BARRIER_GROUP {
                Type: D3D12_BARRIER_TYPE_TEXTURE,
                NumBarriers: all.len() as u32,
                Anonymous: D3D12_BARRIER_GROUP_0 { pTextureBarriers: all.as_ptr() },
            };
            // SAFETY: an open command list and a barrier array alive for the call.
            unsafe { list.Barrier(&[group]) };
        };
        let desc = DispatchUpscale {
            header: Header::new(DISPATCH_UPSCALE),
            command_list: list.as_raw(),
            resources: [
                resource(of.colour, STATE_COMPUTE_READ),
                resource(of.depth, STATE_COMPUTE_READ),
                resource(of.motion, STATE_COMPUTE_READ),
                of.exposure.map_or(Resource::NONE, |r| resource(r, STATE_COMPUTE_READ)),
                of.reactive.map_or(Resource::NONE, |r| resource(r, STATE_COMPUTE_READ)),
                of.transparency.map_or(Resource::NONE, |r| resource(r, STATE_COMPUTE_READ)),
                resource(of.output, STATE_UNORDERED_ACCESS),
            ],
            jitter: of.jitter,
            vectors_scale: of.motion_scale,
            render: of.render,
            upscale: of.upscale,
            // Hustler's own RCAS pass handles sharpening uniformly across DLSS and FSR.
            sharpen: 0,
            sharpness: 0.0,
            frame_ms: of.frame_ms,
            pre_exposure: pre_exposure_override().unwrap_or(of.pre_exposure),
            reset: u8::from(anew),
            planes: of.planes,
            fov: of.angle,
            meters: of.meters,
            flags: of.flags,
        };
        turn(true);
        // SAFETY: live FFX context, open command list, and resources in their stated layouts.
        let result = unsafe { (self.fsr.dispatch)(&mut *handle, &desc.header) };
        turn(false);
        self.next.store(if result == OK { call + 1 } else { 0 }, Relaxed);
        if result == OK { Ok(anew) } else { Err(format!("FSR makes no picture (code {result})")) }
    }
}

impl Drop for Feature {
    fn drop(&mut self) {
        let handle = self.handle.get_mut().unwrap_or_else(PoisonError::into_inner);
        if !handle.is_null() {
            // SAFETY: context owned exclusively here, retired after GPU completion.
            let result = unsafe { (self.fsr.destroy)(handle, std::ptr::null()) };
            if result != OK {
                tracing::warn!("FSR: context could not be destroyed (code {result})");
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::render::testgpu::Gpu;

    #[test]
    fn no_loader_is_an_error_and_not_a_crash() {
        let Some(gpu) = Gpu::get() else { return };
        let nowhere = std::env::temp_dir().join("hustler-no-fsr-here");
        let why = Fsr::start(&gpu.device, &nowhere).err().expect("there is none");
        assert!(why.contains(LOADER) || why.contains("no upscaler"), "{why}");
    }

    #[test]
    fn auto_exposure_and_pre_exposure_parsing() {
        assert!(!parse_without_auto_exposure(None));
        assert!(!parse_without_auto_exposure(Some("1")));
        assert!(parse_without_auto_exposure(Some("0")));
        assert!(parse_without_auto_exposure(Some(" off ")));
        assert!(parse_without_auto_exposure(Some("FALSE")));
        assert_eq!(parse_pre_exposure(None), None);
        assert_eq!(parse_pre_exposure(Some("0.5")), Some(0.5));
        assert_eq!(parse_pre_exposure(Some("0")), None);
        assert_eq!(parse_pre_exposure(Some("-1.0")), None);
        assert_eq!(parse_pre_exposure(Some("NaN")), None);
    }

    #[test]
    fn surface_format_maps_common_dxgi_formats() {
        assert_eq!(surface_format(DXGI_FORMAT_R16G16B16A16_FLOAT), 4);
        assert_eq!(surface_format(DXGI_FORMAT_R11G11B10_FLOAT), 16);
        assert_eq!(surface_format(DXGI_FORMAT_R16G16_FLOAT), 18);
        assert_eq!(surface_format(DXGI_FORMAT_D32_FLOAT), 28);
        assert_eq!(surface_format(DXGI_FORMAT_R32_FLOAT), 28);
        assert_eq!(surface_format(DXGI_FORMAT_R8_UNORM), 25);
        assert_eq!(surface_format(DXGI_FORMAT_UNKNOWN), 0);
    }
}
