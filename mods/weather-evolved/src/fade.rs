//! One change of the weather, a step each tick, and a mix of two weathers kept up the same way.
//!
//! The game keeps its weather as "from this type, to that one, so far on the way", and everything the
//! weather drives reads that. The game's own cycle moves it, and so does `SET_CURR_WEATHER_STATE`,
//! which the mod steps with. A timed change by `SET_WEATHER_TYPE` (blend and seconds) is another
//! thing: a type laid over that state with a weight of its own. About half of what reads the weather
//! knows of it, the rest stays on the old weather until the new one is held, and then jumps.
//!
//! Holding a weather that the state isn't wholly on yet (from and to) also takes an extra step in
//! the game that holding one it is on doesn't. So a change ends with the state on the new weather,
//! and that is held.
//!
//! A mix is that state left part of the way: the game has no hold for it, so it is given again every
//! tick, with its share moving slowly ([`Kept`]). The state has room for two weathers only. So a
//! change from a mix to another weather first goes to one end of the mix, and one into a mix first
//! comes to one of its two weathers ([`Route`]).
//!
//! This is the arithmetic of it and a record of how the game took it, for the log; the commands are
//! in [`crate::runtime`].

/// The game's weather: from, to, how far (0 to 1).
pub type Sky = (u32, u32, f32);

/// This close to an end of a change (0 or 1), the sky is at it.
const AT_AN_END: f32 = 0.005;
/// The game shows a step as given when it is this close: its own clock moves it on by a hair.
const FOLLOWED: f32 = 0.02;
/// The furthest a step goes: at 1 the game takes the change as done and goes its own way.
pub const NOT_DONE: f32 = 0.999;

/// The weather mostly shown.
pub fn shown((from, to, blend): Sky) -> u32 {
    if blend < 0.5 { from } else { to }
}

/// How much of a sky is weather `w` (0 to 1).
pub fn share_of((from, to, blend): Sky, w: u32) -> f32 {
    (if from == w { 1.0 - blend } else { 0.0 }) + if to == w { blend } else { 0.0 }
}

/// Where a change ends: on a weather, or on a mix of it with another one, which has this share.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Goal {
    pub main: u32,
    pub with: Option<(u32, f32)>,
}

/// A part of a change with the same two weathers all along: from this far between them to that far.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Leg {
    a: u32,
    b: u32,
    start: f32,
    end: f32,
}

impl Leg {
    fn len(&self) -> f32 {
        (self.end - self.start).abs()
    }
}

/// The way of a change: from the sky there is to the end of what that is in the middle of, to the new
/// weather, and on to its share of a mix. All of it at the same speed.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Route {
    legs: [Leg; 3],
    n: usize,
}

impl Route {
    /// From a game that shows `sky`, by way of weather `from`, to `goal`.
    pub fn new(sky: Sky, from: u32, goal: Goal) -> Route {
        let (a, b, at) = sky;
        let between = a != 0 && b != 0 && a != b && (AT_AN_END..=1.0 - AT_AN_END).contains(&at);
        let mut route = Route { legs: [Leg::default(); 3], n: 0 };
        // Where the goal is between the two weathers of the sky already: straight there.
        let there = match goal.with {
            None if goal.main == a => Some(0.0),
            None if goal.main == b => Some(1.0),
            Some((w, share)) if (goal.main, w) == (a, b) => Some(share),
            Some((w, share)) if (goal.main, w) == (b, a) => Some(1.0 - share),
            _ => None,
        };
        if let Some(end) = there.filter(|_| between) {
            route.add(Leg { a, b, start: at, end });
            return route;
        }
        if between && from == a {
            route.add(Leg { a, b, start: at, end: 0.0 });
        } else if between && from == b {
            route.add(Leg { a, b, start: at, end: 1.0 });
        }
        // Into a mix by the weather of it that the sky is on, if it is on one.
        let (first, rest) = match goal.with {
            Some((w, share)) if w == from => (w, Some((goal.main, 1.0 - share))),
            with => (goal.main, with),
        };
        if first != from || rest.is_none() && route.n == 0 {
            route.add(Leg { a: from, b: first, start: 0.0, end: 1.0 });
        }
        if let Some((b, end)) = rest {
            route.add(Leg { a: first, b, start: 0.0, end });
        }
        route
    }

