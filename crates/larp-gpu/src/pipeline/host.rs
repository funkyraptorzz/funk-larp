//! Host pipelines for title pipelines (decision 0007, step 3): the
//! title's graphics state with the translated shaders, under a root
//! signature of our own that the translated shaders' bindings define
//! (`larp_shader::emit`): per stage one block of root constants for the
//! user data, root views for the title's root views, static samplers for
//! the immediate samplers, and directly indexed heaps.

use std::collections::HashMap;
use std::ffi::{CStr, CString};
use std::sync::{Arc, LazyLock, OnceLock, RwLock};

use larp_shader::emit::{ROOT_CBV_SPACE, SAMPLER_SPACE, USER_DATA_SPACE, StaticSampler};
use windows::Win32::Graphics::Direct3D::ID3DBlob;
use windows::Win32::Graphics::Direct3D12::*;
use windows::Win32::Graphics::Dxgi::Common::*;
use windows::core::PCSTR;

use super::drivercomp::Demand;
use super::{Shader, Translated};
use crate::host::host;

#[cfg(test)]
#[path = "host/tests.rs"]
mod tests;

/// A stream's graphics state, owned (the title's stream lives only for the
/// creation call). Subobjects the stream leaves out keep D3D12's defaults.
pub(crate) struct GraphicsState {
    blend: D3D12_BLEND_DESC,
    sample_mask: u32,
    rasterizer: D3D12_RASTERIZER_DESC,
    depth: D3D12_DEPTH_STENCIL_DESC,
    depth_bounds: bool,
    /// Input elements, their names pointing into `names`.
    inputs: Vec<D3D12_INPUT_ELEMENT_DESC>,
    names: Vec<CString>,
    strip_cut: D3D12_INDEX_BUFFER_STRIP_CUT_VALUE,
    pub(crate) topology: D3D12_PRIMITIVE_TOPOLOGY_TYPE,
    pub(crate) targets: D3D12_RT_FORMAT_ARRAY,
    depth_format: DXGI_FORMAT,
    /// The title asked for one of the console's 16-bit depth formats
    /// (118 to 120), which the host stands in for with 24-bit depth.
    dsv_was_d16: bool,
    samples: DXGI_SAMPLE_DESC,
}

// SAFETY: `inputs`'s `SemanticName` pointers reference the `CString` heap buffers owned by
// `names`; after construction the state is only read.
unsafe impl Send for GraphicsState {}
// SAFETY: as above.
unsafe impl Sync for GraphicsState {}

impl Default for GraphicsState {
    fn default() -> Self {
        let target = D3D12_RENDER_TARGET_BLEND_DESC {
            SrcBlend: D3D12_BLEND_ONE,
            DestBlend: D3D12_BLEND_ZERO,
            BlendOp: D3D12_BLEND_OP_ADD,
            SrcBlendAlpha: D3D12_BLEND_ONE,
            DestBlendAlpha: D3D12_BLEND_ZERO,
            BlendOpAlpha: D3D12_BLEND_OP_ADD,
            LogicOp: D3D12_LOGIC_OP_NOOP,
            RenderTargetWriteMask: D3D12_COLOR_WRITE_ENABLE_ALL.0 as u8,
            ..Default::default()
        };
        let keep = D3D12_DEPTH_STENCILOP_DESC {
            StencilFailOp: D3D12_STENCIL_OP_KEEP,
            StencilDepthFailOp: D3D12_STENCIL_OP_KEEP,
            StencilPassOp: D3D12_STENCIL_OP_KEEP,
            StencilFunc: D3D12_COMPARISON_FUNC_ALWAYS,
        };
        GraphicsState {
            blend: D3D12_BLEND_DESC {
                RenderTarget: [target; 8],
                ..Default::default()
            },
            sample_mask: u32::MAX,
            rasterizer: D3D12_RASTERIZER_DESC {
                FillMode: D3D12_FILL_MODE_SOLID,
                CullMode: D3D12_CULL_MODE_BACK,
                DepthClipEnable: true.into(),
                ..Default::default()
            },
            depth: D3D12_DEPTH_STENCIL_DESC {
                DepthEnable: true.into(),
                DepthWriteMask: D3D12_DEPTH_WRITE_MASK_ALL,
                DepthFunc: D3D12_COMPARISON_FUNC_LESS,
                StencilReadMask: 0xff,
                StencilWriteMask: 0xff,
                FrontFace: keep,
                BackFace: keep,
                ..Default::default()
            },
            depth_bounds: false,
            inputs: Vec::new(),
            names: Vec::new(),
            strip_cut: D3D12_INDEX_BUFFER_STRIP_CUT_VALUE_DISABLED,
            topology: D3D12_PRIMITIVE_TOPOLOGY_TYPE_UNDEFINED,
            targets: D3D12_RT_FORMAT_ARRAY::default(),
            depth_format: DXGI_FORMAT_UNKNOWN,
            dsv_was_d16: false,
            samples: DXGI_SAMPLE_DESC {
                Count: 1,
                Quality: 0,
            },
        }
    }
}

/// A title's constant depth bias as the host takes it. On a UNORM depth
/// buffer D3D12 applies `DepthBias * 2^-bits`: the console's 16-bit depth
/// has a 24-bit stand-in on the host, where its bias would be 2^8 times too
/// small (shadow acne), so it is scaled by 256. The slope-scaled bias and
/// the clamp are in depth units and stay as they are.
///
/// Ported from Victory Bogdy V2.5.0 (GPL-3.0), `bogdy-gpu/src/pipeline/host.rs`.
fn scale_depth_bias(bias: i32, dsv_was_d16: bool) -> i32 {
    if dsv_was_d16 {
        bias.saturating_mul(256)
    } else {
        bias
    }
}

/// Integer render target formats: D3D12 cannot blend into them.
fn integer_format(f: DXGI_FORMAT) -> bool {
    matches!(
        f,
        DXGI_FORMAT_R32G32B32A32_UINT
            | DXGI_FORMAT_R32G32B32A32_SINT
            | DXGI_FORMAT_R32G32B32_UINT
            | DXGI_FORMAT_R32G32B32_SINT
            | DXGI_FORMAT_R16G16B16A16_UINT
            | DXGI_FORMAT_R16G16B16A16_SINT
            | DXGI_FORMAT_R32G32_UINT
            | DXGI_FORMAT_R32G32_SINT
            | DXGI_FORMAT_R10G10B10A2_UINT
            | DXGI_FORMAT_R8G8B8A8_UINT
            | DXGI_FORMAT_R8G8B8A8_SINT
            | DXGI_FORMAT_R16G16_UINT
            | DXGI_FORMAT_R16G16_SINT
            | DXGI_FORMAT_R32_UINT
            | DXGI_FORMAT_R32_SINT
            | DXGI_FORMAT_R8G8_UINT
            | DXGI_FORMAT_R8G8_SINT
            | DXGI_FORMAT_R16_UINT
            | DXGI_FORMAT_R16_SINT
            | DXGI_FORMAT_R8_UINT
            | DXGI_FORMAT_R8_SINT
    )
}

/// The title's blend state as the host takes it: blending off on integer
/// render targets. The console ignores blending there, and titles leave it
/// on (the world sets it on an `R8_UINT` target), but D3D12 does not allow
/// it: vkd3d-proton refuses such a pipeline with `E_INVALIDARG` ("using
/// integer format is not supported"), and its draws are lost. With one
/// description for every target, each target gets its own copy so the
/// others keep theirs.
///
/// On an Intel card under Windows ([`crate::host::is_intel`]) a target that
/// is no integer one and has write mask 0 also gets a blend that writes what
/// is there ([`host_blend_for`]).
fn host_blend(blend: &D3D12_BLEND_DESC, targets: &D3D12_RT_FORMAT_ARRAY) -> D3D12_BLEND_DESC {
    host_blend_for(blend, targets, crate::host::is_intel())
}

/// [`host_blend`] for a host that is (`intel`) or is not an Intel card under
/// Windows. Not Intel, the description is what it was before the flag: the
/// title's, or that with blending off on integer targets.
///
/// Intel's Windows compiler (`igc-default64.dll`, driver 32.0.101.9175 on an
/// Arc B580; #2246, #3990) reads a null pointer (`+0x79341f`, `+0xb354f5`; or
/// ends with `0xc0000409`) compiling a pixel shader with a discard into a
/// pipeline where a target that is no integer one has
/// `RenderTargetWriteMask == 0`: it drops the masked `SV_Target` output while
/// compiling and then reads it. Such a target gets all channels written with
/// `0 * source + 1 * destination` instead, which keeps the output and leaves
/// the target's pixels as they are (found and written by Zum0DePapaya, #3990).
fn host_blend_for(blend: &D3D12_BLEND_DESC, targets: &D3D12_RT_FORMAT_ARRAY, intel: bool) -> D3D12_BLEND_DESC {
    let count = (targets.NumRenderTargets as usize).min(8);
    let per_target = blend.IndependentBlendEnable.as_bool();
    // (By value: the title's description of target `i`.)
    let of = |i: usize| blend.RenderTarget[if per_target { i } else { 0 }];
    let integer_blend = (0..count).any(|i| integer_format(targets.RTFormats[i]) && of(i).BlendEnable.as_bool());
    let masked =
        intel && (0..count).any(|i| !integer_format(targets.RTFormats[i]) && of(i).RenderTargetWriteMask == 0);
    if !integer_blend && !masked {
        return *blend;
    }
    let mut host = *blend;
    if !per_target {
        host.IndependentBlendEnable = true.into();
        host.RenderTarget = [blend.RenderTarget[0]; 8];
    }
    if integer_blend {
        for i in 0..count {
            if integer_format(targets.RTFormats[i]) {
                host.RenderTarget[i].BlendEnable = false.into();
            }
        }
    }
    if masked {
        for i in 0..count {
            if !integer_format(targets.RTFormats[i]) && host.RenderTarget[i].RenderTargetWriteMask == 0 {
                host.RenderTarget[i] = D3D12_RENDER_TARGET_BLEND_DESC {
                    BlendEnable: true.into(),
                    LogicOpEnable: false.into(),
                    SrcBlend: D3D12_BLEND_ZERO,
                    DestBlend: D3D12_BLEND_ONE,
                    BlendOp: D3D12_BLEND_OP_ADD,
                    SrcBlendAlpha: D3D12_BLEND_ZERO,
                    DestBlendAlpha: D3D12_BLEND_ONE,
                    BlendOpAlpha: D3D12_BLEND_OP_ADD,
                    LogicOp: D3D12_LOGIC_OP_NOOP,
                    RenderTargetWriteMask: D3D12_COLOR_WRITE_ENABLE_ALL.0 as u8,
                };
            }
        }
    }
    host
}

impl GraphicsState {
    /// Whether a draw can set the quad sample mask with this pipeline (the
    /// title's dithered fade-in, `super::quad_pipeline`): depth-tested,
    /// depth format 20, triangles, one sample. Every quad mask variant seen
    /// in a catalog was of such a pipeline, but most pipelines of that kind
    /// never get one asked for.
    pub(crate) fn takes_quad_mask(&self) -> bool {
        self.depth.DepthEnable.as_bool() && self.depth_format.0 == 20 && self.topology.0 == 3 && self.samples.Count == 1
    }

    /// Takes in one subobject of a stream: its type, then its data at +4
    /// (+8 for those holding pointers). Whether it took anything from it.
    ///
    /// # Safety
    /// `at` points at a whole subobject of type `kind`.
    pub(crate) unsafe fn read(&mut self, kind: u32, at: *const u8) -> bool {
        // SAFETY: the caller passes a whole subobject.
        unsafe {
            let data = at.add(4);
            match kind {
                8 => self.blend = data.cast::<D3D12_BLEND_DESC>().read_unaligned(),
                9 => self.sample_mask = data.cast::<u32>().read_unaligned(),
                10 => self.rasterizer = data.cast::<D3D12_RASTERIZER_DESC>().read_unaligned(),
                11 => {
                    self.depth = data.cast::<D3D12_DEPTH_STENCIL_DESC>().read_unaligned();
                    self.depth_bounds = false;
                }
                21 => {
                    let d = data.cast::<D3D12_DEPTH_STENCIL_DESC1>().read_unaligned();
                    self.depth_bounds = d.DepthBoundsTestEnable.as_bool();
                    self.depth = D3D12_DEPTH_STENCIL_DESC {
                        DepthEnable: d.DepthEnable,
                        DepthWriteMask: d.DepthWriteMask,
                        DepthFunc: d.DepthFunc,
                        StencilEnable: d.StencilEnable,
                        StencilReadMask: d.StencilReadMask,
                        StencilWriteMask: d.StencilWriteMask,
                        FrontFace: d.FrontFace,
                        BackFace: d.BackFace,
                    };
                }
                12 => {
                    let layout = at.add(8).cast::<D3D12_INPUT_LAYOUT_DESC>().read_unaligned();
                    if layout.pInputElementDescs.is_null() {
                        return false;
                    }
                    let elements = std::slice::from_raw_parts(
                        layout.pInputElementDescs,
                        layout.NumElements as usize,
                    );
                    self.names = elements
                        .iter()
                        .map(|e| CStr::from_ptr(e.SemanticName.0.cast()).to_owned())
                        .collect();
                    self.inputs = elements
                        .iter()
                        .zip(&self.names)
                        .map(|(e, name)| D3D12_INPUT_ELEMENT_DESC {
                            SemanticName: PCSTR(name.as_ptr().cast()),
                            Format: DXGI_FORMAT(
                                crate::resource::pc_format(e.Format.0 as u32) as i32
                            ),
                            ..*e
                        })
                        .collect();
                }
                13 => {
                    self.strip_cut =
                        D3D12_INDEX_BUFFER_STRIP_CUT_VALUE(data.cast::<i32>().read_unaligned())
                }
                14 => {
                    self.topology =
                        D3D12_PRIMITIVE_TOPOLOGY_TYPE(data.cast::<i32>().read_unaligned())
                }
                15 => {
                    self.targets = data.cast::<D3D12_RT_FORMAT_ARRAY>().read_unaligned();
                    for f in &mut self.targets.RTFormats {
                        f.0 = crate::resource::target_format(crate::resource::pc_format(
                            f.0 as u32,
                        )) as i32;
                    }
                }
                16 => {
                    let f = data.cast::<u32>().read_unaligned();
                    self.dsv_was_d16 = matches!(f, 118..=120);
                    self.depth_format = DXGI_FORMAT(crate::resource::pc_format(f) as i32);
                }
                17 => self.samples = data.cast::<DXGI_SAMPLE_DESC>().read_unaligned(),
                _ => return false,
            }
        }
        true
    }

    /// Installs input layout elements directly from owned semantic names and
    /// `[semantic_index, format, input_slot, aligned_byte_offset, input_slot_class, instance_data_step_rate]`
    /// records (matching `read(12, ...)` without an intermediate copy).
    pub(crate) fn set_input_layout(
        &mut self,
        names: Vec<CString>,
        fields: impl IntoIterator<Item = [u32; 6]>,
    ) {
        self.names = names;
        self.inputs = self
            .names
            .iter()
            .zip(fields)
            .map(|(name, f)| D3D12_INPUT_ELEMENT_DESC {
                SemanticName: PCSTR(name.as_ptr().cast()),
                SemanticIndex: f[0],
                Format: DXGI_FORMAT(crate::resource::pc_format(f[1]) as i32),
                InputSlot: f[2],
                AlignedByteOffset: f[3],
                InputSlotClass: D3D12_INPUT_CLASSIFICATION(f[4] as i32),
                InstanceDataStepRate: f[5],
            })
            .collect();
    }

    /// Everything the state holds, as text: part of a pipeline's name in
    /// its blob on disk and of the key a title pipeline has across runs.
    pub(crate) fn describe(&self) -> String {
        let inputs: Vec<String> = self
            .inputs
            .iter()
            .zip(&self.names)
            .map(|(e, name)| {
                format!(
                    "{name:?} {} {} {} {} {} {}",
                    e.SemanticIndex, e.Format.0, e.InputSlot, e.AlignedByteOffset, e.InputSlotClass.0, e.InstanceDataStepRate
                )
            })
            .collect();
        let bounds = if self.depth_bounds {
            " depth-bounds"
        } else {
            ""
        };
        // Only when set, so every other state keeps its key across runs; a
        // 16-bit state's host rasterizer differs (see `host_rasterizer`).
        let d16 = if self.dsv_was_d16 { " d16" } else { "" };
        format!(
            "{:?} {} {:?} {:?}{bounds} {inputs:?} {} {} {:?} {} {:?}{d16}",
            self.blend,
            self.sample_mask,
            self.rasterizer,
            self.depth,
            self.strip_cut.0,
            self.topology.0,
            self.targets,
            self.depth_format.0,
            self.samples
        )
    }

