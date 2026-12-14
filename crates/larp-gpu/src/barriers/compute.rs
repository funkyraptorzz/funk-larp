//! Barriers on a `D3D12_COMMAND_LIST_TYPE_COMPUTE` list
//! (`crate::queues::async_compute`): what the layer records as it is on a
//! direct list may name graphics stages, graphics accesses and graphics or
//! direct-queue layouts, which D3D12 does not take on a compute list (the
//! debug layer refuses the call; the device may be removed). Each side of a
//! barrier is made legal there ([`global`], [`texture`]), keeping every wait
//! a compute queue can have and adding none it cannot:
//!
//! - sync: the stages a compute list has are kept; any graphics stage
//!   (draw, index input, vertex, pixel, depth, target, resolve, video) is
//!   compute shading, which waits for no less than it did on this list;
//! - access: the accesses a compute list has are kept; a side left with
//!   only graphics accesses is no access (a compute list made none of them),
//!   never `ACCESS_COMMON`, which would claim every access;
//! - layout: those of every queue are kept, a direct queue's is the one of
//!   every queue it narrows (its generic read, unordered access, shader
//!   resource, copy source and destination), and a graphics layout (target,
//!   depth, resolve, shading rate, video) is common;
//! - a texture side's access is cut to what its layout allows on a compute
//!   list, and an undefined layout has no sync and no access.
//!
//! Ported from `skuza-oss/vodka` (`6d08b4d`, `79a6612`), with the D3D12
//! values taken from the `windows` crate (vodka's numbers for the
//! ray-tracing structure accesses, two sync stages and the direct queue's
//! layouts were not D3D12's).

use windows::Win32::Graphics::Direct3D12::{
    D3D12_BARRIER_ACCESS_CONSTANT_BUFFER, D3D12_BARRIER_ACCESS_COPY_DEST, D3D12_BARRIER_ACCESS_COPY_SOURCE,
    D3D12_BARRIER_ACCESS_INDIRECT_ARGUMENT, D3D12_BARRIER_ACCESS_NO_ACCESS,
    D3D12_BARRIER_ACCESS_RAYTRACING_ACCELERATION_STRUCTURE_READ,
    D3D12_BARRIER_ACCESS_RAYTRACING_ACCELERATION_STRUCTURE_WRITE, D3D12_BARRIER_ACCESS_SHADER_RESOURCE,
    D3D12_BARRIER_ACCESS_UNORDERED_ACCESS, D3D12_BARRIER_LAYOUT_COMMON, D3D12_BARRIER_LAYOUT_COMPUTE_QUEUE_COMMON,
    D3D12_BARRIER_LAYOUT_COMPUTE_QUEUE_COPY_DEST, D3D12_BARRIER_LAYOUT_COMPUTE_QUEUE_COPY_SOURCE,
    D3D12_BARRIER_LAYOUT_COMPUTE_QUEUE_GENERIC_READ, D3D12_BARRIER_LAYOUT_COMPUTE_QUEUE_SHADER_RESOURCE,
    D3D12_BARRIER_LAYOUT_COMPUTE_QUEUE_UNORDERED_ACCESS, D3D12_BARRIER_LAYOUT_COPY_DEST,
    D3D12_BARRIER_LAYOUT_COPY_SOURCE, D3D12_BARRIER_LAYOUT_DIRECT_QUEUE_COMMON,
    D3D12_BARRIER_LAYOUT_DIRECT_QUEUE_COPY_DEST, D3D12_BARRIER_LAYOUT_DIRECT_QUEUE_COPY_SOURCE,
    D3D12_BARRIER_LAYOUT_DIRECT_QUEUE_GENERIC_READ,
    D3D12_BARRIER_LAYOUT_DIRECT_QUEUE_SHADER_RESOURCE, D3D12_BARRIER_LAYOUT_DIRECT_QUEUE_UNORDERED_ACCESS,
    D3D12_BARRIER_LAYOUT_GENERIC_READ, D3D12_BARRIER_LAYOUT_SHADER_RESOURCE, D3D12_BARRIER_LAYOUT_UNDEFINED,
    D3D12_BARRIER_LAYOUT_UNORDERED_ACCESS, D3D12_BARRIER_SYNC_ALL, D3D12_BARRIER_SYNC_ALL_SHADING,
    D3D12_BARRIER_SYNC_BUILD_RAYTRACING_ACCELERATION_STRUCTURE, D3D12_BARRIER_SYNC_CLEAR_UNORDERED_ACCESS_VIEW,
    D3D12_BARRIER_SYNC_COMPUTE_SHADING, D3D12_BARRIER_SYNC_COPY,
    D3D12_BARRIER_SYNC_COPY_RAYTRACING_ACCELERATION_STRUCTURE,
    D3D12_BARRIER_SYNC_EMIT_RAYTRACING_ACCELERATION_STRUCTURE_POSTBUILD_INFO, D3D12_BARRIER_SYNC_EXECUTE_INDIRECT,
    D3D12_BARRIER_SYNC_NONE, D3D12_BARRIER_SYNC_NON_PIXEL_SHADING, D3D12_BARRIER_SYNC_RAYTRACING,
    D3D12_BARRIER_SYNC_SPLIT,
};

use super::{Global, Texture};

