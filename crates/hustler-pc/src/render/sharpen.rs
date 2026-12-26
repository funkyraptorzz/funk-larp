//! Sharpening of the picture DLSS or Ray Reconstruction made, as strong as the player wants it: AMD's RCAS (`shaders/sharpen.hlsl`). Neither of NVIDIA's
//! models sharpens, and the engine asks for none.
//!
//! It was NVIDIA Image Scaling until version 5. That one gives all it has where light is below 1.1, which is nearly all of a night, and draws rims around what
//! is thin. Worked out for a bright line that is not quite level, they break it into beads, as in the picture of issue 12. RCAS takes no more than the
//! neighbours bear, so at the same number it is much milder.
//!
//! While it is on, the model writes a texture of ours in the place of the engine's, and the pass writes the engine's from that, in the same list. Off,
//! which is the default, nothing here has a part in the picture.
//!
//! From Fidelity (`larp-gpu`'s `sharpen.rs`, GPL-3.0-or-later), all but the filter.
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering::Relaxed};
use std::sync::{Mutex, MutexGuard, OnceLock, PoisonError};
use std::time::Instant;

use windows::Win32::Graphics::Direct3D12::*;

use super::hooks::through;
use super::rr::guides::{texture, turn};
use super::textures::{Tex, as_desc};
use crate::d3d::err;

/// For colours from 0 to 1, and for light, which the engine maps to the screen afterwards.
const CODE: [&[u8]; 2] = [include_bytes!("../../shaders/sharpen_plain.dxil"), include_bytes!("../../shaders/sharpen_linear.dxil")];
/// Texels of a group, across and down.
const GROUP: u32 = 8;
/// Words of `b0`.
const WORDS: usize = 4;
/// Pictures whose lists the card may not be through with.
const BANKS: usize = 8;

/// From 0 (off) to 1: the bits of an f32.
static STRENGTH: AtomicU32 = AtomicU32::new(0);
static GIVEN_UP: AtomicBool = AtomicBool::new(false);
static PASS: OnceLock<Pass> = OnceLock::new();

/// The player wants it this strong (`None`: as usual, which is not at all). It counts from the next picture on.
pub(crate) fn sharpens(strength: Option<f64>) {
    let strength = strength.filter(|s| s.is_finite()).map_or(0.0, |s| s.clamp(0.0, 1.0) as f32);
    STRENGTH.store(strength.to_bits(), Relaxed);
}

/// What the program is told: the picture's size, how much of AMD's strongest it is, and how far light may go past what is around it.
fn words(strength: f32, [width, height]: [u32; 2]) -> [u32; WORDS] {
    let s = strength.clamp(0.0, 1.0);
    // (With AMD's own number n, what a texel is more than its four neighbours grows by 3/4 n / (1 - 3/4 n) of itself: 3 at the most, and half of that comes
    // in the last fifth. So it is turned round: half of the player's scale is half of the most.)
    let of_the_strongest = 4.0 * s / (1.0 + 3.0 * s);
    [width, height, of_the_strongest.to_bits(), (0.25 * s).to_bits()]
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Bank {
    Free,
    Taken,
    /// Free once the card is through with what was begun before.
    Since(Instant),
}

/// What the model writes while it is on.
struct From {
    texture: ID3D12Resource,
    size: [u32; 2],
    format: u32,
}

/// The programs, their views (two for each picture), and what they read.
struct Pass {
    device: ID3D12Device,
    signature: ID3D12RootSignature,
    states: [ID3D12PipelineState; 2],
    heap: ID3D12DescriptorHeap,
    cpu: usize,
    gpu: u64,
    step: usize,
    banks: Mutex<[Bank; BANKS]>,
    from: Mutex<Option<From>>,
    /// Those of before, until the card is through with them.
    left: Mutex<Vec<(Instant, From)>>,
}

// SAFETY: D3D12 objects are free-threaded; a bank's views are written by the one who has it.
unsafe impl Send for Pass {}
// SAFETY: as above.
unsafe impl Sync for Pass {}

fn lock<T>(of: &Mutex<T>) -> MutexGuard<'_, T> {
    of.lock().unwrap_or_else(PoisonError::into_inner)
}