    /// The title's rasterizer state as the host takes it ([`scale_depth_bias`]).
    fn host_rasterizer(&self) -> D3D12_RASTERIZER_DESC {
        D3D12_RASTERIZER_DESC {
            DepthBias: scale_depth_bias(self.rasterizer.DepthBias, self.dsv_was_d16),
            ..self.rasterizer
        }
    }

    fn depth1(&self) -> D3D12_DEPTH_STENCIL_DESC1 {
        let d = &self.depth;
        D3D12_DEPTH_STENCIL_DESC1 {
            DepthEnable: d.DepthEnable,
            DepthWriteMask: d.DepthWriteMask,
            DepthFunc: d.DepthFunc,
            StencilEnable: d.StencilEnable,
            StencilReadMask: d.StencilReadMask,
            StencilWriteMask: d.StencilWriteMask,
            FrontFace: d.FrontFace,
            BackFace: d.BackFace,
            DepthBoundsTestEnable: self.depth_bounds.into(),
        }
    }

    /// The vertex buffer slots the input layout reads.
    fn slots(&self) -> u32 {
        self.inputs
            .iter()
            .fold(0, |m, e| m | 1 << e.InputSlot.min(31))
    }

    /// The input elements with their byte offsets worked out.
    fn elements(&self) -> Vec<Input> {
        let mut next = [0u32; 32];
        self.inputs
            .iter()
            .map(|e| {
                let slot = e.InputSlot.min(31) as usize;
                let format = e.Format.0 as u32;
                let offset = if e.AlignedByteOffset == D3D12_APPEND_ALIGNED_ELEMENT {
                    next[slot]
                } else {
                    e.AlignedByteOffset
                };
                let bytes = crate::resource::element(format).map_or(0, |(b, _)| b as u32);
                // Saturating: a catalog record can name an offset near
                // u32::MAX, which wrapped (or panicked in debug) here.
                next[slot] = offset.saturating_add(bytes);
                Input {
                    slot: slot as u32,
                    offset,
                    format,
                    per_instance: e.InputSlotClass == D3D12_INPUT_CLASSIFICATION_PER_INSTANCE_DATA,
                }
            })
            .collect()
    }
}

/// One input element: vertex buffer slot, byte offset, format.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Input {
    pub(crate) slot: u32,
    pub(crate) offset: u32,
    pub(crate) format: u32,
    pub(crate) per_instance: bool,
}

/// The console's own primitive topology types.
const RECTANGLES: i32 = 19;
const QUADS: i32 = 32;

/// One stage of a host pipeline and where its bindings go.
pub(crate) struct Stage {
    pub(crate) shader: Arc<Shader>,
    /// The root parameter of its user data, and its size in dwords.
    pub(crate) user_data: Option<(u32, u32)>,
    /// Root parameters of its root views: (title root parameter, ours).
    pub(crate) root_cbvs: Vec<(u8, u32)>,
    pub(crate) root_srvs: Vec<(u8, u32)>,
    /// Root UAVs: one-view tables.
    pub(crate) root_uavs: Vec<(u8, u32)>,
    /// The program walks structures by the sites table
    /// (`larp_shader::emit::sites::listed`) and binds no host structure
    /// view: what `crate::rt::walks_bound` is told of at each bind.
    pub(crate) walks_listed: bool,
    /// Its replacement picks structures from the view heap
    /// (`crate::shader_replace::heap_structures`): each bind keeps what the
    /// heap's structure slots show (`crate::rt::heap_structures`).
    pub(crate) heap_structures: bool,
    /// The stage runs its program's quad mask variant (`Shader::quad_translated`).
    pub(crate) quad: bool,
    /// Whether this stage uses the shader's cached unreplaced translation after
    /// its replacement was refused by host PSO creation (#6005).
    fallback: bool,
    /// What a bind reads of the stage's program ([`Plan`]).
    pub(crate) plan: Plan,
}

/// What a bind of a stage reads of its program alone, laid out once when
/// the host pipeline is made (`crate::draw`'s `bind` and `table_lists`).
pub(crate) struct Plan {
    /// It reads its view tables through lists (`t<SLOT_TABLES>`).
    pub(crate) lists: bool,
    /// It reads title memory by address (`t<SLOT_MEMORY>`); it traces a
    /// host structure (a structure view's root SRV).
    pub(crate) memory: bool,
    pub(crate) structures: bool,
    /// The root SRV slots whose raw view's early bytes the shader adds
    /// (`USER_VIEW_BIAS`), one bit per slot.
    pub(crate) biased: [u64; 4],
    /// The user-data entry that holds structure view k's title address:
    /// (root parameter, dword).
    pub(crate) structure_user: [Option<(u8, u32)>; larp_shader::emit::sites::RTAS_VIEWS as usize],
    /// The used-resource entries read through tables.
    pub(crate) table_used: Vec<larp_shader::UsedResource>,
    /// The tables whose user-data dword the stage reads or whose entries it
    /// names, by root parameter in order.
    pub(crate) tables: Vec<TablePlan>,
    /// The table constant views read through promoted Direct Root CBVs
    /// (`host.direct_constants`).
    pub(crate) direct: Vec<larp_shader::emit::DirectConstant>,
}

/// One table of a [`Plan`].
pub(crate) struct TablePlan {
    pub(crate) slot: u8,
    /// Its used-resource entries.
    pub(crate) used: Vec<larp_shader::UsedResource>,
    /// The kind the stage names entry k as (its first used-resource entry
    /// there), for k up to the highest entry it names.
    pub(crate) named: Vec<Option<larp_shader::ResourceType>>,
    /// The entries it names, a bit each (entry k: bit k % 64 of word
    /// k / 64): what a bind tests a list's owed entries against.
    pub(crate) named_bits: Vec<u64>,
    /// The views it picks by a root constant (`root_indexed_views`).
    pub(crate) indexed: Vec<larp_shader::resource::RootIndexedView>,
    /// The entries the shader moves halves through (`half_views`), in order,
    /// each once; and their dwords as the shader gives them.
    pub(crate) halves: Vec<u32>,
    pub(crate) half_dwords: Vec<u32>,
    /// The entries whose dword the shader takes as a view's slot alone
    /// (`slot_views`), as bits (entry k is bit k % 64 of word k / 64);
    /// `every_slot`: every entry of the table. At the others a buffer
    /// view's bytes may be named by their place.
    pub(crate) slot_bits: Vec<u64>,
    pub(crate) every_slot: bool,
    /// The constant views in the table the shader reads (`constant_reads`):
    /// dword of the view, end of its reads at fixed offsets, reads at
    /// computed ones. Diagnostics builds.
    #[cfg(feature = "diagnostics")]
    pub(crate) constant_reads: Vec<(u32, u32, u32)>,
}

impl Plan {
    fn of(t: &Translated) -> Plan {
        use larp_shader::RootType;
        use larp_shader::emit::{SLOT_MEMORY, SLOT_TABLES, USER_VIEW_BIAS, sites};
        let host = &t.host;
        let mut biased = [0u64; 4];
        for u in host.user_data.iter().filter(|u| u.root == RootType::Other(USER_VIEW_BIAS)) {
            biased[usize::from(u.slot / 64)] |= 1 << (u.slot % 64);
        }
        let mut structure_user = [None; sites::RTAS_VIEWS as usize];
        for (k, user) in structure_user.iter_mut().enumerate() {
            *user = host
                .user_data
                .iter()
                .find(|u| u.root == RootType::Other(sites::USER_RTAS + k as u32))
                .map(|u| (u.slot, u.dword));
        }
        let table_used: Vec<_> = t.used.iter().filter(|u| u.root == RootType::Table).copied().collect();
        let mut slots: Vec<u8> = host
            .user_data
            .iter()
            .filter(|u| u.root == RootType::Table)
            .map(|u| u.slot)
            .chain(table_used.iter().map(|u| u.slot))
            .collect();
        slots.sort_unstable();
        slots.dedup();
        let tables = slots
            .into_iter()
            .map(|slot| {
                let used: Vec<_> = table_used.iter().filter(|u| u.slot == slot).copied().collect();
                let mut named = Vec::new();
                for u in &used {
                    let k = (u.table_offset_dwords / 8) as usize;
                    if named.len() <= k {
                        named.resize(k + 1, None);
                    }
                    named[k].get_or_insert(u.kind);
                }
                let mut named_bits = vec![0u64; named.len().div_ceil(64)];
                for (k, _) in named.iter().enumerate().filter(|(_, kind)| kind.is_some()) {
                    named_bits[k / 64] |= 1 << (k % 64);
                }
                let half_dwords: Vec<u32> = host.half_views.iter().filter(|h| h.0 == slot).map(|h| h.1).collect();
                let mut halves: Vec<u32> = half_dwords.iter().map(|d| d / 8).collect();
                halves.sort_unstable();
                halves.dedup();
                TablePlan {
                    slot,
                    used,
                    named,
                    named_bits,
                    indexed: host.root_indexed_views.iter().filter(|v| v.table_slot == slot).copied().collect(),
                    halves,
                    half_dwords,
                    slot_bits: {
                        let mut bits = Vec::new();
                        for v in host.slot_views.iter().filter(|v| v.0 == slot && v.1 != larp_shader::emit::EVERY_ENTRY) {
                            let at = v.1 as usize / 64;
                            if bits.len() <= at {
                                bits.resize(at + 1, 0u64);
                            }
                            bits[at] |= 1 << (v.1 % 64);
                        }
                        bits
                    },
                    every_slot: host.slot_views.contains(&(slot, larp_shader::emit::EVERY_ENTRY)),
                    #[cfg(feature = "diagnostics")]
                    constant_reads: host
                        .constant_reads
                        .iter()
                        .filter(|r| r.0 == slot)
                        .map(|&(_, dword, end, computed)| (dword, end, computed))
                        .collect(),
                }
            })
            .collect();
        Plan {
            lists: host.root_srvs.contains(&SLOT_TABLES),
            memory: host.root_srvs.contains(&SLOT_MEMORY),
            structures: host.root_srvs.iter().any(|&s| sites::is_rtas_slot(s)),
            biased,
            structure_user,
            table_used,
            tables,
            direct: host.direct_constants.clone(),
        }
    }

    /// Whether the shader adds the early bytes of root SRV `slot`'s raw view.
    pub(crate) fn biased(&self, slot: u8) -> bool {
        self.biased[usize::from(slot / 64)] & 1 << (slot % 64) != 0
    }
}

impl Stage {
    pub(crate) fn translated(&self) -> &Translated {
        if self.fallback {
            return self
                .shader
                .translate_unreplaced(self.quad)
                .expect("fallback translation was cached before pipeline construction");
        }
        if self.quad { self.shader.quad_translated() } else { self.shader.translated() }
            .expect("host pipelines are made from translated shaders")
    }
}

fn should_retry_without_replacement(device_healthy: bool, any_replaced: bool) -> bool {
    device_healthy && any_replaced
}

enum BuildOutcome {
    PassedOver,
    Refused,
}

fn translation(s: &Shader, quad: bool) -> Option<&Translated> {
    if quad { s.quad_translated() } else { s.translated() }
}

pub(crate) struct HostPipeline {
    /// A compute pipeline (else graphics).
    pub(crate) compute: bool,
    /// A mesh pipeline (graphics without vertex input).
    pub(crate) mesh: bool,
    pub(crate) pso: ID3D12PipelineState,
    pub(crate) raw_pso: Option<ID3D12PipelineState>,
    pub(crate) root: ID3D12RootSignature,
    /// Created on the first indirect dispatch that needs a group base.
    pub(crate) split_signature: std::sync::OnceLock<Option<ID3D12CommandSignature>>,
    /// Vertex, then pixel stage, or the compute stage.
    pub(crate) stages: Vec<Stage>,
    /// The vertex buffer slots it reads (bit per slot).
    pub(crate) slots: u32,
    pub(crate) inputs: Vec<Input>,
    /// Has the geometry stage that completes the console's rectangles
    /// (`larp_shader::emit::rect_list_gs`): its rectangle draws go out
    /// as the title gives them, three vertices a rectangle.
    pub(crate) rects: bool,
    /// Its shaders, for reports of slow submissions.
    pub(crate) name: String,
    /// Its depth, stencil, cull and blend state in short, for the frame
    /// listing (empty for compute).
    #[cfg_attr(not(feature = "diagnostics"), allow(dead_code))]
    pub(crate) state: String,
    /// The title's sample count and sample mask for it (1 and all enabled for
    /// compute): what the quad sample mask is compared with
    /// (`crate::draw::State::quad_class`).
    pub(crate) samples: u32,
    pub(crate) sample_mask: u32,
    /// A quad mask variant (`super::quad_pipeline`) of a title pipeline with
    /// no pixel stage, which it was given (`super::quad_mask_stage`).
    pub(crate) quad_stage: bool,
    /// What the card's time spent in it goes under (`crate::cardzones::pipeline`): made at its
    /// first mark and kept for the run.
    pub(crate) card_name: std::sync::OnceLock<&'static str>,
    /// Precomputed draw/mesh->OMM alpha-source metadata when `Shader` kills or blends.
    pub(crate) omm_hook: Option<OmmHookBinding>,
}

/// Vertex input element mapping for IA alpha-tested UV streams.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct OmmIaUv {
    pub(crate) uv_slot: u32,
    pub(crate) uv_offset: u32,
    pub(crate) uv_format: u32,
}

/// Candidate descriptor-table SRV slot statically used by a shader stage.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct OmmTableSlot {
    pub(crate) root_param: u8,
    pub(crate) table_offset: u32,
    pub(crate) stride: u32,
}

/// Precomputed draw/mesh->OMM alpha-source extraction metadata cached once per
/// graphics or mesh pipeline.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct OmmHookBinding {
    pub(crate) is_mesh: bool,
    pub(crate) ia_uv: Option<OmmIaUv>,
    pub(crate) ps_tables: Vec<OmmTableSlot>,
    pub(crate) ps_bindless: bool,
    pub(crate) geom_tables: Vec<OmmTableSlot>,
    pub(crate) geom_root_srvs: Vec<u8>,
    pub(crate) geom_bindless: bool,
}

/// Maps DXGI UV element formats (both 2-component and 4-component packed) to
/// the shader `UvFormat` enum used by OMM baking.
pub(crate) fn omm_uv_format(dxgi: u32) -> Option<u32> {
    use crate::omm::bake::UvFormat;
    if dxgi == DXGI_FORMAT_R32G32_FLOAT.0 as u32
        || dxgi == DXGI_FORMAT_R32G32B32_FLOAT.0 as u32
        || dxgi == DXGI_FORMAT_R32G32B32A32_FLOAT.0 as u32
    {
        Some(UvFormat::F32x2 as u32)
    } else if dxgi == DXGI_FORMAT_R16G16_FLOAT.0 as u32
        || dxgi == DXGI_FORMAT_R16G16B16A16_FLOAT.0 as u32
    {
        Some(UvFormat::F16x2 as u32)
    } else if dxgi == DXGI_FORMAT_R16G16_UNORM.0 as u32
        || dxgi == DXGI_FORMAT_R16G16B16A16_UNORM.0 as u32
    {
        Some(UvFormat::U16Unorm2 as u32)
    } else if dxgi == DXGI_FORMAT_R16G16_SNORM.0 as u32
        || dxgi == DXGI_FORMAT_R16G16B16A16_SNORM.0 as u32
    {
        Some(UvFormat::I16Snorm2 as u32)
    } else {
        None
    }
}

/// Unambiguous 2-component UV formats.
pub(crate) fn is_two_comp_uv(dxgi: u32) -> bool {
    dxgi == DXGI_FORMAT_R32G32_FLOAT.0 as u32
        || dxgi == DXGI_FORMAT_R16G16_FLOAT.0 as u32
        || dxgi == DXGI_FORMAT_R16G16_UNORM.0 as u32
        || dxgi == DXGI_FORMAT_R16G16_SNORM.0 as u32
}

fn collect_omm_stage_tables(t: &Translated) -> (Vec<OmmTableSlot>, bool) {
    use larp_shader::{ResourceType, RootType, emit::EVERY_ENTRY};
    let mut slots: Vec<OmmTableSlot> = Vec::new();
    for u in &t.used {
        if u.root != RootType::Table || u.kind != ResourceType::Srv {
            continue;
        }
        let table_offset = u.table_offset_dwords / 8;
        if !slots.iter().any(|s| s.root_param == u.slot && s.table_offset == table_offset) {
            slots.push(OmmTableSlot {
                root_param: u.slot,
                table_offset,
                stride: u.stride,
            });
        }
    }
    let unknown_table = t.host.slot_views.iter().any(|&(_, entry)| entry == EVERY_ENTRY);
    let bindless = unknown_table
        || t.used.iter().any(|u| u.root == RootType::ResourceHeap)
        || !t.host.root_indexed_views.is_empty();
    (slots, bindless)
}