const SYNC_NONE: u32 = D3D12_BARRIER_SYNC_NONE.0 as u32;
const SYNC_ALL: u32 = D3D12_BARRIER_SYNC_ALL.0 as u32;
const SYNC_COMPUTE_SHADING: u32 = D3D12_BARRIER_SYNC_COMPUTE_SHADING.0 as u32;

/// The sync stages a compute list has (`D3D12_BARRIER_SYNC`).
const COMPUTE_SYNC: u32 = (D3D12_BARRIER_SYNC_ALL.0
    | D3D12_BARRIER_SYNC_COMPUTE_SHADING.0
    | D3D12_BARRIER_SYNC_RAYTRACING.0
    | D3D12_BARRIER_SYNC_COPY.0
    | D3D12_BARRIER_SYNC_EXECUTE_INDIRECT.0
    | D3D12_BARRIER_SYNC_ALL_SHADING.0
    | D3D12_BARRIER_SYNC_NON_PIXEL_SHADING.0
    | D3D12_BARRIER_SYNC_EMIT_RAYTRACING_ACCELERATION_STRUCTURE_POSTBUILD_INFO.0
    | D3D12_BARRIER_SYNC_CLEAR_UNORDERED_ACCESS_VIEW.0
    | D3D12_BARRIER_SYNC_BUILD_RAYTRACING_ACCELERATION_STRUCTURE.0
    | D3D12_BARRIER_SYNC_COPY_RAYTRACING_ACCELERATION_STRUCTURE.0
    | D3D12_BARRIER_SYNC_SPLIT.0) as u32;

const ACCESS_COMMON: u32 = 0;
const ACCESS_NO_ACCESS: u32 = D3D12_BARRIER_ACCESS_NO_ACCESS.0 as u32;
const ACCESS_UNORDERED_ACCESS: u32 = D3D12_BARRIER_ACCESS_UNORDERED_ACCESS.0 as u32;
const ACCESS_SHADER_RESOURCE: u32 = D3D12_BARRIER_ACCESS_SHADER_RESOURCE.0 as u32;
const ACCESS_COPY_DEST: u32 = D3D12_BARRIER_ACCESS_COPY_DEST.0 as u32;
const ACCESS_COPY_SOURCE: u32 = D3D12_BARRIER_ACCESS_COPY_SOURCE.0 as u32;

/// The accesses a compute list has (`D3D12_BARRIER_ACCESS`; indirect
/// argument is predication too).
const COMPUTE_ACCESS: u32 = (D3D12_BARRIER_ACCESS_CONSTANT_BUFFER.0
    | D3D12_BARRIER_ACCESS_UNORDERED_ACCESS.0
    | D3D12_BARRIER_ACCESS_SHADER_RESOURCE.0
    | D3D12_BARRIER_ACCESS_INDIRECT_ARGUMENT.0
    | D3D12_BARRIER_ACCESS_COPY_DEST.0
    | D3D12_BARRIER_ACCESS_COPY_SOURCE.0
    | D3D12_BARRIER_ACCESS_RAYTRACING_ACCELERATION_STRUCTURE_READ.0
    | D3D12_BARRIER_ACCESS_RAYTRACING_ACCELERATION_STRUCTURE_WRITE.0) as u32;

const fn layout(l: windows::Win32::Graphics::Direct3D12::D3D12_BARRIER_LAYOUT) -> u32 {
    l.0 as u32
}
const LAYOUT_UNDEFINED: u32 = layout(D3D12_BARRIER_LAYOUT_UNDEFINED);
const LAYOUT_COMMON: u32 = layout(D3D12_BARRIER_LAYOUT_COMMON);
const LAYOUT_GENERIC_READ: u32 = layout(D3D12_BARRIER_LAYOUT_GENERIC_READ);
const LAYOUT_UNORDERED_ACCESS: u32 = layout(D3D12_BARRIER_LAYOUT_UNORDERED_ACCESS);
const LAYOUT_SHADER_RESOURCE: u32 = layout(D3D12_BARRIER_LAYOUT_SHADER_RESOURCE);
const LAYOUT_COPY_SOURCE: u32 = layout(D3D12_BARRIER_LAYOUT_COPY_SOURCE);
const LAYOUT_COPY_DEST: u32 = layout(D3D12_BARRIER_LAYOUT_COPY_DEST);
const LAYOUT_DIRECT_COMMON: u32 = layout(D3D12_BARRIER_LAYOUT_DIRECT_QUEUE_COMMON);
const LAYOUT_DIRECT_GENERIC_READ: u32 = layout(D3D12_BARRIER_LAYOUT_DIRECT_QUEUE_GENERIC_READ);
const LAYOUT_DIRECT_UNORDERED_ACCESS: u32 = layout(D3D12_BARRIER_LAYOUT_DIRECT_QUEUE_UNORDERED_ACCESS);
const LAYOUT_DIRECT_SHADER_RESOURCE: u32 = layout(D3D12_BARRIER_LAYOUT_DIRECT_QUEUE_SHADER_RESOURCE);
const LAYOUT_DIRECT_COPY_SOURCE: u32 = layout(D3D12_BARRIER_LAYOUT_DIRECT_QUEUE_COPY_SOURCE);
const LAYOUT_DIRECT_COPY_DEST: u32 = layout(D3D12_BARRIER_LAYOUT_DIRECT_QUEUE_COPY_DEST);
/// `D3D12_BARRIER_LAYOUT_DIRECT_QUEUE_GENERIC_READ_COMPUTE_QUEUE_ACCESSIBLE`
/// (Agility SDK 1.613; not in the `windows` crate's list):
const LAYOUT_DIRECT_READ_COMPUTE_ACCESSIBLE: u32 = 31;
const LAYOUT_COMPUTE_COMMON: u32 = layout(D3D12_BARRIER_LAYOUT_COMPUTE_QUEUE_COMMON);
const LAYOUT_COMPUTE_GENERIC_READ: u32 = layout(D3D12_BARRIER_LAYOUT_COMPUTE_QUEUE_GENERIC_READ);
const LAYOUT_COMPUTE_UNORDERED_ACCESS: u32 = layout(D3D12_BARRIER_LAYOUT_COMPUTE_QUEUE_UNORDERED_ACCESS);
const LAYOUT_COMPUTE_SHADER_RESOURCE: u32 = layout(D3D12_BARRIER_LAYOUT_COMPUTE_QUEUE_SHADER_RESOURCE);
const LAYOUT_COMPUTE_COPY_SOURCE: u32 = layout(D3D12_BARRIER_LAYOUT_COMPUTE_QUEUE_COPY_SOURCE);
const LAYOUT_COMPUTE_COPY_DEST: u32 = layout(D3D12_BARRIER_LAYOUT_COMPUTE_QUEUE_COPY_DEST);

