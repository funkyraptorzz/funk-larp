//! The title's alias pool on the host: its resources' host copies share
//! memory where the title has them share physical pages.
//!
//! The title's render targets, the other textures its passes write and its
//! pass-lifetime buffers lie in one reservation, the alias pool, whose
//! address pages show few physical pages: resources whose passes do not
//! overlap are given the same pages.
//! A drive as a Series S had 1,739 MiB of addresses over 360 MiB of pages.
//! A host copy of memory of its own for each resource holds what the
//! addresses come to, not what the pages do: 1,072 MiB for the 530
//! resources used in one run, 1,645 for all 644.
//!
//! Here the pool's resources are placed in one heap, and two of them
//! overlap in it only if the title has them share a physical page, and by
//! no more than the bytes they share there (`allowances`). That
//! restriction is what makes the title's own records enough: the title
//! takes a resource into use by a barrier from the undefined layout, with
//! the discard flag or a clear behind it for a texture, and at that barrier
//! puts every resource that shares a page with it back to undefined
//! (`crate::barriers` passes them unchanged), which is what D3D12 asks of
//! resources that share memory. Two resources the title does not have
//! share get no such barriers between them, however far apart their passes
//! are, so they never overlap here. The title's pages cannot be followed
//! page by page: it gives a resource pages that are not next to each
//! other, and a placed resource is one range of its heap. So the layer
//! packs them itself under the restriction, which came to 387 MiB for
//! those 530 resources and 476 for the 644.
//!
//! **The members** are the title's objects at addresses in the pool
//! ([`member`], at `crate::resource` `create_at_address`; [`gone`] at their
//! end). The title places the pool and creates every object of it before
//! any is used, at start-up and again at a frame reset, where it frees the
//! reservation and takes a new one.
//!
//! **The layout** of a reservation is made at the first host copy asked
//! for in it ([`texture`], [`buffer`]): each member's size and alignment
//! from the device, the physical pages under it from `larp_hle`
//! (`crate::regions::pool_pages`), the members packed largest first at the
//! lowest offset where they overlap everything placed by no more than the
//! bytes they share with it on the console, and a heap of what that comes to. A host whose heaps hold one kind
//! of resource gets a heap for targets, one for other textures and one for
//! buffers. A member made after the layout, or whose description is not
//! the one laid out, gets memory of its own as before (counted).
//!
//! A placed resource holds its heap (private data), so a layout whose
//! reservation the title freed is dropped here and its heap goes with the
//! last resource in it.
//!
//! Sharing is for a card that has no room for a host copy each
//! (`crate::cardmem::share_pool`); with room, nothing here is used.
//!
//! Lock order: [`STATE`] is taken under a texture's own lock
//! (`crate::resource` `hosted`); a buffer's copy asks for its place with no
//! lock of `crate::shadow`'s held. Under it only the reservations' lock
//! (`crate::regions`) is taken, and `larp_hle`'s table of pages is
//! asked without waiting for it. A place is fixed per member and nothing
//! is reserved by asking: a copy made and let go unused (another thread's
//! was stored first) leaves nothing behind.

use std::collections::{BTreeMap, HashMap};
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};

use windows::Win32::Graphics::Direct3D12::{
    D3D12_FEATURE_D3D12_OPTIONS, D3D12_FEATURE_DATA_D3D12_OPTIONS, D3D12_HEAP_DESC, D3D12_HEAP_FLAG_ALLOW_ONLY_BUFFERS,
    D3D12_HEAP_FLAG_ALLOW_ONLY_NON_RT_DS_TEXTURES, D3D12_HEAP_FLAG_ALLOW_ONLY_RT_DS_TEXTURES, D3D12_HEAP_FLAG_NONE,
    D3D12_HEAP_FLAGS, D3D12_HEAP_PROPERTIES, D3D12_HEAP_TYPE_DEFAULT, D3D12_RESOURCE_DESC, D3D12_RESOURCE_DIMENSION_BUFFER,
    D3D12_RESOURCE_DIMENSION_TEXTURE2D, D3D12_RESOURCE_FLAG_ALLOW_DEPTH_STENCIL, D3D12_RESOURCE_FLAG_ALLOW_RENDER_TARGET,
    D3D12_RESOURCE_HEAP_TIER_2, ID3D12Heap, ID3D12Resource,
};
use windows::Win32::Graphics::Dxgi::Common::{
    DXGI_FORMAT_R8G8B8A8_TYPELESS, DXGI_FORMAT_R8G8B8A8_UNORM, DXGI_FORMAT_R8G8B8A8_UNORM_SRGB,
};

const PAGE: usize = 64 << 10;

/// A title object at an address of the pool.
struct Member {
    /// The object (several may be made at one address; the last is the
    /// member).
    object: usize,
    /// The end of its title memory.
    end: usize,
    /// Its host copy's description (a buffer's: its bytes on 64 KiB), and
    /// the formats a texture's host copy is made castable to
    /// (`crate::formatviews::casts_for`).
    desc: D3D12_RESOURCE_DESC,
    casts: Box<[u32]>,
}

/// Where a member's host copy lies.
struct Place {
    heap: usize,
    offset: u64,
    desc: D3D12_RESOURCE_DESC,
}

/// A reservation's layout.
struct Layout {
    range: (usize, usize),
    /// Which placement of the pool it is of
    /// (`crate::regions::pool_placements`).
    placement: u64,
    heaps: Vec<ID3D12Heap>,
    places: HashMap<usize, Place>,
}

#[derive(Default)]
struct State {
    /// By address.
    members: BTreeMap<usize, Member>,
    layouts: Vec<Layout>,
    /// Reservations (with their placement) no heap could be made for: not
    /// tried again.
    refused: Vec<(usize, usize, u64)>,
}
// SAFETY: D3D12 objects are free-threaded.
unsafe impl Send for State {}

static STATE: Mutex<Option<State>> = Mutex::new(None);

fn state() -> std::sync::MutexGuard<'static, Option<State>> {
    STATE.lock().unwrap_or_else(|e| e.into_inner())
}

// Since the start.
const LAID_OUT: usize = 0;
const PLACED_TEXTURES: usize = 1;
const PLACED_BUFFERS: usize = 2;
/// A host copy asked for at a pool address that the layout does not have
/// (made after it), and one whose description is not the one laid out.
const LATE: usize = 3;
const UNLIKE: usize = 4;
/// The pages could not be asked without waiting; a heap was refused; a
/// placement was refused (the caller then makes the copy on its own).
const BUSY: usize = 5;
const NO_HEAP: usize = 6;
const REFUSED: usize = 7;
/// Heap bytes the layouts took less than largest-first alone would have
/// ([`pack_alias_heaps`]).
const PACK_SAVED: usize = 8;
const COUNTS: usize = 9;
static COUNT: [AtomicU64; COUNTS] = [const { AtomicU64::new(0) }; COUNTS];
/// Of the layout made last: members, the bytes of a host copy each, the
/// heaps' bytes.
static LAST: [AtomicU64; 3] = [const { AtomicU64::new(0) }; 3];