/// One picture that is sharpened. To be dropped when its list is recorded.
pub(crate) struct Sharp<'a> {
    pass: &'a Pass,
    bank: usize,
    from: ID3D12Resource,
    light: bool,
    words: [u32; WORDS],
}

impl Drop for Sharp<'_> {
    fn drop(&mut self) {
        lock(&self.pass.banks)[self.bank] = Bank::Since(Instant::now());
    }
}

/// No model makes pictures now: the texture it wrote goes when the card is through with it.
pub(crate) fn rests() {
    if let Some(pass) = PASS.get().filter(|pass| lock(&pass.from).is_some() || !lock(&pass.left).is_empty()) {
        pass.has(None);
    }
}

/// Asked before each picture of `size` that a model makes for the engine's texture `to`; `light`: before the engine maps it to the screen. None: it is not
/// to be sharpened, or cannot be, which is said once.
pub(crate) fn before(device: &ID3D12Device, to: &Tex, size: [u32; 2], light: bool) -> Option<Sharp<'static>> {
    let strength = f32::from_bits(STRENGTH.load(Relaxed));
    if strength <= 0.0 {
        if let Some(pass) = PASS.get() {
            pass.has(None);
        }
        return None;
    }
    if GIVEN_UP.load(Relaxed) {
        return None;
    }
    let made = || {
        if PASS.get().is_none() {
            let _ = PASS.set(Pass::new(device)?);
        }
        PASS.get().ok_or("there is no pass")?.sharp(to, size, light, strength)
    };
    made().unwrap_or_else(|why| {
        if !GIVEN_UP.swap(true, Relaxed) {
            tracing::warn!("sharpening: there is none in this run, the picture stays as DLSS makes it: {why}");
        }
        None
    })
}

impl Pass {
    fn new(device: &ID3D12Device) -> Result<Pass, String> {
        const WHAT: &str = "the sharpening's program";
        // SAFETY: programs of ours, which have their root signature in them (it is the same in both); a description that lives for the call.
        unsafe {
            let signature: ID3D12RootSignature = device.CreateRootSignature(0, CODE[0]).map_err(err(WHAT))?;
            let state = |code: &[u8]| {
                let mut desc = D3D12_COMPUTE_PIPELINE_STATE_DESC {
                    pRootSignature: std::mem::ManuallyDrop::new(Some(signature.clone())),
                    CS: D3D12_SHADER_BYTECODE { pShaderBytecode: code.as_ptr().cast(), BytecodeLength: code.len() },
                    ..Default::default()
                };
                let state = device.CreateComputePipelineState(&desc);
                std::mem::ManuallyDrop::drop(&mut desc.pRootSignature);
                state.map_err(err(WHAT))
            };
            let states = [state(CODE[0])?, state(CODE[1])?];
            let kind = D3D12_DESCRIPTOR_HEAP_TYPE_CBV_SRV_UAV;
            let desc =
                D3D12_DESCRIPTOR_HEAP_DESC { Type: kind, NumDescriptors: 2 * BANKS as u32, Flags: D3D12_DESCRIPTOR_HEAP_FLAG_SHADER_VISIBLE, NodeMask: 0 };
            let heap: ID3D12DescriptorHeap = device.CreateDescriptorHeap(&desc).map_err(err("the sharpening's views"))?;
            Ok(Pass {
                device: device.clone(),
                cpu: heap.GetCPUDescriptorHandleForHeapStart().ptr,
                gpu: heap.GetGPUDescriptorHandleForHeapStart().ptr,
                step: device.GetDescriptorHandleIncrementSize(kind) as usize,
                signature,
                states,
                heap,
                banks: Mutex::new([Bank::Free; BANKS]),
                from: Mutex::default(),
                left: Mutex::default(),
            })
        }
    }

