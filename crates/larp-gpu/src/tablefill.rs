//! Descriptor tables as the title describes them: what a table bound by
//! address holds, told where the title makes it.
//!
//! The title's unit is the fill. A flush that needs a table allocates it in
//! the context's transient page, fills it whole in one call
//! (`descriptor_table_fill`, `cctx_descriptor_table_fill_impl`: the table's
//! address and its layout) and binds it in the same call, on the same
//! thread. Nothing writes the table after the fill, and a table bound again
//! with no fill is the same table: the title forgets its cached tables at
//! every list begin and kick.
//! The front end detours both fill functions; after the
//! title's own fill each leaves a note for its thread ([`filled`]), which
//! the bind call of that very address takes ([`noted`]).
//!
//! The persistent tables of the title's global blocks are bound by address
//! with no fill before the bind. Each is a table object made once at the
//! title's init with its address and its layout (the same layout type), and
//! the objects stand in one array of the title's, read here once the title
//! has made them ([`persistent`]). Their entries are written only through
//! the device's `CopyDescriptorsSimple` (`crate::descriptor::copy_simple`),
//! which tells each write here ([`written`]): a table's count of writes is
//! what a list built from it stands under.
//!
//! A bind call's address is so described in one of two ways or not at all
//! ([`Described`]); the lists made from a description are `crate::draw`'s
//! (`State::table_lists`), which drops a draw that reads a table nothing
//! described: there is no derivation from title memory to fall back on.

use std::cell::Cell;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering::Relaxed};
use std::sync::{Mutex, OnceLock};

/// What describes a table bound by address.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Described {
    /// Nothing: not the table of the thread's last fill, not a persistent
    /// table.
    #[default]
    None,
    /// The table of a fill, with the layout the fill was given (title data,
    /// `rage_desc_table_layout`).
    Transient(u64),
    /// Persistent table `i` of the title's array.
    Persistent(u32),
}

/// An entry's class in a layout: its run of words (shader resource views,
/// unordered access views, constant buffer views), in the order the title
/// lays them out. An entry of [`entries`] is its index in the table with
/// the class at [`CLASS_SHIFT`].
pub(crate) const SRV: u32 = 0;
pub(crate) const UAV: u32 = 1;
pub(crate) const CBV: u32 = 2;
pub(crate) const CLASS_SHIFT: u32 = 16;
/// The entry's index in the table.
pub(crate) const INDEX: u32 = 0xFFFF;

thread_local! {
    /// The thread's last fill no bind has taken: the table's address and
    /// its layout (0: none).
    static NOTE: Cell<(u64, u64)> = const { Cell::new((0, 0)) };
}

/// The title has filled the table at `table` (its CPU address, which is the
/// address its bind passes: the layer's heaps have one address for the CPU
/// and the GPU) whole, as `layout` lays it out. Called by the front end's
/// detour of each fill function after the function returned, on the thread
/// that filled; a fill with no bind after it (a table of no slots on a
/// compute flush) leaves a note the next fill replaces.
///
/// The transient fill reads the shader resource views' words by the count
/// at +11 and the unordered access views' by +13; the persistent tables'
/// writer adds +10 and +12 to those runs. A transient layout with either
/// set would be read in the wrong words by the title's own fill: counted,
/// and the first said.
pub fn filled(table: u64, layout: u64) {
    add(N::Fills, 1);
    if layout != 0 {
        // SAFETY: the layout the title's fill has just read, title data.
        let [a, b] = unsafe { [((layout + 10) as *const u8).read(), ((layout + 12) as *const u8).read()] };
        if a | b != 0 {
            add(N::OddLayouts, 1);
            static ONCE: std::sync::Once = std::sync::Once::new();
            ONCE.call_once(|| {
                tracing::warn!(
                    layout = format_args!("{layout:#x}"),
                    "descriptor tables: a transient table's layout has bytes +10 or +12 set, which its fill does not read \
                     (said once; counted)"
                )
            });
        }
    }
    NOTE.set((table, layout));
}

/// The layout of the calling thread's last fill, if it filled the table at
/// `table`, which the thread binds now: the note is taken. A table with a
/// note is a table just filled, whatever was bound at its address before.
pub(crate) fn noted(table: u64) -> Option<u64> {
    let (at, layout) = NOTE.get();
    (at == table && layout != 0).then(|| {
        NOTE.set((0, 0));
        layout
    })
}

