//! Optional mirrored borders for Latewarp. Adapted from tomk134's vodka-fw
//! patch 1d559c9a (GPL-3.0-or-later).
//!
//! A reflected edge supplies texture where the warp would repeat a single
//! scanline. It cannot recover the scene beyond the camera's field of view.

use std::mem::ManuallyDrop;
use std::sync::{Arc, Mutex};

use windows::Win32::Graphics::Direct3D12::*;
use windows::Win32::Graphics::Dxgi::Common::*;

use super::{View, WarpFrameInputs, latewarp_mats, new_latewarp, transition};
use crate::dlss::Latewarp;

const READ: D3D12_RESOURCE_STATES = D3D12_RESOURCE_STATE_NON_PIXEL_SHADER_RESOURCE;
const WRITE: D3D12_RESOURCE_STATES = D3D12_RESOURCE_STATE_UNORDERED_ACCESS;
const SLOTS: usize = 8;
const VIEWS: u32 = 4;
const DEPTH: DXGI_FORMAT = DXGI_FORMAT_R32_FLOAT;
const CODE: &[u8] = include_bytes!("../../../shaders/framewarp_margin.dxil");

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Layout {
    size: [u32; 2],
    depth: [u32; 2],
    pad: u32,
    depth_pad: [u32; 2],
    format: DXGI_FORMAT,
    depth_srv: DXGI_FORMAT,
}

impl Layout {
    fn new(
        color: &D3D12_RESOURCE_DESC,
        depth: &D3D12_RESOURCE_DESC,
        output: &D3D12_RESOURCE_DESC,
        render: [u32; 2],
        pad: u32,
    ) -> Option<Self> {
        let plain = |d: &D3D12_RESOURCE_DESC| {
            d.Dimension == D3D12_RESOURCE_DIMENSION_TEXTURE2D
                && d.DepthOrArraySize == 1
                && d.SampleDesc.Count == 1
                && d.MipLevels == 1
        };
        if !(1..=256).contains(&pad)
            || !plain(color)
            || !plain(depth)
            || !plain(output)
            || color.Flags.contains(D3D12_RESOURCE_FLAG_DENY_SHADER_RESOURCE)
            || depth.Flags.contains(D3D12_RESOURCE_FLAG_DENY_SHADER_RESOURCE)
            || !output.Flags.contains(D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS)
            || (color.Width, color.Height) != (output.Width, output.Height)
            || u64::from(render[0]) > depth.Width
            || render[1] > depth.Height
        {
            return None;
        }
        // Preserve the stored values. A typed sRGB SRV would decode them
        // before the UNORM UAV store, and integer views cannot bind here.
        let format = match color.Format {
            DXGI_FORMAT_R8G8B8A8_TYPELESS | DXGI_FORMAT_R8G8B8A8_UNORM => DXGI_FORMAT_R8G8B8A8_UNORM,
            DXGI_FORMAT_B8G8R8A8_TYPELESS | DXGI_FORMAT_B8G8R8A8_UNORM => DXGI_FORMAT_B8G8R8A8_UNORM,
            DXGI_FORMAT_R10G10B10A2_TYPELESS | DXGI_FORMAT_R10G10B10A2_UNORM => DXGI_FORMAT_R10G10B10A2_UNORM,
            DXGI_FORMAT_R16G16B16A16_TYPELESS | DXGI_FORMAT_R16G16B16A16_FLOAT => DXGI_FORMAT_R16G16B16A16_FLOAT,
            _ => return None,
        };
        if format != output.Format {
            return None;
        }
        // Plane zero of a typeless depth/stencil resource is the depth.
        // A fully typed DSV resource cannot be reinterpreted as an SRV.
        let depth_srv = match depth.Format {
            DXGI_FORMAT_R32_TYPELESS | DXGI_FORMAT_R32_FLOAT => DEPTH,
            DXGI_FORMAT_R16_TYPELESS | DXGI_FORMAT_R16_UNORM => DXGI_FORMAT_R16_UNORM,
            DXGI_FORMAT_R24G8_TYPELESS => DXGI_FORMAT_R24_UNORM_X8_TYPELESS,
            DXGI_FORMAT_R32G8X24_TYPELESS => DXGI_FORMAT_R32_FLOAT_X8X24_TYPELESS,
            _ => return None,
        };
        let size = [u32::try_from(color.Width).ok()?, color.Height];
        let limit = D3D12_REQ_TEXTURE2D_U_OR_V_DIMENSION;
        let mut depth_pad = [0; 2];
        for i in 0..2 {
            if size[i] < pad || size[i] > limit - 2 * pad || !(1..=limit).contains(&render[i]) {
                return None;
            }
            // Scale each axis independently, to the nearest depth texel.
            let n = (pad * render[i] + size[i] / 2) / size[i];
            if n == 0 || n > render[i] || render[i] + 2 * n > limit {
                return None;
            }
            depth_pad[i] = n;
        }
        let plan = Self {
            size,
            depth: render,
            pad,
            depth_pad,
            format,
            depth_srv,
        };
        let pixels = |[w, h]: [u32; 2]| u64::from(w) * u64::from(h);
        let bpp = if format == DXGI_FORMAT_R16G16B16A16_FLOAT { 8 } else { 4 };
        let bytes = 2 * bpp * pixels(plan.wide()) + 4 * pixels(plan.wide_depth());
        // Bound the payload even for a legal but extremely large D3D texture.
        (bytes <= 256 * 1024 * 1024).then_some(plan)
    }