    fn add(&mut self, leg: Leg) {
        self.legs[self.n] = leg;
        self.n += 1;
    }

    fn legs(&self) -> &[Leg] {
        &self.legs[..self.n]
    }

    /// How much there is to change: 1 for one weather to another.
    pub fn len(&self) -> f32 {
        self.legs().iter().map(Leg::len).sum()
    }

    /// Whether it doesn't start on a weather but first goes to an end of a change or a mix.
    pub fn finishes_another(&self) -> bool {
        self.n > 1 && self.legs[0].start != 0.0
    }

    /// Whether the sky is ever between these two on the way.
    pub fn has(&self, from: u32, to: u32) -> bool {
        self.legs().iter().any(|l| (l.a, l.b) == (from, to))
    }

    /// The sky `t` (0 to 1) of the way.
    pub fn at(&self, t: f32) -> Sky {
        let mut left = t.clamp(0.0, 1.0) * self.len();
        let last = self.n - 1;
        for (i, l) in self.legs().iter().enumerate() {
            let len = l.len();
            if left < len || i == last {
                return (l.a, l.b, l.start + (l.end - l.start).signum() * left.min(len));
            }
            left -= len;
        }
        unreachable!("a route has a leg")
    }

    /// How far on the way (0 to 1) a sky seen about `t` of the way is, if it is on it.
    fn how_far(&self, t: f32, sky: Sky) -> Option<f32> {
        let whole = self.len();
        let mut gone = 0.0;
        for l in self.legs() {
            let end = gone + l.len();
            if t * whole <= end + FOLLOWED && (l.a, l.b) == (sky.0, sky.1) {
                return Some((gone + (sky.2 - l.start) * (l.end - l.start).signum()) / whole.max(f32::EPSILON));
            }
            gone = end;
        }
        None
    }

    /// When (0 to 1 of the way) another weather becomes the one mostly shown, and which.
    pub fn turns(&self) -> impl Iterator<Item = (f32, u32)> {
        let whole = self.len().max(f32::EPSILON);
        let mut gone = 0.0;
        self.legs().iter().filter_map(move |l| {
            let before = gone;
            gone += l.len();
            let (was, is) = (shown((l.a, l.b, l.start)), shown((l.a, l.b, l.end)));
            (was != is).then(|| ((before + (0.5 - l.start).abs()) / whole, is))
        })
    }
}

/// How the game took what the mod gave it.
#[derive(Clone, Debug, Default)]
struct Record {
    given: Option<Sky>,
    /// What the game showed at the step before.
    seen: Option<Sky>,
    steps: u32,
    followed: u32,
    /// The largest move of the sky from one step to the next.
    largest: f32,
    /// It waits behind a dark screen, and has done so before.
    waiting: bool,
    waited: bool,
}

impl Record {
    fn give(&mut self, next: Sky) -> Sky {
        self.steps += 1;
        self.given = Some(next);
        next
    }

    /// The step given last, if the game still shows those two weathers (nothing else has set it).
    fn still_there(&self, sky: Sky) -> Option<Sky> {
        self.given.filter(|g| (g.0, g.1) == (sky.0, sky.1))
    }

    fn wait(&mut self, sky: Sky) -> Option<Sky> {
        (self.waiting, self.waited) = (true, true);
        self.still_there(sky)
    }