/// What describes `table`, bound with no fill of the calling thread's
/// before it: the persistent table at that address, else nothing.
pub(crate) fn unfilled(table: u64) -> Described {
    persistent().and_then(|p| p.at(table)).map_or(Described::None, Described::Persistent)
}

/// The size in slots of the table `described` describes, with its entries
/// put into `out` (each its index in the table, its class at
/// [`CLASS_SHIFT`]), read from its layout now. None for no description or
/// no layout. An entry at or past the table's size is left out (said once).
pub(crate) fn entries(described: Described, out: &mut Vec<u32>) -> Option<u32> {
    let (layout, persistent) = match described {
        Described::None => return None,
        Described::Transient(layout) => (layout, false),
        Described::Persistent(i) => (*persistent()?.layouts.get(i as usize)?, true),
    };
    if layout == 0 {
        return None;
    }
    let byte = |at: u64| -> usize {
        // SAFETY: a layout the title's fill or table object names, title
        // data that lives as long as the program or the object using it.
        usize::from(unsafe { ((layout + at) as *const u8).read() })
    };
    // SAFETY: as above, its slot count.
    let count = u32::from(unsafe { ((layout + 8) as *const u16).read_unaligned() });
    // The runs as the title's code that fills such a table reads them.
    let runs = if persistent {
        [byte(10) + byte(11), byte(12) + byte(13), byte(15)]
    } else {
        [byte(11), byte(13), byte(15)]
    };
    let len = runs.iter().sum::<usize>();
    if len == 0 {
        return Some(count);
    }
    // Reserve once and validate the whole layout before publishing the
    // new entries. This keeps per-entry pushes and bounds branches out of
    // the regular table-build path.
    let start = out.len();
    out.reserve(len);
    let mut spare = &mut out.spare_capacity_mut()[..len];
    let mut at = layout + 24;
    let mut highest = 0;
    for (class, n) in [SRV, UAV, CBV].into_iter().zip(runs) {
        let (run, rest) = spare.split_at_mut(n);
        spare = rest;
        for entry in run {
            // SAFETY: the layout's `len` words begin at +24.
            let word = unsafe { (at as *const u32).read_unaligned() };
            at += 4;
            let index = word >> 16 & 0x3FF;
            highest = highest.max(index);
            entry.write(index | class << CLASS_SHIFT);
        }
    }
    if highest < count {
        // SAFETY: all `len` entries in the reserved prefix were written.
        unsafe { out.set_len(start + len) };
    } else {
        append_valid_entries(layout, count, runs, out);
    }
    Some(count)
}

/// The malformed layout path compacts the valid entries in the same order.
#[cold]
fn append_valid_entries(layout: u64, count: u32, runs: [usize; 3], out: &mut Vec<u32>) {
    let mut at = layout + 24;
    for (class, n) in [SRV, UAV, CBV].into_iter().zip(runs) {
        for _ in 0..n {
            // SAFETY: as above, the layout's words.
            let word = unsafe { (at as *const u32).read_unaligned() };
            at += 4;
            let k = word >> 16 & 0x3FF;
            if k >= count {
                static ONCE: std::sync::Once = std::sync::Once::new();
                ONCE.call_once(|| {
                    tracing::warn!(
                        layout = format_args!("{layout:#x}"),
                        k,
                        count,
                        "descriptor tables: a layout names an entry past the table's size; left out (said once)"
                    )
                });
                continue;
            }
            out.push(k | class << CLASS_SHIFT);
        }
    }
}

#[cfg(test)]
mod layout_tests {
    use super::*;

    #[test]
    fn bulk_decode_appends_entries_and_fallback_omits_invalid_slots() {
        let mut layout = [0u8; 32];
        layout[8] = 6;
        layout[11] = 1;
        layout[13] = 1;
        layout[26] = 1;
        layout[30] = 4;
        let decode = |layout: &[u8], out: &mut Vec<u32>| entries(Described::Transient(layout.as_ptr() as u64), out);
        let mut decoded = vec![99];
        assert_eq!(decode(&layout, &mut decoded), Some(6));
        assert_eq!(decode(&layout, &mut decoded), Some(6));
        let uav = UAV << CLASS_SHIFT;
        assert_eq!(decoded, [99, 1, uav | 4, 1, uav | 4]);

        decoded.clear();
        layout[26] = 3;
        assert_eq!(decode(&layout, &mut decoded), Some(6));
        assert_eq!(decoded, [3, uav | 4]);

        decoded.clear();
        layout[8] = 4;
        layout[11] = 0;
        layout[13] = 2;
        assert_eq!(decode(&layout, &mut decoded), Some(4));
        assert_eq!(decoded, [uav | 3]);
    }

