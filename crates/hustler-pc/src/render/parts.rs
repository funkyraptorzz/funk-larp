//! Dispatches of more groups than a PC promises to run (`docs/PC_RENDER.md`, "Dispatches in parts").
//!
//! The console runs as many groups in a row as it is told. Direct3D promises 65,535 in each direction, and what a driver does with more is its own affair.
//! The engine asks for more where its light is finest: the rays of the screen's probes go in groups of 32 (128,832 of them were counted at 3440x1440 with
//! a probe for each 8 x 8 pixels), and eight groups gather their light for each 16 x 16 pixels. Of what does not run, the light stays that of former
//! frames, at the picture's lower edge first.
//!
//! So the numbers of groups of such a program are cut into parts on the card, just before it runs ([`Parts::cut`]): the first has the first 65,535, the next those
//! behind them, and what is left over is empty and costs next to nothing. A program adds a word of ours to its group's number
//! ([`super::plan::Source::FirstGroupX`]), which says where its part begins. More than all parts hold does not run: numbers that nobody wrote, or far too many of
//! them, keep the card at work until Windows takes it for hung.
//!
//! The shadows of lamps are the ones without an end of their own: their rays go in a group for each 8 x 8 pixels and each lamp that shines there, so that a
//! picture of 2560x1440 is past the most with two lamps that shine everywhere. The most each program was asked for is kept ([`line`]), and told with a card
//! that stopped.
//!
//! (After Fidelity's `indirect.rs`, GPL-3.0-or-later: Darner's, after Vodka; the probes' rays by 808squigg.)
use std::sync::OnceLock;
use std::sync::atomic::{AtomicU32, Ordering::Relaxed};

use windows::Win32::Graphics::Direct3D12::*;

use super::rays::own_buffer;
use super::space::buffer_desc;
use crate::d3d::err;

/// The most groups in one direction.
pub(super) const MOST: u32 = 65_535;
const CODE: &[u8] = include_bytes!("../../shaders/parts.dxil");
const CODE_COUNTED: &[u8] = include_bytes!("../../shaders/parts_counted.dxil");
/// Bytes of one part's numbers of groups.
pub(super) const EACH: u64 = 12;
/// Bytes of one GPU-counted split command (`[first_group_x, x, y, z]`).
pub(super) const COUNTED_EACH: u64 = 16;

/// What a program runs groups for.
#[derive(Clone, Copy)]
enum For {
    /// The rays of the screen's probes: a group for each 32 rays of a kind and one for the last of it. There is a probe for each 8 x 8 pixels at the most, and it
    /// has 128 rays: four groups for them, and room for as many again.
    Rays,
    /// Each 16 x 16 pixels, so many groups.
    Tiles(u32),
    /// Each 8 x 8 pixels and each lamp that shines there: room for [`LAMPS`] that shine everywhere.
    Lamps,
    /// Each 8 x 8 pixels of a picture that is 32 wider than the one that is drawn.
    Cells,
    /// So many groups, whatever the picture's size.
    Always(u32),
}

/// So many lamps have room for the rays of their shadows at every pixel of the largest picture. (With an upscaler the picture is smaller, and there is room for more.)
const LAMPS: u32 = 32;

