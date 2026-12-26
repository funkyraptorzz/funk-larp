//! Where the camera stands and how it moved since the frame before, for frame generation. ([`crate::render::rr`] takes the camera from here too.)
//!
//! What the camera did is in the motion texture, but DLSS-G takes the depth along from one camera to the other as well: told that the camera never
//! moves, it has everything flicker that stands still on the screen while the camera does move (a car that is driven). The engine keeps a record of
//! each view it draws; its post-processing takes the planes and the angle from there which it gives its upscaler ([`Viewports`]). The same record has
//! the camera's axes and its place.
//!
//! A frame that does not follow the one before it (a cut, a load, a pause, a hitch) is not to be mixed with it: then everything begins anew.
//!
//! After Fidelity's `dlssfg.rs` (`larp-gpu`, GPL-3.0-or-later): the camera, and the rule for a hitch, which is from LARP More Better (542dfac3) and
//! Victory-Suspect 1.0.1.
use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};

use larp_game::hooks::Viewports;

use super::{Matrix, STILL, Scene};
use crate::title::get;

/// Where the program lies (nought: nobody said it, and the camera is not known).
static BASE: AtomicUsize = AtomicUsize::new(0);

pub(crate) fn at(base: usize) {
    BASE.store(base, Relaxed);
}

/// A camera as the engine has it.
#[derive(Clone, Copy, Debug)]
struct Record {
    /// Rows: what is right of it, above it and behind it, and where it stands.
    axes: Matrix,
    /// The nearest and the farthest it sees, the angle from top to bottom in degrees, and how much wider than high its picture is.
    sees: [f32; 4],
}

/// The camera the calling thread draws with. (It is the thread on which the engine asks for its upscaler.)
fn record() -> Option<Record> {
    let base = BASE.load(Relaxed);
    let v: &Viewports = crate::engine::places().ok()?.viewports.as_ref()?;
    let block = crate::engine::thread_block();
    if base == 0 || block == 0 {
        return None;
    }
    // SAFETY: the engine's own data at the places of this build, as `pass_postfx_chain_q` finds it: one of two numbers says which record, by what the
    // thread is for; only a record that is there is read.
    unsafe {
        let draws = get::<u32>(block + v.thread_flags) & v.thread_mask != 0;
        let n = get::<i32>(base + v.index[usize::from(draws)]);
        if !(0..16).contains(&n) {
            return None;
        }
        let at = base + v.table + n as usize * v.record;
        Some(Record { axes: get(at + v.camera), sees: get(at + v.perspective) })
    }
}

/// The camera the calling thread draws with, if it is the one the engine told its upscaler of.
pub(crate) fn seen(planes: [f32; 2], angle: f32, depth_inverted: bool) -> Option<View> {
    View::of(&record()?, planes, angle, depth_inverted)
}

pub(crate) type Exact = [[f64; 4]; 4];

fn times(a: &Exact, b: &Exact) -> Exact {
    std::array::from_fn(|r| std::array::from_fn(|c| (0..4).map(|k| a[r][k] * b[k][c]).sum()))
}

pub(crate) fn short(m: &Exact) -> Matrix {
    m.map(|row| row.map(|v| v as f32))
}

/// A camera's way from its own space to the world and to the picture (without the place within a pixel), and both ways back. For rows of four, as the
/// engine has them.
#[derive(Clone, Copy)]
pub(crate) struct View {
    pub(crate) to_world: Exact,
    pub(crate) from_world: Exact,
    pub(crate) to_clip: Exact,
    pub(crate) from_clip: Exact,
    pub(crate) near: f32,
    pub(crate) far: f32,
    pub(crate) angle: f32,
    pub(crate) aspect: f32,
}