    /// A layout with no runs of entries names none: the decode leaves `out`
    /// untouched and still says the table's size, so a build of an empty
    /// table names the null slot at every place the stage reads.
    #[test]
    fn empty_layout_names_no_entries_and_keeps_the_count() {
        let mut layout = [0u8; 32];
        layout[8] = 5;
        let mut out = vec![99];
        assert_eq!(entries(Described::Transient(layout.as_ptr() as u64), &mut out), Some(5));
        assert_eq!(out, [99]);
    }

    /// The three classes decode in their layout order, each entry's class at
    /// [`CLASS_SHIFT`] and its index in the low bits, for a run of several
    /// entries in one class.
    #[test]
    fn classes_decode_in_layout_order() {
        let srv = SRV << CLASS_SHIFT;
        let cbv = CBV << CLASS_SHIFT;
        // SRV run 2, UAV run 0, CBV run 2: indices 1,2 then 3,4.
        let mut layout = [0u8; 48];
        layout[8] = 8;
        layout[11] = 2;
        layout[15] = 2;
        for (at, index) in [(24u8, 1u8), (28, 2), (32, 3), (36, 4)] {
            layout[at as usize + 2] = index;
        }
        let mut out = Vec::new();
        assert_eq!(entries(Described::Transient(layout.as_ptr() as u64), &mut out), Some(8));
        assert_eq!(out, [1 | srv, 2 | srv, 3 | cbv, 4 | cbv]);
    }

    /// A fill's note is taken by the bind of that very address, once; a fill
    /// with no layout is no table, and the note is per thread.
    #[test]
    fn filled_note_is_taken_by_the_matching_bind_once() {
        let layout = [0u8; 16];
        let at = layout.as_ptr() as u64;
        filled(0x1000, at);
        assert_eq!(noted(0x1000), Some(at));
        assert_eq!(noted(0x1000), None, "the note is taken");
        assert_eq!(noted(0x2000), None, "another table has no note");
        filled(0x2000, 0);
        assert_eq!(noted(0x2000), None, "a layout of 0 is no table");
    }

    /// [`Persistent::at`] answers for a start address and none for one inside
    /// a table's span; its per-thread memo returns the same on a repeat
    /// (hit) without re-searching, and a miss that names no table is
    /// answered and remembered too.
    #[test]
    fn persistent_at_memo_hits_and_misses() {
        let tables = vec![
            Table { start: 0x1000, end: 0x1000 + 64, index: 0 },
            Table { start: 0x2000, end: 0x2000 + 64, index: 1 },
            Table { start: 0x3000, end: 0x3000 + 64, index: 2 },
        ];
        let p = Persistent {
            tables,
            layouts: vec![0; 3].into_boxed_slice(),
            writes: (0..3).map(|_| std::sync::atomic::AtomicU64::new(0)).collect(),
            low: 0x1000,
            high: 0x3000 + 64,
        };
        assert_eq!(p.at(0x2000), Some(1));
        assert_eq!(p.at(0x2000), Some(1), "the memo answers the repeat");
        assert_eq!(p.at(0x3000), Some(2));
        assert_eq!(p.at(0x1000 + 16), None, "an address inside a table's span is not its start");
        assert_eq!(p.at(0x1234), None, "an address no table holds is answered and remembered");
        assert_eq!(p.at(0x1234), None, "the miss is remembered too");
        assert_eq!(p.at(0x1000), Some(0));
    }
}

/// The front end's place of the title's array of persistent table objects
/// ([`persistent_tables`]): the array's address, its count, the address of
/// the byte that says they are made, and in an object the offsets of the
/// layout pointer and of the table's address.
static OBJECTS: [AtomicUsize; 5] = [const { AtomicUsize::new(0) }; 5];

