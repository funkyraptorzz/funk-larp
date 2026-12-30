//! NVIDIA DLSS 5 Neural Rendering (NGX Feature ID 18, `nvngx_dlssnr.dll`).
//!
//! Runs on the finished HUDless 3D picture (`render::screen::State::show`) right
//! before Frame Warp, HUD compositing, and Frame Generation:
//!
//! 1. **Capture** (`capture`): copies depth + motion vectors from the upscaler
//!    dispatch (`dlss::game`) into a 4-slot ring resting in `NON_PIXEL_SHADER_RESOURCE`.
//! 2. **Encode** (`nr_pass.dxil` / `nr_kept.dxil`): converts the SDR or HDR10
//!    PQ/BT.2020 picture into an 8-bit display-encoded sRGB proxy at the working
//!    scale (`100%`, `75%`, `50%`).
//! 3. **Model** (NGX Feature 18): evaluates DLSS 5 Neural Rendering via either
//!    the driver's NGX core (`SignedNgx`, RTX 50 Blackwell) or direct D3D12 ABI
//!    (`DirectSession` with `caller.rs` IAT hook for `openNR` / standalone
//!    `nvngx_dlssnr.dll`).
//! 4. **Resolve** (`nr_pass.dxil` / `nr_kept.dxil`): transfers the model's delta
//!    back onto the full-resolution SDR/HDR10 picture in linear light while
//!    preserving highlights (`MAX_RATIO = 2.0`) and emissive lights (`95%`).

mod caller;
mod direct;

use std::ffi::c_void;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering::Relaxed};
use std::sync::{Arc, Mutex, PoisonError};

use larp_game::settings::Target;
use windows::Win32::Graphics::Direct3D12::*;
use windows::Win32::Graphics::Dxgi::Common::*;
use windows::core::Interface;

use crate::dlss::ngx::{Map, Ngx, said};
use crate::streamline::Scene;

const NR_PASS_DXIL: &[u8] = include_bytes!("../../../shaders/nr_pass.dxil");
const NR_KEPT_DXIL: &[u8] = include_bytes!("../../../shaders/nr_kept.dxil");

const MODEL_DLL: &str = "nvngx_dlssnr.dll";
const CAPTURE_SLOTS: usize = 4;
const FLIGHT_SLOTS: usize = 8;
const SLOTS_PER_FRAME: u32 = 8; // 4 for encode (t0..t2, u0) + 4 for resolve (t0..t2, u0)

static ASKED: AtomicBool = AtomicBool::new(false);
static SCALE: AtomicU32 = AtomicU32::new(1.0_f32.to_bits());
static AVAILABLE: AtomicBool = AtomicBool::new(true);
static FAILURE_REASON: Mutex<Option<&'static str>> = Mutex::new(None);

/// Enables or disables DLSS 5 Neural Rendering live.
pub(crate) fn ask(on: Option<bool>) {
    let want = on.unwrap_or(false);
    ASKED.store(want, Relaxed);
    if want {
        // Allow retry if the player toggles it back on after a transient issue.
        AVAILABLE.store(true, Relaxed);
    }
}

/// Sets the DLSS 5 Neural Rendering working resolution scale (`0.25..=1.0`).
pub(crate) fn ask_scale(scale: Option<f64>) {
    let s = scale.map_or(1.0, |v| (v as f32).clamp(0.25, 1.0));
    SCALE.store(s.to_bits(), Relaxed);
}

/// Whether the player currently wants DLSS 5 Neural Rendering active.
pub(crate) fn active() -> bool {
    ASKED.load(Relaxed) && AVAILABLE.load(Relaxed)
}

/// Reason DLSS 5 Neural Rendering cannot run, shown in F10 if unavailable.
pub(crate) fn missing(target: Target) -> Option<&'static str> {
    if !matches!(target, Target::NeuralRendering | Target::NeuralRenderingScale) {
        return None;
    }
    if AVAILABLE.load(Relaxed) {
        return None;
    }
    *FAILURE_REASON.lock().unwrap_or_else(PoisonError::into_inner)
}

fn set_unavailable(reason: &'static str) {
    AVAILABLE.store(false, Relaxed);
    *FAILURE_REASON.lock().unwrap_or_else(PoisonError::into_inner) = Some(reason);
}

// ============================================================================
// Depth + Motion Vector Capture Ring (from dlss::game upscaler hook)
// ============================================================================

struct CapturedSlot {
    depth: ID3D12Resource,
    motion: ID3D12Resource,
    depth_fmt: DXGI_FORMAT,
    depth_size: [u32; 2],
    motion_fmt: DXGI_FORMAT,
    motion_size: [u32; 2],
}

#[derive(Clone)]
struct CapturedFrame {
    depth: ID3D12Resource,
    motion: ID3D12Resource,
    render_size: [u32; 2],
    mvec_size: [u32; 2],
    mvec_scale: [f32; 2],
    depth_inverted: bool,
    reset: bool,
    serial: u64,
}

struct CaptureRing {
    slots: [Option<CapturedSlot>; CAPTURE_SLOTS],
    next: usize,
    latest: Option<CapturedFrame>,
}

static CAPTURE: Mutex<CaptureRing> = Mutex::new(CaptureRing {
    slots: [const { None }; CAPTURE_SLOTS],
    next: 0,
    latest: None,
});
static CAPTURE_SERIAL: AtomicU64 = AtomicU64::new(0);