/// The title made `object`, of host description `desc`, at `[address,
/// end)` (a buffer's: its bytes on 64 KiB): a member, if the address is in
/// the pool.
/// `casts`: the formats a texture's host copy is made castable to.
pub(crate) fn member(object: usize, address: usize, end: usize, desc: D3D12_RESOURCE_DESC, casts: Box<[u32]>) {
    if crate::regions::pool_range_of(address).is_none() {
        return;
    }
    state().get_or_insert_with(State::default).members.insert(address, Member { object, end, desc, casts });
}

/// `object` at `address` ended.
pub(crate) fn gone(object: usize, address: usize) {
    let mut g = state();
    let Some(s) = g.as_mut() else { return };
    if s.members.get(&address).is_some_and(|m| m.object == object) {
        s.members.remove(&address);
    }
}

/// Whether `desc` matches one of the title's opaque deferred G-buffer guide targets
/// (slots 0..=2: diffuse albedo, normals+smoothness, specular albedo).
fn is_rr_guide_target(desc: &D3D12_RESOURCE_DESC) -> bool {
    desc.Dimension == D3D12_RESOURCE_DIMENSION_TEXTURE2D
        && desc.Flags.contains(D3D12_RESOURCE_FLAG_ALLOW_RENDER_TARGET)
        && !desc.Flags.contains(D3D12_RESOURCE_FLAG_ALLOW_DEPTH_STENCIL)
        && desc.MipLevels <= 1
        && desc.DepthOrArraySize == 1
        && desc.SampleDesc.Count <= 1
        && desc.Width >= 512
        && desc.Height >= 288
        && matches!(
            desc.Format,
            DXGI_FORMAT_R8G8B8A8_TYPELESS
                | DXGI_FORMAT_R8G8B8A8_UNORM
                | DXGI_FORMAT_R8G8B8A8_UNORM_SRGB
        )
}

/// Where the host copy of the texture at `address`, of host description
/// `desc`, is placed: the heap and the offset. `None`: it is made with
/// memory of its own.
pub(crate) fn texture(address: usize, desc: &D3D12_RESOURCE_DESC) -> Option<(ID3D12Heap, u64)> {
    if crate::dlss::rr_available() && is_rr_guide_target(desc) {
        return None;
    }
    let found = place(address, desc);
    if found.is_some() {
        COUNT[PLACED_TEXTURES].fetch_add(1, Relaxed);
    }
    found
}

/// As [`texture`], for the host copy of the buffer at `address` of `size`
/// bytes (on 64 KiB).
pub(crate) fn buffer(address: usize, size: u64) -> Option<(ID3D12Heap, u64)> {
    let found = place(address, &buffer_desc(size));
    if found.is_some() {
        COUNT[PLACED_BUFFERS].fetch_add(1, Relaxed);
    }
    found
}

/// A placement the host refused: the caller made the copy on its own.
pub(crate) fn refused() {
    COUNT[REFUSED].fetch_add(1, Relaxed);
}

/// `resource`, placed in `heap`, holds it until the host destroys it.
/// `false` where it cannot be made to (said once): the caller lets the
/// resource go and makes the copy on its own.
pub(crate) fn hold(resource: &ID3D12Resource, heap: &ID3D12Heap) -> bool {
    // SAFETY: a plain call on a live object; the host takes a reference of
    // its own to the heap and releases it when it destroys the resource.
    match unsafe { resource.SetPrivateDataInterface(&KEY, heap) } {
        Ok(()) => true,
        Err(e) => {
            static SAID: std::sync::Once = std::sync::Once::new();
            SAID.call_once(|| tracing::warn!(error = %e, "alias pool: a resource placed in its heap could not be made to hold the heap: made on its own (said once)"));
            false
        }
    }
}

/// The private data a resource placed in the pool's heap holds the heap by ([`hold`]).
// {8E0B2F64-6C1D-4E57-9A33-51D0C7A4E2B9}
const KEY: windows::core::GUID = windows::core::GUID::from_u128(0x8e0b2f64_6c1d_4e57_9a33_51d0c7a4e2b9);

/// Whether `resource` was placed in the pool's heap ([`hold`]): memory it may
/// share with other members.
pub(crate) fn in_heap(resource: &ID3D12Resource) -> bool {
    let mut size = 0u32;
    // SAFETY: a size query on a live object; no data is written.
    unsafe { resource.GetPrivateData(&KEY, &mut size, None) }.is_ok() && size > 0
}

/// The description of a host buffer of `size` bytes, as
/// `Host::uav_buffer_from` makes it.
pub(crate) fn buffer_desc(size: u64) -> D3D12_RESOURCE_DESC {
    use windows::Win32::Graphics::Direct3D12::{D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS, D3D12_TEXTURE_LAYOUT_ROW_MAJOR};
    use windows::Win32::Graphics::Dxgi::Common::DXGI_SAMPLE_DESC;
    D3D12_RESOURCE_DESC {
        Dimension: D3D12_RESOURCE_DIMENSION_BUFFER,
        Width: size.max(1),
        Height: 1,
        DepthOrArraySize: 1,
        MipLevels: 1,
        SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
        Layout: D3D12_TEXTURE_LAYOUT_ROW_MAJOR,
        Flags: D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS,
        ..Default::default()
    }
}

fn same(a: &D3D12_RESOURCE_DESC, b: &D3D12_RESOURCE_DESC) -> bool {
    (a.Dimension, a.Width, a.Height, a.DepthOrArraySize, a.MipLevels, a.Format, a.SampleDesc.Count, a.SampleDesc.Quality, a.Flags)
        == (b.Dimension, b.Width, b.Height, b.DepthOrArraySize, b.MipLevels, b.Format, b.SampleDesc.Count, b.SampleDesc.Quality, b.Flags)
}

