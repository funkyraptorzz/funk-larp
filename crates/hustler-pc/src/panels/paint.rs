//! A page as texels. Windows draws the words (GDI, in the letters of its own windows); the rest is done here.
use std::ptr::null_mut;

use windows_sys::Win32::Foundation::RECT;
use windows_sys::Win32::Graphics::Gdi::*;

use super::page::{ACCENT, COVERS, Colour, EDGE, GRID, How, Mark, Page, Shape, Side};

/// How round its corners are, in the height of its text.
const ROUND: f32 = 0.55;

/// Texels with room for words of Windows'.
pub(super) struct Canvas {
    dc: HDC,
    bitmap: HBITMAP,
    before: HGDIOBJ,
    texels: *mut u32,
    size: [usize; 2],
    /// The letters used so far: their height, whether they are bold.
    fonts: Vec<(i32, bool, HFONT)>,
    /// Whose letters they are.
    letters: &'static str,
}

impl Canvas {
    pub(super) fn new(size: [usize; 2]) -> Result<Canvas, String> {
        // SAFETY: plain creations; whatever one of them made goes with the canvas.
        unsafe {
            let dc = CreateCompatibleDC(null_mut());
            let mut canvas = Canvas { dc, bitmap: null_mut(), before: null_mut(), texels: null_mut(), size, fonts: Vec::new(), letters: super::words::letters() };
            let mut info: BITMAPINFO = std::mem::zeroed();
            info.bmiHeader = BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: size[0] as i32,
                // (Upside down for Windows: the first row is the top one.)
                biHeight: -(size[1] as i32),
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB,
                ..std::mem::zeroed()
            };
            let mut at = null_mut();
            canvas.bitmap = CreateDIBSection(dc, &info, DIB_RGB_COLORS, &mut at, null_mut(), 0);
            if dc.is_null() || canvas.bitmap.is_null() || at.is_null() {
                return Err(format!("Windows has no room for a panel of {}x{}", size[0], size[1]));
            }
            canvas.texels = at.cast();
            canvas.before = SelectObject(dc, canvas.bitmap);
            SetBkMode(dc, TRANSPARENT as i32);
            Ok(canvas)
        }
    }

    /// What Windows calls it.
    pub(super) fn dc(&self) -> HDC {
        self.dc
    }

    /// Its texels, once Windows has drawn what it was asked for.
    pub(super) fn texels(&mut self) -> &mut [u32] {
        // SAFETY: the bitmap's own memory, four bytes a texel; nobody else has it.
        unsafe {
            GdiFlush();
            std::slice::from_raw_parts_mut(self.texels, self.size[0] * self.size[1])
        }
    }

    fn font(&mut self, height: i32, bold: bool) -> HFONT {
        if let Some(&(.., font)) = self.fonts.iter().find(|f| (f.0, f.1) == (height, bold)) {
            return font;
        }
        let name: Vec<u16> = self.letters.encode_utf16().chain([0]).collect();
        let weight = if bold { FW_SEMIBOLD } else { FW_NORMAL } as i32;
        // SAFETY: a plain creation; the name ends with a nought.
        let font = unsafe {
            let (set, precision, clip) = (DEFAULT_CHARSET as u32, OUT_TT_PRECIS as u32, CLIP_DEFAULT_PRECIS as u32);
            CreateFontW(-height, 0, 0, 0, weight, 0, 0, 0, set, precision, clip, ANTIALIASED_QUALITY as u32, u32::from(DEFAULT_PITCH), name.as_ptr())
        };
        self.fonts.push((height, bold, font));
        font
    }

    fn words(&mut self, from: [f32; 2], to: [f32; 2], text: &str, height: f32, how: &How) {
        let font = self.font((height.round() as i32).max(1), how.bold);
        let wide: Vec<u16> = text.encode_utf16().collect();
        let mut room = RECT { left: from[0].round() as i32, top: from[1].round() as i32, right: to[0].round() as i32, bottom: to[1].round() as i32 };
        let side = match how.side {
            Side::Left => DT_LEFT,
            Side::Middle => DT_CENTER,
            Side::Right => DT_RIGHT,
        };
        let lines = if how.wrap { DT_WORDBREAK | DT_EDITCONTROL } else { DT_SINGLELINE | DT_VCENTER };
        let [r, g, b] = how.colour.map(u32::from);
        // SAFETY: the canvas's own; the text is as long as is said.
        unsafe {
            let before = SelectObject(self.dc, font);
            SetTextColor(self.dc, r | g << 8 | b << 16);
            DrawTextW(self.dc, wide.as_ptr(), wide.len() as i32, &mut room, side | lines | DT_NOPREFIX | DT_END_ELLIPSIS);
            SelectObject(self.dc, before);
        }
    }
}