fn resource_info(res: &ID3D12Resource) -> ([u32; 2], DXGI_FORMAT) {
    // SAFETY: plain D3D12 descriptor query.
    let desc = unsafe { res.GetDesc() };
    ([desc.Width as u32, desc.Height], desc.Format)
}

fn create_copy_texture(device: &ID3D12Device, size: [u32; 2], format: DXGI_FORMAT, initial: D3D12_RESOURCE_STATES, flags: D3D12_RESOURCE_FLAGS) -> Result<ID3D12Resource, String> {
    let heap = D3D12_HEAP_PROPERTIES { Type: D3D12_HEAP_TYPE_DEFAULT, ..Default::default() };
    let desc = D3D12_RESOURCE_DESC {
        Dimension: D3D12_RESOURCE_DIMENSION_TEXTURE2D,
        Width: u64::from(size[0]),
        Height: size[1],
        DepthOrArraySize: 1,
        MipLevels: 1,
        Format: format,
        SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
        Layout: D3D12_TEXTURE_LAYOUT_UNKNOWN,
        Flags: flags,
        ..Default::default()
    };
    let mut out: Option<ID3D12Resource> = None;
    // SAFETY: standard committed default-heap 2D texture creation.
    unsafe { device.CreateCommittedResource(&heap, D3D12_HEAP_FLAG_NONE, &desc, initial, None, &mut out) }
        .map_err(|e| format!("DLSS 5 NR texture {size:?} {format:?}: {e}"))?;
    out.ok_or_else(|| "DLSS 5 NR: CreateCommittedResource returned null".into())
}

fn legacy_barrier(list: &ID3D12GraphicsCommandList, res: &ID3D12Resource, before: D3D12_RESOURCE_STATES, after: D3D12_RESOURCE_STATES) {
    if before == after {
        return;
    }
    let barrier = D3D12_RESOURCE_BARRIER {
        Type: D3D12_RESOURCE_BARRIER_TYPE_TRANSITION,
        Flags: D3D12_RESOURCE_BARRIER_FLAG_NONE,
        Anonymous: D3D12_RESOURCE_BARRIER_0 {
            Transition: std::mem::ManuallyDrop::new(D3D12_RESOURCE_TRANSITION_BARRIER {
                pResource: std::mem::ManuallyDrop::new(Some(res.clone())),
                Subresource: D3D12_RESOURCE_BARRIER_ALL_SUBRESOURCES,
                StateBefore: before,
                StateAfter: after,
            }),
        },
    };
    // SAFETY: valid open command list and live resource.
    unsafe {
        list.ResourceBarrier(&[barrier]);
    }
}

/// Captures depth and motion vectors from the upscaler dispatch (`dlss::game`)
/// so DLSS 5 Neural Rendering can run at present time with valid temporal guides.
pub(crate) fn capture(
    list: &ID3D12GraphicsCommandList,
    device: &ID3D12Device,
    depth: &ID3D12Resource,
    motion: &ID3D12Resource,
    scene: &Scene,
) {
    if !active() {
        return;
    }
    let (d_size, d_fmt) = resource_info(depth);
    let (m_size, m_fmt) = resource_info(motion);
    if d_size[0] == 0 || d_size[1] == 0 || m_size[0] == 0 || m_size[1] == 0 {
        return;
    }
    let mut ring = CAPTURE.lock().unwrap_or_else(PoisonError::into_inner);
    let idx = ring.next % CAPTURE_SLOTS;
    let needs_new = ring.slots[idx].as_ref().is_none_or(|s| {
        s.depth_size != d_size || s.depth_fmt != d_fmt || s.motion_size != m_size || s.motion_fmt != m_fmt
    });
    if needs_new {
        let Ok(d_copy) = create_copy_texture(device, d_size, d_fmt, D3D12_RESOURCE_STATE_NON_PIXEL_SHADER_RESOURCE, D3D12_RESOURCE_FLAG_NONE) else {
            return;
        };
        let Ok(m_copy) = create_copy_texture(device, m_size, m_fmt, D3D12_RESOURCE_STATE_NON_PIXEL_SHADER_RESOURCE, D3D12_RESOURCE_FLAG_NONE) else {
            return;
        };
        ring.slots[idx] = Some(CapturedSlot {
            depth: d_copy,
            motion: m_copy,
            depth_fmt: d_fmt,
            depth_size: d_size,
            motion_fmt: m_fmt,
            motion_size: m_size,
        });
    }
    let Some(slot) = ring.slots[idx].as_ref() else { return };

    // Copy both guides (source rests in COMMON after upscaler; our copies rest in NON_PIXEL_SHADER_RESOURCE).
    legacy_barrier(list, depth, D3D12_RESOURCE_STATE_COMMON, D3D12_RESOURCE_STATE_COPY_SOURCE);
    legacy_barrier(list, motion, D3D12_RESOURCE_STATE_COMMON, D3D12_RESOURCE_STATE_COPY_SOURCE);
    legacy_barrier(list, &slot.depth, D3D12_RESOURCE_STATE_NON_PIXEL_SHADER_RESOURCE, D3D12_RESOURCE_STATE_COPY_DEST);
    legacy_barrier(list, &slot.motion, D3D12_RESOURCE_STATE_NON_PIXEL_SHADER_RESOURCE, D3D12_RESOURCE_STATE_COPY_DEST);
    // SAFETY: matching formats and dimensions.
    unsafe {
        list.CopyResource(&slot.depth, depth);
        list.CopyResource(&slot.motion, motion);
    }
    legacy_barrier(list, depth, D3D12_RESOURCE_STATE_COPY_SOURCE, D3D12_RESOURCE_STATE_COMMON);
    legacy_barrier(list, motion, D3D12_RESOURCE_STATE_COPY_SOURCE, D3D12_RESOURCE_STATE_COMMON);
    legacy_barrier(list, &slot.depth, D3D12_RESOURCE_STATE_COPY_DEST, D3D12_RESOURCE_STATE_NON_PIXEL_SHADER_RESOURCE);
    legacy_barrier(list, &slot.motion, D3D12_RESOURCE_STATE_COPY_DEST, D3D12_RESOURCE_STATE_NON_PIXEL_SHADER_RESOURCE);

    let serial = CAPTURE_SERIAL.fetch_add(1, Relaxed) + 1;
    ring.latest = Some(CapturedFrame {
        depth: slot.depth.clone(),
        motion: slot.motion.clone(),
        render_size: scene.drawn,
        mvec_size: m_size,
        mvec_scale: scene.motion_scale,
        depth_inverted: scene.depth_inverted,
        reset: scene.reset,
        serial,
    });
    ring.next = ring.next.wrapping_add(1);
}

