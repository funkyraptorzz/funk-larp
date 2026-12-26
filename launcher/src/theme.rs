//! The look: Kelvaroq's launcher's (its design/tokens.json, the dark theme). A blue-black ground with soft glows
//! of teal, violet and deep blue; text in its ink, muted and faint blues; mint as the accent, with its mint-to-teal
//! fill on Play, on a slider's run and on a switch that is on; hairline edges; and no rounded corner anywhere: Play
//! cuts its bottom-right corner at 45 degrees, cards, the start card and toasts their top-right one.
//!
//! Faces: Plus Jakarta Sans (Regular for text, SemiBold for headings, labels and buttons) and JetBrains Mono Medium
//! (the labels in capitals and the figures), compiled in from assets/fonts (SIL Open Font License 1.1, see
//! assets/fonts/OFL.txt); Segoe Fluent Icons for the line icons, read from the system's font folder; Segoe UI and
//! egui's own faces after them for any character the two faces lack.

use std::collections::HashMap;
use std::sync::Arc;

use eframe::egui::{
    self, Align, Color32, CornerRadius, FontData, FontDefinitions, FontFamily, FontId, Galley, Id, Mesh, Painter, Pos2,
    Rect, Shape, Stroke, StrokeKind, Vec2, pos2, text::LayoutJob, vec2,
};

use crate::launcher::Icon;

// ---- colours ----------------------------------------------------------------------------------------------------

pub type Rgb = [u8; 3];

/// The main surface (FUNK 3 obsidian-slate).
pub const SURFACE: Rgb = [11, 16, 21];
/// The left panel (its rail).
pub const SIDEBAR: Rgb = [8, 12, 16];
/// Cards (its surface, drawn at 88 %: its glass).
pub const CARD: Rgb = [16, 23, 29];
/// Menus, tooltips, toasts and the page shown in the left panel (its raised, also its selection).
pub const MENU: Rgb = [23, 32, 41];
/// Fields: a select's box, a switch's track, a segmented choice's tray (its field).
pub const FIELD: Rgb = [10, 14, 19];
/// The text on the accent's fill (its accentInk).
pub const INK_ON_PRIMARY: Rgb = [8, 14, 18];
/// The foreground: text at full strength, and every hairline and wash at an alpha (its ink).
pub const INK: Rgb = [237, 244, 247];
/// Text of less weight (its muted) and the least (its faint).
pub const MUTED: Rgb = [143, 163, 179];
pub const FAINT: Rgb = [102, 122, 138];

/// The accent: FUNK 3 teal (also its focus ring).
pub const ACCENT: Rgb = [20, 194, 163];
/// The brighter teal (its accentHover): where the accent's fill starts, and a select's ring while its menu is open.
pub const ACCENT_INK: Rgb = [25, 214, 180];
/// The teal: where the accent's fill ends; the game running.
pub const TEAL: Rgb = [25, 214, 180];
/// The sky's other glows: its violet and its deep blue.
pub const VIOLET: Rgb = [54, 63, 110];
pub const DEEP: Rgb = [24, 51, 71];

/// Status colours: success (the teal), warning (its amber), error (its danger).
pub const SUCCESS: Rgb = TEAL;
pub const WARNING: Rgb = [224, 180, 92];
pub const ERROR: Rgb = [241, 138, 152];

// The foreground's levels (`ink`): the ink, the muted, the faint.
pub const FG: f32 = 1.0;
pub const FG_SECONDARY: f32 = 0.70;
pub const FG_TERTIARY: f32 = 0.50;
// Ink overlays: its edge, edgeStrong and edgeHover; its hover wash.
pub const BORDER: f32 = 0.10;
pub const BORDER_HEAVY: f32 = 0.20;
pub const BORDER_HOT: f32 = 0.40;
pub const HOVER: f32 = 0.06;
// The accent's soft fill and its edge (its accentSoft and accentEdge); a status colour's soft fill (amberSoft).
pub const ACCENT_SOFT: f32 = 0.14;
pub const ACCENT_EDGE: f32 = 0.45;
pub const STATUS_SOFT: f32 = 0.12;

// No corner is rounded (Kelvaroq's shape.radius is 0). Its cuts, at 45 degrees: the bottom-right corner of the start
// card's Play, and the top-right corner of a card, a toast and the start card.
pub const CUT_PLAY: f32 = 14.0;
pub const CUT_CARD: f32 = 14.0;
pub const CUT_TOAST: f32 = 12.0;
pub const CUT_BANNER: f32 = 18.0;

// Type sizes: its label, detail, body, card title and page title.
pub const T_XS: f32 = 12.0;
pub const T_SM: f32 = 13.0;
pub const T_BASE: f32 = 14.0;
pub const T_LG: f32 = 17.0;
pub const T_HEADING: f32 = 26.0;

/// `c` at alpha `a` (0..1).
pub fn col(c: Rgb, a: f32) -> Color32 {
    Color32::from_rgba_unmultiplied(c[0], c[1], c[2], (a.clamp(0.0, 1.0) * 255.0).round() as u8)
}

/// The ink at alpha `a`: hairlines, washes, a scrollbar.
pub fn white(a: f32) -> Color32 {
    col(INK, a)
}

