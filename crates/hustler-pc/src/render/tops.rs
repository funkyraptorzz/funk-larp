//! Which structures of instances rays may go through when a program finds them by the number of a view in the game's data ("Structures a light names" in
//! docs/PC_RENDER.md).
//!
//! The card may never come back from memory where there is no structure, or an old one whose parts have gone. Lists are recorded in another order than
//! they run in, and some frames before they do. So it is the card itself that marks a structure's slots, right behind the build: what runs before it
//! finds no mark and takes its rays for misses. The processor writes the same some frames later, when no list is left that could still be in between
//! ([`Tops::frame`]), and from then on the mark stays. It goes when the structure is given back, and when nobody built it again for some frames while
//! parts of structures went.
use std::collections::{HashMap, VecDeque};

/// Frames after which the card is through with a list ([`super::ends`] sees to it).
pub(super) const THROUGH: u64 = 4;

/// Entries of lists of ours that the card writes, by the frames whose lists do that. When the card is through with these, the processor looks at them.
#[derive(Default)]
pub(super) struct Later(VecDeque<(u64, u32)>);

impl Later {
    pub(super) fn push(&mut self, now: u64, entry: u32) {
        self.0.push_back((now, entry));
    }

    /// Those the card is through with, once.
    pub(super) fn due(&mut self, now: u64) -> Vec<u32> {
        let many = self.0.iter().take_while(|(since, _)| since + THROUGH <= now).count();
        self.0.drain(..many).map(|e| e.1).collect()
    }
}

/// Whether rays may go through what a slot shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Stands {
    No,
    /// From a place in the card's own work on: the card has marked it, or is about to.
    Card,
    Yes,
}

#[derive(Default)]
struct Top {
    /// In which frames its builds were recorded: the first since rays may not go through it, and the last (`None`: they may not).
    built: Option<[u64; 2]>,
    /// The slots whose records name its address, with their turns.
    slots: Vec<(u32, u32)>,
}

impl Top {
    fn stands(&self, now: u64) -> Stands {
        match self.built {
            None => Stands::No,
            Some([first, _]) if first + THROUGH <= now => Stands::Yes,
            Some(_) => Stands::Card,
        }
    }
}

/// See the module. A slot's turn says which of the views written there one means; `turns` has the one that is there now.
#[derive(Default)]
pub(super) struct Tops {
    /// By their addresses: those that are built or shown.
    all: HashMap<u64, Top>,
    /// Slots the card marks in a list of that frame.
    marked: Later,
}

impl Tops {
    /// `slot` shows the structure at `address` from now on.
    pub(super) fn shown(&mut self, address: u64, slot: u32, turn: u32, now: u64, turns: impl Fn(u32) -> u32) -> Stands {
        let top = self.all.entry(address).or_default();
        if top.slots.len() >= 16 {
            top.slots.retain(|&(slot, turn)| turns(slot) == turn);
        }
        top.slots.push((slot, turn));
        let stands = top.stands(now);
        if stands == Stands::Card {
            // (Its build is recorded already, without this slot.)
            self.marked.push(now, slot);
        }
        stands
    }

    /// A build of the structure of instances at `address` is recorded. The slots the card has to mark behind it (none, once they are marked for good).
    pub(super) fn built(&mut self, address: u64, now: u64, turns: impl Fn(u32) -> u32) -> Vec<u32> {
        let top = self.all.entry(address).or_default();
        let first = top.built.map_or(now, |[first, _]| first);
        top.built = Some([first, now]);
        if top.stands(now) == Stands::Yes {
            return Vec::new();
        }
        top.slots.retain(|&(slot, turn)| turns(slot) == turn);
        let slots: Vec<u32> = top.slots.iter().map(|s| s.0).collect();
        slots.iter().for_each(|&slot| self.marked.push(now, slot));
        slots
    }

    /// What was built at `address` is gone, or something else is built there. The slots that lose their mark. (Most of what is built and goes is of
    /// triangles, and none of these are known here.)
    pub(super) fn gone(&mut self, address: u64) -> Vec<u32> {
        let Some(top) = self.all.get_mut(&address).filter(|top| top.built.is_some()) else { return Vec::new() };
        top.built = None;
        let slots: Vec<u32> = top.slots.iter().map(|s| s.0).collect();
        if slots.is_empty() {
            self.all.remove(&address);
        }
        slots
    }

    /// A frame has begun; `left`: the last one in which memory of some structure was given back or built over, if there was any. The slots whose marks have to be looked at
    /// ([`Self::stands`]): the card has marked them, and is through with it, or their structure is older than what went; and how many of these structures
    /// there are.
    pub(super) fn frame(&mut self, now: u64, left: Option<u64>) -> (Vec<u32>, u64) {
        let (mut slots, mut old) = (Vec::new(), 0);
        for top in self.all.values_mut() {
            // (One frame's difference: the two numbers are not counted on in the same moment.)
            if top.built.is_some_and(|[_, last]| last + THROUGH <= now && left.is_some_and(|left| left + 1 >= last)) {
                top.built = None;
                slots.extend(top.slots.iter().map(|s| s.0));
                old += 1;
            }
        }
        slots.extend(self.marked.due(now));
        slots.sort_unstable();
        slots.dedup();
        (slots, old)
    }