// ============================================================================
// Compute Pass (encode_pass + resolve_pass)
// ============================================================================

#[repr(C)]
struct PassParams {
    mode: u32,
    hdr: u32,
    src_srgb: u32,
    same_size: u32,
    src_w: u32,
    src_h: u32,
    work_w: u32,
    work_h: u32,
    white: f32,
    max_ratio: f32,
    mix: f32,
    lights: f32,
}

struct Pass {
    root: ID3D12RootSignature,
    pso_main: ID3D12PipelineState,
    pso_kept: ID3D12PipelineState,
    heap: ID3D12DescriptorHeap,
    stride: u32,
    frame: u32,
}

impl Pass {
    fn new(device: &ID3D12Device) -> Result<Self, String> {
        let ranges_srv = [D3D12_DESCRIPTOR_RANGE {
            RangeType: D3D12_DESCRIPTOR_RANGE_TYPE_SRV,
            NumDescriptors: 3,
            BaseShaderRegister: 0,
            RegisterSpace: 0,
            OffsetInDescriptorsFromTableStart: 0,
        }];
        let ranges_uav = [D3D12_DESCRIPTOR_RANGE {
            RangeType: D3D12_DESCRIPTOR_RANGE_TYPE_UAV,
            NumDescriptors: 1,
            BaseShaderRegister: 0,
            RegisterSpace: 0,
            OffsetInDescriptorsFromTableStart: 0,
        }];
        let params = [
            D3D12_ROOT_PARAMETER {
                ParameterType: D3D12_ROOT_PARAMETER_TYPE_32BIT_CONSTANTS,
                Anonymous: D3D12_ROOT_PARAMETER_0 {
                    Constants: D3D12_ROOT_CONSTANTS { ShaderRegister: 0, RegisterSpace: 0, Num32BitValues: 12 },
                },
                ShaderVisibility: D3D12_SHADER_VISIBILITY_ALL,
            },
            D3D12_ROOT_PARAMETER {
                ParameterType: D3D12_ROOT_PARAMETER_TYPE_DESCRIPTOR_TABLE,
                Anonymous: D3D12_ROOT_PARAMETER_0 {
                    DescriptorTable: D3D12_ROOT_DESCRIPTOR_TABLE { NumDescriptorRanges: 1, pDescriptorRanges: ranges_srv.as_ptr() },
                },
                ShaderVisibility: D3D12_SHADER_VISIBILITY_ALL,
            },
            D3D12_ROOT_PARAMETER {
                ParameterType: D3D12_ROOT_PARAMETER_TYPE_DESCRIPTOR_TABLE,
                Anonymous: D3D12_ROOT_PARAMETER_0 {
                    DescriptorTable: D3D12_ROOT_DESCRIPTOR_TABLE { NumDescriptorRanges: 1, pDescriptorRanges: ranges_uav.as_ptr() },
                },
                ShaderVisibility: D3D12_SHADER_VISIBILITY_ALL,
            },
        ];
        let sampler = [D3D12_STATIC_SAMPLER_DESC {
            Filter: D3D12_FILTER_MIN_MAG_LINEAR_MIP_POINT,
            AddressU: D3D12_TEXTURE_ADDRESS_MODE_CLAMP,
            AddressV: D3D12_TEXTURE_ADDRESS_MODE_CLAMP,
            AddressW: D3D12_TEXTURE_ADDRESS_MODE_CLAMP,
            ShaderRegister: 0,
            RegisterSpace: 0,
            ShaderVisibility: D3D12_SHADER_VISIBILITY_ALL,
            MaxLOD: f32::MAX,
            ..Default::default()
        }];
        let desc = D3D12_ROOT_SIGNATURE_DESC {
            NumParameters: params.len() as u32,
            pParameters: params.as_ptr(),
            NumStaticSamplers: sampler.len() as u32,
            pStaticSamplers: sampler.as_ptr(),
            Flags: D3D12_ROOT_SIGNATURE_FLAG_NONE,
        };
        let mut blob = None;
        let mut err = None;
        // SAFETY: valid root signature description.
        unsafe { D3D12SerializeRootSignature(&desc, D3D_ROOT_SIGNATURE_VERSION_1, &mut blob, Some(&mut err)) }
            .map_err(|e| format!("DLSS 5 NR root signature serialize: {e}"))?;
        let blob = blob.ok_or("DLSS 5 NR root signature blob empty")?;
        // SAFETY: serialized blob buffer.
        let bytes = unsafe { std::slice::from_raw_parts(blob.GetBufferPointer() as *const u8, blob.GetBufferSize()) };
        // SAFETY: valid device and root signature bytes.
        let root: ID3D12RootSignature = unsafe { device.CreateRootSignature(0, bytes) }
            .map_err(|e| format!("DLSS 5 NR CreateRootSignature: {e}"))?;

        let make_pso = |dxil: &'static [u8]| -> Result<ID3D12PipelineState, String> {
            let pso_desc = D3D12_COMPUTE_PIPELINE_STATE_DESC {
                pRootSignature: std::mem::ManuallyDrop::new(Some(root.clone())),
                CS: D3D12_SHADER_BYTECODE { pShaderBytecode: dxil.as_ptr().cast(), BytecodeLength: dxil.len() },
                ..Default::default()
            };
            // SAFETY: valid compute pipeline description with precompiled DXIL.
            let pso = unsafe { device.CreateComputePipelineState(&pso_desc) }
                .map_err(|e| format!("DLSS 5 NR CreateComputePipelineState: {e}"));
            let _ = std::mem::ManuallyDrop::into_inner(pso_desc.pRootSignature);
            pso
        };
        let pso_main = make_pso(NR_PASS_DXIL)?;
        let pso_kept = make_pso(NR_KEPT_DXIL)?;