    /// The texture to read is this one from now on, or none.
    fn has(&self, from: Option<From>) {
        lock(&self.left).retain(|(when, _)| !through(*when));
        let mut now = lock(&self.from);
        if let Some(old) = std::mem::replace(&mut *now, from) {
            lock(&self.left).push((Instant::now(), old));
        }
    }

    fn sharp(&self, to: &Tex, size: [u32; 2], light: bool, strength: f32) -> Result<Option<Sharp<'_>>, String> {
        let t = &to.title;
        let whole = t.dimension == D3D12_RESOURCE_DIMENSION_TEXTURE2D.0 as u32 && t.depth <= 1 && t.mips == 1 && t.samples == 1;
        if !whole || (t.width, t.height) != (size[0].into(), size[1]) {
            return Err(format!("a picture of {size:?} is in a texture that is not just that ({t:?})"));
        }
        // (As the engine has it; a texture without a format of its own is one of half floats.)
        let shown = [0, 10].iter().find_map(|&f| to.view(Some(&[f, 4, 0, 0, 0, 0, 0, 0, 0, 0]), true));
        let (write, _) = shown.ok_or_else(|| format!("shaders do not write the picture's format {}", to.format))?;
        let format = write[0];
        let there = lock(&self.from).as_ref().filter(|f| (f.size, f.format) == (size, format)).map(|f| f.texture.clone());
        let from = match there {
            Some(from) => from,
            None => {
                let texture = texture(&self.device, size, format, D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS, "texture for what is to be sharpened")?;
                tracing::info!("sharpening: AMD RCAS at {strength} for {}x{} (format {format}, {})", size[0], size[1], if light { "light" } else { "0 to 1" });
                self.has(Some(From { texture: texture.clone(), size, format }));
                texture
            }
        };
        let bank = {
            let mut banks = lock(&self.banks);
            let free = |b: &Bank| match b {
                Bank::Free => true,
                Bank::Taken => false,
                Bank::Since(when) => through(*when),
            };
            // (Never seen: it would be a card many pictures behind. This one is as the model made it, then.)
            let Some(bank) = banks.iter().position(free) else { return Ok(None) };
            banks[bank] = Bank::Taken;
            bank
        };
        let sharp = Sharp { pass: self, bank, from, light, words: words(strength, size) };
        let at = |n: usize| D3D12_CPU_DESCRIPTOR_HANDLE { ptr: self.cpu + (2 * bank + n) * self.step };
        let read = [format, 4, D3D12_DEFAULT_SHADER_4_COMPONENT_MAPPING, 0, 0, 1, 0, 0, 0, 0];
        // SAFETY: textures that live; places of ours nobody reads now.
        unsafe {
            self.device.CreateShaderResourceView(&sharp.from, Some(&as_desc::<D3D12_SHADER_RESOURCE_VIEW_DESC, 10>(&read)), at(0));
            self.device.CreateUnorderedAccessView(&to.resource, None, Some(&as_desc::<D3D12_UNORDERED_ACCESS_VIEW_DESC, 10>(&write)), at(1));
        }
        Ok(Some(sharp))
    }
}

