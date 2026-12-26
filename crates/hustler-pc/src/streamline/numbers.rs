//! A frame's number on its way through the engine: given at the update that makes it, taken over by the thread that draws, and wanted again at its
//! present, a frame or two later. (After LMB's `reflex.rs`.)
use std::collections::VecDeque;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::sync::{Mutex, MutexGuard, PoisonError};

use super::abi;

/// More than that never wait: whatever is older was never shown.
const MOST: usize = 8;

struct Way {
    count: u64,
    /// The update that runs, and whether its end was said.
    tick: u64,
    ended: bool,
    /// It is through with that, and the thread that draws may take it.
    built: u64,
    /// Frames that are drawn or about to be shown, and whether they were described.
    posted: VecDeque<(u64, bool)>,
}

static WAY: Mutex<Way> = Mutex::new(Way::NEW);
/// The frame that is drawn now.
static DRAWN: AtomicU64 = AtomicU64::new(0);

impl Way {
    const NEW: Way = Way { count: 0, tick: 0, ended: true, built: 0, posted: VecDeque::new() };

    fn next(&mut self) -> u64 {
        self.count += 1;
        self.count
    }

    fn ticks(&mut self) -> u64 {
        (self.tick, self.ended) = (self.next(), false);
        self.tick
    }

    /// The update's end, if nobody said it yet.
    fn ends(&mut self) -> Option<u64> {
        (!std::mem::replace(&mut self.ended, true)).then_some(self.tick)
    }

    fn posted(&mut self) -> u64 {
        // (A picture no update made, as while the game loads, has a number of its own.)
        let n = match std::mem::take(&mut self.built) {
            0 => self.next(),
            n => n,
        };
        self.posted.push_back((n, false));
        while self.posted.len() > MOST {
            self.posted.pop_front();
        }
        n
    }

    fn described(&mut self, n: u64) {
        self.posted.iter_mut().filter(|(of, _)| *of == n).for_each(|(_, is)| *is = true);
    }

    /// Whether the frame the next present shows was described.
    fn waits(&self) -> bool {
        self.posted.front().is_some_and(|&(_, is)| is)
    }

    fn presents(&mut self) -> (u64, bool) {
        self.posted.pop_front().unwrap_or_else(|| (self.next(), false))
    }
}

fn way() -> MutexGuard<'static, Way> {
    WAY.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The engine's update is about to begin. It is held back until it is time.
pub(crate) fn ticks() {
    let n = way().ticks();
    super::sleep(n);
    super::mark(n, abi::SIMULATION_START);
}

/// It is over.
pub(crate) fn ticked() {
    let n = way().ends();
    if let Some(n) = n {
        super::mark(n, abi::SIMULATION_END);
    }
}

/// The update has all of its frame, and waits only for the thread that draws from here on.
pub(crate) fn built() {
    if !super::there() {
        return;
    }
    let n = {
        let mut w = way();
        w.built = w.tick;
        w.ends()
    };
    if let Some(n) = n {
        super::mark(n, abi::SIMULATION_END);
    }
}

/// The thread that draws begins a frame.
pub(crate) fn posted() {
    let n = way().posted();
    DRAWN.store(n, Relaxed);
    super::mark(n, abi::RENDER_SUBMIT_START);
}

/// The number of the frame that is drawn now (0: there was none yet).
pub(crate) fn drawn() -> u64 {
    DRAWN.load(Relaxed)
}

pub(super) fn described(n: u64) {
    way().described(n);
}

pub(super) fn waits() -> bool {
    way().waits()
}

/// The next present's: its number, and whether it was described.
pub(super) fn presents() -> (u64, bool) {
    way().presents()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_number_goes_with_its_frame() {
        let mut w = Way::NEW;
        assert_eq!(w.ticks(), 1);
        w.built = w.tick;
        assert_eq!((w.ends(), w.ends()), (Some(1), None), "said once");
        assert_eq!(w.posted(), 1);
        w.described(1);
        // The next one is made while the first is on its way.
        assert_eq!(w.ticks(), 2);
        w.built = w.tick;
        assert_eq!(w.posted(), 2);
        assert!(w.waits());
        assert_eq!(w.presents(), (1, true));
        assert!(!w.waits());
        assert_eq!(w.presents(), (2, false));
        // Nobody posted this one.
        assert_eq!(w.presents(), (3, false));
    }

    #[test]
    fn a_picture_without_an_update_has_its_own() {
        let mut w = Way::NEW;
        assert_eq!((w.posted(), w.posted()), (1, 2));
        // An update that made no frame leaves its number behind.
        assert_eq!(w.ticks(), 3);
        assert_eq!(w.posted(), 4);
        assert_eq!((0..3).map(|_| w.presents().0).collect::<Vec<_>>(), [1, 2, 4]);
        for _ in 0..20 {
            w.posted();
        }
        assert_eq!(w.posted.len(), MOST);
    }
}