/// Text at a level of the foreground: FG the ink, FG_SECONDARY the muted, FG_TERTIARY the faint, mixed between them;
/// below FG_TERTIARY the faint fading out.
pub fn ink(level: f32) -> Color32 {
    let l = level.clamp(0.0, 1.0);
    if l >= FG_SECONDARY {
        col(mix(MUTED, INK, (l - FG_SECONDARY) / (FG - FG_SECONDARY)), 1.0)
    } else if l >= FG_TERTIARY {
        col(mix(FAINT, MUTED, (l - FG_TERTIARY) / (FG_SECONDARY - FG_TERTIARY)), 1.0)
    } else {
        col(FAINT, l / FG_TERTIARY)
    }
}

pub fn mix(a: Rgb, b: Rgb, t: f32) -> Rgb {
    let t = t.clamp(0.0, 1.0);
    let m = |x: u8, y: u8| (x as f32 + (y as f32 - x as f32) * t).round() as u8;
    [m(a[0], b[0]), m(a[1], b[1]), m(a[2], b[2])]
}

/// The accent's fill at `t` (0..1) along it: the lighter mint, the mint at 45 %, the teal (its accentFill).
pub fn accent_at(t: f32) -> Rgb {
    let t = t.clamp(0.0, 1.0);
    if t < 0.45 { mix(ACCENT_INK, ACCENT, t / 0.45) } else { mix(ACCENT, TEAL, (t - 0.45) / 0.55) }
}

// ---- faces ------------------------------------------------------------------------------------------------------

pub const SEMIBOLD: &str = "semibold";
pub const MONO: &str = "mono";
pub const ICONS: &str = "icons";
/// The capitals' height over the em: Plus Jakarta Sans's (745 / 1000) and JetBrains Mono's (730 / 1000).
const TEXT_CAP: f32 = 0.745;
const MONO_CAP: f32 = 0.73;

static TEXT_REGULAR: &[u8] = include_bytes!("../assets/fonts/PlusJakartaSans-Regular.ttf");
static TEXT_SEMIBOLD: &[u8] = include_bytes!("../assets/fonts/PlusJakartaSans-SemiBold.ttf");
static MONO_MEDIUM: &[u8] = include_bytes!("../assets/fonts/JetBrainsMono-Medium.ttf");

pub fn font(size: f32, semibold: bool) -> FontId {
    if semibold { FontId::new(size, FontFamily::Name(SEMIBOLD.into())) } else { FontId::new(size, FontFamily::Proportional) }
}

pub fn mono(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name(MONO.into()))
}

/// What the system's font folder gave: an icon face.
pub struct Faces {
    pub icons: bool,
}

/// Plus Jakarta Sans (text), its SemiBold (`SEMIBOLD`) and JetBrains Mono (`MONO`, also egui's monospace), compiled
/// in; Segoe Fluent Icons (`ICONS`, else Segoe MDL2 Assets) from the system's font folder; Segoe UI and Segoe UI
/// Symbol after them, egui's own faces last.
pub fn load_fonts(ctx: &egui::Context) -> Faces {
    let dir = std::env::var_os("WINDIR").map_or_else(|| std::path::PathBuf::from(r"C:\Windows"), std::path::PathBuf::from).join("Fonts");
    let mut defs = FontDefinitions::default();
    let fallback = defs.families.get(&FontFamily::Proportional).cloned().unwrap_or_default();
    defs.font_data.insert("jakarta".to_owned(), Arc::new(FontData::from_static(TEXT_REGULAR)));
    defs.font_data.insert("jakarta-semibold".to_owned(), Arc::new(FontData::from_static(TEXT_SEMIBOLD)));
    defs.font_data.insert("jetbrains-mono".to_owned(), Arc::new(FontData::from_static(MONO_MEDIUM)));
    let mut load = |name: &'static str, file: &str| -> bool {
        match std::fs::read(dir.join(file)) {
            Ok(bytes) => {
                defs.font_data.insert(name.to_owned(), Arc::new(FontData::from_owned(bytes)));
                true
            }
            Err(_) => false,
        }
    };
    let segoe = load("segoe", "segoeui.ttf");
    let fluent = load("segoe-fluent", "SegoeIcons.ttf");
    let mdl2 = !fluent && load("segoe-mdl2", "segmdl2.ttf");
    let symbols = load("segoe-symbol", "seguisym.ttf");
    let chain = |first: &[(&str, bool)]| -> Vec<String> {
        let mut v: Vec<String> = first.iter().filter(|f| f.1).map(|f| f.0.to_owned()).collect();
        if symbols {
            v.push("segoe-symbol".into());
        }
        v.extend(fallback.iter().cloned());
        v
    };
    defs.families.insert(FontFamily::Proportional, chain(&[("jakarta", true), ("segoe", segoe)]));
    defs.families.insert(FontFamily::Name(SEMIBOLD.into()), chain(&[("jakarta-semibold", true), ("segoe", segoe)]));
    defs.families.insert(FontFamily::Name(MONO.into()), chain(&[("jetbrains-mono", true), ("segoe", segoe)]));
    defs.families.insert(FontFamily::Monospace, chain(&[("jetbrains-mono", true)]));
    defs.families.insert(FontFamily::Name(ICONS.into()), chain(&[("segoe-fluent", fluent), ("segoe-mdl2", mdl2)]));
    ctx.set_fonts(defs);
    Faces { icons: fluent || mdl2 }
}

pub fn style(ctx: &egui::Context) {
    ctx.all_styles_mut(|s| {
        s.visuals = egui::Visuals::dark();
        s.visuals.override_text_color = Some(white(FG));
        s.visuals.selection.bg_fill = col(ACCENT, 0.35);
        s.interaction.tooltip_delay = 10_000.0;
    });
}