impl Drop for Canvas {
    fn drop(&mut self) {
        // SAFETY: what it made, once; nothing of it is chosen any more when it goes.
        unsafe {
            if !self.before.is_null() {
                SelectObject(self.dc, self.before);
            }
            self.fonts.iter().for_each(|&(.., font)| _ = DeleteObject(font));
            if !self.bitmap.is_null() {
                DeleteObject(self.bitmap);
            }
            if !self.dc.is_null() {
                DeleteDC(self.dc);
            }
        }
    }
}

/// Software rasterizer over a single locked pixel buffer (no repeated GDI flushes).
struct Raster<'a> {
    pixels: &'a mut [u32],
    size: [usize; 2],
}

impl Raster<'_> {
    fn blend(&mut self, x: usize, y: usize, [sr, sg, sb]: Colour, alpha: f32) {
        if x >= self.size[0] || y >= self.size[1] || alpha <= 0.0 {
            return;
        }
        let idx = y * self.size[0] + x;
        if alpha >= 1.0 {
            self.pixels[idx] = texel([sr, sg, sb]);
            return;
        }
        let dst = self.pixels[idx];
        let mix = |d: u32, s: u8| ((d as f32) + (f32::from(s) - d as f32) * alpha).round().clamp(0.0, 255.0) as u32;
        let r = mix(dst >> 16 & 255, sr);
        let g = mix(dst >> 8 & 255, sg);
        let b = mix(dst & 255, sb);
        self.pixels[idx] = r << 16 | g << 8 | b;
    }

    /// Fills what of a box lies on the canvas; from one corner to the other.
    fn fill(&mut self, from: [f32; 2], to: [f32; 2], colour: Colour) {
        let size = self.size;
        let span = |i: usize| {
            let n = size[i];
            let [a, b] = [from[i], to[i]].map(|v| v.round().clamp(0.0, n as f32) as usize);
            // (However thin it is, it is seen.)
            (a.min(n.saturating_sub(1)), if b > a { b } else { (a + 1).min(n) })
        };
        let ((left, right), (top, bottom)) = (span(0), span(1));
        for row in self.pixels.chunks_exact_mut(size[0]).take(bottom).skip(top) {
            row[left..right].fill(texel(colour));
        }
    }

    fn round_box(&mut self, from: [f32; 2], to: [f32; 2], radius: f32, colour: Colour, edge: Option<Colour>) {
        let [w, h] = self.size;
        let x0 = from[0].min(to[0]);
        let x1 = from[0].max(to[0]);
        let y0 = from[1].min(to[1]);
        let y1 = from[1].max(to[1]);
        let hw = (x1 - x0) * 0.5;
        let hh = (y1 - y0) * 0.5;
        if hw <= 0.0 || hh <= 0.0 {
            return;
        }
        let cx = (x0 + x1) * 0.5;
        let cy = (y0 + y1) * 0.5;
        let r = radius.clamp(0.0, hw.min(hh));
        let px0 = (x0.floor() as isize - 1).clamp(0, w as isize) as usize;
        let px1 = (x1.ceil() as isize + 1).clamp(0, w as isize) as usize;
        let py0 = (y0.floor() as isize - 1).clamp(0, h as isize) as usize;
        let py1 = (y1.ceil() as isize + 1).clamp(0, h as isize) as usize;
        for py in py0..py1 {
            let dy = (py as f32 + 0.5) - cy;
            let qy = dy.abs() - hh + r;
            for px in px0..px1 {
                let dx = (px as f32 + 0.5) - cx;
                let qx = dx.abs() - hw + r;
                let dist = qx.max(0.0).hypot(qy.max(0.0)) + qx.max(qy).min(0.0) - r;
                let outer = (0.5 - dist).clamp(0.0, 1.0);
                if outer <= 0.0 {
                    continue;
                }
                if let Some(border) = edge {
                    self.blend(px, py, border, outer);
                    let inner = (-0.5 - dist).clamp(0.0, 1.0);
                    if inner > 0.0 {
                        self.blend(px, py, colour, inner);
                    }
                } else {
                    self.blend(px, py, colour, outer);
                }
            }
        }
    }

    fn polygon(&mut self, points: &[[f32; 2]], colour: Colour) {
        if points.len() < 3 {
            return;
        }
        let [w, h] = self.size;
        let (mut min_y, mut max_y) = (f32::INFINITY, f32::NEG_INFINITY);
        for &[_, y] in points {
            min_y = min_y.min(y);
            max_y = max_y.max(y);
        }
        let py0 = (min_y.floor() as isize).clamp(0, h as isize) as usize;
        let py1 = (max_y.ceil() as isize).clamp(0, h as isize) as usize;
        let mut xs = Vec::with_capacity(points.len());
        const SUB: usize = 4;
        let weight = 1.0 / SUB as f32;
        for py in py0..py1 {
            // Accumulate 4x vertical sub-scanline analytical horizontal coverage for crisp slanted edges.
            let mut spans: Vec<(f32, f32)> = Vec::new();
            let mut row_min_x = w;
            let mut row_max_x = 0usize;
            for s in 0..SUB {
                let sy = py as f32 + (s as f32 + 0.5) * weight;
                xs.clear();
                for i in 0..points.len() {
                    let [x0, y0] = points[i];
                    let [x1, y1] = points[(i + 1) % points.len()];
                    if (y0 <= sy && y1 > sy) || (y1 <= sy && y0 > sy) {
                        let t = (sy - y0) / (y1 - y0);
                        xs.push(x0 + t * (x1 - x0));
                    }
                }
                xs.sort_by(f32::total_cmp);
                for pair in xs.chunks_exact(2) {
                    let (a, b) = (pair[0], pair[1]);
                    if b > a {
                        row_min_x = row_min_x.min((a.floor() as isize).clamp(0, w as isize) as usize);
                        row_max_x = row_max_x.max((b.ceil() as isize).clamp(0, w as isize) as usize);
                        spans.push((a, b));
                    }
                }
            }
            if spans.is_empty() || row_min_x >= row_max_x {
                continue;
            }
            for px in row_min_x..row_max_x {
                let (pl, pr) = (px as f32, px as f32 + 1.0);
                let mut cov = 0.0f32;
                for &(a, b) in &spans {
                    let overlap = pr.min(b) - pl.max(a);
                    if overlap > 0.0 {
                        cov += overlap * weight;
                    }
                }
                if cov > 0.0 {
                    self.blend(px, py, colour, cov.min(1.0));
                }
            }
        }
    }

    fn stroke(&mut self, from: [f32; 2], to: [f32; 2], pixels: u8, colour: Colour) {
        let [w, h] = self.size;
        if w == 0 || h == 0 {
            return;
        }
        let thickness = usize::from(pixels.max(1));
        if (from[1] - to[1]).abs() < 0.5 {
            // Exact horizontal stroke: finishes on the baseline `y0`, extra pixels extend upward.
            let y0 = (from[1].round() as isize).clamp(0, h.saturating_sub(1) as isize) as usize;
            let top = y0.saturating_sub(thickness - 1);
            let bottom = (top + thickness).min(h);
            let left = from[0].min(to[0]).round().clamp(0.0, w as f32) as usize;
            let right = from[0].max(to[0]).round().clamp(0.0, w as f32) as usize;
            if left < right {
                let packed = texel(colour);
                for row in self.pixels.chunks_exact_mut(w).take(bottom).skip(top) {
                    row[left..right].fill(packed);
                }
            }
        } else if (from[0] - to[0]).abs() < 0.5 {
            // Exact vertical stroke.
            let x0 = (from[0].round() as isize).clamp(0, w.saturating_sub(1) as isize) as usize;
            let right = (x0 + thickness).min(w);
            let top = from[1].min(to[1]).round().clamp(0.0, h as f32) as usize;
            let bottom = from[1].max(to[1]).round().clamp(0.0, h as f32) as usize;
            if top < bottom {
                let packed = texel(colour);
                for row in self.pixels.chunks_exact_mut(w).take(bottom).skip(top) {
                    row[x0..right].fill(packed);
                }
            }
        } else {
            self.aa_segment(from, to, thickness as f32 * 0.5, |_, _| colour);
        }
    }

    fn aa_segment(&mut self, from: [f32; 2], to: [f32; 2], half_width: f32, colour: impl Fn(f32, f32) -> Colour) {
        let [w, h] = self.size;
        let dx = to[0] - from[0];
        let dy = to[1] - from[1];
        let len_sq = dx * dx + dy * dy;
        let pad = half_width + 1.5;
        let px0 = ((from[0].min(to[0]) - pad).floor() as isize).clamp(0, w as isize) as usize;
        let px1 = ((from[0].max(to[0]) + pad).ceil() as isize).clamp(0, w as isize) as usize;
        let py0 = ((from[1].min(to[1]) - pad).floor() as isize).clamp(0, h as isize) as usize;
        let py1 = ((from[1].max(to[1]) + pad).ceil() as isize).clamp(0, h as isize) as usize;
        for py in py0..py1 {
            let cy = py as f32 + 0.5;
            for px in px0..px1 {
                let cx = px as f32 + 0.5;
                let t = if len_sq > 1e-6 { ((cx - from[0]) * dx + (cy - from[1]) * dy) / len_sq } else { 0.0 }.clamp(0.0, 1.0);
                let nx = from[0] + dx * t;
                let ny = from[1] + dy * t;
                let dist = (cx - nx).hypot(cy - ny);
                let cov = (half_width + 0.5 - dist).clamp(0.0, 1.0);
                if cov > 0.0 {
                    self.blend(px, py, colour(t, dist), cov);
                }
            }
        }
    }

    fn meter(&mut self, from: [f32; 2], to: [f32; 2], part: f32, track: Colour, colour: Colour) {
        let radius = ((to[1] - from[1]) * 0.5).max(0.0);
        self.round_box(from, to, radius, track, None);
        let part = if part.is_finite() { part.clamp(0.0, 1.0) } else { 0.0 };
        if part > 0.0 {
            let fill_right = from[0] + (to[0] - from[0]) * part;
            if fill_right > from[0] {
                self.round_box(from, [fill_right, to[1]], radius, colour, None);
            }
        }
    }

    fn graph(&mut self, from: [f32; 2], to: [f32; 2], numbers: &[f32], top: f32, lines: &[f32], colour: fn(f32) -> Colour) {
        let [w, h] = self.size;
        let (left, up, right, down) = (from[0], from[1], to[0], to[1]);
        let (gw, gh) = (right - left, down - up);
        if gw <= 0.0 || gh <= 0.0 || top <= 0.0 {
            return;
        }
        let y_of = |ms: f32| down - (ms / top).clamp(0.0, 1.0) * gh;

        // 1. Horizontal reference lines (e.g. 16.67ms, 33.33ms).
        for &n in lines {
            let y = y_of(n);
            self.stroke([left, y], [right, y], 1, GRID);
        }

        let count = numbers.len();
        if count == 0 {
            return;
        }
        let x_of = |i: usize| left + (i as f32 + 0.5) * gw / count as f32;
        let valid = |v: f32| v.is_finite() && v > 0.0;

        // 2. Vertical gradient teal area fill under connected adjacent samples.
        let y_max_px = (down.ceil() as isize).clamp(0, h as isize) as usize;
        let y_min_bound = (up.floor() as isize).clamp(0, h as isize) as usize;
        for i in 0..count.saturating_sub(1) {
            let (a, b) = (numbers[i], numbers[i + 1]);
            if !valid(a) || !valid(b) {
                continue;
            }
            let (x0, y0) = (x_of(i), y_of(a));
            let (x1, y1) = (x_of(i + 1), y_of(b));
            let px0 = ((x0 - 0.5).ceil() as isize).clamp(0, w as isize) as usize;
            let px1 = ((x1 - 0.5).ceil() as isize).clamp(0, w as isize) as usize;
            for px in px0..px1 {
                let cx = px as f32 + 0.5;
                let t = ((cx - x0) / (x1 - x0)).clamp(0.0, 1.0);
                let trace_y = y0 + (y1 - y0) * t;
                let span = (down - trace_y).max(1.0);
                let py_start = ((trace_y - 0.5).floor() as isize).clamp(y_min_bound as isize, y_max_px as isize) as usize;
                for py in py_start..y_max_px {
                    let cy = py as f32 + 0.5;
                    if cy > down {
                        break;
                    }
                    let top_cov = (cy + 0.5 - trace_y).clamp(0.0, 1.0);
                    if top_cov <= 0.0 {
                        continue;
                    }
                    let depth = ((cy - trace_y) / span).clamp(0.0, 1.0);
                    let alpha = (0.24 - 0.21 * depth) * top_cov;
                    self.blend(px, py, ACCENT, alpha);
                }
            }
        }

        // 3. Antialiased top trace (1.5px nominal) with per-pixel spike colouring.
        const HALF_WIDTH: f32 = 0.75;
        for i in 0..count.saturating_sub(1) {
            let (a, b) = (numbers[i], numbers[i + 1]);
            if !valid(a) || !valid(b) {
                continue;
            }
            let p0 = [x_of(i), y_of(a)];
            let p1 = [x_of(i + 1), y_of(b)];
            self.aa_segment(p0, p1, HALF_WIDTH, |t, _| colour(a + (b - a) * t));
        }
    }
}