        let heap_desc = D3D12_DESCRIPTOR_HEAP_DESC {
            Type: D3D12_DESCRIPTOR_HEAP_TYPE_CBV_SRV_UAV,
            NumDescriptors: (FLIGHT_SLOTS as u32) * SLOTS_PER_FRAME,
            Flags: D3D12_DESCRIPTOR_HEAP_FLAG_SHADER_VISIBLE,
            NodeMask: 0,
        };
        // SAFETY: valid descriptor heap creation.
        let heap: ID3D12DescriptorHeap = unsafe { device.CreateDescriptorHeap(&heap_desc) }
            .map_err(|e| format!("DLSS 5 NR CreateDescriptorHeap: {e}"))?;
        // SAFETY: plain query.
        let stride = unsafe { device.GetDescriptorHandleIncrementSize(D3D12_DESCRIPTOR_HEAP_TYPE_CBV_SRV_UAV) };
        Ok(Self { root, pso_main, pso_kept, heap, stride, frame: 0 })
    }

    fn slot_handles(&self, base_slot: u32) -> (D3D12_CPU_DESCRIPTOR_HANDLE, D3D12_GPU_DESCRIPTOR_HANDLE) {
        // SAFETY: valid heap and in-bounds slot.
        unsafe {
            let mut cpu = self.heap.GetCPUDescriptorHandleForHeapStart();
            let mut gpu = self.heap.GetGPUDescriptorHandleForHeapStart();
            let off = u64::from(base_slot) * u64::from(self.stride);
            cpu.ptr += off as usize;
            gpu.ptr += off;
            (cpu, gpu)
        }
    }

    fn write_srv(&self, device: &ID3D12Device, slot: u32, res: &ID3D12Resource, format: DXGI_FORMAT) {
        let (cpu, _) = self.slot_handles(slot);
        let desc = D3D12_SHADER_RESOURCE_VIEW_DESC {
            Format: format,
            ViewDimension: D3D12_SRV_DIMENSION_TEXTURE2D,
            Shader4ComponentMapping: D3D12_DEFAULT_SHADER_4_COMPONENT_MAPPING,
            Anonymous: D3D12_SHADER_RESOURCE_VIEW_DESC_0 {
                Texture2D: D3D12_TEX2D_SRV { MostDetailedMip: 0, MipLevels: 1, PlaneSlice: 0, ResourceMinLODClamp: 0.0 },
            },
        };
        // SAFETY: valid device, resource, and CPU descriptor handle.
        unsafe { device.CreateShaderResourceView(res, Some(&desc), cpu) };
    }

    fn write_uav(&self, device: &ID3D12Device, slot: u32, res: &ID3D12Resource, format: DXGI_FORMAT) {
        let (cpu, _) = self.slot_handles(slot);
        let desc = D3D12_UNORDERED_ACCESS_VIEW_DESC {
            Format: format,
            ViewDimension: D3D12_UAV_DIMENSION_TEXTURE2D,
            Anonymous: D3D12_UNORDERED_ACCESS_VIEW_DESC_0 {
                Texture2D: D3D12_TEX2D_UAV { MipSlice: 0, PlaneSlice: 0 },
            },
        };
        // SAFETY: valid device, resource, and CPU descriptor handle.
        unsafe { device.CreateUnorderedAccessView(res, None, Some(&desc), cpu) };
    }

    #[expect(clippy::too_many_arguments, reason = "compute dispatch inputs")]
    fn dispatch(
        &self,
        device: &ID3D12Device,
        list: &ID3D12GraphicsCommandList,
        slot_base: u32,
        kept: bool,
        params: &PassParams,
        t0: (&ID3D12Resource, DXGI_FORMAT),
        t1: (&ID3D12Resource, DXGI_FORMAT),
        t2: (&ID3D12Resource, DXGI_FORMAT),
        u0: (&ID3D12Resource, DXGI_FORMAT),
        dispatch_size: [u32; 2],
    ) {
        self.write_srv(device, slot_base, t0.0, t0.1);
        self.write_srv(device, slot_base + 1, t1.0, t1.1);
        self.write_srv(device, slot_base + 2, t2.0, t2.1);
        self.write_uav(device, slot_base + 3, u0.0, u0.1);
        let (_, gpu_srv) = self.slot_handles(slot_base);
        let (_, gpu_uav) = self.slot_handles(slot_base + 3);
        let pso = if kept { &self.pso_kept } else { &self.pso_main };
        // SAFETY: valid open graphics command list, bound heap and root signature.
        unsafe {
            list.SetDescriptorHeaps(&[Some(self.heap.clone())]);
            list.SetComputeRootSignature(&self.root);
            list.SetPipelineState(pso);
            list.SetComputeRoot32BitConstants(0, 12, (params as *const PassParams).cast(), 0);
            list.SetComputeRootDescriptorTable(1, gpu_srv);
            list.SetComputeRootDescriptorTable(2, gpu_uav);
            list.Dispatch(dispatch_size[0].div_ceil(8), dispatch_size[1].div_ceil(8), 1);
        }
    }
}

