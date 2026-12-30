//! Direct D3D12 ABI loader for `nvngx_dlssnr.dll` (used on RTX 20/30/40 via
//! openNR compatibility builds, and on RTX 50 Blackwell when NGX core does not
//! advertise `DLSSNR.Available`). Adapted from Bedrock / larpcity/larp#3157.

use std::ffi::c_void;
use std::os::windows::ffi::OsStrExt;
use std::path::Path;
use std::sync::Arc;

use windows::Win32::Graphics::Direct3D12::{ID3D12Device, ID3D12GraphicsCommandList};
use windows::core::Interface;
use windows_sys::Win32::Foundation::FreeLibrary;
use windows_sys::Win32::System::LibraryLoader::{LOAD_LIBRARY_SEARCH_SYSTEM32, LoadLibraryExW};

use super::caller;
use crate::dlss::ngx::{Evaluate, Make, Map, NEURAL_RENDERING, NGX_VERSION_API, Ngx, Params, Release, export, said, succeeded};

type Init = unsafe extern "C" fn(u64, *const u16, *mut c_void, u32, *mut Params) -> u32;
type Shutdown = unsafe extern "C" fn(*mut c_void) -> u32;

const APP_ID: u64 = 0x2448_0451;

struct Library(usize);
impl Drop for Library {
    fn drop(&mut self) {
        // SAFETY: sole reference from LoadLibraryExW.
        unsafe { FreeLibrary(self.0 as _) };
    }
}

pub(super) struct DirectSession {
    ngx: Arc<Ngx>,
    create: Make,
    evaluate: Evaluate,
    release: Release,
    shutdown: Shutdown,
    device: ID3D12Device,
    // Drop order matters: Shutdown1 runs in Drop before _caps, _imports, _library.
    _caps: Map,
    _imports: caller::Imports,
    _library: Library,
}

// SAFETY: accessed under caller's mutex and `self.ngx.one_at_a_time()`.
unsafe impl Send for DirectSession {}

impl Drop for DirectSession {
    fn drop(&mut self) {
        let _one = self.ngx.one_at_a_time();
        // SAFETY: valid device initialized with Init_Ext; all features released before Session drops.
        let r = caller::scoped(|| unsafe { (self.shutdown)(self.device.as_raw()) });
        if !succeeded(r) {
            tracing::warn!(result = said(r), "DLSS 5 NR: direct shutdown failed");
        }
    }
}

impl DirectSession {
    pub(super) fn open(path: &Path, device: &ID3D12Device, ngx: Arc<Ngx>) -> Result<Self, String> {
        let wide_path: Vec<u16> = path.as_os_str().encode_wide().chain(Some(0)).collect();
        // SAFETY: absolute path to nvngx_dlssnr.dll; system32-only dependency search.
        let module = unsafe { LoadLibraryExW(wide_path.as_ptr(), std::ptr::null_mut(), LOAD_LIBRARY_SEARCH_SYSTEM32) };
        if module.is_null() {
            return Err(format!("cannot load {}: {}", path.display(), std::io::Error::last_os_error()));
        }
        let library = Library(module as usize);
        let init = export(library.0, c"NVSDK_NGX_D3D12_Init_Ext")?;
        let create = export(library.0, c"NVSDK_NGX_D3D12_CreateFeature")?;
        let evaluate = export(library.0, c"NVSDK_NGX_D3D12_EvaluateFeature")?;
        let release = export(library.0, c"NVSDK_NGX_D3D12_ReleaseFeature")?;
        let shutdown = export(library.0, c"NVSDK_NGX_D3D12_Shutdown1")?;
        // SAFETY: standard NGX D3D12 exports on nvngx_dlssnr.dll.
        let (init, create, evaluate, release, shutdown): (Init, Make, Evaluate, Release, Shutdown) = unsafe {
            (
                std::mem::transmute(init),
                std::mem::transmute(create),
                std::mem::transmute(evaluate),
                std::mem::transmute(release),
                std::mem::transmute(shutdown),
            )
        };
        // SAFETY: `imports` drops before `library`.
        let imports = unsafe { caller::Imports::install(module) }.map_err(str::to_owned)?;
        let caps = ngx.capability_map()?;
        let data: Vec<u16> = std::env::temp_dir().as_os_str().encode_wide().chain(Some(0)).collect();
        let r = {
            let _one = ngx.one_at_a_time();
            // SAFETY: valid device, data path, and capability map retained until after Shutdown1.
            caller::scoped(|| unsafe { init(APP_ID, data.as_ptr(), device.as_raw(), NGX_VERSION_API, caps.params) })
        };
        if !succeeded(r) {
            return Err(format!("NVSDK_NGX_D3D12_Init_Ext failed ({})", said(r)));
        }
        tracing::info!(path = %path.display(), "DLSS 5 NR: direct session initialized");
        Ok(Self {
            ngx,
            create,
            evaluate,
            release,
            shutdown,
            device: device.clone(),
            _caps: caps,
            _imports: imports,
            _library: library,
        })
    }

    pub(super) fn create_feature(&self, list: &ID3D12GraphicsCommandList, map: &Map) -> Result<*mut c_void, u32> {
        let _one = self.ngx.one_at_a_time();
        let mut handle = std::ptr::null_mut();
        // SAFETY: live command list, feature 18, live parameter map.
        let r = caller::scoped(|| unsafe { (self.create)(list.as_raw(), NEURAL_RENDERING, map.params, &mut handle) });
        if succeeded(r) && !handle.is_null() { Ok(handle) } else { Err(r) }
    }

    pub(super) fn evaluate_feature(&self, list: &ID3D12GraphicsCommandList, handle: *mut c_void, map: &Map) -> Result<(), u32> {
        let _one = self.ngx.one_at_a_time();
        // SAFETY: live command list, live feature handle, live parameter map.
        let r = caller::scoped(|| unsafe { (self.evaluate)(list.as_raw(), handle, map.params, std::ptr::null()) });
        if succeeded(r) { Ok(()) } else { Err(r) }
    }

    pub(super) fn release_feature(&self, handle: *mut c_void) {
        if !handle.is_null() {
            let _one = self.ngx.one_at_a_time();
            // SAFETY: handle created by `self.create`.
            caller::scoped(|| unsafe { (self.release)(handle) });
        }
    }
}