fn place(address: usize, desc: &D3D12_RESOURCE_DESC) -> Option<(ID3D12Heap, u64)> {
    let range = crate::regions::pool_range_of(address)?;
    if !crate::cardmem::share_pool() {
        return None;
    }
    let placement = crate::regions::pool_placements();
    let mut g = state();
    let s = g.as_mut()?;
    if !s.layouts.iter().any(|l| l.range == range && l.placement == placement) {
        // The layouts of placements before this one go, and of reservations
        // the title freed: their heaps stay with what is still placed in
        // them.
        let live = crate::regions::pool_ranges();
        s.layouts.retain(|l| l.placement == placement && live.contains(&l.range));
        s.refused.retain(|r| r.2 == placement && live.contains(&(r.0, r.1)));
        if s.refused.contains(&(range.0, range.1, placement)) {
            return None;
        }
        match lay_out(&s.members, range, placement) {
            Ok(layout) => s.layouts.push(layout),
            Err(Why::Busy) => {
                COUNT[BUSY].fetch_add(1, Relaxed);
                return None;
            }
            Err(Why::NoHeap) => {
                COUNT[NO_HEAP].fetch_add(1, Relaxed);
                s.refused.push((range.0, range.1, placement));
                return None;
            }
        }
    }
    let layout = s.layouts.iter().find(|l| l.range == range && l.placement == placement)?;
    let Some(place) = layout.places.get(&address) else {
        COUNT[LATE].fetch_add(1, Relaxed);
        return None;
    };
    if !same(&place.desc, desc) {
        COUNT[UNLIKE].fetch_add(1, Relaxed);
        return None;
    }
    Some((layout.heaps[place.heap].clone(), place.offset))
}

enum Why {
    Busy,
    NoHeap,
}

/// Which heap a resource of `desc` goes in on a host whose heaps hold one
/// kind: targets, other textures, buffers.
fn kind(desc: &D3D12_RESOURCE_DESC) -> usize {
    if desc.Dimension == D3D12_RESOURCE_DIMENSION_BUFFER {
        2
    } else if (desc.Flags & (D3D12_RESOURCE_FLAG_ALLOW_RENDER_TARGET | D3D12_RESOURCE_FLAG_ALLOW_DEPTH_STENCIL)).0 != 0 {
        0
    } else {
        1
    }
}

/// Common console bytes per pair of members across shared physical pages.
fn common_bytes_matrix<'a>(by_page: impl Iterator<Item = &'a Vec<(usize, usize, usize)>>, n: usize) -> Vec<Vec<u64>> {
    let mut common = vec![vec![0u64; n]; n];
    for there in by_page {
        for &(i, from_i, to_i) in there {
            for &(j, from_j, to_j) in there {
                if i != j && from_i < to_j && from_j < to_i {
                    common[i][j] += (to_i.min(to_j) - from_i.max(from_j)) as u64;
                }
            }
        }
    }
    common
}

/// Quick format/dimension/flag check for the shoreline RGBA32F UAV and
/// R11G11B10_FLOAT RT+UAV pair (PR #443, rison1337; issues #295 / #322).
fn is_shoreline_float_pair(a: &D3D12_RESOURCE_DESC, b: &D3D12_RESOURCE_DESC) -> bool {
    use windows::Win32::Graphics::Direct3D12::{
        D3D12_RESOURCE_DIMENSION_TEXTURE2D, D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS,
    };
    use windows::Win32::Graphics::Dxgi::Common::{
        DXGI_FORMAT_R11G11B10_FLOAT, DXGI_FORMAT_R32G32B32A32_FLOAT,
    };
    let (storage, target) = match (a.Format, b.Format) {
        (DXGI_FORMAT_R32G32B32A32_FLOAT, DXGI_FORMAT_R11G11B10_FLOAT) => (a, b),
        (DXGI_FORMAT_R11G11B10_FLOAT, DXGI_FORMAT_R32G32B32A32_FLOAT) => (b, a),
        _ => return false,
    };
    storage.Dimension == D3D12_RESOURCE_DIMENSION_TEXTURE2D
        && target.Dimension == D3D12_RESOURCE_DIMENSION_TEXTURE2D
        && storage.Flags == D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS
        && target.Flags == (D3D12_RESOURCE_FLAG_ALLOW_RENDER_TARGET | D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS)
}

/// The shoreline pass writes an RGBA32F UAV and later samples it, while a
/// packed-float render target aliases part of it on the console. On D3D12
/// those textures have opaque native layouts: even matching the guest byte
/// overlap left a blue fringe along shorelines (PR #443 / issues #295, #322).
fn incompatible_float_alias(
    (a, bytes_a): (&D3D12_RESOURCE_DESC, u64),
    (b, bytes_b): (&D3D12_RESOURCE_DESC, u64),
    common: u64,
) -> bool {
    if common >= bytes_a && common >= bytes_b {
        return false;
    }
    is_shoreline_float_pair(a, b)
}

fn allowances_from_common(common: &[Vec<u64>], sizes: &[(u64, u64)]) -> Vec<Vec<u64>> {
    let n = sizes.len();
    let scaled = |bytes: u64, k: usize| (u128::from(bytes) * u128::from(sizes[k].0) / u128::from(sizes[k].1.max(1))) as u64;
    (0..n).map(|i| (0..n).map(|j| scaled(common[i][j], i).min(scaled(common[i][j], j))).collect()).collect()
}

/// How far the host copies of two members may overlap, in bytes (`[i][j]`):
/// the bytes the two have in common on the console (where their byte
/// ranges of one physical page meet, summed over the pages; `by_page` lists
/// each page's members as `(member, from, to)` in the page), scaled to each
/// one's host copy (`sizes`: host bytes, title bytes), the smaller of the
/// two. Where the console leaves part of a member's memory to it, what it
/// held there is still there at its next use and the title may read it,
/// whatever its barriers say: overlapping them anywhere they share a page,
/// as before, gave coloured outlines along edges on cards that share the
/// pool (larpcity/larp#1816; the limit is hasmangreg's, from that issue).
/// Two with no bytes in common may not overlap at all.
#[cfg(test)]
fn allowances<'a>(by_page: impl Iterator<Item = &'a Vec<(usize, usize, usize)>>, sizes: &[(u64, u64)]) -> Vec<Vec<u64>> {
    let common = common_bytes_matrix(by_page, sizes.len());
    allowances_from_common(&common, sizes)
}

/// Whether one placed at `[at, end)` may lie with one at `[from, to)` that
/// it may overlap by `allow` bytes ([`allowances`]).
fn may_overlap(from: u64, to: u64, at: u64, end: u64, allow: u64) -> bool {
    to.min(end).saturating_sub(from.max(at)) <= allow
}

