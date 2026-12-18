//! Raw buffer reads made wide, draw-invariant descriptors placed once, and
//! barriers that repeat dropped (after `vodka` `opt.rs`
//! `coalesce_raw_loads`, `coalesce_raw_reads`, `narrow_raw_loads`,
//! `place_descriptors`, `hoist_heap_handles` and `dedup_barriers`). Each is
//! exact: the module computes the same values and has the same effects for
//! every input.
//!
//! - [`LOADS`]: within a block, `rawBufferLoad`s of one view at byte
//!   addresses that are one sum of the same values plus constants a whole
//!   number of dwords apart become one load of up to four dwords at the
//!   lowest of them ([`Module::coalesce_raw_loads`],
//!   [`Module::coalesce_raw_reads`]), while no store, atomic, barrier or
//!   other call with an effect stands between them (as [`LOADS`] reuses a
//!   read: another thread's unsynchronised store may fall between any two
//!   reads or before both). The lowering reads a console `s_buffer_load_dwordx4`
//!   as four loads of one dword (`lower.rs` `smem`). A load whose trailing
//!   dwords nothing extracts asks for fewer ([`Module::narrow_raw_loads`]);
//!   its address stays (`vodka` pull request 142: a load moved forward to
//!   its first used dword read wrong on RTX 50 cards).
//! - [`FIXED`]: a host table read, heap handle or user-data expression whose
//!   every operand is draw-invariant, made in several blocks or inside a
//!   loop, is made once in the block above all of them and outside every
//!   loop ([`Module::place_descriptors`]).
//! - [`HOIST`](super::HOIST): the same uniform heap handle (and the arithmetic of its
//!   index) made on both sides of a branch is made once in the block that
//!   branches ([`Module::hoist_heap_handles`]).
//! - [`DEAD`]: of two `dx.op.barrier`s in a block with no memory operation
//!   between them, the one whose fences the other's cover goes
//!   ([`Module::dedup_barriers`]).
//!
//! Why a wide load reads what the narrow ones read: a raw load of `n` dwords
//! at byte `a` reads dword `k` at `a + 4k`, each dword bounded by its view as
//! a load of that dword alone is (a dword past the view reads 0). Two loads
//! are merged only where their addresses are `T + o1` and `T + o2` for one
//! sum `T` of the same values, every partial sum of which is shown below
//! 2^32 by the intervals of [`RANGE`](super::RANGE) (`Module::span`), so
//! `T + o2 = (T + o1) + (o2 - o1)` with no wrap. Where `shader.rs` `op`'s
//! clamp `umin(T + o, 0x7fff_ffc0)` stays (an address from the title's
//! data), the clamped loads of one `T` merge too: a dword at or past the
//! clamp is past every host view either way (the clamp's own premise), and
//! below it the wide load's dword is the narrow one's. A sum that may wrap
//! never merges: `o + 4` of a title offset `o = 2^32 - 4` is 0, the view's
//! first dword, where the wide load's second dword is past its end.

use std::collections::BTreeMap;

use super::super::{
    Bin, Cast, Const, FxHashMap, Inst, Module, Op, Term, Ty, V, for_each_operand, pred,
};
use super::{
    CFG_MERGE, CHEAP_REUSE_BLOCK_THRESHOLD, DEAD, Effect, FIXED, LOADS, Span, map_operands,
    resolve,
};
use crate::emit::shader::{
    ROOT_CBV_SPACE, SLOT_SHIFTS, SLOT_STRIDES, SLOT_STRIDES_COUNT, SLOT_TABLES, USER_DATA_SPACE,
};

/// `shader.rs` `op`'s clamp of a raw buffer byte offset: `umin(x, CLAMP)`.
const CLAMP: u64 = 0x7fff_ffc0;
/// How deep [`Module::split_address`] looks into an address.
const SPLIT_DEPTH: u32 = 6;
/// [`Module::extracted_lanes`]: read by something other than an extract of
/// one of its first four components.
const ALL_USES: u8 = 0xff;

/// The dominator tree of the reached blocks, with immediate dominators and
/// depths.
struct Dom {
    /// The reached blocks, each after those that dominate it.
    order: Vec<usize>,
    /// Per block: the reached blocks that branch to it, once per edge.
    preds: Vec<Vec<usize>>,
    idom: Vec<usize>,
    depth: Vec<usize>,
}

impl Dom {
    /// The nearest block dominating both `a` and `b`.
    fn common(&self, mut a: usize, mut b: usize) -> usize {
        while a != b {
            if self.depth[a] >= self.depth[b] {
                a = self.idom[a];
            } else {
                b = self.idom[b];
            }
        }
        a
    }

    /// Whether every path from the entry to `b` passes `a`.
    fn dominates(&self, a: usize, mut b: usize) -> bool {
        while self.depth[b] > self.depth[a] {
            b = self.idom[b];
        }
        a == b
    }

    /// Per block in a natural loop: the immediate dominator of the header of
    /// the outermost such loop (outside it, and above every block of it).
    fn loop_preheaders(&self) -> Vec<Option<usize>> {
        let n = self.preds.len();
        let mut headers = vec![None::<usize>; n];
        let mut seen = vec![usize::MAX; n];
        for &header in self.order.iter().skip(1) {
            let mut stack: Vec<usize> = self.preds[header]
                .iter()
                .copied()
                .filter(|&tail| self.dominates(header, tail))
                .collect();
            if stack.is_empty() {
                continue;
            }
            stack.push(header);
            while let Some(b) = stack.pop() {
                // (A block the header does not dominate is no member: only
                // an irreducible graph reaches one.)
                if seen[b] == header || !self.dominates(header, b) {
                    continue;
                }
                seen[b] = header;
                if headers[b].is_none_or(|old| self.depth[header] < self.depth[old]) {
                    headers[b] = Some(header);
                }
                if b != header {
                    stack.extend(&self.preds[b]);
                }
            }
        }
        headers.into_iter().map(|h| h.map(|h| self.idom[h])).collect()
    }
}

/// A `dx.op.rawBufferLoad` of whole dwords at a byte address.
struct RawLoad {
    func: u32,
    handle: V,
    at: V,
    align: V,
    /// Dwords read: 1 to 4 (masks 1, 3, 7, 15).
    width: u32,
}

/// A byte address as `terms` (sorted) plus `offset`, every partial sum of
/// which lies below 2^32.
struct Split {
    terms: Vec<V>,
    offset: u64,
}

/// What makes two instructions without an effect one value, for
/// [`Module::place_descriptors`] and [`Module::hoist_heap_handles`].
#[derive(PartialEq, Eq, Hash)]
enum Key {
    Bin(u8, Ty, V, V),
    Cast(u8, Ty, V),
    Cmp(u8, V, V),
    Select(V, V, V),
    Extract(V, u32),
    Call(u32, Vec<V>),
}

/// [`Module::place_descriptors`]: a value number of a draw-invariant
/// expression.
struct Placed {
    /// Its first instruction, which every other one of it becomes.
    inst: u32,
    /// The nearest block above every instruction of it.
    common: usize,
    /// Where it is made, if it moves.
    move_to: Option<usize>,
    /// Made in more than one block.
    across: bool,
}

/// One coalescing candidate of [`Module::coalesce_raw_loads`].
struct Candidate {
    pos: usize,
    inst: u32,
    off: u64,
    width: u32,
    addr: V,
    /// Its offset is the terms' sum plus `off` modulo 2^32 only (a constant
    /// added that may wrap).
    modular: bool,
}

impl Module {
    /// The passes of this module run once after the clean-up rounds of
    /// [`Module::optimise`] (the clean-up rounds run
    /// [`Module::coalesce_raw_loads`] and [`Module::hoist_heap_handles`]
    /// themselves). Returns whether anything changed.
    pub(super) fn vectorise(&mut self, passes: u32) -> bool {
        if self.blocks.is_empty() {
            return false;
        }
        let mut changed = false;
        if passes & LOADS != 0 {
            changed |= self.coalesce_raw_reads();
        }
        if passes & FIXED != 0 && self.may_place(passes) {
            changed |= self.place_descriptors();
        }
        if passes & DEAD != 0 {
            if passes & LOADS != 0 {
                // Unread extracts would keep their dwords.
                let effects = self.effects();
                self.drop_dead_insts(&effects);
                // A load made narrower may go with its neighbours now: the
                // same again until nothing changes (each round has fewer
                // loads), so that a second `optimise` finds nothing more.
                for _ in 0..4 {
                    if !self.narrow_raw_loads() {
                        break;
                    }
                    changed = true;
                    if !(self.coalesce_raw_loads() | self.coalesce_raw_reads()) {
                        break;
                    }
                }
            }
            changed |= self.dedup_barriers();
        }
        changed
    }

    /// Whether [`Module::place_descriptors`] and
    /// [`Module::hoist_heap_handles`] may lengthen the lives of handles:
    /// not in a shader of more than [`CHEAP_REUSE_BLOCK_THRESHOLD`] blocks
    /// under [`CFG_MERGE`], where `Module::merge` keeps the reuse of handles
    /// shallow for the same reason (registers of large ray-tracing shaders).
    fn may_place(&self, passes: u32) -> bool {
        passes & CFG_MERGE == 0
            || self.reached().iter().filter(|&&r| r).count() <= CHEAP_REUSE_BLOCK_THRESHOLD
    }

    fn dom(&self) -> Dom {
        let tree = self.dominator_tree();
        let n = self.blocks.len();
        let mut idom = vec![usize::MAX; n];
        let mut depth = vec![0; n];
        if let Some(&entry) = tree.order.first() {
            idom[entry] = entry;
        }
        for &b in &tree.order {
            for &c in &tree.children[b] {
                idom[c] = b;
            }
        }
        for &b in tree.order.iter().skip(1) {
            depth[b] = depth[idom[b]] + 1;
        }
        Dom {
            order: tree.order,
            preds: tree.preds,
            idom,
            depth,
        }
    }

    /// The arguments of `v` if it is a call of the function named `name`.
    fn call_named(&self, v: V, name: &str) -> Option<&[V]> {
        let V::Inst(i) = v else { return None };
        let Op::Call(f, args) = &self.insts[i as usize].op else {
            return None;
        };
        (self.funcs[*f as usize].name == name).then_some(&args[..])
    }

    fn is_undef(&self, v: V) -> bool {
        matches!(v, V::Const(c) if self.consts[c as usize].1 == Const::Undef)
    }

    /// The operands of `v` if it is `dx.op.binary.i32` of opcode `code`.
    fn binary_i32(&self, v: V, code: u64) -> Option<(V, V)> {
        match self.call_named(v, "dx.op.binary.i32")? {
            &[op, a, b] if self.int_k(op) == Some((32, code)) => Some((a, b)),
            _ => None,
        }
    }

    /// `v` as `umin(x, k)` (`dx.op.binary` UMin 40) of a constant `k`.
    fn umin_k(&self, v: V) -> Option<(V, u64)> {
        let (a, b) = self.binary_i32(v, 40)?;
        match (self.int_k(a), self.int_k(b)) {
            (None, Some((32, k))) => Some((a, k)),
            (Some((32, k)), None) => Some((b, k)),
            _ => None,
        }
    }

    /// Instruction `i` as a raw load of whole dwords at a byte address (not
    /// a structured one: those are bounded by record).
    fn raw_load(&self, i: u32) -> Option<RawLoad> {
        let Op::Call(func, args) = &self.insts[i as usize].op else {
            return None;
        };
        if !matches!(
            self.funcs[*func as usize].name.as_str(),
            "dx.op.rawBufferLoad.i32" | "dx.op.rawBufferLoad.f32"
        ) {
            return None;
        }
        let &[_, handle, at, element, mask, align] = &args[..] else {
            return None;
        };
        if !self.is_undef(element)
            || self.is_undef(at)
            || !self.int_k(align).is_some_and(|(bits, k)| bits == 32 && k >= 4)
        {
            return None;
        }
        let width = match self.int_k(mask)? {
            (8, 1) => 1,
            (8, 3) => 2,
            (8, 7) => 3,
            (8, 15) => 4,
            _ => return None,
        };
        Some(RawLoad {
            func: *func,
            handle,
            at,
            align,
            width,
        })
    }