fn texel([r, g, b]: Colour) -> u32 {
    u32::from(r) << 16 | u32::from(g) << 8 | u32::from(b)
}

/// The page with text `em` texels high: its size, and its texels as [`super::Pane`] has them.
pub(super) fn paint(page: &Page, em: f32) -> Result<([u32; 2], Vec<u32>), String> {
    let size = page.size.map(|n| (n * em).ceil().clamp(1.0, 8192.0) as usize);
    let mut canvas = Canvas::new(size)?;
    let ground = ground(page.ground, size);
    {
        let pixels = canvas.texels();
        pixels.copy_from_slice(&ground);
        let mut raster = Raster { pixels, size };
        let px = |at: [f32; 2]| at.map(|n| n * em);
        let far = |at: [f32; 2], size: [f32; 2]| [(at[0] + size[0]) * em, (at[1] + size[1]) * em];
        for mark in &page.marks {
            match *mark {
                Mark::Box { at, size, colour } => raster.fill(px(at), far(at, size), colour),
                Mark::RoundBox { at, size, radius, colour, edge } => raster.round_box(px(at), far(at, size), radius * em, colour, edge),
                Mark::Polygon { ref points, colour } => {
                    let scaled: Vec<[f32; 2]> = points.iter().map(|&pt| px(pt)).collect();
                    raster.polygon(&scaled, colour);
                }
                Mark::Stroke { from, to, pixels, colour } => raster.stroke(px(from), px(to), pixels, colour),
                Mark::Columns { at, size, ref numbers, top, ref lines, colour } => {
                    let ([left, up], [right, down]) = (px(at), far(at, size));
                    let height = |n: f32| (n / top).clamp(0.0, 1.0) * (down - up);
                    let each = (right - left) / numbers.len().max(1) as f32;
                    for (i, &n) in numbers.iter().enumerate().filter(|&(_, &n)| n > 0.0) {
                        let x = left + each * i as f32;
                        raster.fill([x, down - height(n)], [x + each, down], colour(n));
                    }
                    for &n in lines {
                        let y = down - height(n);
                        raster.fill([left, y], [right, y], EDGE);
                    }
                }
                Mark::Graph { at, size, ref numbers, top, ref lines, colour } => raster.graph(px(at), far(at, size), numbers, top, lines, colour),
                Mark::Meter { at, size, part, track, colour } => raster.meter(px(at), far(at, size), part, track, colour),
                Mark::Words { .. } => {}
            }
        }
    }
    let px = |at: [f32; 2]| at.map(|n| n * em);
    let far = |at: [f32; 2], size: [f32; 2]| [(at[0] + size[0]) * em, (at[1] + size[1]) * em];
    for mark in &page.marks {
        if let Mark::Words { at, size, text, how } = mark {
            canvas.words(px(*at), far(*at, *size), text, em * how.em, how);
        }
    }
    let [width, _] = size;
    let mut texels = canvas.texels().to_vec();
    for (i, (t, &ground)) in texels.iter_mut().zip(&ground).enumerate() {
        let distance = shape_inside([i % width, i / width], size, page.shape, em);
        *t = laid(*t, distance, covering(*t, ground, page.covers));
    }
    Ok((size.map(|n| n as u32), texels))
}