/// A sync mask as a compute list takes it: its compute stages kept, any
/// other stage compute shading (as long a wait on this list, or longer).
pub(super) fn sync(sync: u32) -> u32 {
    if sync == SYNC_NONE || sync & SYNC_ALL != 0 {
        return if sync == SYNC_NONE { SYNC_NONE } else { SYNC_ALL };
    }
    let kept = sync & COMPUTE_SYNC;
    if sync & !COMPUTE_SYNC != 0 { kept | SYNC_COMPUTE_SHADING } else { kept }
}

/// One side (sync, access) of a global barrier as a compute list takes it.
fn global_side(s: u32, access: u32) -> (u32, u32) {
    let s = sync(s);
    if s == SYNC_NONE || access == ACCESS_NO_ACCESS {
        return (s, ACCESS_NO_ACCESS);
    }
    if access == ACCESS_COMMON {
        return (s, ACCESS_COMMON);
    }
    match access & COMPUTE_ACCESS {
        // Only graphics accesses (target, depth, vertex or index buffer,
        // resolve...): none of them was made on this list, so no access,
        // and with it no sync. (Not ACCESS_COMMON: that is every access.)
        0 => (SYNC_NONE, ACCESS_NO_ACCESS),
        kept => (s, kept),
    }
}

/// `b` as a compute list takes it ([`global_side`] on both sides).
pub(crate) fn global(b: &Global) -> Global {
    let (s0, a0) = global_side(b.sync[0], b.access[0]);
    let (s1, a1) = global_side(b.sync[1], b.access[1]);
    Global { sync: [s0, s1], access: [a0, a1] }
}

/// A layout as a compute list names it: one of every queue's or a compute
/// queue's as it is, a direct queue's as the one of every queue it narrows,
/// a graphics one (target, depth, resolve, shading rate, video) common.
pub(super) fn layout_of(l: u32) -> u32 {
    match l {
        LAYOUT_UNDEFINED
        | LAYOUT_COMMON
        | LAYOUT_GENERIC_READ
        | LAYOUT_UNORDERED_ACCESS
        | LAYOUT_SHADER_RESOURCE
        | LAYOUT_COPY_SOURCE
        | LAYOUT_COPY_DEST
        | LAYOUT_COMPUTE_COMMON
        | LAYOUT_COMPUTE_GENERIC_READ
        | LAYOUT_COMPUTE_UNORDERED_ACCESS
        | LAYOUT_COMPUTE_SHADER_RESOURCE
        | LAYOUT_COMPUTE_COPY_SOURCE
        | LAYOUT_COMPUTE_COPY_DEST => l,
        LAYOUT_DIRECT_COMMON => LAYOUT_COMMON,
        LAYOUT_DIRECT_GENERIC_READ | LAYOUT_DIRECT_READ_COMPUTE_ACCESSIBLE => LAYOUT_GENERIC_READ,
        LAYOUT_DIRECT_UNORDERED_ACCESS => LAYOUT_UNORDERED_ACCESS,
        LAYOUT_DIRECT_SHADER_RESOURCE => LAYOUT_SHADER_RESOURCE,
        LAYOUT_DIRECT_COPY_SOURCE => LAYOUT_COPY_SOURCE,
        LAYOUT_DIRECT_COPY_DEST => LAYOUT_COPY_DEST,
        _ => LAYOUT_COMMON,
    }
}