/// The programs whose numbers of groups can be more than [`MOST`], by hash. (Fidelity read who writes the numbers the card reads; the trail map and the light in rain
/// are from LarpCity's list.)
const OVER: [(u64, For); 27] = [
    (0x002e_93a6_cc2a_a355, For::Lamps),    // TraceShadowRays_Half
    (0x07c9_3bfb_77fe_cebb, For::Lamps),    // TraceShadowRays_Full
    (0x0e64_f14f_ae06_0d04, For::Lamps),    // TraceShadowRays_Quarter
    (0x0ea6_fac3_8d09_6770, For::Lamps),    // DenoiseShadowMaskLDSPacked
    (0x0f30_3afc_7d91_c03a, For::Always(256 * 256)), // TrailMapBlitBlurCombineFade: one too many
    (0x1a90_e862_51be_0059, For::Cells),    // IndirectApplyDiffusionInScattering
    (0x1f1f_bd86_759b_3da2, For::Tiles(4)), // ProjDecalReduceClassification_Scalarized
    (0x2dc3_64df_5d32_78b8, For::Tiles(8)), // FinalGather_0_1_1_0
    (0x306e_8053_bb5c_7b83, For::Rays),     // ScreenProbes_TraceRays_RayBinning_BVH_Shared_ShaderBinning_WithFar
    (0x3499_2f2b_65a7_89a5, For::Tiles(4)), // TemporalResolve1_Alpha
    (0x3adb_6fc8_6da1_1a5b, For::Rays),     // ScreenProbes_TraceRays_RayBinning_BVH_Shared_ShaderBinning
    (0x4e81_6e1e_f600_ddcf, For::Lamps),    // TraceShadowRays_Fullres
    (0x559d_9f01_84e1_5fe3, For::Lamps),    // TraceShadowRays_Checkerboard
    (0x7188_3e40_620a_567a, For::Tiles(4)), // TemporalResolve2_Opaque_FrameStatistics
    (0x731a_3917_1b56_8298, For::Cells),    // IndirectApplyDiffusionInScattering_HeatHaze
    (0x940c_2635_dc13_12f4, For::Tiles(8)), // FinalGather_1_1_1_0
    (0x96cc_b14e_f981_fd85, For::Lamps),    // TraceShadowRays_Eighth
    (0x9a33_a94e_2820_9a2f, For::Tiles(4)), // TemporalResolve2_Water, where it works at the picture's full size (`water.rs`)
    (0x9ac4_b1d1_24bf_5473, For::Rays),     // ScreenProbes_TraceRays_RayBinning_BVH_Mixed_ShaderBinning
    (0xb1eb_5db3_61c1_0621, For::Lamps),    // the smoothing of lamps' shadows
    (0xb968_8048_2a17_f632, For::Tiles(4)), // ProjDecalReduceClassification_Vectorized
    (0xc078_2359_1d4c_66c0, For::Lamps),    // the same, two tiles a group
    (0xc418_3d3c_bee2_8e8e, For::Tiles(4)), // ProjDecalResolve_Vectorized
    (0xcad2_edef_5ece_a3ba, For::Tiles(4)), // Transmission
    (0xdbdb_f362_9872_7135, For::Lamps),    // TraceShadowRays_FullAdaptive
    (0xe4a9_f58e_3acf_cf7b, For::Tiles(4)), // ProjDecalResolve_Scalarized
    (0xf22a_76fc_b967_ee59, For::Rays),     // ScreenProbes_TraceRays_RayBinning_BVH_Mixed_ShaderBinning_WithFar
];

/// In how many parts a compute program runs at the most, with a picture as large as the output (none: one of the engine's own, the largest of which is 3840x2160).
/// Never in one if it is in the list: that would run as many groups as the numbers say, whoever wrote them.
pub(super) fn of(program: Option<u64>, output: Option<[u32; 2]>) -> u32 {
    let Some((_, what)) = program.and_then(|p| OVER.iter().find(|o| o.0 == p)) else { return 1 };
    let [width, height] = output.unwrap_or([3840, 2160]);
    let groups = match what {
        For::Rays => 8 * width.div_ceil(8) * height.div_ceil(8),
        // (The engine has its rows in pairs.)
        For::Tiles(each) => each * width.div_ceil(16) * 2 * height.div_ceil(32),
        For::Lamps => LAMPS * 4 * width.div_ceil(16) * 2 * height.div_ceil(32),
        For::Cells => (width + 32).div_ceil(8) * height.div_ceil(8),
        For::Always(groups) => *groups,
    };
    groups.div_ceil(MOST).max(2)
}

/// Actual maximum part count used at dispatch time for each program (logged honestly in [`Asked::told`]).
static USED: [AtomicU32; OVER.len() + 1] = [const { AtomicU32::new(0) }; OVER.len() + 1];

/// Hard upper bound on split parts so `parts.hlsl` can never overflow [`Room::BYTES`] even on garbage `u32::MAX` input.
pub(super) const MAX_PARTS: u32 = 256;

