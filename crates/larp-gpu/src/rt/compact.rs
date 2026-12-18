//! The layer's own compaction of the prebuilt bottom levels (`LARP_RT_OWN_COMPACTION`).
//!
//! The title's rehydrated structures are static: built once, traced for as long as their
//! resource is loaded. Each lies in a range of a slab of the size D3D12 says a build may need at
//! most ([`super::Lease`]); its compacted size, which the card writes with the build, is
//! commonly about half. One built with `ALLOW_COMPACTION` is copied here into a range of that
//! size, and the first range goes back once nothing uses it.
//!
//! The idea and its policy (never by default on AMD) are larp-more-better's v0.6.3
//! (GPL-3.0-or-later). Its steps hang on the host's submission hooks; these rest on what this
//! module already has, and never name a copy before the card has finished it:
//!
//! 1. a rehydrate's builds are recorded: [`built`] notes them;
//! 2. the submission that ran them has finished ([`crate::host::retire`], as
//!    [`super::Remake`]): their compacted sizes are written, they are ready;
//! 3. a later list that records builds copies a few of them ([`record`]). Source and
//!    destination are held by the list; nothing names the destination yet;
//! 4. the submission that ran the copies has finished; the next call of builds puts the copies
//!    in the map ([`settle`]), through [`super::put`], so the bottom levels' table follows. Top
//!    levels built before keep the first ranges for as long as they stand ([`super::Holds`]).
//!
//! **What cannot go wrong.** A copy in the compacting mode writes what its source needs when the
//! card runs it, so the source must be the build its size was read of. A range is either built
//! into again in place or copied from, never both ([`Use`]): once one was rebuilt in place it is
//! never compacted, and while or after it is compacted a rebuild takes a new range (which is kept
//! for rebuilds: a name the title rehydrates again and again is compacted once). A structure
//! that ended or was replaced meanwhile is not the one that was copied ([`Copy::is_of`]): the
//! copy is let go. Structures that take updates, that link opacity micromaps, that other names
//! may share ([`super::cache`]) and those the title allocates (it compacts those itself) are
//! left alone.

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock, Weak};

use windows::Win32::Graphics::Direct3D12::{
    D3D12_RAYTRACING_ACCELERATION_STRUCTURE_COPY_MODE_COMPACT, ID3D12GraphicsCommandList4,
};

use super::{Lease, PostBuild, Structure, map, map_read, put};
use crate::host::{HostList, host};

/// Whether `LARP_RT_OWN_COMPACTION` says `value` on a card where it is `default`.
fn asked(value: Option<&str>, default: bool) -> bool {
    match value.map(|v| v.trim().to_ascii_lowercase()).as_deref() {
        Some("1" | "on" | "true" | "yes") => true,
        Some("0" | "off" | "false" | "no") => false,
        _ => default,
    }
}

/// On unless the card is AMD's, whose drivers hang or lose the device over such copies
/// (larp-more-better's policy), or may be: one that cannot be asked, or any under Wine, where
/// the vendor reported may be another's.
fn default_for(amd: bool, known: bool, wine: bool) -> bool {
    known && !amd && !wine
}

pub(super) fn enabled() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    if let Some(&on) = ON.get() {
        return on;
    }
    // (no host yet: not decided yet)
    let Some(host) = host() else { return false };
    *ON.get_or_init(|| {
        let default = default_for(host.is_amd(), host.device_id() != 0, crate::host::on_wine());
        let on = asked(std::env::var("LARP_RT_OWN_COMPACTION").ok().as_deref(), default);
        tracing::info!(on, default, "host ray tracing: prebuilt structures compacted (LARP_RT_OWN_COMPACTION)");
        on
    })
}

/// What has been done with a [`Lease`]'s bytes after its first build: rebuilt in place, or
/// copied from here. The first to be claimed stands; a copy given up takes its claim back.
pub(super) struct Use(AtomicU8);

impl Use {
    const NEW: u8 = 0;
    const REBUILT: u8 = 1;
    const COPIED: u8 = 2;

    pub(super) const fn new() -> Use {
        Use(AtomicU8::new(Self::NEW))
    }

    /// Whether a build may go into the range in place; if so no copy is ever made of it.
    pub(super) fn rebuild(&self) -> bool {
        match self.0.compare_exchange(Self::NEW, Self::REBUILT, Ordering::AcqRel, Ordering::Acquire) {
            Ok(_) => true,
            Err(now) => now == Self::REBUILT,
        }
    }

    /// Whether the range may be copied from; if so nothing is built into it again.
    fn copy(&self) -> bool {
        self.0.compare_exchange(Self::NEW, Self::COPIED, Ordering::AcqRel, Ordering::Acquire).is_ok()
    }

