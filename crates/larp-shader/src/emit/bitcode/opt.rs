//! Clean-up of a finished module before it is written: the lowering emits
//! one instruction after another as the console code names them, and
//! nothing stands between it and the driver's compiler. Every pass here is
//! exact: the module computes the same values and has the same effects for
//! every input.
//!
//! - [`DEAD`]: instructions without an effect whose result nothing reads
//!   are left out (the lowering computes every dword of every register a
//!   console instruction writes; a guarded write reads the register's old
//!   value whether anything reads the new one or not).
//! - [`FOLD`]: integer arithmetic on constants is done here, and identities
//!   (`x + 0`, `x & -1`, a select between a value and itself, a cast there
//!   and back, a join of one value) give their operand. Float arithmetic is
//!   left alone: `x + 0.0` and `x * 1.0` are not `x` for every `x`.
//! - [`REUSE`]: an instruction without an effect whose operands are those
//!   of an earlier one that every path to it has run gives that one's
//!   result (a descriptor handle made again in each block, an index clamped
//!   again, a register read as a float again).
//! - [`FACTS`]: in the blocks only one side of a branch leads to, the
//!   branch's condition is that side's constant, and so is what the
//!   condition was made of (both terms of an `and` that held, the opposite
//!   comparison). The lowering branches on a lane's condition and then
//!   guards each instruction behind the branch with the same condition.
//! - [`LOADS`]: within a block, a read of the same place as an earlier read
//!   gives that one's result while no store, atomic, barrier or other call
//!   with an effect stands between them (another thread's unsynchronised
//!   store may fall between any two reads or before both: the title's code
//!   cannot tell which).
//! - [`FIXED`]: a read of a buffer the program cannot change gives the
//!   result of the same read in a block above it (one every path to it has
//!   run), as a value without an effect does: in a program that stores to
//!   no buffer, every buffer read; in any program, the reads of the host's
//!   own tables (the lists of view slots, the views' shifts and strides).
//!   The handles and bounds made from a slot so read are then one value
//!   for [`REUSE`]. A read whose first place is inside a branch or a loop
//!   stays there. Not by the view's kind alone: a program can hold a
//!   writable view of memory its read-only views lie in (one of the whole
//!   graphics heap, where its constants are).
//! - [`RANGE`]: the unsigned interval each integer lies in, from what it is
//!   made of; a clamp its operand already lies within, and a comparison the
//!   intervals decide, give their operand and their constant (the bounds
//!   `Shader::op` puts on buffer offsets of indices the program has
//!   already bounded).
//! - [`HOIST`]: a read of the host's own tables (as [`FIXED`]) inside a
//!   loop whose place no iteration changes is made once, in the block that
//!   enters the loop, with the clamp and shift of its index. In a program
//!   that stores to no buffer (as [`FIXED`]), also a few of the title's own
//!   reads whose place no iteration changes, within a budget of dwords
//!   live across the loop.
//! - [`FPCLASS`]: the classes each float can be in (either zero, denormal,
//!   normal, infinity, NaN), from constants, integer conversions, `abs`,
//!   clamps, square roots, sines, exponentials and joins; a legacy multiply
//!   (`0 × anything = +0`) whose operands cannot be zero keeps no guard,
//!   and one where only one can keeps only that one's.
//!
//! Which passes run is `emit::shader_opt()` (`LARP_SHADER_OPT`), part of
//! the translation and so of the shader cache's key.

use std::hash::{Hash, Hasher};

use super::{
    Attr, Bin, Cast, Const, Func, FxHashMap, FxHasher, Inst, MdDef, Module, Op, Term, Ty, TypeDef,
    V, for_each_operand, pred, successors,
};
use crate::emit::shader::{
    ROOT_CBV_SPACE, SHIFT_STRUCTURE, SLOT_SHIFTS, SLOT_STRIDES, SLOT_TABLES,
};

/// Dead-code elimination.
pub const DEAD: u32 = 1;
/// Constants folded, identities removed.
pub const FOLD: u32 = 2;
/// One instruction for one value.
pub const REUSE: u32 = 4;
/// What a branch taken says about its condition.
pub const FACTS: u32 = 8;
/// One read for one place within a block, while nothing is stored.
pub const LOADS: u32 = 16;
/// One read for one place of a buffer the program cannot change, over the
/// blocks above it.
pub const FIXED: u32 = 64;
/// Not a pass over the module: the lowering of a first-lane read in a
/// wave64 program run as two host waves skips the exchange that asks which
/// half has a lane where every lane is in EXEC (`lower.rs`,
/// `v_readfirstlane_b32`).
pub const FIRST: u32 = 32;
/// Exact CFG clean-up (empty trampoline threading, single-predecessor block
/// fusion) and shallow cross-block [`REUSE`] cap for cheap 1-cycle ops in
/// large shaders (`> 256` blocks). Controlled by `LARP_OPT_CFG_MERGE` (default
/// ON, opt-out `=0`) or bit `128` of `LARP_SHADER_OPT`.
pub const CFG_MERGE: u32 = 128;
/// What an integer's bits can be: an unsigned interval for each value, from
/// constants, masks, shifts, sums that cannot wrap, clamps, widenings and
/// joins. A clamp (`dx.op.binary` UMin / UMax) its operand already lies
/// within gives the operand, a comparison the intervals decide gives its
/// constant, and a sum that cannot wrap is not below its terms (the guard
/// of `lower.rs` `shifted`, where both terms are bounded). A guard left is
/// the larger of the sum and the offset, one `dx.op.binary` UMax for its
/// compare and select (`Module::wrap_guards_to_max`, exact for every input).
pub const RANGE: u32 = 256;
/// A read of the host's own tables (`t252`, `t253`, `t255`) inside a loop,
/// of a place every value of which is computed before the loop, is made in
/// the loop's preheader (the one block outside the loop that branches to
/// its header, by a plain branch), with the in-loop arithmetic of its index
/// (`UMin` clamp, `shl`). Exact: the tables do not change while the shader
/// runs and a raw buffer read has no effect, so one read before the loop
/// gives what each one in it would. In shaders of more than
/// [`CHEAP_REUSE_BLOCK_THRESHOLD`] blocks only the reads of blocks every
/// iteration runs move (none from a branch inside the loop). In a program
/// that stores to no buffer, the title's own reads of a place no iteration
/// changes move too, by [`HOIST_READ_MAX_DWORDS`] (`Module::hoist`).
pub const HOIST: u32 = 512;
/// The legacy multiplies (`0 × anything = +0`, `lower.rs` `legacy_mul`: a
/// multiply, two compares with zero, an `or` and a `select`) whose
/// operands the classes of their floats (zero, denormal, normal, infinity,
/// NaN, each of either sign) show need less: the plain product where both
/// are +0 or positive normals (M1) or neither is ever `== 0.0` (M2), and
/// only the other operand's compare where one is never `== 0.0` (M3).
/// Exact for every input whether the host flushes denormals or not, in its
/// compares, its multiplies, both or neither.
pub const FPCLASS: u32 = 1024;
/// Inline ray queries (`allocateRayQuery`) of the same constant flags whose
/// lives never meet share one allocation ([`Module::coalesce_ray_queries`]):
/// fewer queries for the driver to keep state for. None is removed
/// otherwise, used or not.
pub const RAYQ: u32 = 2048;
/// The passes over the module.
pub const MODULE: u32 =
    DEAD | FOLD | REUSE | FACTS | LOADS | FIXED | CFG_MERGE | RANGE | HOIST | FPCLASS | RAYQ;
/// Every pass.
pub const ALL: u32 = MODULE | FIRST;
/// The D2 passes ([`d2`], from larp-more-better v0.6.3, GPL-3.0): not
/// passes of `LARP_SHADER_OPT` (outside [`ALL`]) but of `LARP_SHADER_D2`
/// (`emit::switches::shader_d2`, every one unless `0`), added to the
/// module's passes by `Shader::clean_up`. This one: fence bits of memory
/// nothing has written, group syncs of a group that is one wave, and
/// barriers another already covers, dropped.
pub const BARRIER: u32 = 1 << 12;
/// D2: clamps and bounds checks the interval and known bits of their
/// operands decide.
pub const LDSRANGE: u32 = 1 << 13;
/// D2: wave operations on a value every lane of the wave shares.
pub const WAVESPLIT: u32 = 1 << 14;
/// D2: descriptor handles, resource sizes and constant buffer rows no
/// iteration changes, made once before their loop.
pub const DESCHOIST: u32 = 1 << 15;
/// D2: memory-only barriers that repeat, merged.
pub const MEMFENCE: u32 = 1 << 16;
/// Every D2 pass.
pub const D2: u32 = BARRIER | LDSRANGE | WAVESPLIT | DESCHOIST | MEMFENCE;

/// What the D2 passes know of the program besides its module
/// (`Shader::clean_up`).
#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct OptContext {
    pub is_compute: bool,
    pub is_mesh: bool,
    pub threads: Option<[u32; 3]>,
    pub wave_size: Option<u32>,
    pub host_wave: u32,
    pub title_lds_dwords: u32,
    pub total_lds_dwords: u32,
}

/// Block count above which [`CFG_MERGE`] caps cross-block [`REUSE`] of cheap
/// 1-cycle ALU/cast/handle values to avoid register-pressure live-range blowup
/// in large ray-tracing shaders.
const CHEAP_REUSE_BLOCK_THRESHOLD: usize = 256;
/// Maximum dominator-tree depth delta for cross-block [`REUSE`] of cheap
/// values when the [`CHEAP_REUSE_BLOCK_THRESHOLD`] cap is active.
const CHEAP_REUSE_MAX_DEPTH: u32 = 2;
/// [`HOIST`] moves heap handles only out of loops of at most this many
/// blocks.
const HOIST_HANDLE_MAX_BLOCKS: usize = 24;
/// [`HOIST`] moves the heap handles of a loop only where it has at most this
/// many to move.
const HOIST_HANDLE_MAX: usize = 4;
/// [`HOIST`] moves the title's own buffer reads out of a loop (in a program
/// that stores to no buffer) only while the dwords of them the program uses
/// come to at most this many: each is then live across the whole loop in
/// place of being read again each iteration, so a loop that reads many
/// keeps most of them (the registers of a large loop stay as they were).
const HOIST_READ_MAX_DWORDS: u32 = 16;
/// [`CFG_MERGE`]: the most instructions `Module::fold_simple_diamonds`
/// moves out of the arms of one branch into the block that branches.
const DIAMOND_MAX_INSTS: usize = 4;
/// [`CFG_MERGE`]: the most selects `Module::fold_simple_diamonds` makes for
/// the joins of one branch.
const DIAMOND_MAX_SELECTS: usize = 4;

/// What the instructions a module writes use, of the features a shader
/// declares by flag (the validator's "flags must match usage").
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct Usage {
    /// A wave or quad operation.
    pub wave_ops: bool,
    /// A 64-bit integer, as a result or an operand.
    pub int64: bool,
    /// A typed load of several components from a UAV.
    pub typed_uav_loads: bool,
    /// A handle from the view heap.
    pub heap_views: bool,
    /// A handle from the sampler heap.
    pub heap_samplers: bool,
    /// A 64-bit atomic.
    pub atomic64: bool,
    /// A rasterizer-ordered view (annotation kind bit `0x2000`).
    pub rovs: bool,
    /// A `dx.op.discard`.
    pub discard: bool,
    /// A write through an unordered view: a store, an atomic, a counter
    /// update or sampler feedback.
    pub uav_writes: bool,
    /// A read of the input coverage (`dx.op.coverage`, `innerCoverage`).
    pub coverage_in: bool,
}

const EMPTY_SLOT: u32 = u32::MAX;

/// Result of looking up (and inserting on miss) an instruction in [`InstSet`].
#[derive(Debug)]
enum Lookup {
    /// Identical earlier instruction already present in the set.
    Hit(V),
    /// Newly inserted with this hash (pass `(hash, inst_idx)` to [`InstSet::remove`]).
    Inserted(u64),
    /// Instruction kind is not value-numbered (Phi, Store, AtomicRmw, CmpXchg).
    Unkeyable,
}

/// Open-addressed hash set of instruction indices (`u32`) keyed by structural
/// value-numbering equality over `insts` and `types`, with backward-shift
/// deletion (zero tombstones, zero `Key`/`Vec<V>` heap allocations).
#[derive(Default)]
struct InstSet {
    slots: Vec<(u64, u32)>,
    len: usize,
}

#[inline]
fn inst_key_hash(insts: &[Inst], types: &[TypeDef], i: u32) -> Option<u64> {
    let inst = &insts[i as usize];
    let mut h = FxHasher::default();
    match &inst.op {
        Op::Bin(op, a, b) => {
            // Integer sums, products and bit operations whichever way round;
            // float ones as written (which NaN an operation of two NaNs gives
            // is the hardware's choice by operand).
            let commutes = matches!(op, Bin::Add | Bin::Mul | Bin::And | Bin::Or | Bin::Xor)
                && matches!(types[inst.ty.0 as usize], TypeDef::Int(_));
            let (a, b) = if commutes && b < a { (*b, *a) } else { (*a, *b) };
            h.add(0);
            h.add(u64::from(*op as u8));
            a.hash(&mut h);
            b.hash(&mut h);
        }
        Op::Cast(op, v) => {
            h.add(1);
            h.add(u64::from(*op as u8));
            h.add(u64::from(inst.ty.0));
            v.hash(&mut h);
        }
        Op::Cmp(p, a, b) => {
            h.add(2);
            h.add(u64::from(*p));
            a.hash(&mut h);
            b.hash(&mut h);
        }
        Op::Select(c, t, f) => {
            h.add(3);
            c.hash(&mut h);
            t.hash(&mut h);
            f.hash(&mut h);
        }
        Op::Extract(a, n) => {
            h.add(4);
            a.hash(&mut h);
            h.add(u64::from(*n));
        }
        Op::Call(f, args) => {
            h.add(5);
            h.add(u64::from(*f));
            h.add(args.len() as u64);
            for a in args {
                a.hash(&mut h);
            }
        }
        Op::Gep(ty, p, idx) => {
            h.add(6);
            h.add(u64::from(ty.0));
            p.hash(&mut h);
            h.add(idx.len() as u64);
            for x in idx {
                x.hash(&mut h);
            }
        }
        Op::Load(p) => {
            h.add(7);
            p.hash(&mut h);
        }
        _ => return None,
    }
    Some(h.finish())
}

#[inline]
fn inst_key_eq(insts: &[Inst], types: &[TypeDef], a_idx: u32, b_idx: u32) -> bool {
    let ia = &insts[a_idx as usize];
    let ib = &insts[b_idx as usize];
    match (&ia.op, &ib.op) {
        (Op::Bin(op1, x1, y1), Op::Bin(op2, x2, y2)) => {
            if op1 != op2 {
                return false;
            }
            let c1 = matches!(op1, Bin::Add | Bin::Mul | Bin::And | Bin::Or | Bin::Xor)
                && matches!(types[ia.ty.0 as usize], TypeDef::Int(_));
            let c2 = matches!(op2, Bin::Add | Bin::Mul | Bin::And | Bin::Or | Bin::Xor)
                && matches!(types[ib.ty.0 as usize], TypeDef::Int(_));
            let (x1, y1) = if c1 && y1 < x1 { (*y1, *x1) } else { (*x1, *y1) };
            let (x2, y2) = if c2 && y2 < x2 { (*y2, *x2) } else { (*x2, *y2) };
            x1 == x2 && y1 == y2
        }
        (Op::Cast(op1, v1), Op::Cast(op2, v2)) => op1 == op2 && ia.ty == ib.ty && v1 == v2,
        (Op::Cmp(p1, x1, y1), Op::Cmp(p2, x2, y2)) => p1 == p2 && x1 == x2 && y1 == y2,
        (Op::Select(c1, t1, f1), Op::Select(c2, t2, f2)) => c1 == c2 && t1 == t2 && f1 == f2,
        (Op::Extract(x1, n1), Op::Extract(x2, n2)) => x1 == x2 && n1 == n2,
        (Op::Call(f1, args1), Op::Call(f2, args2)) => f1 == f2 && args1 == args2,
        (Op::Gep(ty1, p1, idx1), Op::Gep(ty2, p2, idx2)) => {
            ty1 == ty2 && p1 == p2 && idx1 == idx2
        }
        (Op::Load(p1), Op::Load(p2)) => p1 == p2,
        _ => false,
    }
}

impl InstSet {
    fn grow(&mut self) {
        let new_cap = (self.slots.len() * 2).max(16);
        let mask = new_cap - 1;
        let mut next = vec![(0u64, EMPTY_SLOT); new_cap];
        for &(h, cur) in &self.slots {
            if cur == EMPTY_SLOT {
                continue;
            }
            let mut idx = (h as usize) & mask;
            while next[idx].1 != EMPTY_SLOT {
                idx = (idx + 1) & mask;
            }
            next[idx] = (h, cur);
        }
        self.slots = next;
    }

    fn get_or_insert(&mut self, insts: &[Inst], types: &[TypeDef], i: u32) -> Lookup {
        let Some(hash) = inst_key_hash(insts, types, i) else {
            return Lookup::Unkeyable;
        };
        if !self.slots.is_empty() {
            let mask = self.slots.len() - 1;
            let mut idx = (hash as usize) & mask;
            loop {
                let (h, cur) = self.slots[idx];
                if cur == EMPTY_SLOT {
                    if (self.len + 1) * 10 < self.slots.len() * 7 {
                        self.slots[idx] = (hash, i);
                        self.len += 1;
                        return Lookup::Inserted(hash);
                    }
                    break;
                }
                if h == hash && inst_key_eq(insts, types, cur, i) {
                    return Lookup::Hit(V::Inst(cur));
                }
                idx = (idx + 1) & mask;
            }
        }
        self.grow();
        let mask = self.slots.len() - 1;
        let mut idx = (hash as usize) & mask;
        while self.slots[idx].1 != EMPTY_SLOT {
            idx = (idx + 1) & mask;
        }
        self.slots[idx] = (hash, i);
        self.len += 1;
        Lookup::Inserted(hash)
    }

    fn remove(&mut self, hash: u64, i: u32) {
        if self.slots.is_empty() {
            return;
        }
        let mask = self.slots.len() - 1;
        let mut idx = (hash as usize) & mask;
        loop {
            let cur = self.slots[idx].1;
            debug_assert_ne!(cur, EMPTY_SLOT, "InstSet::remove of absent entry");
            if cur == EMPTY_SLOT {
                return;
            }
            if cur == i {
                break;
            }
            idx = (idx + 1) & mask;
        }
        let mut hole = idx;
        let mut next = (hole + 1) & mask;
        loop {
            let (h, cur) = self.slots[next];
            if cur == EMPTY_SLOT {
                break;
            }
            let ideal = (h as usize) & mask;
            let dist_hole = hole.wrapping_sub(ideal) & mask;
            let dist_next = next.wrapping_sub(ideal) & mask;
            if dist_hole < dist_next {
                self.slots[hole] = (h, cur);
                hole = next;
            }
            next = (next + 1) & mask;
        }
        self.slots[hole] = (0, EMPTY_SLOT);
        self.len -= 1;
    }

    #[inline]
    fn clear(&mut self) {
        if self.len > 0 {
            self.slots.fill((0, EMPTY_SLOT));
            self.len = 0;
        }
    }

    /// Replaces `old` (currently stored with `hash`) by `new` in place.
    fn replace(&mut self, hash: u64, old: u32, new: u32) {
        if self.slots.is_empty() {
            return;
        }
        let mask = self.slots.len() - 1;
        let mut idx = (hash as usize) & mask;
        loop {
            let cur = self.slots[idx].1;
            debug_assert_ne!(cur, EMPTY_SLOT, "InstSet::replace of absent entry");
            if cur == EMPTY_SLOT {
                return;
            }
            if cur == old {
                self.slots[idx].1 = new;
                return;
            }
            idx = (idx + 1) & mask;
        }
    }
}

enum KnownUndo {
    Remove(u64, u32),
    Restore(u64, u32, u32),
}

/// Precomputed per-function flags for [`Module::merge`]'s [`FIXED`] pass so
/// instruction loops compare integer IDs instead of matching `dx.op.` strings.
struct FixedFuncs {
    buf_load: Vec<bool>,
    cbv_load: Vec<bool>,
    annotate: Option<u32>,
    binding: Option<u32>,
}

/// What [`RANGE`] knows of the module's functions.
struct RangeFuncs {
    /// Per function: `dx.op.binary` on integers ([`Module::binary_funcs`]).
    binary: Vec<bool>,
    /// `dx.op.threadIdInGroup.i32` (opcode 95).
    thread_id_in_group: Option<u32>,
    /// `dx.op.flattenedThreadIdInGroup.i32` (opcode 96).
    flat_thread_id: Option<u32>,
    /// `dx.op.waveGetLaneIndex` (opcode 112).
    wave_lane: Option<u32>,
    /// `dx.op.unaryBits.i32` (opcode 31 `countbits`).
    unary_bits: Option<u32>,
    fixed: FixedFuncs,
}

/// Precomputed per-function category for [`Module::usage`].
#[derive(Clone, Copy)]
enum UsageCall {
    Other,
    Wave,
    Heap,
    Annotate,
    Atomic64,
    Discard,
    UavWrite,
    Coverage,
    TypedLoad,
}

/// The blocks reached from the entry, each after the blocks that dominate
/// it, and each block's children in the dominator tree.
pub(super) struct Tree {
    pub(super) order: Vec<usize>,
    pub(super) children: Vec<Vec<usize>>,
    /// Per block: the reached blocks that branch to it, once per edge.
    pub(super) preds: Vec<Vec<usize>>,
    /// Per block: its immediate dominator (the entry its own; `usize::MAX`
    /// not reached).
    pub(super) idom: Vec<usize>,
    /// Per block: its place in `order` (`usize::MAX` not reached).
    pub(super) rpo: Vec<usize>,
}

impl Tree {
    /// Whether block `a` dominates block `b` (both reached).
    pub(super) fn dominates(&self, a: usize, mut b: usize) -> bool {
        if self.rpo[a] == usize::MAX || self.rpo[b] == usize::MAX {
            return false;
        }
        while self.rpo[b] > self.rpo[a] {
            let parent = self.idom[b];
            if parent == b || parent == usize::MAX {
                break;
            }
            b = parent;
        }
        b == a
    }
}

/// The comparison that holds exactly when `p` does not (floats 0-15,
/// integers 32-41).
fn opposite(p: u8) -> u8 {
    match p {
        0..=15 => 15 - p,
        pred::EQ => pred::NE,
        pred::NE => pred::EQ,
        pred::IUGT => pred::IULE,
        pred::IULE => pred::IUGT,
        pred::IUGE => pred::IULT,
        pred::IULT => pred::IUGE,
        pred::SGT => pred::SLE,
        pred::SLE => pred::SGT,
        pred::SGE => pred::SLT,
        _ => pred::SGE,
    }
}

/// What holds in the block being walked: values that are a known bit there
/// (direct-indexed by instruction ID: `0 = unknown, 1 = false, 2 = true`), and
/// comparisons (by their operands) with a known outcome, backed by flat undo
/// stacks to avoid per-block heap allocations during the dominator-tree walk.
struct Facts {
    bits: Vec<u8>,
    bits_undo: Vec<u32>,
    compares: FxHashMap<(u8, V, V), bool>,
    compares_undo: Vec<(u8, V, V)>,
}

impl Facts {
    fn new(num_insts: usize) -> Self {
        Self {
            bits: vec![0; num_insts],
            bits_undo: Vec::new(),
            compares: FxHashMap::default(),
            compares_undo: Vec::new(),
        }
    }
}

pub(super) fn mask(bits: u32) -> u64 {
    if bits >= 64 { !0 } else { (1 << bits) - 1 }
}

/// `x` of `bits` bits as a signed number.
fn signed(bits: u32, x: u64) -> i64 {
    if bits < 64 && x >> (bits - 1) & 1 != 0 {
        (x | !mask(bits)) as i64
    } else {
        x as i64
    }
}

/// What `v` stands for after the replacements so far.
pub(super) fn resolve(repl: &[Option<V>], mut v: V) -> V {
    while let V::Inst(i) = v {
        match repl[i as usize] {
            Some(r) => v = r,
            None => break,
        }
    }
    v
}

/// Replaces every value `op` reads by `f` of it.
pub(super) fn map_operands(op: &mut Op, mut f: impl FnMut(V) -> V) {
    match op {
        Op::Bin(_, a, b) | Op::Cmp(_, a, b) | Op::Store(a, b) | Op::AtomicRmw(_, a, b) => {
            *a = f(*a);
            *b = f(*b);
        }
        Op::Cast(_, v) | Op::Extract(v, _) | Op::Load(v) => *v = f(*v),
        Op::Select(a, b, c) | Op::CmpXchg(a, b, c) => {
            *a = f(*a);
            *b = f(*b);
            *c = f(*c);
        }
        Op::Call(_, args) => args.iter_mut().for_each(|a| *a = f(*a)),
        Op::Phi(inc) => inc.iter_mut().for_each(|x| x.0 = f(x.0)),
        Op::Gep(_, p, idx) => {
            *p = f(*p);
            idx.iter_mut().for_each(|i| *i = f(*i));
        }
    }
}

/// What a call does besides returning its result.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Effect {
    /// Nothing, and the result depends on the arguments alone for the whole
    /// run of the shader (arithmetic, handles, inputs, constant buffers,
    /// resource sizes).
    Pure,
    /// Nothing, but the result depends on memory a store may change
    /// (buffer and texture reads).
    Reads,
    /// Nothing, but the result depends on which lanes run the instruction
    /// (wave and quad operations).
    Lanes,
    /// Stores, atomics, barriers, outputs, discards: always kept.
    Writes,
}

pub(super) fn effect(f: &Func) -> Effect {
    let name = f.name.strip_prefix("dx.op.").unwrap_or(&f.name);
    match f.attr {
        Some(Attr::ReadNone) => Effect::Pure,
        // A shader cannot write a constant buffer or resize a resource.
        Some(Attr::ReadOnly)
            if name.starts_with("cbufferLoadLegacy") || name.starts_with("getDimensions") =>
        {
            Effect::Pure
        }
        Some(Attr::ReadOnly) if name.starts_with("wave") => Effect::Lanes,
        Some(Attr::ReadOnly) => Effect::Reads,
        // Declared with the attribute of calls that have effects, and have
        // none: they read the other lanes' values.
        _ if name.starts_with("wave") || name.starts_with("quad") => Effect::Lanes,
        _ => Effect::Writes,
    }
}

impl Module {
    /// Runs the clean-up passes named in `passes` ([`ALL`]: every one).
    #[cfg(test)]
    pub(crate) fn optimise(&mut self, passes: u32) {
        self.optimise_with(passes, &OptContext::default());
    }

    /// [`Self::optimise`], with what the D2 passes ([`D2`]) know of the
    /// program besides its module.
    pub(crate) fn optimise_with(&mut self, passes: u32, ctx: &OptContext) {
        let mut effects = (passes & (FOLD | REUSE | FACTS | LOADS | FIXED | DEAD) != 0)
            .then(|| self.effects());
        let sync_effects = |effects: &mut Option<Vec<Effect>>, funcs: &[Func]| {
            if let Some(e) = effects.as_mut() {
                while e.len() < funcs.len() {
                    e.push(effect(&funcs[e.len()]));
                }
            }
        };
        let mut dead_clean = false;
        if passes & RAYQ != 0 {
            self.coalesce_ray_queries();
        }
        if passes & (FOLD | REUSE | FACTS | LOADS | FIXED | CFG_MERGE | RANGE | HOIST | FPCLASS)
            != 0
        {
            // Values merged in one round can make two joins the same in
            // the next (a loop's registers that only go round), and a
            // branch that goes one way leaves blocks with one way in.
            for round in 0..6 {
                sync_effects(&mut effects, &self.funcs);
                let mut changed = if passes & (FOLD | REUSE | FACTS | LOADS | FIXED) != 0 {
                    let effects = effects.as_deref().expect("effects computed");
                    self.merge(passes, effects)
                } else {
                    false
                };
                if passes & RANGE != 0 {
                    changed |= self.fold_ranges();
                }
                if passes & HOIST != 0 {
                    // The title's reads in the first round only: each
                    // round's budget would otherwise add to the last's.
                    changed |= self.hoist(round == 0);
                    changed |= self.hoist_heap_handles(passes);
                }
                if passes & FPCLASS != 0 {
                    changed |= self.fold_fp_classes();
                }
                let mut reached = None;
                if passes & FOLD != 0 {
                    changed |= self.simplify_select_trees();
                    changed |= self.fold_bitfield_extracts();
                    changed |= self.fold_uniform_wave_reads();
                    changed |= self.collapse_invariant_wave_waterfalls();
                    changed |= self.rewrite_interval_scan_loops();
                    let pruned = self.prune();
                    changed |= pruned;
                    changed |= self.branch_on_plain_conditions();
                    if changed {
                        dead_clean = false;
                    }
                    if passes & DEAD != 0 && !dead_clean {
                        // Drop dead ALU and unread phis first so dead diamonds
                        // become empty trampolines for `simplify_cfg`.
                        sync_effects(&mut effects, &self.funcs);
                        let effects = effects.as_deref().expect("effects computed");
                        reached = Some(self.drop_dead_insts(effects));
                        dead_clean = true;
                    }
                    // After the dead ALU went: arms left with less fold.
                    if passes & CFG_MERGE != 0 && self.fold_simple_diamonds() {
                        reached = None;
                        dead_clean = false;
                        changed = true;
                    }
                    let simplified = self.simplify_cfg(reached);
                    if simplified {
                        dead_clean = false;
                    }
                    changed |= simplified;
                } else if changed {
                    dead_clean = false;
                }
                if passes & LOADS != 0 && self.coalesce_raw_loads() {
                    changed = true;
                    dead_clean = false;
                }
                if !changed {
                    break;
                }
            }
        }
        // The D2 passes, after the rounds (larp-more-better's order), then
        // the merges their changes open up.
        if passes & D2 != 0 && !self.blocks.is_empty() {
            let mut d2_changed = false;
            if passes & WAVESPLIT != 0 {
                d2_changed |= self.pass_wavesplit(ctx);
            }
            if passes & LDSRANGE != 0 {
                d2_changed |= self.pass_ldsrange(ctx);
            }
            if passes & DESCHOIST != 0 {
                d2_changed |= self.pass_deschoist(ctx);
            }
            if passes & BARRIER != 0 {
                d2_changed |= self.pass_barrier(ctx);
            }
            if passes & MEMFENCE != 0 {
                d2_changed |= self.pass_memfence(ctx);
            }
            if d2_changed {
                dead_clean = false;
                if passes & (FOLD | REUSE | FACTS | LOADS | FIXED) != 0 {
                    for _ in 0..4 {
                        sync_effects(&mut effects, &self.funcs);
                        let effects = effects.as_deref().expect("effects computed");
                        let mut changed = self.merge(passes, effects);
                        if passes & FOLD != 0 {
                            changed |= self.prune();
                        }
                        if !changed {
                            break;
                        }
                    }
                }
            }
        }
        if passes & (FOLD | DEAD) == (FOLD | DEAD)
            && !self.blocks.is_empty()
            && self.retype_float_joins()
        {
            dead_clean = false;
        }
        if self.vectorise(passes) {
            dead_clean = false;
        }
        if passes & DEAD != 0 {
            if !dead_clean {
                sync_effects(&mut effects, &self.funcs);
                let effects = effects.as_deref().expect("effects computed");
                self.drop_dead_insts(effects);
            }
            self.drop_unused_functions();
            self.drop_unused_tables();
        }
        if crate::emit::by_hash::current_hash() == 0xd4f7_cbbb_f181_e452 {
            self.road_normal_gradients();
        }
    }

    /// The four conditional layers of the road material (`d4f7cbbbf181e452`)
    /// select between the same two parallax-corrected UV pairs. Adjacent pixels
    /// can have zero weight for different layers. An implicit gradient in such
    /// a branch can use a missing neighbour, producing isolated steep normals
    /// (headlight road speckles).
    ///
    /// Differentiate both pairs at their common dominating join, then use each
    /// layer's uniform UV selector for the gradients too. Keep sampling
    /// conditional: no speculative descriptor reads, extra taps, or changes
    /// to mip bias. Ported from `vodka#1566`.
    fn road_normal_gradients(&mut self) {
        let Some(&sample) = self.func_ids.get("dx.op.sample.f32") else { return };
        let mut joins: FxHashMap<V, usize> = FxHashMap::default();
        let mut masks: FxHashMap<u32, u32> = FxHashMap::default();
        for (block, b) in self.blocks.iter().enumerate() {
            for &id in &b.phis {
                joins.insert(V::Inst(id), block);
            }
            for &id in &b.body {
                if let Op::Extract(V::Inst(value), channel @ 0..=3) = self.insts[id as usize].op {
                    *masks.entry(value).or_default() |= 1 << channel;
                }
            }
        }

        // Match the RG-only reads (GFX10 image_sample dmask:3). Neither
        // register numbers nor block indices survive the different backends.
        let mut sites = Vec::new();
        for (block, b) in self.blocks.iter().enumerate() {
            for &id in &b.body {
                let Op::Call(f, a) = &self.insts[id as usize].op else { continue };
                if *f != sample || a.len() != 11 || masks.get(&id) != Some(&3) {
                    continue;
                }
                let (V::Inst(i3), V::Inst(i4)) = (a[3], a[4]) else { continue };
                let (&Op::Select(cond, u, s), &Op::Select(other, v, t)) =
                    (&self.insts[i3 as usize].op, &self.insts[i4 as usize].op)
                else { continue };
                let uv = [u, v, s, t];
                let Some(&join) = joins.get(&u) else { continue };
                if cond == other && uv.iter().all(|x| joins.get(x) == Some(&join)) {
                    sites.push((block, id, cond, join, uv));
                }
            }
        }
        let [(.., join, uv), _, _, _] = sites.as_slice() else { return };
        let (join, uv) = (*join, *uv);
        let tree = self.dominator_tree();
        if !sites.iter().all(|&(block, _, _, b, xy)| {
            b == join && xy == uv && tree.dominates(join, block) && block != join
        }) {
            return;
        }
        let (float, int) = (self.float(), self.int(32));
        let ty = self.func_ty(float, vec![int, float]);
        let unary = self.function("dx.op.unary.f32", ty, Some(Attr::ReadNone), false);
        let gradients = [85, 86].map(|opcode| {
            let code = self.i32(opcode);
            uv.map(|x| self.call(join, unary, vec![code, x]))
        });
        let TypeDef::Func(ret, mut params) = self.types[self.funcs[sample as usize].ty.0 as usize].clone() else {
            unreachable!()
        };
        params.extend([float; 6]);
        let ty = self.func_ty(ret, params);
        let V::Func(grad) = self.function("dx.op.sampleGrad.f32", ty, Some(Attr::ReadOnly), false) else {
            unreachable!()
        };
        let opcode = self.i32(63);
        let unused = self.undef(float);
        for (block, id, cond, _, _) in sites {
            let pos = self.blocks[block].body.iter().position(|&i| i == id).unwrap();
            let rest = self.blocks[block].body.split_off(pos);
            let xy = gradients.map(|[u, v, s, t]| {
                [self.select(block, cond, u, s), self.select(block, cond, v, t), unused]
            });
            self.blocks[block].body.extend(rest);
            let Op::Call(f, args) = &mut self.insts[id as usize].op else { unreachable!() };
            *f = grad;
            args[0] = opcode;
            args.splice(10..10, xy.into_iter().flatten());
        }
    }

    /// Per function: what a call of it does.
    pub(super) fn effects(&self) -> Vec<Effect> {
        self.funcs.iter().map(effect).collect()
    }

    /// The blocks reached from the entry.
    pub(super) fn reached(&self) -> Vec<bool> {
        let mut seen = vec![false; self.blocks.len()];
        if self.blocks.is_empty() {
            return seen;
        }
        let mut stack = vec![0usize];
        seen[0] = true;
        while let Some(b) = stack.pop() {
            for &s in successors(self.blocks[b].term).iter() {
                if !seen[s] {
                    seen[s] = true;
                    stack.push(s);
                }
            }
        }
        seen
    }

