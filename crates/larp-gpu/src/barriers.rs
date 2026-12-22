//! The title's barrier groups and the layer's own waits on host lists.
//!
//! The title records its orderings as barrier groups only (`BarrierX`,
//! `crate::list` `barrier_groups`): PC `D3D12_BARRIER_GROUP`s of buffer and
//! texture barriers, the values PC sync, access and layout constants.
//! Each call goes to the host as one `Barrier` call: its buffer
//! entries as global barriers, one per entry with its four values
//! unchanged (those that order nothing on the host, SyncBefore or
//! SyncAfter NONE, are dropped), and its texture entries as texture
//! barriers on the host textures ([`Read::texture`]). A buffer barrier's
//! resource has no host counterpart: a title buffer's bytes are served by
//! whichever host buffer holds their address (its host copy,
//! `crate::shadow`; the graphics heap's one buffer, `crate::heapfeed`; a
//! piece's buffer, `crate::pieces`), so no one host
//! resource stands for it. The layer's own waits become global barriers
//! that name what follows them ([`Wait`]).
//!
//! # Textures
//!
//! A title texture's host texture is in the layout the title's records
//! state, subresource by subresource, at every point of the order in which
//! the lists are submitted. The title makes that true by itself: it creates
//! the texture with its initial layout (the host texture is made in it,
//! `crate::resource` `hosted`, at its first use or at the first barrier
//! that names it, so that none is recorded without it), records a barrier
//! wherever a use needs another layout, and states a list's first use of a
//! texture in a list of its own that it submits ahead.
//! The layer changes no title texture's
//! layout for a use that mirrors a title command (a draw's targets, a
//! table's views, a copy, a clear, a resolve): the title recorded the
//! layout each needs. A host texture named by enhanced barriers is named by
//! no legacy `ResourceBarrier` (the specification allows the two on one
//! texture only through the common state): a legacy transition of the
//! title's is recorded as the texture barrier it stands for
//! ([`title_transition`]), its other legacy barriers of a texture name no
//! resource (`crate::list` `host_barrier`). The layer's own textures (a
//! depth texture's twins, an object at a loaded handle,
//! `crate::resource::HostTexture::rest`) keep legacy states, and an entry
//! of the title's that names one is not passed.
//!
//! An entry is translated by itself, so the layout before one entry is the
//! layout after the entry before it without the layer keeping any
//! ([`side`]):
//! - SHADER_RESOURCE becomes GENERIC_READ, and an access SHADER_RESOURCE
//!   in a read layout also has COPY_SOURCE, its sync COPY: a texture the
//!   title's shaders read is one the layer's copies read too (frame
//!   generation's copies of the upscaler's inputs, a cast view's copy),
//!   with no barrier of the layer's. A list cannot bracket such a read: it
//!   does not know the layout a texture has at its start.
//! - Layout 31, the back buffer handed to the display (state 22), becomes
//!   the common layout with any access: the layer reads the frame from it
//!   there (`crate::host` `present`).
//! - UNORDERED_ACCESS on a depth texture becomes the common layout with
//!   any access. The host gives a depth texture no unordered access: the
//!   shaders write its colour twin (`crate::resource::Twin`), and the
//!   common layout holds the reads and writes of the copies between the
//!   two, which stand at these entries: behind one that enters the layout
//!   the depth texture is copied to the twin, ahead of one that leaves it
//!   the twin to the depth texture ([`Read::twins`]). The entry's sync
//!   and access are also passed as a global barrier, which orders the
//!   twin's writes and reads: the texture barrier does not name the twin.
//! - Everything else, the subresource range and the flags, is the title's.
//!
//! What the layer records of its own on a title texture outside these: at
//! a submission, ahead of or behind its lists (uploads, the copy back of
//! written textures, the capture, the present), bracketed from and to the
//! layout each subresource has there ([`bracket`]), which each list's
//! entries are applied to when the list is submitted
//! (`crate::host::HostList::layouts_submitted`).
//!
//! An indirect record is ordered before its fetch by the title's barriers
//! alone, passed through, wherever they stand on the one host queue, and by
//! its waits for memory values, which need no barrier: the write a queue
//! waits for ends its `ExecuteCommandLists` call
//! (`crate::host::Host::send_groups`), the waiter's list is sent after it,
//! and D3D12 finishes and flushes a call's work at its completion
//! (DirectX-Specs `D3D12EnhancedBarriers.md`). The layer orders only what it
//! writes itself, the clamp's scratch ([`Wait::ClampAfter`]).
//!
//! # Calls in a row
//!
//! A driver may wait for the card to go idle at every `Barrier` call, so
//! calls with no command between them are folded where that orders no
//! less. A call that comes to one global barrier (a title call of buffer
//! entries, its wait for earlier work, a copy's wait after it) is held
//! back on the list ([`pend`]) and recorded ahead of the next command
//! (`crate::host::Recorder`); a global barrier call before that folds into
//! it as one global barrier of the two ([`Global::union`], which orders
//! what each orders and the first's before scope before the second's
//! after scope: what two calls in a row order), and a copy's wait before
//! it is recorded with it. Any other title call is held too, as a batch
//! of global and texture barriers ([`hold_batch`]); a title call right
//! behind it joins it in one `Barrier` call only where none of its
//! barriers waits for one of the batch (its SyncBefore and their
//! SyncAfter share no stage, [`chains`]) and it names no texture the
//! batch names: two such calls order nothing of each other, so one call
//! orders exactly what the two did. Otherwise the batch is recorded first
//! and nothing is widened or narrowed. Two globals D3D12 takes in no one
//! barrier are not folded. A barrier from one read to another is passed
//! like any other: it may order later work behind earlier writes through
//! the barriers before it. The legacy transitions of one title call are
//! one call, a texture named again starting another
//! ([`title_transitions`]). `LARP_DEDUP_BARRIERS=0` folds nothing.
//!
//! With diagnostics each call and each wait of the layer's own is a line of
//! the frame dump's ops file, and the diagnostics report counts them.

use windows::Win32::Graphics::Direct3D12::{
    D3D12_BARRIER_GROUP, D3D12_BARRIER_GROUP_0, D3D12_BARRIER_TYPE_GLOBAL, D3D12_BARRIER_TYPE_TEXTURE,
    D3D12_COMMAND_LIST_TYPE_COMPUTE, D3D12_GLOBAL_BARRIER, D3D12_TEXTURE_BARRIER, ID3D12GraphicsCommandList,
    ID3D12GraphicsCommandList7, ID3D12Resource,
};
use windows::core::Interface;

use crate::host::HostList;

mod compute;
mod ranges;

pub(crate) use ranges::{Ranges, Touched};

// D3D12_BARRIER_SYNC bits.
pub(crate) const SYNC_NONE: u32 = 0;
pub(crate) const SYNC_ALL: u32 = 0x1;
const SYNC_DEPTH_STENCIL: u32 = 0x20;
const SYNC_COMPUTE_SHADING: u32 = 0x80;
pub(crate) const SYNC_COPY: u32 = 0x200;
pub(crate) const SYNC_EXECUTE_INDIRECT: u32 = 0x800;
pub(crate) const SYNC_ALL_SHADING: u32 = 0x1000;
/// `D3D12_BARRIER_SYNC_EMIT_RAYTRACING_ACCELERATION_STRUCTURE_POSTBUILD_INFO`, and those of a
/// structure's build and copy.
const SYNC_POSTBUILD_INFO: u32 = 0x4000;
const SYNC_BUILD_STRUCTURE: u32 = 0x80_0000;
const SYNC_COPY_STRUCTURE: u32 = 0x100_0000;
/// `D3D12_BARRIER_SYNC_SPLIT`: one half of a split barrier.
const SYNC_SPLIT: u32 = 0x8000_0000;
// D3D12_BARRIER_ACCESS bits.
pub(crate) const ACCESS_COMMON: u32 = 0;
pub(crate) const ACCESS_UNORDERED_ACCESS: u32 = 0x10;
const ACCESS_DEPTH_STENCIL_WRITE: u32 = 0x20;
pub(crate) const ACCESS_SHADER_RESOURCE: u32 = 0x80;
pub(crate) const ACCESS_INDIRECT_ARGUMENT: u32 = 0x200;
pub(crate) const ACCESS_COPY_DEST: u32 = 0x400;
pub(crate) const ACCESS_COPY_SOURCE: u32 = 0x800;
/// `D3D12_BARRIER_ACCESS_RAYTRACING_ACCELERATION_STRUCTURE_WRITE`.
const ACCESS_STRUCTURE_WRITE: u32 = 0x8000;
const ACCESS_NO_ACCESS: u32 = 0x8000_0000;
// D3D12_BARRIER_LAYOUT values; 31 is the console's for a back buffer handed
// to the display.
pub(crate) const LAYOUT_UNDEFINED: u32 = u32::MAX;
/// `D3D12_TEXTURE_BARRIER_FLAG_DISCARD`: the texture's contents are not kept.
const BARRIER_FLAG_DISCARD: u32 = 1;
/// `D3D12_BARRIER_LAYOUT_{DIRECT,COMPUTE}_QUEUE_{COMMON,UNORDERED_ACCESS}`.
const QUEUE_TWIN_LAYOUTS: [u32; 4] = [18, 20, 24, 26];

/// Whether a depth texture in `layout` may have its colour twin read or
/// written by shaders (`COMMON` / `UNORDERED_ACCESS`, generic or of a queue).
fn layout_touches_twin(layout: u32) -> bool {
    matches!(layout, LAYOUT_COMMON | LAYOUT_UNORDERED_ACCESS) || QUEUE_TWIN_LAYOUTS.contains(&layout)
}

/// For a barrier of a depth texture with a colour twin from layout `from`
/// to `to` with texture barrier `flags`: whether the twin needs the entry's
/// sync and access as a global barrier, and which copy it needs (`Some(true)`
/// the depth plane into the twin, `HostList::twin_in`; `Some(false)` the twin
/// back into the plane, `HostList::twin_out`). A discarded or undefined side
/// has no contents to carry, so no copy is made for it (Vodka).
fn twin_barrier_actions(from: u32, to: u32, flags: u32) -> (bool, Option<bool>) {
    let emit_global = layout_touches_twin(from) || layout_touches_twin(to);
    let discarded = flags & BARRIER_FLAG_DISCARD != 0;
    let copy = if discarded {
        None
    } else if to == LAYOUT_UNORDERED_ACCESS && !matches!(from, LAYOUT_UNORDERED_ACCESS | LAYOUT_UNDEFINED) {
        Some(true)
    } else if from == LAYOUT_UNORDERED_ACCESS && !matches!(to, LAYOUT_UNORDERED_ACCESS | LAYOUT_UNDEFINED) {
        Some(false)
    } else {
        None
    };
    (emit_global, copy)
}
pub(crate) const LAYOUT_COMMON: u32 = 0;
const LAYOUT_GENERIC_READ: u32 = 1;
const LAYOUT_RENDER_TARGET: u32 = 2;
pub(crate) const LAYOUT_UNORDERED_ACCESS: u32 = 3;
const LAYOUT_DEPTH_STENCIL_WRITE: u32 = 4;
const LAYOUT_DEPTH_STENCIL_READ: u32 = 5;
const LAYOUT_SHADER_RESOURCE: u32 = 6;
pub(crate) const LAYOUT_COPY_SOURCE: u32 = 7;
pub(crate) const LAYOUT_COPY_DEST: u32 = 8;
const LAYOUT_RESOLVE_SOURCE: u32 = 9;
const LAYOUT_RESOLVE_DEST: u32 = 10;
const LAYOUT_SHADING_RATE_SOURCE: u32 = 11;
const LAYOUT_DIRECT_GENERIC_READ: u32 = 19;
const LAYOUT_DISPLAYED: u32 = 31;

/// The sync bits the title's sync mapping gives (`gctx_state_code_to_barrier_sync`
/// 0x144E3A780; the title's global barrier ORs pending ones): ALL,
/// INDEX_INPUT, VERTEX_SHADING, PIXEL_SHADING, DEPTH_STENCIL, RENDER_TARGET,
/// COMPUTE_SHADING, COPY, RESOLVE, EXECUTE_INDIRECT, ALL_SHADING.
const SYNC_IMAGE: u32 = 0x1 | 0x4 | 0x8 | 0x10 | 0x20 | 0x40 | 0x80 | 0x200 | 0x400 | 0x800 | 0x1000;
/// The access bits its access mapping gives (`gctx_state_code_to_barrier_access`
/// 0x144E3A820); NO_ACCESS only alone.
const ACCESS_IMAGE: u32 =
    0x1 | 0x2 | 0x4 | 0x8 | 0x10 | 0x20 | 0x40 | 0x80 | 0x200 | 0x400 | 0x800 | 0x1000 | 0x2000 | 0x10000;

/// The accesses each texture layout allows, for the layouts no other
/// contains (the specification's "Layout Access Compatibility", a direct
/// queue's): COMMON (SHADER_RESOURCE, COPY_DEST, COPY_SOURCE,
/// UNORDERED_ACCESS), GENERIC_READ (SHADER_RESOURCE, COPY_SOURCE,
/// DEPTH_STENCIL_READ, RESOLVE_SOURCE, SHADING_RATE_SOURCE), RENDER_TARGET,
/// DEPTH_STENCIL_WRITE (with DEPTH_STENCIL_READ), RESOLVE_DEST. The other
/// access bits are a buffer's, which has no layout.
const LAYOUTS: [u32; 5] = [0x80 | 0x400 | 0x800 | 0x10, 0x80 | 0x800 | 0x40 | 0x2000 | 0x10000, 0x8, 0x20 | 0x40, 0x1000];

/// The most groups a title call has (its batch holds 256), and records of
/// one kind (1,024).
const MOST_GROUPS: u32 = 256;
const MOST_RECORDS: u32 = 1024;

const GROUP_TEXTURE: u32 = 1;
const GROUP_BUFFER: u32 = 2;

/// `D3D12_BARRIER_GROUP` as the title builds it.
#[repr(C)]
struct Group {
    kind: u32,
    count: u32,
    records: *const u8,
}

/// `D3D12_BUFFER_BARRIER`.
#[repr(C)]
struct BufferRecord {
    sync: [u32; 2],
    access: [u32; 2],
    resource: usize,
    offset: u64,
    size: u64,
}

/// `D3D12_TEXTURE_BARRIER`, with its `D3D12_BARRIER_SUBRESOURCE_RANGE`
/// (first mip, mips, first slice, slices, first plane, planes).
#[repr(C)]
struct TextureRecord {
    sync: [u32; 2],
    access: [u32; 2],
    layout: [u32; 2],
    resource: usize,
    sub: [u32; 6],
    flags: u32,
    _pad: u32,
}
/// A texture barrier's first mip level when it names every subresource.
const ALL_SUBRESOURCES: u32 = u32::MAX;
const _: () = assert!(size_of::<Group>() == 16);
const _: () = assert!(size_of::<BufferRecord>() == 40);
const _: () = assert!(size_of::<TextureRecord>() == 64);
const _: () = assert!(size_of::<Global>() == size_of::<D3D12_GLOBAL_BARRIER>());
const _: () = assert!(size_of::<Texture>() == size_of::<D3D12_TEXTURE_BARRIER>());
const _: () = assert!(size_of::<Texture>() == size_of::<TextureRecord>());

/// A texture barrier on a host texture (`D3D12_TEXTURE_BARRIER`'s layout):
/// sync, access and layout before and after, the texture (borrowed: whoever
/// records the barrier holds it), the subresource range (an index with no
/// mip count, all of them for `u32::MAX`; or first mip, mips, first slice,
/// slices, first plane, planes) and the flags (1: discard).
#[repr(C)]
#[derive(Clone, Copy)]
pub(crate) struct Texture {
    pub(crate) sync: [u32; 2],
    pub(crate) access: [u32; 2],
    pub(crate) layout: [u32; 2],
    resource: *mut core::ffi::c_void,
    pub(crate) sub: [u32; 6],
    flags: u32,
}

/// Every subresource of a texture, as a barrier's range.
pub(crate) const WHOLE: [u32; 6] = [ALL_SUBRESOURCES, 0, 0, 0, 0, 0];

/// The flattened subresources a barrier's range `sub` names in a texture of
/// `shape` (mips, slices, planes), none outside it. The range is
/// `[first mip, mips, first slice, slices, first plane, planes]`, a count of
/// `u32::MAX` being all that remain past the first; a mip count of 0 names
/// one subresource, `sub[0]`, by its index (`u32::MAX`: every one). Summed
/// unchecked, a first mip or slice past 0 with all that remain wrapped (the
/// range then named nothing, or the wrong subresources).
pub(crate) fn subresources_named(sub: [u32; 6], shape: [u32; 3]) -> Vec<u32> {
    let [mips, slices, planes] = shape;
    let Some(count) = mips.checked_mul(slices).and_then(|n| n.checked_mul(planes)) else {
        return Vec::new();
    };
    if sub[1] == 0 {
        return match sub[0] {
            u32::MAX => (0..count).collect(),
            index if index < count => vec![index],
            _ => Vec::new(),
        };
    }
    let end = |first: u32, n: u32, most: u32| first.saturating_add(n).min(most);
    let (mip_end, slice_end, plane_end) = (end(sub[0], sub[1], mips), end(sub[2], sub[3], slices), end(sub[4], sub[5], planes));
    let mut named = Vec::new();
    for plane in sub[4]..plane_end {
        for slice in sub[2]..slice_end {
            for mip in sub[0]..mip_end {
                named.push(mip + slice * mips + plane * mips * slices);
            }
        }
    }
    named
}

#[test]
fn a_barrier_range_names_only_subresources_of_its_texture() {
    // 4 mips, 3 slices, 1 plane.
    let shape = [4, 3, 1];
    assert_eq!(subresources_named([1, 2, 1, 2, 0, 1], shape), [5, 6, 9, 10]);
    // All that remain after a first mip or slice past 0.
    assert_eq!(subresources_named([1, u32::MAX, 0, 1, 0, 1], shape), [1, 2, 3]);
    assert_eq!(subresources_named([0, 1, 1, u32::MAX, 0, 1], shape), [4, 8]);
    assert_eq!(subresources_named([3, u32::MAX, 2, u32::MAX, 0, u32::MAX], shape), [11]);
    // One by its index, inside the texture or not, and every one.
    assert_eq!(subresources_named([11, 0, 0, 0, 0, 0], shape), [11]);
    assert!(subresources_named([12, 0, 0, 0, 0, 0], shape).is_empty());
    assert_eq!(subresources_named([u32::MAX, 0, 0, 0, 0, 0], shape).len(), 12);
    // A second plane follows the first's subresources.
    assert_eq!(subresources_named([0, 1, 0, 1, 1, 1], [2, 2, 2]), [4]);
}

/// The title layouts in which the title writes a texture (target,
/// unordered access, depth write, copy and resolve destination, the direct
/// queue's of these): a list whose entry takes a texture to one names it
/// as written for the order between the host queues
/// (`crate::host::HostList::stated`).
fn written_layout(layout: u32) -> bool {
    matches!(layout, 2 | 3 | 4 | 8 | 10 | 20 | 23)
}

/// One side of a title texture entry on the host: the layout, access and
/// sync of the title's `(layout, access, sync)` (the module's notes say why
/// each). `depth_unordered`: the texture is a depth texture the title also
/// asks unordered access for.
fn side(layout: u32, access: u32, sync: u32, depth_unordered: bool) -> (u32, u32, u32) {
    // (ALL names every stage: no other bit goes with it. NONE goes with no
    // access.)
    let with_copy = |sync: u32| if sync & SYNC_ALL != 0 || sync == SYNC_NONE { sync } else { sync | SYNC_COPY };
    let (layout, access, sync) = match layout {
        LAYOUT_DISPLAYED => (LAYOUT_COMMON, ACCESS_COMMON, SYNC_ALL),
        LAYOUT_UNORDERED_ACCESS if depth_unordered => {
            if access == ACCESS_NO_ACCESS {
                (LAYOUT_COMMON, access, sync)
            } else {
                (LAYOUT_COMMON, ACCESS_COMMON, with_copy(sync))
            }
        }
        LAYOUT_SHADER_RESOURCE | LAYOUT_GENERIC_READ | LAYOUT_DIRECT_GENERIC_READ => {
            let layout = if layout == LAYOUT_SHADER_RESOURCE { LAYOUT_GENERIC_READ } else { layout };
            if access != ACCESS_NO_ACCESS && access & ACCESS_SHADER_RESOURCE != 0 {
                (layout, access | ACCESS_COPY_SOURCE, with_copy(sync))
            } else {
                (layout, access, sync)
            }
        }
        _ => (layout, access, sync),
    };
    // The enhanced-barrier spec requires NONE to pair with NO_ACCESS and
    // ALL to stand alone. Widen malformed title scopes conservatively.
    let sync = if sync & SYNC_ALL != 0 {
        SYNC_ALL
    } else if sync == SYNC_NONE && access != ACCESS_NO_ACCESS {
        SYNC_ALL
    } else {
        sync
    };
    (layout, access, sync)
}

/// The layout a title texture's host texture is made in for the layout the
/// title creates it with ([`side`]'s; a texture the title creates in no
/// layout, a member of its alias pool, in the common one: the first
/// barrier that names it leaves UNDEFINED, which any layout may be left
/// as).
pub(crate) fn made_in(layout: u32, depth_unordered: bool) -> u32 {
    match side(layout, ACCESS_COMMON, SYNC_ALL, depth_unordered).0 {
        LAYOUT_UNDEFINED => LAYOUT_COMMON,
        layout => layout,
    }
}

/// A legacy resource state the title creates a texture in, as the layout
/// the enhanced barriers specification gives a texture created in it.
pub(crate) fn state_layout(state: u32) -> u32 {
    match crate::host::texture_state(state) {
        0 => LAYOUT_COMMON,
        0x4 => LAYOUT_RENDER_TARGET,
        0x8 => LAYOUT_UNORDERED_ACCESS,
        0x10 => LAYOUT_DEPTH_STENCIL_WRITE,
        0x20 => LAYOUT_DEPTH_STENCIL_READ,
        0x40 | 0x80 | 0xc0 => LAYOUT_SHADER_RESOURCE,
        0x400 => LAYOUT_COPY_DEST,
        0x800 => LAYOUT_COPY_SOURCE,
        0x1000 => LAYOUT_RESOLVE_DEST,
        0x2000 => LAYOUT_RESOLVE_SOURCE,
        0x100_0000 => LAYOUT_SHADING_RATE_SOURCE,
        // Several read states together: with the depth read, the direct
        // queue's (every host queue is one), which holds it.
        state if state & 0x20 != 0 => LAYOUT_DIRECT_GENERIC_READ,
        _ => LAYOUT_GENERIC_READ,
    }
}

/// Whether a texture in host layout `layout` may be used with `access`
/// (one of COPY_SOURCE, COPY_DEST, SHADER_RESOURCE) with no change of
/// layout, by the specification's table of the accesses each layout is
/// compatible with.
pub(crate) fn holds(layout: u32, access: u32) -> bool {
    match access {
        ACCESS_SHADER_RESOURCE => matches!(layout, 0 | 1 | 6 | 18 | 19 | 21),
        ACCESS_COPY_SOURCE => matches!(layout, 0 | 1 | 7 | 18 | 19 | 22),
        ACCESS_COPY_DEST => matches!(layout, 0 | 8 | 18 | 23),
        _ => false,
    }
}

/// Whether `D3D12_BARRIER_SUBRESOURCE_RANGE` `sub` covers flattened
/// `subresource` on a texture of `shape = [mips, slices, planes]`.
pub(crate) fn subresource_in_range(shape: [u32; 3], sub: [u32; 6], subresource: u32) -> bool {
    let [mips, slices, planes] = shape;
    let Some(total) = mips.checked_mul(slices).and_then(|n| n.checked_mul(planes)) else {
        return false;
    };
    if subresource >= total {
        return false;
    }
    if sub[1] == 0 {
        return sub[0] == u32::MAX || sub[0] == subresource;
    }
    let mip = subresource % mips;
    let slice = (subresource / mips) % slices;
    let plane = subresource / (mips * slices);
    mip >= sub[0]
        && mip < sub[0].saturating_add(sub[1])
        && slice >= sub[2]
        && slice < sub[2].saturating_add(sub[3])
        && plane >= sub[4]
        && plane < sub[4].saturating_add(sub[5])
}

/// Resolves the current host layout of flattened `subresource` starting from
/// `initial` and applying barrier `(sub, layout)` entries in recording order.
pub(crate) fn resolve_subresource_layout(
    shape: [u32; 3],
    initial: u32,
    entries: impl IntoIterator<Item = ([u32; 6], u32)>,
    subresource: u32,
) -> Option<u32> {
    let [mips, slices, planes] = shape;
    let total = mips.checked_mul(slices)?.checked_mul(planes)?;
    if subresource >= total {
        return None;
    }
    let mut layout = initial;
    for (sub, stated) in entries {
        if subresource_in_range(shape, sub, subresource) {
            layout = stated;
        }
    }
    Some(layout)
}

/// The texture barriers that take host texture `texture` of a title
/// texture, at a submission (ahead of or behind its lists: the layouts it
/// has are those of the lists submitted, `HostTexture::layouts`), to a
/// layout in which a list of the layer's may use it with `access`
/// ([`ACCESS_COPY_SOURCE`], [`ACCESS_COPY_DEST`] or, for a shader of the
/// layer's that reads it, [`ACCESS_SHADER_RESOURCE`]), and those that take
/// it back: none for a subresource whose layout holds the access. One in
/// no layout (the title's last barrier left it UNDEFINED) is taken from
/// and back to UNDEFINED with no access, as the specification asks.
pub(crate) fn bracket(texture: &crate::resource::HostTexture, access: u32) -> (Vec<Texture>, Vec<Texture>) {
    let mut there = Vec::new();
    let mut back = Vec::new();
    for (sub, layout) in texture.layouts() {
        if holds(layout, access) {
            continue;
        }
        let [to, from] = around(&texture.texture, sub, layout, access);
        there.push(to);
        back.push(from);
    }
    #[cfg(feature = "diagnostics")]
    stats::add(stats::BRACKETS, there.len() as u64);
    (there, back)
}

/// The two barriers that take the subresources `sub` of `texture` from
/// `layout` to the layout of `access` ([`ACCESS_COPY_SOURCE`],
/// [`ACCESS_COPY_DEST`] or [`ACCESS_SHADER_RESOURCE`]) and back.
pub(crate) fn around(texture: &ID3D12Resource, sub: [u32; 6], layout: u32, access: u32) -> [Texture; 2] {
    use windows::core::Interface;
    let (to, used) = match access {
        ACCESS_COPY_DEST => (LAYOUT_COPY_DEST, SYNC_COPY),
        ACCESS_SHADER_RESOURCE => (LAYOUT_SHADER_RESOURCE, SYNC_ALL_SHADING),
        _ => (LAYOUT_COPY_SOURCE, SYNC_COPY),
    };
    let resource = texture.as_raw();
    // (UNDEFINED holds no access, and is left and entered with no sync.)
    let (sync, held) = if layout == LAYOUT_UNDEFINED { (SYNC_NONE, ACCESS_NO_ACCESS) } else { (SYNC_ALL, ACCESS_COMMON) };
    [
        Texture { sync: [sync, used], access: [held, access], layout: [layout, to], resource, sub, flags: 0 },
        Texture { sync: [used, sync], access: [access, held], layout: [to, layout], resource, sub, flags: 0 },
    ]
}

/// Transitions all subresources of a `LAYOUT_SHADER_RESOURCE` texture into
/// `LAYOUT_UNORDERED_ACCESS` for compute writes and back to `LAYOUT_SHADER_RESOURCE`.
pub(crate) fn srv_to_uav_around(texture: &ID3D12Resource) -> [Texture; 2] {
    use windows::core::Interface;
    let resource = texture.as_raw();
    let sub = [u32::MAX, 0, 0, 0, 0, 0];
    [
        Texture {
            sync: [SYNC_ALL_SHADING, SYNC_COMPUTE_SHADING],
            access: [ACCESS_SHADER_RESOURCE, ACCESS_UNORDERED_ACCESS],
            layout: [LAYOUT_SHADER_RESOURCE, LAYOUT_UNORDERED_ACCESS],
            resource,
            sub,
            flags: 0,
        },
        Texture {
            sync: [SYNC_COMPUTE_SHADING, SYNC_ALL_SHADING],
            access: [ACCESS_UNORDERED_ACCESS, ACCESS_SHADER_RESOURCE],
            layout: [LAYOUT_UNORDERED_ACCESS, LAYOUT_SHADER_RESOURCE],
            resource,
            sub,
            flags: 0,
        },
    ]
}

/// Diagnostics (the pass recorder's and the capture's copies inside a
/// title list): the two barriers around a copy out of the first
/// subresource of title texture `texture` where a command of the title's
/// in the list just used it with legacy state `last`
/// (`crate::host::HostList::last_use`), by the layout that use needs: a
/// target's, an unordered access view's, a written depth plane's. None
/// where the layout holds the copy's read: any use that reads the texture
/// through a shader's view ([`side`]), and unordered access to a depth
/// texture, which is its twin's. (Not told apart: a depth view that
/// writes the stencil plane alone, which has the depth plane in a read
/// layout; a depth view that writes no plane and is not sampled, whose
/// layout, DEPTH_STENCIL_READ, does not hold the copy's read.)
#[cfg(feature = "diagnostics")]
pub(crate) fn read_first(texture: &ID3D12Resource, last: u32, depth: bool) -> Option<[Texture; 2]> {
    let layout = match last {
        0x4 => LAYOUT_RENDER_TARGET,
        0x8 if !depth => LAYOUT_UNORDERED_ACCESS,
        0x10 => LAYOUT_DEPTH_STENCIL_WRITE,
        _ => return None,
    };
    Some(around(texture, [0, 0, 0, 0, 0, 0], layout, ACCESS_COPY_SOURCE))
}

