//! Card address ranges that ray-tracing builds read and write, for the barriers between them
//! (`crate::rt`). The sorted ranges are ported from larp-more-better v0.6.3
//! (GPL-3.0-or-later).

/// Ranges `[start, end)`, none empty. Sorted and joined (`LARP_BARRIERS_SORTED_RT`, default
/// on), so that a look costs a binary search; else a list looked through whole.
pub(crate) struct Ranges {
    sorted: bool,
    all: Vec<(u64, u64)>,
}

impl Ranges {
    pub(crate) fn new(sorted: bool) -> Ranges {
        Ranges { sorted, all: Vec::new() }
    }

    /// Where the ranges that end after `start` begin (sorted ones).
    fn from(&self, start: u64) -> usize {
        self.all.partition_point(|r| r.1 <= start)
    }

    /// Whether one of them shares a byte with `range`.
    pub(crate) fn meet(&self, range: (u64, u64)) -> bool {
        if range.0 >= range.1 {
            return false;
        }
        if self.sorted {
            self.all.get(self.from(range.0)).is_some_and(|r| r.0 < range.1)
        } else {
            self.all.iter().any(|r| r.0 < range.1 && range.0 < r.1)
        }
    }

    pub(crate) fn add(&mut self, range: (u64, u64)) {
        if range.0 >= range.1 {
            return;
        }
        if !self.sorted {
            self.all.push(range);
            return;
        }
        // (one that ends where this begins is joined with it too)
        let first = self.all.partition_point(|r| r.1 < range.0);
        let last = first + self.all[first..].partition_point(|r| r.0 <= range.1);
        if first == last {
            self.all.insert(first, range);
        } else {
            self.all[first] = (self.all[first].0.min(range.0), self.all[last - 1].1.max(range.1));
            self.all.drain(first + 1..last);
        }
    }

    pub(crate) fn clear(&mut self) {
        self.all.clear();
    }

    pub(crate) fn len(&self) -> usize {
        self.all.len()
    }

    fn meets_any_of(&self, other: &Ranges) -> bool {
        let (few, many) = if self.len() <= other.len() { (self, other) } else { (other, self) };
        few.all.iter().any(|&r| many.meet(r))
    }
}

/// What the builds of one call or of calls in a row read and write.
pub(crate) struct Touched {
    pub(crate) read: Ranges,
    pub(crate) written: Ranges,
    /// Taken to touch everything: nothing is apart from it.
    everything: bool,
}

impl Touched {
    /// Ranges of a kind kept at most; past it a set is [`Touched::everything`].
    const MOST: usize = 4096;

    pub(crate) fn new(sorted: bool) -> Touched {
        Touched { read: Ranges::new(sorted), written: Ranges::new(sorted), everything: false }
    }

    /// What nothing is apart from.
    pub(crate) fn everything() -> Touched {
        Touched { everything: true, ..Touched::new(true) }
    }

    /// Whether `next` has no hazard with these: it neither reads nor writes what they wrote, nor
    /// writes what they read.
    pub(crate) fn apart(&self, next: &Touched) -> bool {
        !(self.everything
            || next.everything
            || self.written.meets_any_of(&next.written)
            || self.written.meets_any_of(&next.read)
            || self.read.meets_any_of(&next.written))
    }

    /// These and `more`.
    pub(crate) fn with(mut self, more: Touched) -> Touched {
        for (to, from) in [(&mut self.read, more.read), (&mut self.written, more.written)] {
            from.all.into_iter().for_each(|r| to.add(r));
        }
        self.everything |= more.everything || self.read.len() > Self::MOST || self.written.len() > Self::MOST;
        self
    }
}

#[cfg(test)]
mod tests {
    use super::{Ranges, Touched};

    fn sorted(of: &[(u64, u64)]) -> Ranges {
        let mut r = Ranges::new(true);
        of.iter().for_each(|&x| r.add(x));
        r
    }

    #[test]
    fn ranges_that_touch_or_meet_are_joined() {
        assert_eq!(sorted(&[(10, 20), (30, 40)]).all, [(10, 20), (30, 40)]);
        assert_eq!(sorted(&[(30, 40), (10, 20), (20, 30)]).all, [(10, 40)]);
        assert_eq!(sorted(&[(10, 20), (30, 40), (50, 60), (15, 55)]).all, [(10, 60)]);
        assert_eq!(sorted(&[(10, 60), (20, 30)]).all, [(10, 60)]);
        assert_eq!(sorted(&[(10, 20), (5, 5)]).all, [(10, 20)]);
    }

    #[test]
    fn neighbours_do_not_meet() {
        for mut r in [Ranges::new(true), Ranges::new(false)] {
            r.add((0x1000, 0x2000));
            assert!(!r.meet((0x2000, 0x3000)) && !r.meet((0, 0x1000)) && !r.meet((0x1800, 0x1800)));
            assert!(r.meet((0x1fff, 0x3000)) && r.meet((0, 0x1001)) && r.meet((0, u64::MAX)) && r.meet((0x1400, 0x1500)));
            r.clear();
            assert!(!r.meet((0, u64::MAX)));
        }
    }

    #[test]
    fn sorted_ranges_answer_as_the_list_does() {
        let mut seed = 0x2545_F491_4F6C_DD1Du64;
        let mut next = |n: u64| {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            seed % n
        };
        for _ in 0..200 {
            let (mut a, mut b) = (Ranges::new(true), Ranges::new(false));
            for _ in 0..60 {
                let at = next(400);
                let r = (at, at + next(12));
                assert_eq!(a.meet(r), b.meet(r), "{r:?} in {:?}", b.all);
                a.add(r);
                b.add(r);
                assert!(a.all.windows(2).all(|w| w[0].1 < w[1].0), "{:?}", a.all);
            }
        }
    }

    fn touched(read: &[(u64, u64)], written: &[(u64, u64)]) -> Touched {
        Touched { read: sorted(read), written: sorted(written), everything: false }
    }

    #[test]
    fn only_two_reads_of_the_same_bytes_are_no_hazard() {
        let a = touched(&[(0, 100)], &[(1000, 1100)]);
        assert!(a.apart(&touched(&[(50, 150)], &[(1100, 1200)])));
        assert!(!a.apart(&touched(&[], &[(1050, 1200)])), "write after write");
        assert!(!a.apart(&touched(&[(1000, 1001)], &[])), "read after write");
        assert!(!a.apart(&touched(&[], &[(99, 101)])), "write after read");
        let none = touched(&[], &[]);
        assert!(none.apart(&none));
        assert!(!Touched::everything().apart(&none) && !none.apart(&Touched::everything()));
    }

    #[test]
    fn calls_in_a_row_are_all_remembered() {
        let both = touched(&[(0, 10)], &[(100, 110)]).with(touched(&[(20, 30)], &[(200, 210)]));
        assert!(!both.apart(&touched(&[], &[(105, 106)])));
        assert!(!both.apart(&touched(&[], &[(205, 206)])));
        assert!(!both.apart(&touched(&[], &[(25, 26)])));
        assert!(both.apart(&touched(&[(0, 30)], &[(110, 200)])));
        let many: Vec<(u64, u64)> = (0..=Touched::MOST as u64).map(|i| (i * 10, i * 10 + 5)).collect();
        let many = touched(&[], &[]).with(touched(&[], &many));
        assert!(!many.apart(&touched(&[], &[(6, 7)])), "past the most kept, nothing is apart");
    }
}