// ---- text -------------------------------------------------------------------------------------------------------

/// The baseline's distance from a galley's top.
pub fn baseline(g: &Galley) -> f32 {
    g.rows.first().map_or(g.size().y * 0.8, |r| r.pos.y + r.row.glyphs.first().map_or(g.size().y * 0.75, |gl| gl.pos.y))
}

/// `g`'s top-left with its left, middle or right at `x` and the middle of its capitals (`cap` high) at `mid`.
fn place(g: &Galley, x: f32, mid: f32, align: Align, cap: f32) -> Pos2 {
    let w = g.size().x;
    let left = match align {
        Align::Min => x,
        Align::Center => x - w * 0.5,
        Align::Max => x - w,
    };
    pos2(left.round(), (mid + cap * 0.5 - baseline(g)).round())
}

/// `s` with its capitals' middle at `mid` and its left, middle or right at `x`. Its box.
#[allow(clippy::too_many_arguments)]
pub fn text(p: &Painter, x: f32, mid: f32, align: Align, s: &str, size: f32, semibold: bool, c: Color32) -> Rect {
    let g = p.layout_no_wrap(s.to_owned(), font(size, semibold), c);
    let at = place(&g, x, mid, align, size * TEXT_CAP);
    let r = Rect::from_min_size(at, g.size());
    p.galley(at, g, c);
    r
}

pub fn measure(p: &Painter, s: &str, size: f32, semibold: bool) -> f32 {
    p.layout_no_wrap(s.to_owned(), font(size, semibold), Color32::WHITE).size().x
}

/// `s` at `x`, cut at `room` with its last 16 px fading out instead of an ellipsis. Its width.
#[allow(clippy::too_many_arguments)]
pub fn fade_text(p: &Painter, x: f32, mid: f32, s: &str, size: f32, semibold: bool, c: Color32, room: f32) -> f32 {
    if room <= 4.0 {
        return 0.0;
    }
    let f = font(size, semibold);
    let g = p.layout_no_wrap(s.to_owned(), f.clone(), c);
    if g.size().x <= room {
        let at = place(&g, x, mid, Align::Min, size * TEXT_CAP);
        let w = g.size().x;
        p.galley(at, g, c);
        return w;
    }
    let fade = 16.0f32.min(room * 0.5);
    let mut job = LayoutJob::default();
    if let Some(row) = g.rows.first() {
        for gl in &row.row.glyphs {
            let gx = gl.pos.x;
            if gx >= room {
                break;
            }
            let right = gx + gl.advance_width;
            let a = if right <= room - fade { 1.0 } else { ((room - gx) / (fade + gl.advance_width)).clamp(0.0, 1.0) };
            let mut fc = c;
            fc = fc.gamma_multiply(a);
            job.append(&gl.chr.to_string(), 0.0, egui::TextFormat { font_id: f.clone(), color: fc, ..Default::default() });
        }
    }
    let g2 = p.layout_job(job);
    let at = place(&g2, x, mid, Align::Min, size * TEXT_CAP);
    p.with_clip_rect(Rect::from_min_max(pos2(x, mid - size * 2.0), pos2(x + room, mid + size * 2.0)).intersect(p.clip_rect())).galley(at, g2, c);
    room
}

/// `s` cut at a character with an ellipsis so that it is at most `room` wide.
pub fn fit(p: &Painter, s: &str, size: f32, semibold: bool, room: f32) -> String {
    if room <= 0.0 {
        return String::new();
    }
    if measure(p, s, size, semibold) <= room {
        return s.to_owned();
    }
    let chars: Vec<char> = s.chars().collect();
    let (mut lo, mut hi) = (0usize, chars.len());
    while lo < hi {
        let mid = (lo + hi).div_ceil(2);
        let t: String = chars[..mid].iter().collect::<String>().trim_end().to_owned() + "\u{2026}";
        if measure(p, &t, size, semibold) <= room { lo = mid } else { hi = mid - 1 }
    }
    if lo == 0 {
        return String::new();
    }
    chars[..lo].iter().collect::<String>().trim_end().to_owned() + "\u{2026}"
}

/// Wrapped text, at most `width` wide.
pub fn wrapped(p: &Painter, s: &str, size: f32, c: Color32, width: f32, line_height: f32) -> Arc<Galley> {
    wrapped_to(p, s, size, c, width, line_height, usize::MAX)
}

/// ... of so many lines: the last one ends with an ellipsis if there is more.
pub fn wrapped_to(p: &Painter, s: &str, size: f32, c: Color32, width: f32, line_height: f32, rows: usize) -> Arc<Galley> {
    let mut job = LayoutJob::single_section(
        s.to_owned(),
        egui::TextFormat { font_id: font(size, false), color: c, line_height: Some(line_height), ..Default::default() },
    );
    job.wrap = egui::text::TextWrapping { max_width: width, max_rows: rows, break_anywhere: false, overflow_character: Some('\u{2026}') };
    p.layout_job(job)
}

/// `s` in the mono face (figures), placed as `text`. Its box.
pub fn mono_text(p: &Painter, x: f32, mid: f32, align: Align, s: &str, size: f32, c: Color32) -> Rect {
    let g = p.layout_no_wrap(s.to_owned(), mono(size), c);
    let at = place(&g, x, mid, align, size * MONO_CAP);
    let r = Rect::from_min_size(at, g.size());
    p.galley(at, g, c);
    r
}

