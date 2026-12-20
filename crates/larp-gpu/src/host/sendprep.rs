//! Split a large immediate title submission at dependency-closed list
//! boundaries so the GPU can run one group while the CPU prepares the next.
//! Each group uses the normal late flight path. The title queue and host
//! submission locks keep the groups ordered across concurrent calls.
//!
//! A cut must keep unknown title writes and setup syncs in the first group.
//! Later preparations must neither change what an earlier preparation
//! reads nor consume writes produced by an earlier group's flight. Duplicate
//! title lists use the original batch so they share their detached recording.
//!
//! `LARP_SEND_AS_PREPARED` defaults to live. Set it to `0` or `off` to disable
//! splitting, or `report` to time proposed cuts in a single submission.
//! `LARP_SEND_AS_PREPARED_PARTS` sets an explicit bound between [`PARTS_LO`]
//! and [`PARTS_HI`] groups; unset, a call is split into up to three groups,
//! or up to six once its weight is above [`HEAVY_WEIGHT`]. The default three
//! target a quarter, a quarter and a half of the batch's preparation weight.

use std::cell::RefCell;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::sync::{Mutex, OnceLock};
use std::time::Instant;

use crate::object::This;

const OFF: u8 = 0;
const REPORT: u8 = 1;
const LIVE: u8 = 2;

/// A call below this weight (steps and 64 KiB units of bytes) is not split.
const MIN_WEIGHT: u64 = 256;

/// A call above this weight is split into up to [`PARTS_HI`] groups (the
/// adaptive ceiling); at or below it the lighter default of three applies.
const HEAVY_WEIGHT: u64 = 1024;

/// The least and most groups a call is split into, whether the adaptive
/// ceiling chooses them or `LARP_SEND_AS_PREPARED_PARTS` asks for them.
const PARTS_LO: usize = 2;
const PARTS_HI: usize = 6;

/// Boundaries looked at and found not closed, at most, in one call.
const MAX_TRIES: usize = 4;

/// The switch's value, read once.
fn mode() -> u8 {
    static MODE: OnceLock<u8> = OnceLock::new();
    *MODE.get_or_init(|| {
        let m = match std::env::var("LARP_SEND_AS_PREPARED").unwrap_or_default().trim().to_ascii_lowercase().as_str() {
            "0" | "off" => OFF,
            "report" => REPORT,
            _ => LIVE,
        };
        if m != OFF {
            FIRST_FRAME.store(crate::frame::current(), Relaxed);
            // The effective path depends on the mode alone: submit-ahead
            // splits its detached head here too ([`execute_detached`]).
            let effective = if m == REPORT {
                "groups planned and timed, behaviour unchanged"
            } else {
                "each group of a submission goes to the queue once prepared"
            };
            tracing::info!(
                mode = name(m),
                parts = %parts_describe(),
                min_weight = MIN_WEIGHT,
                "send as prepared: {effective}"
            );
        }
        m
    })
}

/// The effective path, for the report line.
fn effective() -> &'static str {
    match mode() {
        REPORT => "report",
        LIVE => "live",
        _ => "off",
    }
}

fn name(m: u8) -> &'static str {
    match m {
        REPORT => "report",
        LIVE => "1",
        _ => "off",
    }
}

/// `LARP_SEND_AS_PREPARED_PARTS`: the user's explicit override of the most
/// groups a call is split into, if it parses. Read once.
fn asked_parts() -> Option<usize> {
    static ASKED: OnceLock<Option<usize>> = OnceLock::new();
    *ASKED.get_or_init(|| {
        std::env::var("LARP_SEND_AS_PREPARED_PARTS")
            .ok()
            .and_then(|v| v.trim().parse::<usize>().ok())
    })
}

/// The most groups a call of `weight` is split into: the explicit override
/// bounded to [`PARTS_LO`]..=[`PARTS_HI`], else the adaptive ceiling —
/// [`PARTS_HI`] above [`HEAVY_WEIGHT`], three at or below it.
fn parts(weight: u64) -> usize {
    parts_from(asked_parts(), weight)
}

/// [`parts`] without reading the environment, for the tests.
fn parts_from(asked: Option<usize>, weight: u64) -> usize {
    match asked {
        Some(asked) => asked.clamp(PARTS_LO, PARTS_HI),
        None if weight > HEAVY_WEIGHT => PARTS_HI,
        None => 3,
    }
}

/// The startup line's words for the part count, set or adaptive.
fn parts_describe() -> String {
    match asked_parts() {
        Some(asked) => format!("{} (LARP_SEND_AS_PREPARED_PARTS)", asked.clamp(PARTS_LO, PARTS_HI)),
        None => format!("3, up to {PARTS_HI} over weight {HEAVY_WEIGHT} (adaptive)"),
    }
}

// The counters, since the start.
const CALLS: usize = 0;
const SMALL: usize = 1;
const SPLIT: usize = 2;
const GROUPS: usize = 3;
const EARLY: usize = 4;
const ADVANCE_US: usize = 5;
const SUBMITS: usize = 6;
const OUTSIDE_US: usize = 7;
const PLAN_US: usize = 8;
// Cut-offs: a boundary where a cut was due and could not be made, by the
// first reason found (in this order).
const CUT_TWICE: usize = 9;
const CUT_RUN: usize = 10;
const CUT_TITLE_WRITE: usize = 11;
const CUT_READ_REFRESH: usize = 12;
const CUT_READ_FILL: usize = 13;
const CUT_READ_HOST: usize = 14;
const CUT_READ_COPY: usize = 15;
const MISSED: usize = 16;
const LATER_BLOCKED: usize = 17;
const UNMATCHED: usize = 18;
const ORDER_BAD: usize = 19;
const DEP_UNSENT: usize = 20;
/// Detached plans ([`plan_detached`] and [`execute_detached`]), the
/// submit-ahead path's counterpart of [`CALLS`].
const DETACHED: usize = 21;
/// Report-only planned groups and split calls of [`plan_detached`]: held work
/// that runs whole, so these are never sent early ([`GROUPS`], [`SPLIT`]).
const PLANNED_GROUPS: usize = 22;
const PLANNED_SPLIT: usize = 23;
const N: usize = 24;