/// One `Barrier` call of the texture barriers `barriers` into `list`, a
/// list of the layer's own (nothing for none).
pub(crate) fn record_textures(list: &ID3D12GraphicsCommandList, barriers: &[Texture]) {
    record_with_textures(list, &[], barriers);
}

/// One `Barrier` call of the global barriers `globals` and the texture
/// barriers `textures` into `list`, a list of the layer's own (nothing for
/// none): where a list of ours has both to record with no command
/// between, one call where two would wait for the card twice.
pub(crate) fn record_with_textures(list: &ID3D12GraphicsCommandList, globals: &[Global], textures: &[Texture]) {
    if globals.is_empty() && textures.is_empty() {
        return;
    }
    match list.cast::<ID3D12GraphicsCommandList7>() {
        Ok(list7) => record(&list7, globals, textures),
        Err(e) => crate::host::fail(format_args!("a host list is no ID3D12GraphicsCommandList7 ({e})")),
    }
}

/// Ahead of copies in a list of ours that read what earlier work wrote, in
/// any way and any list before on the queue: all earlier work, every
/// access, before every copy behind it ([`Wait::CopyBefore`]'s barrier).
/// What the legacy UAV barrier of no resource ahead of such copies stood
/// for (which orders only unordered access before unordered access, and
/// so was a full wait only by the drivers' practice), as a global barrier
/// that folds into one `Barrier` call with the texture barriers beside it.
pub(crate) const COPY_BEFORE: Global = Global { sync: [SYNC_ALL, SYNC_COPY], access: [ACCESS_COMMON, ACCESS_COMMON] };

/// The barriers that take the whole of a depth texture from the common
/// layout to DEPTH_STENCIL_WRITE and back: around the pass that draws a
/// depth plane's twin into the plane (`crate::host::HostList::twin_out`),
/// where an entry takes the whole texture out of UNORDERED_ACCESS.
pub(crate) fn depth_written(texture: &crate::resource::HostTexture) -> [Texture; 2] {
    use windows::core::Interface;
    let resource = texture.texture.as_raw();
    let (common, write) = (LAYOUT_COMMON, LAYOUT_DEPTH_STENCIL_WRITE);
    [
        Texture {
            sync: [SYNC_ALL, SYNC_DEPTH_STENCIL],
            access: [ACCESS_COMMON, ACCESS_DEPTH_STENCIL_WRITE],
            layout: [common, write],
            resource,
            sub: WHOLE,
            flags: 0,
        },
        Texture {
            sync: [SYNC_DEPTH_STENCIL, SYNC_ALL],
            access: [ACCESS_DEPTH_STENCIL_WRITE, ACCESS_COMMON],
            layout: [write, common],
            resource,
            sub: WHOLE,
            flags: 0,
        },
    ]
}

/// A global barrier: sync before and after, access before and after
/// (`D3D12_GLOBAL_BARRIER`'s layout).
#[repr(C)]
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub(crate) struct Global {
    pub(crate) sync: [u32; 2],
    pub(crate) access: [u32; 2],
}

/// What a group of an unknown type or an entry with a value outside the
/// title's mappings becomes: everything before, everything after.
pub(crate) const FULL: Global = Global { sync: [SYNC_ALL, SYNC_ALL], access: [ACCESS_COMMON, ACCESS_COMMON] };

impl Global {
    /// Whether what follows it reads indirect arguments behind it: SyncAfter
    /// covers execute-indirect and AccessAfter names indirect arguments or
    /// any access (the test vkd3d-proton makes,
    /// `d3d12_barrier_invalidates_indirect_arguments`).
    pub(crate) fn orders_indirect(&self) -> bool {
        self.sync[1] & (SYNC_ALL | SYNC_EXECUTE_INDIRECT) != 0
            && (self.access[1] == ACCESS_COMMON || self.access[1] & ACCESS_INDIRECT_ARGUMENT != 0)
    }

    /// Whether D3D12 takes its access pair in a global barrier. A global
    /// barrier changes no texture's layout, so it "may not be used in
    /// transitions that otherwise would require a layout change"
    /// (Microsoft's D3D12EnhancedBarriers.md, "Global Barriers"; the debug
    /// layer's id 1331, and the list does not close): the accesses a
    /// texture can be given, before and after together, must be ones a
    /// single layout allows ([`LAYOUTS`]; that this is the runtime's test
    /// is read from its two refusals, DEPTH_STENCIL_WRITE to
    /// SHADER_RESOURCE and the rule for COMMON, not from the
    /// specification). Any access before (COMMON) goes with any after
    /// alone, and NO_ACCESS is no global barrier's.
    fn global_takes(&self) -> bool {
        let [before, after] = self.access;
        if before == ACCESS_COMMON || after == ACCESS_COMMON {
            return after == ACCESS_COMMON && before != ACCESS_NO_ACCESS;
        }
        if before == ACCESS_NO_ACCESS || after == ACCESS_NO_ACCESS {
            return false;
        }
        let textures = (before | after) & LAYOUTS.iter().fold(0, |all, l| all | l);
        LAYOUTS.iter().any(|layout| textures & !layout == 0)
    }

    /// One global barrier that orders everything `self` and `other` order
    /// (and the pairs across them: never less), where D3D12 takes it
    /// ([`Global::global_takes`]); `None` where it does not. Syncs OR (one
    /// with ALL is ALL); accesses OR, any access (COMMON) taking in every
    /// other and NO_ACCESS none; any access before goes with any after
    /// alone, so it widens the after to any as well.
    fn union(&self, other: &Global) -> Option<Global> {
        let sync = |i: usize| {
            let s = self.sync[i] | other.sync[i];
            if s & SYNC_ALL != 0 { SYNC_ALL } else { s }
        };
        let access = |i: usize| match (self.access[i], other.access[i]) {
            (ACCESS_COMMON, _) | (_, ACCESS_COMMON) => ACCESS_COMMON,
            (ACCESS_NO_ACCESS, a) | (a, ACCESS_NO_ACCESS) => a,
            (a, b) => a | b,
        };
        let mut g = Global { sync: [sync(0), sync(1)], access: [access(0), access(1)] };
        if g.access[0] == ACCESS_COMMON {
            g.access[1] = ACCESS_COMMON;
        }
        g.global_takes().then_some(g)
    }

    /// Whether its values are in the image of the title's mappings.
    fn known(&self) -> bool {
        let access = |a: u32| a == ACCESS_NO_ACCESS || a & !ACCESS_IMAGE == 0;
        self.sync.iter().all(|&s| s & !SYNC_IMAGE == 0) && self.access.iter().all(|&a| access(a))
    }

    #[cfg(feature = "diagnostics")]
    pub(crate) fn text(&self) -> String {
        format!(
            "sync {}>{} access {}>{}",
            sync_name(self.sync[0]),
            sync_name(self.sync[1]),
            access_name(self.access[0]),
            access_name(self.access[1])
        )
    }
}

#[cfg(feature = "diagnostics")]
const SYNC_NAMES: [(u32, &str); 19] = [
    (0x1, "ALL"),
    (0x2, "DRAW"),
    (0x4, "INDEX_INPUT"),
    (0x8, "VERTEX_SHADING"),
    (0x10, "PIXEL_SHADING"),
    (0x20, "DEPTH_STENCIL"),
    (0x40, "RENDER_TARGET"),
    (0x80, "COMPUTE_SHADING"),
    (0x100, "RAYTRACING"),
    (0x200, "COPY"),
    (0x400, "RESOLVE"),
    (0x800, "EXECUTE_INDIRECT"),
    (0x1000, "ALL_SHADING"),
    (0x2000, "NON_PIXEL_SHADING"),
    (0x4000, "EMIT_RTAS_POSTBUILD_INFO"),
    (0x8000, "CLEAR_UAV"),
    (0x80_0000, "BUILD_RTAS"),
    (0x100_0000, "COPY_RTAS"),
    (0x8000_0000, "SPLIT"),
];

#[cfg(feature = "diagnostics")]
const ACCESS_NAMES: [(u32, &str); 18] = [
    (0x1, "VERTEX_BUFFER"),
    (0x2, "CONSTANT_BUFFER"),
    (0x4, "INDEX_BUFFER"),
    (0x8, "RENDER_TARGET"),
    (0x10, "UNORDERED_ACCESS"),
    (0x20, "DEPTH_STENCIL_WRITE"),
    (0x40, "DEPTH_STENCIL_READ"),
    (0x80, "SHADER_RESOURCE"),
    (0x100, "STREAM_OUTPUT"),
    (0x200, "INDIRECT_ARGUMENT"),
    (0x400, "COPY_DEST"),
    (0x800, "COPY_SOURCE"),
    (0x1000, "RESOLVE_DEST"),
    (0x2000, "RESOLVE_SOURCE"),
    (0x4000, "RTAS_READ"),
    (0x8000, "RTAS_WRITE"),
    (0x1_0000, "SHADING_RATE_SOURCE"),
    (0x8000_0000, "NO_ACCESS"),
];

/// The names of the bits of `value`, joined by `|`; bits without a name in
/// hex; `zero` for none.
#[cfg(feature = "diagnostics")]
fn bit_names(value: u32, names: &[(u32, &str)], zero: &str) -> String {
    if value == 0 {
        return zero.to_owned();
    }
    let mut text = String::new();
    let mut left = value;
    for &(bit, name) in names {
        if value & bit != 0 {
            if !text.is_empty() {
                text.push('|');
            }
            text.push_str(name);
            left &= !bit;
        }
    }
    if left != 0 {
        if !text.is_empty() {
            text.push('|');
        }
        text.push_str(&format!("{left:#x}"));
    }
    text
}

#[cfg(feature = "diagnostics")]
fn sync_name(sync: u32) -> String {
    bit_names(sync, &SYNC_NAMES, "NONE")
}

#[cfg(feature = "diagnostics")]
fn access_name(access: u32) -> String {
    bit_names(access, &ACCESS_NAMES, "COMMON")
}

#[cfg(feature = "diagnostics")]
fn layout_name(layout: u32) -> String {
    if layout == u32::MAX { "UNDEFINED".to_owned() } else { layout.to_string() }
}

/// What a title call states, read.
#[derive(Default)]
pub(crate) struct Read {
    /// Entries kept, as global barriers, in the title's order.
    pub(crate) kept: Vec<Global>,
    /// Entries dropped: SyncBefore NONE; SyncAfter NONE (SyncBefore not).
    pub(crate) dropped: [u32; 2],
    /// Whether a kept entry orders execute-indirect after it
    /// ([`Global::orders_indirect`]).
    pub(crate) orders_indirect: bool,
    /// Kept entries given the clamp's read ([`Read::widen`]).
    widened: u32,
    /// Kept entries given any access ([`Read::host_access`]).
    any_access: u32,
    /// The call's texture entries as barriers on the host textures, in the
    /// title's order ([`Read::texture`]), and the host textures they
    /// borrow.
    textures: Vec<Texture>,
    copies: Vec<std::sync::Arc<crate::resource::HostTexture>>,
    /// Each of `copies`, by its host texture's pointer ([`copy_slot`]):
    /// kept only once `copies` grows past [`COPY_LINEAR`].
    copy_at: crate::host::FastMap<usize, usize>,
    /// What each of `textures` says of its texture to the list
    /// (`crate::host::HostList::stated`): its place in `copies`, and
    /// whether the entry goes to a layout the title writes it in.
    says: Vec<(usize, bool)>,
    /// The entries that take a depth texture with a colour twin into
    /// UNORDERED_ACCESS (true) or out of it: the texture's place in
    /// `copies`, its twin and the entry's subresource range. The twin is
    /// given what the depth texture holds behind the first kind, the depth
    /// texture what the twin holds ahead of the second (not where the
    /// other layout is UNDEFINED: nothing is held).
    twins: Vec<(bool, usize, std::sync::Arc<crate::resource::Twin>, [u32; 6])>,
    /// Texture entries whose texture has no host texture (the host refused
    /// it): not passed.
    refused: u32,
    /// The call is on a direct list (set before [`read`]): the only kind a
    /// target can be cleared on.
    direct: bool,
    /// The entries whose texture is cleared to zeros ([`clears_unwritten`]):
    /// the place in `textures` and the side (layout, access, sync) the title
    /// named, which a second barrier takes it on to.
    zeroing: Vec<(usize, (u32, u32, u32))>,
    /// Diagnostics: what the call's texture entries that name a whole
    /// texture state of its layout, one entry a texture in the title's
    /// order: the resource and the layout its last entry goes to; and the
    /// textures of the entries that name a range ([`stated`]).
    #[cfg(feature = "diagnostics")]
    told: Vec<(usize, u32)>,
    #[cfg(feature = "diagnostics")]
    ranged_named: Vec<usize>,
}

/// The groups of a title call `(count, groups)`, read into `read` (emptied
/// first). A group of an unknown type or with a record count outside
/// 1..=1024, a call of more than 256 groups, and an entry with a value
/// outside the title's mappings, become [`FULL`] (counted).
pub(crate) fn read(count: u32, groups: *const u8, read: &mut Read) {
    read.kept.clear();
    read.dropped = [0; 2];
    read.orders_indirect = false;
    read.widened = 0;
    read.any_access = 0;
    read.textures.clear();
    read.copies.clear();
    read.copy_at.clear();
    read.says.clear();
    read.twins.clear();
    read.refused = 0;
    read.zeroing.clear();
    #[cfg(feature = "diagnostics")]
    {
        read.told.clear();
        read.ranged_named.clear();
    }
    if groups.is_null() || count > MOST_GROUPS {
        #[cfg(feature = "diagnostics")]
        stats::add(stats::UNKNOWN_GROUPS, 1);
        read.keep(FULL);
    } else {
        // SAFETY: the title passes `count` groups.
        let groups = unsafe { std::slice::from_raw_parts(groups.cast::<Group>(), count as usize) };
        #[cfg(feature = "diagnostics")]
        let mut pairs = stats::PAIRS.lock().unwrap_or_else(|e| e.into_inner());
        #[cfg(feature = "diagnostics")]
        let pairs = pairs.get_or_insert_with(Default::default);
        #[cfg(feature = "diagnostics")]
        let mut objects = stats::OBJECTS.lock().unwrap_or_else(|e| e.into_inner());
        #[cfg(feature = "diagnostics")]
        let objects = objects.get_or_insert_with(Default::default);
        for group in groups {
            if group.records.is_null() || group.count == 0 || group.count > MOST_RECORDS {
                #[cfg(feature = "diagnostics")]
                stats::add(stats::UNKNOWN_GROUPS, 1);
                read.keep(FULL);
                continue;
            }
            match group.kind {
                GROUP_BUFFER => {
                    // SAFETY: the group holds `count` buffer barriers.
                    let records = unsafe {
                        std::slice::from_raw_parts(group.records.cast::<BufferRecord>(), group.count as usize)
                    };
                    #[cfg(feature = "diagnostics")]
                    stats::add(stats::BUFFER_ENTRIES, u64::from(group.count));
                    for r in records {
                        let g = Global { sync: r.sync, access: r.access };
                        #[cfg(feature = "diagnostics")]
                        {
                            *pairs.entry(g).or_insert(0) += 1;
                            *objects.entry(r.resource).or_insert(0) += 1;
                        }
                        read.take(g);
                    }
                }
                GROUP_TEXTURE => {
                    // SAFETY: the group holds `count` texture barriers.
                    let records = unsafe {
                        std::slice::from_raw_parts(group.records.cast::<TextureRecord>(), group.count as usize)
                    };
                    #[cfg(feature = "diagnostics")]
                    stats::add(stats::TEXTURE_ENTRIES, u64::from(group.count));
                    for r in records {
                        #[cfg(feature = "diagnostics")]
                        {
                            *pairs.entry(Global { sync: r.sync, access: r.access }).or_insert(0) += 1;
                            if r.sub[1] != 0 || r.sub[0] != ALL_SUBRESOURCES {
                                read.ranged_named.push(r.resource);
                            } else if let Some(t) = read.told.iter_mut().find(|t| t.0 == r.resource) {
                                t.1 = r.layout[1];
                            } else {
                                read.told.push((r.resource, r.layout[1]));
                            }
                        }
                        read.texture(r);
                    }
                }
                _ => {
                    #[cfg(feature = "diagnostics")]
                    stats::add(stats::UNKNOWN_GROUPS, 1);
                    read.keep(FULL);
                }
            }
        }
    }
    #[cfg(feature = "diagnostics")]
    {
        stats::add(stats::PASSED, read.kept.len() as u64);
        stats::add(stats::DROPPED_BEFORE, u64::from(read.dropped[0]));
        stats::add(stats::DROPPED_AFTER, u64::from(read.dropped[1]));
        stats::add(stats::CALLS, 1);
        stats::add(stats::TEXTURES_PASSED, read.textures.len() as u64);
        stats::add(stats::TEXTURES_REFUSED, u64::from(read.refused));
        if read.kept.is_empty() && read.textures.is_empty() {
            stats::add(stats::EMPTY_CALLS, 1);
        }
        if read.orders_indirect {
            stats::add(stats::CALLS_ORDERING_INDIRECT, 1);
        }
    }
}

/// How many host textures a call's entries name before [`copy_slot`]'s
/// linear scan of `copies` is replaced by the pointer-keyed map: a handful
/// of entries is looked up by a scan cheaper than a map's hash and probes.
const COPY_LINEAR: usize = 8;

/// [`Read::texture`]'s place of host texture `copy` in `copies`: its index,
/// or appended (its last index). Matches by pointer identity, as
/// [`std::sync::Arc::ptr_eq`] does, so two clones of one texture share a
/// slot while equal-looking distinct textures do not. A few copies are
/// scanned linearly; past [`COPY_LINEAR`] the pointer-keyed map `at` (kept
/// in step with `copies`, and emptied with it) answers in O(1). The append
/// order is unchanged, so indices match what the linear scan would give.
fn copy_slot<T>(
    copies: &mut Vec<std::sync::Arc<T>>,
    at: &mut crate::host::FastMap<usize, usize>,
    copy: &std::sync::Arc<T>,
) -> usize {
    let n = copies.len();
    if n < COPY_LINEAR {
        if let Some(i) = copies.iter().position(|c| std::sync::Arc::ptr_eq(c, copy)) {
            return i;
        }
        copies.push(copy.clone());
        return n;
    }
    if at.is_empty() {
        at.extend(copies.iter().enumerate().map(|(i, c)| (std::sync::Arc::as_ptr(c) as usize, i)));
    }
    let key = std::sync::Arc::as_ptr(copy) as usize;
    if let Some(&i) = at.get(&key) {
        return i;
    }
    at.insert(key, n);
    copies.push(copy.clone());
    n
}

impl Read {
    /// The kept entries that order execute-indirect after them also order
    /// the clamp's read of the record, a compute shader's (`crate::indirect`)
    /// that stands between them and the fetch: SyncAfter EXECUTE_INDIRECT gets
    /// COMPUTE_SHADING, AccessAfter INDIRECT_ARGUMENT gets SHADER_RESOURCE.
    /// (vkd3d-proton's mapping of the two has both already; D3D12 does not
    /// promise it.)
    fn widen(&mut self) {
        for g in &mut self.kept {
            let before = *g;
            if g.sync[1] & SYNC_EXECUTE_INDIRECT != 0 {
                g.sync[1] |= SYNC_COMPUTE_SHADING;
            }
            if g.access[1] & ACCESS_INDIRECT_ARGUMENT != 0 {
                g.access[1] |= ACCESS_SHADER_RESOURCE;
            }
            self.widened += u32::from(*g != before);
        }
    }

    /// The kept entries whose access pair D3D12 refuses in a global barrier
    /// ([`Global::global_takes`]: the title states them of one buffer)
    /// keep their syncs, which order, and name any access before and
    /// after.
    fn host_access(&mut self) {
        for g in &mut self.kept {
            if !g.global_takes() {
                g.access = [ACCESS_COMMON, ACCESS_COMMON];
                self.any_access += 1;
            }
        }
        #[cfg(feature = "diagnostics")]
        stats::add(stats::ANY_ACCESS, u64::from(self.any_access));
    }

    /// Folds the global barriers of one `Barrier` call (all entries in a
    /// single Enhanced `Barrier` call execute concurrently, so their order
    /// says nothing): any entry with `FULL` is `FULL` alone; otherwise each
    /// entry is ORed into the first one before it whose union D3D12 still
    /// takes ([`Global::union`]), else kept as one more: one global barrier
    /// where the accesses fit one layout, more only where they do not.
    /// Every entry's ordering is kept or widened, never narrowed.
    /// Opt out with `LARP_DEDUP_BARRIERS=0`.
    fn dedup_globals(&mut self) {
        dedup_globals_in(&mut self.kept);
    }

    /// One texture entry of a group, as a barrier on the texture's host
    /// texture (made now if it is not: the module's notes), with what it
    /// says to the list and to the texture's twin.
    fn texture(&mut self, r: &TextureRecord) {
        use windows::core::Interface;
        let resource = r.resource as crate::object::This;
        let Some((copy, twin)) = (!resource.is_null()).then(|| crate::resource::host_side(resource)).flatten() else {
            self.refused += 1;
            return;
        };
        // A texture of the layer's own (an object at a loaded handle,
        // `crate::resource::HostTexture::rest`): its uses move it.
        if copy.rest().is_some() {
            return;
        }
        let depth_unordered = crate::resource::depth_and_unordered(resource);
        let [before, mut after] = [0, 1].map(|i| side(r.layout[i], r.access[i], r.sync[i], depth_unordered));
        // Keep the host layout when the title takes an RR G-buffer guide target or
        // Beer RR water/glass surface to UNDEFINED without DISCARD so NVIDIA drivers
        // do not invalidate DCC metadata before DLSS Ray Reconstruction samples them.
        if r.layout[1] == LAYOUT_UNDEFINED
            && r.layout[0] != LAYOUT_UNDEFINED
            && let Some(slot) = crate::rr::gbuffer::guide_slot(r.resource)
                .or_else(|| crate::rrraw::guides::surfaces::tracked_surface(r.resource).then_some(3))
        {
            let aliased = crate::resource::alias_of(resource).is_some();
            let kept = crate::rr::gbuffer::keeps_guide_layout(r.layout, r.flags, true, copy.pooled(), aliased);
            if slot < 3 {
                crate::rr::gbuffer::guide_discarded(slot, r.layout, kept);
            }
            if kept {
                after = (before.0, ACCESS_NO_ACCESS, SYNC_NONE);
            }
        }
/// Whether unwritten pooled render targets are cleared to zero before a read
/// (`LARP_CLEAR_POOLED_RT`). Defaults ON only on <= 8 GiB VRAM GPUs where
/// aggressive pool reuse can expose stale pixels (colored blocks / water
/// fringes), and OFF on > 8 GiB GPUs to avoid the ~3% 4K bandwidth cost.
fn clear_pooled_rt_enabled() -> bool {
    static ENABLED: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ENABLED.get_or_init(|| {
        if let Ok(v) = std::env::var("LARP_CLEAR_POOLED_RT") {
            let t = v.trim();
            if t == "1" || t.eq_ignore_ascii_case("on") || t.eq_ignore_ascii_case("true") {
                return true;
            }
            if t == "0" || t.eq_ignore_ascii_case("off") || t.eq_ignore_ascii_case("false") {
                return false;
            }
        }
        crate::host::host().is_some_and(|h| {
            let mem = h.adapter_memory();
            mem > 0 && mem <= 8u64 << 30
        })
    })
}

        // A target of the pool's heap the title reads unwritten: cleared
        // between this barrier, which takes it to RENDER_TARGET, and a
        // second to the layout the title named.
        let mut zeroed = false;
        if self.direct
            && clear_pooled_rt_enabled()
            && r.layout[0] == LAYOUT_UNDEFINED
            && copy.pooled()
        {
            // SAFETY: a plain query on a live resource.
            let d = unsafe { copy.texture.GetDesc() };
            if clears_unwritten(r.layout, r.flags, d.Flags.0 as u32, d.Dimension.0, d.SampleDesc.Count, d.Format.0 as u32) {
                self.zeroing.push((self.textures.len(), after));
                after = (LAYOUT_RENDER_TARGET, ACCESS_RENDER_TARGET, SYNC_RENDER_TARGET);
                zeroed = true;
            }
        }
        let at = copy_slot(&mut self.copies, &mut self.copy_at, &copy);
        if let Some(twin) = twin {
            let [from, to] = r.layout;
            let (emit_global, into_twin) = twin_barrier_actions(from, to, r.flags);
            if emit_global {
                // The shaders' unordered access is the twin's, a texture the
                // entry does not name: its sync and access also as a global
                // barrier when entering, leaving, or staying in a twin
                // layout, which orders the twin's writes and reads as the
                // entry orders the depth texture's.
                self.take(Global { sync: r.sync, access: r.access });
            }
            if let Some(into_twin) = into_twin {
                self.twins.push((into_twin, at, twin, r.sub));
            }
        }
        self.textures.push(Texture {
            sync: [before.2, after.2],
            access: [before.1, after.1],
            layout: [before.0, after.0],
            resource: copy.texture.as_raw(),
            sub: r.sub,
            flags: r.flags,
        });
        self.says.push((at, zeroed || written_layout(r.layout[1])));
    }

    fn keep(&mut self, g: Global) {
        self.orders_indirect |= g.orders_indirect();
        self.kept.push(g);
    }

    /// One entry of a group: kept, dropped, or made [`FULL`].
    fn take(&mut self, g: Global) {
        if !g.known() {
            #[cfg(feature = "diagnostics")]
            stats::add(stats::UNKNOWN_VALUES, 1);
            self.keep(FULL);
        } else if g.sync[0] == SYNC_NONE {
            self.dropped[0] += 1;
        } else if g.sync[1] == SYNC_NONE {
            self.dropped[1] += 1;
        } else {
            self.keep(g);
        }
    }
}

/// How many kept entries are checked for a duplicate by a linear scan
/// before a set is built: a handful of entries scans cheaper than a map's
/// hash and probes, past which [`dedup_globals_in`] keeps a counted set.
const DEDUP_LINEAR: usize = 8;

/// [`Read::dedup_globals`] of the global barriers `kept` of one `Barrier`
/// call.
fn dedup_globals_in(kept: &mut Vec<Global>) {
    if !folding() || kept.len() <= 1 {
        return;
    }
    if kept.contains(&FULL) {
        kept.clear();
        kept.push(FULL);
        return;
    }
    let mut write = 0;
    // The exact values now in `kept[..write]`, counted (the union fold
    // replaces an entry's value, so a set of bare membership would misread
    // a value the fold just widened). Built only once `write` passes
    // [`DEDUP_LINEAR`], when the linear duplicate scan is no longer cheap.
    let mut seen: Option<crate::host::FastMap<Global, u32>> = None;
    for read in 0..kept.len() {
        let g = kept[read];
        let duplicate = if write <= DEDUP_LINEAR {
            kept[..write].contains(&g)
        } else {
            let seen = seen.get_or_insert_with(|| {
                let mut seen = crate::host::FastMap::default();
                for &v in &kept[..write] {
                    *seen.entry(v).or_insert(0) += 1;
                }
                seen
            });
            seen.contains_key(&g)
        };
        if duplicate {
            continue;
        }
        match (0..write).find_map(|w| kept[w].union(&g).map(|u| (w, u))) {
            Some((w, u)) => {
                if let Some(seen) = &mut seen {
                    let v = kept[w];
                    if u != v {
                        // The value at `w` is replaced by its union with
                        // `g`: `v`'s count drops, `u`'s rises.
                        match seen.entry(v) {
                            std::collections::hash_map::Entry::Occupied(e) if *e.get() == 1 => {
                                e.remove();
                            }
                            std::collections::hash_map::Entry::Occupied(mut e) => *e.get_mut() -= 1,
                            std::collections::hash_map::Entry::Vacant(_) => {}
                        }
                        *seen.entry(u).or_insert(0) += 1;
                    }
                }
                kept[w] = u;
            }
            None => {
                kept[write] = g;
                if let Some(seen) = &mut seen {
                    *seen.entry(g).or_insert(0) += 1;
                }
                write += 1;
            }
        }
    }
    kept.truncate(write);
}