/// The ground, texel for texel: the colours between those of its corners.
fn ground(corners: [Colour; 4], [width, height]: [usize; 2]) -> Vec<u32> {
    if corners == [corners[0]; 4] {
        return vec![texel(corners[0]); width * height];
    }
    let [upper_left, upper_right, lower_left, lower_right] = corners.map(|colour| colour.map(f32::from));
    let part = |i: usize, of: usize| i as f32 / (of.max(2) - 1) as f32;
    let between = |a: [f32; 3], b: [f32; 3], part: f32| [0, 1, 2].map(|i| a[i] + (b[i] - a[i]) * part);
    let row = |y: usize| {
        let [left, right] = [(upper_left, lower_left), (upper_right, lower_right)].map(|(a, b)| between(a, b, part(y, height)));
        (0..width).map(move |x| texel(between(left, right, part(x, width)).map(|c| c.round() as u8)))
    };
    (0..height).flat_map(row).collect()
}

/// How much a texel covers: the ground as much as the panel says, and whatever is on it more, the less it looks like the ground.
fn covering(t: u32, ground: u32, covers: f32) -> f32 {
    /// What is so far from it is none of it.
    const APART: f32 = 96.0;
    let far = [0, 8, 16].map(|shift| (t >> shift & 255).abs_diff(ground >> shift & 255)).into_iter().max().unwrap_or(0);
    covers + (COVERS - covers).max(0.0) * (far as f32 / APART).min(1.0)
}