    /// Notes what the game made of the last step.
    fn note(&mut self, sky: Sky) {
        let Some(given) = self.given else { return };
        if self.still_there(sky).is_some() && (sky.2 - given.2).abs() <= FOLLOWED {
            self.followed += 1;
        }
        if let Some(before) = self.seen.replace(sky).filter(|b| (b.0, b.1) == (sky.0, sky.1)) {
            self.largest = self.largest.max((sky.2 - before.2).abs());
        }
        if std::mem::take(&mut self.waiting) {
            self.seen = None; // it catches up now, while the screen is still dark
        }
    }

    fn largest_step(&self) -> String {
        format!("{:.1}%{}", self.largest * 100.0, if self.waited { " (not counting where the screen was dark)" } else { "" })
    }
}

/// A change from one weather to another over `len_ms`, and how the game took it.
#[derive(Clone, Debug)]
pub struct Fade {
    from: u32,
    goal: Goal,
    len_ms: u64,
    route: Route,
    /// How far the last step was.
    t: f32,
    record: Record,
    /// How far the game was a quarter, half and three quarters of the way.
    on_the_way: [Option<f32>; 3],
}

impl Fade {
    /// A fade over a game that shows `sky`.
    pub fn new(from: u32, goal: Goal, len_ms: u64, sky: Sky) -> Fade {
        Fade { from, goal, len_ms, route: Route::new(sky, from, goal), t: 0.0, record: Record::default(), on_the_way: [None; 3] }
    }

    /// Whether `t` of a change from `from` to `goal` over `len_ms` is this one going on.
    pub fn goes_on(&self, from: u32, goal: Goal, len_ms: u64, t: f32) -> bool {
        (self.from, self.goal, self.len_ms) == (from, goal, len_ms) && t >= self.t
    }

    pub fn is_to(&self, main: u32, with: Option<u32>) -> bool {
        self.goal.main == main && self.goal.with.map(|w| w.0) == with
    }

    /// Whether another change was under way when it began (or a mix was up), which it finishes first.
    pub fn finishes_another(&self) -> bool {
        self.route.finishes_another()
    }

    /// The sky to give the game, `t` (0 to 1) of the way; `sky` is what it shows now, from the last
    /// step.
    pub fn step(&mut self, t: f32, sky: Sky) -> Sky {
        self.note(sky);
        self.t = t.clamp(0.0, 1.0);
        if self.t >= 1.0 && self.goal.with.is_none() {
            // There: on the new weather alone, which the game stays on, and not at the end of a change.
            return self.record.give((self.goal.main, self.goal.main, 0.0));
        }
        let (a, b, blend) = self.route.at(self.t);
        self.record.give((a, b, blend.min(NOT_DONE)))
    }

    /// The step given last, if the game still shows that change (nothing else has set the weather).
    pub fn still_there(&self, sky: Sky) -> Option<Sky> {
        self.record.still_there(sky)
    }

    /// The sky to give the game for the change to wait where it is, if it is still there.
    pub fn wait(&mut self, sky: Sky) -> Option<Sky> {
        self.record.wait(sky)
    }

    fn note(&mut self, sky: Sky) {
        if self.record.given.is_none() {
            return;
        }
        self.record.note(sky);
        for (i, far) in self.on_the_way.iter_mut().enumerate() {
            if far.is_none() && self.t >= 0.25 * (i + 1) as f32 {
                *far = self.route.how_far(self.t, sky);
            }
        }
    }

    /// How it went, for the log; `sky` is what the game shows now, from the last step.
    pub fn summary(&mut self, sky: Sky) -> String {
        self.note(sky);
        let far = self.on_the_way.map(|s| s.map_or("-".to_string(), |s| format!("{:.0}%", s * 100.0)));
        format!(
            "{} of {} steps over {:.0} s taken by the game; a quarter, half and three quarters of the way it showed {}; its largest step was {}",
            self.record.followed,
            self.record.steps,
            self.len_ms as f32 / 1000.0,
            far.join(", "),
            self.record.largest_step()
        )
    }
}