/// The ops line of a title call `(count, groups)` that [`read`] read into
/// `read`: each entry in the title's order, then what was kept, and what the
/// host was given (`recorded`).
#[cfg(feature = "diagnostics")]
pub(crate) fn describe(count: u32, groups: *const u8, read: &Read, recorded: &str) -> String {
    let mut text = String::from("title barriers:");
    if groups.is_null() || count > MOST_GROUPS {
        text.push_str(&format!(" {count} groups at {groups:?}: not read"));
    } else {
        // SAFETY: as in `read`.
        let groups = unsafe { std::slice::from_raw_parts(groups.cast::<Group>(), count as usize) };
        let mut first = true;
        for group in groups {
            let mut entry = |s: String| {
                text.push_str(if first { " " } else { "; " });
                text.push_str(&s);
                first = false;
            };
            match group.kind {
                _ if group.records.is_null() || group.count == 0 || group.count > MOST_RECORDS => {
                    entry(format!("group of type {} with {} records: not read", group.kind, group.count))
                }
                GROUP_BUFFER => {
                    // SAFETY: as in `read`.
                    let records = unsafe {
                        std::slice::from_raw_parts(group.records.cast::<BufferRecord>(), group.count as usize)
                    };
                    for r in records {
                        let range = if (r.offset, r.size) == (0, u64::MAX) {
                            String::new()
                        } else {
                            format!(" range {:#x}+{:#x}", r.offset, r.size)
                        };
                        entry(format!(
                            "buffer {:#x}{range} {}",
                            r.resource,
                            Global { sync: r.sync, access: r.access }.text()
                        ));
                    }
                }
                GROUP_TEXTURE => {
                    // SAFETY: as in `read`.
                    let records = unsafe {
                        std::slice::from_raw_parts(group.records.cast::<TextureRecord>(), group.count as usize)
                    };
                    for r in records {
                        let s = r.sub;
                        entry(format!(
                            "texture {:#x} sub {}+{} {}+{} plane {}+{} {} layout {}>{} flags {:#x}",
                            r.resource,
                            s[0],
                            s[1],
                            s[2],
                            s[3],
                            s[4],
                            s[5],
                            Global { sync: r.sync, access: r.access }.text(),
                            layout_name(r.layout[0]),
                            layout_name(r.layout[1]),
                            r.flags
                        ));
                    }
                }
                kind => entry(format!("group of unknown type {kind} with {} records", group.count)),
            }
        }
    }
    let widened = if read.widened > 0 {
        format!(" ({} given COMPUTE_SHADING / SHADER_RESOURCE for the clamp's read)", read.widened)
    } else {
        String::new()
    };
    let widened = if read.any_access > 0 {
        format!("{widened} ({} given any access: pairs no global barrier takes)", read.any_access)
    } else {
        widened
    };
    text.push_str(&format!(
        " -> {} global{widened}, {} dropped (SyncBefore NONE {}, SyncAfter NONE {}){}; {recorded}",
        read.kept.len(),
        read.dropped[0] + read.dropped[1],
        read.dropped[0],
        read.dropped[1],
        if read.orders_indirect { ", orders execute-indirect" } else { "" },
    ));
    text
}

/// A wait of the layer's own: what follows it, and why.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Wait {
    /// After the clamp's dispatch, before the executions read its scratch
    /// (`crate::indirect`).
    ClampAfter,
    /// Before a copy on the card (`crate::list` `copy_owned`, the texture
    /// and buffer copies of memory the GPU owns).
    CopyBefore,
    /// Between the two copies through a list buffer of `copy_owned`.
    CopyBetween,
    /// After a copy on the card.
    CopyAfter,
    /// Before a copy of constants into a list's constants buffer
    /// (`crate::host::HostList::card_constants_at`): [`Wait::CopyBefore`]'s
    /// barrier, none right behind other such copies alone.
    ConstantsBefore,
    /// After a copy of constants into a list's constants buffer:
    /// [`Wait::CopyAfter`]'s barrier, held as it is.
    ConstantsAfter,
    /// Before an indirect draw of the distant windows' emissive mask
    /// (`PS_DistantWindowEmissivesDeferred`, `LARP_WINDOW_FENCE`, #4360):
    /// its culling dispatch wrote both the arguments and what the shaders read.
    WindowMask,
    /// Before the byte dump's copies (`LARP_DUMP_DRAW_BYTES`).
    #[cfg(feature = "diagnostics")]
    Dump,
}

impl Wait {
    /// The global barrier it is: from the accesses that may have written
    /// what follows reads, to the access that follows.
    /// - After the clamp: its compute writes before; the fetch after.
    /// - Before a copy: earlier accesses, including copies and uploads
    ///   recorded outside this helper; the copy after, named by its sync.
    /// - Between the two copies through a list buffer: the first copy's
    ///   read of a range the second writes.
    /// - After a copy: its reads and writes before; anything after.
    /// - Before the dump's copies: anything before; the copies after.
    ///
    /// A global barrier whose access before is any (COMMON) has any after:
    /// D3D12 refuses another (the list does not close; vkd3d-proton takes
    /// it), so such a wait names what follows by its sync.
    fn global(self) -> Global {
        match self {
            Wait::ClampAfter => Global {
                sync: [SYNC_COMPUTE_SHADING, SYNC_EXECUTE_INDIRECT],
                access: [ACCESS_UNORDERED_ACCESS, ACCESS_INDIRECT_ARGUMENT],
            },
            Wait::CopyBefore | Wait::ConstantsBefore => COPY_BEFORE,
            Wait::CopyBetween => Global { sync: [SYNC_COPY, SYNC_COPY], access: [ACCESS_COPY_SOURCE, ACCESS_COPY_DEST] },
            Wait::CopyAfter | Wait::ConstantsAfter => {
                Global { sync: [SYNC_COPY, SYNC_ALL], access: [ACCESS_COPY_SOURCE | ACCESS_COPY_DEST, ACCESS_COMMON] }
            }
            Wait::WindowMask => Global {
                sync: [SYNC_COMPUTE_SHADING, SYNC_EXECUTE_INDIRECT | SYNC_ALL_SHADING],
                access: [ACCESS_UNORDERED_ACCESS, ACCESS_INDIRECT_ARGUMENT | ACCESS_SHADER_RESOURCE],
            },
            #[cfg(feature = "diagnostics")]
            Wait::Dump => Global { sync: [SYNC_ALL, SYNC_COPY], access: [ACCESS_COMMON, ACCESS_COMMON] },
        }
    }

    #[cfg(feature = "diagnostics")]
    fn name(self) -> &'static str {
        match self {
            Wait::ClampAfter => "after a clamp",
            Wait::CopyBefore => "before a copy on the card",
            Wait::CopyBetween => "between the copies through a list buffer",
            Wait::CopyAfter => "after a copy on the card",
            Wait::ConstantsBefore => "before a copy of constants on the card",
            Wait::ConstantsAfter => "after a copy of constants on the card",
            Wait::WindowMask => "before a distant window draw",
            Wait::Dump => "before the dump's copies of the draw above",
        }
    }

    #[cfg(feature = "diagnostics")]
    fn site(self) -> usize {
        match self {
            Wait::ClampAfter => stats::SITE_CLAMP_AFTER,
            Wait::CopyBefore | Wait::ConstantsBefore => stats::SITE_COPY_BEFORE,
            Wait::CopyBetween => stats::SITE_COPY_BETWEEN,
            Wait::CopyAfter | Wait::ConstantsAfter => stats::SITE_COPY_AFTER,
            Wait::WindowMask => stats::SITE_WINDOW_MASK,
            Wait::Dump => stats::SITE_DUMP,
        }
    }
}

/// Records the wait `wait` of the layer's own into `list`: its global
/// barrier ([`Wait::global`]), the copies' folded where copies follow one
/// another ([`copy_wait`]).
pub(crate) fn wait(list: &HostList, wait: Wait) {
    list.noted_barrier();
    let global = copy_wait(&list.list, wait);
    #[cfg(feature = "diagnostics")]
    {
        let line = || match global {
            Some(g) if g == wait.global() => format!("wait (ours, {}): global {}", wait.name(), g.text()),
            Some(g) => format!("wait (ours, {}, with what was held folded in): global {}", wait.name(), g.text()),
            None if wait == Wait::ConstantsBefore => {
                format!("wait (ours, {}): none, behind copies of constants alone", wait.name())
            }
            None => format!("wait (ours, {}): held for what follows", wait.name()),
        };
        if wait == Wait::Dump {
            // (Not the dump's draw's number for what follows.)
            crate::capture::keep_last_op(|| list.note_op(line));
        } else {
            list.note_op(line);
        }
        recorded(list, wait.site());
    }
    #[cfg(feature = "diagnostics")]
    crate::passes::by(wait.site());
    if let Some(global) = global {
        record(list.list.raw7(), &[global], &[]);
    }
}

/// Between two copies on the card with nothing recorded between them: the
/// copies after wait on the copies before (read after write, write after
/// write and write after read of any range), and on nothing else. What came
/// before the first copy was waited on by its [`Wait::CopyBefore`], whose
/// sync after (copy) holds every copy behind it, the second too.
pub(crate) const COPY_TO_COPY: Global = Global {
    sync: [SYNC_COPY, SYNC_COPY],
    access: [ACCESS_COPY_SOURCE | ACCESS_COPY_DEST, ACCESS_COPY_SOURCE | ACCESS_COPY_DEST],
};

/// The global barrier to record now for `wait` on `list`, if any:
/// - [`Wait::CopyAfter`] and [`Wait::ConstantsAfter`] are held back on the
///   list (none now): what is recorded next records it first
///   ([`crate::host::Recorder`]),
/// - [`Wait::CopyBefore`] behind a held one (only copies' waits were
///   recorded since the copy) is [`COPY_TO_COPY`] in place of the two,
/// - [`Wait::ConstantsBefore`] behind one held after copies of constants
///   alone is nothing: those copies read host copies and wrote only fresh
///   ranges of the list's constants buffer, which no copy reads, so the
///   next copy of constants (reading a host copy, writing another fresh
///   range) has no hazard with them, and the wait after it, held again,
///   orders all of them before what follows. Behind one held after any
///   other copy it is [`COPY_TO_COPY`], as for [`Wait::CopyBefore`]: that
///   copy may have written the host copy this one reads.
/// - [`Wait::CopyBefore`] and [`Wait::ConstantsBefore`] behind a held
///   global barrier ([`Held::Global`]: the title's, with nothing recorded
///   since) are one global barrier of the two ([`fold_now`]).
/// - any other records a held one first, then its own.
fn copy_wait(list: &crate::host::Recorder, wait: Wait) -> Option<Global> {
    use crate::host::{HELD_CONSTANTS, HELD_COPY};
    match wait {
        Wait::CopyAfter | Wait::ConstantsAfter => {
            // (Nothing is held here: the copy went through the list, which
            // records what was. A global left from a recording thrown away
            // goes, [`forget_held_global`].)
            list.flush();
            forget_held_global(list);
            list.hold_copy_after(if wait == Wait::CopyAfter { HELD_COPY } else { HELD_CONSTANTS });
            None
        }
        Wait::CopyBefore | Wait::ConstantsBefore => match take_held(list) {
            Held::None => Some(wait.global()),
            Held::Copy(HELD_CONSTANTS) if wait == Wait::ConstantsBefore => None,
            Held::Copy(_) => Some(COPY_TO_COPY),
            held @ (Held::Global(_) | Held::Batch(_)) => Some(fold_now(list, held, wait.global())),
        },
        _ => {
            list.flush();
            Some(wait.global())
        }
    }
}

/// Records what is held back on `list7`, of kind `held`
/// ([`crate::host::Recorder::flush`], which took it): a held global
/// barrier ([`hold_global`]), a held batch ([`hold_batch`]), else a
/// copy's [`Wait::CopyAfter`].
pub(crate) fn record_held(list7: &ID3D12GraphicsCommandList7, held: u8) {
    let key = list7.as_raw() as usize;
    match held {
        HELD_BATCH => {
            let b = take_held_batch(key).unwrap_or_else(Batch::full);
            record_batch(list7, &b);
        }
        HELD_GLOBAL => record(list7, &[take_held_global(key).unwrap_or(FULL)], &[]),
        HELD_BUILDS => {
            take_held_builds(key);
            record(list7, &[BUILDS_AFTER], &[]);
        }
        _ => record(list7, &[Wait::CopyAfter.global()], &[]),
    }
}

/// Drops what is held for `list7` in the tables here ([`HELD_GLOBALS`],
/// [`HELD_BATCHES`], [`HELD_TOUCHED`]): its recording was thrown away
/// (`crate::host::HostList::open`), and a batch's textures are held by
/// the list only until then.
pub(crate) fn forget_held(list7: &ID3D12GraphicsCommandList7) {
    let key = list7.as_raw() as usize;
    take_held_global(key);
    take_held_batch(key);
    take_held_builds(key);
}

/// The held state of a [`crate::host::Recorder`] for a global barrier
/// held back on it: its value is in [`HELD_GLOBALS`]. (The host's own are
/// `crate::host::HELD_NONE`, `HELD_COPY`, `HELD_CONSTANTS`.)
const HELD_GLOBAL: u8 = 3;
/// The held state for a batch of barriers held back ([`hold_batch`]):
/// its value is in [`HELD_BATCHES`].
const HELD_BATCH: u8 = 4;
const _: () = assert!(
    HELD_GLOBAL != crate::host::HELD_NONE
        && HELD_GLOBAL != crate::host::HELD_COPY
        && HELD_GLOBAL != crate::host::HELD_CONSTANTS
        && HELD_BATCH != crate::host::HELD_NONE
        && HELD_BATCH != crate::host::HELD_COPY
        && HELD_BATCH != crate::host::HELD_CONSTANTS
        && HELD_BATCH != HELD_GLOBAL
);
/// The held state for a copy's [`Wait::CopyAfter`] behind buffer copies
/// whose bytes are known ([`copy_after`]): `crate::host::HELD_COPY` in
/// every way, with the copies' spans in the list's
/// [`crate::host::Recorder::copy_spans`].
pub(crate) const HELD_COPY_SPANS: u8 = 5;
const _: () = assert!(
    HELD_COPY_SPANS != crate::host::HELD_NONE
        && HELD_COPY_SPANS != crate::host::HELD_COPY
        && HELD_COPY_SPANS != crate::host::HELD_CONSTANTS
        && HELD_COPY_SPANS != HELD_GLOBAL
        && HELD_COPY_SPANS != HELD_BATCH
);

/// The held state for the wait after ray-tracing builds ([`builds_after`]):
/// [`BUILDS_AFTER`] in every way, with what the builds touched in
/// [`HELD_TOUCHED`].
const HELD_BUILDS: u8 = 6;
const _: () = assert!(
    HELD_BUILDS != crate::host::HELD_NONE
        && HELD_BUILDS != crate::host::HELD_COPY
        && HELD_BUILDS != crate::host::HELD_CONSTANTS
        && HELD_BUILDS != HELD_GLOBAL
        && HELD_BUILDS != HELD_BATCH
        && HELD_BUILDS != HELD_COPY_SPANS
);

/// The wait after ray-tracing builds and the passes of ours beside them: all
/// they wrote (structures, scratch, compacted sizes, copies of positions)
/// before everything after, read or written in any way. No less than the
/// legacy unordered-access barrier of no resource it stands for, which orders
/// shaders' and builds' unordered access alone.
pub(crate) const BUILDS_AFTER: Global = Global {
    sync: [SYNC_ALL_SHADING | SYNC_POSTBUILD_INFO | SYNC_BUILD_STRUCTURE | SYNC_COPY_STRUCTURE, SYNC_ALL],
    access: [ACCESS_UNORDERED_ACCESS | ACCESS_STRUCTURE_WRITE, ACCESS_COMMON],
};

/// What the builds behind a held [`BUILDS_AFTER`] touched, by the list's
/// `ID3D12GraphicsCommandList7` pointer, as [`HELD_GLOBALS`].
static HELD_TOUCHED: std::sync::Mutex<Vec<(usize, Touched)>> = std::sync::Mutex::new(Vec::new());
/// Entries in [`HELD_TOUCHED`]: none, no lock.
static HELD_TOUCHED_N: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

/// What the builds held for the list at `key` touched, no longer held there.
fn take_held_builds(key: usize) -> Option<Touched> {
    use std::sync::atomic::Ordering::Relaxed;
    if HELD_TOUCHED_N.load(Relaxed) == 0 {
        return None;
    }
    let mut held = HELD_TOUCHED.lock().unwrap_or_else(|e| e.into_inner());
    let at = held.iter().position(|h| h.0 == key)?;
    let (_, t) = held.swap_remove(at);
    HELD_TOUCHED_N.store(held.len(), Relaxed);
    Some(t)
}

/// After ray-tracing builds on `list` that touched `touched`:
/// [`BUILDS_AFTER`], held back for what follows (the next command through
/// the list records it first; a barrier before any command takes it in), so
/// that builds apart from these may go without it ([`builds_before`]).
/// Nothing of it with `LARP_DEDUP_BARRIERS=0`: recorded now.
pub(crate) fn builds_after(list: &HostList, touched: Touched) {
    use std::sync::atomic::Ordering::Relaxed;
    list.noted_barrier();
    // (Nothing is held: the builds were recorded through the list.)
    list.list.flush();
    if !folding() {
        record(list.list.raw7(), &[BUILDS_AFTER], &[]);
        return;
    }
    let key = list.list.raw7().as_raw() as usize;
    {
        let mut held = HELD_TOUCHED.lock().unwrap_or_else(|e| e.into_inner());
        match held.iter_mut().find(|h| h.0 == key) {
            Some(h) => h.1 = touched,
            None => held.push((key, touched)),
        }
        HELD_TOUCHED_N.store(held.len(), Relaxed);
    }
    list.list.hold_copy_after(HELD_BUILDS);
}

/// Before ray-tracing builds on `list` that will touch `next`: where nothing
/// but builds was recorded since a held [`BUILDS_AFTER`] and they have no
/// hazard with `next` ([`Touched::apart`]), what they touched, and no wait is
/// needed: whatever came before those builds was ordered before everything
/// after it by the wait ahead of them. The wait after them is then no longer
/// held: the caller holds it again behind its own builds, with both calls'
/// ranges ([`builds_after`]). Else `None`, with what is held left held: the
/// caller records its wait as ever.
pub(crate) fn builds_before(list: &HostList, next: &Touched) -> Option<Touched> {
    if list.list.held() != HELD_BUILDS {
        return None;
    }
    let key = list.list.raw7().as_raw() as usize;
    let apart = {
        let held = HELD_TOUCHED.lock().unwrap_or_else(|e| e.into_inner());
        held.iter().find(|h| h.0 == key).is_some_and(|h| h.1.apart(next))
    };
    if !apart {
        return None;
    }
    let before = take_held_builds(key)?;
    list.list.take_held();
    Some(before)
}

/// Bytes `[start, end)` of the buffer at `buffer` (its raw pointer) that a
/// copy on the card reads or writes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Span {
    pub(crate) buffer: usize,
    pub(crate) start: u64,
    pub(crate) end: u64,
}

impl Span {
    fn overlaps(&self, other: &Span) -> bool {
        self.buffer == other.buffer && self.start < other.end && other.start < self.end
    }
}

/// What a copy of one buffer's bytes into another's reads and writes.
/// Only for buffers no other live resource shares memory with
/// (`crate::shadow::Shadow::exclusive`): two spans of such buffers share
/// memory exactly where they [`Span::overlaps`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct CopySpans {
    pub(crate) read: Span,
    pub(crate) write: Span,
}

/// The most copies in a row behind one barrier ([`copy_before`]); one more
/// gets [`COPY_TO_COPY`] (bounds the check's cost, which is O(n) a copy).
const MOST_SPANS: usize = 32;

/// Whether copy `next` has a hazard with one of the copies `before` (with
/// no barrier between them): it reads what one wrote (read after write),
/// or writes what one wrote or read (write after write, after read). Two
/// reads of the same bytes are no hazard.
fn copies_conflict(before: &[CopySpans], next: &CopySpans) -> bool {
    before
        .iter()
        .any(|b| b.write.overlaps(&next.read) || b.write.overlaps(&next.write) || b.read.overlaps(&next.write))
}

/// Before a buffer copy on the card of the bytes `next` (`crate::list`
/// `copy_owned`): [`Wait::CopyBefore`] as [`wait`] records it, except
/// right behind buffer copies of known spans with nothing else recorded
/// since ([`HELD_COPY_SPANS`] held), where a copy that has no hazard with
/// any of them ([`copies_conflict`]) gets no barrier at all.
///
/// Why that orders all the [`COPY_TO_COPY`] it stands for did: between
/// the last recorded barrier and this copy the list has only those copies
/// (anything else through the list records the held wait first,
/// `crate::host::Recorder`, and `HELD_COPY_SPANS` is no longer held). That
/// barrier's after scope is every copy behind it (sync COPY), this one
/// too, so this copy is behind all it waited for, as each of those copies
/// is. Against those copies the only hazards are on bytes both touch with
/// one writing, which `next` has none of. The held [`Wait::CopyAfter`]
/// behind this copy waits for every copy before it (sync COPY before), so
/// all of them are ordered before what follows, as each was.
pub(crate) fn copy_before(list: &HostList, next: CopySpans) {
    if folding() && list.list.held() == HELD_COPY_SPANS {
        let spans = list.list.copy_spans();
        if spans.len() < MOST_SPANS && !copies_conflict(&spans, &next) {
            drop(spans);
            // (Taken: nothing to record ahead of the copy. The wait after
            // it is held again by [`copy_after`].)
            list.list.take_held();
            list.noted_barrier();
            #[cfg(feature = "diagnostics")]
            {
                list.note_op(|| {
                    "wait (ours, before a copy on the card): none, its bytes are apart from the copies' before it"
                        .to_owned()
                });
                stats::add(stats::COPY_WAITS_APART, 1);
            }
            return;
        }
    }
    wait(list, Wait::CopyBefore);
    // (A barrier was recorded, or folds into one ahead of the copy: the
    // copies before it no longer need to be looked at.)
    list.list.copy_spans().clear();
}

/// After a buffer copy on the card of the bytes `done`: [`Wait::CopyAfter`]
/// held as [`wait`] holds it, with `done` kept for [`copy_before`].
pub(crate) fn copy_after(list: &HostList, done: CopySpans) {
    wait(list, Wait::CopyAfter);
    if folding() {
        list.list.copy_spans().push(done);
        list.list.hold_copy_after(HELD_COPY_SPANS);
    }
}

/// Global and texture barriers of title calls in a row, held back as one
/// `Barrier` call ([`hold_batch`]).
#[derive(Default)]
struct Batch {
    globals: Vec<Global>,
    textures: Vec<Texture>,
    /// Number of textures queued before the single contiguous global group.
    prefix: usize,
}

// SAFETY: a batch's textures borrow host textures that the list it is
// held for keeps alive until it is reset (`crate::host::HostList::stated`,
// told of each before it is held); it is recorded only into that list, and
// dropped unrecorded when the list is opened again ([`forget_held`]). The
// pointers are not dereferenced on the thread that moves it.
unsafe impl Send for Batch {}

fn mixed_barriers_enabled() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    crate::perf_flags::env_bool(
        &ON,
        "LARP_COALESCE_MIXED_BARRIERS",
        "order-preserving mixed texture+global barrier coalescing",
    )
}

fn global_ordering_boundary(g: &Global) -> bool {
    *g == FULL
        || g.sync.iter().any(|&s| s & SYNC_SPLIT != 0)
        || g.access.contains(&ACCESS_NO_ACCESS)
}

fn batch_ordering_boundary(globals: &[Global], textures: &[Texture]) -> bool {
    globals.iter().any(global_ordering_boundary) || textures.iter().any(ordering_boundary)
}

/// A global names no resource. Unless it is buffer-only, keep a separate
/// call for any possible read/write or write/write handoff when coalescing
/// a texture prefix ahead of a global barrier. COMMON can include writes,
/// and unrecognized masks do not prove independence. No sync or access mask
/// is rewritten by this test.
fn mixed_hazard(textures: &[Texture], globals: &[Global]) -> bool {
    const BUFFER_ONLY: u32 = 0x1 | 0x2 | 0x4 | ACCESS_INDIRECT_ARGUMENT;
    const READS: u32 = BUFFER_ONLY | 0x40 | ACCESS_SHADER_RESOURCE | ACCESS_COPY_SOURCE | 0x2000 | 0x1_0000;
    let read = |access: u32| access != ACCESS_COMMON && access & !READS == 0;
    globals.iter().any(|g| {
        if g.access.iter().all(|&a| a != ACCESS_COMMON && a & !BUFFER_ONLY == 0) {
            return false;
        }
        !read(g.access[0]) || textures.iter().any(|t| !read(t.access[1]))
    })
}

impl Batch {
    #[cfg(test)]
    fn new(globals: &[Global], textures: &[Texture]) -> Self {
        Self {
            globals: globals.to_vec(),
            textures: textures.to_vec(),
            prefix: 0,
        }
    }

    /// What stands for a held batch whose value is missing (nothing makes
    /// one): [`FULL`], never less.
    fn full() -> Self {
        Self {
            globals: vec![FULL],
            textures: Vec::new(),
            prefix: 0,
        }
    }

    fn is_empty(&self) -> bool {
        self.globals.is_empty() && self.textures.is_empty()
    }

    #[cfg(test)]
    fn clear(&mut self) {
        self.globals.clear();
        self.textures.clear();
        self.prefix = 0;
    }

    fn try_merge(&mut self, globals: &[Global], textures: &[Texture]) -> bool {
        self.try_merge_with(globals, textures, mixed_barriers_enabled())
    }

    fn try_merge_with(&mut self, globals: &[Global], textures: &[Texture], mixed: bool) -> bool {
        if globals.is_empty() && textures.is_empty() {
            return true;
        }
        if !self.is_empty() {
            if !joins(self, globals, textures) {
                return false;
            }
            if !self.textures.is_empty() && !globals.is_empty() {
                // G,T,G needs two distinct global groups. Never deduplicate
                // globals across intervening transitions.
                if !mixed
                    || (!self.globals.is_empty() && self.prefix != self.textures.len())
                    || batch_ordering_boundary(&self.globals, &self.textures)
                    || batch_ordering_boundary(globals, textures)
                    || mixed_hazard(&self.textures, globals)
                {
                    return false;
                }
                self.prefix = self.textures.len();
            }
        }
        self.globals.extend_from_slice(globals);
        self.textures.extend_from_slice(textures);
        dedup_globals_in(&mut self.globals);
        true
    }
}

/// The batches held back on lists ([`hold_batch`]), by the list's
/// `ID3D12GraphicsCommandList7` pointer, as [`HELD_GLOBALS`].
static HELD_BATCHES: std::sync::Mutex<Vec<(usize, Batch)>> = std::sync::Mutex::new(Vec::new());
/// Entries in [`HELD_BATCHES`]: none, no lock.
static HELD_BATCHES_N: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

/// The batch held for the list at `key`, no longer held there.
fn take_held_batch(key: usize) -> Option<Batch> {
    use std::sync::atomic::Ordering::Relaxed;
    if HELD_BATCHES_N.load(Relaxed) == 0 {
        return None;
    }
    let mut held = HELD_BATCHES.lock().unwrap_or_else(|e| e.into_inner());
    let at = held.iter().position(|h| h.0 == key)?;
    let (_, b) = held.swap_remove(at);
    HELD_BATCHES_N.store(held.len(), Relaxed);
    Some(b)
}

/// Holds batch `b` (not empty) back on `list` (nothing held there): the
/// next command through the list records it first.
fn hold_batch_value(list: &crate::host::Recorder, b: Batch) {
    use std::sync::atomic::Ordering::Relaxed;
    let key = list.raw7().as_raw() as usize;
    {
        let mut held = HELD_BATCHES.lock().unwrap_or_else(|e| e.into_inner());
        match held.iter_mut().find(|h| h.0 == key) {
            Some(h) => h.1 = b,
            None => held.push((key, b)),
        }
        HELD_BATCHES_N.store(held.len(), Relaxed);
    }
    list.hold_copy_after(HELD_BATCH);
}

/// The sync bits that each name one stage of the pipeline (INDEX_INPUT
/// through EXECUTE_INDIRECT); every other bit (ALL, DRAW, ALL_SHADING,
/// NON_PIXEL_SHADING, the raytracing structure and video bits, SPLIT) is
/// taken as overlapping every stage.
const SYNC_STAGES: u32 = 0xffc;

/// Whether a barrier with sync before `before` behind one with sync after
/// `after` waits for it (the specification's sequential barriers: the
/// later barrier's SyncBefore names work in the earlier's SyncAfter).
/// Where it does not, the two in one `Barrier` call order just what the
/// two calls ordered: neither waits for the other either way.
fn chains(after: u32, before: u32) -> bool {
    after != SYNC_NONE && before != SYNC_NONE && (after & before != 0 || (after | before) & !SYNC_STAGES != 0)
}

/// Whether the barriers `globals` and `textures` of a call may go into one
/// `Barrier` call with batch `held` recorded before them with no command
/// between: none of them waits for a barrier of the batch ([`chains`]),
/// none names a texture the batch names (D3D12 takes no two barriers of a
/// subresource in a call, and a second layout change is ordered after the
/// first only by a call of its own), and the call stays within a title
/// call's most records.
fn joins(held: &Batch, globals: &[Global], textures: &[Texture]) -> bool {
    let afters = held.globals.iter().map(|g| g.sync[1]).chain(held.textures.iter().map(|t| t.sync[1]));
    let befores = || globals.iter().map(|g| g.sync[0]).chain(textures.iter().map(|t| t.sync[0]));
    held.textures.len() + textures.len() <= MOST_RECORDS as usize
        && !textures.iter().any(|t| held.textures.iter().any(|h| h.resource == t.resource))
        && !afters.into_iter().any(|a| befores().any(|b| chains(a, b)))
}

/// The barriers of a title call (`read`'s kept globals and textures, not
/// both none), held back on `list` for what follows with what was held
/// there: a held copy wait or global barrier is folded into a call of
/// globals alone where [`hold_into`] folds it; a held batch, or what is
/// still held, takes the call in where it [`joins`] it, and is recorded
/// as its own call first where it does not. A run of title calls with no
/// command and no barrier wait between them becomes one `Barrier` call.
fn hold_batch(list: &crate::host::Recorder, read: &mut Read) {
    hold_into(list, read);
    let mut batch = match take_held(list) {
        Held::None => Batch::default(),
        Held::Batch(b) => b,
        held => Batch {
            globals: held.global().into_iter().collect(),
            textures: Vec::new(),
            prefix: 0,
        },
    };
    if !batch.try_merge(&read.kept, &read.textures) {
        record_batch(list.raw7(), &batch);
        batch = Batch::default();
        batch.try_merge(&read.kept, &read.textures);
    }
    hold_batch_value(list, batch);
}