// ============================================================================
// NGX Feature 18 Backend (SignedNgx or DirectSession)
// ============================================================================

enum NrBackend {
    SignedNgx(Arc<Ngx>),
    Direct(direct::DirectSession, Arc<Ngx>),
}

impl NrBackend {
    fn ngx(&self) -> &Arc<Ngx> {
        match self {
            Self::SignedNgx(ngx) | Self::Direct(_, ngx) => ngx,
        }
    }

    fn create(&self, list: &ID3D12GraphicsCommandList, map: &Map) -> Result<*mut c_void, u32> {
        match self {
            Self::SignedNgx(ngx) => ngx.create_feature_18(list, map),
            Self::Direct(session, _) => session.create_feature(list, map),
        }
    }

    fn evaluate(&self, list: &ID3D12GraphicsCommandList, handle: *mut c_void, map: &Map) -> Result<(), u32> {
        match self {
            Self::SignedNgx(ngx) => ngx.evaluate_feature_18(list, handle, map),
            Self::Direct(session, _) => session.evaluate_feature(list, handle, map),
        }
    }

    fn release(&self, handle: *mut c_void) {
        match self {
            Self::SignedNgx(ngx) => ngx.release_feature(handle),
            Self::Direct(session, _) => session.release_feature(handle),
        }
    }
}

fn find_nr_dll() -> Option<PathBuf> {
    let mut dirs = Vec::new();
    if let Ok(exe) = std::env::current_exe()
        && let Some(dir) = exe.parent()
    {
        dirs.push(dir.join("dlss-nr-compat"));
        dirs.push(dir.join("dlss"));
        dirs.push(dir.to_path_buf());
        if let Some(parent) = dir.parent() {
            dirs.push(parent.join("dlss-nr-compat"));
            dirs.push(parent.join("bin").join("dlss"));
        }
    }
    for dir in dirs {
        let candidate = dir.join(MODEL_DLL);
        if candidate.is_file() {
            return Some(candidate);
        }
    }
    None
}

fn open_backend(device: &ID3D12Device) -> Result<NrBackend, &'static str> {
    let Some(ngx) = crate::dlss::ngx_for_latewarp() else {
        tracing::warn!("DLSS 5 NR: NGX core not available (requires NVIDIA RTX GPU)");
        return Err("DLSS 5 Neural Rendering requires an NVIDIA RTX GPU and NGX driver.");
    };
    let (avail, needs_driver, init_res) = ngx.probe_nr();
    tracing::info!(?avail, ?needs_driver, init_res = ?init_res.map(said), "DLSS 5 NR: NGX capability probe");
    if needs_driver.is_some_and(|v| v != 0) {
        tracing::warn!("DLSS 5 NR: NVIDIA driver update required");
        return Err("DLSS 5 Neural Rendering requires a newer NVIDIA driver.");
    }
    if avail == Some(1) {
        tracing::info!("DLSS 5 NR: using native SignedNgx backend (Feature 18)");
        return Ok(NrBackend::SignedNgx(ngx));
    }
    // Fallback: direct D3D12 ABI on nvngx_dlssnr.dll (for openNR on RTX 20/30/40 or silent NGX on Blackwell).
    let Some(path) = find_nr_dll() else {
        tracing::warn!("DLSS 5 NR: nvngx_dlssnr.dll not found in bin\\dlss\\ or dlss-nr-compat\\");
        return Err("nvngx_dlssnr.dll not found in bin\\dlss\\ (or dlss-nr-compat\\ for RTX 20/30/40).");
    };
    match direct::DirectSession::open(&path, device, ngx.clone()) {
        Ok(session) => Ok(NrBackend::Direct(session, ngx)),
        Err(why) => {
            tracing::warn!("DLSS 5 NR: direct backend failed: {why}");
            Err("DLSS 5 Neural Rendering failed to initialize on this GPU/driver.")
        }
    }
}