    /// A copy was given up.
    fn give_up(&self) {
        let _ = self.0.compare_exchange(Self::COPIED, Self::NEW, Ordering::AcqRel, Ordering::Acquire);
    }
}

/// A build whose structure may be compacted: its name, range and the qword of its size.
pub(super) struct Built {
    dest: u64,
    lease: Weak<Lease>,
    size: (Arc<PostBuild>, u32),
}

impl Built {
    /// `s` at `dest`, just recorded by a rehydrate, if it is one to compact.
    pub(super) fn of(dest: u64, s: &Structure) -> Option<Built> {
        let lease = s.lease.as_ref().filter(|_| can(s))?;
        Some(Built { dest, lease: Arc::downgrade(lease), size: s.compacted.clone()? })
    }
}

/// Whether `s` is of a kind that is compacted.
fn can(s: &Structure) -> bool {
    !s.top
        && !s.updatable
        && s.compactable
        && s.updated.is_none()
        && s.omm_arrays.iter().all(|&a| a == 0)
        && s.lease.as_ref().is_some_and(|l| !l.cached.load(Ordering::Relaxed))
}

/// Whether `s` is the build in `lease` whose size is the qword `size`: every build writes one of
/// its own.
fn is_build(s: &Structure, lease: &Arc<Lease>, size: &(Arc<PostBuild>, u32)) -> bool {
    s.lease.as_ref().is_some_and(|l| Arc::ptr_eq(l, lease))
        && s.compacted.as_ref().is_some_and(|c| Arc::ptr_eq(&c.0, &size.0) && c.1 == size.1)
}

/// A copy recorded on a list, held by it.
struct Copy {
    dest: u64,
    from: Arc<Lease>,
    size: (Arc<PostBuild>, u32),
    to: Arc<Lease>,
    /// The compacted size.
    bytes: u64,
    /// In the map: the claim on `from` stands.
    placed: AtomicBool,
}

impl Copy {
    /// Whether `s` is still the structure this is a copy of.
    fn is_of(&self, s: &Structure) -> bool {
        can(s) && is_build(s, &self.from, &self.size)
    }

    /// Puts the finished copy in the place of its source in `m`, if that stands.
    fn place(&self, m: &mut BTreeMap<u64, Structure>) -> bool {
        if !m.get(&self.dest).is_some_and(|s| self.is_of(s)) {
            return false;
        }
        let Some(old) = m.remove(&self.dest) else { return false };
        self.placed.store(true, Ordering::Release);
        put(
            m,
            self.dest,
            Structure {
                resource: self.to.resource.clone(),
                gpu: self.to.gpu,
                size: self.bytes,
                lease: Some(self.to.clone()),
                compactable: false,
                compacted: None,
                ..old
            },
        );
        true
    }
}

impl Drop for Copy {
    fn drop(&mut self) {
        // (given up: the list was reset without running, or the structure had ended)
        if !*self.placed.get_mut() {
            self.from.used.give_up();
        }
    }
}

/// What finished submissions leave here for the next call of builds. A lock taken with any other
/// held, and none inside it: what is in it is dropped outside it.
struct Waiting {
    ready: Vec<Built>,
    copied: Vec<Arc<Copy>>,
    /// The frame copies were last recorded in.
    at: u64,
}

static WAITING: Mutex<Waiting> = Mutex::new(Waiting { ready: Vec::new(), copied: Vec::new(), at: 0 });
/// Things in [`WAITING`]: none, no lock.
static WAITING_N: AtomicU64 = AtomicU64::new(0);

fn waiting<R>(f: impl FnOnce(&mut Waiting) -> R) -> R {
    let mut w = WAITING.lock().unwrap_or_else(|e| e.into_inner());
    let r = f(&mut w);
    WAITING_N.store((w.ready.len() + w.copied.len()) as u64, Ordering::Release);
    r
}

/// Dropped when the submission that ran the builds has finished.
struct BuildsRun(Option<Vec<Built>>);

impl Drop for BuildsRun {
    fn drop(&mut self) {
        if let Some(mut built) = self.0.take() {
            waiting(|w| w.ready.append(&mut built));
        }
    }
}

/// Dropped when the submission that ran the copies has finished.
struct CopiesRun(Vec<Arc<Copy>>);

impl Drop for CopiesRun {
    fn drop(&mut self) {
        waiting(|w| w.copied.append(&mut self.0));
    }
}

/// `l` builds these structures.
pub(super) fn built(l: &HostList, built: Vec<Built>) {
    if built.is_empty() {
        return;
    }
    let built = Mutex::new(Some(built));
    l.defer_host(move || {
        // (a list sent twice: its builds are ready once)
        if let Some(built) = built.lock().unwrap_or_else(|e| e.into_inner()).take() {
            crate::host::retire(BuildsRun(Some(built)));
        }
    });
}