    /// Whether `handle` is annotated as a raw buffer SRV (kind 11, without
    /// the UAV bit).
    fn raw_srv(&self, handle: V) -> bool {
        let Some(&[_, _, V::Const(props)]) = self.call_named(handle, "dx.op.annotateHandle") else {
            return false;
        };
        let Const::Aggregate(words) = &self.consts[props as usize].1 else {
            return false;
        };
        words
            .first()
            .is_some_and(|&w| self.int_k(V::Const(w)) == Some((32, 11)))
    }

    /// Per instruction: the components (bits 0-3) the blocks extract of it,
    /// or [`ALL_USES`] where anything else reads it (a join, a branch, a
    /// status component, any other operation).
    fn extracted_lanes(&self) -> Vec<u8> {
        let mut used = vec![0u8; self.insts.len()];
        let mut all = |v: V| {
            if let V::Inst(i) = v {
                used[i as usize] = ALL_USES;
            }
        };
        for blk in &self.blocks {
            for &p in &blk.phis {
                for_each_operand(&self.insts[p as usize].op, &mut all);
            }
            if let Some(Term::CondBr(c, ..)) = blk.term {
                all(c);
            }
        }
        for blk in &self.blocks {
            for &i in &blk.body {
                match self.insts[i as usize].op {
                    Op::Extract(V::Inst(src), lane @ 0..=3) => {
                        if used[src as usize] != ALL_USES {
                            used[src as usize] |= 1 << lane;
                        }
                    }
                    ref op => for_each_operand(op, |v| {
                        if let V::Inst(src) = v {
                            used[src as usize] = ALL_USES;
                        }
                    }),
                }
            }
        }
        used
    }

    /// [`RANGE`](super::RANGE)'s interval of each integer instruction of the
    /// reached blocks (`None`: every value of its width), from its operands
    /// alone: walked once, each block after those that dominate it, with no
    /// branch's refinement (which holds only below the branch).
    fn address_spans(&self) -> Vec<Option<Span>> {
        let mut spans = vec![None; self.insts.len()];
        if self.blocks.is_empty() {
            return spans;
        }
        let tree = self.dominator_tree();
        let rf = self.range_funcs();
        for &b in &tree.order {
            for &i in self.blocks[b].phis.iter().chain(&self.blocks[b].body) {
                spans[i as usize] = self.span(&spans, i, &rf);
            }
        }
        spans
    }

    /// The most a 32-bit integer `v` can be.
    fn max_of(&self, spans: &[Option<Span>], v: V) -> u64 {
        self.span_of(spans, v)
            .map_or(u64::from(u32::MAX), |(_, hi)| hi.min(u64::from(u32::MAX)))
    }

    /// Whether `a + b` (32-bit) cannot wrap.
    fn sum_fits(&self, spans: &[Option<Span>], a: V, b: V) -> bool {
        self.max_of(spans, a) + self.max_of(spans, b) <= u64::from(u32::MAX)
    }

    /// `at` as [`Split`]: through sums that cannot wrap, `or`s of constants
    /// with bits the other side has clear, clamps that cannot change their
    /// operand, and wrap guards (`lower.rs` `shifted`, either form) of sums
    /// that cannot wrap.
    fn split_address(&self, spans: &[Option<Span>], at: V) -> Split {
        let mut s = Split {
            terms: Vec::new(),
            offset: 0,
        };
        self.split_into(spans, at, SPLIT_DEPTH, &mut s);
        s.terms.sort_unstable();
        s
    }

    fn split_into(&self, spans: &[Option<Span>], at: V, depth: u32, s: &mut Split) {
        if let Some((32, k)) = self.int_k(at) {
            s.offset += k;
            return;
        }
        if let V::Inst(i) = at
            && depth > 0
            && self.int_bits(self.insts[i as usize].ty) == Some(32)
        {
            let next = depth - 1;
            if let Some((x, k)) = self.umin_k(at)
                && self.max_of(spans, x) <= k
            {
                return self.split_into(spans, x, next, s);
            }
            // `umax(x + y, x)`: the sum where it cannot wrap.
            if let Some((a, b)) = self.binary_i32(at, 39) {
                for (sum, term) in [(a, b), (b, a)] {
                    if let V::Inst(si) = sum
                        && let Op::Bin(Bin::Add, x, y) = self.insts[si as usize].op
                        && (term == x || term == y)
                        && self.sum_fits(spans, x, y)
                    {
                        return self.split_into(spans, sum, next, s);
                    }
                }
            }
            match self.insts[i as usize].op {
                // `select(x + y <u y, _, x + y)`: the compare never holds.
                Op::Select(V::Inst(c), _, sum) => {
                    if let Op::Cmp(pred::IULT, l, base) = self.insts[c as usize].op
                        && l == sum
                        && let V::Inst(si) = sum
                        && let Op::Bin(Bin::Add, x, y) = self.insts[si as usize].op
                        && (base == x || base == y)
                        && self.sum_fits(spans, x, y)
                    {
                        return self.split_into(spans, sum, next, s);
                    }
                }
                Op::Bin(Bin::Add, a, b) if self.sum_fits(spans, a, b) => {
                    self.split_into(spans, a, next, s);
                    return self.split_into(spans, b, next, s);
                }
                Op::Bin(Bin::Or, a, b) => {
                    for (base, literal) in [(a, b), (b, a)] {
                        if let Some((32, k)) = self.int_k(literal)
                            && self.low_bits_zero(base, 64 - k.leading_zeros(), SPLIT_DEPTH)
                        {
                            s.offset += k;
                            return self.split_into(spans, base, next, s);
                        }
                    }
                }
                _ => {}
            }
        }
        s.terms.push(at);
    }

    /// `at` as `lower.rs` `shifted`'s guard of a sum that may wrap: `(x,
    /// s)` of `umax(x + s, x)` (as [`RANGE`](super::RANGE) leaves it) or of
    /// `select(x + s <u s, x, x + s)` (either compare): `x + s` where it does
    /// not wrap, else `x`.
    fn wrap_guard(&self, spans: &[Option<Span>], at: V) -> Option<(V, V)> {
        let add = |sum: V| match sum {
            V::Inst(i) => match self.insts[i as usize].op {
                Op::Bin(Bin::Add, a, b) if !self.sum_fits(spans, a, b) => Some((a, b)),
                _ => None,
            },
            _ => None,
        };
        let other = |(a, b): (V, V), x: V| {
            if x == a {
                Some((x, b))
            } else if x == b {
                Some((x, a))
            } else {
                None
            }
        };
        if let Some((p, q)) = self.binary_i32(at, 39) {
            return [(p, q), (q, p)]
                .into_iter()
                .find_map(|(sum, x)| other(add(sum)?, x));
        }
        let V::Inst(i) = at else { return None };
        let Op::Select(V::Inst(c), wrapped, kept) = self.insts[i as usize].op else {
            return None;
        };
        let terms = add(kept)?;
        let (sum, term) = match self.insts[c as usize].op {
            Op::Cmp(pred::IULT, l, r) => (l, r),
            Op::Cmp(pred::IUGT, l, r) => (r, l),
            _ => return None,
        };
        (sum == kept && (term == terms.0 || term == terms.1)).then_some(())?;
        other(terms, wrapped)
    }

    /// Whether the 32-bit `s` never lies in `[2^32 - hi, 2^32 - 1 - lo]`:
    /// then for no `x1 < x2` in `[lo, hi]` does `x2 + s` wrap and `x1 + s`
    /// not (`lo < hi < 2^32`). Where `s` is below `2^32 - hi`, or a multiple
    /// of `2^n` with none in `(lo, hi]` (`2^32 - m` is one where `m` is), or
    /// a choice or join of such values.
    fn never_splits(&self, spans: &[Option<Span>], s: V, lo: u64, hi: u64, depth: u32) -> bool {
        let top = 1u64 << 32;
        if hi >= top || lo > hi {
            return false;
        }
        if self.max_of(spans, s) < top - hi {
            return true;
        }
        let n = self.low_zeros(s, SPLIT_DEPTH);
        if n > 0 && hi >> n == lo >> n {
            return true;
        }
        let V::Inst(i) = s else { return false };
        if depth == 0 {
            return false;
        }
        let of = |v: V| self.never_splits(spans, v, lo, hi, depth - 1);
        match &self.insts[i as usize].op {
            &Op::Select(_, a, b) => of(a) && of(b),
            Op::Phi(incoming) if (1..=4).contains(&incoming.len()) => {
                incoming.iter().all(|&(v, _)| v != s && of(v))
            }
            _ => false,
        }
    }

    /// [`Module::never_splits`] of the sum `y` of `terms` (none of whose
    /// partial sums wraps; at most `high`, its low `zeros` bits clear): for
    /// every `y`, every `y + c` of `c` in `[lo, hi]` wraps or none does.
    fn sum_never_splits(
        &self,
        spans: &[Option<Span>],
        terms: &[V],
        high: u64,
        zeros: u32,
        lo: u64,
        hi: u64,
    ) -> bool {
        match terms {
            [] => true,
            &[y] => self.never_splits(spans, y, lo, hi, SPLIT_DEPTH),
            _ => high + hi < 1 << 32 || (zeros > 0 && hi >> zeros == lo >> zeros),
        }
    }

    /// Under `lower.rs` `shifted`'s guard `umax(x + s, x)`, for the offsets
    /// `x = y + c` of a run (`c` in `[c0, c1]`, `y`'s low `y_zeros` bits
    /// clear, `x` within `x_range` where known): whether, of two offsets
    /// `x1 < x2` of it, `x2 + s` never wraps while `x1 + s` does not, or does
    /// only where `x2`, then the guarded address, is past the `clamp`: then
    /// `x2 + s` is at least 2^32, and `x2 > 2^32 - s`, past the clamp where
    /// `s` is at most `2^32 - CLAMP`. Else `s` is never in `[2^32 - x2,
    /// 2^32 - 1 - x1]`: below `2^32 - max x`, or a multiple of `2^k` (`2^32 -
    /// m` then is where `m` is) whose `y` is too, with none in `(c0, c1]`
    /// (`x1 = c0` and `x2 = x1 + c - c0` modulo `2^k`). A choice or join of
    /// such values is one.
    #[allow(clippy::too_many_arguments)]
    fn guard_one_way(
        &self,
        spans: &[Option<Span>],
        s: V,
        y_zeros: u32,
        (c0, c1): (u64, u64),
        x_range: Option<(u64, u64)>,
        clamped: bool,
        depth: u32,
    ) -> bool {
        let top = 1u64 << 32;
        let max = self.max_of(spans, s);
        if clamped && max <= top - CLAMP {
            return true;
        }
        if let Some((_, hi)) = x_range
            && hi < top
            && max < top - hi
        {
            return true;
        }
        let k = self.low_zeros(s, SPLIT_DEPTH).min(y_zeros);
        if k > 0 && c1 >> k == c0 >> k {
            return true;
        }
        let V::Inst(i) = s else { return false };
        if depth == 0 {
            return false;
        }
        let of = |v: V| self.guard_one_way(spans, v, y_zeros, (c0, c1), x_range, clamped, depth - 1);
        match &self.insts[i as usize].op {
            // (An offset in the heap view, where its tag chooses it, is
            // below `CONSTANTS_REACH`, at most `2^32 - CLAMP`.)
            &Op::Select(c, a, b) => ((clamped && self.tagged_heap_offset(c, a)) || of(a)) && of(b),
            Op::Phi(incoming) if (1..=4).contains(&incoming.len()) => {
                incoming.iter().all(|&(v, _)| v != s && of(v))
            }
            _ => false,
        }
    }

