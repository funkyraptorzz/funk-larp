//! FUNK 2 signature visual sauce ported cleanly to native egui:
//! 1. Animated calligraphic teal ribbon background (`paint_ribbon_bg`)
//! 2. Slanted 3-bar FUNK brand mark for the sidebar (`paint_brand_mark`)
//! 3. Animated `FUNK 3` hero wordmark with breathing teal glow & sweeping diagonal sheen (`paint_wordmark`)

use std::f32::consts::{PI, TAU};

use eframe::egui::{Color32, Mesh, Painter, Pos2, Rect, Shape, Stroke, Vec2, pos2, vec2};

use crate::theme::{ACCENT, col};

// ---- 1. Animated Calligraphic Teal Ribbon Background ------------------------------------------------------------

struct Spine {
    p: [f32; 8],
    w: f32,
    n: usize,
    ph: f32,
}

/// Exact 3 drifting cubic Bézier spines from FUNK 2's `ribbon.js`.
const SPINES: [Spine; 3] = [
    // Main S-sweep: rises from the lower left, turns, leaves at the top right.
    Spine { p: [0.10, 1.12, 0.64, 0.98, 0.30, -0.04, 1.00, -0.10], w: 0.082, n: 8, ph: 0.0 },
    // Lower swoop: enters mid-left, dives and runs out to the right.
    Spine { p: [0.10, 0.58, 0.40, 0.30, 0.56, 1.00, 1.04, 0.66], w: 0.058, n: 6, ph: 2.1 },
    // Upper thin sweep, a quieter counter-line.
    Spine { p: [0.24, -0.06, 0.30, 0.34, 0.70, 0.54, 1.04, 0.20], w: 0.040, n: 5, ph: 4.3 },
];

const RIBBON_STEPS: usize = 64;
const SWIRL_STEPS: usize = 28;
const SWIRL_RGB: [u8; 3] = [19, 27, 34];

#[inline]
fn cubic_bez(p: &[f32; 8], t: f32) -> (f32, f32) {
    let u = 1.0 - t;
    let a = u * u * u;
    let b = 3.0 * u * u * t;
    let c = 3.0 * u * t * t;
    let d = t * t * t;
    (
        a * p[0] + b * p[2] + c * p[4] + d * p[6],
        a * p[1] + b * p[3] + c * p[5] + d * p[7],
    )
}