/// The layout of reservation `range`, the pool's `placement`th, for
/// `members` (module comment).
fn lay_out(members: &BTreeMap<usize, Member>, range: (usize, usize), placement: u64) -> Result<Layout, Why> {
    let host = crate::host::host().ok_or(Why::NoHeap)?;
    let pages = crate::regions::pool_pages(range.0, range.1).ok_or(Why::Busy)?;
    // (The pages come in address order.)
    let under = |from: usize, to: usize| {
        let first = pages.partition_point(|p| p.0 < from & !(PAGE - 1));
        pages[first..].iter().take_while(move |p| p.0 < to).copied()
    };
    struct One {
        address: usize,
        desc: D3D12_RESOURCE_DESC,
        size: u64,
        alignment: u64,
        heap: usize,
        /// Its bytes of title memory.
        title: u64,
    }
    let mut options = D3D12_FEATURE_DATA_D3D12_OPTIONS::default();
    // SAFETY: a plain query into a structure of the size given.
    let one_heap = unsafe {
        host.device.CheckFeatureSupport(
            D3D12_FEATURE_D3D12_OPTIONS,
            (&raw mut options).cast(),
            size_of::<D3D12_FEATURE_DATA_D3D12_OPTIONS>() as u32,
        )
    }
    .is_ok()
        && options.ResourceHeapTier.0 >= D3D12_RESOURCE_HEAP_TIER_2.0;
    let mut ones: Vec<One> = Vec::new();
    // Each physical page: the members with memory in it, with the bytes of
    // the page each has (from, to).
    let mut by_page: HashMap<[usize; 2], Vec<(usize, usize, usize)>> = HashMap::new();
    for (&address, m) in members.range(range.0..range.1) {
        // One the title gave no pages has no memory of the pool's.
        let mut any = false;
        for (at, page) in under(address, m.end) {
            let from = address.max(at) - at;
            let to = m.end.min(at + PAGE) - at;
            by_page.entry(page).or_default().push((ones.len(), from, to));
            any = true;
        }
        if !any {
            continue;
        }
        let (size, alignment) = if m.desc.Dimension == D3D12_RESOURCE_DIMENSION_BUFFER {
            (m.desc.Width.next_multiple_of(PAGE as u64), PAGE as u64)
        } else {
            // SAFETY: a plain query on a live device.
            let info = unsafe { host.device.GetResourceAllocationInfo(0, &[m.desc]) };
            if info.SizeInBytes == u64::MAX || info.Alignment == 0 {
                by_page.values_mut().for_each(|v| v.retain(|&(i, ..)| i != ones.len()));
                continue;
            }
            // What it takes made castable, where the host says: no less
            // than that.
            let castable = castable_info(host, &m.desc, &m.casts);
            (
                info.SizeInBytes.max(castable.map_or(0, |c| c.0)),
                info.Alignment.max(castable.map_or(0, |c| c.1)).max(PAGE as u64),
            )
        };
        ones.push(One {
            address,
            desc: m.desc,
            size,
            alignment,
            heap: if one_heap { 0 } else { kind(&m.desc) },
            title: (m.end - address) as u64,
        });
    }
    let sizes: Vec<(u64, u64)> = ones.iter().map(|o| (o.size, o.title)).collect();
    let common = common_bytes_matrix(by_page.values(), ones.len());
    let mut allow = allowances_from_common(&common, &sizes);
    // PR #443: keep partially-overlapping shoreline RGBA32F UAV and
    // R11G11B10_FLOAT RT+UAV textures disjoint on D3D12.
    for i in 0..ones.len() {
        for j in (i + 1)..ones.len() {
            if allow[i][j] > 0
                && incompatible_float_alias((&ones[i].desc, ones[i].title), (&ones[j].desc, ones[j].title), common[i][j])
            {
                allow[i][j] = 0;
                allow[j][i] = 0;
            }
        }
    }
    // Clancy `ALIAS_OWN` / `ALIAS_SHARE_MIN`: the water's scene-colour copy
    // (R11G11B10) with memory of its own, and on cards of 10 GiB or more
    // pairs overlapping only where the title shares all of the smaller
    // one's bytes ([`pair_may_share`]).
    let min = share_min();
    let mut kept_apart = 0u32;
    for i in 0..ones.len() {
        for j in (i + 1)..ones.len() {
            if allow[i][j] > 0
                && !pair_may_share(
                    common[i][j],
                    (ones[i].title, own_format(ones[i].desc.Format.0)),
                    (ones[j].title, own_format(ones[j].desc.Format.0)),
                    min,
                )
            {
                allow[i][j] = 0;
                allow[j][i] = 0;
                kept_apart += 1;
            }
        }
    }
    if kept_apart > 0 {
        tracing::debug!(kept_apart, share_min = min, "alias pool: pairs kept apart (LARP_ALIAS_OWN / LARP_ALIAS_SHARE_MIN)");
    }
    // Each at an offset where it overlaps everything placed by no more than
    // the two may ([`allowances`]): the smallest of a few orders
    // ([`pack_alias_heaps`]).
    let heaps_n = if one_heap { 1 } else { 3 };
    let items: Vec<PackItem> =
        ones.iter().map(|o| PackItem { size: o.size, alignment: o.alignment, heap: o.heap, key: o.address }).collect();
    let (_, placed, greedy_held) = pack_alias_heaps(&items, &allow, heaps_n);
    let flags: [D3D12_HEAP_FLAGS; 3] = if one_heap {
        [D3D12_HEAP_FLAG_NONE; 3]
    } else {
        [D3D12_HEAP_FLAG_ALLOW_ONLY_RT_DS_TEXTURES, D3D12_HEAP_FLAG_ALLOW_ONLY_NON_RT_DS_TEXTURES, D3D12_HEAP_FLAG_ALLOW_ONLY_BUFFERS]
    };
    let mut heaps: Vec<ID3D12Heap> = Vec::new();
    let mut held = 0u64;
    let (chunks, locations) = split_heaps(placed, &items);
    for (n, (class, there)) in chunks.iter().enumerate() {
        let (size, alignment) = heap_extent(there, &items);
        let desc = D3D12_HEAP_DESC {
            SizeInBytes: size,
            Properties: D3D12_HEAP_PROPERTIES { Type: D3D12_HEAP_TYPE_DEFAULT, ..Default::default() },
            Alignment: alignment,
            Flags: flags[*class],
        };
        let mut heap: Option<ID3D12Heap> = None;
        // SAFETY: plain creation.
        let made = unsafe { host.device.CreateHeap(&desc, &mut heap) };
        let Some(heap) = made.as_ref().ok().and(heap) else {
            tracing::warn!(
                error = ?made.err(),
                bytes = desc.SizeInBytes,
                "alias pool: no heap for its host copies: each gets memory of its own"
            );
            return Err(Why::NoHeap);
        };
        crate::hostmem::heap(crate::hostmem::Pool::AliasPool, &heap);
        crate::host::name(&heap, || format!("the alias pool {:#x}+{:#x}, heap {n}", range.0, range.1 - range.0));
        held += desc.SizeInBytes;
        heaps.push(heap);
    }
    let own: u64 = ones.iter().map(|o| o.size).sum();
    COUNT[LAID_OUT].fetch_add(1, Relaxed);
    LAST[0].store(ones.len() as u64, Relaxed);
    LAST[1].store(own, Relaxed);
    LAST[2].store(held, Relaxed);
    COUNT[PACK_SAVED].fetch_add(greedy_held.saturating_sub(held), Relaxed);
    tracing::debug!(
        "alias pool: {:#x}+{:#x} laid out on the host: {} members of {} with pages under them, {} MB with memory of its \
         own each, {} MB in {} heap(s) (largest-first alone: {} MB), members overlapping only where the title has them \
         share a page",
        range.0,
        range.1 - range.0,
        ones.len(),
        members.range(range.0..range.1).count(),
        own >> 20,
        held >> 20,
        heaps.len(),
        greedy_held >> 20,
    );
    let places = ones
        .iter()
        .enumerate()
        .map(|(i, o)| (o.address, Place { heap: locations[i].0, offset: locations[i].1, desc: o.desc }))
        .collect();
    Ok(Layout { range, placement, heaps, places })
}