static TOTAL: [AtomicU64; N] = [const { AtomicU64::new(0) }; N];
static FIRST_FRAME: AtomicU64 = AtomicU64::new(0);

fn add(i: usize, n: u64) {
    TOTAL[i].fetch_add(n, Relaxed);
}

/// Says a must-be-zero event, the first few times.
fn said(counter: &str, what: std::fmt::Arguments) {
    static SAID: AtomicU64 = AtomicU64::new(0);
    if SAID.fetch_add(1, Relaxed) < 40 {
        tracing::warn!("send as prepared (LARP_SEND_AS_PREPARED={}): {counter}: {what}", name(mode()));
    }
}

fn reason_name(r: usize) -> &'static str {
    match r {
        CUT_TWICE => "a list named twice",
        CUT_RUN => "a later list may write unknown title memory or order the submission across queues",
        CUT_TITLE_WRITE => "a later preparation writes what an earlier list reads",
        CUT_READ_REFRESH => "a later refresh of another copy over what an earlier list's shaders write",
        CUT_READ_FILL => "a later fill reads what an earlier list writes",
        CUT_READ_HOST => "a later read on the CPU of what an earlier list writes",
        CUT_READ_COPY => "a later title buffer copy touches what an earlier list writes",
        _ => "?",
    }
}

// Read kinds of a list's steps.
const K_REFRESH: u8 = 0;
const K_FILL: u8 = 1;
const K_HOST: u8 = 2;
const K_COPY: u8 = 3;

/// What a title list's host lists do at submission, as the checks need it.
#[derive(Default)]
struct Summary {
    weight: u64,
    /// A step that may write title memory anywhere.
    run: bool,
    /// What its steps read: (copy for a refresh, else 0; from; to; kind).
    reads: Vec<(usize, usize, usize, u8)>,
    /// What it writes for later preparation to see: shaders' declared
    /// writes, read-backs, card copies (owner, from, to; owner 0 matches
    /// every copy).
    writes: Vec<(usize, usize, usize)>,
    /// Title memory its buffer copies write (from, to).
    title_writes: Vec<(usize, usize)>,
}

/// A deferred step's preparation weight: one, and for a copy or a fill its
/// bytes in 64 KiB units. A host list adds one of its own ([`summary`]).
fn step_weight(step: &super::Step) -> u64 {
    use super::Step;
    1 + match *step {
        Step::Copy(_, _, len, _) | Step::Fill(_, _, len, _) => (len >> 16) as u64,
        _ => 0,
    }
}

/// Adds `weights` up, stopping once the sum reaches `most`: what is past it
/// decides nothing.
fn weight_up_to(weights: impl IntoIterator<Item = u64>, most: u64) -> u64 {
    let mut total = 0u64;
    for w in weights {
        total = total.saturating_add(w);
        if total >= most {
            break;
        }
    }
    total
}

/// The weight of `lists` as [`summary`] counts it (one per host list, and
/// [`step_weight`] per step), counted up to [`MIN_WEIGHT`]: a call under it
/// is never split ([`cut_bounds`]), so it is found small without the plan's
/// summaries (a vector of ranges per step), its clone of the flights'
/// writes (`super::line`) or the `submitted` lock (vodka-larp 9ac7af7c).
fn quick_weight(lists: &[This]) -> u64 {
    let mut total = 0u64;
    for &l in lists {
        for h in crate::list::host_lists_of(l) {
            let d = h.deferred();
            total = weight_up_to(std::iter::once(total + 1).chain(d.copies.iter().map(step_weight)), MIN_WEIGHT);
            if total >= MIN_WEIGHT {
                return total;
            }
        }
    }
    total
}

/// [`quick_weight`] over the submit-ahead path's already-detached host lists.
fn quick_weight_hosts(hosts: &[&super::HostList]) -> u64 {
    let mut total = 0u64;
    for &h in hosts {
        let d = h.deferred();
        total = weight_up_to(std::iter::once(total + 1).chain(d.copies.iter().map(step_weight)), MIN_WEIGHT);
        if total >= MIN_WEIGHT {
            return total;
        }
    }
    total
}