impl View {
    /// `None`: that is no camera, or not the one the engine told its upscaler of (its planes and its angle are from there).
    fn of(r: &Record, planes: [f32; 2], angle: f32, depth_inverted: bool) -> Option<View> {
        let axis = |i: usize| -> [f64; 3] { std::array::from_fn(|k| f64::from(r.axes[i][k])) };
        let (right, up, back, at) = (axis(0), axis(1), axis(2), axis(3));
        let dot = |a: [f64; 3], b: [f64; 3]| a[0] * b[0] + a[1] * b[1] + a[2] * b[2];
        if ![right, up, back, at].iter().flatten().all(|v| v.is_finite()) {
            return None;
        }
        let one = |a: [f64; 3]| (dot(a, a) - 1.0).abs() < 0.02;
        let square = |a: [f64; 3], b: [f64; 3]| dot(a, b).abs() < 0.02;
        if !(one(right) && one(up) && one(back) && square(right, up) && square(up, back) && square(back, right)) {
            return None;
        }
        let [a, b, degrees, aspect] = r.sees.map(f64::from);
        let (near, far, tall) = (a.min(b), a.max(b), degrees.to_radians());
        if !(near > 0.0 && far > near && far.is_finite() && tall > 0.01 && tall < 3.1 && aspect > 0.1 && aspect < 10.0) {
            return None;
        }
        let same = |a: f64, b: f64| (a - b).abs() <= 1e-3 * a.abs().max(b.abs());
        let (least, most) = (f64::from(planes[0].min(planes[1])), f64::from(planes[0].max(planes[1])));
        if !(same(near, least) && same(far, most) && same(tall, f64::from(angle))) {
            return None;
        }
        let row = |a: [f64; 3], last: f64| [a[0], a[1], a[2], last];
        let to_world = [row(right, 0.0), row(up, 0.0), row(back, 0.0), row(at, 1.0)];
        let from_world = [
            [right[0], up[0], back[0], 0.0],
            [right[1], up[1], back[1], 0.0],
            [right[2], up[2], back[2], 0.0],
            [-dot(at, right), -dot(at, up), -dot(at, back), 1.0],
        ];
        // It looks along its third axis, backwards.
        let y = 1.0 / (tall / 2.0).tan();
        let x = y / aspect;
        let (p, q) = if depth_inverted { (near / (far - near), near * far / (far - near)) } else { (far / (near - far), near * far / (near - far)) };
        Some(View {
            to_world,
            from_world,
            to_clip: [[x, 0.0, 0.0, 0.0], [0.0, y, 0.0, 0.0], [0.0, 0.0, p, -1.0], [0.0, 0.0, q, 0.0]],
            from_clip: [[1.0 / x, 0.0, 0.0, 0.0], [0.0, 1.0 / y, 0.0, 0.0], [0.0, 0.0, 0.0, 1.0 / q], [0.0, 0.0, -1.0, p / q]],
            near: near as f32,
            far: far as f32,
            angle: tall as f32,
            aspect: aspect as f32,
        })
    }

    /// From a place in this one's picture to the place in the other's.
    pub(crate) fn clip_to_clip_of(&self, other: &View) -> Exact {
        self.to(other)
    }

    /// From a place in this one's picture to the place in the other's.
    fn to(&self, other: &View) -> Exact {
        times(&times(&times(&self.from_clip, &self.to_world), &other.from_world), &other.to_clip)
    }
}

/// What Streamline is told of a frame's camera.
#[derive(Clone, Copy, Debug)]
pub(super) struct Camera {
    pub(super) to_clip: Matrix,
    pub(super) from_clip: Matrix,
    /// To the picture before, and from there.
    pub(super) to_before: Matrix,
    pub(super) from_before: Matrix,
    pub(super) right: [f32; 3],
    pub(super) up: [f32; 3],
    pub(super) forward: [f32; 3],
    pub(super) at: [f32; 3],
    pub(super) near: f32,
    pub(super) far: f32,
    pub(super) angle: f32,
    pub(super) aspect: f32,
}

impl Camera {
    /// `None`: a number in it is none.
    fn of(now: &View, before: Option<&View>) -> Option<Camera> {
        let axis = |i: usize, sign: f64| std::array::from_fn(|k| (now.to_world[i][k] * sign) as f32);
        let (to_before, from_before) = before.map_or((STILL, STILL), |b| (short(&now.to(b)), short(&b.to(now))));
        let c = Camera {
            to_clip: short(&now.to_clip),
            from_clip: short(&now.from_clip),
            to_before,
            from_before,
            right: axis(0, 1.0),
            up: axis(1, 1.0),
            forward: axis(2, -1.0),
            at: axis(3, 1.0),
            near: now.near,
            far: now.far,
            angle: now.angle,
            aspect: now.aspect,
        };
        let all = [c.to_clip, c.from_clip, c.to_before, c.from_before];
        all.iter().flatten().flatten().all(|v| v.is_finite()).then_some(c)
    }
}

/// What is remembered of the frames before.
struct Before {
    /// The camera of the last one; nothing in it: that had none.
    view: Option<Option<View>>,
    /// When that was, and how long it usually takes from one to the next.
    when: Option<Instant>,
    usual: Duration,
}

impl Before {
    const NOTHING: Before = Before { view: None, when: None, usual: Duration::ZERO };
    /// So long and three times as long as usual: that was a hitch, or something without a picture of the world.
    const HITCH: Duration = Duration::from_millis(100);