fn configure_creation(map: &Map, work: [u32; 2]) {
    map.set_u32(c"DLSSNR.Enabled", 1);
    map.set_u32(c"DLSSNR.Width", work[0]);
    map.set_u32(c"DLSSNR.Height", work[1]);
    map.set_u32(c"CreationNodeMask", 1);
    map.set_u32(c"VisibilityNodeMask", 1);
    map.set_u32(c"DLSSNR.Hint.Render.Preset", 0); // Auto
    map.set_f32(c"DLSSNR.Intensity", 1.0);
    map.set_u32(c"DLSSNR.Style", 1); // Natural
    map.set_f32(c"DLSSNR.LocalStructureStrength", 1.0);
    map.set_f32(c"DLSSNR.LocalToneStrength", 0.0);
    map.set_f32(c"DLSSNR.SkinStructureStrength", -1.0); // Auto
    map.set_u32(c"DLSSNR.UseAutoMask", 1);
    map.set_u32(c"DLSSNR.UICorrection", 1);
    map.set_resource(c"DLSSNR.ControlMask", None);
    map.set_resource(c"DLSSNR.UI", None);
    map.set_resource(c"DLSSNR.UIAlpha", None);
    map.set_resource(c"DLSSNR.Backbuffer", None);
    for key in [
        c"DLSSNR.ControlMaskSubrectBaseX",
        c"DLSSNR.ControlMaskSubrectBaseY",
        c"DLSSNR.ControlMaskSubrectWidth",
        c"DLSSNR.ControlMaskSubrectHeight",
        c"DLSSNR.UISubrectBaseX",
        c"DLSSNR.UISubrectBaseY",
        c"DLSSNR.UISubrectWidth",
        c"DLSSNR.UISubrectHeight",
        c"DLSSNR.UIAlphaSubrectBaseX",
        c"DLSSNR.UIAlphaSubrectBaseY",
        c"DLSSNR.UIAlphaSubrectWidth",
        c"DLSSNR.UIAlphaSubrectHeight",
        c"DLSSNR.BackbufferSubrectBaseX",
        c"DLSSNR.BackbufferSubrectBaseY",
        c"DLSSNR.BackbufferSubrectWidth",
        c"DLSSNR.BackbufferSubrectHeight",
    ] {
        map.set_u32(key, 0);
    }
}

#[expect(clippy::too_many_arguments, reason = "NGX Feature 18 evaluation inputs")]
fn configure_evaluation(
    map: &Map,
    proxy: &ID3D12Resource,
    model_out: &ID3D12Resource,
    guide: &CapturedFrame,
    work: [u32; 2],
    reset: bool,
) {
    map.set_u32(c"DLSSNR.Enabled", 1);
    map.set_u32(c"DLSSNR.Width", work[0]);
    map.set_u32(c"DLSSNR.Height", work[1]);
    map.set_resource(c"DLSSNR.Color", Some(proxy));
    map.set_resource(c"DLSSNR.Output", Some(model_out));
    map.set_resource(c"DLSSNR.Depth", Some(&guide.depth));
    map.set_resource(c"DLSSNR.MVec", Some(&guide.motion));
    map.set_u32(c"DLSSNR.ColorSubrectBaseX", 0);
    map.set_u32(c"DLSSNR.ColorSubrectBaseY", 0);
    map.set_u32(c"DLSSNR.ColorSubrectWidth", work[0]);
    map.set_u32(c"DLSSNR.ColorSubrectHeight", work[1]);
    map.set_u32(c"DLSSNR.OutputSubrectBaseX", 0);
    map.set_u32(c"DLSSNR.OutputSubrectBaseY", 0);
    map.set_u32(c"DLSSNR.OutputSubrectWidth", work[0]);
    map.set_u32(c"DLSSNR.OutputSubrectHeight", work[1]);
    map.set_u32(c"DLSSNR.DepthSubrectBaseX", 0);
    map.set_u32(c"DLSSNR.DepthSubrectBaseY", 0);
    map.set_u32(c"DLSSNR.DepthSubrectWidth", guide.render_size[0]);
    map.set_u32(c"DLSSNR.DepthSubrectHeight", guide.render_size[1]);
    map.set_u32(c"DLSSNR.MVecSubrectBaseX", 0);
    map.set_u32(c"DLSSNR.MVecSubrectBaseY", 0);
    map.set_u32(c"DLSSNR.MVecSubrectWidth", guide.mvec_size[0]);
    map.set_u32(c"DLSSNR.MVecSubrectHeight", guide.mvec_size[1]);
    map.set_u32(c"DLSSNR.DepthInverted", u32::from(guide.depth_inverted));
    map.set_u32(c"DLSSNR.Reset", u32::from(reset || guide.reset));
    let sx = if guide.mvec_scale[0] == 0.0 { 1.0 } else { guide.mvec_scale[0] };
    let sy = if guide.mvec_scale[1] == 0.0 { 1.0 } else { guide.mvec_scale[1] };
    map.set_f32(c"DLSSNR.MVecScaleX", sx);
    map.set_f32(c"DLSSNR.MVecScaleY", sy);
    // Re-apply live tuning every frame.
    map.set_f32(c"DLSSNR.Intensity", 1.0);
    map.set_u32(c"DLSSNR.Style", 1);
    map.set_f32(c"DLSSNR.LocalStructureStrength", 1.0);
    map.set_f32(c"DLSSNR.LocalToneStrength", 0.0);
    map.set_f32(c"DLSSNR.SkinStructureStrength", -1.0);
    map.set_u32(c"DLSSNR.UseAutoMask", 1);
}

// ============================================================================
// Runtime State & Present Entry Point
// ============================================================================

struct Surfaces {
    work: [u32; 2],
    size: [u32; 2],
    format: DXGI_FORMAT,
    proxy: ID3D12Resource,
    model: ID3D12Resource,
    resolved: [ID3D12Resource; FLIGHT_SLOTS],
}

struct NrState {
    backend: Option<NrBackend>,
    pass: Option<Pass>,
    map: Option<Map>,
    handle: *mut c_void,
    handle_work: [u32; 2],
    surfaces: Option<Surfaces>,
    last_serial: u64,
    first_frame: bool,
}