/// The summary of `hosts` (one title list's host lists). With `line` (the
/// flights' writes in the air, joined, and by copy), what planning may take
/// to the card is counted among the writes: copies that meet the flights'
/// writes, and the bytes other copies' flights write under a refresh (a
/// refresh followed by card copies closes them as that copy's writes).
fn summary(hosts: &[&super::HostList], line: Option<(&[(usize, usize)], &[(usize, usize, usize)])>) -> Summary {
    use super::Step;
    let mut s = Summary::default();
    for h in hosts {
        let d = h.deferred();
        s.weight += 1;
        for step in &d.copies {
            s.weight += step_weight(step);
            match step {
                &Step::Copy(dst, src, len, _) => {
                    s.reads.push((0, src, src + len, K_COPY));
                    s.reads.push((0, dst, dst + len, K_COPY));
                    s.title_writes.push((dst, dst + len));
                    // A copy may move to the card when it meets a flight.
                    s.writes.push((0, dst, dst + len));
                }
                &Step::Fill(_, src, len, _) => {
                    s.reads.push((0, src, src + len, K_FILL));
                }
                &Step::HostRead(src, len, _) => s.reads.push((0, src, src + len, K_HOST)),
                Step::Refresh(copy, address, len, _) | Step::Exact(copy, address, len, _) => {
                    let (from, to) = (*address, *address + *len);
                    let mine = std::sync::Arc::as_ptr(copy) as usize;
                    s.reads.push((mine, from, to, K_REFRESH));
                    if matches!(step, Step::Refresh(..))
                        && let Some((w, by)) = line
                        && super::touches_other(w, by, mine, from, to)
                    {
                        // This may update a GPU-visible copy during
                        // preparation, ahead of every list in the group.
                        s.title_writes.push((from, to));
                        for &(o, a, b) in by.iter().filter(|&&(o, a, b)| o != mine && a < to && from < b) {
                            s.writes.push((o, a.max(from), b.min(to)));
                        }
                    }
                }
                Step::GpuWrite(copy, address, len) => {
                    s.writes.push((std::sync::Arc::as_ptr(copy) as usize, *address, *address + *len));
                }
                Step::Run(_) => s.run = true,
                Step::Host(_) => {}
            }
        }
        s.writes.extend(d.writes.iter().map(|&(at, _, len)| (0, at, at.saturating_add(len))));
        for &(_, at, [row, rows, pitch]) in d.backs.iter() {
            if row > 0 && rows > 0 {
                let span = rows.saturating_sub(1).saturating_mul(pitch).saturating_add(row);
                s.writes.push((0, at, at.saturating_add(span)));
            }
        }
    }
    s
}

/// The prefix's writes and reads, joined, for the checks of what follows.
#[derive(Default)]
struct Prefix {
    written: Vec<(usize, usize)>,
    by_copy: Vec<(usize, usize, usize)>,
    read: Vec<(usize, usize)>,
}

impl Prefix {
    fn take(&mut self, summaries: &[Summary]) {
        let writes = || summaries.iter().flat_map(|s| s.writes.iter().copied());
        super::join_ranges(&mut self.written, writes().map(|(_, a, b)| (a, b)));
        super::join_copy_ranges(&mut self.by_copy, writes());
        super::join_ranges(
            &mut self.read,
            summaries.iter().flat_map(|s| s.reads.iter().map(|&(_, a, b, _)| (a, b))),
        );
    }
}

/// Whether `copy`'s refresh of `[from, to)` meets a write of another copy
/// (owner 0, a read-back or a card copy of unknown copy, is another to every
/// copy: a copy is never at address 0).
fn meets_other(p: &Prefix, copy: usize, from: usize, to: usize) -> bool {
    super::touches_other(&p.written, &p.by_copy, copy, from, to)
}

/// Why `rest` is not closed against the prefix `p`, if it is not.
fn rest_reason(p: &Prefix, rest: &[Summary]) -> Option<usize> {
    if rest.iter().any(|s| s.run) {
        return Some(CUT_RUN);
    }
    if rest.iter().flat_map(|s| s.title_writes.iter()).any(|&(a, b)| super::touches(&p.read, a, b)) {
        return Some(CUT_TITLE_WRITE);
    }
    if p.written.is_empty() {
        return None;
    }
    for s in rest {
        for &(copy, a, b, kind) in &s.reads {
            let hit = match kind {
                K_REFRESH => meets_other(p, copy, a, b),
                _ => super::touches(&p.written, a, b),
            };
            if hit {
                return Some(match kind {
                    K_REFRESH => CUT_READ_REFRESH,
                    K_FILL => CUT_READ_FILL,
                    K_HOST => CUT_READ_HOST,
                    _ => CUT_READ_COPY,
                });
            }
        }
    }
    None
}

/// The groups of a call: title-list boundaries `[0, .., n]`, and per title
/// list its host lists' count.
struct Plan {
    bounds: Vec<usize>,
    hosts: Vec<usize>,
    summaries: Vec<Summary>,
}

/// Plans the cuts of `lists` (the call's lists that run at once).
fn plan(lists: &[This]) -> Plan {
    let n = lists.len();
    let mut seen = super::FastSet::<This>::default();
    if lists.iter().copied().filter(|list| !list.is_null()).any(|list| !seen.insert(list)) {
        add(CUT_TWICE, 1);
        return Plan { bounds: vec![0, n], hosts: Vec::new(), summaries: Vec::new() };
    }
    let hosts: Vec<Vec<&super::HostList>> = lists.iter().map(|&l| crate::list::host_lists_of(l)).collect();
    let counts: Vec<usize> = hosts.iter().map(Vec::len).collect();
    let (written, by_copy) = {
        let line = super::line();
        (line.written.clone(), line.by_copy.clone())
    };
    let sums: Vec<Summary> = lists.iter().zip(&hosts).map(|(&list, hosts)| {
        let mut summary = summary(hosts, Some((&written, &by_copy)));
        // Keep setup syncs in the first group because they order the whole
        // submission behind earlier work on the other queue.
        summary.run |= crate::list::has_setup_sync(list);
        summary
    }).collect();
    let total: u64 = sums.iter().map(|s| s.weight).sum();
    let bounds = cut_bounds(&sums, parts(total));
    Plan { bounds, hosts: counts, summaries: sums }
}