/// The global barriers held back on lists ([`hold_global`]), by the
/// list's `ID3D12GraphicsCommandList7` pointer. An entry stands while its
/// list holds [`HELD_GLOBAL`], or until a copy's wait is held on the list
/// ([`forget_held_global`]): the list's reopening drops what it holds
/// without looking here.
static HELD_GLOBALS: std::sync::Mutex<Vec<(usize, Global)>> = std::sync::Mutex::new(Vec::new());
/// Entries in [`HELD_GLOBALS`]: none, no lock.
static HELD_GLOBALS_N: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

fn held_globals() -> std::sync::MutexGuard<'static, Vec<(usize, Global)>> {
    HELD_GLOBALS.lock().unwrap_or_else(|e| e.into_inner())
}

/// The global barrier held for the list at `key`, no longer held there.
fn take_held_global(key: usize) -> Option<Global> {
    use std::sync::atomic::Ordering::Relaxed;
    if HELD_GLOBALS_N.load(Relaxed) == 0 {
        return None;
    }
    let mut held = held_globals();
    let at = held.iter().position(|h| h.0 == key)?;
    let (_, g) = held.swap_remove(at);
    HELD_GLOBALS_N.store(held.len(), Relaxed);
    Some(g)
}

/// Drops a global barrier left for `list` by a recording thrown away
/// (`crate::host::HostList::open` drops what is held without recording
/// it), so that the list's next held copy wait is not taken for it.
fn forget_held_global(list: &crate::host::Recorder) {
    take_held_global(list.raw7().as_raw() as usize);
}

/// Holds global barrier `g` back on `list` (nothing held there): the next
/// command through the list records it first (`crate::host::Recorder`),
/// and a barrier of the layer's or the title's that comes before any may
/// fold into it ([`pend`], [`fold_now`]).
fn hold_global(list: &crate::host::Recorder, g: Global) {
    use std::sync::atomic::Ordering::Relaxed;
    let key = list.raw7().as_raw() as usize;
    {
        let mut held = held_globals();
        match held.iter_mut().find(|h| h.0 == key) {
            Some(h) => h.1 = g,
            None => held.push((key, g)),
        }
        HELD_GLOBALS_N.store(held.len(), Relaxed);
    }
    list.hold_copy_after(HELD_GLOBAL);
}

/// What a list held back, taken from it.
enum Held {
    None,
    /// A copy's [`Wait::CopyAfter`], behind copies of the kind
    /// (`crate::host::HELD_COPY`, `HELD_CONSTANTS`).
    Copy(u8),
    /// A global barrier ([`hold_global`]).
    Global(Global),
    /// Barriers of title calls in a row ([`hold_batch`]).
    Batch(Batch),
}

impl Held {
    /// The global barrier it stands for, if it is one ([`Held::Batch`] is
    /// none: [`fold_now`] records it).
    fn global(&self) -> Option<Global> {
        match self {
            Held::None | Held::Batch(_) => None,
            Held::Copy(_) => Some(Wait::CopyAfter.global()),
            Held::Global(g) => Some(*g),
        }
    }
}

/// What `list` holds back, no longer held. (A held global or batch whose
/// value is missing, which nothing makes, is [`FULL`]: never less.)
fn take_held(list: &crate::host::Recorder) -> Held {
    let key = list.raw7().as_raw() as usize;
    match list.take_held() {
        crate::host::HELD_NONE => Held::None,
        HELD_GLOBAL => Held::Global(take_held_global(key).unwrap_or(FULL)),
        HELD_BATCH => Held::Batch(take_held_batch(key).unwrap_or_else(Batch::full)),
        HELD_BUILDS => {
            take_held_builds(key);
            Held::Global(BUILDS_AFTER)
        }
        kind => Held::Copy(kind),
    }
}

/// Whether barriers of calls in a row fold into one
/// (`LARP_DEDUP_BARRIERS=0` keeps every entry and every call).
fn folding() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("LARP_DEDUP_BARRIERS").is_none_or(|v| v != "0"))
}

/// `held` (taken from `list`) and global barrier `g` right behind it, with
/// nothing recorded between: the one global barrier to record for both
/// ([`Global::union`], which orders all either orders and the pairs across
/// them, so all the two calls in a row order), or, where D3D12 takes no
/// such barrier, `held` recorded now and `g` alone.
fn fold_now(list: &crate::host::Recorder, held: Held, g: Global) -> Global {
    if let Held::Batch(b) = &held {
        record_batch(list.raw7(), b);
        return g;
    }
    let Some(h) = held.global() else {
        return g;
    };
    if folding()
        && let Some(u) = h.union(&g)
    {
        return u;
    }
    record(list.raw7(), &[h], &[]);
    g
}

/// Global barrier `g` of a call of global barriers alone (the title's, or
/// its wait for earlier work), held back on `list` for what follows
/// ([`hold_global`]), with what was held there folded in ([`fold_now`]).
/// Two global barrier calls in a row with nothing between order nothing
/// that their union in one call does not, so a run of them is one call;
/// any command, and any barrier call that this does not fold (one with
/// texture barriers, a legacy one), records it first.
fn pend(list: &crate::host::Recorder, g: Global) {
    if !folding() {
        list.flush();
        record(list.raw7(), &[g], &[]);
        return;
    }
    let held = take_held(list);
    // A held batch takes `g` in where `g` waits for none of it and
    // preserves order-safe mixed coalescing ([`Batch::try_merge`]).
    if let Held::Batch(mut b) = held {
        if b.try_merge(&[g], &[]) {
            hold_batch_value(list, b);
            return;
        }
        record_batch(list.raw7(), &b);
        hold_global(list, g);
        return;
    }
    let g = fold_now(list, held, g);
    hold_global(list, g);
}

/// Records global barrier `g` into `list` now, with what was held folded
/// in ([`fold_now`]): one call where there were two.
fn record_now(list: &crate::host::Recorder, g: Global) {
    let held = take_held(list);
    let g = fold_now(list, held, g);
    record(list.raw7(), &[g], &[]);
}

/// The title's compute program that sums the auto-exposure histograms: 15 groups adding
/// with atomics into two 1024-byte buffers (256 bins each).
pub(crate) const EXPOSURE_SUMS: &str = "214cae4f6e1ef745";

/// The program dispatched right before [`EXPOSURE_SUMS`] (one group), which writes the same
/// two buffers: by its size and views, the one that clears the bins the other adds into.
/// Named for the record; the wait is by [`EXPOSURE_SUMS`] alone, so it also holds where the
/// two are recorded into different lists.
#[allow(dead_code)]
pub(crate) const EXPOSURE_CLEARS: &str = "d511f57ab09c0a90";

/// The wait ahead of a dispatch of [`EXPOSURE_SUMS`]: compute work that stores through
/// unordered access is done before compute work that reads or stores through it starts.
/// What a UAV barrier of no one resource says, for the compute stage only: nothing of
/// draws, copies or indirect arguments waits (the title's barriers order those), and no
/// texture's layout is named.
pub(crate) const EXPOSURE_WAIT: Global = Global {
    sync: [SYNC_COMPUTE_SHADING, SYNC_COMPUTE_SHADING],
    access: [ACCESS_UNORDERED_ACCESS, ACCESS_UNORDERED_ACCESS],
};

/// `LARP_EXPOSURE_WAIT` as asked: `1` on, `0` off, unset by the host ([`exposure_waits`]).
fn exposure_wait_asked() -> Option<bool> {
    static ASKED: std::sync::OnceLock<Option<bool>> = std::sync::OnceLock::new();
    *ASKED.get_or_init(|| larp_core::switch::word("LARP_EXPOSURE_WAIT", &["0", "1"]).map(|w| w == "1"))
}

/// Whether a dispatch of the compute program `hash` gets [`EXPOSURE_WAIT`] ahead of it:
/// [`EXPOSURE_SUMS`] only, on an Intel adapter (`intel`: `crate::host::is_intel_vendor`,
/// under Windows and under Wine alike) unless `LARP_EXPOSURE_WAIT` (`asked`) says
/// otherwise. On any other host with the variable unset: never.
fn exposure_waits(asked: Option<bool>, intel: bool, hash: &str) -> bool {
    asked.unwrap_or(intel) && hash.eq_ignore_ascii_case(EXPOSURE_SUMS)
}

/// Ahead of a dispatch of the compute program `hash` on `list`: [`EXPOSURE_WAIT`] where
/// [`exposure_waits`] says so, nothing otherwise.
///
/// The title dispatches [`EXPOSURE_CLEARS`] and then [`EXPOSURE_SUMS`] on the same two
/// histogram buffers with no barrier and no pipeline sync between them, so the layer
/// records none either, and on an Intel Arc card the two can run side by side: the
/// exposure runs away and everything but the HUD turns white, usually from a scene cut on
/// (#1156; B580 on ANV under vkd3d-proton, and reported alike under Windows). emil-011
/// found the pair by bisecting a barrier over 781 compute programs in a replayed capture:
/// a barrier ahead of this one program (313 dispatches) gave the pictures a barrier ahead
/// of every dispatch gave, and an execution-only one was enough; in play, 429 of 969
/// sampled frames were white before and 0 of 768 after. That patch recorded a barrier of
/// everything ([`FULL`]); this one names the compute stage and unordered access only.
/// About one barrier a frame. Why the console needs none there is not known.
pub(crate) fn exposure_wait(list: &HostList, hash: &str) {
    if !exposure_waits(exposure_wait_asked(), crate::host::is_intel_vendor(), hash) {
        return;
    }
    list.noted_barrier();
    #[cfg(feature = "diagnostics")]
    {
        list.note_op(|| format!("wait (ours, before the exposure histograms' sums): global {}", EXPOSURE_WAIT.text()));
        other_barrier(list);
    }
    // (A dispatch follows: recorded now, with what was held folded in.)
    record_now(&list.list, EXPOSURE_WAIT);
}

/// The title's compute program `CS_DistanceWindowEmissivesCulling`: it culls the lit
/// building windows (the night emissives) seen from far, writing what is kept through
/// unordered access for the draws and dispatches that follow.
pub(crate) const WINDOW_CULLING: &str = "a1f6cdf8874960a9";

/// The wait behind a dispatch of [`WINDOW_CULLING`]: its unordered-access stores are done
/// and visible before any later shading reads or stores them, or reads them as indirect
/// arguments. Held ([`pend`]) and folded into the title's next barrier where there is one.
pub(crate) const NIGHT_BARRIER: Global = Global {
    sync: [SYNC_COMPUTE_SHADING, SYNC_ALL_SHADING | SYNC_EXECUTE_INDIRECT],
    access: [ACCESS_UNORDERED_ACCESS, ACCESS_UNORDERED_ACCESS | ACCESS_SHADER_RESOURCE | ACCESS_INDIRECT_ARGUMENT],
};

/// `LARP_AMD_NIGHT_BARRIER` as asked: `1` on, `0` off, unset by the host ([`night_barriers`]).
fn night_barrier_asked() -> Option<bool> {
    static ASKED: std::sync::OnceLock<Option<bool>> = std::sync::OnceLock::new();
    *ASKED.get_or_init(|| larp_core::switch::word("LARP_AMD_NIGHT_BARRIER", &["0", "1"]).map(|w| w == "1"))
}

/// Whether [`NIGHT_BARRIER`] follows dispatches of [`WINDOW_CULLING`] at all: on an AMD
/// adapter (`amd`: `crate::host::is_amd_vendor`) unless `LARP_AMD_NIGHT_BARRIER` (`asked`)
/// says otherwise; on any other host with the variable unset, never.
pub(crate) fn night_barriers(asked: Option<bool>, amd: bool) -> bool {
    asked.unwrap_or(amd)
}

/// [`night_barriers`] on this host: one relaxed load and one cached switch read, so a
/// pipeline bind on NVIDIA or Intel looks no further.
pub(crate) fn night_barriers_on() -> bool {
    night_barriers(night_barrier_asked(), crate::host::is_amd_vendor())
}

/// Whether the shader `hash` is [`WINDOW_CULLING`]: a pipeline running it arms
/// [`night_barrier`] on the list that binds it (where [`night_barriers_on`]).
pub(crate) fn is_window_culling(hash: &str) -> bool {
    hash.eq_ignore_ascii_case(WINDOW_CULLING)
}

/// Behind a dispatch of [`WINDOW_CULLING`] on `list` (armed when its pipeline was bound,
/// [`night_barriers_on`] and [`is_window_culling`]): [`NIGHT_BARRIER`], held for what follows.
///
/// On AMD Radeon (seen on an RX 9060 XT) lit building windows and lights flicker at night
/// (Victory Bogdy issues #49, #50, #51, #62, #135). The title records no barrier between
/// this culling pass and the work that reads what it keeps; Victory Bogdy V2.6.0 (GPL-3.0,
/// `BOGDY_AMD_NIGHT_BARRIER`, on by default on AMD only) records one after the dispatch
/// and saw the flicker gone in game. That the missing order is the cause is still its
/// community author's hypothesis. Its engine source is not published; this is written
/// from its release notes (a barrier after the window culling dispatch), on the program
/// the V2.5.0 source names. At most one global barrier per culling dispatch, folded into
/// the title's next barrier call where one comes first.
pub(crate) fn night_barrier(list: &HostList) {
    list.noted_barrier();
    #[cfg(feature = "diagnostics")]
    {
        list.note_op(|| format!("wait (ours, after the window culling): global {}", NIGHT_BARRIER.text()));
        other_barrier(list);
    }
    pend(&list.list, NIGHT_BARRIER);
}

/// One `Barrier` call of the global barriers `globals` and the texture
/// barriers `textures` (not both empty), a group of each kind there is. On
/// a compute list (`crate::queues::async_compute`) each is first made legal
/// there ([`compute`]).
fn record(list7: &ID3D12GraphicsCommandList7, globals: &[Global], textures: &[Texture]) {
    record_ordered_list(list7, globals, textures, 0);
}

fn record_batch(list7: &ID3D12GraphicsCommandList7, batch: &Batch) {
    if !batch.is_empty() {
        record_ordered_list(list7, &batch.globals, &batch.textures, batch.prefix);
    }
}

/// D3D12 Enhanced Barriers, "Barrier Ordering": group indices are part of
/// queue order. Keep a texture prefix *before* a subsequent global, even
/// when both calls can share one Barrier. Compact each texture run alone.
fn record_ordered_list(
    list7: &ID3D12GraphicsCommandList7,
    globals: &[Global],
    textures: &[Texture],
    prefix: usize,
) {
    static RUNS: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    let enabled = textures.len() > 1
        && *RUNS.get_or_init(|| transition_runs_asked(std::env::var_os("LARP_TRANSITION_RUNS").as_deref()));
    let (before, after) = textures.split_at(prefix);
    let before = subresource_runs(before, enabled);
    let after = subresource_runs(after, enabled);
    // SAFETY: a plain query of a live list.
    if crate::queues::async_compute() && unsafe { list7.GetType() } == D3D12_COMMAND_LIST_TYPE_COMPUTE {
        let globals: Vec<Global> = globals.iter().map(compute::global).collect();
        let before: Vec<Texture> = before.iter().map(compute::texture).collect();
        let after: Vec<Texture> = after.iter().map(compute::texture).collect();
        return record_ordered_groups(&globals, &before, &after, |groups| {
            // SAFETY: an open list, and the caller holds all texture resources.
            unsafe { list7.Barrier(groups) };
        });
    }
    record_ordered_groups(globals, before.as_ref(), after.as_ref(), |groups| {
        // SAFETY: an open list; `Global` has `D3D12_GLOBAL_BARRIER`'s layout
        // and `Texture` `D3D12_TEXTURE_BARRIER`'s, the barriers outlive the
        // call, and the textures they borrow are held by the caller.
        unsafe { list7.Barrier(groups) };
    });
}

fn record_ordered_groups(
    globals: &[Global],
    before: &[Texture],
    after: &[Texture],
    emit: impl FnOnce(&[D3D12_BARRIER_GROUP]),
) {
    let texture_group = |run: &[Texture]| D3D12_BARRIER_GROUP {
        Type: D3D12_BARRIER_TYPE_TEXTURE,
        NumBarriers: run.len() as u32,
        Anonymous: D3D12_BARRIER_GROUP_0 { pTextureBarriers: run.as_ptr().cast() },
    };
    let mut groups = [D3D12_BARRIER_GROUP::default(); 3];
    let mut count = 0;
    if !before.is_empty() {
        groups[count] = texture_group(before);
        count += 1;
    }
    if !globals.is_empty() {
        groups[count] = D3D12_BARRIER_GROUP {
            Type: D3D12_BARRIER_TYPE_GLOBAL,
            NumBarriers: globals.len() as u32,
            Anonymous: D3D12_BARRIER_GROUP_0 { pGlobalBarriers: globals.as_ptr().cast() },
        };
        count += 1;
    }
    if !after.is_empty() {
        groups[count] = texture_group(after);
        count += 1;
    }
    emit(&groups[..count]);
}

/// Whether texture barrier `t` must stay an entry of its own: it has flags
/// (discard), an undefined layout, no access, or half of a split barrier.
fn ordering_boundary(t: &Texture) -> bool {
    t.flags != 0
        || t.layout.contains(&LAYOUT_UNDEFINED)
        || t.access.contains(&ACCESS_NO_ACCESS)
        || t.sync.iter().any(|s| s & SYNC_SPLIT != 0)
}

/// `a` and `b` (in that order) as one entry, where they are the same
/// transition of the same texture on adjacent rectangles of one plane range
/// that together are one rectangle: equal on one of mips and slices and
/// running on in the other. Never for a whole-resource entry (`sub[1] == 0`,
/// whose index is flattened) or a range that could overflow.
///
/// Adapted from VODKA v0.7.2 (`skuza-oss/vodka` 60e4ffd).
fn adjacent_transition(a: &Texture, b: &Texture) -> Option<Texture> {
    if a.resource != b.resource
        || a.sync != b.sync
        || a.layout != b.layout
        || a.access != b.access
        || ordering_boundary(a)
        || b.flags != 0
        || a.sub[4..] != b.sub[4..]
        || a.sub[5] == 0
    {
        return None;
    }
    let mut joined = *a;
    let mut extended = false;
    for i in [0, 2] {
        let (x, n, y, m) = (a.sub[i], a.sub[i + 1], b.sub[i], b.sub[i + 1]);
        if n == 0 || m == 0 {
            return None;
        }
        if (x, n) == (y, m) {
            continue;
        }
        if extended || x.checked_add(n)? != y {
            return None;
        }
        y.checked_add(m)?;
        joined.sub[i + 1] = n.checked_add(m)?;
        extended = true;
    }
    extended.then_some(joined)
}

/// Whether [`subresource_runs`] joins entries: only where
/// `LARP_TRANSITION_RUNS` (`value`) is `1` or `on`. Off by default: with
/// it on, list 24 at the open world's chain-link gate hung the GPU
/// (`0x887A0006`, stopped between two enhanced barriers) every time, and
/// with it `0` never.
fn transition_runs_asked(value: Option<&std::ffi::OsStr>) -> bool {
    larp_core::switch::word_in("LARP_TRANSITION_RUNS", value, &["0", "1", "off", "on"])
        .is_some_and(|w| w == "1" || w == "on")
}

/// `textures` with each run of [`adjacent_transition`]s one entry
/// (only with `LARP_TRANSITION_RUNS=1`: [`transition_runs_asked`]): fewer entries a driver
/// walks, the same subresources in the same layouts. Borrowed as they are
/// where nothing joins.
fn subresource_runs(textures: &[Texture], enabled: bool) -> std::borrow::Cow<'_, [Texture]> {
    use std::borrow::Cow;
    if !enabled {
        return Cow::Borrowed(textures);
    }
    let Some(start) = textures.windows(2).position(|w| adjacent_transition(&w[0], &w[1]).is_some()) else {
        return Cow::Borrowed(textures);
    };
    let mut runs = Vec::with_capacity(textures.len());
    runs.extend_from_slice(&textures[..=start]);
    for &texture in &textures[start + 1..] {
        let mut next = texture;
        // Two complete mip runs can themselves form one slice run.
        while let Some(joined) = runs.last().and_then(|tail| adjacent_transition(tail, &next)) {
            runs.pop();
            next = joined;
        }
        runs.push(next);
    }
    Cow::Owned(runs)
}

/// A title call `(count, groups)` on `list`: read, and recorded as one
/// `Barrier` call of its buffer entries as global barriers (those
/// ordering execute-indirect widened for the clamp's read,
/// [`Read::widen`]) and its texture entries as texture barriers (nothing
/// when no entry is left), with the copies of depth textures' twins ahead
/// of and behind it ([`Read::twins`]). A call whose entries are one global
/// barrier is held back for what follows instead ([`pend`]): the global
/// barrier calls in a row up to the next command are one call
/// ([`hold_into`]). The list is told what the entries say of each texture
/// (`HostList::stated`). Whether an entry orders execute-indirect after
/// it.
pub(crate) fn title_groups(list: &HostList, count: u32, groups: *const u8) -> bool {
    thread_local! {
        static READ: std::cell::RefCell<Read> = Default::default();
    }
    READ.with_borrow_mut(|read| {
        read.direct = !list.is_compute();
        self::read(count, groups, read);
        read.widen();
        read.host_access();
        read.dedup_globals();
        let held = read.textures.is_empty() && read.kept.len() == 1 && folding();
        #[cfg(feature = "diagnostics")]
        list.note_op(|| {
            let recorded = if read.kept.is_empty() && read.textures.is_empty() {
                "nothing recorded".to_owned()
            } else if held {
                "one global barrier, held for what follows (folded into the next barrier call, or recorded ahead of \
                 the next command)"
                    .to_owned()
            } else {
                format!(
                    "one Barrier call of {} global and {} texture barriers ({} twins given their depth textures, {} depth textures their twins)",
                    read.kept.len(),
                    read.textures.len(),
                    read.twins.iter().filter(|t| t.0).count(),
                    read.twins.iter().filter(|t| !t.0).count(),
                )
            };
            describe(count, groups, read, &recorded)
        });
        #[cfg(feature = "diagnostics")]
        stated(list, read);
        for (i, (texture, &(at, says))) in read.textures.iter().zip(&read.says).enumerate() {
            // (One cleared ends in the layout the title named.)
            let layout = read.zeroing.iter().find(|z| z.0 == i).map_or(texture.layout[1], |z| z.1.0);
            list.stated(&read.copies[at], texture.sub, layout, says);
        }
        for (_, at, twin, sub) in read.twins.iter().filter(|t| !t.0) {
            list.twin_out(&read.copies[*at], twin, *sub);
        }
        if !(read.kept.is_empty() && read.textures.is_empty()) {
            if !read.kept.is_empty() {
                list.noted_barrier();
            }
            if held {
                // (As for a held copy wait: the site goes to the next
                // barrier call, the held one's or the one it folds into.)
                #[cfg(feature = "diagnostics")]
                crate::passes::by(stats::SITE_TITLE);
                pend(&list.list, read.kept[0]);
            } else if folding() {
                #[cfg(feature = "diagnostics")]
                crate::passes::by(stats::SITE_TITLE);
                // Held for what follows ([`hold_batch`]): a title call right
                // behind that waits for none of it joins the one call. A
                // twin's copy behind the call goes through the list, which
                // records the batch first.
                hold_batch(&list.list, read);
            } else {
                #[cfg(feature = "diagnostics")]
                crate::passes::by(stats::SITE_TITLE);
                record(list.list.list7(), &read.kept, &read.textures);
            }
            #[cfg(feature = "diagnostics")]
            recorded(list, stats::SITE_TITLE);
        }
        if !read.zeroing.is_empty() {
            let mut on = Vec::with_capacity(read.zeroing.len());
            for &(i, title) in &read.zeroing {
                let t = &read.textures[i];
                // (Through the list: a held batch with the first barrier is
                // recorded ahead of the clear.)
                clear_to_zeros(list, &read.copies[read.says[i].0], t.sub);
                on.push(Texture {
                    sync: [t.sync[1], title.2],
                    access: [t.access[1], title.1],
                    layout: [t.layout[1], title.0],
                    resource: t.resource,
                    sub: t.sub,
                    flags: 0,
                });
            }
            record(list.list.list7(), &[], &on);
        }
        for (_, at, twin, sub) in read.twins.iter().filter(|t| t.0) {
            list.twin_in(&read.copies[*at], twin, *sub);
        }
        // (The list holds the textures from here: `HostList::stated`.)
        read.textures.clear();
        read.copies.clear();
        read.twins.clear();
        read.orders_indirect
    })
}

// ---- zeros for pooled targets the title reads unwritten ----

const ACCESS_RENDER_TARGET: u32 = 0x8;
const SYNC_RENDER_TARGET: u32 = 0x40;

/// Whether a texture of the alias pool's heap is cleared to zeros at a title
/// entry of `layout` (before, after) and `flags`, with resource flags `made`,
/// dimension `dimension`, `samples` and DXGI `format`.
///
/// The title takes some of its textures out of the undefined layout with the
/// discard flag straight into one its shaders read (or read and write) and
/// reads texels it never wrote: on the console those reads give zero. On the
/// host a discard leaves the memory as it is, which in the pool's heap is
/// what another member wrote last: blocks of colour over the focus view,
/// fringes on the water. So such a render target of a typed format is
/// cleared (Clancy 524e4fe). Left alone: a texture of several samples, a
/// depth texture, another shape than 2D, one only shaders write (copying
/// zeros into those cost a fifth of the frame rate there), or one the title
/// takes into a layout it then writes whole.
fn clears_unwritten(layout: [u32; 2], flags: u32, made: u32, dimension: i32, samples: u32, format: u32) -> bool {
    const ALLOW_RENDER_TARGET: u32 = 0x1;
    const ALLOW_DEPTH_STENCIL: u32 = 0x2;
    const TEXTURE_2D: i32 = 3;
    const LAYOUT_DIRECT_UNORDERED_ACCESS: u32 = 20;
    // (No render target view clears a typeless format.)
    let typeless =
        matches!(format, 1 | 5 | 9 | 15 | 19 | 23 | 27 | 33 | 39 | 44 | 48 | 53 | 60 | 70 | 73 | 76 | 79 | 82 | 87 | 91 | 94 | 97);
    let unordered = matches!(layout[1], LAYOUT_UNORDERED_ACCESS | LAYOUT_DIRECT_UNORDERED_ACCESS);
    layout[0] == LAYOUT_UNDEFINED
        && layout[1] != LAYOUT_UNDEFINED
        && flags & BARRIER_FLAG_DISCARD != 0
        && (unordered || !written_layout(layout[1]))
        && samples == 1
        && dimension == TEXTURE_2D
        && made & ALLOW_DEPTH_STENCIL == 0
        && made & ALLOW_RENDER_TARGET != 0
        && !typeless
}

/// Clears the subresources `sub` of `copy`, in RENDER_TARGET, to zero on
/// `list`, a direct list.
fn clear_to_zeros(list: &HostList, copy: &crate::resource::HostTexture, sub: [u32; 6]) {
    use windows::Win32::Graphics::Direct3D12::*;
    let Some(host) = crate::host::host() else { return };
    // SAFETY: a plain query on a live resource.
    let desc = unsafe { copy.texture.GetDesc() };
    let shape = copy.shape();
    let (mips, slices) = (shape[0].max(1), shape[1].max(1));
    for index in subresources_named(sub, shape) {
        let (mip, slice) = (index % mips, (index / mips) % slices);
        let view = D3D12_RENDER_TARGET_VIEW_DESC {
            Format: desc.Format,
            ViewDimension: D3D12_RTV_DIMENSION_TEXTURE2DARRAY,
            Anonymous: D3D12_RENDER_TARGET_VIEW_DESC_0 {
                Texture2DArray: D3D12_TEX2D_ARRAY_RTV { MipSlice: mip, FirstArraySlice: slice, ArraySize: 1, PlaneSlice: 0 },
            },
        };
        let handle = host.rtv(0, Some(&copy.texture), Some(&view));
        // SAFETY: an open direct list; a view of a live texture in RENDER_TARGET.
        unsafe { list.list.ClearRenderTargetView(handle, &[0.0; 4], None) };
    }
}

#[cfg(test)]
mod zeroing_tests {
    use super::*;