pub fn measure_mono(p: &Painter, s: &str, size: f32) -> f32 {
    p.layout_no_wrap(s.to_owned(), mono(size), Color32::WHITE).size().x
}

/// Kelvaroq's slant: a bar of 18 x 6 leaning right, its left at `x`, its middle at `mid`.
pub fn slant(p: &Painter, x: f32, mid: f32, c: Color32) {
    let (w, h) = (18.0, 6.0);
    let (t, b) = (mid - h * 0.5, mid + h * 0.5);
    p.add(Shape::convex_polygon(vec![pos2(x + h, t), pos2(x + w, t), pos2(x + w - h, b), pos2(x, b)], c, Stroke::NONE));
}

/// A section's title, as Kelvaroq's labels: the accent's slant, then the title in capitals in the mono face,
/// spaced.
pub fn caps(p: &Painter, x: f32, mid: f32, s: &str, c: Color32) {
    slant(p, x, mid, col(ACCENT, 1.0));
    let size = T_XS - 0.5;
    let mut job = LayoutJob::single_section(
        s.to_uppercase(),
        egui::TextFormat { font_id: mono(size), color: c, extra_letter_spacing: 1.2, ..Default::default() },
    );
    job.wrap.max_rows = 1;
    let g = p.layout_job(job);
    let at = place(&g, x + 18.0 + 10.0, mid, Align::Min, size * MONO_CAP);
    p.galley(at, g, c);
}

// ---- motion -----------------------------------------------------------------------------------------------------

/// An ease-out curve: a quick start, a long settle.
pub fn ease_out(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    1.0 - (1.0 - t).powi(4)
}

/// Values that follow their targets (exponentially, snapping when close), asking for frames only while one still
/// moves: an idle window draws nothing.
#[derive(Default)]
pub struct Anim {
    values: HashMap<Id, f32>,
}

impl Anim {
    /// `id`'s value moved toward `target` at `rate` a second; it starts at `target`, and snaps within `eps`.
    pub fn follow(&mut self, ctx: &egui::Context, id: Id, target: f32, rate: f32, eps: f32) -> f32 {
        let dt = ctx.input(|i| i.stable_dt).clamp(0.001, 1.0 / 30.0);
        let v = self.values.entry(id).or_insert(target);
        if (*v - target).abs() > eps {
            *v += (target - *v) * (1.0 - (-rate * dt).exp());
            if (*v - target).abs() <= eps {
                *v = target;
            } else {
                ctx.request_repaint();
            }
        } else {
            *v = target;
        }
        *v
    }

    /// A 0..1 value for a hover or a state: about 150 ms to settle at `rate` 22.
    pub fn unit(&mut self, ctx: &egui::Context, id: Id, on: bool, rate: f32) -> f32 {
        self.follow(ctx, id, if on { 1.0 } else { 0.0 }, rate, 0.004)
    }

    pub fn set(&mut self, id: Id, v: f32) {
        self.values.insert(id, v);
    }

    /// Whether `id`'s value is where it goes to.
    pub fn rests(&self, id: Id, target: f32) -> bool {
        self.values.get(&id).is_none_or(|v| *v == target)
    }
}

// ---- shapes -----------------------------------------------------------------------------------------------------

/// A soft drop shadow under `r`.
pub fn shadow(p: &Painter, r: Rect, offset_y: f32, blur: f32, alpha: f32) {
    glow(p, r, offset_y, blur, Color32::from_black_alpha((alpha.clamp(0.0, 1.0) * 255.0) as u8));
}

/// `r` blurred in `c`, `offset_y` lower: a shadow, or the glow under Play.
pub fn glow(p: &Painter, r: Rect, offset_y: f32, blur: f32, c: Color32) {
    let s = egui::epaint::Shadow { offset: [0, offset_y.round() as i8], blur: blur.round().clamp(0.0, 255.0) as u8, spread: 0, color: c };
    p.add(s.as_shape(r, CornerRadius::ZERO));
}

/// The corner a shape cuts.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Corner {
    TopRight,
    BottomRight,
}

/// `r`'s outline, clockwise from its top-left, its `corner` cut `cut` points in at 45 degrees (square at 0).
pub fn outline(r: Rect, cut: f32, corner: Corner) -> Vec<Pos2> {
    let c = cut.min(r.width() * 0.5).min(r.height() * 0.5);
    if c < 0.5 {
        return vec![r.left_top(), r.right_top(), r.right_bottom(), r.left_bottom()];
    }
    match corner {
        Corner::TopRight => vec![r.left_top(), pos2(r.right() - c, r.top()), pos2(r.right(), r.top() + c), r.right_bottom(), r.left_bottom()],
        Corner::BottomRight => vec![r.left_top(), r.right_top(), pos2(r.right(), r.bottom() - c), pos2(r.right() - c, r.bottom()), r.left_bottom()],
    }
}

/// `r` filled, its `corner` cut, with a hairline of `edge` just inside the outline (each left out when clear).
pub fn chamfer(p: &Painter, r: Rect, cut: f32, corner: Corner, fill: Color32, edge: Color32) {
    if r.width() < 1.0 || r.height() < 1.0 {
        return;
    }
    if fill.a() > 0 {
        p.add(Shape::convex_polygon(outline(r, cut, corner), fill, Stroke::NONE));
    }
    if edge.a() > 0 {
        // Half a point in, so that the hairline lies on whole pixels at 100 %; the cut moved in with it.
        p.add(Shape::closed_line(outline(r.shrink(0.5), cut - 0.2, corner), Stroke::new(1.0, edge)));
    }
}

