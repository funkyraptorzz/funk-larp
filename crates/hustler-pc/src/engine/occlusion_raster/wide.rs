//! The two rasterisers in 512-bit registers: sixteen samples an operation
//! where the title does eight, the three edge tests chained in a mask
//! register. Lane by lane it is the title's arithmetic (see `scalar`): the
//! same fused forms, the same chains of additions, a zeroing mask before the
//! `max` and the old sample as the `max`'s first operand.
//!
//! Each of the two entries leaves the processor's extended state as the
//! title's own 256-bit code leaves it: the upper halves of the first sixteen
//! registers cleared (the compiler's `vzeroupper` on leaving a function of
//! this target feature) and, by [`rest`], the sixteen registers and the mask
//! registers only AVX-512 has set to zero, so that a thread which ran this
//! has no more state for the system to save at a switch than before.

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
#[target_feature(enable = "avx512f")]
unsafe fn terms(record: *const Record) -> [__m128; 4] {
    let at = record.cast::<f32>();
    // SAFETY: four 16-byte fields of the record.
    unsafe { [_mm_loadu_ps(at), _mm_loadu_ps(at.add(4)), _mm_loadu_ps(at.add(8)), _mm_loadu_ps(at.add(12))] }
}

/// Term `k` of each lane's four in all four places of the lane.
#[inline]
#[target_feature(enable = "avx512f")]
fn spread(v: __m512) -> [__m512; 4] {
    [_mm512_shuffle_ps::<0x00>(v, v), _mm512_shuffle_ps::<0x55>(v, v), _mm512_shuffle_ps::<0xAA>(v, v), _mm512_shuffle_ps::<0xFF>(v, v)]
}

/// The same for one 128-bit value.
#[inline]
#[target_feature(enable = "avx512f")]
fn spread4(v: __m128) -> [__m128; 4] {
    [_mm_shuffle_ps::<0x00>(v, v), _mm_shuffle_ps::<0x55>(v, v), _mm_shuffle_ps::<0xAA>(v, v), _mm_shuffle_ps::<0xFF>(v, v)]
}

/// The three edge tests of sixteen samples: row thresholds less than the
/// pixels' edge values.
#[inline]
#[target_feature(enable = "avx512f")]
fn inside(row: &[__m512; 4], edges: &[__m512; 4]) -> __mmask16 {
    let k = _mm512_cmp_ps_mask::<LT>(row[0], edges[0]);
    let k = _mm512_mask_cmp_ps_mask::<LT>(k, row[1], edges[1]);
    _mm512_mask_cmp_ps_mask::<LT>(k, row[2], edges[2])
}

/// `max(old, value)` into sixteen samples; `value` is already +0.0 where the
/// tests failed.
///
/// # Safety
/// `at` is sixteen writable samples.
#[inline]
#[target_feature(enable = "avx512f")]
unsafe fn put(at: *mut f32, value: __m512) {
    // SAFETY: by contract.
    unsafe { _mm512_storeu_ps(at, _mm512_max_ps(_mm512_loadu_ps(at), value)) }
}

/// Zeroes what only AVX-512 has: registers 16 to 31 and the mask registers.
/// A processor that tracks its state then reports them as not in use.
#[inline]
#[target_feature(enable = "avx512f")]
fn rest() {
    // SAFETY: registers only, all declared as written.
    unsafe {
        core::arch::asm!(
            "vpxord xmm16, xmm16, xmm16", "vpxord xmm17, xmm17, xmm17", "vpxord xmm18, xmm18, xmm18", "vpxord xmm19, xmm19, xmm19",
            "vpxord xmm20, xmm20, xmm20", "vpxord xmm21, xmm21, xmm21", "vpxord xmm22, xmm22, xmm22", "vpxord xmm23, xmm23, xmm23",
            "vpxord xmm24, xmm24, xmm24", "vpxord xmm25, xmm25, xmm25", "vpxord xmm26, xmm26, xmm26", "vpxord xmm27, xmm27, xmm27",
            "vpxord xmm28, xmm28, xmm28", "vpxord xmm29, xmm29, xmm29", "vpxord xmm30, xmm30, xmm30", "vpxord xmm31, xmm31, xmm31",
            "kxorw k0, k0, k0", "kxorw k1, k1, k1", "kxorw k2, k2, k2", "kxorw k3, k3, k3",
            "kxorw k4, k4, k4", "kxorw k5, k5, k5", "kxorw k6, k6, k6", "kxorw k7, k7, k7",
            out("zmm16") _, out("zmm17") _, out("zmm18") _, out("zmm19") _, out("zmm20") _, out("zmm21") _, out("zmm22") _, out("zmm23") _,
            out("zmm24") _, out("zmm25") _, out("zmm26") _, out("zmm27") _, out("zmm28") _, out("zmm29") _, out("zmm30") _, out("zmm31") _,
            out("k0") _, out("k1") _, out("k2") _, out("k3") _, out("k4") _, out("k5") _, out("k6") _, out("k7") _,
            options(nomem, nostack, preserves_flags),
        );
    }
}