    /// How the structure stands that `slot` shows in this turn (`None`: it shows something else).
    pub(super) fn stands(&self, slot: u32, turn: u32, now: u64) -> Option<Stands> {
        self.all.values().find(|top| top.slots.contains(&(slot, turn))).map(|top| top.stands(now))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const AT: u64 = 0x1000;

    #[test]
    fn the_card_marks_a_structure_first_and_the_processor_when_no_list_is_in_between() {
        let mut t = Tops::default();
        let same = |_| 1;
        assert_eq!(t.shown(AT, 7, 1, 10, same), Stands::No);
        assert_eq!(t.built(AT, 10, same), [7], "the card marks it behind the build");
        assert_eq!(t.stands(7, 1, 10), Some(Stands::Card));
        // It is built in every frame, and shown in another slot meanwhile.
        assert_eq!((t.frame(11, Some(11)), t.built(AT, 11, same)), ((vec![], 0), vec![7]));
        assert_eq!(t.shown(AT, 9, 1, 11, same), Stands::Card);
        for now in 12..10 + THROUGH {
            assert_eq!((t.frame(now, Some(now)), t.built(AT, now, same)), ((vec![], 0), vec![7, 9]));
        }
        let now = 10 + THROUGH;
        assert_eq!(t.frame(now, Some(now)), (vec![7], 0));
        assert_eq!(t.stands(7, 1, now), Some(Stands::Yes));
        assert_eq!(t.built(AT, now, same), [0u32; 0], "nothing is left to do for it");
        assert_eq!(t.frame(now + 1, Some(now)), (vec![7, 9], 0));
        assert_eq!(t.shown(AT, 11, 1, now + 1, same), Stands::Yes);
        assert_eq!((t.stands(7, 2, now), t.stands(8, 1, now)), (None, None), "other views");
    }

    #[test]
    fn a_structure_nobody_builds_any_more_goes_with_what_it_is_made_of() {
        let mut t = Tops::default();
        let same = |_| 1;
        t.shown(AT, 7, 1, 0, same);
        for now in 0..20 {
            t.frame(now, Some(3));
            t.built(AT, now, same);
        }
        // Nothing went since the last build: rays find what they found.
        for now in 20..40 {
            assert_eq!(t.frame(now, Some(17)), (vec![], 0));
        }
        assert_eq!(t.stands(7, 1, 40), Some(Stands::Yes));
        // Something went.
        assert_eq!(t.frame(40, Some(39)), (vec![7], 1));
        assert_eq!(t.stands(7, 1, 40), Some(Stands::No));
        assert_eq!(t.frame(41, Some(41)), (vec![], 0));
        // It is built once more: the card marks it anew.
        assert_eq!((t.built(AT, 50, same), t.stands(7, 1, 50)), (vec![7], Some(Stands::Card)));
        // Lists of the last frames may still go through it when something goes, as they do where every second or third frame builds it.
        for now in 51..50 + THROUGH {
            assert_eq!(t.frame(now, Some(now)), (vec![], 0));
        }
        assert_eq!(t.built(AT, 53, same), [7]);
        assert_eq!(t.frame(54, Some(54)), (vec![7], 0));
        assert_eq!(t.stands(7, 1, 54), Some(Stands::Yes));
    }

    #[test]
    fn what_is_given_back_loses_its_mark_even_if_the_card_writes_it_later() {
        let mut t = Tops::default();
        let same = |_| 1;
        assert_eq!(t.gone(AT), [0u32; 0], "one of triangles");
        t.shown(AT, 7, 1, 5, same);
        assert_eq!(t.gone(AT), [0u32; 0], "never built");
        t.built(AT, 5, same);
        assert_eq!(t.gone(AT), [7]);
        assert_eq!(t.stands(7, 1, 5), Some(Stands::No));
        // (The list with the build may run only now.)
        assert_eq!(t.frame(5 + THROUGH, Some(5)), (vec![7], 0));
        assert_eq!(t.stands(7, 1, 9), Some(Stands::No));
        // A slot that shows something else by then is looked at too, and one of nobody's is forgotten.
        t.built(AT, 10, same);
        assert_eq!(t.built(AT, 11, |_| 2), [0u32; 0]);
        assert_eq!(t.gone(AT), [0u32; 0]);
        assert_eq!(t.frame(14, Some(14)), (vec![7], 0));
        assert_eq!((t.stands(7, 2, 14), t.all.len()), (None, 0));
    }
}