    /// Whether `offset`, chosen where `cond` holds, is `lower.rs` `in_heap`'s
    /// offset `word << 4` of a word of the host's lists (`SLOT_TABLES`)
    /// under its tag `(word >> 31) != 0` (or `word <s 0`). The host tags a
    /// word only with the place of bytes its heap view shows (`larp-gpu`
    /// `HostHeap::heap_view`, a view of at most `CONSTANTS_REACH` bytes), in
    /// 16-byte units below bit 28: where the tag holds, the offset is below
    /// `CONSTANTS_REACH`.
    fn tagged_heap_offset(&self, cond: V, offset: V) -> bool {
        let op_of = |v: V| match v {
            V::Inst(i) => Some(&self.insts[i as usize].op),
            _ => None,
        };
        let word = match op_of(cond) {
            Some(&Op::Cmp(pred::NE, flag, zero)) if self.int_k(zero) == Some((32, 0)) => match op_of(flag) {
                Some(&Op::Bin(Bin::LShr, w, top)) if self.int_k(top) == Some((32, 31)) => w,
                _ => return false,
            },
            Some(&Op::Cmp(pred::SLT, w, zero)) if self.int_k(zero) == Some((32, 0)) => w,
            _ => return false,
        };
        matches!(op_of(offset), Some(&Op::Bin(Bin::Shl, w, four))
            if w == word && self.int_k(four) == Some((32, 4)))
            && self.list_word(word, 4)
    }

    /// Whether `v` is a dword of the host's lists (`SLOT_TABLES`), as an
    /// integer or a float's bits, or a choice or join of such dwords (or of
    /// constants whose tag is clear).
    fn list_word(&self, mut v: V, depth: u32) -> bool {
        if let V::Inst(i) = v
            && let Op::Cast(Cast::Bitcast, x) = self.insts[i as usize].op
        {
            v = x;
        }
        let i = match v {
            V::Inst(i) => i,
            _ => return self.int_k(v).is_some_and(|(bits, k)| bits == 32 && k >> 31 == 0),
        };
        match &self.insts[i as usize].op {
            &Op::Extract(V::Inst(load), lane) => self.raw_load(load).is_some_and(|r| {
                lane < r.width && self.host_table_slot(r.handle) == Some(SLOT_TABLES)
            }),
            &Op::Select(_, a, b) if depth > 0 => self.list_word(a, depth - 1) && self.list_word(b, depth - 1),
            Op::Phi(incoming) if depth > 0 && (1..=4).contains(&incoming.len()) => {
                incoming.iter().all(|&(x, _)| x != v && self.list_word(x, depth - 1))
            }
            _ => false,
        }
    }

    /// `x` as [`Split`] after the constants added on top of it, which may
    /// wrap: `(split, whether it is so only modulo 2^32)`.
    fn split_modular(&self, spans: &[Option<Span>], mut x: V) -> (Split, bool) {
        let mut k = 0u64;
        let mut modular = false;
        for _ in 0..SPLIT_DEPTH {
            let V::Inst(i) = x else { break };
            let Op::Bin(Bin::Add, a, b) = self.insts[i as usize].op else { break };
            if self.int_bits(self.insts[i as usize].ty) != Some(32) {
                break;
            }
            let (y, constant, c) = match (self.int_k(a), self.int_k(b)) {
                (None, Some((32, c))) => (a, b, c),
                (Some((32, c)), None) => (b, a, c),
                _ => break,
            };
            modular |= !self.sum_fits(spans, y, constant);
            k += c;
            x = y;
        }
        let mut s = self.split_address(spans, x);
        s.offset += k;
        if modular {
            s.offset &= u64::from(u32::MAX);
        }
        (s, modular)
    }

    /// How many low bits of the 32-bit integer `v` are always clear (32 for
    /// zero).
    fn low_zeros(&self, v: V, depth: u32) -> u32 {
        if let Some((_, k)) = self.int_k(v) {
            return (k as u32).trailing_zeros();
        }
        let V::Inst(i) = v else { return 0 };
        if depth == 0 || self.int_bits(self.insts[i as usize].ty) != Some(32) {
            return 0;
        }
        let of = |x: V| self.low_zeros(x, depth - 1);
        match self.insts[i as usize].op {
            Op::Bin(Bin::Shl, x, sh) => match self.int_k(sh) {
                Some((_, sh)) if sh < 32 => (of(x) + sh as u32).min(32),
                _ => 0,
            },
            Op::Bin(Bin::Mul, a, b) => (of(a) + of(b)).min(32),
            Op::Bin(Bin::And, a, b) => of(a).max(of(b)),
            Op::Bin(Bin::Add | Bin::Sub | Bin::Or | Bin::Xor, a, b) | Op::Select(_, a, b) => {
                of(a).min(of(b))
            }
            _ => 0,
        }
    }

    /// Whether the low `count` bits of the integer `v` are clear.
    fn low_bits_zero(&self, v: V, count: u32, depth: u32) -> bool {
        if count == 0 {
            return true;
        }
        if let Some((_, k)) = self.int_k(v) {
            return k.trailing_zeros() >= count;
        }
        let V::Inst(i) = v else { return false };
        if depth == 0 {
            return false;
        }
        let aligned = |x: V| self.low_bits_zero(x, count, depth - 1);
        match self.insts[i as usize].op {
            Op::Bin(Bin::Shl, x, sh) => self.int_k(sh).is_some_and(|(bits, sh)| {
                sh < u64::from(bits)
                    && self.low_bits_zero(x, count.saturating_sub(sh as u32), depth - 1)
            }),
            Op::Bin(Bin::Add | Bin::Sub | Bin::Or | Bin::Xor, a, b) | Op::Select(_, a, b) => {
                aligned(a) && aligned(b)
            }
            Op::Bin(Bin::And, a, b) => aligned(a) || aligned(b),
            _ => false,
        }
    }

    /// Points every extract of `(load, component)` in `map` at its new load
    /// and component.
    fn move_extracts(&mut self, map: &FxHashMap<(u32, u32), (u32, u32)>) {
        if map.is_empty() {
            return;
        }
        let (blocks, insts) = (&self.blocks, &mut self.insts);
        for blk in blocks {
            for &i in &blk.body {
                if let Op::Extract(V::Inst(src), k) = insts[i as usize].op
                    && let Some(&(wide, lane)) = map.get(&(src, k))
                {
                    insts[i as usize].op = Op::Extract(V::Inst(wide), lane);
                }
            }
        }
    }

    /// [`LOADS`]: per block and region between instructions with an effect,
    /// the raw SRV loads of one handle, function, alignment, clamp and sum
    /// of values, by offset: each run of them within 16 bytes (a dword
    /// between two of them may go unread) becomes one load at the run's
    /// lowest offset, in the place of the run's first load, with the extracts
    /// of the others taking their components of it. Only loads whose every
    /// use is an extract of a component they read. Returns whether anything
    /// changed.
    pub(super) fn coalesce_raw_loads(&mut self) -> bool {
        if self.blocks.is_empty() {
            return false;
        }
        let used = self.extracted_lanes();
        let effects = self.effects();
        let spans = self.address_spans();
        let n = self.insts.len();
        // Where each instruction of a body is (a join is above every one of
        // its block's, and a value of another block that a body reads is
        // made in a block above it).
        let mut def_block = vec![usize::MAX; n];
        let mut def_pos = vec![0usize; n];
        for (b, blk) in self.blocks.iter().enumerate() {
            for (pos, &i) in blk.body.iter().enumerate() {
                def_block[i as usize] = b;
                def_pos[i as usize] = pos;
            }
        }
        let before = |v: V, b: usize, pos: usize| match v {
            V::Inst(i) => def_block[i as usize] != b || def_pos[i as usize] < pos,
            _ => true,
        };
        let i32t = self.int(32);
        let mut moved: FxHashMap<(u32, u32), (u32, u32)> = FxHashMap::default();
        let mut changed = false;
        type GroupKey = (usize, V, u32, V, bool, Option<V>, u64, Vec<V>);
        for b in 0..self.blocks.len() {
            let mut region = 0usize;
            let mut groups: BTreeMap<GroupKey, Vec<Candidate>> = BTreeMap::new();
            for (pos, &i) in self.blocks[b].body.iter().enumerate() {
                if self.class(&effects, i) == Effect::Writes {
                    region += 1;
                    continue;
                }
                let Some(r) = self.raw_load(i) else { continue };
                let lanes = used[i as usize];
                if r.width == 4 || lanes == ALL_USES || lanes >> r.width != 0 || !self.raw_srv(r.handle)
                {
                    continue;
                }
                // `shader.rs` `op`'s clamp that may change its operand: the
                // loads of one clamped sum go together.
                let (inner, clamped) = match self.umin_k(r.at) {
                    Some((x, CLAMP)) if self.max_of(&spans, x) > CLAMP => (x, true),
                    _ => (r.at, false),
                };
                // `lower.rs` `shifted`'s guard of a sum that may wrap: the
                // loads of one shift go together, by their offsets.
                let (shift, x) = match self.wrap_guard(&spans, inner) {
                    Some((x, shift)) => (Some(shift), x),
                    None => (None, inner),
                };
                let (s, modular) = self.split_modular(&spans, x);
                if !s.terms.is_empty() && s.offset >= 0x1000_0000 {
                    continue;
                }
                // (Offsets a whole number of dwords apart only: each dword
                // of the wide load is then one of a narrow load's.)
                let key = (region, r.handle, r.func, r.align, clamped, shift, s.offset % 4, s.terms);
                groups.entry(key).or_default().push(Candidate {
                    pos,
                    inst: i,
                    off: s.offset,
                    width: r.width,
                    addr: r.at,
                    modular,
                });
            }
            let mut removed = vec![false; self.blocks[b].body.len()];
            let mut insertions: Vec<(usize, u32)> = Vec::new();
            for ((_, handle, _, _, clamped, shift, _, terms), mut cands) in groups {
                if cands.len() < 2 {
                    continue;
                }
                cands.sort_by_key(|c| (c.off, c.pos));
                // The sum `y` of the terms (none of whose partial sums
                // wraps): its interval, and its low bits always clear.
                let (low_terms, high_terms) = terms.iter().fold((0, 0), |(lo, hi), &t| {
                    let (l, h) = self.span_of(&spans, t).unwrap_or((0, u64::from(u32::MAX)));
                    (lo + l, hi + h)
                });
                let y_zeros = terms.iter().map(|&t| self.low_zeros(t, SPLIT_DEPTH)).min().unwrap_or(32);
                let mut i = 0;
                while i < cands.len() {
                    let start = cands[i].off;
                    let mut end = start + 4 * u64::from(cands[i].width);
                    let mut run = vec![i];
                    let mut modular = cands[i].modular;
                    let mut j = i + 1;
                    while j < cands.len() && end - start < 16 {
                        let c = &cands[j];
                        let c_end = c.off + 4 * u64::from(c.width);
                        // The offsets `y + off` of the run lie a whole run
                        // apart: where one is only modulo 2^32, all of them
                        // wrap or none does.
                        let wraps = modular || c.modular;
                        let apart = !wraps
                            || self.sum_never_splits(&spans, &terms, high_terms, y_zeros, start, c.off);
                        // Under a guard, the same of each offset plus the
                        // shift, or the one that wraps alone lands past the
                        // clamp (`Module::guard_one_way`).
                        let x_range = (!wraps).then_some((low_terms + start, high_terms + c.off));
                        let one_way = shift.is_none_or(|s| {
                            self.guard_one_way(&spans, s, y_zeros, (start, c.off), x_range, clamped, SPLIT_DEPTH)
                        });
                        if c.off >= end && c.off <= end + 4 && c_end - start <= 16 && apart && one_way {
                            modular |= c.modular;
                            end = c_end;
                            run.push(j);
                            j += 1;
                        } else if c.off < end {
                            // Overlaps the run: stays a load of its own.
                            j += 1;
                        } else {
                            break;
                        }
                    }
                    if run.len() < 2 {
                        i += 1;
                        continue;
                    }
                    i = j;
                    let first_pos = run.iter().map(|&k| cands[k].pos).min().expect("a run");
                    let low = &cands[run[0]];
                    if !before(handle, b, first_pos) || !terms.iter().all(|&t| before(t, b, first_pos)) {
                        continue;
                    }
                    let (low_inst, low_pos, low_off, low_addr) = (low.inst, low.pos, low.off, low.addr);
                    let addr = if before(low_addr, b, first_pos) {
                        low_addr
                    } else if shift.is_some() {
                        // (A guarded address is not made again.)
                        continue;
                    } else {
                        // The lowest address again, from its terms, above
                        // the run's first load: the same sum (no partial sum
                        // wraps), under the same clamp.
                        let mut push = |m: &mut Module, op: Op| {
                            let id = m.insts.len() as u32;
                            m.insts.push(Inst { ty: i32t, op });
                            insertions.push((first_pos, id));
                            V::Inst(id)
                        };
                        let mut acc = None;
                        for &t in &terms {
                            acc = Some(match acc {
                                None => t,
                                Some(a) => push(self, Op::Bin(Bin::Add, a, t)),
                            });
                        }
                        let k = self.i32(low_off as u32);
                        let mut acc = match acc {
                            None => k,
                            Some(a) if low_off != 0 => push(self, Op::Bin(Bin::Add, a, k)),
                            Some(a) => a,
                        };
                        if clamped {
                            let V::Inst(clamp) = low_addr else { continue };
                            let (f, code) = match &self.insts[clamp as usize].op {
                                Op::Call(f, args) => (*f, args[0]),
                                _ => continue,
                            };
                            let limit = self.i32(CLAMP as u32);
                            acc = push(self, Op::Call(f, vec![code, acc, limit]));
                        }
                        acc
                    };
                    let dwords = ((end - start) / 4) as u32;
                    let mask = self.i8(((1u32 << dwords) - 1) as u8);
                    if let Op::Call(_, ref mut args) = self.insts[low_inst as usize].op {
                        args[2] = addr;
                        args[4] = mask;
                    }
                    if low_pos != first_pos {
                        removed[low_pos] = true;
                        insertions.push((first_pos, low_inst));
                    }
                    for &k in &run {
                        let c = &cands[k];
                        let base = ((c.off - start) / 4) as u32;
                        if c.inst != low_inst {
                            removed[c.pos] = true;
                        }
                        for lane in 0..c.width {
                            if c.inst != low_inst || base != 0 {
                                moved.insert((c.inst, lane), (low_inst, base + lane));
                            }
                        }
                    }
                    changed = true;
                }
            }
            if insertions.is_empty() && !removed.contains(&true) {
                continue;
            }
            insertions.sort_by_key(|&(pos, _)| pos);
            let old = std::mem::take(&mut self.blocks[b].body);
            let mut body = Vec::with_capacity(old.len() + insertions.len());
            let mut ins = insertions.into_iter().peekable();
            for (pos, id) in old.into_iter().enumerate() {
                while let Some(&(at, new)) = ins.peek()
                    && at == pos
                {
                    body.push(new);
                    ins.next();
                }
                if !removed[pos] {
                    body.push(id);
                }
            }
            body.extend(ins.map(|(_, id)| id));
            self.blocks[b].body = body;
        }
        self.move_extracts(&moved);
        changed
    }