/// A card: `r` in `fill`, its top-right corner cut `cut`, its edge the ink at `ring`.
pub fn panel(p: &Painter, r: Rect, cut: f32, fill: Color32, ring: f32) {
    chamfer(p, r, cut, Corner::TopRight, fill, white(ring));
}

/// The accent's fill over `r` (135 degrees: the lighter mint at the top-left, the teal at the bottom-right), its
/// `corner` cut, at alpha `a`.
pub fn accent_fill(p: &Painter, r: Rect, cut: f32, corner: Corner, a: f32) {
    if r.width() < 1.0 || r.height() < 1.0 || a <= 0.0 {
        return;
    }
    let d = vec2(1.0, 1.0) / 2f32.sqrt();
    let t0 = r.left_top().to_vec2().dot(d);
    let span = (r.right_bottom().to_vec2().dot(d) - t0).max(1.0);
    fill_mesh(p, &outline(r, cut, corner), |q| col(accent_at((q.to_vec2().dot(d) - t0) / span), a));
}

/// A convex outline (clockwise) filled with a colour for each place (`at`): its edges split every 8 points so that
/// the colour follows them, and feathered over a pixel as egui's own shapes are.
fn fill_mesh(p: &Painter, pts: &[Pos2], at: impl Fn(Pos2) -> Color32) {
    let n = pts.len();
    let mut dense = Vec::new();
    for i in 0..n {
        let (a, b) = (pts[i], pts[(i + 1) % n]);
        let k = ((b - a).length() / 8.0).ceil().max(1.0) as usize;
        for j in 0..k {
            dense.push(a + (b - a) * (j as f32 / k as f32));
        }
    }
    let m = dense.len();
    // The outward normal of the edge from `a` to `b` (y down, clockwise: its right-hand side).
    let normal = |a: Pos2, b: Pos2| {
        let e = b - a;
        vec2(e.y, -e.x).normalized()
    };
    let feather = 1.0 / p.pixels_per_point();
    let centre = (pts.iter().fold(Vec2::ZERO, |s, q| s + q.to_vec2()) / n as f32).to_pos2();
    let mut mesh = Mesh::default();
    mesh.colored_vertex(centre, at(centre));
    for i in 0..m {
        let (prev, q, next) = (dense[(i + m - 1) % m], dense[i], dense[(i + 1) % m]);
        let (n1, n2) = (normal(prev, q), normal(q, next));
        let bis = (n1 + n2).normalized();
        let off = bis * (feather * 0.5 / bis.dot(n1).max(0.3));
        mesh.colored_vertex(q - off, at(q));
        mesh.colored_vertex(q + off, Color32::TRANSPARENT);
    }
    for i in 0..m as u32 {
        let j = (i + 1) % m as u32;
        let (a_in, a_out, b_in, b_out) = (1 + 2 * i, 2 + 2 * i, 1 + 2 * j, 2 + 2 * j);
        mesh.add_triangle(0, a_in, b_in);
        mesh.add_triangle(a_in, a_out, b_out);
        mesh.add_triangle(a_in, b_out, b_in);
    }
    p.add(Shape::mesh(mesh));
}

/// Kelvaroq's sky over `r`: its glows of teal (right, high), violet (bottom right) and deep blue (top), each fading
/// from its middle to nothing at its edge.
pub fn sky(p: &Painter, r: Rect) {
    for (c, a, at, size) in [(TEAL, 0.11, (0.88, 0.30), (0.42, 0.70)), (VIOLET, 0.45, (1.0, 0.92), (0.40, 0.60)), (DEEP, 0.60, (0.62, 0.0), (0.32, 0.50))] {
        let centre = pos2(r.left() + r.width() * at.0, r.top() + r.height() * at.1);
        glow_ellipse(p, centre, vec2(r.width() * size.0, r.height() * size.1), col(c, a));
    }
}

