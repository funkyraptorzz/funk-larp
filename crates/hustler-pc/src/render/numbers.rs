//! Addresses of the card's that are nobody else's addresses either ([`Numbers`]).
//!
//! The engine keeps an address of a structure for rays in the same places whether it is one of its own, in a file's bytes that were streamed in, or one of ours,
//! which is the card's ([`super::rays`]). The two kinds count independently, and here both lie at some tens of GiB: where they met, a file's structure was taken for
//! one that is there already, was never built, and what it stands for was missing for every ray. Which buildings that hit changed with what was streamed in,
//! and whether it did at all with every start. So the numbers of our structures are taken from the program's addresses too, before the game takes its own.
//!
//! (After Fidelity's `rt.rs`, `structure_buffer`, which looks where streamed memory lies instead.)
use windows::Win32::System::Memory::{MEM_RELEASE, MEM_RESERVE, PAGE_NOACCESS, VirtualAlloc, VirtualFree};

/// Beyond these the game has no memory ([`crate::system`], "memory").
const HIGHEST: u64 = 1 << 40;
/// So many stretches of the card's are tried.
const TRIES: usize = 16;

/// A range of the program's addresses that nobody gets.
pub(super) struct Numbers(u64);

impl Numbers {
    /// `None`: somebody has some of them.
    fn of(at: u64, bytes: u64) -> Option<Numbers> {
        // SAFETY: new addresses without memory, if they are free.
        let got = unsafe { VirtualAlloc(Some(at as *const _), bytes as usize, MEM_RESERVE, PAGE_NOACCESS) } as u64;
        let numbers = (got != 0).then_some(Numbers(got))?;
        (got == at).then_some(numbers)
    }
}

impl Drop for Numbers {
    fn drop(&mut self) {
        // SAFETY: ours, and nobody has memory there.
        let _ = unsafe { VirtualFree(self.0 as *mut _, 0, MEM_RELEASE) };
    }
}

/// Makes stretches of the card's addresses with `make` until there is one whose numbers are free, and takes those (`None`: it lies where the game has none, or
/// none was free, and the last one has to do). `at` says where one begins.
pub(super) fn apart<T>(bytes: u64, make: impl Fn() -> Result<T, String>, at: impl Fn(&T) -> u64) -> Result<(T, Option<Numbers>), String> {
    // (Those that will not do stay until there is one, or the next would be the same again.)
    let mut aside = Vec::new();
    loop {
        let one = make()?;
        let from = at(&one);
        if from >= HIGHEST {
            return Ok((one, None));
        }
        if let Some(numbers) = Numbers::of(from, bytes) {
            return Ok((one, Some(numbers)));
        }
        if aside.len() + 1 == TRIES {
            tracing::warn!("PC renderer: the numbers of the structures' addresses ({from:#x} on) are somebody else's too; some of the files' structures may be missing");
            return Ok((one, None));
        }
        aside.push(one);
    }
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;

    use super::*;

    const BYTES: u64 = 1 << 20;

    #[test]
    fn numbers_somebody_has_are_passed_over() {
        // Three stretches in a row that are free.
        let whole = Numbers::of(0x70_1234_0000, 3 * BYTES).expect("the test's addresses are taken");
        let first = whole.0;
        drop(whole);
        let taken = Numbers::of(first, BYTES).unwrap();
        assert!(Numbers::of(first, BYTES).is_none() && Numbers::of(first - (64 << 10), 2 * BYTES).is_none());
        let next = Cell::new(first);
        let make = || Ok(next.replace(next.get() + BYTES));
        let (at, numbers) = apart(BYTES, make, |&at| at).unwrap();
        assert_eq!((at, numbers.as_ref().map(|n| n.0)), (first + BYTES, Some(first + BYTES)));
        assert!(Numbers::of(at, BYTES).is_none(), "nobody else gets them");
        // They are free again when the stretch goes, and so are those of a try that failed.
        drop(numbers);
        assert!(Numbers::of(first + BYTES, 2 * BYTES).is_some());
        // Where the game has no memory nobody looks, and there is an end to it.
        assert!(matches!(apart(BYTES, || Ok(HIGHEST), |&at| at), Ok((HIGHEST, None))));
        let tries = Cell::new(0);
        let all = apart(BYTES, || Ok(tries.replace(tries.get() + 1)), |_| first).unwrap();
        assert!(all.0 == TRIES - 1 && all.1.is_none());
        assert!(apart(BYTES, || Err::<u64, _>("no".into()), |&at| at).is_err());
        drop(taken);
    }
}