fn cut_bounds(sums: &[Summary], groups: usize) -> Vec<usize> {
    let n = sums.len();
    let total: u64 = sums.iter().map(|s| s.weight).sum();
    if total < MIN_WEIGHT {
        add(SMALL, 1);
        return vec![0, n];
    }
    let targets: Vec<u64> = (1..groups).map(|k| total >> (groups - k)).collect();
    let mut bounds = vec![0];
    let mut t = 0;
    let mut weight = 0u64;
    let mut prefix = Prefix::default();
    let mut covered = 0;
    let mut tries = 0;
    for j in 1..n {
        weight += sums[j - 1].weight;
        if t >= targets.len() {
            break;
        }
        if weight < targets[t] {
            continue;
        }
        prefix.take(&sums[covered..j]);
        covered = j;
        match rest_reason(&prefix, &sums[j..]) {
            None => {
                bounds.push(j);
                while t < targets.len() && weight >= targets[t] {
                    t += 1;
                }
            }
            Some(why) => {
                add(why, 1);
                // Each look scans what follows: a few, then the rest goes
                // as one group.
                tries += 1;
                if tries >= MAX_TRIES {
                    break;
                }
            }
        }
    }
    add(MISSED, (targets.len() - t) as u64);
    bounds.push(n);
    bounds
}

/// The call this thread is sending, for the hooks in `Host::submit`.
struct Call {
    mode: u8,
    bounds: Vec<usize>,
    summaries: Vec<Summary>,
    /// Report: where each group's runs end in the one submission.
    run_ends: Vec<usize>,
    /// Live: the group being submitted.
    group: usize,
    /// The last group sent, and the fence value behind it.
    last_sent: Option<(usize, u64)>,
    /// Live: when each group was sent.
    sends: Vec<Instant>,
    /// The submission under way: its start, and each run's preparation's end.
    begun: Option<Instant>,
    prepared: Vec<Instant>,
}

thread_local! {
    static CALL: RefCell<Option<Call>> = const { RefCell::new(None) };
}

/// Clears this thread's call when the send is over, however it ends.
struct Clear;
impl Drop for Clear {
    fn drop(&mut self) {
        CALL.with(|c| *c.borrow_mut() = None);
    }
}

/// From `crate::queue`'s `submit_cut`, for the lists of a call that run at
/// once, sent ahead ([`super::late`]): `false` with the switch off (the
/// caller sends them as before), else they are sent here.
pub(crate) fn execute(host: &super::Host, lists: &[This], queue: usize) -> bool {
    let m = mode();
    if m == OFF {
        return false;
    }
    line_due();
    add(CALLS, 1);
    if lists.len() < 2 || quick_weight(lists) < MIN_WEIGHT {
        add(SMALL, 1);
        return false;
    }
    let planning = Instant::now();
    let mut submitted = Some(host.submitted.lock().unwrap_or_else(|e| e.into_inner()));
    let plan = plan(lists);
    add(PLAN_US, planning.elapsed().as_micros() as u64);
    let groups = plan.bounds.len() - 1;
    if groups == 1 {
        return false;
    }
    let _clear = Clear;
    if m == REPORT {
        let (taken, order) = crate::list::detach(lists);
        let mut run_ends = Vec::with_capacity(groups);
        let mut at = 0;
        for g in 0..groups {
            at += plan.hosts[plan.bounds[g]..plan.bounds[g + 1]].iter().sum::<usize>();
            run_ends.push(at);
        }
        if at == order.len() && order.iter().enumerate().all(|(i, &o)| i == o) {
            CALL.with(|c| {
                *c.borrow_mut() = Some(Call {
                    mode: m,
                    bounds: plan.bounds,
                    summaries: Vec::new(),
                    run_ends,
                    group: 0,
                    last_sent: None,
                    sends: Vec::new(),
                    begun: None,
                    prepared: Vec::new(),
                })
            });
        } else {
            add(UNMATCHED, 1);
        }
        drop(host.execute_late_group(taken, order, queue, [0; 2], submitted));
        return true;
    }
    CALL.with(|c| {
        *c.borrow_mut() = Some(Call {
            mode: m,
            bounds: plan.bounds.clone(),
            summaries: plan.summaries,
            run_ends: Vec::new(),
            group: 0,
            last_sent: None,
            sends: Vec::new(),
            begun: None,
            prepared: Vec::new(),
        })
    });
    for g in 0..groups {
        CALL.with(|c| {
            if let Some(call) = c.borrow_mut().as_mut() {
                call.group = g;
            }
        });
        let (taken, order) = crate::list::detach(&lists[plan.bounds[g]..plan.bounds[g + 1]]);
        submitted = host.execute_late_group(taken, order, queue, [0; 2], submitted);
    }
    drop(submitted);
    let sends = CALL.with(|c| c.borrow_mut().as_mut().map(|call| std::mem::take(&mut call.sends))).unwrap_or_default();
    add(GROUPS, sends.len() as u64);
    if sends.len() > 1 {
        add(SPLIT, 1);
        add(EARLY, (sends.len() - 1) as u64);
        let last = sends[sends.len() - 1];
        let advance: u64 = sends[..sends.len() - 1].iter().map(|&t| last.duration_since(t).as_micros() as u64).sum();
        add(ADVANCE_US, advance);
    }
    true
}

