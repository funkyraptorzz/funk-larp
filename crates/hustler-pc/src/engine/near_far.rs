//! How far things near the player are drawn at full detail.
//!
//! The engine makes an area for that from the corners of its view, once a frame: four points at the near end and four at the far one, which it finds
//! by turning the view's three matrices around. The far end is some 10,000 units away and the near one a twentieth of a unit, and in numbers of 32
//! bits that does not go well: with the camera still, each far corner moves by 200 units from one frame to the next, and by up to 850. Things at the
//! edge of the area, flowers beside the player, are gone for single frames. Here the far point is worked out once more from the same matrices, in
//! numbers of 64 bits, and written over the engine's.
//!
//! (Found by PengVIn, `crates/pengvin-game/src/cull_area.rs`, `ca1766e`; GPL-3.0-or-later. By way of Fidelity.)
use std::sync::atomic::{AtomicUsize, Ordering::*};

/// The engine's `corner(view, x, y, near, far)`: where a place of the picture lies in the world, at both ends. Four numbers each, the last one 1.
type Corner = unsafe extern "system" fn(*const u8, f32, f32, *mut [f32; 4], *mut [f32; 4]);

const CORNER: usize = 0x55C_A220;
/// It from its beginning on, with where it reads the camera and the projection from.
const CODE: [u8; 104] = [
    0x48, 0x81, 0xEC, 0x88, 0x00, 0x00, 0x00, 0xC5, 0x78, 0x29, 0x6C, 0x24, 0x70, 0xC5, 0x78, 0x29, 0x64, 0x24, 0x60, 0xC5, 0x78, 0x29, 0x5C, 0x24, 0x50,
    0xC5, 0x78, 0x29, 0x54, 0x24, 0x40, 0xC5, 0x78, 0x29, 0x4C, 0x24, 0x30, 0xC5, 0x78, 0x29, 0x44, 0x24, 0x20, 0xC5, 0xF8, 0x29, 0x7C, 0x24, 0x10, 0xC5,
    0xF8, 0x29, 0x34, 0x24, 0xC5, 0xF8, 0x28, 0xA9, 0x90, 0x00, 0x00, 0x00, 0xC4, 0xE2, 0x79, 0x18, 0x41, 0x44, 0xC5, 0x78, 0x28, 0x81, 0xB0, 0x00, 0x00,
    0x00, 0xC4, 0x62, 0x79, 0x18, 0x49, 0x4C, 0xC5, 0xF8, 0x28, 0xB1, 0x80, 0x00, 0x00, 0x00, 0xC4, 0xE2, 0x79, 0x18, 0x59, 0x40, 0xC5, 0xF8, 0x28, 0xB9,
    0xA0, 0x00, 0x00, 0x00,
];
/// The calls of it where the area is made (+0xa1c600): four for one of five points, four for one of eight.
const CALLS: [(usize, [u8; 5]); 8] = [
    (0xA1_C6C9, [0xE8, 0x52, 0xDB, 0xBA, 0x04]),
    (0xA1_C6E6, [0xE8, 0x35, 0xDB, 0xBA, 0x04]),
    (0xA1_C703, [0xE8, 0x18, 0xDB, 0xBA, 0x04]),
    (0xA1_C720, [0xE8, 0xFB, 0xDA, 0xBA, 0x04]),
    (0xA1_C8AB, [0xE8, 0x70, 0xD9, 0xBA, 0x04]),
    (0xA1_C8CD, [0xE8, 0x4E, 0xD9, 0xBA, 0x04]),
    (0xA1_C8EF, [0xE8, 0x2C, 0xD9, 0xBA, 0x04]),
    (0xA1_C914, [0xE8, 0x07, 0xD9, 0xBA, 0x04]),
];
/// Where a view has its camera, its projection and its place in the picture: four rows of four numbers each.
const MATRICES: [usize; 3] = [0x40, 0x80, 0x200];

static ENGINES: AtomicUsize = AtomicUsize::new(0);

/// In place of the engine's function in those calls.
unsafe extern "system" fn corner(view: *const u8, x: f32, y: f32, near: *mut [f32; 4], far: *mut [f32; 4]) {
    // SAFETY: the engine's function, with its own arguments; the view it has read its matrices from, and the point it has just written.
    unsafe {
        std::mem::transmute::<usize, Corner>(ENGINES.load(Relaxed))(view, x, y, near, far);
        let [camera, projection, place] = MATRICES.map(|at| view.add(at).cast::<[f32; 16]>().read_unaligned());
        if let Some(point) = far_point(&camera, &projection, &place, x, y) {
            far.write_unaligned(point);
        }
    }
}

type Matrix = [[f64; 4]; 4];

fn wide(m: &[f32; 16]) -> Matrix {
    std::array::from_fn(|r| std::array::from_fn(|c| f64::from(m[r * 4 + c])))
}

fn product(a: &Matrix, b: &Matrix) -> Matrix {
    std::array::from_fn(|r| std::array::from_fn(|c| (0..4).map(|k| a[r][k] * b[k][c]).sum()))
}

