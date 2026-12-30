//! The two rasterisers in 256-bit registers, eight samples an operation as
//! the title's own: the form of a processor with AVX2 and FMA and without
//! AVX-512. Lane by lane it is the arithmetic of `wide` and of `scalar`: the
//! same fused forms, the same chains of additions, the tests' result ANDed
//! with the depth before the `max`, the old sample the `max`'s first operand.
//!
//! Nothing here touches a register or a state the title's code does not use
//! itself; the upper halves are cleared on leaving (the compiler's
//! `vzeroupper` at the end of a function of this target feature).

use core::arch::x86_64::*;

use super::{ROW, Record};

/// `[f(0), f(1), f(2), f(3)]`, written out: no call leaves the function.
macro_rules! each {
    ($k:ident => $e:expr) => {
        [{ let $k = 0usize; $e }, { let $k = 1usize; $e }, { let $k = 2usize; $e }, { let $k = 3usize; $e }]
    };
}

/// Ordered "less than": the title's `vcmpltps`.
const LT: i32 = _CMP_LT_OS;
/// "Not less than", true for a NaN: the title's `vcmpnltps`.
const NLT: i32 = _CMP_NLT_US;

/// The four terms of a record, unaligned loads.
///
/// # Safety
/// `record` is readable.
#[inline]
#[target_feature(enable = "avx2,fma")]
unsafe fn terms(record: *const Record) -> [__m128; 4] {
    let at = record.cast::<f32>();
    // SAFETY: four 16-byte fields of the record.
    unsafe { [_mm_loadu_ps(at), _mm_loadu_ps(at.add(4)), _mm_loadu_ps(at.add(8)), _mm_loadu_ps(at.add(12))] }
}

/// The same four numbers in both halves.
#[inline]
#[target_feature(enable = "avx2,fma")]
fn twice(v: __m128) -> __m256 {
    _mm256_set_m128(v, v)
}

/// Term `k` of each half's four in all four places of the half.
#[inline]
#[target_feature(enable = "avx2,fma")]
fn spread(v: __m256) -> [__m256; 4] {
    [_mm256_shuffle_ps::<0x00>(v, v), _mm256_shuffle_ps::<0x55>(v, v), _mm256_shuffle_ps::<0xAA>(v, v), _mm256_shuffle_ps::<0xFF>(v, v)]
}

/// The same for one 128-bit value.
#[inline]
#[target_feature(enable = "avx2,fma")]
fn spread4(v: __m128) -> [__m128; 4] {
    [_mm_shuffle_ps::<0x00>(v, v), _mm_shuffle_ps::<0x55>(v, v), _mm_shuffle_ps::<0xAA>(v, v), _mm_shuffle_ps::<0xFF>(v, v)]
}

/// The three edge tests of eight samples, all bits of a sample set where
/// its row thresholds are less than its edge values.
#[inline]
#[target_feature(enable = "avx2,fma")]
fn inside(row: &[__m256; 4], edges: &[__m256; 4]) -> __m256 {
    let k = _mm256_and_ps(_mm256_cmp_ps::<LT>(row[0], edges[0]), _mm256_cmp_ps::<LT>(row[1], edges[1]));
    _mm256_and_ps(k, _mm256_cmp_ps::<LT>(row[2], edges[2]))
}

/// `max(old, depth where inside, else +0.0)` into eight samples.
///
/// # Safety
/// `at` is eight writable samples.
#[inline]
#[target_feature(enable = "avx2,fma")]
unsafe fn put(at: *mut f32, inside: __m256, depth: __m256) {
    // SAFETY: by contract.
    unsafe { _mm256_storeu_ps(at, _mm256_max_ps(_mm256_loadu_ps(at), _mm256_and_ps(inside, depth))) }
}