/// Report-only planning for the submit-ahead path, for a head that is
/// behind held work and so runs whole ([`crate::queue::Ahead::run`]): plans
/// the cuts a live send would have made over the already detached host lists
/// (`taken`, in `order` run order), counts them, and changes nothing.
pub(crate) fn plan_detached(taken: &[crate::list::Detached], order: &[usize]) {
    if mode() == OFF {
        return;
    }
    line_due();
    add(DETACHED, 1);
    let hosts: Vec<&super::HostList> = order.iter().map(|&i| taken[i].host()).collect();
    if hosts.len() < 2 || quick_weight_hosts(&hosts) < MIN_WEIGHT {
        add(SMALL, 1);
        return;
    }
    if repeated(order) {
        add(CUT_TWICE, 1);
        return;
    }
    let planning = Instant::now();
    let (written, by_copy) = {
        let line = super::line();
        (line.written.clone(), line.by_copy.clone())
    };
    let summaries: Vec<Summary> = hosts
        .iter()
        .map(|h| {
            let mut s = summary(std::slice::from_ref(h), Some((&written, &by_copy)));
            // A setup list orders the whole batch behind both host queues:
            // keep it in the first group, as [`plan`] does.
            s.run |= h.repeat().syncs;
            s
        })
        .collect();
    let total: u64 = summaries.iter().map(|s| s.weight).sum();
    let bounds = cut_bounds(&summaries, parts(total));
    add(PLAN_US, planning.elapsed().as_micros() as u64);
    let groups = bounds.len() - 1;
    add(PLANNED_GROUPS, groups as u64);
    if groups > 1 {
        add(PLANNED_SPLIT, 1);
    }
}

/// Whether `order` names a detached host list more than once: a title list
/// submitted twice shares one recording, which a live send keeps whole
/// ([`CUT_TWICE`]).
fn repeated(order: &[usize]) -> bool {
    let mut seen = super::FastSet::<usize>::default();
    !order.iter().all(|&i| seen.insert(i))
}

/// Live group splitting for the submit-ahead path ([`crate::queue::Ahead::run`]):
/// plans the cuts a live send would make over the already-detached head
/// (`taken`, in `order` run order) and, when the batch is heavy enough and
/// every cut is closed, submits group by group under one submission lock,
/// group 0 early, exactly as [`execute`] does on the title thread. Returns
/// the head back when it is not split, so the caller sends it whole.
pub(crate) fn execute_detached(
    host: &super::Host,
    taken: Vec<crate::list::Detached>,
    order: Vec<usize>,
    queue: usize,
) -> Option<(Vec<crate::list::Detached>, Vec<usize>)> {
    let m = mode();
    if m == OFF {
        return Some((taken, order));
    }
    line_due();
    add(DETACHED, 1);
    let hosts: Vec<&super::HostList> = order.iter().map(|&i| taken[i].host()).collect();
    if hosts.len() < 2 || quick_weight_hosts(&hosts) < MIN_WEIGHT {
        add(SMALL, 1);
        return Some((taken, order));
    }
    if repeated(&order) {
        add(CUT_TWICE, 1);
        return Some((taken, order));
    }
    let planning = Instant::now();
    let (written, by_copy) = {
        let line = super::line();
        (line.written.clone(), line.by_copy.clone())
    };
    let summaries: Vec<Summary> = hosts
        .iter()
        .map(|h| {
            let mut s = summary(std::slice::from_ref(h), Some((&written, &by_copy)));
            // A setup list orders the whole batch behind both host queues:
            // keep it, and everything before it, in the first group, as
            // [`plan`] does with [`crate::list::has_setup_sync`].
            s.run |= h.repeat().syncs;
            s
        })
        .collect();
    let total: u64 = summaries.iter().map(|s| s.weight).sum();
    let bounds = cut_bounds(&summaries, parts(total));
    add(PLAN_US, planning.elapsed().as_micros() as u64);
    let groups = bounds.len() - 1;
    if groups == 1 {
        return Some((taken, order));
    }
    if m == REPORT {
        add(GROUPS, groups as u64);
        add(SPLIT, 1);
        add(EARLY, (groups - 1) as u64);
        return Some((taken, order));
    }
    // LIVE: route each detached host list to its group and send the groups
    // in order under one submission lock, so no other queue inserts work
    // between them. `order` holds each detached list's index once (duplicates
    // were rejected above), so its position names its group.
    let _clear = Clear;
    CALL.with(|c| {
        *c.borrow_mut() = Some(Call {
            mode: m,
            bounds: bounds.clone(),
            summaries,
            run_ends: Vec::new(),
            group: 0,
            last_sent: None,
            sends: Vec::new(),
            begun: None,
            prepared: Vec::new(),
        })
    });
    let mut at = vec![0usize; taken.len()];
    for (pos, &i) in order.iter().enumerate() {
        at[i] = pos;
    }
    let mut groups_taken: Vec<Vec<crate::list::Detached>> = (0..groups).map(|_| Vec::new()).collect();
    let mut local = vec![0usize; taken.len()];
    for (i, detached) in taken.into_iter().enumerate() {
        let g = bounds.partition_point(|&b| b <= at[i]) - 1;
        local[i] = groups_taken[g].len();
        groups_taken[g].push(detached);
    }
    let mut groups_order: Vec<Vec<usize>> = (0..groups).map(|_| Vec::new()).collect();
    for (pos, &i) in order.iter().enumerate() {
        let g = bounds.partition_point(|&b| b <= pos) - 1;
        groups_order[g].push(local[i]);
    }
    let mut submitted = Some(host.submitted.lock().unwrap_or_else(|e| e.into_inner()));
    for g in 0..groups {
        CALL.with(|c| {
            if let Some(call) = c.borrow_mut().as_mut() {
                call.group = g;
            }
        });
        let taken = std::mem::take(&mut groups_taken[g]);
        let order = std::mem::take(&mut groups_order[g]);
        submitted = host.execute_late_group(taken, order, queue, [0; 2], submitted);
    }
    drop(submitted);
    let sends = CALL.with(|c| c.borrow_mut().as_mut().map(|call| std::mem::take(&mut call.sends))).unwrap_or_default();
    add(GROUPS, sends.len() as u64);
    if sends.len() > 1 {
        add(SPLIT, 1);
        add(EARLY, (sends.len() - 1) as u64);
        let last = sends[sends.len() - 1];
        let advance: u64 = sends[..sends.len() - 1].iter().map(|&t| last.duration_since(t).as_micros() as u64).sum();
        add(ADVANCE_US, advance);
    }
    None
}