/// Structures compacted, their bytes before and after, and copies let go, since the start.
pub(super) static DONE: [AtomicU64; 4] = [const { AtomicU64::new(0) }; 4];

/// Puts the copies the card has finished in the map. No lock of this module's parent is held.
pub(super) fn settle() {
    if WAITING_N.load(Ordering::Acquire) == 0 {
        return;
    }
    let copied = waiting(|w| std::mem::take(&mut w.copied));
    if copied.is_empty() {
        return;
    }
    {
        let mut m = map();
        let Some(m) = m.as_mut() else { return };
        for c in &copied {
            if c.place(m) {
                DONE[0].fetch_add(1, Ordering::Relaxed);
                DONE[1].fetch_add(c.from.len, Ordering::Relaxed);
                DONE[2].fetch_add(c.to.len, Ordering::Relaxed);
            } else {
                DONE[3].fetch_add(1, Ordering::Relaxed);
            }
        }
    }
    drop(copied);
}

/// Copies are recorded once in so many frames, so many at most, of so many bytes.
const EVERY: u64 = 4;
const MOST_COPIES: usize = 64;
const MOST_BYTES: u64 = 16 << 20;

/// The range a structure of `len` bytes is worth copying into, its compacted size being
/// `bytes`: a tenth smaller at least, and 1 KiB. (0: not written.)
fn worth(len: u64, bytes: u64) -> bool {
    let to = bytes.next_multiple_of(256);
    bytes != 0 && to < len && len - to >= (len / 10).max(1024)
}

/// Records copies of structures that are ready on `l`, right behind its builds and ahead of the
/// wait after them. Neither the copies nor what they read need a wait before: the sources'
/// builds ran in submissions that have finished, and the destinations are in no one's use.
pub(super) fn record(l: &HostList, l4: &ID3D12GraphicsCommandList4) {
    if WAITING_N.load(Ordering::Acquire) == 0 || !enabled() {
        return;
    }
    let now = crate::frame::current();
    let ready = waiting(|w| {
        if w.ready.is_empty() || now.wrapping_sub(w.at) < EVERY {
            return Vec::new();
        }
        w.at = now;
        let most = w.ready.len().min(MOST_COPIES);
        w.ready.drain(..most).collect()
    });
    let mut later: Vec<Built> = Vec::new();
    let mut copies: Vec<Arc<Copy>> = Vec::new();
    let mut bytes = 0;
    for b in ready {
        let Some(from) = b.lease.upgrade() else { continue };
        let stands = map_read()
            .as_ref()
            .and_then(|m| m.get(&b.dest))
            .is_some_and(|s| can(s) && is_build(s, &from, &b.size));
        let compacted = Structure::qword(&b.size);
        if !stands || !worth(from.len, compacted) {
            continue;
        }
        if bytes + from.len > MOST_BYTES && bytes != 0 {
            later.push(b);
            continue;
        }
        if !from.used.copy() {
            continue;
        }
        let Some(to) = Lease::take_for(compacted, true) else {
            // (no memory for it: it stays as it is)
            from.used.give_up();
            continue;
        };
        bytes += from.len;
        copies.push(Arc::new(Copy {
            dest: b.dest,
            from,
            size: b.size,
            to: Arc::new(to),
            bytes: compacted,
            placed: AtomicBool::new(false),
        }));
    }
    if !later.is_empty() {
        waiting(|w| w.ready.append(&mut later));
    }
    if copies.is_empty() {
        return;
    }
    for c in &copies {
        // SAFETY: an open list; both ranges are in buffers in the structures' state, held by the
        // list through the copy; the destination has the bytes the card gave for the source,
        // which nothing has built into since.
        unsafe {
            l4.CopyRaytracingAccelerationStructure(
                c.to.gpu,
                c.from.gpu,
                D3D12_RAYTRACING_ACCELERATION_STRUCTURE_COPY_MODE_COMPACT,
            );
        }
    }
    l.hold(Box::new(copies.clone()));
    l.defer_host(move || crate::host::retire(CopiesRun(copies.clone())));
}

/// (builds ready, copies finished), with copies due now.
#[cfg(test)]
pub(super) fn waiting_for_tests() -> (usize, usize) {
    waiting(|w| {
        w.at = crate::frame::current().wrapping_sub(EVERY);
        (w.ready.len(), w.copied.len())
    })
}

#[cfg(test)]
mod tests {
    use super::super::tests_support::{fake_lease, fake_post, structure};
    use super::*;