/// Computes the part count dynamically at dispatch time using the GPU's observed `ASKED` high-water mark.
/// Capped at [`MAX_PARTS`] (16.7M groups, safely inside [`Room::BYTES`]).
pub(super) fn of_dispatch(whose: u32, base: u32) -> u32 {
    if base <= 1 {
        return base;
    }
    let idx = (whose as usize).min(OVER.len());
    let observed = ASKED.get().and_then(|a| a.words).map_or(0, |w| w[2 * idx].load(Relaxed));
    base.max(observed.div_ceil(MOST)).clamp(2, MAX_PARTS)
}

/// Records the actual part count used after a split dispatch succeeds.
pub(super) fn record_used(whose: u32, parts: u32) {
    let idx = (whose as usize).min(OVER.len());
    USED[idx].fetch_max(parts, Relaxed);
}

/// Where a program stands in the list: whose numbers are cut. (Behind it: one of a test's.)
pub(super) fn whose(program: Option<u64>) -> u32 {
    program.and_then(|p| OVER.iter().position(|o| o.0 == p)).unwrap_or(OVER.len()) as u32
}

/// Two words per program (plus one fallback slot): `[max_groups_x, dropped_groups_x]`.
type Words = [AtomicU32; 2 * (OVER.len() + 1)];

/// The most groups each program was ever asked for, which the card keeps where the processor can read them at any time, also behind a card that stopped.
struct Asked {
    buffer: ID3D12Resource,
    /// The words, or none if the memory is the card's own.
    words: Option<&'static Words>,
}

/// Those of the first device: a run of the game has no other.
static ASKED: OnceLock<Asked> = OnceLock::new();

impl Asked {
    fn new(device: &ID3D12Device) -> Result<Asked, String> {
        let bytes = 8 * (OVER.len() as u64 + 1);
        match buffer_beside(device, bytes) {
            // SAFETY: the mapping has room for the words and stays as long as the buffer, of which one that somebody reads is kept for good ([`ASKED`]).
            Ok((buffer, at)) => Ok(Asked { buffer, words: Some(unsafe { &*(at as *const Words) }) }),
            Err(why) => {
                tracing::warn!("PC renderer: nobody will know how many groups the card was asked for: {why}");
                Ok(Asked { buffer: own_buffer(device, bytes)?, words: None })
            }
        }
    }

    /// The programs that ran, each with the most groups it was asked for, the actual room used, and any dropped groups.
    fn told(&self) -> String {
        let output = crate::settings::output_of_run().map(|(w, h)| [w, h]);
        let most = |(n, &(program, _)): (usize, &(u64, For))| {
            let most = self.words?[2 * n].load(Relaxed);
            let dropped = self.words?[2 * n + 1].load(Relaxed);
            let used = USED[n].load(Relaxed);
            let room_parts = if used != 0 { used } else { of(Some(program), output) };
            let room = u64::from(room_parts) * u64::from(MOST);
            (most != 0).then(|| {
                if dropped != 0 {
                    format!("{program:016x} {most} of {room} ({dropped} dropped)")
                } else {
                    format!("{program:016x} {most} of {room}")
                }
            })
        };
        OVER.iter().enumerate().filter_map(most).collect::<Vec<_>>().join(", ")
    }
}

/// Memory of the processor's that the card writes: the buffer, and where it is.
fn buffer_beside(device: &ID3D12Device, bytes: u64) -> Result<(ID3D12Resource, usize), String> {
    let properties = D3D12_HEAP_PROPERTIES {
        Type: D3D12_HEAP_TYPE_CUSTOM,
        CPUPageProperty: D3D12_CPU_PAGE_PROPERTY_WRITE_BACK,
        MemoryPoolPreference: D3D12_MEMORY_POOL_L0,
        ..Default::default()
    };
    let desc = buffer_desc(bytes, D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS);
    let mut made: Option<ID3D12Resource> = None;
    let mut at = std::ptr::null_mut();
    // SAFETY: a plain creation, and the whole of it mapped for good.
    unsafe {
        device
            .CreateCommittedResource(&properties, D3D12_HEAP_FLAG_NONE, &desc, D3D12_RESOURCE_STATE_COMMON, None, &mut made)
            .map_err(err("a buffer both sides see"))?;
        let made = made.ok_or("no buffer both sides see")?;
        made.Map(0, None, Some(&mut at)).map_err(err("a buffer both sides see"))?;
        Ok((made, at as usize))
    }
}