/// `Host::submit`, on entry.
pub(super) fn begin() {
    if mode() == OFF {
        return;
    }
    CALL.with(|c| {
        if let Some(call) = c.borrow_mut().as_mut() {
            call.begun = Some(Instant::now());
            call.prepared.clear();
        }
    });
}

/// `Host::submit`: a run's steps have run.
pub(super) fn prepared() {
    if mode() == OFF {
        return;
    }
    CALL.with(|c| {
        if let Some(call) = c.borrow_mut().as_mut() {
            call.prepared.push(Instant::now());
        }
    });
}

/// `Host::submit`: the submission's preparing waits for flights or settles
/// them (a read of what they write, a step that may write title memory, a
/// stale refresh under their writes, a fill's wait, the card's compare
/// results low). Counted for the later groups of a split call: the cost the
/// checks did not foresee.
pub(super) fn blocked() {
    if mode() != LIVE {
        return;
    }
    CALL.with(|c| {
        if let Some(call) = c.borrow().as_ref()
            && call.group > 0
        {
            add(LATER_BLOCKED, 1);
        }
    });
}

/// `Host::submit`: the group was sent with its fence signalled behind it.
pub(super) fn sent(sent: &super::Sent, runs: usize) {
    if mode() == OFF {
        return;
    }
    let super::Sent { queue, fence, back, backs, closed, .. } = sent;
    CALL.with(|c| {
        let mut c = c.borrow_mut();
        let Some(call) = c.as_mut() else { return };
        let now = Instant::now();
        if let Some(begun) = call.begun.take() {
            let outside = match (call.prepared.first(), call.prepared.last()) {
                (Some(&first), Some(&last)) => first.duration_since(begun) + now.duration_since(last),
                _ => now.duration_since(begun),
            };
            add(SUBMITS, 1);
            add(OUTSIDE_US, outside.as_micros() as u64);
        }
        if call.mode == REPORT {
            let groups = call.run_ends.len();
            add(GROUPS, groups as u64);
            if groups > 1 {
                add(SPLIT, 1);
                add(EARLY, (groups - 1) as u64);
            }
            if call.prepared.len() != runs || call.run_ends.last() != Some(&runs) {
                add(UNMATCHED, 1);
                return;
            }
            let advance: u64 = call.run_ends[..groups - 1]
                .iter()
                .filter(|&&end| end > 0)
                .map(|&end| now.duration_since(call.prepared[end - 1]).as_micros() as u64)
                .sum();
            add(ADVANCE_US, advance);
            return;
        }
        // Live: in order, above the group before.
        let g = call.group;
        if let Some((before, value)) = call.last_sent
            && (g <= before || *fence <= value)
        {
            add(ORDER_BAD, 1);
            said(
                "order_violations",
                format_args!("group {g} sent after group {before} (fence {fence} after {value}) on host queue {queue}"),
            );
        }
        call.last_sent = Some((g, *fence));
        call.sends.push(now);
        let end = call.bounds[g + 1];
        let rest = &call.summaries[end..];
        if rest.is_empty() {
            return;
        }
        // Check against this group's actual write ranges, including
        // the card copies that preparation added.
        let mut p = Prefix::default();
        p.take(&call.summaries[call.bounds[g]..end]);
        let more: Vec<(usize, usize, usize)> = back
            .iter()
            .flat_map(|(s, r)| {
                let o = std::sync::Arc::as_ptr(s) as usize;
                r.iter().map(move |&(a, b)| (o, a, b))
            })
            .chain(backs.iter().map(|&(a, b)| (0, a, b)))
            .chain(super::closed_in_line(closed))
            .collect();
        super::join_ranges(&mut p.written, more.iter().map(|&(_, a, b)| (a, b)));
        super::join_copy_ranges(&mut p.by_copy, more);
        if let Some(why) = rest_reason(&p, rest) {
            add(DEP_UNSENT, 1);
            said("sent_with_unsent_dependency", format_args!("group {g} of {}: {}", call.bounds.len() - 1, reason_name(why)));
        }
        add(PLAN_US, now.elapsed().as_micros() as u64);
    });
}