    pub(super) fn dominator_tree(&self) -> Tree {
        let n = self.blocks.len();
        let succs = |b: usize| successors(self.blocks[b].term);
        // Reverse postorder, as `write` lays the blocks out.
        let mut seen = vec![false; n];
        let mut post = Vec::new();
        let mut stack = vec![(0usize, 0usize)];
        seen[0] = true;
        while let Some(top) = stack.last_mut() {
            let (b, k) = *top;
            top.1 += 1;
            match succs(b).get(k) {
                Some(&s) if !seen[s] => {
                    seen[s] = true;
                    stack.push((s, 0));
                }
                Some(_) => {}
                None => {
                    post.push(b);
                    stack.pop();
                }
            }
        }
        post.reverse();
        let order = post;
        let mut number = vec![usize::MAX; n];
        for (k, &b) in order.iter().enumerate() {
            number[b] = k;
        }
        let mut preds = vec![Vec::new(); n];
        for &b in &order {
            for &s in succs(b).iter() {
                preds[s].push(b);
            }
        }
        // Immediate dominators (Cooper, Harvey and Kennedy's iteration).
        let mut idom = vec![usize::MAX; n];
        idom[0] = 0;
        let mut changed = true;
        while changed {
            changed = false;
            for &b in &order[1..] {
                let mut new = usize::MAX;
                for &p in &preds[b] {
                    if idom[p] == usize::MAX {
                        continue;
                    }
                    if new == usize::MAX {
                        new = p;
                        continue;
                    }
                    let (mut x, mut y) = (p, new);
                    while x != y {
                        while number[x] > number[y] {
                            x = idom[x];
                        }
                        while number[y] > number[x] {
                            y = idom[y];
                        }
                    }
                    new = x;
                }
                if idom[b] != new {
                    idom[b] = new;
                    changed = true;
                }
            }
        }
        let mut children = vec![Vec::new(); n];
        for &b in &order[1..] {
            children[idom[b]].push(b);
        }
        Tree {
            order,
            children,
            preds,
            idom,
            rpo: number,
        }
    }

    /// Notes that `v` (an i1) is `holds` in the block being walked, and what
    /// follows from it for the values `v` was made of.
    fn learn(&self, v: V, holds: bool, facts: &mut Facts, depth: u32) {
        let V::Inst(i) = v else { return };
        if facts.bits[i as usize] != 0 {
            return;
        }
        facts.bits[i as usize] = if holds { 2 } else { 1 };
        facts.bits_undo.push(i);
        if depth == 0 {
            return;
        }
        match self.insts[i as usize].op {
            // Both terms of an `and` that holds hold; neither of an `or`
            // that does not.
            Op::Bin(Bin::And, a, b) if holds => {
                self.learn(a, true, facts, depth - 1);
                self.learn(b, true, facts, depth - 1);
            }
            Op::Bin(Bin::Or, a, b) if !holds => {
                self.learn(a, false, facts, depth - 1);
                self.learn(b, false, facts, depth - 1);
            }
            Op::Bin(Bin::Xor, a, b) => {
                let (x, k) = match (self.int_k(a), self.int_k(b)) {
                    (None, Some((1, k))) => (a, k),
                    (Some((1, k)), None) => (b, k),
                    _ => return,
                };
                self.learn(x, holds != (k != 0), facts, depth - 1);
            }
            // The opposite comparison of the same operands.
            Op::Cmp(p, a, b) => {
                let key = (opposite(p), a, b);
                if let std::collections::hash_map::Entry::Vacant(e) = facts.compares.entry(key) {
                    e.insert(!holds);
                    facts.compares_undo.push(key);
                }
            }
            _ => {}
        }
    }

    fn int_bits(&self, ty: Ty) -> Option<u32> {
        match self.types[ty.0 as usize] {
            TypeDef::Int(bits) => Some(bits),
            _ => None,
        }
    }

    /// An integer constant's width and value (the bits of that width).
    pub(crate) fn int_k(&self, v: V) -> Option<(u32, u64)> {
        let V::Const(i) = v else { return None };
        let (ty, Const::Int(x)) = &self.consts[i as usize] else {
            return None;
        };
        let bits = self.int_bits(*ty)?;
        Some((bits, *x as u64 & mask(bits)))
    }

    /// The other operand of a boolean XOR with `true`: `x` of `x xor true`,
    /// or `None` if `v` is not that.
    fn bool_not(&self, v: V) -> Option<V> {
        let V::Inst(xi) = v else { return None };
        let Op::Bin(Bin::Xor, x, y) = self.insts[xi as usize].op else {
            return None;
        };
        if self.int_k(y) == Some((1, 1)) {
            Some(x)
        } else if self.int_k(x) == Some((1, 1)) {
            Some(y)
        } else {
            None
        }
    }

    /// A branch on the negation of a condition goes on the condition, its two
    /// ways exchanged: `br (xor c, true), a, b` is `br c, b, a`. One
    /// instruction less where nothing else reads the negation.
    ///
    /// It is also the only form measured to hold on AMD's compiler (an RX
    /// 7800 XT, driver of December 2026): the shadow tile classifier
    /// (9991e29feaa26e3e) branched on `xor (icmp ne 0, phi), true` once the
    /// facts of its early exit had made a `select c, exit, true` the plain
    /// negation, and the scene lost its direct sunlight. The two forms compute
    /// the same for every input, so the host's compiler is what tells them
    /// apart. From iceboerg00/larp-amd 5414ec2 (amd-4.7).
    fn branch_on_plain_conditions(&mut self) -> bool {
        let mut changed = false;
        for b in 0..self.blocks.len() {
            let Some(Term::CondBr(mut c, mut t, mut f)) = self.blocks[b].term else {
                continue;
            };
            if t == f {
                continue;
            }
            let mut plain = false;
            while let Some(x) = self.bool_not(c) {
                c = x;
                std::mem::swap(&mut t, &mut f);
                plain = true;
            }
            if plain {
                self.blocks[b].term = Some(Term::CondBr(c, t, f));
                changed = true;
            }
        }
        changed
    }

    /// The value of a 32-bit float constant, either direct or bitcast from
    /// a 32-bit integer constant.
    pub(crate) fn float_k(&self, v: V) -> Option<f32> {
        let (v, cast) = match v {
            V::Inst(i) => match self.insts[i as usize].op {
                Op::Cast(Cast::Bitcast, x) => (x, true),
                _ => return None,
            },
            _ => (v, false),
        };
        let V::Const(i) = v else { return None };
        match &self.consts[i as usize].1 {
            Const::Float(bits) if !cast => Some(f32::from_bits(*bits)),
            Const::Int(_) if cast => {
                let (bits, x) = self.int_k(v)?;
                (bits == 32).then_some(f32::from_bits(x as u32))
            }
            _ => None,
        }
    }

    /// The constant `x` of the integer type `ty`, kept sign-extended as
    /// [`Module::i32`] and [`Module::bool`] keep theirs.
    fn k(&mut self, ty: Ty, bits: u32, x: u64) -> V {
        self.int_const(ty, signed(bits, x & mask(bits)))
    }

    /// The value instruction `i` is known to have without it, if any: a
    /// constant or an earlier value. May instead give `i` simpler operands
    /// (`changed` says so).
    fn simplify(&mut self, i: u32, changed: &mut bool) -> Option<V> {
        let ty = self.insts[i as usize].ty;
        match self.insts[i as usize].op {
            Op::Bin(op, a, b) => {
                // Floats: `x + 0.0`, `x * 1.0` and the like are not `x` for
                // every `x` (a negative zero, a signalling NaN).
                let bits = self.int_bits(ty)?;
                let (ka, kb) = (self.int_k(a).map(|k| k.1), self.int_k(b).map(|k| k.1));
                let all = mask(bits);
                if let (Some(x), Some(y)) = (ka, kb) {
                    // A shift by the width or more and a division by zero
                    // have no defined result: left as they are.
                    let amount = u32::try_from(y).ok().filter(|&y| y < bits);
                    let r = match op {
                        Bin::Add => x.wrapping_add(y),
                        Bin::Sub => x.wrapping_sub(y),
                        Bin::Mul => x.wrapping_mul(y),
                        Bin::And => x & y,
                        Bin::Or => x | y,
                        Bin::Xor => x ^ y,
                        Bin::Shl => x << amount?,
                        Bin::LShr => x >> amount?,
                        Bin::AShr => (signed(bits, x) >> amount?) as u64,
                        Bin::UDiv if y != 0 => x / y,
                        Bin::URem if y != 0 => x % y,
                        _ => return None,
                    };
                    return Some(self.k(ty, bits, r));
                }
                match (op, ka, kb) {
                    (
                        Bin::Add | Bin::Sub | Bin::Or | Bin::Xor | Bin::Shl | Bin::LShr | Bin::AShr,
                        _,
                        Some(0),
                    ) => Some(a),
                    (Bin::Add | Bin::Or | Bin::Xor, Some(0), _) => Some(b),
                    (Bin::Mul | Bin::UDiv, _, Some(1)) => Some(a),
                    (Bin::Mul, Some(1), _) => Some(b),
                    (Bin::Mul | Bin::And, _, Some(0)) => Some(b),
                    (Bin::Mul | Bin::And, Some(0), _) => Some(a),
                    (Bin::And, _, Some(m)) if m == all => Some(a),
                    (Bin::And, Some(m), _) if m == all => Some(b),
                    (Bin::Or, _, Some(m)) if m == all => Some(b),
                    (Bin::Or, Some(m), _) if m == all => Some(a),
                    (Bin::And | Bin::Or, _, _) if a == b => Some(a),
                    _ => None,
                }
            }
            Op::Cmp(p, a, b) if p <= pred::TRUE => {
                // Two float constants compare one way (`v_mul_legacy` asks
                // whether its constant factor is zero).
                let (V::Const(x), V::Const(y)) = (a, b) else {
                    return None;
                };
                let (Const::Float(x), Const::Float(y)) =
                    (&self.consts[x as usize].1, &self.consts[y as usize].1)
                else {
                    return None;
                };
                let (x, y) = (f32::from_bits(*x), f32::from_bits(*y));
                let unordered = x.is_nan() || y.is_nan();
                // Bits 0-2 of a predicate: equal, greater, less; bit 3:
                // or unordered.
                let holds = if unordered {
                    p & 8 != 0
                } else {
                    (p & 1 != 0 && x == y) || (p & 2 != 0 && x > y) || (p & 4 != 0 && x < y)
                };
                Some(self.bool(holds))
            }
            Op::Cmp(p, a, b) => {
                if !(pred::EQ..=pred::SLE).contains(&p) {
                    return None;
                }
                let holds = |x: u64, y: u64, bits: u32| {
                    let (sx, sy) = (signed(bits, x), signed(bits, y));
                    match p {
                        pred::EQ => x == y,
                        pred::NE => x != y,
                        pred::IUGT => x > y,
                        pred::IUGE => x >= y,
                        pred::IULT => x < y,
                        pred::IULE => x <= y,
                        pred::SGT => sx > sy,
                        pred::SGE => sx >= sy,
                        pred::SLT => sx < sy,
                        _ => sx <= sy,
                    }
                };
                if let (Some((bits, x)), Some((_, y))) = (self.int_k(a), self.int_k(b)) {
                    return Some(self.bool(holds(x, y, bits)));
                }
                if a == b {
                    return Some(self.bool(holds(0, 0, 32)));
                }
                // A bit widened and tested again is the bit.
                if p == pred::NE
                    && self.int_k(b).is_some_and(|k| k.1 == 0)
                    && let V::Inst(z) = a
                    && let Op::Cast(Cast::ZExt, x) = self.insts[z as usize].op
                    && self.type_of(x) == ty
                {
                    return Some(x);
                }
                None
            }
            Op::Select(c, mut t, mut f) => {
                if let Some((_, c)) = self.int_k(c) {
                    return Some(if c != 0 { t } else { f });
                }
                // Under the same condition an inner select is one of its
                // operands (two guarded writes of one register in a row).
                let mut inner = false;
                while let V::Inst(x) = t
                    && let Op::Select(c2, t2, _) = self.insts[x as usize].op
                    && c2 == c
                {
                    (t, inner) = (t2, true);
                }
                while let V::Inst(x) = f
                    && let Op::Select(c2, _, f2) = self.insts[x as usize].op
                    && c2 == c
                {
                    (f, inner) = (f2, true);
                }
                if t == f {
                    return Some(t);
                }
                if self.int_bits(ty) == Some(1)
                    && self.int_k(t).is_some_and(|k| k.1 == 1)
                    && self.int_k(f).is_some_and(|k| k.1 == 0)
                {
                    return Some(c);
                }
                if inner {
                    self.insts[i as usize].op = Op::Select(c, t, f);
                    *changed = true;
                }
                None
            }
            Op::Cast(op, x) => {
                let from = self.type_of(x);
                let through = match x {
                    V::Inst(y) => match self.insts[y as usize].op {
                        Op::Cast(op2, z) => Some((op2, z)),
                        _ => None,
                    },
                    _ => None,
                };
                match op {
                    Cast::Bitcast => {
                        if from == ty {
                            return Some(x);
                        }
                        // There and back: the bits are the same.
                        if let Some((Cast::Bitcast, z)) = through
                            && self.type_of(z) == ty
                        {
                            return Some(z);
                        }
                        let V::Const(c) = x else { return None };
                        let to_float = matches!(self.types[ty.0 as usize], TypeDef::Float);
                        match self.consts[c as usize].1 {
                            Const::Int(bits) if to_float && self.int_bits(from) == Some(32) => {
                                Some(self.f32(bits as u32))
                            }
                            Const::Float(bits) if self.int_bits(ty) == Some(32) => {
                                Some(self.int_const(ty, i64::from(bits as i32)))
                            }
                            _ => None,
                        }
                    }
                    Cast::ZExt | Cast::SExt | Cast::Trunc => {
                        let to = self.int_bits(ty)?;
                        if let Some((bits, k)) = self.int_k(x) {
                            let k = if op == Cast::SExt {
                                signed(bits, k) as u64
                            } else {
                                k
                            };
                            return Some(self.k(ty, to, k));
                        }
                        // Widened and narrowed again.
                        if op == Cast::Trunc
                            && let Some((Cast::ZExt | Cast::SExt, z)) = through
                            && self.type_of(z) == ty
                        {
                            return Some(z);
                        }
                        None
                    }
                    _ => None,
                }
            }
            _ => None,
        }
    }

    /// What kind of instruction `i` is for merging.
    fn class(&self, effects: &[Effect], i: u32) -> Effect {
        match &self.insts[i as usize].op {
            Op::Bin(..)
            | Op::Cast(..)
            | Op::Cmp(..)
            | Op::Select(..)
            | Op::Extract(..)
            | Op::Gep(..) => Effect::Pure,
            Op::Load(p) => {
                // A constant table reads the same whatever is stored.
                let base = match *p {
                    V::Inst(g) => match &self.insts[g as usize].op {
                        Op::Gep(_, base, _) => *base,
                        _ => *p,
                    },
                    _ => *p,
                };
                match base {
                    V::Global(g) if self.globals[g as usize].init.is_some() => Effect::Pure,
                    _ => Effect::Reads,
                }
            }
            Op::Store(..) | Op::AtomicRmw(..) | Op::CmpXchg(..) => Effect::Writes,
            Op::Phi(_) => Effect::Lanes,
            Op::Call(f, _) => effects[*f as usize],
        }
    }

    /// Whether the program holds a store to a buffer or an atomic (texture
    /// stores change no buffer).
    fn stores_to_buffers(&self) -> bool {
        let is_store: Vec<bool> = self
            .funcs
            .iter()
            .map(|f| {
                let name = f.name.strip_prefix("dx.op.").unwrap_or(&f.name);
                name.starts_with("bufferStore")
                    || name.starts_with("rawBufferStore")
                    || name.starts_with("atomic")
            })
            .collect();
        if !is_store.iter().any(|&s| s) {
            return false;
        }
        self.blocks.iter().flat_map(|blk| &blk.body).any(|&i| {
            matches!(self.insts[i as usize].op, Op::Call(f, _) if is_store[f as usize])
        })
    }

    fn fixed_funcs(&self) -> FixedFuncs {
        let mut buf_load = Vec::with_capacity(self.funcs.len());
        let mut cbv_load = Vec::with_capacity(self.funcs.len());
        let mut annotate = None;
        let mut binding = None;
        for (idx, f) in self.funcs.iter().enumerate() {
            let name = f.name.as_str();
            let short = name.strip_prefix("dx.op.").unwrap_or(name);
            buf_load.push(short.starts_with("rawBufferLoad") || short.starts_with("bufferLoad"));
            cbv_load.push(short.starts_with("cbufferLoadLegacy"));
            if name == "dx.op.annotateHandle" {
                annotate = Some(idx as u32);
            } else if name == "dx.op.createHandleFromBinding" {
                binding = Some(idx as u32);
            }
        }
        FixedFuncs { buf_load, cbv_load, annotate, binding }
    }

    /// Whether `i` is a buffer read [`Self::fixed_read`] takes: with `every`,
    /// any; else one of the host's own tables (`table`: that one, else any of
    /// them).
    fn host_table_read(&self, i: u32, every: bool, table: Option<u8>, ff: &FixedFuncs) -> bool {
        let call = |v: V, expected_fn: Option<u32>| -> Option<&[V]> {
            let target = expected_fn?;
            let V::Inst(a) = v else { return None };
            let Op::Call(f, args) = &self.insts[a as usize].op else {
                return None;
            };
            (*f == target).then_some(&args[..])
        };
        let Op::Call(f, args) = &self.insts[i as usize].op else {
            return false;
        };
        if !ff.buf_load[*f as usize] {
            return false;
        }
        if every {
            return true;
        }
        // The handle's binding: (first, last, space, class), class 0 an SRV.
        let binding = || -> Option<u64> {
            let annotated = call(*args.get(1)?, ff.annotate)?;
            let made = call(*annotated.get(1)?, ff.binding)?;
            let V::Const(bind) = *made.get(1)? else {
                return None;
            };
            let Const::Aggregate(fields) = &self.consts[bind as usize].1 else {
                return None;
            };
            let field = |n: usize| match self.consts[*fields.get(n)? as usize].1 {
                Const::Int(x) => Some(x as u64 & 0xffff_ffff),
                _ => None,
            };
            let tables = [SLOT_TABLES, SLOT_SHIFTS, SLOT_STRIDES].map(u64::from);
            let slot = field(0)?;
            (tables.contains(&slot) && field(2)? == u64::from(ROOT_CBV_SPACE) && field(3)? == 0)
                .then_some(slot)
        };
        match table {
            Some(t) => binding() == Some(u64::from(t)),
            None => binding().is_some(),
        }
    }

    /// [`FIXED`]: whether `i` reads a buffer the program cannot change:
    /// any buffer read where the program stores to none (`every`), else a
    /// read of one of the host's own tables, which no view of the title's
    /// lies in.
    fn fixed_read(&self, i: u32, every: bool, ff: &FixedFuncs) -> bool {
        self.host_table_read(i, every, None, ff)
    }

    /// Whether `i` is a cheap 1-cycle ALU, cast, extract, or descriptor-handle
    /// operation whose cross-block [`REUSE`] live range [`CFG_MERGE`] caps in
    /// large shaders (`> 256` blocks) to avoid register spilling. Expensive
    /// pure ops (`cbufferLoadLegacy`, `getDimensions`, divisions/remainders,
    /// math calls, constant loads) always remain globally reusable.
    fn is_cheap_reuse(&self, i: u32) -> bool {
        match &self.insts[i as usize].op {
            Op::Bin(op, ..) => !matches!(op, Bin::UDiv | Bin::SDiv | Bin::URem),
            Op::Cast(..) | Op::Cmp(..) | Op::Select(..) | Op::Extract(..) | Op::Gep(..) => true,
            Op::Call(f, _) => {
                let name = self.funcs[*f as usize].name.as_str();
                let name = name.strip_prefix("dx.op.").unwrap_or(name);
                matches!(
                    name,
                    "createHandle"
                        | "createHandleFromBinding"
                        | "createHandleFromHeap"
                        | "annotateHandle"
                )
            }
            _ => false,
        }
    }

    /// Per instruction: how the handles `createHandleFromHeap` makes with it as their index
    /// take it (`1` = uniform, `2` = non-uniform, `0` = none).
    ///
    /// Keeps a `getDimensions` non-uniform handle's index separate from a uniform load handle's
    /// index in [`Self::merge`] so AMD's `amdxc64` does not crash (`+0x861b9f`, read `0x8`,
    /// LarpCity `#1723`).
    pub(super) fn heap_index_kinds(&self) -> Vec<u8> {
        const UNIFORM_INDEX: u8 = 1;
        const NON_UNIFORM_INDEX: u8 = 2;
        let mut kinds = vec![0u8; self.insts.len()];
        for blk in &self.blocks {
            for &id in &blk.body {
                let Some(inst) = self.insts.get(id as usize) else { continue };
                let Op::Call(f, args) = &inst.op else { continue };
                if !self.funcs[*f as usize].name.starts_with("dx.op.createHandleFromHeap") {
                    continue;
                }
                let (Some(&V::Inst(index)), Some(&flag)) = (args.get(1), args.get(3)) else {
                    continue;
                };
                if let Some(slot) = kinds.get_mut(index as usize) {
                    *slot |= match self.int_k(flag) {
                        Some((_, 0)) => UNIFORM_INDEX,
                        _ => NON_UNIFORM_INDEX,
                    };
                }
            }
        }
        kinds
    }

    /// [`FOLD`], [`REUSE`], [`FACTS`], [`LOADS`] and [`FIXED`]: one walk over the
    /// dominator tree. Returns whether anything changed.
    fn merge(&mut self, passes: u32, effects: &[Effect]) -> bool {
        if self.blocks.is_empty() {
            return false;
        }
        let mut index_kinds = self.heap_index_kinds();
        let kinds_apart = |kinds: &[u8], i: u32, first: V| {
            let V::Inst(f) = first else { return false };
            let (a, b) = (kinds[i as usize], kinds[f as usize]);
            a != 0 && b != 0 && a != b
        };
        let tree = self.dominator_tree();
        let cap_cheap_reuse =
            passes & CFG_MERGE != 0 && tree.order.len() > CHEAP_REUSE_BLOCK_THRESHOLD;
        let fixed = (passes & FIXED != 0).then(|| (!self.stores_to_buffers(), self.fixed_funcs()));
        let mut repl: Vec<Option<V>> = vec![None; self.insts.len()];
        let mut changed = false;
        // Joins of one value: until none is left (one gone can leave
        // another with one value).
        if passes & FOLD != 0 {
            let mut again = true;
            while again {
                again = false;
                for &b in &tree.order {
                    for &p in &self.blocks[b].phis {
                        if repl[p as usize].is_some() {
                            continue;
                        }
                        let Op::Phi(incoming) = &self.insts[p as usize].op else {
                            continue;
                        };
                        let mut one = None;
                        let mut same = true;
                        for &(v, _) in incoming {
                            let v = resolve(&repl, v);
                            if v == V::Inst(p) {
                                continue;
                            }
                            match one {
                                None => one = Some(v),
                                Some(o) if o == v => {}
                                Some(_) => same = false,
                            }
                        }
                        if let (true, Some(v)) = (same, one) {
                            repl[p as usize] = Some(v);
                            again = true;
                            changed = true;
                        }
                    }
                }
            }
        }
        // The values every path to the block being walked has computed
        // (those of the blocks above it in the tree, and its own so far).
        let mut known = InstSet::default();
        let mut known_undo: Vec<KnownUndo> = Vec::new();
        let mut def_depth = vec![0u32; self.insts.len()];
        // The reads of the block being walked since its last store.
        let mut read = InstSet::default();
        let mut facts = Facts::new(self.insts.len());
        let mut joins: FxHashMap<Vec<(usize, V)>, V> = FxHashMap::default();
        let (yes, no) = (self.bool(true), self.bool(false));
        enum Step {
            Enter(usize, u32),
            Leave(usize, usize, usize),
        }
        let mut steps = vec![Step::Enter(0, 0)];
        while let Some(step) = steps.pop() {
            let (b, depth) = match step {
                Step::Enter(b, depth) => (b, depth),
                Step::Leave(known_mark, bits_mark, cmp_mark) => {
                    for undo in known_undo.drain(known_mark..).rev() {
                        match undo {
                            KnownUndo::Remove(hash, idx) => known.remove(hash, idx),
                            KnownUndo::Restore(hash, cur, prev) => known.replace(hash, cur, prev),
                        }
                    }
                    for idx in facts.bits_undo.drain(bits_mark..) {
                        facts.bits[idx as usize] = 0;
                    }
                    for k in facts.compares_undo.drain(cmp_mark..) {
                        facts.compares.remove(&k);
                    }
                    continue;
                }
            };
            let known_mark = known_undo.len();
            let bits_mark = facts.bits_undo.len();
            let cmp_mark = facts.compares_undo.len();
            // Reached from one block alone, by one side of its branch: the
            // condition is that side's, here and in every block below.
            if passes & FACTS != 0
                && let [p] = tree.preds[b][..]
                && let Some(Term::CondBr(c, t, f)) = self.blocks[p].term
                && t != f
            {
                self.learn(resolve(&repl, c), b == t, &mut facts, 8);
            }
            let has_bits = !facts.bits_undo.is_empty();
            let known_bit = |facts_bits: &[u8], v: V| match v {
                V::Inst(idx) => match facts_bits[idx as usize] {
                    2 => yes,
                    1 => no,
                    _ => v,
                },
                _ => v,
            };
            read.clear();
            // Two joins of the same values from the same blocks are one.
            if passes & REUSE != 0 && self.blocks[b].phis.len() > 1 {
                joins.clear();
                for &p in &self.blocks[b].phis {
                    if repl[p as usize].is_some() {
                        continue;
                    }
                    let ty = self.insts[p as usize].ty;
                    let Op::Phi(incoming) = &self.insts[p as usize].op else {
                        continue;
                    };
                    let mut key: Vec<(usize, V)> = Vec::with_capacity(incoming.len() + 1);
                    for &(v, from) in incoming {
                        key.push((from, resolve(&repl, v)));
                    }
                    key.sort_unstable();
                    // The type too: an undefined value of one type is not
                    // that of another.
                    key.push((ty.0 as usize, V::Global(u32::MAX)));
                    match joins.get(&key) {
                        Some(&first) if !kinds_apart(&index_kinds, p, first) => {
                            if let V::Inst(f) = first {
                                index_kinds[f as usize] |= index_kinds[p as usize];
                            }
                            repl[p as usize] = Some(first);
                            changed = true;
                        }
                        Some(_) => {}
                        None => {
                            joins.insert(key, V::Inst(p));
                        }
                    }
                }
            }
            let body = std::mem::take(&mut self.blocks[b].body);
            let mut kept = Vec::with_capacity(body.len());
            for i in body {
                map_operands(&mut self.insts[i as usize].op, |v| {
                    let v = resolve(&repl, v);
                    if !has_bits {
                        return v;
                    }
                    let bit = known_bit(&facts.bits, v);
                    changed |= bit != v;
                    bit
                });
                if !facts.compares.is_empty()
                    && let Op::Cmp(p, x, y) = self.insts[i as usize].op
                    && let Some(&holds) = facts.compares.get(&(p, x, y))
                {
                    repl[i as usize] = Some(if holds { yes } else { no });
                    changed = true;
                    continue;
                }
                if passes & FOLD != 0
                    && let Some(v) = self.simplify(i, &mut changed)
                {
                    repl[i as usize] = Some(v);
                    changed = true;
                    continue;
                }
                let class = self.class(effects, i);
                let unchanging = match class {
                    Effect::Pure => passes & REUSE != 0,
                    Effect::Reads => fixed
                        .as_ref()
                        .is_some_and(|(every, ff)| self.fixed_read(i, *every, ff)),
                    _ => false,
                };
                if unchanging {
                    match known.get_or_insert(&self.insts, &self.types, i) {
                        Lookup::Hit(V::Inst(first)) if !kinds_apart(&index_kinds, i, V::Inst(first)) => {
                            let shallow = !cap_cheap_reuse
                                || !self.is_cheap_reuse(i)
                                || depth.saturating_sub(def_depth[first as usize])
                                    <= CHEAP_REUSE_MAX_DEPTH;
                            if shallow {
                                index_kinds[first as usize] |= index_kinds[i as usize];
                                repl[i as usize] = Some(V::Inst(first));
                                changed = true;
                                continue;
                            }
                            if let Some(hash) = inst_key_hash(&self.insts, &self.types, i) {
                                known.replace(hash, first, i);
                                def_depth[i as usize] = depth;
                                known_undo.push(KnownUndo::Restore(hash, i, first));
                            }
                        }
                        Lookup::Hit(V::Inst(_)) => {}
                        Lookup::Hit(first) => {
                            repl[i as usize] = Some(first);
                            changed = true;
                            continue;
                        }
                        Lookup::Inserted(hash) => {
                            def_depth[i as usize] = depth;
                            known_undo.push(KnownUndo::Remove(hash, i));
                        }
                        Lookup::Unkeyable => {}
                    }
                }
                // Reads of memory, and wave operations (the same lanes run
                // the whole block): the block's own earlier one.
                if passes & LOADS != 0
                    && matches!(class, Effect::Reads | Effect::Lanes)
                    && let Lookup::Hit(first) = read.get_or_insert(&self.insts, &self.types, i)
                    && !kinds_apart(&index_kinds, i, first)
                {
                    if let V::Inst(f) = first {
                        index_kinds[f as usize] |= index_kinds[i as usize];
                    }
                    repl[i as usize] = Some(first);
                    changed = true;
                    continue;
                }
                if class == Effect::Writes {
                    read.clear();
                }
                kept.push(i);
            }
            self.blocks[b].body = kept;
            if let Some(Term::CondBr(c, t, f)) = self.blocks[b].term {
                let c = resolve(&repl, c);
                let c = if has_bits { known_bit(&facts.bits, c) } else { c };
                self.blocks[b].term = Some(Term::CondBr(c, t, f));
            }
            steps.push(Step::Leave(known_mark, bits_mark, cmp_mark));
            for &c in tree.children[b].iter().rev() {
                steps.push(Step::Enter(c, depth + 1));
            }
        }
        if !changed {
            return false;
        }
        // Everything that read a replaced value reads its replacement
        // (joins read values from blocks walked after them).
        for blk in &mut self.blocks {
            blk.phis.retain(|&p| repl[p as usize].is_none());
            if let Some(Term::CondBr(c, t, f)) = blk.term {
                blk.term = Some(Term::CondBr(resolve(&repl, c), t, f));
            }
        }
        let (blocks, insts) = (&self.blocks, &mut self.insts);
        for blk in blocks {
            for &i in blk.phis.iter().chain(&blk.body) {
                map_operands(&mut insts[i as usize].op, |v| resolve(&repl, v));
            }
        }
        true
    }

    /// [`CFG_MERGE`]: bypasses empty trampoline blocks (`phis` and `body`
    /// empty, ending in `Term::Br(target)` with `target != b`), updating
    /// `target`'s PHIs while preserving critical-edge blocks whenever
    /// threading would create duplicate predecessor entries in a PHI.
    #[allow(dead_code)]
    fn thread_trampolines(&mut self) -> bool {
        let n = self.blocks.len();
        if n <= 1 {
            return false;
        }
        let mut any_changed = false;
        for _ in 0..n {
            let mut reached = self.reached();
            let mut preds = vec![Vec::new(); n];
            for (b, blk) in self.blocks.iter().enumerate() {
                if !reached[b] {
                    continue;
                }
                for &s in successors(blk.term).iter() {
                    preds[s].push(b);
                }
            }
            let mut round_changed = false;
            for b in 1..n {
                if !reached[b] || preds[b].is_empty() {
                    continue;
                }
                let blk = &self.blocks[b];
                if !blk.phis.is_empty() || !blk.body.is_empty() {
                    continue;
                }
                let Some(Term::Br(target)) = blk.term else {
                    continue;
                };
                if target == b {
                    continue;
                }
                let mut unique_preds: Vec<usize> = Vec::new();
                for &p in &preds[b] {
                    if !unique_preds.contains(&p) {
                        unique_preds.push(p);
                    }
                }
                let has_phis = !self.blocks[target].phis.is_empty();
                let eligible: Vec<usize> = if !has_phis {
                    unique_preds
                } else {
                    // Verify every PHI in `target` carries an incoming entry
                    // for `b`, and skip any predecessor that already branches
                    // to `target` or has both CondBr arms pointing at `b`.
                    let all_have_b = self.blocks[target].phis.iter().all(|&phi| {
                        matches!(
                            &self.insts[phi as usize].op,
                            Op::Phi(inc) if inc.iter().any(|&(_, from)| from == b)
                        )
                    });
                    if !all_have_b {
                        continue;
                    }
                    unique_preds
                        .into_iter()
                        .filter(|&p| {
                            !preds[target].contains(&p)
                                && preds[b].iter().filter(|&&x| x == p).count() == 1
                        })
                        .collect()
                };
                if eligible.is_empty() {
                    continue;
                }
                for &p in &eligible {
                    let old_term = self.blocks[p].term;
                    let new_term = match old_term {
                        Some(Term::Br(x)) if x == b => Some(Term::Br(target)),
                        Some(Term::CondBr(c, t, f)) => {
                            let nt = if t == b { target } else { t };
                            let nf = if f == b { target } else { f };
                            if nt == nf && !has_phis {
                                Some(Term::Br(nt))
                            } else {
                                Some(Term::CondBr(c, nt, nf))
                            }
                        }
                        other => other,
                    };
                    for &os in successors(old_term).iter() {
                        if let Some(pos) = preds[os].iter().position(|&x| x == p) {
                            preds[os].remove(pos);
                        }
                    }
                    self.blocks[p].term = new_term;
                    for &ns in successors(new_term).iter() {
                        preds[ns].push(p);
                    }
                }
                let b_gone = preds[b].is_empty();
                if b_gone {
                    reached[b] = false;
                    if let Some(pos) = preds[target].iter().position(|&x| x == b) {
                        preds[target].remove(pos);
                    }
                }
                if has_phis {
                    for k in 0..self.blocks[target].phis.len() {
                        let phi = self.blocks[target].phis[k];
                        if let Op::Phi(inc) = &mut self.insts[phi as usize].op
                            && let Some(&(val, _)) = inc.iter().find(|&&(_, from)| from == b)
                        {
                            if b_gone {
                                inc.retain(|&(_, from)| from != b);
                            }
                            for &p in &eligible {
                                inc.push((val, p));
                            }
                        }
                    }
                }
                round_changed = true;
                any_changed = true;
            }
            if !round_changed {
                break;
            }
        }
        if any_changed {
            let reached = self.reached();
            let (blocks, insts) = (&self.blocks, &mut self.insts);
            for (_, blk) in blocks.iter().enumerate().filter(|(b, _)| reached[*b]) {
                for &p in &blk.phis {
                    if let Op::Phi(incoming) = &mut insts[p as usize].op {
                        incoming.retain(|&(_, from)| reached[from]);
                    }
                }
            }
        }
        any_changed
    }

    /// [`CFG_MERGE`]: fuses each reachable block `b` ending in `Term::Br(succ)`
    /// with `succ` when `succ` is not the entry block, `succ != b`, and `b` is
    /// `succ`'s sole reachable predecessor edge. Single-entry PHIs in `succ`
    /// resolve to their incoming value from `b`, and PHI incoming-block labels
    /// in `succ`'s successors are rewritten from `succ` to `b`.
    #[allow(dead_code)]
    fn fuse_single_pred(&mut self) -> bool {
        let n = self.blocks.len();
        if n <= 1 {
            return false;
        }
        let mut reached = self.reached();
        let mut preds = vec![Vec::new(); n];
        for (b, blk) in self.blocks.iter().enumerate() {
            if !reached[b] {
                continue;
            }
            for &s in successors(blk.term).iter() {
                preds[s].push(b);
            }
        }
        let mut repl: Vec<Option<V>> = vec![None; self.insts.len()];
        let mut absorbed = vec![false; n];
        let mut any_changed = false;
        let mut any_phi = false;
        for b in 0..n {
            if !reached[b] || absorbed[b] {
                continue;
            }
            while let Some(Term::Br(succ)) = self.blocks[b].term {
                if succ == 0
                    || succ == b
                    || absorbed[succ]
                    || !reached[succ]
                    || preds[succ].len() != 1
                    || preds[succ][0] != b
                {
                    break;
                }
                let phis_ok = self.blocks[succ].phis.iter().all(|&p| {
                    matches!(
                        &self.insts[p as usize].op,
                        Op::Phi(inc) if inc.iter().any(|&(_, from)| from == b)
                    )
                });
                if !phis_ok {
                    break;
                }
                let succ_phis = std::mem::take(&mut self.blocks[succ].phis);
                for p in succ_phis {
                    if let Op::Phi(inc) = &self.insts[p as usize].op
                        && let Some(&(v, _)) = inc.iter().find(|&&(_, from)| from == b)
                    {
                        repl[p as usize] = Some(v);
                        any_phi = true;
                    }
                }
                let mut tail = std::mem::take(&mut self.blocks[succ].body);
                self.blocks[b].body.append(&mut tail);
                let next_term = self.blocks[succ].term.replace(Term::Ret);
                self.blocks[b].term = next_term;
                absorbed[succ] = true;
                reached[succ] = false;
                preds[succ].clear();
                let succs = successors(next_term);
                for (idx, &s) in succs.iter().enumerate() {
                    if let Some(pos) = preds[s].iter().position(|&x| x == succ) {
                        preds[s][pos] = b;
                    }
                    if !succs[..idx].contains(&s) {
                        for k in 0..self.blocks[s].phis.len() {
                            let phi = self.blocks[s].phis[k];
                            if let Op::Phi(inc) = &mut self.insts[phi as usize].op {
                                for (_, from) in inc.iter_mut() {
                                    if *from == succ {
                                        *from = b;
                                    }
                                }
                            }
                        }
                    }
                }
                any_changed = true;
            }
        }
        if any_phi {
            for blk in &mut self.blocks {
                if let Some(Term::CondBr(c, t, f)) = blk.term {
                    blk.term = Some(Term::CondBr(resolve(&repl, c), t, f));
                }
            }
            let (blocks, insts) = (&self.blocks, &mut self.insts);
            for blk in blocks {
                for &i in blk.phis.iter().chain(&blk.body) {
                    map_operands(&mut insts[i as usize].op, |v| resolve(&repl, v));
                }
            }
        }
        any_changed
    }