/// The title's small rasteriser; see `scalar::small`.
///
/// # Safety
/// The processor has AVX-512F. `list` holds `count` record numbers, each
/// inside `records`; `tile` is a tile's [`TILE`] samples.
#[target_feature(enable = "avx512f")]
pub unsafe fn small(list: *const u16, count: usize, records: *const Record, tile: *mut f32, origin: [f32; 2]) {
    let [ox, oy] = origin;
    let s1 = _mm_setr_ps(0.0, 0.0, 0.5, 0.5);
    let s2 = _mm_setr_ps(0.0, 0.5, 0.0, 0.5);
    let low = _mm_setr_ps(ox, ox, oy, oy);
    let high = _mm_add_ps(low, _mm_setr_ps(28.0, 28.0, 20.0, 20.0));
    let sign = _mm_set1_ps(-0.0);
    let pixel = _mm512_setr_ps(0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0, 1.0, 2.0, 2.0, 2.0, 2.0, 3.0, 3.0, 3.0, 3.0);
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
        let (bk, ck) = (spread4(b), spread4(c));
        // Per term, the four samples' own offsets.
        let e: [__m128; 4] = each!(k => _mm_fnmadd_ps(s2, ck[k], _mm_mul_ps(s1, bk[k])));
        let base = _mm_fnmadd_ps(c, fx, _mm_fmadd_ps(b, fy, a));
        let minus_b = spread4(_mm_xor_ps(b, sign));
        let v = _mm512_fmadd_ps(_mm512_broadcast_f32x4(_mm_xor_ps(c, sign)), pixel, _mm512_broadcast_f32x4(base));
        let edges = spread(v);
        // SAFETY: rows y..y+4 and pixels x..x+4 are inside the tile.
        let at = unsafe { tile.add(y as usize * ROW + x as usize * 4) };
        let mut row: [__m128; 4] = each!(k => _mm_xor_ps(e[k], sign));
        let first: [__m512; 4] = each!(k => _mm512_broadcast_f32x4(row[k]));
        // SAFETY: as above.
        unsafe { put(at, _mm512_maskz_add_ps(inside(&first, &edges), edges[3], _mm512_broadcast_f32x4(e[3]))) };
        for r in 1..4 {
            row = if r == 1 { each!(k => _mm_sub_ps(minus_b[k], e[k])) } else { each!(k => _mm_add_ps(minus_b[k], row[k])) };
            let now: [__m512; 4] = each!(k => _mm512_broadcast_f32x4(row[k]));
            // SAFETY: as above.
            unsafe { put(at.add(r * ROW), _mm512_maskz_sub_ps(inside(&now, &edges), edges[3], now[3])) };
        }
    }
    rest();
}