/// A mix of two weathers that is up, given to the game every tick, and how it took it.
#[derive(Clone, Debug)]
pub struct Kept {
    pub main: u32,
    pub with: u32,
    /// The two in the order the change to them left them in.
    from: u32,
    to: u32,
    record: Record,
    /// The shares of `with` that the game showed.
    shares: Option<(f32, f32)>,
}

impl Kept {
    /// A mix of `main` and `with` over a game that shows `sky` (between the two, or something else).
    pub fn new(main: u32, with: u32, sky: Sky) -> Kept {
        let (from, to) = if (sky.0, sky.1) == (with, main) { (with, main) } else { (main, with) };
        Kept { main, with, from, to, record: Record::default(), shares: None }
    }

    /// The sky to give the game for `with` to have `share` of it (0 to 1); `sky` is what it shows
    /// now, from the last step.
    pub fn step(&mut self, share: f32, sky: Sky) -> Sky {
        self.note(sky);
        let blend = if self.to == self.with { share } else { 1.0 - share };
        self.record.give((self.from, self.to, blend.clamp(0.0, NOT_DONE)))
    }

    pub fn still_there(&self, sky: Sky) -> Option<Sky> {
        self.record.still_there(sky)
    }

    /// As [`Fade::wait`].
    pub fn wait(&mut self, sky: Sky) -> Option<Sky> {
        self.record.wait(sky)
    }

    fn note(&mut self, sky: Sky) {
        if self.record.given.is_none() {
            return;
        }
        self.record.note(sky);
        if (sky.0, sky.1) == (self.from, self.to) {
            let share = share_of(sky, self.with);
            let (lo, hi) = self.shares.unwrap_or((share, share));
            self.shares = Some((lo.min(share), hi.max(share)));
        }
    }

