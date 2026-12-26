//! Our own copies of a frame's depth and motion vectors, and what else is known of it, from the call of the upscaler to the frame's present. For what
//! wants them only there: Skodar's way of DLSS frame generation ([`super::skodar`], whose they were first) and Intel's ([`super::xefg`]).
use std::collections::BTreeMap;
use std::mem::ManuallyDrop;
use std::sync::{Mutex, PoisonError};

use windows::Win32::Graphics::Direct3D12::*;

use super::Scene;
use super::camera::Camera;

/// The state the copies of depth and motion vectors are in once the command list has written them (non-pixel shader resource).
pub(super) const INPUT_STATE: D3D12_RESOURCE_STATES = D3D12_RESOURCE_STATES(0x40);
/// Copy sets in the ring: enough for the frames in flight, with headroom.
const COPIES: usize = 4;

struct CopyPair {
    depth: ID3D12Resource,
    vectors: ID3D12Resource,
    state: D3D12_RESOURCE_STATES,
}

struct Ring {
    key: (u64, u32, u32, u64, u32, u32),
    pairs: Vec<CopyPair>,
    next: usize,
}

static RING: Mutex<Option<Ring>> = Mutex::new(None);
/// The previous ring, kept alive until the card is surely done with its copies.
static OLD_RING: Mutex<Option<Ring>> = Mutex::new(None);

/// A frame's copies and the numbers with which its constants are made at the present.
pub(super) struct Placed {
    pub(super) depth: ID3D12Resource,
    pub(super) vectors: ID3D12Resource,
    pub(super) render: [u32; 2],
    pub(super) vectors_size: [u32; 2],
    pub(super) vectors_scale: [f32; 2],
    pub(super) jitter: [f32; 2],
    pub(super) reset: bool,
    pub(super) planes: [f32; 2],
    pub(super) fov: f32,
    pub(super) depth_inverted: bool,
    pub(super) vectors_jittered: bool,
    /// The engine's camera, if it is known.
    pub(super) camera: Option<Camera>,
}

static SCENES: Mutex<BTreeMap<u64, Placed>> = Mutex::new(BTreeMap::new());

fn make_resource(device: &ID3D12Device, desc: &D3D12_RESOURCE_DESC) -> Result<ID3D12Resource, String> {
    let heap = D3D12_HEAP_PROPERTIES { Type: D3D12_HEAP_TYPE_DEFAULT, ..Default::default() };
    let copy = D3D12_RESOURCE_DESC {
        Dimension: D3D12_RESOURCE_DIMENSION_TEXTURE2D,
        Alignment: 0,
        Width: desc.Width,
        Height: desc.Height,
        DepthOrArraySize: 1,
        MipLevels: 1,
        Format: desc.Format,
        SampleDesc: windows::Win32::Graphics::Dxgi::Common::DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
        Layout: D3D12_TEXTURE_LAYOUT_UNKNOWN,
        Flags: D3D12_RESOURCE_FLAG_NONE,
    };
    let mut out: Option<ID3D12Resource> = None;
    // SAFETY: a plain default-heap texture of the given description.
    unsafe { device.CreateCommittedResource(&heap, D3D12_HEAP_FLAG_NONE, &copy, D3D12_RESOURCE_STATE_COMMON, None, &mut out) }
        .map_err(|e| format!("a copy texture: {e}"))?;
    let out = out.ok_or("no memory for a copy texture")?;
    // (Frame generation reads them in each frame: they count as what is drawn to.)
    crate::render::card::stays_by(device, &out, D3D12_RESOURCE_FLAG_ALLOW_RENDER_TARGET);
    Ok(out)
}

fn make_ring(device: &ID3D12Device, depth: &D3D12_RESOURCE_DESC, motion: &D3D12_RESOURCE_DESC) -> Result<Ring, String> {
    let mut pairs = Vec::with_capacity(COPIES);
    for _ in 0..COPIES {
        pairs.push(CopyPair {
            depth: make_resource(device, depth)?,
            vectors: make_resource(device, motion)?,
            state: D3D12_RESOURCE_STATE_COMMON,
        });
    }
    Ok(Ring {
        key: (depth.Width, depth.Height, depth.Format.0 as u32, motion.Width, motion.Height, motion.Format.0 as u32),
        pairs,
        next: 0,
    })
}

fn transition(resource: &ID3D12Resource, before: D3D12_RESOURCE_STATES, after: D3D12_RESOURCE_STATES) -> D3D12_RESOURCE_BARRIER {
    D3D12_RESOURCE_BARRIER {
        Type: D3D12_RESOURCE_BARRIER_TYPE_TRANSITION,
        Flags: D3D12_RESOURCE_BARRIER_FLAG_NONE,
        Anonymous: D3D12_RESOURCE_BARRIER_0 {
            Transition: ManuallyDrop::new(D3D12_RESOURCE_TRANSITION_BARRIER {
                // SAFETY: a borrowed pointer, which the barrier never gives back.
                pResource: unsafe { std::mem::transmute_copy(resource) },
                Subresource: D3D12_RESOURCE_BARRIER_ALL_SUBRESOURCES,
                StateBefore: before,
                StateAfter: after,
            }),
        },
    }
}

fn location(r: &ID3D12Resource) -> D3D12_TEXTURE_COPY_LOCATION {
    D3D12_TEXTURE_COPY_LOCATION {
        // SAFETY: a borrowed pointer, which the copy description never gives back; the resource lives through the list's run.
        pResource: unsafe { std::mem::transmute_copy(r) },
        Type: D3D12_TEXTURE_COPY_TYPE_SUBRESOURCE_INDEX,
        Anonymous: D3D12_TEXTURE_COPY_LOCATION_0 { SubresourceIndex: 0 },
    }
}