    /// Whether the frame that comes `now` follows the last one after so long that nothing of that is of use. (Such a time is not learnt as usual.)
    fn hitch(&mut self, now: Instant) -> bool {
        let Some(last) = self.when.replace(now) else { return false };
        let took = now.saturating_duration_since(last);
        if took > Self::HITCH.max(self.usual * 3) {
            return true;
        }
        self.usual = if self.usual.is_zero() { took } else { (self.usual * 7 + took) / 8 };
        false
    }

    /// The next frame's camera, and whether everything begins anew with it: as `reset` says, after a hitch, and where the camera is known all at once
    /// or not any more.
    fn next(&mut self, view: Option<View>, reset: bool, now: Instant) -> (Option<Camera>, bool) {
        let hitch = self.hitch(now);
        let before = self.view.replace(view).filter(|_| !(reset || hitch));
        let anew = before.as_ref().map(Option::is_some) != Some(view.is_some());
        (view.and_then(|v| Camera::of(&v, before.flatten().as_ref())), anew)
    }
}

static BEFORE: Mutex<Before> = Mutex::new(Before::NOTHING);

/// The camera of the frame that is described now, and whether everything begins anew with it. `reset`: as far as the engine knows.
pub(super) fn next(scene: &Scene, reset: bool) -> (Option<Camera>, bool) {
    let view = seen(scene.planes, scene.angle, scene.depth_inverted);
    let (camera, anew) = BEFORE.lock().unwrap_or_else(PoisonError::into_inner).next(view, reset, Instant::now());
    static HAD: AtomicUsize = AtomicUsize::new(usize::MAX);
    let has = usize::from(camera.is_some());
    if HAD.swap(has, Relaxed) != has {
        tracing::info!("Streamline: frame generation is told {}", if has == 1 { "how the camera moves" } else { "of a camera that stands still: the engine's is not known" });
    }
    (camera, anew)
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// What [`super::seen`] finds, for the tests of others: a camera with these axes, that sees this ([`Record`]).
    pub(crate) fn sight(axes: Matrix, sees: [f32; 4], inverted: bool) -> View {
        View::of(&Record { axes, sees }, [sees[0], sees[1]], sees[2].to_radians(), inverted).unwrap()
    }

    /// What frame generation is told of that camera.
    pub(crate) fn told(view: &View) -> Camera {
        Camera::of(view, None).unwrap()
    }

    const NEAR: f32 = 0.2;
    const FAR: f32 = 900.0;

    /// A camera at `at`, turned by `turned` about what is up; its depth is the other way round, as the engine's.
    fn view(at: [f32; 3], turned: f32) -> View {
        let (s, c) = turned.sin_cos();
        let axes = [[c, 0.0, -s, 0.0], [0.0, 1.0, 0.0, 0.0], [s, 0.0, c, 0.0], [at[0], at[1], at[2], 1.0]];
        View::of(&Record { axes, sees: [NEAR, FAR, 60.0, 16.0 / 9.0] }, [FAR, NEAR], 60f32.to_radians(), true).unwrap()
    }

    fn through(m: &Exact, v: [f64; 4]) -> [f64; 4] {
        std::array::from_fn(|c| (0..4).map(|k| v[k] * m[k][c]).sum())
    }

    fn on_screen([x, y, z, w]: [f64; 4]) -> [f64; 3] {
        [x / w, y / w, z / w]
    }

    /// Where `v` shows a point of the world.
    fn seen(v: &View, [x, y, z]: [f64; 3]) -> [f64; 3] {
        on_screen(through(&v.to_clip, through(&v.from_world, [x, y, z, 1.0])))
    }

    fn moved(m: &Matrix, [x, y, z]: [f64; 3]) -> [f64; 3] {
        on_screen(through(&m.map(|row| row.map(f64::from)), [x, y, z, 1.0]))
    }

    fn near(a: [f64; 3], b: [f64; 3]) -> bool {
        a.iter().zip(b).all(|(a, b)| (a - b).abs() < 1e-3)
    }

    const MS: Duration = Duration::from_millis(1);

    #[test]
    fn what_rests_in_the_world_is_found_in_the_picture_before() {
        let (was, is) = (view([10.0, 2.0, 5.0], 0.10), view([10.6, 2.0, 4.1], 0.14));
        let c = Camera::of(&is, Some(&was)).unwrap();
        let point = [12.0, 3.0, -20.0];
        let (then, now) = (seen(&was, point), seen(&is, point));
        assert!(now[0].abs() < 1.0 && now[1].abs() < 1.0 && (0.0..1.0).contains(&now[2]), "it is in the picture: {now:?}");
        assert!((then[0] - now[0]).abs() > 0.01, "it moved there");
        assert!(near(moved(&c.to_before, now), then) && near(moved(&c.from_before, then), now));
        // It looks along its third axis, backwards.
        assert_eq!((c.at, c.up, c.to_clip[2][3]), ([10.6, 2.0, 4.1], [0.0, 1.0, 0.0], -1.0));
        assert!((c.right[0] - 0.14f32.cos()).abs() < 1e-6 && (c.forward[2] + 0.14f32.cos()).abs() < 1e-6);
        // The nearest has the depth 1, the farthest 0.
        let ahead = |d: f64| seen(&view([0.0; 3], 0.0), [0.0, 0.0, -d])[2];
        assert!((ahead(NEAR.into()) - 1.0).abs() < 1e-6 && ahead(FAR.into()).abs() < 1e-6);
        // A camera that stays where it is.
        let still = Camera::of(&is, Some(&is)).unwrap();
        assert!(still.to_before.iter().flatten().zip(STILL.iter().flatten()).all(|(a, b)| (a - b).abs() < 1e-4), "{:?}", still.to_before);
    }

    #[test]
    fn only_the_upscalers_own_camera_is_taken() {
        let axes = [[1.0, 0.0, 0.0, 0.0], [0.0, 1.0, 0.0, 0.0], [0.0, 0.0, 1.0, 0.0], [5.0, 6.0, 7.0, 1.0]];
        let good = Record { axes, sees: [NEAR, FAR, 60.0, 16.0 / 9.0] };
        let of = |r: &Record, planes: [f32; 2], degrees: f32| View::of(r, planes, degrees.to_radians(), true).is_some();
        assert!(of(&good, [FAR, NEAR], 60.0) && of(&good, [NEAR, FAR], 60.0));
        assert!(!of(&good, [FAR, NEAR], 50.0) && !of(&good, [800.0, NEAR], 60.0), "another camera's");
        let with = |r: usize, c: usize, v: f32| {
            let mut axes = axes;
            axes[r][c] = v;
            Record { axes, ..good }
        };
        for bad in [with(0, 0, 0.0), with(1, 1, 2.0), with(0, 1, 0.5), with(3, 0, f32::NAN), Record { sees: [0.0, FAR, 60.0, 1.0], ..good }] {
            assert!(!of(&bad, [FAR, NEAR], 60.0), "{bad:?}");
        }
    }

    #[test]
    fn everything_begins_anew_where_a_frame_does_not_follow_the_last() {
        let start = Instant::now();
        let (a, b) = (view([0.0; 3], 0.0), view([1.0, 0.0, 0.0], 0.0));
        let mut all = Before::NOTHING;
        let stands = |c: &Option<Camera>| c.is_some_and(|c| c.to_before == STILL && c.from_before == STILL);
        // The first.
        let (c, anew) = all.next(Some(a), false, start);
        assert!(anew && stands(&c));
        let (c, anew) = all.next(Some(b), false, start + 16 * MS);
        assert!(!anew && !stands(&c));
        // As the engine says.
        let (c, anew) = all.next(Some(a), true, start + 32 * MS);
        assert!(anew && stands(&c));
        // After a hitch; and the frame after it follows that one again.
        let (c, anew) = all.next(Some(b), false, start + 200 * MS);
        assert!(anew && stands(&c));
        let (c, anew) = all.next(Some(a), false, start + 216 * MS);
        assert!(!anew && !stands(&c));
        // The camera is not known any more: once, not with every frame. And it is known again.
        assert!(matches!(all.next(None, false, start + 232 * MS), (None, true)));
        assert!(matches!(all.next(None, false, start + 248 * MS), (None, false)));
        let (c, anew) = all.next(Some(a), false, start + 264 * MS);
        assert!(anew && stands(&c));
    }

    #[test]
    fn a_hitch_is_far_longer_than_usual() {
        let start = Instant::now();
        let mut slow = Before::NOTHING;
        // (Forty milliseconds a frame: three times that is the measure.)
        assert!((0..50).all(|n| !slow.hitch(start + n * 40 * MS)));
        let last = start + 49 * 40 * MS;
        assert!(!slow.hitch(last + 115 * MS));
        assert!(slow.hitch(last + 115 * MS + 200 * MS));
        let mut fast = Before::NOTHING;
        assert!((0..50).all(|n| !fast.hitch(start + n * 8 * MS)));
        let last = start + 49 * 8 * MS;
        assert!(!fast.hitch(last + 65 * MS), "a long frame is no hitch yet");
        assert!(fast.hitch(last + 65 * MS + 101 * MS));
        // It is not learnt as usual.
        assert!(fast.usual < 20 * MS && fast.hitch(last + 65 * MS + 101 * MS + 120 * MS));
    }
}
