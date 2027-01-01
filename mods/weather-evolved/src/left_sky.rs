//! The sky a mission leaves.
//!
//! A mission's weather can go in one go as it ends: the game drops what the mission had laid over the
//! weather, or what it held, and shows its own schedule's from one frame to the next. That is no change
//! of the mod's, which begins its own one from there minutes later, but the sky has jumped by then. So
//! this watches the sky while a mission has the weather. Where it jumps to nobody's weather, the sky of
//! the frame before is put back at once and kept as it is, a state of the game's that is given again
//! every tick ([`crate::fade`]), until the engine takes over with a change from it.
//!
//! Whether a mission is over can't be known at that moment. So it is done only where nothing else can
//! be meant: with the mission flag off, in plain sight, after a weather of the mission's own, and with
//! nothing that holds, lays over or sets a weather instead. As soon as something does, that one has it.
//!
//! A script can also let go of its weather slowly: the game then begins a change of its own to its schedule, over the
//! seconds that the script gave. That one the game marks ([`crate::game::WEATHER_LET_GO`]), so it can't be taken for
//! one that somebody wants. It is stopped as it begins, and the sky there is by then is kept in the same way.

use crate::fade::{NOT_DONE, Sky, share_of, shown};

/// The sky jumped when so much of it is another weather from one look to the next.
const JUMP: f32 = 0.25;
/// Two looks further apart than this (real ms) don't tell a jump.
const ONE_LOOK_MS: u64 = 1_000;
/// A script lets go of a weather step by step, over some frames: what it leaves is known by then (real ms).
/// (Put back any later, the other sky in between is seen as a flash.)
const LETS_GO_MS: u64 = 250;
/// A change that has come no further than this isn't seen yet.
const NOTHING_YET: f32 = 0.01;
/// So often is a sky put back after one mission. Something that takes it off again and again wants it so.
const MOST_PICKED: u32 = 5;

/// What the game's weather is at a look.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Seen {
    pub now_ms: u64,
    /// The state: from, to, how far.
    pub sky: Sky,
    /// The type laid over it, and its weight.
    pub over: Option<(u32, f32)>,
    /// That is the game's own way back to its schedule, from a weather that a script has let go of.
    pub back: bool,
    /// Something holds a weather, and it is somebody else's (not one that the mod has let go of just now).
    pub held: bool,
    pub theirs: bool,
    /// A script steps the state.
    pub stepped: bool,
    /// How far the game's schedule is moved: a script that sets a weather without holding it moves it there.
    pub moved: Option<(i32, f32)>,
    /// Nothing hides the sky.
    pub light: bool,
}

impl Seen {
    /// What the sky shows, as far as the state alone can: the weather it is mostly on, and the one laid over it.
    fn shows(&self) -> Sky {
        match self.over.filter(|o| o.1 > 0.0) {
            None => (self.sky.0, self.sky.1, self.sky.2.min(NOT_DONE)),
            Some((over, weight)) => (shown(self.sky), over, weight.min(NOT_DONE)),
        }
    }

    /// The same with that way back stopped: without the type laid over it, as long as that is the smaller part.
    fn stopped(&self) -> Sky {
        let laid_over = self.over.map_or(0.0, |o| o.1);
        let (least, state) = (self.sky.2.min(1.0 - self.sky.2), (self.sky.0, self.sky.1, self.sky.2.min(NOT_DONE)));
        if laid_over <= least * (1.0 - laid_over) || laid_over < NOTHING_YET { state } else { self.shows() }
    }

    fn share(&self, w: u32) -> f32 {
        let (over, weight) = self.over.unwrap_or((0, 0.0));
        share_of(self.sky, w) * (1.0 - weight) + if over == w { weight } else { 0.0 }
    }

    /// How much of the sky is another one than at `before` (0 to 1).
    fn jump_from(&self, before: &Seen) -> f32 {
        let mut weathers = [before.sky.0, before.sky.1, before.over.map_or(0, |o| o.0)];
        weathers.sort_unstable();
        let kept: f32 = (0..3).filter(|&i| i == 0 || weathers[i] != weathers[i - 1]).map(|i| before.share(weathers[i]).min(self.share(weathers[i]))).sum();
        1.0 - kept
    }
}