/// The accesses a compute list may name for a texture in layout `l` (one
/// [`layout_of`] returns).
fn layout_access(l: u32) -> u32 {
    match l {
        LAYOUT_COMMON | LAYOUT_COMPUTE_COMMON => {
            ACCESS_UNORDERED_ACCESS | ACCESS_SHADER_RESOURCE | ACCESS_COPY_DEST | ACCESS_COPY_SOURCE
        }
        LAYOUT_GENERIC_READ | LAYOUT_COMPUTE_GENERIC_READ => ACCESS_SHADER_RESOURCE | ACCESS_COPY_SOURCE,
        LAYOUT_UNORDERED_ACCESS | LAYOUT_COMPUTE_UNORDERED_ACCESS => ACCESS_UNORDERED_ACCESS,
        LAYOUT_SHADER_RESOURCE | LAYOUT_COMPUTE_SHADER_RESOURCE => ACCESS_SHADER_RESOURCE,
        LAYOUT_COPY_SOURCE | LAYOUT_COMPUTE_COPY_SOURCE => ACCESS_COPY_SOURCE,
        LAYOUT_COPY_DEST | LAYOUT_COMPUTE_COPY_DEST => ACCESS_COPY_DEST,
        _ => 0,
    }
}

/// One side (sync, access, layout) of a texture barrier as a compute list
/// takes it.
fn texture_side(s: u32, access: u32, l: u32) -> (u32, u32, u32) {
    let l = layout_of(l);
    if l == LAYOUT_UNDEFINED {
        return (SYNC_NONE, ACCESS_NO_ACCESS, l);
    }
    let s = sync(s);
    if s == SYNC_NONE || access == ACCESS_NO_ACCESS {
        return (s, ACCESS_NO_ACCESS, l);
    }
    let allowed = layout_access(l);
    let common = matches!(l, LAYOUT_COMMON | LAYOUT_COMPUTE_COMMON);
    if access == ACCESS_COMMON {
        // Every access the layout allows: only common names it so.
        return if common { (s, ACCESS_COMMON, l) } else { (sync_for(s, allowed), allowed, l) };
    }
    match access & allowed {
        0 if common => (s, ACCESS_COMMON, l),
        // Never ACCESS_COMMON with another layout on a compute list.
        0 => (SYNC_NONE, ACCESS_NO_ACCESS, l),
        kept => (sync_for(s, kept), kept, l),
    }
}

/// Sync `s` (a compute list's, not none) widened to a stage each access of
/// `access` is made in: a copy access needs the copy stage, a shader read or
/// unordered access a shading stage. An access expanded from COMMON (generic
/// read is copy source too), or a graphics stage folded into compute shading
/// beside a copy, would otherwise name an access its sync cannot make, which
/// the debug layer refuses (kench3n's #1659).
fn sync_for(s: u32, access: u32) -> u32 {
    const SHADING: u32 = (D3D12_BARRIER_SYNC_COMPUTE_SHADING.0
        | D3D12_BARRIER_SYNC_ALL_SHADING.0
        | D3D12_BARRIER_SYNC_NON_PIXEL_SHADING.0
        | D3D12_BARRIER_SYNC_RAYTRACING.0) as u32;
    const READS: u32 = SHADING | D3D12_BARRIER_SYNC_BUILD_RAYTRACING_ACCELERATION_STRUCTURE.0 as u32;
    const WRITES: u32 = SHADING
        | (D3D12_BARRIER_SYNC_CLEAR_UNORDERED_ACCESS_VIEW.0
            | D3D12_BARRIER_SYNC_EMIT_RAYTRACING_ACCELERATION_STRUCTURE_POSTBUILD_INFO.0) as u32;
    let split = D3D12_BARRIER_SYNC_SPLIT.0 as u32;
    if s & SYNC_ALL != 0 || s == split {
        return s;
    }
    let mut s = s;
    if access & (ACCESS_COPY_SOURCE | ACCESS_COPY_DEST) != 0 {
        s |= D3D12_BARRIER_SYNC_COPY.0 as u32;
    }
    if (access & ACCESS_SHADER_RESOURCE != 0 && s & READS == 0)
        || (access & ACCESS_UNORDERED_ACCESS != 0 && s & WRITES == 0)
    {
        s |= SYNC_COMPUTE_SHADING;
    }
    s
}