/// Whether two members of the pool with `common` bytes in common on the
/// console (and `(title bytes, own format)` each) may still overlap on the
/// host as far as [`allowances`] lets them: neither is of a format with
/// memory of its own ([`own_format`]), and the bytes in common are at least
/// `min` of the smaller one's ([`share_min`]).
fn pair_may_share(common: u64, (title_a, own_a): (u64, bool), (title_b, own_b): (u64, bool), min: f64) -> bool {
    if own_a || own_b {
        return false;
    }
    min <= 0.0 || common as f64 / title_a.min(title_b).max(1) as f64 >= min
}

/// Whether `format` is one of the formats whose members have memory of
/// their own (`LARP_ALIAS_OWN`, DXGI numbers by commas or spaces, empty for
/// none; else R11G11B10, 26, on every card; Clancy `ALIAS_OWN`).
///
/// That is the colour copy of the scene the water reads in the next frame.
/// Shared with another member it took that one's texels at its edge:
/// coloured dots along waterlines. Sharing only where the title shares all
/// of the smaller one's pages kept it clean on an RX 7800 XT, not on an
/// RX 9070 XT, whose dots went only with no sharing at all: even a whole
/// overlap the title asks for is not safe there, the PC's texel layout not
/// being the console's. Its own memory costs the copy's size (~20 MB at
/// 1440p).
fn own_format(format: i32) -> bool {
    static NAMED: std::sync::OnceLock<Vec<i32>> = std::sync::OnceLock::new();
    NAMED.get_or_init(|| formats_named(std::env::var("LARP_ALIAS_OWN").ok().as_deref(), &[26])).contains(&format)
}

/// DXGI format numbers by commas or spaces (empty, or no number: none);
/// `default` when the variable is not set.
fn formats_named(var: Option<&str>, default: &[i32]) -> Vec<i32> {
    match var {
        None => default.to_vec(),
        Some(v) => v.split(|c: char| c == ',' || c.is_whitespace()).filter_map(|w| w.trim().parse::<i32>().ok()).collect(),
    }
}

/// The part of the smaller one's bytes two members of the pool must share
/// on the title's side to overlap on the host at all (`LARP_ALIAS_SHARE_MIN`,
/// 0 to 1; Clancy `ALIAS_SHARE_MIN`). By default [`share_min_for_card`].
fn share_min() -> f64 {
    static MIN: std::sync::OnceLock<f64> = std::sync::OnceLock::new();
    *MIN.get_or_init(|| {
        std::env::var("LARP_ALIAS_SHARE_MIN")
            .ok()
            .and_then(|v| v.trim().parse::<f64>().ok())
            .filter(|v| v.is_finite())
            .map_or_else(
                || share_min_for_card(crate::host::host().map_or(0, |h| h.adapter_memory())),
                |v| v.clamp(0.0, 1.0),
            )
    })
}

/// [`share_min`]'s default for a card of `physical` bytes of its own: 1 at
/// 10 GiB or more (a 10 GB card shares the pool, its budget being about
/// 9 GB, `crate::cardmem::share_pool`), 0 under it (and with no figure):
/// overlaps then stay limited to the bytes in common ([`allowances`]),
/// keeping the memory 8 GB cards need.
fn share_min_for_card(physical: u64) -> f64 {
    if physical >= 10 << 30 { 1.0 } else { 0.0 }
}

/// The size and alignment of a texture of `desc` made castable to `casts`,
/// where there are any and the host has the call that says.
fn castable_info(host: &crate::host::Host, desc: &D3D12_RESOURCE_DESC, casts: &[u32]) -> Option<(u64, u64)> {
    use windows::Win32::Graphics::Direct3D12::{D3D12_MIP_REGION, D3D12_RESOURCE_DESC1, ID3D12Device12};
    use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT;
    use windows::core::Interface;
    if casts.is_empty() {
        return None;
    }
    let device: ID3D12Device12 = host.device.cast().ok()?;
    let desc1 = D3D12_RESOURCE_DESC1 {
        Dimension: desc.Dimension,
        Alignment: desc.Alignment,
        Width: desc.Width,
        Height: desc.Height,
        DepthOrArraySize: desc.DepthOrArraySize,
        MipLevels: desc.MipLevels,
        Format: desc.Format,
        SampleDesc: desc.SampleDesc,
        Layout: desc.Layout,
        Flags: desc.Flags,
        SamplerFeedbackMipRegion: D3D12_MIP_REGION::default(),
    };
    let formats: Vec<DXGI_FORMAT> = casts.iter().map(|&f| DXGI_FORMAT(f as i32)).collect();
    let (count, list) = (formats.len() as u32, formats.as_ptr());
    // SAFETY: one description, its one list of `count` formats.
    let info = unsafe { device.GetResourceAllocationInfo3(0, 1, &desc1, Some(&count), Some(&list), None) };
    (info.SizeInBytes != u64::MAX && info.Alignment != 0).then_some((info.SizeInBytes, info.Alignment))
}