fn compute_omm_hook_from_translated(
    stages: &[&Translated],
    inputs: &[Input],
    alpha_to_coverage: bool,
    allow_all: bool,
) -> Option<OmmHookBinding> {
    use larp_shader::{HwStage, ResourceType, RootType, emit};
    let ps_t = stages.iter().copied().find(|t| t.host.stage == HwStage::Ps)?;
    if !allow_all && !ps_t.kills && !alpha_to_coverage {
        return None;
    }
    let geom = stages
        .iter()
        .copied()
        .find(|t| t.host.stage == HwStage::Ms)
        .or_else(|| stages.iter().copied().find(|t| t.host.stage == HwStage::Vs));
    let is_mesh = geom.is_some_and(|t| t.host.stage == HwStage::Ms);
    let (ps_tables, ps_bindless) = collect_omm_stage_tables(ps_t);
    let ia_uv = inputs
        .iter()
        .filter(|i| !i.per_instance && (i.offset > 0 || i.slot > 0) && is_two_comp_uv(i.format))
        .find_map(|i| {
            omm_uv_format(i.format).map(|uv_format| OmmIaUv {
                uv_slot: i.slot,
                uv_offset: i.offset,
                uv_format,
            })
        })
        .or_else(|| {
            inputs
                .iter()
                .filter(|i| !i.per_instance && is_two_comp_uv(i.format))
                .find_map(|i| {
                    omm_uv_format(i.format).map(|uv_format| OmmIaUv {
                        uv_slot: i.slot,
                        uv_offset: i.offset,
                        uv_format,
                    })
                })
        })
        .or_else(|| {
            inputs
                .iter()
                .filter(|i| !i.per_instance && (i.offset > 0 || i.slot > 0))
                .find_map(|i| {
                    omm_uv_format(i.format).map(|uv_format| OmmIaUv {
                        uv_slot: i.slot,
                        uv_offset: i.offset,
                        uv_format,
                    })
                })
        });
    let (geom_tables, geom_root_srvs, geom_bindless) = if let Some(gt) = geom {
        let (tables, bindless) = collect_omm_stage_tables(gt);
        let is_ours = |slot: u8| {
            slot == emit::SLOT_STRIDES
                || slot == emit::SLOT_SHIFTS
                || slot == emit::SLOT_TABLES
                || slot == emit::SLOT_MEMORY
                || slot == emit::SLOT_FAULTS
        };
        let mut root_srvs: Vec<u8> = gt
            .host
            .root_srvs
            .iter()
            .copied()
            .filter(|&slot| !is_ours(slot))
            .collect();
        for u in &gt.used {
            if u.kind == ResourceType::Srv
                && u.root == RootType::Descriptor
                && !is_ours(u.slot)
                && !root_srvs.contains(&u.slot)
            {
                root_srvs.push(u.slot);
            }
        }
        (tables, root_srvs, bindless)
    } else {
        (Vec::new(), Vec::new(), false)
    };
    let has_ps_source = !ps_tables.is_empty() || ps_bindless;
    let has_geom_source = ia_uv.is_some()
        || !geom_tables.is_empty()
        || !geom_root_srvs.is_empty()
        || geom_bindless;
    if !has_ps_source || !has_geom_source {
        return None;
    }
    Some(OmmHookBinding {
        is_mesh,
        ia_uv,
        ps_tables,
        ps_bindless,
        geom_tables,
        geom_root_srvs,
        geom_bindless,
    })
}

fn compute_omm_hook(stages: &[Stage], inputs: &[Input], alpha_to_coverage: bool) -> Option<OmmHookBinding> {
    static ALL: OnceLock<bool> = OnceLock::new();
    let allow_all = *ALL.get_or_init(|| {
        std::env::var_os("LARP_RT_OMM_ALL")
            .or_else(|| std::env::var_os("CLANCY_RT_OMM_ALL"))
            .is_some_and(|v| v == "1")
    });
    let translated: Vec<&Translated> = stages.iter().map(Stage::translated).collect();
    compute_omm_hook_from_translated(&translated, inputs, alpha_to_coverage, allow_all)
}

/// How [`with_rect_fallback`] ended.
#[derive(Debug)]
enum Fallback<T> {
    /// Made, with the rectangle geometry stage if the `bool`.
    Made(T, bool),
    /// Its blob is on disk: not made now (`super::blobs::unless_on_disk`),
    /// and not refused.
    PassedOver,
    /// The host refused it.
    Refused(windows::core::Error),
}

/// A graphics pipeline by `make(with_gs)`: with the rectangle geometry
/// stage if `gs`, once more without it (after `retrying`) if the host
/// refused that. A creation `passed_over` says was passed over, the first
/// or the one without the geometry stage, is neither tried again nor
/// refused.
fn with_rect_fallback<T>(
    gs: bool,
    mut make: impl FnMut(bool) -> windows::core::Result<T>,
    passed_over: impl Fn() -> bool,
    retrying: impl FnOnce(),
) -> Fallback<T> {
    let made = make(gs);
    if made.is_err() && passed_over() {
        return Fallback::PassedOver;
    }
    let (made, gs) = match made {
        Err(_) if gs => {
            retrying();
            (make(false), false)
        }
        made => (made, gs),
    };
    match made {
        Ok(pso) => Fallback::Made(pso, gs),
        Err(_) if passed_over() => Fallback::PassedOver,
        Err(e) => Fallback::Refused(e),
    }
}

/// Logs a pipeline that gets no host pipeline, once per reason.
fn refuse(reason: &'static str, shaders: &[Arc<Shader>]) -> Option<HostPipeline> {
    static SEEN: std::sync::Mutex<Vec<&str>> = std::sync::Mutex::new(Vec::new());
    let mut seen = SEEN.lock().unwrap_or_else(|e| e.into_inner());
    if !seen.contains(&reason) {
        seen.push(reason);
        tracing::warn!(?shaders, "host pipeline: none for this pipeline, {reason}");
    }
    None
}

/// The two projected-decal resolve compute shaders whose immediate sampler
/// `s0` the host upgrades (audit 1.6): `CS_ProjDecalResolve_Scalarized` and
/// `CS_ProjDecalResolve_Vectorized`.
fn projected_decal(hash: &str) -> bool {
    matches!(hash, "e4a9f58e3acfcf7b" | "c4183d3cbee28e8e")
}

/// The title's road decal sampler `s0` as the console words decode it: an
/// isotropic bilinear filter with point mips (`0x14`, no comparison/min/max
/// reduction) and a mip range above base level. At shallow camera angles the
/// 1x isotropic filter picks a distant mip and point mips snap to level 0
/// about three metres ahead; the host upgrades it to 16x anisotropic.
fn projected_decal_sampler(s: &StaticSampler) -> bool {
    s.filter == 0x14 && s.max_lod > 0.0
}

/// `LARP_ANISO_16` off (`0`, `off` or `false`) is 0; unset, `1` or `on` is
/// 16. The same switch `crate::sampler` reads for heap samplers, here for
/// static samplers.
fn aniso_16(text: Option<&str>) -> u32 {
    match text.map(str::trim) {
        Some(t) if t == "0" || t.eq_ignore_ascii_case("off") || t.eq_ignore_ascii_case("false") => {
            0
        }
        _ => 16,
    }
}

/// The `LARP_ANISO_16` floor, read once.
fn aniso_16_floor() -> u32 {
    static FLOOR: OnceLock<u32> = OnceLock::new();
    *FLOOR.get_or_init(|| aniso_16(std::env::var("LARP_ANISO_16").ok().as_deref()))
}

/// The static sampler `s` at register `n` of shader `hash`, upgraded to
/// `D3D12_FILTER_ANISOTROPIC` (`0x55`) with `MaxAnisotropy = 16` when it is
/// the road decal sampler `s0` of a projected-decal shader and the
/// `LARP_ANISO_16` floor (`at_least`) is on. Addressing, LOD bias and LOD
/// bounds stay as the title made them.
fn decal_sampler_upgraded(hash: &str, n: usize, s: StaticSampler, at_least: u32) -> StaticSampler {
    if at_least != 0 && n == 0 && projected_decal(hash) && projected_decal_sampler(&s) {
        StaticSampler {
            filter: 0x55,
            max_anisotropy: 16,
            ..s
        }
    } else {
        s
    }
}

impl HostPipeline {
    /// A host pipeline for vertex and pixel shaders with the graphics
    /// state `g`, or for one compute shader. With `quad`, the quad mask
    /// variant of the graphics one (`super::quad_pipeline`).
    /// `demand`: whether a draw asked for it, for the driver's admission
    /// gate (`super::drivercomp::admit`).
    pub(crate) fn new(
        shaders: &[Arc<Shader>],
        g: Option<&GraphicsState>,
        quad: bool,
        demand: Demand,
    ) -> Option<HostPipeline> {
        let host = host()?;
        Self::make_on(
            &host.device,
            host.mesh_shaders(),
            host.depth_bounds(),
            || {
                host.log_messages();
            },
            shaders,
            g,
            quad,
            demand,
        )
    }