// SAFETY: only accessed under `STATE` mutex.
unsafe impl Send for NrState {}

impl NrState {
    fn release_handle(&mut self) {
        if !self.handle.is_null() {
            if let Some(backend) = &self.backend {
                backend.release(self.handle);
            }
            self.handle = std::ptr::null_mut();
            self.handle_work = [0, 0];
        }
    }
}

static STATE: Mutex<NrState> = Mutex::new(NrState {
    backend: None,
    pass: None,
    map: None,
    handle: std::ptr::null_mut(),
    handle_work: [0, 0],
    surfaces: None,
    last_serial: 0,
    first_frame: true,
});

/// Releases all NR GPU resources and feature handles (call after GPU queue settles).
pub(crate) fn reset() {
    let mut s = STATE.lock().unwrap_or_else(PoisonError::into_inner);
    s.release_handle();
    s.map = None;
    s.surfaces = None;
    s.pass = None;
    s.backend = None;
    s.first_frame = true;
    let mut cap = CAPTURE.lock().unwrap_or_else(PoisonError::into_inner);
    cap.latest = None;
    cap.slots = [const { None }; CAPTURE_SLOTS];
}

fn work_size(size: [u32; 2], scale: f32) -> [u32; 2] {
    let round_even = |n: u32| -> u32 {
        let v = ((n as f32 * scale).round() as u32).max(64);
        (v & !1).max(64)
    };
    [round_even(size[0]), round_even(size[1])]
}

fn storage_format(format: DXGI_FORMAT) -> Option<(DXGI_FORMAT, bool)> {
    match format {
        DXGI_FORMAT_R8G8B8A8_UNORM => Some((DXGI_FORMAT_R8G8B8A8_UNORM, false)),
        DXGI_FORMAT_R8G8B8A8_UNORM_SRGB => Some((DXGI_FORMAT_R8G8B8A8_UNORM, true)),
        DXGI_FORMAT_B8G8R8A8_UNORM => Some((DXGI_FORMAT_B8G8R8A8_UNORM, false)),
        DXGI_FORMAT_B8G8R8A8_UNORM_SRGB => Some((DXGI_FORMAT_B8G8R8A8_UNORM, true)),
        DXGI_FORMAT_R10G10B10A2_UNORM => Some((DXGI_FORMAT_R10G10B10A2_UNORM, false)),
        _ => None,
    }
}