/// Where the title keeps its persistent tables: `count` pointers from
/// `array` to table objects, each with its layout pointer at `layout_at`
/// (the low two bits the table's root index) and its table's address at
/// `table_at`; an object is null for a block that has no layout. The title
/// makes them all in one call at its init and then sets the byte at `made`:
/// the array is read once that byte is set. Called by the front end before
/// the title runs.
pub fn persistent_tables(array: usize, count: usize, made: usize, layout_at: usize, table_at: usize) {
    for (slot, value) in OBJECTS.iter().zip([array, count, made, layout_at, table_at]) {
        slot.store(value, Relaxed);
    }
}

/// One persistent table.
struct Table {
    start: u64,
    end: u64,
    index: u32,
}

/// The persistent tables, by address, and by its index in the title's
/// array each one's layout (0: no table there) and count of writes.
struct Persistent {
    tables: Vec<Table>,
    layouts: Box<[u64]>,
    writes: Box<[AtomicU64]>,
    /// The first table's start and the last one's end.
    low: u64,
    high: u64,
}

impl Persistent {
    /// The index of the table that begins at `table`.
    fn at(&self, table: u64) -> Option<u32> {
        let slot = memo_slot(table);
        // A per-thread memo of the answer by address: the persistent tables
        // are read once ([`persistent`]) and never change, so an answer
        // stands for the process. A bind of a persistent table (thousands a
        // frame) skips the binary search; a slot shared by two addresses
        // just falls through to it (the address tag is checked). 0 means
        // "no table there", 1 plus the index a hit.
        if let Some(found) = AT_MEMO.with(|m| {
            let (at, kept) = m[slot].get();
            (at == table).then(|| kept.checked_sub(1))
        }) {
            return found;
        }
        let found = self.tables.partition_point(|t| t.start < table);
        let found = self.tables.get(found).filter(|t| t.start == table).map(|t| t.index);
        AT_MEMO.with(|m| m[slot].set((table, found.map_or(0, |i| i + 1))));
        found
    }
}

/// A handful of direct-mapped slots for [`Persistent::at`]'s memo (4 bits).
const AT_MEMO_SLOTS: usize = 16;

thread_local! {
    static AT_MEMO: [Cell<(u64, u32)>; AT_MEMO_SLOTS] = const { [const { Cell::new((0, 0)) }; AT_MEMO_SLOTS] };
}

/// The memo slot of `table`: the high bits of a mixed address.
fn memo_slot(table: u64) -> usize {
    (table.wrapping_mul(0x9E37_79B9_7F4A_7C15) >> 60) as usize
}

static PERSISTENT: OnceLock<Persistent> = OnceLock::new();

/// The persistent tables, read from the title's array once the title has
/// made its objects; none before (or without the front end's place of it).
fn persistent() -> Option<&'static Persistent> {
    if let Some(p) = PERSISTENT.get() {
        return Some(p);
    }
    let [array, count, made, layout_at, table_at] = OBJECTS.each_ref().map(|a| a.load(Relaxed));
    // SAFETY: a byte of the title's image, which the front end placed.
    if array == 0 || count == 0 || made == 0 || unsafe { (made as *const u8).read_volatile() } == 0 {
        return None;
    }
    let mut tables = Vec::with_capacity(count);
    let mut layouts = vec![0u64; count].into_boxed_slice();
    for i in 0..count {
        // SAFETY: the title's array of `count` pointers, in its image.
        let object = unsafe { ((array + 8 * i) as *const usize).read_volatile() };
        if object == 0 {
            continue;
        }
        // SAFETY: a table object the title made, which lives until its
        // shutdown.
        let (layout, start) = unsafe {
            (((object + layout_at) as *const u64).read() & !3, ((object + table_at) as *const u64).read())
        };
        if layout == 0 || start == 0 {
            continue;
        }
        // SAFETY: the object's layout, title data.
        let slots = u64::from(unsafe { ((layout + 8) as *const u16).read_unaligned() });
        layouts[i] = layout;
        tables.push(Table { start, end: start + 32 * slots, index: i as u32 });
    }
    tables.sort_by_key(|t| t.start);
    let (low, high) = (tables.first().map_or(0, |t| t.start), tables.iter().map(|t| t.end).max().unwrap_or(0));
    let writes = (0..count).map(|_| AtomicU64::new(0)).collect();
    let p = PERSISTENT.get_or_init(|| Persistent { tables, layouts, writes, low, high });
    tracing::debug!(
        tables = p.tables.len(),
        "descriptor tables: the persistent ones read from the title's table objects, {:#x} to {:#x}",
        p.low,
        p.high
    );
    Some(p)
}