    fn wide(self) -> [u32; 2] {
        self.size.map(|n| n + 2 * self.pad)
    }

    fn wide_depth(self) -> [u32; 2] {
        [0, 1].map(|i| self.depth[i] + 2 * self.depth_pad[i])
    }

    fn constants(self) -> [u32; 8] {
        let [w, h] = self.size;
        let [dw, dh] = self.depth;
        let [dx, dy] = self.depth_pad;
        [w, h, dw, dh, self.pad, self.pad, dx, dy]
    }

    fn crop(self) -> D3D12_BOX {
        D3D12_BOX {
            left: self.pad,
            top: self.pad,
            front: 0,
            right: self.pad + self.size[0],
            bottom: self.pad + self.size[1],
            back: 1,
        }
    }

    fn camera(self, view: &View) -> View {
        let mut wide = *view;
        // Row vectors. Scale the projection's columns and its inverse's rows.
        for i in 0..2 {
            let scale = f64::from(self.size[i]) / f64::from(self.wide()[i]);
            for j in 0..4 {
                wide.to_clip[j][i] *= scale;
                wide.from_clip[i][j] /= scale;
            }
        }
        wide
    }
}

struct Pass {
    root: ID3D12RootSignature,
    pipeline: ID3D12PipelineState,
    heap: ID3D12DescriptorHeap,
    slots: [Arc<()>; SLOTS],
}

impl Pass {
    fn new(device: &ID3D12Device) -> windows::core::Result<Self> {
        // SAFETY: precompiled DXIL with embedded root signature.
        unsafe {
            let root: ID3D12RootSignature = device.CreateRootSignature(0, CODE)?;
            let desc = D3D12_COMPUTE_PIPELINE_STATE_DESC {
                pRootSignature: ManuallyDrop::new(Some(root.clone())),
                CS: D3D12_SHADER_BYTECODE {
                    pShaderBytecode: CODE.as_ptr().cast(),
                    BytecodeLength: CODE.len(),
                },
                ..Default::default()
            };
            let pipeline = device.CreateComputePipelineState(&desc);
            drop(ManuallyDrop::into_inner(desc.pRootSignature));
            let pipeline = pipeline?;
            let heap = device.CreateDescriptorHeap(&D3D12_DESCRIPTOR_HEAP_DESC {
                Type: D3D12_DESCRIPTOR_HEAP_TYPE_CBV_SRV_UAV,
                NumDescriptors: SLOTS as u32 * VIEWS,
                Flags: D3D12_DESCRIPTOR_HEAP_FLAG_SHADER_VISIBLE,
                NodeMask: 0,
            })?;
            Ok(Self {
                root,
                pipeline,
                heap,
                slots: std::array::from_fn(|_| Arc::new(())),
            })
        }
    }