/// The matrix that undoes `m`, if there is one.
fn undone(m: &Matrix) -> Option<Matrix> {
    let mut a = *m;
    let mut undo: Matrix = std::array::from_fn(|r| std::array::from_fn(|c| if r == c { 1.0 } else { 0.0 }));
    for col in 0..4 {
        let row = (col..4).max_by(|&x, &y| a[x][col].abs().total_cmp(&a[y][col].abs()))?;
        a.swap(row, col);
        undo.swap(row, col);
        let d = a[col][col];
        if d == 0.0 || !d.is_finite() {
            return None;
        }
        for c in 0..4 {
            a[col][c] /= d;
            undo[col][c] /= d;
        }
        for r in (0..4).filter(|&r| r != col) {
            let k = a[r][col];
            for c in 0..4 {
                a[r][c] -= k * a[col][c];
                undo[r][c] -= k * undo[col][c];
            }
        }
    }
    Some(undo)
}

/// The point of the world at `(x, y)` of the picture and at its far end; none: there is no such point, and the engine's own stands.
fn far_point(camera: &[f32; 16], projection: &[f32; 16], place: &[f32; 16], x: f32, y: f32) -> Option<[f32; 4]> {
    let back = undone(&product(&product(&wide(camera), &wide(projection)), &wide(place)))?;
    let at = [f64::from(x), f64::from(y), 1.0, 1.0];
    let h: [f64; 4] = std::array::from_fn(|c| (0..4).map(|k| at[k] * back[k][c]).sum());
    if h[3] == 0.0 || !h.iter().all(|v| v.is_finite()) {
        return None;
    }
    Some([(h[0] / h[3]) as f32, (h[1] / h[3]) as f32, (h[2] / h[3]) as f32, 1.0])
}

/// # Safety
/// See [`super::install`].
pub(super) unsafe fn install(base: usize) -> Result<(), String> {
    // SAFETY: the program of this build.
    if unsafe { std::slice::from_raw_parts((base + CORNER) as *const u8, CODE.len()) } != CODE {
        return Err(format!("the engine: the corners of its view at +{CORNER:#x} are others"));
    }
    ENGINES.store(base + CORNER, Relaxed);
    for (at, call) in CALLS {
        // SAFETY: a call of that function, which has the signature of ours; nobody runs it yet.
        unsafe { larp_loader::call_site(base + at, &call, corner as *const () as usize) }.map_err(|e| format!("the engine: a corner of its view at +{at:#x}: {e}"))?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A camera at `c`, turned a quarter around, with the engine's projection and the 416x240 picture it makes the area for.
    fn like_the_engine_s(c: [f32; 3]) -> [[f32; 16]; 3] {
        let camera = [0.0, 1.0, 0.0, 0.0, -1.0, 0.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, c[1], -c[0], -c[2], 1.0];
        let projection = [1.218_750_1, 0.0, 0.0, 0.0, 0.0, 2.166_667, 0.0, 0.0, 0.0, 0.0, -1.000_005, -1.0, 0.0, 0.0, -0.050_000_25, 0.0];
        let place = [208.0, 0.0, 0.0, 0.0, 0.0, -120.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 208.0, 120.0, 0.0, 1.0];
        [camera, projection, place]
    }

    const CORNERS: [(f32, f32, f64, f64); 4] = [(0.0, 0.0, -1.0, 1.0), (416.0, 0.0, 1.0, 1.0), (416.0, 240.0, 1.0, -1.0), (0.0, 240.0, -1.0, -1.0)];

    #[test]
    fn the_far_corners_lie_at_the_far_end_of_the_view() {
        let c = [-3805.496_f32, -6096.4756, 2592.5566];
        let [camera, projection, place] = like_the_engine_s(c);
        let p = |i: usize| f64::from(projection[i]);
        let z = p(14) / (p(11) - p(10));
        for (x, y, right, up) in CORNERS {
            let seen = [right * -z / p(0), up * -z / p(5), z];
            let want = [f64::from(c[0]) + seen[1], f64::from(c[1]) - seen[0], f64::from(c[2]) + seen[2]];
            let got = far_point(&camera, &projection, &place, x, y).unwrap();
            assert!((0..3).all(|k| (f64::from(got[k]) - want[k]).abs() < 0.01) && got[3] == 1.0, "({x}, {y}): {got:?}, not {want:?}");
        }
    }

    #[test]
    fn they_stay_where_they_are_while_the_camera_does() {
        // (The upscaler has the picture tremble by less than a pixel.)
        let [camera, projection, place] = like_the_engine_s([-3805.496, -6096.4756, 2592.5566]);
        for (x, y, ..) in CORNERS {
            let points = [(0.5, 0.5), (-0.5, 0.5), (0.5, -0.5), (-0.5, -0.5)].map(|(right, up)| {
                let mut p = projection;
                (p[8], p[9]) = (2.0 * right / 3440.0, 2.0 * up / 1440.0);
                far_point(&camera, &p, &place, x, y).unwrap()
            });
            for (a, b) in points.iter().flat_map(|a| points.iter().map(move |b| (a, b))) {
                let moved = (0..3).map(|k| (f64::from(a[k]) - f64::from(b[k])).powi(2)).sum::<f64>().sqrt();
                assert!(moved < 40.0, "({x}, {y}) moved by {moved}");
            }
        }
    }

    #[test]
    fn a_view_that_cannot_be_undone_has_the_engine_s_point() {
        let [camera, mut projection, place] = like_the_engine_s([0.0; 3]);
        projection[0] = 0.0;
        assert_eq!(far_point(&camera, &projection, &place, 0.0, 0.0), None);
    }

    #[test]
    fn every_call_is_one_of_the_function() {
        for (at, call) in CALLS {
            let to = i32::from_le_bytes(call[1..].try_into().unwrap()) as i64;
            assert_eq!((call[0], at as i64 + 5 + to), (0xE8, CORNER as i64), "+{at:#x}");
        }
    }
}