/// The count of writes into persistent table `i` so far.
pub(crate) fn writes(i: u32) -> u64 {
    PERSISTENT.get().and_then(|p| p.writes.get(i as usize)).map_or(0, |w| w.load(Relaxed))
}

/// The device wrote the view descriptors `[dst, dst + len)` (bytes): each
/// persistent table it meets has its count of writes moved.
pub(crate) fn written(dst: u64, len: u64) {
    let Some(p) = PERSISTENT.get() else {
        return;
    };
    let end = dst + len;
    if end <= p.low || dst >= p.high {
        return;
    }
    // Tables are disjoint: from the last that begins at or before `dst`.
    let from = p.tables.partition_point(|t| t.start <= dst).saturating_sub(1);
    for t in p.tables[from..].iter().take_while(|t| t.start < end) {
        if t.end > dst {
            p.writes[t.index as usize].fetch_add(1, Relaxed);
        }
    }
}

/// What is counted of tables' lists, since the start.
#[derive(Clone, Copy)]
#[repr(usize)]
pub(crate) enum N {
    /// Fills noted ([`filled`]).
    Fills,
    /// Lists built, of transient and of persistent tables, and the entries
    /// in them.
    BuiltTransient,
    BuiltPersistent,
    Entries,
    /// Of those entries, the ones named by their bytes' place in the heap
    /// view (`crate::draw`'s `bytes_word`); and the views made of such
    /// bytes at a bind, for a stage whose program takes the entry's word as
    /// a slot alone, and those of them for a program that takes every entry
    /// of the table so (a replacement shader, a table reached at a place
    /// the code computes).
    Bytes,
    ByteViews,
    ByteViewsEvery,
    /// Binds that found their table's list standing with nothing owed by
    /// the entries their stage reads, and of them those with no entry of
    /// the list owed (no entry read).
    Found,
    Skipped,
    /// Binds that made entries their stage reads readable, and those
    /// entries.
    Worked,
    WorkedEntries,
    /// Standing lists whose entries were taken again (a record's staged
    /// slot may have moved), whose entries' work became owed again (the
    /// host list's bits of buffer views or of texture views emptied), and
    /// whose entries of buffer objects' copies' work did (a write lock on
    /// an object opened).
    Retaken,
    Emptied,
    Opened,
    /// Lists copied forward into the scratch chunk a bind reads.
    Copied,
    /// Transient lists built from the list of the fill before at their
    /// root slot (`crate::draw`'s `State::stand`): those lists, the entries
    /// they carried from it, and the lists that kept its place (no word
    /// changed).
    Carries,
    Carried,
    CarriesInPlace,
    /// Diagnostics builds' check: carried entries
    /// whose word was found again as a build finds it, and those found
    /// another.
    #[cfg(feature = "diagnostics")]
    CarryCompared,
    #[cfg(feature = "diagnostics")]
    CarryDifferent,
    /// Of the carried words a build finds another for, not counted
    /// different: a slot of a set of views of per-frame memory that ended
    /// (the list's word shows the same view until the list ends).
    #[cfg(feature = "diagnostics")]
    CarrySetEnded,
    /// Root arguments at a bind (`crate::draw`'s `Sent`): tables, views and
    /// blocks of constants sent to the host list, and those not sent as the
    /// list had them.
    RootTables,
    RootTablesSame,
    RootViews,
    RootViewsSame,
    RootConstants,
    RootConstantsSame,
    /// Draws and dispatches dropped for a table nothing described.
    Dropped,
    /// Fills whose layout has +10 or +12 set.
    OddLayouts,
}

const COUNTS: usize = N::OddLayouts as usize + 1;

static TOTAL: [AtomicU64; COUNTS] = [const { AtomicU64::new(0) }; COUNTS];

/// A thread's counts not yet in [`TOTAL`], and how many were added since
/// they last went there.
struct Local {
    counts: [Cell<u64>; COUNTS],
    adds: Cell<u32>,
}

thread_local! {
    static LOCAL: Local = const { Local { counts: [const { Cell::new(0) }; COUNTS], adds: Cell::new(0) } };
}

/// A thread's counts go to the total after this many additions.
const TOGETHER: u32 = 256;