    /// [`LOADS`]: raw loads of one handle, function, alignment and sum of
    /// values, one after another in a block (other reads may stand between
    /// them, nothing with an effect), each beginning where the last ends,
    /// become the first of them, made wider (up to four dwords). Of any raw
    /// view, the title's writable ones too (a thread's own stores are
    /// effects, which stop a run). Returns whether anything changed.
    fn coalesce_raw_reads(&mut self) -> bool {
        struct Pending {
            inst: u32,
            func: u32,
            handle: V,
            align: V,
            terms: Vec<V>,
            offset: u64,
            width: u32,
        }
        let used = self.extracted_lanes();
        let effects = self.effects();
        let spans = self.address_spans();
        // (the first load, its dwords) of each run of two or more
        let mut widened: Vec<(u32, u32)> = Vec::new();
        let mut moved: FxHashMap<(u32, u32), (u32, u32)> = FxHashMap::default();
        let mut gone = vec![false; self.insts.len()];
        let mut flush = |pending: &mut Vec<Pending>| {
            if let [first, later @ ..] = &pending[..]
                && !later.is_empty()
            {
                let mut width = first.width;
                for read in later {
                    for lane in 0..read.width {
                        moved.insert((read.inst, lane), (first.inst, width + lane));
                    }
                    gone[read.inst as usize] = true;
                    width += read.width;
                }
                widened.push((first.inst, width));
            }
            pending.clear();
        };
        for blk in &self.blocks {
            let mut pending: Vec<Pending> = Vec::with_capacity(4);
            let mut width = 0;
            for &i in &blk.body {
                match self.raw_load(i) {
                    Some(r) if r.width < 4 => {
                        let lanes = used[i as usize];
                        let s = self.split_address(&spans, r.at);
                        let mergeable = lanes != ALL_USES
                            && lanes >> r.width == 0
                            && !(s.terms.is_empty() && !s.offset.is_multiple_of(4));
                        let follows = pending.first().is_some_and(|f| {
                            f.func == r.func
                                && f.handle == r.handle
                                && f.align == r.align
                                && f.terms == s.terms
                                && f.offset + 4 * u64::from(width) == s.offset
                                && width + r.width <= 4
                        });
                        if !follows || !mergeable {
                            flush(&mut pending);
                            width = 0;
                        }
                        if mergeable {
                            width += r.width;
                            pending.push(Pending {
                                inst: i,
                                func: r.func,
                                handle: r.handle,
                                align: r.align,
                                terms: s.terms,
                                offset: s.offset,
                                width: r.width,
                            });
                            if width == 4 {
                                flush(&mut pending);
                                width = 0;
                            }
                        }
                    }
                    Some(_) => {}
                    None if self.class(&effects, i) == Effect::Writes => {
                        // Even a read-only view may lie in memory a writable
                        // one shows: stop at every effect.
                        flush(&mut pending);
                        width = 0;
                    }
                    None => {}
                }
            }
            flush(&mut pending);
        }
        if widened.is_empty() {
            return false;
        }
        for (inst, width) in widened {
            let mask = self.i8(((1u32 << width) - 1) as u8);
            if let Op::Call(_, ref mut args) = self.insts[inst as usize].op {
                args[4] = mask;
            }
        }
        for blk in &mut self.blocks {
            blk.body.retain(|&i| !gone[i as usize]);
        }
        self.move_extracts(&moved);
        true
    }

    /// [`LOADS`]: a raw load whose last dwords nothing extracts reads only
    /// up to the last one extracted, at the same address. Returns whether
    /// anything changed.
    fn narrow_raw_loads(&mut self) -> bool {
        let used = self.extracted_lanes();
        let mut narrowed = Vec::new();
        for blk in &self.blocks {
            for &i in &blk.body {
                let lanes = used[i as usize];
                if lanes == 0 || lanes == ALL_USES {
                    continue;
                }
                let Some(r) = self.raw_load(i) else { continue };
                let top = 8 - lanes.leading_zeros();
                if top < r.width {
                    narrowed.push((i, top));
                }
            }
        }
        for &(i, top) in &narrowed {
            let mask = self.i8(((1u32 << top) - 1) as u8);
            if let Op::Call(_, ref mut args) = self.insts[i as usize].op {
                args[4] = mask;
            }
        }
        !narrowed.is_empty()
    }

    fn key(&self, op: &Op, ty: Ty) -> Option<Key> {
        Some(match *op {
            Op::Bin(o, a, b) => {
                let commutes = matches!(o, Bin::Add | Bin::Mul | Bin::And | Bin::Or | Bin::Xor)
                    && self.int_bits(ty).is_some();
                let (a, b) = if commutes && b < a { (b, a) } else { (a, b) };
                Key::Bin(o as u8, ty, a, b)
            }
            Op::Cast(o, v) => Key::Cast(o as u8, ty, v),
            Op::Cmp(p, a, b) => Key::Cmp(p, a, b),
            Op::Select(c, t, f) => Key::Select(c, t, f),
            Op::Extract(a, k) => Key::Extract(a, k),
            Op::Call(f, ref args) => Key::Call(f, args.clone()),
            _ => return None,
        })
    }

    /// `(register, space, class)` of a handle (annotated or not) a binding
    /// of one register makes, uniform.
    fn singleton_binding(&self, handle: V) -> Option<(u64, u64, u64)> {
        let made = match self.call_named(handle, "dx.op.annotateHandle") {
            Some(&[_, inner, _]) => inner,
            _ => handle,
        };
        let &[_, V::Const(bind), _, nonuniform] = self.call_named(made, "dx.op.createHandleFromBinding")?
        else {
            return None;
        };
        let Const::Aggregate(fields) = &self.consts[bind as usize].1 else {
            return None;
        };
        let field = |k: usize| fields.get(k).and_then(|&c| self.int_k(V::Const(c))).map(|(_, x)| x);
        if fields.len() != 4 || self.int_k(nonuniform) != Some((1, 0)) || field(0)? != field(1)? {
            return None;
        }
        Some((field(0)?, field(2)?, field(3)?))
    }

    /// The host table (`SLOT_TABLES`, `SLOT_SHIFTS`, `SLOT_STRIDES`) a
    /// handle shows: none of the title's views lies in them, and the host
    /// writes them before the draw.
    fn host_table_slot(&self, handle: V) -> Option<u8> {
        let (reg, space, class) = self.singleton_binding(handle)?;
        let reg = u8::try_from(reg).ok()?;
        (matches!(reg, SLOT_TABLES | SLOT_SHIFTS | SLOT_STRIDES)
            && space == u64::from(ROOT_CBV_SPACE)
            && class == 0)
            .then_some(reg)
    }

    /// Whether `v` is a row of the user-data constant buffer at a constant
    /// row.
    fn userdata_row(&self, v: V) -> bool {
        matches!(self.call_named(v, "dx.op.cbufferLoadLegacy.i32"), Some(&[_, h, row])
            if self.singleton_binding(h) == Some((0, u64::from(USER_DATA_SPACE), 2))
                && self.int_k(row).is_some())
    }

    /// Whether `at` is the byte of a table's list `lower.rs` `heap_slot`
    /// reads for a descriptor at a constant offset from a user-data dword:
    /// `((userdata + k) >> 5) << 2`, plus a constant number of dwords, under
    /// a clamp that cannot change it.
    fn fixed_table_offset(&self, spans: &[Option<Span>], mut at: V) -> bool {
        if let Some((x, k)) = self.umin_k(at)
            && self.max_of(spans, x) <= k
        {
            at = x;
        }
        let op_of = |v: V| match v {
            V::Inst(i) => Some(&self.insts[i as usize].op),
            _ => None,
        };
        if let Some(&Op::Bin(Bin::Add, a, b)) = op_of(at) {
            let small = |v: V| self.int_k(v).is_some_and(|(bits, k)| bits == 32 && k % 4 == 0 && k < 0x10_0000);
            at = if small(a) {
                b
            } else if small(b) {
                a
            } else {
                return false;
            };
        }
        let Some(&Op::Bin(Bin::Shl, index, two)) = op_of(at) else {
            return false;
        };
        let Some(&Op::Bin(Bin::LShr, mut byte, five)) = op_of(index) else {
            return false;
        };
        if self.int_k(two) != Some((32, 2)) || self.int_k(five) != Some((32, 5)) {
            return false;
        }
        if let Some(&Op::Bin(Bin::Add, a, b)) = op_of(byte) {
            byte = if self.int_k(a).is_some() {
                b
            } else if self.int_k(b).is_some() {
                a
            } else {
                return false;
            };
        }
        if let Some(&Op::Cast(Cast::Bitcast, x)) = op_of(byte) {
            byte = x;
        }
        matches!(op_of(byte), Some(&Op::Extract(row, _)) if self.userdata_row(row))
    }