    /// [`FOLD`]: a branch on a constant goes one way. The side not taken
    /// loses the branching block's values at its joins, and so do the joins
    /// of blocks that nothing reaches any more. Returns whether a branch
    /// changed.
    fn prune(&mut self) -> bool {
        let mut changed = false;
        for b in 0..self.blocks.len() {
            let Some(Term::CondBr(c, t, f)) = self.blocks[b].term else {
                continue;
            };
            // Both sides one block: two edges into it, left as they are.
            if t == f {
                continue;
            }
            let Some((_, k)) = self.int_k(c) else {
                continue;
            };
            let (taken, not) = if k != 0 { (t, f) } else { (f, t) };
            self.blocks[b].term = Some(Term::Br(taken));
            changed = true;
            for n in 0..self.blocks[not].phis.len() {
                let p = self.blocks[not].phis[n];
                if let Op::Phi(incoming) = &mut self.insts[p as usize].op {
                    incoming.retain(|&(_, from)| from != b);
                }
            }
        }
        if !changed {
            return false;
        }
        let reached = self.reached();
        let (blocks, insts) = (&self.blocks, &mut self.insts);
        for (_, blk) in blocks.iter().enumerate().filter(|(b, _)| reached[*b]) {
            for &p in &blk.phis {
                if let Op::Phi(incoming) = &mut insts[p as usize].op {
                    incoming.retain(|&(_, from)| reached[from]);
                }
            }
        }
        true
    }

    /// [`CFG_MERGE`]: a branch whose two ways meet again at once, each
    /// through at most one block of its own (a diamond) or one of them
    /// straight (a triangle), of at most [`DIAMOND_MAX_INSTS`] instructions
    /// defined for every input between them, runs those instructions in
    /// the block that branched and picks each joined value with a `select`
    /// on the branch's condition, at most [`DIAMOND_MAX_SELECTS`] of them
    /// (after OceanDrive's `fold_simple_diamonds`). Exact: what moves reads
    /// and writes no memory and is no wave operation, so the values of the
    /// way not taken are computed and not used. Only where every edge goes
    /// forward (reverse postorder): no loop's back edge or latch changes
    /// shape (`write`'s latch rules, which the AMD driver needs). Returns
    /// whether a branch went.
    fn fold_simple_diamonds(&mut self) -> bool {
        if self.blocks.len() < 3 {
            return false;
        }
        let tree = self.dominator_tree();
        let mut number = vec![usize::MAX; self.blocks.len()];
        for (k, &b) in tree.order.iter().enumerate() {
            number[b] = k;
        }
        let movable = |m: &Self, i: u32| match &m.insts[i as usize].op {
            Op::Bin(op, ..) => !matches!(op, Bin::UDiv | Bin::SDiv | Bin::URem),
            Op::Cast(..) | Op::Cmp(..) | Op::Select(..) | Op::Extract(..) => true,
            Op::Call(f, _) => {
                let func = &m.funcs[*f as usize];
                func.attr == Some(Attr::ReadNone)
                    && (func.name.starts_with("dx.op.binary.")
                        || func.name.starts_with("dx.op.tertiary."))
            }
            _ => false,
        };
        let mut touched = vec![false; self.blocks.len()];
        let mut gone: Vec<(u32, V)> = Vec::new();
        let mut changed = false;
        for &entry in &tree.order {
            if touched[entry] {
                continue;
            }
            let Some(Term::CondBr(cond, t, f)) = self.blocks[entry].term else {
                continue;
            };
            if t == f {
                continue;
            }
            let goes = |b: usize| match self.blocks[b].term {
                Some(Term::Br(to)) => Some(to),
                _ => None,
            };
            // The join, and the blocks of the ways that are not it.
            let (m, arms) = if goes(t) == Some(f) {
                (f, [Some(t), None])
            } else if goes(f) == Some(t) {
                (t, [None, Some(f)])
            } else if let (Some(a), Some(b)) = (goes(t), goes(f))
                && a == b
            {
                (a, [Some(t), Some(f)])
            } else {
                continue;
            };
            let forward = |a: usize, b: usize| number[a] < number[b];
            if m == 0 || m == entry || touched[m] || !forward(entry, m) {
                continue;
            }
            let arm_ok = |a: usize| {
                a != 0
                    && !touched[a]
                    && tree.preds[a] == [entry]
                    && self.blocks[a].phis.is_empty()
                    && forward(entry, a)
                    && forward(a, m)
                    && self.blocks[a].body.iter().all(|&i| movable(self, i))
            };
            if !arms.iter().flatten().all(|&a| arm_ok(a)) {
                continue;
            }
            let moved: usize = arms.iter().flatten().map(|&a| self.blocks[a].body.len()).sum();
            if moved > DIAMOND_MAX_INSTS {
                continue;
            }
            // Each join's value by way: from the arm, or from `entry` where
            // the way goes straight to the join.
            let way = |which: usize| arms[which].unwrap_or(entry);
            let mut pairs = Vec::with_capacity(self.blocks[m].phis.len());
            let mut selects = 0;
            let ok = self.blocks[m].phis.iter().all(|&p| {
                let Op::Phi(incoming) = &self.insts[p as usize].op else {
                    return false;
                };
                let value = |which: usize| {
                    let b = way(which);
                    let mut it = incoming.iter().filter(|&&(_, at)| at == b);
                    match (it.next(), it.next()) {
                        (Some(&(v, _)), None) => Some(v),
                        _ => None,
                    }
                };
                let (Some(vt), Some(vf)) = (value(0), value(1)) else {
                    return false;
                };
                if vt != vf {
                    let ty = self.insts[p as usize].ty;
                    if !matches!(
                        self.types[ty.0 as usize],
                        TypeDef::Int(_) | TypeDef::Float | TypeDef::Double
                    ) {
                        return false;
                    }
                    selects += 1;
                }
                pairs.push((p, vt, vf));
                true
            });
            if !ok || selects > DIAMOND_MAX_SELECTS {
                continue;
            }
            for a in arms.into_iter().flatten() {
                let body = std::mem::take(&mut self.blocks[a].body);
                self.blocks[entry].body.extend(body);
                self.blocks[a].term = Some(Term::Ret);
                touched[a] = true;
            }
            let mut kept = Vec::with_capacity(pairs.len());
            for (p, vt, vf) in pairs {
                let v = if vt == vf { vt } else { self.select(entry, cond, vt, vf) };
                let Op::Phi(incoming) = &mut self.insts[p as usize].op else {
                    unreachable!()
                };
                incoming.retain(|&(_, at)| at != entry && !arms.contains(&Some(at)));
                if incoming.is_empty() {
                    gone.push((p, v));
                } else {
                    incoming.push((v, entry));
                    kept.push(p);
                }
            }
            self.blocks[m].phis = kept;
            self.blocks[entry].term = Some(Term::Br(m));
            touched[entry] = true;
            touched[m] = true;
            changed = true;
        }
        if !gone.is_empty() {
            let mut repl: Vec<Option<V>> = vec![None; self.insts.len()];
            for (p, v) in gone {
                repl[p as usize] = Some(v);
            }
            for blk in &mut self.blocks {
                if let Some(Term::CondBr(c, t, f)) = blk.term {
                    blk.term = Some(Term::CondBr(resolve(&repl, c), t, f));
                }
            }
            let (blocks, insts) = (&self.blocks, &mut self.insts);
            for blk in blocks {
                for &i in blk.phis.iter().chain(&blk.body) {
                    map_operands(&mut insts[i as usize].op, |v| resolve(&repl, v));
                }
            }
        }
        changed
    }

    /// Simplifies the CFG in place by folding identical-target conditional
    /// branches (`CondBr(_, t, t)` -> `Br(t)`), threading empty phi-free
    /// trampolines into phi-free targets, and coalescing single-predecessor
    /// unconditional chains (`a: Br(b)` into `a`).
    fn simplify_cfg(&mut self, reached: Option<Vec<bool>>) -> bool {
        let n = self.blocks.len();
        if n <= 1 {
            return false;
        }
        let mut reached = reached.unwrap_or_else(|| self.reached());
        let mut pred_count = vec![0usize; n];
        for b in 0..n {
            if !reached[b] {
                continue;
            }
            for &s in successors(self.blocks[b].term).iter() {
                pred_count[s] += 1;
            }
        }
        let resolve_opt = |repl: &[Option<V>], v: V| -> V {
            if repl.is_empty() { v } else { resolve(repl, v) }
        };
        let mut repl: Vec<Option<V>> = Vec::new();
        let mut phi_marks = vec![0u32; self.insts.len()];
        let mut phi_gen = 0u32;
        let mut any_changed = false;
        let mut any_phi_replaced = false;

        loop {
            let mut round = false;

            // 1. Fold `CondBr(_, t, t)` -> `Br(t)` when every phi in `t`
            // agrees on a single incoming value for `b`.
            for b in 0..n {
                if !reached[b] {
                    continue;
                }
                let Some(Term::CondBr(_, t, f)) = self.blocks[b].term else {
                    continue;
                };
                if t != f {
                    continue;
                }
                let mut can_fold = true;
                for &p in &self.blocks[t].phis {
                    let Op::Phi(incoming) = &self.insts[p as usize].op else {
                        can_fold = false;
                        break;
                    };
                    let mut vals = incoming
                        .iter()
                        .filter(|&&(_, from)| from == b)
                        .map(|&(v, _)| resolve_opt(&repl, v));
                    if let Some(first) = vals.next()
                        && !vals.all(|v| v == first)
                    {
                        can_fold = false;
                        break;
                    }
                }
                if !can_fold {
                    continue;
                }
                for &p in &self.blocks[t].phis {
                    if let Op::Phi(incoming) = &mut self.insts[p as usize].op {
                        let mut kept_one = false;
                        incoming.retain(|&(_, from)| {
                            if from == b {
                                if kept_one {
                                    return false;
                                }
                                kept_one = true;
                            }
                            true
                        });
                    }
                }
                self.blocks[b].term = Some(Term::Br(t));
                pred_count[t] -= 1;
                round = true;
                any_changed = true;
            }

            // 2. Coalesce single-predecessor unconditional fallthrough `a -> b`.
            for a in 0..n {
                if !reached[a] {
                    continue;
                }
                while let Some(Term::Br(b)) = self.blocks[a].term {
                    if b == 0 || b == a || pred_count[b] != 1 {
                        break;
                    }
                    let mut phi_vals: Vec<(u32, V)> = Vec::new();
                    let mut ok = true;
                    if !self.blocks[b].phis.is_empty() {
                        phi_gen += 1;
                        for &pid in &self.blocks[b].phis {
                            phi_marks[pid as usize] = phi_gen;
                        }
                    }
                    for &p in &self.blocks[b].phis {
                        let Op::Phi(incoming) = &self.insts[p as usize].op else {
                            ok = false;
                            break;
                        };
                        let mut from_a = incoming
                            .iter()
                            .filter(|&&(_, from)| from == a)
                            .map(|&(v, _)| resolve_opt(&repl, v));
                        let Some(first) = from_a.next() else {
                            ok = false;
                            break;
                        };
                        if !from_a.all(|v| v == first) {
                            ok = false;
                            break;
                        }
                        if let V::Inst(id) = first {
                            if phi_marks[id as usize] == phi_gen {
                                ok = false;
                                break;
                            }
                            #[cfg(debug_assertions)]
                            debug_assert!(
                                !self.blocks[b].body.contains(&id),
                                "coalesced block {b} phi references instruction {id} in its own body"
                            );
                        }
                        phi_vals.push((p, first));
                    }
                    if !ok {
                        break;
                    }
                    if !phi_vals.is_empty() && repl.is_empty() {
                        repl.resize(self.insts.len(), None);
                    }
                    for (p, v) in phi_vals {
                        repl[p as usize] = Some(v);
                        any_phi_replaced = true;
                    }
                    let b_body = std::mem::take(&mut self.blocks[b].body);
                    let b_term = self.blocks[b].term.take();
                    self.blocks[b].phis.clear();
                    self.blocks[a].body.extend(b_body);
                    self.blocks[a].term = b_term;
                    reached[b] = false;
                    pred_count[b] = 0;

                    let succs = successors(b_term);
                    for (idx, &s) in succs.iter().enumerate() {
                        if succs[..idx].contains(&s) {
                            continue;
                        }
                        for &q in &self.blocks[s].phis {
                            if let Op::Phi(incoming) = &mut self.insts[q as usize].op {
                                for (_, from) in incoming.iter_mut() {
                                    if *from == b {
                                        *from = a;
                                    }
                                }
                            }
                        }
                    }
                    round = true;
                    any_changed = true;
                }
            }

            // 3. Thread jumps through empty phi-free trampolines (`e: Br(t)` with
            //    phi-free `t != 0`): `CondBr` threading preserves critical-edge
            //    splitters (dedicated exits and preheaders), while `Br` threading
            //    may point multiple predecessors at a phi-free target (repaired by
            //    `single_latches()` before `write()`):
            //    - Fold dead diamonds (`CondBr(_, a, b)` where both arms reach the
            //      same phi-free target `t`) -> `Br(t)`.
            //    - Thread `Br(dst)` -> `Br(t)`.
            //    - Thread a `CondBr` arm only when it holds the unique entry chain
            //      to a single-predecessor `t`.
            let mut thread_next = vec![None; n];
            for e in 1..n {
                if reached[e]
                    && self.blocks[e].phis.is_empty()
                    && self.blocks[e].body.is_empty()
                    && let Some(Term::Br(t)) = self.blocks[e].term
                    && t != 0
                    && t != e
                    && self.blocks[t].phis.is_empty()
                {
                    thread_next[e] = Some(t);
                }
            }
            let mut state = vec![0u8; n];
            state[0] = 2;
            let mut dest: Vec<usize> = (0..n).collect();
            let mut stack: Vec<usize> = Vec::new();
            for start in 1..n {
                if state[start] != 0 || thread_next[start].is_none() {
                    state[start] = 2;
                    continue;
                }
                stack.clear();
                let mut cur = start;
                let final_dest = loop {
                    if state[cur] == 2 {
                        break dest[cur];
                    }
                    if state[cur] == 1 {
                        let cyc_start =
                            stack.iter().position(|&b| b == cur).expect("cycle node on stack");
                        let rep = stack[cyc_start..]
                            .iter()
                            .copied()
                            .min_by_key(|&b| (pred_count[b] <= 1, b))
                            .expect("non-empty cycle");
                        if let Some(old_next) = thread_next[rep].take() {
                            self.blocks[rep].term = Some(Term::Br(rep));
                            pred_count[old_next] -= 1;
                            pred_count[rep] += 1;
                            round = true;
                            any_changed = true;
                        }
                        break rep;
                    }
                    if let Some(nxt) = thread_next[cur] {
                        state[cur] = 1;
                        stack.push(cur);
                        cur = nxt;
                    } else {
                        state[cur] = 2;
                        dest[cur] = cur;
                        break cur;
                    }
                };
                for b in stack.drain(..) {
                    state[b] = 2;
                    dest[b] = final_dest;
                }
            }

            let can_single_thread = |arm: usize, target: usize, pred_count: &[usize]| -> bool {
                if arm == target || !reached[target] || pred_count[target] != 1 {
                    return false;
                }
                let mut cur = arm;
                let mut steps = 0usize;
                while cur != target {
                    if pred_count[cur] != 1 || steps >= n {
                        return false;
                    }
                    let Some(nxt) = thread_next[cur] else {
                        return false;
                    };
                    cur = nxt;
                    steps += 1;
                }
                true
            };

            // Phase 3A: rewrite non-trampoline predecessors first so trampolines keep
            // stable terminators until Phase 3B reaps dead ones.
            for p in 0..n {
                if !reached[p] || thread_next[p].is_some() {
                    continue;
                }
                match self.blocks[p].term {
                    Some(Term::Br(dst)) => {
                        let ta = dest[dst];
                        if ta != dst {
                            self.blocks[p].term = Some(Term::Br(ta));
                            pred_count[dst] -= 1;
                            pred_count[ta] += 1;
                            round = true;
                            any_changed = true;
                        }
                    }
                    Some(Term::CondBr(c, a, b)) => {
                        let (ta, tb) = (dest[a], dest[b]);
                        if ta == tb && self.blocks[ta].phis.is_empty() {
                            self.blocks[p].term = Some(Term::Br(ta));
                            pred_count[a] -= 1;
                            pred_count[b] -= 1;
                            pred_count[ta] += 1;
                            round = true;
                            any_changed = true;
                        } else if ta != tb {
                            let mut na = a;
                            let mut nb = b;
                            let mut term_changed = false;
                            if a != ta && can_single_thread(a, ta, &pred_count) {
                                na = ta;
                                pred_count[a] -= 1;
                                pred_count[ta] += 1;
                                term_changed = true;
                            }
                            if b != tb && can_single_thread(b, tb, &pred_count) {
                                nb = tb;
                                pred_count[b] -= 1;
                                pred_count[tb] += 1;
                                term_changed = true;
                            }
                            if term_changed {
                                self.blocks[p].term = Some(Term::CondBr(c, na, nb));
                                round = true;
                                any_changed = true;
                            }
                        }
                    }
                    _ => {}
                }
            }

            let reap_dead_trampolines = |blocks: &mut [super::Block],
                                         reached: &mut [bool],
                                         pred_count: &mut [usize],
                                         thread_next: &[Option<usize>],
                                         round: &mut bool,
                                         any_changed: &mut bool| {
                let mut dead_q = Vec::new();
                for e in 1..n {
                    if reached[e] && pred_count[e] == 0 && thread_next[e].is_some() {
                        dead_q.push(e);
                    }
                }
                let mut qi = 0;
                while qi < dead_q.len() {
                    let e = dead_q[qi];
                    qi += 1;
                    if !reached[e] {
                        continue;
                    }
                    if let Some(Term::Br(nxt)) = blocks[e].term {
                        reached[e] = false;
                        blocks[e].term = None;
                        pred_count[nxt] -= 1;
                        if reached[nxt] && pred_count[nxt] == 0 && thread_next[nxt].is_some() {
                            dead_q.push(nxt);
                        }
                        *round = true;
                        *any_changed = true;
                    }
                }
            };

            // Phase 3B: reap dead trampolines using live terminators.
            reap_dead_trampolines(
                &mut self.blocks,
                &mut reached,
                &mut pred_count,
                &thread_next,
                &mut round,
                &mut any_changed,
            );

            // Phase 3C: shorten any surviving trampoline chains (critical-edge splitters).
            for e in 1..n {
                if !reached[e] || thread_next[e].is_none() {
                    continue;
                }
                if let Some(Term::Br(dst)) = self.blocks[e].term {
                    let ta = dest[dst];
                    if ta != dst {
                        self.blocks[e].term = Some(Term::Br(ta));
                        pred_count[dst] -= 1;
                        pred_count[ta] += 1;
                        round = true;
                        any_changed = true;
                    }
                }
            }

            // Phase 3D: reap interior trampolines orphaned by Phase 3C.
            reap_dead_trampolines(
                &mut self.blocks,
                &mut reached,
                &mut pred_count,
                &thread_next,
                &mut round,
                &mut any_changed,
            );

            if !round {
                break;
            }
        }

        if any_phi_replaced {
            for b in 0..n {
                if !reached[b] {
                    continue;
                }
                if let Some(Term::CondBr(c, t, f)) = self.blocks[b].term {
                    self.blocks[b].term = Some(Term::CondBr(resolve(&repl, c), t, f));
                }
            }
            let (blocks, insts) = (&self.blocks, &mut self.insts);
            for (b, blk) in blocks.iter().enumerate() {
                if !reached[b] {
                    continue;
                }
                for &i in blk.phis.iter().chain(&blk.body) {
                    map_operands(&mut insts[i as usize].op, |v| resolve(&repl, v));
                }
            }
        }

        any_changed
    }

    /// Whether instruction `i` must stay whatever reads it.
    fn has_effect(&self, effects: &[Effect], i: u32) -> bool {
        match &self.insts[i as usize].op {
            Op::Store(..) | Op::AtomicRmw(..) | Op::CmpXchg(..) => true,
            Op::Call(f, _) => effects[*f as usize] == Effect::Writes,
            _ => false,
        }
    }

    /// Keeps the instructions with an effect, the branch conditions, and what
    /// they read, transitively; empties unreachable blocks and returns
    /// reachability (leaving function/table cleanup to [`Self::optimise`]).
    fn drop_dead_insts(&mut self, effects: &[Effect]) -> Vec<bool> {
        let reached = self.reached();
        let mut live = vec![false; self.insts.len()];
        let mut work: Vec<u32> = Vec::new();
        let mark = |live: &mut [bool], work: &mut Vec<u32>, v: V| {
            if let V::Inst(i) = v
                && !live[i as usize]
            {
                live[i as usize] = true;
                work.push(i);
            }
        };
        for (b, blk) in self.blocks.iter().enumerate() {
            if !reached[b] {
                continue;
            }
            for &i in &blk.body {
                if self.has_effect(effects, i) {
                    mark(&mut live, &mut work, V::Inst(i));
                }
            }
            if let Some(Term::CondBr(c, ..)) = blk.term {
                mark(&mut live, &mut work, c);
            }
        }
        while let Some(i) = work.pop() {
            for_each_operand(&self.insts[i as usize].op, |v| {
                mark(&mut live, &mut work, v)
            });
        }
        for (b, blk) in self.blocks.iter_mut().enumerate() {
            if reached[b] {
                blk.body.retain(|&i| live[i as usize]);
                blk.phis.retain(|&i| live[i as usize]);
            } else {
                blk.body.clear();
                blk.phis.clear();
            }
        }
        reached
    }

    /// See [`Usage`]: over the blocks reached from the entry.
    pub(crate) fn usage(&self) -> Usage {
        let mut u = Usage::default();
        let reached = self.reached();
        let wide = |ty: Ty| self.types[ty.0 as usize] == TypeDef::Int(64);
        let mut call_kind = Vec::with_capacity(self.funcs.len());
        let mut annotate_id = None;
        for (idx, f) in self.funcs.iter().enumerate() {
            let full = f.name.as_str();
            if full == "dx.op.annotateHandle" {
                annotate_id = Some(idx as u32);
            }
            let name = full.strip_prefix("dx.op.").unwrap_or(full);
            let kind = if name.starts_with("wave") || name.starts_with("quad") {
                UsageCall::Wave
            } else if name == "createHandleFromHeap" {
                UsageCall::Heap
            } else if name == "annotateHandle" {
                UsageCall::Annotate
            } else if name == "discard" {
                UsageCall::Discard
            } else if name.starts_with("atomic") && name.ends_with(".i64") {
                UsageCall::Atomic64
            } else if name.starts_with("rawBufferStore")
                || name.starts_with("rawBufferVectorStore")
                || name.starts_with("bufferStore")
                || name.starts_with("textureStore")
                || name.starts_with("atomic")
                || name.starts_with("writeSamplerFeedback")
                || name == "bufferUpdateCounter"
            {
                UsageCall::UavWrite
            } else if name.starts_with("coverage") || name.starts_with("innerCoverage") {
                UsageCall::Coverage
            } else if name.starts_with("textureLoad") || name.starts_with("bufferLoad") {
                UsageCall::TypedLoad
            } else {
                UsageCall::Other
            };
            call_kind.push(kind);
        }
        // The first field of a handle's annotation: its kind, with the UAV
        // bit; the second: the component type and count.
        let annotation = |h: V| -> Option<(i64, i64)> {
            let target = annotate_id?;
            let V::Inst(a) = h else { return None };
            let Op::Call(f, args) = &self.insts[a as usize].op else {
                return None;
            };
            if *f != target {
                return None;
            }
            let V::Const(props) = *args.get(2)? else {
                return None;
            };
            let Const::Aggregate(fields) = &self.consts[props as usize].1 else {
                return None;
            };
            match (
                &self.consts[fields[0] as usize].1,
                &self.consts[fields[1] as usize].1,
            ) {
                (Const::Int(kind), Const::Int(components)) => Some((*kind, *components)),
                _ => None,
            }
        };
        for (_, blk) in self.blocks.iter().enumerate().filter(|(b, _)| reached[*b]) {
            for &i in blk.phis.iter().chain(&blk.body) {
                let inst = &self.insts[i as usize];
                u.int64 |= wide(inst.ty);
                for_each_operand(&inst.op, |v| u.int64 |= wide(self.type_of(v)));
                let Op::Call(f, args) = &inst.op else {
                    continue;
                };
                match call_kind[*f as usize] {
                    UsageCall::Wave => u.wave_ops = true,
                    UsageCall::Heap => match args.get(2).and_then(|&s| self.int_k(s)) {
                        Some((_, 0)) => u.heap_views = true,
                        _ => u.heap_samplers = true,
                    },
                    UsageCall::Annotate => {
                        u.rovs |= annotation(V::Inst(i)).is_some_and(|(kind, _)| kind & 0x2000 != 0);
                    }
                    UsageCall::Atomic64 => {
                        u.atomic64 = true;
                        u.uav_writes = true;
                    }
                    UsageCall::Discard => u.discard = true,
                    UsageCall::UavWrite => u.uav_writes = true,
                    UsageCall::Coverage => u.coverage_in = true,
                    UsageCall::TypedLoad => {
                        u.typed_uav_loads |= args.get(1).and_then(|&h| annotation(h)).is_none_or(
                            |(kind, components)| kind & 0x1000 != 0 && components >> 8 & 0xff > 1,
                        );
                    }
                    UsageCall::Other => {}
                }
            }
        }
        u
    }

    /// A constant table no remaining load reads leaves the module (the
    /// validator refuses an internal declaration nothing uses). Shared
    /// memory stays declared whether it is read or not.
    fn drop_unused_tables(&mut self) {
        let mut used: Vec<bool> = self.globals.iter().map(|g| g.init.is_none()).collect();
        if used.iter().all(|&u| u) {
            return;
        }
        for blk in &self.blocks {
            for &i in blk.phis.iter().chain(&blk.body) {
                for_each_operand(&self.insts[i as usize].op, |v| {
                    if let V::Global(g) = v {
                        used[g as usize] = true;
                    }
                });
            }
        }
        for md in &self.mds {
            if let MdDef::Value(_, V::Global(g)) = md {
                used[*g as usize] = true;
            }
        }
        if used.iter().all(|&u| u) {
            return;
        }
        let mut new = vec![u32::MAX; used.len()];
        for (next, (old, _)) in used.iter().enumerate().filter(|u| *u.1).enumerate() {
            new[old] = next as u32;
        }
        let mut old = 0;
        self.globals.retain(|_| {
            old += 1;
            used[old - 1]
        });
        let renumber = |v: V| match v {
            V::Global(g) if used.get(g as usize).copied() == Some(true) => {
                V::Global(new[g as usize])
            }
            v => v,
        };
        let (blocks, insts) = (&self.blocks, &mut self.insts);
        for blk in blocks {
            for &i in blk.phis.iter().chain(&blk.body) {
                map_operands(&mut insts[i as usize].op, renumber);
            }
        }
        for md in &mut self.mds {
            if let MdDef::Value(_, v) = md {
                *v = renumber(*v);
            }
        }
    }

    /// Declarations no remaining call names leave the module (the validator
    /// refuses an external function nothing uses); the others keep their
    /// order, so `main` stays function 0.
    fn drop_unused_functions(&mut self) {
        let mut used: Vec<bool> = self.funcs.iter().map(|f| f.body).collect();
        for blk in &self.blocks {
            for &i in blk.phis.iter().chain(&blk.body) {
                if let Op::Call(f, _) = self.insts[i as usize].op {
                    used[f as usize] = true;
                }
            }
        }
        for md in &self.mds {
            if let MdDef::Value(_, V::Func(f)) = md {
                used[*f as usize] = true;
            }
        }
        if used.iter().all(|&u| u) {
            return;
        }
        let mut new = vec![u32::MAX; used.len()];
        for (next, (old, _)) in used.iter().enumerate().filter(|u| *u.1).enumerate() {
            new[old] = next as u32;
        }
        let mut old = 0;
        self.funcs.retain(|_| {
            old += 1;
            used[old - 1]
        });
        self.func_ids = self
            .funcs
            .iter()
            .enumerate()
            .map(|(i, f)| (f.name.clone(), i as u32))
            .collect();
        // Only live instructions still in `self.blocks` are read again; dead
        // instructions left in `self.insts` may hold stale function indices
        // after an earlier `drop_dead()` shrank `self.funcs`.
        let (blocks, insts) = (&self.blocks, &mut self.insts);
        for blk in blocks {
            for &i in &blk.body {
                if let Op::Call(f, _) = &mut insts[i as usize].op
                    && let Some(&true) = used.get(*f as usize)
                {
                    *f = new[*f as usize];
                }
            }
        }
        for md in &mut self.mds {
            if let MdDef::Value(_, V::Func(f)) = md {
                *f = new[*f as usize];
            }
        }
    }

    /// Per function: whether it is a `dx.op.binary` integer operation (its
    /// opcode, the first argument, says which: 39 UMax, 40 UMin).
    fn binary_funcs(&self) -> Vec<bool> {
        self.funcs
            .iter()
            .map(|f| f.name.starts_with("dx.op.binary.") && f.attr == Some(Attr::ReadNone))
            .collect()
    }

    /// [`RANGE`]: instruction `i` as the larger or the smaller of two
    /// integers, `(max, signed, a, b)`: `dx.op.binary` IMax 37, IMin 38,
    /// UMax 39, UMin 40, or the select `lower.rs` makes of `v_max_i32`,
    /// `v_min_u32`, `v_med3_i32` and the like (`select(a p b, a, b)`, or
    /// with the arms swapped, the other one). Ties pick either: they are
    /// the same value.
    fn min_max(&self, i: u32, rf: &RangeFuncs) -> Option<(bool, bool, V, V)> {
        match self.insts[i as usize].op {
            Op::Call(f, ref args) if rf.binary[f as usize] && args.len() == 3 => {
                let (max, signed) = match self.int_k(args[0])?.1 {
                    37 => (true, true),
                    38 => (false, true),
                    39 => (true, false),
                    40 => (false, false),
                    _ => return None,
                };
                Some((max, signed, args[1], args[2]))
            }
            Op::Select(V::Inst(c), t, f) => {
                let Op::Cmp(p, a, b) = self.insts[c as usize].op else {
                    return None;
                };
                let greater = match p {
                    pred::IUGT | pred::IUGE | pred::SGT | pred::SGE => true,
                    pred::IULT | pred::IULE | pred::SLT | pred::SLE => false,
                    _ => return None,
                };
                let signed = (pred::SGT..=pred::SLE).contains(&p);
                if (t, f) == (a, b) {
                    Some((greater, signed, a, b))
                } else if (t, f) == (b, a) {
                    Some((!greater, signed, a, b))
                } else {
                    None
                }
            }
            _ => None,
        }
    }

    /// [`RANGE`]: whether `v` is the dword `lower.rs` `shift_at` reads from
    /// the host's table of raw view shifts (`SLOT_SHIFTS`): the extract of
    /// its first component, as an integer or bitcast from a float.
    fn is_view_shift(&self, v: V, rf: &RangeFuncs) -> bool {
        let mut v = v;
        if let V::Inst(c) = v
            && let Op::Cast(Cast::Bitcast, x) = self.insts[c as usize].op
        {
            v = x;
        }
        let V::Inst(e) = v else { return false };
        let Op::Extract(V::Inst(load), 0) = self.insts[e as usize].op else {
            return false;
        };
        self.host_table_read(load, false, Some(SLOT_SHIFTS), &rf.fixed)
    }

    /// [`RANGE`]: the interval of the integer `v` (`spans` by instruction,
    /// `None` where not yet known: every value of its width).
    fn span_of(&self, spans: &[Option<Span>], v: V) -> Option<Span> {
        if let Some((_, k)) = self.int_k(v) {
            return Some((k, k));
        }
        let bits = match v {
            V::Const(c) => self.int_bits(self.consts[c as usize].0)?,
            V::Inst(i) => {
                if let Some(s) = spans[i as usize] {
                    return Some(s);
                }
                self.int_bits(self.insts[i as usize].ty)?
            }
            V::Global(_) | V::Func(_) => return None,
        };
        Some((0, mask(bits)))
    }

    /// [`RANGE`]: the interval of instruction `i`'s integer result from its
    /// operands' (every value of its width where they say nothing). A join
    /// of a value not yet walked (a loop's back edge) is every value.
    fn span(&self, spans: &[Option<Span>], i: u32, rf: &RangeFuncs) -> Option<Span> {
        let inst = &self.insts[i as usize];
        let bits = self.int_bits(inst.ty)?;
        let all = mask(bits);
        let full = (0, all);
        let s = |v: V| self.span_of(spans, v).unwrap_or(full);
        // Every bit at or below the highest of `x`.
        let smear = |x: u64| if x == 0 { 0 } else { u64::MAX >> x.leading_zeros() };
        let width = u64::from(bits);
        if let Some((max, signed, a, b)) = self.min_max(i, rf) {
            let ((la, ha), (lb, hb)) = (s(a), s(b));
            let half = all >> 1;
            let r = match (max, signed && (ha > half || hb > half)) {
                // Unsigned, or signed where neither may be negative.
                (true, false) => (la.max(lb), ha.max(hb)),
                (false, false) => (la.min(lb), ha.min(hb)),
                // A signed max with one side never negative is never
                // negative: at least that side, at most its top or the
                // other side's top below the sign.
                (true, true) if hb <= half => (lb, hb.max(ha.min(half))),
                (true, true) if ha <= half => (la, ha.max(hb.min(half))),
                _ => full,
            };
            return Some(r);
        }
        // The host writes each dword of its table of raw view shifts as
        // `start % 16` of the view (`larp-gpu` `descriptor::host`
        // `raw_window`: 0, 4, 8 or 12), 0, or, for a slot that shows a
        // ray-tracing structure, `SHIFT_STRUCTURE` (`host.rs` `make_from`,
        // `rt::show`): every value at most the larger of 12 and that.
        if self.is_view_shift(V::Inst(i), rf) {
            return Some((0, all.min(u64::from(SHIFT_STRUCTURE.max(12)))));
        }
        let r = match inst.op {
            Op::Bin(op, a, b) => {
                let ((la, ha), (lb, hb)) = (s(a), s(b));
                match op {
                    Bin::And => (0, ha.min(hb)),
                    Bin::Or => (la.max(lb), smear(ha | hb)),
                    Bin::Xor => (0, smear(ha | hb)),
                    Bin::Add => match ha.checked_add(hb) {
                        Some(h) if h <= all => (la + lb, h),
                        _ => full,
                    },
                    Bin::Sub if la >= hb => (la - hb, ha - lb),
                    Bin::Mul => match ha.checked_mul(hb) {
                        Some(h) if h <= all => (la * lb, h),
                        _ => full,
                    },
                    Bin::UDiv if lb > 0 => (la / hb, ha / lb),
                    Bin::URem if lb > 0 => (0, ha.min(hb - 1)),
                    Bin::LShr if hb < width => (la >> hb, ha >> lb),
                    // A number with its sign bit clear shifts as an unsigned one.
                    Bin::AShr if hb < width && ha <= all >> 1 => (la >> hb, ha >> lb),
                    Bin::Shl if hb < width && (ha << hb) >> hb == ha && ha << hb <= all => {
                        (la << lb, ha << hb)
                    }
                    _ => full,
                }
            }
            Op::Cast(op, x) => {
                let from = match x {
                    V::Inst(_) | V::Const(_) => self.span_of(spans, x),
                    _ => None,
                };
                let from_bits = self.int_bits(self.type_of(x));
                match (op, from, from_bits) {
                    (Cast::ZExt, Some(r), _) => r,
                    (Cast::Trunc, Some(r), _) if r.1 <= all => r,
                    (Cast::SExt, Some(r), Some(fb)) if r.1 <= mask(fb) >> 1 => r,
                    _ => full,
                }
            }
            Op::Select(_, t, f) => {
                let ((lt, ht), (lf, hf)) = (s(t), s(f));
                (lt.min(lf), ht.max(hf))
            }
            Op::Phi(ref incoming) => {
                let mut r: Option<Span> = None;
                for &(v, _) in incoming {
                    if v == V::Inst(i) {
                        continue;
                    }
                    let (l, h) = s(v);
                    r = Some(r.map_or((l, h), |(rl, rh)| (rl.min(l), rh.max(h))));
                }
                r.unwrap_or(full)
            }
            Op::Call(f, ref args) => {
                if Some(f) == rf.thread_id_in_group
                    && args.len() == 2
                    && self.int_k(args[0]) == Some((32, 95))
                    && let (Some(t), Some((_, d))) = (self.host_threads, self.int_k(args[1]))
                    && d < 3
                {
                    (0, u64::from(t[d as usize].saturating_sub(1)).min(all))
                } else if Some(f) == rf.flat_thread_id
                    && !args.is_empty()
                    && self.int_k(args[0]) == Some((32, 96))
                    && let Some([x, y, z]) = self.host_threads
                {
                    let total = u64::from(x) * u64::from(y) * u64::from(z);
                    (0, total.saturating_sub(1).min(all))
                } else if Some(f) == rf.wave_lane
                    && !args.is_empty()
                    && self.int_k(args[0]) == Some((32, 112))
                {
                    let w = u64::from(self.wave_size.unwrap_or(64));
                    (0, w.saturating_sub(1).min(all))
                } else if Some(f) == rf.unary_bits
                    && args.len() == 2
                    && self.int_k(args[0]) == Some((32, 31))
                {
                    // countbits returns 0..=32.
                    (0, 32u64.min(all))
                } else {
                    full
                }
            }
            _ => full,
        };
        debug_assert!(r.0 <= r.1 && r.1 <= all);
        Some(r)
    }