/// The title's small rasteriser; see `scalar::small`.
///
/// # Safety
/// The processor has AVX2 and FMA. `list` holds `count` record numbers, each
/// inside `records`; `tile` is a tile's [`TILE`](super::TILE) samples.
#[target_feature(enable = "avx2,fma")]
pub unsafe fn small(list: *const u16, count: usize, records: *const Record, tile: *mut f32, origin: [f32; 2]) {
    let [ox, oy] = origin;
    let s1 = _mm_setr_ps(0.0, 0.0, 0.5, 0.5);
    let s2 = _mm_setr_ps(0.0, 0.5, 0.0, 0.5);
    let low = _mm_setr_ps(ox, ox, oy, oy);
    let high = _mm_add_ps(low, _mm_setr_ps(28.0, 28.0, 20.0, 20.0));
    let (sign4, sign) = (_mm_set1_ps(-0.0), _mm256_set1_ps(-0.0));
    // The block's four pixels, two a register.
    let pixels = [_mm256_setr_ps(0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0, 1.0), _mm256_setr_ps(2.0, 2.0, 2.0, 2.0, 3.0, 3.0, 3.0, 3.0)];
    for n in 0..count {
        // SAFETY: by contract.
        let [a, b, c, d] = unsafe { terms(records.add(usize::from(*list.add(n)))) };
        let corner = _mm_min_ps(_mm_max_ps(d, low), high);
        let whole = _mm_cvttps_epi32(_mm_sub_ps(corner, low));
        let (x, y) = (_mm_cvtsi128_si32(whole), _mm_extract_epi32::<2>(whole));
        // The driver's origins are twelve fixed numbers: the clamp keeps any bounds
        // inside the tile.
        debug_assert!((0..=28).contains(&x) && (0..=20).contains(&y), "an origin that is no tile's: {origin:?}");
        let [fx, _, fy, _] = spread4(corner);
        let minus_b = twice(_mm_xor_ps(b, sign4));
        let minus_c = twice(_mm_xor_ps(c, sign4));
        let base = twice(_mm_fnmadd_ps(c, fx, _mm_fmadd_ps(b, fy, a)));
        // The four terms at the block's four pixels, two a register.
        let (left, right) = (_mm256_fmadd_ps(minus_c, pixels[0], base), _mm256_fmadd_ps(minus_c, pixels[1], base));
        // SAFETY: rows y..y+4 and pixels x..x+4 are inside the tile.
        let at = unsafe { tile.add(y as usize * ROW + x as usize * 4) };
        // Term by term, each spread out only when its turn comes, so that
        // few values are alive at a time (sixteen registers, not thirty-two):
        // the four samples' own offsets `e`, the thresholds of the block's
        // four rows `t`, the term at the eight samples of two pixels `l`, `r`.
        macro_rules! term {
            ($place:literal) => {{
                let (bk, ck) = (_mm_shuffle_ps::<$place>(b, b), _mm_shuffle_ps::<$place>(c, c));
                let e = twice(_mm_fnmadd_ps(s2, ck, _mm_mul_ps(s1, bk)));
                let step = _mm256_shuffle_ps::<$place>(minus_b, minus_b);
                let first = _mm256_sub_ps(step, e);
                let second = _mm256_add_ps(step, first);
                let t = [_mm256_xor_ps(e, sign), first, second, _mm256_add_ps(step, second)];
                (e, t, _mm256_shuffle_ps::<$place>(left, left), _mm256_shuffle_ps::<$place>(right, right))
            }};
        }
        macro_rules! tests {
            ($place:literal) => {{
                let (_, t, l, r) = term!($place);
                each!(k => [_mm256_cmp_ps::<LT>(t[k], l), _mm256_cmp_ps::<LT>(t[k], r)])
            }};
        }
        let (m, n) = (tests!(0x00), tests!(0x55));
        let m: [[__m256; 2]; 4] = each!(k => [_mm256_and_ps(m[k][0], n[k][0]), _mm256_and_ps(m[k][1], n[k][1])]);
        let n = tests!(0xAA);
        let m: [[__m256; 2]; 4] = each!(k => [_mm256_and_ps(m[k][0], n[k][0]), _mm256_and_ps(m[k][1], n[k][1])]);
        let (e, t, l, r) = term!(0xFF);
        // SAFETY: as above, here and in the rows below.
        unsafe {
            put(at, m[0][0], _mm256_add_ps(l, e));
            put(at.add(8), m[0][1], _mm256_add_ps(r, e));
        }
        for k in 1..4 {
            // SAFETY: as above.
            unsafe {
                put(at.add(k * ROW), m[k][0], _mm256_sub_ps(l, t[k]));
                put(at.add(k * ROW + 8), m[k][1], _mm256_sub_ps(r, t[k]));
            }
        }
    }
}