/// Counts `by` of `n`. The recording threads count at every bind of every
/// table, so each counts for itself and adds to the total [`TOGETHER`] at a
/// time (a report is short of what its threads still hold: under that many
/// additions each); and only where a report is printed (a diagnostics
/// build, or with the card's time). What is rare and says a premise is
/// wrong is counted at once, always.
///
/// Inlined at its callers (thousands of binds a frame) with the counting
/// itself out of line, where release builds without the card's time never
/// go (vodka-larp 2d1dc514).
#[inline(always)]
pub(crate) fn add(n: N, by: u64) {
    if matches!(n, N::Dropped | N::OddLayouts) {
        TOTAL[n as usize].fetch_add(by, Relaxed);
        return;
    }
    if !(cfg!(feature = "diagnostics") || crate::cardzones::times()) {
        return;
    }
    add_counted(n, by);
}

/// [`add`]'s count where a report is printed.
#[cold]
#[inline(never)]
fn add_counted(n: N, by: u64) {
    LOCAL.with(|l| {
        let c = &l.counts[n as usize];
        c.set(c.get() + by);
        l.adds.set(l.adds.get() + 1);
        if l.adds.get() == TOGETHER {
            l.adds.set(0);
            for (total, mine) in TOTAL.iter().zip(&l.counts) {
                match mine.replace(0) {
                    0 => {}
                    v => {
                        total.fetch_add(v, Relaxed);
                    }
                }
            }
        }
    });
}

/// The counts since the last call with `seen`, per frame.
fn since(seen: &Mutex<[u64; COUNTS]>, frames: f64) -> [f64; COUNTS] {
    let mut seen = seen.lock().unwrap_or_else(|e| e.into_inner());
    std::array::from_fn(|i| {
        let now = TOTAL[i].load(Relaxed);
        let n = now.wrapping_sub(seen[i]);
        seen[i] = now;
        n as f64 / frames
    })
}

/// The counts as a report's text.
fn text(v: &[f64; COUNTS]) -> String {
    let at = |n: N| v[n as usize];
    format!(
        "{:.0} fills noted; lists built {:.0} of transient tables, {:.0} of persistent ones ({:.0} entries, {:.0} of \
         them views named by their bytes' place in the heap view; {:.1} views made of such bytes for a stage whose program \
         takes the entry as a slot alone, {:.1} of them for a program that takes every entry of the table so); binds of a standing list: {:.0} with nothing owed by the entries their stage reads ({:.0} of them with no entry of the \
         list owed: none read), {:.0} that made {:.0} entries readable; {:.0} standing lists taken again (a staged slot \
         may have moved), {:.0} with their entries' work owed again (bits emptied), {:.0} with their buffer objects' \
         entries' work owed again (a write lock on an object opened); {:.1} lists copied forward into a bind's scratch \
         chunk; {:.1} draws or dispatches dropped for a table nothing described; {:.1} fills whose layout has +10 or +12 \
         set; {:.0} transient lists built from the list of the fill before at their root slot, {:.0} entries carried \
         from it, {:.0} of those lists in its place (no word changed); root arguments at a bind, sent and not sent as \
         the host list had them: tables {:.0} and {:.0}, views {:.0} and {:.0}, blocks of constants {:.0} and {:.0}{}",
        at(N::Fills),
        at(N::BuiltTransient),
        at(N::BuiltPersistent),
        at(N::Entries),
        at(N::Bytes),
        at(N::ByteViews),
        at(N::ByteViewsEvery),
        at(N::Found),
        at(N::Skipped),
        at(N::Worked),
        at(N::WorkedEntries),
        at(N::Retaken),
        at(N::Emptied),
        at(N::Opened),
        at(N::Copied),
        at(N::Dropped),
        at(N::OddLayouts),
        at(N::Carries),
        at(N::Carried),
        at(N::CarriesInPlace),
        at(N::RootTables),
        at(N::RootTablesSame),
        at(N::RootViews),
        at(N::RootViewsSame),
        at(N::RootConstants),
        at(N::RootConstantsSame),
        carry_check_text(v),
    )
}

/// The check's counts, for [`text`].
fn carry_check_text(_v: &[f64; COUNTS]) -> String {
    #[cfg(feature = "diagnostics")]
    return format!(
        "; check: {:.0} carried words compared with the word a build finds, {:.3} different, {:.3} more a slot of \
         an ended set of views of per-frame memory",
        _v[N::CarryCompared as usize],
        _v[N::CarryDifferent as usize],
        _v[N::CarrySetEnded as usize],
    );
    #[cfg(not(feature = "diagnostics"))]
    String::new()
}