    #[allow(clippy::too_many_arguments)]
    fn make_on(
        device: &ID3D12Device,
        mesh_shaders: bool,
        depth_bounds_supported: bool,
        log_messages: impl Fn(),
        shaders: &[Arc<Shader>],
        g: Option<&GraphicsState>,
        quad: bool,
        demand: Demand,
    ) -> Option<HostPipeline> {
        let _zone = larp_tracy::zone!("host pipeline", "{shaders:?}");
        // For the report when the host device is removed: what this thread
        // has on disk from here on.
        super::blobs::label(format!("{shaders:?}"));
        let find = |stage| shaders.iter().find(|s| s.stage == stage);
        let compute = match shaders {
            [cs] if cs.stage == "compute" => Some(cs),
            _ => None,
        };
        if compute.is_none()
            && shaders
                .iter()
                .any(|s| !matches!(s.stage, "vertex" | "pixel" | "mesh"))
        {
            return refuse(
                "only vertex, mesh, pixel and compute stages are translated",
                shaders,
            );
        }
        let mesh = find("mesh");
        if quad && compute.is_some() {
            return refuse("a quad mask variant of a compute pipeline", shaders);
        }
        // The variant's pixel stage where the pipeline has none.
        let quad_stage = match (quad, find("pixel"), mesh.or(find("vertex"))) {
            (true, None, Some(first)) => Some(super::quad_mask_stage(first, false)?),
            _ => None,
        };
        // Each stage, and whether it runs its program's quad mask variant.
        let stages = if let Some(cs) = compute {
            vec![(cs, D3D12_SHADER_VISIBILITY_ALL, false)]
        } else {
            let first = match (mesh, find("vertex")) {
                (Some(ms), _) => (ms, D3D12_SHADER_VISIBILITY_MESH, false),
                (None, Some(vs)) => (vs, D3D12_SHADER_VISIBILITY_VERTEX, false),
                (None, None) => return refuse("no vertex or mesh shader", shaders),
            };
            let mut stages = vec![first];
            stages.extend(find("pixel").map(|ps| (ps, D3D12_SHADER_VISIBILITY_PIXEL, quad)));
            stages.extend(quad_stage.as_ref().map(|ps| (ps, D3D12_SHADER_VISIBILITY_PIXEL, false)));
            stages
        };
        if mesh.is_some() && !mesh_shaders {
            return refuse("the host GPU has no mesh shaders (or no shader model 6.6)", shaders);
        }
        for &(s, _, quad) in &stages {
            translation(s, quad)?;
        }
        // The synthetic pixel stage is last, after the first stage it matches.
        let quad_stage_index = quad_stage.as_ref().map(|_| stages.len() - 1);
        let try_build = |build_stages: &[(&Arc<Shader>, D3D12_SHADER_VISIBILITY, bool)], fallbacks: Option<&[bool]>| {
            Self::build_once(
                device,
                depth_bounds_supported,
                &log_messages,
                shaders,
                build_stages,
                compute.is_some(),
                mesh.is_some(),
                quad_stage.is_some(),
                g,
                quad,
                fallbacks,
                demand,
            )
        };
        match try_build(&stages, None) {
            Ok(pso) => Some(pso),
            Err(BuildOutcome::PassedOver) => None,
            Err(BuildOutcome::Refused) => {
                let any_replaced = stages
                    .iter()
                    .any(|&(s, _, q)| translation(s, q).is_some_and(|t| t.replaced));
                // SAFETY: plain COM query on a live device.
                let healthy = unsafe { device.GetDeviceRemovedReason() }.is_ok();
                if !should_retry_without_replacement(healthy, any_replaced) {
                    return None;
                }
                let fallbacks: Vec<bool> = stages
                    .iter()
                    .map(|&(s, _, q)| {
                        translation(s, q).is_some_and(|t| t.replaced) && s.translate_unreplaced(q).is_some()
                    })
                    .collect();
                if !fallbacks.iter().any(|&fallback| fallback) {
                    return None;
                }
                // The synthetic pixel stage's input signature came from the
                // first stage. Rebuild it when that stage uses its fallback.
                let fallback_quad_stage = if quad_stage_index.is_some() && fallbacks[0] {
                    Some(super::quad_mask_stage(stages[0].0, true)?)
                } else {
                    None
                };
                let mut fallback_stages = stages.clone();
                if let (Some(index), Some(stage)) = (quad_stage_index, fallback_quad_stage.as_ref()) {
                    fallback_stages[index].0 = stage;
                }
                tracing::warn!(
                    ?shaders,
                    "host pipeline: refused with shader replacement on healthy device, retrying with translated stages"
                );
                try_build(&fallback_stages, Some(&fallbacks)).ok()
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn build_once(
        device: &ID3D12Device,
        depth_bounds_supported: bool,
        log_messages: &dyn Fn(),
        shaders: &[Arc<Shader>],
        stages: &[(&Arc<Shader>, D3D12_SHADER_VISIBILITY, bool)],
        is_compute: bool,
        is_mesh: bool,
        has_quad_stage: bool,
        g: Option<&GraphicsState>,
        quad: bool,
        fallbacks: Option<&[bool]>,
        demand: Demand,
    ) -> Result<HostPipeline, BuildOutcome> {
        // The root signature the translated shaders' bindings define.
        let mut params: Vec<D3D12_ROOT_PARAMETER1> = Vec::new();
        // The ranges table parameters point at, alive until the root
        // signature is made.
        let mut ranges: Vec<Box<D3D12_DESCRIPTOR_RANGE1>> = Vec::new();
        let mut samplers = Vec::new();
        let mut bound = Vec::new();
        // Where the driver keeps the static samplers (`super::samplers`).
        let mut places = Vec::new();
        // The root signature's dword cost (D3D12 caps a signature at 64) and
        // the user-data constant blocks, so the graphics bucketing below can
        // widen the blocks within the budget.
        let mut root_dwords: u32 = 0;
        let mut user_data_params: Vec<(u32, u32)> = Vec::new();
        for (k, &(shader, visibility, quad)) in stages.iter().enumerate() {
            let fallback = fallbacks.is_some_and(|v| v[k]);
            let translated = if fallback {
                shader.translate_unreplaced(quad)
            } else {
                translation(shader, quad)
            }
            .ok_or(BuildOutcome::Refused)?;
            let t = &translated.host;
            let mut stage = Stage {
                shader: shader.clone(),
                user_data: None,
                root_cbvs: Vec::new(),
                root_srvs: Vec::new(),
                root_uavs: Vec::new(),
                walks_listed: !t.root_srvs.iter().any(|&s| larp_shader::emit::sites::is_rtas_slot(s))
                    && u64::from_str_radix(&shader.hash, 16).is_ok_and(larp_shader::emit::sites::listed),
                heap_structures: !fallback && crate::shader_replace::heap_structures(&shader.hash),
                quad,
                fallback,
                plan: Plan::of(translated),
            };
            let dwords = t.user_data_dwords();
            if dwords > 0 {
                stage.user_data = Some((params.len() as u32, dwords));
                user_data_params.push((params.len() as u32, dwords));
                root_dwords += dwords;
                params.push(D3D12_ROOT_PARAMETER1 {
                    ParameterType: D3D12_ROOT_PARAMETER_TYPE_32BIT_CONSTANTS,
                    Anonymous: D3D12_ROOT_PARAMETER1_0 {
                        Constants: D3D12_ROOT_CONSTANTS {
                            ShaderRegister: 0,
                            RegisterSpace: USER_DATA_SPACE,
                            Num32BitValues: dwords,
                        },
                    },
                    ShaderVisibility: visibility,
                });
            }
            for (slots, kind, out) in [
                (
                    &t.root_cbvs,
                    D3D12_ROOT_PARAMETER_TYPE_CBV,
                    &mut stage.root_cbvs,
                ),
                (
                    &t.root_srvs,
                    D3D12_ROOT_PARAMETER_TYPE_SRV,
                    &mut stage.root_srvs,
                ),
                (
                    &t.root_uavs,
                    D3D12_ROOT_PARAMETER_TYPE_UAV,
                    &mut stage.root_uavs,
                ),
            ] {
                for &slot in slots {
                    let uav = kind == D3D12_ROOT_PARAMETER_TYPE_UAV;
                    // A one-view table: the title's root UAVs, a view of
                    // the buffer's host copy whose size bounds the shader's
                    // writes, and our table lists (`SLOT_TABLES`), which the
                    // view of the scratch chunk bounds. Everything else is a
                    // root descriptor: the title's root SRVs and constant
                    // views, at their bytes in the host copy
                    // (`crate::draw`), and ours (the tables of strides and
                    // of raw view shifts, the directory of title memory by
                    // address and its fault notes, ray tracing's).
                    let tabled = if uav {
                        !(slot == larp_shader::emit::SLOT_FAULTS
                            || slot == larp_shader::emit::sites::SLOT_RT_COUNTS
                            || crate::rt::is_positions_slot(slot))
                    } else {
                        kind == D3D12_ROOT_PARAMETER_TYPE_SRV && slot == larp_shader::emit::SLOT_TABLES
                    };
                    if tabled {
                        ranges.push(Box::new(D3D12_DESCRIPTOR_RANGE1 {
                            RangeType: if uav {
                                D3D12_DESCRIPTOR_RANGE_TYPE_UAV
                            } else {
                                D3D12_DESCRIPTOR_RANGE_TYPE_SRV
                            },
                            NumDescriptors: 1,
                            BaseShaderRegister: u32::from(slot),
                            RegisterSpace: ROOT_CBV_SPACE,
                            Flags: D3D12_DESCRIPTOR_RANGE_FLAG_DESCRIPTORS_VOLATILE
                                | D3D12_DESCRIPTOR_RANGE_FLAG_DATA_VOLATILE,
                            OffsetInDescriptorsFromTableStart: 0,
                        }));
                        let range: *const D3D12_DESCRIPTOR_RANGE1 = &**ranges.last().expect("just pushed");
                        out.push((slot, params.len() as u32));
                        root_dwords += 1;
                        params.push(D3D12_ROOT_PARAMETER1 {
                            ParameterType: D3D12_ROOT_PARAMETER_TYPE_DESCRIPTOR_TABLE,
                            Anonymous: D3D12_ROOT_PARAMETER1_0 {
                                DescriptorTable: D3D12_ROOT_DESCRIPTOR_TABLE1 {
                                    NumDescriptorRanges: 1,
                                    pDescriptorRanges: range,
                                },
                            },
                            ShaderVisibility: visibility,
                        });
                        continue;
                    }
                    out.push((slot, params.len() as u32));
                    root_dwords += 2;
                    params.push(D3D12_ROOT_PARAMETER1 {
                        ParameterType: kind,
                        Anonymous: D3D12_ROOT_PARAMETER1_0 {
                            Descriptor: D3D12_ROOT_DESCRIPTOR1 {
                                ShaderRegister: u32::from(slot),
                                RegisterSpace: ROOT_CBV_SPACE,
                                Flags: root_descriptor_flags(kind, slot),
                            },
                        },
                        ShaderVisibility: visibility,
                    });
                }
            }
            // The stage's static samplers, with the road decal sampler upgraded
            // when `LARP_ANISO_16` asks for it (audit 1.6). `places` names the
            // blob by the same samplers the root signature declares, so a
            // cached pipeline never mismatches.
            let stage_samplers: Vec<StaticSampler> = t
                .static_samplers
                .iter()
                .enumerate()
                .map(|(n, &s)| decal_sampler_upgraded(&shader.hash, n, s, aniso_16_floor()))
                .collect();
            places.extend(super::samplers::places(device, &stage_samplers));
            for (n, s) in stage_samplers.iter().enumerate() {
                samplers.push(D3D12_STATIC_SAMPLER_DESC {
                    Filter: D3D12_FILTER(s.filter as i32),
                    AddressU: D3D12_TEXTURE_ADDRESS_MODE(s.address[0] as i32),
                    AddressV: D3D12_TEXTURE_ADDRESS_MODE(s.address[1] as i32),
                    AddressW: D3D12_TEXTURE_ADDRESS_MODE(s.address[2] as i32),
                    MipLODBias: s.mip_lod_bias,
                    MaxAnisotropy: s.max_anisotropy,
                    ComparisonFunc: D3D12_COMPARISON_FUNC(s.comparison as i32),
                    BorderColor: D3D12_STATIC_BORDER_COLOR(s.border as i32),
                    MinLOD: s.min_lod,
                    MaxLOD: s.max_lod,
                    ShaderRegister: n as u32,
                    RegisterSpace: SAMPLER_SPACE,
                    ShaderVisibility: visibility,
                });
            }
            bound.push(stage);
        }
        // Graphics pipelines without static samplers quantize their user-data
        // blocks to coarse buckets (within D3D12's 64-dword limit), so
        // pipelines that differ by a few user-data dwords share one root
        // signature and keep their root arguments across back-to-back draws
        // (`crate::draw`'s `bind_root_if_changed`). The shaders read only
        // their own dwords; the widened tail is never written or read, so
        // every register, space and visibility slot stays exact, and the
        // serialized blob (and so its cache key and `cached_root` identity)
        // is the shared signature's.
        if !is_compute && samplers.is_empty() {
            let bucketed = bucket_user_data(&user_data_params, root_dwords);
            for ((param, _), size) in user_data_params.iter().zip(&bucketed) {
                params[*param as usize].Anonymous.Constants.Num32BitValues = *size;
            }
        }
        let flags = if is_compute {
            D3D12_ROOT_SIGNATURE_FLAG_CBV_SRV_UAV_HEAP_DIRECTLY_INDEXED
                | D3D12_ROOT_SIGNATURE_FLAG_SAMPLER_HEAP_DIRECTLY_INDEXED
        } else {
            let has_gs = !is_mesh && g.is_some_and(|g| g.topology.0 == RECTANGLES);
            graphics_root_flags(is_mesh, has_gs)
        };
        let (root, mut root_blob) = match root_signature(device, &params, &samplers, flags) {
            Ok(root) => root,
            Err(e) => {
                tracing::warn!(error = %e, ?shaders, "host root signature: refused");
                return Err(BuildOutcome::Refused);
            }
        };
        // Only names the cached blobs from here on.
        root_blob.extend(places);
        // Each stage's DXIL: held, or read again from the shader cache once let go after
        // warm-up (`super::shed_dxil`), byte-identical either way.
        let dxils: Vec<Option<Arc<[u8]>>> = stages
            .iter()
            .enumerate()
            .map(|(k, &(s, _, quad))| s.dxil_bytes_for(quad, fallbacks.is_some_and(|v| v[k])))
            .collect();
        if dxils.iter().any(Option::is_none) {
            tracing::warn!(?shaders, "host pipeline: a stage's DXIL is unavailable");
            return Err(BuildOutcome::Refused);
        }
        // (after warm-up, code translated since is let go again once the pipeline is made)
        struct ShedAfter<'a>(&'a [(&'a Arc<Shader>, D3D12_SHADER_VISIBILITY, bool)], Option<&'a [bool]>);
        impl Drop for ShedAfter<'_> {
            fn drop(&mut self) {
                if super::warmup_shed_active() {
                    for (k, &(s, _, quad)) in self.0.iter().enumerate() {
                        let fallback = self.1.is_some_and(|v| v[k]);
                        let _ = s.shed_dxil_if_safe_for(quad, fallback);
                    }
                }
            }
        }
        let _shed_after = ShedAfter(stages, fallbacks);
        let code = |i: usize| {
            dxils.get(i).and_then(|d| d.as_deref()).map_or(D3D12_SHADER_BYTECODE::default(), |bytes| {
                D3D12_SHADER_BYTECODE { pShaderBytecode: bytes.as_ptr().cast(), BytecodeLength: bytes.len() }
            })
        };
        // The same code as bytes for the pipeline's name on disk, borrowed
        // (a stage's DXIL runs to hundreds of kilobytes).
        let dxil = |i: usize| code_slice(dxils.get(i).and_then(Option::as_ref));
        if is_compute {
            // One-time 0x80 refusal: the atomic flag is read first, so once a
            // worker sees `E_INVALIDARG` below and sets it, every other worker
            // skips the flagged creation (and `pipelines_want_flag`) before
            // attempting it, rather than failing once per worker.
            static OMM_FLAG_REFUSED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
            let wants_omm = !OMM_FLAG_REFUSED.load(std::sync::atomic::Ordering::Relaxed)
                && crate::omm::pipelines_want_flag()
                && (bound[0].plan.structures || bound[0].heap_structures);
            let make_pso = |flags: D3D12_PIPELINE_STATE_FLAGS, tag: &str, bytes: &[u8]| {
                let desc = D3D12_COMPUTE_PIPELINE_STATE_DESC {
                    // SAFETY: a borrowed pointer the description never releases.
                    pRootSignature: unsafe { std::mem::transmute_copy(&root) },
                    CS: D3D12_SHADER_BYTECODE { pShaderBytecode: bytes.as_ptr().cast(), BytecodeLength: bytes.len() },
                    Flags: flags,
                    ..Default::default()
                };
                let name = super::blobs::name("compute", &root_blob, &[bytes], tag);
                // Before the host compiles it: a crash in the driver's compiler
                // leaves this line without the "made" line after it.
                tracing::trace!(?shaders, "host pipeline: creating");
                super::blobs::pipeline(
                    &name,
                    "compute",
                    // SAFETY: the description points at live data; the cached
                    // blob outlives the call.
                    |cached| unsafe {
                        let _slot = super::drivercomp::admit(demand);
                        let _nvapi = if larp_shader::emit::uses_nvapi_op98(bytes) {
                            Some(crate::nvapi::enter_extn_slot_space(
                                device,
                                larp_shader::emit::sites::NVAPI_REGISTER,
                                larp_shader::emit::sites::NVAPI_SPACE,
                            )?)
                        } else {
                            None
                        };
                        device.CreateComputePipelineState(&*with_cached(&desc, cached, |d, c| d.CachedPSO = c))
                    },
                )
            };
            let omm_flag = D3D12_PIPELINE_STATE_FLAGS(crate::omm::d3d12::PIPELINE_FLAG_RAYQUERY_ALLOW_OMM_PRE_SM69);
            let mut made = if wants_omm {
                make_pso(omm_flag, "omm", dxil(0))
            } else {
                make_pso(D3D12_PIPELINE_STATE_FLAG_NONE, "", dxil(0))
            };
            if wants_omm && !super::blobs::passed_over() {
                match &made {
                    Ok(_) => {
                        if !OMM_FLAG_REFUSED.load(std::sync::atomic::Ordering::Relaxed) {
                            crate::omm::set_pipelines_allow(true);
                        }
                    }
                    Err(e) if e.code() == windows::Win32::Foundation::E_INVALIDARG => {
                        OMM_FLAG_REFUSED.store(true, std::sync::atomic::Ordering::Relaxed);
                        crate::omm::set_pipelines_allow(false);
                        static WARNED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
                        if !WARNED.swap(true, std::sync::atomic::Ordering::Relaxed) {
                            tracing::warn!(
                                error = %e,
                                "D3D12 refused RAYQUERY_ALLOW_OMM_PRE_SM69 (0x80) — Agility SDK 1.620 D3D12Core.dll missing or older; retrying compute pipelines without OMM flag"
                            );
                        }
                        made = make_pso(D3D12_PIPELINE_STATE_FLAG_NONE, "", dxil(0));
                    }
                    Err(_) => {}
                }
            }
            let pso = match made {
                Ok(pso) => pso,
                Err(_) if super::blobs::passed_over() => return Err(BuildOutcome::PassedOver),
                Err(e) => {
                    tracing::warn!(error = %e, ?shaders, "host pipeline: refused");
                    log_messages();
                    return Err(BuildOutcome::Refused);
                }
            };
            tracing::trace!(?shaders, "host pipeline: made");
            crate::host::name(&pso, || format!("{shaders:?}"));
            // The sibling has its own bytecode key and shares the stock root signature.
            let raw_pso = crate::rrraw::state::preparing()
                .then(|| u64::from_str_radix(&bound[0].shader.hash, 16).ok()).flatten()
                .filter(|&hash| larp_shader::emit::rr_raw(hash))
                .and_then(|hash| {
                    use crate::rrraw::state::{self, Refusal};
                    let keep = state::boot_keep();
                    let build = || {
                        let stage = &bound[0];
                        let stock = stage.translated();
                        if stage.quad || stock.replaced { return Err(Refusal::BoundOther); }
                        let bytes = stage.shader.container_bytes().ok_or(Refusal::NoDxil)?;
                        let variant = if stage.plan.lists {
                            larp_shader::emit::translate_rr_raw_with_lists(&bytes, larp_shader::emit::RrRaw { keep })
                        } else {
                            larp_shader::emit::translate_rr_raw(&bytes, larp_shader::emit::RrRaw { keep })
                        }
                        .map_err(|_| Refusal::NoDxil)?;
                        if let Some(field) = abi_difference(&stock.host, &variant) { return Err(Refusal::Abi(field)); }
                        if stock.host.samplers != variant.samplers { return Err(Refusal::Abi("samplers")); }
                        if variant.dxil == dxil(0) { return Err(Refusal::SameAsStock); }
                        if larp_shader::emit::uses_nvapi_op98(&variant.dxil) != larp_shader::emit::uses_nvapi_op98(dxil(0)) {
                            return Err(Refusal::Abi("nvapi_extn"));
                        }
                        let flags = if wants_omm && !OMM_FLAG_REFUSED.load(std::sync::atomic::Ordering::Relaxed) {
                            omm_flag
                        } else { D3D12_PIPELINE_STATE_FLAG_NONE };
                        make_pso(flags, "rr_raw", &variant.dxil).map_err(|_| Refusal::PsoRefused)
                    };
                    let result = build();
                    state::note_sibling(hash, keep, result.as_ref().map(|_| ()).map_err(|e| *e));
                    result.ok()
                });
            return Ok(HostPipeline {
                compute: true,
                raw_pso,
                mesh: false,
                pso,
                root,
                stages: bound,
                name: format!("{shaders:?}"),
                slots: 0,
                inputs: Vec::new(),
                rects: false,
                state: String::new(),
                samples: 1,
                sample_mask: u32::MAX,
                quad_stage: false,
                split_signature: std::sync::OnceLock::new(),
                card_name: std::sync::OnceLock::new(),
                omm_hook: None,
            });
        }
        let Some(g) = g else {
            refuse("graphics state not kept (plain description)", shaders);
            return Err(BuildOutcome::Refused);
        };
        let depth_bounds = if g.depth_bounds {
            if depth_bounds_supported {
                true
            } else {
                static SEEN: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
                if SEEN.fetch_add(1, std::sync::atomic::Ordering::Relaxed) < 4 {
                    tracing::warn!(
                        "depth bounds test: a pipeline enables it and the host GPU does not support it, its draws pass \
                         at every depth"
                    );
                }
                false
            }
        } else {
            false
        };
        // The variant's sample mask: all enabled, the quad mask in its place.
        let sample_mask = if quad { u32::MAX } else { g.sample_mask };
        let state = if quad { format!("{} quad mask", g.describe()) } else { g.describe() };
        if is_mesh {
            // "triangles": the stream names its topology (`mesh_pipeline`).
            let name = super::blobs::name("mesh triangles", &root_blob, &[dxil(0), dxil(1)], &state);
            // Before the host compiles it: a crash in the driver's compiler
            // leaves this line without the "made" line after it.
            tracing::trace!(?shaders, "host pipeline: creating");
            let pso = match mesh_pipeline(device, &root, code(0), code(1), g, sample_mask, depth_bounds, &name, demand) {
                Ok(pso) => pso,
                // Its blob is on disk: not made now (`super::blobs::unless_on_disk`).
                Err(_) if super::blobs::passed_over() => return Err(BuildOutcome::PassedOver),
                Err(e) => {
                    tracing::warn!(error = %e, ?shaders, "host mesh pipeline: refused");
                    log_messages();
                    return Err(BuildOutcome::Refused);
                }
            };
            tracing::trace!(?shaders, "host mesh pipeline: made");
            crate::host::name(&pso, || format!("{shaders:?}"));
            let omm_hook = compute_omm_hook(&bound, &[], g.blend.AlphaToCoverageEnable.as_bool());
            return Ok(HostPipeline {
                compute: false,
            raw_pso: None,
                mesh: true,
                pso,
                root,
                stages: bound,
                name: format!("{shaders:?}"),
                slots: 0,
                inputs: Vec::new(),
                rects: false,
                state: String::new(),
                samples: g.samples.Count.max(1),
                sample_mask: g.sample_mask,
                quad_stage: has_quad_stage,
                split_signature: std::sync::OnceLock::new(),
                card_name: std::sync::OnceLock::new(),
                omm_hook,
            });
        }

        // A pipeline the title makes for rectangles gets a geometry stage
        // that completes each one from the three vertices the vertex
        // shader made. Without it (refused here or by the host) the draws
        // fall back on what `draw` does for rectangles.
        let mut rect_gs = None;
        if g.topology.0 == RECTANGLES {
            let vs = dxils.first().and_then(Option::as_deref).ok_or(BuildOutcome::Refused)?;
            match larp_shader::emit::rect_list_gs(vs, dxils.get(1).and_then(Option::as_deref)) {
                Ok(gs) => rect_gs = Some(gs),
                Err(e) => tracing::warn!(error = %e, ?shaders, "rectangle geometry stage: not made, the draws fall back"),
            }
        }
        let mut desc = D3D12_GRAPHICS_PIPELINE_STATE_DESC {
            // SAFETY: a borrowed pointer the description never releases.
            pRootSignature: unsafe { std::mem::transmute_copy(&root) },
            VS: code(0),
            PS: code(1),
            GS: rect_gs.as_ref().map_or(D3D12_SHADER_BYTECODE::default(), |gs| {
                D3D12_SHADER_BYTECODE {
                    pShaderBytecode: gs.as_ptr().cast(),
                    BytecodeLength: gs.len(),
                }
            }),
            BlendState: host_blend(&g.blend, &g.targets),
            SampleMask: sample_mask,
            RasterizerState: g.host_rasterizer(),
            DepthStencilState: g.depth,
            InputLayout: D3D12_INPUT_LAYOUT_DESC {
                pInputElementDescs: g.inputs.as_ptr(),
                NumElements: g.inputs.len() as u32,
            },
            IBStripCutValue: g.strip_cut,
            // The console's rectangle and quad types draw as triangles on
            // the host (see `draw`).
            PrimitiveTopologyType: match g.topology.0 {
                RECTANGLES | QUADS => D3D12_PRIMITIVE_TOPOLOGY_TYPE_TRIANGLE,
                _ => g.topology,
            },
            NumRenderTargets: g.targets.NumRenderTargets,
            RTVFormats: g.targets.RTFormats,
            DSVFormat: g.depth_format,
            SampleDesc: g.samples,
            ..Default::default()
        };
        // A pipeline with the geometry stage has a name of its own on
        // disk; the others keep theirs.
        let name = |gs: Option<&Vec<u8>>| match gs {
            Some(gs) => super::blobs::name("graphics rectangles", &root_blob, &[dxil(0), dxil(1), &gs[..]], &state),
            None => super::blobs::name("graphics", &root_blob, &[dxil(0), dxil(1)], &state),
        };
        let make = |desc: &D3D12_GRAPHICS_PIPELINE_STATE_DESC, name: &str| {
            if depth_bounds {
                return graphics_depth_bounds_pipeline(device, &root, desc, g.depth1(), name, demand);
            }
            super::blobs::pipeline(
                name,
                "graphics",
                // SAFETY: the description points at live data; the cached
                // blob outlives the call.
                |cached| unsafe {
                    let _slot = super::drivercomp::admit(demand);
                    let _nvapi = if dxils.iter().flatten().any(|bytes| larp_shader::emit::uses_nvapi_op98(bytes)) {
                        Some(crate::nvapi::enter_extn_slot_space(
                            device,
                            larp_shader::emit::sites::NVAPI_REGISTER,
                            larp_shader::emit::sites::NVAPI_SPACE,
                        )?)
                    } else {
                        None
                    };
                    device.CreateGraphicsPipelineState(&*with_cached(desc, cached, |d, c| d.CachedPSO = c))
                },
            )
        };
        // Before the host compiles it: a crash in the driver's compiler
        // leaves this line without the "made" line after it.
        tracing::trace!(?shaders, "host pipeline: creating");
        let made = with_rect_fallback(
            rect_gs.is_some(),
            |with_gs| {
                if !with_gs {
                    desc.GS = D3D12_SHADER_BYTECODE::default();
                }
                make(&desc, &name(rect_gs.as_ref().filter(|_| with_gs)))
            },
            super::blobs::passed_over,
            || {
                tracing::warn!(?shaders, "host pipeline: refused with the rectangle geometry stage, made again without it");
                log_messages();
            },
        );
        let pso = match made {
            Fallback::Made(pso, with_gs) => {
                if !with_gs {
                    rect_gs = None;
                }
                pso
            }
            // Its blob is on disk: not made now (`super::blobs::unless_on_disk`).
            Fallback::PassedOver => return Err(BuildOutcome::PassedOver),
            Fallback::Refused(e) => {
                tracing::warn!(error = %e, ?shaders, "host pipeline: refused");
                log_messages();
                return Err(BuildOutcome::Refused);
            }
        };
        tracing::trace!(?shaders, "host pipeline: made");
        crate::host::name(&pso, || format!("{shaders:?}"));
        tracing::trace!(
            ?shaders,
            depth = ?g.depth,
            depth_bounds,
            dsv = g.depth_format.0,
            targets = ?&g.targets.RTFormats[..g.targets.NumRenderTargets.min(8) as usize],
            blend = ?g.blend.RenderTarget[0],
            cull = g.rasterizer.CullMode.0,
            "host pipeline: graphics state"
        );
        let gfx_inputs = g.elements();
        let omm_hook = compute_omm_hook(&bound, &gfx_inputs, g.blend.AlphaToCoverageEnable.as_bool());
        Ok(HostPipeline {
            compute: false,
            raw_pso: None,
            mesh: false,
            pso,
            root,
            stages: bound,
            name: format!("{shaders:?}"),
            slots: g.slots(),
            inputs: gfx_inputs,
            rects: rect_gs.is_some(),
            samples: g.samples.Count.max(1),
            sample_mask: g.sample_mask,
            quad_stage: has_quad_stage,
            split_signature: std::sync::OnceLock::new(),
            card_name: std::sync::OnceLock::new(),
            omm_hook,
            state: {
                let (d, r, b) = (&g.depth, &g.rasterizer, &g.blend.RenderTarget[0]);
                let face = |f: &D3D12_DEPTH_STENCILOP_DESC| {
                    format!(
                        "fail {} depth-fail {} pass {} func {}",
                        f.StencilFailOp.0, f.StencilDepthFailOp.0, f.StencilPassOp.0, f.StencilFunc.0
                    )
                };
                let bounds = if depth_bounds { " bounds true" } else { "" };
                format!(
                    "depth {} write {} func {}{bounds}; stencil {} read {:#x} write {:#x} front [{}] back [{}]; cull {} front-ccw {}; blend {} src {} dst {} op {} mask {:#x}",
                    d.DepthEnable.as_bool(),
                    d.DepthWriteMask.0,
                    d.DepthFunc.0,
                    d.StencilEnable.as_bool(),
                    d.StencilReadMask,
                    d.StencilWriteMask,
                    face(&d.FrontFace),
                    face(&d.BackFace),
                    r.CullMode.0,
                    r.FrontCounterClockwise.as_bool(),
                    b.BlendEnable.as_bool(),
                    b.SrcBlend.0,
                    b.DestBlend.0,
                    b.BlendOp.0,
                    b.RenderTargetWriteMask
                )
            },
        })
    }
}

/// The host's cached pipeline in `cached` (none: an empty one), as a
/// description or a stream gives it at creation (`pipeline::blobs`).
fn cached_pso(cached: Option<&[u8]>) -> D3D12_CACHED_PIPELINE_STATE {
    cached.map_or(D3D12_CACHED_PIPELINE_STATE::default(), |bytes| D3D12_CACHED_PIPELINE_STATE {
        pCachedBlob: bytes.as_ptr().cast(),
        CachedBlobSizeInBytes: bytes.len(),
    })
}

/// A copy of `desc` with `cached` set in it by `set` (`pipeline::blobs`).
/// Bit for bit, and never dropped: the description's root signature is a
/// borrowed pointer that neither copy releases.
fn with_cached<D>(
    desc: &D,
    cached: Option<&[u8]>,
    set: impl FnOnce(&mut D, D3D12_CACHED_PIPELINE_STATE),
) -> std::mem::ManuallyDrop<D> {
    // SAFETY: a plain description; the copy is never dropped (above).
    let mut copy = std::mem::ManuallyDrop::new(unsafe { std::ptr::read(desc) });
    set(&mut copy, cached_pso(cached));
    copy
}

/// A stream subobject: its type, then its description, pointer-aligned.
#[repr(C, align(8))]
struct Sub<T>(D3D12_PIPELINE_STATE_SUBOBJECT_TYPE, T);

fn stream_pipeline<S>(
    device: &ID3D12Device,
    stream: &mut S,
    name: &str,
    kind: &str,
    demand: Demand,
) -> windows::core::Result<ID3D12PipelineState> {
    use windows::core::Interface;
    /// The stream with a cached pipeline after its subobjects
    /// (`pipeline::blobs`).
    #[repr(C)]
    struct Cached<S> {
        stream: std::mem::ManuallyDrop<S>,
        cached: Sub<D3D12_CACHED_PIPELINE_STATE>,
    }
    let desc = D3D12_PIPELINE_STATE_STREAM_DESC {
        SizeInBytes: size_of::<S>(),
        pPipelineStateSubobjectStream: std::ptr::from_mut(stream).cast(),
    };
    let cast;
    let device = match device2(device) {
        Some(device) => device,
        None => {
            cast = device.cast::<ID3D12Device2>()?;
            &cast
        }
    };
    super::blobs::pipeline(
        name,
        kind,
        |cached| match cached {
            None => {
                let _slot = super::drivercomp::admit(demand);
                // SAFETY: the stream holds whole subobjects pointing at live data.
                unsafe { device.CreatePipelineState(&desc) }
            }
            Some(_) => {
                let mut with = Cached {
                    // SAFETY: subobjects of plain data and borrowed
                    // pointers, copied bit for bit and never dropped.
                    stream: std::mem::ManuallyDrop::new(unsafe { std::ptr::read(&*stream) }),
                    cached: Sub(D3D12_PIPELINE_STATE_SUBOBJECT_TYPE_CACHED_PSO, cached_pso(cached)),
                };
                let desc = D3D12_PIPELINE_STATE_STREAM_DESC {
                    SizeInBytes: size_of::<Cached<S>>(),
                    pPipelineStateSubobjectStream: std::ptr::from_mut(&mut with).cast(),
                };
                let _slot = super::drivercomp::admit(demand);
                // SAFETY: as above; the cached blob outlives the call.
                unsafe { device.CreatePipelineState(&desc) }
            }
        },
    )
}

/// The host device's `ID3D12Device2`, asked of it once rather than at each
/// stream pipeline (mesh pipelines and those with the depth bounds test).
/// Shared between threads: D3D12 devices are free-threaded (as `make`'s
/// `Pending` relies on), and the binding marks the interface `Send + Sync`.
struct Device2(ID3D12Device2);

/// The `ID3D12Device2` of `device` if it is the device the first stream
/// pipeline was made on and has one; `None` for any other (a test's second
/// device), whose caller asks it afresh. The kept interface holds a
/// reference on that device, so its address is never reused by another.
fn device2(device: &ID3D12Device) -> Option<&'static ID3D12Device2> {
    use windows::core::Interface;
    static DEVICE2: OnceLock<(usize, Option<Device2>)> = OnceLock::new();
    let raw = device.as_raw() as usize;
    let (saved, device2) = DEVICE2.get_or_init(|| (raw, device.cast::<ID3D12Device2>().ok().map(Device2)));
    if *saved == raw { device2.as_ref().map(|d| &d.0) } else { None }
}

/// A graphics pipeline enabling the depth bounds test: `D3D12_GRAPHICS_PIPELINE_STATE_DESC`
/// has no field for `DepthBoundsTestEnable`, so it is created and loaded as a
/// pipeline-state stream with `DEPTH_STENCIL1`.
fn graphics_depth_bounds_pipeline(
    device: &ID3D12Device,
    root: &ID3D12RootSignature,
    d: &D3D12_GRAPHICS_PIPELINE_STATE_DESC,
    depth: D3D12_DEPTH_STENCIL_DESC1,
    name: &str,
    demand: Demand,
) -> windows::core::Result<ID3D12PipelineState> {
    use windows::core::Interface;
    #[repr(C)]
    struct Stream {
        root: Sub<*mut std::ffi::c_void>,
        vs: Sub<D3D12_SHADER_BYTECODE>,
        ps: Sub<D3D12_SHADER_BYTECODE>,
        blend: Sub<D3D12_BLEND_DESC>,
        mask: Sub<u32>,
        raster: Sub<D3D12_RASTERIZER_DESC>,
        depth: Sub<D3D12_DEPTH_STENCIL_DESC1>,
        input: Sub<D3D12_INPUT_LAYOUT_DESC>,
        strip_cut: Sub<D3D12_INDEX_BUFFER_STRIP_CUT_VALUE>,
        topology: Sub<D3D12_PRIMITIVE_TOPOLOGY_TYPE>,
        targets: Sub<D3D12_RT_FORMAT_ARRAY>,
        dsv: Sub<DXGI_FORMAT>,
        samples: Sub<DXGI_SAMPLE_DESC>,
    }
    #[repr(C)]
    struct StreamGs {
        base: Stream,
        gs: Sub<D3D12_SHADER_BYTECODE>,
    }
    let targets = D3D12_RT_FORMAT_ARRAY {
        RTFormats: d.RTVFormats,
        NumRenderTargets: d.NumRenderTargets,
    };
    let base = Stream {
        root: Sub(D3D12_PIPELINE_STATE_SUBOBJECT_TYPE_ROOT_SIGNATURE, root.as_raw()),
        vs: Sub(D3D12_PIPELINE_STATE_SUBOBJECT_TYPE_VS, d.VS),
        ps: Sub(D3D12_PIPELINE_STATE_SUBOBJECT_TYPE_PS, d.PS),
        blend: Sub(D3D12_PIPELINE_STATE_SUBOBJECT_TYPE_BLEND, d.BlendState),
        mask: Sub(D3D12_PIPELINE_STATE_SUBOBJECT_TYPE_SAMPLE_MASK, d.SampleMask),
        raster: Sub(D3D12_PIPELINE_STATE_SUBOBJECT_TYPE_RASTERIZER, d.RasterizerState),
        depth: Sub(D3D12_PIPELINE_STATE_SUBOBJECT_TYPE_DEPTH_STENCIL1, depth),
        input: Sub(D3D12_PIPELINE_STATE_SUBOBJECT_TYPE_INPUT_LAYOUT, d.InputLayout),
        strip_cut: Sub(D3D12_PIPELINE_STATE_SUBOBJECT_TYPE_IB_STRIP_CUT_VALUE, d.IBStripCutValue),
        topology: Sub(D3D12_PIPELINE_STATE_SUBOBJECT_TYPE_PRIMITIVE_TOPOLOGY, d.PrimitiveTopologyType),
        targets: Sub(D3D12_PIPELINE_STATE_SUBOBJECT_TYPE_RENDER_TARGET_FORMATS, targets),
        dsv: Sub(D3D12_PIPELINE_STATE_SUBOBJECT_TYPE_DEPTH_STENCIL_FORMAT, d.DSVFormat),
        samples: Sub(D3D12_PIPELINE_STATE_SUBOBJECT_TYPE_SAMPLE_DESC, d.SampleDesc),
    };
    if d.GS.pShaderBytecode.is_null() {
        let mut stream = base;
        stream_pipeline(device, &mut stream, name, "graphics", demand)
    } else {
        let mut stream = StreamGs {
            base,
            gs: Sub(D3D12_PIPELINE_STATE_SUBOBJECT_TYPE_GS, d.GS),
        };
        stream_pipeline(device, &mut stream, name, "graphics", demand)
    }
}

/// A mesh pipeline from the title's graphics state: the pipeline-state
/// stream form (no input layout).
///
/// The stream names a triangle topology, which D3D12 does not need for a
/// mesh shader but the debug layer wants to agree with the shader (1323).
/// The translation makes triangle mesh shaders only (`mesh_prologue`
/// refuses others).
fn mesh_pipeline(
    device: &ID3D12Device,
    root: &ID3D12RootSignature,
    ms: D3D12_SHADER_BYTECODE,
    ps: D3D12_SHADER_BYTECODE,
    g: &GraphicsState,
    sample_mask: u32,
    depth_bounds: bool,
    name: &str,
    demand: Demand,
) -> windows::core::Result<ID3D12PipelineState> {
    use windows::core::Interface;
    #[repr(C)]
    struct Stream<D> {
        root: Sub<*mut std::ffi::c_void>,
        ms: Sub<D3D12_SHADER_BYTECODE>,
        ps: Sub<D3D12_SHADER_BYTECODE>,
        blend: Sub<D3D12_BLEND_DESC>,
        mask: Sub<u32>,
        raster: Sub<D3D12_RASTERIZER_DESC>,
        depth: Sub<D>,
        targets: Sub<D3D12_RT_FORMAT_ARRAY>,
        dsv: Sub<DXGI_FORMAT>,
        samples: Sub<DXGI_SAMPLE_DESC>,
        topology: Sub<D3D12_PRIMITIVE_TOPOLOGY_TYPE>,
    }
    let build = |depth: Sub<_>| {
        let mut stream = Stream {
            root: Sub(D3D12_PIPELINE_STATE_SUBOBJECT_TYPE_ROOT_SIGNATURE, root.as_raw()),
            ms: Sub(D3D12_PIPELINE_STATE_SUBOBJECT_TYPE_MS, ms),
            ps: Sub(D3D12_PIPELINE_STATE_SUBOBJECT_TYPE_PS, ps),
            blend: Sub(D3D12_PIPELINE_STATE_SUBOBJECT_TYPE_BLEND, host_blend(&g.blend, &g.targets)),
            mask: Sub(D3D12_PIPELINE_STATE_SUBOBJECT_TYPE_SAMPLE_MASK, sample_mask),
            raster: Sub(D3D12_PIPELINE_STATE_SUBOBJECT_TYPE_RASTERIZER, g.host_rasterizer()),
            depth,
            targets: Sub(D3D12_PIPELINE_STATE_SUBOBJECT_TYPE_RENDER_TARGET_FORMATS, g.targets),
            dsv: Sub(D3D12_PIPELINE_STATE_SUBOBJECT_TYPE_DEPTH_STENCIL_FORMAT, g.depth_format),
            samples: Sub(D3D12_PIPELINE_STATE_SUBOBJECT_TYPE_SAMPLE_DESC, g.samples),
            topology: Sub(
                D3D12_PIPELINE_STATE_SUBOBJECT_TYPE_PRIMITIVE_TOPOLOGY,
                D3D12_PRIMITIVE_TOPOLOGY_TYPE_TRIANGLE,
            ),
        };
        stream_pipeline(device, &mut stream, name, "mesh", demand)
    };
    if depth_bounds {
        let mut stream = Stream {
            root: Sub(D3D12_PIPELINE_STATE_SUBOBJECT_TYPE_ROOT_SIGNATURE, root.as_raw()),
            ms: Sub(D3D12_PIPELINE_STATE_SUBOBJECT_TYPE_MS, ms),
            ps: Sub(D3D12_PIPELINE_STATE_SUBOBJECT_TYPE_PS, ps),
            blend: Sub(D3D12_PIPELINE_STATE_SUBOBJECT_TYPE_BLEND, host_blend(&g.blend, &g.targets)),
            mask: Sub(D3D12_PIPELINE_STATE_SUBOBJECT_TYPE_SAMPLE_MASK, sample_mask),
            raster: Sub(D3D12_PIPELINE_STATE_SUBOBJECT_TYPE_RASTERIZER, g.host_rasterizer()),
            depth: Sub(D3D12_PIPELINE_STATE_SUBOBJECT_TYPE_DEPTH_STENCIL1, g.depth1()),
            targets: Sub(D3D12_PIPELINE_STATE_SUBOBJECT_TYPE_RENDER_TARGET_FORMATS, g.targets),
            dsv: Sub(D3D12_PIPELINE_STATE_SUBOBJECT_TYPE_DEPTH_STENCIL_FORMAT, g.depth_format),
            samples: Sub(D3D12_PIPELINE_STATE_SUBOBJECT_TYPE_SAMPLE_DESC, g.samples),
            topology: Sub(
                D3D12_PIPELINE_STATE_SUBOBJECT_TYPE_PRIMITIVE_TOPOLOGY,
                D3D12_PRIMITIVE_TOPOLOGY_TYPE_TRIANGLE,
            ),
        };
        stream_pipeline(device, &mut stream, name, "mesh", demand)
    } else {
        build(Sub(D3D12_PIPELINE_STATE_SUBOBJECT_TYPE_DEPTH_STENCIL, g.depth))
    }
}

/// The bytes of a stage's shader code (none for an absent stage): what
/// [`HostPipeline::new`]'s `code` points the description at.
fn code_slice(dxil: Option<&Arc<[u8]>>) -> &[u8] {
    dxil.map_or(&[], |d| &d[..])
}

/// Root-descriptor flags for a non-tabled root parameter:
/// - Provably read-only layer metadata root SRVs (`SLOT_STRIDES`, `SLOT_SHIFTS`)
///   use `DATA_STATIC_WHILE_SET_AT_EXECUTE` (their entries cannot mutate while an
///   executing command list reads them without racing the descriptor heap itself),
///   letting drivers cache metadata loads without volatile coherence overhead.
/// - Root CBVs (title `CBV` slots and promoted Direct Root CBVs
///   `b<SLOT_DIRECT_BASE + k>` alike) stay `DATA_VOLATILE`: `direct_constants()`
///   calls `table_constants()`, which can return a GPU-owned, writable
///   `shadow.buffer` that compute or copies may update while the root CBV stays
///   bound across `Sent` deduplication.
/// - `SLOT_MEMORY` stays `DATA_VOLATILE` because `memory.rs` mutates the shared
///   CPU-mapped directory buffer concurrently while earlier lists run.
/// - Title root SRVs, ray-tracing TLAS SRVs (`SLOT_RTAS + k`), and all UAVs
///   (including `SLOT_FAULTS`, which shares `SLOT_SHIFTS`' register number)
///   stay `DATA_VOLATILE`.
fn root_descriptor_flags(kind: D3D12_ROOT_PARAMETER_TYPE, slot: u8) -> D3D12_ROOT_DESCRIPTOR_FLAGS {
    match kind {
        D3D12_ROOT_PARAMETER_TYPE_SRV
            if matches!(slot, larp_shader::emit::SLOT_STRIDES | larp_shader::emit::SLOT_SHIFTS) =>
        {
            D3D12_ROOT_DESCRIPTOR_FLAG_DATA_STATIC_WHILE_SET_AT_EXECUTE
        }
        _ => D3D12_ROOT_DESCRIPTOR_FLAG_DATA_VOLATILE,
    }
}

/// The `D3D12_ROOT_SIGNATURE_FLAGS` a host graphics pipeline's root
/// signature gets: directly indexed heaps, the input assembler, and `DENY_*`
/// for every stage the pipeline never runs, so the driver reserves root
/// state for the stages that run and no others. `has_gs` is true for a
/// rectangle pipeline whose geometry stage completes each rectangle.
///
/// Hull and domain shaders are never translated, so they are always denied
/// (together, as D3D12 requires). A vertex pipeline also denies mesh and
/// amplification (the pair D3D12 denies together); a mesh pipeline keeps
/// both. Geometry is denied unless the pipeline runs the rectangle stage.
fn graphics_root_flags(is_mesh: bool, has_gs: bool) -> D3D12_ROOT_SIGNATURE_FLAGS {
    let mut flags = D3D12_ROOT_SIGNATURE_FLAG_ALLOW_INPUT_ASSEMBLER_INPUT_LAYOUT
        | D3D12_ROOT_SIGNATURE_FLAG_CBV_SRV_UAV_HEAP_DIRECTLY_INDEXED
        | D3D12_ROOT_SIGNATURE_FLAG_SAMPLER_HEAP_DIRECTLY_INDEXED
        | D3D12_ROOT_SIGNATURE_FLAG_DENY_HULL_SHADER_ROOT_ACCESS
        | D3D12_ROOT_SIGNATURE_FLAG_DENY_DOMAIN_SHADER_ROOT_ACCESS;
    if !is_mesh {
        flags |= D3D12_ROOT_SIGNATURE_FLAG_DENY_MESH_SHADER_ROOT_ACCESS
            | D3D12_ROOT_SIGNATURE_FLAG_DENY_AMPLIFICATION_SHADER_ROOT_ACCESS;
    }
    if !has_gs {
        flags |= D3D12_ROOT_SIGNATURE_FLAG_DENY_GEOMETRY_SHADER_ROOT_ACCESS;
    }
    flags
}

/// The bucket boundary graphics user-data blocks are rounded up to
/// ([`bucket_user_data`]): user-data blocks are multiples of 4 dwords, so an
/// 8-dword bucket folds 4 and 8 into one block, 12 and 16 into another, and
/// so on.
const USER_DATA_BUCKET: u32 = 8;

/// The user-data block sizes for a graphics root signature without static
/// samplers: each exact size (a `(param, dwords)` pair) rounded up to the
/// next [`USER_DATA_BUCKET`], but only while the whole root signature stays
/// within D3D12's 64 dwords. A size that would overflow the budget is left
/// exact, so the mapping never changes a shader register, space, visibility
/// or the order of root parameters: it only widens an unused tail of a
/// constants block (the shaders read exactly their own dwords).
fn bucket_user_data(exact: &[(u32, u32)], mut used: u32) -> Vec<u32> {
    const LIMIT: u32 = 64;
    exact
        .iter()
        .map(|&(_, dwords)| {
            let bucketed = dwords.next_multiple_of(USER_DATA_BUCKET);
            if bucketed > dwords && used + (bucketed - dwords) <= LIMIT {
                used += bucketed - dwords;
                bucketed
            } else {
                dwords
            }
        })
        .collect()
}

fn root_signature(
    device: &ID3D12Device,
    params: &[D3D12_ROOT_PARAMETER1],
    samplers: &[D3D12_STATIC_SAMPLER_DESC],
    flags: D3D12_ROOT_SIGNATURE_FLAGS,
) -> windows::core::Result<(ID3D12RootSignature, Vec<u8>)> {
    let desc = D3D12_VERSIONED_ROOT_SIGNATURE_DESC {
        Version: windows::Win32::Graphics::Direct3D12::D3D_ROOT_SIGNATURE_VERSION_1_1,
        Anonymous: D3D12_VERSIONED_ROOT_SIGNATURE_DESC_0 {
            Desc_1_1: D3D12_ROOT_SIGNATURE_DESC1 {
                NumParameters: params.len() as u32,
                pParameters: params.as_ptr(),
                NumStaticSamplers: samplers.len() as u32,
                pStaticSamplers: samplers.as_ptr(),
                Flags: flags,
            },
        },
    };
    // SAFETY: the description points at live arrays; the blob is read in
    // full before it is released.
    unsafe {
        let mut blob: Option<ID3DBlob> = None;
        let mut error: Option<ID3DBlob> = None;
        if let Err(e) = D3D12SerializeVersionedRootSignature(&desc, &mut blob, Some(&mut error)) {
            if let Some(error) = error {
                let text = std::slice::from_raw_parts(
                    error.GetBufferPointer().cast::<u8>(),
                    error.GetBufferSize(),
                );
                tracing::warn!("host root signature: not serialized: {}", String::from_utf8_lossy(text));
            }
            return Err(e);
        }
        let blob = blob.ok_or_else(windows::core::Error::empty)?;
        let bytes =
            std::slice::from_raw_parts(blob.GetBufferPointer().cast::<u8>(), blob.GetBufferSize());
        Ok((cached_root(device, bytes)?, bytes.to_vec()))
    }
}

/// A root signature shared by every host pipeline whose serialized root
/// signature is the same. Made once, never changed after, and only read:
/// D3D12 root signatures are free-threaded immutable objects (as `make`'s
/// `Pending` relies on), and the binding marks the interface `Send + Sync`.
struct SharedRoot(ID3D12RootSignature);

/// The root signature `device` makes of the serialized `bytes`, made once
/// per device and bytes: many title pipelines translate to the same few
/// root signatures, and the host makes each anew otherwise. A failure is
/// not kept. Keyed by the device's address as well, so a second device (a
/// test's) never gets the first one's; the host itself makes one device for
/// the run (`crate::host::host`).
///
/// Keying by the raw address is sound although the map holds no reference
/// to the device itself: every root signature kept under an address is a
/// child of that device, and a D3D12 device child holds a reference on the
/// device that made it (`ID3D12DeviceChild::GetDevice` hands it back). The
/// entries are never removed, so a device with an entry here stays alive
/// for the process, and its address can never be freed and reused by
/// another device that would then be served the first one's root signatures.
fn cached_root(device: &ID3D12Device, bytes: &[u8]) -> windows::core::Result<ID3D12RootSignature> {
    use windows::core::Interface;
    type Roots = HashMap<usize, HashMap<Vec<u8>, SharedRoot>>;
    static ROOTS: LazyLock<RwLock<Roots>> = LazyLock::new(Default::default);
    let raw = device.as_raw() as usize;
    if let Some(root) = ROOTS.read().unwrap_or_else(|e| e.into_inner()).get(&raw).and_then(|roots| roots.get(bytes)) {
        return Ok(root.0.clone());
    }
    // Made outside the lock: the driver may take a while.
    // SAFETY: `bytes` is a whole serialized root signature.
    let made: ID3D12RootSignature = unsafe { device.CreateRootSignature(0, bytes)? };
    let mut roots = ROOTS.write().unwrap_or_else(|e| e.into_inner());
    // Another thread may have made the same one meanwhile: every caller
    // takes the one kept first.
    let kept = roots.entry(raw).or_default().entry(bytes.to_vec()).or_insert(SharedRoot(made));
    Ok(kept.0.clone())
}

#[cfg(test)]
mod cache_tests {
    use super::*;

    #[test]
    fn borrowed_code_names_blobs_as_copied_code_did() {
        let vs: Vec<u8> = (0..4096u32).map(|i| (i * 31 % 251) as u8).collect();
        let ps: Vec<u8> = (0..777u32).map(|i| (i * 7 % 13) as u8).collect();
        // The copies the names were made of before: a stage's bytes out of
        // its description, none for an absent stage.
        let copied = |code: Option<&[u8]>| -> Vec<u8> {
            let desc = code.map_or(D3D12_SHADER_BYTECODE::default(), |c| D3D12_SHADER_BYTECODE {
                pShaderBytecode: c.as_ptr().cast(),
                BytecodeLength: c.len(),
            });
            if desc.pShaderBytecode.is_null() {
                return Vec::new();
            }
            // SAFETY: points at `code`, alive here.
            unsafe { std::slice::from_raw_parts(desc.pShaderBytecode.cast::<u8>(), desc.BytecodeLength) }.to_vec()
        };
        let root = [9u8, 8, 7];
        let gs = [5u8; 33];
        for (kind, code, state) in [
            ("compute", vec![Some(&vs[..])], ""),
            ("graphics", vec![Some(&vs[..]), Some(&ps[..])], "state"),
            ("graphics", vec![Some(&vs[..]), None], "state"),
            ("mesh triangles", vec![Some(&ps[..]), Some(&vs[..])], "mesh state"),
        ] {
            let borrowed: Vec<&[u8]> = code.iter().map(|c| c.unwrap_or(&[])).collect();
            let copies: Vec<Vec<u8>> = code.iter().map(|&c| copied(c)).collect();
            let copies: Vec<&[u8]> = copies.iter().map(|c| &c[..]).collect();
            assert_eq!(
                super::super::blobs::name(kind, &root, &borrowed, state),
                super::super::blobs::name(kind, &root, &copies, state),
                "{kind}"
            );
            let mut with_gs = borrowed.clone();
            with_gs.push(&gs);
            let mut copies_gs = copies.clone();
            copies_gs.push(&gs);
            assert_eq!(
                super::super::blobs::name(kind, &root, &with_gs, state),
                super::super::blobs::name(kind, &root, &copies_gs, state),
            );
        }
        assert!(code_slice(None).is_empty());
    }

    /// A serialized root signature with `constants` root constants.
    fn serialized_root(constants: u32) -> Vec<u8> {
        let param = D3D12_ROOT_PARAMETER1 {
            ParameterType: D3D12_ROOT_PARAMETER_TYPE_32BIT_CONSTANTS,
            Anonymous: D3D12_ROOT_PARAMETER1_0 {
                Constants: D3D12_ROOT_CONSTANTS { ShaderRegister: 0, RegisterSpace: 0, Num32BitValues: constants },
            },
            ShaderVisibility: D3D12_SHADER_VISIBILITY_ALL,
        };
        let desc = D3D12_VERSIONED_ROOT_SIGNATURE_DESC {
            Version: D3D_ROOT_SIGNATURE_VERSION_1_1,
            Anonymous: D3D12_VERSIONED_ROOT_SIGNATURE_DESC_0 {
                Desc_1_1: D3D12_ROOT_SIGNATURE_DESC1 { NumParameters: 1, pParameters: &param, ..Default::default() },
            },
        };
        let mut blob: Option<ID3DBlob> = None;
        // SAFETY: the description points at `param`, alive here.
        unsafe {
            D3D12SerializeVersionedRootSignature(&desc, &mut blob, None).expect("serialized");
            let blob = blob.expect("blob");
            std::slice::from_raw_parts(blob.GetBufferPointer().cast::<u8>(), blob.GetBufferSize()).to_vec()
        }
    }

    #[test]
    #[ignore = "requires a D3D12 hardware adapter and WARP"]
    fn root_signatures_and_device2_are_kept_per_device() {
        use windows::Win32::Graphics::Direct3D::D3D_FEATURE_LEVEL_11_0;
        use windows::Win32::Graphics::Dxgi::{CreateDXGIFactory1, IDXGIAdapter, IDXGIFactory4};
        use windows::core::Interface;
        let device = |adapter: Option<&windows::core::IUnknown>| {
            let mut device: Option<ID3D12Device> = None;
            // SAFETY: a plain device creation.
            unsafe { D3D12CreateDevice(adapter, D3D_FEATURE_LEVEL_11_0, &mut device) }.expect("device");
            device.expect("device")
        };
        let hardware = device(None);
        // SAFETY: plain DXGI calls.
        let warp: IDXGIAdapter = unsafe { CreateDXGIFactory1::<IDXGIFactory4>().expect("factory").EnumWarpAdapter() }
            .expect("WARP");
        let warp = device(Some(&warp.cast().expect("IUnknown")));
        // vkd3d-proton (larp under Wine) hands back the hardware device for
        // the WARP adapter, so there is no second device to compare with.
        let two_devices = hardware.as_raw() != warp.as_raw();
        if !two_devices {
            eprintln!("WARP gave the hardware device itself; the cross-device checks are skipped");
        }

        let (four, eight) = (serialized_root(4), serialized_root(8));
        let a = cached_root(&hardware, &four).expect("made");
        let b = cached_root(&hardware, &four).expect("kept");
        assert_eq!(a.as_raw(), b.as_raw(), "one root signature per device and bytes");
        assert_ne!(a.as_raw(), cached_root(&hardware, &eight).expect("made").as_raw());
        if two_devices {
            let w = cached_root(&warp, &four).expect("made on WARP");
            assert_ne!(a.as_raw(), w.as_raw(), "another device makes its own");
            assert_eq!(
                w.as_raw(),
                cached_root(&warp, &four).expect("kept").as_raw()
            );
        }
        assert!(cached_root(&hardware, b"not a root signature").is_err());
        assert!(cached_root(&hardware, b"not a root signature").is_err(), "a failure is not kept");

        let first = device2(&hardware).expect("ID3D12Device2");
        assert!(std::ptr::eq(first, device2(&hardware).expect("kept")));
        if two_devices {
            assert!(device2(&warp).is_none(), "another device asks afresh");
        }
    }
}

#[cfg(test)]
mod depth_bias_tests {
    use super::*;

    fn set_depth_format(g: &mut GraphicsState, f: u32) {
        let mut sub = [0u8; 8];
        sub[..4].copy_from_slice(&16u32.to_le_bytes());
        sub[4..].copy_from_slice(&f.to_le_bytes());
        // SAFETY: a whole depth-stencil-format subobject (type, then u32).
        assert!(unsafe { g.read(16, sub.as_ptr()) });
    }

    #[test]
    fn scale_depth_bias_scales_only_16_bit_and_saturates() {
        assert_eq!(scale_depth_bias(10, true), 2560);
        assert_eq!(scale_depth_bias(-10, true), -2560);
        assert_eq!(scale_depth_bias(0, true), 0);
        assert_eq!(scale_depth_bias(i32::MAX, true), i32::MAX);
        assert_eq!(scale_depth_bias(i32::MIN, true), i32::MIN);
        assert_eq!(scale_depth_bias(10, false), 10);
        assert_eq!(scale_depth_bias(-10, false), -10);
    }

    #[test]
    fn d16_depth_formats_scale_the_host_bias_and_key_the_state() {
        let mut g = GraphicsState::default();
        g.rasterizer.DepthBias = 10;
        g.rasterizer.SlopeScaledDepthBias = 1.5;
        g.rasterizer.DepthBiasClamp = 0.25;

        for f in [118u32, 119, 120] {
            set_depth_format(&mut g, f);
            assert!(g.dsv_was_d16, "format {f}");
            assert_eq!(g.depth_format.0 as u32, crate::resource::pc_format(f));
            let r = g.host_rasterizer();
            assert_eq!(r.DepthBias, 2560, "format {f}");
            assert_eq!(r.SlopeScaledDepthBias, 1.5);
            assert_eq!(r.DepthBiasClamp, 0.25);
            assert!(g.describe().ends_with(" d16"));
        }
        // Only the host copy scales; the title's own state is untouched.
        assert_eq!(g.rasterizer.DepthBias, 10);
    }

    #[test]
    fn d24_and_d32_depth_formats_keep_the_bias_and_key() {
        let mut g = GraphicsState::default();
        g.rasterizer.DepthBias = 10;
        // D24_UNORM_S8_UINT (45), D32_FLOAT (40), D32_FLOAT_S8X24_UINT (20),
        // the host's own D16_UNORM (55), and no depth (0).
        for f in [45u32, 40, 20, 55, 0] {
            set_depth_format(&mut g, f);
            assert!(!g.dsv_was_d16, "format {f}");
            assert_eq!(g.host_rasterizer().DepthBias, 10, "format {f}");
            assert!(!g.describe().contains(" d16"), "format {f}");
        }
    }

    #[test]
    fn d16_state_shares_host_format_but_not_key_with_d24() {
        let mut g = GraphicsState::default();
        set_depth_format(&mut g, 45);
        let (format, key) = (g.depth_format, g.describe());
        set_depth_format(&mut g, 118);
        assert_eq!(g.depth_format, format);
        assert_ne!(g.describe(), key);
        // Switching back clears the flag and restores the key.
        set_depth_format(&mut g, 45);
        assert_eq!(g.describe(), key);
    }
}

#[cfg(test)]
mod quad_mask_tests {
    use super::*;

    /// A state that takes the quad mask: depth test on, depth format 20
    /// (`DXGI_FORMAT_D32_FLOAT_S8X24_UINT`), triangles, one sample.
    fn eligible() -> GraphicsState {
        let mut g = GraphicsState::default();
        g.depth.DepthEnable = true.into();
        g.depth_format = DXGI_FORMAT(20);
        g.topology = D3D12_PRIMITIVE_TOPOLOGY_TYPE(3);
        g.samples.Count = 1;
        g
    }

    #[test]
    fn takes_quad_mask_accepts_depth_tested_single_sample_triangles() {
        assert!(eligible().takes_quad_mask());
    }

    #[test]
    fn takes_quad_mask_rejects_each_other_case() {
        let mut g = eligible();
        g.depth.DepthEnable = false.into();
        assert!(!g.takes_quad_mask(), "depth test off");

        let mut g = eligible();
        g.depth_format = DXGI_FORMAT(40); // D32_FLOAT
        assert!(!g.takes_quad_mask(), "other depth format");
        g.depth_format = DXGI_FORMAT(0);
        assert!(!g.takes_quad_mask(), "no depth format");

        for topology in [0, 1, 2, 4] {
            let mut g = eligible();
            g.topology = D3D12_PRIMITIVE_TOPOLOGY_TYPE(topology);
            assert!(!g.takes_quad_mask(), "topology type {topology}");
        }

        for count in [2, 4, 8] {
            let mut g = eligible();
            g.samples.Count = count;
            assert!(!g.takes_quad_mask(), "{count} samples");
        }
    }

    #[test]
    fn the_default_state_does_not_take_the_quad_mask() {
        // Topology undefined and no depth format: not prewarmed.
        assert!(!GraphicsState::default().takes_quad_mask());
    }
}

#[cfg(test)]
mod host_blend_tests {
    use super::*;

    const ALL: u8 = D3D12_COLOR_WRITE_ENABLE_ALL.0 as u8;

    /// A target's blend as plain values, to compare two descriptions.
    fn target(t: &D3D12_RENDER_TARGET_BLEND_DESC) -> (bool, bool, [i32; 7], u8) {
        (
            t.BlendEnable.as_bool(),
            t.LogicOpEnable.as_bool(),
            [
                t.SrcBlend.0,
                t.DestBlend.0,
                t.BlendOp.0,
                t.SrcBlendAlpha.0,
                t.DestBlendAlpha.0,
                t.BlendOpAlpha.0,
                t.LogicOp.0,
            ],
            t.RenderTargetWriteMask,
        )
    }

    fn same(a: &D3D12_BLEND_DESC, b: &D3D12_BLEND_DESC) -> bool {
        a.AlphaToCoverageEnable.as_bool() == b.AlphaToCoverageEnable.as_bool()
            && a.IndependentBlendEnable.as_bool() == b.IndependentBlendEnable.as_bool()
            && (0..8).all(|i| target(&a.RenderTarget[i]) == target(&b.RenderTarget[i]))
    }

    fn targets(formats: &[DXGI_FORMAT]) -> D3D12_RT_FORMAT_ARRAY {
        let mut t = D3D12_RT_FORMAT_ARRAY { NumRenderTargets: formats.len() as u32, ..Default::default() };
        t.RTFormats[..formats.len()].copy_from_slice(formats);
        t
    }

    /// The blend [`host_blend_for`] gives a masked target on Intel: on, `0 * source + 1 *
    /// destination` for colour and alpha, every channel written.
    fn is_noop(t: &D3D12_RENDER_TARGET_BLEND_DESC) -> bool {
        t.BlendEnable.as_bool()
            && !t.LogicOpEnable.as_bool()
            && t.SrcBlend == D3D12_BLEND_ZERO
            && t.DestBlend == D3D12_BLEND_ONE
            && t.BlendOp == D3D12_BLEND_OP_ADD
            && t.SrcBlendAlpha == D3D12_BLEND_ZERO
            && t.DestBlendAlpha == D3D12_BLEND_ONE
            && t.BlendOpAlpha == D3D12_BLEND_OP_ADD
            && t.RenderTargetWriteMask == ALL
    }

    /// #3990's case: one description per target, the first masked.
    #[test]
    fn intel_zero_write_mask_uses_noop_blend() {
        let mut blend = D3D12_BLEND_DESC::default();
        blend.IndependentBlendEnable = true.into();
        blend.RenderTarget[0].RenderTargetWriteMask = 0;
        blend.RenderTarget[1].RenderTargetWriteMask = ALL;
        let t = targets(&[DXGI_FORMAT_R8G8B8A8_UNORM, DXGI_FORMAT_R8G8B8A8_UNORM]);

        let intel = host_blend_for(&blend, &t, true);
        assert!(is_noop(&intel.RenderTarget[0]));
        // The target that is written keeps its own blend.
        assert_eq!(target(&intel.RenderTarget[1]), target(&blend.RenderTarget[1]));
        assert!(intel.IndependentBlendEnable.as_bool());

        let other = host_blend_for(&blend, &t, false);
        assert!(same(&other, &blend));
    }

    /// One description for every target, masked: each target gets its own copy, and only
    /// those that are no integer targets (and are targets of the pipeline) get the blend.
    #[test]
    fn intel_shared_description_is_split_per_target() {
        let mut blend = D3D12_BLEND_DESC::default();
        blend.RenderTarget[0].RenderTargetWriteMask = 0;
        let t = targets(&[DXGI_FORMAT_R16G16B16A16_FLOAT, DXGI_FORMAT_R8_UINT, DXGI_FORMAT_R11G11B10_FLOAT]);

        let intel = host_blend_for(&blend, &t, true);
        assert!(intel.IndependentBlendEnable.as_bool());
        assert!(is_noop(&intel.RenderTarget[0]));
        assert!(is_noop(&intel.RenderTarget[2]));
        // The integer target stays masked, with no blend (D3D12 allows none there).
        assert_eq!(intel.RenderTarget[1].RenderTargetWriteMask, 0);
        assert!(!intel.RenderTarget[1].BlendEnable.as_bool());
        // Past the pipeline's targets: the title's description, as copied.
        for i in 3..8 {
            assert_eq!(target(&intel.RenderTarget[i]), target(&blend.RenderTarget[0]), "target {i}");
        }

        assert!(same(&host_blend_for(&blend, &t, false), &blend));
    }

    /// Without a masked target that is no integer one, an Intel host's description is the
    /// one every host gets.
    #[test]
    fn intel_without_a_masked_target_is_as_any_host() {
        // Every target written.
        let mut written = D3D12_BLEND_DESC::default();
        written.RenderTarget[0].RenderTargetWriteMask = ALL;
        written.RenderTarget[0].BlendEnable = true.into();
        let t = targets(&[DXGI_FORMAT_R8G8B8A8_UNORM, DXGI_FORMAT_R16G16B16A16_FLOAT]);
        assert!(same(&host_blend_for(&written, &t, true), &written));
        assert!(same(&host_blend_for(&written, &t, false), &written));

        // A masked integer target only.
        let mut masked = D3D12_BLEND_DESC::default();
        masked.IndependentBlendEnable = true.into();
        masked.RenderTarget[0].RenderTargetWriteMask = ALL;
        masked.RenderTarget[1].RenderTargetWriteMask = 0;
        let t = targets(&[DXGI_FORMAT_R8G8B8A8_UNORM, DXGI_FORMAT_R8_UINT]);
        assert!(same(&host_blend_for(&masked, &t, true), &masked));

        // A masked description beyond the pipeline's targets.
        let mut beyond = D3D12_BLEND_DESC::default();
        beyond.IndependentBlendEnable = true.into();
        beyond.RenderTarget[0].RenderTargetWriteMask = ALL;
        beyond.RenderTarget[1].RenderTargetWriteMask = 0;
        let t = targets(&[DXGI_FORMAT_R8G8B8A8_UNORM]);
        assert!(same(&host_blend_for(&beyond, &t, true), &beyond));

        // No targets at all (a depth-only pipeline).
        let none = D3D12_BLEND_DESC::default();
        assert!(same(&host_blend_for(&none, &targets(&[]), true), &none));
    }

    /// What every host got before the Intel flag: blending off on integer targets, and
    /// nothing else changed, whatever the write masks; with the flag both rules apply.
    #[test]
    fn integer_targets_lose_blending_on_every_host() {
        let mut blend = D3D12_BLEND_DESC::default();
        blend.RenderTarget[0].BlendEnable = true.into();
        blend.RenderTarget[0].SrcBlend = D3D12_BLEND_SRC_ALPHA;
        blend.RenderTarget[0].DestBlend = D3D12_BLEND_INV_SRC_ALPHA;
        blend.RenderTarget[0].RenderTargetWriteMask = ALL;
        let t = targets(&[DXGI_FORMAT_R8G8B8A8_UNORM, DXGI_FORMAT_R8_UINT]);

        for intel in [false, true] {
            let host = host_blend_for(&blend, &t, intel);
            assert!(host.IndependentBlendEnable.as_bool(), "intel={intel}");
            assert_eq!(target(&host.RenderTarget[0]), target(&blend.RenderTarget[0]), "intel={intel}");
            assert!(!host.RenderTarget[1].BlendEnable.as_bool(), "intel={intel}");
            assert_eq!(host.RenderTarget[1].RenderTargetWriteMask, ALL, "intel={intel}");
        }

        // Both at once on Intel: a masked colour target beside a blended integer one.
        let mut both = D3D12_BLEND_DESC::default();
        both.IndependentBlendEnable = true.into();
        both.RenderTarget[0].RenderTargetWriteMask = 0;
        both.RenderTarget[1].BlendEnable = true.into();
        both.RenderTarget[1].RenderTargetWriteMask = ALL;
        let host = host_blend_for(&both, &t, true);
        assert!(is_noop(&host.RenderTarget[0]));
        assert!(!host.RenderTarget[1].BlendEnable.as_bool());
        let host = host_blend_for(&both, &t, false);
        assert_eq!(target(&host.RenderTarget[0]), target(&both.RenderTarget[0]));
        assert!(!host.RenderTarget[1].BlendEnable.as_bool());
    }
}

#[cfg(test)]
mod replacement_fallback_tests {
    use super::*;
    use larp_shader::{
        HwStage,
        emit::{HostShader, UserData},
    };
    use windows::Win32::Graphics::Direct3D::D3D_FEATURE_LEVEL_12_0;
    use windows::core::s;

    fn host_shader(stage: HwStage, dxil: Vec<u8>, user_data_count: u32) -> HostShader {
        HostShader {
            stage,
            dxil,
            user_data: (0..user_data_count)
                .map(|i| UserData {
                    index: i,
                    root: larp_shader::RootType::Table,
                    slot: 0,
                    dword: i,
                })
                .collect(),
            samplers: Vec::new(),
            static_samplers: Vec::new(),
            root_cbvs: Vec::new(),
            root_srvs: Vec::new(),
            root_uavs: Vec::new(),
            root_indexed_views: Vec::new(),
            half_views: Vec::new(),
            half_accesses: 0,
            lds_meetings: [0; 2],
            constant_reads: Vec::new(),
            slot_views: Vec::new(),
            direct_constants: Vec::new(),
        }
    }

    fn translated(stage: HwStage, dxil: Vec<u8>, user_data_count: u32, replaced: bool) -> Translated {
        Translated::for_test(host_shader(stage, dxil, user_data_count), replaced)
    }

    #[test]
    fn quad_mask_without_pixel_uses_fallback_vertex_translation() {
        let replaced_dxil = vec![1, 2, 3];
        let fallback_dxil = vec![4, 5, 6];
        // With no title pixel shader, quad=true synthesizes one from the
        // first (vertex/mesh) stage. Its source must follow that stage on retry.
        let vertex = Shader::for_test(
            "vertex",
            "0000000000000001",
            translated(HwStage::Vs, replaced_dxil.clone(), 0, true),
            Some(translated(HwStage::Vs, fallback_dxil.clone(), 0, false)),
        );
        assert_eq!(
            super::super::quad_mask_source(&vertex, false).unwrap().as_ref(),
            replaced_dxil.as_slice()
        );
        assert_eq!(
            super::super::quad_mask_source(&vertex, true).unwrap().as_ref(),
            fallback_dxil.as_slice()
        );
    }

    #[test]
    fn refused_replacement_falls_back_to_translated_stage_on_healthy_device() {
        let mut device: Option<ID3D12Device> = None;
        // SAFETY: plain device creation on the default adapter.
        if unsafe { D3D12CreateDevice(None, D3D_FEATURE_LEVEL_12_0, &mut device) }.is_err() {
            eprintln!("no D3D12 device: skipped");
            return;
        }
        let device = device.expect("device");
        let vs_code = crate::host::compile(
            "struct Out { float4 pos : SV_Position; float2 uv : TEXCOORD0; };
             Out main(uint id : SV_VertexID) {
                 Out o; o.pos = float4(0, 0, 0, 1); o.uv = float2(0, 0); return o;
             }",
            s!("main"),
            s!("vs_5_1"),
        )
        .expect("vs");
        let ps_original = crate::host::compile(
            "float4 main(float4 pos : SV_Position, float2 uv : TEXCOORD0) : SV_Target {
                 return float4(uv, 0, 1);
             }",
            s!("main"),
            s!("ps_5_1"),
        )
        .expect("ps_original");
        let ps_mismatched = crate::host::compile(
            "float4 main(float4 pos : SV_Position, float2 uv : TEXCOORD1) : SV_Target {
                 return float4(uv, 0, 1);
             }",
            s!("main"),
            s!("ps_5_1"),
        )
        .expect("ps_mismatched");

        let vs = Shader::for_test("vertex", "0000000000000001", translated(HwStage::Vs, vs_code.clone(), 0, false), None);
        let ps = Shader::for_test(
            "pixel",
            "0000000000000002",
            translated(HwStage::Ps, ps_mismatched.clone(), 0, true),
            Some(translated(HwStage::Ps, ps_original.clone(), 1, false)),
        );

        let mut g = GraphicsState::default();
        g.topology = D3D12_PRIMITIVE_TOPOLOGY_TYPE_TRIANGLE;
        g.depth.DepthEnable = false.into();
        g.depth.DepthWriteMask = D3D12_DEPTH_WRITE_MASK_ZERO;
        g.targets.NumRenderTargets = 1;
        g.targets.RTFormats[0] = DXGI_FORMAT_R8G8B8A8_UNORM;

        let unasked = std::sync::atomic::AtomicU64::new(u64::MAX);
        // Distinct user_data size on the translated fallback proves the retry
        // rebuilds bindings, root signature, and blob identity from it.
        let fallback_pso = HostPipeline::make_on(
            &device,
            false,
            false,
            || {},
            &[vs.clone(), ps.clone()],
            Some(&g),
            false,
            Demand(&unasked),
        )
        .expect("healthy device should fall back to translated PS after replacement is refused");
        let fallback_blob = super::super::blobs::take_last_name().expect("fallback blob name");

        assert!(!fallback_pso.stages[1].translated().replaced);
        assert_eq!(
            fallback_pso.stages[1].shader.dxil_bytes_for(false, true).unwrap().as_ref(),
            ps_original.as_slice()
        );
        assert_eq!(fallback_pso.stages[1].user_data, Some((0, 4)));
        assert!(!fallback_pso.stages[1].heap_structures);
        let cached_fallback = ps.translate_unreplaced(false).expect("fallback translation cached on Shader");
        assert!(std::ptr::eq(fallback_pso.stages[1].translated(), cached_fallback));

        // A second distinct PSO for the same shader must share the cached translation.
        let original_sample_mask = g.sample_mask;
        g.sample_mask ^= 1;
        let repeated_pso = HostPipeline::make_on(
            &device,
            false,
            false,
            || {},
            &[vs.clone(), ps.clone()],
            Some(&g),
            false,
            Demand(&unasked),
        )
        .expect("second PSO should reuse the cached fallback translation");
        assert!(std::ptr::eq(cached_fallback, repeated_pso.stages[1].translated()));
        g.sample_mask = original_sample_mask;

        // Compare against building directly with the unreplaced PS: blob identity must match.
        let direct_ps = Shader::for_test(
            "pixel",
            "0000000000000002",
            translated(HwStage::Ps, ps_original.clone(), 1, false),
            None,
        );
        let _direct_pso = HostPipeline::make_on(
            &device,
            false,
            false,
            || {},
            &[vs, direct_ps],
            Some(&g),
            false,
            Demand(&unasked),
        )
        .expect("direct unreplaced PS builds");
        let direct_blob = super::super::blobs::take_last_name().expect("direct blob name");
        assert_eq!(fallback_blob, direct_blob, "fallback must use the translated stage's blob identity");

        // An unreplaced mismatch must not trigger a fallback translation.
        let unreplaced_ps = Shader::for_test(
            "pixel",
            "0000000000000003",
            translated(HwStage::Ps, ps_mismatched, 0, false),
            None,
        );
        let refused = HostPipeline::make_on(
            &device,
            false,
            false,
            || {},
            &[
                Shader::for_test("vertex", "0000000000000001", translated(HwStage::Vs, vs_code, 0, false), None),
                unreplaced_ps.clone(),
            ],
            Some(&g),
            false,
            Demand(&unasked),
        );
        assert!(refused.is_none());
        assert!(
            !unreplaced_ps.has_unreplaced_cached(false),
            "unreplaced mismatch must not attempt a fallback translation"
        );
        assert!(!should_retry_without_replacement(false, true));
        assert!(!should_retry_without_replacement(true, false));
        assert!(should_retry_without_replacement(true, true));
    }
}