/// The cells of the tile a triangle touches; see `scalar::cells`.
#[inline]
#[target_feature(enable = "avx512f")]
fn cells(a: __m128, b: __m128, c: __m128, d: __m128, origin: [f32; 2]) -> __mmask16 {
    let [ox, oy] = origin;
    let sign = _mm_set1_ps(-0.0);
    let (minus_b, minus_c) = (_mm_xor_ps(b, sign), _mm_xor_ps(c, sign));
    let right = _mm_and_ps(_mm_cmp_ps::<LT>(c, minus_c), _mm_set1_ps(8.0));
    let down = _mm_and_ps(_mm_cmp_ps::<NLT>(b, minus_b), _mm_set1_ps(6.0));
    let t = _mm_mul_ps(c, _mm_set1_ps(ox));
    let t = _mm_fnmadd_ps(b, _mm_set1_ps(oy), t);
    let t = _mm_fnmadd_ps(b, down, t);
    let t = _mm_fmadd_ps(c, right, t);
    // Lane = row of cells, place in the lane = column.
    let column = _mm512_setr_ps(0.0, 8.0, 16.0, 24.0, 0.0, 8.0, 16.0, 24.0, 0.0, 8.0, 16.0, 24.0, 0.0, 8.0, 16.0, 24.0);
    let up = _mm512_setr_ps(-0.0, -0.0, -0.0, -0.0, -1.0, -1.0, -1.0, -1.0, -2.0, -2.0, -2.0, -2.0, -3.0, -3.0, -3.0, -3.0);
    let b6 = _mm512_broadcast_f32x4(_mm_mul_ps(_mm_set1_ps(6.0), b));
    let rows = spread(_mm512_fmadd_ps(b6, up, _mm512_broadcast_f32x4(t)));
    let (ak, ck) = (spread(_mm512_broadcast_f32x4(a)), spread(_mm512_broadcast_f32x4(minus_c)));
    let edges: [__m512; 4] = each!(k => _mm512_fmadd_ps(column, ck[k], ak[k]));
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
    inside(&rows, &edges) & boxed as __mmask16
}

/// The title's large rasteriser; see `scalar::large`.
///
/// # Safety
/// As [`small`].
#[target_feature(enable = "avx512f")]
pub unsafe fn large(list: *const u16, count: usize, records: *const Record, tile: *mut f32, origin: [f32; 2]) {
    let [ox, oy] = origin;
    let sign = _mm_set1_ps(-0.0);
    let sx = _mm_add_ps(_mm_set1_ps(ox), _mm_setr_ps(0.0, 0.5, 0.0, 0.5));
    let sy = _mm_sub_ps(_mm_setr_ps(-0.0, -0.0, -0.5, -0.5), _mm_set1_ps(oy));
    let near = _mm512_setr_ps(0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0, 1.0, 2.0, 2.0, 2.0, 2.0, 3.0, 3.0, 3.0, 3.0);
    let far = _mm512_setr_ps(4.0, 4.0, 4.0, 4.0, 5.0, 5.0, 5.0, 5.0, 6.0, 6.0, 6.0, 6.0, 7.0, 7.0, 7.0, 7.0);
    for n in 0..count {
        // SAFETY: by contract.
        let [a, b, c, d] = unsafe { terms(records.add(usize::from(*list.add(n)))) };
        let mut todo = u32::from(cells(a, b, c, d, origin));
        if todo == 0 {
            continue;
        }
        let (bk, ck) = (spread4(b), spread4(c));
        let minus_b = spread4(_mm_xor_ps(b, sign));
        let minus_c = _mm512_broadcast_f32x4(_mm_xor_ps(c, sign));
        // Per term the four samples' thresholds, then one more -B a row.
        let mut row: [__m128; 4] = each!(k => _mm_fmadd_ps(sy, bk[k], _mm_mul_ps(sx, ck[k])));
        let mut rows = [[_mm512_setzero_ps(); 4]; 6];
        for (r, wide) in rows.iter_mut().enumerate() {
            if r != 0 {
                row = each!(k => _mm_add_ps(row[k], minus_b[k]));
            }
            *wide = each!(k => _mm512_broadcast_f32x4(row[k]));
        }
        while todo != 0 {
            let cell = todo.trailing_zeros() as usize;
            todo &= todo - 1;
            let (i, j) = (cell % 4, cell / 4);
            let base = _mm_fnmadd_ps(_mm_set1_ps((8 * i) as f32), c, _mm_fmadd_ps(b, _mm_set1_ps((6 * j) as f32), a));
            let base = _mm512_broadcast_f32x4(base);
            let (left, right) = (spread(_mm512_fmadd_ps(minus_c, near, base)), spread(_mm512_fmadd_ps(minus_c, far, base)));
            // SAFETY: the cell's 6 rows of 8 pixels are inside the tile.
            let at = unsafe { tile.add(6 * j * ROW + 8 * i * 4) };
            for (r, row) in rows.iter().enumerate() {
                // SAFETY: as above.
                unsafe {
                    put(at.add(r * ROW), _mm512_maskz_sub_ps(inside(row, &left), left[3], row[3]));
                    put(at.add(r * ROW + 16), _mm512_maskz_sub_ps(inside(row, &right), right[3], row[3]));
                }
            }
        }
    }
    rest();
}