/// The diagnostics report's line (`crate::descriptor::host::drawstat`).
#[cfg(feature = "diagnostics")]
pub(crate) fn line(frames: f64) {
    static SEEN: Mutex<[u64; COUNTS]> = Mutex::new([0; COUNTS]);
    tracing::debug!("  descriptor tables from the title's fills per frame: {}", text(&since(&SEEN, frames)));
}

/// Behind the report of the card's time (`LARP_CARD_TIMES`): the counts
/// since the last report, `frames` being the frames of that time.
pub(crate) fn report(frames: f64) {
    static SEEN: Mutex<[u64; COUNTS]> = Mutex::new([0; COUNTS]);
    tracing::info!(
        "descriptor tables from the title's fills (LARP_CARD_TIMES), per frame over {frames:.0} frames: {}",
        text(&since(&SEEN, frames))
    );
}

/// The GPU translation of the guest's descriptor tables (FUNK 2 Tier 4.3):
/// `shaders/replace/translate_tables.compute.hlsl` reads dirty records of the
/// title's tables and writes host descriptor-heap slots in parallel, where the
/// CPU today decodes, hashes and stages them ([`entries`], [`written`]). A page
/// table maps a guest page to the host heap slot that holds its descriptor; the
/// shader and the reference helper here share one math, which the tests pin.
///
/// Nothing dispatches the kernel yet: [`gpu_tables_enabled`] stays off until a
/// live prelude compute dispatch checks it.

/// The bytes of one dirty record in the input buffer: three dwords.
pub(crate) const TABLE_ENTRY_BYTES: u32 = 12;

/// The shift from a guest descriptor's byte address to its page number: guest
/// pages are 4 KiB, the granularity of title memory by address (`t254`).
pub(crate) const TABLE_PAGE_SHIFT: u32 = 12;

/// The page table's size in dwords: 1 MiB entries, a 4 MiB buffer, which
/// covers a 4 GiB guest address space (entry `p` maps guest page `p`).
pub(crate) const TABLE_PAGE_TABLE_ENTRIES: u32 = 1 << 20;

/// A page nothing maps: the page table's word for it, and what
/// [`translate_entry`] turns into the caller's null slot.
pub(crate) const TABLE_SLOT_INVALID: u32 = 0;

/// One dirty guest descriptor the compute pass translates, laid out exactly as
/// the shader reads it (three dwords, no padding).
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct TableTranslateEntry {
    /// The byte offset in the output descriptor table the translated slot is
    /// stored to.
    pub(crate) table_entry_offset: u32,
    /// The guest virtual address of the descriptor, low then high 32 bits.
    pub(crate) guest_va_lo: u32,
    pub(crate) guest_va_hi: u32,
}

const _: () = {
    assert!(std::mem::size_of::<TableTranslateEntry>() == TABLE_ENTRY_BYTES as usize);
    assert!(std::mem::align_of::<TableTranslateEntry>() == 4);
    assert!(std::mem::offset_of!(TableTranslateEntry, table_entry_offset) == 0);
    assert!(std::mem::offset_of!(TableTranslateEntry, guest_va_lo) == 4);
    assert!(std::mem::offset_of!(TableTranslateEntry, guest_va_hi) == 8);
};

/// The guest page of a descriptor's guest virtual address, as the shader
/// computes it: the whole 64-bit address shifted right [`TABLE_PAGE_SHIFT`].
pub(crate) fn guest_va_page(lo: u32, hi: u32) -> u64 {
    (u64::from(hi) << 32 | u64::from(lo)) >> TABLE_PAGE_SHIFT
}

/// The host descriptor-heap slot the compute pass writes for `entry`, the same
/// math as `translate_tables.compute.hlsl`: the page's word in `page_table`, or
/// `null_slot` for a page nothing maps (an address at or past the table, or the
/// page's word [`TABLE_SLOT_INVALID`]). The caller passes the heap's null slot
/// (`LARP_VIEW_HEAP_SIZE - 1`, `view_heap_layout.hlsli`'s `NULL_SLOT`).
pub(crate) fn translate_entry(page_table: &[u32], entry: &TableTranslateEntry, null_slot: u32) -> u32 {
    let page = guest_va_page(entry.guest_va_lo, entry.guest_va_hi);
    let slot = if page < u64::from(TABLE_PAGE_TABLE_ENTRIES) {
        page_table.get(page as usize).copied().unwrap_or(TABLE_SLOT_INVALID)
    } else {
        TABLE_SLOT_INVALID
    };
    if slot == TABLE_SLOT_INVALID {
        null_slot
    } else {
        slot
    }
}