    /// [`RANGE`]: the value instruction `i` is known to have from its
    /// operands' intervals, if any.
    fn span_fold(&mut self, spans: &[Option<Span>], i: u32, rf: &RangeFuncs) -> Option<V> {
        if let Some((max, signed, a, b)) = self.min_max(i, rf) {
            let (la, ha) = self.span_of(spans, a)?;
            let (lb, hb) = self.span_of(spans, b)?;
            // Signed, both must be non-negative: they then order as unsigned.
            let all = mask(self.int_bits(self.type_of(a))?);
            let half = all >> 1;
            if signed && (ha > half || hb > half) {
                return None;
            }
            // A sum that cannot wrap is not below either term: the larger
            // of it and a term is the sum, the smaller the term (the wrap
            // guard [`Self::wrap_guards_to_max`] leaves, of any offset).
            if !signed {
                let over = |sum: V, term: V| {
                    let V::Inst(s) = sum else { return false };
                    let Op::Bin(Bin::Add, x, y) = self.insts[s as usize].op else {
                        return false;
                    };
                    (term == x || term == y)
                        && matches!(
                            (self.span_of(spans, x), self.span_of(spans, y)),
                            (Some((_, hx)), Some((_, hy))) if hx.checked_add(hy).is_some_and(|h| h <= all)
                        )
                };
                if over(a, b) {
                    return Some(if max { a } else { b });
                }
                if over(b, a) {
                    return Some(if max { b } else { a });
                }
            }
            return match max {
                // Min: the operand no greater than every value of the other
                // (a clamp the operand already lies within).
                false if ha <= lb => Some(a),
                false if hb <= la => Some(b),
                // Max: the one no less.
                true if la >= hb => Some(a),
                true if lb >= ha => Some(b),
                _ => None,
            };
        }
        match self.insts[i as usize].op {
            Op::Cmp(p, a, b) if (pred::EQ..=pred::SLE).contains(&p) => {
                let bits = self.int_bits(self.type_of(a))?;
                let all = mask(bits);
                // A sum that cannot wrap is not below either term.
                let sum_over = |m: &Self, sum: V, term: V| -> bool {
                    let V::Inst(s) = sum else { return false };
                    let Op::Bin(Bin::Add, x, y) = m.insts[s as usize].op else {
                        return false;
                    };
                    if term != x && term != y {
                        return false;
                    }
                    let (Some((_, hx)), Some((_, hy))) = (m.span_of(spans, x), m.span_of(spans, y))
                    else {
                        return false;
                    };
                    hx.checked_add(hy).is_some_and(|h| h <= all)
                };
                let structural = match p {
                    pred::IULT if sum_over(self, a, b) => Some(false),
                    pred::IUGE if sum_over(self, a, b) => Some(true),
                    pred::IUGT if sum_over(self, b, a) => Some(false),
                    pred::IULE if sum_over(self, b, a) => Some(true),
                    _ => None,
                };
                let holds = match structural {
                    Some(h) => h,
                    None => {
                        let sa = self.span_of(spans, a)?;
                        let sb = self.span_of(spans, b)?;
                        span_cmp(p, sa, sb, all)?
                    }
                };
                Some(self.bool(holds))
            }
            Op::Select(c, t, f) => {
                let (_, c) = self.int_k(c)?;
                Some(if c != 0 { t } else { f })
            }
            _ => None,
        }
    }

    fn range_funcs(&self) -> RangeFuncs {
        let mut thread_id_in_group = None;
        let mut flat_thread_id = None;
        let mut wave_lane = None;
        let mut unary_bits = None;
        for (idx, f) in self.funcs.iter().enumerate() {
            match f.name.as_str() {
                "dx.op.threadIdInGroup.i32" => thread_id_in_group = Some(idx as u32),
                "dx.op.flattenedThreadIdInGroup.i32" => flat_thread_id = Some(idx as u32),
                "dx.op.waveGetLaneIndex" => wave_lane = Some(idx as u32),
                "dx.op.unaryBits.i32" => unary_bits = Some(idx as u32),
                _ => {}
            }
        }
        RangeFuncs {
            binary: self.binary_funcs(),
            thread_id_in_group,
            flat_thread_id,
            wave_lane,
            unary_bits,
            fixed: self.fixed_funcs(),
        }
    }

    /// [`RANGE`]: refine a variable's span from a dominating branch comparison
    /// `lhs p rhs` holding (`p` already negated on the false branch).
    fn refine_branch_span(
        &self,
        spans: &[Option<Span>],
        cond: V,
        holds: bool,
    ) -> Option<(u32, Span)> {
        let V::Inst(ci) = cond else { return None };
        let Op::Cmp(raw_p, lhs, rhs) = self.insts[ci as usize].op else {
            return None;
        };
        if !(pred::EQ..=pred::SLE).contains(&raw_p) {
            return None;
        }
        let p = if holds { raw_p } else { opposite(raw_p) };
        let (v, p, k) = match (self.int_k(lhs), self.int_k(rhs)) {
            (None, Some((bits, k))) => (lhs, p, (bits, k)),
            (Some((bits, k)), None) => {
                let flipped = match p {
                    pred::IULT => pred::IUGT,
                    pred::IULE => pred::IUGE,
                    pred::IUGT => pred::IULT,
                    pred::IUGE => pred::IULE,
                    pred::SLT => pred::SGT,
                    pred::SLE => pred::SGE,
                    pred::SGT => pred::SLT,
                    pred::SGE => pred::SLE,
                    other => other,
                };
                (rhs, flipped, (bits, k))
            }
            _ => return None,
        };
        let V::Inst(vi) = v else { return None };
        let (bits, k) = k;
        let all = mask(bits);
        let half = all >> 1;
        let (lo, hi) = self.span_of(spans, v)?;
        let (nlo, nhi) = match p {
            pred::EQ => (lo.max(k), hi.min(k)),
            pred::NE => {
                if k == lo {
                    (lo.saturating_add(1), hi)
                } else if k == hi && hi > 0 {
                    (lo, hi - 1)
                } else {
                    return None;
                }
            }
            pred::IULT => (lo, hi.min(k.checked_sub(1)?)),
            pred::IULE => (lo, hi.min(k)),
            pred::IUGT => (lo.max(k.checked_add(1)?), hi),
            pred::IUGE => (lo.max(k), hi),
            // Signed comparisons tighten safely when both operand and constant are non-negative.
            pred::SLT if hi <= half && k <= half => (lo, hi.min(k.checked_sub(1)?)),
            pred::SLE if hi <= half && k <= half => (lo, hi.min(k)),
            pred::SGT if k <= half => (lo.max(k.checked_add(1)?), hi.min(half)),
            pred::SGE if k <= half => (lo.max(k), hi.min(half)),
            _ => return None,
        };
        if nlo <= nhi && (nlo, nhi) != (lo, hi) {
            Some((vi, (nlo, nhi)))
        } else {
            None
        }
    }

    /// [`RANGE`]: per-block DFS step for [`Self::fold_ranges`], applying
    /// single-predecessor branch refinements to the dominated subtree.
    #[allow(clippy::too_many_arguments)]
    fn fold_ranges_block(
        &mut self,
        b: usize,
        tree: &Tree,
        rf: &RangeFuncs,
        spans: &mut [Option<Span>],
        repl: &mut [Option<V>],
        changed: &mut bool,
    ) {
        for k in 0..self.blocks[b].phis.len() {
            let p = self.blocks[b].phis[k];
            map_operands(&mut self.insts[p as usize].op, |v| resolve(repl, v));
            spans[p as usize] = self.span(spans, p, rf);
        }
        let body = std::mem::take(&mut self.blocks[b].body);
        let mut kept = Vec::with_capacity(body.len());
        for i in body {
            map_operands(&mut self.insts[i as usize].op, |v| resolve(repl, v));
            if let Some(v) = self.span_fold(spans, i, rf) {
                repl[i as usize] = Some(v);
                *changed = true;
                continue;
            }
            spans[i as usize] = self.span(spans, i, rf);
            kept.push(i);
        }
        self.blocks[b].body = kept;
        if let Some(Term::CondBr(c, t, f)) = self.blocks[b].term {
            self.blocks[b].term = Some(Term::CondBr(resolve(repl, c), t, f));
        }
        let branch = match self.blocks[b].term {
            Some(Term::CondBr(c, t, f)) if t != f => Some((c, t, f)),
            _ => None,
        };
        for &child in &tree.children[b] {
            let refined = if let Some((c, t, f)) = branch
                && tree.preds[child].len() == 1
                && tree.preds[child][0] == b
                && (child == t || child == f)
            {
                self.refine_branch_span(spans, c, child == t)
            } else {
                None
            };
            let saved = refined.map(|(vi, s)| {
                let prev = spans[vi as usize];
                spans[vi as usize] = Some(s);
                (vi, prev)
            });
            self.fold_ranges_block(child, tree, rf, spans, repl, changed);
            if let Some((vi, prev)) = saved {
                spans[vi as usize] = prev;
            }
        }
    }

    /// [`RANGE`]: one walk over the blocks, each after those that dominate
    /// it, noting each integer's interval and folding what the intervals
    /// decide. Returns whether anything changed.
    fn fold_ranges(&mut self) -> bool {
        if self.blocks.is_empty() {
            return false;
        }
        let guards = self.wrap_guards_to_max();
        let tree = self.dominator_tree();
        let rf = self.range_funcs();
        let n = self.insts.len();
        let mut spans: Vec<Option<Span>> = vec![None; n];
        let mut repl: Vec<Option<V>> = vec![None; n];
        let mut changed = false;
        self.fold_ranges_block(0, &tree, &rf, &mut spans, &mut repl, &mut changed);
        if !changed {
            return guards;
        }
        // Joins read values from blocks walked after them.
        let (blocks, insts) = (&self.blocks, &mut self.insts);
        for blk in blocks {
            for &i in blk.phis.iter().chain(&blk.body) {
                map_operands(&mut insts[i as usize].op, |v| resolve(&repl, v));
            }
        }
        true
    }

    /// [`RANGE`]: `lower.rs` `shifted`'s wrap guard, `select(x + y <u y, x,
    /// x + y)` (32-bit; compared with either term, either way round), as
    /// `umax(x + y, x)` (`dx.op.binary` UMax 39) in place: one instruction
    /// for two, for every input. A sum that wraps is below both its terms
    /// (`x + y - 2^32 < x`, as `y < 2^32`) and one that does not is below
    /// neither, so the compare holds exactly where the sum wrapped, and the
    /// larger of the sum and `x` is then `x` and otherwise the sum. Where
    /// the shift is a table view's offset in the heap (`lower.rs`
    /// `listed_shift`), no interval bounds it and the guard stays: this is
    /// the form it stays in. Where the sum cannot wrap, [`Self::span_fold`]
    /// then takes the sum alone. Needs `dx.op.binary.i32` declared already
    /// (the clamp of every raw buffer offset, `shader.rs` `op`). Returns
    /// whether a guard changed.
    fn wrap_guards_to_max(&mut self) -> bool {
        let Some(umax) = self
            .funcs
            .iter()
            .position(|f| f.name == "dx.op.binary.i32" && f.attr == Some(Attr::ReadNone))
        else {
            return false;
        };
        let mut found = Vec::new();
        for blk in &self.blocks {
            for &i in &blk.body {
                let inst = &self.insts[i as usize];
                let Op::Select(V::Inst(c), t, f) = inst.op else { continue };
                if self.int_bits(inst.ty) != Some(32) {
                    continue;
                }
                let Op::Cmp(p, l, r) = self.insts[c as usize].op else { continue };
                // (the sum, the term it is compared with, whether the
                // compare holds where the sum wrapped)
                let (sum, term, on_wrap) = match p {
                    pred::IULT => (l, r, true),
                    pred::IUGT => (r, l, true),
                    pred::IUGE => (l, r, false),
                    pred::IULE => (r, l, false),
                    _ => continue,
                };
                let V::Inst(s) = sum else { continue };
                let Op::Bin(Bin::Add, x, y) = self.insts[s as usize].op else { continue };
                let (wrapped, kept) = if on_wrap { (t, f) } else { (f, t) };
                if (term == x || term == y) && kept == sum && (wrapped == x || wrapped == y) {
                    found.push((i, sum, wrapped));
                }
            }
        }
        if found.is_empty() {
            return false;
        }
        let op = self.i32(39);
        for (i, sum, wrapped) in found {
            self.insts[i as usize].op = Op::Call(umax as u32, vec![op, sum, wrapped]);
        }
        true
    }

    /// [`HOIST`]: whether `i` may run in a loop's preheader in place of its
    /// block once its operands do: arithmetic defined for every input (no
    /// division or remainder, shifts only by a constant below the width),
    /// casts, and the pure calls that make a host table's handle or clamp
    /// its index (`dx.op.binary`), or make a heap handle (its index is
    /// clamped into the heap, `shader.rs` `heap_handle`, and a handle made
    /// and not used reads nothing).
    fn hoistable_op(&self, i: u32) -> bool {
        match &self.insts[i as usize].op {
            Op::Bin(Bin::UDiv | Bin::SDiv | Bin::URem, ..) => false,
            Op::Bin(Bin::Shl | Bin::LShr | Bin::AShr, _, s) => {
                let TypeDef::Int(bits) = self.types[self.insts[i as usize].ty.0 as usize] else {
                    return false;
                };
                self.int_k(*s).is_some_and(|(_, k)| k < u64::from(bits))
            }
            Op::Bin(..) | Op::Cast(..) => true,
            Op::Call(f, _) => {
                let func = &self.funcs[*f as usize];
                let name = func.name.strip_prefix("dx.op.").unwrap_or(&func.name);
                func.attr == Some(Attr::ReadNone)
                    && (name.starts_with("binary.")
                        || name == "annotateHandle"
                        || name == "createHandleFromBinding"
                        || name == "createHandleFromHeap")
            }
            _ => false,
        }
    }

    /// [`HOIST`]: moves the reads of the host's tables whose place no
    /// iteration changes to their loop's preheader, innermost loops first
    /// (a read moved out of an inner loop may then leave the outer one).
    /// In loops of at most [`HOIST_HANDLE_MAX_BLOCKS`] blocks, also the heap
    /// handles (`annotateHandle` of `createHandleFromHeap`) of blocks every
    /// iteration runs whose index no iteration changes, where there are at
    /// most [`HOIST_HANDLE_MAX`] of them: a handle live across a small loop
    /// in place of one made each iteration, and never more, so a large
    /// shader's registers stay as they were.
    ///
    /// With `reads`, in a program that stores to no buffer (as [`FIXED`]:
    /// no buffer read's place then changes while it runs), also the title's
    /// own buffer reads of blocks every iteration runs whose place no
    /// iteration changes, through a handle made before the loop that is a
    /// binding's or one the program reads through on every way to the loop
    /// (so the moved read, run once more where the loop is left before its
    /// block, reads through a view the program reads anyway; a buffer read
    /// out of its view's bounds gives 0 and has no effect). Those of fewest
    /// used dwords first, while the dwords used of all moved come to at most
    /// [`HOIST_READ_MAX_DWORDS`]. Returns whether anything moved.
    fn hoist(&mut self, reads: bool) -> bool {
        if self.blocks.is_empty() {
            return false;
        }
        let ff = self.fixed_funcs();
        let tables = ff.binding.is_some() && ff.buf_load.iter().any(|&l| l);
        let has_cbv = ff.cbv_load.iter().any(|&l| l);
        let heap = self.funcs.iter().position(|f| f.name == "dx.op.createHandleFromHeap");
        let general = reads && ff.buf_load.iter().any(|&l| l) && !self.stores_to_buffers();
        if !tables && !has_cbv && heap.is_none() && !general {
            return false;
        }
        let is_cbv_read = |m: &Self, i: u32| -> bool {
            matches!(m.insts[i as usize].op, Op::Call(f, _) if ff.cbv_load[f as usize])
        };
        let heap_handle = |m: &Self, i: u32| -> bool {
            let Op::Call(f, args) = &m.insts[i as usize].op else {
                return false;
            };
            Some(*f) == ff.annotate
                && matches!(args.get(1), Some(&V::Inst(h))
                    if matches!(m.insts[h as usize].op, Op::Call(g, _) if Some(g as usize) == heap))
        };
        let tree = self.dominator_tree();
        let n = self.blocks.len();
        // Dominance by the tree's preorder intervals.
        let (mut pre, mut post) = (vec![usize::MAX; n], vec![0usize; n]);
        let mut clock = 0;
        let mut stack = vec![(0usize, false)];
        while let Some((b, done)) = stack.pop() {
            if done {
                post[b] = clock;
                continue;
            }
            pre[b] = clock;
            clock += 1;
            stack.push((b, true));
            for &c in tree.children[b].iter().rev() {
                stack.push((c, false));
            }
        }
        let dominates = |a: usize, b: usize| pre[a] <= pre[b] && post[b] <= post[a];
        // Natural loops, one per header: its latches (`l -> h` with `h`
        // dominating `l`) and the blocks that reach a latch without `h`.
        struct Loop {
            header: usize,
            latches: Vec<usize>,
            body: Vec<bool>,
            size: usize,
        }
        let mut loops = Vec::new();
        for &h in &tree.order {
            let mut latches: Vec<usize> =
                tree.preds[h].iter().copied().filter(|&l| dominates(h, l)).collect();
            if latches.is_empty() {
                continue;
            }
            latches.dedup();
            let mut body = vec![false; n];
            body[h] = true;
            let mut size = 1;
            let mut work = latches.clone();
            while let Some(b) = work.pop() {
                if body[b] {
                    continue;
                }
                body[b] = true;
                size += 1;
                work.extend(tree.preds[b].iter().copied());
            }
            loops.push(Loop {
                header: h,
                latches,
                body,
                size,
            });
        }
        if loops.is_empty() {
            return false;
        }
        loops.sort_by_key(|l| l.size);
        let large = tree.order.len() > CHEAP_REUSE_BLOCK_THRESHOLD;
        let mut block_of = vec![usize::MAX; self.insts.len()];
        for &b in &tree.order {
            for &i in self.blocks[b].phis.iter().chain(&self.blocks[b].body) {
                block_of[i as usize] = b;
            }
        }
        // For the title's reads: per handle, the blocks that read through
        // it; per value, the dwords of it the program uses (bit `k`: an
        // extract of field `k`; bit 7: any other use, as all four).
        let mut read_blocks: FxHashMap<u32, Vec<usize>> = FxHashMap::default();
        let mut used = Vec::new();
        if general {
            used = vec![0u8; self.insts.len()];
            for &b in &tree.order {
                for &i in self.blocks[b].phis.iter().chain(&self.blocks[b].body) {
                    let op = &self.insts[i as usize].op;
                    if let Op::Call(f, args) = op
                        && ff.buf_load[*f as usize]
                        && let Some(&V::Inst(h)) = args.get(1)
                    {
                        read_blocks.entry(h).or_default().push(b);
                    }
                    if let Op::Extract(V::Inst(o), k) = *op {
                        used[o as usize] |= if k < 7 { 1 << k } else { 0x80 };
                    } else {
                        for_each_operand(op, |v| {
                            if let V::Inst(o) = v {
                                used[o as usize] |= 0x80;
                            }
                        });
                    }
                }
            }
        }
        let dwords = |u: u8| if u & 0x80 != 0 { 4 } else { u.count_ones() };
        // A handle made from a binding, or read through in a block that
        // dominates `pre_b`.
        let read_before = |m: &Self, h: u32, pre_b: usize| -> bool {
            let bound = matches!(&m.insts[h as usize].op, Op::Call(f, args)
                if Some(*f) == ff.annotate
                    && matches!(args.get(1), Some(&V::Inst(c))
                        if matches!(m.insts[c as usize].op, Op::Call(g, _) if Some(g) == ff.binding)));
            bound || read_blocks.get(&h).is_some_and(|bs| bs.iter().any(|&b| dominates(b, pre_b)))
        };
        let mut changed = false;
        for lp in &loops {
            // The preheader: the one way in from outside, by a plain branch.
            let mut outside = tree.preds[lp.header].iter().copied().filter(|&p| !lp.body[p]);
            let Some(pre_b) = outside.next() else {
                continue;
            };
            if outside.any(|p| p != pre_b)
                || !matches!(self.blocks[pre_b].term, Some(Term::Br(t)) if t == lp.header)
            {
                continue;
            }
            let mut state: FxHashMap<u32, bool> = FxHashMap::default();
            let mut moved: Vec<u32> = Vec::new();
            for &b in &tree.order {
                let every_iter = lp.latches.iter().all(|&l| dominates(b, l));
                if !lp.body[b] || (large && !every_iter) {
                    continue;
                }
                for &i in &self.blocks[b].body {
                    let cbv = every_iter && is_cbv_read(self, i);
                    if !self.fixed_read(i, false, &ff) && !cbv {
                        continue;
                    }
                    let mark = moved.len();
                    if !self.hoist_chain(
                        i,
                        &lp.body,
                        &block_of,
                        &ff,
                        &mut state,
                        &mut moved,
                        0,
                        cbv,
                    ) {
                        // Operands of a read that stays stay with it.
                        for o in moved.drain(mark..) {
                            state.remove(&o);
                        }
                    }
                }
            }
            // The title's reads, per place (the reads of one place in the
            // loop, in its branches too, are one read once one is made
            // before it: [`FIXED`] gives the others its result). A place
            // moves where it saves a read each iteration: it is read in a
            // block every iteration runs, or in more than one block. Most
            // reads saved per used dword first, within the budget.
            if general {
                let mut keys: FxHashMap<u32, Option<u64>> = FxHashMap::default();
                // Per place: reads, whether one runs every iteration, the
                // dwords used, the read to move.
                let mut places: FxHashMap<u64, (u32, bool, u8, u32)> = FxHashMap::default();
                let mut firsts = Vec::new();
                for &b in &tree.order {
                    if !lp.body[b] {
                        continue;
                    }
                    let every_iteration = lp.latches.iter().all(|&l| dominates(b, l));
                    for &i in &self.blocks[b].body {
                        if state.get(&i) == Some(&true)
                            || !self.fixed_read(i, true, &ff)
                            || self.fixed_read(i, false, &ff)
                        {
                            continue;
                        }
                        let Op::Call(_, args) = &self.insts[i as usize].op else {
                            continue;
                        };
                        let Some(&V::Inst(h)) = args.get(1) else {
                            continue;
                        };
                        if block_of[h as usize] == usize::MAX
                            || lp.body[block_of[h as usize]]
                            || !read_before(self, h, pre_b)
                        {
                            continue;
                        }
                        let Some(key) = self.place_key(i, &lp.body, &block_of, &mut keys, 0)
                        else {
                            continue;
                        };
                        let p = places.entry(key).or_insert_with(|| {
                            firsts.push(key);
                            (0, false, 0, i)
                        });
                        p.0 += 1;
                        p.2 |= used[i as usize];
                        if every_iteration && !p.1 {
                            p.1 = true;
                            p.3 = i;
                        }
                    }
                }
                let mut wanted: Vec<(u32, u32, u32)> = firsts
                    .iter()
                    .filter_map(|k| {
                        let &(reads, every_iteration, mask, i) = &places[k];
                        let (saved, n) = (reads + u32::from(every_iteration), dwords(mask));
                        (saved >= 2 && n > 0).then_some((saved, n, i))
                    })
                    .collect();
                // Most saved per dword: `a/b > c/d` as `a·d > c·b`.
                wanted.sort_by(|a, b| (b.0 * a.1).cmp(&(a.0 * b.1)).then(a.1.cmp(&b.1)));
                let mut spent = 0;
                for (_, n, i) in wanted {
                    if spent + n > HOIST_READ_MAX_DWORDS {
                        continue;
                    }
                    let mark = moved.len();
                    if self.hoist_chain(i, &lp.body, &block_of, &ff, &mut state, &mut moved, 0, true)
                    {
                        spent += n;
                    } else {
                        for o in moved.drain(mark..) {
                            state.remove(&o);
                        }
                    }
                }
            }
            // Heap handles of a small loop, made every iteration: all of
            // them or none (more than the cap would be more registers live
            // across the loop; a later round must not move the rest).
            if heap.is_some() && lp.size <= HOIST_HANDLE_MAX_BLOCKS {
                let (mut try_state, mut try_moved) = (state.clone(), Vec::new());
                let mut handles = 0;
                for &b in &tree.order {
                    if !lp.body[b] || !lp.latches.iter().all(|&l| dominates(b, l)) {
                        continue;
                    }
                    for &i in &self.blocks[b].body {
                        if !heap_handle(self, i) {
                            continue;
                        }
                        let mark = try_moved.len();
                        let ok = self.hoist_chain(
                            i,
                            &lp.body,
                            &block_of,
                            &ff,
                            &mut try_state,
                            &mut try_moved,
                            0,
                            false,
                        );
                        if !ok {
                            for o in try_moved.drain(mark..) {
                                try_state.remove(&o);
                            }
                        } else if try_moved.len() > mark {
                            handles += 1;
                        }
                    }
                }
                if handles <= HOIST_HANDLE_MAX {
                    moved.append(&mut try_moved);
                }
            }
            if moved.is_empty() {
                continue;
            }
            for &i in &moved {
                block_of[i as usize] = pre_b;
            }
            for &b in &tree.order {
                if lp.body[b] {
                    self.blocks[b].body.retain(|&i| block_of[i as usize] == b);
                }
            }
            self.blocks[pre_b].body.extend_from_slice(&moved);
            changed = true;
        }
        changed
    }

    /// [`HOIST`]: a hash of what the loop-invariant instruction `i` of loop
    /// `body` computes: its operation over the values made before the loop
    /// and over those its operands in the loop compute, so the same read of
    /// one place in two blocks has one key. `None` where an operand in the
    /// loop is not a [`Self::hoistable_op`] (a join, a read). Only which
    /// reads [`Self::hoist`] picks depends on it: two places of one key are
    /// one read only where [`REUSE`] and [`FIXED`] find them the same.
    fn place_key(
        &self,
        i: u32,
        body: &[bool],
        block_of: &[usize],
        memo: &mut FxHashMap<u32, Option<u64>>,
        depth: u32,
    ) -> Option<u64> {
        if let Some(&k) = memo.get(&i) {
            return k;
        }
        memo.insert(i, None);
        let inst = &self.insts[i as usize];
        let mut h = FxHasher::default();
        h.add(u64::from(inst.ty.0));
        let head = match &inst.op {
            Op::Bin(op, ..) => Some(u64::from(*op as u8)),
            Op::Cast(op, _) => Some(0x100 | u64::from(*op as u8)),
            Op::Call(f, _) => Some(0x200 | u64::from(*f)),
            _ => None,
        };
        let key = (depth < 32 && head.is_some() && (depth == 0 || self.hoistable_op(i)))
            .then(|| {
                h.add(head?);
                let mut operands = Vec::new();
                for_each_operand(&inst.op, |v| operands.push(v));
                for v in operands {
                    match v {
                        V::Inst(o) if block_of[o as usize] == usize::MAX => return None,
                        V::Inst(o) if body[block_of[o as usize]] => {
                            h.add(1);
                            h.add(self.place_key(o, body, block_of, memo, depth + 1)?);
                        }
                        v => {
                            h.add(2);
                            v.hash(&mut h);
                        }
                    }
                }
                Some(h.finish())
            })
            .flatten();
        memo.insert(i, key);
        key
    }

    /// [`HOIST`]: whether instruction `i` can be had in the preheader of
    /// the loop `body`: defined outside the loop (it then dominates the
    /// preheader, as it dominates its uses in the loop), or a read of the
    /// host's tables or a [`Self::hoistable_op`] whose operands can. What
    /// moves is pushed onto `moved`, operands first. `state`: per
    /// instruction seen, whether it moves (false while it is being seen).
    /// `read`: `i` itself is a read [`Self::hoist`] has found may move (none
    /// of its operands is taken as one).
    #[allow(clippy::too_many_arguments)]
    fn hoist_chain(
        &self,
        i: u32,
        body: &[bool],
        block_of: &[usize],
        ff: &FixedFuncs,
        state: &mut FxHashMap<u32, bool>,
        moved: &mut Vec<u32>,
        depth: u32,
        read: bool,
    ) -> bool {
        let b = block_of[i as usize];
        if b == usize::MAX {
            return false;
        }
        if !body[b] {
            return true;
        }
        if let Some(&ok) = state.get(&i) {
            return ok;
        }
        state.insert(i, false);
        let ok = depth < 32
            && (read || self.hoistable_op(i) || self.fixed_read(i, false, ff))
            && {
                let mut operands = Vec::new();
                for_each_operand(&self.insts[i as usize].op, |v| operands.push(v));
                operands.into_iter().all(|v| match v {
                    V::Inst(o) => {
                        self.hoist_chain(o, body, block_of, ff, state, moved, depth + 1, false)
                    }
                    _ => true,
                })
            };
        state.insert(i, ok);
        if ok {
            moved.push(i);
        }
        ok
    }

    /// [`RAYQ`]: inline ray queries (`dx.op.allocateRayQuery`) of the same
    /// constant flags whose lives never meet share one allocation. A query
    /// lives from its allocation to its last use (`rayQuery_*` calls, the
    /// handle their first operand); two interfere where one is live at the
    /// other's allocation (strict SSA: lives that meet always do so there).
    /// Queries are coloured greedily, in dominator-tree order, per flags;
    /// each colour of two or more is one allocation, the first member's,
    /// made at the start of the entry block (it dominates every use of
    /// every member) and given to the others' uses in place of theirs.
    /// `TraceRayInline` starts each query afresh, so a query that only runs
    /// where none other of its colour is live sees what its own did.
    /// Nothing runs where a handle is used other than as a `rayQuery_*`
    /// operand (none is, as `lower.rs` makes them). An allocation alone in
    /// its colour, or that nothing uses, stays where it is.
    fn coalesce_ray_queries(&mut self) -> bool {
        let Some(alloc) = self.funcs.iter().position(|f| f.name == "dx.op.allocateRayQuery") else {
            return false;
        };
        if self.blocks.is_empty() {
            return false;
        }
        let query_op: Vec<bool> =
            self.funcs.iter().map(|f| f.name.starts_with("dx.op.rayQuery_")).collect();
        let tree = self.dominator_tree();
        let n = self.blocks.len();
        // The allocations, by instruction: (block, place, flags).
        let mut at: FxHashMap<u32, (usize, usize, u64)> = FxHashMap::default();
        let mut order = Vec::new();
        for &b in &tree.order {
            for (p, &i) in self.blocks[b].body.iter().enumerate() {
                if let Op::Call(f, args) = &self.insts[i as usize].op
                    && *f as usize == alloc
                {
                    let Some((_, flags)) = args.get(1).and_then(|&v| self.int_k(v)) else {
                        return false;
                    };
                    at.insert(i, (b, p, flags));
                    order.push(i);
                }
            }
        }
        if order.len() < 2 {
            return false;
        }
        // Their uses: (block, place). Any other use and nothing changes.
        let mut uses: FxHashMap<u32, Vec<(usize, usize)>> = FxHashMap::default();
        for b in 0..n {
            let blk = &self.blocks[b];
            if let Some(Term::CondBr(V::Inst(c), ..)) = blk.term
                && at.contains_key(&c)
            {
                return false;
            }
            for &i in &blk.phis {
                let mut escapes = false;
                for_each_operand(&self.insts[i as usize].op, |v| {
                    escapes |= matches!(v, V::Inst(x) if at.contains_key(&x));
                });
                if escapes {
                    return false;
                }
            }
            for (p, &i) in blk.body.iter().enumerate() {
                let op = &self.insts[i as usize].op;
                let query = matches!(op, Op::Call(f, _) if query_op[*f as usize]);
                let mut k = 0;
                let mut escapes = false;
                for_each_operand(op, |v| {
                    if let V::Inst(x) = v
                        && at.contains_key(&x)
                    {
                        // A call's arguments: the opcode, then the handle.
                        if query && k == 1 {
                            uses.entry(x).or_default().push((b, p));
                        } else {
                            escapes = true;
                        }
                    }
                    k += 1;
                });
                if escapes {
                    return false;
                }
            }
        }
        // Liveness by block: live in, live out, and the last use in a block.
        struct Life {
            live_in: Vec<bool>,
            live_out: Vec<bool>,
            last: FxHashMap<usize, usize>,
        }
        let life_of = |q: u32| -> Life {
            let (db, dp, _) = at[&q];
            let mut l = Life { live_in: vec![false; n], live_out: vec![false; n], last: FxHashMap::default() };
            let mut work = Vec::new();
            for &(ub, up) in uses.get(&q).map(Vec::as_slice).unwrap_or(&[]) {
                let last = l.last.entry(ub).or_insert(up);
                *last = (*last).max(up);
                if ub == db && up > dp {
                    continue;
                }
                if !l.live_in[ub] {
                    l.live_in[ub] = true;
                    work.push(ub);
                }
            }
            while let Some(b) = work.pop() {
                for &p in &tree.preds[b] {
                    l.live_out[p] = true;
                    if p != db && !l.live_in[p] {
                        l.live_in[p] = true;
                        work.push(p);
                    }
                }
            }
            l
        };
        let lives: FxHashMap<u32, Life> = order.iter().map(|&q| (q, life_of(q))).collect();
        // Whether `q` is live just after place `p` of block `b`.
        let live_at = |q: u32, b: usize, p: usize| -> bool {
            let (db, dp, _) = at[&q];
            let l = &lives[&q];
            let born = if b == db { p >= dp } else { l.live_in[b] };
            born && (l.live_out[b] || l.last.get(&b).is_some_and(|&u| u > p))
        };
        let meet = |a: u32, b: u32| -> bool {
            let (ab, ap, _) = at[&a];
            let (bb, bp, _) = at[&b];
            live_at(b, ab, ap) || live_at(a, bb, bp)
        };
        let mut colours: Vec<(u64, Vec<u32>)> = Vec::new();
        // An allocation nothing uses is left as it is (removing those slowed
        // Blackwell cards 2-5x).
        for &q in order.iter().filter(|q| uses.contains_key(q)) {
            let flags = at[&q].2;
            match colours.iter_mut().find(|(f, members)| *f == flags && members.iter().all(|&m| !meet(m, q))) {
                Some((_, members)) => members.push(q),
                None => colours.push((flags, vec![q])),
            }
        }
        let mut repl: Vec<Option<V>> = vec![None; self.insts.len()];
        let mut gone: Vec<u32> = Vec::new();
        for (_, members) in &colours {
            let [first, rest @ ..] = &members[..] else { continue };
            if rest.is_empty() {
                continue;
            }
            gone.push(*first);
            for &q in rest {
                repl[q as usize] = Some(V::Inst(*first));
                gone.push(q);
            }
        }
        if gone.is_empty() {
            return false;
        }
        // The first members move to the start of the entry block; the rest go.
        let firsts: Vec<u32> = gone.iter().copied().filter(|q| repl[*q as usize].is_none()).collect();
        for blk in &mut self.blocks {
            blk.body.retain(|i| !gone.contains(i));
        }
        self.blocks[0].body.splice(0..0, firsts);
        let (blocks, insts) = (&self.blocks, &mut self.insts);
        for blk in blocks {
            for &i in blk.phis.iter().chain(&blk.body) {
                map_operands(&mut insts[i as usize].op, |v| resolve(&repl, v));
            }
        }
        true
    }
}

#[path = "d2.rs"]
mod d2;
#[path = "fpclass.rs"]
mod fpclass;
#[path = "uniform_analysis.rs"]
mod uniform_analysis;
#[path = "vec_loads.rs"]
mod vec_loads;
#[path = "wave_idioms.rs"]
mod wave_idioms;
#[cfg(test)]
use fpclass::{
    LegacyMul, fp_abs, fp_class_of_bits, fp_flush, fp_max_min_class, fp_neg_sign, fp_negate,
    fp_unary_class, fpc, legacy_mul_rewrite,
};

/// [`RANGE`]: an unsigned interval `[lo, hi]` of an integer's bits.
type Span = (u64, u64);