/// The same in a line for the log.
pub(super) fn line() -> String {
    format!("the most groups the card was asked for at once: {}", ASKED.get().map(Asked::told).unwrap_or_default())
}

/// The same for the end of a message about a card that stopped.
pub(super) fn most() -> String {
    let told = ASKED.get().map(Asked::told).unwrap_or_default();
    if told.is_empty() { told } else { format!("; the most groups it was asked for at once: {told}") }
}

/// The program that cuts, for all recorders.
pub(super) struct Parts {
    signature: ID3D12RootSignature,
    state: ID3D12PipelineState,
    state_counted: ID3D12PipelineState,
    /// Where it keeps the most it was asked for.
    asked: ID3D12Resource,
    #[cfg(test)]
    words: Option<&'static Words>,
}

// SAFETY: D3D12 objects are free-threaded.
unsafe impl Send for Parts {}
// SAFETY: as above.
unsafe impl Sync for Parts {}

impl Parts {
    pub(super) fn new(device: &ID3D12Device) -> Result<Parts, String> {
        // SAFETY: plain creations; a program of ours, with its root signature in it.
        unsafe {
            let signature: ID3D12RootSignature = device.CreateRootSignature(0, CODE).map_err(err("the root signature of the parts"))?;
            let make_pso = |code: &[u8]| {
                let mut desc = D3D12_COMPUTE_PIPELINE_STATE_DESC {
                    pRootSignature: std::mem::ManuallyDrop::new(Some(signature.clone())),
                    CS: D3D12_SHADER_BYTECODE { pShaderBytecode: code.as_ptr().cast(), BytecodeLength: code.len() },
                    ..Default::default()
                };
                let made = device.CreateComputePipelineState::<ID3D12PipelineState>(&desc);
                std::mem::ManuallyDrop::drop(&mut desc.pRootSignature);
                made.map_err(err("the program of the parts"))
            };
            let state = make_pso(CODE)?;
            let state_counted = make_pso(CODE_COUNTED)?;
            let asked = Asked::new(device)?;
            let parts = Parts {
                signature,
                state,
                state_counted,
                asked: asked.buffer.clone(),
                #[cfg(test)]
                words: asked.words,
            };
            let _ = ASKED.set(asked);
            Ok(parts)
        }
    }

    /// Records the cutting: the numbers at `from` into those of `count` parts, one behind the other, from `to` on (addresses of the card's; `to` on 16 bytes);
    /// `whose` says which program's they are ([`whose`]). What went before has to be waited for in front of it, and it behind it. The list has another compute
    /// pipeline and root signature from here on.
    ///
    /// # Safety
    /// The list is open; there are 12 bytes at `from` and as many a part at `to`, in buffers that live as long as the list runs.
    pub(super) unsafe fn cut(&self, list: &ID3D12GraphicsCommandList7, from: u64, to: u64, count: u32, whose: u32) {
        let words = [(from & 15) as u32, count, whose.min(OVER.len() as u32)];
        // SAFETY: the caller's; our own root signature, with these parameters.
        unsafe {
            list.SetComputeRootSignature(&self.signature);
            list.SetPipelineState(&self.state);
            list.SetComputeRoot32BitConstants(0, words.len() as u32, words.as_ptr().cast(), 0);
            list.SetComputeRootShaderResourceView(1, from & !15);
            list.SetComputeRootUnorderedAccessView(2, to);
            list.SetComputeRootUnorderedAccessView(3, self.asked.GetGPUVirtualAddress());
            list.Dispatch(1, 1, 1);
        }
    }