/// The interval's line every 5 s; called at each call with the switch on.
fn line_due() {
    static LINE_MS: AtomicU64 = AtomicU64::new(0);
    static SHOWN: Mutex<([u64; N], u64, u64)> = Mutex::new(([0; N], 0, 0));
    let now = super::now_ms();
    let last = LINE_MS.load(Relaxed);
    if now < last + 5_000 || LINE_MS.compare_exchange(last, now, Relaxed, Relaxed).is_err() {
        return;
    }
    let total: [u64; N] = std::array::from_fn(|i| TOTAL[i].load(Relaxed));
    let frame = crate::frame::current();
    let (d, frames, secs) = {
        let mut shown = SHOWN.lock().unwrap_or_else(|e| e.into_inner());
        let d: [u64; N] = std::array::from_fn(|i| total[i].saturating_sub(shown.0[i]));
        let since = if shown.2 == 0 { FIRST_FRAME.load(Relaxed) } else { shown.1 };
        let secs = (if shown.2 == 0 { 0 } else { now.saturating_sub(shown.2) }) as f64 / 1e3;
        *shown = (total, frame, now.max(1));
        (d, frame.saturating_sub(since).max(1) as f64, secs)
    };
    say(&d, frames, &format!("last {secs:.0} s"));
}

fn say(d: &[u64; N], frames: f64, when: &str) {
    let per = |n: u64| n as f64 / frames;
    let ms = |us: u64| us as f64 / 1e3 / frames;
    let outside = if d[SUBMITS] == 0 { 0.0 } else { d[OUTSIDE_US] as f64 / 1e3 / d[SUBMITS] as f64 };
    tracing::info!(
        "send as prepared (LARP_SEND_AS_PREPARED={}) {when}: effective_planner={} frames={frames:.0} calls={} split_calls={} \
         small_calls={} detached_plans={} planned_groups_per_frame={:.2} planned_split_calls_per_frame={:.2} \
         groups_per_frame={:.2} sent_early_per_frame={:.2} ms_gained_per_frame={:.2} ({}) \
         outside_steps_ms_per_submission={outside:.3} submissions={} plan_check_ms_per_frame={:.3} \
         later_groups_waited_for_flights={} unmatched={}; cut-offs: named_twice={} run={} title_write={} read_refresh={} \
         read_fill={} read_host={} read_copy={} targets_missed={}; must be zero: order_violations={} \
         sent_with_unsent_dependency={}",
        name(mode()),
        effective(),
        d[CALLS],
        d[SPLIT],
        d[SMALL],
        d[DETACHED],
        per(d[PLANNED_GROUPS]),
        per(d[PLANNED_SPLIT]),
        per(d[GROUPS]),
        per(d[EARLY]),
        ms(d[ADVANCE_US]),
        if mode() == REPORT {
            "upper bound: planned groups' last list prepared to the send"
        } else {
            "early groups on the queue ahead of their call's last"
        },
        d[SUBMITS],
        ms(d[PLAN_US]),
        d[LATER_BLOCKED],
        d[UNMATCHED],
        d[CUT_TWICE],
        d[CUT_RUN],
        d[CUT_TITLE_WRITE],
        d[CUT_READ_REFRESH],
        d[CUT_READ_FILL],
        d[CUT_READ_HOST],
        d[CUT_READ_COPY],
        d[MISSED],
        d[ORDER_BAD],
        d[DEP_UNSENT],
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_heavy_batches_are_split_at_title_list_boundaries() {
        let mut lists = [63, 64, 128].map(|weight| Summary { weight, ..Summary::default() });
        assert_eq!(cut_bounds(&lists, 3), [0, 3]);
        lists[0].weight += 1;
        assert_eq!(cut_bounds(&lists, 3), [0, 1, 2, 3]);
        assert_eq!(cut_bounds(&lists, 2), [0, 2, 3]);
    }

    /// The quick count is the plan's weight: a step is one, a copy or a
    /// fill one more per whole 64 KiB, anything else nothing more.
    #[test]
    fn a_step_weighs_as_the_plan_counts_it() {
        use crate::host::{Step, StepFrom};
        assert_eq!(step_weight(&Step::Copy(0, 0, 0xffff, StepFrom::CopyRegion)), 1);
        assert_eq!(step_weight(&Step::Copy(0, 0, 3 << 16, StepFrom::CopyResource)), 4);
        assert_eq!(step_weight(&Step::Fill(0, 0, (5 << 16) + 1, StepFrom::FillTable)), 6);
        assert_eq!(step_weight(&Step::Host(Box::new(|| {}))), 1);
        assert_eq!(step_weight(&Step::HostRead(0, 1 << 20, Box::new(|| {}))), 1, "a host read's bytes weigh nothing");
    }

    /// The quick count stops at the bound, and a sum under the bound is
    /// what `cut_bounds` sums: such a call is one group either way.
    #[test]
    fn the_quick_weight_stops_at_the_bound_and_agrees_with_the_plan_below_it() {
        assert_eq!(weight_up_to([], MIN_WEIGHT), 0);
        assert_eq!(weight_up_to([MIN_WEIGHT - 1], MIN_WEIGHT), MIN_WEIGHT - 1);
        assert_eq!(weight_up_to([MIN_WEIGHT - 1, 1, 1_000], MIN_WEIGHT), MIN_WEIGHT, "stops once the bound is reached");
        assert_eq!(weight_up_to([u64::MAX, 1], MIN_WEIGHT), u64::MAX);
        let weights = [63, 64, 128];
        let quick = weight_up_to(weights, MIN_WEIGHT);
        assert!(quick < MIN_WEIGHT);
        let sums = weights.map(|weight| Summary { weight, ..Summary::default() });
        assert_eq!(cut_bounds(&sums, 3), [0, 3], "under the bound: one group, as the quick count says");
        let heavier = [64, 64, 128];
        assert!(weight_up_to(heavier, MIN_WEIGHT) >= MIN_WEIGHT, "at the bound: planned");
        // The empty call (no host lists): nothing to split.
        assert_eq!(quick_weight(&[std::ptr::null(), std::ptr::null()]), 0);
    }

    #[test]
    fn duplicate_title_lists_keep_their_single_submission() {
        // The duplicate guard returns before the title lists are inspected.
        let list: This = std::ptr::dangling();
        assert_eq!(plan(&[list, list]).bounds, [0, 2]);
    }

    /// The detached quick count counts host lists and copy bytes exactly as
    /// [`quick_weight`] does for title lists (one per host list, one plus the
    /// 64 KiB units per copy).
    #[test]
    fn the_detached_quick_weight_counts_host_lists_and_copy_bytes() {
        use crate::host::StepFrom;
        let (host, _log) = crate::host::pix_test_support::mock_host_list();
        assert_eq!(quick_weight_hosts(&[&host]), 1, "one per host list");
        host.defer_copy(1 as *mut u8, 2 as *const u8, 3 << 16, StepFrom::CopyRegion);
        assert_eq!(quick_weight_hosts(&[&host]), 1 + 1 + 3, "one, plus one, plus the bytes in 64 KiB units");
    }

    #[test]
    fn rejects_a_cut_with_a_dependency_in_either_direction() {
        let mut prefix = Prefix::default();
        prefix.take(&[Summary {
            reads: vec![(1, 10, 20, K_REFRESH)],
            writes: vec![(1, 30, 40)],
            ..Summary::default()
        }]);
        assert_eq!(rest_reason(&prefix, &[Summary { run: true, ..Summary::default() }]), Some(CUT_RUN));
        let write = Summary { title_writes: vec![(19, 22)], ..Summary::default() };
        assert_eq!(rest_reason(&prefix, &[write]), Some(CUT_TITLE_WRITE));
        for (kind, reason) in [(K_REFRESH, CUT_READ_REFRESH), (K_FILL, CUT_READ_FILL), (K_HOST, CUT_READ_HOST), (K_COPY, CUT_READ_COPY)] {
            let read = Summary { reads: vec![(2, 35, 45, kind)], ..Summary::default() };
            assert_eq!(rest_reason(&prefix, &[read]), Some(reason));
        }
        let read = Summary { reads: vec![(1, 35, 45, K_REFRESH), (0, 40, 50, K_HOST)], ..Summary::default() };
        assert_eq!(rest_reason(&prefix, &[read]), None);
    }

    /// The adaptive ceiling: three parts up to [`HEAVY_WEIGHT`], six above,
    /// and an explicit override is bounded to 2..=6 whatever it asks.
    #[test]
    fn parts_are_adaptive_and_the_override_is_bounded() {
        assert_eq!(parts_from(None, 0), 3);
        assert_eq!(parts_from(None, HEAVY_WEIGHT), 3);
        assert_eq!(parts_from(None, HEAVY_WEIGHT + 1), PARTS_HI);
        for asked in [0usize, 1] {
            assert_eq!(parts_from(Some(asked), 0), PARTS_LO, "{asked} clamps up to the floor");
        }
        assert_eq!(parts_from(Some(4), 0), 4);
        for asked in [7usize, 100] {
            assert_eq!(parts_from(Some(asked), 0), PARTS_HI, "{asked} clamps down to the ceiling");
        }
        assert_eq!(parts_from(Some(2), HEAVY_WEIGHT + 1), 2, "an explicit override wins over the adaptive ceiling");
    }

    /// A call under [`MIN_WEIGHT`] is one group however many parts are asked
    /// for: the small call is never split.
    #[test]
    fn small_batches_stay_single_shot_even_at_the_adaptive_ceiling() {
        let sums = [MIN_WEIGHT - 1].map(|weight| Summary { weight, ..Summary::default() });
        assert_eq!(cut_bounds(&sums, parts(MIN_WEIGHT - 1)), [0, 1]);
        assert_eq!(cut_bounds(&sums, PARTS_HI), [0, 1]);
    }

    /// A title list named twice shares one detached recording: its host lists
    /// repeat in `order`, and a live send keeps the batch whole.
    #[test]
    fn a_repeated_detached_host_list_is_not_split() {
        assert!(!repeated(&[0, 1, 2, 3]));
        assert!(repeated(&[0, 1, 2, 0]));
        assert!(repeated(&[0, 0]));
    }

    /// A batch whose remaining lists may write unknown title memory cannot
    /// be cut at all: it stays one group however many parts are asked for.
    #[test]
    fn a_batch_that_cannot_be_cut_stays_one_group() {
        let sums: [Summary; 5] = std::array::from_fn(|_| Summary { weight: 300, run: true, ..Summary::default() });
        assert_eq!(cut_bounds(&sums, PARTS_HI), [0, 5]);
    }

    /// The adaptive ceiling splits a heavy, splittable batch into six groups,
    /// where the old default of three stopped at three.
    #[test]
    fn the_adaptive_ceiling_splits_a_heavy_batch_into_more_than_three() {
        let sums = [64u64, 64, 128, 256, 512, 1024].map(|weight| Summary { weight, ..Summary::default() });
        assert_eq!(cut_bounds(&sums, 3), [0, 4, 5, 6], "the old default: three groups");
        assert_eq!(cut_bounds(&sums, parts(2048)), [0, 1, 2, 3, 4, 5, 6], "the adaptive ceiling: six groups");
    }
}