#[cfg(test)]
mod decal_sampler_tests {
    use super::*;

    /// The road decal sampler `s0` of the two projected-decal compute
    /// shaders, exactly as the console words decode (`from_words`).
    fn road_decal() -> StaticSampler {
        StaticSampler::from_words([0x92, 0x00c00000, 0x14500000, 0])
    }

    #[test]
    fn both_target_hashes_upgrade_s0_to_16x_anisotropic() {
        for hash in ["e4a9f58e3acfcf7b", "c4183d3cbee28e8e"] {
            let s = road_decal();
            assert_eq!(s.filter, 0x14);
            assert_eq!(s.max_anisotropy, 1);
            let u = super::decal_sampler_upgraded(hash, 0, s, 16);
            assert_eq!(u.filter, 0x55);
            assert_eq!(u.max_anisotropy, 16);
            // Everything else stays verbatim.
            assert_eq!(u.address, s.address);
            assert_eq!(u.mip_lod_bias, s.mip_lod_bias);
            assert_eq!(u.comparison, s.comparison);
            assert_eq!(u.border, s.border);
            assert_eq!(u.min_lod, s.min_lod);
            assert_eq!(u.max_lod, s.max_lod);
        }
    }

    #[test]
    fn unrelated_shaders_are_untouched() {
        for hash in ["df4b2c7798c14c90", "a6a6702e5c2a8ba9", "915ed81ea580a276"] {
            let s = road_decal();
            assert_eq!(super::decal_sampler_upgraded(hash, 0, s, 16), s, "{hash}");
        }
    }