    /// GPU-counted split: writes exact part count to `to + 0` (for `ExecuteIndirect` `pCountBuffer`) and
    /// `[first_group_x, x, y, z]` commands starting at `to + 16`, covering up to `count * 65535` groups on frame 1.
    ///
    /// # Safety
    /// The list is open; `from` has 12 bytes and `to` has `16 + 16 * count` bytes alive for the list.
    pub(super) unsafe fn cut_counted(&self, list: &ID3D12GraphicsCommandList7, from: u64, to: u64, count: u32, whose: u32) {
        let words = [(from & 15) as u32, count, whose.min(OVER.len() as u32)];
        // SAFETY: the caller's; our own root signature, with these parameters.
        unsafe {
            list.SetComputeRootSignature(&self.signature);
            list.SetPipelineState(&self.state_counted);
            list.SetComputeRoot32BitConstants(0, words.len() as u32, words.as_ptr().cast(), 0);
            list.SetComputeRootShaderResourceView(1, from & !15);
            list.SetComputeRootUnorderedAccessView(2, to);
            list.SetComputeRootUnorderedAccessView(3, self.asked.GetGPUVirtualAddress());
            list.Dispatch(1, 1, 1);
        }
    }
}

/// A recorder's own place for the numbers of parts. Whoever cuts waits for all that went before, so it begins again from the front when it is full.
pub(super) struct Room {
    pub(super) buffer: ID3D12Resource,
    pub(super) va: u64,
    used: u64,
}

impl Room {
    const BYTES: u64 = 64 << 10;

    pub(super) fn new(device: &ID3D12Device) -> Result<Room, String> {
        let buffer = own_buffer(device, Self::BYTES)?;
        // SAFETY: a plain query.
        let va = unsafe { buffer.GetGPUVirtualAddress() };
        Ok(Room { buffer, va, used: 0 })
    }

    /// Where in the buffer so many parts go.
    pub(super) fn take(&mut self, count: u32) -> u64 {
        let bytes = (EACH * u64::from(count)).next_multiple_of(16);
        assert!(bytes <= Self::BYTES, "parts room overflow: {count} parts ({bytes} B) exceeds {}", Self::BYTES);
        if self.used + bytes > Self::BYTES {
            self.used = 0;
        }
        let at = self.used;
        self.used += bytes;
        at
    }