/// The diagnostics report's line.
#[cfg(feature = "diagnostics")]
pub(crate) fn report() {
    let c: [u64; COUNTS] = std::array::from_fn(|i| COUNT[i].load(Relaxed));
    let members = state().as_ref().map_or(0, |s| s.members.len());
    tracing::debug!(
        "memory of the alias pool, shared on the host (on: {}): {members} title objects in it now; layouts made {}, the last \
         of {} members, {} MB with memory of its own each, {} MB in its heaps; host copies placed in a heap since the start: \
         {} textures, {} buffers; made with memory of their own: {} not in the layout (made after it), {} of another \
         description than laid out, {} whose placement the host refused (each expected 0); layouts put off because the \
         pages' table was busy {}, heaps refused {}; heap MB saved over largest-first packing {}",
        u8::from(crate::cardmem::share_pool()),
        c[LAID_OUT],
        LAST[0].load(Relaxed),
        LAST[1].load(Relaxed) >> 20,
        LAST[2].load(Relaxed) >> 20,
        c[PLACED_TEXTURES],
        c[PLACED_BUFFERS],
        c[LATE],
        c[UNLIKE],
        c[REFUSED],
        c[BUSY],
        c[NO_HEAP],
        c[PACK_SAVED] >> 20,
    );
}

/// The most members of a layout for which [`pack_alias_heaps`] tries orders
/// beyond largest first.
const PACK_ORDERS_MOST: usize = 512;

/// A member to place in an alias pool's heaps: its host bytes and
/// alignment, its heap, and its title address (the order's tie-break).
#[derive(Clone, Copy)]
struct PackItem {
    size: u64,
    alignment: u64,
    heap: usize,
    key: usize,
}

/// Offsets by member, each heap's placed `(from, to, member)`, and the heaps'
/// bytes ([`heap_extent`]).
type Packing = (Vec<u64>, Vec<Vec<(u64, u64, usize)>>, u64);

/// The size and alignment of a heap holding `there`: its top in whole pages,
/// at the largest alignment of what it holds.
fn heap_extent(there: &[(u64, u64, usize)], items: &[PackItem]) -> (u64, u64) {
    let top = there.iter().map(|p| p.1).max().unwrap_or(0).max(PAGE as u64).next_multiple_of(PAGE as u64);
    let alignment = there.iter().map(|p| items[p.2].alignment).max().unwrap_or(PAGE as u64);
    (top.next_multiple_of(alignment), alignment)
}

type HeapMembers = Vec<(u64, u64, usize)>;

/// Split only between disjoint runs. A connected alias group may exceed the cap.
/// Moving every member by a multiple of the largest D3D12 alignment preserves
/// both its alignment and the exact offsets shared with its neighbours.
fn split_heaps(mut classes: Vec<HeapMembers>, items: &[PackItem]) -> (Vec<(usize, HeapMembers)>, Vec<(usize, u64)>) {
    const LIMIT: u64 = 512 << 20;
    let mut chunks = Vec::new();
    let mut locations = vec![(0, 0); items.len()];
    for (class, members) in classes.iter_mut().enumerate() {
        members.sort_unstable();
        let mut rest = members.as_slice();
        let mut top = 0;
        while let Some(&(start, mut end, first)) = rest.first() {
            let mut alignment = items[first].alignment.max(PAGE as u64);
            let mut len = 1;
            for &(from, to, i) in &rest[1..] {
                if from >= end { break; }
                alignment = alignment.max(items[i].alignment);
                end = end.max(to);
                len += 1;
            }
            let shift = start % alignment;
            let mut at = u64::saturating_sub(top, shift).next_multiple_of(alignment) + shift;
            if top == 0 || at + (end - start) > LIMIT {
                chunks.push((class, Vec::new()));
                at = shift;
            }
            let heap = chunks.len() - 1;
            for &(from, to, i) in &rest[..len] {
                locations[i] = (heap, from - start + at);
                chunks[heap].1.push((from - start + at, to - start + at, i));
            }
            top = at + (end - start);
            rest = &rest[len..];
        }
    }
    (chunks, locations)
}

#[test]
fn split_preserves_alias_offsets_alignment_and_heap_class() {
    let mb = 1 << 20;
    let items = [1, 1, 4, 1].map(|a| PackItem { size: mb, alignment: a * mb, heap: 1, key: 0 });
    let placed = vec![vec![], vec![(0, 509*mb, 0), (512*mb, 530*mb, 2), (509*mb, 514*mb, 1), (529*mb, 540*mb, 3)]];
    let (chunks, locations) = split_heaps(placed, &items);
    assert_eq!(chunks.len(), 2);
    assert!(chunks.iter().all(|(class, _)| *class == 1));
    assert_eq!(locations, [(0, 0), (1, mb), (1, 4*mb), (1, 21*mb)]);
}

/// One placement of `items` in `order`, each at an offset of 0 or the end of
/// one placed (aligned) where it overlaps every one placed in its heap by no
/// more than `allow` ([`may_overlap`]): the lowest such offset, or with
/// `max_overlap_fit` the one that keeps the heap's top lowest, then overlaps
/// the most bytes (leaving room nothing may share for later ones), then the
/// lowest. After MiniXS v2.1.1 `429399a`, under our byte-limited rule
/// (larpcity/larp#1816) in place of its whole-page sharing.
fn pack_one_order(items: &[PackItem], allow: &[Vec<u64>], heaps_n: usize, order: &[usize], max_overlap_fit: bool) -> Packing {
    let mut placed: Vec<Vec<(u64, u64, usize)>> = vec![Vec::new(); heaps_n];
    let mut ends: Vec<Vec<u64>> = vec![vec![0]; heaps_n];
    let mut tops = vec![0u64; heaps_n];
    let mut offsets = vec![0u64; items.len()];
    for &i in order {
        let PackItem { size, alignment, heap, .. } = items[i];
        let there = &mut placed[heap];
        let fits = |at: u64| there.iter().all(|&(from, to, j)| may_overlap(from, to, at, at + size, allow[i][j]));
        let at = if max_overlap_fit {
            // (new top, bytes overlapped, offset) of the best so far.
            let mut best: Option<(u64, u64, u64)> = None;
            let mut last = u64::MAX;
            for &end in &ends[heap] {
                let at = end.next_multiple_of(alignment);
                if at == last || !fits(at) {
                    continue;
                }
                last = at;
                let overlap: u64 =
                    there.iter().map(|&(from, to, _)| to.min(at + size).saturating_sub(from.max(at))).sum();
                let top = tops[heap].max(at + size);
                let better = best.is_none_or(|(b_top, b_overlap, b_at)| {
                    top < b_top || (top == b_top && (overlap > b_overlap || (overlap == b_overlap && at < b_at)))
                });
                if better {
                    best = Some((top, overlap, at));
                }
            }
            best.map_or(0, |b| b.2)
        } else {
            ends[heap].iter().map(|&end| end.next_multiple_of(alignment)).find(|&at| fits(at)).unwrap_or(0)
        };
        offsets[i] = at;
        let end = at + size;
        there.push((at, end, i));
        tops[heap] = tops[heap].max(end);
        let ends = &mut ends[heap];
        if let Err(spot) = ends.binary_search(&end) {
            ends.insert(spot, end);
        }
    }
    let bytes = placed.iter().map(|there| heap_extent(there, items).0).sum();
    (offsets, placed, bytes)
}