/// [`RANGE`]: the outcome of the integer comparison `p` of a value in `a`
/// with one in `b` (of width `all`), where every pair gives the same.
fn span_cmp(p: u8, (la, ha): Span, (lb, hb): Span, all: u64) -> Option<bool> {
    // Both signs clear: the signed comparison is the unsigned one.
    let half = all >> 1;
    let p = match p {
        pred::SGT | pred::SGE | pred::SLT | pred::SLE if ha > half || hb > half => return None,
        pred::SGT => pred::IUGT,
        pred::SGE => pred::IUGE,
        pred::SLT => pred::IULT,
        pred::SLE => pred::IULE,
        p => p,
    };
    let disjoint = ha < lb || hb < la;
    let one = la == ha && lb == hb && la == lb;
    match p {
        pred::EQ if disjoint => Some(false),
        pred::EQ if one => Some(true),
        pred::NE if disjoint => Some(true),
        pred::NE if one => Some(false),
        pred::IULT if ha < lb => Some(true),
        pred::IULT if la >= hb => Some(false),
        pred::IULE if ha <= lb => Some(true),
        pred::IULE if la > hb => Some(false),
        pred::IUGT if la > hb => Some(true),
        pred::IUGT if ha <= lb => Some(false),
        pred::IUGE if la >= hb => Some(true),
        pred::IUGE if ha < lb => Some(false),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use super::*;

    #[test]
    fn branch_on_negated_condition_swaps_targets() {
        let mut m = Module::default();
        let i1t = m.int(1);
        let i32t = m.int(32);
        let one = m.int_const(i1t, 1);
        let (b, then, other) = (m.new_block(), m.new_block(), m.new_block());
        // A condition that FOLD cannot make a constant, so it survives `optimise`.
        let g = m.global("g", i32t, 0);
        let v = m.load(b, g);
        let zero = m.int_const(i32t, 0);
        let c = m.cmp(b, pred::EQ, v, zero);
        let not_c = m.bin(b, Bin::Xor, c, one);
        m.terminate(then, Term::Ret);
        m.terminate(other, Term::Ret);

        // Single negation: br (xor c, true), then, other -> br c, other, then.
        m.blocks[b].term = Some(Term::CondBr(not_c, then, other));
        assert!(m.branch_on_plain_conditions());
        assert!(matches!(
            m.blocks[b].term,
            Some(Term::CondBr(cond, t, f)) if cond == c && t == other && f == then
        ));
        assert!(!m.branch_on_plain_conditions());

        // Stacked negation: br (xor (xor c, true), true) -> br c, then, other.
        let not_not_c = m.bin(b, Bin::Xor, one, not_c);
        m.blocks[b].term = Some(Term::CondBr(not_not_c, then, other));
        assert!(m.branch_on_plain_conditions());
        assert!(matches!(
            m.blocks[b].term,
            Some(Term::CondBr(cond, t, f)) if cond == c && t == then && f == other
        ));

        // Identical targets (t == f) are skipped.
        m.blocks[b].term = Some(Term::CondBr(not_c, then, then));
        assert!(!m.branch_on_plain_conditions());
        assert!(matches!(
            m.blocks[b].term,
            Some(Term::CondBr(cond, t, f)) if cond == not_c && t == then && f == then
        ));

        // End-to-end under FOLD | DEAD: branch uses plain `c` with swapped targets.
        m.blocks[b].term = Some(Term::CondBr(not_c, then, other));
        m.optimise(FOLD | DEAD);
        assert!(matches!(
            m.blocks[b].term,
            Some(Term::CondBr(cond, t, f)) if cond == c && t == other && f == then
        ));
    }

    #[derive(Debug, Clone, PartialEq, Eq, Hash)]
    enum RefKey {
        Bin(u8, V, V),
        Cast(u8, Ty, V),
        Cmp(u8, V, V),
        Select(V, V, V),
        Extract(V, u32),
        Call(u32, Vec<V>),
        Gep(Ty, V, Vec<V>),
        Load(V),
    }

    fn ref_key(insts: &[Inst], types: &[TypeDef], i: u32) -> Option<RefKey> {
        let inst = &insts[i as usize];
        Some(match &inst.op {
            Op::Bin(op, a, b) => {
                let commutes = matches!(op, Bin::Add | Bin::Mul | Bin::And | Bin::Or | Bin::Xor)
                    && matches!(types[inst.ty.0 as usize], TypeDef::Int(_));
                let (a, b) = if commutes && b < a { (*b, *a) } else { (*a, *b) };
                RefKey::Bin(*op as u8, a, b)
            }
            Op::Cast(op, v) => RefKey::Cast(*op as u8, inst.ty, *v),
            Op::Cmp(p, a, b) => RefKey::Cmp(*p, *a, *b),
            Op::Select(c, t, f) => RefKey::Select(*c, *t, *f),
            Op::Extract(a, n) => RefKey::Extract(*a, *n),
            Op::Call(f, args) => RefKey::Call(*f, args.clone()),
            Op::Gep(ty, p, idx) => RefKey::Gep(*ty, *p, idx.clone()),
            Op::Load(p) => RefKey::Load(*p),
            _ => return None,
        })
    }

    #[test]
    fn inst_set_backward_shift_matches_hashmap_across_stress_ops() {
        let types = vec![TypeDef::Int(32), TypeDef::Float, TypeDef::Int(1)];
        let (i32t, f32t, i1t) = (Ty(0), Ty(1), Ty(2));

        // Build a diverse pool of instructions covering all 8 keyable Op variants
        // (including commutative int vs non-commutative float Bin, duplicate Calls/Geps)
        // plus unkeyable Phi/Store.
        let mut insts = Vec::new();
        let vals = [V::Const(0), V::Const(1), V::Const(2), V::Const(3), V::Const(4), V::Const(5)];
        for round in 0..3 {
            for &a in &vals {
                for &b in &vals {
                    // Commutative int Add (reversed on round 1 -> must collide!)
                    let (x, y) = if round == 1 { (b, a) } else { (a, b) };
                    insts.push(Inst { ty: i32t, op: Op::Bin(Bin::Add, x, y) });
                    // Non-commutative float Add (reversed -> must NOT collide when a != b!)
                    insts.push(Inst { ty: f32t, op: Op::Bin(Bin::Add, x, y) });
                    // Non-commutative int Sub
                    insts.push(Inst { ty: i32t, op: Op::Bin(Bin::Sub, x, y) });
                }
            }
            for k in 0..16u32 {
                insts.push(Inst { ty: f32t, op: Op::Cast(Cast::Bitcast, vals[(k % 6) as usize]) });
                insts.push(Inst { ty: i1t, op: Op::Cmp(pred::EQ, vals[(k % 6) as usize], vals[((k + 1) % 6) as usize]) });
                insts.push(Inst { ty: i32t, op: Op::Select(vals[0], vals[(k % 6) as usize], vals[((k + 2) % 6) as usize]) });
                insts.push(Inst { ty: i32t, op: Op::Extract(vals[(k % 6) as usize], k % 4) });
                insts.push(Inst { ty: i32t, op: Op::Call(k % 3, vec![vals[0], vals[(k % 6) as usize], vals[((k + 3) % 6) as usize]]) });
                insts.push(Inst { ty: i32t, op: Op::Gep(i32t, V::Global(0), vec![vals[0], vals[(k % 6) as usize]]) });
                insts.push(Inst { ty: i32t, op: Op::Load(vals[(k % 6) as usize]) });
            }
            insts.push(Inst { ty: i32t, op: Op::Phi(vec![(vals[0], 0)]) });
            insts.push(Inst { ty: i32t, op: Op::Store(vals[0], vals[1]) });
        }

        let mut set = InstSet::default();
        let mut ref_map: HashMap<RefKey, V> = HashMap::new();
        let mut active: Vec<(u64, u32, RefKey)> = Vec::new();
        let mut rng = 0x9e37_79b9_7f4a_7c15u64;
        let mut next = || {
            rng ^= rng << 13;
            rng ^= rng >> 7;
            rng ^= rng << 17;
            rng
        };

        for step in 0..2_000 {
            let action = next() % 10;
            if action == 0 && !active.is_empty() && step % 37 == 0 {
                set.clear();
                ref_map.clear();
                active.clear();
                assert_eq!(set.len, 0);
            } else if action < 4 && !active.is_empty() {
                // Remove from arbitrary position to exercise backward-shift across wrap boundaries.
                let pos = (next() as usize) % active.len();
                let (hash, idx, key) = active.swap_remove(pos);
                set.remove(hash, idx);
                let removed = ref_map.remove(&key);
                assert_eq!(removed, Some(V::Inst(idx)));
                assert_eq!(set.len, ref_map.len());
            } else {
                let idx = (next() as usize % insts.len()) as u32;
                let rk = ref_key(&insts, &types, idx);
                match (set.get_or_insert(&insts, &types, idx), rk) {
                    (Lookup::Unkeyable, None) => {}
                    (Lookup::Hit(got), Some(key)) => {
                        assert_eq!(ref_map.get(&key).copied(), Some(got));
                    }
                    (Lookup::Inserted(hash), Some(key)) => {
                        assert!(ref_map.insert(key.clone(), V::Inst(idx)).is_none());
                        active.push((hash, idx, key));
                    }
                    other => panic!("InstSet/HashMap divergence at step {step}: {other:?}"),
                }
                assert_eq!(set.len, ref_map.len());
            }
        }
        // Drain everything in reverse (LIFO dominator-tree pattern).
        while let Some((hash, idx, key)) = active.pop() {
            set.remove(hash, idx);
            assert_eq!(ref_map.remove(&key), Some(V::Inst(idx)));
        }
        assert_eq!(set.len, 0);
        assert!(ref_map.is_empty());
    }

    pub(super) fn build_random_module(seed: u64) -> Module {
        let mut rng = seed ^ 0x517c_c1b7_2722_0a95;
        let mut next = || {
            rng ^= rng << 13;
            rng ^= rng >> 7;
            rng ^= rng << 17;
            rng
        };

        let mut m = Module::default();
        let void = m.void();
        let i1t = m.int(1);
        let i8t = m.int(8);
        let i32t = m.int(32);
        let f32t = m.float();
        let bind_ty = m.named_struct("dx.types.ResBind", vec![i32t, i32t, i32t, i8t]);
        let props_ty = m.named_struct("dx.types.ResourceProperties", vec![i32t, i32t]);
        let ptr_i8 = m.ptr(i8t);
        let handle_ty = m.named_struct("dx.types.Handle", vec![ptr_i8]);
        let res_ret = m.named_struct("dx.types.ResRet.i32", vec![i32t, i32t, i32t, i32t, i32t]);

        let main_ty = m.func_ty(void, vec![]);
        m.ptr(main_ty);
        let _main = m.function("main", main_ty, None, true);

        let f_bind_ty = m.func_ty(handle_ty, vec![i32t, bind_ty, i32t, i1t]);
        m.ptr(f_bind_ty);
        let f_bind = m.function("dx.op.createHandleFromBinding", f_bind_ty, Some(Attr::ReadNone), false);

        let f_ann_ty = m.func_ty(handle_ty, vec![i32t, handle_ty, props_ty]);
        m.ptr(f_ann_ty);
        let f_ann = m.function("dx.op.annotateHandle", f_ann_ty, Some(Attr::ReadNone), false);

        let f_load_ty = m.func_ty(res_ret, vec![i32t, handle_ty, i32t, i32t, i8t, i32t]);
        m.ptr(f_load_ty);
        let f_load = m.function("dx.op.rawBufferLoad.i32", f_load_ty, Some(Attr::ReadOnly), false);

        let f_store_ty = m.func_ty(void, vec![i32t, handle_ty, i32t, i32t, i32t, i32t, i32t, i32t, i8t, i32t]);
        m.ptr(f_store_ty);
        let f_store = m.function("dx.op.rawBufferStore.i32", f_store_ty, Some(Attr::NoUnwind), false);

        let f_bin_ty = m.func_ty(i32t, vec![i32t, i32t, i32t]);
        m.ptr(f_bin_ty);
        let f_bin = m.function("dx.op.binary.i32", f_bin_ty, Some(Attr::ReadNone), false);

        let f_wave_ty = m.func_ty(i32t, vec![i32t, i32t]);
        m.ptr(f_wave_ty);
        let f_wave = m.function("dx.op.waveReadLaneFirst.i32", f_wave_ty, Some(Attr::ReadOnly), false);

        // Unused function + unused constant table to exercise DEAD cleanup.
        let f_dead_ty = m.func_ty(i32t, vec![i32t]);
        m.ptr(f_dead_ty);
        let _f_dead = m.function("dx.op.unusedHelper", f_dead_ty, Some(Attr::ReadNone), false);
        let arr_ty = m.array(4, i32t);
        let c0 = m.i32(0);
        let c1 = m.i32(1);
        let c2 = m.i32(2);
        let c3 = m.i32(3);
        let tbl_init = m.aggregate(arr_ty, &[c0, c1, c2, c3]);
        let live_tbl = m.constant_global("live_tbl", tbl_init);
        let _dead_tbl = m.constant_global("dead_tbl", tbl_init);
        let lds = m.global("lds", arr_ty, 3);

        let b_entry = m.new_block();
        let b_then = m.new_block();
        let b_else = m.new_block();
        let b_join = m.new_block();
        let b_loop = m.new_block();
        let b_exit = m.new_block();

        let slot = m.i32(u32::from(SLOT_TABLES));
        let space = m.i32(ROOT_CBV_SPACE);
        let srv_cls = m.i8(0);
        let uav_cls = m.i8(1);
        let bind_srv = m.aggregate(bind_ty, &[slot, slot, space, srv_cls]);
        let bind_uav = m.aggregate(bind_ty, &[c1, c1, space, uav_cls]);
        let c11 = m.i32(11);
        let c16 = m.i32(16);
        let op_bind = m.i32(217);
        let op_ann = m.i32(216);
        let op_load = m.i32(139);
        let op_store = m.i32(140);
        let op_bin = m.i32(40);
        let op_wave = m.i32(118);
        let b_false = m.bool(false);
        let props = m.aggregate(props_ty, &[c11, c0]);
        let h_raw = m.call(b_entry, f_bind, vec![op_bind, bind_srv, slot, b_false]);
        let h_srv = m.call(b_entry, f_ann, vec![op_ann, h_raw, props]);
        let h_uav_raw = m.call(b_entry, f_bind, vec![op_bind, bind_uav, c1, b_false]);
        let h_uav = m.call(b_entry, f_ann, vec![op_ann, h_uav_raw, props]);

        let undef = m.undef(i32t);
        let mask15 = m.i8(15);
        let four = m.i32(4);
        let mut pool: Vec<V> = vec![c0, c1, c2, c3];

        // Entry: fixed loads, ALU, branch facts (And / Cmp).
        for k in 0..8 {
            let off = m.i32(((next() % 4) as u32) * 4);
            let r = m.call(b_entry, f_load, vec![op_load, h_srv, off, undef, mask15, four]);
            let v = m.extract(b_entry, r, (k % 4) as u32);
            pool.push(v);
        }
        let cmp_a = m.cmp(b_entry, pred::IULT, pool[4], pool[5]);
        let cmp_b = m.cmp(b_entry, pred::NE, pool[6], c0);
        let cond = m.bin(b_entry, Bin::And, cmp_a, cmp_b);
        m.terminate(b_entry, Term::CondBr(cond, b_then, b_else));

        // Both branches emit redundant ALU, opposite compares, selects, casts, GEPs, loads, waves.
        let mut branch_out = [c0; 2];
        for (bi, &blk) in [b_then, b_else].iter().enumerate() {
            let mut local = pool.clone();
            for _ in 0..24 {
                let a = local[next() as usize % local.len()];
                let b = local[next() as usize % local.len()];
                let v = match next() % 8 {
                    0 => m.bin(blk, Bin::Add, a, b),
                    1 => m.bin(blk, Bin::Xor, a, b),
                    2 => m.bin(blk, Bin::And, a, b),
                    3 => {
                        let f = m.cast(blk, Cast::Bitcast, a, f32t);
                        m.cast(blk, Cast::Bitcast, f, i32t)
                    }
                    4 => {
                        let c = m.cmp(blk, pred::IUGE, pool[4], pool[5]);
                        m.select(blk, c, a, b)
                    }
                    5 => {
                        let off = m.i32(((next() % 4) as u32) * 4);
                        let r = m.call(blk, f_load, vec![op_load, h_srv, off, undef, mask15, four]);
                        m.extract(blk, r, 0)
                    }
                    6 => m.call(blk, f_bin, vec![op_bin, a, b]),
                    _ => {
                        let p = m.element(blk, live_tbl, c1);
                        m.load(blk, p)
                    }
                };
                local.push(v);
            }
            let last_v = *local.last().unwrap();
            let w1 = m.call(blk, f_wave, vec![op_wave, last_v]);
            let w2 = m.call(blk, f_wave, vec![op_wave, last_v]);
            let sum = m.bin(blk, Bin::Add, w1, w2);
            if bi == 0 && seed.is_multiple_of(2) {
                let p = m.element(blk, lds, c0);
                m.store(blk, p, sum);
            }
            branch_out[bi] = sum;
            m.terminate(blk, Term::Br(b_join));
        }

        // Duplicate phis in join block -> REUSE deduplicates them.
        let p1 = m.phi(b_join, i32t);
        let p2 = m.phi(b_join, i32t);
        m.set_phi(p1, vec![(branch_out[0], b_then), (branch_out[1], b_else)]);
        m.set_phi(p2, vec![(branch_out[1], b_else), (branch_out[0], b_then)]);
        let joined = m.bin(b_join, Bin::Add, p1, p2);
        // Constant branch on some seeds to exercise prune().
        if seed.is_multiple_of(3) {
            let always = m.bool(true);
            m.terminate(b_join, Term::CondBr(always, b_loop, b_exit));
        } else {
            m.terminate(b_join, Term::Br(b_loop));
        }

        // Loop with induction phi + invariant table read.
        let l_phi = m.phi(b_loop, i32t);
        let inv_r = m.call(b_loop, f_load, vec![op_load, h_srv, c0, undef, mask15, four]);
        let inv_v = m.extract(b_loop, inv_r, 0);
        let l_next = m.bin(b_loop, Bin::Add, l_phi, inv_v);
        let l_cmp = m.cmp(b_loop, pred::IULT, l_next, c16);
        m.set_phi(l_phi, vec![(joined, b_join), (l_next, b_loop)]);
        m.terminate(b_loop, Term::CondBr(l_cmp, b_loop, b_exit));

        let exit_phi = m.phi(b_exit, i32t);
        if seed.is_multiple_of(3) {
            m.set_phi(exit_phi, vec![(joined, b_join), (l_next, b_loop)]);
        } else {
            m.set_phi(exit_phi, vec![(l_next, b_loop)]);
        }
        m.call(
            b_exit,
            f_store,
            vec![op_store, h_uav, c0, undef, exit_phi, exit_phi, exit_phi, exit_phi, mask15, four],
        );
        m.terminate(b_exit, Term::Ret);
        m
    }

    #[test]
    fn optimise_usage_and_write_are_deterministic_across_random_modules() {
        for seed in 0..50u64 {
            let mut m1 = build_random_module(seed);
            let mut m2 = build_random_module(seed);
            m1.optimise(ALL);
            m2.optimise(ALL);
            assert_eq!(m1.usage(), m2.usage());
            m1.single_latches();
            m2.single_latches();
            let b1 = m1.write();
            let b2 = m2.write();
            assert_eq!(b1, b2, "non-deterministic output on seed {seed}");
            assert!(b1.starts_with(b"BC\xC0\xDE"));
            // Unused helper function & unused constant table must be dropped.
            assert!(!m1.funcs.iter().any(|f| f.name == "dx.op.unusedHelper"));
            assert!(!m1.globals.iter().any(|g| g.name == "dead_tbl"));
        }
    }

    #[test]
    fn repeated_drop_dead_after_cfg_merge_does_not_oob_on_stale_insts() {
        let mut m = Module::default();
        let void = m.void();
        let _i1t = m.int(1);
        let i32t = m.int(32);
        let main_ty = m.func_ty(void, vec![]);
        m.ptr(main_ty);
        let _main = m.function("main", main_ty, None, true);
        let f_ty = m.func_ty(i32t, vec![i32t]);
        m.ptr(f_ty);
        let f_live = m.function("dx.op.liveFn", f_ty, Some(Attr::ReadNone), false);
        let f_dead_first = m.function("dx.op.deadFirst", f_ty, Some(Attr::ReadNone), false);
        let arr_ty = m.array(2, i32t);
        let c0 = m.i32(0);
        let tbl_init = m.aggregate(arr_ty, &[c0, c0]);
        let dead_tbl = m.constant_global("dead_tbl_end", tbl_init);

        let b0 = m.new_block();
        let b1 = m.new_block();
        let b2 = m.new_block();
        let p = m.element(b0, dead_tbl, c0);
        let _dead_load = m.load(b0, p);
        let _dead_last_fn = m.call(b0, f_dead_first, vec![c0]);
        let kept = m.call(b0, f_live, vec![c0]);
        let phi_dead = m.phi(b2, i32t);
        let dead_in_b1 = m.bin(b1, Bin::Add, kept, c0);
        let cond = m.bool(true);
        m.terminate(b0, Term::CondBr(cond, b1, b2));
        m.terminate(b1, Term::Br(b2));
        m.set_phi(phi_dead, vec![(dead_in_b1, b1), (c0, b0)]);
        m.terminate(b2, Term::Ret);

        // First drop_dead removes dead_tbl (last global) and deadFirst (last fn),
        // leaving stale indices inside `self.insts`; a subsequent CFG merge +
        // drop_dead must not panic on those stale `self.insts` entries.
        let effects = m.effects();
        m.drop_dead_insts(&effects);
        m.drop_unused_functions();
        m.drop_unused_tables();
        m.optimise(ALL);
        assert!(m.funcs.iter().any(|f| f.name == "main"));
    }

    #[test]
    #[ignore = "release microbenchmark"]
    fn benchmark_bitcode_opt_and_write() {
        use std::hint::black_box;
        use std::time::Instant;

        // 1) Print combined digest of 50 seeded modules (for cross-branch bit-exact checks).
        let mut digest = blake3::Hasher::new();
        for seed in 0..50u64 {
            let mut m = build_random_module(seed);
            m.optimise(ALL);
            let u = m.usage();
            m.single_latches();
            let bytes = m.write();
            digest.update(&[
                u8::from(u.wave_ops),
                u8::from(u.int64),
                u8::from(u.typed_uav_loads),
                u8::from(u.heap_views),
                u8::from(u.heap_samplers),
                u8::from(u.atomic64),
            ]);
            digest.update(&(bytes.len() as u64).to_le_bytes());
            digest.update(&bytes);
        }
        println!("50-module blake3={}", digest.finalize().to_hex());

        // 2) Benchmark building + optimising + writing 2,000 complex modules.
        let t0 = Instant::now();
        let mut total_bytes = 0usize;
        for seed in 0..2_000u64 {
            let mut m = build_random_module(seed);
            m.optimise(ALL);
            let _ = black_box(m.usage());
            m.single_latches();
            total_bytes += black_box(m.write()).len();
        }
        let elapsed_mod = t0.elapsed();

        // 3) Benchmark large single-shader lowering + opt + write (200 shaders × 400 loop steps).
        let mut big_digest = blake3::Hasher::new();
        let t1 = Instant::now();
        let mut big_bytes = 0usize;
        for k in 0..200u32 {
            let mut s = crate::emit::shader::Shader::new(false);
            s.threads = Some([64, 1, 1]);
            let b = s.entry;
            let h_srv = s.root_srv_handle(0);
            let h_uav = s.root_uav_handle(1);
            let undef = s.m.undef(s.t.i32);
            let mask = s.m.i8(15);
            let four = s.m.i32(4);
            let mut acc = s.m.i32(k);
            for step in 0..400u32 {
                let off = s.m.i32((step % 32) * 4);
                let r = s.op(b, "rawBufferLoad.i32", Attr::ReadOnly, s.t.res_ret, 139, &[h_srv, off, undef, mask, four]);
                let v0 = s.m.extract(b, r, 0);
                let v1 = s.m.extract(b, r, 1);
                let m0 = s.op(b, "binary.i32", Attr::ReadNone, s.t.i32, 40, &[v0, v1]);
                let m1 = s.op(b, "binary.i32", Attr::ReadNone, s.t.i32, 40, &[v0, v1]);
                let sum = s.m.bin(b, Bin::Add, m0, m1);
                acc = s.m.bin(b, Bin::Xor, acc, sum);
            }
            let out_off = s.m.i32(0);
            s.op(b, "rawBufferStore.i32", Attr::NoUnwind, s.t.void, 140, &[h_uav, out_off, undef, acc, acc, acc, acc, mask, four]);
            s.m.terminate(b, Term::Ret);
            let dxil = black_box(s.finish());
            if k < 4 {
                big_digest.update(&dxil);
            }
            big_bytes += dxil.len();
        }
        let elapsed_big = t1.elapsed();
        println!("large-shader blake3={}", big_digest.finalize().to_hex());

        println!(
            "2000 complex modules (build+opt+usage+write): {:.2}ms ({total_bytes} bytes)",
            elapsed_mod.as_secs_f64() * 1e3
        );
        println!(
            "200 large shaders (Shader::op+opt+write+md5): {:.2}ms ({big_bytes} bytes)",
            elapsed_big.as_secs_f64() * 1e3
        );
    }

    struct Kit {
        m: Module,
        b: usize,
        reads: V,
        writes: V,
    }

    fn kit() -> Kit {
        let mut m = Module::default();
        let i32t = m.int(32);
        let void = m.void();
        let fty = m.func_ty(i32t, vec![i32t, i32t]);
        m.ptr(fty);
        let reads = m.function("dx.op.bufferLoad.i32", fty, Some(Attr::ReadOnly), false);
        let writes = m.function("dx.op.bufferStore.i32", fty, Some(Attr::NoUnwind), false);
        let main_ty = m.func_ty(void, vec![]);
        m.ptr(main_ty);
        m.function("main", main_ty, None, true);
        let b = m.new_block();
        Kit {
            m,
            b,
            reads,
            writes,
        }
    }

    fn stores(m: &Module, b: usize) -> Vec<Vec<V>> {
        m.blocks[b]
            .body
            .iter()
            .filter_map(|&i| match &m.insts[i as usize].op {
                Op::Call(g, args) if m.funcs[*g as usize].name.contains("Store") => {
                    Some(args.clone())
                }
                _ => None,
            })
            .collect()
    }

    #[test]
    fn simplify_cfg_coalesces_chains_dead_diamonds_and_unlocks_cross_block_loads() {
        // 1. Chain `entry -> b1 -> b2` with chained single-pred phis and duplicate
        //    shared loads after an LDS store: coalescing into `entry` unlocks
        //    within-block `LOADS` reuse across the former block boundary.
        let mut k = kit();
        let i32t = k.m.int(32);
        let arr = k.m.array(4, i32t);
        let lds = k.m.global("lds", arr, 3);
        let (k0, k1) = (k.m.i32(0), k.m.i32(1));
        let (b1, b2) = (k.m.new_block(), k.m.new_block());

        let ptr0 = k.m.element(k.b, lds, k0);
        let ld0 = k.m.load(k.b, ptr0);
        k.m.store(k.b, ptr0, ld0);
        k.m.terminate(k.b, Term::Br(b1));

        let p1 = k.m.phi(b1, i32t);
        k.m.set_phi(p1, vec![(ld0, k.b)]);
        let ld1 = k.m.load(b1, ptr0);
        k.m.terminate(b1, Term::Br(b2));

        let p2 = k.m.phi(b2, i32t);
        k.m.set_phi(p2, vec![(p1, b1)]);
        let ld2 = k.m.load(b2, ptr0);
        let sum = k.m.bin(b2, Bin::Add, p2, ld1);
        let sum2 = k.m.bin(b2, Bin::Add, sum, ld2);
        k.m.call(b2, k.writes, vec![sum2, k1]);
        k.m.terminate(b2, Term::Ret);

        k.m.optimise(FOLD | REUSE | LOADS | DEAD);
        let reached = k.m.reached();
        assert_eq!(reached.iter().filter(|&&r| r).count(), 1);
        assert!(matches!(k.m.blocks[k.b].term, Some(Term::Ret)));
        let load_count = k.m.blocks[k.b]
            .body
            .iter()
            .filter(|&&id| matches!(k.m.insts[id as usize].op, Op::Load(_)))
            .count();
        assert_eq!(load_count, 2, "cross-block duplicate LDS load after store must reuse");
        k.m.write();

        // 2. Empty dead diamond collapses completely into a single straight-line block.
        let mut m = Module::default();
        let i32t = m.int(32);
        let void = m.void();
        let fty = m.func_ty(i32t, vec![i32t, i32t]);
        m.ptr(fty);
        let reads = m.function("dx.op.bufferLoad.i32", fty, Some(Attr::ReadOnly), false);
        let writes = m.function("dx.op.bufferStore.i32", fty, Some(Attr::NoUnwind), false);
        let main_ty = m.func_ty(void, vec![]);
        m.ptr(main_ty);
        m.function("main", main_ty, None, true);
        let b = m.new_block();
        let (one, two) = (m.i32(1), m.i32(2));
        let x = m.call(b, reads, vec![one, one]);
        let y = m.call(b, reads, vec![two, two]);
        let c = m.cmp(b, pred::IULT, x, y);
        let (then, other, join) = (m.new_block(), m.new_block(), m.new_block());
        m.terminate(b, Term::CondBr(c, then, other));
        let _dead_then = m.bin(then, Bin::Add, x, y);
        let _dead_other = m.bin(other, Bin::Xor, x, y);
        m.terminate(then, Term::Br(join));
        m.terminate(other, Term::Br(join));
        let p = m.phi(join, i32t);
        m.set_phi(p, vec![(x, then), (x, other)]);
        m.call(join, writes, vec![p, y]);
        m.terminate(join, Term::Ret);
        m.optimise(ALL);
        assert_eq!(m.reached().iter().filter(|&&r| r).count(), 1);
        assert!(matches!(m.blocks[b].term, Some(Term::Ret)));
        assert_eq!(stores(&m, b), [[x, y]]);
        m.write();

        // 3. Negative controls: live loop header and degenerate dead phi cycle.
        let mut k = kit();
        let i32t = k.m.int(32);
        let (k0, k1, k4) = (k.m.i32(0), k.m.i32(1), k.m.i32(4));
        let (head, pre, dead_cyc, exit) =
            (k.m.new_block(), k.m.new_block(), k.m.new_block(), k.m.new_block());
        k.m.terminate(k.b, Term::Br(head));
        let iv = k.m.phi(head, i32t);
        let next = k.m.bin(head, Bin::Add, iv, k1);
        let more = k.m.cmp(head, pred::IULT, next, k4);
        k.m.terminate(head, Term::CondBr(more, head, pre));
        k.m.set_phi(iv, vec![(k0, k.b), (next, head)]);
        k.m.call(pre, k.writes, vec![next, k0]);
        k.m.terminate(pre, Term::Br(dead_cyc));
        let ca = k.m.phi(dead_cyc, i32t);
        let cb = k.m.phi(dead_cyc, i32t);
        k.m.set_phi(ca, vec![(cb, pre)]);
        k.m.set_phi(cb, vec![(ca, pre)]);
        k.m.call(dead_cyc, k.writes, vec![next, k1]);
        k.m.terminate(dead_cyc, Term::Br(exit));
        k.m.terminate(exit, Term::Ret);
        // Without DEAD first, dead phi cycle prevents merging `dead_cyc` into `pre`.
        k.m.optimise(FOLD);
        assert!(matches!(k.m.blocks[pre].term, Some(Term::Br(t)) if t == dead_cyc));
        assert!(!k.m.blocks[dead_cyc].phis.is_empty());
        k.m.write();
        // With FULL passes, `drop_dead_insts` clears the dead cycle and coalesces cleanly.
        k.m.optimise(ALL);
        assert!(matches!(k.m.blocks[pre].term, Some(Term::Ret)));
        assert_eq!(stores(&k.m, pre), [[next, k0], [next, k1]]);
        k.m.write();
    }

    #[test]
    fn simplify_cfg_resolves_descending_block_phi_chain() {
        let mut k = kit();
        let i32t = k.m.int(32);
        let (one, two) = (k.m.i32(1), k.m.i32(2));
        let x_val = k.m.call(k.b, k.reads, vec![one, one]);
        let y_val = k.m.call(k.b, k.reads, vec![two, two]);
        let cond = k.m.cmp(k.b, pred::IULT, x_val, y_val);
        // Blocks in non-topological index order: chain `x(3) -> a(1) -> b(2)`.
        let a = k.m.new_block(); // 1
        let b = k.m.new_block(); // 2
        let x = k.m.new_block(); // 3
        let alt = k.m.new_block(); // 4
        k.m.terminate(k.b, Term::CondBr(cond, x, alt));
        k.m.call(alt, k.writes, vec![y_val, one]);
        k.m.terminate(alt, Term::Ret);

        // Allocate `p_b` before `p_a` so `p_b < p_a` in `insts`.
        let p_b = k.m.phi(b, i32t);
        let p_a = k.m.phi(a, i32t);
        k.m.set_phi(p_a, vec![(x_val, x)]);
        k.m.set_phi(p_b, vec![(p_a, a)]);

        k.m.terminate(x, Term::Br(a));
        k.m.terminate(a, Term::Br(b));
        k.m.call(b, k.writes, vec![p_b, two]);
        k.m.terminate(b, Term::Ret);

        k.m.optimise(FOLD | DEAD);
        let reached = k.m.reached();
        assert!(!reached[a] && !reached[b], "a and b must coalesce into x");
        assert!(reached[x]);
        assert!(matches!(k.m.blocks[x].term, Some(Term::Ret)));
        assert_eq!(stores(&k.m, x), [[x_val, two]]);
        k.m.write();
    }

    #[test]
    fn simplify_cfg_prune_then_coalesce_resolves_phi_via_repl() {
        // Exercises `prune()` -> `simplify_cfg` coalesce `repl` rewriting in one round.
        let mut k = kit();
        let i32t = k.m.int(32);
        let (k0, k1, k2) = (k.m.i32(0), k.m.i32(1), k.m.i32(2));
        let v1 = k.m.call(k.b, k.reads, vec![k0, k0]);
        let v2 = k.m.call(k.b, k.reads, vec![k1, k1]);
        let true_k = k.m.bool(true);
        // Descending block indices: exit(3) -> alt(2) -> join `j`(1), dead `o`(4).
        let j = k.m.new_block(); // 1
        let alt = k.m.new_block(); // 2
        let exit = k.m.new_block(); // 3
        let o = k.m.new_block(); // 4
        k.m.terminate(k.b, Term::CondBr(true_k, j, o));
        k.m.terminate(o, Term::Br(j));

        let phi = k.m.phi(j, i32t);
        k.m.set_phi(phi, vec![(v1, k.b), (v2, o)]);
        let cond_in = k.m.call(k.b, k.reads, vec![k2, k2]);
        let c = k.m.cmp(j, pred::IULT, phi, cond_in);
        k.m.terminate(j, Term::CondBr(c, exit, alt));

        k.m.call(alt, k.writes, vec![phi, k2]);
        k.m.terminate(alt, Term::Br(exit));
        let succ_phi = k.m.phi(exit, i32t);
        k.m.set_phi(succ_phi, vec![(phi, j), (k0, alt)]);
        k.m.call(exit, k.writes, vec![succ_phi, k1]);
        k.m.terminate(exit, Term::Ret);

        // Run `prune` + `simplify_cfg` directly (no `merge` beforehand) so `repl` fires.
        assert!(k.m.prune());
        assert!(k.m.simplify_cfg(None));
        let reached = k.m.reached();
        assert!(!reached[j] && !reached[o], "j must coalesce into entry after prune");
        let Some(Term::CondBr(term_c, _, _)) = k.m.blocks[k.b].term else {
            panic!("expected CondBr in entry");
        };
        let &Op::Cmp(_, ca, _) = &k.m.insts[match term_c {
            V::Inst(id) => id as usize,
            _ => panic!("expected cmp inst as condition"),
        }]
        .op
        else {
            panic!("expected cmp op");
        };
        assert_eq!(ca, v1, "cmp operand must resolve through repl to v1");
        assert_eq!(stores(&k.m, alt), [[v1, k2]], "store operand must resolve to v1");
        let Op::Phi(inc) = &k.m.insts[match succ_phi {
            V::Inst(id) => id as usize,
            _ => panic!("expected phi inst"),
        }]
        .op
        else {
            panic!("expected phi");
        };
        assert_eq!(inc, &[(v1, k.b), (k0, alt)], "successor phi must rewrite operand and block");
        k.m.write();
    }

    #[test]
    fn simplify_cfg_condbr_same_target_agreeing_phis_folds() {
        let mut k = kit();
        let i32t = k.m.int(32);
        let (k0, k1, k2) = (k.m.i32(0), k.m.i32(1), k.m.i32(2));
        let x = k.m.call(k.b, k.reads, vec![k0, k0]);
        let y = k.m.call(k.b, k.reads, vec![k1, k1]);
        let cond = k.m.cmp(k.b, pred::IULT, x, y);
        let b = k.m.new_block();
        let z = k.m.new_block();
        let t = k.m.new_block();
        let br_c = k.m.cmp(b, pred::IULT, y, k2);
        k.m.terminate(k.b, Term::CondBr(cond, b, z));
        k.m.terminate(b, Term::CondBr(br_c, t, t));
        k.m.terminate(z, Term::Br(t));
        let p = k.m.phi(t, i32t);
        k.m.set_phi(p, vec![(x, b), (x, b), (y, z)]);
        k.m.call(t, k.writes, vec![p, k0]);
        k.m.terminate(t, Term::Ret);

        assert!(k.m.simplify_cfg(None));
        assert!(matches!(k.m.blocks[b].term, Some(Term::Br(dst)) if dst == t));
        let Op::Phi(inc) = &k.m.insts[match p {
            V::Inst(id) => id as usize,
            _ => panic!("expected phi"),
        }]
        .op
        else {
            panic!("expected phi op");
        };
        assert_eq!(inc, &[(x, b), (y, z)]);
        k.m.write();
    }

    #[test]
    fn simplify_cfg_condbr_same_target_disagreeing_phis_kept() {
        let mut k = kit();
        let i32t = k.m.int(32);
        let (k0, k1) = (k.m.i32(0), k.m.i32(1));
        let x = k.m.call(k.b, k.reads, vec![k0, k0]);
        let y = k.m.call(k.b, k.reads, vec![k1, k1]);
        let cond = k.m.cmp(k.b, pred::IULT, x, y);
        let b = k.m.new_block();
        let t = k.m.new_block();
        k.m.terminate(k.b, Term::Br(b));
        k.m.terminate(b, Term::CondBr(cond, t, t));
        let p = k.m.phi(t, i32t);
        k.m.set_phi(p, vec![(x, b), (y, b)]);
        k.m.call(t, k.writes, vec![p, k0]);
        k.m.terminate(t, Term::Ret);

        k.m.optimise(ALL);
        assert!(matches!(k.m.blocks[k.b].term, Some(Term::CondBr(_, a, c)) if a == t && c == t));
        let Op::Phi(inc) = &k.m.insts[match p {
            V::Inst(id) => id as usize,
            _ => panic!("expected phi"),
        }]
        .op
        else {
            panic!("expected phi op");
        };
        assert_eq!(inc.len(), 2);
        k.m.write();
    }

    #[test]
    fn simplify_cfg_condbr_self_loop_same_target() {
        let mut k = kit();
        let (k0, k1) = (k.m.i32(0), k.m.i32(1));
        let x = k.m.call(k.b, k.reads, vec![k0, k0]);
        let cond = k.m.cmp(k.b, pred::IULT, x, k1);
        let b = k.m.new_block();
        k.m.terminate(k.b, Term::Br(b));
        k.m.call(b, k.writes, vec![x, k0]);
        k.m.terminate(b, Term::CondBr(cond, b, b));

        k.m.optimise(ALL);
        let reached = k.m.reached();
        assert!(reached[k.b] && reached[b], "loop entry k.b and self-loop b remain distinct");
        assert!(matches!(k.m.blocks[b].term, Some(Term::Br(dst)) if dst == b));
        k.m.write();
    }

    #[test]
    fn simplify_cfg_thread_into_existing_pred_target_phi_free() {
        let mut k = kit();
        let (k0, k1) = (k.m.i32(0), k.m.i32(1));
        let x = k.m.call(k.b, k.reads, vec![k0, k0]);
        let y = k.m.call(k.b, k.reads, vec![k1, k1]);
        let cond = k.m.cmp(k.b, pred::IULT, x, y);
        let e = k.m.new_block();
        let t = k.m.new_block();
        k.m.terminate(k.b, Term::CondBr(cond, e, t));
        k.m.terminate(e, Term::Br(t));
        k.m.call(t, k.writes, vec![x, k1]);
        k.m.terminate(t, Term::Ret);

        k.m.optimise(ALL);
        let reached = k.m.reached();
        assert!(!reached[e] && !reached[t]);
        assert!(matches!(k.m.blocks[k.b].term, Some(Term::Ret)));
        assert_eq!(stores(&k.m, k.b), [[x, k1]]);
        k.m.write();
    }

    /// [`CFG_MERGE`]: a diamond, and a triangle, whose arms only compute
    /// leave one block, the join a select of the branch's condition between
    /// the arms' values.
    #[test]
    fn fold_simple_diamonds_selects_the_joins_of_pure_arms() {
        for triangle in [false, true] {
            let mut k = kit();
            let i32t = k.m.int(32);
            let (k0, k1, k2, k3) = (k.m.i32(0), k.m.i32(1), k.m.i32(2), k.m.i32(3));
            let v1 = k.m.call(k.b, k.reads, vec![k0, k0]);
            let v2 = k.m.call(k.b, k.reads, vec![k1, k1]);
            let c = k.m.cmp(k.b, pred::IULT, v1, v2);
            let (t, m) = (k.m.new_block(), k.m.new_block());
            let a = k.m.bin(t, Bin::Add, v1, k1);
            let a = k.m.bin(t, Bin::Mul, a, k3);
            k.m.terminate(t, Term::Br(m));
            // The false way: straight to the join with `v2`, or through an
            // arm of its own.
            let (fv, from_f, f) = if triangle {
                (v2, k.b, m)
            } else {
                let f = k.m.new_block();
                let s = k.m.bin(f, Bin::Shl, v2, k2);
                k.m.terminate(f, Term::Br(m));
                (s, f, f)
            };
            k.m.terminate(k.b, Term::CondBr(c, t, f));
            let p = k.m.phi(m, i32t);
            k.m.set_phi(p, vec![(a, t), (fv, from_f)]);
            k.m.call(m, k.writes, vec![p, k0]);
            k.m.terminate(m, Term::Ret);
            k.m.optimise(ALL);
            k.m.write();
            let reached = k.m.reached().iter().filter(|&&r| r).count();
            assert_eq!(reached, 1, "triangle {triangle}: one block left");
            let stored = stores(&k.m, k.b)[0][0];
            assert!(
                matches!(stored, V::Inst(i) if matches!(k.m.insts[i as usize].op,
                    Op::Select(cc, tt, ff) if (cc, tt, ff) == (c, a, fv))),
                "triangle {triangle}: the join is select(c, true arm, false way)"
            );
        }
    }

    /// [`CFG_MERGE`]: no diamond folds whose arm reads memory, divides, or
    /// holds more than [`DIAMOND_MAX_INSTS`] instructions, nor one whose arms
    /// branch back to a loop's header (its latches keep their shape).
    #[test]
    fn fold_simple_diamonds_keeps_impure_large_and_looping_arms() {
        // (what the true arm holds) -> whether the branch stays
        let arm_stays = |fill: &dyn Fn(&mut Kit, usize, V, V) -> V| {
            let mut k = kit();
            let i32t = k.m.int(32);
            let (k0, k1) = (k.m.i32(0), k.m.i32(1));
            let v1 = k.m.call(k.b, k.reads, vec![k0, k0]);
            let v2 = k.m.call(k.b, k.reads, vec![k1, k1]);
            let c = k.m.cmp(k.b, pred::IULT, v1, v2);
            let (t, m) = (k.m.new_block(), k.m.new_block());
            let a = fill(&mut k, t, v1, v2);
            k.m.terminate(t, Term::Br(m));
            k.m.terminate(k.b, Term::CondBr(c, t, m));
            let p = k.m.phi(m, i32t);
            k.m.set_phi(p, vec![(a, t), (v2, k.b)]);
            k.m.call(m, k.writes, vec![p, k0]);
            k.m.terminate(m, Term::Ret);
            k.m.optimise(ALL);
            k.m.write();
            matches!(k.m.blocks[k.b].term, Some(Term::CondBr(..)))
        };
        assert!(
            arm_stays(&|k, t, v1, _| {
                let k2 = k.m.i32(2);
                k.m.call(t, k.reads, vec![v1, k2])
            }),
            "a read"
        );
        assert!(
            arm_stays(&|k, t, v1, v2| k.m.bin(t, Bin::UDiv, v1, v2)),
            "a division"
        );
        let chain = |k: &mut Kit, t: usize, v1: V, v2: V, n: usize| {
            let (k1, k3) = (k.m.i32(1), k.m.i32(3));
            let ops = [(Bin::Add, k1), (Bin::Mul, k3), (Bin::Xor, v2), (Bin::LShr, k1), (Bin::Or, v2)];
            ops[..n].iter().fold(v1, |x, &(op, y)| k.m.bin(t, op, x, y))
        };
        assert!(!arm_stays(&|k, t, v1, v2| chain(k, t, v1, v2, DIAMOND_MAX_INSTS)), "the most");
        assert!(arm_stays(&|k, t, v1, v2| chain(k, t, v1, v2, DIAMOND_MAX_INSTS + 1)), "one more");

        // Both arms back to the loop's header: two latches, kept.
        let mut k = kit();
        let i32t = k.m.int(32);
        let (k0, k1, k10) = (k.m.i32(0), k.m.i32(1), k.m.i32(10));
        let v = k.m.call(k.b, k.reads, vec![k0, k0]);
        let (h, e, t, f, exit) =
            (k.m.new_block(), k.m.new_block(), k.m.new_block(), k.m.new_block(), k.m.new_block());
        k.m.terminate(k.b, Term::Br(h));
        let i = k.m.phi(h, i32t);
        let more = k.m.cmp(h, pred::IULT, i, k10);
        k.m.terminate(h, Term::CondBr(more, e, exit));
        let c = k.m.cmp(e, pred::IULT, i, v);
        k.m.terminate(e, Term::CondBr(c, t, f));
        let it = k.m.bin(t, Bin::Add, i, k1);
        k.m.terminate(t, Term::Br(h));
        let two = k.m.i32(2);
        let ifv = k.m.bin(f, Bin::Add, i, two);
        k.m.terminate(f, Term::Br(h));
        k.m.set_phi(i, vec![(k0, k.b), (it, t), (ifv, f)]);
        k.m.call(exit, k.writes, vec![i, k0]);
        k.m.terminate(exit, Term::Ret);
        k.m.optimise(ALL);
        k.m.write();
        let reached = k.m.reached();
        assert!(reached[t] && reached[f], "the latches stay");
        assert!(matches!(k.m.blocks[e].term, Some(Term::CondBr(_, a, b)) if (a, b) == (t, f)));
    }

    #[test]
    fn simplify_cfg_no_thread_into_phi_target() {
        let mut k = kit();
        let i32t = k.m.int(32);
        let (k0, k1) = (k.m.i32(0), k.m.i32(1));
        let v1 = k.m.call(k.b, k.reads, vec![k0, k0]);
        let v2 = k.m.call(k.b, k.reads, vec![k1, k1]);
        let cond = k.m.cmp(k.b, pred::IULT, v1, v2);
        let e = k.m.new_block();
        let t = k.m.new_block();
        k.m.terminate(k.b, Term::CondBr(cond, e, t));
        k.m.terminate(e, Term::Br(t));
        let p = k.m.phi(t, i32t);
        k.m.set_phi(p, vec![(v1, e), (v2, k.b)]);
        k.m.call(t, k.writes, vec![p, k0]);
        k.m.terminate(t, Term::Ret);

        // `simplify_cfg` alone: with [`CFG_MERGE`] the triangle is a select
        // (`fold_simple_diamonds_*`).
        k.m.optimise(ALL & !CFG_MERGE);
        let reached = k.m.reached();
        assert!(reached[e] && reached[t], "empty edge block e must stay for t's phi");
        assert!(matches!(k.m.blocks[k.b].term, Some(Term::CondBr(_, a, b)) if a == e && b == t));
        let Op::Phi(inc) = &k.m.insts[match p {
            V::Inst(id) => id as usize,
            _ => panic!("expected phi"),
        }]
        .op
        else {
            panic!("expected phi op");
        };
        assert_eq!(inc, &[(v1, e), (v2, k.b)]);
        k.m.write();
    }

    #[test]
    fn simplify_cfg_trampoline_cycle_terminates() {
        let mut k = kit();
        let (k0, k1) = (k.m.i32(0), k.m.i32(1));
        let x = k.m.call(k.b, k.reads, vec![k0, k0]);
        let cond = k.m.cmp(k.b, pred::IULT, x, k1);
        let e1 = k.m.new_block();
        let e2 = k.m.new_block();
        let exit = k.m.new_block();
        k.m.terminate(k.b, Term::CondBr(cond, e1, exit));
        k.m.terminate(e1, Term::Br(e2));
        k.m.terminate(e2, Term::Br(e1));
        k.m.call(exit, k.writes, vec![x, k0]);
        k.m.terminate(exit, Term::Ret);

        k.m.optimise(ALL);
        let reached = k.m.reached();
        let live_empty: Vec<usize> = [e1, e2].into_iter().filter(|&b| reached[b]).collect();
        assert_eq!(live_empty.len(), 1, "cycle collapses to a single self-loop block");
        let rep = live_empty[0];
        assert!(matches!(k.m.blocks[rep].term, Some(Term::Br(dst)) if dst == rep));
        k.m.write();
    }

    #[test]
    fn simplify_cfg_trampoline_chain_descending_indices() {
        let mut k = kit();
        let (k0, k1, k2, k3, k4, k5) = (
            k.m.i32(0),
            k.m.i32(1),
            k.m.i32(2),
            k.m.i32(3),
            k.m.i32(4),
            k.m.i32(5),
        );
        let x = k.m.call(k.b, k.reads, vec![k0, k0]);
        let c0 = k.m.cmp(k.b, pred::IULT, x, k1);
        let c1 = k.m.cmp(k.b, pred::IULT, x, k2);
        let c2 = k.m.cmp(k.b, pred::IULT, x, k3);
        let c3 = k.m.cmp(k.b, pred::IULT, x, k4);
        let c4 = k.m.cmp(k.b, pred::IULT, x, k5);
        let e1 = k.m.new_block();
        let e2 = k.m.new_block();
        let e3 = k.m.new_block();
        let t = k.m.new_block();
        let p0 = k.m.new_block();
        let p1 = k.m.new_block();
        let p2 = k.m.new_block();
        let p3 = k.m.new_block();
        let p4 = k.m.new_block();
        // Every node in `e3 -> e2 -> e1 -> t` has `pred_count >= 2` (e3: 3, e2: 2, e1: 2, t: 2),
        // blocking Step 2 coalescing so Step 3 threads `p4`, folds `p0`/`p2`, and reaps `e3 -> e2 -> e1`.
        k.m.terminate(k.b, Term::CondBr(c0, p0, p1));
        k.m.call(p0, k.writes, vec![x, k0]);
        k.m.terminate(p0, Term::CondBr(c1, e3, e2));
        k.m.call(p1, k.writes, vec![x, k1]);
        k.m.terminate(p1, Term::CondBr(c2, p2, p3));
        k.m.call(p2, k.writes, vec![x, k2]);
        k.m.terminate(p2, Term::CondBr(c3, e3, e1));
        k.m.call(p3, k.writes, vec![x, k3]);
        k.m.terminate(p3, Term::CondBr(c4, p4, t));
        k.m.call(p4, k.writes, vec![x, k4]);
        k.m.terminate(p4, Term::Br(e3));
        k.m.terminate(e3, Term::Br(e2));
        k.m.terminate(e2, Term::Br(e1));
        k.m.terminate(e1, Term::Br(t));
        k.m.call(t, k.writes, vec![x, k0]);
        k.m.terminate(t, Term::Ret);

        assert!(k.m.simplify_cfg(None));
        let reached = k.m.reached();
        assert!(!reached[e3] && !reached[e2] && !reached[e1] && reached[t]);
        assert!(matches!(k.m.blocks[p0].term, Some(Term::Br(dst)) if dst == t));
        assert!(matches!(k.m.blocks[p2].term, Some(Term::Br(dst)) if dst == t));
        assert!(matches!(k.m.blocks[p4].term, Some(Term::Br(dst)) if dst == t));
        k.m.write();
    }

    #[test]
    fn simplify_cfg_coalesces_latch_into_header_self_loop() {
        let mut k = kit();
        let i32t = k.m.int(32);
        let (k0, k1, k4) = (k.m.i32(0), k.m.i32(1), k.m.i32(4));
        let h = k.m.new_block();
        let l = k.m.new_block();
        let exit = k.m.new_block();
        k.m.terminate(k.b, Term::Br(h));
        let iv = k.m.phi(h, i32t);
        k.m.terminate(h, Term::Br(l));
        let next = k.m.bin(l, Bin::Add, iv, k1);
        let c = k.m.cmp(l, pred::IULT, next, k4);
        k.m.terminate(l, Term::CondBr(c, h, exit));
        k.m.set_phi(iv, vec![(k0, k.b), (next, l)]);
        k.m.call(exit, k.writes, vec![next, k0]);
        k.m.terminate(exit, Term::Ret);

        k.m.optimise(ALL);
        let reached = k.m.reached();
        assert!(reached[h] && !reached[l], "latch l must coalesce into h");
        let Op::Phi(inc) = &k.m.insts[match iv {
            V::Inst(id) => id as usize,
            _ => panic!("expected phi"),
        }]
        .op
        else {
            panic!("expected phi op");
        };
        assert_eq!(inc, &[(k0, k.b), (next, h)]);
        k.m.single_latches();
        k.m.write();
    }

    #[test]
    fn simplify_cfg_ignores_unreachable_preds_fold_only_and_dead() {
        for passes in [FOLD, ALL] {
            let mut k = kit();
            let i32t = k.m.int(32);
            let (k0, k1) = (k.m.i32(0), k.m.i32(1));
            let x = k.m.call(k.b, k.reads, vec![k0, k0]);
            let c = k.m.cmp(k.b, pred::IULT, x, k1);
            let b = k.m.new_block();
            let u1 = k.m.new_block();
            let u2 = k.m.new_block();
            k.m.terminate(k.b, Term::Br(b));
            let p = k.m.phi(b, i32t);
            k.m.set_phi(p, vec![(x, k.b)]);
            k.m.call(b, k.writes, vec![p, k0]);
            k.m.terminate(b, Term::Ret);
            // Unreachable cycle referencing `p` and branching into `b`.
            let bt = k.m.bool(true);
            let uc = k.m.bin(u1, Bin::Xor, c, bt);
            let _ = k.m.bin(u1, Bin::Add, p, k1);
            k.m.terminate(u1, Term::CondBr(uc, u2, b));
            k.m.terminate(u2, Term::Br(u1));

            k.m.optimise(passes);
            k.m.write();
        }
    }

    #[test]
    fn simplify_cfg_preserves_dedicated_loop_exit() {
        let mut k = kit();
        let i32t = k.m.int(32);
        let (k0, k1, k4) = (k.m.i32(0), k.m.i32(1), k.m.i32(4));
        let init_v = k.m.call(k.b, k.reads, vec![k0, k0]);
        let init_c = k.m.cmp(k.b, pred::IULT, init_v, k4);
        let h = k.m.new_block();
        let exit_edge = k.m.new_block();
        let other_arm = k.m.new_block();
        let multi_exit = k.m.new_block();
        k.m.terminate(k.b, Term::CondBr(init_c, h, other_arm));
        let iv = k.m.phi(h, i32t);
        let next = k.m.bin(h, Bin::Add, iv, k1);
        let cont = k.m.cmp(h, pred::IULT, next, k4);
        k.m.terminate(h, Term::CondBr(cont, h, exit_edge));
        k.m.set_phi(iv, vec![(k0, k.b), (next, h)]);
        k.m.terminate(exit_edge, Term::Br(multi_exit));
        k.m.call(other_arm, k.writes, vec![init_v, k1]);
        k.m.terminate(other_arm, Term::Br(multi_exit));
        k.m.call(multi_exit, k.writes, vec![init_v, k0]);
        k.m.terminate(multi_exit, Term::Ret);

        k.m.optimise(ALL);
        let reached = k.m.reached();
        assert!(reached[exit_edge], "dedicated loop exit edge must be preserved");
        assert!(matches!(k.m.blocks[h].term, Some(Term::CondBr(_, back, ex)) if back == h && ex == exit_edge));
        k.m.write();
    }

    #[test]
    fn simplify_cfg_no_shared_latch_created() {
        let mut k = kit();
        let i32t = k.m.int(32);
        let (k0, k1, k4) = (k.m.i32(0), k.m.i32(1), k.m.i32(4));
        let h_out = k.m.new_block();
        let h_in = k.m.new_block();
        let l_out = k.m.new_block();
        let exit = k.m.new_block();
        k.m.terminate(k.b, Term::Br(h_out));

        let iv_out = k.m.phi(h_out, i32t);
        let next_out = k.m.bin(h_out, Bin::Add, iv_out, k1);
        let cond_out = k.m.cmp(h_out, pred::IULT, next_out, k4);
        k.m.terminate(h_out, Term::CondBr(cond_out, h_in, exit));
        k.m.set_phi(iv_out, vec![(k0, k.b), (next_out, l_out)]);

        let iv_in = k.m.phi(h_in, i32t);
        let next_in = k.m.bin(h_in, Bin::Add, iv_in, k1);
        let cond_in = k.m.cmp(h_in, pred::IULT, next_in, k4);
        k.m.call(h_in, k.writes, vec![iv_in, iv_out]);
        k.m.terminate(h_in, Term::CondBr(cond_in, h_in, l_out));
        k.m.set_phi(iv_in, vec![(k0, h_out), (next_in, h_in)]);

        k.m.terminate(l_out, Term::Br(h_out));
        k.m.call(exit, k.writes, vec![next_out, k0]);
        k.m.terminate(exit, Term::Ret);

        k.m.optimise(ALL);
        k.m.single_latches();
        let reached = k.m.reached();
        // Ensure no single block branches back to both h_out and h_in.
        for (b, blk) in k.m.blocks.iter().enumerate() {
            if !reached[b] {
                continue;
            }
            if let Some(Term::CondBr(_, t, f)) = blk.term {
                assert!(
                    !((t == h_in && f == h_out) || (t == h_out && f == h_in)),
                    "block {b} must not share a latch for both loops"
                );
            }
        }
        k.m.write();
    }

    #[test]
    fn optimise_final_dce_runs_after_last_cfg_change() {
        let mut k = kit();
        let (k0, k1) = (k.m.i32(0), k.m.i32(1));
        let dead_arg = k.m.call(k.b, k.reads, vec![k0, k0]);
        let cmp = k.m.cmp(k.b, pred::IULT, dead_arg, k1);
        let e1 = k.m.new_block();
        let e2 = k.m.new_block();
        let exit = k.m.new_block();
        k.m.terminate(k.b, Term::CondBr(cmp, e1, e2));
        k.m.terminate(e1, Term::Br(exit));
        k.m.terminate(e2, Term::Br(exit));
        k.m.call(exit, k.writes, vec![k0, k1]);
        k.m.terminate(exit, Term::Ret);

        k.m.optimise(ALL);
        assert!(matches!(k.m.blocks[k.b].term, Some(Term::Ret)));
        assert_eq!(stores(&k.m, k.b), [[k0, k1]]);
        assert!(
            !k.m.funcs.iter().any(|f| f.name == "dx.op.bufferLoad.i32"),
            "now-unused ReadOnly declaration must be dropped after final DCE"
        );
        k.m.write();
    }

    #[test]
    fn optimise_single_pass_flags_do_not_panic() {
        for flag in [DEAD, FOLD, FIRST, RANGE, RANGE | DEAD, 0] {
            let mut m = build_random_module(7);
            m.optimise(flag);
            m.write();
        }
    }

    #[test]
    fn optimise_is_idempotent_with_cfg_simplification() {
        for seed in 0..30u64 {
            let mut m = build_random_module(seed);
            m.optimise(ALL);
            let b1 = m.write();
            m.optimise(ALL);
            let b2 = m.write();
            assert_eq!(b1, b2, "optimise(ALL) not idempotent on seed {seed}");
        }
    }

    #[test]
    fn loads_lanes_reuse_after_coalesce_but_not_across_join() {
        let build_wave_kit = || {
            let mut k = kit();
            let i1 = k.m.int(1);
            let i32t = k.m.int(32);
            let wty = k.m.func_ty(i1, vec![i32t, i1]);
            k.m.ptr(wty);
            let wave = k.m.function("waveAnyTrue.i1", wty, Some(Attr::ReadOnly), false);
            (k, wave)
        };
        let wave_calls = |m: &Module| -> usize {
            let reached = m.reached();
            m.blocks
                .iter()
                .enumerate()
                .filter(|&(b, _)| reached[b])
                .flat_map(|(_, blk)| blk.body.iter())
                .filter(|&&i| matches!(&m.insts[i as usize].op, Op::Call(f, _) if m.funcs[*f as usize].name == "waveAnyTrue.i1"))
                .count()
        };

        // 1. Coalesced `b -> b1` allows identical wave ops to merge within the combined block.
        let (mut k, wave) = build_wave_kit();
        let (k0, k1, op101) = (k.m.i32(0), k.m.i32(1), k.m.i32(101));
        let cond_src = k.m.call(k.b, k.reads, vec![k0, k0]);
        let bcond = k.m.cmp(k.b, pred::IULT, cond_src, k1);
        let w1 = k.m.call(k.b, wave, vec![op101, bcond]);
        let b1 = k.m.new_block();
        k.m.terminate(k.b, Term::Br(b1));
        let w2 = k.m.call(b1, wave, vec![op101, bcond]);
        let s1 = k.m.select(b1, w1, k1, k0);
        let s2 = k.m.select(b1, w2, k1, k0);
        let sum = k.m.bin(b1, Bin::Add, s1, s2);
        k.m.call(b1, k.writes, vec![sum, k0]);
        k.m.terminate(b1, Term::Ret);
        k.m.optimise(ALL);
        assert_eq!(wave_calls(&k.m), 1, "wave ops must reuse once b -> b1 coalesces");
        k.m.write();

        // 2. Across a non-empty diamond join, `join` cannot reuse `b`'s wave op.
        let (mut k, wave) = build_wave_kit();
        let (k0, k1, k2, op101) = (k.m.i32(0), k.m.i32(1), k.m.i32(2), k.m.i32(101));
        let cond_src = k.m.call(k.b, k.reads, vec![k0, k0]);
        let bcond = k.m.cmp(k.b, pred::IULT, cond_src, k1);
        let w_pre = k.m.call(k.b, wave, vec![op101, bcond]);
        let (bt, bf, join) = (k.m.new_block(), k.m.new_block(), k.m.new_block());
        k.m.terminate(k.b, Term::CondBr(bcond, bt, bf));
        k.m.call(bt, k.writes, vec![k1, k0]);
        k.m.terminate(bt, Term::Br(join));
        k.m.call(bf, k.writes, vec![k2, k0]);
        k.m.terminate(bf, Term::Br(join));
        let w_join = k.m.call(join, wave, vec![op101, bcond]);
        let s_pre = k.m.select(join, w_pre, k1, k0);
        let s_join = k.m.select(join, w_join, k1, k0);
        let sum = k.m.bin(join, Bin::Add, s_pre, s_join);
        k.m.call(join, k.writes, vec![sum, k1]);
        k.m.terminate(join, Term::Ret);
        k.m.optimise(ALL);
        assert_eq!(wave_calls(&k.m), 2, "wave op in join must not reuse pre-branch wave op");
        k.m.write();
    }

    /// A module for [`RANGE`]: [`kit`] with `dx.op.binary.i32` (UMin 40,
    /// UMax 39), and values of any bits read from a buffer.
    struct RangeKit {
        k: Kit,
        binary: V,
        i32t: Ty,
    }

    fn range_kit() -> RangeKit {
        let mut k = kit();
        let i32t = k.m.int(32);
        let fty = k.m.func_ty(i32t, vec![i32t, i32t, i32t]);
        k.m.ptr(fty);
        let binary = k.m.function("dx.op.binary.i32", fty, Some(Attr::ReadNone), false);
        RangeKit { k, binary, i32t }
    }

    impl RangeKit {
        /// A value of any bits.
        fn any(&mut self, n: u32) -> V {
            let (a, b) = (self.k.m.i32(n), self.k.m.i32(0));
            self.k.m.call(self.k.b, self.k.reads, vec![a, b])
        }
        fn clamp(&mut self, block: usize, opcode: u32, x: V, k: u32) -> V {
            let (op, k) = (self.k.m.i32(opcode), self.k.m.i32(k));
            self.k.m.call(block, self.binary, vec![op, x, k])
        }
        fn and(&mut self, x: V, k: u32) -> V {
            let k = self.k.m.i32(k);
            self.k.m.bin(self.k.b, Bin::And, x, k)
        }
        fn keep(&mut self, block: usize, v: V) {
            let z = self.k.m.i32(0);
            self.k.m.call(block, self.k.writes, vec![v, z]);
        }
        /// The values stored, in order, after [`ALL`].
        fn run(mut self) -> (Module, Vec<V>) {
            self.k.m.terminate(self.k.b, Term::Ret);
            self.k.m.optimise(ALL);
            self.k.m.write();
            let kept = stores(&self.k.m, self.k.b).into_iter().map(|a| a[0]).collect();
            (self.k.m, kept)
        }
    }

    fn binary_calls(m: &Module) -> usize {
        m.blocks
            .iter()
            .flat_map(|b| &b.body)
            .filter(|&&i| {
                matches!(&m.insts[i as usize].op, Op::Call(f, _) if m.funcs[*f as usize].name == "dx.op.binary.i32")
            })
            .count()
    }

    fn is_clamp(m: &Module, v: V) -> bool {
        matches!(v, V::Inst(i) if matches!(&m.insts[i as usize].op,
            Op::Call(f, _) if m.funcs[*f as usize].name == "dx.op.binary.i32"))
    }

    #[test]
    fn range_folds_clamps_of_bounded_values() {
        let mut r = range_kit();
        let b = r.k.b;
        let x = r.any(0);
        // (x & 0xffff) * 16 + 12 <= 0x10_000c: the buffer offset bound.
        let m = r.and(x, 0xffff);
        let four = r.k.m.i32(4);
        let s = r.k.m.bin(b, Bin::Shl, m, four);
        let twelve = r.k.m.i32(12);
        let off = r.k.m.bin(b, Bin::Add, s, twelve);
        let c = r.clamp(b, 40, off, 0x7fff_ffc0);
        r.keep(b, c);
        // A constant: no `FOLD` of calls, `RANGE` gives it.
        let hundred = r.k.m.i32(100);
        let c = r.clamp(b, 40, hundred, 0x1f_ffff);
        r.keep(b, c);
        // At the bound exactly.
        let y = r.any(1);
        let m = r.and(y, 0x1f_ffff);
        let c = r.clamp(b, 40, m, 0x1f_ffff);
        r.keep(b, c);
        // x >> 13 <= 524287 <= 999999.
        let thirteen = r.k.m.i32(13);
        let sh = r.k.m.bin(b, Bin::LShr, x, thirteen);
        let c = r.clamp(b, 40, sh, 999_999);
        r.keep(b, c);
        // Widened from 8 bits: <= 255.
        let i8t = r.k.m.int(8);
        let t = r.k.m.cast(b, Cast::Trunc, y, i8t);
        let i32t = r.i32t;
        let z = r.k.m.cast(b, Cast::ZExt, t, i32t);
        let c = r.clamp(b, 40, z, 255);
        r.keep(b, c);
        // UMax of a value at or above the bound: the value.
        let m = r.and(y, 0xff);
        let one = r.k.m.i32(0x100);
        let o = r.k.m.bin(b, Bin::Or, m, one);
        let c = r.clamp(b, 39, o, 0x100);
        r.keep(b, c);
        // A clamp of a clamp: the inner bound holds.
        let c1 = r.clamp(b, 40, x, 1000);
        let c2 = r.clamp(b, 40, c1, 2000);
        r.keep(b, c2);
        let (m, kept) = r.run();
        assert_eq!(kept.len(), 7);
        assert!(!is_clamp(&m, kept[0]), "bounded offset keeps no clamp");
        assert_eq!(m.int_k(kept[1]), Some((32, 100)));
        for (n, &v) in kept[2..6].iter().enumerate() {
            assert!(!is_clamp(&m, v), "store {} keeps a clamp", n + 2);
        }
        assert!(is_clamp(&m, kept[6]), "the inner clamp stays");
        assert_eq!(binary_calls(&m), 1);
    }

    #[test]
    fn range_keeps_clamps_of_values_that_may_exceed() {
        let mut r = range_kit();
        let b = r.k.b;
        let x = r.any(0);
        let y = r.any(1);
        // Any value.
        let c = r.clamp(b, 40, x, 0x7fff_ffc0);
        r.keep(b, c);
        // One past the bound.
        let m = r.and(x, 0x3f_ffff);
        let c = r.clamp(b, 40, m, 0x1f_ffff);
        r.keep(b, c);
        // x >> 12 reaches 1048575 > 999999.
        let twelve = r.k.m.i32(12);
        let sh = r.k.m.bin(b, Bin::LShr, x, twelve);
        let c = r.clamp(b, 40, sh, 999_999);
        r.keep(b, c);
        // A shift that may carry bits out: any value.
        let m = r.and(x, 0x0fff_ffff);
        let eight = r.k.m.i32(8);
        let s = r.k.m.bin(b, Bin::Shl, m, eight);
        let c = r.clamp(b, 40, s, 0x7fff_ffc0);
        r.keep(b, c);
        // A sum that may wrap: any value.
        let mx = r.and(x, 0x8000_0000);
        let my = r.and(y, 0x8000_0000);
        let s = r.k.m.bin(b, Bin::Add, mx, my);
        let c = r.clamp(b, 40, s, 0x7fff_ffc0);
        r.keep(b, c);
        // Widened with its sign: any value.
        let i8t = r.k.m.int(8);
        let t = r.k.m.cast(b, Cast::Trunc, y, i8t);
        let i32t = r.i32t;
        let z = r.k.m.cast(b, Cast::SExt, t, i32t);
        let c = r.clamp(b, 40, z, 255);
        r.keep(b, c);
        // UMax below the operand's top.
        let m = r.and(y, 0xff);
        let c = r.clamp(b, 39, m, 0x10);
        r.keep(b, c);
        let (m, kept) = r.run();
        assert_eq!(kept.len(), 7);
        for (n, &v) in kept.iter().enumerate() {
            assert!(is_clamp(&m, v), "store {n} lost its clamp");
        }
    }

    #[test]
    fn range_folds_wrap_guard_only_when_sum_cannot_wrap() {
        // `lower.rs` `shifted`: b = off + shift; select(b < shift, off, b).
        let guard = |off_mask: u32, shift_mask: Option<u32>| {
            let mut r = range_kit();
            let b = r.k.b;
            let x = r.any(0);
            let y = r.any(1);
            let off = r.and(x, off_mask);
            let shift = match shift_mask {
                Some(m) => r.and(y, m),
                None => y,
            };
            let sum = r.k.m.bin(b, Bin::Add, off, shift);
            let wrapped = r.k.m.cmp(b, pred::IULT, sum, shift);
            let v = r.k.m.select(b, wrapped, off, sum);
            r.keep(b, v);
            let (m, kept) = r.run();
            let is_sum = matches!(kept[0], V::Inst(i) if matches!(m.insts[i as usize].op, Op::Bin(Bin::Add, ..)));
            // Otherwise the guard stays, as `umax(sum, off)`.
            let is_umax = binary_ops(&m, b, 39) == 1 && selects_and_cmps(&m, b) == (0, 0);
            assert!(is_sum != is_umax, "the sum or its guard, as UMax");
            is_sum
        };
        // A dynamic offset (bounded by a mask): the guard goes as well.
        assert!(guard(0x7fff_ffc0, Some(0xf)), "bounded offset and shift");
        assert!(guard(0xffff_ff00, Some(0xff)), "sum reaches 2^32 - 1 exactly");
        assert!(!guard(0xffff_ff00, Some(0x1ff)), "sum may pass 2^32");
        assert!(!guard(0x7fff_ffc0, None), "a shift of any value");
        assert!(!guard(0xffff_ffff, Some(0x80)), "any offset");
    }

    #[test]
    fn range_joins_union_and_loops_stay_unbounded() {
        let mut r = range_kit();
        let i32t = r.i32t;
        let entry = r.k.b;
        let x = r.any(0);
        // A diamond of two bounded values: their union.
        let (t, f, j) = (r.k.m.new_block(), r.k.m.new_block(), r.k.m.new_block());
        let zero = r.k.m.i32(0);
        let c = r.k.m.cmp(entry, pred::EQ, x, zero);
        r.k.m.terminate(entry, Term::CondBr(c, t, f));
        let a = r.k.m.i32(40);
        let bv = r.k.m.i32(90);
        r.k.m.terminate(t, Term::Br(j));
        r.k.m.terminate(f, Term::Br(j));
        let p = r.k.m.phi(j, i32t);
        r.k.m.set_phi(p, vec![(a, t), (bv, f)]);
        let c90 = r.clamp(j, 40, p, 90);
        let c89 = r.clamp(j, 40, p, 89);
        // A loop counter: its back edge says nothing.
        let (head, exit) = (r.k.m.new_block(), r.k.m.new_block());
        r.k.m.terminate(j, Term::Br(head));
        let i = r.k.m.phi(head, i32t);
        let one = r.k.m.i32(1);
        let next = r.k.m.bin(head, Bin::Add, i, one);
        let ci = r.clamp(head, 40, i, 0x7fff_ffc0);
        r.keep(head, ci);
        let ten = r.k.m.i32(10);
        let more = r.k.m.cmp(head, pred::IULT, next, ten);
        r.k.m.terminate(head, Term::CondBr(more, head, exit));
        r.k.m.set_phi(i, vec![(zero, j), (next, head)]);
        r.keep(exit, c90);
        r.keep(exit, c89);
        // A select between bounded values: their union.
        let m = r.and(x, 15);
        let hundred = r.k.m.i32(100);
        let s = r.k.m.select(exit, c, m, hundred);
        let cs = r.clamp(exit, 40, s, 100);
        r.keep(exit, cs);
        r.k.m.terminate(exit, Term::Ret);
        r.k.m.optimise(ALL);
        r.k.m.write();
        let m = &r.k.m;
        let head_kept = stores(m, head);
        assert_eq!(head_kept.len(), 1);
        assert!(is_clamp(m, head_kept[0][0]), "loop counter keeps its clamp");
        let exit_kept: Vec<V> = stores(m, exit).into_iter().map(|a| a[0]).collect();
        assert_eq!(exit_kept.len(), 3);
        assert!(!is_clamp(m, exit_kept[0]), "join of 40 and 90 is within 90");
        assert!(is_clamp(m, exit_kept[1]), "join of 40 and 90 may pass 89");
        assert!(!is_clamp(m, exit_kept[2]), "select of <= 15 and 100 is within 100");
    }

    #[test]
    fn span_cmp_decides_only_what_every_pair_decides() {
        let all = u64::from(u32::MAX);
        assert_eq!(span_cmp(pred::IULT, (0, 9), (10, 20), all), Some(true));
        assert_eq!(span_cmp(pred::IULT, (0, 10), (10, 20), all), None);
        assert_eq!(span_cmp(pred::IULT, (20, 30), (10, 20), all), Some(false));
        assert_eq!(span_cmp(pred::IULE, (0, 10), (10, 20), all), Some(true));
        assert_eq!(span_cmp(pred::IUGT, (21, 30), (10, 20), all), Some(true));
        assert_eq!(span_cmp(pred::IUGE, (0, 5), (6, 6), all), Some(false));
        assert_eq!(span_cmp(pred::EQ, (0, 5), (6, 9), all), Some(false));
        assert_eq!(span_cmp(pred::NE, (7, 7), (7, 7), all), Some(false));
        assert_eq!(span_cmp(pred::EQ, (0, 7), (7, 7), all), None);
        // Signed: only with both signs clear.
        assert_eq!(span_cmp(pred::SLT, (0, 9), (10, 20), all), Some(true));
        assert_eq!(span_cmp(pred::SLT, (0, 9), (10, all), all), None);
        assert_eq!(span_cmp(pred::SGT, (0x8000_0000, all), (0, 1), all), None);
    }

    /// A module for [`HOIST`]: the host's table of view shifts (`t253`), a
    /// writable buffer (`u1`), `dx.op.binary.i32` and the raw reads and
    /// stores of [`Shader`](crate::emit::shader) code.
    struct HoistKit {
        m: Module,
        i32t: Ty,
        entry: usize,
        table: V,
        uav: V,
        load: V,
        store: V,
        binary: V,
        heap: V,
        ann: V,
        props_ty: Ty,
        /// A view the program only reads (`t2`), and `dx.op.textureStore.i32`
        /// with a texture (`u3`) to store to.
        srv: V,
        tex_store: V,
        texture: V,
    }

    fn hoist_kit() -> HoistKit {
        let mut m = Module::default();
        let void = m.void();
        let i1t = m.int(1);
        let i8t = m.int(8);
        let i32t = m.int(32);
        let bind_ty = m.named_struct("dx.types.ResBind", vec![i32t, i32t, i32t, i8t]);
        let props_ty = m.named_struct("dx.types.ResourceProperties", vec![i32t, i32t]);
        let ptr_i8 = m.ptr(i8t);
        let handle_ty = m.named_struct("dx.types.Handle", vec![ptr_i8]);
        let res_ret = m.named_struct("dx.types.ResRet.i32", vec![i32t, i32t, i32t, i32t, i32t]);
        let main_ty = m.func_ty(void, vec![]);
        m.ptr(main_ty);
        m.function("main", main_ty, None, true);
        let bind_fty = m.func_ty(handle_ty, vec![i32t, bind_ty, i32t, i1t]);
        m.ptr(bind_fty);
        let bind = m.function("dx.op.createHandleFromBinding", bind_fty, Some(Attr::ReadNone), false);
        let ann_fty = m.func_ty(handle_ty, vec![i32t, handle_ty, props_ty]);
        m.ptr(ann_fty);
        let ann = m.function("dx.op.annotateHandle", ann_fty, Some(Attr::ReadNone), false);
        let load_fty = m.func_ty(res_ret, vec![i32t, handle_ty, i32t, i32t, i8t, i32t]);
        m.ptr(load_fty);
        let load = m.function("dx.op.rawBufferLoad.i32", load_fty, Some(Attr::ReadOnly), false);
        let store_fty =
            m.func_ty(void, vec![i32t, handle_ty, i32t, i32t, i32t, i32t, i32t, i32t, i8t, i32t]);
        m.ptr(store_fty);
        let store = m.function("dx.op.rawBufferStore.i32", store_fty, Some(Attr::NoUnwind), false);
        let bin_fty = m.func_ty(i32t, vec![i32t, i32t, i32t]);
        m.ptr(bin_fty);
        let binary = m.function("dx.op.binary.i32", bin_fty, Some(Attr::ReadNone), false);
        let heap_fty = m.func_ty(handle_ty, vec![i32t, i32t, i1t, i1t]);
        m.ptr(heap_fty);
        let heap = m.function("dx.op.createHandleFromHeap", heap_fty, Some(Attr::ReadNone), false);
        let tex_fty = m.func_ty(
            void,
            vec![i32t, handle_ty, i32t, i32t, i32t, i32t, i32t, i32t, i32t, i8t],
        );
        m.ptr(tex_fty);
        let tex_store =
            m.function("dx.op.textureStore.i32", tex_fty, Some(Attr::NoUnwind), false);
        let entry = m.new_block();
        let handle = |m: &mut Module, slot: u32, space: u32, class: u8| {
            let (r, s, c) = (m.i32(slot), m.i32(space), m.i8(class));
            let b = m.aggregate(bind_ty, &[r, r, s, c]);
            let (op, f) = (m.i32(217), m.bool(false));
            let h = m.call(entry, bind, vec![op, b, r, f]);
            let (op, k11, k0) = (m.i32(216), m.i32(11), m.i32(0));
            let props = m.aggregate(props_ty, &[k11, k0]);
            m.call(entry, ann, vec![op, h, props])
        };
        let table = handle(&mut m, u32::from(SLOT_SHIFTS), ROOT_CBV_SPACE, 0);
        let uav = handle(&mut m, 1, 0, 1);
        let srv = handle(&mut m, 2, 0, 0);
        let texture = handle(&mut m, 3, 0, 1);
        HoistKit {
            m,
            i32t,
            entry,
            table,
            uav,
            load,
            store,
            binary,
            heap,
            ann,
            props_ty,
            srv,
            tex_store,
            texture,
        }
    }

    impl HoistKit {
        /// A read of `h` at byte `off`, in `block`: its first dword.
        fn read(&mut self, block: usize, h: V, off: V) -> V {
            let (op, u, mask, align) =
                (self.m.i32(139), self.m.undef(self.i32t), self.m.i8(1), self.m.i32(4));
            let r = self.m.call(block, self.load, vec![op, h, off, u, mask, align]);
            self.m.extract(block, r, 0)
        }
        /// `shader.rs` `shift_at`: the dword of the host's table at slot
        /// `index`, clamped into the table, in `block`.
        fn shift_at(&mut self, block: usize, index: V) -> V {
            let (op, last) = (self.m.i32(40), self.m.i32(SLOT_STRIDES_COUNT - 1));
            let slot = self.m.call(block, self.binary, vec![op, index, last]);
            let two = self.m.i32(2);
            let byte = self.m.bin(block, Bin::Shl, slot, two);
            let table = self.table;
            self.read(block, table, byte)
        }
        /// `shader.rs` `heap_handle` of a view at heap `index` (clamped into
        /// the heap) in `block`, annotated; and a read through it.
        fn heap_read(&mut self, block: usize, index: V) -> (V, V) {
            let (umin, limit) = (self.m.i32(40), self.m.i32(1_000_000));
            let binary = self.binary;
            let index = self.m.call(block, binary, vec![umin, index, limit]);
            let (op, f) = (self.m.i32(218), self.m.bool(false));
            let heap = self.heap;
            let h = self.m.call(block, heap, vec![op, index, f, f]);
            let (op, k11, k0) = (self.m.i32(216), self.m.i32(11), self.m.i32(0));
            let props = self.m.aggregate(self.props_ty, &[k11, k0]);
            let ann = self.ann;
            let h = self.m.call(block, ann, vec![op, h, props]);
            let off = self.m.i32(0);
            (h, self.read(block, h, off))
        }
        /// The heap handles (`createHandleFromHeap`) of `block`.
        fn heap_handles(&self, block: usize) -> usize {
            let V::Func(heap) = self.heap else { unreachable!() };
            self.m.blocks[block]
                .body
                .iter()
                .filter(|&&i| matches!(self.m.insts[i as usize].op, Op::Call(f, _) if f == heap))
                .count()
        }
        /// A value of any bits, read from the writable buffer in `block`.
        fn any(&mut self, block: usize, n: u32) -> V {
            let (uav, off) = (self.uav, self.m.i32(n * 4));
            self.read(block, uav, off)
        }
        fn keep(&mut self, block: usize, v: V) {
            let (op, off, u, mask, align) =
                (self.m.i32(140), self.m.i32(0), self.m.undef(self.i32t), self.m.i8(1), self.m.i32(4));
            let uav = self.uav;
            self.m.call(block, self.store, vec![op, uav, off, u, v, v, v, v, mask, align]);
        }
        /// Keeps `v` by a store to the texture: no buffer store.
        fn keep_tex(&mut self, block: usize, v: V) {
            let (op, zero, mask) = (self.m.i32(67), self.m.i32(0), self.m.i8(1));
            let (tex, texture) = (self.tex_store, self.texture);
            self.m.call(block, tex, vec![op, texture, zero, zero, zero, v, v, v, v, mask]);
        }
        /// The blocks of the reads the texture stores of `block` keep.
        fn kept_tex(&self, block: usize) -> Vec<usize> {
            stores(&self.m, block).into_iter().map(|a| self.block_of(a[5])).collect()
        }
        /// A loop `head` (a counter from 0 below 10) branched to from
        /// `from`, leaving to `exit`; `latch` is `head` unless given.
        fn counter(&mut self, from: usize, head: usize, latch: usize, exit: usize) -> V {
            self.m.terminate(from, Term::Br(head));
            let i = self.m.phi(head, self.i32t);
            let (zero, one, ten) = (self.m.i32(0), self.m.i32(1), self.m.i32(10));
            let next = self.m.bin(latch, Bin::Add, i, one);
            let more = self.m.cmp(latch, pred::IULT, next, ten);
            self.m.terminate(latch, Term::CondBr(more, head, exit));
            self.m.set_phi(i, vec![(zero, from), (next, latch)]);
            i
        }
        /// The block whose body holds the table read `v` (an extract of it).
        fn block_of(&self, v: V) -> usize {
            let V::Inst(e) = v else { panic!("not an instruction") };
            let Op::Extract(V::Inst(r), _) = self.m.insts[e as usize].op else {
                panic!("not an extract")
            };
            (0..self.m.blocks.len())
                .find(|&b| self.m.blocks[b].body.contains(&r))
                .expect("read kept")
        }
    }

    use crate::emit::shader::SLOT_STRIDES_COUNT;

    /// The reads, clamps and shifts of `block`.
    fn chain_ops(m: &Module, block: usize) -> (usize, usize, usize) {
        let (mut reads, mut clamps, mut shifts) = (0, 0, 0);
        for &i in &m.blocks[block].body {
            match &m.insts[i as usize].op {
                Op::Call(f, _) if m.funcs[*f as usize].name.starts_with("dx.op.rawBufferLoad") => {
                    reads += 1
                }
                Op::Call(f, _) if m.funcs[*f as usize].name == "dx.op.binary.i32" => clamps += 1,
                Op::Bin(Bin::Shl, ..) => shifts += 1,
                _ => {}
            }
        }
        (reads, clamps, shifts)
    }

    #[test]
    fn hoist_moves_loop_invariant_table_reads_to_the_preheader() {
        let mut k = hoist_kit();
        let entry = k.entry;
        // A slot read before the loop (from a buffer the loop may write).
        let slot = k.any(entry, 3);
        let (head, exit) = (k.m.new_block(), k.m.new_block());
        let i = k.counter(entry, head, head, exit);
        let invariant = k.shift_at(head, slot);
        k.keep(head, invariant);
        // Varying: the slot is the counter.
        let varying = k.shift_at(head, i);
        k.keep(head, varying);
        k.m.terminate(exit, Term::Ret);
        k.m.optimise(ALL);
        k.m.write();
        let kept: Vec<V> = stores(&k.m, head).into_iter().map(|a| a[4]).collect();
        assert_eq!(kept.len(), 2, "both stores stay in the loop");
        assert_eq!(k.block_of(kept[0]), entry, "invariant read made in the preheader");
        assert_eq!(k.block_of(kept[1]), head, "read at the counter stays in the loop");
        // Entry: the writable buffer's read and the table's, its clamp and
        // shift; the loop: the varying read, its clamp and shift.
        assert_eq!(chain_ops(&k.m, entry), (2, 1, 1));
        assert_eq!(chain_ops(&k.m, head), (1, 1, 1));
    }

    #[test]
    fn hoist_keeps_reads_of_writable_buffers_and_loops_without_preheader() {
        let mut k = hoist_kit();
        let entry = k.entry;
        let x = k.any(entry, 0);
        // `entry` branches to the loop and around it: no plain way in.
        let (around, head, exit) = (k.m.new_block(), k.m.new_block(), k.m.new_block());
        let zero = k.m.i32(0);
        let c = k.m.cmp(entry, pred::EQ, x, zero);
        k.m.terminate(entry, Term::CondBr(c, head, around));
        // A store: `around` stays a block of its own (no select of the
        // counter's start, `fold_simple_diamonds`, makes `entry` the
        // preheader).
        k.keep(around, x);
        k.m.terminate(around, Term::Br(head));
        let i = k.m.phi(head, k.i32t);
        let (one, ten) = (k.m.i32(1), k.m.i32(10));
        let next = k.m.bin(head, Bin::Add, i, one);
        let more = k.m.cmp(head, pred::IULT, next, ten);
        k.m.terminate(head, Term::CondBr(more, head, exit));
        k.m.set_phi(i, vec![(zero, entry), (one, around), (next, head)]);
        let table = k.shift_at(head, x);
        k.keep(head, table);
        k.m.terminate(exit, Term::Ret);
        k.m.optimise(ALL);
        k.m.write();
        let kept: Vec<V> = stores(&k.m, head).into_iter().map(|a| a[4]).collect();
        assert_eq!(k.block_of(kept[0]), head, "no preheader: the read stays");

        // A read of the writable buffer the loop stores to stays.
        let mut k = hoist_kit();
        let entry = k.entry;
        let (head, exit) = (k.m.new_block(), k.m.new_block());
        k.counter(entry, head, head, exit);
        let w = k.any(head, 5);
        k.keep(head, w);
        k.m.terminate(exit, Term::Ret);
        k.m.optimise(ALL);
        k.m.write();
        let kept: Vec<V> = stores(&k.m, head).into_iter().map(|a| a[4]).collect();
        assert_eq!(k.block_of(kept[0]), head, "a writable buffer's read stays");
    }

    #[test]
    fn hoist_leaves_nested_loops_as_far_as_the_index_allows() {
        let mut k = hoist_kit();
        let entry = k.entry;
        let slot = k.any(entry, 0);
        let (outer, inner_pre, inner, latch, exit) =
            (k.m.new_block(), k.m.new_block(), k.m.new_block(), k.m.new_block(), k.m.new_block());
        // outer: j; inner_pre -> inner (i) -> latch -> outer | exit.
        let j = k.m.phi(outer, k.i32t);
        let (zero, one, ten) = (k.m.i32(0), k.m.i32(1), k.m.i32(10));
        k.m.terminate(entry, Term::Br(outer));
        k.m.terminate(outer, Term::Br(inner_pre));
        let jk = k.m.bin(inner_pre, Bin::Add, j, one);
        k.counter(inner_pre, inner, inner, latch);
        let both = k.shift_at(inner, slot);
        k.keep(inner, both);
        let of_j = k.shift_at(inner, jk);
        k.keep(inner, of_j);
        let next = k.m.bin(latch, Bin::Add, j, one);
        let more = k.m.cmp(latch, pred::IULT, next, ten);
        k.m.terminate(latch, Term::CondBr(more, outer, exit));
        k.m.set_phi(j, vec![(zero, entry), (next, latch)]);
        k.m.terminate(exit, Term::Ret);
        // The pass alone: the CFG clean-up would fold the plain branches.
        assert!(k.m.hoist(true));
        let kept: Vec<V> = stores(&k.m, inner).into_iter().map(|a| a[4]).collect();
        assert_eq!(k.block_of(kept[0]), entry, "invariant in both loops: before the outer");
        assert_eq!(k.block_of(kept[1]), inner_pre, "varies with the outer loop: before the inner");
        assert!(!k.m.hoist(true), "nothing more to move");
        k.m.optimise(ALL);
        k.m.write();
    }

    #[test]
    fn hoist_in_large_shaders_moves_only_reads_every_iteration_runs() {
        let build = |pad: usize| {
            let mut k = hoist_kit();
            let entry = k.entry;
            let slot = k.any(entry, 0);
            let (head, side, latch, exit) =
                (k.m.new_block(), k.m.new_block(), k.m.new_block(), k.m.new_block());
            k.m.terminate(entry, Term::Br(head));
            let i = k.m.phi(head, k.i32t);
            let (zero, one, ten) = (k.m.i32(0), k.m.i32(1), k.m.i32(10));
            let every = k.shift_at(head, slot);
            k.keep(head, every);
            let c = k.m.cmp(head, pred::EQ, i, zero);
            k.m.terminate(head, Term::CondBr(c, side, latch));
            let branch = k.shift_at(side, slot);
            k.keep(side, branch);
            k.m.terminate(side, Term::Br(latch));
            let next = k.m.bin(latch, Bin::Add, i, one);
            let more = k.m.cmp(latch, pred::IULT, next, ten);
            k.m.terminate(latch, Term::CondBr(more, head, exit));
            k.m.set_phi(i, vec![(zero, entry), (next, latch)]);
            let mut last = exit;
            for _ in 0..pad {
                let b = k.m.new_block();
                k.m.terminate(last, Term::Br(b));
                last = b;
            }
            k.m.terminate(last, Term::Ret);
            assert!(k.m.hoist(true));
            let at = |k: &HoistKit, b: usize| k.block_of(stores(&k.m, b)[0][4]);
            (at(&k, head), at(&k, side), entry, side)
        };
        let (every, branch, entry, _) = build(0);
        assert_eq!((every, branch), (entry, entry), "small shader: both reads move");
        let (every, branch, entry, side) = build(CHEAP_REUSE_BLOCK_THRESHOLD + 1);
        assert_eq!(every, entry, "large shader: the read every iteration runs moves");
        assert_eq!(branch, side, "large shader: the read in a branch stays");
    }

    #[test]
    fn hoistable_op_refuses_division_and_variable_shifts() {
        let mut k = hoist_kit();
        let entry = k.entry;
        let x = k.any(entry, 0);
        let (two, forty) = (k.m.i32(2), k.m.i32(40));
        let inst = |v: V| match v {
            V::Inst(i) => i,
            _ => unreachable!(),
        };
        let shl2 = k.m.bin(entry, Bin::Shl, x, two);
        let shl40 = k.m.bin(entry, Bin::Shl, x, forty);
        let shlx = k.m.bin(entry, Bin::Shl, x, x);
        let div = k.m.bin(entry, Bin::UDiv, x, two);
        let add = k.m.bin(entry, Bin::Add, x, two);
        assert!(k.m.hoistable_op(inst(shl2)));
        assert!(!k.m.hoistable_op(inst(shl40)), "shift past the width is poison");
        assert!(!k.m.hoistable_op(inst(shlx)), "shift by a value may pass the width");
        assert!(!k.m.hoistable_op(inst(div)), "division by zero is undefined");
        assert!(k.m.hoistable_op(inst(add)));
        assert!(!k.m.hoistable_op(inst(x)), "an extract of a read is not moved alone");
    }

    /// A small loop's heap handles of an index made before it move to the
    /// preheader where there are at most [`HOIST_HANDLE_MAX`] of them; one of
    /// an index the loop changes, one in a branch inside the loop, all those
    /// of a loop with more, and those of a loop of more than
    /// [`HOIST_HANDLE_MAX_BLOCKS`] blocks stay. The reads through them stay
    /// where they were.
    #[test]
    fn hoist_moves_few_invariant_heap_handles_out_of_small_loops() {
        // entry -> head (handles, branch) -> side -> pad.. -> latch -> head | exit
        let build = |invariant: usize, pad: usize| {
            let mut k = hoist_kit();
            let entry = k.entry;
            let slots: Vec<V> = (0..invariant as u32 + 1).map(|n| k.any(entry, n)).collect();
            let (head, side, latch, exit) =
                (k.m.new_block(), k.m.new_block(), k.m.new_block(), k.m.new_block());
            k.m.terminate(entry, Term::Br(head));
            let i = k.m.phi(head, k.i32t);
            let (zero, one, ten) = (k.m.i32(0), k.m.i32(1), k.m.i32((pad as u32 + 10).max(10)));
            for &slot in &slots[..invariant] {
                let (_, r) = k.heap_read(head, slot);
                k.keep(head, r);
            }
            // Varying: the index is the counter.
            let (_, r) = k.heap_read(head, i);
            k.keep(head, r);
            let c = k.m.cmp(head, pred::EQ, i, zero);
            k.m.terminate(head, Term::CondBr(c, side, latch));
            // Only some iterations: in a branch.
            let (_, r) = k.heap_read(side, slots[invariant]);
            k.keep(side, r);
            // `pad` diamonds that each store (two blocks each, none fused).
            let mut last = side;
            let pad_cond = k.any(entry, 99);
            for n in 0..pad as u32 {
                let (arm, join) = (k.m.new_block(), k.m.new_block());
                let kn = k.m.i32(n);
                let c = k.m.cmp(last, pred::EQ, pad_cond, kn);
                k.m.terminate(last, Term::CondBr(c, arm, join));
                k.keep(arm, kn);
                k.m.terminate(arm, Term::Br(join));
                last = join;
            }
            k.m.terminate(last, Term::Br(latch));
            let next = k.m.bin(latch, Bin::Add, i, one);
            let more = k.m.cmp(latch, pred::IULT, next, ten);
            k.m.terminate(latch, Term::CondBr(more, head, exit));
            k.m.set_phi(i, vec![(zero, entry), (next, latch)]);
            k.m.terminate(exit, Term::Ret);
            k.m.optimise(ALL);
            k.m.write();
            (k.heap_handles(entry), k.heap_handles(head), k.heap_handles(side))
        };
        // One invariant handle: it moves; the counter's and the branch's stay.
        assert_eq!(build(1, 0), (1, 1, 1));
        // Two move; three are more than the cap: none moves.
        assert_eq!(build(2, 0), (2, 1, 1));
        assert_eq!(build(HOIST_HANDLE_MAX + 1, 0), (0, HOIST_HANDLE_MAX + 2, 1));
        // A loop of more than eight blocks (3 + 2 x 4) keeps its handles.
        assert_eq!(build(1, HOIST_HANDLE_MAX_BLOCKS / 2), (0, 2, 1));
    }

    /// A loop reading the read-only view at an offset made in the loop of
    /// a value read before it, and at the counter; each kept by a texture
    /// store, and with `buffer_store` one store to a buffer after the loop.
    fn title_read_loop(buffer_store: bool) -> (HoistKit, usize, usize) {
        let mut k = hoist_kit();
        let entry = k.entry;
        let srv = k.srv;
        let zero = k.m.i32(0);
        let base = k.read(entry, srv, zero);
        let (head, exit) = (k.m.new_block(), k.m.new_block());
        let i = k.counter(entry, head, head, exit);
        let sixteen = k.m.i32(16);
        let off = k.m.bin(head, Bin::Add, base, sixteen);
        let invariant = k.read(head, srv, off);
        k.keep_tex(head, invariant);
        let varying = k.read(head, srv, i);
        k.keep_tex(head, varying);
        if buffer_store {
            k.keep(exit, base);
        }
        k.m.terminate(exit, Term::Ret);
        (k, entry, head)
    }

    /// [`HOIST`] of the title's reads: in a program that stores only to
    /// textures, a read every iteration runs of a place no iteration
    /// changes is made before the loop, with the sum of its offset; one at
    /// the counter stays. A store to any buffer keeps both, and so does a
    /// round other than the first.
    #[test]
    fn hoist_moves_title_reads_where_the_program_stores_to_no_buffer() {
        let (mut k, entry, head) = title_read_loop(false);
        k.m.optimise(ALL);
        k.m.write();
        assert_eq!(k.kept_tex(head), vec![entry, head], "texture stores alias no buffer read");
        assert_eq!(chain_ops(&k.m, head).0, 1, "only the counter's read stays");

        let (mut k, _, head) = title_read_loop(true);
        k.m.optimise(ALL);
        k.m.write();
        assert_eq!(k.kept_tex(head), vec![head, head], "a buffer store keeps the reads");

        let (mut k, entry, head) = title_read_loop(false);
        assert!(!k.m.hoist(false), "not the first round: the title's reads stay");
        assert!(k.m.hoist(true));
        assert_eq!(k.kept_tex(head), vec![entry, head]);
    }

    #[test]
    fn range_bounds_thread_id_wave_lane_and_countbits() {
        let mut r = range_kit();
        r.k.m.host_threads = Some([64, 1, 1]);
        r.k.m.wave_size = Some(32);
        let b = r.k.b;
        let i32t = r.i32t;
        let ft2 = r.k.m.func_ty(i32t, vec![i32t, i32t]);
        let ft1 = r.k.m.func_ty(i32t, vec![i32t]);
        let tid_f = r.k.m.function("dx.op.threadIdInGroup.i32", ft2, Some(Attr::ReadNone), false);
        let lane_f = r.k.m.function("dx.op.waveGetLaneIndex", ft1, Some(Attr::ReadNone), false);
        let bits_f = r.k.m.function("dx.op.unaryBits.i32", ft2, Some(Attr::ReadNone), false);
        let (op95, zero, op112, op31) = (r.k.m.i32(95), r.k.m.i32(0), r.k.m.i32(112), r.k.m.i32(31));
        let tid = r.k.m.call(b, tid_f, vec![op95, zero]);
        let lane = r.k.m.call(b, lane_f, vec![op112]);
        let any = r.any(0);
        let cb = r.k.m.call(b, bits_f, vec![op31, any]);
        let stride = r.k.m.i32(16);
        let off = r.k.m.bin(b, Bin::Mul, tid, stride);
        let c1 = r.clamp(b, 40, off, 0x7fff_ffc0);
        let c2 = r.clamp(b, 40, lane, 31);
        let c3 = r.clamp(b, 40, cb, 32);
        r.keep(b, c1);
        r.keep(b, c2);
        r.keep(b, c3);
        r.k.m.terminate(b, Term::Ret);
        r.k.m.optimise(ALL);
        r.k.m.write();
        let kept: Vec<V> = stores(&r.k.m, b).into_iter().map(|s| s[0]).collect();
        assert_eq!(kept, vec![off, lane, cb]);
    }

    #[test]
    fn range_refines_spans_from_dominating_branch() {
        let mut r = range_kit();
        let entry = r.k.b;
        let then_b = r.k.m.new_block();
        let exit = r.k.m.new_block();
        let x = r.any(0);
        let limit = r.k.m.i32(1024);
        let lt = r.k.m.cmp(entry, pred::IULT, x, limit);
        r.k.m.terminate(entry, Term::CondBr(lt, then_b, exit));
        let stride = r.k.m.i32(16);
        let off = r.k.m.bin(then_b, Bin::Mul, x, stride);
        let clamped = r.clamp(then_b, 40, off, 0x7fff_ffc0);
        r.keep(then_b, clamped);
        r.k.m.terminate(then_b, Term::Br(exit));
        r.k.m.terminate(exit, Term::Ret);
        r.k.m.optimise(ALL);
        r.k.m.write();
        // Inside `x < 1024`, `x * 16 <= 16368 <= 0x7fff_ffc0`, so the UMin clamp folds away.
        let kept: Vec<V> = stores(&r.k.m, then_b).into_iter().map(|s| s[0]).collect();
        assert_eq!(kept, vec![off]);
    }

    #[test]
    fn hoist_moves_invariant_cbuffer_load_legacy_even_with_buffer_stores() {
        let mut k = hoist_kit();
        let entry = k.entry;
        let i32t = k.i32t;
        let i8t = k.m.int(8);
        let p8 = k.m.ptr(i8t);
        let ht = k.m.named_struct("dx.types.Handle", vec![p8]);
        let cbv_ret = k.m.named_struct("dx.types.CBufRet.i32", vec![i32t, i32t, i32t, i32t]);
        let cbv_ft = k.m.func_ty(cbv_ret, vec![i32t, ht, i32t]);
        let cbv_f = k.m.function("dx.op.cbufferLoadLegacy.i32", cbv_ft, Some(Attr::ReadOnly), false);
        let (head, exit) = (k.m.new_block(), k.m.new_block());
        let i = k.counter(entry, head, head, exit);
        let (op59, slot) = (k.m.i32(59), k.m.i32(4));
        let cbv_h = k.srv;
        let load = k.m.call(head, cbv_f, vec![op59, cbv_h, slot]);
        let val = k.m.extract(head, load, 0);
        let sum = k.m.bin(head, Bin::Add, val, i);
        // Buffer store inside loop: CBV is still hardware read-only and must hoist.
        k.keep(head, sum);
        k.m.terminate(exit, Term::Ret);
        k.m.optimise(ALL);
        k.m.write();
        let is_cbv = |inst: u32| {
            matches!(k.m.insts[inst as usize].op, Op::Call(f, _) if k.m.funcs[f as usize].name == "dx.op.cbufferLoadLegacy.i32")
        };
        assert!(k.m.blocks[entry].body.iter().copied().any(is_cbv));
        assert!(!k.m.blocks[head].body.iter().copied().any(is_cbv));
    }

    /// One place of the read-only view read in both arms of a branch in the
    /// loop is read once, before it; a place read in one arm only (a read
    /// some iterations make, none saved) stays there.
    #[test]
    fn hoist_moves_a_title_place_read_in_two_branches_once() {
        let mut k = hoist_kit();
        let entry = k.entry;
        let srv = k.srv;
        let zero = k.m.i32(0);
        let base = k.read(entry, srv, zero);
        let (head, left, right, latch, exit) =
            (k.m.new_block(), k.m.new_block(), k.m.new_block(), k.m.new_block(), k.m.new_block());
        let i = k.counter(entry, head, latch, exit);
        let c = k.m.cmp(head, pred::EQ, i, zero);
        k.m.terminate(head, Term::CondBr(c, left, right));
        let (sixteen, thirty_two) = (k.m.i32(16), k.m.i32(32));
        for arm in [left, right] {
            let off = k.m.bin(arm, Bin::Add, base, sixteen);
            let both = k.read(arm, srv, off);
            k.keep_tex(arm, both);
            k.m.terminate(arm, Term::Br(latch));
        }
        let off = k.m.bin(left, Bin::Add, base, thirty_two);
        let lone = k.read(left, srv, off);
        k.keep_tex(left, lone);
        k.m.terminate(exit, Term::Ret);
        k.m.optimise(ALL);
        k.m.write();
        assert_eq!(k.kept_tex(left), vec![entry, left]);
        assert_eq!(k.kept_tex(right), vec![entry]);
        assert_eq!(chain_ops(&k.m, entry).0, 2, "the base and the one place of both arms");
        assert_eq!(chain_ops(&k.m, right).0, 0);
    }

    /// Of more title reads every iteration runs than the budget, those of
    /// [`HOIST_READ_MAX_DWORDS`] dwords move and the rest stay.
    #[test]
    fn hoist_moves_title_reads_only_within_the_dword_budget() {
        let mut k = hoist_kit();
        let entry = k.entry;
        let srv = k.srv;
        let zero = k.m.i32(0);
        let base = k.read(entry, srv, zero);
        let (head, exit) = (k.m.new_block(), k.m.new_block());
        k.counter(entry, head, head, exit);
        let n = HOIST_READ_MAX_DWORDS + 3;
        for x in 1..=n {
            let kx = k.m.i32(x * 4);
            let off = k.m.bin(head, Bin::Add, base, kx);
            let r = k.read(head, srv, off);
            k.keep_tex(head, r);
        }
        k.m.terminate(exit, Term::Ret);
        k.m.optimise(ALL);
        k.m.write();
        let kept = k.kept_tex(head);
        let moved = kept.iter().filter(|&&b| b == entry).count() as u32;
        assert_eq!(moved, HOIST_READ_MAX_DWORDS, "one dword each: the budget's worth moves");
        assert_eq!(chain_ops(&k.m, head).0 as u32, n - HOIST_READ_MAX_DWORDS);
    }

    /// A title read through a heap handle made before the loop moves only
    /// where the program reads through that handle on every way to the
    /// loop: else the view may be one no run of the program reads.
    #[test]
    fn hoist_moves_title_reads_only_through_views_read_before_the_loop() {
        let build = |read_first: bool| {
            let mut k = hoist_kit();
            let entry = k.entry;
            let index = k.any(entry, 0);
            let (op, f) = (k.m.i32(218), k.m.bool(false));
            let heap = k.heap;
            let h = k.m.call(entry, heap, vec![op, index, f, f]);
            let (op, k11, k0) = (k.m.i32(216), k.m.i32(11), k.m.i32(0));
            let props = k.m.aggregate(k.props_ty, &[k11, k0]);
            let ann = k.ann;
            let h = k.m.call(entry, ann, vec![op, h, props]);
            if read_first {
                let first = k.read(entry, h, k0);
                k.keep_tex(entry, first);
            }
            let (head, exit) = (k.m.new_block(), k.m.new_block());
            k.counter(entry, head, head, exit);
            let sixteen = k.m.i32(16);
            let r = k.read(head, h, sixteen);
            k.keep_tex(head, r);
            k.m.terminate(exit, Term::Ret);
            k.m.optimise(ALL);
            k.m.write();
            (k.kept_tex(head), entry, head)
        };
        let (kept, _, head) = build(false);
        assert_eq!(kept, vec![head], "a view only the loop reads: the read stays");
        let (kept, entry, _) = build(true);
        assert_eq!(kept, vec![entry], "a view read before the loop: the read moves");
    }

    /// `lower.rs` `v_max_i32` / `v_min_i32`: `select(a p b, a, b)`.
    fn pick(m: &mut Module, block: usize, p: u8, a: V, b: V) -> V {
        let t = m.cmp(block, p, a, b);
        m.select(block, t, a, b)
    }

    /// `lower.rs` `v_med3_i32 a, b, d`.
    fn med3_i32(m: &mut Module, block: usize, a: V, b: V, d: V) -> V {
        let lo = pick(m, block, pred::SLT, a, b);
        let hi = pick(m, block, pred::SGT, a, b);
        let t = pick(m, block, pred::SLT, hi, d);
        pick(m, block, pred::SGT, lo, t)
    }

    fn selects_and_cmps(m: &Module, block: usize) -> (usize, usize) {
        let ops = m.blocks[block].body.iter().map(|&i| &m.insts[i as usize].op);
        ops.fold((0, 0), |(s, c), op| match op {
            Op::Select(..) => (s + 1, c),
            Op::Cmp(..) => (s, c + 1),
            _ => (s, c),
        })
    }

    /// The signed clamp `v_med3_i32 x & 7, 0, 7` of the open world's hottest
    /// compute program: the eight compares and selects all go (`x & 7` lies
    /// in [0, 7]); a clamp of a value that may be negative or past 7 stays.
    #[test]
    fn range_folds_signed_clamps_of_values_already_inside() {
        let mut k = hoist_kit();
        let b = k.entry;
        let x = k.any(b, 0);
        let (k0, k7) = (k.m.i32(0), k.m.i32(7));
        let low3 = k.m.bin(b, Bin::And, x, k7);
        let clamped = med3_i32(&mut k.m, b, low3, k0, k7);
        k.keep(b, clamped);
        k.m.terminate(b, Term::Ret);
        k.m.optimise(ALL);
        k.m.write();
        assert_eq!(stores(&k.m, b)[0][4], low3, "the clamp of x & 7 is x & 7");
        assert_eq!(selects_and_cmps(&k.m, b), (0, 0));

        for (bound, what) in [(None, "any value (negative ones)"), (Some(15), "x & 15 (past 7)")] {
            let mut k = hoist_kit();
            let b = k.entry;
            let x = k.any(b, 0);
            let (k0, k7) = (k.m.i32(0), k.m.i32(7));
            let x = match bound {
                Some(m) => {
                    let m = k.m.i32(m);
                    k.m.bin(b, Bin::And, x, m)
                }
                None => x,
            };
            let clamped = med3_i32(&mut k.m, b, x, k0, k7);
            k.keep(b, clamped);
            k.m.terminate(b, Term::Ret);
            k.m.optimise(ALL);
            k.m.write();
            assert_ne!(stores(&k.m, b)[0][4], x, "{what}: the clamp stays");
            assert!(selects_and_cmps(&k.m, b).0 > 0, "{what}: the clamp stays");
        }
    }

    /// Signed max and min, as selects and as `dx.op.binary` IMax / IMin:
    /// folded only where both sides are never negative; a signed max with a
    /// side never negative is never negative, so a later unsigned clamp to
    /// 2^31 - 1 goes.
    #[test]
    fn range_signed_max_min_fold_only_without_negatives() {
        let mut k = hoist_kit();
        let b = k.entry;
        let x = k.any(b, 0);
        let y = k.any(b, 1);
        let (k0, k100, kmax) = (k.m.i32(0), k.m.i32(100), k.m.i32(0x7fff_ffff));
        let small = k.m.bin(b, Bin::And, y, k100);
        // smax(x, 0) of any x: kept, and in [0, 2^31 - 1].
        let relu = pick(&mut k.m, b, pred::SGT, x, k0);
        let (umin, imax, imin) = (k.m.i32(40), k.m.i32(37), k.m.i32(38));
        let binary = k.binary;
        let clamp = k.m.call(b, binary, vec![umin, relu, kmax]);
        // IMax(y & 100, 0) is y & 100; IMin(x, 100) of any x stays.
        let imax_small = k.m.call(b, binary, vec![imax, small, k0]);
        let imin_any = k.m.call(b, binary, vec![imin, x, k100]);
        // The arms swapped: select(a > b, b, a) is the min; of y & 100 and 100, y & 100.
        let t = k.m.cmp(b, pred::SGT, small, k100);
        let swapped = k.m.select(b, t, k100, small);
        for v in [clamp, imax_small, imin_any, swapped] {
            k.keep(b, v);
        }
        k.m.terminate(b, Term::Ret);
        k.m.optimise(ALL);
        k.m.write();
        let kept: Vec<V> = stores(&k.m, b).into_iter().map(|a| a[4]).collect();
        assert_eq!(kept[0], relu, "the unsigned clamp of a signed max with 0 goes");
        assert_eq!(kept[1], small, "IMax of values never negative folds");
        assert_eq!(kept[2], imin_any, "IMin of a value that may be negative stays");
        assert_eq!(kept[3], small, "the min with swapped arms folds");
        assert!(matches!(relu, V::Inst(i) if k.m.blocks[b].body.contains(&i)), "smax(x, 0) stays");
    }

    /// `lower.rs` `shifted` of a constant offset through a raw view whose
    /// shift is read from the host's table (`SLOT_SHIFTS`: 0, 4, 8, 12 or,
    /// at a ray-tracing structure's slot, `SHIFT_STRUCTURE`), then
    /// `shader.rs` `op`'s clamp below 2^31: only the sum is left where no
    /// shift of the table takes it past either. A shift from any other
    /// buffer (the stride table, the title's) is any value: its guard stays,
    /// as one UMax.
    #[test]
    fn range_folds_wrap_guard_and_clamp_of_view_shifts() {
        // (what is stored: the sum, the bound or another value; selects and
        // compares left; UMax calls left; clamps to the bound left)
        let run = |from_shifts: bool, off: u32| {
            let mut k = hoist_kit();
            let b = k.entry;
            let slot = k.any(b, 0);
            let shift = if from_shifts {
                let f32t = k.m.float();
                let raw = k.shift_at(b, slot);
                // `shift_at` reads a float and casts its bits.
                let as_float = k.m.cast(b, Cast::Bitcast, raw, f32t);
                k.m.cast(b, Cast::Bitcast, as_float, k.i32t)
            } else {
                k.any(b, 1)
            };
            let off = k.m.i32(off);
            let sum = k.m.bin(b, Bin::Add, off, shift);
            let wrapped = k.m.cmp(b, pred::IULT, sum, shift);
            let biased = k.m.select(b, wrapped, off, sum);
            let (umin, most) = (k.m.i32(40), k.m.i32(0x7fff_ffc0));
            let binary = k.binary;
            let clamped = k.m.call(b, binary, vec![umin, biased, most]);
            k.keep(b, clamped);
            k.m.terminate(b, Term::Ret);
            k.m.optimise(ALL);
            k.m.write();
            let kept = stores(&k.m, b)[0][4];
            let what = match kept {
                V::Inst(i) if matches!(k.m.insts[i as usize].op, Op::Bin(Bin::Add, ..)) => "sum",
                v if k.m.int_k(v) == Some((32, 0x7fff_ffc0)) => "bound",
                _ => "other",
            };
            let to_bound = k.m.blocks[b]
                .body
                .iter()
                .filter(|&&i| {
                    matches!(&k.m.insts[i as usize].op, Op::Call(f, args)
                        if k.m.funcs[*f as usize].name == "dx.op.binary.i32" && args[0] == umin && args[2] == most)
                })
                .count();
            (what, selects_and_cmps(&k.m, b), binary_ops(&k.m, b, 39), to_bound)
        };
        let most = 0x7fff_ffc0u32;
        let largest = u32::from(SHIFT_STRUCTURE);
        assert_eq!(run(true, 80), ("sum", (0, 0), 0, 0), "guard and clamp of a table shift go");
        assert_eq!(run(true, most - largest), ("sum", (0, 0), 0, 0), "the largest shift reaches the bound");
        // 12 short of the bound: in it for a raw window's shift (at most 12),
        // past it for a structure's slot. The clamp stays.
        assert_eq!(run(true, most - 12), ("other", (0, 0), 0, 1), "a structure's shift passes the bound");
        assert_eq!(run(true, most - largest + 4), ("other", (0, 0), 0, 1), "one dword past the bound");
        // Past the bound whatever the shift: the bound itself, wrapped or
        // not (the guard's UMax is at least the offset).
        assert_eq!(run(true, u32::MAX - largest), ("bound", (0, 0), 0, 0), "the sum reaches 2^32 - 1");
        assert_eq!(run(true, u32::MAX - largest + 1), ("bound", (0, 0), 0, 0), "the sum may pass 2^32");
        assert_eq!(run(false, 80), ("other", (0, 0), 1, 1), "any shift keeps both, the guard as UMax");
    }

    /// The `dx.op.binary.i32` calls of opcode `op` in `block`.
    fn binary_ops(m: &Module, block: usize, op: u64) -> usize {
        m.blocks[block]
            .body
            .iter()
            .filter(|&&i| {
                matches!(&m.insts[i as usize].op, Op::Call(f, args)
                    if m.funcs[*f as usize].name == "dx.op.binary.i32"
                        && args.first().and_then(|&a| m.int_k(a)) == Some((32, op)))
            })
            .count()
    }

    /// `lower.rs` `shifted`'s wrap guard, in each form a compare can take,
    /// is one UMax of the sum and the offset; that UMax is the guard for
    /// every pair of 32-bit terms, edges and a stride's sample of the rest.
    /// A select that is not the guard stays.
    #[test]
    fn range_wrap_guard_is_umax_of_sum_and_offset() {
        let guard = |off: u32, shift: u32| {
            let sum = off.wrapping_add(shift);
            if sum < shift { off } else { sum }
        };
        let edges = [0, 1, 3, 4, 12, 0x80, 0x7fff_ffc0, 0x7fff_ffff, 0x8000_0000, 0xffff_ff80, u32::MAX - 1, u32::MAX];
        let sample = (0..=u32::MAX).step_by(0x0101_0101 / 3);
        let values: Vec<u32> = edges.into_iter().chain(sample).collect();
        for &off in &values {
            for &shift in &values {
                let sum = off.wrapping_add(shift);
                assert_eq!(guard(off, shift), sum.max(off), "off {off:#x} shift {shift:#x}");
                // Compared with the offset instead of the shift: the same.
                assert_eq!(sum < shift, sum < off, "off {off:#x} shift {shift:#x}");
            }
        }
        // (predicate, the sum compared first, the offset on the side the
        // compare picks where it holds, whether it is the guard)
        let forms = [
            (pred::IULT, true, true, true),
            (pred::IUGT, false, true, true),
            (pred::IUGE, true, false, true),
            (pred::IULE, false, false, true),
            // The offset where the sum did not wrap: no guard.
            (pred::IULT, true, false, false),
            (pred::SLT, true, true, false),
        ];
        for (p, sum_first, off_on_hold, is_guard) in forms {
            let mut r = range_kit();
            let b = r.k.b;
            let (off, shift) = (r.any(0), r.any(1));
            let sum = r.k.m.bin(b, Bin::Add, off, shift);
            let c = if sum_first { r.k.m.cmp(b, p, sum, shift) } else { r.k.m.cmp(b, p, shift, sum) };
            let v = if off_on_hold { r.k.m.select(b, c, off, sum) } else { r.k.m.select(b, c, sum, off) };
            r.keep(b, v);
            let (m, kept) = r.run();
            let umax = matches!(kept[0], V::Inst(i) if matches!(&m.insts[i as usize].op,
                Op::Call(f, args) if m.funcs[*f as usize].name == "dx.op.binary.i32"
                    && m.int_k(args[0]) == Some((32, 39)) && args[1..] == [sum, off]));
            assert_eq!(umax, is_guard, "form {p} sum first {sum_first} offset on hold {off_on_hold}");
            assert_eq!(selects_and_cmps(&m, b), if is_guard { (0, 0) } else { (1, 1) });
        }
    }

    // ---- RAYQ ----

    /// A module for [`RAYQ`]: `allocateRayQuery`, `TraceRayInline`,
    /// `Proceed` and a committed scalar, as `rayquery.rs` makes them.
    struct RqKit {
        m: Module,
        entry: usize,
        alloc: V,
        trace: V,
        proceed: V,
        status: V,
        writes: V,
    }

    fn rq_kit() -> RqKit {
        let mut m = Module::default();
        let (void, i1t, i32t) = (m.void(), m.int(1), m.int(32));
        let main_ty = m.func_ty(void, vec![]);
        m.ptr(main_ty);
        m.function("main", main_ty, None, true);
        let f = |m: &mut Module, name: &str, ret, params: Vec<Ty>, attr| {
            let fty = m.func_ty(ret, params);
            m.ptr(fty);
            m.function(name, fty, Some(attr), false)
        };
        let alloc = f(&mut m, "dx.op.allocateRayQuery", i32t, vec![i32t, i32t], Attr::NoUnwind);
        let trace = f(&mut m, "dx.op.rayQuery_TraceRayInline", void, vec![i32t, i32t], Attr::NoUnwind);
        let proceed = f(&mut m, "dx.op.rayQuery_Proceed.i1", i1t, vec![i32t, i32t], Attr::NoUnwind);
        let status = f(&mut m, "dx.op.rayQuery_StateScalar.i32", i32t, vec![i32t, i32t], Attr::ReadOnly);
        let writes = f(&mut m, "dx.op.bufferStore.i32", void, vec![i32t, i32t], Attr::NoUnwind);
        let entry = m.new_block();
        RqKit { m, entry, alloc, trace, proceed, status, writes }
    }

    impl RqKit {
        fn alloc(&mut self, block: usize, flags: u32) -> V {
            let (op, f) = (self.m.i32(178), self.m.i32(flags));
            self.m.call(block, self.alloc, vec![op, f])
        }
        fn trace(&mut self, block: usize, rq: V) {
            let op = self.m.i32(179);
            self.m.call(block, self.trace, vec![op, rq]);
        }
        /// `while Proceed(q) {}` from `from`, then the committed status kept, in
        /// the block returned (terminate it).
        fn walk(&mut self, from: usize, rq: V) -> usize {
            let (walk, done) = (self.m.new_block(), self.m.new_block());
            self.m.terminate(from, Term::Br(walk));
            let op = self.m.i32(180);
            let more = self.m.call(walk, self.proceed, vec![op, rq]);
            self.m.terminate(walk, Term::CondBr(more, walk, done));
            self.status_kept(done, rq);
            done
        }
        fn status_kept(&mut self, block: usize, rq: V) {
            let op = self.m.i32(184);
            let s = self.m.call(block, self.status, vec![op, rq]);
            self.m.call(block, self.writes, vec![s, s]);
        }
        /// The allocations left, by block, and every query handle used.
        fn allocs(&self) -> (Vec<usize>, Vec<V>) {
            let V::Func(alloc) = self.alloc else { unreachable!() };
            let mut blocks = Vec::new();
            let mut used = Vec::new();
            for (b, blk) in self.m.blocks.iter().enumerate() {
                for &i in &blk.body {
                    if let Op::Call(f, args) = &self.m.insts[i as usize].op {
                        if *f == alloc {
                            blocks.push(b);
                        } else if self.m.funcs[*f as usize].name.starts_with("dx.op.rayQuery_") {
                            used.push(args[1]);
                        }
                    }
                }
            }
            used.sort_by_key(|v| format!("{v:?}"));
            used.dedup();
            (blocks, used)
        }
    }

    /// Two sites one after the other (each traced in its own branch, as
    /// `ray_query` makes them) with the same flags share one allocation, at
    /// the start of the entry block; with other flags they do not.
    #[test]
    fn rayq_coalesces_queries_whose_lives_never_meet() {
        let build = |flags: [u32; 2]| {
            let mut k = rq_kit();
            let mut from = k.entry;
            for f in flags {
                let trace = k.m.new_block();
                k.m.terminate(from, Term::Br(trace));
                let rq = k.alloc(trace, f);
                k.trace(trace, rq);
                from = k.walk(trace, rq);
            }
            k.m.terminate(from, Term::Ret);
            k.m.optimise(ALL);
            k.m.write();
            k.allocs()
        };
        let (blocks, used) = build([0x205, 0x205]);
        assert_eq!(blocks, vec![0], "one allocation, in the entry block");
        assert_eq!(used.len(), 1, "both sites use it");
        let (blocks, used) = build([0x205, 0x215]);
        assert_eq!((blocks.len(), used.len()), (2, 2), "other flags: two queries");
    }

    /// Lives that meet keep their own allocations: two queries traced before
    /// either is read, and a query live across a loop whose body runs another.
    #[test]
    fn rayq_keeps_queries_whose_lives_meet() {
        let mut k = rq_kit();
        let e = k.entry;
        let a = k.alloc(e, 0x205);
        let b = k.alloc(e, 0x205);
        k.trace(e, a);
        k.trace(e, b);
        k.status_kept(e, a);
        k.status_kept(e, b);
        k.m.terminate(e, Term::Ret);
        k.m.optimise(ALL);
        k.m.write();
        assert_eq!(k.allocs().0.len(), 2, "both traced before either is read");

        // a: traced before the loop, read after it; b: traced and read in the body.
        let mut k = rq_kit();
        let e = k.entry;
        let a = k.alloc(e, 0x205);
        k.trace(e, a);
        let (head, exit) = (k.m.new_block(), k.m.new_block());
        k.m.terminate(e, Term::Br(head));
        let b = k.alloc(head, 0x205);
        k.trace(head, b);
        let body_end = k.walk(head, b);
        let op = k.m.i32(180);
        let again = k.m.call(body_end, k.proceed, vec![op, b]);
        k.m.terminate(body_end, Term::CondBr(again, head, exit));
        k.status_kept(exit, a);
        k.m.terminate(exit, Term::Ret);
        k.m.optimise(ALL);
        k.m.write();
        assert_eq!(k.allocs().0.len(), 2, "a lives across the loop that runs b");

        // b after a's loop, its trace in the loop's exit: they share.
        let mut k = rq_kit();
        let e = k.entry;
        let a = k.alloc(e, 0x205);
        k.trace(e, a);
        let done = k.walk(e, a);
        let b = k.alloc(done, 0x205);
        k.trace(done, b);
        let done = k.walk(done, b);
        k.m.terminate(done, Term::Ret);
        k.m.optimise(ALL);
        k.m.write();
        assert_eq!(k.allocs().0, vec![0], "a's last read before b's allocation: one");
    }

    /// An allocation nothing uses stays where it is, and a handle used
    /// other than as a ray-query operand leaves every query as it was.
    #[test]
    fn rayq_leaves_unused_and_escaping_queries() {
        let mut k = rq_kit();
        let e = k.entry;
        let t = k.m.new_block();
        k.m.terminate(e, Term::Br(t));
        let _unused = k.alloc(t, 0x205);
        let a = k.alloc(t, 0x205);
        k.trace(t, a);
        let done = k.walk(t, a);
        k.m.terminate(done, Term::Ret);
        k.m.optimise(ALL);
        k.m.write();
        assert_eq!(k.allocs().0.len(), 2, "the unused allocation stays, and so does the one alone");

        let mut k = rq_kit();
        let e = k.entry;
        let (t1, t2) = (k.m.new_block(), k.m.new_block());
        k.m.terminate(e, Term::Br(t1));
        let a = k.alloc(t1, 0x205);
        k.trace(t1, a);
        let d1 = k.walk(t1, a);
        k.m.terminate(d1, Term::Br(t2));
        let b = k.alloc(t2, 0x205);
        k.trace(t2, b);
        // The handle as data.
        k.m.call(t2, k.writes, vec![b, b]);
        let d2 = k.walk(t2, b);
        k.m.terminate(d2, Term::Ret);
        k.m.optimise(ALL);
        k.m.write();
        assert_eq!(k.allocs().0.len(), 2, "a handle used as data: nothing moves");
    }

    // ---- FPCLASS ----

    /// [`FPCLASS`]: representatives of every class, each of either sign: the
    /// zeros, the least, a middle and the greatest denormal, the least
    /// normals, normals whose products underflow or overflow, one, the
    /// greatest normal, the infinities, quiet and signalling NaNs.
    fn fp_reps() -> Vec<f32> {
        [
            0u32,
            1,
            0x40_0000,
            0x7f_ffff,
            0x0080_0000,
            0x0080_0001,
            0x1f80_0000,
            0x3f80_0000,
            0x5f80_0000,
            0x7f7f_ffff,
            0x7f80_0000,
            0x7fc0_0000,
            0x7f80_0001,
            0x7fff_ffff,
        ]
        .iter()
        .flat_map(|&p| [p, p | 0x8000_0000])
        .map(f32::from_bits)
        .collect()
    }

    /// A host's handling of denormals: in its compares, and in its
    /// arithmetic (operands and result). Every combination: D3D12 leaves
    /// 32-bit denormals to the driver.
    #[derive(Debug, Clone, Copy)]
    struct FpMode {
        cmp_ftz: bool,
        mul_ftz: bool,
    }

    const FP_MODES: [FpMode; 4] = [
        FpMode {
            cmp_ftz: false,
            mul_ftz: false,
        },
        FpMode {
            cmp_ftz: true,
            mul_ftz: true,
        },
        FpMode {
            cmp_ftz: true,
            mul_ftz: false,
        },
        FpMode {
            cmp_ftz: false,
            mul_ftz: true,
        },
    ];

    /// A denormal flushed to the zero of its sign, where `on`.
    fn ftz(x: f32, on: bool) -> f32 {
        if on && x.is_subnormal() {
            f32::from_bits(x.to_bits() & 0x8000_0000)
        } else {
            x
        }
    }

    fn host_mul(a: f32, b: f32, m: FpMode) -> f32 {
        ftz(ftz(a, m.mul_ftz) * ftz(b, m.mul_ftz), m.mul_ftz)
    }

    fn host_is_zero(a: f32, m: FpMode) -> bool {
        ftz(a, m.cmp_ftz) == 0.0
    }

    /// `lower.rs` `legacy_mul`: `select(a == 0 | b == 0, +0, a * b)`.
    fn model_legacy_mul(a: f32, b: f32, m: FpMode) -> u32 {
        if host_is_zero(a, m) || host_is_zero(b, m) {
            0
        } else {
            host_mul(a, b, m).to_bits()
        }
    }

    /// The legacy multiply as [`FPCLASS`] rewrites it.
    fn model_rewritten(rw: LegacyMul, a: f32, b: f32, m: FpMode) -> u32 {
        match rw {
            LegacyMul::Plain => host_mul(a, b, m).to_bits(),
            LegacyMul::GuardOf(k) if host_is_zero([a, b][k], m) => 0,
            LegacyMul::GuardOf(_) => host_mul(a, b, m).to_bits(),
        }
    }

    /// Whether `rw` gives the legacy product's bits for every pair of
    /// representatives of classes `ca` and `cb` (bit indices) in `modes`.
    fn rewrite_exact(rw: LegacyMul, ca: u32, cb: u32, modes: &[FpMode]) -> bool {
        let reps = fp_reps();
        let of = |c: u32| {
            reps.iter()
                .copied()
                .filter(move |x| fp_class_of_bits(x.to_bits()) == 1 << c)
        };
        modes.iter().all(|&m| {
            of(ca)
                .all(|a| of(cb).all(|b| model_legacy_mul(a, b, m) == model_rewritten(rw, a, b, m)))
        })
    }

    #[test]
    fn fpclass_legacy_mul_rewrites_are_bit_exact_for_every_class_pair() {
        let reps = fp_reps();
        let mut covered = 0u16;
        for x in &reps {
            covered |= fp_class_of_bits(x.to_bits());
        }
        assert_eq!(covered, fpc::ALL, "a representative of every class");
        let kinds = [
            LegacyMul::Plain,
            LegacyMul::GuardOf(0),
            LegacyMul::GuardOf(1),
        ];
        // Per rewrite and class of `a`: the classes of `b` it is exact with.
        let mut exact = [[0u16; 10]; 3];
        for (k, &rw) in kinds.iter().enumerate() {
            for ca in 0..10 {
                for cb in 0..10 {
                    if rewrite_exact(rw, ca, cb, &FP_MODES) {
                        exact[k][ca as usize] |= 1 << cb;
                    }
                }
            }
        }
        // Every pair of class sets the pass may see: where it rewrites,
        // every pair of members is exact under every mode.
        let mut fired = [0u32; 3];
        for a in 1..=fpc::ALL {
            for b in 1..=fpc::ALL {
                let Some(rw) = legacy_mul_rewrite(a, b) else {
                    continue;
                };
                let k = kinds
                    .iter()
                    .position(|&x| x == rw)
                    .expect("a known rewrite");
                fired[k] += 1;
                for ca in 0..10 {
                    if a & 1 << ca != 0 {
                        assert_eq!(
                            b & !exact[k][ca],
                            0,
                            "{rw:?} of classes {a:#05x} × {b:#05x} is not exact for class {ca}"
                        );
                    }
                }
            }
        }
        assert!(
            fired.iter().all(|&n| n > 0),
            "every rewrite fires somewhere: {fired:?}"
        );
        // M1 / M2 / M3 on single classes.
        use fpc::*;
        assert_eq!(legacy_mul_rewrite(PZERO, PNORM), Some(LegacyMul::Plain));
        assert_eq!(
            legacy_mul_rewrite(PZERO | PNORM, PZERO),
            Some(LegacyMul::Plain)
        );
        assert_eq!(
            legacy_mul_rewrite(NNORM | PINF | NAN, PNORM | NINF),
            Some(LegacyMul::Plain)
        );
        assert_eq!(legacy_mul_rewrite(NAN, ALL), Some(LegacyMul::GuardOf(1)));
        assert_eq!(
            legacy_mul_rewrite(ZERO, PNORM | PINF),
            Some(LegacyMul::GuardOf(0))
        );
        for unproven in [ALL, NZERO, PDEN, NDEN, PZERO | PINF, PZERO | NAN] {
            assert_eq!(
                legacy_mul_rewrite(unproven, PZERO | PNORM),
                None,
                "{unproven:#05x}"
            );
        }
        // A positive denormal is no M1 operand: a host whose compares flush
        // it and whose multiplies keep it gives +0 legacy, a denormal plain.
        let pden = PDEN.trailing_zeros();
        let pnorm = PNORM.trailing_zeros();
        assert!(rewrite_exact(LegacyMul::Plain, pden, pnorm, &FP_MODES[..2]));
        assert!(!rewrite_exact(
            LegacyMul::Plain,
            pden,
            pnorm,
            &FP_MODES[2..3]
        ));
        // Nor is -0 (the legacy product of -0 and a positive is +0).
        assert!(!rewrite_exact(
            LegacyMul::Plain,
            NZERO.trailing_zeros(),
            pnorm,
            &FP_MODES
        ));
        // Nor an infinity (0 × inf: legacy +0, plain NaN).
        assert!(!rewrite_exact(
            LegacyMul::Plain,
            PZERO.trailing_zeros(),
            6,
            &FP_MODES
        ));
    }

    #[test]
    fn fpclass_transfers_hold_for_every_representative() {
        let reps = fp_reps();
        let class = |x: f32| fp_class_of_bits(x.to_bits());
        let within = |got: f32, set: u16, what: &str, x: f32| {
            assert_eq!(
                class(got) & !set,
                0,
                "{what}({x:e} = {:#010x}) = {got:e} ({:#05x}) outside {set:#05x}",
                x.to_bits(),
                class(got)
            );
        };
        let unary: [(u64, fn(f32) -> f32); 7] = [
            (6, f32::abs),
            (7, |x| x.max(0.0).min(1.0)),
            (12, f32::cos),
            (13, f32::sin),
            (21, f32::exp2),
            (22, |x| x - x.floor()),
            (24, f32::sqrt),
        ];
        for on in [false, true] {
            for &x in &reps {
                let cx = class(x);
                for &(op, f) in &unary {
                    let got = ftz(f(ftz(x, on)), on);
                    within(got, fp_unary_class(op, cx), &format!("unary {op}"), x);
                }
                // Negation as the lowering makes it, and on bits.
                within(
                    ftz(-0.0 - ftz(x, on), on),
                    fp_flush(fp_negate(fp_flush(cx))),
                    "neg",
                    x,
                );
                within(
                    f32::from_bits(x.to_bits() ^ 0x8000_0000),
                    fp_negate(cx),
                    "xor",
                    x,
                );
                within(
                    f32::from_bits(x.to_bits() & 0x7fff_ffff),
                    fp_abs(cx),
                    "and",
                    x,
                );
                within(
                    f32::from_bits(x.to_bits() | 0x8000_0000),
                    fp_neg_sign(cx),
                    "or",
                    x,
                );
                for &y in &reps {
                    let cy = class(y);
                    let (fx, fy) = (ftz(x, on), ftz(y, on));
                    // D3D's FMax / FMin: the other operand where one is NaN;
                    // either zero of two.
                    for (max, got) in [(true, fx.max(fy)), (false, fx.min(fy))] {
                        let got = ftz(got, on);
                        within(got, fp_max_min_class(max, cx, cy, None), "max/min", x);
                        within(got, fp_max_min_class(max, cx, cy, Some(y)), "max/min k", x);
                        let other = if max { fy.max(fx) } else { fy.min(fx) };
                        within(
                            ftz(other, on),
                            fp_max_min_class(max, cx, cy, Some(y)),
                            "k max/min",
                            x,
                        );
                    }
                }
            }
        }
        for n in [0u32, 1, 7, 0x8000_0000, 0xffff_ffff] {
            assert_eq!(class(n as f32) & !(fpc::PZERO | fpc::PNORM), 0);
            assert_eq!(
                class(n as i32 as f32) & !(fpc::PZERO | fpc::PNORM | fpc::NNORM),
                0
            );
        }
        // What the M rules lean on.
        assert_eq!(
            fp_unary_class(24, fpc::PZERO | fpc::PNORM),
            fpc::PZERO | fpc::PNORM
        );
        assert_eq!(
            fp_unary_class(6, fpc::PZERO | fpc::PNORM | fpc::NNORM),
            fpc::PZERO | fpc::PNORM
        );
        assert_eq!(
            fp_max_min_class(true, fpc::ALL, 0, Some(1.0)),
            fpc::PNORM | fpc::PINF
        );
        assert_eq!(
            fp_max_min_class(false, fpc::ALL, 0, Some(-0.5)),
            fpc::NNORM | fpc::NINF
        );
        assert_eq!(fp_unary_class(13, fpc::FINITE) & (fpc::INF | fpc::NAN), 0);
    }

    /// A module for [`FPCLASS`]: [`kit`] with `dx.op.unary.f32` and
    /// `dx.op.binary.f32`, and floats of any bits read from a buffer.
    struct FpKit {
        k: Kit,
        unary: V,
        binary: V,
        f32t: Ty,
        i32t: Ty,
        n: u32,
    }

    fn fp_kit() -> FpKit {
        let mut k = kit();
        let i32t = k.m.int(32);
        let f32t = k.m.float();
        let uty = k.m.func_ty(f32t, vec![i32t, f32t]);
        k.m.ptr(uty);
        let unary =
            k.m.function("dx.op.unary.f32", uty, Some(Attr::ReadNone), false);
        let bty = k.m.func_ty(f32t, vec![i32t, f32t, f32t]);
        k.m.ptr(bty);
        let binary =
            k.m.function("dx.op.binary.f32", bty, Some(Attr::ReadNone), false);
        FpKit {
            k,
            unary,
            binary,
            f32t,
            i32t,
            n: 0,
        }
    }

    impl FpKit {
        /// An i32 of any bits.
        fn int(&mut self) -> V {
            self.n += 1;
            let (a, b) = (self.k.m.i32(self.n), self.k.m.i32(0));
            self.k.m.call(self.k.b, self.k.reads, vec![a, b])
        }
        /// A float of any bits.
        fn any(&mut self) -> V {
            let x = self.int();
            self.k.m.cast(self.k.b, Cast::Bitcast, x, self.f32t)
        }
        fn conv(&mut self, op: Cast) -> V {
            let x = self.int();
            self.k.m.cast(self.k.b, op, x, self.f32t)
        }
        fn k(&mut self, x: f32) -> V {
            self.k.m.f32(x.to_bits())
        }
        fn unary(&mut self, op: u32, x: V) -> V {
            let op = self.k.m.i32(op);
            self.k.m.call(self.k.b, self.unary, vec![op, x])
        }
        fn binary(&mut self, op: u32, x: V, y: V) -> V {
            let op = self.k.m.i32(op);
            self.k.m.call(self.k.b, self.binary, vec![op, x, y])
        }
        /// `lower.rs` `legacy_mul`, in block `b`.
        fn legacy(&mut self, b: usize, x: V, y: V) -> V {
            let m = &mut self.k.m;
            let p = m.bin(b, Bin::Mul, x, y);
            let zero = m.f32(0);
            let xz = m.cmp(b, pred::OEQ, x, zero);
            let yz = m.cmp(b, pred::OEQ, y, zero);
            let z = m.bin(b, Bin::Or, xz, yz);
            m.select(b, z, zero, p)
        }
        fn keep(&mut self, b: usize, v: V) {
            let x = self.k.m.cast(b, Cast::Bitcast, v, self.i32t);
            let z = self.k.m.i32(0);
            self.k.m.call(b, self.k.writes, vec![x, z]);
        }
    }

    /// How a stored legacy product is made after the passes: its guard's
    /// compares (0: the plain product), and the operand a single compare
    /// tests.
    fn fp_guards(m: &Module, stored: V) -> (usize, Option<V>) {
        let op = |v: V| match v {
            V::Inst(i) => m.insts[i as usize].op.clone(),
            _ => panic!("not an instruction: {v:?}"),
        };
        let Op::Cast(Cast::Bitcast, f) = op(stored) else {
            panic!("not a float's bits")
        };
        match op(f) {
            Op::Bin(Bin::Mul, ..) => (0, None),
            Op::Select(z, ..) => match op(z) {
                Op::Cmp(pred::OEQ, x, _) => (1, Some(x)),
                Op::Bin(Bin::Or, ..) => (2, None),
                other => panic!("guard {other:?}"),
            },
            other => panic!("product {other:?}"),
        }
    }

    fn fp_case_module(passes: u32) -> (Module, Vec<(usize, Option<V>)>, Vec<Option<V>>) {
        let mut f = fp_kit();
        let b = f.k.b;
        let u = f.conv(Cast::UiToFp);
        let u2 = f.conv(Cast::UiToFp);
        let s = f.conv(Cast::SiToFp);
        let (x, y) = (f.any(), f.any());
        let sq = f.unary(24, u2);
        let one = f.k(1.0);
        let hi = f.binary(35, x, one);
        let half = f.k(-0.5);
        let lo = f.binary(36, y, half);
        let sat = f.unary(7, x);
        let abs_s = f.unary(6, s);
        let ex = f.unary(21, x);
        let nz = f.k(-0.0);
        let neg = f.k.m.bin(b, Bin::Sub, nz, u);
        // May be NaN (and a zero): sqrt of a signed integer.
        let sq_s = f.unary(24, s);
        // May be -0 or +0: a pick of -0 or uitofp.
        let pick = {
            let n = f.int();
            let m = &mut f.k.m;
            let zero = m.i32(0);
            let c = m.cmp(b, pred::EQ, n, zero);
            let nz = m.f32(0x8000_0000);
            m.select(b, c, nz, u)
        };
        // `max_min` of two non-constants: FMax, and the pick of a zero
        // whose sign is that of both.
        let mm = {
            let r = f.binary(35, u, u2);
            let m = &mut f.k.m;
            let i32t = f.i32t;
            let ia = m.cast(b, Cast::Bitcast, u, i32t);
            let ib = m.cast(b, Cast::Bitcast, u2, i32t);
            let either = m.bin(b, Bin::Or, ia, ib);
            let magnitude = m.i32(0x7fff_ffff);
            let either = m.bin(b, Bin::And, either, magnitude);
            let zero = m.i32(0);
            let zeros = m.cmp(b, pred::EQ, either, zero);
            let sign = m.bin(b, Bin::And, ia, ib);
            let signed = m.cast(b, Cast::Bitcast, sign, f.f32t);
            m.select(b, zeros, signed, r)
        };
        // (operands, the operand a single kept compare tests)
        let cases: [(V, V, Option<V>); 13] = [
            (u, sq, None),      // M1: uitofp × sqrt(uitofp)
            (hi, lo, None),     // M2: max(x, 1) × min(y, -0.5)
            (hi, x, Some(x)),   // M3
            (x, hi, Some(x)),   // M3, other side
            (x, y, None),       // loads
            (sq_s, u, None),    // may be NaN and +0: no rule
            (pick, u, None),    // may be -0
            (sat, u, None),     // saturate may give a denormal
            (s, u, None),       // sitofp may be negative
            (neg, u, None),     // -uitofp
            (abs_s, u, None),   // M1: |sitofp|
            (ex, hi, Some(ex)), // M3: 2^x may be 0
            (mm, u, None),      // M1: max of two uitofp
        ];
        let mut kept = Vec::new();
        for &(p, q, _) in &cases {
            let r = f.legacy(b, p, q);
            f.keep(b, r);
        }
        f.k.m.terminate(b, Term::Ret);
        f.k.m.optimise(passes);
        f.k.m.write();
        for st in stores(&f.k.m, b) {
            kept.push(fp_guards(&f.k.m, st[0]));
        }
        (f.k.m, kept, cases.iter().map(|c| c.2).collect())
    }

    #[test]
    fn fpclass_strips_legacy_mul_guards_of_provable_operands_only() {
        let (_, got, single) = fp_case_module(ALL);
        let want = [0, 0, 1, 1, 2, 2, 2, 2, 2, 2, 0, 1, 0];
        assert_eq!(got.iter().map(|g| g.0).collect::<Vec<_>>(), want);
        for (n, (g, s)) in got.iter().zip(&single).enumerate() {
            if g.0 == 1 {
                assert_eq!(g.1, *s, "case {n} keeps the other operand's compare");
            }
        }
        // Without the pass every guard stays.
        let (_, got, _) = fp_case_module(ALL & !FPCLASS);
        assert!(got.iter().all(|g| g.0 == 2), "{got:?}");
    }

    #[test]
    fn fpclass_loop_carried_values_are_every_class() {
        let mut f = fp_kit();
        let entry = f.k.b;
        let head = f.k.m.new_block();
        let exit = f.k.m.new_block();
        let u = f.conv(Cast::UiToFp);
        f.k.m.terminate(entry, Term::Br(head));
        let f32t = f.f32t;
        let p = f.k.m.phi(head, f32t);
        // p × u: u is M1-plain, p is u on entry but a NaN-able product on
        // later iterations.
        let r = f.legacy(head, p, u);
        let inf = f.k(f32::INFINITY);
        let r2 = f.k.m.bin(head, Bin::Mul, r, inf);
        f.k.m.set_phi(p, vec![(u, entry), (r2, head)]);
        let c = f.k.m.cmp(head, pred::OLT, r, inf);
        f.k.m.terminate(head, Term::CondBr(c, head, exit));
        f.keep(exit, r);
        f.k.m.terminate(exit, Term::Ret);
        f.k.m.optimise(ALL);
        f.k.m.write();
        let st = stores(&f.k.m, exit);
        assert_eq!(fp_guards(&f.k.m, st[0][0]).0, 2);
    }
}