/// The cells of the tile a triangle touches; see `scalar::cells`.
#[inline]
#[target_feature(enable = "avx2,fma")]
fn cells(a: __m128, b: __m128, c: __m128, d: __m128, origin: [f32; 2]) -> u32 {
    let [ox, oy] = origin;
    let sign = _mm_set1_ps(-0.0);
    let (minus_b, minus_c) = (_mm_xor_ps(b, sign), _mm_xor_ps(c, sign));
    let right = _mm_and_ps(_mm_cmp_ps::<LT>(c, minus_c), _mm_set1_ps(8.0));
    let down = _mm_and_ps(_mm_cmp_ps::<NLT>(b, minus_b), _mm_set1_ps(6.0));
    let t = _mm_mul_ps(c, _mm_set1_ps(ox));
    let t = _mm_fnmadd_ps(b, _mm_set1_ps(oy), t);
    let t = _mm_fnmadd_ps(b, down, t);
    let t = twice(_mm_fmadd_ps(c, right, t));
    // Half of a register = row of cells, place in the half = column.
    let column = _mm256_setr_ps(0.0, 8.0, 16.0, 24.0, 0.0, 8.0, 16.0, 24.0);
    let up = [_mm256_setr_ps(-0.0, -0.0, -0.0, -0.0, -1.0, -1.0, -1.0, -1.0), _mm256_setr_ps(-2.0, -2.0, -2.0, -2.0, -3.0, -3.0, -3.0, -3.0)];
    let b6 = twice(_mm_mul_ps(_mm_set1_ps(6.0), b));
    let (ak, ck) = (spread(twice(a)), spread(twice(minus_c)));
    let edges: [__m256; 4] = each!(k => _mm256_fmadd_ps(column, ck[k], ak[k]));
    let (near, far) = (spread(_mm256_fmadd_ps(b6, up[0], t)), spread(_mm256_fmadd_ps(b6, up[1], t)));
    let reached = _mm256_movemask_ps(inside(&near, &edges)) as u32 | (_mm256_movemask_ps(inside(&far, &edges)) as u32) << 8;
    // The bounds: columns and rows of cells the triangle's box reaches.
    let [x0, x1, y0, y1] = spread4(d);
    let o = _mm_set1_ps(ox);
    let columns = _mm_and_ps(_mm_cmp_ps::<LT>(x0, _mm_add_ps(o, _mm_setr_ps(8.0, 16.0, 24.0, 32.0))), _mm_cmp_ps::<LT>(_mm_add_ps(o, _mm_setr_ps(0.0, 8.0, 16.0, 24.0)), x1));
    let o = _mm_set1_ps(oy);
    let lines = _mm_and_ps(_mm_cmp_ps::<LT>(y0, _mm_add_ps(o, _mm_setr_ps(6.0, 12.0, 18.0, 24.0))), _mm_cmp_ps::<LT>(_mm_add_ps(o, _mm_setr_ps(0.0, 6.0, 12.0, 18.0)), y1));
    let (columns, lines) = (_mm_movemask_ps(columns) as u32, _mm_movemask_ps(lines) as u32);
    let mut boxed = 0u32;
    for j in 0..4 {
        if lines & 1 << j != 0 {
            boxed |= columns << (4 * j);
        }
    }
    reached & boxed
}

/// The title's large rasteriser; see `scalar::large`.
///
/// # Safety
/// As [`small`].
#[target_feature(enable = "avx2,fma")]
pub unsafe fn large(list: *const u16, count: usize, records: *const Record, tile: *mut f32, origin: [f32; 2]) {
    let [ox, oy] = origin;
    let sign = _mm_set1_ps(-0.0);
    let sx = _mm_add_ps(_mm_set1_ps(ox), _mm_setr_ps(0.0, 0.5, 0.0, 0.5));
    let sy = _mm_sub_ps(_mm_setr_ps(-0.0, -0.0, -0.5, -0.5), _mm_set1_ps(oy));
    // The cell's eight pixels, two a register.
    let pixels: [__m256; 4] = each!(h => { let p = (2 * h) as f32; _mm256_setr_ps(p, p, p, p, p + 1.0, p + 1.0, p + 1.0, p + 1.0) });
    for n in 0..count {
        // SAFETY: by contract.
        let [a, b, c, d] = unsafe { terms(records.add(usize::from(*list.add(n)))) };
        let mut todo = cells(a, b, c, d, origin);
        if todo == 0 {
            continue;
        }
        let (bk, ck) = (spread4(b), spread4(c));
        let minus_b = spread(twice(_mm_xor_ps(b, sign)));
        let minus_c = twice(_mm_xor_ps(c, sign));
        // Per term the four samples' thresholds, then one more -B a row.
        let mut row: [__m256; 4] = each!(k => twice(_mm_fmadd_ps(sy, bk[k], _mm_mul_ps(sx, ck[k]))));
        let mut rows = [row; 6];
        for both in &mut rows[1..] {
            row = each!(k => _mm256_add_ps(row[k], minus_b[k]));
            *both = row;
        }
        while todo != 0 {
            let cell = todo.trailing_zeros() as usize;
            todo &= todo - 1;
            let (i, j) = (cell % 4, cell / 4);
            let base = twice(_mm_fnmadd_ps(_mm_set1_ps((8 * i) as f32), c, _mm_fmadd_ps(b, _mm_set1_ps((6 * j) as f32), a)));
            // SAFETY: the cell's 6 rows of 8 pixels are inside the tile.
            let at = unsafe { tile.add(6 * j * ROW + 8 * i * 4) };
            // Two pixels' columns at a time, down the six rows: the four
            // terms of one register's samples stay in registers.
            for (h, pixels) in pixels.iter().enumerate() {
                let edges = spread(_mm256_fmadd_ps(minus_c, *pixels, base));
                for (r, row) in rows.iter().enumerate() {
                    // SAFETY: as above.
                    unsafe { put(at.add(r * ROW + 8 * h), inside(row, &edges), _mm256_sub_ps(edges[3], row[3])) };
                }
            }
        }
    }
}