/// Copies the depth and motion vectors of frame `n` in `list`, for its present ([`of`]).
pub(super) fn keep(device: &ID3D12Device, n: u64, list: &ID3D12GraphicsCommandList7, depth: &ID3D12Resource, motion: &ID3D12Resource, scene: &Scene, camera: Option<Camera>) -> Result<(), String> {
    // SAFETY: descriptions of live textures.
    let (depth_desc, motion_desc) = unsafe { (depth.GetDesc(), motion.GetDesc()) };
    if depth_desc.Width == 0 || depth_desc.Height == 0 || motion_desc.Width == 0 || motion_desc.Height == 0 {
        return Err("a texture without a size".into());
    }
    let key = (depth_desc.Width, depth_desc.Height, depth_desc.Format.0 as u32, motion_desc.Width, motion_desc.Height, motion_desc.Format.0 as u32);
    let mut ring_guard = RING.lock().unwrap_or_else(PoisonError::into_inner);
    if ring_guard.as_ref().is_none_or(|ring| ring.key != key || ring.pairs.len() != COPIES) {
        let ring = make_ring(device, &depth_desc, &motion_desc)?;
        if let Some(old) = ring_guard.replace(ring) {
            *OLD_RING.lock().unwrap_or_else(PoisonError::into_inner) = Some(old);
        }
    }
    let ring = ring_guard.as_mut().ok_or("there are no copies")?;
    let idx = ring.next % ring.pairs.len();
    ring.next = (idx + 1) % ring.pairs.len();
    let pair = &mut ring.pairs[idx];
    let before = pair.state;
    let barriers = [
        transition(depth, D3D12_RESOURCE_STATE_COMMON, D3D12_RESOURCE_STATE_COPY_SOURCE),
        transition(motion, D3D12_RESOURCE_STATE_COMMON, D3D12_RESOURCE_STATE_COPY_SOURCE),
        transition(&pair.depth, before, D3D12_RESOURCE_STATE_COPY_DEST),
        transition(&pair.vectors, before, D3D12_RESOURCE_STATE_COPY_DEST),
    ];
    // SAFETY: an open list, and resources that live until it has run.
    unsafe {
        list.ResourceBarrier(&barriers);
        let (to, from) = (location(&pair.depth), location(depth));
        list.CopyTextureRegion(&to, 0, 0, 0, &from, None);
        let (to, from) = (location(&pair.vectors), location(motion));
        list.CopyTextureRegion(&to, 0, 0, 0, &from, None);
        list.ResourceBarrier(&[
            transition(depth, D3D12_RESOURCE_STATE_COPY_SOURCE, D3D12_RESOURCE_STATE_COMMON),
            transition(motion, D3D12_RESOURCE_STATE_COPY_SOURCE, D3D12_RESOURCE_STATE_COMMON),
            transition(&pair.depth, D3D12_RESOURCE_STATE_COPY_DEST, INPUT_STATE),
            transition(&pair.vectors, D3D12_RESOURCE_STATE_COPY_DEST, INPUT_STATE),
        ]);
    }
    pair.state = INPUT_STATE;
    let placed = Placed {
        depth: pair.depth.clone(),
        vectors: pair.vectors.clone(),
        render: scene.drawn,
        vectors_size: [motion_desc.Width as u32, motion_desc.Height as u32],
        vectors_scale: scene.motion_scale,
        jitter: scene.jitter,
        reset: scene.reset,
        planes: scene.planes,
        fov: scene.angle,
        depth_inverted: scene.depth_inverted,
        vectors_jittered: scene.motion_jittered,
        camera,
    };
    {
        let mut scenes = SCENES.lock().unwrap_or_else(PoisonError::into_inner);
        scenes.insert(n, placed);
        while scenes.len() > 16 {
            scenes.pop_first();
        }
    }
    Ok(())
}

/// What was kept of frame `number`, which is presented now (`described`: something was). Whatever was kept of those before it goes.
pub(super) fn of(number: u64, described: bool) -> Option<Placed> {
    let mut scenes = SCENES.lock().unwrap_or_else(PoisonError::into_inner);
    let scene = if described { scenes.remove(&number) } else { None };
    scenes.retain(|&at, _| at >= number);
    scene
}

/// Whether a frame's numbers are any, and its sizes lie within its copies.
pub(super) fn fit(jitter: [f32; 2], vectors_scale: [f32; 2], planes: [f32; 2], sizes: [[u32; 2]; 2], copies: [(u64, u32); 2]) -> bool {
    let finite = jitter.iter().chain(&vectors_scale).all(|v| v.is_finite());
    let planes = !planes.iter().any(|p| p.is_nan()) && planes[0].min(planes[1]).is_finite();
    let sizes = sizes
        .into_iter()
        .zip(copies)
        .all(|(size, (width, height))| !size.contains(&0) && u64::from(size[0]) <= width && size[1] <= height);
    finite && planes && sizes
}

/// The sizes of a frame's copies, as [`fit`] wants them.
pub(super) fn sizes(f: &Placed) -> [(u64, u32); 2] {
    [&f.depth, &f.vectors].map(|t| {
        // SAFETY: the description of a live texture.
        let desc = unsafe { t.GetDesc() };
        (desc.Width, desc.Height)
    })
}