impl Sharp<'_> {
    /// What the model is to write.
    pub(crate) fn from(&self) -> &ID3D12Resource {
        &self.from
    }

    /// Writes the engine's texture `to`, which it was made for. Both are at home before and after it. The list's state is ours afterwards.
    pub(crate) fn record(&self, list: &ID3D12GraphicsCommandList7, to: &Tex) {
        let pass = self.pass;
        let [across, down] = [self.words[0], self.words[1]].map(|n| n.div_ceil(GROUP));
        turn(list, &[&to.resource], true);
        // SAFETY: an open list; objects of ours that live as long as the program, textures that are kept until the card is through.
        unsafe {
            list.SetDescriptorHeaps(&[Some(pass.heap.clone())]);
            list.SetComputeRootSignature(&pass.signature);
            list.SetPipelineState(&pass.states[usize::from(self.light)]);
            list.SetComputeRoot32BitConstants(0, WORDS as u32, self.words.as_ptr().cast(), 0);
            list.SetComputeRootDescriptorTable(1, D3D12_GPU_DESCRIPTOR_HANDLE { ptr: pass.gpu + (2 * self.bank * pass.step) as u64 });
            list.Dispatch(across, down, 1);
        }
        turn(list, &[&to.resource], false);
    }
}

#[cfg(test)]
mod tests {
    use super::super::testgpu::{Gpu, committed};
    use super::super::textures::Textures;
    use super::*;

    #[test]
    fn the_scale_is_even() {
        // By how much of itself grows what a texel is more than its neighbours. AMD's strongest: 3.
        let more = |s: f32| {
            let [width, height, n, past] = words(s, [3440, 1440]);
            assert_eq!((width, height, f32::from_bits(past)), (3440, 1440, 0.25 * s));
            let taken = 0.75 * f32::from_bits(n);
            taken / (1.0 - taken)
        };
        for s in [0.0, 0.1, 0.3, 0.5, 0.9, 1.0] {
            assert!((more(s) - 3.0 * s).abs() < 1e-5, "{s}: {}", more(s));
        }
        assert_eq!(words(7.0, [1, 1]), words(1.0, [1, 1]));
    }

    /// Texels of these colours, and of 0.25 besides, from one texture to another, by way of the pass.
    fn sharpened(gpu: &Gpu, strength: f32, light: bool, [width, height]: [u32; 2], texel: impl Fn(u32, u32) -> [f32; 3]) -> Vec<[f32; 4]> {
        const FORMAT: u32 = 2;
        let pitch = (16 * width).next_multiple_of(256);
        let pass = Pass::new(&gpu.device).unwrap();
        let textures = Textures::new(&gpu.device).unwrap();
        let to = textures.of(0x100, &[3, 0, 0, 0, width, 0, height, 1 | 1 << 16, FORMAT, 1, 0, 0, 5, 0]).unwrap();
        let sharp = pass.sharp(&to, [width, height], light, strength).unwrap().unwrap();
        let mut bytes = vec![0u8; (pitch * height) as usize];
        for (x, y) in (0..height).flat_map(|y| (0..width).map(move |x| (x, y))) {
            let [red, green, blue] = texel(x, y);
            let all: Vec<u8> = [red, green, blue, 0.25].iter().flat_map(|v: &f32| v.to_le_bytes()).collect();
            bytes[(pitch * y + 16 * x) as usize..][..16].copy_from_slice(&all);
        }
        let [up, down] = [D3D12_HEAP_TYPE_DEFAULT, D3D12_HEAP_TYPE_DEFAULT].map(|kind| committed(&gpu.device, kind, bytes.len() as u64, D3D12_RESOURCE_FLAG_NONE));
        gpu.write_buffer(&up, 0, &bytes);
        let place = |r: &ID3D12Resource, rows: bool| D3D12_TEXTURE_COPY_LOCATION {
            // SAFETY: a borrowed pointer nobody releases.
            pResource: unsafe { std::mem::transmute_copy(r) },
            Type: if rows { D3D12_TEXTURE_COPY_TYPE_PLACED_FOOTPRINT } else { D3D12_TEXTURE_COPY_TYPE_SUBRESOURCE_INDEX },
            Anonymous: if rows {
                let format = windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT(FORMAT as i32);
                let shape = D3D12_SUBRESOURCE_FOOTPRINT { Format: format, Width: width, Height: height, Depth: 1, RowPitch: pitch };
                D3D12_TEXTURE_COPY_LOCATION_0 { PlacedFootprint: D3D12_PLACED_SUBRESOURCE_FOOTPRINT { Offset: 0, Footprint: shape } }
            } else {
                D3D12_TEXTURE_COPY_LOCATION_0 { SubresourceIndex: 0 }
            },
        };
        // SAFETY: copies of all of both textures, inside the buffers; each list runs before the next one and before anything goes.
        unsafe {
            gpu.run(|l| l.CopyTextureRegion(&place(sharp.from(), false), 0, 0, 0, &place(&up, true), None));
            gpu.run(|l| sharp.record(l, &to));
            gpu.run(|l| l.CopyTextureRegion(&place(&down, true), 0, 0, 0, &place(&to.resource, false), None));
        }
        let out = gpu.read_buffer(&down, 0, bytes.len() as u64);
        assert!(gpu.complaints().is_empty(), "{:?}", gpu.complaints());
        let float = |at: usize| f32::from_le_bytes(out[at..at + 4].try_into().unwrap());
        (0..height).flat_map(|y| (0..width).map(move |x| (pitch * y + 16 * x) as usize)).map(|at| [0, 4, 8, 12].map(|c| float(at + c))).collect()
    }