    #[test]
    fn only_pooled_targets_taken_unwritten_into_a_read_layout_are_cleared() {
        const RT: u32 = 0x1;
        const DS: u32 = 0x2;
        const UAV: u32 = 0x4;
        const T2D: i32 = 3;
        const RGBA8: u32 = 28;
        const RGBA8_TYPELESS: u32 = 27;
        let cleared = |layout, flags, made, dimension, samples, format| {
            clears_unwritten(layout, flags, made, dimension, samples, format)
        };
        let read = [LAYOUT_UNDEFINED, LAYOUT_SHADER_RESOURCE];
        let discard = BARRIER_FLAG_DISCARD;
        assert!(cleared(read, discard, RT, T2D, 1, RGBA8));
        // Into unordered access: shaders write part of it, others read the rest.
        assert!(cleared([LAYOUT_UNDEFINED, LAYOUT_UNORDERED_ACCESS], discard, RT | UAV, T2D, 1, RGBA8));
        // Left: typeless, only shader-written, no discard, not from
        // undefined, into a layout written whole, several samples, depth,
        // another shape, into undefined.
        assert!(!cleared(read, discard, RT, T2D, 1, RGBA8_TYPELESS));
        assert!(!cleared(read, discard, UAV, T2D, 1, RGBA8));
        assert!(!cleared(read, 0, RT, T2D, 1, RGBA8));
        assert!(!cleared([LAYOUT_COMMON, LAYOUT_SHADER_RESOURCE], discard, RT, T2D, 1, RGBA8));
        assert!(!cleared([LAYOUT_UNDEFINED, LAYOUT_RENDER_TARGET], discard, RT, T2D, 1, RGBA8));
        assert!(!cleared([LAYOUT_UNDEFINED, LAYOUT_COPY_DEST], discard, RT, T2D, 1, RGBA8));
        assert!(!cleared(read, discard, RT, T2D, 4, RGBA8));
        assert!(!cleared(read, discard, RT | DS, T2D, 1, RGBA8));
        assert!(!cleared(read, discard, RT, 4, 1, RGBA8));
        assert!(!cleared([LAYOUT_UNDEFINED, LAYOUT_UNDEFINED], discard, RT, T2D, 1, RGBA8));
    }
}

/// A title call of global barriers that [`Read::dedup_globals`] left more
/// than one of (one alone is held, [`pend`]), about to be recorded on
/// `list` with a barrier held there (a copy's [`Wait::CopyAfter`], or a
/// global barrier [`pend`] held) whose after scope is everything (sync
/// ALL, any access): the held barrier goes into the call's globals
/// ([`Read::dedup_globals`] unions it with the first it fits), so the two
/// are one `Barrier` call where they were two in a row. Nothing was
/// recorded between them (anything else records the held barrier first,
/// `crate::host::Recorder`). In one call the held barrier still orders
/// its before scope before everything after, so before every after scope
/// of the title's: all that the two calls in a row ordered. One whose
/// after scope is narrower would not order its before scope before the
/// after scope of a title global it does not fold into (two calls in a
/// row order that, through the barrier between): recorded as its own
/// call first. A call with texture barriers gets any held barrier as its
/// own call first, as before: a layout change in the call is ordered
/// after its own barrier's before scope only, and one in a later call
/// after the held barrier too.
fn hold_into(list: &crate::host::Recorder, read: &mut Read) {
    // (A held batch is [`hold_batch`]'s to fold or record.)
    if read.kept.is_empty() || !read.textures.is_empty() || list.held() == HELD_BATCH {
        return;
    }
    let Some(h) = take_held(list).global() else {
        return;
    };
    if folding() && orders_all_after(&h) {
        // (Not `Read::keep`: the call's `orders_indirect` stays the title's.)
        read.kept.insert(0, h);
        read.dedup_globals();
    } else {
        record(list.raw7(), &[h], &[]);
    }
}

/// Whether global barrier `g` orders its before scope before all work
/// after it, with every access: sync ALL after, any access (COMMON) after.
fn orders_all_after(g: &Global) -> bool {
    g.sync[1] == SYNC_ALL && g.access[1] == ACCESS_COMMON
}

/// A legacy transition of the title's (`ResourceBarrier`) of title texture
/// `resource` from state `before` to `after`, of one subresource or all
/// (`u32::MAX`): the texture barrier between the layouts the specification
/// gives the two states, with every access either holds, recorded as a
/// title entry is ([`title_groups`]). A title texture is driven by
/// enhanced barriers alone.
pub(crate) fn title_transition(list: &HostList, resource: usize, subresource: u32, before: u32, after: u32) {
    title_transitions(list, &[Transition { resource, subresource, before, after }]);
}

/// A legacy transition of the title's: title texture `resource`, one
/// subresource or all (`u32::MAX`), from state `before` to `after`.
#[derive(Clone, Copy)]
pub(crate) struct Transition {
    pub(crate) resource: usize,
    pub(crate) subresource: u32,
    pub(crate) before: u32,
    pub(crate) after: u32,
}

/// The legacy transitions of one `ResourceBarrier` call of the title's,
/// in its order, as [`title_transition`] records each: one `Barrier` call
/// for them all where there was one a transition. Each is SyncBefore and
/// SyncAfter ALL (it waits for all work before it and holds all work
/// after), as the title's one call asked for them together. A texture a
/// transition of the call names again starts another `Barrier` call
/// ([`transition_runs`]): D3D12 takes no two barriers of one subresource
/// in one call, and the second is ordered after the first so.
pub(crate) fn title_transitions(list: &HostList, transitions: &[Transition]) {
    let records: Vec<TextureRecord> = transitions
        .iter()
        .map(|t| TextureRecord {
            sync: [SYNC_ALL, SYNC_ALL],
            access: [ACCESS_COMMON, ACCESS_COMMON],
            layout: [state_layout(t.before), state_layout(t.after)],
            resource: t.resource,
            sub: [t.subresource, 0, 0, 0, 0, 0],
            flags: 0,
            _pad: 0,
        })
        .collect();
    for run in transition_runs(transitions.iter().map(|t| t.resource)) {
        let group = Group { kind: GROUP_TEXTURE, count: run.len() as u32, records: records[run].as_ptr().cast() };
        title_groups(list, 1, std::ptr::from_ref(&group).cast());
    }
}

/// The runs of `resources` (in order) that go to one `Barrier` call each:
/// a run ends ahead of a resource it already names, and at
/// [`MOST_RECORDS`] entries (the most of a group [`read`] takes).
fn transition_runs(resources: impl Iterator<Item = usize>) -> Vec<std::ops::Range<usize>> {
    let mut runs = Vec::new();
    let mut named: Vec<usize> = Vec::new();
    let mut start = 0;
    for (i, resource) in resources.enumerate() {
        if named.contains(&resource) || named.len() == MOST_RECORDS as usize {
            runs.push(start..i);
            named.clear();
            start = i;
        }
        named.push(resource);
    }
    if !named.is_empty() {
        runs.push(start..start + named.len());
    }
    runs
}

/// The title's wait for earlier work (pipeline sync 0x420) on `list`: a
/// global barrier ALL / COMMON to ALL / COMMON, held for what follows
/// ([`pend`]). Whatever was held on the list (a copy's [`Wait::CopyAfter`],
/// a title call's global barrier) folds into it: [`FULL`] orders all they
/// order.
pub(crate) fn sync_wait(list: &HostList) {
    list.noted_barrier();
    #[cfg(feature = "diagnostics")]
    crate::passes::by(stats::SITE_SYNC);
    pend(&list.list, FULL);
    #[cfg(feature = "diagnostics")]
    recorded(list, stats::SITE_SYNC);
}

/// A legacy `ResourceBarrier` call of the title's that comes to unordered
/// access barriers naming no host resource alone (`crate::list` `barrier`:
/// a buffer's, which has host copies only, or a title texture's, which
/// enhanced barriers drive): [`FULL`], held for what follows ([`pend`]).
/// A UAV barrier of no resource orders earlier unordered access before
/// later unordered access; FULL orders all work and every access, so
/// never less, and folds with the global barriers around it into one
/// `Barrier` call where the legacy call was a call of its own.
pub(crate) fn uav_wait(list: &HostList) {
    list.noted_barrier();
    #[cfg(feature = "diagnostics")]
    other_barrier(list);
    pend(&list.list, FULL);
}

/// The title's wait for earlier work as [`sync_wait`] records it, into
/// `list`, a list of ours; the error of its cast to
/// `ID3D12GraphicsCommandList7` if that fails (the host device's lists
/// have the interface, `crate::host` `enhanced_barriers`).
pub(crate) fn sync_on(list: &ID3D12GraphicsCommandList) -> windows::core::Result<()> {
    record(&list.cast()?, &[FULL], &[]);
    Ok(())
}