#[inline]
fn smoothstep(edge0: f32, edge1: f32, x: f32) -> f32 {
    let t = ((x - edge0) / (edge1 - edge0)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// Paints the FUNK 2 calligraphic teal ribbon background over `r` at animation time `time` (seconds).
/// Faint tonal dark swirls sit behind 3 drifting cubic Bézier strand bundles, strongest in the top hero
/// area (~14%–26% opacity) and fading subtly below so settings rows and text stay razor-sharp.
pub fn paint_ribbon_bg(p: &Painter, r: Rect, time: f32) {
    if r.width() < 2.0 || r.height() < 2.0 {
        return;
    }

    // Keep the ribbon's graceful sweeping aspect ratio anchored to the top of the main surface.
    let w = r.width();
    let h = (r.height() * 0.72).clamp(320.0, 560.0).min(w * 0.74).max(260.0);
    let band = Rect::from_min_size(r.min, vec2(w, h));

    // Faint tonal dark swirls (from ribbon.js static matte ground, lines 74–87).
    paint_tonal_swirls(p, band);

    // 3 drifting calligraphic teal ribbon bundles rendered as AA-feathered triangle strips.
    let feather = 0.85 / p.pixels_per_point().max(1.0);
    let mut mesh = Mesh::default();

    for (si, s) in SPINES.iter().enumerate() {
        let mut pts = [0.0f32; 8];
        for i in 0..8 {
            let amp = if i % 2 == 1 { 0.018 } else { 0.012 };
            let freq = 0.21 + 0.05 * ((i + si) % 4) as f32;
            pts[i] = s.p[i] + amp * (time * freq + i as f32 * 1.7 + s.ph).sin();
        }
        // Subtle per-spine base alpha: main S-sweep richest, counter-line quieter.
        let spine_alpha = match si {
            0 => 0.24,
            1 => 0.19,
            _ => 0.15,
        };
        for k in 0..s.n {
            append_strand(&mut mesh, s, k, &pts, band, r, time, spine_alpha, feather);
        }
    }

    if !mesh.vertices.is_empty() {
        p.add(Shape::mesh(mesh));
    }
}

fn paint_tonal_swirls(p: &Painter, band: Rect) {
    let sx = band.width() / 1200.0;
    let sy = band.height() / 440.0;
    let map = |x: f32, y: f32| pos2(band.left() + x * sx, band.top() + y * sy);
    let widths = [1.5f32, 3.0, 1.0, 6.0, 2.0, 1.0, 2.0];

    for i in 0..18 {
        let fi = i as f32;
        let n = fi * 8.0 + 9.0 * (fi * 0.96).sin();
        let lw = (widths[i % 7] * sx.min(sy).clamp(0.65, 1.2)).max(0.8);
        let stroke = Stroke::new(lw, col(SWIRL_RGB, 0.55));

        let c1 = [280.0 + n * 2.0, -70.0, 660.0 + n * 2.0, 77.0, 102.0 + n * 2.0, 254.0 + n, 470.0 + n * 1.5, 255.0 + n * 0.7];
        let c2 = [470.0 + n * 1.5, 255.0 + n * 0.7, 890.0, 256.0 + n * 0.7, 814.0, 510.0, 1260.0, 128.0 + n];
        let mut pts1 = Vec::with_capacity(SWIRL_STEPS * 2 + 1);
        for j in 0..=SWIRL_STEPS {
            let (x, y) = cubic_bez(&c1, j as f32 / SWIRL_STEPS as f32);
            pts1.push(map(x, y));
        }
        for j in 1..=SWIRL_STEPS {
            let (x, y) = cubic_bez(&c2, j as f32 / SWIRL_STEPS as f32);
            pts1.push(map(x, y));
        }
        p.add(Shape::line(pts1, stroke));

        let c3 = [-50.0, 410.0 + n, 300.0, 220.0 + n, 635.0, 677.0 + n, 915.0 + n, 420.0 - n * 0.18];
        let c4 = [915.0 + n, 420.0 - n * 0.18, 1050.0 + n, 300.0 - n * 0.25, 1165.0, 372.0 + n * 0.9, 1280.0, 200.0 + n];
        let mut pts2 = Vec::with_capacity(SWIRL_STEPS * 2 + 1);
        for j in 0..=SWIRL_STEPS {
            let (x, y) = cubic_bez(&c3, j as f32 / SWIRL_STEPS as f32);
            pts2.push(map(x, y));
        }
        for j in 1..=SWIRL_STEPS {
            let (x, y) = cubic_bez(&c4, j as f32 / SWIRL_STEPS as f32);
            pts2.push(map(x, y));
        }
        p.add(Shape::line(pts2, stroke));
    }
}

#[allow(clippy::too_many_arguments)]
fn append_strand(
    mesh: &mut Mesh,
    s: &Spine,
    k: usize,
    pts: &[f32; 8],
    band: Rect,
    surface: Rect,
    time: f32,
    spine_alpha: f32,
    feather: f32,
) {
    let w = band.width();
    let h = band.height();
    let side = if k % 2 == 1 { 1.0f32 } else { -1.0f32 };
    let rank = k.div_ceil(2) as f32;
    let width = if k > 0 { s.w * h * (0.34 / rank + 0.04) } else { s.w * h };
    // Main ribbon slightly bolder than peeling outer hairlines.
    let k_alpha = if k == 0 { 1.0 } else { (0.86 - 0.06 * rank).clamp(0.58, 0.85) };

    let base_idx = mesh.vertices.len() as u32;

    for i in 0..=RIBBON_STEPS {
        let t = i as f32 / RIBBON_STEPS as f32;
        let (cx, cy) = cubic_bez(pts, t);
        let (dx, dy) = if t > 0.996 {
            let (px, py) = cubic_bez(pts, t - 0.004);
            (cx - px, cy - py)
        } else {
            let (nx_p, ny_p) = cubic_bez(pts, (t + 0.004).min(1.0));
            (nx_p - cx, ny_p - cy)
        };
        let len = (dx * w).hypot(dy * h).max(1e-5);
        let nx = -dy * h / len;
        let ny = dx * w / len;

        let env = (PI * t.powf(0.9)).sin().max(0.0).powf(0.85);
        let swell = 1.0 + 0.28 * (TAU * (1.3 * t + k as f32 * 0.21) - time * 0.35 + s.ph).sin();
        let hw = width * env * swell * 0.5;
        let fan = 0.5 + 0.5 * (2.0 * t - 1.0).abs().powf(1.25);
        let off = if k > 0 { side * s.w * h * (0.5 + 0.4 * rank) * fan } else { 0.0 };

        let px = band.left() + cx * w;
        let py = band.top() + cy * h;

        // Vertical fade: richest in the top hero area, fading softly below so settings rows stay crisp.
        let v_norm = ((py - surface.top()) / surface.height().max(1.0)).clamp(0.0, 1.0);
        let y_fade = 1.0 - 0.62 * smoothstep(0.32, 0.92, v_norm);
        let alpha = (spine_alpha * k_alpha * y_fade).clamp(0.0, 0.28);
        let c = col(ACCENT, alpha);

        let ol = pos2(px + nx * (off + hw + feather), py + ny * (off + hw + feather));
        let il = pos2(px + nx * (off + hw), py + ny * (off + hw));
        let ir = pos2(px + nx * (off - hw), py + ny * (off - hw));
        let or = pos2(px + nx * (off - hw - feather), py + ny * (off - hw - feather));

        mesh.colored_vertex(ol, Color32::TRANSPARENT);
        mesh.colored_vertex(il, c);
        mesh.colored_vertex(ir, c);
        mesh.colored_vertex(or, Color32::TRANSPARENT);
    }

    for i in 0..RIBBON_STEPS as u32 {
        let a = base_idx + i * 4;
        let b = base_idx + (i + 1) * 4;
        // Left AA feather strip
        mesh.add_triangle(a, a + 1, b + 1);
        mesh.add_triangle(a, b + 1, b);
        // Solid core strip
        mesh.add_triangle(a + 1, a + 2, b + 2);
        mesh.add_triangle(a + 1, b + 2, b + 1);
        // Right AA feather strip
        mesh.add_triangle(a + 2, a + 3, b + 3);
        mesh.add_triangle(a + 2, b + 3, b + 2);
    }
}

// ---- 2. Slanted 3-Bar FUNK Brand Mark (Sidebar) -----------------------------------------------------------------

/// Exact 3 slanted parallel bars from FUNK 2's `index.html` line 7 (`viewBox="0 0 40 34"`).
const BRAND_BARS: [[(f32, f32); 4]; 3] = [
    [(9.0, 1.0), (40.0, 1.0), (37.0, 9.0), (6.0, 9.0)],
    [(5.0, 13.0), (31.0, 13.0), (28.0, 21.0), (2.0, 21.0)],
    [(1.0, 25.0), (13.0, 25.0), (10.0, 33.0), (-2.0, 33.0)],
];

/// Paints the slanted 3-bar FUNK brand mark into `r`, with a subtle teal glow behind the bars.
pub fn paint_brand_mark(p: &Painter, r: Rect) {
    if r.width() < 2.0 || r.height() < 2.0 {
        return;
    }

    // Subtle soft teal glow behind the bars.
    soft_glow(p, r.center() + vec2(1.0, 0.0), vec2(r.width() * 0.92, r.height() * 0.85), col(ACCENT, 0.24));

    let fill = col(ACCENT, 1.0);
    for bar in BRAND_BARS {
        let pts: Vec<Pos2> = bar
            .iter()
            .map(|&(vx, vy)| {
                // SVG transform="translate(2) scale(.95 1)" inside viewBox 0 0 40 34
                let tx = vx * 0.95 + 2.0;
                pos2(r.left() + tx / 40.0 * r.width(), r.top() + vy / 34.0 * r.height())
            })
            .collect();
        p.add(Shape::convex_polygon(pts, fill, Stroke::NONE));
    }
}

// ---- 3. Animated `FUNK 3` Hero Wordmark -------------------------------------------------------------------------

/// Aspect ratio of the `442 x 83` wordmark viewBox.
pub const WORDMARK_ASPECT: f32 = 442.0 / 83.0;

/// `-tan(13 deg)` for `transform="translate(18 2) skewX(-13)"`.
const SKEW_X: f32 = -0.230_868_19;
const WORDMARK_INK: [u8; 3] = [234, 241, 246];
const GLOW_CYAN: [u8; 3] = [112, 242, 216]; // #70f2d8

#[inline]
fn quad_bez(p0: (f32, f32), p1: (f32, f32), p2: (f32, f32), t: f32) -> (f32, f32) {
    let u = 1.0 - t;
    (
        u * u * p0.0 + 2.0 * u * t * p1.0 + t * t * p2.0,
        u * u * p0.1 + 2.0 * u * t * p1.1 + t * t * p2.1,
    )
}

#[inline]
fn wordmark_pt(r: Rect, x: f32, y: f32) -> (Pos2, f32, f32) {
    let sx = x + y * SKEW_X + 18.0;
    let sy = y + 2.0;
    let pos = pos2(r.left() + sx / 442.0 * r.width(), r.top() + sy / 83.0 * r.height());
    (pos, sx, sy)
}

/// Paints the bold slanted `FUNK 3` vector wordmark inside `r` at animation time `time` (seconds):
/// - Crisp white-silver slanted `FUNK` polygons matching FUNK 2's exact geometry
/// - Signature teal `3` (`#14c2a3`) with a breathing soft cyan-teal outer glow (`#70f2d8`)
/// - Periodic sweeping diagonal light sheen every ~4.5 seconds, clipped strictly to the wordmark letters
pub fn paint_wordmark(p: &Painter, r: Rect, time: f32) {
    if r.width() < 4.0 || r.height() < 4.0 {
        return;
    }

    // 1. Breathing soft cyan-teal outer glow behind the `3`.
    // At t = 0.0 (static/test frames), breath is ~0.68 so the signature glow is clearly present.
    let breath = 0.38 + 0.62 * (0.5 + 0.5 * (time * 1.45).sin());
    let (c_top, _, _) = wordmark_pt(r, 386.0, 22.0);
    let (c_bot, _, _) = wordmark_pt(r, 386.0, 58.0);
    let (c_mid, _, _) = wordmark_pt(r, 388.0, 40.0);
    let rx = r.width() * 0.115;
    let ry = r.height() * 0.54;
    soft_glow(p, c_mid, vec2(rx * 1.25, ry * 1.15), col(ACCENT, 0.24 * breath));
    soft_glow(p, c_top, vec2(rx * 0.85, ry * 0.68), col(GLOW_CYAN, 0.18 * breath));
    soft_glow(p, c_bot, vec2(rx * 0.85, ry * 0.68), col(GLOW_CYAN, 0.18 * breath));

    // 2. Crisp white-silver `FUNK` + teal `3` base geometry.
    let funk_col = col(WORDMARK_INK, 1.0);
    let three_col = col(ACCENT, 1.0);
    let mut base_mesh = Mesh::default();
    build_funk(&mut base_mesh, r, |_, _| funk_col);
    build_three(&mut base_mesh, r, |_, _| three_col);
    p.add(Shape::mesh(base_mesh));

    // 3. Subtle breathing inner highlight on the `3` (matches `.word-glow` `#70f2d8` fill pulse).
    let glow_a = 0.16 * breath;
    if glow_a > 0.01 {
        let mut glow_mesh = Mesh::default();
        let gc = col(GLOW_CYAN, glow_a);
        build_three(&mut glow_mesh, r, |_, _| gc);
        p.add(Shape::mesh(glow_mesh));
    }

    // 4. Periodic sweeping diagonal light sheen every 4.5 s, clipped strictly to the wordmark polygons.
    let cycle = time.rem_euclid(4.5);
    const SWEEP_START: f32 = 0.65;
    const SWEEP_DUR: f32 = 0.78;
    if cycle >= SWEEP_START && cycle <= SWEEP_START + SWEEP_DUR {
        let u = smoothstep(0.0, 1.0, (cycle - SWEEP_START) / SWEEP_DUR);
        let center = -0.20 + 1.42 * u;
        let half_w = 0.135;
        let mut sheen_mesh = Mesh::default();
        let sheen_color = |sx: f32, sy: f32| {
            // Diagonal axis aligned with 105deg CSS gradient.
            let diag = (sx - sy * 0.27) / 442.0;
            let d = (diag - center) / half_w;
            if d.abs() >= 1.0 {
                Color32::TRANSPARENT
            } else {
                let fall = (1.0 - d * d).powi(2);
                let core = (1.0 - (d * 2.1).abs()).clamp(0.0, 1.0);
                // Blend from soft mint-white (#bcfff2) at edges to bright white-cyan (#f2fffc) at core.
                let rr = (188.0 + (242.0 - 188.0) * core) as u8;
                let gg = 255u8;
                let bb = (242.0 + (252.0 - 242.0) * core) as u8;
                let aa = (fall * 0.76 * 255.0).round().clamp(0.0, 255.0) as u8;
                Color32::from_rgba_unmultiplied(rr, gg, bb, aa)
            }
        };
        build_funk(&mut sheen_mesh, r, sheen_color);
        build_three(&mut sheen_mesh, r, sheen_color);
        p.add(Shape::mesh(sheen_mesh));
    }
}

/// Appends a subdivided quad (for smooth per-vertex sheen interpolation across wide letter bars).
fn push_quad(
    mesh: &mut Mesh,
    r: Rect,
    p00: (f32, f32),
    p10: (f32, f32),
    p11: (f32, f32),
    p01: (f32, f32),
    nx: usize,
    ny: usize,
    color_at: &impl Fn(f32, f32) -> Color32,
) {
    let base = mesh.vertices.len() as u32;
    let stride = (nx + 1) as u32;
    for j in 0..=ny {
        let v = j as f32 / ny as f32;
        let lx = p00.0 + (p01.0 - p00.0) * v;
        let ly = p00.1 + (p01.1 - p00.1) * v;
        let rx = p10.0 + (p11.0 - p10.0) * v;
        let ry = p10.1 + (p11.1 - p10.1) * v;
        for i in 0..=nx {
            let u = i as f32 / nx as f32;
            let x = lx + (rx - lx) * u;
            let y = ly + (ry - ly) * u;
            let (pos, sx, sy) = wordmark_pt(r, x, y);
            mesh.colored_vertex(pos, color_at(sx, sy));
        }
    }
    for j in 0..ny as u32 {
        for i in 0..nx as u32 {
            let a = base + j * stride + i;
            let b = a + 1;
            let c = a + stride + 1;
            let d = a + stride;
            mesh.add_triangle(a, b, c);
            mesh.add_triangle(a, c, d);
        }
    }
}

/// Appends a subdivided curved ribbon strip between two quadratic Bézier curves.
#[allow(clippy::too_many_arguments)]
fn push_curve_strip(
    mesh: &mut Mesh,
    r: Rect,
    outer: [(f32, f32); 3],
    inner: [(f32, f32); 3],
    steps: usize,
    color_at: &impl Fn(f32, f32) -> Color32,
) {
    let base = mesh.vertices.len() as u32;
    for i in 0..=steps {
        let t = i as f32 / steps as f32;
        let o = quad_bez(outer[0], outer[1], outer[2], t);
        let n = quad_bez(inner[0], inner[1], inner[2], t);
        let m = ((o.0 + n.0) * 0.5, (o.1 + n.1) * 0.5);
        for &(x, y) in &[o, m, n] {
            let (pos, sx, sy) = wordmark_pt(r, x, y);
            mesh.colored_vertex(pos, color_at(sx, sy));
        }
    }
    for i in 0..steps as u32 {
        let a = base + i * 3;
        let b = base + (i + 1) * 3;
        mesh.add_triangle(a, a + 1, b + 1);
        mesh.add_triangle(a, b + 1, b);
        mesh.add_triangle(a + 1, a + 2, b + 2);
        mesh.add_triangle(a + 1, b + 2, b + 1);
    }
}

/// Exact bold italic `F U N K` geometry from FUNK 2's `index.html` lines 15–18.
fn build_funk(mesh: &mut Mesh, r: Rect, color_at: impl Fn(f32, f32) -> Color32) {
    // F: M0 0 H74 V19 H24 V31 H64 V49 H24 V79 H0 Z
    push_quad(mesh, r, (0.0, 0.0), (24.0, 0.0), (24.0, 79.0), (0.0, 79.0), 2, 4, &color_at);
    push_quad(mesh, r, (24.0, 0.0), (74.0, 0.0), (74.0, 19.0), (24.0, 19.0), 4, 2, &color_at);
    push_quad(mesh, r, (24.0, 31.0), (64.0, 31.0), (64.0, 49.0), (24.0, 49.0), 3, 2, &color_at);

    // U: M79 0 H103 V52 Q103 60 111 60 H123 Q131 60 131 52 V0 H155 V54 Q155 79 130 79 H103 Q79 79 79 55 Z
    push_quad(mesh, r, (79.0, 0.0), (103.0, 0.0), (103.0, 52.0), (79.0, 55.0), 2, 3, &color_at);
    push_curve_strip(mesh, r, [(79.0, 55.0), (79.0, 79.0), (103.0, 79.0)], [(103.0, 52.0), (103.0, 60.0), (111.0, 60.0)], 8, &color_at);
    push_quad(mesh, r, (111.0, 60.0), (123.0, 60.0), (130.0, 79.0), (103.0, 79.0), 2, 2, &color_at);
    push_curve_strip(mesh, r, [(130.0, 79.0), (155.0, 79.0), (155.0, 54.0)], [(123.0, 60.0), (131.0, 60.0), (131.0, 52.0)], 8, &color_at);
    push_quad(mesh, r, (131.0, 0.0), (155.0, 0.0), (155.0, 54.0), (131.0, 52.0), 2, 3, &color_at);

    // N: M162 0 H186 L217 42 V0 H240 V79 H217 L185 36 V79 H162 Z
    push_quad(mesh, r, (162.0, 0.0), (185.0, 0.0), (185.0, 79.0), (162.0, 79.0), 2, 4, &color_at);
    push_quad(mesh, r, (185.0, 0.0), (186.0, 0.0), (217.0, 42.0), (185.0, 36.0), 2, 2, &color_at);
    push_quad(mesh, r, (185.0, 36.0), (217.0, 42.0), (217.0, 79.0), (185.0, 36.0), 2, 2, &color_at);
    push_quad(mesh, r, (217.0, 0.0), (240.0, 0.0), (240.0, 79.0), (217.0, 79.0), 2, 4, &color_at);

    // K: M247 0 H271 V29 L297 0 H326 L289 38 L324 79 H294 L271 50 V79 H247 Z
    push_quad(mesh, r, (247.0, 0.0), (271.0, 0.0), (271.0, 79.0), (247.0, 79.0), 2, 4, &color_at);
    push_quad(mesh, r, (271.0, 29.0), (297.0, 0.0), (326.0, 0.0), (289.0, 38.0), 3, 2, &color_at);
    push_quad(mesh, r, (271.0, 29.0), (289.0, 38.0), (271.0, 50.0), (271.0, 38.0), 2, 2, &color_at);
    push_quad(mesh, r, (271.0, 50.0), (289.0, 38.0), (324.0, 79.0), (294.0, 79.0), 3, 2, &color_at);
}

/// Bold slanted geometric `3` matching the stroke weight and squircle curves of FUNK 2's wordmark.
fn build_three(mesh: &mut Mesh, r: Rect, color_at: impl Fn(f32, f32) -> Color32) {
    // Top bar
    push_quad(mesh, r, (348.0, 0.0), (394.0, 0.0), (388.0, 18.0), (348.0, 18.0), 3, 2, &color_at);
    // Upper-right bowl
    push_curve_strip(mesh, r, [(394.0, 0.0), (420.0, 0.0), (420.0, 20.0)], [(388.0, 18.0), (397.0, 18.0), (397.0, 25.0)], 8, &color_at);
    // Upper-to-waist pinch
    push_curve_strip(mesh, r, [(420.0, 20.0), (420.0, 36.0), (401.0, 39.5)], [(397.0, 25.0), (397.0, 32.0), (387.0, 32.0)], 8, &color_at);
    // Middle crossbar + waist hub (two seamless quads sharing the middle spine)
    push_quad(mesh, r, (365.0, 32.0), (387.0, 32.0), (401.0, 39.5), (365.0, 39.5), 2, 1, &color_at);
    push_quad(mesh, r, (365.0, 39.5), (401.0, 39.5), (387.0, 47.0), (365.0, 47.0), 2, 1, &color_at);
    // Waist-to-lower bowl
    push_curve_strip(mesh, r, [(401.0, 39.5), (421.0, 43.0), (421.0, 58.0)], [(387.0, 47.0), (397.0, 47.0), (397.0, 54.0)], 8, &color_at);
    // Lower-right bowl
    push_curve_strip(mesh, r, [(421.0, 58.0), (421.0, 79.0), (395.0, 79.0)], [(397.0, 54.0), (397.0, 61.0), (388.0, 61.0)], 8, &color_at);
    // Bottom bar
    push_quad(mesh, r, (346.0, 61.0), (388.0, 61.0), (395.0, 79.0), (346.0, 79.0), 3, 2, &color_at);
}

/// Soft radial glow ellipse fading smoothly from `c` at `centre` to transparent at `radii`.
fn soft_glow(p: &Painter, centre: Pos2, radii: Vec2, c: Color32) {
    const SEGMENTS: u32 = 32;
    const RINGS: u32 = 6;
    let mut m = Mesh::default();
    m.colored_vertex(centre, c);
    for k in 1..=RINGS {
        let f = k as f32 / RINGS as f32;
        let left = 1.0 - f;
        let ck = c.gamma_multiply(left * left * (3.0 - 2.0 * left));
        for s in 0..SEGMENTS {
            let ang = s as f32 / SEGMENTS as f32 * TAU;
            m.colored_vertex(centre + vec2(ang.cos() * radii.x * f, ang.sin() * radii.y * f), ck);
        }
    }
    let at = |k: u32, s: u32| 1 + (k - 1) * SEGMENTS + s % SEGMENTS;
    for s in 0..SEGMENTS {
        m.add_triangle(0, at(1, s), at(1, s + 1));
        for k in 1..RINGS {
            m.add_triangle(at(k, s), at(k + 1, s), at(k + 1, s + 1));
            m.add_triangle(at(k, s), at(k + 1, s + 1), at(k, s + 1));
        }
    }
    p.add(Shape::mesh(m));
}

#[cfg(test)]
mod tests {
    use super::*;
    use eframe::egui;

    #[test]
    fn sauce_renders_cleanly_at_static_and_animated_times() {
        let ctx = egui::Context::default();
        for t in [0.0f32, 1.0, 5.2] {
            let mut out = ctx.run_ui(egui::RawInput::default(), |ui| {
                let p = ui.painter();
                paint_ribbon_bg(p, Rect::from_min_size(pos2(0.0, 0.0), vec2(720.0, 760.0)), t);
                paint_brand_mark(p, Rect::from_min_size(pos2(16.0, 9.0), vec2(26.0, 22.0)));
                paint_wordmark(p, Rect::from_min_size(pos2(40.0, 60.0), vec2(290.0, 54.0)), t);
            });
            out.textures_delta.clear();
            assert!(!out.shapes.is_empty(), "expected shapes at t={t}");
        }
    }
}