    #[test]
    fn disabled_override_leaves_the_sampler_isotropic() {
        let s = road_decal();
        assert_eq!(super::decal_sampler_upgraded("e4a9f58e3acfcf7b", 0, s, 0), s);
    }

    #[test]
    fn mismatched_samplers_are_untouched() {
        // Not the road decal filter (0x15 trilinear instead of 0x14).
        let trilinear = StaticSampler { filter: 0x15, ..road_decal() };
        assert_eq!(super::decal_sampler_upgraded("e4a9f58e3acfcf7b", 0, trilinear, 16), trilinear);
        // No mip range (max_lod == 0): base level only.
        let base = StaticSampler { max_lod: 0.0, ..road_decal() };
        assert_eq!(super::decal_sampler_upgraded("e4a9f58e3acfcf7b", 0, base, 16), base);
        // A different register: only `s0` upgrades.
        let s = road_decal();
        assert_eq!(super::decal_sampler_upgraded("e4a9f58e3acfcf7b", 1, s, 16), s);
    }

    #[test]
    fn aniso_16_switch_parses_like_the_sampler_floor() {
        assert_eq!(super::aniso_16(None), 16);
        assert_eq!(super::aniso_16(Some("1")), 16);
        assert_eq!(super::aniso_16(Some(" ON ")), 16);
        assert_eq!(super::aniso_16(Some("0")), 0);
        assert_eq!(super::aniso_16(Some(" Off ")), 0);
        assert_eq!(super::aniso_16(Some("false")), 0);
    }
}