    fn dispatch(
        &self,
        device: &ID3D12Device,
        list: &ID3D12GraphicsCommandList,
        slot: usize,
        color: &ID3D12Resource,
        depth: &ID3D12Resource,
        targets: &Targets,
    ) {
        let layout = targets.layout;
        let constants = layout.constants();
        let [x, y] = [0, 1].map(|i| layout.wide()[i].max(layout.wide_depth()[i]).div_ceil(8));
        // SAFETY: the slot is exclusively leased until this list retires. Both
        // inputs are in READ. Only our two private UAVs change state here.
        unsafe {
            let step = device.GetDescriptorHandleIncrementSize(D3D12_DESCRIPTOR_HEAP_TYPE_CBV_SRV_UAV);
            let offset = slot as u32 * VIEWS * step;
            let cpu = |i: u32| D3D12_CPU_DESCRIPTOR_HANDLE {
                ptr: self.heap.GetCPUDescriptorHandleForHeapStart().ptr + (offset + i * step) as usize,
            };
            let gpu = D3D12_GPU_DESCRIPTOR_HANDLE {
                ptr: self.heap.GetGPUDescriptorHandleForHeapStart().ptr + u64::from(offset),
            };
            for (i, src, dst, format) in [
                (0, color, &targets.color, layout.format),
                (1, depth, &targets.depth, layout.depth_srv),
            ] {
                let srv = D3D12_SHADER_RESOURCE_VIEW_DESC {
                    Format: format,
                    ViewDimension: D3D12_SRV_DIMENSION_TEXTURE2D,
                    Shader4ComponentMapping: D3D12_DEFAULT_SHADER_4_COMPONENT_MAPPING,
                    Anonymous: D3D12_SHADER_RESOURCE_VIEW_DESC_0 {
                        Texture2D: D3D12_TEX2D_SRV { MipLevels: 1, ..Default::default() },
                    },
                };
                device.CreateShaderResourceView(src, Some(&srv), cpu(i));
                // These are our own fully typed, single-mip textures.
                device.CreateUnorderedAccessView(dst, None, None, cpu(i + 2));
            }
            list.SetDescriptorHeaps(&[Some(self.heap.clone())]);
            list.SetComputeRootSignature(&self.root);
            list.SetPipelineState(&self.pipeline);
            list.SetComputeRoot32BitConstants(0, 8, constants.as_ptr().cast(), 0);
            list.SetComputeRootDescriptorTable(1, gpu);
            let barriers = |from, to| [transition(&targets.color, from, to), transition(&targets.depth, from, to)];
            list.ResourceBarrier(&barriers(READ, WRITE));
            list.Dispatch(x, y, 1);
            list.ResourceBarrier(&barriers(WRITE, READ));
        }
    }
}

struct Targets {
    layout: Layout,
    ngx: Mutex<Latewarp>,
    color: ID3D12Resource,
    depth: ID3D12Resource,
    out: ID3D12Resource,
}

impl Targets {
    fn new(device: &ID3D12Device, layout: Layout) -> Option<Self> {
        for (format, write) in [(layout.format, true), (layout.depth_srv, false), (DEPTH, true)] {
            let mut support = D3D12_FEATURE_DATA_FORMAT_SUPPORT {
                Format: format,
                ..Default::default()
            };
            // SAFETY: a plain query into a matching, live support structure.
            unsafe {
                device
                    .CheckFeatureSupport(
                        D3D12_FEATURE_FORMAT_SUPPORT,
                        (&raw mut support).cast(),
                        size_of_val(&support) as u32,
                    )
                    .ok()?;
            }
            let mut required = D3D12_FORMAT_SUPPORT1_TEXTURE2D | D3D12_FORMAT_SUPPORT1_SHADER_LOAD;
            if write {
                required |= D3D12_FORMAT_SUPPORT1_TYPED_UNORDERED_ACCESS_VIEW | D3D12_FORMAT_SUPPORT1_SHADER_SAMPLE;
                if !support.Support2.contains(D3D12_FORMAT_SUPPORT2_UAV_TYPED_STORE) {
                    return None;
                }
            }
            if !support.Support1.contains(required) {
                return None;
            }
        }
        let texture = |[width, height]: [u32; 2], format, state| {
            let heap = D3D12_HEAP_PROPERTIES {
                Type: D3D12_HEAP_TYPE_DEFAULT,
                ..Default::default()
            };
            let desc = D3D12_RESOURCE_DESC {
                Dimension: D3D12_RESOURCE_DIMENSION_TEXTURE2D,
                Width: u64::from(width),
                Height: height,
                DepthOrArraySize: 1,
                MipLevels: 1,
                Format: format,
                SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
                Flags: D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS,
                ..Default::default()
            };
            let mut made: Option<ID3D12Resource> = None;
            // SAFETY: checked extent and typed UAV format, default heap.
            unsafe {
                device
                    .CreateCommittedResource(&heap, D3D12_HEAP_FLAG_NONE, &desc, state, None, &mut made)
                    .ok()?;
            }
            made
        };
        Some(Self {
            layout,
            ngx: Mutex::new(new_latewarp()?),
            color: texture(layout.wide(), layout.format, READ)?,
            depth: texture(layout.wide_depth(), DEPTH, READ)?,
            out: texture(layout.wide(), layout.format, WRITE)?,
        })
    }