/// The smallest of a few deterministic placements of `items`
/// ([`pack_one_order`]): largest first (the layout as it was), and orders by
/// the bytes of the members each may not overlap at all, by how few it may
/// overlap, and by its size times its conflicts, each by lowest offset and by
/// best overlap. With the heaps' bytes of largest first alone. Every one
/// keeps the overlap rule, so the smallest is as safe as the first.
fn pack_alias_heaps(items: &[PackItem], allow: &[Vec<u64>], heaps_n: usize) -> (Vec<u64>, Vec<Vec<(u64, u64, usize)>>, u64) {
    let n = items.len();
    let mut size_order: Vec<usize> = (0..n).collect();
    size_order.sort_by_key(|&i| (std::cmp::Reverse(items[i].size), items[i].key));
    let greedy = pack_one_order(items, allow, heaps_n, &size_order, false);
    let greedy_bytes = greedy.2;
    // (a placement is up to cubic in the members: past this, largest first alone)
    if n <= 2 || n > PACK_ORDERS_MOST {
        return greedy;
    }
    // Per member, over the others of its heap: the bytes of those it may not
    // overlap at all, their count, and the count of those it may.
    let mut conflict_bytes = vec![0u64; n];
    let mut conflicts = vec![0u64; n];
    let mut sharing = vec![0usize; n];
    for i in 0..n {
        for j in (0..n).filter(|&j| j != i && items[j].heap == items[i].heap) {
            if allow[i][j] > 0 {
                sharing[i] += 1;
            } else {
                conflict_bytes[i] = conflict_bytes[i].saturating_add(items[j].size);
                conflicts[i] += 1;
            }
        }
    }
    let ordered = |key: &dyn Fn(usize) -> (u64, u64, usize)| {
        let mut order: Vec<usize> = (0..n).collect();
        order.sort_by_key(|&i| key(i));
        order
    };
    let by_conflict_bytes = ordered(&|i| (u64::MAX - conflict_bytes[i], u64::MAX - items[i].size, items[i].key));
    let by_few_sharing = ordered(&|i| (sharing[i] as u64, u64::MAX - items[i].size, items[i].key));
    let by_size_conflicts =
        ordered(&|i| (u64::MAX - items[i].size.saturating_mul(conflicts[i] + 1), 0, items[i].key));
    let mut best = greedy;
    for (order, max_overlap_fit) in [
        (&size_order, true),
        (&by_conflict_bytes, false),
        (&by_conflict_bytes, true),
        (&by_few_sharing, false),
        (&by_few_sharing, true),
        (&by_size_conflicts, true),
    ] {
        let candidate = pack_one_order(items, allow, heaps_n, order, max_overlap_fit);
        if candidate.2 < best.2 {
            best = candidate;
        }
    }
    (best.0, best.1, greedy_bytes)
}

#[cfg(test)]
mod tests {
    use super::{
        PAGE, PackItem, allowances, formats_named, heap_extent, incompatible_float_alias, may_overlap, pack_alias_heaps,
        pack_one_order, pair_may_share, share_min_for_card,
    };

    fn items(sizes: &[(u64, usize)]) -> Vec<PackItem> {
        sizes
            .iter()
            .enumerate()
            .map(|(k, &(size, heap))| PackItem { size, alignment: PAGE as u64, heap, key: 0x1000 * (k + 1) })
            .collect()
    }

    /// Every pair of a packing overlaps by no more than it may, at its
    /// alignment, and the heaps' bytes are what the packing says.
    fn check(items: &[PackItem], allow: &[Vec<u64>], packed: &(Vec<u64>, Vec<Vec<(u64, u64, usize)>>, u64)) -> u64 {
        let (offsets, placed, _) = packed;
        let mut bytes = 0;
        for there in placed {
            for &(from, to, i) in there {
                assert_eq!(offsets[i], from);
                assert_eq!(to - from, items[i].size);
                assert_eq!(from % items[i].alignment, 0);
                for &(b_from, b_to, j) in there {
                    if i != j {
                        assert!(may_overlap(b_from, b_to, from, to, allow[i][j]), "{i} and {j} overlap past their allowance");
                    }
                }
            }
            bytes += heap_extent(there, items).0;
        }
        bytes
    }

    /// The smallest of the orders keeps the byte-limited overlap rule and is
    /// never larger than largest first alone.
    #[test]
    fn multi_order_packing_keeps_allowances_and_beats_or_matches_largest_first() {
        let m = PAGE as u64;
        // 0 (4 pages) may overlap 1 and 2 (3 pages each) wholly; 1 and 2 not at all; 3 may
        // overlap only 1, 4 only 2, and 3 and 4 each other.
        let items = items(&[(4 * m, 0), (3 * m, 0), (3 * m, 0), (3 * m, 0), (3 * m, 0)]);
        let mut allow = vec![vec![0u64; 5]; 5];
        for (a, b) in [(0, 1), (0, 2), (1, 3), (2, 4), (3, 4)] {
            let bytes = items[a].size.min(items[b].size);
            allow[a][b] = bytes;
            allow[b][a] = bytes;
        }
        let packed = pack_alias_heaps(&items, &allow, 1);
        let bytes = check(&items, &allow, &packed);
        let mut size_order: Vec<usize> = (0..items.len()).collect();
        size_order.sort_by_key(|&i| (std::cmp::Reverse(items[i].size), items[i].key));
        let greedy = pack_one_order(&items, &allow, 1, &size_order, false);
        assert_eq!(packed.2, greedy.2, "the third value is largest first's bytes");
        assert!(bytes <= greedy.2);
    }