/// Who has the weather, as far as it matters here.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Phase {
    /// The mod, or the game with no mission before.
    Ours,
    /// A mission, by the game's flag.
    Mission,
    /// Maybe a mission, or one that is over: the mod waits.
    Maybe,
}

/// What there is to do about it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Do {
    Nothing,
    /// Put this one back: the sky has just jumped away from it.
    PickUp(Sky),
    /// Stop the game's way back to its schedule, and keep this one: the sky there is.
    Stop(Sky),
    /// Give the one that is kept again.
    Keep(Sky),
    /// It is given up: something else has the weather. If the game still steps it, it has to be ended.
    LetGo,
}

#[derive(Clone, Debug, Default)]
pub struct LeftSky {
    /// The last look in plain sight, and whether the screen has been dark since.
    last: Option<Seen>,
    dark: bool,
    /// The mission has had a weather of its own, and that sky isn't there any more.
    theirs: bool,
    lost: bool,
    /// The sky before it jumped, for as long as it may still be put back.
    before: Option<Seen>,
    /// The type that came to lie over it as it jumped: one that the game itself lays there for a while.
    filler: Option<u32>,
    /// How far the schedule was moved at the last look, dark or not, and when a script last moved it.
    moved: Option<Option<(i32, f32)>>,
    set_ms: Option<u64>,
    /// The one that is kept, and since when.
    kept: Option<(Sky, u64)>,
    /// The game has shown it as given since it was last put back.
    taken: bool,
    picked: u32,
}

impl LeftSky {
    /// The sky that is kept, and since when (real ms).
    pub fn kept(&self) -> Option<(Sky, u64)> {
        self.kept
    }

    /// The game's way back couldn't be stopped: it isn't tried again after this mission.
    pub fn not_stopped(&mut self) {
        (self.kept, self.picked) = (None, MOST_PICKED);
    }

    /// Whether the sky is still the one the mission had, kept or by itself.
    pub fn is_theirs(&self) -> bool {
        self.theirs && !self.lost
    }

    /// Whether the sky has just jumped, and may still be put back.
    pub fn has_jumped(&self) -> bool {
        self.before.is_some()
    }

    /// Whether the weather there is now was set by a script without holding it, about when the sky was last as
    /// at `before`: the schedule is moved to where it has that weather. (To where it has the one there was: only
    /// what lay over that is gone.)
    fn was_set_after(&self, before: &Seen, now: &Seen) -> bool {
        let moved = self.set_ms.is_some_and(|ms| ms + ONE_LOOK_MS >= before.now_ms);
        now.moved.is_none() || moved && shown(now.sky) != shown(before.sky)
    }