    /// How it went, for the log; `sky` is what the game shows now, from the last step.
    pub fn summary(&mut self, sky: Sky) -> String {
        self.note(sky);
        let shares = self.shares.map_or("-".into(), |(lo, hi)| format!("{:.0}% to {:.0}%", lo * 100.0, hi * 100.0));
        format!(
            "{} of {} steps taken by the game; the second one's share was {shares}; its largest step was {}",
            self.record.followed,
            self.record.steps,
            self.record.largest_step()
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const A: u32 = 0xA;
    const B: u32 = 0xB;
    const C: u32 = 0xC;
    const D: u32 = 0xD;

    fn pure(main: u32) -> Goal {
        Goal { main, with: None }
    }

    /// Runs a fade over a game that shows each step as given: the skies it showed.
    fn run(from: u32, goal: Goal, sky: Sky) -> (Fade, Vec<Sky>) {
        let mut f = Fade::new(from, goal, 60_000, sky);
        let mut out = vec![sky];
        for i in 0..1000 {
            let next = f.step(i as f32 / 1000.0, out[out.len() - 1]);
            out.push(next);
        }
        (f, out)
    }

    #[test]
    fn the_sky_never_jumps_whatever_it_was_doing() {
        let skies = [(A, A, 0.0), (A, A, 0.7), (A, B, 0.0), (A, B, 0.3), (A, B, 0.6), (B, A, 0.4), (B, A, 0.9), (A, C, 0.4), (C, A, 0.8)];
        let goals = [pure(B), Goal { main: B, with: Some((C, 0.4)) }, Goal { main: C, with: Some((B, 0.2)) }, Goal { main: B, with: Some((D, 0.7)) }, Goal { main: A, with: Some((B, 0.4)) }];
        for sky in skies {
            for goal in goals {
                for from in [sky.0, sky.1] {
                    if [0.0, 0.7].contains(&sky.2) && from != shown(sky) {
                        continue; // it is on a weather already
                    }
                    let (f, all) = run(from, goal, sky);
                    for (i, two) in all.windows(2).enumerate() {
                        for w in [A, B, C, D] {
                            let step = (share_of(two[1], w) - share_of(two[0], w)).abs();
                            assert!(step < 0.004, "{sky:?} to {goal:?}: {w:x} moved by {step} at {i}: {two:?}");
                        }
                    }
                    let (end, share) = (all[all.len() - 1], goal.with.map_or(0.0, |w| w.1));
                    assert!((share_of(end, goal.main) - (1.0 - share)).abs() < 0.01, "{sky:?} to {goal:?}: ended on {end:?}");
                    assert!(f.route.len() <= 3.0);
                }
            }
        }
    }

    #[test]
    fn another_change_under_way_is_finished_first() {
        let (f, all) = run(C, pure(B), (A, C, 0.6));
        assert!(f.finishes_another());
        assert_eq!((all[1].0, all[1].1), (A, C));
        assert!(share_of(all[1 + 1000 * 2 / 7 + 1], C) > 0.99);
        // The marks are those of the whole way.
        let mut f = f;
        let said = f.summary(all[all.len() - 1]);
        assert!(said.contains("showed 25%, 50%, 75%"), "{said}");
        assert!(!run(A, pure(B), (A, A, 0.6)).0.finishes_another());
        // A state that can't be read is taken as still.
        assert!(!run(A, pure(B), (0, 0, 0.0)).0.finishes_another());
        assert!(!run(A, pure(B), (A, C, f32::NAN)).0.finishes_another());
    }

    #[test]
    fn a_change_between_two_mixes_goes_by_way_of_a_weather_of_each() {
        // Out of 70% A and 30% B by B, into C with 40% D.
        let r = Route::new((A, B, 0.3), B, Goal { main: C, with: Some((D, 0.4)) });
        assert!((r.len() - (0.7 + 1.0 + 0.4)).abs() < 1e-5, "{r:?}");
        assert!(r.has(A, B) && r.has(B, C) && r.has(C, D) && !r.has(A, C));
        let turns: Vec<(f32, u32)> = r.turns().collect();
        assert_eq!(turns.iter().map(|t| t.1).collect::<Vec<_>>(), [B, C]);
        assert!((turns[0].0 - 0.2 / 2.1).abs() < 1e-5 && (turns[1].0 - 1.2 / 2.1).abs() < 1e-5, "{turns:?}");
        for (t, w) in turns {
            assert!(shown(r.at(t - 0.01)) != w && shown(r.at(t + 0.01)) == w);
        }
        // One weather in both: straight from the one to the other.
        let r = Route::new((A, B, 0.3), B, Goal { main: C, with: Some((B, 0.4)) });
        assert!((r.len() - (0.7 + 0.6)).abs() < 1e-5, "{r:?}");
        // The same two: only the share changes, either way round.
        let r = Route::new((A, B, 0.3), B, Goal { main: B, with: Some((A, 0.4)) });
        assert_eq!((r.n, r.at(1.0)), (1, (A, B, 0.6)));
        assert_eq!(Route::new((A, B, 0.3), A, pure(A)).at(1.0), (A, B, 0.0));
    }

    #[test]
    fn the_game_never_gets_a_change_that_is_done() {
        // At 1 it would go on to a weather of its own.
        let (_, all) = run(A, pure(B), (B, A, 0.0));
        assert!(all.iter().all(|s| s.2 < 1.0));
        assert!(Fade::new(A, pure(B), 1, (A, A, 0.0)).step(1.0, (A, A, 0.0)).2 < 1.0);
        let mut k = Kept::new(A, B, (B, A, 0.9));
        assert!(k.step(0.0, (B, A, 0.9)).2 < 1.0);
    }

    #[test]
    fn the_record_tells_a_fade_from_none() {
        let (mut f, all) = run(A, pure(B), (A, A, 0.0));
        let said = f.summary(all[all.len() - 1]);
        assert!(said.starts_with("1000 of 1000 steps over 60 s"), "{said}");
        assert!(said.contains("25%, 50%, 75%") && said.contains("largest step was 0.1%"), "{said}");
        // The same through two mixes.
        let (mut f, all) = run(B, Goal { main: C, with: Some((D, 0.4)) }, (A, B, 0.3));
        let said = f.summary(all[all.len() - 1]);
        assert!(said.starts_with("1000 of 1000 steps") && said.contains("25%, 50%, 75%"), "{said}");
        // A game that stays on the old weather.
        let mut f = Fade::new(A, pure(B), 60_000, (A, A, 0.0));
        for i in 0..1000 {
            f.step(i as f32 / 1000.0, (A, A, 0.0));
        }
        let said = f.summary((A, A, 0.0));
        assert!(said.starts_with("0 of 1000 steps") && said.contains("-, -, -"), "{said}");
    }

    #[test]
    fn at_the_end_the_sky_is_on_the_new_weather_alone() {
        for sky in [(A, A, 0.0), (A, B, 0.3), (C, A, 0.8)] {
            let mut f = Fade::new(A, pure(B), 60_000, sky);
            assert_eq!(f.step(1.0, sky), (B, B, 0.0));
            assert_eq!(f.step(1.2, (B, B, 0.0)), (B, B, 0.0));
        }
    }

    #[test]
    fn a_dark_screen_is_no_jump() {
        let mut f = Fade::new(A, pure(B), 60_000, (A, A, 0.0));
        let mut sky = (A, A, 0.0);
        for i in 0..1000 {
            // From 0.3 to 0.6 the screen is dark, and the game goes on by itself meanwhile.
            sky = if (300..600).contains(&i) { f.wait((A, B, sky.2 + 0.001)).unwrap() } else { f.step(i as f32 / 1000.0, sky) };
            assert!(!(300..600).contains(&i) || (sky.2 - 0.299).abs() < 1e-6);
        }
        let said = f.summary(sky);
        assert!(said.contains("largest step was 0.1% (not counting"), "{said}");
        assert_eq!(f.wait((C, C, 0.0)), None);
    }

    #[test]
    fn a_fade_goes_on_only_forward() {
        let mut f = Fade::new(A, pure(B), 60_000, (A, A, 0.0));
        f.step(0.4, (A, A, 0.0));
        assert!(f.goes_on(A, pure(B), 60_000, 0.4) && f.goes_on(A, pure(B), 60_000, 0.5));
        assert!(!f.goes_on(A, pure(B), 60_000, 0.0) && !f.goes_on(A, pure(C), 60_000, 0.5) && !f.goes_on(A, pure(B), 50_000, 0.5));
        assert!(!f.goes_on(A, Goal { main: B, with: Some((C, 0.3)) }, 60_000, 0.5));
        assert_eq!(f.still_there((A, B, 0.41)), Some((A, B, 0.4)));
        assert_eq!(f.still_there((C, C, 0.0)), None);
    }

    #[test]
    fn a_mix_is_kept_as_the_change_to_it_left_it() {
        // The change came by way of B: the game has the two as B, A.
        let (_, all) = run(B, Goal { main: A, with: Some((B, 0.3)) }, (B, B, 0.0));
        let mut sky = all[all.len() - 1];
        assert_eq!((sky.0, sky.1), (B, A));
        let mut k = Kept::new(A, B, sky);
        for i in 0..500 {
            sky = k.step(0.3 + i as f32 / 5_000.0, sky);
            assert_eq!((sky.0, sky.1), (B, A));
        }
        assert!((share_of(sky, B) - 0.4).abs() < 0.001);
        assert_eq!(k.wait((B, A, 0.5)), Some(sky));
        assert_eq!(k.wait((A, A, 0.0)), None);
        let said = k.summary(sky);
        assert!(said.starts_with("500 of 500 steps") && said.contains("30% to 40%") && said.contains("0.0%"), "{said}");
        // At once, over another sky.
        assert_eq!(Kept::new(A, B, (C, C, 0.0)).step(0.25, (C, C, 0.0)), (A, B, 0.25));
    }
}