    /// [`FIXED`]: instruction `i` as part of a draw-invariant expression,
    /// once its operands are: `(whether it is worth moving of itself, the
    /// undefined operand it may have)`. Every one is defined for every
    /// input (no division, shifts by a constant below the width), and the
    /// reads are of the host's tables, which the draw does not change.
    fn descriptor_op(&self, spans: &[Option<Span>], i: u32) -> Option<(bool, Option<V>)> {
        let inst = &self.insts[i as usize];
        let helper = Some((false, None));
        match &inst.op {
            Op::Bin(Bin::Add | Bin::Sub | Bin::Mul | Bin::And | Bin::Or | Bin::Xor, ..)
                if self.int_bits(inst.ty).is_some() =>
            {
                helper
            }
            Op::Bin(Bin::Shl | Bin::LShr | Bin::AShr, _, amount)
                if self.int_bits(inst.ty).is_some()
                    && self.int_k(*amount).is_some_and(|(bits, k)| k < u64::from(bits)) =>
            {
                helper
            }
            Op::Cast(
                Cast::Bitcast
                | Cast::Trunc
                | Cast::ZExt
                | Cast::SExt,
                _,
            )
            | Op::Cmp(..)
            | Op::Select(..)
            | Op::Extract(..) => helper,
            Op::Call(f, args) => match (self.funcs[*f as usize].name.as_str(), &args[..]) {
                (
                    "dx.op.rawBufferLoad.f32" | "dx.op.rawBufferLoad.i32",
                    &[_, h, at, unused, mask, _],
                ) if self.is_undef(unused) && at != unused => {
                    let slot = self.host_table_slot(h)?;
                    let lanes = match self.int_k(mask)? {
                        (8, 1) => 1,
                        (8, 3) => 2,
                        (8, 7) => 3,
                        (8, 15) => 4,
                        _ => return None,
                    };
                    let placed = if slot == SLOT_TABLES {
                        self.fixed_table_offset(spans, at)
                    } else {
                        // `lower.rs` `shift_at`: an index clamped into the
                        // table, which the host makes whole.
                        self.max_of(spans, at) <= 4 * u64::from(SLOT_STRIDES_COUNT - lanes)
                    };
                    placed.then_some((true, Some(unused)))
                }
                ("dx.op.cbufferLoadLegacy.i32", _) if self.userdata_row(V::Inst(i)) => helper,
                ("dx.op.createHandleFromBinding", &[_, _, index, nonuniform])
                    if self.int_k(index).is_some() && self.int_k(nonuniform) == Some((1, 0)) =>
                {
                    helper
                }
                ("dx.op.binary.i32", &[code, _, _]) if matches!(self.int_k(code), Some((32, 37..=40))) => {
                    helper
                }
                ("dx.op.createHandleFromHeap", &[_, _, _, nonuniform])
                    if self.int_k(nonuniform) == Some((1, 0)) =>
                {
                    Some((true, None))
                }
                ("dx.op.annotateHandle", &[_, h, _]) => {
                    Some((self.call_named(h, "dx.op.createHandleFromHeap").is_some(), None))
                }
                _ => None,
            },
            _ => None,
        }
    }

    /// [`FIXED`]: numbers the draw-invariant expressions of the function
    /// (constants, user data, the host's tables at invariant places, and
    /// uniform heap handles of invariant indices), and makes each table
    /// read or heap handle made in more than one block or inside a loop
    /// once, at the start of the block above all of its places and outside
    /// every loop, with what it is made of. A join, a lane's value or the
    /// title's memory stops it. Returns whether anything moved.
    fn place_descriptors(&mut self) -> bool {
        let dom = self.dom();
        if dom.order.len() < 2 {
            return false;
        }
        let spans = self.address_spans();
        let preheader = dom.loop_preheaders();
        let outside_loops = |mut b: usize| {
            while let Some(p) = preheader[b] {
                b = p;
            }
            b
        };
        let index_kinds = self.heap_index_kinds();
        let mut keys: FxHashMap<Key, usize> = FxHashMap::default();
        let mut values: Vec<Placed> = Vec::new();
        let mut number = vec![None::<usize>; self.insts.len()];
        for &b in &dom.order {
            for &i in &self.blocks[b].body {
                // Keep non-uniform heap indices (e.g. `getDimensions` handles)
                // unmerged so AMD's `amdxc64` does not crash (`+0x861b9f`, #1723).
                if index_kinds[i as usize] & 2 != 0 {
                    continue;
                }
                let Some((target, unused)) = self.descriptor_op(&spans, i) else {
                    continue;
                };
                let inst = &self.insts[i as usize];
                let mut op = inst.op.clone();
                let mut invariant = true;
                map_operands(&mut op, |v| match v {
                    V::Const(_) if !self.is_undef(v) || Some(v) == unused => v,
                    V::Inst(j) if number[j as usize].is_some() => {
                        V::Inst(values[number[j as usize].unwrap_or_default()].inst)
                    }
                    _ => {
                        invariant = false;
                        v
                    }
                });
                if !invariant {
                    continue;
                }
                let Some(key) = self.key(&op, inst.ty) else { continue };
                let next = values.len();
                let k = *keys.entry(key).or_insert(next);
                if k == next {
                    values.push(Placed {
                        inst: i,
                        common: b,
                        move_to: None,
                        across: false,
                    });
                }
                number[i as usize] = Some(k);
                let value = &mut values[k];
                value.across |= b != value.common;
                value.common = dom.common(b, value.common);
                if target && (value.across || preheader[b].is_some()) {
                    value.move_to = Some(value.common);
                }
            }
        }
        // Users before what they are made of: each operand goes where it is
        // above both its own places and its user's new one.
        for k in (0..values.len()).rev() {
            if values[k].move_to.is_none() {
                continue;
            }
            let at = outside_loops(values[k].common);
            values[k].move_to = Some(at);
            let mut operands = Vec::new();
            for_each_operand(&self.insts[values[k].inst as usize].op, |v| {
                if let V::Inst(j) = v
                    && let Some(o) = number[j as usize]
                {
                    operands.push(o);
                }
            });
            for o in operands {
                let common = dom.common(values[o].common, at);
                values[o].common = common;
                values[o].move_to = Some(common);
            }
        }
        if values.iter().all(|v| v.move_to.is_none()) {
            return false;
        }
        // Each block's moved values first, in the order they were numbered
        // (what one is made of before it).
        let mut prefix = vec![Vec::new(); self.blocks.len()];
        for v in &values {
            if let Some(b) = v.move_to {
                prefix[b].push(v.inst);
            }
        }
        let mut repl = vec![None; self.insts.len()];
        for &b in &dom.order {
            let old = std::mem::take(&mut self.blocks[b].body);
            let mut body = std::mem::take(&mut prefix[b]);
            for i in old {
                match number[i as usize] {
                    Some(k) if values[k].move_to.is_some() => {
                        if values[k].inst != i {
                            repl[i as usize] = Some(V::Inst(values[k].inst));
                        }
                    }
                    _ => body.push(i),
                }
            }
            self.blocks[b].body = body;
        }
        self.rewrite_all(&repl);
        true
    }

    /// Everything that reads a replaced value reads its replacement.
    fn rewrite_all(&mut self, repl: &[Option<V>]) {
        let (blocks, insts) = (&mut self.blocks, &mut self.insts);
        for blk in blocks.iter_mut() {
            for &i in blk.phis.iter().chain(&blk.body) {
                map_operands(&mut insts[i as usize].op, |v| resolve(repl, v));
            }
            if let Some(Term::CondBr(c, t, f)) = blk.term {
                blk.term = Some(Term::CondBr(resolve(repl, c), t, f));
            }
        }
    }

    /// [`HOIST`](super::HOIST): the same uniform heap handle (`createHandleFromHeap`, its
    /// annotation, and the arithmetic of its index) made in blocks none of
    /// which is above the others is made once, at the end of the nearest
    /// block above all of them, where what it is made of is already made;
    /// the arithmetic moved is defined for every input (no division, shifts
    /// by a constant below the width). Rounds move a handle's index and then
    /// the handle. Returns whether anything moved.
    pub(super) fn hoist_heap_handles(&mut self, passes: u32) -> bool {
        if self.blocks.len() < 3 || !self.may_place(passes) {
            return false;
        }
        let Some(heap) = self.funcs.iter().position(|f| f.name == "dx.op.createHandleFromHeap") else {
            return false;
        };
        let uniform_heap = |m: &Module, i: u32| {
            matches!(&m.insts[i as usize].op, Op::Call(f, args)
                if *f as usize == heap && args.get(3).is_some_and(|&u| m.int_k(u) == Some((1, 0))))
        };
        let movable = |m: &Module, i: u32| {
            m.hoistable_op(i) || matches!(m.insts[i as usize].op, Op::Cmp(..) | Op::Select(..))
        };
        let effects = self.effects();
        let mut needed = vec![false; self.insts.len()];
        let mut work = Vec::new();
        for blk in &self.blocks {
            for &i in &blk.body {
                if uniform_heap(self, i) && !needed[i as usize] {
                    needed[i as usize] = true;
                    work.push(i);
                }
            }
        }
        if work.is_empty() {
            return false;
        }
        while let Some(i) = work.pop() {
            for_each_operand(&self.insts[i as usize].op, |v| {
                if let V::Inst(u) = v
                    && !needed[u as usize]
                    && self.class(&effects, u) == Effect::Pure
                    && movable(self, u)
                {
                    needed[u as usize] = true;
                    work.push(u);
                }
            });
        }
        for blk in &self.blocks {
            for &i in &blk.body {
                if let Some(&[_, V::Inst(h), _]) = self.call_named(V::Inst(i), "dx.op.annotateHandle")
                    && needed[h as usize]
                {
                    needed[i as usize] = true;
                }
            }
        }
        let mut changed = false;
        for _ in 0..8 {
            let dom = self.dom();
            if dom.order.len() < 3 {
                break;
            }
            let mut def_block = vec![usize::MAX; self.insts.len()];
            for &b in &dom.order {
                for &i in self.blocks[b].phis.iter().chain(&self.blocks[b].body) {
                    def_block[i as usize] = b;
                }
            }
            let mut index: FxHashMap<Key, usize> = FxHashMap::default();
            let mut groups: Vec<Vec<(usize, u32)>> = Vec::new();
            for &b in dom.order.iter().skip(1) {
                for &i in &self.blocks[b].body {
                    if !needed[i as usize] {
                        continue;
                    }
                    let inst = &self.insts[i as usize];
                    let Some(key) = self.key(&inst.op, inst.ty) else { continue };
                    let next = groups.len();
                    let g = *index.entry(key).or_insert(next);
                    if g == next {
                        groups.push(Vec::new());
                    }
                    groups[g].push((b, i));
                }
            }
            let mut out = vec![false; self.insts.len()];
            let mut repl: Vec<Option<V>> = vec![None; self.insts.len()];
            let mut hoisted: Vec<Vec<u32>> = vec![Vec::new(); self.blocks.len()];
            let mut round = false;
            for places in groups {
                let Some(&(first, rep)) = places.first() else { continue };
                if places.iter().all(|&(b, _)| b == first) {
                    continue;
                }
                let lca = places.iter().fold(first, |acc, &(b, _)| dom.common(acc, b));
                if places.iter().any(|&(b, _)| b == lca) {
                    continue;
                }
                let mut ready = true;
                for_each_operand(&self.insts[rep as usize].op, |v| {
                    if let V::Inst(o) = v {
                        let d = def_block[o as usize];
                        ready &= d != usize::MAX && dom.dominates(d, lca);
                    }
                });
                if !ready {
                    continue;
                }
                out[rep as usize] = true;
                hoisted[lca].push(rep);
                for &(_, other) in &places[1..] {
                    repl[other as usize] = Some(V::Inst(rep));
                }
                round = true;
            }
            if !round {
                break;
            }
            changed = true;
            for &b in &dom.order {
                self.blocks[b]
                    .body
                    .retain(|&i| !out[i as usize] && repl[i as usize].is_none());
                self.blocks[b].body.extend(hoisted[b].iter().copied());
            }
            self.rewrite_all(&repl);
        }
        changed
    }