    /// A look at the game. `settable`: whether the state can be set to this weather.
    pub fn look(&mut self, now: Seen, phase: Phase, settable: impl Fn(u32) -> bool) -> Do {
        if phase == Phase::Ours {
            return if std::mem::take(self).kept.is_some() { Do::LetGo } else { Do::Nothing };
        }
        // The script may have run just before this look: the schedule is moved then, but the state goes there only
        // as the game next works on the weather.
        let just_set = self.moved.replace(now.moved).is_some_and(|was| was != now.moved) && now.moved != Some((0, 0.0));
        if just_set {
            self.set_ms = Some(now.now_ms);
        }
        let on_kept = self.kept.is_some_and(|(k, _)| (k.0, k.1) == (now.sky.0, now.sky.1));
        let nobodys = !now.held && now.over.is_none() && (!now.stepped || on_kept);
        if now.light {
            let dark = std::mem::take(&mut self.dark);
            if let Some(last) = self.last.replace(now).filter(|last| self.theirs && now.jump_from(last) >= JUMP) {
                if !dark && now.now_ms.saturating_sub(last.now_ms) <= ONE_LOOK_MS {
                    self.before.get_or_insert(last);
                }
                self.lost = true;
                self.filler = now.over.filter(|o| last.over.is_none_or(|l| l.0 != o.0)).map(|o| o.0);
            }
        } else {
            (self.dark, self.before) = (true, None);
        }
        // (What the game itself lays over it on its way back isn't the mission's.)
        let over = now.over.filter(|_| !now.back).map(|o| o.0);
        self.filler = self.filler.filter(|&f| over == Some(f));
        if now.theirs || over.is_some() && self.filler.is_none() {
            (self.theirs, self.lost) = (true, false);
        }
        if now.back && now.light && self.theirs && !self.lost && phase == Phase::Maybe && self.picked < MOST_PICKED {
            let sky = now.stopped();
            if settable(sky.0) && settable(sky.1) {
                self.before = None;
                self.picked += 1;
                (self.last, self.kept, self.taken) = (Some(Seen { sky, over: None, ..now }), Some((sky, now.now_ms)), false);
                return Do::Stop(sky);
            }
        }
        self.before = self.before.filter(|before| now.now_ms.saturating_sub(before.now_ms) <= LETS_GO_MS);
        if let Some(before) = self.before.filter(|before| nobodys && !just_set && !self.was_set_after(before, &now)) {
            let sky = before.shows();
            if phase == Phase::Maybe && self.picked < MOST_PICKED && settable(sky.0) && settable(sky.1) {
                (self.before, self.lost) = (None, false);
                self.picked += 1;
                (self.last, self.kept, self.taken) = (Some(Seen { sky, ..now }), Some((sky, now.now_ms)), false);
                return Do::PickUp(sky);
            }
        }
        // A script has ended it, before the game went anywhere else.
        if on_kept && self.taken && !now.stepped {
            (self.picked, self.taken) = (self.picked + 1, false);
        }
        self.taken |= now.stepped;
        match self.kept {
            None => Do::Nothing,
            // (One laid over it comes and goes by itself.)
            Some((sky, _)) if on_kept && !now.held && !just_set && self.picked <= MOST_PICKED => Do::Keep(sky),
            Some(_) => {
                self.kept = None;
                Do::LetGo
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const CLEAR: u32 = 1;
    const HAZE: u32 = 2;
    const RAIN: u32 = 3;

    /// A mission's weather, held.
    fn held(now_ms: u64, w: u32) -> Seen {
        Seen { now_ms, sky: (w, w, 0.0), over: None, back: false, held: true, theirs: true, stepped: false, moved: Some((0, 0.0)), light: true }
    }

    fn nobodys(now_ms: u64, w: u32) -> Seen {
        Seen { held: false, theirs: false, ..held(now_ms, w) }
    }

    /// One that a mission has had `CLEAR` in, up to 1,000 ms.
    fn in_a_mission() -> LeftSky {
        let mut s = LeftSky::default();
        for i in 0..=10 {
            assert_eq!(s.look(held(i * 100, CLEAR), Phase::Maybe, |_| true), Do::Nothing);
        }
        assert!(s.is_theirs());
        s
    }

    #[test]
    fn a_sky_the_game_drops_is_put_back_at_once_and_kept() {
        let mut s = in_a_mission();
        let clear = (CLEAR, CLEAR, 0.0);
        assert_eq!(s.look(nobodys(1_030, HAZE), Phase::Maybe, |_| true), Do::PickUp(clear));
        // The game is on it: given again, also behind a dark screen, until the mod goes on from it.
        for i in 0..100 {
            let now = Seen { stepped: true, light: i % 10 > 3, ..nobodys(1_060 + i * 30, CLEAR) };
            assert_eq!(s.look(now, Phase::Maybe, |_| true), Do::Keep(clear));
            assert!(s.is_theirs() && s.kept() == Some((clear, 1_030)));
        }
        assert_eq!(s.look(nobodys(5_000, CLEAR), Phase::Ours, |_| true), Do::LetGo);
        assert_eq!(s.look(nobodys(5_030, CLEAR), Phase::Ours, |_| true), Do::Nothing);
    }

    #[test]
    fn so_is_one_laid_over_the_weather() {
        // Clear lies over the haze that the mission holds, and both are let go of at once. The schedule moves to
        // where it has that haze.
        let mut s = LeftSky::default();
        let laid = |ms, weight| Seen { over: Some((CLEAR, weight)), ..held(ms, HAZE) };
        for i in 0..=10 {
            assert_eq!(s.look(laid(i * 30, i as f32 / 10.0), Phase::Maybe, |_| true), Do::Nothing);
        }
        let dropped = Seen { moved: Some((3, 7.5)), ..nobodys(330, HAZE) };
        // (It could be moved to a weather that is only about to come: the next look tells.)
        assert_eq!(s.look(dropped, Phase::Maybe, |_| true), Do::Nothing);
        assert_eq!(s.look(Seen { now_ms: 360, ..dropped }, Phase::Maybe, |_| true), Do::PickUp((HAZE, CLEAR, NOT_DONE)));
        // One that was only half there comes back as that much.
        let mut s = LeftSky::default();
        s.look(laid(0, 0.6), Phase::Maybe, |_| true);
        assert_eq!(s.look(nobodys(30, HAZE), Phase::Maybe, |_| true), Do::PickUp((HAZE, CLEAR, 0.6)));
        // Let go of one after the other, over some frames.
        let mut s = LeftSky::default();
        s.look(laid(0, 0.9), Phase::Maybe, |_| true);
        assert_eq!(s.look(held(30, HAZE), Phase::Maybe, |_| true), Do::Nothing);
        assert!(s.has_jumped());
        assert_eq!(s.look(nobodys(200, HAZE), Phase::Maybe, |_| true), Do::PickUp((HAZE, CLEAR, 0.9)));
        let mut s = LeftSky::default();
        s.look(laid(0, 0.9), Phase::Maybe, |_| true);
        s.look(held(30, HAZE), Phase::Maybe, |_| true);
        assert_eq!(s.look(nobodys(500, HAZE), Phase::Maybe, |_| true), Do::Nothing);
    }

    #[test]
    fn a_weather_set_without_a_hold_has_the_sky_also_before_it_shows() {
        // The script runs before the look: the hold is gone and the schedule moved, and the rain comes a frame later.
        let set = |ms, w| Seen { moved: Some((2, 5.0)), ..nobodys(ms, w) };
        let mut held_one = in_a_mission();
        let mut laid_over = LeftSky::default();
        for i in 0..=10 {
            laid_over.look(Seen { over: Some((CLEAR, 0.9)), ..held(i * 100, HAZE) }, Phase::Maybe, |_| true);
        }
        let mut kept = in_a_mission();
        assert!(matches!(kept.look(nobodys(1_010, HAZE), Phase::Maybe, |_| true), Do::PickUp(_)));
        assert!(matches!(kept.look(Seen { stepped: true, ..nobodys(1_020, CLEAR) }, Phase::Maybe, |_| true), Do::Keep(_)));
        for (s, was, first) in [(&mut held_one, CLEAR, Do::Nothing), (&mut laid_over, HAZE, Do::Nothing), (&mut kept, CLEAR, Do::LetGo)] {
            assert_eq!(s.look(set(1_030, was), Phase::Maybe, |_| true), first);
            for i in 0..50 {
                assert_eq!(s.look(set(1_060 + i * 30, RAIN), Phase::Maybe, |_| true), Do::Nothing);
            }
        }
    }

    /// The game's way back to its schedule from the clear sky it still holds, so far along.
    fn going_back(now_ms: u64, weight: f32) -> Seen {
        Seen { over: Some((HAZE, weight)), back: true, ..held(now_ms, CLEAR) }
    }

    #[test]
    fn a_sky_that_is_let_go_of_slowly_is_kept_as_it_begins_to_go() {
        let mut s = in_a_mission();
        // Once more clear over 3 s, marked to go back then.
        for i in 0..3 {
            let last = Seen { over: Some((CLEAR, i as f32 / 3.0)), ..held(2_000 + i * 1_000, CLEAR) };
            assert_eq!(s.look(last, Phase::Maybe, |_| true), Do::Nothing);
        }
        let clear = (CLEAR, CLEAR, 0.0);
        assert_eq!(s.look(going_back(5_030, 0.0), Phase::Maybe, |_| true), Do::Stop(clear));
        for i in 0..100 {
            let now = Seen { stepped: true, ..nobodys(5_060 + i * 30, CLEAR) };
            assert_eq!(s.look(now, Phase::Maybe, |_| true), Do::Keep(clear));
            assert!(s.is_theirs() && s.kept() == Some((clear, 5_030)));
        }
        // The next weather of the mission has the sky, as ever.
        assert_eq!(s.look(held(9_000, RAIN), Phase::Maybe, |_| true), Do::LetGo);
        assert_eq!((s.look(held(9_030, RAIN), Phase::Maybe, |_| true), s.kept(), s.is_theirs()), (Do::Nothing, None, true));
    }

    #[test]
    fn it_goes_back_while_the_mission_runs_or_nobody_sees_it() {
        // The flag is on, or the screen dark: stopped where it is by the time that is over.
        for (phase, light) in [(Phase::Mission, true), (Phase::Maybe, false)] {
            let mut s = in_a_mission();
            for i in 0..=20 {
                let now = Seen { light, ..going_back(1_030 + i * 1_000, i as f32 / 100.0) };
                assert_eq!(s.look(now, phase, |_| true), Do::Nothing);
            }
            assert_eq!(s.look(going_back(22_000, 0.21), Phase::Maybe, |_| true), Do::Stop((CLEAR, HAZE, 0.21)));
        }
        // Out of a mix, all of that stays as long as nothing is seen of what comes.
        let mix = |weight| Seen { sky: (CLEAR, RAIN, 0.4), ..going_back(1_030, weight) };
        assert_eq!([0.0, 0.2, 0.6].map(|w| mix(w).stopped()), [(CLEAR, RAIN, 0.4), (CLEAR, RAIN, 0.4), (CLEAR, HAZE, 0.6)]);
        // One that was never the mission's goes its way, and one the state can't be set to.
        assert_eq!(LeftSky::default().look(Seen { theirs: false, ..going_back(0, 0.0) }, Phase::Maybe, |_| true), Do::Nothing);
        assert_eq!(in_a_mission().look(going_back(1_030, 0.0), Phase::Maybe, |w| w != CLEAR), Do::Nothing);
        // Nor is it tried for ever, or again where it can't be done.
        let (mut s, mut stopped) = (in_a_mission(), 0);
        for i in 0..20 {
            stopped += matches!(s.look(going_back(1_030 + i * 30, 0.0), Phase::Maybe, |_| true), Do::Stop(_)) as u32;
        }
        assert_eq!(stopped, MOST_PICKED);
        let mut s = in_a_mission();
        assert!(matches!(s.look(going_back(1_030, 0.0), Phase::Maybe, |_| true), Do::Stop(_)));
        s.not_stopped();
        assert_eq!((s.look(going_back(1_060, 0.0), Phase::Maybe, |_| true), s.kept()), (Do::Nothing, None));
    }

    #[test]
    fn a_type_the_game_lays_over_as_the_sky_jumps_is_not_the_missions() {
        // The haze that clear lay over isn't in the game's cycle: it lays any other type over it for 20 s.
        let mut s = LeftSky::default();
        s.look(Seen { over: Some((CLEAR, 0.9)), ..held(0, HAZE) }, Phase::Maybe, |_| true);
        assert!(s.is_theirs());
        for i in 0..100 {
            let filler = Seen { over: Some((RAIN, i as f32 / 100.0)), ..nobodys(30 + i * 200, HAZE) };
            assert_eq!(s.look(filler, Phase::Maybe, |_| true), Do::Nothing);
            assert!(!s.is_theirs());
        }
        // The next one that the mission holds is.
        s.look(held(30_000, RAIN), Phase::Maybe, |_| true);
        assert!(s.is_theirs());
    }

    #[test]
    fn a_weather_that_is_meant_stays() {
        let meant = [
            // The mission's next one: held, laid over, stepped, or set and let go of.
            (held(1_030, RAIN), Phase::Maybe),
            (Seen { over: Some((RAIN, 0.9)), ..nobodys(1_030, CLEAR) }, Phase::Maybe),
            (Seen { stepped: true, ..nobodys(1_030, RAIN) }, Phase::Maybe),
            (Seen { moved: Some((2, 5.0)), ..nobodys(1_030, RAIN) }, Phase::Maybe),
            (Seen { moved: None, ..nobodys(1_030, RAIN) }, Phase::Maybe),
            // The mission still runs, by its flag.
            (nobodys(1_030, RAIN), Phase::Mission),
            // It changed behind a dark screen, or while nobody looked.
            (Seen { light: false, ..nobodys(1_030, RAIN) }, Phase::Maybe),
            (nobodys(9_000, RAIN), Phase::Maybe),
        ];
        for (now, phase) in meant {
            let mut s = in_a_mission();
            for ms in [0, 30, 60, 5_000] {
                let light = now.light || ms > 0;
                assert_eq!(s.look(Seen { now_ms: now.now_ms + ms, light, ..now }, phase, |_| true), Do::Nothing, "{now:?}");
            }
            assert_eq!(s.is_theirs(), now.held, "{now:?}");
        }
        // Nor does one come back that the state can't be set to, or one that was never the mission's.
        assert_eq!(in_a_mission().look(nobodys(1_030, HAZE), Phase::Maybe, |w| w != CLEAR), Do::Nothing);
        let mut s = LeftSky::default();
        s.look(nobodys(0, CLEAR), Phase::Maybe, |_| true);
        assert_eq!(s.look(nobodys(30, HAZE), Phase::Maybe, |_| true), Do::Nothing);
        assert!(!s.is_theirs());
        // The game's own slow changes are no jump, and the sky is still the one the mission left.
        let mut s = in_a_mission();
        for i in 0..=100 {
            let now = Seen { sky: (CLEAR, HAZE, i as f32 / 100.0), ..nobodys(1_030 + i * 30, CLEAR) };
            assert_eq!(s.look(now, Phase::Maybe, |_| true), Do::Nothing);
        }
        assert!(s.is_theirs());
    }

    #[test]
    fn what_comes_after_has_the_weather() {
        let kept = |ms| Seen { stepped: true, ..nobodys(ms, CLEAR) };
        let pick = || {
            let mut s = in_a_mission();
            assert!(matches!(s.look(nobodys(1_030, HAZE), Phase::Maybe, |_| true), Do::PickUp(_)));
            assert!(matches!(s.look(kept(1_060), Phase::Maybe, |_| true), Do::Keep(_)));
            s
        };
        // A weather held now, or only held.
        for next in [held(1_090, RAIN), Seen { held: true, theirs: true, ..kept(1_090) }] {
            let mut s = pick();
            assert_eq!(s.look(next, Phase::Maybe, |_| true), Do::LetGo);
            assert_eq!((s.look(Seen { now_ms: 1_120, ..next }, Phase::Maybe, |_| true), s.kept()), (Do::Nothing, None));
        }
        // One laid over it: kept below that until it has the sky.
        let mut s = pick();
        for i in 1..10 {
            let laid = Seen { over: Some((RAIN, i as f32 / 10.0)), ..kept(1_060 + i * 30) };
            assert!(matches!(s.look(laid, Phase::Maybe, |_| true), Do::Keep(_)));
        }
        assert_eq!(s.look(held(1_400, RAIN), Phase::Maybe, |_| true), Do::LetGo);
        // Taken off again and again, it is meant to go.
        let (mut s, mut again) = (pick(), 0);
        for i in 0..20 {
            again += matches!(s.look(nobodys(2_000 + i * 60, HAZE), Phase::Maybe, |_| true), Do::PickUp(_)) as u32;
            s.look(kept(2_030 + i * 60), Phase::Maybe, |_| true);
        }
        assert_eq!(again, MOST_PICKED - 1);
        assert!(!s.is_theirs());
        // Also where the script does it just before the look, and the game is still on it.
        let (mut s, mut again) = (pick(), 0);
        for i in 0..20 {
            again += matches!(s.look(nobodys(2_000 + i * 60, CLEAR), Phase::Maybe, |_| true), Do::Keep(_)) as u32;
            s.look(kept(2_030 + i * 60), Phase::Maybe, |_| true);
        }
        assert_eq!((again, s.kept()), (MOST_PICKED - 1, None));
    }
}