/// `c` at `centre`, fading smoothly to nothing at `radii` from it.
fn glow_ellipse(p: &Painter, centre: Pos2, radii: Vec2, c: Color32) {
    const SEGMENTS: u32 = 48;
    const RINGS: u32 = 8;
    let mut m = Mesh::default();
    m.colored_vertex(centre, c);
    for k in 1..=RINGS {
        let f = k as f32 / RINGS as f32;
        let left = 1.0 - f;
        let ck = c.gamma_multiply(left * left * (3.0 - 2.0 * left));
        for s in 0..SEGMENTS {
            let ang = s as f32 / SEGMENTS as f32 * std::f32::consts::TAU;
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

/// Kelvaroq's tab: a 120 x 4 bar of the accent on a panel's top edge, from `x`, its right end cut.
pub fn tab(p: &Painter, x: f32, top: f32) {
    let (w, h) = (120.0, 4.0);
    p.add(Shape::convex_polygon(vec![pos2(x, top), pos2(x + w, top), pos2(x + w - h, top + h), pos2(x, top + h)], col(ACCENT, 1.0), Stroke::NONE));
}

/// Button colours: fill at rest, under the pointer, pressed; the text.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Tint {
    /// Secondary (Kelvaroq's button): no fill, a strong edge, ink text.
    Secondary,
    /// Ghost: no fill and no edge; muted text, the ink under the pointer.
    Ghost,
    /// Danger: the danger's edge and text.
    Danger,
}

/// A button's face: `hot` 0..1 under the pointer, `down` pressed, `enabled`. The text's colour.
pub fn button_face(p: &Painter, r: Rect, tint: Tint, hot: f32, down: bool, enabled: bool) -> Color32 {
    let k = if enabled { 1.0 } else { 0.42 };
    let press = if down { 0.05 } else { 0.0 };
    let clear = Color32::TRANSPARENT;
    match tint {
        Tint::Secondary => {
            let edge = BORDER_HEAVY + (BORDER_HOT - BORDER_HEAVY) * hot;
            chamfer(p, r, 0.0, Corner::BottomRight, white((HOVER * hot + press) * k), white(edge * k));
            ink(FG).gamma_multiply(k)
        }
        Tint::Ghost => {
            chamfer(p, r, 0.0, Corner::BottomRight, white((HOVER * hot + press) * k), clear);
            ink(FG_SECONDARY + (FG - FG_SECONDARY) * hot).gamma_multiply(k)
        }
        Tint::Danger => {
            chamfer(p, r, 0.0, Corner::BottomRight, col(ERROR, (STATUS_SOFT * hot + press) * k), col(ERROR, 0.45 * k));
            col(ERROR, k)
        }
    }
}

/// The start card's Play (Kelvaroq's): the accent's fill, its bottom-right corner cut, a glow of it below and the
/// light on its top half; washed white under the pointer, a little smaller pressed. Unusable, a Secondary button's
/// face. The text's colour.
pub fn play_face(p: &Painter, r: Rect, hot: f32, down: bool, enabled: bool) -> Color32 {
    if !enabled {
        return button_face(p, r, Tint::Secondary, 0.0, false, false);
    }
    let r = if down { r.shrink2(r.size() * 0.0125) } else { r };
    let cut = CUT_PLAY.min(r.height() * 0.4);
    glow(p, r.shrink2(vec2(2.0, 2.0)), 5.0, 22.0, col(ACCENT, 0.22 + 0.16 * hot));
    accent_fill(p, r, cut, Corner::BottomRight, 1.0);
    let (top, h) = (r.top(), r.height());
    fill_mesh(p, &outline(r, cut, Corner::BottomRight), |q| col([255, 255, 255], 0.275 * (1.0 - ((q.y - top) / h / 0.55).clamp(0.0, 1.0))));
    chamfer(p, r, cut, Corner::BottomRight, col([255, 255, 255], 0.22 * hot), Color32::TRANSPARENT);
    col(INK_ON_PRIMARY, 1.0)
}

/// A switch (Kelvaroq's): a square track and a square knob; on, the track takes the accent's fill (the amber's when
/// `warn`) and the knob, now at the right, its dark ink. `on` 0..1 slides it.
pub fn switch(p: &Painter, r: Rect, on: f32, hot: f32, warn: bool) {
    chamfer(p, r, 0.0, Corner::TopRight, col(FIELD, 1.0), Color32::TRANSPARENT);
    if on > 0.0 {
        if warn {
            chamfer(p, r, 0.0, Corner::TopRight, col(WARNING, on), Color32::TRANSPARENT);
        } else {
            accent_fill(p, r, 0.0, Corner::TopRight, on);
        }
    }
    let off_edge = white(BORDER_HEAVY + (BORDER_HOT - BORDER_HEAVY) * hot);
    let on_edge = col(if warn { WARNING } else { ACCENT }, 1.0);
    p.rect_stroke(r, CornerRadius::ZERO, Stroke::new(1.0, off_edge.lerp_to_gamma(on_edge, on)), StrokeKind::Inside);
    let knob = 14.0f32.min(r.height() - 6.0);
    let m = (r.height() - knob) * 0.5;
    let x = r.left() + m + (r.width() - 2.0 * m - knob) * on;
    let kr = Rect::from_min_size(pos2(x, r.center().y - knob * 0.5), vec2(knob, knob));
    p.rect_filled(kr, CornerRadius::ZERO, col(mix(MUTED, INK_ON_PRIMARY, on), 1.0));
}

// ---- icons ------------------------------------------------------------------------------------------------------

/// An icon: a glyph of Segoe Fluent Icons (or Segoe MDL2 Assets), else a few lines.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Glyph {
    Page(Icon),
    ChevronDown,
    Check,
    Minimise,
    Maximise,
    Restore,
    Close,
    Undo,
    FolderOpen,
    Info,
    Warning,
}

impl Glyph {
    fn code(self) -> char {
        match self {
            Glyph::Page(i) => match i {
                Icon::Play => '\u{E768}',
                Icon::Star => '\u{E734}',
                Icon::Cog => '\u{E713}',
                Icon::Monitor => '\u{E7F4}',
                Icon::Gauge => '\u{E740}',
                Icon::Sun => '\u{E706}',
                Icon::HalfCircle => '\u{E793}',
                Icon::Folder => '\u{E8B7}',
                Icon::Gamepad => '\u{E7FC}',
                Icon::Keyboard => '\u{E765}',
                Icon::Bolt => '\u{E945}',
                Icon::Chip => '\u{E950}',
                Icon::Picture => '\u{E8B9}',
                Icon::Sliders => '\u{E9E9}',
            },
            Glyph::ChevronDown => '\u{E70D}',
            Glyph::Check => '\u{E73E}',
            Glyph::Minimise => '\u{E921}',
            Glyph::Maximise => '\u{E922}',
            Glyph::Restore => '\u{E923}',
            Glyph::Close => '\u{E8BB}',
            Glyph::Undo => '\u{E7A7}',
            Glyph::FolderOpen => '\u{E838}',
            Glyph::Info => '\u{E946}',
            Glyph::Warning => '\u{E7BA}',
        }
    }
}

/// `g` centred on `c`, `size` px (`icon-2xs` 14, `icon-xs` 16, `icon-sm` 18). `font_icons`: the icon face loaded.
pub fn glyph(p: &Painter, g: Glyph, c: Pos2, size: f32, color: Color32, font_icons: bool) {
    if font_icons {
        let gal = p.layout_no_wrap(g.code().to_string(), FontId::new(size, FontFamily::Name(ICONS.into())), color);
        let s = gal.size();
        p.galley(pos2((c.x - s.x * 0.5).round(), (c.y - s.y * 0.5).round()), gal, color);
        return;
    }
    let st = Stroke::new(1.4, color);
    let h = size * 0.5;
    match g {
        Glyph::Page(i) => drawn_icon(p, i, c.x, c.y, size, color),
        Glyph::ChevronDown => {
            p.add(Shape::line(vec![pos2(c.x - h * 0.6, c.y - h * 0.25), pos2(c.x, c.y + h * 0.35), pos2(c.x + h * 0.6, c.y - h * 0.25)], st));
        }
        Glyph::Check => {
            p.add(Shape::line(vec![pos2(c.x - h * 0.7, c.y), pos2(c.x - h * 0.2, c.y + h * 0.5), pos2(c.x + h * 0.75, c.y - h * 0.5)], st));
        }
        Glyph::Minimise => {
            p.line_segment([pos2(c.x - h * 0.6, c.y), pos2(c.x + h * 0.6, c.y)], Stroke::new(1.0, color));
        }
        Glyph::Maximise => {
            let d = h * 0.55;
            p.rect_stroke(Rect::from_center_size(c, vec2(2.0 * d, 2.0 * d)), CornerRadius::ZERO, Stroke::new(1.0, color), StrokeKind::Inside);
        }
        Glyph::Restore => {
            let d = h * 0.45;
            p.rect_stroke(Rect::from_center_size(c + vec2(-1.5, 1.5), vec2(2.0 * d, 2.0 * d)), CornerRadius::ZERO, Stroke::new(1.0, color), StrokeKind::Inside);
            p.line_segment([pos2(c.x - d + 1.5, c.y - d - 1.5), pos2(c.x + d + 1.5, c.y - d - 1.5)], Stroke::new(1.0, color));
            p.line_segment([pos2(c.x + d + 1.5, c.y - d - 1.5), pos2(c.x + d + 1.5, c.y + d - 1.5)], Stroke::new(1.0, color));
        }
        Glyph::Close => {
            let d = h * 0.55;
            p.line_segment([pos2(c.x - d, c.y - d), pos2(c.x + d, c.y + d)], Stroke::new(1.0, color));
            p.line_segment([pos2(c.x - d, c.y + d), pos2(c.x + d, c.y - d)], Stroke::new(1.0, color));
        }
        Glyph::Undo => {
            let pts: Vec<Pos2> = (0..=12).map(|k| {
                let a = std::f32::consts::PI * (1.1 + 1.3 * k as f32 / 12.0);
                pos2(c.x + a.cos() * h * 0.6, c.y + a.sin() * h * 0.6)
            }).collect();
            p.add(Shape::line(pts, st));
        }
        Glyph::FolderOpen => drawn_icon(p, Icon::Folder, c.x, c.y, size, color),
        Glyph::Info | Glyph::Warning => {
            p.circle_stroke(c, h * 0.8, st);
            p.line_segment([pos2(c.x, c.y - h * 0.1), pos2(c.x, c.y + h * 0.4)], st);
            p.circle_filled(pos2(c.x, c.y - h * 0.4), 1.0, color);
        }
    }
}

/// A page's icon in lines, when no icon face is there.
fn drawn_icon(p: &Painter, which: Icon, cx: f32, cy: f32, s: f32, c: Color32) {
    let st = Stroke::new(1.3, c);
    let h = s * 0.5;
    let at = |x: f32, y: f32| pos2(cx + x * h, cy + y * h);
    use std::f32::consts::PI;
    match which {
        Icon::Monitor => {
            p.rect_stroke(Rect::from_min_max(at(-1.0, -0.8), at(1.0, 0.45)), CornerRadius::ZERO, st, StrokeKind::Middle);
            p.line_segment([at(-0.5, 0.85), at(0.5, 0.85)], st);
        }
        Icon::Gamepad => {
            p.rect_stroke(Rect::from_min_max(at(-1.0, -0.5), at(1.0, 0.55)), CornerRadius::ZERO, st, StrokeKind::Middle);
        }
        Icon::Gauge => {
            let pts = vec![at(0.0, -1.0), at(0.22, -0.22), at(1.0, 0.0), at(0.22, 0.22), at(0.0, 1.0), at(-0.22, 0.22), at(-1.0, 0.0), at(-0.22, -0.22)];
            p.add(Shape::closed_line(pts, st));
        }
        Icon::Sun => {
            p.circle_stroke(pos2(cx, cy), h * 0.42, st);
            for i in 0..8 {
                let a = i as f32 * PI / 4.0;
                p.line_segment([pos2(cx + a.cos() * h * 0.66, cy + a.sin() * h * 0.66), pos2(cx + a.cos() * h, cy + a.sin() * h)], st);
            }
        }
        Icon::HalfCircle | Icon::Cog => {
            p.circle_stroke(pos2(cx, cy), h * 0.8, st);
        }
        Icon::Play => {
            p.add(Shape::closed_line(vec![at(-0.55, -0.8), at(0.8, 0.0), at(-0.55, 0.8)], st));
        }
        Icon::Star => {
            let pts: Vec<Pos2> = (0..10).map(|i| {
                let r = if i % 2 == 0 { 1.0 } else { 0.43 };
                let a = -PI * 0.5 + PI / 5.0 * i as f32;
                pos2(cx + a.cos() * r * h, cy + a.sin() * r * h)
            }).collect();
            p.add(Shape::closed_line(pts, st));
        }
        Icon::Folder => {
            p.add(Shape::closed_line(vec![at(-1.0, -0.72), at(-0.3, -0.72), at(-0.1, -0.48), at(1.0, -0.48), at(1.0, 0.78), at(-1.0, 0.78)], st));
        }
        Icon::Keyboard => {
            p.rect_stroke(Rect::from_min_max(at(-1.0, -0.62), at(1.0, 0.62)), CornerRadius::ZERO, st, StrokeKind::Middle);
        }
        Icon::Picture => {
            p.rect_stroke(Rect::from_min_max(at(-1.0, -0.75), at(1.0, 0.75)), CornerRadius::ZERO, st, StrokeKind::Middle);
            p.add(Shape::line(vec![at(-1.0, 0.5), at(-0.35, -0.15), at(0.1, 0.3), at(0.45, 0.0), at(1.0, 0.5)], st));
        }
        Icon::Chip => {
            p.rect_stroke(Rect::from_min_max(at(-0.6, -0.6), at(0.6, 0.6)), CornerRadius::ZERO, st, StrokeKind::Middle);
            for x in [-0.3, 0.3] {
                for (a, b) in [(-1.0, -0.6), (0.6, 1.0)] {
                    p.line_segment([at(x, a), at(x, b)], st);
                    p.line_segment([at(a, x), at(b, x)], st);
                }
            }
        }
        Icon::Bolt => {
            p.add(Shape::closed_line(vec![at(0.25, -1.0), at(-0.65, 0.15), at(-0.05, 0.15), at(-0.25, 1.0), at(0.65, -0.2), at(0.05, -0.2)], st));
        }
        Icon::Sliders => {
            for (y, x) in [(-0.6, 0.35), (0.0, -0.4), (0.6, 0.1)] {
                p.line_segment([at(-1.0, y), at(1.0, y)], st);
                p.circle_filled(at(x, y), h * 0.2, c);
            }
        }
    }
}

/// A solid play triangle (the primary button's), its middle at `c`, `s` high.
pub fn play_mark(p: &Painter, c: Pos2, s: f32, color: Color32) {
    let h = s * 0.5;
    p.add(Shape::convex_polygon(vec![pos2(c.x - h * 0.7, c.y - h), pos2(c.x + h * 0.95, c.y), pos2(c.x - h * 0.7, c.y + h)], color, Stroke::NONE));
}

/// The app's mark: a square of the raised blue, its bottom-right corner cut, with the mint play mark (also the
/// window's icon).
#[allow(dead_code)]
pub fn app_mark(p: &Painter, r: Rect) {
    chamfer(p, r, r.height() * 0.3, Corner::BottomRight, col(MENU, 1.0), white(BORDER_HEAVY));
    play_mark(p, r.center() + vec2(r.width() * 0.04, 0.0), r.height() * 0.46, col(ACCENT, 1.0));
}

/// The window's icon: the app's mark.
pub fn window_icon() -> egui::IconData {
    let n = 64usize;
    let mut rgba = vec![0u8; n * n * 4];
    // The square, its bottom-right corner cut 18 in.
    let inside = |x: f32, y: f32| x + y <= 2.0 * n as f32 - 18.0;
    let tri = [vec2(23.0, 17.0), vec2(47.0, 32.0), vec2(23.0, 47.0)];
    let in_tri = |px: f32, py: f32| {
        let s = |a: egui::Vec2, b: egui::Vec2, c: egui::Vec2| (a.x - c.x) * (b.y - c.y) - (b.x - c.x) * (a.y - c.y);
        let p = vec2(px, py);
        let (d1, d2, d3) = (s(p, tri[0], tri[1]), s(p, tri[1], tri[2]), s(p, tri[2], tri[0]));
        !((d1 < 0.0 || d2 < 0.0 || d3 < 0.0) && (d1 > 0.0 || d2 > 0.0 || d3 > 0.0))
    };
    for y in 0..n {
        for x in 0..n {
            let (fx, fy) = (x as f32 + 0.5, y as f32 + 0.5);
            if !inside(fx, fy) {
                continue;
            }
            let c = if in_tri(fx, fy) { [ACCENT[0], ACCENT[1], ACCENT[2], 255] } else { [MENU[0], MENU[1], MENU[2], 255] };
            rgba[(y * n + x) * 4..][..4].copy_from_slice(&c);
        }
    }
    egui::IconData { rgba, width: n as u32, height: n as u32 }
}

/// The keyboard's place (Kelvaroq's focus ring): a mint square 2 points wide, 2 to 4 points outside `r`, at `a` of
/// its strength.
pub fn focus_ring(p: &Painter, r: Rect, a: f32) {
    if a > 0.0 {
        p.rect_stroke(r.expand(4.0), CornerRadius::ZERO, Stroke::new(2.0, col(ACCENT, a)), StrokeKind::Inside);
    }
}