#[cfg(test)]
mod root_sig_tests {
    use super::*;
    use windows::Win32::Graphics::Direct3D12::*;

    #[test]
    fn root_descriptor_flags_keep_all_root_cbvs_volatile() {
        // Promoted Direct Root CBVs (`cb128..cb135`) stay DATA_VOLATILE:
        // `direct_constants()` calls `table_constants()`, which can return a
        // GPU-owned, writable `shadow.buffer` that may change while the root
        // CBV stays bound across `Sent` deduplication.
        for slot in larp_shader::emit::SLOT_DIRECT_BASE..larp_shader::emit::SLOT_DIRECT_BASE + larp_shader::emit::MAX_DIRECT_SLOTS
        {
            assert_eq!(
                root_descriptor_flags(D3D12_ROOT_PARAMETER_TYPE_CBV, slot),
                D3D12_ROOT_DESCRIPTOR_FLAG_DATA_VOLATILE,
                "cb{slot}"
            );
        }
        // Title root CBVs (below `SLOT_DIRECT_BASE`) stay volatile too.
        for slot in [0u8, 1, 7, 15, 63, 127, 136] {
            assert_eq!(
                root_descriptor_flags(D3D12_ROOT_PARAMETER_TYPE_CBV, slot),
                D3D12_ROOT_DESCRIPTOR_FLAG_DATA_VOLATILE,
                "cb{slot}"
            );
        }
        // Read-only layer SRVs stay static.
        for slot in [larp_shader::emit::SLOT_STRIDES, larp_shader::emit::SLOT_SHIFTS] {
            assert_eq!(
                root_descriptor_flags(D3D12_ROOT_PARAMETER_TYPE_SRV, slot),
                D3D12_ROOT_DESCRIPTOR_FLAG_DATA_STATIC_WHILE_SET_AT_EXECUTE
            );
        }
        // Every other SRV (title, memory directory, RTAS) stays volatile.
        for slot in [0u8, 3, larp_shader::emit::SLOT_MEMORY, larp_shader::emit::sites::SLOT_RTAS] {
            assert_eq!(
                root_descriptor_flags(D3D12_ROOT_PARAMETER_TYPE_SRV, slot),
                D3D12_ROOT_DESCRIPTOR_FLAG_DATA_VOLATILE
            );
        }
        // All UAVs stay volatile, even at a direct-constant or stride slot.
        for slot in [
            0u8,
            larp_shader::emit::SLOT_STRIDES,
            larp_shader::emit::SLOT_FAULTS,
            larp_shader::emit::SLOT_DIRECT_BASE,
        ] {
            assert_eq!(
                root_descriptor_flags(D3D12_ROOT_PARAMETER_TYPE_UAV, slot),
                D3D12_ROOT_DESCRIPTOR_FLAG_DATA_VOLATILE
            );
        }
    }