    /// The fence and sync flags of a `dx.op.barrier` (`Some(None)`: not a
    /// constant).
    pub(super) fn barrier_mode(&self, i: u32) -> Option<Option<u64>> {
        let args = self.call_named(V::Inst(i), "dx.op.barrier")?;
        Some(args.get(1).and_then(|&m| self.int_k(m)).map(|(_, k)| k))
    }

    /// [`DEAD`]: of two barriers in a block with no memory operation (and
    /// no other call with an effect) between them, the one whose flags the
    /// other's include goes: every thread meets the other one at the same
    /// point of what it reads and writes. Returns whether any went.
    fn dedup_barriers(&mut self) -> bool {
        let effects = self.effects();
        let mut changed = false;
        for b in 0..self.blocks.len() {
            if self.blocks[b].body.len() < 2 {
                continue;
            }
            let body = &self.blocks[b].body;
            let mut keep = vec![true; body.len()];
            let mut last: Option<(usize, u64)> = None;
            for (pos, &i) in body.iter().enumerate() {
                match self.barrier_mode(i) {
                    Some(Some(mode)) => {
                        last = match last {
                            Some((_, prev)) if prev & mode == mode => {
                                keep[pos] = false;
                                last
                            }
                            Some((prev_pos, prev)) if prev & mode == prev => {
                                keep[prev_pos] = false;
                                Some((pos, mode))
                            }
                            _ => Some((pos, mode)),
                        };
                    }
                    Some(None) => last = None,
                    None => {
                        let memory = match &self.insts[i as usize].op {
                            Op::Load(..) | Op::Store(..) | Op::AtomicRmw(..) | Op::CmpXchg(..) => true,
                            Op::Call(..) => matches!(self.class(&effects, i), Effect::Reads | Effect::Writes),
                            _ => false,
                        };
                        if memory {
                            last = None;
                        }
                    }
                }
            }
            if keep.contains(&false) {
                let mut k = 0;
                self.blocks[b].body.retain(|_| {
                    k += 1;
                    keep[k - 1]
                });
                changed = true;
            }
        }
        changed
    }
}

#[cfg(test)]
mod tests {
    use super::super::super::{Attr, Bin, Module, Op, Term, Ty, V, pred};
    use super::super::{ALL, DEAD, FIXED, HOIST, LOADS, MODULE, REUSE, tests::build_random_module};
    use super::{CLAMP, ROOT_CBV_SPACE, SLOT_SHIFTS, SLOT_STRIDES_COUNT, SLOT_TABLES};

    struct Kit {
        m: Module,
        i32t: Ty,
        entry: usize,
        load: V,
        store: V,
        binary: V,
        heap: V,
        ann: V,
        barrier: V,
        props_ty: Ty,
        /// A raw view the program only reads (`t2`), one it writes (`u1`),
        /// the host's table of view shifts and of lists, and the user data.
        srv: V,
        uav: V,
        shifts: V,
        tables: V,
        user: V,
        cbuffer: V,
    }

    fn kit() -> Kit {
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
        let cbuf_ret = m.named_struct("dx.types.CBufRet.i32", vec![i32t, i32t, i32t, i32t]);
        let main_ty = m.func_ty(void, vec![]);
        m.ptr(main_ty);
        m.function("main", main_ty, None, true);
        let declare = |m: &mut Module, name: &str, ret: Ty, params: Vec<Ty>, attr: Attr| {
            let fty = m.func_ty(ret, params);
            m.ptr(fty);
            m.function(name, fty, Some(attr), false)
        };
        let bind = declare(&mut m, "dx.op.createHandleFromBinding", handle_ty, vec![i32t, bind_ty, i32t, i1t], Attr::ReadNone);
        let ann = declare(&mut m, "dx.op.annotateHandle", handle_ty, vec![i32t, handle_ty, props_ty], Attr::ReadNone);
        let load = declare(&mut m, "dx.op.rawBufferLoad.i32", res_ret, vec![i32t, handle_ty, i32t, i32t, i8t, i32t], Attr::ReadOnly);
        let store = declare(
            &mut m,
            "dx.op.rawBufferStore.i32",
            void,
            vec![i32t, handle_ty, i32t, i32t, i32t, i32t, i32t, i32t, i8t, i32t],
            Attr::NoUnwind,
        );
        let binary = declare(&mut m, "dx.op.binary.i32", i32t, vec![i32t, i32t, i32t], Attr::ReadNone);
        let heap = declare(&mut m, "dx.op.createHandleFromHeap", handle_ty, vec![i32t, i32t, i1t, i1t], Attr::ReadNone);
        let barrier = declare(&mut m, "dx.op.barrier", void, vec![i32t, i32t], Attr::NoUnwind);
        let cbuffer = declare(&mut m, "dx.op.cbufferLoadLegacy.i32", cbuf_ret, vec![i32t, handle_ty, i32t], Attr::ReadOnly);
        let entry = m.new_block();
        let handle = |m: &mut Module, slot: u32, space: u32, class: u8, kind: u32| {
            let (r, s, c) = (m.i32(slot), m.i32(space), m.i8(class));
            let b = m.aggregate(bind_ty, &[r, r, s, c]);
            let (op, f) = (m.i32(217), m.bool(false));
            let h = m.call(entry, bind, vec![op, b, r, f]);
            let (op, kind, k0) = (m.i32(216), m.i32(kind), m.i32(0));
            let props = m.aggregate(props_ty, &[kind, k0]);
            m.call(entry, ann, vec![op, h, props])
        };
        let srv = handle(&mut m, 2, 0, 0, 11);
        let uav = handle(&mut m, 1, 0, 1, 11 | 0x1000);
        let shifts = handle(&mut m, u32::from(SLOT_SHIFTS), ROOT_CBV_SPACE, 0, 11);
        let tables = handle(&mut m, u32::from(SLOT_TABLES), ROOT_CBV_SPACE, 0, 11);
        let user = handle(&mut m, 0, 0, 2, 13);
        Kit {
            m,
            i32t,
            entry,
            load,
            store,
            binary,
            heap,
            ann,
            barrier,
            props_ty,
            srv,
            uav,
            shifts,
            tables,
            user,
            cbuffer,
        }
    }

    impl Kit {
        /// A raw load of `dwords` dwords of `h` at byte `at`, in `block`.
        fn load_n(&mut self, block: usize, h: V, at: V, dwords: u32) -> V {
            let (op, u, mask, align) = (
                self.m.i32(139),
                self.m.undef(self.i32t),
                self.m.i8(((1u32 << dwords) - 1) as u8),
                self.m.i32(4),
            );
            self.m.call(block, self.load, vec![op, h, at, u, mask, align])
        }
        /// The first dword of a raw load of `h` at byte `at`, in `block`.
        fn read(&mut self, block: usize, h: V, at: V) -> V {
            let r = self.load_n(block, h, at, 1);
            self.m.extract(block, r, 0)
        }
        /// `shader.rs` `op`'s clamp of `x`.
        fn clamp(&mut self, block: usize, x: V) -> V {
            let (op, most) = (self.m.i32(40), self.m.i32(CLAMP as u32));
            self.m.call(block, self.binary, vec![op, x, most])
        }
        fn add(&mut self, block: usize, x: V, k: u32) -> V {
            let k = self.m.i32(k);
            self.m.bin(block, Bin::Add, x, k)
        }
        /// A value of any bits, read from the writable view.
        fn any(&mut self, block: usize, n: u32) -> V {
            let (uav, at) = (self.uav, self.m.i32(0x1000 + 4 * n));
            self.read(block, uav, at)
        }
        /// A value of at most `limit` (a power of two, less one).
        fn bounded(&mut self, block: usize, n: u32, limit: u32) -> V {
            let x = self.any(block, n);
            let k = self.m.i32(limit);
            self.m.bin(block, Bin::And, x, k)
        }
        /// `v` stored to the writable view, in `block`.
        fn keep(&mut self, block: usize, v: V) {
            let (op, at, u, mask, align) =
                (self.m.i32(140), self.m.i32(0), self.m.undef(self.i32t), self.m.i8(1), self.m.i32(4));
            let uav = self.uav;
            self.m.call(block, self.store, vec![op, uav, at, u, v, u, u, u, mask, align]);
        }
        /// The raw loads of `block`: (mask, address, handle).
        fn loads(&self, block: usize) -> Vec<(u64, V, V)> {
            let V::Func(load) = self.load else { unreachable!() };
            self.m.blocks[block]
                .body
                .iter()
                .filter_map(|&i| match &self.m.insts[i as usize].op {
                    Op::Call(f, args) if *f == load => {
                        Some((self.m.int_k(args[4]).expect("mask").1, args[2], args[1]))
                    }
                    _ => None,
                })
                .collect()
        }
        /// What each kept value is: an extract `(load, component)`.
        fn kept(&self, block: usize) -> Vec<(V, u32)> {
            let V::Func(store) = self.store else { unreachable!() };
            self.m.blocks[block]
                .body
                .iter()
                .filter_map(|&i| match &self.m.insts[i as usize].op {
                    Op::Call(f, args) if *f == store => match args[4] {
                        V::Inst(e) => match self.m.insts[e as usize].op {
                            Op::Extract(src, lane) => Some((src, lane)),
                            _ => None,
                        },
                        _ => None,
                    },
                    _ => None,
                })
                .collect()
        }
        fn shift(&mut self, block: usize, slot: V) -> V {
            let shifts = self.shifts;
            let two = self.m.i32(2);
            let at = self.m.bin(block, Bin::Shl, slot, two);
            self.read(block, shifts, at)
        }
    }

    /// Four one-dword reads at `at(k)`, k = 0..4, in `entry`, and then each
    /// kept (no store between the reads).
    fn four_reads(k: &mut Kit, h: V, mut at: impl FnMut(&mut Kit, u32) -> V) {
        let entry = k.entry;
        let xs: Vec<V> = (0..4)
            .map(|n| {
                let a = at(k, n);
                k.read(entry, h, a)
            })
            .collect();
        for x in xs {
            k.keep(entry, x);
        }
        k.m.terminate(entry, Term::Ret);
    }

    #[test]
    fn coalesces_dword_reads_of_one_sum_into_one_wide_load() {
        let mut k = kit();
        let entry = k.entry;
        // A view's shift (at most 0x80) plus a bounded title offset, and the
        // clamp `op` puts on each: the wrap guard and clamp cannot bite.
        let slot = k.bounded(entry, 0, 0xffff);
        let shift = k.shift(entry, slot);
        let base = k.bounded(entry, 1, 0xfff0);
        let srv = k.srv;
        four_reads(&mut k, srv, |k, n| {
            let o = k.add(entry, base, 4 * n);
            let s = k.m.bin(entry, Bin::Add, o, shift);
            k.clamp(entry, s)
        });
        let before = k.loads(entry).len();
        assert!(k.m.coalesce_raw_loads());
        let loads = k.loads(entry);
        assert_eq!(before - loads.len(), 3, "four dword loads became one");
        let wide = loads.iter().find(|l| l.2 == srv).expect("the wide load");
        assert_eq!(wide.0, 15);
        let kept = k.kept(entry);
        let first = kept[0].0;
        assert_eq!(kept, (0..4).map(|n| (first, n)).collect::<Vec<_>>());
        k.m.optimise(ALL);
        k.m.write();
    }