    #[test]
    fn an_edge_is_harder_and_what_is_even_stays() {
        let Some(gpu) = Gpu::get() else { return };
        // (No whole number of groups either way.)
        let size = [70u32, 45];
        for (light, scale) in [(false, 1.0f32), (true, 1.0), (true, 30.0)] {
            // An edge down the middle, over two texels.
            let edge = |x: u32| scale * [0.2, 0.3, 0.5, 0.6][(x.clamp(33, 36) - 33) as usize];
            let at = |all: &[[f32; 4]], x: u32, y: u32| all[(y * size[0] + x) as usize];
            let near = |a: f32, b: f32| (a - b).abs() <= 2e-3 * scale;
            let [some, much] = [0.3, 1.0].map(|s| sharpened(&gpu, s, light, size, |x, _| [edge(x); 3]));
            for (x, y) in (0..size[1]).flat_map(|y| (0..size[0]).map(move |x| (x, y))).filter(|&(x, _)| !(29..=40).contains(&x)) {
                assert!([&some, &much].iter().all(|all| near(at(all, x, y)[0], edge(x))), "{x} {y} ({light}, {scale}): {:?} {:?}", at(&some, x, y), at(&much, x, y));
                assert_eq!(at(&much, x, y)[3], 0.25);
            }
            let step = |all: &[[f32; 4]]| at(all, 35, 20)[0] - at(all, 34, 20)[0];
            assert!(step(&some) > 0.2 * scale && step(&much) > step(&some), "{light} {scale}: {} {}", step(&some), step(&much));
        }
    }

    #[test]
    fn a_thin_line_stays_whole() {
        let Some(gpu) = Gpu::get() else { return };
        // A road at night with a line on it that is not quite level, 2.4 texels wide: its middle is all line everywhere.
        let (size, road, line) = ([96u32, 48], 0.047f32, 0.35f32);
        let picture = |x: u32, y: u32| {
            let (middle, y) = (20.0 + 0.1 * (x as f32 - 8.0), y as f32);
            road + (line - road) * ((y + 1.0).min(middle + 1.2) - y.max(middle - 1.2)).clamp(0.0, 1.0)
        };
        for (scale, strength) in [0.1f32, 1.0, 30.0].into_iter().flat_map(|scale| [(scale, 0.3f32), (scale, 1.0)]) {
            let all = sharpened(&gpu, strength, true, size, |x, y| [scale * picture(x, y); 3]);
            let column = |x: u32| (4..size[1] - 4).map(move |y| (y * size[0] + x) as usize);
            let brightest: Vec<f32> = (8..size[0] - 8).map(|x| column(x).map(|at| all[at][0] / scale).fold(0.0, f32::max)).collect();
            let (least, most) = (brightest.iter().copied().fold(f32::MAX, f32::min), brightest.iter().copied().fold(0.0, f32::max));
            let darkest = (8..size[0] - 8).flat_map(column).map(|at| all[at][0] / scale).fold(f32::MAX, f32::min);
            assert!(least > line && most < 1.08 * least, "{scale} {strength}: beads, from {least} to {most}");
            let past = 1.01 * (1.0 + 0.25 * strength);
            assert!(most < past * line && darkest > road / past, "{scale} {strength}: rims, {darkest} and {most}");
        }
    }