/// How far inside the panel's edge the middle of a texel lies (below nought: outside), where its corners are as round as this.
fn inside(at: [usize; 2], size: [usize; 2], round: f32) -> f32 {
    let [x, y] = [0, 1].map(|i| {
        let middle = at[i] as f32 + 0.5;
        middle.min(size[i] as f32 - middle)
    });
    if x < round && y < round { round - (round - x).hypot(round - y) } else { x.min(y) }
}

/// Distance inside the panel's outer silhouette.
fn shape_inside(at: [usize; 2], size: [usize; 2], shape: Shape, em: f32) -> f32 {
    let [w, h] = size.map(|n| n as f32);
    let x = at[0] as f32 + 0.5;
    let y = at[1] as f32 + 0.5;
    match shape {
        Shape::Rounded => inside(at, size, (ROUND * em).min(w.min(h) * 0.5)),
        Shape::Pill => inside(at, size, w.min(h) * 0.5),
        Shape::Chamfer { cut } => {
            let cut = (cut * em).clamp(0.0, w.min(h));
            let sides = x.min(y).min(w - x).min(h - y);
            let diagonal = (w - x + y - cut) * std::f32::consts::FRAC_1_SQRT_2;
            sides.min(diagonal)
        }
    }
}

/// A texel of the panel as it lies over the picture: a thin line along the edge, nothing outside.
fn laid(t: u32, inside: f32, covers: f32) -> u32 {
    let there = (inside + 0.5).clamp(0.0, 1.0);
    let line = (1.5 - inside).clamp(0.0, 1.0);
    let covers = covers * there;
    let part = |shift: u32, edge: u8| {
        let c = (t >> shift & 255) as f32;
        ((c + (f32::from(edge) - c) * line) * covers).round() as u32
    };
    let [r, g, b] = EDGE;
    ((covers * 255.0).round() as u32) << 24 | part(16, r) << 16 | part(8, g) << 8 | part(0, b)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::panels::page::{ACCENT, BAD, DEEP, GOOD, GROUND, GROUNDS, TEXT, TRACK, WARN};

    #[test]
    fn what_is_on_a_ground_that_lets_the_game_through_does_not() {
        let mut page = Page::wide(20.0);
        page.more(6.0);
        page.fill([4.0, 2.0], [4.0, 2.0], ACCENT);
        for (covers, ground) in [(0.0, GROUNDS[0]), (0.47, GROUNDS[2])] {
            let ([width, height], texels) = paint(&Page { covers, ground, ..page.clone() }, 10.0).unwrap();
            let at = |x: u32, y: u32| texels[(y * width + x) as usize];
            assert_eq!((at(60, 30), at(150, 30) >> 24), (laid(texel(ACCENT), 50.0, COVERS), (covers * 255.0).round() as u32));
            // (Its corners are of the four colours; there the panel is round, so a little inside.)
            let lighter = |a: u32, b: u32| [0, 8, 16].iter().all(|shift| (a >> shift & 255) > (b >> shift & 255));
            assert_eq!(lighter(at(width - 8, 8), at(8, height - 8)), covers > 0.0);
        }
        let of = ground(GROUNDS[2], [40, 20]);
        assert_eq!([0, 39, 19 * 40, 20 * 40 - 1].map(|i| of[i]), GROUNDS[2].map(texel));
        assert_eq!((of.len(), ground(GROUNDS[0], [3, 1])), (800, vec![texel(GROUND); 3]));
    }

    #[test]
    fn a_page_becomes_texels_that_lie_over_a_picture() {
        let mut page = Page::wide(20.0);
        page.more(10.0);
        page.fill([1.0, 1.0], [4.0, 2.0], ACCENT);
        page.words([6.0, 1.0], [12.0, 2.0], "Settings", How::of(TEXT).em(1.5).bold());
        page.words([6.0, 5.0], [12.0, 1.0], "in the middle", How::of(TEXT).at(Side::Middle));
        let numbers = vec![1.0, 2.0, 4.0, 40.0, 0.0];
        page.marks.push(Mark::Columns { at: [1.0, 5.0], size: [5.0, 4.0], numbers, top: 4.0, lines: vec![3.0], colour: |n| if n > 3.0 { WARN } else { GOOD } });
        let ([w, h], texels) = paint(&page, 10.0).unwrap();
        assert_eq!(([w, h], texels.len()), ([200, 100], 20_000));
        let at = |x: usize, y: usize| texels[y * 200 + x];
        let over = |c: Colour| laid(texel(c), 50.0, page.covers);
        assert_eq!(over([255, 255, 255]), 0xf0f0_f0f0, "the colours are multiplied by how much it covers");
        assert_eq!((at(100, 2), at(30, 20), at(9, 20), at(50, 20)), (over(GROUND), over(ACCENT), over(GROUND), over(GROUND)));
        // Columns: a quarter, a half, all, and no higher than all; the line lies over them.
        let column = |x: usize| (50..90).filter(|&y| at(x, y) != over(GROUND) && at(x, y) != over(EDGE)).count();
        assert_eq!([15, 25, 35, 45].map(column), [10, 20, 39, 39]);
        assert_eq!([at(15, 60), at(35, 60)], [over(EDGE); 2]);
        assert_eq!((at(15, 85), at(35, 85), at(45, 55)), (over(GOOD), over(WARN), over(WARN)));
        assert_eq!(([19, 59].map(|x| at(x, 90)), column(55)), ([over(GROUND); 2], 0), "nought has no column");
        // The corner is round, with nothing outside and a line along the edge.
        assert_eq!((at(0, 0), at(199, 99)), (0, 0));
        assert_eq!(at(100, 0) >> 24, 240);
        assert_ne!(at(100, 0), at(100, 2));
        // Words are drawn where they are to be, and nowhere else.
        let drawn = |xs: std::ops::Range<usize>, ys: std::ops::Range<usize>| ys.flat_map(|y| xs.clone().map(move |x| (x, y))).filter(|&(x, y)| at(x, y) != over(GROUND)).count();
        assert!(drawn(60..180, 10..30) > 100);
        assert_eq!(drawn(60..180, 32..48), 0);
        let (left, right) = (drawn(60..80, 50..60), drawn(160..180, 50..60));
        assert!(drawn(80..160, 50..60) > 50 && left == 0 && right == 0, "{left} {right}");
    }

    #[test]
    fn a_long_text_goes_on_in_the_next_line_or_is_cut_off() {
        let text = "a text that is far longer than the room there is for it on this panel";
        let rows = |how: How| {
            let mut page = Page::wide(12.0);
            page.more(8.0);
            page.words([1.0, 1.0], [10.0, 6.0], text, how);
            let ([w, _], texels) = paint(&page, 20.0).unwrap();
            let ground = laid(texel(GROUND), 50.0, page.covers);
            let ink: Vec<_> = texels.chunks(w as usize).map(|row| row[10..row.len() - 10].iter().any(|&t| t != ground)).collect();
            // (The edge above and below is a row of its own.)
            let from = 4;
            ink[from..ink.len() - 4].windows(2).filter(|w| !w[0] && w[1]).count()
        };
        assert_eq!(rows(How::of(TEXT)), 1);
        assert!(rows(How::of(TEXT).wrap()) >= 3);
    }

    #[test]
    fn chamfer_cuts_top_right_and_keeps_other_corners_square() {
        let mut page = Page::wide(20.0);
        page.more(10.0);
        page.shape = Shape::Chamfer { cut: 2.0 };
        let ([w, h], texels) = paint(&page, 10.0).unwrap();
        let at = |x: u32, y: u32| texels[(y * w + x) as usize];
        // Top-right cut is transparent; other three corners are opaque.
        assert_eq!(at(w - 1, 0), 0);
        assert_eq!(at(w - 5, 2), 0);
        assert!(at(0, 0) >> 24 > 200);
        assert!(at(0, h - 1) >> 24 > 200);
        assert!(at(w - 1, h - 1) >> 24 > 200);
    }

    #[test]
    fn strokes_have_exact_pixel_thickness_at_multiple_scales() {
        for em in [12.0, 16.0, 18.0, 22.5, 28.0] {
            let mut page = Page::wide(10.0);
            page.more(6.0);
            page.stroke([1.0, 3.0], [9.0, 3.0], 2, ACCENT);
            let ([w, h], texels) = paint(&page, em).unwrap();
            let x = (5.0 * em) as usize;
            let accent = laid(texel(ACCENT), 50.0, page.covers);
            let rows = (0..h as usize).filter(|&y| texels[y * w as usize + x] == accent).count();
            assert_eq!(rows, 2, "em={em}");
        }
    }

    #[test]
    fn funk_mark_meter_and_graph_render_cleanly() {
        let mut page = Page::wide(20.0);
        page.more(12.0);
        page.funk(1.0, 1.0, 1.5);
        page.meter([1.0, 4.0], [18.0, 0.4], 0.0, ACCENT);
        page.meter([1.0, 5.0], [18.0, 0.4], 0.5, ACCENT);
        page.round_box([1.0, 6.0], [18.0, 5.0], 0.3, DEEP, Some(EDGE));
        page.marks.push(Mark::Graph {
            at: [1.5, 6.5],
            size: [17.0, 4.0],
            numbers: vec![12.0, 15.0, 25.0, 42.0, 0.0, 0.0, 14.0, 14.0],
            top: 50.0,
            lines: vec![1000.0 / 60.0, 1000.0 / 30.0],
            colour: |ms| if ms <= 17.5 { GOOD } else if ms <= 34.5 { WARN } else { BAD },
        });
        let ([w, _], texels) = paint(&page, 16.0).unwrap();
        let over = |c: Colour| laid(texel(c), 50.0, page.covers);
        // Zero meter has no ACCENT sliver.
        let y_zero = (4.2 * 16.0) as usize;
        assert!(!(16..300).any(|x| texels[y_zero * w as usize + x] == over(ACCENT)));
        // Half meter has ACCENT on left and TRACK on right.
        let y_half = (5.2 * 16.0) as usize;
        assert_eq!(texels[y_half * w as usize + 60], over(ACCENT));
        assert_eq!(texels[y_half * w as usize + 260], over(TRACK));
        // FUNK polygon mark painted ACCENT pixels.
        let funk_px = (16..48).flat_map(|y| {
            let row = &texels[y * w as usize..];
            (16..64).map(move |x| row[x])
        }).filter(|&t| t == over(ACCENT)).count();
        assert!(funk_px > 50, "funk_px={funk_px}");
    }
}