    #[test]
    fn keeps_dword_reads_whose_sum_may_wrap() {
        // A title offset of any bits: `o + 4` of `o = 2^32 - 4` wraps to the
        // view's first dword, which a wide load at `o` would not read.
        for guard in [false, true] {
            let mut k = kit();
            let entry = k.entry;
            let base = k.any(entry, 0);
            let srv = k.srv;
            four_reads(&mut k, srv, |k, n| {
                let o = k.add(entry, base, 4 * n);
                let o = if guard {
                    // `lower.rs` `shifted` of a shift of 4, as `RANGE` leaves it.
                    let (op, four) = (k.m.i32(39), k.m.i32(4));
                    let s = k.m.bin(entry, Bin::Add, o, four);
                    k.m.call(entry, k.binary, vec![op, s, o])
                } else {
                    o
                };
                k.clamp(entry, o)
            });
            let before = k.loads(entry);
            assert!(!k.m.coalesce_raw_loads(), "guard {guard}");
            assert!(!k.m.coalesce_raw_reads(), "guard {guard}");
            assert_eq!(k.loads(entry), before);
            k.m.optimise(ALL);
            assert_eq!(k.loads(entry).iter().filter(|l| l.2 == srv).count(), 4, "guard {guard}");
        }
    }

    #[test]
    fn coalesces_clamped_reads_of_a_sum_that_cannot_wrap() {
        // Below 2^31 + 16: the clamp may change it, the sum cannot wrap.
        let mut k = kit();
        let entry = k.entry;
        let base = k.bounded(entry, 0, 0x7fff_ffff);
        let srv = k.srv;
        four_reads(&mut k, srv, |k, n| {
            let o = k.add(entry, base, 4 * n);
            k.clamp(entry, o)
        });
        assert!(k.m.coalesce_raw_loads());
        let loads: Vec<_> = k.loads(entry).into_iter().filter(|l| l.2 == srv).collect();
        assert_eq!(loads.len(), 1);
        assert_eq!(loads[0].0, 15);
        // At the lowest address, still clamped.
        assert_eq!(k.m.umin_k(loads[0].1).map(|(_, l)| l), Some(CLAMP));
        k.m.optimise(ALL);
        k.m.write();
    }

    /// `x << shift` of a title value `x` of any bits: every bit may be set
    /// above the low `shift`, which are clear.
    fn aligned_any(k: &mut Kit, shift: u32) -> V {
        let entry = k.entry;
        let x = k.any(entry, 0);
        let sh = k.m.i32(shift);
        k.m.bin(entry, Bin::Shl, x, sh)
    }

    /// The case of `vodka` #1088 (Arkenoz, 70b64292; wrap-safe in `vodka`
    /// v0.7.2 `raw_chunk_cannot_wrap`): an `s_buffer_load_dwordx4` at a
    /// title offset of unknown range but 16-byte aligned, which the lowering
    /// reads as four dword loads. No dword of the four can wrap (the highest
    /// aligned base is `2^32 - 16`), so they become one wide load.
    #[test]
    fn coalesces_aligned_reads_of_an_unbounded_offset() {
        let mut k = kit();
        let entry = k.entry;
        let base = aligned_any(&mut k, 4);
        let srv = k.srv;
        four_reads(&mut k, srv, |k, n| {
            let o = k.add(entry, base, 4 * n);
            k.clamp(entry, o)
        });
        k.m.optimise(ALL);
        let loads: Vec<_> = k.loads(entry).into_iter().filter(|l| l.2 == srv).collect();
        assert_eq!(loads.len(), 1, "four aligned dword loads became one");
        assert_eq!(loads[0].0, 15);
        k.m.write();
    }

    /// The other side of [`coalesces_aligned_reads_of_an_unbounded_offset`]:
    /// a base only 8-byte aligned may be `2^32 - 8`, where the third and
    /// fourth dwords wrap to the view's first ones. No load may span that
    /// 8-byte boundary (pairs within it may merge).
    #[test]
    fn keeps_aligned_reads_apart_across_their_alignment() {
        let mut k = kit();
        let entry = k.entry;
        let base = aligned_any(&mut k, 3);
        let srv = k.srv;
        four_reads(&mut k, srv, |k, n| {
            let o = k.add(entry, base, 4 * n);
            k.clamp(entry, o)
        });
        k.m.optimise(ALL);
        let loads: Vec<_> = k.loads(entry).into_iter().filter(|l| l.2 == srv).collect();
        assert!(loads.len() >= 2, "{loads:?}");
        assert!(loads.iter().all(|l| l.0 <= 3), "no load spans the 8-byte boundary: {loads:?}");
        k.m.write();
    }

    /// The premise of the aligned coalescing, exhaustively at the top of
    /// the address space: of a base `b` with its low `n` bits clear, the
    /// dwords `b + o .. b + o + 4w` (`o` mod `2^n` plus `4w` at most `2^n`)
    /// never wrap, so a wide load reads what the narrow ones read.
    #[test]
    fn aligned_runs_within_their_alignment_never_wrap() {
        for n in 2..=6u32 {
            let align = 1u64 << n;
            for b in [0u64, align, (1 << 32) - 2 * align, (1 << 32) - align] {
                for o in (0..align).step_by(4) {
                    for w in 1..=4u64 {
                        if o + 4 * w > align {
                            continue;
                        }
                        let first = (b + o) & u64::from(u32::MAX);
                        for j in 0..w {
                            assert_eq!(
                                first + 4 * j,
                                (b + o + 4 * j) & u64::from(u32::MAX),
                                "n {n} b {b:#x} o {o} w {w} j {j}"
                            );
                        }
                    }
                }
            }
        }
    }

    /// The premise of the clamp's coalescing, for every sum `t + o` (no
    /// wrap) of four dwords: under a view of at most the clamp's bytes, the
    /// wide load's dword `j` (at `umin(t + o, CLAMP) + 4j`) is the narrow
    /// load's (at `umin(t + o + 4j, CLAMP)`), or both lie past the view.
    #[test]
    fn clamped_sums_read_the_same_dwords_wide_and_narrow() {
        let view = CLAMP;
        let edges = [0u64, 4, 0x7fff_0000, CLAMP - 16, CLAMP - 12, CLAMP - 4, CLAMP, CLAMP + 4, 0xffff_fff0];
        for &a in &edges {
            for j in 0..4u64 {
                if a + 4 * j > u64::from(u32::MAX) {
                    continue;
                }
                let narrow = (a + 4 * j).min(CLAMP);
                let wide = a.min(CLAMP) + 4 * j;
                let past = |x: u64| x + 4 > view;
                assert!(narrow == wide || (past(narrow) && past(wide)), "{a:#x} + {j}");
            }
        }
    }

    /// `lower.rs` `smem` through a listed view (`listed_shift`): four dwords
    /// at `x + 4n` (`x = base(k)`, guarded by `shifted` with the shift
    /// `select(tag, word << 4, view shift)` of the list's `word`, or of
    /// another condition where `tagged` is false), clamped, in `entry`.
    fn guarded_reads(tagged: bool, base: impl Fn(&mut Kit, usize) -> V) -> (Kit, V) {
        let mut k = kit();
        let entry = k.entry;
        let tables = k.tables;
        let at = k.m.i32(16);
        let word = k.read(entry, tables, at);
        let cond = if tagged {
            let top = k.m.i32(31);
            let flag = k.m.bin(entry, Bin::LShr, word, top);
            let zero = k.m.i32(0);
            k.m.cmp(entry, pred::NE, flag, zero)
        } else {
            let other = k.any(entry, 9);
            let zero = k.m.i32(0);
            k.m.cmp(entry, pred::NE, other, zero)
        };
        let four = k.m.i32(4);
        let heap = k.m.bin(entry, Bin::Shl, word, four);
        let slot = k.bounded(entry, 8, 0xffff);
        let view = k.shift(entry, slot);
        let s = k.m.select(entry, cond, heap, view);
        let x = base(&mut k, entry);
        let srv = k.srv;
        four_reads(&mut k, srv, |k, n| {
            let xn = k.add(entry, x, 4 * n);
            let sum = k.m.bin(entry, Bin::Add, xn, s);
            let op = k.m.i32(39);
            let g = k.m.call(entry, k.binary, vec![op, sum, xn]);
            k.clamp(entry, g)
        });
        (k, srv)
    }

    #[test]
    fn coalesces_guarded_reads_of_a_listed_view() {
        // A bounded offset of any dword: the guard's sum may wrap only by
        // the heap offset, which its tag bounds.
        let bounded = |k: &mut Kit, b: usize| k.bounded(b, 0, 0xfffc);
        let (mut k, srv) = guarded_reads(true, bounded);
        assert!(k.m.coalesce_raw_loads());
        let entry = k.entry;
        let masks: Vec<u64> = k.loads(entry).iter().filter(|l| l.2 == srv).map(|l| l.0).collect();
        assert_eq!(masks, [15]);
        k.m.optimise(ALL);
        k.m.write();
        // Chosen by anything else, `word << 4` is any multiple of 16, and
        // `x + s` may wrap for `x + 12` alone where `x` is 4 below one.
        let (mut k, _) = guarded_reads(false, bounded);
        assert!(!k.m.coalesce_raw_loads());
        // An offset of any multiple of 16, modulo 2^32: every `x + 4n` and
        // `x + 4n + s` wraps or none does.
        let sixteens = |k: &mut Kit, b: usize| {
            let x = k.any(b, 0);
            let k48 = k.m.i32(48);
            k.m.bin(b, Bin::Mul, x, k48)
        };
        let (mut k, srv) = guarded_reads(false, sixteens);
        assert!(k.m.coalesce_raw_loads());
        let masks: Vec<u64> = k.loads(entry).iter().filter(|l| l.2 == srv).map(|l| l.0).collect();
        assert_eq!(masks, [15]);
        // Of any multiple of 4: `x + 4` wraps to 0 where `x = 2^32 - 4`.
        let fours = |k: &mut Kit, b: usize| {
            let x = k.any(b, 0);
            let k60 = k.m.i32(60);
            k.m.bin(b, Bin::Mul, x, k60)
        };
        let (mut k, _) = guarded_reads(true, fours);
        assert!(!k.m.coalesce_raw_loads());
    }

    #[test]
    fn coalesces_out_of_order_and_gapped_reads_in_the_first_place() {
        let mut k = kit();
        let entry = k.entry;
        let base = k.bounded(entry, 0, 0xfff0);
        let srv = k.srv;
        // At +8 first, then at +0 through an address made after the first
        // load: the wide load goes where the first was, its address again.
        let a8 = k.add(entry, base, 8);
        let x8 = k.read(entry, srv, a8);
        let a0 = k.add(entry, base, 0);
        let x0 = k.read(entry, srv, a0);
        k.keep(entry, x8);
        k.keep(entry, x0);
        k.m.terminate(entry, Term::Ret);
        assert!(k.m.coalesce_raw_loads());
        let loads: Vec<_> = k.loads(entry).into_iter().filter(|l| l.2 == srv).collect();
        assert_eq!(loads.len(), 1);
        assert_eq!(loads[0].0, 7, "dwords 0 to 2, the middle one unread");
        let kept = k.kept(entry);
        assert_eq!(kept[0].1, 2);
        assert_eq!(kept[1].1, 0);
        assert_eq!(kept[0].0, kept[1].0);
        k.m.optimise(ALL);
        k.m.write();
    }