    #[test]
    fn amd_and_cards_that_may_be_are_off_unless_asked_for() {
        let (amd, known, wine) = (true, true, true);
        assert!(!default_for(amd, known, !wine));
        assert!(!default_for(!amd, !known, !wine) && !default_for(!amd, known, wine));
        assert!(default_for(!amd, known, !wine));
        for default in [false, true] {
            assert_eq!(asked(None, default), default);
            assert_eq!(asked(Some("what"), default), default);
            assert!(asked(Some(" 1 "), default) && asked(Some("ON"), default));
            assert!(!asked(Some("0"), default) && !asked(Some("off "), default));
        }
    }

    #[test]
    fn a_range_is_rebuilt_in_place_or_copied_never_both() {
        let u = Use::new();
        assert!(u.rebuild() && u.rebuild() && !u.copy());
        u.give_up();
        assert!(!u.copy(), "a rebuild is for good");
        let u = Use::new();
        assert!(u.copy() && !u.copy() && !u.rebuild());
        u.give_up();
        assert!(u.rebuild());
    }

    #[test]
    fn a_copy_is_made_only_where_it_saves() {
        assert!(worth(64 << 10, 30 << 10));
        assert!(!worth(64 << 10, 0), "not written");
        assert!(!worth(64 << 10, 60 << 10) && !worth(1024, 256) && !worth(4096, 4096) && !worth(4096, 9000));
        assert!(worth(2048, 1024));
    }

    /// A static structure in a range of `len`, and its copy of `bytes`.
    fn static_and_copy(dest: u64, len: u64, bytes: u64) -> (Structure, Copy) {
        let (from, to) = (Arc::new(fake_lease(len)), Arc::new(fake_lease(bytes)));
        let size = (fake_post(bytes), 0);
        let mut s = structure(&from.resource, from.gpu, false);
        s.lease = Some(from.clone());
        s.compactable = true;
        s.compacted = Some(size.clone());
        assert!(from.used.copy());
        (s, Copy { dest, from, size, to, bytes, placed: AtomicBool::new(false) })
    }

    #[test]
    fn a_finished_copy_takes_its_structures_place() {
        let (s, c) = static_and_copy(0x1000, 8192, 3000);
        let mut m = BTreeMap::from([(0x1000, s)]);
        assert!(c.place(&mut m));
        let now = &m[&0x1000];
        assert_eq!((now.gpu, now.size), (c.to.gpu, 3000));
        assert!(now.lease.as_ref().is_some_and(|l| Arc::ptr_eq(l, &c.to)));
        assert!(!now.compactable && now.compacted.is_none());
        assert!(Built::of(0x1000, now).is_none(), "not compacted again");
        // (the list sent twice)
        assert!(!c.place(&mut m));
        let from = c.from.clone();
        drop(c);
        assert!(!from.used.rebuild(), "nothing is built into a range that was copied from");
    }

    #[test]
    fn a_copy_of_a_structure_that_is_no_more_is_let_go() {
        // Ended.
        let (_, c) = static_and_copy(0x1000, 8192, 3000);
        assert!(!c.place(&mut BTreeMap::new()));
        let from = c.from.clone();
        drop(c);
        assert!(from.used.rebuild(), "the claim is taken back");
        // Built again elsewhere; built again into the same range (another size's qword); one
        // other names share now; one with micromaps; one that takes updates.
        let changes: [fn(&mut Structure); 5] = [
            |s| s.lease = Some(Arc::new(fake_lease(8192))),
            |s| s.compacted = Some((fake_post(1), 0)),
            |s| s.lease.as_ref().unwrap().cached.store(true, Ordering::Relaxed),
            |s| s.omm_arrays = vec![0, 0x100],
            |s| s.updatable = true,
        ];
        for (i, change) in changes.into_iter().enumerate() {
            let (mut s, c) = static_and_copy(0x1000, 8192, 3000);
            change(&mut s);
            let gpu = s.gpu;
            let mut m = BTreeMap::from([(0x1000, s)]);
            assert!(!c.place(&mut m), "change {i}");
            assert_eq!(m[&0x1000].gpu, gpu);
        }
    }

    #[test]
    fn only_static_prebuilt_bottom_levels_are_noted() {
        let (s, _c) = static_and_copy(0x1000, 8192, 3000);
        assert!(Built::of(0x1000, &s).is_some());
        let changes: [fn(&mut Structure); 5] =
            [|s| s.top = true, |s| s.updatable = true, |s| s.compactable = false, |s| s.lease = None, |s| s.compacted = None];
        for change in changes {
            let (mut s, _c) = static_and_copy(0x1000, 8192, 3000);
            change(&mut s);
            assert!(Built::of(0x1000, &s).is_none());
        }
    }
}