    #[test]
    fn a_colour_stays_what_it_is() {
        let Some(gpu) = Gpu::get() else { return };
        let light_ones = [[0.9f32, 0.3, 0.0], [0.002, 0.0, 0.001], [40.0, 900.0, 3000.0], [0.0; 3]].map(|colour| (true, colour));
        for (light, colour) in [(false, [0.9, 0.3, 0.0])].into_iter().chain(light_ones) {
            let all = sharpened(&gpu, 1.0, light, [24, 16], |_, _| colour);
            let same = |of: &[f32; 4]| of.iter().zip(colour).all(|(a, b)| (a - b).abs() <= 1e-3 * b);
            assert!(all.iter().all(same), "{light} {colour:?}: {:?}", all[0]);
        }
        // Beside a yellow line grey stays grey.
        let line = |x: u32, y: u32| if (y + x / 8) % 9 < 2 { [0.42f32, 0.27, 0.05] } else { [0.05; 3] };
        let all = sharpened(&gpu, 1.0, true, [48, 32], line);
        let mut sharper = 0;
        for (at, of) in all.iter().enumerate() {
            let by: [f32; 3] = std::array::from_fn(|c| of[c] / line(at as u32 % 48, at as u32 / 48)[c]);
            assert!(by.iter().all(|b| (b / by[0] - 1.0).abs() < 2e-3), "{at}: {of:?}");
            sharper += usize::from((by[0] - 1.0).abs() > 0.05);
        }
        assert!(sharper > 48 * 32 / 4, "{sharper}");
        // What is no colour (less than nothing, no number, or without an end) comes out as one.
        for bad in [-1.0f32, f32::NAN, f32::INFINITY] {
            let all = sharpened(&gpu, 1.0, true, [24, 16], |x, y| if (x, y) == (12, 8) { [bad; 3] } else { [0.5; 3] });
            assert!(all.iter().flatten().all(|v| (0.0..=65504.0).contains(v)), "{bad}");
        }
    }

    #[test]
    fn a_texture_that_is_more_than_the_picture_is_left_alone() {
        let Some(gpu) = Gpu::get() else { return };
        let pass = Pass::new(&gpu.device).unwrap();
        let textures = Textures::new(&gpu.device).unwrap();
        let to = textures.of(0x100, &[3, 0, 0, 0, 64, 0, 64, 1 | 1 << 16, 10, 1, 0, 0, 5, 0]).unwrap();
        assert!(pass.sharp(&to, [64, 60], true, 0.5).is_err());
        let first = pass.sharp(&to, [64, 64], true, 0.5).unwrap().unwrap();
        let second = pass.sharp(&to, [64, 64], true, 0.5).unwrap().unwrap();
        assert!(first.from() == second.from() && first.bank != second.bank);
        let held: Vec<_> = (2..BANKS).map(|_| pass.sharp(&to, [64, 64], true, 0.5).unwrap().unwrap()).collect();
        assert!(pass.sharp(&to, [64, 64], true, 0.5).unwrap().is_none(), "no views are left");
        drop(held);
        assert!(pass.sharp(&to, [64, 64], true, 0.5).unwrap().is_some());
        pass.has(None);
        assert!(lock(&pass.from).is_none());
        assert!(gpu.complaints().is_empty());
    }
}