/// `b` as a compute list takes it ([`texture_side`] on both sides; the
/// texture, range and flags as they are).
pub(crate) fn texture(b: &Texture) -> Texture {
    let (s0, a0, l0) = texture_side(b.sync[0], b.access[0], b.layout[0]);
    let (s1, a1, l1) = texture_side(b.sync[1], b.access[1], b.layout[1]);
    Texture { sync: [s0, s1], access: [a0, a1], layout: [l0, l1], ..*b }
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows::Win32::Graphics::Direct3D12::{
        D3D12_BARRIER_ACCESS_DEPTH_STENCIL_READ, D3D12_BARRIER_ACCESS_DEPTH_STENCIL_WRITE,
        D3D12_BARRIER_ACCESS_INDEX_BUFFER, D3D12_BARRIER_ACCESS_RENDER_TARGET, D3D12_BARRIER_ACCESS_VERTEX_BUFFER,
        D3D12_BARRIER_LAYOUT_DEPTH_STENCIL_READ, D3D12_BARRIER_LAYOUT_DEPTH_STENCIL_WRITE,
        D3D12_BARRIER_LAYOUT_RENDER_TARGET, D3D12_BARRIER_LAYOUT_RESOLVE_DEST, D3D12_BARRIER_LAYOUT_RESOLVE_SOURCE,
        D3D12_BARRIER_LAYOUT_SHADING_RATE_SOURCE, D3D12_BARRIER_LAYOUT_VIDEO_DECODE_READ, D3D12_BARRIER_SYNC_DEPTH_STENCIL,
        D3D12_BARRIER_SYNC_DRAW, D3D12_BARRIER_SYNC_INDEX_INPUT, D3D12_BARRIER_SYNC_PIXEL_SHADING,
        D3D12_BARRIER_SYNC_RENDER_TARGET, D3D12_BARRIER_SYNC_RESOLVE, D3D12_BARRIER_SYNC_VERTEX_SHADING,
        D3D12_BARRIER_SYNC_VIDEO_DECODE,
    };

    const RT_READ: u32 = D3D12_BARRIER_ACCESS_RAYTRACING_ACCELERATION_STRUCTURE_READ.0 as u32;
    const RT_WRITE: u32 = D3D12_BARRIER_ACCESS_RAYTRACING_ACCELERATION_STRUCTURE_WRITE.0 as u32;
    const CONSTANT: u32 = D3D12_BARRIER_ACCESS_CONSTANT_BUFFER.0 as u32;
    const INDIRECT: u32 = D3D12_BARRIER_ACCESS_INDIRECT_ARGUMENT.0 as u32;
    const TARGET: u32 = D3D12_BARRIER_ACCESS_RENDER_TARGET.0 as u32;
    const DEPTH_READ: u32 = D3D12_BARRIER_ACCESS_DEPTH_STENCIL_READ.0 as u32;
    const DEPTH_WRITE: u32 = D3D12_BARRIER_ACCESS_DEPTH_STENCIL_WRITE.0 as u32;
    const PIXEL: u32 = D3D12_BARRIER_SYNC_PIXEL_SHADING.0 as u32;
    const RAYS: u32 = D3D12_BARRIER_SYNC_RAYTRACING.0 as u32;
    const BUILD: u32 = D3D12_BARRIER_SYNC_BUILD_RAYTRACING_ACCELERATION_STRUCTURE.0 as u32;
    const COPY: u32 = D3D12_BARRIER_SYNC_COPY.0 as u32;
    const ALL_SHADING: u32 = D3D12_BARRIER_SYNC_ALL_SHADING.0 as u32;

    fn tex(sync: [u32; 2], access: [u32; 2], layout: [u32; 2]) -> Texture {
        Texture { sync, access, layout, resource: std::ptr::null_mut(), sub: super::super::WHOLE, flags: 0 }
    }

    #[test]
    fn the_crate_constants_are_d3d12s() {
        // The values `crate::barriers` records with by hand.
        assert_eq!(super::super::SYNC_ALL, SYNC_ALL);
        assert_eq!(super::super::SYNC_ALL_SHADING, ALL_SHADING);
        assert_eq!(super::super::SYNC_SPLIT, D3D12_BARRIER_SYNC_SPLIT.0 as u32);
        assert_eq!(super::super::ACCESS_NO_ACCESS, ACCESS_NO_ACCESS);
        assert_eq!(super::super::SYNC_COPY, COPY);
        assert_eq!(super::super::SYNC_EXECUTE_INDIRECT, D3D12_BARRIER_SYNC_EXECUTE_INDIRECT.0 as u32);
        assert_eq!(super::super::ACCESS_UNORDERED_ACCESS, ACCESS_UNORDERED_ACCESS);
        assert_eq!(super::super::ACCESS_SHADER_RESOURCE, ACCESS_SHADER_RESOURCE);
        assert_eq!(super::super::ACCESS_INDIRECT_ARGUMENT, INDIRECT);
        assert_eq!(super::super::ACCESS_COPY_DEST, ACCESS_COPY_DEST);
        assert_eq!(super::super::ACCESS_COPY_SOURCE, ACCESS_COPY_SOURCE);
        assert_eq!(super::super::LAYOUT_UNDEFINED, LAYOUT_UNDEFINED);
        assert_eq!(super::super::LAYOUT_UNORDERED_ACCESS, LAYOUT_UNORDERED_ACCESS);
        assert_eq!(super::super::LAYOUT_COPY_SOURCE, LAYOUT_COPY_SOURCE);
        assert_eq!(super::super::LAYOUT_COPY_DEST, LAYOUT_COPY_DEST);
        assert_eq!(super::super::LAYOUT_DIRECT_GENERIC_READ, LAYOUT_DIRECT_GENERIC_READ);
        assert_eq!(super::super::LAYOUT_DISPLAYED, LAYOUT_DIRECT_READ_COMPUTE_ACCESSIBLE);
    }

    #[test]
    fn compute_stages_stay_and_graphics_stages_become_compute_shading() {
        assert_eq!(sync(SYNC_NONE), SYNC_NONE);
        assert_eq!(sync(SYNC_ALL), SYNC_ALL);
        assert_eq!(sync(SYNC_ALL | PIXEL), SYNC_ALL);
        for kept in [SYNC_COMPUTE_SHADING, RAYS, COPY, BUILD, ALL_SHADING, COPY | SYNC_COMPUTE_SHADING] {
            assert_eq!(sync(kept), kept, "{kept:#x}");
        }
        for graphics in [
            D3D12_BARRIER_SYNC_DRAW,
            D3D12_BARRIER_SYNC_INDEX_INPUT,
            D3D12_BARRIER_SYNC_VERTEX_SHADING,
            D3D12_BARRIER_SYNC_PIXEL_SHADING,
            D3D12_BARRIER_SYNC_DEPTH_STENCIL,
            D3D12_BARRIER_SYNC_RENDER_TARGET,
            D3D12_BARRIER_SYNC_RESOLVE,
            D3D12_BARRIER_SYNC_VIDEO_DECODE,
        ] {
            let g = graphics.0 as u32;
            assert_eq!(sync(g), SYNC_COMPUTE_SHADING, "{g:#x}");
            // A compute stage with it stays, the graphics one becomes compute shading.
            assert_eq!(sync(g | COPY), COPY | SYNC_COMPUTE_SHADING, "{g:#x}");
        }
        // Every result is a compute list's.
        for bit in 0..32 {
            let s = sync(1 << bit);
            assert_eq!(s & !COMPUTE_SYNC, 0, "bit {bit}");
        }
    }

    #[test]
    fn global_barriers_keep_compute_accesses_and_drop_graphics_ones() {
        // Graphics-only access before: no sync, no access (not COMMON).
        let g = global(&Global { sync: [PIXEL, SYNC_COMPUTE_SHADING], access: [TARGET, ACCESS_SHADER_RESOURCE] });
        assert_eq!(g, Global { sync: [SYNC_NONE, SYNC_COMPUTE_SHADING], access: [ACCESS_NO_ACCESS, ACCESS_SHADER_RESOURCE] });
        // The layer's full wait (ALL / COMMON both sides) as it is.
        let full = super::super::FULL;
        assert_eq!(global(&full), full);
        // Ray-tracing structure accesses are a compute list's (vodka's
        // numbers dropped them).
        let rt = global(&Global { sync: [BUILD, RAYS], access: [RT_WRITE, RT_READ] });
        assert_eq!(rt, Global { sync: [BUILD, RAYS], access: [RT_WRITE, RT_READ] });
        // Mixed: graphics bits cut, compute bits kept, the stage widened.
        let mixed = global(&Global {
            sync: [PIXEL | SYNC_COMPUTE_SHADING, COPY],
            access: [ACCESS_UNORDERED_ACCESS | TARGET | DEPTH_WRITE, ACCESS_COPY_SOURCE],
        });
        assert_eq!(mixed.sync, [SYNC_COMPUTE_SHADING, COPY]);
        assert_eq!(mixed.access, [ACCESS_UNORDERED_ACCESS, ACCESS_COPY_SOURCE]);
        // Vertex and index buffer reads are graphics; constant and indirect are not.
        let reads = global(&Global {
            sync: [SYNC_ALL, SYNC_ALL],
            access: [
                D3D12_BARRIER_ACCESS_VERTEX_BUFFER.0 as u32 | CONSTANT,
                D3D12_BARRIER_ACCESS_INDEX_BUFFER.0 as u32 | INDIRECT,
            ],
        });
        assert_eq!(reads.access, [CONSTANT, INDIRECT]);
        // NO_ACCESS stays, with its sync made legal.
        let none = global(&Global { sync: [PIXEL, SYNC_NONE], access: [ACCESS_NO_ACCESS, ACCESS_NO_ACCESS] });
        assert_eq!(none, Global { sync: [SYNC_COMPUTE_SHADING, SYNC_NONE], access: [ACCESS_NO_ACCESS, ACCESS_NO_ACCESS] });
        // Every result: no graphics access, and no sync NONE with an access.
        for bit in 0..32 {
            let g = global(&Global { sync: [SYNC_ALL, PIXEL], access: [1 << bit, 1 << bit] });
            for side in 0..2 {
                let a = g.access[side];
                assert!(a == ACCESS_NO_ACCESS || a & !COMPUTE_ACCESS == 0, "bit {bit}");
                assert!(g.sync[side] != SYNC_NONE || a == ACCESS_NO_ACCESS, "bit {bit}");
            }
        }
    }

    #[test]
    fn layouts_are_every_queues_or_a_compute_queues() {
        let direct = [
            (LAYOUT_DIRECT_COMMON, LAYOUT_COMMON),
            (LAYOUT_DIRECT_GENERIC_READ, LAYOUT_GENERIC_READ),
            (LAYOUT_DIRECT_UNORDERED_ACCESS, LAYOUT_UNORDERED_ACCESS),
            (LAYOUT_DIRECT_SHADER_RESOURCE, LAYOUT_SHADER_RESOURCE),
            (LAYOUT_DIRECT_COPY_SOURCE, LAYOUT_COPY_SOURCE),
            (LAYOUT_DIRECT_COPY_DEST, LAYOUT_COPY_DEST),
            (LAYOUT_DIRECT_READ_COMPUTE_ACCESSIBLE, LAYOUT_GENERIC_READ),
        ];
        for (from, to) in direct {
            assert_eq!(layout_of(from), to, "{from}");
        }
        for graphics in [
            D3D12_BARRIER_LAYOUT_RENDER_TARGET,
            D3D12_BARRIER_LAYOUT_DEPTH_STENCIL_WRITE,
            D3D12_BARRIER_LAYOUT_DEPTH_STENCIL_READ,
            D3D12_BARRIER_LAYOUT_RESOLVE_SOURCE,
            D3D12_BARRIER_LAYOUT_RESOLVE_DEST,
            D3D12_BARRIER_LAYOUT_SHADING_RATE_SOURCE,
            D3D12_BARRIER_LAYOUT_VIDEO_DECODE_READ,
        ] {
            assert_eq!(layout_of(layout(graphics)), LAYOUT_COMMON, "{}", graphics.0);
        }
        for kept in [
            LAYOUT_UNDEFINED,
            LAYOUT_COMMON,
            LAYOUT_GENERIC_READ,
            LAYOUT_UNORDERED_ACCESS,
            LAYOUT_SHADER_RESOURCE,
            LAYOUT_COPY_SOURCE,
            LAYOUT_COPY_DEST,
            LAYOUT_COMPUTE_COMMON,
            LAYOUT_COMPUTE_GENERIC_READ,
            LAYOUT_COMPUTE_UNORDERED_ACCESS,
            LAYOUT_COMPUTE_SHADER_RESOURCE,
            LAYOUT_COMPUTE_COPY_SOURCE,
            LAYOUT_COMPUTE_COPY_DEST,
        ] {
            assert_eq!(layout_of(kept), kept);
        }
    }

    #[test]
    fn texture_barriers_satisfy_compute_list_rules() {
        // Graphics-only access in a non-common layout: no sync, no access
        // (never COMMON with another layout).
        let t = texture(&tex(
            [D3D12_BARRIER_SYNC_DEPTH_STENCIL.0 as u32, SYNC_COMPUTE_SHADING],
            [DEPTH_READ, ACCESS_UNORDERED_ACCESS],
            [LAYOUT_GENERIC_READ, LAYOUT_UNORDERED_ACCESS],
        ));
        assert_eq!(t.sync, [SYNC_NONE, SYNC_COMPUTE_SHADING]);
        assert_eq!(t.access, [ACCESS_NO_ACCESS, ACCESS_UNORDERED_ACCESS]);
        assert_eq!(t.layout, [LAYOUT_GENERIC_READ, LAYOUT_UNORDERED_ACCESS]);
        // Undefined before: no sync, no access.
        let u = texture(&tex([SYNC_ALL, SYNC_COMPUTE_SHADING], [ACCESS_COMMON, ACCESS_UNORDERED_ACCESS], [
            LAYOUT_UNDEFINED,
            LAYOUT_UNORDERED_ACCESS,
        ]));
        assert_eq!(u.sync, [SYNC_NONE, SYNC_COMPUTE_SHADING]);
        assert_eq!(u.access, [ACCESS_NO_ACCESS, ACCESS_UNORDERED_ACCESS]);
        // A direct queue's generic read (the layer's for a depth read) is
        // generic read; the graphics access goes, the shader read stays.
        let d = texture(&tex([PIXEL, COPY], [DEPTH_READ | ACCESS_SHADER_RESOURCE, ACCESS_COPY_DEST], [
            LAYOUT_DIRECT_GENERIC_READ,
            LAYOUT_COPY_DEST,
        ]));
        assert_eq!(d.sync, [SYNC_COMPUTE_SHADING, COPY]);
        assert_eq!(d.access, [ACCESS_SHADER_RESOURCE, ACCESS_COPY_DEST]);
        assert_eq!(d.layout, [LAYOUT_GENERIC_READ, LAYOUT_COPY_DEST]);
        // The title's legacy transition (ALL / COMMON both sides): common in
        // the common layout, the layout's accesses in another.
        let l = texture(&tex([SYNC_ALL, SYNC_ALL], [ACCESS_COMMON, ACCESS_COMMON], [
            LAYOUT_COMMON,
            LAYOUT_SHADER_RESOURCE,
        ]));
        assert_eq!(l.access, [ACCESS_COMMON, ACCESS_SHADER_RESOURCE]);
        assert_eq!(l.sync, [SYNC_ALL, SYNC_ALL]);
        // A target written in the render-target layout, then read: common
        // layout, no access before (none was made here).
        let r = texture(&tex([D3D12_BARRIER_SYNC_RENDER_TARGET.0 as u32, SYNC_COMPUTE_SHADING], [
            TARGET,
            ACCESS_SHADER_RESOURCE,
        ], [layout(D3D12_BARRIER_LAYOUT_RENDER_TARGET), LAYOUT_SHADER_RESOURCE]));
        assert_eq!(r.layout, [LAYOUT_COMMON, LAYOUT_SHADER_RESOURCE]);
        assert_eq!(r.access, [ACCESS_COMMON, ACCESS_SHADER_RESOURCE]);
        assert_eq!(r.sync, [SYNC_COMPUTE_SHADING, SYNC_COMPUTE_SHADING]);
        // The texture, range and flags stay.
        let mut whole = tex([SYNC_ALL, SYNC_ALL], [ACCESS_COMMON, ACCESS_COMMON], [LAYOUT_COMMON, LAYOUT_COMMON]);
        whole.flags = 1;
        whole.sub = [3, 1, 0, 1, 0, 1];
        let kept = texture(&whole);
        assert_eq!((kept.flags, kept.sub, kept.resource), (1, [3, 1, 0, 1, 0, 1], whole.resource));
    }

    #[test]
    fn expanded_or_kept_accesses_get_a_stage_that_makes_them() {
        // COMMON in generic read is shader read and copy source: the copy
        // stage joins compute shading.
        assert_eq!(
            texture_side(SYNC_COMPUTE_SHADING, ACCESS_COMMON, LAYOUT_GENERIC_READ),
            (SYNC_COMPUTE_SHADING | COPY, ACCESS_SHADER_RESOURCE | ACCESS_COPY_SOURCE, LAYOUT_GENERIC_READ)
        );
        // A copy stage alone, expanded to a shader read: compute shading joins.
        assert_eq!(
            texture_side(COPY, ACCESS_COMMON, LAYOUT_SHADER_RESOURCE),
            (COPY | SYNC_COMPUTE_SHADING, ACCESS_SHADER_RESOURCE, LAYOUT_SHADER_RESOURCE)
        );
        // A pixel-stage copy destination (pixel folds into compute shading).
        assert_eq!(
            texture_side(PIXEL, ACCESS_COPY_DEST, LAYOUT_COPY_DEST),
            (SYNC_COMPUTE_SHADING | COPY, ACCESS_COPY_DEST, LAYOUT_COPY_DEST)
        );
        // Stages that already make the access stay as they are.
        assert_eq!(texture_side(RAYS, ACCESS_SHADER_RESOURCE, LAYOUT_SHADER_RESOURCE).0, RAYS);
        assert_eq!(texture_side(BUILD, ACCESS_SHADER_RESOURCE, LAYOUT_SHADER_RESOURCE).0, BUILD);
        assert_eq!(texture_side(ALL_SHADING, ACCESS_UNORDERED_ACCESS, LAYOUT_UNORDERED_ACCESS).0, ALL_SHADING);
        assert_eq!(texture_side(SYNC_ALL, ACCESS_COMMON, LAYOUT_GENERIC_READ).0, SYNC_ALL);
    }

    #[test]
    fn every_texture_side_is_legal_on_a_compute_list() {
        let layouts: Vec<u32> = (0..=32).chain([LAYOUT_UNDEFINED]).collect();
        let accesses: Vec<u32> = (0..18).map(|b| 1u32 << b).chain([ACCESS_COMMON, ACCESS_NO_ACCESS, 0x3ffff]).collect();
        let syncs = [SYNC_NONE, SYNC_ALL, PIXEL, SYNC_COMPUTE_SHADING, COPY | PIXEL, ALL_SHADING, RAYS];
        for &l in &layouts {
            for &a in &accesses {
                for &s in &syncs {
                    let (s2, a2, l2) = texture_side(s, a, l);
                    let what = format!("sync {s:#x} access {a:#x} layout {l}");
                    // A compute list's layout and sync.
                    assert_eq!(layout_of(l2), l2, "{what}");
                    assert_eq!(s2 & !COMPUTE_SYNC, 0, "{what}");
                    // No access without sync, none with an undefined layout.
                    if s2 == SYNC_NONE || l2 == LAYOUT_UNDEFINED {
                        assert_eq!(a2, ACCESS_NO_ACCESS, "{what}");
                    }
                    // COMMON only with a common layout; otherwise what the layout allows.
                    if a2 == ACCESS_COMMON {
                        assert!(matches!(l2, LAYOUT_COMMON | LAYOUT_COMPUTE_COMMON), "{what}");
                    } else if a2 != ACCESS_NO_ACCESS {
                        assert_eq!(a2 & !layout_access(l2), 0, "{what}");
                    }
                }
            }
        }
    }

    use crate::host::pix_test_support::{MockListPixOp, mock_host_list_of};

    /// What `super::super::record` puts into a mock list of the type
    /// `compute` names, for one graphics-flavoured global and texture barrier.
    fn recorded_on(compute: bool) -> Vec<MockListPixOp> {
        let (list, log) = mock_host_list_of(compute);
        let g = Global { sync: [PIXEL, SYNC_COMPUTE_SHADING], access: [TARGET, ACCESS_SHADER_RESOURCE] };
        let t = tex([PIXEL, SYNC_COMPUTE_SHADING], [DEPTH_READ, ACCESS_UNORDERED_ACCESS], [
            LAYOUT_DIRECT_GENERIC_READ,
            LAYOUT_UNORDERED_ACCESS,
        ]);
        super::super::record(list.list.raw7(), &[g], &[t]);
        log.assert_no_failures();
        let ops = log.ops.lock().unwrap().clone();
        ops
    }

    #[test]
    fn a_compute_list_records_its_barriers_made_legal() {
        if !crate::queues::async_compute() {
            eprintln!("skipped: LARP_ASYNC_COMPUTE, LARP_ONE_QUEUE or LARP_GPU_TIMING turns async compute off here");
            return;
        }
        assert_eq!(recorded_on(true), vec![
            MockListPixOp::Global([SYNC_NONE, SYNC_COMPUTE_SHADING], [ACCESS_NO_ACCESS, ACCESS_SHADER_RESOURCE]),
            MockListPixOp::Texture([SYNC_NONE, SYNC_COMPUTE_SHADING], [LAYOUT_GENERIC_READ, LAYOUT_UNORDERED_ACCESS], 0),
        ]);
    }

    #[test]
    fn a_direct_list_records_its_barriers_as_they_are() {
        assert_eq!(recorded_on(false), vec![
            MockListPixOp::Global([PIXEL, SYNC_COMPUTE_SHADING], [TARGET, ACCESS_SHADER_RESOURCE]),
            MockListPixOp::Texture([PIXEL, SYNC_COMPUTE_SHADING], [LAYOUT_DIRECT_GENERIC_READ, LAYOUT_UNORDERED_ACCESS], 0),
        ]);
    }
}