    fn crop(&self, list: &ID3D12GraphicsCommandList, output: &ID3D12Resource) {
        let src = D3D12_RESOURCE_STATE_COPY_SOURCE;
        let dst = D3D12_RESOURCE_STATE_COPY_DEST;
        // SAFETY: matching formats, full-sized destination and a checked center
        // box. Both textures are in WRITE on entry and restored before return.
        unsafe {
            let location = |r: &ID3D12Resource| D3D12_TEXTURE_COPY_LOCATION {
                pResource: std::mem::transmute_copy(r),
                Type: D3D12_TEXTURE_COPY_TYPE_SUBRESOURCE_INDEX,
                Anonymous: D3D12_TEXTURE_COPY_LOCATION_0 { SubresourceIndex: 0 },
            };
            list.ResourceBarrier(&[transition(&self.out, WRITE, src), transition(output, WRITE, dst)]);
            list.CopyTextureRegion(&location(output), 0, 0, 0, &location(&self.out), Some(&self.layout.crop()));
            list.ResourceBarrier(&[transition(&self.out, src, WRITE), transition(output, dst, WRITE)]);
        }
    }
}

/// The calling list holds this through its completion fence, even if NGX
/// failed after the dispatch. No modulo reuse of live descriptor ranges.
#[must_use]
pub(crate) struct Hold {
    _slot: Arc<()>,
    _pass: Arc<Pass>,
    _targets: Arc<Targets>,
    _resources: [ID3D12Resource; 3],
}

#[derive(Default)]
pub(super) struct Margin {
    pass: Option<Arc<Pass>>,
    targets: [Option<Arc<Targets>>; 2],
    failed: bool,
}

fn free_slot<T>(slots: &[Arc<T>]) -> Option<usize> {
    slots.iter().position(|s| Arc::strong_count(s) == 1)
}

fn target_slot<T>(slots: &[Option<Arc<T>>], matches: impl Fn(&T) -> bool) -> Option<usize> {
    slots
        .iter()
        .position(|s| s.as_deref().is_some_and(&matches))
        .or_else(|| slots.iter().position(|s| s.as_ref().is_none_or(|t| Arc::strong_count(t) == 1)))
}

impl Margin {
    fn disable(&mut self) {
        self.failed = true;
        self.targets = [None, None];
        self.pass = None;
    }

    pub(super) fn before_resize(&mut self) {
        for entry in &mut self.targets {
            if entry.as_ref().is_some_and(|t| Arc::strong_count(t) == 1) {
                *entry = None;
            }
        }
    }