/// What `crate::barriers` keeps of a host list's draws and barrier calls
/// (`crate::host::HostList::barrier_marks`), for the list numbered `id`
/// ([`HostList::id`]): taken anew when the number is not the list's now.
#[cfg(feature = "diagnostics")]
#[derive(Default)]
pub(crate) struct Marks {
    id: u64,
    /// A key of the target set of the list's last draw, and the barrier
    /// calls recorded since ([`drawn`]).
    targets: u64,
    since_draw: u32,
    /// Barrier calls of any kind recorded into the list ([`recorded`],
    /// [`other_barrier`]).
    calls: u64,
    /// The title's barrier calls ordering execute-indirect after them, and
    /// its syncs 0x420 ([`title_ordered_indirect`]).
    ordering: u64,
    /// The layout the title's barriers in this list last stated of each
    /// texture they named ([`stated`]): of the whole texture, or none where
    /// its last entry named a range of subresources.
    stated: std::collections::HashMap<usize, Option<u32>>,
    /// The uses in this list of textures no barrier of the list had named,
    /// each its texture, the host state the use needs and the use's place
    /// in the code: counted when the list is submitted ([`submitted`]).
    pending: Vec<(usize, u32, (&'static str, u32))>,
}

#[cfg(feature = "diagnostics")]
fn marks(list: &HostList) -> std::sync::MutexGuard<'_, Marks> {
    let mut marks = list.barrier_marks();
    let id = list.id();
    if marks.id != id {
        *marks = Marks { id, ..Default::default() };
    }
    marks
}

/// Diagnostics: the layouts a title call states of its textures are kept
/// for the list ([`Marks::stated`]), for [`used`] and
/// [`submitted`]. (A texture a call names both whole and by a range counts
/// as named by the range: the call's order between the two is not kept.)
#[cfg(feature = "diagnostics")]
fn stated(list: &HostList, read: &Read) {
    if read.told.is_empty() && read.ranged_named.is_empty() {
        return;
    }
    let mut marks = marks(list);
    for &(resource, after) in &read.told {
        marks.stated.insert(resource, Some(after));
    }
    for &resource in &read.ranged_named {
        marks.stated.insert(resource, None);
    }
}

/// The host states a texture in layout `layout` (a `D3D12_BARRIER_LAYOUT`)
/// may be used in, by the enhanced barriers specification's table of the
/// accesses each layout is compatible with: shader reads 0x40 | 0x80, depth
/// read 0x20 and write 0x10, render target 0x4, unordered access 0x8, copy
/// destination 0x400 and source 0x800, resolve destination 0x1000 and
/// source 0x2000; as the host has the title's layout ([`side`]). A layout
/// not in the table holds none.
#[cfg(feature = "diagnostics")]
fn layout_holds(layout: u32) -> u32 {
    const SHADER: u32 = 0x40 | 0x80;
    match layout {
        // COMMON; GENERIC_READ.
        0 => SHADER | 0x400 | 0x800,
        1 => SHADER | 0x800,
        // RENDER_TARGET, UNORDERED_ACCESS, DEPTH_STENCIL_WRITE and _READ,
        // SHADER_RESOURCE, COPY_SOURCE, COPY_DEST, RESOLVE_SOURCE and _DEST.
        2 => 0x4,
        3 => 0x8,
        4 => 0x10 | 0x20,
        5 => 0x20,
        // (GENERIC_READ on the host, [`side`].)
        6 => SHADER | 0x800,
        7 => 0x800,
        8 => 0x400,
        9 => 0x2000,
        10 => 0x1000,
        // The back buffer handed to the display: the common layout on the
        // host ([`side`]).
        31 => SHADER | 0x400 | 0x800,
        // The direct queue's COMMON, GENERIC_READ, UNORDERED_ACCESS,
        // SHADER_RESOURCE, COPY_SOURCE, COPY_DEST.
        18 => SHADER | 0x400 | 0x800 | 0x8,
        19 => SHADER | 0x800 | 0x20 | 0x2000,
        20 => 0x8,
        21 => SHADER,
        22 => 0x800,
        23 => 0x400,
        _ => 0,
    }
}

/// Diagnostics: a command of the title's in `list` uses title texture
/// `resource` in a way that needs host state `wanted` (the legacy state of
/// the use: a target, a depth target read or written, a shader's read or
/// unordered access, a copy's or resolve's side), at `at` in the code.
/// Counted by what the title's own barriers said of the texture
/// ([`stats::Moved`]): the layer records no layout change for the use, so
/// the layout the title states must hold it. With a barrier of the texture
/// in the list already, by that; else when the list is submitted
/// ([`submitted`]), by the barriers of the lists submitted before it: the
/// title states a list's first use of a texture in a list of its own,
/// recorded when the lists are submitted and submitted ahead of them
/// (`gctx_barrier_record_transition`'s first uses).
#[cfg(feature = "diagnostics")]
pub(crate) fn used(list: &HostList, resource: usize, wanted: u32, at: &'static std::panic::Location<'static>) {
    use stats::Moved;
    let site = (at.file(), at.line());
    let said = {
        let mut marks = marks(list);
        let Some(&said) = marks.stated.get(&resource) else {
            marks.pending.push((resource, wanted, site));
            return;
        };
        said
    };
    count_move(said, wanted, site, [Moved::Stated, Moved::Other, Moved::Ranged]);
}

/// Diagnostics: `list` is submitted, in the title's order. Its uses of
/// textures no barrier of its own had named ([`used`]) are counted
/// by what the lists submitted before it said, and what its own barriers
/// say is kept for the lists after it ([`stats::NAMED`]).
#[cfg(feature = "diagnostics")]
pub(crate) fn submitted(list: &HostList) {
    use stats::Moved;
    let (pending, stated) = {
        let mut marks = marks(list);
        let stated: Vec<(usize, Option<u32>)> = marks.stated.iter().map(|(&r, &s)| (r, s)).collect();
        (std::mem::take(&mut marks.pending), stated)
    };
    if pending.is_empty() && stated.is_empty() {
        return;
    }
    let said: Vec<Option<Option<u32>>> = {
        let mut named = stats::NAMED.lock().unwrap_or_else(|e| e.into_inner());
        let named = named.get_or_insert_with(Default::default);
        let said = pending.iter().map(|p| named.get(&p.0).copied()).collect();
        named.extend(stated);
        said
    };
    for (&(_, wanted, site), said) in pending.iter().zip(said) {
        match said {
            Some(said) => count_move(said, wanted, site, [Moved::EarlierStated, Moved::EarlierOther, Moved::EarlierRanged]),
            None => count_move(None, wanted, site, [Moved::Never; 3]),
        }
    }
}

/// One use counted ([`stats::MOVED`]): `said`, the layout
/// the title's last barrier left the whole texture in (none: it named a
/// range), holds host state `wanted`, does not, or is none, as `classes`.
#[cfg(feature = "diagnostics")]
fn count_move(said: Option<u32>, wanted: u32, site: (&'static str, u32), classes: [stats::Moved; 3]) {
    // (The common state, no bit: held by the common layouts alone.)
    let holds = |layout: u32| {
        if wanted == 0 { matches!(layout, 0 | 18) } else { layout_holds(layout) & wanted == wanted }
    };
    let class = match said {
        Some(layout) if holds(layout) => classes[0],
        Some(layout) => {
            let mut other = stats::MOVED_OTHER.lock().unwrap_or_else(|e| e.into_inner());
            *other.get_or_insert_with(Default::default).entry((layout, wanted)).or_insert(0) += 1;
            classes[1]
        }
        None => classes[2],
    };
    let mut moved = stats::MOVED.lock().unwrap_or_else(|e| e.into_inner());
    moved.get_or_insert_with(Default::default).entry(site).or_insert([0; 7])[class as usize] += 1;
}

/// A host barrier call of site `site` was recorded into `list`.
#[cfg(feature = "diagnostics")]
pub(crate) fn recorded(list: &HostList, site: usize) {
    stats::add(site, 1);
    let mut marks = marks(list);
    marks.since_draw += 1;
    marks.calls += 1;
}

/// A barrier call of no site above was recorded into `list` (the title's
/// legacy barriers): for [`epochs`] only.
#[cfg(feature = "diagnostics")]
pub(crate) fn other_barrier(list: &HostList) {
    marks(list).calls += 1;
}

/// A title barrier call with an entry ordering execute-indirect after it,
/// or a sync 0x420, was recorded into `list`: for [`epochs`].
#[cfg(feature = "diagnostics")]
pub(crate) fn title_ordered_indirect(list: &HostList) {
    marks(list).ordering += 1;
}

/// The barrier calls of any kind recorded into `list` so far, and the
/// title's calls ordering execute-indirect ([`Marks`]): what
/// `crate::draw::State`'s count of unordered views compares.
#[cfg(feature = "diagnostics")]
pub(crate) fn epochs(list: &HostList) -> (u64, u64) {
    let marks = marks(list);
    (marks.calls, marks.ordering)
}

/// A draw into the target set `targets` (a key of its handles) is
/// recorded into `list`: the barrier calls recorded since the list's last
/// draw into the same set are counted (each may end a render pass that
/// the draws could have shared).
#[cfg(feature = "diagnostics")]
pub(crate) fn drawn(list: &HostList, targets: u64) {
    let mut marks = marks(list);
    if marks.targets == targets {
        stats::add(stats::BETWEEN_DRAWS, u64::from(marks.since_draw));
    }
    marks.targets = targets;
    marks.since_draw = 0;
}

/// What orders the record of an indirect execution of the title's own
/// record on the host (counted).
#[cfg(feature = "diagnostics")]
pub(crate) enum Execution {
    /// Unclamped, the record in an unordered access range bound earlier in
    /// its host list; whether a title barrier ordering execute-indirect
    /// stands after the last such bind.
    Bound(bool),
    /// Unclamped, the record bound as a UAV nowhere earlier in its host
    /// list (written in another list, or not by a shader).
    Elsewhere,
    /// Clamped (the clamp reads the record in a shader).
    Clamped,
}

/// An indirect execution of the title's record, `first` of its host list.
#[cfg(feature = "diagnostics")]
pub(crate) fn execution(e: Execution, first: bool) {
    stats::add(
        match e {
            Execution::Bound(true) => stats::INDIRECT_BOUND_ORDERED,
            Execution::Bound(false) => stats::INDIRECT_BOUND_OPEN,
            Execution::Elsewhere => stats::INDIRECT_ELSEWHERE,
            Execution::Clamped => stats::INDIRECT_CLAMPED,
        },
        1,
    );
    if first {
        stats::add(stats::INDIRECT_FIRST, 1);
    }
}

/// A command binding an unordered access view that a command which may
/// store bound earlier in its host list, with no barrier call between
/// (`indirect`: an indirect execution), counted.
#[cfg(feature = "diagnostics")]
pub(crate) fn unordered(indirect: bool) {
    stats::add(if indirect { stats::UNORDERED_INDIRECT } else { stats::UNORDERED_OTHER }, 1);
}

/// A pipeline sync of the title's: vt+0x418 (`cache`, a cache write-back
/// or invalidate) or vt+0x420 (a wait for earlier work), counted and noted.
#[cfg(feature = "diagnostics")]
pub(crate) fn sync_seen(list: &HostList, cache: bool, flags: u32, control: u32, recorded: &str) {
    stats::add(if cache { stats::SYNC_418 } else { stats::SYNC_420 }, 1);
    list.note_op(|| {
        format!(
            "pipeline sync {} flags {flags:#x} control {control:#x}: {recorded}",
            if cache { "0x418 (caches)" } else { "0x420 (wait for earlier work)" }
        )
    });
}

#[cfg(feature = "diagnostics")]
pub(crate) mod stats {
    use std::collections::HashMap;
    use std::sync::Mutex;
    use std::sync::atomic::{AtomicU64, Ordering::Relaxed};

    use super::Global;

    pub(crate) const CALLS: usize = 0;
    pub(crate) const BUFFER_ENTRIES: usize = 1;
    pub(crate) const TEXTURE_ENTRIES: usize = 2;
    pub(crate) const PASSED: usize = 3;
    pub(crate) const DROPPED_BEFORE: usize = 4;
    pub(crate) const DROPPED_AFTER: usize = 5;
    pub(crate) const EMPTY_CALLS: usize = 6;
    pub(crate) const UNKNOWN_GROUPS: usize = 7;
    pub(crate) const UNKNOWN_VALUES: usize = 8;
    pub(crate) const CALLS_ORDERING_INDIRECT: usize = 9;
    pub(crate) const INDIRECT_FIRST: usize = 10;
    pub(crate) const INDIRECT_BOUND_ORDERED: usize = 11;
    pub(crate) const INDIRECT_BOUND_OPEN: usize = 12;
    pub(crate) const INDIRECT_ELSEWHERE: usize = 13;
    pub(crate) const INDIRECT_CLAMPED: usize = 14;
    pub(crate) const SITE_TITLE: usize = 15;
    pub(crate) const SITE_COPY_BEFORE: usize = 16;
    pub(crate) const SITE_COPY_BETWEEN: usize = 17;
    pub(crate) const SITE_COPY_AFTER: usize = 18;
    pub(crate) const SITE_DUMP: usize = 19;
    pub(crate) const SITE_SYNC: usize = 20;
    pub(crate) const BETWEEN_DRAWS: usize = 21;
    pub(crate) const SYNC_418: usize = 22;
    pub(crate) const SYNC_420: usize = 23;
    pub(crate) const SITE_CLAMP_AFTER: usize = 24;
    pub(crate) const UNORDERED_INDIRECT: usize = 25;
    pub(crate) const UNORDERED_OTHER: usize = 26;
    pub(crate) const ANY_ACCESS: usize = 27;
    pub(crate) const TEXTURES_PASSED: usize = 28;
    pub(crate) const TEXTURES_REFUSED: usize = 29;
    pub(crate) const BRACKETS: usize = 30;
    pub(crate) const TWINS_IN: usize = 31;
    pub(crate) const TWINS_OUT: usize = 32;
    pub(crate) const TWINS_NOT: usize = 33;
    pub(crate) const COPY_WAITS_APART: usize = 34;
    pub(crate) const SITE_WINDOW_MASK: usize = 35;
    const COUNTERS: usize = 36;

    static COUNT: [AtomicU64; COUNTERS] = [const { AtomicU64::new(0) }; COUNTERS];
    /// Entries by their four values (all read, kept or not).
    pub(crate) static PAIRS: Mutex<Option<HashMap<Global, u64>>> = Mutex::new(None);
    /// Buffer entries by the object they name.
    pub(crate) static OBJECTS: Mutex<Option<HashMap<usize, u64>>> = Mutex::new(None);

    pub(crate) fn add(c: usize, n: u64) {
        COUNT[c].fetch_add(n, Relaxed);
    }

    /// What the title's barriers said of a texture a command of the
    /// title's uses (`super::used`). The last one in the same list: left the
    /// whole texture in a layout that holds the use; in one that does not;
    /// named a range of its subresources. With none in the list yet, the
    /// last one of the lists submitted before it (`super::submitted`), the
    /// same three. Or no barrier of the title's in a list submitted before
    /// named the texture.
    #[derive(Clone, Copy)]
    pub(crate) enum Moved {
        Stated = 0,
        Other = 1,
        Ranged = 2,
        EarlierStated = 3,
        EarlierOther = 4,
        EarlierRanged = 5,
        Never = 6,
    }
    /// The uses by their place in the code and [`Moved`].
    pub(crate) static MOVED: Mutex<Option<HashMap<(&'static str, u32), [u64; 7]>>> = Mutex::new(None);
    /// Those of [`Moved::Other`] and [`Moved::EarlierOther`] by the
    /// title's layout and the host state the use needs.
    pub(crate) static MOVED_OTHER: Mutex<Option<HashMap<(u32, u32), u64>>> = Mutex::new(None);
    /// The textures a title barrier named in a list submitted so far, each
    /// with the layout the last one left the whole of it in (none: it named
    /// a range), in the order of submission. By the resource object's
    /// address: one made again at an address has what was said of the one
    /// before.
    pub(crate) static NAMED: Mutex<Option<HashMap<usize, Option<u32>>>> = Mutex::new(None);

    /// The barrier lines of the diagnostics report, per frame.
    pub(crate) fn report(frames: f64) {
        let c: Vec<f64> = COUNT.iter().map(|a| a.swap(0, Relaxed) as f64 / frames).collect();
        let pairs = PAIRS.lock().unwrap_or_else(|e| e.into_inner()).take().unwrap_or_default();
        let objects = OBJECTS.lock().unwrap_or_else(|e| e.into_inner()).take().unwrap_or_default();
        let mut objects: Vec<(usize, u64)> = objects.into_iter().collect();
        objects.sort_by_key(|&(_, n)| std::cmp::Reverse(n));
        let most = objects.first().map_or_else(
            || "none".to_owned(),
            |&(object, n)| {
                let size = crate::resource::buffer_bytes(object as crate::object::This)
                    .map_or_else(|| "not a title buffer now".to_owned(), |(_, size)| format!("{size:#x} bytes"));
                format!("{:.1} name the most-named object {object:#x} ({size})", n as f64 / frames)
            },
        );
        let others: u64 = objects.iter().skip(1).map(|&(_, n)| n).sum();
        tracing::debug!(
            "  title barriers per frame: {:.1} calls ({:.1} with nothing passed to the host, {:.1} with an entry \
             ordering execute-indirect after it); entries {:.1} buffer, {:.1} texture; of the buffer entries {:.1} \
             kept as global barriers ({:.1} of them given any access, their pair being none a global barrier takes), \
             dropped {:.1} with SyncBefore NONE and {:.1} with SyncAfter NONE; of the texture entries {:.1} passed as \
             texture barriers on their host textures and {:.1} not (the host refused the texture; must be 0); {:.1} \
             groups of an unknown type or count and {:.1} entries with a value outside the title's mappings, each \
             made a full barrier; of the buffer entries {most}, {:.1} name {} other objects",
            c[CALLS],
            c[EMPTY_CALLS],
            c[CALLS_ORDERING_INDIRECT],
            c[BUFFER_ENTRIES],
            c[TEXTURE_ENTRIES],
            c[PASSED],
            c[ANY_ACCESS],
            c[DROPPED_BEFORE],
            c[DROPPED_AFTER],
            c[TEXTURES_PASSED],
            c[TEXTURES_REFUSED],
            c[UNKNOWN_GROUPS],
            c[UNKNOWN_VALUES],
            others as f64 / frames,
            objects.len().saturating_sub(1),
        );
        tracing::debug!(
            "  the layer's own on title textures per frame: {:.1} subresource ranges taken to a copy layout and back at \
             a submission (uploads, the copy back, the capture, the present); at the title's barriers of depth \
             textures with a colour twin, {:.1} twins given what the depth texture holds (entering UNORDERED_ACCESS) \
             and {:.1} depth textures what the twin holds (leaving it), {:.1} not given (a range of a depth texture \
             with a stencil plane; must be 0)",
            c[BRACKETS],
            c[TWINS_IN],
            c[TWINS_OUT],
            c[TWINS_NOT],
        );
        tracing::debug!(
            "  buffer copies on the card per frame given no wait on the copies right before them (their bytes apart, \
             `copy_before`): {:.1}",
            c[COPY_WAITS_APART],
        );
        {
            let moved = MOVED.lock().unwrap_or_else(|e| e.into_inner()).take().unwrap_or_default();
            let other = MOVED_OTHER.lock().unwrap_or_else(|e| e.into_inner()).take().unwrap_or_default();
            let mut sites: Vec<((&'static str, u32), [u64; 7])> = moved.into_iter().collect();
            sites.sort_by_key(|(_, n)| std::cmp::Reverse(n.iter().sum::<u64>()));
            let mut all = [0u64; 7];
            for (_, n) in &sites {
                for (a, n) in all.iter_mut().zip(n) {
                    *a += n;
                }
            }
            let per = |n: u64| n as f64 / frames;
            let row = |n: &[u64; 7]| {
                let n: Vec<String> = n.iter().map(|&n| format!("{:.1}", per(n))).collect();
                n.join(" / ")
            };
            let by_site: Vec<String> = sites
                .iter()
                .take(16)
                .map(|((file, line), n)| format!("{}:{line} {}", file.rsplit(['/', '\\']).next().unwrap_or(file), row(n)))
                .collect();
            let mut other: Vec<((u32, u32), u64)> = other.into_iter().collect();
            other.sort_by_key(|&(_, n)| std::cmp::Reverse(n));
            let other: Vec<String> = other
                .iter()
                .take(8)
                .map(|((layout, wanted), n)| {
                    format!("layout {} for state {wanted:#x} {:.1}", super::layout_name(*layout), per(*n))
                })
                .collect();
            tracing::debug!(
                "  uses of title textures by the title's commands per frame (once a list and texture and kind of use), by \
                 what the title's barriers said of the texture (its last one in the same list left the whole texture \
                 in a layout that holds the use / in one that does not / named a range of it / none in the list yet, \
                 and the last one of the lists submitted before it left it in a layout that holds the use / in one \
                 that does not / named a range of it / no title barrier submitted before named it: a texture the \
                 title does not track, in the common layout): {} in all; by the use's place in the code: {}; those \
                 in a layout that does not hold the use (must be none): {}",
                row(&all),
                by_site.join("; "),
                if other.is_empty() { "none".to_owned() } else { other.join(", ") },
            );
        }
        let mut pairs: Vec<(Global, u64)> = pairs.into_iter().collect();
        pairs.sort_by_key(|&(_, n)| std::cmp::Reverse(n));
        let all = pairs.len();
        let top: Vec<String> =
            pairs.iter().take(10).map(|(g, n)| format!("{} {:.1}", g.text(), *n as f64 / frames)).collect();
        tracing::debug!(
            "  title barrier entries per frame by their values, the ten most frequent of {all}: {}",
            top.join(", ")
        );
        tracing::debug!(
            "  indirect executions of the title's own record per frame, by what orders the record: {:.1} unclamped \
             with the record in a UAV range bound earlier in its host list, {:.1} of them with a title barrier \
             ordering execute-indirect after the last such bind and {:.1} with none; {:.1} unclamped with the record \
             bound as a UAV nowhere earlier in its host list (written in another list or not by a shader: the dump's \
             scan places them); {:.1} clamped; {:.1} the first of their host list",
            c[INDIRECT_BOUND_ORDERED] + c[INDIRECT_BOUND_OPEN],
            c[INDIRECT_BOUND_ORDERED],
            c[INDIRECT_BOUND_OPEN],
            c[INDIRECT_ELSEWHERE],
            c[INDIRECT_CLAMPED],
            c[INDIRECT_FIRST],
        );
        tracing::debug!(
            "  commands per frame binding an unordered access view that a command which may store bound earlier in \
             the same host list, with no barrier call between: {:.1} indirect executions, {:.1} draws and dispatches \
             (views: textures by resource, buffers by title range, root views by address and set size, a table \
             entry's first view; views a program picks from the heap by index are not seen)",
            c[UNORDERED_INDIRECT],
            c[UNORDERED_OTHER],
        );
        tracing::debug!(
            "  host barrier calls per frame by site: {:.1} for the title's groups, {:.1} before, {:.1} between and \
             {:.1} after copies on the card, {:.1} before the dump's copies, {:.1} for pipeline syncs, {:.1} after a \
             clamp; {:.1} of these between \
             two draws of one target set in a host list (an upper bound on the render passes they end); pipeline \
             syncs seen: {:.1} 0x420, {:.1} 0x418",
            c[SITE_TITLE],
            c[SITE_COPY_BEFORE],
            c[SITE_COPY_BETWEEN],
            c[SITE_COPY_AFTER],
            c[SITE_DUMP],
            c[SITE_SYNC],
            c[SITE_CLAMP_AFTER],
            c[BETWEEN_DRAWS],
            c[SYNC_420],
            c[SYNC_418],
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn transition(mip: u32, slice: u32) -> Texture {
        Texture {
            sync: [SYNC_COMPUTE_SHADING; 2],
            access: [ACCESS_UNORDERED_ACCESS, ACCESS_SHADER_RESOURCE],
            layout: [20, 21],
            resource: std::ptr::null_mut(),
            sub: [mip, 1, slice, 1, 0, 1],
            flags: 0,
        }
    }

    #[test]
    fn subresource_runs_join_only_complete_mip_and_slice_rectangles() {
        let input = [transition(1, 2), transition(2, 2), transition(1, 3), transition(2, 3), transition(1, 4)];
        let off = subresource_runs(&input, false);
        assert_eq!(off.as_ptr(), input.as_ptr());
        let runs = subresource_runs(&input, true);
        assert_eq!(runs.len(), 2);
        assert_eq!(runs[0].sub, [1, 2, 2, 2, 0, 1]);
        assert_eq!(runs[1].sub, input[4].sub);
        // Every subresource is named as many times as before.
        for sub in 0..60 {
            let count = |entries: &[Texture]| entries.iter().filter(|t| subresource_in_range([6, 5, 2], t.sub, sub)).count();
            assert_eq!(count(&runs), count(&input));
        }
        let slices = [transition(2, 3), transition(2, 4), transition(2, 5)];
        assert_eq!(subresource_runs(&slices, true)[0].sub, [2, 1, 3, 3, 0, 1]);
    }

    #[test]
    fn transition_runs_are_off_unless_asked() {
        use std::ffi::OsStr;
        assert!(!transition_runs_asked(None));
        for off in ["", "0", "off", "OFF", "true", "2"] {
            assert!(!transition_runs_asked(Some(OsStr::new(off))), "{off:?}");
        }
        for on in ["1", " 1 ", "on", "On"] {
            assert!(transition_runs_asked(Some(OsStr::new(on))), "{on:?}");
        }
    }

    #[test]
    fn subresource_runs_never_bridge_gaps_scopes_or_ambiguous_ranges() {
        let first = transition(0, 0);
        let next = transition(1, 0);
        for other in [
            first,
            transition(2, 0),
            transition(1, 1),
            Texture { layout: [20, 22], ..next },
            Texture { access: [ACCESS_COMMON; 2], ..next },
            Texture { sync: [SYNC_ALL; 2], ..next },
            Texture { resource: std::ptr::dangling_mut(), ..next },
            Texture { flags: BARRIER_FLAG_DISCARD, ..next },
            Texture { sub: WHOLE, ..next },
            Texture { sub: [1, 0, 0, 0, 0, 0], ..next },
            Texture { sub: [1, 1, 0, 1, 1, 1], ..next },
            Texture { sub: [1, u32::MAX, 0, 1, 0, 1], ..next },
        ] {
            let input = [first, other];
            let unchanged = subresource_runs(&input, true);
            assert_eq!(unchanged.as_ptr(), input.as_ptr());
        }
        let split = [first, next].map(|t| Texture { sync: [SYNC_COMPUTE_SHADING, SYNC_SPLIT], ..t });
        assert_eq!(subresource_runs(&split, true).len(), 2);
        let undefined = [first, next].map(|t| Texture { layout: [LAYOUT_UNDEFINED, 21], ..t });
        assert_eq!(subresource_runs(&undefined, true).len(), 2);
    }

    #[test]
    fn copy_source_holds_only_compatible_layouts() {
        for layout in [LAYOUT_COMMON, LAYOUT_GENERIC_READ, LAYOUT_COPY_SOURCE, LAYOUT_DIRECT_GENERIC_READ] {
            assert!(holds(layout, ACCESS_COPY_SOURCE), "layout {layout} should allow COPY_SOURCE");
        }
        for layout in [
            LAYOUT_RENDER_TARGET,
            LAYOUT_UNORDERED_ACCESS,
            LAYOUT_COPY_DEST,
            LAYOUT_SHADER_RESOURCE,
            LAYOUT_UNDEFINED,
        ] {
            assert!(!holds(layout, ACCESS_COPY_SOURCE), "layout {layout} must be bracketed before COPY_SOURCE");
        }
    }

    #[test]
    fn multi_subresource_nonzero_mip_and_slice_layouts_require_copy_source_bracket() {
        // 4 mips x 3 array slices x 1 plane (12 subresources total)
        let shape = [4, 3, 1];
        let mip2_slice0 = 2; // mip 2, slice 0
        let mip1_slice2 = 1 + 2 * 4; // mip 1, slice 2 => flattened index 9

        let entries = [
            // Whole texture starts in shader resource
            (WHOLE, LAYOUT_SHADER_RESOURCE),
            // Transition mip 2, slice 0 (single-subresource index) to render target
            ([mip2_slice0, 0, 0, 0, 0, 0], LAYOUT_RENDER_TARGET),
            // Transition mips 1..3 of slices 1..3 (range) to UAV
            ([1, 2, 1, 2, 0, 1], LAYOUT_UNORDERED_ACCESS),
            // Unrelated transition on slice 0 mip 0 must not overwrite mip 2 or slice 2
            ([0, 0, 0, 0, 0, 0], LAYOUT_COPY_SOURCE),
        ];

        let rt_layout = resolve_subresource_layout(shape, LAYOUT_COMMON, entries, mip2_slice0).unwrap();
        assert_eq!(rt_layout, LAYOUT_RENDER_TARGET);
        assert!(!holds(rt_layout, ACCESS_COPY_SOURCE));

        let uav_layout = resolve_subresource_layout(shape, LAYOUT_COMMON, entries, mip1_slice2).unwrap();
        assert_eq!(uav_layout, LAYOUT_UNORDERED_ACCESS);
        assert!(!holds(uav_layout, ACCESS_COPY_SOURCE));

        // Mip 0, slice 0 was moved to COPY_SOURCE and needs no layout bracket
        let copy_layout = resolve_subresource_layout(shape, LAYOUT_COMMON, entries, 0).unwrap();
        assert_eq!(copy_layout, LAYOUT_COPY_SOURCE);
        assert!(holds(copy_layout, ACCESS_COPY_SOURCE));

        // Out-of-bounds subresource returns None
        assert_eq!(resolve_subresource_layout(shape, LAYOUT_COMMON, entries, 12), None);
    }

    #[test]
    fn twin_barrier_actions_gates_global_and_discard() {
        // Non-UAV transitions on a depth texture never touch its colour twin.
        assert_eq!(twin_barrier_actions(LAYOUT_DEPTH_STENCIL_WRITE, LAYOUT_SHADER_RESOURCE, 0), (false, None));
        assert_eq!(twin_barrier_actions(LAYOUT_SHADER_RESOURCE, LAYOUT_DEPTH_STENCIL_WRITE, 0), (false, None));
        assert_eq!(twin_barrier_actions(LAYOUT_DEPTH_STENCIL_WRITE, LAYOUT_DEPTH_STENCIL_READ, 0), (false, None));

        // Entering UNORDERED_ACCESS: global barrier + twin_in unless discarded or UNDEFINED.
        assert_eq!(twin_barrier_actions(LAYOUT_DEPTH_STENCIL_WRITE, LAYOUT_UNORDERED_ACCESS, 0), (true, Some(true)));
        assert_eq!(
            twin_barrier_actions(LAYOUT_DEPTH_STENCIL_WRITE, LAYOUT_UNORDERED_ACCESS, BARRIER_FLAG_DISCARD),
            (true, None)
        );
        assert_eq!(twin_barrier_actions(LAYOUT_UNDEFINED, LAYOUT_UNORDERED_ACCESS, 0), (true, None));

        // Leaving UNORDERED_ACCESS: global barrier + twin_out unless discarded or UNDEFINED.
        assert_eq!(twin_barrier_actions(LAYOUT_UNORDERED_ACCESS, LAYOUT_DEPTH_STENCIL_WRITE, 0), (true, Some(false)));
        assert_eq!(
            twin_barrier_actions(LAYOUT_UNORDERED_ACCESS, LAYOUT_DEPTH_STENCIL_WRITE, BARRIER_FLAG_DISCARD),
            (true, None)
        );
        assert_eq!(twin_barrier_actions(LAYOUT_UNORDERED_ACCESS, LAYOUT_UNDEFINED, 0), (true, None));

        // UAV -> UAV keeps global barrier without redundant copy; queue-specific UAV emits global.
        assert_eq!(twin_barrier_actions(LAYOUT_UNORDERED_ACCESS, LAYOUT_UNORDERED_ACCESS, 0), (true, None));
        assert_eq!(twin_barrier_actions(20, LAYOUT_SHADER_RESOURCE, 0), (true, None));
    }

    /// The night barrier is AMD's alone unless asked: unset, an NVIDIA or Intel host gets none.
    #[test]
    fn night_barrier_is_on_amd_only_unless_asked() {
        assert!(night_barriers(None, true));
        assert!(!night_barriers(None, false));
        assert!(night_barriers(Some(true), false));
        assert!(!night_barriers(Some(false), true));
        assert!(is_window_culling(WINDOW_CULLING));
        assert!(is_window_culling("A1F6CDF8874960A9"));
        for hash in [EXPOSURE_SUMS, EXPOSURE_CLEARS, "", "a1f6cdf8874960a", "a1f6cdf8874960a90"] {
            assert!(!is_window_culling(hash), "{hash:?}");
        }
    }

    /// The night barrier is one D3D12 takes as a global barrier, waits on the compute
    /// stage's unordered-access stores alone, orders what reads them as indirect arguments,
    /// and folds with the title's full barrier and the exposure wait.
    #[test]
    fn night_barrier_is_a_legal_global_after_compute_stores() {
        assert!(NIGHT_BARRIER.global_takes());
        assert!(NIGHT_BARRIER.known());
        assert!(NIGHT_BARRIER.orders_indirect());
        assert_eq!(NIGHT_BARRIER.sync[0], SYNC_COMPUTE_SHADING);
        assert_eq!(NIGHT_BARRIER.access[0], ACCESS_UNORDERED_ACCESS);
        assert_ne!(NIGHT_BARRIER, FULL);
        assert_eq!(NIGHT_BARRIER.union(&FULL), Some(FULL));
        let both = NIGHT_BARRIER.union(&EXPOSURE_WAIT).expect("folds with the exposure wait");
        assert_eq!(both.sync[0], SYNC_COMPUTE_SHADING);
        assert!(both.orders_indirect());
    }

    /// The wait is ahead of the one program, on an Intel adapter, unless asked otherwise.
    #[test]
    fn exposure_wait_is_for_one_program_on_intel_adapters() {
        // Unset: by the adapter's vendor.
        assert!(exposure_waits(None, true, EXPOSURE_SUMS));
        assert!(exposure_waits(None, true, "214CAE4F6E1EF745"));
        assert!(!exposure_waits(None, false, EXPOSURE_SUMS));
        // Asked: whatever the adapter.
        assert!(exposure_waits(Some(true), false, EXPOSURE_SUMS));
        assert!(!exposure_waits(Some(false), true, EXPOSURE_SUMS));
        // No other program, however asked: the one before it, the tonemap, none.
        for hash in [EXPOSURE_CLEARS, "6318f669e4f17d65", "", "214cae4f6e1ef74", "214cae4f6e1ef7450"] {
            for asked in [None, Some(true), Some(false)] {
                for intel in [false, true] {
                    assert!(!exposure_waits(asked, intel, hash), "{hash:?} {asked:?} intel={intel}");
                }
            }
        }
    }

    /// The wait is one D3D12 takes as a global barrier, names the compute stage and
    /// unordered access alone, and orders no indirect arguments (it widens nothing).
    #[test]
    fn exposure_wait_is_a_compute_unordered_access_barrier() {
        assert_eq!(EXPOSURE_WAIT.sync, [SYNC_COMPUTE_SHADING; 2]);
        assert_eq!(EXPOSURE_WAIT.access, [ACCESS_UNORDERED_ACCESS; 2]);
        assert!(EXPOSURE_WAIT.global_takes());
        assert!(EXPOSURE_WAIT.known());
        assert!(!EXPOSURE_WAIT.orders_indirect());
        assert_ne!(EXPOSURE_WAIT, FULL);
    }

    /// A buffer barrier from one read to another is no hazard of its own,
    /// but it is passed: it may be what orders later work behind earlier
    /// writes. Compute writes, a barrier to pixel shaders' reads, a draw
    /// reads; this one, pixel reads to compute reads, holds the next
    /// dispatch behind the draw and so behind the first dispatch's writes
    /// (the specification's sequential barriers). Dropped, that dispatch
    /// could start before the writes are done: the first barrier does not
    /// hold compute work.
    #[test]
    fn read_to_read_buffer_barriers_are_passed() {
        let srv = ACCESS_SHADER_RESOURCE;
        for g in [
            Global { sync: [0x10, SYNC_COMPUTE_SHADING], access: [srv, srv] },
            Global { sync: [SYNC_COPY, SYNC_ALL_SHADING], access: [ACCESS_COPY_SOURCE, srv] },
            Global { sync: [SYNC_ALL_SHADING, SYNC_EXECUTE_INDIRECT], access: [srv, ACCESS_INDIRECT_ARGUMENT] },
        ] {
            let mut r = Read::default();
            r.take(g);
            assert_eq!(r.kept, vec![g]);
            assert_eq!(r.dropped, [0, 0]);
        }
    }

    #[test]
    fn dedup_globals_removes_exact_duplicates_and_collapses_full() {
        let a = Global { sync: [SYNC_COMPUTE_SHADING, SYNC_ALL_SHADING], access: [ACCESS_UNORDERED_ACCESS, ACCESS_SHADER_RESOURCE] };
        let b = Global { sync: [SYNC_COPY, SYNC_ALL_SHADING], access: [ACCESS_COPY_DEST, ACCESS_SHADER_RESOURCE] };
        let mut r = Read::default();
        r.kept = vec![a, b, a, b, a];
        r.dedup_globals();
        // (a and b fold into one: their accesses fit the common layout)
        assert_eq!(
            r.kept,
            vec![Global {
                sync: [SYNC_COMPUTE_SHADING | SYNC_COPY, SYNC_ALL_SHADING],
                access: [ACCESS_UNORDERED_ACCESS | ACCESS_COPY_DEST, ACCESS_SHADER_RESOURCE],
            }]
        );

        r.kept.push(FULL);
        r.kept.push(a);
        r.dedup_globals();
        assert_eq!(r.kept, vec![FULL]);
    }

    #[test]
    fn dedup_globals_folds_into_the_exact_union_of_syncs_and_accesses() {
        let a = Global { sync: [SYNC_COMPUTE_SHADING, SYNC_COMPUTE_SHADING], access: [ACCESS_UNORDERED_ACCESS; 2] };
        let b = Global { sync: [SYNC_COPY, SYNC_ALL_SHADING], access: [ACCESS_COPY_DEST, ACCESS_SHADER_RESOURCE] };
        let c = Global {
            sync: [SYNC_COMPUTE_SHADING, SYNC_EXECUTE_INDIRECT | SYNC_COMPUTE_SHADING],
            access: [ACCESS_UNORDERED_ACCESS, ACCESS_INDIRECT_ARGUMENT | ACCESS_SHADER_RESOURCE],
        };
        let mut r = Read::default();
        r.kept = vec![a, b, c];
        r.dedup_globals();
        let folded = Global {
            sync: [SYNC_COMPUTE_SHADING | SYNC_COPY, SYNC_COMPUTE_SHADING | SYNC_ALL_SHADING | SYNC_EXECUTE_INDIRECT],
            access: [
                ACCESS_UNORDERED_ACCESS | ACCESS_COPY_DEST,
                ACCESS_UNORDERED_ACCESS | ACCESS_SHADER_RESOURCE | ACCESS_INDIRECT_ARGUMENT,
            ],
        };
        assert_eq!(r.kept, vec![folded]);
        assert!(folded.global_takes());
        // (every entry's ordering is in the fold: its bits, and indirect order kept)
        for g in [a, b, c] {
            assert_eq!(folded.sync[0] & g.sync[0], g.sync[0]);
            assert_eq!(folded.sync[1] & g.sync[1], g.sync[1]);
            assert_eq!(folded.access[0] & g.access[0], g.access[0]);
            assert_eq!(folded.access[1] & g.access[1], g.access[1]);
        }
        assert!(folded.orders_indirect());

        // A sync with ALL folds to ALL alone.
        let all = Global { sync: [SYNC_ALL, SYNC_COPY], access: [ACCESS_UNORDERED_ACCESS, ACCESS_COPY_DEST] };
        r.kept = vec![all, a];
        r.dedup_globals();
        assert_eq!(
            r.kept,
            vec![Global {
                sync: [SYNC_ALL, SYNC_COPY | SYNC_COMPUTE_SHADING],
                access: [ACCESS_UNORDERED_ACCESS, ACCESS_COPY_DEST | ACCESS_UNORDERED_ACCESS],
            }]
        );
    }

    #[test]
    fn dedup_globals_keeps_any_access_as_any() {
        let a = Global { sync: [SYNC_COMPUTE_SHADING; 2], access: [ACCESS_UNORDERED_ACCESS; 2] };
        // Any access after only: the fold's after stays any.
        let any_after = Global { sync: [SYNC_COPY, SYNC_ALL_SHADING], access: [ACCESS_COPY_DEST, ACCESS_COMMON] };
        let mut r = Read::default();
        r.kept = vec![a, any_after];
        r.dedup_globals();
        assert_eq!(
            r.kept,
            vec![Global {
                sync: [SYNC_COMPUTE_SHADING | SYNC_COPY, SYNC_COMPUTE_SHADING | SYNC_ALL_SHADING],
                access: [ACCESS_UNORDERED_ACCESS | ACCESS_COPY_DEST, ACCESS_COMMON],
            }]
        );
        assert!(r.kept[0].global_takes());

        // Any access before: any after as well (D3D12 takes no other), and
        // it takes in accesses no one layout allows together.
        let any = Global { sync: [SYNC_COPY, SYNC_COPY], access: [ACCESS_COMMON, ACCESS_COMMON] };
        let target = Global { sync: [SYNC_ALL_SHADING; 2], access: [0x8; 2] };
        r.kept = vec![any, a, target];
        r.dedup_globals();
        assert_eq!(
            r.kept,
            vec![Global {
                sync: [SYNC_COPY | SYNC_COMPUTE_SHADING | SYNC_ALL_SHADING, SYNC_COPY | SYNC_COMPUTE_SHADING | SYNC_ALL_SHADING],
                access: [ACCESS_COMMON, ACCESS_COMMON],
            }]
        );
    }

    #[test]
    fn dedup_globals_splits_where_one_layout_does_not_allow_the_union() {
        // Render target (0x8) and unordered access: no one layout allows both.
        let target = Global { sync: [SYNC_ALL_SHADING; 2], access: [0x8; 2] };
        let unordered = Global { sync: [SYNC_COMPUTE_SHADING; 2], access: [ACCESS_UNORDERED_ACCESS; 2] };
        let read = Global { sync: [SYNC_COMPUTE_SHADING, SYNC_ALL_SHADING], access: [ACCESS_UNORDERED_ACCESS, ACCESS_SHADER_RESOURCE] };
        assert!(target.global_takes() && unordered.global_takes() && read.global_takes());
        assert_eq!(target.union(&unordered), None);

        let mut r = Read::default();
        r.kept = vec![target, unordered, read, target];
        r.dedup_globals();
        assert_eq!(
            r.kept,
            vec![
                target,
                Global {
                    sync: [SYNC_COMPUTE_SHADING, SYNC_COMPUTE_SHADING | SYNC_ALL_SHADING],
                    access: [ACCESS_UNORDERED_ACCESS, ACCESS_UNORDERED_ACCESS | ACCESS_SHADER_RESOURCE],
                },
            ]
        );
        assert!(r.kept.iter().all(Global::global_takes));
    }

    /// [`dedup_globals_in`] as it was before the set fast path: the linear
    /// duplicate scan, for comparison.
    fn dedup_globals_reference(kept: &mut Vec<Global>) {
        if kept.len() <= 1 {
            return;
        }
        if kept.contains(&FULL) {
            kept.clear();
            kept.push(FULL);
            return;
        }
        let mut write = 0;
        for read in 0..kept.len() {
            let g = kept[read];
            if kept[..write].contains(&g) {
                continue;
            }
            match (0..write).find_map(|w| kept[w].union(&g).map(|u| (w, u))) {
                Some((w, u)) => kept[w] = u,
                None => {
                    kept[write] = g;
                    write += 1;
                }
            }
        }
        kept.truncate(write);
    }

    /// The set fast path ([`DEDUP_LINEAR`] crossed) folds to exactly what the
    /// linear reference does, for duplicates, unions and splits in one call.
    #[test]
    fn dedup_globals_fast_path_matches_the_linear_reference() {
        if !folding() {
            return;
        }
        let compute = Global { sync: [SYNC_COMPUTE_SHADING; 2], access: [ACCESS_UNORDERED_ACCESS; 2] };
        let copy = Global { sync: [SYNC_COPY, SYNC_ALL_SHADING], access: [ACCESS_COPY_DEST, ACCESS_SHADER_RESOURCE] };
        let target = Global { sync: [SYNC_ALL_SHADING; 2], access: [0x8; 2] };
        let read = Global { sync: [SYNC_COMPUTE_SHADING, SYNC_ALL_SHADING], access: [ACCESS_UNORDERED_ACCESS, ACCESS_SHADER_RESOURCE] };
        let any = Global { sync: [SYNC_COPY, SYNC_COPY], access: [ACCESS_COMMON, ACCESS_COMMON] };
        let base = [compute, copy, target, read, any];
        // 60 entries: enough to cross DEDUP_LINEAR several times over, with
        // duplicates and both foldable and non-foldable neighbours.
        let mut input = Vec::new();
        for i in 0..60 {
            input.push(base[i % base.len()]);
        }
        input.push(target);
        input.push(FULL);
        input.push(copy);
        let mut fast = input.clone();
        let mut reference = input;
        dedup_globals_in(&mut fast);
        dedup_globals_reference(&mut reference);
        assert_eq!(fast, reference);
    }

    /// [`copy_slot`] dedups by pointer identity and keeps appending past the
    /// linear threshold, with equal-valued but distinct objects staying apart.
    #[test]
    fn copy_slot_dedups_by_pointer_and_grows_past_the_linear_threshold() {
        let mut copies: Vec<std::sync::Arc<u32>> = Vec::new();
        let mut at = crate::host::FastMap::default();
        let a = std::sync::Arc::new(1u32);
        let b = std::sync::Arc::new(2u32);
        let mut firsts = Vec::new();
        for _ in 0..2 * COPY_LINEAR {
            firsts.push(copy_slot(&mut copies, &mut at, &a));
            firsts.push(copy_slot(&mut copies, &mut at, &b));
        }
        assert_eq!(copies.len(), 2);
        assert!(std::sync::Arc::ptr_eq(&copies[0], &a));
        assert!(std::sync::Arc::ptr_eq(&copies[1], &b));
        assert_eq!(firsts.iter().copied().filter(|&i| i == 0).count(), 2 * COPY_LINEAR);
        assert_eq!(firsts.iter().copied().filter(|&i| i == 1).count(), 2 * COPY_LINEAR);
        // An equal value on another allocation is a distinct texture.
        let c = std::sync::Arc::new(1u32);
        assert_eq!(copy_slot(&mut copies, &mut at, &c), 2);
        assert_eq!(copies.len(), 3);
        assert!(!std::sync::Arc::ptr_eq(&copies[2], &a));
    }

    #[test]
    fn sync_none_is_kept_only_with_no_access() {
        let cases = [
            (LAYOUT_SHADER_RESOURCE, ACCESS_SHADER_RESOURCE, false),
            (LAYOUT_UNORDERED_ACCESS, ACCESS_UNORDERED_ACCESS, true),
            (LAYOUT_COPY_DEST, ACCESS_COPY_DEST, false),
            (LAYOUT_RENDER_TARGET, ACCESS_COMMON, false),
        ];
        for (layout, access, depth_unordered) in cases {
            let (_, actual_access, sync) = side(layout, access, SYNC_NONE, depth_unordered);
            assert_ne!(actual_access, ACCESS_NO_ACCESS);
            assert_eq!(sync, SYNC_ALL);
        }

        assert_eq!(
            side(LAYOUT_SHADER_RESOURCE, ACCESS_NO_ACCESS, SYNC_NONE, false),
            (LAYOUT_GENERIC_READ, ACCESS_NO_ACCESS, SYNC_NONE),
        );
        assert_eq!(
            side(LAYOUT_UNDEFINED, ACCESS_NO_ACCESS, SYNC_NONE, false),
            (LAYOUT_UNDEFINED, ACCESS_NO_ACCESS, SYNC_NONE),
        );
    }

    #[test]
    fn sync_all_is_never_combined_with_other_scopes() {
        let (_, _, sync) = side(
            LAYOUT_SHADER_RESOURCE,
            ACCESS_SHADER_RESOURCE,
            SYNC_ALL | SYNC_COPY,
            false,
        );
        assert_eq!(sync, SYNC_ALL);
    }

    mod builds {
        use super::super::*;
        use crate::host::pix_test_support::{MockListPixOp, mock_host_list, mock_host_list_of};

        fn op(g: Global) -> MockListPixOp {
            MockListPixOp::Global(g.sync, g.access)
        }

        fn marker() -> MockListPixOp {
            MockListPixOp::SetMarker("next".to_owned())
        }

        fn touched(written: (u64, u64)) -> Touched {
            let mut t = Touched::new(true);
            t.written.add(written);
            t
        }

        #[test]
        fn the_wait_after_builds_names_d3d12s_stages() {
            use windows::Win32::Graphics::Direct3D12::*;
            assert_eq!(
                BUILDS_AFTER.sync[0],
                (D3D12_BARRIER_SYNC_ALL_SHADING
                    | D3D12_BARRIER_SYNC_EMIT_RAYTRACING_ACCELERATION_STRUCTURE_POSTBUILD_INFO
                    | D3D12_BARRIER_SYNC_BUILD_RAYTRACING_ACCELERATION_STRUCTURE
                    | D3D12_BARRIER_SYNC_COPY_RAYTRACING_ACCELERATION_STRUCTURE)
                    .0 as u32
            );
            assert_eq!(
                BUILDS_AFTER.access[0],
                (D3D12_BARRIER_ACCESS_UNORDERED_ACCESS | D3D12_BARRIER_ACCESS_RAYTRACING_ACCELERATION_STRUCTURE_WRITE).0
                    as u32
            );
            assert!(orders_all_after(&BUILDS_AFTER) && BUILDS_AFTER.global_takes());
            // A compute list takes it as it is.
            assert_eq!(compute::global(&BUILDS_AFTER), BUILDS_AFTER);
        }

        #[test]
        fn any_command_records_the_wait_after_builds_first() {
            for compute in [false, true] {
                let (list, log) = mock_host_list_of(compute);
                builds_after(&list, touched((0, 100)));
                assert!(log.ops.lock().unwrap().is_empty());
                list.pix_set_marker("next");
                list.close();
                log.assert_no_failures();
                assert_eq!(*log.ops.lock().unwrap(), vec![op(BUILDS_AFTER), marker(), MockListPixOp::Close]);
            }
        }

        #[test]
        fn a_list_closed_behind_builds_has_their_wait() {
            let (list, log) = mock_host_list();
            builds_after(&list, touched((0, 100)));
            list.close();
            log.assert_no_failures();
            assert_eq!(*log.ops.lock().unwrap(), vec![op(BUILDS_AFTER), MockListPixOp::Close]);
        }

        #[test]
        fn builds_apart_need_one_wait_after_them_all() {
            let (list, log) = mock_host_list();
            builds_after(&list, touched((0, 100)));
            let next = touched((100, 200));
            let before = builds_before(&list, &next).expect("apart");
            builds_after(&list, before.with(next));
            // (what the first call wrote is still known)
            assert!(builds_before(&list, &touched((50, 60))).is_none());
            assert!(builds_before(&list, &touched((150, 160))).is_none());
            list.close();
            log.assert_no_failures();
            assert_eq!(*log.ops.lock().unwrap(), vec![op(BUILDS_AFTER), MockListPixOp::Close]);
        }

        #[test]
        fn builds_that_meet_leave_the_wait_for_the_next_command() {
            let (list, log) = mock_host_list();
            builds_after(&list, touched((0, 100)));
            assert!(builds_before(&list, &touched((99, 200))).is_none());
            assert!(builds_before(&list, &Touched::everything()).is_none());
            list.pix_set_marker("next");
            assert_eq!(*log.ops.lock().unwrap(), vec![op(BUILDS_AFTER), marker()]);
            // Something was recorded since: nothing is apart from it.
            assert!(builds_before(&list, &touched((100, 200))).is_none());
        }

        #[test]
        fn a_barrier_or_copy_behind_builds_takes_their_wait_in() {
            let title = Global { sync: [SYNC_COMPUTE_SHADING, SYNC_ALL_SHADING], access: [ACCESS_UNORDERED_ACCESS, ACCESS_SHADER_RESOURCE] };
            let (list, log) = mock_host_list();
            builds_after(&list, touched((0, 100)));
            pend(&list.list, title);
            assert!(builds_before(&list, &touched((100, 200))).is_none(), "a barrier came between");
            list.pix_set_marker("next");
            assert_eq!(*log.ops.lock().unwrap(), vec![op(BUILDS_AFTER.union(&title).unwrap()), marker()]);

            let (list, log) = mock_host_list();
            builds_after(&list, touched((0, 100)));
            wait(&list, Wait::CopyBefore);
            let both = BUILDS_AFTER.union(&Wait::CopyBefore.global()).unwrap();
            assert_eq!(*log.ops.lock().unwrap(), vec![op(both)]);
            assert_eq!(both, FULL);
        }

        #[test]
        fn a_recording_thrown_away_takes_its_builds_with_it() {
            let (list, log) = mock_host_list();
            builds_after(&list, touched((0, 100)));
            assert!(list.list.take_copy_after());
            forget_held(list.list.raw7());
            assert!(take_held_builds(list.list.raw7().as_raw() as usize).is_none());
            assert!(builds_before(&list, &touched((100, 200))).is_none());
            list.pix_set_marker("next");
            log.assert_no_failures();
            assert_eq!(*log.ops.lock().unwrap(), vec![marker()]);
        }
    }

    mod copy_waits {
        use super::super::*;
        use crate::host::pix_test_support::{MockListPixOp, mock_host_list};

        fn op(g: Global) -> MockListPixOp {
            MockListPixOp::Global(g.sync, g.access)
        }

        /// `n` copies on the card one after another, each between its own
        /// waits as `crate::list` records them.
        fn copies(list: &HostList, n: usize) {
            for _ in 0..n {
                wait(list, Wait::CopyBefore);
                wait(list, Wait::CopyAfter);
            }
        }

        #[test]
        fn one_copy_waits_before_and_after() {
            let (list, log) = mock_host_list();
            copies(&list, 1);
            list.close();
            log.assert_no_failures();
            assert_eq!(
                *log.ops.lock().unwrap(),
                vec![op(Wait::CopyBefore.global()), op(Wait::CopyAfter.global()), MockListPixOp::Close]
            );
        }

        #[test]
        fn copies_in_a_row_wait_only_on_each_other_between() {
            for n in 2..=4 {
                let (list, log) = mock_host_list();
                copies(&list, n);
                list.close();
                log.assert_no_failures();
                let mut want = vec![op(Wait::CopyBefore.global())];
                want.extend(std::iter::repeat_n(op(COPY_TO_COPY), n - 1));
                want.extend([op(Wait::CopyAfter.global()), MockListPixOp::Close]);
                assert_eq!(*log.ops.lock().unwrap(), want, "{n} copies");
            }
        }

        #[test]
        fn copy_to_copy_waits_on_copies_alone() {
            assert_eq!(COPY_TO_COPY.sync, [SYNC_COPY, SYNC_COPY]);
            assert_eq!(COPY_TO_COPY.access, [ACCESS_COPY_SOURCE | ACCESS_COPY_DEST; 2]);
            // (what the full waits it stands for order between two copies)
            assert_eq!(Wait::CopyAfter.global().sync[0], SYNC_COPY);
            assert_eq!(Wait::CopyBefore.global().sync[1], SYNC_COPY);
            assert_eq!(Wait::CopyAfter.global().access[0], ACCESS_COPY_SOURCE | ACCESS_COPY_DEST);
        }

        #[test]
        fn anything_but_a_copy_records_the_wait_after_the_copy_first() {
            // Any command recorded through the list.
            let (list, log) = mock_host_list();
            copies(&list, 1);
            list.pix_set_marker("draw");
            copies(&list, 1);
            log.assert_no_failures();
            assert_eq!(
                *log.ops.lock().unwrap(),
                vec![
                    op(Wait::CopyBefore.global()),
                    op(Wait::CopyAfter.global()),
                    MockListPixOp::SetMarker("draw".to_owned()),
                    // (not folded: the marker came between)
                    op(Wait::CopyBefore.global()),
                ]
            );

            // A wait of the layer's own other than a copy's.
            let (list, log) = mock_host_list();
            copies(&list, 1);
            wait(&list, Wait::ClampAfter);
            log.assert_no_failures();
            assert_eq!(
                *log.ops.lock().unwrap(),
                vec![op(Wait::CopyBefore.global()), op(Wait::CopyAfter.global()), op(Wait::ClampAfter.global())]
            );

            // A global barrier through the list as `ID3D12GraphicsCommandList7` (the
            // title's barriers, the exposure wait, full waits).
            let (list, log) = mock_host_list();
            copies(&list, 1);
            record(list.list.list7(), &[FULL], &[]);
            log.assert_no_failures();
            assert_eq!(
                *log.ops.lock().unwrap(),
                vec![op(Wait::CopyBefore.global()), op(Wait::CopyAfter.global()), op(FULL)]
            );
        }

        /// `n` copies of constants into the list's constants buffer, each
        /// between its own waits as `HostList::card_constants_at` records
        /// them.
        fn constants(list: &HostList, n: usize) {
            for _ in 0..n {
                wait(list, Wait::ConstantsBefore);
                wait(list, Wait::ConstantsAfter);
            }
        }

        #[test]
        fn constants_waits_are_the_copies_full_waits() {
            // Before: every earlier access (shader and copy writes of the
            // host copy read; any read of the buffer range written).
            assert_eq!(Wait::ConstantsBefore.global(), Wait::CopyBefore.global());
            assert_eq!(Wait::ConstantsBefore.global().sync[0], SYNC_ALL);
            assert_eq!(Wait::ConstantsBefore.global().access[0], ACCESS_COMMON);
            // After: everything (the shaders' constant and raw reads).
            assert_eq!(Wait::ConstantsAfter.global(), Wait::CopyAfter.global());
            assert_eq!(Wait::ConstantsAfter.global().sync[1], SYNC_ALL);
            assert_eq!(Wait::ConstantsAfter.global().access[1], ACCESS_COMMON);
        }

        #[test]
        fn one_copy_of_constants_waits_before_and_after() {
            let (list, log) = mock_host_list();
            constants(&list, 1);
            list.close();
            log.assert_no_failures();
            assert_eq!(
                *log.ops.lock().unwrap(),
                vec![op(Wait::CopyBefore.global()), op(Wait::CopyAfter.global()), MockListPixOp::Close]
            );
        }

        #[test]
        fn copies_of_constants_in_a_row_wait_once_ahead_and_once_behind() {
            for n in 2..=8 {
                let (list, log) = mock_host_list();
                constants(&list, n);
                list.close();
                log.assert_no_failures();
                // (three legacy barrier calls a copy before)
                assert_eq!(
                    *log.ops.lock().unwrap(),
                    vec![op(Wait::CopyBefore.global()), op(Wait::CopyAfter.global()), MockListPixOp::Close],
                    "{n} copies of constants"
                );
            }
        }

        #[test]
        fn copies_of_constants_wait_on_other_copies_and_others_on_them() {
            // A title copy may write the host copy the constants are read
            // from: read after write.
            let (list, log) = mock_host_list();
            copies(&list, 1);
            constants(&list, 2);
            list.close();
            log.assert_no_failures();
            assert_eq!(
                *log.ops.lock().unwrap(),
                vec![
                    op(Wait::CopyBefore.global()),
                    op(COPY_TO_COPY),
                    op(Wait::CopyAfter.global()),
                    MockListPixOp::Close
                ]
            );

            // A title copy may write the host copy the constants were read
            // from: write after read.
            let (list, log) = mock_host_list();
            constants(&list, 2);
            copies(&list, 1);
            constants(&list, 1);
            list.close();
            log.assert_no_failures();
            assert_eq!(
                *log.ops.lock().unwrap(),
                vec![
                    op(Wait::CopyBefore.global()),
                    op(COPY_TO_COPY),
                    op(COPY_TO_COPY),
                    op(Wait::CopyAfter.global()),
                    MockListPixOp::Close
                ]
            );
        }

        #[test]
        fn anything_but_a_copy_records_the_wait_after_constants_first() {
            // A draw (any command through the list) between two copies of
            // constants reads the first's range and may write the host
            // copy the second reads: both full waits stand.
            let (list, log) = mock_host_list();
            constants(&list, 1);
            list.pix_set_marker("draw");
            constants(&list, 1);
            list.close();
            log.assert_no_failures();
            assert_eq!(
                *log.ops.lock().unwrap(),
                vec![
                    op(Wait::CopyBefore.global()),
                    op(Wait::CopyAfter.global()),
                    MockListPixOp::SetMarker("draw".to_owned()),
                    op(Wait::CopyBefore.global()),
                    op(Wait::CopyAfter.global()),
                    MockListPixOp::Close
                ]
            );

            // A title barrier call.
            let (list, log) = mock_host_list();
            constants(&list, 1);
            record(list.list.list7(), &[FULL], &[]);
            log.assert_no_failures();
            assert_eq!(
                *log.ops.lock().unwrap(),
                vec![op(Wait::CopyBefore.global()), op(Wait::CopyAfter.global()), op(FULL)]
            );
        }

        /// A title `Barrier` call of one buffer entry `g`, as the title
        /// passes it.
        fn title_call(list: &HostList, g: Global) {
            let record = BufferRecord { sync: g.sync, access: g.access, resource: 0x1000, offset: 0, size: u64::MAX };
            let group = Group { kind: GROUP_BUFFER, count: 1, records: std::ptr::from_ref(&record).cast() };
            title_groups(list, 1, std::ptr::from_ref(&group).cast());
        }

        fn calls(log: &crate::host::pix_test_support::MockListLog) -> u32 {
            log.barrier_calls.load(std::sync::atomic::Ordering::Relaxed)
        }

        #[test]
        fn a_title_call_of_globals_takes_the_held_wait_after_a_copy_in() {
            // The title orders its copy before a shader read.
            let title = Global { sync: [SYNC_COPY, SYNC_ALL_SHADING], access: [ACCESS_COPY_DEST, ACCESS_SHADER_RESOURCE] };
            let (list, log) = mock_host_list();
            copies(&list, 1);
            title_call(&list, title);
            log.assert_no_failures();
            let folded = Wait::CopyAfter.global().union(&title).unwrap();
            // Never narrower than either.
            assert_eq!(folded.sync, [SYNC_COPY, SYNC_ALL]);
            assert_eq!(folded.access, [ACCESS_COPY_SOURCE | ACCESS_COPY_DEST, ACCESS_COMMON]);
            // (held for what follows: recorded ahead of the next command)
            assert_eq!(*log.ops.lock().unwrap(), vec![op(Wait::CopyBefore.global())]);
            list.pix_set_marker("draw");
            assert_eq!(
                *log.ops.lock().unwrap(),
                vec![op(Wait::CopyBefore.global()), op(folded), MockListPixOp::SetMarker("draw".to_owned())]
            );
            // The copy's wait ahead, then one call where there were two.
            assert_eq!(calls(&log), 2);

            // The same behind copies of constants.
            let (list, log) = mock_host_list();
            for _ in 0..3 {
                wait(&list, Wait::ConstantsBefore);
                wait(&list, Wait::ConstantsAfter);
            }
            title_call(&list, title);
            list.close();
            log.assert_no_failures();
            assert_eq!(
                *log.ops.lock().unwrap(),
                vec![op(Wait::CopyBefore.global()), op(folded), MockListPixOp::Close]
            );
            assert_eq!(calls(&log), 2);
        }

        #[test]
        fn a_title_call_with_no_wait_held_is_recorded_ahead_of_the_next_command() {
            let title = Global { sync: [SYNC_COMPUTE_SHADING, SYNC_ALL_SHADING], access: [ACCESS_UNORDERED_ACCESS, ACCESS_SHADER_RESOURCE] };
            let (list, log) = mock_host_list();
            title_call(&list, title);
            assert_eq!(calls(&log), 0);
            list.pix_set_marker("draw");
            log.assert_no_failures();
            assert_eq!(*log.ops.lock().unwrap(), vec![op(title), MockListPixOp::SetMarker("draw".to_owned())]);
            assert_eq!(calls(&log), 1);

            // A wait held, then something else recorded: flushed on its own
            // ahead of it, the title call untouched.
            let (list, log) = mock_host_list();
            copies(&list, 1);
            list.pix_set_marker("draw");
            title_call(&list, title);
            list.close();
            log.assert_no_failures();
            assert_eq!(
                *log.ops.lock().unwrap(),
                vec![
                    op(Wait::CopyBefore.global()),
                    op(Wait::CopyAfter.global()),
                    MockListPixOp::SetMarker("draw".to_owned()),
                    op(title),
                    MockListPixOp::Close
                ]
            );
        }

        #[test]
        fn a_title_call_with_texture_barriers_leaves_the_held_wait_alone() {
            let (list, log) = mock_host_list();
            copies(&list, 1);
            let title = Global { sync: [SYNC_COPY, SYNC_ALL_SHADING], access: [ACCESS_COPY_DEST, ACCESS_SHADER_RESOURCE] };
            let mut read = Read { kept: vec![title], ..Default::default() };
            read.textures.push(Texture {
                sync: [SYNC_COPY, SYNC_ALL_SHADING],
                access: [ACCESS_COPY_DEST, ACCESS_SHADER_RESOURCE],
                layout: [LAYOUT_COPY_DEST, LAYOUT_GENERIC_READ],
                resource: std::ptr::null_mut(),
                sub: WHOLE,
                flags: 0,
            });
            hold_into(&list.list, &mut read);
            assert_eq!(read.kept, vec![title]);
            // (still held: recorded as its own call ahead of the title's)
            assert!(list.list.take_copy_after());
            read.textures.clear();
            log.assert_no_failures();

            // An empty call records nothing and leaves it held too.
            let mut read = Read::default();
            list.list.hold_copy_after(crate::host::HELD_COPY);
            hold_into(&list.list, &mut read);
            assert!(read.kept.is_empty());
            assert!(list.list.take_copy_after());
        }

        #[test]
        fn the_titles_full_wait_drops_the_held_wait_after_a_copy() {
            let (list, log) = mock_host_list();
            copies(&list, 2);
            sync_wait(&list);
            list.close();
            log.assert_no_failures();
            assert_eq!(
                *log.ops.lock().unwrap(),
                vec![op(Wait::CopyBefore.global()), op(COPY_TO_COPY), op(FULL), MockListPixOp::Close]
            );
            // (FULL orders all the wait after the copies orders)
            assert_eq!(FULL.union(&Wait::CopyAfter.global()), Some(FULL));
        }

        #[test]
        fn a_reopened_list_records_no_wait_held_from_before() {
            let (list, log) = mock_host_list();
            copies(&list, 1);
            // (as at a reset of a list not closed: the recording is thrown away)
            assert!(list.list.take_copy_after());
            assert!(!list.list.take_copy_after());
            list.pix_set_marker("next");
            log.assert_no_failures();
            assert_eq!(
                *log.ops.lock().unwrap(),
                vec![op(Wait::CopyBefore.global()), MockListPixOp::SetMarker("next".to_owned())]
            );
        }

        // Buffer copies of known bytes in a row ([`copy_before`], [`copy_after`]).

        /// Bytes `[start, end)` of buffer `buffer`.
        fn span(buffer: usize, start: u64, end: u64) -> Span {
            Span { buffer, start, end }
        }

        /// A copy of `read` into `write`.
        fn spans(read: Span, write: Span) -> CopySpans {
            CopySpans { read, write }
        }

        /// A copy of `len` bytes from buffer 1 at `at` into buffer 2 at `at`.
        fn apart(at: u64, len: u64) -> CopySpans {
            spans(span(1, at, at + len), span(2, at, at + len))
        }

        /// `copy` on the card between its own waits, as `crate::list`
        /// `copy_owned` records a copy of two buffers of their own.
        fn span_copy(list: &HostList, copy: CopySpans) {
            copy_before(list, copy);
            copy_after(list, copy);
        }

        #[test]
        fn copies_conflict_on_any_write_to_shared_bytes_only() {
            let a = spans(span(1, 0, 100), span(2, 0, 100));
            // Read after write: reads what `a` wrote.
            assert!(copies_conflict(&[a], &spans(span(2, 50, 60), span(3, 0, 10))));
            // Write after write.
            assert!(copies_conflict(&[a], &spans(span(4, 0, 10), span(2, 99, 120))));
            // Write after read: writes what `a` read.
            assert!(copies_conflict(&[a], &spans(span(4, 0, 10), span(1, 0, 1))));
            // Read after read is no hazard.
            assert!(!copies_conflict(&[a], &spans(span(1, 0, 100), span(3, 0, 100))));
            // Touching ends share no byte.
            assert!(!copies_conflict(&[a], &spans(span(2, 100, 200), span(1, 100, 200))));
            assert!(!copies_conflict(&[a], &spans(span(1, 100, 200), span(2, 100, 200))));
            // The same offsets of other buffers share no byte.
            assert!(!copies_conflict(&[a], &spans(span(5, 0, 100), span(6, 0, 100))));
            // Any one of the copies before is enough.
            let b = apart(1000, 100);
            assert!(copies_conflict(&[b, a], &spans(span(2, 0, 1), span(7, 0, 1))));
            assert!(!copies_conflict(&[], &a));
        }

        #[test]
        fn copies_of_bytes_apart_in_a_row_share_one_wait_before_and_after() {
            for n in 1..=5u64 {
                let (list, log) = mock_host_list();
                for k in 0..n {
                    span_copy(&list, apart(k * 256, 256));
                }
                list.close();
                log.assert_no_failures();
                assert_eq!(
                    *log.ops.lock().unwrap(),
                    vec![op(Wait::CopyBefore.global()), op(Wait::CopyAfter.global()), MockListPixOp::Close],
                    "{n} copies"
                );
                assert_eq!(log.barrier_calls.load(std::sync::atomic::Ordering::Relaxed), 2, "{n} copies");
            }
        }

        #[test]
        fn a_copy_of_bytes_a_copy_before_wrote_or_read_waits_on_the_copies() {
            // (read after write, write after write, write after read)
            for second in [
                spans(span(2, 10, 20), span(3, 0, 10)),
                spans(span(3, 0, 10), span(2, 0, 10)),
                spans(span(3, 0, 10), span(1, 90, 110)),
            ] {
                let (list, log) = mock_host_list();
                span_copy(&list, apart(0, 100));
                span_copy(&list, second);
                list.close();
                log.assert_no_failures();
                assert_eq!(
                    *log.ops.lock().unwrap(),
                    vec![
                        op(Wait::CopyBefore.global()),
                        op(COPY_TO_COPY),
                        op(Wait::CopyAfter.global()),
                        MockListPixOp::Close
                    ],
                    "{second:?}"
                );
            }
        }

        #[test]
        fn the_copies_before_a_wait_between_copies_are_not_looked_at_again() {
            // `a` writes 2[0, 100); `b` reads it (a wait); `c` writes 1[0, 100),
            // which `a` read, and reads 2[0, 100) again: behind the wait `a` is
            // ordered, and against `b` alone (reads of 2, writes of 3) there is
            // no hazard.
            let (list, log) = mock_host_list();
            span_copy(&list, apart(0, 100));
            span_copy(&list, spans(span(2, 0, 100), span(3, 0, 100)));
            span_copy(&list, spans(span(2, 0, 100), span(1, 0, 100)));
            list.close();
            log.assert_no_failures();
            assert_eq!(
                *log.ops.lock().unwrap(),
                vec![op(Wait::CopyBefore.global()), op(COPY_TO_COPY), op(Wait::CopyAfter.global()), MockListPixOp::Close]
            );
        }

        #[test]
        fn anything_recorded_between_copies_of_bytes_apart_keeps_every_wait() {
            // A command through the list records the wait after the copy, and
            // the next copy waits for everything before it again.
            let (list, log) = mock_host_list();
            span_copy(&list, apart(0, 16));
            list.pix_set_marker("draw");
            span_copy(&list, apart(16, 16));
            list.close();
            log.assert_no_failures();
            assert_eq!(
                *log.ops.lock().unwrap(),
                vec![
                    op(Wait::CopyBefore.global()),
                    op(Wait::CopyAfter.global()),
                    MockListPixOp::SetMarker("draw".to_owned()),
                    op(Wait::CopyBefore.global()),
                    op(Wait::CopyAfter.global()),
                    MockListPixOp::Close
                ]
            );

            // A wait of the layer's own other than a copy's.
            let (list, log) = mock_host_list();
            span_copy(&list, apart(0, 16));
            wait(&list, Wait::ClampAfter);
            span_copy(&list, apart(16, 16));
            log.assert_no_failures();
            assert_eq!(
                *log.ops.lock().unwrap(),
                vec![
                    op(Wait::CopyBefore.global()),
                    op(Wait::CopyAfter.global()),
                    op(Wait::ClampAfter.global()),
                    op(Wait::CopyBefore.global()),
                ]
            );
        }

        #[test]
        fn a_copy_of_unknown_bytes_beside_copies_of_known_ones_keeps_its_wait() {
            // Unknown after known: the copies' wait between, as before.
            let (list, log) = mock_host_list();
            span_copy(&list, apart(0, 16));
            copies(&list, 1);
            // Known after unknown: the unknown copy's bytes may be anything.
            span_copy(&list, apart(16, 16));
            list.close();
            log.assert_no_failures();
            assert_eq!(
                *log.ops.lock().unwrap(),
                vec![
                    op(Wait::CopyBefore.global()),
                    op(COPY_TO_COPY),
                    op(COPY_TO_COPY),
                    op(Wait::CopyAfter.global()),
                    MockListPixOp::Close
                ]
            );

            // Behind copies of constants: as behind any other copy.
            let (list, log) = mock_host_list();
            wait(&list, Wait::ConstantsBefore);
            wait(&list, Wait::ConstantsAfter);
            span_copy(&list, apart(0, 16));
            list.close();
            log.assert_no_failures();
            assert_eq!(
                *log.ops.lock().unwrap(),
                vec![op(Wait::CopyBefore.global()), op(COPY_TO_COPY), op(Wait::CopyAfter.global()), MockListPixOp::Close]
            );
        }

        #[test]
        fn at_most_so_many_copies_share_one_wait() {
            let (list, log) = mock_host_list();
            for k in 0..(MOST_SPANS as u64 * 2 + 1) {
                span_copy(&list, apart(k * 16, 16));
            }
            list.close();
            log.assert_no_failures();
            let mut want = vec![op(Wait::CopyBefore.global())];
            want.extend([op(COPY_TO_COPY), op(COPY_TO_COPY)]);
            want.extend([op(Wait::CopyAfter.global()), MockListPixOp::Close]);
            assert_eq!(*log.ops.lock().unwrap(), want);
        }

        #[test]
        fn a_reopened_list_forgets_the_bytes_of_its_copies() {
            let (list, log) = mock_host_list();
            span_copy(&list, apart(0, 16));
            // (as at a reset of a list not closed: the recording is thrown away)
            assert!(list.list.take_copy_after());
            span_copy(&list, apart(16, 16));
            list.close();
            log.assert_no_failures();
            assert_eq!(
                *log.ops.lock().unwrap(),
                vec![
                    op(Wait::CopyBefore.global()),
                    op(Wait::CopyBefore.global()),
                    op(Wait::CopyAfter.global()),
                    MockListPixOp::Close
                ]
            );
        }

        #[test]
        fn a_title_barrier_behind_copies_of_known_bytes_folds_their_wait_as_before() {
            // The held wait is a copy's wait like any other to the title's.
            let (list, log) = mock_host_list();
            span_copy(&list, apart(0, 16));
            span_copy(&list, apart(16, 16));
            sync_wait(&list);
            list.close();
            log.assert_no_failures();
            assert_eq!(*log.ops.lock().unwrap(), vec![op(Wait::CopyBefore.global()), op(FULL), MockListPixOp::Close]);
        }

        #[test]
        fn the_wait_ahead_of_copies_of_what_earlier_work_wrote_is_one_call_with_textures() {
            assert_eq!(Wait::CopyBefore.global(), COPY_BEFORE);
            // All earlier work, any access, before every copy.
            assert_eq!(COPY_BEFORE.sync, [SYNC_ALL, SYNC_COPY]);
            assert_eq!(COPY_BEFORE.access, [ACCESS_COMMON, ACCESS_COMMON]);
            let (list, log) = mock_host_list();
            let texture = Texture {
                sync: [SYNC_ALL, SYNC_COPY],
                access: [ACCESS_COMMON, ACCESS_COPY_SOURCE],
                layout: [LAYOUT_COMMON, LAYOUT_COPY_SOURCE],
                resource: 0x1000 as *mut std::ffi::c_void,
                sub: WHOLE,
                flags: 0,
            };
            record(list.list.list7(), &[COPY_BEFORE], &[texture]);
            log.assert_no_failures();
            assert_eq!(log.barrier_calls.load(std::sync::atomic::Ordering::Relaxed), 1);
            assert_eq!(
                *log.ops.lock().unwrap(),
                vec![
                    op(COPY_BEFORE),
                    MockListPixOp::Texture([SYNC_ALL, SYNC_COPY], [LAYOUT_COMMON, LAYOUT_COPY_SOURCE], 0x1000)
                ]
            );
        }

        // Title calls with texture barriers in a row ([`hold_batch`]).

        /// A texture barrier on the (never dereferenced) resource `at`.
        fn tex(at: usize, sync: [u32; 2], layout: [u32; 2]) -> Texture {
            Texture {
                sync,
                access: [ACCESS_COMMON; 2],
                layout,
                resource: at as *mut core::ffi::c_void,
                sub: WHOLE,
                flags: 0,
            }
        }

        fn tex_op(t: &Texture) -> MockListPixOp {
            MockListPixOp::Texture(t.sync, t.layout, t.resource as usize)
        }

        /// A title call of `globals` and `textures` as [`title_groups`]
        /// records it once read.
        fn texture_call(list: &HostList, globals: &[Global], textures: &[Texture]) {
            let mut read = Read { kept: globals.to_vec(), ..Default::default() };
            read.textures.extend_from_slice(textures);
            hold_batch(&list.list, &mut read);
        }

        /// Compute writes, then pixel shaders read; render target writes,
        /// then copies read: neither waits for the other's after scope.
        const COMPUTE_TO_PIXEL: [u32; 2] = [SYNC_COMPUTE_SHADING, 0x10];
        const TARGET_TO_COPY: [u32; 2] = [0x40, SYNC_COPY];
        /// Pixel shaders read, then compute writes: waits for COMPUTE_TO_PIXEL.
        const PIXEL_TO_COMPUTE: [u32; 2] = [0x10, SYNC_COMPUTE_SHADING];

        #[test]
        fn chains_is_the_overlap_of_after_and_before_scopes() {
            assert!(!chains(0x10, 0x40));
            assert!(!chains(SYNC_COPY, SYNC_COMPUTE_SHADING));
            assert!(chains(0x10, 0x10 | 0x40));
            // NONE waits for and is waited on by nothing.
            assert!(!chains(SYNC_NONE, SYNC_ALL));
            assert!(!chains(SYNC_ALL, SYNC_NONE));
            // ALL, DRAW, ALL_SHADING, NON_PIXEL_SHADING and unknown bits
            // overlap every stage.
            for wide in [SYNC_ALL, 0x2, SYNC_ALL_SHADING, 0x2000, 0x80_0000, 0x8000_0000] {
                assert!(chains(wide, SYNC_COPY), "{wide:#x}");
                assert!(chains(SYNC_COPY, wide), "{wide:#x}");
            }
        }

        #[test]
        fn texture_calls_on_distinct_textures_waiting_for_none_are_one_call() {
            let (list, log) = mock_host_list();
            let a = tex(0x1000, COMPUTE_TO_PIXEL, [LAYOUT_UNORDERED_ACCESS, LAYOUT_GENERIC_READ]);
            let b = tex(0x2000, TARGET_TO_COPY, [LAYOUT_RENDER_TARGET, LAYOUT_COPY_SOURCE]);
            texture_call(&list, &[], &[a]);
            texture_call(&list, &[], &[b]);
            // (held for what follows)
            assert_eq!(calls(&log), 0);
            list.pix_set_marker("draw");
            log.assert_no_failures();
            assert_eq!(
                *log.ops.lock().unwrap(),
                vec![tex_op(&a), tex_op(&b), MockListPixOp::SetMarker("draw".to_owned())]
            );
            assert_eq!(calls(&log), 1);
        }

        #[test]
        fn texture_calls_on_the_same_texture_stay_two_calls_in_order() {
            let (list, log) = mock_host_list();
            let a = tex(0x1000, COMPUTE_TO_PIXEL, [LAYOUT_UNORDERED_ACCESS, LAYOUT_GENERIC_READ]);
            // (no chain by sync, but the same texture's next layout change)
            let b = tex(0x1000, TARGET_TO_COPY, [LAYOUT_GENERIC_READ, LAYOUT_COPY_SOURCE]);
            texture_call(&list, &[], &[a]);
            texture_call(&list, &[], &[b]);
            list.close();
            log.assert_no_failures();
            assert_eq!(*log.ops.lock().unwrap(), vec![tex_op(&a), tex_op(&b), MockListPixOp::Close]);
            assert_eq!(calls(&log), 2);
        }

        #[test]
        fn a_texture_call_that_waits_for_the_held_one_stays_a_call_of_its_own() {
            let (list, log) = mock_host_list();
            let a = tex(0x1000, COMPUTE_TO_PIXEL, [LAYOUT_UNORDERED_ACCESS, LAYOUT_GENERIC_READ]);
            let b = tex(0x2000, PIXEL_TO_COMPUTE, [LAYOUT_GENERIC_READ, LAYOUT_UNORDERED_ACCESS]);
            texture_call(&list, &[], &[a]);
            texture_call(&list, &[], &[b]);
            list.close();
            log.assert_no_failures();
            // Unchanged scopes, in order, two calls.
            assert_eq!(*log.ops.lock().unwrap(), vec![tex_op(&a), tex_op(&b), MockListPixOp::Close]);
            assert_eq!(calls(&log), 2);
        }

        #[test]
        fn a_held_global_joins_a_texture_call_only_where_it_does_not_wait_for_it() {
            // Compute writes a buffer read by pixel shaders; then a target
            // is taken to a copy's read: one call, nothing narrowed.
            let g = Global { sync: COMPUTE_TO_PIXEL, access: [ACCESS_UNORDERED_ACCESS, ACCESS_SHADER_RESOURCE] };
            let t = tex(0x1000, TARGET_TO_COPY, [LAYOUT_RENDER_TARGET, LAYOUT_COPY_SOURCE]);
            let (list, log) = mock_host_list();
            title_call(&list, g);
            texture_call(&list, &[], &[t]);
            list.close();
            log.assert_no_failures();
            assert_eq!(*log.ops.lock().unwrap(), vec![op(g), tex_op(&t), MockListPixOp::Close]);
            assert_eq!(calls(&log), 1);

            // A texture whose before scope is the global's after scope
            // waits for it: recorded after it, as before.
            let t = tex(0x1000, PIXEL_TO_COMPUTE, [LAYOUT_GENERIC_READ, LAYOUT_UNORDERED_ACCESS]);
            let (list, log) = mock_host_list();
            title_call(&list, g);
            texture_call(&list, &[], &[t]);
            list.close();
            log.assert_no_failures();
            assert_eq!(*log.ops.lock().unwrap(), vec![op(g), tex_op(&t), MockListPixOp::Close]);
            assert_eq!(calls(&log), 2);

            // The copy's wait after (ALL after) is waited for by anything.
            let t = tex(0x1000, TARGET_TO_COPY, [LAYOUT_RENDER_TARGET, LAYOUT_COPY_SOURCE]);
            let (list, log) = mock_host_list();
            copies(&list, 1);
            texture_call(&list, &[], &[t]);
            list.close();
            log.assert_no_failures();
            assert_eq!(
                *log.ops.lock().unwrap(),
                vec![op(Wait::CopyBefore.global()), op(Wait::CopyAfter.global()), tex_op(&t), MockListPixOp::Close]
            );
            assert_eq!(calls(&log), 3);
        }

        #[test]
        fn a_global_call_behind_a_held_batch_joins_it_only_where_it_does_not_wait_for_it() {
            let mut t = tex(0x1000, COMPUTE_TO_PIXEL, [LAYOUT_UNORDERED_ACCESS, LAYOUT_GENERIC_READ]);
            t.access = [ACCESS_UNORDERED_ACCESS, ACCESS_SHADER_RESOURCE];
            let free = Global { sync: TARGET_TO_COPY, access: [0x4, ACCESS_COPY_SOURCE] };
            let (list, log) = mock_host_list();
            texture_call(&list, &[], &[t]);
            title_call(&list, free);
            list.close();
            log.assert_no_failures();
            // Order-preserving mixed coalescing keeps the texture prefix ahead of the global.
            assert_eq!(*log.ops.lock().unwrap(), vec![tex_op(&t), op(free), MockListPixOp::Close]);
            assert_eq!(calls(&log), 1);

            // The title's full wait waits for everything: two calls.
            let (list, log) = mock_host_list();
            texture_call(&list, &[], &[t]);
            sync_wait(&list);
            list.close();
            log.assert_no_failures();
            assert_eq!(*log.ops.lock().unwrap(), vec![tex_op(&t), op(FULL), MockListPixOp::Close]);
            assert_eq!(calls(&log), 2);

            // A copy's wait before is recorded behind the batch.
            let (list, log) = mock_host_list();
            texture_call(&list, &[], &[t]);
            copies(&list, 1);
            list.close();
            log.assert_no_failures();
            assert_eq!(
                *log.ops.lock().unwrap(),
                vec![tex_op(&t), op(Wait::CopyBefore.global()), op(Wait::CopyAfter.global()), MockListPixOp::Close]
            );
        }

        #[test]
        fn mixed_groups_keep_native_order_masks_and_transition_run_boundaries() {
            let mut a = tex(0x1000, COMPUTE_TO_PIXEL, [LAYOUT_UNORDERED_ACCESS, LAYOUT_GENERIC_READ]);
            a.access = [ACCESS_UNORDERED_ACCESS, ACCESS_SHADER_RESOURCE];
            let mut b = tex(0x2000, COMPUTE_TO_PIXEL, [LAYOUT_UNORDERED_ACCESS, LAYOUT_GENERIC_READ]);
            b.access = [ACCESS_UNORDERED_ACCESS, ACCESS_SHADER_RESOURCE];
            let g = Global { sync: TARGET_TO_COPY, access: [ACCESS_SHADER_RESOURCE; 2] };
            let mut pending = Batch::new(&[], &[a]);
            assert!(!pending.try_merge_with(&[g], &[], false));
            assert!(pending.try_merge_with(&[g], &[], true));
            assert!(pending.try_merge_with(&[g], &[], true));
            assert_eq!(pending.globals, [g]);
            assert_eq!(pending.prefix, 1);
            let (before, after) = pending.textures.split_at(pending.prefix);
            record_ordered_groups(&pending.globals, before, after, |groups| {
                assert_eq!(groups.len(), 2);
                assert_eq!(groups[0].Type, D3D12_BARRIER_TYPE_TEXTURE);
                assert_eq!(groups[1].Type, D3D12_BARRIER_TYPE_GLOBAL);
            });

            pending.clear();
            assert_eq!(pending.prefix, 0);
            assert!(pending.try_merge_with(&[], &[a], true));
            assert!(pending.try_merge_with(&[g], &[b], true));
            assert!(!pending.try_merge_with(&[g], &[], true), "cannot fold across a second transition");
            let (before, after) = pending.textures.split_at(pending.prefix);
            record_ordered_groups(&pending.globals, before, after, |groups| {
                assert_eq!(groups.len(), 3);
                assert!(groups.iter().all(|group| group.NumBarriers == 1));
                assert_eq!(groups[0].Type, D3D12_BARRIER_TYPE_TEXTURE);
                assert_eq!(groups[1].Type, D3D12_BARRIER_TYPE_GLOBAL);
                assert_eq!(groups[2].Type, D3D12_BARRIER_TYPE_TEXTURE);
            });

            let mut reverse = Batch::new(&[g], &[]);
            assert!(reverse.try_merge_with(&[], &[a], true));
            let (before, after) = reverse.textures.split_at(reverse.prefix);
            record_ordered_groups(&reverse.globals, before, after, |groups| {
                assert_eq!(groups.len(), 2);
                assert_eq!(groups[0].Type, D3D12_BARRIER_TYPE_GLOBAL);
                assert_eq!(groups[1].Type, D3D12_BARRIER_TYPE_TEXTURE);
            });
            assert!(!reverse.try_merge_with(&[g], &[], true));
        }

        #[test]
        fn mixed_groups_reject_raw_war_waw_and_unknown_access_in_texture_first_and_preserve_g_then_t() {
            let read = ACCESS_SHADER_RESOURCE;
            let write = ACCESS_UNORDERED_ACCESS;
            for first in [read, write, ACCESS_COMMON, ACCESS_NO_ACCESS, 0x4000_0000] {
                for second in [read, write, ACCESS_COMMON, ACCESS_NO_ACCESS, 0x4000_0000] {
                    let mut t = tex(0x1000, COMPUTE_TO_PIXEL, [LAYOUT_UNORDERED_ACCESS, LAYOUT_GENERIC_READ]);
                    let mut g = Global { sync: TARGET_TO_COPY, access: [read; 2] };
                    t.access = [read, first];
                    g.access[0] = second;
                    let mut pending = Batch::new(&[], &[t]);
                    let merged = pending.try_merge_with(&[g], &[], true);
                    assert_eq!(merged, first == read && second == read, "T->G {first:x} {second:x}");
                    if !merged {
                        assert_eq!(pending.prefix, 0);
                        assert!(pending.globals.is_empty());
                        assert!(!pending.textures.is_empty());
                    }
                }
            }
            // Baseline G-then-T keeps coalescing both when mixed=false and mixed=true.
            for mixed in [false, true] {
                let g = Global { sync: TARGET_TO_COPY, access: [write, read] };
                let mut t = tex(0x1000, COMPUTE_TO_PIXEL, [LAYOUT_UNORDERED_ACCESS, LAYOUT_GENERIC_READ]);
                t.access = [write, read];
                let mut pending = Batch::new(&[g], &[]);
                assert!(pending.try_merge_with(&[], &[t], mixed), "G->T parity mixed={mixed}");
                assert_eq!(pending.prefix, 0);
            }
        }

        #[test]
        fn mixed_groups_respect_splits_discard_full_and_buffer_only_globals() {
            let mut a = tex(0x1000, COMPUTE_TO_PIXEL, [LAYOUT_UNORDERED_ACCESS, LAYOUT_GENERIC_READ]);
            a.access = [ACCESS_UNORDERED_ACCESS, ACCESS_SHADER_RESOURCE];
            let g = Global { sync: TARGET_TO_COPY, access: [0x2; 2] }; // CONSTANT_BUFFER (buffer-only)
            assert!(Batch::new(&[], &[a]).try_merge_with(&[g], &[], true));
            for side in 0..2 {
                let mut split = g;
                split.sync[side] = SYNC_SPLIT;
                let mut no_access = g;
                no_access.access[side] = ACCESS_NO_ACCESS;
                for fence in [FULL, split, no_access] {
                    assert!(!Batch::new(&[], &[a]).try_merge_with(&[fence], &[], true));
                }
                let mut undefined = a;
                undefined.layout[side] = LAYOUT_UNDEFINED;
                assert!(!Batch::new(&[], &[undefined]).try_merge_with(&[g], &[], true));
            }
            let mut discard = a;
            discard.flags = 1;
            assert!(!Batch::new(&[], &[discard]).try_merge_with(&[g], &[], true));
        }

        #[test]
        fn a_reopened_list_drops_a_held_batch() {
            let (list, log) = mock_host_list();
            let t = tex(0x1000, COMPUTE_TO_PIXEL, [LAYOUT_UNORDERED_ACCESS, LAYOUT_GENERIC_READ]);
            texture_call(&list, &[], &[t]);
            // (as `HostList::open`: the recording is thrown away)
            assert!(list.list.take_copy_after());
            forget_held(list.list.raw7());
            assert!(take_held_batch(list.list.raw7().as_raw() as usize).is_none());
            list.pix_set_marker("next");
            log.assert_no_failures();
            assert_eq!(*log.ops.lock().unwrap(), vec![MockListPixOp::SetMarker("next".to_owned())]);
            assert_eq!(calls(&log), 0);
        }

        #[test]
        fn legacy_uav_waits_in_a_row_are_one_full_wait() {
            let (list, log) = mock_host_list();
            uav_wait(&list);
            title_call(&list, READ_AFTER_COMPUTE);
            uav_wait(&list);
            list.close();
            log.assert_no_failures();
            assert_eq!(*log.ops.lock().unwrap(), vec![op(FULL), MockListPixOp::Close]);
            assert_eq!(calls(&log), 1);
        }

        // Calls of global barriers in a row, with no command between.

        const READ_AFTER_COMPUTE: Global =
            Global { sync: [SYNC_COMPUTE_SHADING, SYNC_ALL_SHADING], access: [ACCESS_UNORDERED_ACCESS, ACCESS_SHADER_RESOURCE] };
        const READ_AFTER_COPY: Global =
            Global { sync: [SYNC_COPY, SYNC_ALL_SHADING], access: [ACCESS_COPY_DEST, ACCESS_SHADER_RESOURCE] };
        /// Render target access: no one layout allows it with unordered access.
        const TARGET: Global = Global { sync: [SYNC_ALL_SHADING; 2], access: [0x8; 2] };
        const UNORDERED: Global = Global { sync: [SYNC_COMPUTE_SHADING; 2], access: [ACCESS_UNORDERED_ACCESS; 2] };

        /// Whether `u` orders all `g` orders: every sync and access bit of
        /// `g`'s (ALL and any access, COMMON, taking in every other).
        fn covers(u: &Global, g: &Global) -> bool {
            let sync = |i: usize| u.sync[i] == SYNC_ALL || u.sync[i] & g.sync[i] == g.sync[i];
            let access = |i: usize| {
                u.access[i] == ACCESS_COMMON || g.access[i] == ACCESS_NO_ACCESS || u.access[i] & g.access[i] == g.access[i]
            };
            sync(0) && sync(1) && access(0) && access(1)
        }

        #[test]
        fn title_global_calls_in_a_row_are_one_call() {
            let (list, log) = mock_host_list();
            title_call(&list, READ_AFTER_COMPUTE);
            title_call(&list, READ_AFTER_COPY);
            title_call(&list, READ_AFTER_COMPUTE);
            // (nothing yet: held for what follows)
            assert_eq!(calls(&log), 0);
            list.close();
            log.assert_no_failures();
            let folded = READ_AFTER_COMPUTE.union(&READ_AFTER_COPY).unwrap();
            assert_eq!(*log.ops.lock().unwrap(), vec![op(folded), MockListPixOp::Close]);
            assert_eq!(calls(&log), 1);
            // The one call orders what each did, and across them (the
            // first's before scope before the second's after scope).
            assert!(covers(&folded, &READ_AFTER_COMPUTE) && covers(&folded, &READ_AFTER_COPY));
            assert!(folded.global_takes());
        }

        #[test]
        fn title_globals_no_one_barrier_takes_stay_calls_of_their_own_in_order() {
            assert_eq!(TARGET.union(&UNORDERED), None);
            let (list, log) = mock_host_list();
            title_call(&list, TARGET);
            title_call(&list, UNORDERED);
            list.pix_set_marker("dispatch");
            log.assert_no_failures();
            assert_eq!(
                *log.ops.lock().unwrap(),
                vec![op(TARGET), op(UNORDERED), MockListPixOp::SetMarker("dispatch".to_owned())]
            );
            assert_eq!(calls(&log), 2);
        }

        #[test]
        fn a_title_call_ahead_of_a_copy_is_one_call_with_the_copys_wait() {
            let (list, log) = mock_host_list();
            title_call(&list, READ_AFTER_COMPUTE);
            copies(&list, 1);
            list.close();
            log.assert_no_failures();
            let folded = READ_AFTER_COMPUTE.union(&Wait::CopyBefore.global()).unwrap();
            // Everything before (the copy's wait's), the title's after scope
            // and the copy after.
            assert_eq!(folded, Global { sync: [SYNC_ALL, SYNC_ALL_SHADING | SYNC_COPY], access: [ACCESS_COMMON; 2] });
            assert!(covers(&folded, &Wait::CopyBefore.global()) && covers(&folded, &READ_AFTER_COMPUTE));
            assert_eq!(
                *log.ops.lock().unwrap(),
                vec![op(folded), op(Wait::CopyAfter.global()), MockListPixOp::Close]
            );
            // (three where there were four)
            assert_eq!(calls(&log), 2);

            // Ahead of copies of constants alike.
            let (list, log) = mock_host_list();
            title_call(&list, READ_AFTER_COMPUTE);
            constants(&list, 2);
            list.close();
            log.assert_no_failures();
            assert_eq!(
                *log.ops.lock().unwrap(),
                vec![op(folded), op(Wait::CopyAfter.global()), MockListPixOp::Close]
            );
        }

        #[test]
        fn a_title_call_between_two_copies_is_one_call_with_both_waits() {
            let (list, log) = mock_host_list();
            copies(&list, 1);
            title_call(&list, READ_AFTER_COPY);
            copies(&list, 1);
            list.close();
            log.assert_no_failures();
            let folded = Wait::CopyAfter
                .global()
                .union(&READ_AFTER_COPY)
                .and_then(|u| u.union(&Wait::CopyBefore.global()))
                .unwrap();
            assert_eq!(folded, FULL);
            assert_eq!(
                *log.ops.lock().unwrap(),
                vec![op(Wait::CopyBefore.global()), op(folded), op(Wait::CopyAfter.global()), MockListPixOp::Close]
            );
            assert_eq!(calls(&log), 3);
        }

        #[test]
        fn the_titles_full_wait_takes_in_title_calls_on_either_side() {
            let (list, log) = mock_host_list();
            title_call(&list, READ_AFTER_COMPUTE);
            sync_wait(&list);
            title_call(&list, TARGET);
            title_call(&list, UNORDERED);
            list.close();
            log.assert_no_failures();
            assert_eq!(*log.ops.lock().unwrap(), vec![op(FULL), MockListPixOp::Close]);
            assert_eq!(calls(&log), 1);

            let (list, log) = mock_host_list();
            sync_wait(&list);
            list.pix_set_marker("draw");
            sync_wait(&list);
            list.close();
            log.assert_no_failures();
            assert_eq!(
                *log.ops.lock().unwrap(),
                vec![op(FULL), MockListPixOp::SetMarker("draw".to_owned()), op(FULL), MockListPixOp::Close]
            );
        }

        #[test]
        fn a_call_with_texture_barriers_records_a_held_global_on_its_own_first() {
            let (list, log) = mock_host_list();
            title_call(&list, READ_AFTER_COMPUTE);
            let mut read = Read { kept: vec![READ_AFTER_COPY], ..Default::default() };
            read.textures.push(Texture {
                sync: [SYNC_COPY, SYNC_ALL_SHADING],
                access: [ACCESS_COPY_DEST, ACCESS_SHADER_RESOURCE],
                layout: [LAYOUT_COPY_DEST, LAYOUT_GENERIC_READ],
                resource: std::ptr::null_mut(),
                sub: WHOLE,
                flags: 0,
            });
            // Not folded into the call (a layout change is ordered after its
            // own barrier's before scope only) ...
            hold_into(&list.list, &mut read);
            assert_eq!(read.kept, vec![READ_AFTER_COPY]);
            assert_eq!(calls(&log), 0);
            read.textures.clear();
            // ... but recorded alone where the call is recorded through.
            let _ = list.list.list7();
            log.assert_no_failures();
            assert_eq!(*log.ops.lock().unwrap(), vec![op(READ_AFTER_COMPUTE)]);
            assert!(!list.list.take_copy_after());
        }

        #[test]
        fn a_call_of_several_globals_takes_in_a_held_barrier_only_where_it_orders_all_after() {
            // A held global whose after scope is not everything: its own call
            // ahead, the title's call as it is.
            let (list, log) = mock_host_list();
            title_call(&list, READ_AFTER_COMPUTE);
            let mut read = Read { kept: vec![TARGET, UNORDERED], ..Default::default() };
            hold_into(&list.list, &mut read);
            log.assert_no_failures();
            assert_eq!(read.kept, vec![TARGET, UNORDERED]);
            assert_eq!(*log.ops.lock().unwrap(), vec![op(READ_AFTER_COMPUTE)]);

            // A copy's wait (everything after): folded.
            let (list, log) = mock_host_list();
            copies(&list, 1);
            let mut read = Read { kept: vec![TARGET, UNORDERED], ..Default::default() };
            hold_into(&list.list, &mut read);
            log.assert_no_failures();
            assert_eq!(read.kept.len(), 1);
            assert!(orders_all_after(&read.kept[0]));
            for g in [Wait::CopyAfter.global(), TARGET, UNORDERED] {
                assert!(covers(&read.kept[0], &g));
            }
            assert_eq!(*log.ops.lock().unwrap(), vec![op(Wait::CopyBefore.global())]);
        }

        #[test]
        fn a_wait_other_than_a_copys_records_a_held_global_first() {
            let (list, log) = mock_host_list();
            title_call(&list, READ_AFTER_COMPUTE);
            wait(&list, Wait::ClampAfter);
            log.assert_no_failures();
            assert_eq!(*log.ops.lock().unwrap(), vec![op(READ_AFTER_COMPUTE), op(Wait::ClampAfter.global())]);
        }

        #[test]
        fn a_global_recorded_now_takes_in_what_is_held() {
            let (list, log) = mock_host_list();
            copies(&list, 1);
            record_now(&list.list, EXPOSURE_WAIT);
            title_call(&list, READ_AFTER_COMPUTE);
            record_now(&list.list, EXPOSURE_WAIT);
            log.assert_no_failures();
            assert_eq!(
                *log.ops.lock().unwrap(),
                vec![
                    op(Wait::CopyBefore.global()),
                    op(Wait::CopyAfter.global().union(&EXPOSURE_WAIT).unwrap()),
                    op(READ_AFTER_COMPUTE.union(&EXPOSURE_WAIT).unwrap()),
                ]
            );
            assert!(!list.list.take_copy_after());
        }

        #[test]
        fn a_reopened_list_records_no_global_held_from_before() {
            let (list, log) = mock_host_list();
            title_call(&list, READ_AFTER_COMPUTE);
            // (as at a reset: what is held is dropped, the value left behind)
            assert!(list.list.take_copy_after());
            copies(&list, 1);
            list.pix_set_marker("next");
            log.assert_no_failures();
            assert_eq!(
                *log.ops.lock().unwrap(),
                vec![
                    op(Wait::CopyBefore.global()),
                    op(Wait::CopyAfter.global()),
                    MockListPixOp::SetMarker("next".to_owned())
                ]
            );
        }

        #[test]
        fn held_globals_are_kept_per_list() {
            let (one, log_one) = mock_host_list();
            let (two, log_two) = mock_host_list();
            title_call(&one, READ_AFTER_COMPUTE);
            title_call(&two, TARGET);
            title_call(&one, READ_AFTER_COPY);
            two.close();
            one.close();
            log_one.assert_no_failures();
            log_two.assert_no_failures();
            assert_eq!(
                *log_one.ops.lock().unwrap(),
                vec![op(READ_AFTER_COMPUTE.union(&READ_AFTER_COPY).unwrap()), MockListPixOp::Close]
            );
            assert_eq!(*log_two.ops.lock().unwrap(), vec![op(TARGET), MockListPixOp::Close]);
        }

        #[test]
        fn a_fold_never_orders_less_than_its_parts() {
            let parts = [
                READ_AFTER_COMPUTE,
                READ_AFTER_COPY,
                TARGET,
                UNORDERED,
                EXPOSURE_WAIT,
                FULL,
                COPY_TO_COPY,
                Wait::CopyBefore.global(),
                Wait::CopyAfter.global(),
                Wait::ClampAfter.global(),
                Global { sync: [SYNC_COMPUTE_SHADING, SYNC_EXECUTE_INDIRECT], access: [ACCESS_NO_ACCESS, ACCESS_INDIRECT_ARGUMENT] },
            ];
            for a in &parts {
                for b in &parts {
                    if let Some(u) = a.union(b) {
                        assert!(covers(&u, a) && covers(&u, b), "{a:?} + {b:?} = {u:?}");
                        assert!(u.global_takes(), "{u:?}");
                        // (ALL alone; NONE never with an access)
                        for s in u.sync {
                            assert!(s == SYNC_ALL || s & SYNC_ALL == 0);
                        }
                    }
                }
            }
        }

        /// A draw's render target writes, a clear's depth writes and a
        /// copy's writes read by a dispatch, whose unordered writes graphics
        /// shaders then read: under barrier dedup every producer's wait is
        /// recorded ahead of the dispatch and the compute-to-graphics wait
        /// behind it and ahead of the draw that reads, each never narrowed
        /// (a later producer's wait folded into it included).
        #[test]
        fn dedup_keeps_draw_clear_copy_then_compute_then_graphics_read_in_order() {
            let to_compute = |sync: u32, access: u32| Global {
                sync: [sync, SYNC_COMPUTE_SHADING],
                access: [access, ACCESS_SHADER_RESOURCE],
            };
            let draw = to_compute(SYNC_RENDER_TARGET, ACCESS_RENDER_TARGET);
            let clear = to_compute(SYNC_DEPTH_STENCIL, ACCESS_DEPTH_STENCIL_WRITE);
            let copy = to_compute(SYNC_COPY, ACCESS_COPY_DEST);
            let barrier = |o: &MockListPixOp| match o {
                MockListPixOp::Global(sync, access) => Some(Global { sync: *sync, access: *access }),
                _ => None,
            };
            let at = |ops: &[MockListPixOp], marker: &str| {
                ops.iter().position(|o| *o == MockListPixOp::SetMarker(marker.to_owned())).unwrap()
            };

            let (list, log) = mock_host_list();
            title_call(&list, draw);
            title_call(&list, clear);
            title_call(&list, copy);
            list.pix_set_marker("dispatch");
            title_call(&list, READ_AFTER_COMPUTE);
            // The next pass's copy-to-compute wait, right behind.
            title_call(&list, copy);
            list.pix_set_marker("draw");
            log.assert_no_failures();
            let ops = log.ops.lock().unwrap();
            let dispatch = at(&ops[..], "dispatch");
            let read = at(&ops[..], "draw");
            assert!(dispatch < read, "{ops:?}");
            for p in [draw, clear, copy] {
                assert!(
                    ops[..dispatch].iter().filter_map(barrier).any(|g| covers(&g, &p)),
                    "{p:?} not waited for ahead of the dispatch: {ops:?}"
                );
            }
            // The read's wait is not hoisted ahead of the dispatch (it would
            // not wait for the dispatch's writes there) ...
            assert!(!ops[..dispatch].iter().filter_map(barrier).any(|g| covers(&g, &READ_AFTER_COMPUTE)), "{ops:?}");
            // ... and is recorded between the dispatch and the draw, with the
            // later wait folded in, never narrowed.
            for g in [READ_AFTER_COMPUTE, copy] {
                assert!(
                    ops[dispatch + 1..read].iter().filter_map(barrier).any(|r| covers(&r, &g)),
                    "{g:?} not waited for between the dispatch and the draw: {ops:?}"
                );
            }
            for r in ops.iter().filter_map(barrier) {
                assert!(r.global_takes(), "{r:?}");
            }
            // Dedup still folds: one call each side of the dispatch.
            assert_eq!(calls(&log), 2, "{ops:?}");
        }
    }

    #[test]
    fn a_legacy_calls_transitions_are_one_call_but_where_a_texture_comes_again() {
        let runs = |r: &[usize]| transition_runs(r.iter().copied());
        assert_eq!(runs(&[]), Vec::<std::ops::Range<usize>>::new());
        assert_eq!(runs(&[0xa]), vec![0..1]);
        // Disjoint textures: one call.
        assert_eq!(runs(&[0xa, 0xb, 0xc]), vec![0..3]);
        // A texture again (L1 -> L2, then L2 -> L3): never two of one texture
        // in one call, the second after the first.
        assert_eq!(runs(&[0xa, 0xb, 0xa, 0xc]), vec![0..2, 2..4]);
        assert_eq!(runs(&[0xa, 0xa, 0xa]), vec![0..1, 1..2, 2..3]);
        assert_eq!(runs(&[0xa, 0xb, 0xb, 0xa]), vec![0..2, 2..4]);
        // At most a group's records a call.
        let many: Vec<usize> = (1..=2100).collect();
        assert_eq!(runs(&many), vec![0..1024, 1024..2048, 2048..2100]);
        // Every transition in exactly one run, in order.
        let mixed = [1, 2, 3, 1, 4, 5, 4, 1, 6];
        let r = runs(&mixed);
        assert_eq!(r.first().unwrap().start, 0);
        assert_eq!(r.last().unwrap().end, mixed.len());
        for w in r.windows(2) {
            assert_eq!(w[0].end, w[1].start);
        }
        for run in &r {
            let named = &mixed[run.clone()];
            for (i, x) in named.iter().enumerate() {
                assert!(!named[..i].contains(x), "{named:?}");
            }
        }
    }
}