    /// Where in the buffer `16 + 16 * count` bytes for a GPU-counted split go.
    pub(super) fn take_counted(&mut self, count: u32) -> u64 {
        let bytes = (16 + COUNTED_EACH * u64::from(count)).next_multiple_of(16);
        assert!(bytes <= Self::BYTES, "counted parts room overflow: {count} parts ({bytes} B) exceeds {}", Self::BYTES);
        if self.used + bytes > Self::BYTES {
            self.used = 0;
        }
        let at = self.used;
        self.used += bytes;
        at
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::render::testgpu::{Gpu, committed};

    #[test]
    fn there_are_parts_for_all_groups_of_any_picture() {
        const RAYS: u64 = 0x306e_8053_bb5c_7b83;
        const GATHERS: u64 = 0x2dc3_64df_5d32_78b8;
        const RESOLVES: u64 = 0x3499_2f2b_65a7_89a5;
        assert!(OVER.windows(2).all(|w| w[0].0 < w[1].0), "each once, in order");
        assert_eq!((of(None, None), of(Some(0x1234), Some([5120, 2160]))), (1, 1));
        let each = |output| [RAYS, GATHERS, RESOLVES].map(|p| of(Some(p), output));
        // (What Fidelity cuts them into, which has no less than two either: one is as the engine has it, without an end.)
        assert_eq!(each(Some([3440, 1440])), [10, 3, 2]);
        assert_eq!(each(None), [16, 4, 2]);
        assert_eq!(each(Some([5120, 2160])), [22, 6, 3]);
        assert_eq!(each(Some([1920, 1080])), [4, 2, 2]);
        // A group for each 8 x 8 pixels and each lamp there: two that shine everywhere are too many for one part of 2560x1440.
        let lamps = [0x002e_93a6_cc2a_a355, 0x0ea6_fac3_8d09_6770, 0x4e81_6e1e_f600_ddcf, 0x559d_9f01_84e1_5fe3, 0xdbdb_f362_9872_7135];
        for (output, tiles) in [([1920, 1080], 240 * 136), ([2560, 1440], 320 * 180), ([3440, 1440], 430 * 180), ([3840, 2160], 480 * 272)] {
            assert!(lamps.iter().all(|&p| of(Some(p), Some(output)) == (LAMPS * tiles as u32).div_ceil(MOST)), "{output:?}");
        }
        assert_eq!(OVER.map(|o| whose(Some(o.0))).to_vec(), (0..OVER.len() as u32).collect::<Vec<_>>());
        assert_eq!([whose(None), whose(Some(0x1234))], [OVER.len() as u32; 2]);
        // The light in rain (78,120 groups at 3440x1440), and the trail map, which is as large with every picture.
        let each = |output| [0x1a90_e862_51be_0059, 0x731a_3917_1b56_8298, 0x0f30_3afc_7d91_c03a].map(|p| of(Some(p), output));
        assert_eq!((each(Some([3440, 1440])), each(None), each(Some([1920, 1080]))), ([2; 3], [2; 3], [2; 3]));
        // 128,832 were counted at 2649x1109 of 3440x1440, and 115,200 gather at 2560x1440.
        assert!(of(Some(RAYS), Some([3440, 1440])) * MOST > 2 * 128_832 && of(Some(GATHERS), Some([2560, 1440])) * MOST >= 115_200);
    }

    #[test]
    fn the_parts_together_are_the_whole() {
        let Some(gpu) = Gpu::get() else { return };
        let parts = Parts::new(&gpu.device).expect("the program");
        let mut room = Room::new(&gpu.device).expect("a place");
        let from = committed(&gpu.device, D3D12_HEAP_TYPE_DEFAULT, 256, D3D12_RESOURCE_FLAG_NONE);
        let cases = [
            ([0, 1, 1], 3, vec![[0, 1, 1]; 3]),
            ([65_535, 1, 1], 2, vec![[65_535, 1, 1], [0, 1, 1]]),
            ([65_536, 1, 1], 2, vec![[65_535, 1, 1], [1, 1, 1]]),
            ([128_832, 1, 1], 4, vec![[65_535, 1, 1], [63_297, 1, 1], [0, 1, 1], [0, 1, 1]]),
            ([70_000, 2, 3], 2, vec![[65_535, 2, 3], [4_465, 2, 3]]),
            // Sized from the real group count: all 200,000 groups run across 4 parts (0 dropped).
            ([200_000, 1, 1], 200_000_u32.div_ceil(MOST), vec![[65_535, 1, 1], [65_535, 1, 1], [65_535, 1, 1], [3_395, 1, 1]]),
            // What nobody wrote: as many as there is room for, and none where they go on in another direction.
            ([u32::MAX, 1, 1], 3, vec![[65_535, 1, 1]; 3]),
            ([u32::MAX; 3], 2, vec![[65_535, u32::MAX, u32::MAX]; 2]),
            ([1024, 1024, 1], 1, vec![[1024, 1024, 1]]),
            ([1025, 1024, 1], 1, vec![[1025, 1024, 1]]),
            ([7, 0, u32::MAX], 1, vec![[7, 0, u32::MAX]]),
        ];
        let theirs = whose(Some(0x559d_9f01_84e1_5fe3));
        let mut most = 0;
        for (n, (groups, count, want)) in cases.into_iter().enumerate() {
            // (Its place is on four bytes, not on sixteen.)
            let shift = 4 * (n as u64 % 4) + 16;
            gpu.write_buffer(&from, shift, &groups.iter().flat_map(|w: &u32| w.to_le_bytes()).collect::<Vec<_>>());
            let to = room.take(count);
            assert_eq!(to % 16, 0);
            // SAFETY: buffers of the test's, which outlive the list.
            gpu.run(|l| unsafe { parts.cut(l, from.GetGPUVirtualAddress() + shift, room.va + to, count, theirs) });
            let got: Vec<u32> = gpu.read_buffer(&room.buffer, to, EACH * u64::from(count)).chunks(4).map(|b| u32::from_le_bytes(b.try_into().unwrap())).collect();
            assert_eq!(got, want.concat(), "{groups:?} in {count}");
            // The most so far is known on this side, whatever ran of it.
            most = most.max(groups[0]);
            assert_eq!(parts.words.map(|w| w[2 * theirs as usize].load(Relaxed)), Some(most));
        }
        // Verify dynamic dispatch sizing: once GPU `ASKED` observes 200,000 groups on a fresh slot,
        // the frame-1 overrun is recorded honestly in `dropped`, then `of_dispatch` grows
        // from base=2 to 4 parts automatically and runs all 200,000 groups with 0 dropped.
        let probe = whose(Some(0x002e_93a6_cc2a_a355));
        gpu.write_buffer(&from, 16, &[200_000u32, 1, 1].iter().flat_map(|w| w.to_le_bytes()).collect::<Vec<_>>());
        let seed_to = room.take(2);
        // SAFETY: buffers of the test's, which outlive the list.
        gpu.run(|l| unsafe { parts.cut(l, from.GetGPUVirtualAddress() + 16, room.va + seed_to, 2, probe) });
        assert_eq!(parts.words.map(|w| w[2 * probe as usize + 1].load(Relaxed)), Some(200_000 - 2 * MOST));
        let dyn_parts = of_dispatch(probe, 2);
        assert_eq!(dyn_parts, 4, "of_dispatch must grow from observed 200,000 groups");
        // Verify garbage `u32::MAX` in `ASKED` is safely capped at MAX_PARTS (never overflows Room::BYTES).
        assert_eq!(of_dispatch(theirs, 2), MAX_PARTS);
        let to = room.take(dyn_parts);
        // SAFETY: buffers of the test's, which outlive the list.
        gpu.run(|l| unsafe { parts.cut(l, from.GetGPUVirtualAddress() + 16, room.va + to, dyn_parts, probe) });
        let got: Vec<u32> = gpu.read_buffer(&room.buffer, to, EACH * u64::from(dyn_parts)).chunks(4).map(|b| u32::from_le_bytes(b.try_into().unwrap())).collect();
        assert_eq!(got, [65_535, 1, 1, 65_535, 1, 1, 65_535, 1, 1, 3_395, 1, 1]);
        // Verify frame-1 zero-drop GPU-counted split: 200,000 groups on a brand-new slot with ZERO prior
        // observations runs all 200,000 groups immediately across 4 counted commands (0 dropped!).
        let counted_probe = whose(Some(0x07c9_3bfb_77fe_cebb));
        gpu.write_buffer(&from, 16, &[200_000u32, 2, 3].iter().flat_map(|w| w.to_le_bytes()).collect::<Vec<_>>());
        let c_to = room.take_counted(MAX_PARTS);
        // SAFETY: buffers of the test's, which outlive the list.
        gpu.run(|l| unsafe { parts.cut_counted(l, from.GetGPUVirtualAddress() + 16, room.va + c_to, MAX_PARTS, counted_probe) });
        let header: Vec<u32> = gpu.read_buffer(&room.buffer, c_to, 16).chunks(4).map(|b| u32::from_le_bytes(b.try_into().unwrap())).collect();
        assert_eq!(header[0], 4, "pCountBuffer must equal exact 4 parts on frame 1");
        let cmds: Vec<u32> = gpu.read_buffer(&room.buffer, c_to + 16, 4 * COUNTED_EACH).chunks(4).map(|b| u32::from_le_bytes(b.try_into().unwrap())).collect();
        assert_eq!(cmds, [0, 65_535, 2, 3, 65_535, 65_535, 2, 3, 131_070, 65_535, 2, 3, 196_605, 3_395, 2, 3]);
        assert_eq!(parts.words.map(|w| w[2 * counted_probe as usize + 1].load(Relaxed)), Some(0), "zero groups dropped on frame 1");
        // The place is used again from its front.
        let first = (0..=Room::BYTES / 16).map(|_| room.take(1)).skip(1).find(|&at| at == 0);
        assert_eq!(first, Some(0));
        let said = gpu.complaints();
        assert!(said.is_empty(), "{}", said.join(" | "));
    }
}