    /// Inputs enter and leave in READ, output in WRITE. None means no
    /// commands recorded, so the caller can evaluate its original warp.
    #[expect(clippy::too_many_arguments, reason = "margin mirror + evaluate inputs")]
    pub(super) fn record(
        &mut self,
        device: &ID3D12Device,
        list: &ID3D12GraphicsCommandList,
        color: &ID3D12Resource,
        output: &ID3D12Resource,
        inputs: &WarpFrameInputs,
        target: &View,
        pad: u32,
    ) -> Option<(bool, Hold)> {
        if pad == 0 || self.failed {
            return None;
        }
        // SAFETY: the caller owns all three textures for the recording.
        let layout = unsafe {
            Layout::new(&color.GetDesc(), &inputs.depth.GetDesc(), &output.GetDesc(), inputs.depth_size, pad)?
        };
        if self.pass.is_none() {
            match Pass::new(device) {
                Ok(pass) => self.pass = Some(Arc::new(pass)),
                Err(error) => {
                    tracing::warn!(%error, "frame warp: mirrored edge shader unavailable, using original warp");
                    self.disable();
                    return None;
                }
            }
        }
        let pass = self.pass.as_ref()?;
        let slot = free_slot(&pass.slots)?;
        let index = target_slot(&self.targets, |t| t.layout == layout)?;
        let entry = &mut self.targets[index];
        if entry.as_ref().is_none_or(|t| t.layout != layout) {
            *entry = None;
            let Some(made) = Targets::new(device, layout) else {
                tracing::warn!(?layout, "frame warp: mirrored edge targets unavailable, using original warp");
                self.disable();
                return None;
            };
            tracing::info!(?layout, "frame warp: mirrored edge targets created");
            *entry = Some(Arc::new(made));
        }
        let targets = entry.as_ref()?;
        let hold = Hold {
            _slot: pass.slots[slot].clone(),
            _pass: pass.clone(),
            _targets: targets.clone(),
            _resources: [color.clone(), inputs.depth.clone(), output.clone()],
        };
        pass.dispatch(device, list, slot, color, &inputs.depth, targets);
        let mats = latewarp_mats(&layout.camera(target), &layout.camera(&inputs.view));
        let ok = targets
            .ngx
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .evaluate(
                list,
                &targets.color,
                &targets.depth,
                &targets.out,
                layout.wide(),
                layout.wide_depth(),
                inputs.depth_inverted,
                mats,
            );
        if ok {
            targets.crop(list, output);
        } else {
            self.disable();
        }
        Some((ok, hold))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn desc(format: DXGI_FORMAT) -> D3D12_RESOURCE_DESC {
        D3D12_RESOURCE_DESC {
            Dimension: D3D12_RESOURCE_DIMENSION_TEXTURE2D,
            Width: 1920,
            Height: 1080,
            DepthOrArraySize: 1,
            MipLevels: 1,
            Format: format,
            SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
            ..Default::default()
        }
    }

    fn inputs() -> [D3D12_RESOURCE_DESC; 3] {
        let color = desc(DXGI_FORMAT_R8G8B8A8_TYPELESS);
        let depth = desc(DXGI_FORMAT_R32_TYPELESS);
        let mut output = desc(DXGI_FORMAT_R8G8B8A8_UNORM);
        output.Flags = D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS;
        [color, depth, output]
    }

    #[test]
    fn combined_mirror_shader_is_valid_dxil() {
        assert!(CODE.starts_with(b"DXBC"));
    }

    #[test]
    fn centered_crop_preserves_every_pixel_and_reflects_both_sides() {
        let [color, depth, output] = inputs();
        let layout = Layout::new(&color, &depth, &output, [1279, 713], 96).unwrap();
        assert_eq!(layout.constants(), [1920, 1080, 1279, 713, 96, 96, 64, 63]);
        assert_eq!(layout.wide(), [2112, 1272]);
        assert_eq!(layout.wide_depth(), [1407, 839]);
        let crop = layout.crop();
        assert_eq!((crop.left, crop.top, crop.right, crop.bottom), (96, 96, 2016, 1176));
        for (n, pad) in [(1920i32, 96), (713, 63), (1, 1), (8, 8)] {
            for p in -pad..n + pad {
                let pixel = p.max(-1 - p).min(2 * n - 1 - p);
                let wrapped = p.rem_euclid(2 * n);
                let expected = if wrapped < n { wrapped } else { 2 * n - 1 - wrapped };
                assert_eq!(pixel, expected);
            }
        }
    }

    #[test]
    fn crop_undoes_projection_scaling_and_keeps_the_camera_inverse() {
        let [color, depth, output] = inputs();
        let layout = Layout::new(&color, &depth, &output, [1280, 720], 96).unwrap();
        let view = crate::render::framewarp::tests::test_view([1.0, 2.0, 3.0], 0.03, -0.01);
        let wide = layout.camera(&view);
        assert_eq!(wide.to_world, view.to_world);
        assert_eq!(wide.from_world, view.from_world);
        for i in 0..2 {
            for x in [-1.0, -0.25, 0.0, 0.5, 1.0] {
                let projected = x * wide.to_clip[i][i] / view.to_clip[i][i];
                let cropped = (projected + 1.0) * 0.5 * f64::from(layout.wide()[i]) - 96.0;
                assert!((cropped - (x + 1.0) * 0.5 * f64::from(layout.size[i])).abs() < 1e-9);
            }
            assert!((wide.from_clip[i][i] * wide.to_clip[i][i] - 1.0).abs() < 1e-6);
        }
    }

    #[test]
    fn typed_views_are_compatible_with_the_resource_and_the_output() {
        let [mut color, mut depth, mut output] = inputs();
        fn plan(c: &D3D12_RESOURCE_DESC, d: &D3D12_RESOURCE_DESC, o: &D3D12_RESOURCE_DESC) -> Option<Layout> {
            Layout::new(c, d, o, [1280, 720], 96)
        }
        for (src, srv) in [
            (DXGI_FORMAT_R32_TYPELESS, DEPTH),
            (DXGI_FORMAT_R16_TYPELESS, DXGI_FORMAT_R16_UNORM),
            (DXGI_FORMAT_R24G8_TYPELESS, DXGI_FORMAT_R24_UNORM_X8_TYPELESS),
            (DXGI_FORMAT_R32G8X24_TYPELESS, DXGI_FORMAT_R32_FLOAT_X8X24_TYPELESS),
        ] {
            depth.Format = src;
            let layout = plan(&color, &depth, &output).unwrap();
            assert_eq!(layout.depth_srv, srv);
            assert_eq!(layout.format, DXGI_FORMAT_R8G8B8A8_UNORM);
        }
        depth.Format = DXGI_FORMAT_D32_FLOAT;
        assert!(plan(&color, &depth, &output).is_none());
        depth.Format = DEPTH;
        color.Format = DXGI_FORMAT_R8G8B8A8_UNORM_SRGB;
        assert!(plan(&color, &depth, &output).is_none());
        color.Format = DXGI_FORMAT_R16G16B16A16_TYPELESS;
        assert!(plan(&color, &depth, &output).is_none());
        output.Format = DXGI_FORMAT_R16G16B16A16_FLOAT;
        assert!(plan(&color, &depth, &output).is_some());
        depth.Flags = D3D12_RESOURCE_FLAG_DENY_SHADER_RESOURCE;
        assert!(plan(&color, &depth, &output).is_none());
    }

    #[test]
    fn opt_out_and_invalid_or_excessive_allocations_fall_back() {
        let [mut color, depth, mut output] = inputs();
        for (size, pad) in [
            ([1280, 720], 0),
            ([1280, 720], 257),
            ([0, 720], 96),
            ([1921, 1080], 96),
            ([1, 1], 8),
            ([u32::MAX, 1], u32::MAX),
        ] {
            assert!(Layout::new(&color, &depth, &output, size, pad).is_none());
        }
        color.SampleDesc.Count = 4;
        assert!(Layout::new(&color, &depth, &output, [1280, 720], 96).is_none());
        color.SampleDesc.Count = 1;
        for width in [95, 16384, u64::MAX] {
            color.Width = width;
            output.Width = width;
            assert!(Layout::new(&color, &depth, &output, [1280, 720], 96).is_none());
        }
        color.Width = 8192;
        output.Width = 8192;
        color.Height = 8192;
        output.Height = 8192;
        assert!(Layout::new(&color, &depth, &output, [1280, 720], 96).is_none());
    }

    #[test]
    fn outstanding_guards_block_descriptor_rewrites_and_target_eviction() {
        let slots: [_; SLOTS] = std::array::from_fn(|_| Arc::new(()));
        let mut held = slots.to_vec();
        assert_eq!(free_slot(&slots), None);
        held.remove(3);
        assert_eq!(free_slot(&slots), Some(3));
        let sets = [Some(Arc::new(1)), Some(Arc::new(2))];
        let mut guards = sets.clone();
        assert_eq!(target_slot(&sets, |n| *n == 2), Some(1));
        assert_eq!(target_slot(&sets, |n| *n == 3), None);
        drop(guards[0].take());
        assert_eq!(target_slot(&sets, |n| *n == 3), Some(0));
        assert_eq!(target_slot(&sets, |n| *n == 2), Some(1));
    }
}