    #[test]
    fn coalescing_stops_at_effects_joins_and_writable_views() {
        // A store between the reads.
        let mut k = kit();
        let entry = k.entry;
        let base = k.bounded(entry, 0, 0xfff0);
        let srv = k.srv;
        let x0 = k.read(entry, srv, base);
        k.keep(entry, x0);
        let a4 = k.add(entry, base, 4);
        let x4 = k.read(entry, srv, a4);
        k.keep(entry, x4);
        k.m.terminate(entry, Term::Ret);
        assert!(!k.m.coalesce_raw_loads());
        assert!(!k.m.coalesce_raw_reads());

        // A join reads the second load whole.
        let mut k = kit();
        let entry = k.entry;
        let base = k.bounded(entry, 0, 0xfff0);
        let srv = k.srv;
        let r0 = k.load_n(entry, srv, base, 1);
        let a4 = k.add(entry, base, 4);
        let r4 = k.load_n(entry, srv, a4, 1);
        let next = k.m.new_block();
        k.m.terminate(entry, Term::Br(next));
        let ty = k.m.type_of(r4);
        let join = k.m.phi(next, ty);
        k.m.set_phi(join, vec![(r4, entry)]);
        let x0 = k.m.extract(next, r0, 0);
        let x4 = k.m.extract(next, join, 0);
        k.keep(next, x0);
        k.keep(next, x4);
        k.m.terminate(next, Term::Ret);
        assert!(!k.m.coalesce_raw_loads());
        assert!(!k.m.coalesce_raw_reads());

        // A writable view: only one load after another.
        let mut k = kit();
        let entry = k.entry;
        let base = k.bounded(entry, 0, 0xfff0);
        let uav = k.uav;
        four_reads(&mut k, uav, |k, n| k.add(entry, base, 4 * n));
        assert!(!k.m.coalesce_raw_loads(), "a writable view is not reordered");
        let mut k = kit();
        let entry = k.entry;
        let base = k.bounded(entry, 0, 0xfff0);
        let uav = k.uav;
        let xs: Vec<V> = (0..3)
            .map(|n| {
                let a = k.add(entry, base, 4 * n);
                k.read(entry, uav, a)
            })
            .collect();
        for x in xs {
            k.keep(entry, x);
        }
        k.m.terminate(entry, Term::Ret);
        assert!(k.m.coalesce_raw_reads());
        // (The read `bounded` makes `base` of, then the three as one.)
        let masks: Vec<u64> = k.loads(entry).iter().filter(|l| l.2 == uav).map(|l| l.0).collect();
        assert_eq!(masks, [1, 7]);
        k.m.optimise(ALL);
        k.m.write();
    }

    #[test]
    fn narrows_trailing_dwords_and_keeps_the_address() {
        // `vodka` pull request 142: a third dword read of a load at +64
        // stays a load at +64 (of three dwords), not one at +72.
        let mut k = kit();
        let entry = k.entry;
        let srv = k.srv;
        let at = k.m.i32(64);
        let r = k.load_n(entry, srv, at, 4);
        let x = k.m.extract(entry, r, 2);
        k.keep(entry, x);
        let at1 = k.m.i32(128);
        let r1 = k.load_n(entry, srv, at1, 4);
        let y = k.m.extract(entry, r1, 0);
        let _unread = k.m.extract(entry, r1, 3);
        k.keep(entry, y);
        k.m.terminate(entry, Term::Ret);
        k.m.optimise(ALL);
        let loads: Vec<_> = k.loads(entry).into_iter().filter(|l| l.2 == srv).collect();
        assert_eq!(loads, [(7, at, srv), (1, at1, srv)]);
        k.m.write();
    }

    #[test]
    fn drops_barriers_repeated_without_memory_between() {
        let mut k = kit();
        let entry = k.entry;
        let barrier = k.barrier;
        let fence = |k: &mut Kit, mode: u32| {
            let (op, mode) = (k.m.i32(80), k.m.i32(mode));
            k.m.call(entry, barrier, vec![op, mode]);
        };
        // 9 (sync + groupshared) then 1: the second goes. 1 then 9: the
        // first goes. A read between: both stay.
        fence(&mut k, 9);
        fence(&mut k, 1);
        let x = k.any(entry, 0);
        fence(&mut k, 1);
        fence(&mut k, 9);
        k.keep(entry, x);
        fence(&mut k, 3);
        k.m.terminate(entry, Term::Ret);
        let modes = |k: &Kit| {
            k.m.blocks[entry]
                .body
                .iter()
                .filter_map(|&i| k.m.barrier_mode(i).flatten())
                .collect::<Vec<_>>()
        };
        assert_eq!(modes(&k), [9, 1, 1, 9, 3]);
        assert!(k.m.dedup_barriers());
        assert_eq!(modes(&k), [9, 9, 3]);
        assert!(!k.m.dedup_barriers());
    }

    /// `lower.rs` `heap_slot` of a table's descriptor at user-data dword 0
    /// plus `k` bytes, in `block`: the slot read from the host's list.
    fn listed_slot(k: &mut Kit, block: usize, k_bytes: u32) -> V {
        let (op, row) = (k.m.i32(59), k.m.i32(0));
        let (cbuffer, user) = (k.cbuffer, k.user);
        let r = k.m.call(block, cbuffer, vec![op, user, row]);
        let ud = k.m.extract(block, r, 0);
        let byte = k.add(block, ud, k_bytes);
        let five = k.m.i32(5);
        let index = k.m.bin(block, Bin::LShr, byte, five);
        let two = k.m.i32(2);
        let at = k.m.bin(block, Bin::Shl, index, two);
        let tables = k.tables;
        k.read(block, tables, at)
    }

    fn heap_handle(k: &mut Kit, block: usize, index: V) -> V {
        let (op, f) = (k.m.i32(218), k.m.bool(false));
        let h = k.m.call(block, k.heap, vec![op, index, f, f]);
        let (op, k11, k0) = (k.m.i32(216), k.m.i32(11), k.m.i32(0));
        let props = k.m.aggregate(k.props_ty, &[k11, k0]);
        k.m.call(block, k.ann, vec![op, h, props])
    }

    fn calls_of(k: &Kit, f: V) -> Vec<usize> {
        let V::Func(f) = f else { unreachable!() };
        (0..k.m.blocks.len())
            .map(|b| {
                k.m.blocks[b]
                    .body
                    .iter()
                    .filter(|&&i| matches!(k.m.insts[i as usize].op, Op::Call(g, _) if g == f))
                    .count()
            })
            .collect()
    }

    #[test]
    fn places_a_listed_descriptor_of_both_branches_once_above_them() {
        let mut k = kit();
        let entry = k.entry;
        let c = k.any(entry, 0);
        let zero = k.m.i32(0);
        let cond = k.m.cmp(entry, pred::EQ, c, zero);
        let (then, other, exit) = (k.m.new_block(), k.m.new_block(), k.m.new_block());
        k.m.terminate(entry, Term::CondBr(cond, then, other));
        for b in [then, other] {
            let slot = listed_slot(&mut k, b, 64);
            let h = heap_handle(&mut k, b, slot);
            let at = k.m.i32(0);
            let x = k.read(b, h, at);
            k.keep(b, x);
            k.m.terminate(b, Term::Br(exit));
        }
        k.m.terminate(exit, Term::Ret);
        assert!(k.m.place_descriptors());
        let heaps = calls_of(&k, k.heap);
        assert_eq!(heaps[entry], 1, "{heaps:?}");
        assert_eq!(heaps[then] + heaps[other], 0, "{heaps:?}");
        // The title's own reads through it stay in their branches.
        assert_eq!(k.loads(then).len(), 1);
        assert_eq!(k.loads(other).len(), 1);
        k.m.optimise(ALL);
        k.m.write();
    }

    #[test]
    fn places_nothing_whose_place_the_title_computes() {
        let mut k = kit();
        let entry = k.entry;
        let c = k.any(entry, 0);
        let zero = k.m.i32(0);
        let cond = k.m.cmp(entry, pred::EQ, c, zero);
        let (then, other, exit) = (k.m.new_block(), k.m.new_block(), k.m.new_block());
        k.m.terminate(entry, Term::CondBr(cond, then, other));
        for b in [then, other] {
            let h = heap_handle(&mut k, b, c);
            let at = k.m.i32(0);
            let x = k.read(b, h, at);
            k.keep(b, x);
            k.m.terminate(b, Term::Br(exit));
        }
        k.m.terminate(exit, Term::Ret);
        assert!(!k.m.place_descriptors());
    }

    #[test]
    fn hoists_a_heap_handle_of_both_branches_to_the_branch() {
        let mut k = kit();
        let entry = k.entry;
        let x = k.any(entry, 0);
        let zero = k.m.i32(0);
        let cond = k.m.cmp(entry, pred::EQ, x, zero);
        let (then, other, exit) = (k.m.new_block(), k.m.new_block(), k.m.new_block());
        k.m.terminate(entry, Term::CondBr(cond, then, other));
        for b in [then, other] {
            let index = k.add(b, x, 7);
            let h = heap_handle(&mut k, b, index);
            let at = k.m.i32(0);
            let y = k.read(b, h, at);
            k.keep(b, y);
            k.m.terminate(b, Term::Br(exit));
        }
        k.m.terminate(exit, Term::Ret);
        assert!(k.m.hoist_heap_handles(ALL));
        let heaps = calls_of(&k, k.heap);
        assert_eq!((heaps[entry], heaps[then], heaps[other]), (1, 0, 0));
        k.m.optimise(ALL);
        k.m.write();
    }

    #[test]
    fn hoists_no_heap_handle_whose_index_divides() {
        let mut k = kit();
        let entry = k.entry;
        let x = k.any(entry, 0);
        let y = k.any(entry, 1);
        let zero = k.m.i32(0);
        let cond = k.m.cmp(entry, pred::EQ, y, zero);
        let (then, other, exit) = (k.m.new_block(), k.m.new_block(), k.m.new_block());
        k.m.terminate(entry, Term::CondBr(cond, then, other));
        for b in [then, other] {
            // (by a divisor the branch may have tested for zero)
            let index = k.m.bin(b, Bin::UDiv, x, y);
            let h = heap_handle(&mut k, b, index);
            let at = k.m.i32(0);
            let v = k.read(b, h, at);
            k.keep(b, v);
            k.m.terminate(b, Term::Br(exit));
        }
        k.m.terminate(exit, Term::Ret);
        assert!(!k.m.hoist_heap_handles(ALL));
    }

    #[test]
    fn places_a_shift_read_out_of_a_loop() {
        let mut k = kit();
        let entry = k.entry;
        let slot = k.m.i32(5);
        let (head, body, exit) = (k.m.new_block(), k.m.new_block(), k.m.new_block());
        k.m.terminate(entry, Term::Br(head));
        let i32t = k.i32t;
        let i = k.m.phi(head, i32t);
        let limit = k.m.i32(SLOT_STRIDES_COUNT - 1);
        let (op, i0) = (k.m.i32(40), k.m.i32(0));
        let clamped = k.m.call(head, k.binary, vec![op, slot, limit]);
        let s = k.shift(head, clamped);
        k.keep(head, s);
        let n = k.any(head, 0);
        let more = k.m.cmp(head, pred::IULT, i, n);
        k.m.terminate(head, Term::CondBr(more, body, exit));
        let i1 = k.add(body, i, 1);
        k.m.terminate(body, Term::Br(head));
        k.m.set_phi(i, vec![(i0, entry), (i1, body)]);
        k.m.terminate(exit, Term::Ret);
        assert!(k.m.place_descriptors());
        assert_eq!(k.loads(entry).len(), 1);
        assert_eq!(k.loads(head).iter().filter(|l| l.2 == k.shifts).count(), 0);
        k.m.write();
    }

    #[test]
    fn loads_made_narrower_go_with_their_neighbours_in_the_same_optimise() {
        // (Seed 0 narrows a load whose one dword then goes with the next.)
        for seed in 0..30u64 {
            let mut m = build_random_module(seed);
            m.optimise(ALL);
            assert!(!m.coalesce_raw_loads(), "seed {seed}");
            assert!(!m.coalesce_raw_reads(), "seed {seed}");
            assert!(!m.narrow_raw_loads(), "seed {seed}");
        }
    }

    #[test]
    fn single_pass_flags_do_not_panic() {
        for flag in [LOADS, FIXED, HOIST, LOADS | DEAD, FIXED | DEAD, HOIST | REUSE, MODULE & !DEAD] {
            for seed in [3, 7, 11] {
                let mut m = build_random_module(seed);
                m.optimise(flag);
                m.write();
            }
        }
    }
}
