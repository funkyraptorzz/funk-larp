//! The game's names for the weathers.
//!
//! The game takes a weather by more than one name. "drizzle" is another name for its type `am_drizzle`, and
//! likewise for the other plain names: its lookup (0x1CD5210 on 1.0.2.1) goes through a list of such names
//! before the type table. From then on it goes by the type, so what it reports back is `am_drizzle`. The mod
//! names a weather by [`crate::brain::Kind::hash`], a plain name for most. Compared as it is, the game's
//! answer would look like somebody else's weather, so it is put back into the mod's names here first.

use crate::fade::Sky;

#[derive(Clone, Debug, Default)]
pub struct Names {
    /// The mod's name for each weather it uses, and the game's type for it.
    types: Vec<(u32, u32)>,
    /// The two the mod gave the game last.
    given: (u32, u32),
}

impl Names {
    /// The weather the mod calls `ours` is the game's type `theirs`.
    pub fn learn(&mut self, ours: u32, theirs: u32) {
        self.types.push((ours, theirs));
    }

    /// The mod has just set the game's weather between these two (its names; the same for one alone).
    pub fn give(&mut self, from: u32, to: u32) {
        self.given = (from, to);
    }

    /// The game's type for the mod's name (itself, where it isn't one).
    pub fn theirs(&self, ours: u32) -> u32 {
        self.types.iter().find(|t| t.0 == ours).map_or(ours, |t| t.1)
    }

    /// What the game reports, in the mod's names. Two of them can be the same type to the game: then
    /// it is the one given last.
    pub fn ours(&self, (from, to, blend): Sky) -> Sky {
        let (a, b) = self.given;
        if (self.theirs(a), self.theirs(b)) == (from, to) {
            return (a, b, blend);
        }
        (self.one(from), self.one(to), blend)
    }

    fn one(&self, theirs: u32) -> u32 {
        let given = [self.given.0, self.given.1].into_iter().find(|&w| self.theirs(w) == theirs);
        given.or_else(|| self.types.iter().find(|t| t.1 == theirs).map(|t| t.0)).unwrap_or(theirs)
    }

    /// The weathers that are another type to the game than the mod's name for them.
    pub fn others(&self) -> impl Iterator<Item = (u32, u32)> {
        self.types.iter().copied().filter(|(ours, theirs)| ours != theirs)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::brain::joaat;

    /// As in the game, but for the last two: one type under two names.
    fn names() -> Names {
        let mut n = Names::default();
        for (ours, theirs) in [("drizzle", "am_drizzle"), ("clouds", "am_clouds"), ("am_clouds_su", "am_clouds_su"), ("overcast", "am_overcast"), ("overcastdark", "am_overcast")] {
            n.learn(joaat(ours), joaat(theirs));
        }
        n
    }

    #[test]
    fn a_change_to_a_plain_name_is_known_again() {
        // As it was in the game: a fade from am_scattered_clouds_su to drizzle.
        let [from, to] = ["am_scattered_clouds_su", "drizzle"].map(joaat);
        let mut n = names();
        n.give(from, to);
        assert_eq!(n.ours((from, joaat("am_drizzle"), 0.2)), (from, to, 0.2));
        assert_eq!((n.theirs(from), n.theirs(to)), (from, joaat("am_drizzle")));
    }

    #[test]
    fn the_games_own_weather_gets_the_mods_name_too() {
        let n = names();
        assert_eq!(n.ours((joaat("am_clouds"), joaat("am_clouds_su"), 0.0)), (joaat("clouds"), joaat("am_clouds_su"), 0.0));
        // One the mod has no name for, and a state that can't be read.
        assert_eq!(n.ours((0x1234, joaat("am_drizzle"), 0.5)), (0x1234, joaat("drizzle"), 0.5));
        assert_eq!(n.ours((0, 0, 0.0)), (0, 0, 0.0));
        assert_eq!(n.others().count(), 4);
    }

    #[test]
    fn of_two_names_for_one_type_it_is_the_one_given() {
        let [plain, dark, am] = ["overcast", "overcastdark", "am_overcast"].map(joaat);
        let mut n = names();
        assert_eq!(n.ours((am, am, 0.0)), (plain, plain, 0.0));
        n.give(dark, dark);
        assert_eq!(n.ours((am, am, 0.0)), (dark, dark, 0.0));
        n.give(plain, dark);
        assert_eq!(n.ours((am, am, 0.7)), (plain, dark, 0.7));
        // The mod gave clouds to dark overcast, and something else has set another start.
        n.give(joaat("clouds"), dark);
        assert_eq!(n.ours((joaat("am_drizzle"), am, 0.3)), (joaat("drizzle"), dark, 0.3));
    }
}