    #[test]
    fn graphics_deny_flags_track_the_stages_that_run() {
        let hull = D3D12_ROOT_SIGNATURE_FLAG_DENY_HULL_SHADER_ROOT_ACCESS;
        let domain = D3D12_ROOT_SIGNATURE_FLAG_DENY_DOMAIN_SHADER_ROOT_ACCESS;
        let geom = D3D12_ROOT_SIGNATURE_FLAG_DENY_GEOMETRY_SHADER_ROOT_ACCESS;
        let mesh = D3D12_ROOT_SIGNATURE_FLAG_DENY_MESH_SHADER_ROOT_ACCESS;
        let amp = D3D12_ROOT_SIGNATURE_FLAG_DENY_AMPLIFICATION_SHADER_ROOT_ACCESS;

        // Mesh + pixel: mesh runs, so mesh/amplification are kept; no GS.
        let mesh_ps = graphics_root_flags(true, false);
        assert!(mesh_ps.contains(hull | domain));
        assert!(mesh_ps.contains(geom));
        assert!(!mesh_ps.contains(mesh));
        assert!(!mesh_ps.contains(amp));
        assert!(mesh_ps.contains(D3D12_ROOT_SIGNATURE_FLAG_CBV_SRV_UAV_HEAP_DIRECTLY_INDEXED));

        // VS + PS: no mesh, no GS; every unused stage is denied.
        let vs_ps = graphics_root_flags(false, false);
        assert!(vs_ps.contains(hull | domain));
        assert!(vs_ps.contains(geom));
        assert!(vs_ps.contains(mesh | amp));
        assert!(vs_ps.contains(D3D12_ROOT_SIGNATURE_FLAG_ALLOW_INPUT_ASSEMBLER_INPUT_LAYOUT));

        // Rectangle VS + PS + GS: geometry runs, so geometry is kept.
        let rect = graphics_root_flags(false, true);
        assert!(rect.contains(hull | domain));
        assert!(!rect.contains(geom));
        assert!(rect.contains(mesh | amp));
    }

    #[test]
    fn user_data_buckets_stay_within_64_dwords_and_grow() {
        // 8-dword buckets: 4 -> 8, 12 -> 16, 20 -> 24.
        assert_eq!(bucket_user_data(&[(0, 4), (1, 12), (2, 20)], 4 + 12 + 20), vec![8, 16, 24]);
        // An exact size already on a bucket boundary is unchanged.
        assert_eq!(bucket_user_data(&[(0, 8), (1, 16)], 8 + 16), vec![8, 16]);

        // A block that would push the signature past 64 dwords stays exact:
        // used 56, so 4 -> 8 (+4 = 60), 12 -> 16 (+4 = 64), and 4 -> 8 would
        // need +4 = 68 > 64, so it stays 4.
        assert_eq!(bucket_user_data(&[(0, 4), (1, 12), (2, 4)], 56), vec![8, 16, 4]);

        // Every output is a superset of its input, one entry per parameter:
        // the order (and so each register/space/visibility slot) is preserved,
        // and the whole signature never exceeds D3D12's 64 dwords.
        let exact = [(0u32, 4u32), (1, 12), (2, 4), (3, 28)];
        let used = exact.iter().map(|e| e.1).sum::<u32>();
        let bucketed = bucket_user_data(&exact, used);
        assert_eq!(bucketed.len(), exact.len());
        let mut total = used;
        for (e, b) in exact.iter().zip(&bucketed) {
            assert!(*b >= e.1, "a bucket must be a superset of the exact size");
            total += b - e.1;
        }
        assert!(total <= 64, "the bucketed root signature exceeds 64 dwords");
    }
}

type AbiField = (&'static str, fn(&larp_shader::emit::HostShader, &larp_shader::emit::HostShader) -> bool);

const ABI_FIELDS: [AbiField; 9] = [
    ("stage", |a, b| a.stage == b.stage),
    ("user_data", |a, b| a.user_data == b.user_data),
    ("static_samplers", |a, b| a.static_samplers == b.static_samplers),
    ("root_cbvs", |a, b| a.root_cbvs == b.root_cbvs),
    ("root_srvs", |a, b| a.root_srvs == b.root_srvs),
    ("root_uavs", |a, b| a.root_uavs == b.root_uavs),
    ("root_indexed_views", |a, b| a.root_indexed_views == b.root_indexed_views),
    ("half_views", |a, b| a.half_views == b.half_views),
    ("slot_views", |a, b| a.slot_views == b.slot_views),
];

pub(super) fn abi_difference(a: &larp_shader::emit::HostShader, b: &larp_shader::emit::HostShader) -> Option<&'static str> {
    ABI_FIELDS.iter().find(|(_, same)| !same(a, b)).map(|(name, _)| *name)
}