/// Whether the GPU descriptor-table translation path is on (`LARP_GPU_TABLES`).
/// The kernel is not wired to a live prelude dispatch yet, so the path is off
/// by default and nothing checks this gate; the dispatch will read it when it
/// lands.
#[allow(dead_code)]
pub(crate) fn gpu_tables_enabled() -> bool {
    std::env::var_os("LARP_GPU_TABLES").is_some_and(|v| matches!(v.to_str(), Some("1" | "on" | "true")))
}

#[cfg(test)]
mod gpu_tables_tests {
    use super::*;

    /// The struct is three dwords laid out as the shader reads them.
    #[test]
    fn entry_layout_matches_the_shader() {
        assert_eq!(std::mem::size_of::<TableTranslateEntry>(), TABLE_ENTRY_BYTES as usize);
        assert_eq!(std::mem::offset_of!(TableTranslateEntry, table_entry_offset), 0);
        assert_eq!(std::mem::offset_of!(TableTranslateEntry, guest_va_lo), 4);
        assert_eq!(std::mem::offset_of!(TableTranslateEntry, guest_va_hi), 8);
    }

    /// The page is the whole 64-bit address shifted right, below and at and
    /// past 4 GiB.
    #[test]
    fn page_is_the_address_shifted_right() {
        assert_eq!(guest_va_page(0, 0), 0);
        assert_eq!(guest_va_page(0x1000, 0), 1);
        assert_eq!(guest_va_page(0x1234, 0), 0x1234 >> 12);
        assert_eq!(guest_va_page(0, 1), 1u64 << 20);
        assert_eq!(guest_va_page(0x1000, 1), (1u64 << 20) + 1);
        assert_eq!(guest_va_page(0, u32::MAX), (u32::MAX as u64) << 20);
    }

    /// A mapped page names the page's word in the table.
    #[test]
    fn translate_entry_reads_the_pages_word() {
        let mut table = vec![0u32; 8];
        table[3] = 0xABC;
        table[5] = 0xDEF;
        let at = |page: u32| TableTranslateEntry { table_entry_offset: 0, guest_va_lo: page << 12, guest_va_hi: 0 };
        assert_eq!(translate_entry(&table, &at(3), 0xFFFF), 0xABC);
        assert_eq!(translate_entry(&table, &at(5), 0xFFFF), 0xDEF);
    }

    /// A page whose word is the invalid sentinel, or an address past the table,
    /// becomes the caller's null slot.
    #[test]
    fn translate_entry_nulls_an_unmapped_page() {
        let null = 999_999;
        let table = vec![0u32; 8];
        let word_zero = TableTranslateEntry { table_entry_offset: 0, guest_va_lo: 2 << 12, guest_va_hi: 0 };
        assert_eq!(translate_entry(&table, &word_zero, null), null);

        // A guest address at or past 4 GiB: page >= 1 << 20, past the table.
        let past = TableTranslateEntry { table_entry_offset: 0, guest_va_lo: 0, guest_va_hi: 1 };
        assert_eq!(translate_entry(&table, &past, null), null);
    }

    /// The two installed heap sizes translate a mapped page identically and
    /// differ only in the null slot an unmapped page becomes.
    #[test]
    fn translate_entry_matches_both_heap_variants() {
        let mut table = vec![0u32; 16];
        table[7] = 42;
        let mapped = TableTranslateEntry { table_entry_offset: 0, guest_va_lo: 7 << 12, guest_va_hi: 0 };
        assert_eq!(translate_entry(&table, &mapped, 1_000_000 - 1), 42);
        assert_eq!(translate_entry(&table, &mapped, 2_097_152 - 1), 42);

        let unmapped = TableTranslateEntry { table_entry_offset: 0, guest_va_lo: 0, guest_va_hi: 1 };
        assert_eq!(translate_entry(&table, &unmapped, 1_000_000 - 1), 1_000_000 - 1);
        assert_eq!(translate_entry(&table, &unmapped, 2_097_152 - 1), 2_097_152 - 1);
    }
}