/// Runs DLSS 5 Neural Rendering on the finished HUDless 3D picture (`source`).
/// Returns `Some(resolved_texture)` (in `COMMON` state) on success, or `None`
/// to pass `source` through unchanged.
pub(crate) fn present(
    device: &ID3D12Device,
    list7: &ID3D12GraphicsCommandList7,
    source: &ID3D12Resource,
    size: [u32; 2],
    format: DXGI_FORMAT,
    hdr: bool,
    white: f32,
) -> Option<ID3D12Resource> {
    if !active() {
        return None;
    }
    let (store_fmt, src_srgb) = storage_format(format)?;
    if hdr && store_fmt != DXGI_FORMAT_R10G10B10A2_UNORM {
        return None;
    }
    let guide = CAPTURE.lock().unwrap_or_else(PoisonError::into_inner).latest.clone()?;
    let list: ID3D12GraphicsCommandList = list7.cast().ok()?;
    let scale = f32::from_bits(SCALE.load(Relaxed)).clamp(0.25, 1.0);
    let work = work_size(size, scale);

    let mut s = STATE.lock().unwrap_or_else(PoisonError::into_inner);
    if s.backend.is_none() {
        match open_backend(device) {
            Ok(b) => s.backend = Some(b),
            Err(why) => {
                set_unavailable(why);
                return None;
            }
        }
    }
    if s.pass.is_none() {
        match Pass::new(device) {
            Ok(p) => s.pass = Some(p),
            Err(why) => {
                tracing::warn!("DLSS 5 NR: compute pass creation failed: {why}");
                set_unavailable("DLSS 5 Neural Rendering shader setup failed.");
                return None;
            }
        }
    }
    if s.map.is_none() {
        let ngx = s.backend.as_ref()?.ngx().clone();
        match ngx.allocate_map() {
            Ok(m) => s.map = Some(m),
            Err(why) => {
                tracing::warn!("DLSS 5 NR: parameter map allocation failed: {why}");
                set_unavailable("DLSS 5 Neural Rendering parameter allocation failed.");
                return None;
            }
        }
    }
    if s.surfaces.as_ref().is_none_or(|surf| surf.work != work || surf.size != size || surf.format != store_fmt) {
        let proxy = create_copy_texture(device, work, DXGI_FORMAT_R8G8B8A8_UNORM, D3D12_RESOURCE_STATE_NON_PIXEL_SHADER_RESOURCE, D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS).ok()?;
        let model = create_copy_texture(device, work, DXGI_FORMAT_R8G8B8A8_UNORM, D3D12_RESOURCE_STATE_UNORDERED_ACCESS, D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS).ok()?;
        let mut resolved = Vec::with_capacity(FLIGHT_SLOTS);
        for _ in 0..FLIGHT_SLOTS {
            resolved.push(create_copy_texture(device, size, store_fmt, D3D12_RESOURCE_STATE_COMMON, D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS).ok()?);
        }
        let resolved: [ID3D12Resource; FLIGHT_SLOTS] = resolved.try_into().ok()?;
        s.surfaces = Some(Surfaces { work, size, format: store_fmt, proxy, model, resolved });
    }
    if s.handle.is_null() || s.handle_work != work {
        s.release_handle();
        let map = s.map.as_ref()?;
        configure_creation(map, work);
        let backend = s.backend.as_ref()?;
        match backend.create(&list, map) {
            Ok(h) => {
                s.handle = h;
                s.handle_work = work;
                s.first_frame = true;
                tracing::info!(work = ?work, size = ?size, hdr, "DLSS 5 NR: Feature 18 created");
            }
            Err(r) => {
                tracing::warn!(result = said(r), work = ?work, "DLSS 5 NR: CreateFeature(18) failed");
                set_unavailable("DLSS 5 Neural Rendering CreateFeature(18) failed on this GPU/driver.");
                return None;
            }
        }
    }

    let same_size = work == size;
    let kept = !hdr && !src_srgb && same_size && store_fmt == DXGI_FORMAT_R8G8B8A8_UNORM;
    let frame_idx = {
        let p = s.pass.as_mut()?;
        let i = p.frame % (FLIGHT_SLOTS as u32);
        p.frame = p.frame.wrapping_add(1);
        i
    };
    let slot_base = frame_idx * SLOTS_PER_FRAME;
    let reset = s.first_frame || guide.serial == s.last_serial;
    s.first_frame = false;
    s.last_serial = guide.serial;

    let surf = s.surfaces.as_ref()?;
    let resolved = surf.resolved[frame_idx as usize].clone();
    let pass = s.pass.as_ref()?;

    let encode_params = PassParams {
        mode: if kept { 2 } else { 0 },
        hdr: u32::from(hdr),
        src_srgb: u32::from(src_srgb),
        same_size: u32::from(same_size),
        src_w: size[0],
        src_h: size[1],
        work_w: work[0],
        work_h: work[1],
        white: white.max(150.0),
        max_ratio: 2.0,
        mix: 1.0,
        lights: 0.95,
    };

    // 1. Encode source -> proxy
    legacy_barrier(&list, source, D3D12_RESOURCE_STATE_COMMON, D3D12_RESOURCE_STATE_NON_PIXEL_SHADER_RESOURCE);
    legacy_barrier(&list, &surf.proxy, D3D12_RESOURCE_STATE_NON_PIXEL_SHADER_RESOURCE, D3D12_RESOURCE_STATE_UNORDERED_ACCESS);
    pass.dispatch(
        device,
        &list,
        slot_base,
        kept,
        &encode_params,
        (source, format),
        (&surf.proxy, DXGI_FORMAT_R8G8B8A8_UNORM),
        (&surf.model, DXGI_FORMAT_R8G8B8A8_UNORM),
        (&surf.proxy, DXGI_FORMAT_R8G8B8A8_UNORM),
        work,
    );
    legacy_barrier(&list, &surf.proxy, D3D12_RESOURCE_STATE_UNORDERED_ACCESS, D3D12_RESOURCE_STATE_NON_PIXEL_SHADER_RESOURCE);

    // 2. NGX Feature 18 Evaluate (proxy + depth + motion -> model)
    let map = s.map.as_ref()?;
    configure_evaluation(map, &surf.proxy, &surf.model, &guide, work, reset);
    let backend = s.backend.as_ref()?;
    if let Err(r) = backend.evaluate(&list, s.handle, map) {
        tracing::warn!(result = said(r), "DLSS 5 NR: EvaluateFeature(18) failed");
        legacy_barrier(&list, source, D3D12_RESOURCE_STATE_NON_PIXEL_SHADER_RESOURCE, D3D12_RESOURCE_STATE_COMMON);
        set_unavailable("DLSS 5 Neural Rendering evaluation failed.");
        return None;
    }

    // 3. Resolve source + proxy + model -> resolved
    let resolve_params = PassParams { mode: if kept { 3 } else { 1 }, ..encode_params };
    legacy_barrier(&list, &surf.model, D3D12_RESOURCE_STATE_UNORDERED_ACCESS, D3D12_RESOURCE_STATE_NON_PIXEL_SHADER_RESOURCE);
    legacy_barrier(&list, &resolved, D3D12_RESOURCE_STATE_COMMON, D3D12_RESOURCE_STATE_UNORDERED_ACCESS);
    pass.dispatch(
        device,
        &list,
        slot_base + 4,
        kept,
        &resolve_params,
        (source, format),
        (&surf.proxy, DXGI_FORMAT_R8G8B8A8_UNORM),
        (&surf.model, DXGI_FORMAT_R8G8B8A8_UNORM),
        (&resolved, store_fmt),
        size,
    );
    legacy_barrier(&list, source, D3D12_RESOURCE_STATE_NON_PIXEL_SHADER_RESOURCE, D3D12_RESOURCE_STATE_COMMON);
    legacy_barrier(&list, &surf.model, D3D12_RESOURCE_STATE_NON_PIXEL_SHADER_RESOURCE, D3D12_RESOURCE_STATE_UNORDERED_ACCESS);
    legacy_barrier(&list, &resolved, D3D12_RESOURCE_STATE_UNORDERED_ACCESS, D3D12_RESOURCE_STATE_COMMON);

    Some(resolved)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn work_size_rounds_to_even_and_clamps_minimum() {
        assert_eq!(work_size([2560, 1440], 1.0), [2560, 1440]);
        assert_eq!(work_size([2560, 1440], 0.75), [1920, 1080]);
        assert_eq!(work_size([2560, 1440], 0.50), [1280, 720]);
        assert_eq!(work_size([100, 100], 0.25), [64, 64]);
    }
}