    /// A partial allowance (less than the whole of the smaller) is kept as a
    /// byte limit, never widened to the whole page; heaps stay apart.
    #[test]
    fn partial_allowances_and_heaps_are_respected_by_every_order() {
        let m = PAGE as u64;
        let items = items(&[(4 * m, 0), (4 * m, 0), (2 * m, 0), (2 * m, 1), (2 * m, 1), (m, 0)]);
        let mut allow = vec![vec![0u64; 6]; 6];
        for (a, b, bytes) in [(0, 1, m), (1, 2, 2 * m), (3, 4, m), (0, 5, m)] {
            allow[a][b] = bytes;
            allow[b][a] = bytes;
        }
        let greedy_bytes = {
            let mut order: Vec<usize> = (0..items.len()).collect();
            order.sort_by_key(|&i| (std::cmp::Reverse(items[i].size), items[i].key));
            check(&items, &allow, &pack_one_order(&items, &allow, 2, &order, false))
        };
        for max_overlap_fit in [false, true] {
            let order: Vec<usize> = (0..items.len()).rev().collect();
            check(&items, &allow, &pack_one_order(&items, &allow, 2, &order, max_overlap_fit));
        }
        let packed = pack_alias_heaps(&items, &allow, 2);
        assert!(check(&items, &allow, &packed) <= greedy_bytes);
        // Nothing may overlap anything: each lies after the others in its heap.
        let none = vec![vec![0u64; 6]; 6];
        let packed = pack_alias_heaps(&items, &none, 2);
        assert_eq!(check(&items, &none, &packed), 15 * m);
    }

    /// Two members side by side in one page share no bytes: no overlap.
    /// Two that meet over half of one's bytes may overlap by that half,
    /// scaled to each host copy, the smaller of the two.
    #[test]
    fn overlap_is_limited_to_the_bytes_in_common() {
        let page = vec![(0, 0, 0x8000), (1, 0x8000, 0x10000), (2, 0x4000, 0x10000)];
        // Host copies: twice the title bytes for 0, the same for 1 and 2.
        let sizes = [(0x10000, 0x8000), (0x8000, 0x8000), (0xc000, 0xc000)];
        let allow = allowances([&page].into_iter(), &sizes);
        assert_eq!(allow[0][1], 0, "side by side");
        assert_eq!(allow[1][0], 0);
        // 0 and 2 meet over 0x4000..0x8000: 0x4000 bytes, 0x8000 of 0's copy, 0x4000 of 2's.
        assert_eq!(allow[0][2], 0x4000);
        assert_eq!(allow[2][0], 0x4000);
        // 1 lies wholly in 2: 0x8000 bytes.
        assert_eq!(allow[1][2], 0x8000);
        assert_eq!(allow[0][0], 0);
    }

    /// Bytes in common add up over the pages two members share.
    #[test]
    fn common_bytes_add_up_over_pages() {
        let a = vec![(0, 0, 0x10000), (1, 0x8000, 0x10000)];
        let b = vec![(0, 0, 0x10000), (1, 0, 0x10000)];
        let sizes = [(0x20000, 0x20000), (0x18000, 0x18000)];
        let allow = allowances([&a, &b].into_iter(), &sizes);
        assert_eq!(allow[0][1], 0x18000);
    }

    #[test]
    fn overlap_test() {
        // Apart, touching, within the limit, past it.
        assert!(may_overlap(0, 0x1000, 0x2000, 0x3000, 0));
        assert!(may_overlap(0, 0x1000, 0x1000, 0x2000, 0));
        assert!(may_overlap(0, 0x2000, 0x1000, 0x3000, 0x1000));
        assert!(!may_overlap(0, 0x2000, 0x1000, 0x3000, 0xfff));
        assert!(!may_overlap(0, 0x4000, 0x1000, 0x2000, 0));
    }

    #[test]
    fn shoreline_float_views_cannot_share_a_partial_allocation() {
        use windows::Win32::Graphics::Direct3D12::*;
        use windows::Win32::Graphics::Dxgi::Common::*;
        let storage = D3D12_RESOURCE_DESC {
            Dimension: D3D12_RESOURCE_DIMENSION_TEXTURE2D,
            Format: DXGI_FORMAT_R32G32B32A32_FLOAT,
            Flags: D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS,
            ..Default::default()
        };
        let target = D3D12_RESOURCE_DESC {
            Format: DXGI_FORMAT_R11G11B10_FLOAT,
            Flags: storage.Flags | D3D12_RESOURCE_FLAG_ALLOW_RENDER_TARGET,
            ..storage
        };
        let full = 4 << 20;
        let part = 960 << 10;
        assert!(incompatible_float_alias((&storage, full), (&target, part), part));
        assert!(incompatible_float_alias((&target, part), (&storage, full), part));
        assert!(!incompatible_float_alias((&storage, full), (&target, full), full));
        let mask = D3D12_RESOURCE_DESC { Format: DXGI_FORMAT_R8_UNORM, ..target };
        assert!(!incompatible_float_alias((&storage, full), (&mask, part), part));
        let sampled = D3D12_RESOURCE_DESC { Flags: D3D12_RESOURCE_FLAG_NONE, ..target };
        assert!(!incompatible_float_alias((&storage, full), (&sampled, part), part));
    }

    #[test]
    fn the_water_copy_has_its_own_memory_by_default_and_the_variable_wins() {
        assert_eq!(formats_named(None, &[26]), vec![26]);
        assert_eq!(formats_named(None, &[]), Vec::<i32>::new());
        assert_eq!(formats_named(Some(""), &[26]), Vec::<i32>::new());
        assert_eq!(formats_named(Some("26, 10 24"), &[26]), vec![26, 10, 24]);
        assert_eq!(formats_named(Some("none"), &[26]), Vec::<i32>::new());
    }

    #[test]
    fn share_min_is_whole_overlap_from_10_gib_and_byte_limited_under() {
        assert_eq!(share_min_for_card(0), 0.0);
        assert_eq!(share_min_for_card(8 << 30), 0.0);
        assert_eq!(share_min_for_card((10 << 30) - 1), 0.0);
        assert_eq!(share_min_for_card(10 << 30), 1.0);
        assert_eq!(share_min_for_card(16 << 30), 1.0);
    }

    #[test]
    fn pairs_share_only_without_an_own_format_and_past_the_minimum() {
        // An own-format member (the water copy) never shares, whatever the overlap.
        assert!(!pair_may_share(100, (100, true), (100, false), 0.0));
        assert!(!pair_may_share(100, (100, false), (100, true), 0.0));
        // At 0 any pair the allowances let overlap still may.
        assert!(pair_may_share(1, (100, false), (200, false), 0.0));
        // At 1 only where all of the smaller one's bytes are in common.
        assert!(!pair_may_share(99, (100, false), (200, false), 1.0));
        assert!(pair_may_share(100, (100, false), (200, false), 1.0));
        assert!(pair_may_share(50, (100, false), (200, false), 0.5));
    }
}
