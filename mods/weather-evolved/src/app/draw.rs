//! What the app draws with: the phone's picture, text, cards and icons.
//!
//! Sizes and places are pixels of the phone's 512x1024 screen. In the game that is about 350 pixels
//! wide, so no text is below [`SMALLEST`].

// (Where a text goes takes that many.)
#![allow(clippy::too_many_arguments)]

use std::f32::consts::PI;

use tiny_skia::{
    Color, FillRule, GradientStop, LineCap, LineJoin, LinearGradient, Mask, Paint, Path, PathBuilder, Pixmap, PixmapPaint, Point,
    RadialGradient, Rect, Shader, SpreadMode, Stroke, StrokeDash, Transform,
};
use ttf_parser::{Face, OutlineBuilder, Tag};

use crate::season::Season;

pub const WIDTH: u32 = 512;
pub const HEIGHT: u32 = 1024;
/// The smallest text that can be read in the game.
pub const SMALLEST: f32 = 20.0;

/// Inter Tight (SIL Open Font License, beside it), its letters for Latin languages only.
static FONT: &[u8] = include_bytes!("../../assets/app/InterTight.ttf");

/// Red, green, blue, and how much of it covers (0 to 1).
pub type Ink = ([u8; 3], f32);
pub const WHITE: Ink = ([255; 3], 1.0);
pub const RAIN: [u8; 3] = [0x5C, 0xC8, 0xFF];

/// White that covers `a` of what is under it: the cards.
pub const fn glass(a: f32) -> Ink {
    ([255; 3], a)
}

fn colour(([r, g, b], a): Ink) -> Color {
    Color::from_rgba8(r, g, b, (a.clamp(0.0, 1.0) * 255.0).round() as u8)
}

fn hex(rgb: u32) -> [u8; 3] {
    [(rgb >> 16) as u8, (rgb >> 8) as u8, rgb as u8]
}

/// How heavy the letters are.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Weight {
    Regular,
    Medium,
    Bold,
}

/// Which end of a text its place is about.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Align {
    Left,
    Middle,
    Right,
}

/// The font in its three weights.
pub struct Font([Face<'static>; 3]);

impl Font {
    /// `None` if the font can't be read.
    pub fn new() -> Option<Font> {
        let face = |weight: f32| {
            let mut face = Face::parse(FONT, 0).ok()?;
            face.set_variation(Tag::from_bytes(b"wght"), weight)?;
            Some(face)
        };
        Some(Font([face(400.0)?, face(500.0)?, face(600.0)?]))
    }

    fn face(&self, w: Weight) -> &Face<'static> {
        &self.0[w as usize]
    }

    /// Whether it has every letter of `text`.
    pub fn has(&self, text: &str) -> bool {
        text.chars().all(|c| self.0[0].glyph_index(c).is_some())
    }

    /// The letters are set a little apart, but for the big figures, which are set closer.
    fn apart(size: f32) -> f32 {
        if size > 100.0 { -0.01 * size } else { 0.01 * size }
    }

    pub fn width(&self, text: &str, size: f32, w: Weight) -> f32 {
        let face = self.face(w);
        let scale = size / face.units_per_em() as f32;
        text.chars().map(|c| Self::advance(face, c) * scale + Self::apart(size)).sum()
    }

    fn advance(face: &Face, c: char) -> f32 {
        face.glyph_index(c).and_then(|g| face.glyph_hor_advance(g)).unwrap_or(0) as f32
    }

    /// The outline of `text` with its first letter at `x` and the line it stands on at `y`.
    fn outline(&self, text: &str, mut x: f32, y: f32, size: f32, w: Weight) -> Option<Path> {
        let face = self.face(w);
        let scale = size / face.units_per_em() as f32;
        let mut to = Outline { path: PathBuilder::new(), x: 0.0, y, scale };
        for c in text.chars() {
            to.x = x;
            if let Some(g) = face.glyph_index(c) {
                face.outline_glyph(g, &mut to);
            }
            x += Self::advance(face, c) * scale + Self::apart(size);
        }
        to.path.finish()
    }
}

/// Puts the font's outlines, which point up, on the screen.
struct Outline {
    path: PathBuilder,
    x: f32,
    y: f32,
    scale: f32,
}

impl Outline {
    fn at(&self, x: f32, y: f32) -> (f32, f32) {
        (self.x + x * self.scale, self.y - y * self.scale)
    }
}

impl OutlineBuilder for Outline {
    fn move_to(&mut self, x: f32, y: f32) {
        let (x, y) = self.at(x, y);
        self.path.move_to(x, y);
    }
    fn line_to(&mut self, x: f32, y: f32) {
        let (x, y) = self.at(x, y);
        self.path.line_to(x, y);
    }
    fn quad_to(&mut self, x1: f32, y1: f32, x: f32, y: f32) {
        let ((x1, y1), (x, y)) = (self.at(x1, y1), self.at(x, y));
        self.path.quad_to(x1, y1, x, y);
    }
    fn curve_to(&mut self, x1: f32, y1: f32, x2: f32, y2: f32, x: f32, y: f32) {
        let ((x1, y1), (x2, y2), (x, y)) = (self.at(x1, y1), self.at(x2, y2), self.at(x, y));
        self.path.cubic_to(x1, y1, x2, y2, x, y);
    }
    fn close(&mut self) {
        self.path.close();
    }
}

/// The icons, each drawn in a square of 64.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Icon {
    Sun,
    Moon,
    SunCloud,
    MoonCloud,
    Clouds,
    /// The same with a grey one in front.
    Overcast,
    /// Mist and fog, day or night.
    Mist,
    /// Heat haze.
    Haze,
    /// A shower with open sky around it.
    SunRain,
    MoonRain,
    CloudRain,
    Rain,
    Storm,
    Hurricane,
    /// The best moments: a parasol, a car without a roof, wet streets by night, the sun going down, a sky
    /// full of stars, the sun behind mist, and so on.
    Beach,
    Car,
    Neon,
    Sunset,
    Stars,
    Dawn,
    FullMoon,
    PerfectDay,
    Sunrise,
    Moonrise,
    /// Sun yet, and a cloud with lightning.
    Calm,
    Rainbow,
    Umbrella,
    /// A palm under the evening's moon.
    Palm,
    FoggyCity,
    /// Clouds as tall as towers beside the sun going down.
    TallClouds,
    /// The sun over the sea, behind fog.
    SeaFog,
    /// A street lamp in thick fog.
    StreetLamp,
    /// Wind with sand in it, and the sun going down behind some.
    Sandstorm,
    SandSunset,
    /// The sign of a season, in its colour.
    Season(Season),
}

/// The small signs beside a heading, with their width and height.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sign {
    Pin,
    Drop,
    Clock,
    Calendar,
    Warning,
    Bell,
    /// These and the bell are for the tabs too.
    Weather,
    Thermometer,
    Sunrise,
    Star,
    Gear,
    Season(Season),
}

impl Sign {
    pub const fn size(self) -> (f32, f32) {
        match self {
            Sign::Pin => (26.0, 34.0),
            Sign::Drop => (24.0, 34.0),
            Sign::Clock | Sign::Calendar => (30.0, 30.0),
            Sign::Warning => (32.0, 30.0),
            Sign::Bell | Sign::Weather | Sign::Thermometer | Sign::Sunrise | Sign::Star | Sign::Gear | Sign::Season(_) => (34.0, 34.0),
        }
    }
}

/// The colour of a season.
pub const fn season_ink(season: Season) -> Ink {
    let rgb = match season {
        Season::Winter => [0xA6, 0xDC, 0xFF],
        Season::Spring => [0x8E, 0xDB, 0x86],
        Season::Summer => [0xFF, 0xCB, 0x55],
        Season::Autumn => [0xF5, 0x8B, 0x45],
    };
    (rgb, 1.0)
}

const MOON: &str = "M31 6 C26.03 5.15 20.94 6.55 17.11 9.82 C13.27 13.08 11.08 17.89 11.13 22.93 C11.18 27.97 13.47 32.72 17.37 35.91 C21.27 39.11 26.38 40.4 31.33 39.45 C36.28 38.5 40.56 35.41 43 31 C39.02 31.22 35.12 29.86 32.15 27.2 C29.19 24.54 27.4 20.82 27.18 16.84 C26.96 12.86 28.34 8.96 31 6 Z";
const BOLT: &str = "M34 37 L25 50 L31.5 50 L27.5 61 L40.5 46 L33.5 46 L38.5 37 Z";
const ARMS: &str = "M-14 -2 C-16 -16 -4 -25 14 -27 C5 -23 3 -19 2 -13 Z M14 2 C16 16 4 25 -14 27 C-5 23 -3 19 -2 13 Z";
const PIN: &str = "M13 1 C6.4 1 1 6.3 1 12.8 C1 21 13 33 13 33 C13 33 25 21 25 12.8 C25 6.3 19.6 1 13 1 Z M13 17.5 C11.21 17.5 9.56 16.55 8.67 15 C7.78 13.45 7.78 11.55 8.67 10 C9.56 8.45 11.21 7.5 13 7.5 C14.79 7.5 16.44 8.45 17.33 10 C18.22 11.55 18.22 13.45 17.33 15 C16.44 16.55 14.79 17.5 13 17.5 Z";
const DROP: &str = "M12 2 C12 2 2 14 2 21.5 C2 25.07 3.91 28.37 7 30.16 C10.09 31.95 13.91 31.95 17 30.16 C20.09 28.37 22 25.07 22 21.5 C22 14 12 2 12 2 Z";
const WARNING: &str = "M16 2 L31 28 L1 28 Z";
/// The signs of the tabs, in lines.
const CLOUD_LINE: &str = "M11 27 L24 27 C27.05 26.87 29.52 24.46 29.73 21.41 C29.93 18.36 27.81 15.64 24.8 15.1 C23.28 11.62 19.63 9.58 15.87 10.09 C12.11 10.6 9.14 13.54 8.6 17.3 C6.02 18.05 4.49 20.7 5.13 23.3 C5.78 25.91 8.37 27.54 11 27 Z M20.5 9.5 C22.58 8.69 24.94 9.11 26.62 10.58 C28.3 12.05 29.02 14.33 28.5 16.5 M24.5 3.5 L24.5 5.5 M31.5 7 L30 8.4";
const THERMOMETER: &str = "M13.5 19.5 L13.5 8 C13.5 6.07 15.07 4.5 17 4.5 C18.93 4.5 20.5 6.07 20.5 8 L20.5 19.5 C22.93 21.05 24.05 24.03 23.24 26.8 C22.43 29.57 19.89 31.48 17 31.48 C14.11 31.48 11.57 29.57 10.76 26.8 C9.95 24.03 11.07 21.05 13.5 19.5 Z M17 12 L17 24";
const SUNRISE: &str = "M9 22 C9 17.58 12.58 14 17 14 C21.42 14 25 17.58 25 22 M3 22 L31 22 M9 28 L25 28 M17 6 L17 9.5 M5.7 10.7 L8.2 13.2 M28.3 10.7 L25.8 13.2";
const STAR: &str = "M17 4.5 L20.9 12.5 L29.7 13.7 L23.3 19.8 L24.9 28.5 L17 24.3 L9.1 28.5 L10.7 19.8 L4.3 13.7 L13.1 12.5 Z";
const GEAR: &str = "M14.23 6.98 L14.63 3.2 L19.37 3.2 L19.77 6.98 L22.13 7.95 L25.08 5.57 L28.43 8.92 L26.05 11.87 L27.02 14.23 L30.8 14.63 L30.8 19.37 L27.02 19.77 L26.05 22.13 L28.43 25.08 L25.08 28.43 L22.13 26.05 L19.77 27.02 L19.37 30.8 L14.63 30.8 L14.23 27.02 L11.87 26.05 L8.92 28.43 L5.57 25.08 L7.95 22.13 L6.98 19.77 L3.2 19.37 L3.2 14.63 L6.98 14.23 L7.95 11.87 L5.57 8.92 L8.92 5.57 L11.87 7.95 Z";
const BELL: &str = "M8 24 L8 15 C8 10.03 12.03 6 17 6 C21.97 6 26 10.03 26 15 L26 24 L28.5 26.5 L5.5 26.5 Z M14 30.5 L20 30.5";
/// The parts of the pictures of the best moments.
const SHADE: &str = "M8 30 C9.16 22.25 14.75 15.89 22.28 13.74 C29.82 11.59 37.92 14.04 43 20 Z";
const SHADE_WHITE: &str = "M8 30 C9.79 24.33 14 19.75 19.5 17.5 L25 25 Z";
const WAVES: &str = "M4 55 C10 50 15 50 21 55 C27 60 32 60 38 55 C44 50 49 50 60 54";
const CAR: &str = "M5 42 C5 36 7 34 13 33 L22 32 L30 24 L36 24 L33 32 L47 32 C55 32 59 35 59 41 L59 44 L5 44 Z";
const HOUSES: &str = "M10 6 L24 6 L24 38 L10 38 Z M28 14 L40 14 L40 38 L28 38 Z M44 9 L55 9 L55 38 L44 38 Z";
const WINDOWS: &str = "M14 12 L20 12 M14 19 L20 19 M14 26 L20 26 M32 20 L36 20 M32 27 L36 27 M48 15 L51 15 M48 22 L51 22 M48 29 L51 29";
const PINK: &str = "M12 48 L22 48 M30 47 L39 47 M46 48 L54 48";
const BLUE: &str = "M9 55 L25 55 M31 55 L43 55 M48 55 L55 55";
const HALF_SUN: &str = "M12 40 C12 28.95 20.95 20 32 20 C43.05 20 52 28.95 52 40 Z";
const HALF_SUN_IN: &str = "M17 40 C17 31.72 23.72 25 32 25 C40.28 25 47 31.72 47 40 Z";
const GLOW: &str = "M14 48 L50 48 M22 56 L42 56";
const GLOW_RAYS: &str = "M32 8 L32 13 M9 18 L13 21.5 M55 18 L51 21.5";
const STARS: &str = "M24 8 L28 19 L39 23 L28 27 L24 38 L20 27 L9 23 L20 19 Z M46 30 L48.5 37 L55.5 39.5 L48.5 42 L46 49 L43.5 42 L36.5 39.5 L43.5 37 Z";
const TOWER: &str = "M25 51 C17 51 15 41 22 38 C18 31 23 24 29 25 C27 16 33 8 41 9 C50 7 56 15 52 22 C59 24 60 33 55 37 C62 41 60 51 53 51 Z";
const TOWER_LIT: &str = "M25 51 C17 51 15 41 22 38 C18 31 23 24 29 25 C27 16 33 8 41 9 C34 13 32 21 35 28 C28 28 25 34 29 40 C24 42 25 48 30 51 Z";
const SPARKLE: &str = "M53 3 L55.5 9.5 L62 12 L55.5 14.5 L53 21 L50.5 14.5 L44 12 L50.5 9.5 Z";
const DAY_RAYS: &str = "M32 7 L32 13 M10.5 17 L15 21.5 M53.5 17 L49 21.5 M3 34 L7 35 M61 34 L57 35";
const HALF_MOON_SPOTS: [(f32, f32, f32); 3] = [(25.0, 30.0, 3.4), (37.0, 25.0, 2.4), (41.0, 35.0, 3.0)];
const SHELTER: &str = "M7 37 C7 23 18 13 32 13 C46 13 57 23 57 37 C53 33 45 33 41 37 C37 33 27 33 23 37 C19 33 11 33 7 37 Z";
const HANDLE: &str = "M32 9 L32 14 M32 36 L32 53 C32 59.5 42 59.5 42 53";
const TRUNK: &str = "M27 60 C31 48 32 38 29 25";
const LEAVES: &str = "M29 25 C22 15 12 16 7 24 C15 21 23 22 29 25 Z M29 25 C31 13 23 6 14 7 C21 11 26 17 29 25 Z M29 25 C34 13 45 13 51 21 C43 19 35 20 29 25 Z M29 25 C39 22 47 29 47 38 C42 31 36 27 29 25 Z M29 25 C20 24 13 31 13 40 C18 33 23 28 29 25 Z";
/// The dark spots of the moon: across, down and how big, on a face of 100.
const SPOTS: [(f32, f32, f32); 4] = [(36.0, 36.0, 9.0), (58.0, 28.0, 6.0), (62.0, 58.0, 11.0), (38.0, 66.0, 7.0)];

/// A path written as SVG has it: M, L and C with absolute numbers, and Z.
fn shape(d: &str) -> Option<Path> {
    let mut b = PathBuilder::new();
    let mut parts = d.split_whitespace().peekable();
    while let Some(part) = parts.next() {
        let (command, first) = part.split_at(1);
        let mut n = [0.0; 6];
        let count = match command {
            "M" | "L" => 2,
            "C" => 6,
            _ => 0,
        };
        for (i, n) in n.iter_mut().enumerate().take(count) {
            *n = if i == 0 { first } else { parts.next()? }.parse().ok()?;
        }
        match command {
            "M" => b.move_to(n[0], n[1]),
            "L" => b.line_to(n[0], n[1]),
            "C" => b.cubic_to(n[0], n[1], n[2], n[3], n[4], n[5]),
            _ => b.close(),
        }
    }
    b.finish()
}

fn solid(ink: Ink) -> Paint<'static> {
    let mut p = Paint { anti_alias: true, ..Paint::default() };
    p.set_color(colour(ink));
    p
}

fn shaded(shader: Option<Shader<'static>>, or: Ink) -> Paint<'static> {
    match shader {
        Some(shader) => Paint { shader, anti_alias: true, ..Paint::default() },
        None => solid(or),
    }
}

fn stops<const N: usize>(all: [(f32, Ink); N]) -> Vec<GradientStop> {
    all.into_iter().map(|(at, ink)| GradientStop::new(at, colour(ink))).collect()
}

/// From `top` at `y0` to `bottom` at `y1`.
fn down(y0: f32, y1: f32, top: Ink, bottom: Ink) -> Option<Shader<'static>> {
    let (from, to) = (Point::from_xy(0.0, y0), Point::from_xy(0.0, y1));
    LinearGradient::new(from, to, stops([(0.0, top), (1.0, bottom)]), SpreadMode::Pad, Transform::identity())
}

/// Black in two tones, for the round part of a cloud.
fn puff(x: f32, y: f32, r: f32, inner: u32, outer: u32) -> Option<Shader<'static>> {
    let at = Point::from_xy(x, y);
    let stops = stops([(0.0, (hex(inner), 1.0)), (1.0, (hex(outer), 1.0))]);
    RadialGradient::new(at, 0.0, at, r, stops, SpreadMode::Pad, Transform::identity())
}

fn circle(x: f32, y: f32, r: f32) -> Option<Path> {
    PathBuilder::from_circle(x, y, r)
}

/// Points on the way from `a` to `b`, drawn over to `by`.
fn bend(a: (f32, f32), by: (f32, f32), b: (f32, f32)) -> Vec<(f32, f32)> {
    const PARTS: i32 = 16;
    let at = |t: f32, a: f32, by: f32, b: f32| (1.0 - t) * (1.0 - t) * a + 2.0 * (1.0 - t) * t * by + t * t * b;
    (0..=PARTS).map(|i| i as f32 / PARTS as f32).map(|t| (at(t, a.0, by.0, b.0), at(t, a.1, by.1, b.1))).collect()
}

/// From one point to the next.
fn along(points: &[(f32, f32)]) -> Option<Path> {
    let (first, rest) = points.split_first()?;
    let mut b = PathBuilder::new();
    b.move_to(first.0, first.1);
    rest.iter().for_each(|&(x, y)| b.line_to(x, y));
    b.finish()
}

/// A box with round corners.
fn rounded(x: f32, y: f32, w: f32, h: f32, r: f32) -> Option<Path> {
    let r = r.min(w / 2.0).min(h / 2.0);
    if r <= 0.0 {
        return Rect::from_xywh(x, y, w, h).map(PathBuilder::from_rect);
    }
    // How far a curve's handles are out for it to look like a quarter of a circle.
    let k = r * 0.5523;
    let (x1, y1) = (x + w, y + h);
    let mut b = PathBuilder::new();
    b.move_to(x + r, y);
    b.line_to(x1 - r, y);
    b.cubic_to(x1 - r + k, y, x1, y + r - k, x1, y + r);
    b.line_to(x1, y1 - r);
    b.cubic_to(x1, y1 - r + k, x1 - r + k, y1, x1 - r, y1);
    b.line_to(x + r, y1);
    b.cubic_to(x + r - k, y1, x, y1 - r + k, x, y1 - r);
    b.line_to(x, y + r);
    b.cubic_to(x, y + r - k, x + r - k, y, x + r, y);
    b.close();
    b.finish()
}

/// The top `h` of a box with round corners, for the strip of a card's heading.
fn round_top(x: f32, y: f32, w: f32, h: f32, r: f32) -> Option<Path> {
    let (k, x1, y1) = (r * 0.5523, x + w, y + h);
    let mut b = PathBuilder::new();
    b.move_to(x, y1);
    b.line_to(x, y + r);
    b.cubic_to(x, y + r - k, x + r - k, y, x + r, y);
    b.line_to(x1 - r, y);
    b.cubic_to(x1 - r + k, y, x1, y + r - k, x1, y + r);
    b.line_to(x1, y1);
    b.close();
    b.finish()
}

/// The picture being drawn.
pub struct Canvas<'a> {
    map: Pixmap,
    pub font: &'a Font,
}

impl<'a> Canvas<'a> {
    /// A dark one.
    pub fn new(font: &'a Font, width: u32, height: u32) -> Option<Canvas<'a>> {
        Some(Canvas { map: Pixmap::new(width, height)?, font })
    }

    /// The picture's red, green, blue and alpha bytes. It covers its whole place, so its colours are as
    /// they are.
    pub fn bytes(&self) -> &[u8] {
        self.map.data()
    }

    /// The bytes of a picture that has see-through parts.
    pub fn see_through(self) -> Vec<u8> {
        self.map.take_demultiplied()
    }

    /// Lays `picture` over all of it.
    pub fn cover(&mut self, picture: &Pixmap) {
        self.map.draw_pixmap(0, 0, picture.as_ref(), &PixmapPaint::default(), Transform::identity(), None);
    }

    /// Lays the top `rows` rows of `picture` over what is there.
    pub fn cover_top(&mut self, picture: &Pixmap, rows: u32) {
        let bytes = (rows * WIDTH * 4) as usize;
        if let (Some(to), Some(from)) = (self.map.data_mut().get_mut(..bytes), picture.data().get(..bytes)) {
            to.copy_from_slice(from);
        }
    }

    fn fill(&mut self, path: Option<Path>, paint: &Paint, at: Transform) {
        if let Some(path) = path {
            self.map.fill_path(&path, paint, FillRule::EvenOdd, at, None);
        }
    }

    fn stroke(&mut self, path: Option<Path>, ink: Ink, width: f32, at: Transform) {
        if let Some(path) = path {
            let stroke = Stroke { width, line_cap: LineCap::Round, line_join: LineJoin::Round, ..Stroke::default() };
            self.map.stroke_path(&path, &solid(ink), &stroke, at, None);
        }
    }

    pub fn rect(&mut self, x: f32, y: f32, w: f32, h: f32, ink: Ink) {
        if let Some(r) = Rect::from_xywh(x, y, w, h) {
            self.map.fill_rect(r, &solid(ink), Transform::identity(), None);
        }
    }

    pub fn card(&mut self, x: f32, y: f32, w: f32, h: f32, r: f32, ink: Ink) {
        self.fill(rounded(x, y, w, h, r), &solid(ink), Transform::identity());
    }

    /// A card that is clear at its top and has `bottom` at its end.
    pub fn fading_card(&mut self, x: f32, y: f32, w: f32, h: f32, r: f32, bottom: Ink) {
        let paint = shaded(down(y, y + h, (bottom.0, 0.0), bottom), bottom);
        self.fill(rounded(x, y, w, h, r), &paint, Transform::identity());
    }

    /// The strip of a heading over a card.
    pub fn strip(&mut self, x: f32, y: f32, w: f32, h: f32, r: f32, ink: Ink) {
        self.fill(round_top(x, y, w, h, r), &solid(ink), Transform::identity());
    }

    /// The outline round the chosen card, a little outside it.
    pub fn chosen(&mut self, x: f32, y: f32, w: f32, h: f32, r: f32) {
        self.stroke(rounded(x - 4.5, y - 4.5, w + 9.0, h + 9.0, r + 4.5), WHITE, 3.0, Transform::identity());
    }

    /// Writes `text` in a line whose top is at `y` and which is `line` high. Where it ends.
    pub fn text(&mut self, text: &str, x: f32, y: f32, line: f32, size: f32, w: Weight, align: Align) -> f32 {
        self.text_ink(text, x, y, line, size, w, align, WHITE)
    }

    /// The same in another color.
    pub fn text_ink(&mut self, text: &str, x: f32, y: f32, line: f32, size: f32, w: Weight, align: Align, ink: Ink) -> f32 {
        let width = self.font.width(text, size, w);
        let left = match align {
            Align::Left => x,
            Align::Middle => x - width / 2.0,
            Align::Right => x - width,
        };
        // The font is 0.969 of its size high over the line it stands on, and 0.241 deep under it.
        let base = y + (line - size * 1.21) / 2.0 + size * 0.969;
        let path = self.font.outline(text, left, base, size, w);
        if let Some(path) = path {
            self.map.fill_path(&path, &solid(ink), FillRule::Winding, Transform::identity(), None);
        }
        left + width
    }

    /// The size at which `text` is no wider than `room`, from `size` down to the smallest that can be
    /// read; `None` if it is wider even so.
    pub fn fitting(&self, text: &str, room: f32, size: f32, w: Weight) -> Option<f32> {
        let mut size = size;
        while self.font.width(text, size, w) > room {
            size -= 0.5;
            if size < SMALLEST {
                return None;
            }
        }
        Some(size)
    }

    /// Writes the first of `texts` that fits in `room`, as large as it does up to `size`; the last one
    /// cut short if none does.
    pub fn text_in(&mut self, texts: &[&str], room: f32, x: f32, y: f32, line: f32, size: f32, w: Weight) {
        for text in texts {
            if let Some(size) = self.fitting(text, room, size, w) {
                self.text(text, x, y, line, size, w, Align::Left);
                return;
            }
        }
        let Some(last) = texts.last() else { return };
        let mut cut: Vec<char> = last.chars().collect();
        while !cut.is_empty() {
            cut.pop();
            let short = format!("{}…", cut.iter().collect::<String>().trim_end());
            if self.font.width(&short, SMALLEST, w) <= room {
                self.text(&short, x, y, line, SMALLEST, w, Align::Left);
                return;
            }
        }
    }

    /// The words of `text` in lines no longer than `room`.
    pub fn wrapped(&self, text: &str, room: f32, size: f32, w: Weight) -> Vec<String> {
        let mut lines: Vec<String> = Vec::new();
        for word in text.split_whitespace() {
            let longer = lines.last().map(|l| format!("{l} {word}")).filter(|l| self.font.width(l, size, w) <= room);
            match (longer, lines.last_mut()) {
                (Some(longer), Some(last)) => *last = longer,
                _ => lines.push(word.into()),
            }
        }
        lines
    }

    pub fn sign(&mut self, sign: Sign, x: f32, y: f32) {
        let at = Transform::from_translate(x, y);
        match sign {
            Sign::Pin => self.fill(shape(PIN), &solid(WHITE), at),
            Sign::Drop => self.fill(shape(DROP), &solid(WHITE), at),
            Sign::Bell | Sign::Weather | Sign::Thermometer | Sign::Sunrise | Sign::Star | Sign::Gear => self.line_sign(sign, x, y, WHITE),
            Sign::Season(season) => self.season(season, x, y, sign.size().0, WHITE),
            Sign::Clock => {
                self.stroke(circle(15.0, 15.0, 12.5), WHITE, 3.0, at);
                self.stroke(shape("M15 8 L15 15 L20 18"), WHITE, 3.0, at);
            }
            Sign::Calendar => {
                self.stroke(rounded(2.5, 5.0, 25.0, 22.0, 4.0), WHITE, 3.0, at);
                self.stroke(shape("M3 12.5 L27 12.5 M9.5 2 L9.5 7 M20.5 2 L20.5 7"), WHITE, 3.0, at);
            }
            Sign::Warning => {
                let red = (hex(0xC23A26), 1.0);
                self.fill(shape(WARNING), &solid(WHITE), at);
                self.stroke(shape(WARNING), WHITE, 2.0, at);
                self.stroke(shape("M16 11 L16 19 M16 23.5 L16 24"), red, 3.5, at);
            }
        }
    }

    /// One of the tabs' signs, in lines of this ink.
    pub fn line_sign(&mut self, sign: Sign, x: f32, y: f32, ink: Ink) {
        let at = Transform::from_translate(x, y);
        let lines = match sign {
            Sign::Weather => CLOUD_LINE,
            Sign::Thermometer => THERMOMETER,
            Sign::Sunrise => SUNRISE,
            Sign::Star => STAR,
            Sign::Gear => GEAR,
            _ => BELL,
        };
        self.stroke(shape(lines), ink, 2.8, at);
        if sign == Sign::Thermometer {
            self.fill(circle(17.0, 25.0, 3.0), &solid(ink), at);
        }
        if sign == Sign::Gear {
            self.stroke(circle(17.0, 17.0, 4.3), ink, 2.8, at);
        }
    }

    /// The sign of a season in a square of `size`, in lines: a snowflake, a flower, a palm, a leaf.
    pub fn season(&mut self, season: Season, x: f32, y: f32, size: f32, ink: Ink) {
        let (k, wide) = (size / 100.0, (size * 0.075).max(2.3));
        // (All of it in a square of 100.)
        let mut line = |points: Vec<(f32, f32)>, wide: f32| {
            let points: Vec<_> = points.into_iter().map(|(a, b)| (x + a * k, y + b * k)).collect();
            self.line(&points, ink, wide);
        };
        let around = |r: f32, turn: f32| (50.0 + r * turn.cos(), 50.0 + r * turn.sin());
        match season {
            Season::Winter => {
                for turn in (0..6).map(|i| PI / 3.0 * i as f32 + PI / 6.0) {
                    line(vec![(50.0, 50.0), around(45.0, turn)], wide);
                    line(vec![around(41.0, turn + 0.42), around(25.0, turn), around(41.0, turn - 0.42)], wide * 0.9);
                }
            }
            Season::Spring => {
                for turn in (0..5).map(|i| PI * 0.4 * i as f32 - PI / 2.0) {
                    // A petal: out from the middle, and back.
                    let tip = around(50.0, turn);
                    let out = bend(around(15.0, turn - 0.5), around(47.0, turn - 0.72), tip);
                    line([out, bend(tip, around(47.0, turn + 0.72), around(15.0, turn + 0.5))].concat(), wide * 0.9);
                }
                self.dot(x + 50.0 * k, y + 50.0 * k, 9.0 * k, ink, None);
            }
            Season::Summer => {
                let top = (55.0, 38.0);
                line(bend((40.0, 97.0), (47.0, 68.0), top), wide * 1.25);
                let leaves = [((28.0, 24.0), (8.0, 58.0)), ((30.0, 8.0), (10.0, 26.0)), ((58.0, 10.0), (76.0, 6.0)), ((84.0, 18.0), (96.0, 38.0)), ((78.0, 34.0), (82.0, 66.0))];
                leaves.into_iter().for_each(|(by, tip)| line(bend(top, by, tip), wide));
            }
            Season::Autumn => {
                let (stem, tip) = ((24.0, 76.0), (90.0, 10.0));
                line([bend(stem, (6.0, 22.0), tip), bend(tip, (84.0, 94.0), stem)].concat(), wide);
                line(bend((8.0, 94.0), (32.0, 62.0), (64.0, 36.0)), wide);
            }
        }
    }

    /// A line through these points.
    pub fn line(&mut self, points: &[(f32, f32)], ink: Ink, width: f32) {
        self.stroke(along(points), ink, width, Transform::identity());
    }

    /// A line from `x` to `x + w` that goes `high` up and down around `y`, highest in its middle. It fades and
    /// comes to rest towards its ends, with a glow around it.
    pub fn wave(&mut self, x: f32, y: f32, w: f32, high: f32) {
        // (With a half one it is the same from both ends.)
        const WAVES: f32 = 2.5;
        let points: Vec<(f32, f32)> = (0..=w as i32)
            .map(|i| {
                let at = i as f32 / w;
                let run = (at * PI).sin().max(0.0).powf(0.7);
                (x + i as f32, y - high * run * (at * WAVES * std::f32::consts::TAU).sin())
            })
            .collect();
        let across = |ink: Ink, ends: f32| {
            let stops = stops([(0.0, (ink.0, ends)), (0.22, ink), (0.78, ink), (1.0, (ink.0, ends))]);
            shaded(LinearGradient::new(Point::from_xy(x, y), Point::from_xy(x + w, y), stops, SpreadMode::Pad, Transform::identity()), ink)
        };
        let Some(path) = along(&points) else { return };
        for (ink, ends, width) in [(glass(0.07), 0.0, 13.0), (glass(0.09), 0.0, 8.0), (WHITE, 0.3, 4.0)] {
            let stroke = Stroke { width, line_cap: LineCap::Round, line_join: LineJoin::Round, ..Stroke::default() };
            self.map.stroke_path(&path, &across(ink, ends), &stroke, Transform::identity(), None);
        }
    }

    /// The same, in dots so far apart.
    pub fn dotted(&mut self, points: &[(f32, f32)], ink: Ink, width: f32, apart: f32) {
        let Some(path) = along(points) else { return };
        let dash = StrokeDash::new(vec![0.5, apart], 0.0);
        let stroke = Stroke { width, line_cap: LineCap::Round, dash, ..Stroke::default() };
        self.map.stroke_path(&path, &solid(ink), &stroke, Transform::identity(), None);
    }

    /// What is under a line through these points, down to `base`.
    pub fn under(&mut self, points: &[(f32, f32)], base: f32, ink: Ink) {
        let (Some(first), Some(last)) = (points.first(), points.last()) else { return };
        let all: Vec<_> = points.iter().copied().chain([(last.0, base), (first.0, base)]).collect();
        self.fill(along(&all), &solid(ink), Transform::identity());
    }

    /// A round dot, with a ring around it if it has one.
    pub fn dot(&mut self, x: f32, y: f32, r: f32, ink: Ink, ring: Option<(Ink, f32)>) {
        self.fill(circle(x, y, r), &solid(ink), Transform::identity());
        if let Some((ink, width)) = ring {
            self.stroke(circle(x, y, r), ink, width, Transform::identity());
        }
    }

    /// The sun, with its middle here.
    pub fn sun_at(&mut self, x: f32, y: f32, r: f32) {
        self.sun(x, y, r, Transform::identity());
    }

    /// The moon with so much of it lit, from this side (in degrees: 0 is the right one, 90 the upper one).
    pub fn moon_face(&mut self, x: f32, y: f32, size: f32, lit: f32, side: f32) {
        /// Half as wide as the face, on one of 100.
        const R: f32 = 46.0;
        let k = size / 100.0;
        let at = Transform::from_row(k, 0.0, 0.0, k, x, y);
        self.fill(circle(50.0, 50.0, R), &solid((hex(0x0B1C3A), 0.75)), at);
        // The edge of the light is half of an ellipse: on the dark side of the middle once more than half
        // of it is lit.
        let (out, edge) = (R, (1.0 - 2.0 * lit.clamp(0.0, 1.0)) * R);
        let turned = at.pre_concat(Transform::from_rotate_at(-side, 50.0, 50.0));
        let (k1, up, down) = (0.5523, 50.0 - R, 50.0 + R);
        let mut b = PathBuilder::new();
        b.move_to(50.0, up);
        b.cubic_to(50.0 + out * k1, up, 50.0 + out, 50.0 - R * k1, 50.0 + out, 50.0);
        b.cubic_to(50.0 + out, 50.0 + R * k1, 50.0 + out * k1, down, 50.0, down);
        b.cubic_to(50.0 + edge * k1, down, 50.0 + edge, 50.0 + R * k1, 50.0 + edge, 50.0);
        b.cubic_to(50.0 + edge, 50.0 - R * k1, 50.0 + edge * k1, up, 50.0, up);
        b.close();
        let Some(light) = b.finish() else { return };
        self.map.fill_path(&light, &solid((hex(0xF1F2F0), 1.0)), FillRule::Winding, turned, None);
        if size > 46.0
            && let Some(mut only) = Mask::new(self.map.width(), self.map.height())
        {
            only.fill_path(&light, FillRule::Winding, true, turned);
            for (x, y, r) in SPOTS {
                if let Some(spot) = circle(x, y, r) {
                    self.map.fill_path(&spot, &solid((hex(0xB9BFC9), 0.55)), FillRule::Winding, at, Some(&only));
                }
            }
        }
        self.stroke(circle(50.0, 50.0, R), glass(0.45), if size > 60.0 { 2.0 } else { 4.0 }, at);
    }

    /// Draws `icon` in a square of `size` with its corner at `x`, `y`.
    pub fn icon(&mut self, icon: Icon, x: f32, y: f32, size: f32) {
        let k = size / 64.0;
        let at = Transform::from_row(k, 0.0, 0.0, k, x, y);
        let on = |x: f32, y: f32, k: f32| at.pre_translate(x, y).pre_scale(k, k);
        match icon {
            Icon::Sun => self.sun(32.0, 32.0, 13.0, at),
            Icon::Moon => self.moon(on(4.47, 7.65, 1.059)),
            Icon::Season(season) => self.season(season, x + size * 0.14, y + size * 0.14, size * 0.72, season_ink(season)),
            Icon::FullMoon => self.moon_face(x + size * 0.1, y + size * 0.1, size * 0.8, 1.0, 0.0),
            Icon::SunCloud => {
                self.sun(23.0, 22.0, 10.0, at);
                self.cloud(true, on(6.0, 4.0, 1.0));
            }
            Icon::MoonCloud => {
                self.moon_beside(47.0, 20.0, 11.0, at);
                self.cloud(false, on(-2.0, 3.0, 1.0));
            }
            Icon::Clouds => {
                self.cloud(false, on(13.0, -4.0, 0.86));
                self.cloud(true, on(-4.0, 6.0, 0.96));
            }
            Icon::Overcast => {
                self.cloud(true, on(13.0, -4.0, 0.86));
                self.cloud(false, on(-4.0, 6.0, 0.96));
            }
            Icon::Mist => {
                self.cloud(false, on(0.0, -8.0, 1.0));
                self.lines([(12.0, 50.0, 46.0), (18.0, 57.0, 52.0)], at);
            }
            Icon::Haze => {
                self.sun(32.0, 24.0, 11.0, at);
                self.lines([(12.0, 48.0, 46.0), (18.0, 56.0, 52.0)], at);
            }
            Icon::SunRain => {
                self.sun(23.0, 18.0, 9.5, at);
                self.cloud(true, on(6.0, -1.0, 1.0));
                self.drops(&[24.0, 34.0, 44.0], 56.0, 4.0, at);
            }
            Icon::MoonRain => {
                self.moon_beside(47.0, 16.0, 11.0, at);
                self.cloud(false, on(-2.0, -1.0, 1.0));
                self.drops(&[18.0, 28.0, 38.0], 56.0, 4.0, at);
            }
            Icon::CloudRain => {
                self.cloud(false, on(15.0, -9.0, 0.8));
                self.cloud(true, on(-2.0, -3.0, 1.0));
                self.drops(&[20.0, 30.0, 40.0], 54.0, 4.0, at);
            }
            Icon::Rain => {
                self.cloud(true, on(0.0, -5.0, 1.0));
                self.drops(&[16.0, 25.0, 34.0, 43.0], 54.0, 4.0, at);
            }
            Icon::Storm => {
                self.cloud(true, on(-6.0, -10.0, 0.8));
                self.cloud(true, on(5.0, -7.0, 0.98));
                self.drops(&[19.0, 47.0], 50.0, 5.0, at);
                self.fill(shape(BOLT), &solid((hex(0xFFE03D), 1.0)), at);
            }
            Icon::Beach => {
                self.sun(46.0, 16.0, 8.0, at);
                self.fill(shape(SHADE), &solid((hex(0xFF7A59), 1.0)), at);
                self.fill(shape(SHADE_WHITE), &solid(WHITE), at);
                self.stroke(shape("M26 23 L36 54"), (hex(0xE8EDF0), 1.0), 3.0, at);
                self.stroke(shape(WAVES), (RAIN, 1.0), 4.0, at);
            }
            Icon::Car => {
                self.fill(shape(CAR), &solid((hex(0xFF7A59), 1.0)), at);
                self.stroke(shape("M30 24 L24 32"), WHITE, 3.0, at);
                for x in [17.0, 46.0] {
                    self.fill(circle(x, 45.0, 7.0), &solid((hex(0x17222E), 1.0)), at);
                    self.stroke(circle(x, 45.0, 7.0), WHITE, 3.0, at);
                }
            }
            Icon::Neon => {
                self.fill(shape(HOUSES), &solid((hex(0x23365C), 1.0)), at);
                self.stroke(shape(WINDOWS), (hex(0xFFD15C), 1.0), 3.0, at);
                self.stroke(shape("M4 41 L60 41"), WHITE, 3.0, at);
                self.stroke(shape(PINK), (hex(0xFF6FB1), 1.0), 3.0, at);
                self.stroke(shape(BLUE), (RAIN, 1.0), 3.0, at);
            }
            Icon::Sunset => {
                self.fill(shape(HALF_SUN), &solid((hex(0xF7A62C), 1.0)), at);
                self.fill(shape(HALF_SUN_IN), &solid((hex(0xFFC64F), 1.0)), at);
                self.stroke(shape("M4 40 L60 40"), WHITE, 3.0, at);
                self.stroke(shape(GLOW), (hex(0xFF8D5C), 1.0), 4.0, at);
                self.stroke(shape(GLOW_RAYS), (hex(0xFFC24A), 1.0), 3.0, at);
            }
            Icon::Stars => {
                self.fill(shape(STARS), &solid(WHITE), at);
                for (x, y, r) in [(48.0, 12.0, 2.5), (14.0, 46.0, 2.5), (29.0, 55.0, 2.0)] {
                    self.fill(circle(x, y, r), &solid(WHITE), at);
                }
            }
            Icon::Dawn => {
                self.sun(32.0, 19.0, 8.0, at);
                self.stroke(shape("M10 36 L40 36 M48 36 L54 36"), glass(0.95), 4.0, at);
                self.stroke(shape("M6 45 L18 45 M26 45 L58 45"), glass(0.75), 4.0, at);
                self.stroke(shape("M14 54 L48 54"), glass(0.55), 4.0, at);
            }
            Icon::PerfectDay => {
                self.sun(29.0, 35.0, 14.5, at);
                self.fill(shape(SPARKLE), &solid(WHITE), at);
            }
            Icon::Sunrise => {
                self.fill(shape(HALF_SUN), &solid((hex(0xFFC24A), 1.0)), at);
                self.fill(shape(HALF_SUN_IN), &solid((hex(0xFFDD73), 1.0)), at);
                self.stroke(shape("M4 40 L60 40"), WHITE, 3.0, at);
                self.stroke(shape(GLOW), (RAIN, 1.0), 4.0, at);
                self.stroke(shape(DAY_RAYS), (hex(0xFFC24A), 1.0), 3.0, at);
            }
            Icon::Moonrise => {
                self.fill(shape(HALF_SUN), &solid((hex(0xF1F2F0), 1.0)), at);
                for (x, y, r) in HALF_MOON_SPOTS {
                    self.fill(circle(x, y, r), &solid((hex(0xB9BFC9), 0.6)), at);
                }
                self.stroke(shape("M4 40 L60 40"), WHITE, 3.0, at);
                self.stroke(shape(GLOW), (hex(0xA9B8E8), 1.0), 4.0, at);
                for (x, y, r) in [(9.0, 14.0, 2.2), (52.0, 9.0, 2.5), (59.0, 25.0, 1.8)] {
                    self.fill(circle(x, y, r), &solid(WHITE), at);
                }
            }
            Icon::Calm => {
                self.sun(19.0, 18.0, 9.0, at);
                self.cloud(false, on(6.0, -4.0, 1.0));
                self.fill(shape(BOLT), &solid((hex(0xFFE03D), 1.0)), at.pre_translate(5.0, 1.0));
            }
            Icon::Rainbow => {
                for (r, color) in [(27.0, 0xFF7A59), (21.0, 0xFFD15C), (15.0, 0x5CC8FF)] {
                    let mut b = PathBuilder::new();
                    let k = r * 0.5523;
                    b.move_to(34.0 - r, 48.0);
                    b.cubic_to(34.0 - r, 48.0 - k, 34.0 - k, 48.0 - r, 34.0, 48.0 - r);
                    b.cubic_to(34.0 + k, 48.0 - r, 34.0 + r, 48.0 - k, 34.0 + r, 48.0);
                    self.stroke(b.finish(), (hex(color), 1.0), 5.0, at);
                }
                self.cloud(true, on(-3.0, 25.0, 0.64));
            }
            Icon::Umbrella => {
                self.fill(shape(SHELTER), &solid((hex(0xFFB547), 1.0)), at);
                self.stroke(shape(HANDLE), WHITE, 3.0, at);
                self.drops(&[8.0, 19.0, 47.0, 58.0], 5.0, 5.0, at);
            }
            Icon::Palm => {
                self.moon_beside(52.0, 14.0, 9.0, at);
                self.stroke(shape(TRUNK), (hex(0xB98A5E), 1.0), 4.5, at);
                self.fill(shape(LEAVES), &solid((hex(0x43C59E), 1.0)), at);
                self.stroke(shape("M8 60 L56 60"), WHITE, 3.0, at);
            }
            Icon::FoggyCity => {
                self.fill(shape(HOUSES), &solid((hex(0x3B4F78), 1.0)), at);
                self.stroke(shape(WINDOWS), (hex(0xFFD15C), 1.0), 3.0, at);
                self.stroke(shape("M4 33 L30 33 M38 33 L60 33"), (hex(0xDCE4E8), 0.85), 4.0, at);
                self.stroke(shape("M8 43 L48 43 M56 43 L58 43"), (hex(0xDCE4E8), 0.95), 4.0, at);
                self.stroke(shape("M4 53 L16 53 M24 53 L56 53"), (hex(0xDCE4E8), 0.75), 4.0, at);
            }
            Icon::TallClouds => {
                self.fill(shape(HALF_SUN), &solid((hex(0xF7A62C), 1.0)), on(-1.0, 22.0, 0.72));
                self.fill(shape(HALF_SUN_IN), &solid((hex(0xFFC64F), 1.0)), on(-1.0, 22.0, 0.72));
                self.fill(shape(TOWER), &solid((hex(0xF1EDF0), 1.0)), at);
                self.fill(shape(TOWER_LIT), &solid((hex(0xFFB48A), 1.0)), at);
                self.stroke(shape("M4 51 L60 51"), WHITE, 3.0, at);
                self.stroke(shape("M12 58 L42 58"), (hex(0xFF8D5C), 1.0), 4.0, at);
            }
            Icon::SeaFog => {
                self.fill(shape(HALF_SUN), &solid((hex(0xFFC24A), 1.0)), on(6.4, -6.0, 0.8));
                self.fill(shape(HALF_SUN_IN), &solid((hex(0xFFDD73), 1.0)), on(6.4, -6.0, 0.8));
                self.stroke(shape("M4 28 L34 28 M42 28 L60 28"), (hex(0xDCE4E8), 0.95), 4.0, at);
                self.stroke(shape("M8 37 L18 37 M26 37 L56 37"), (hex(0xDCE4E8), 0.8), 4.0, at);
                self.stroke(shape(WAVES), (RAIN, 1.0), 4.0, on(0.0, -8.0, 1.0));
                self.stroke(shape(WAVES), (RAIN, 0.7), 4.0, on(0.0, 1.5, 1.0));
            }
            Icon::Sandstorm => {
                let sand = (hex(0xE9B872), 1.0);
                self.stroke(shape("M8 20 L38 20 C48 20 48 7 39 7 C35 7 33 9 32 12"), sand, 4.5, at);
                self.stroke(shape("M4 32 L52 32 C62 32 62 46 52 46 C48 46 46 44 45 41"), sand, 4.5, at);
                self.stroke(shape("M10 44 L29 44 C38 44 38 57 29 57 C25 57 23 55 22 52"), sand, 4.5, at);
                for (x, y) in [(54.0, 20.0), (56.0, 10.0), (12.0, 10.0), (22.0, 9.0), (6.0, 53.0), (13.0, 58.0), (44.0, 56.0), (54.0, 55.0)] {
                    self.fill(circle(x, y, 2.2), &solid((hex(0xF6DDB0), 1.0)), at);
                }
            }
            Icon::SandSunset => {
                self.fill(shape(HALF_SUN), &solid((hex(0xEE7B34), 1.0)), on(0.0, -4.0, 1.0));
                self.fill(shape(HALF_SUN_IN), &solid((hex(0xFFA94D), 1.0)), on(0.0, -4.0, 1.0));
                let sand = (hex(0xE9B872), 1.0);
                self.stroke(shape("M4 43 L42 43 M50 43 L60 43"), sand, 4.0, at);
                self.stroke(shape("M8 52 L18 52 M26 52 L56 52"), (sand.0, 0.8), 4.0, at);
                for (x, y) in [(8.0, 32.0), (14.0, 22.0), (52.0, 20.0), (57.0, 31.0), (24.0, 11.0), (42.0, 10.0)] {
                    self.fill(circle(x, y, 2.0), &solid((hex(0xF6DDB0), 1.0)), at);
                }
            }
            Icon::StreetLamp => {
                self.fill(circle(38.0, 19.0, 15.0), &solid((hex(0xFFD15C), 0.22)), at);
                self.fill(circle(38.0, 19.0, 9.5), &solid((hex(0xFFD15C), 0.35)), at);
                self.stroke(shape("M22 58 L22 16 C22 9 30 7 38 11"), (hex(0x9FB0C8), 1.0), 3.5, at);
                self.fill(shape("M31 17 C31 11 45 11 45 17 Z"), &solid((hex(0x9FB0C8), 1.0)), at);
                self.fill(circle(38.0, 19.0, 4.5), &solid((hex(0xFFE9A8), 1.0)), at);
                self.stroke(shape("M4 33 L30 33 M38 33 L60 33"), (hex(0xDCE4E8), 0.75), 4.0, at);
                self.stroke(shape("M8 43 L48 43 M56 43 L58 43"), (hex(0xDCE4E8), 0.95), 4.0, at);
                self.stroke(shape("M4 53 L16 53 M24 53 L60 53"), (hex(0xDCE4E8), 0.95), 4.0, at);
            }
            Icon::Hurricane => {
                let at = on(32.0, 32.0, 1.0);
                self.fill(circle(0.0, 0.0, 14.0), &solid(WHITE), at);
                self.fill(shape(ARMS), &solid(WHITE), at);
                self.fill(circle(0.0, 0.0, 5.5), &solid((hex(0xD9432F), 1.0)), at);
            }
        }
    }

    fn sun(&mut self, x: f32, y: f32, r: f32, at: Transform) {
        let at = at.pre_translate(x, y);
        let mut rays = PathBuilder::new();
        for i in 0..12 {
            let (sin, cos) = (i as f32 * std::f32::consts::TAU / 12.0).sin_cos();
            let (from, to) = (r * 1.32, r * 1.74);
            rays.move_to(from * sin, -from * cos);
            rays.line_to(to * sin, -to * cos);
        }
        self.stroke(rays.finish(), (hex(0xFFC24A), 1.0), (r * 0.15).max(1.6), at);
        self.fill(circle(0.0, 0.0, r), &solid((hex(0xF7A62C), 1.0)), at);
        self.fill(circle(r * -0.12, r * -0.14, r * 0.72), &solid((hex(0xFFC64F), 1.0)), at);
    }

    fn moon(&mut self, at: Transform) {
        self.fill(shape(MOON), &solid(WHITE), at);
    }

    /// The moon behind a cloud, on its back, as in the game's app.
    fn moon_beside(&mut self, x: f32, y: f32, r: f32, at: Transform) {
        let k = r / 17.0;
        self.moon(at.pre_translate(x, y).pre_scale(k, k).pre_rotate(105.0).pre_translate(-26.0, -23.0));
    }

    fn cloud(&mut self, white: bool, at: Transform) {
        let (top, bottom, round) = match white {
            true => (0xFFFFFF, 0xCFD6DA, puff(42.0, 36.0, 13.0, 0xDFE4E7, 0xFFFFFF)),
            false => (0xC3C5C4, 0x8F9493, puff(40.0, 36.0, 14.0, 0xCFD1D0, 0xA9ADAC)),
        };
        let (from, to) = (Point::from_xy(0.0, 18.0), Point::from_xy(0.0, 52.0));
        let middle = if white { 0xF3F5F6 } else { 0xA4A8A7 };
        let stops = stops([(0.0, (hex(top), 1.0)), (0.6, (hex(middle), 1.0)), (1.0, (hex(bottom), 1.0))]);
        let shade = LinearGradient::new(from, to, stops, SpreadMode::Pad, Transform::identity());
        let paint = shaded(shade, (hex(top), 1.0));
        for (x, y, r) in [(18.0, 41.0, 11.0), (31.0, 31.0, 14.0), (46.0, 40.0, 12.0)] {
            self.fill(circle(x, y, r), &paint, at);
        }
        self.fill(Rect::from_xywh(18.0, 38.0, 28.0, 14.0).map(PathBuilder::from_rect), &paint, at);
        self.fill(circle(42.0, 38.0, 9.5), &shaded(round, (hex(top), 1.0)), at);
    }

    fn drops(&mut self, xs: &[f32], y: f32, long: f32, at: Transform) {
        let mut b = PathBuilder::new();
        for &x in xs {
            b.move_to(x, y);
            b.line_to(x - 1.2, y + long);
        }
        self.stroke(b.finish(), (RAIN, 1.0), 3.0, at);
    }

    /// The lines of mist: from, height, to.
    fn lines(&mut self, lines: [(f32, f32, f32); 2], at: Transform) {
        let mut b = PathBuilder::new();
        for (from, y, to) in lines {
            b.move_to(from, y);
            b.line_to(to, y);
        }
        self.stroke(b.finish(), (hex(0xDCE4E8), 1.0), 3.6, at);
    }
}

/// The app's icon on the phone's home screen: `size` a side, red, green, blue and alpha.
pub fn tile(font: &Font, size: u32) -> Option<Vec<u8>> {
    badge(font, Icon::Storm, false, size)
}

/// A weather on the round ground of the app's icon, or on a red one for danger.
pub fn badge(font: &Font, icon: Icon, danger: bool, size: u32) -> Option<Vec<u8>> {
    let mut c = Canvas::new(font, size, size)?;
    let s = size as f32;
    let [top, bottom, middle] = if danger { [0x7E1E12, 0xE2553A, 0xB03A26] } else { [0x0D5560, 0x19A5A8, 0x138088] };
    let paint = shaded(down(0.0, s, (hex(top), 1.0), (hex(bottom), 1.0)), (hex(middle), 1.0));
    c.fill(circle(s / 2.0, s / 2.0, s / 2.0), &paint, Transform::identity());
    c.icon(icon, s * 0.144, s * 0.152, s * 0.712);
    Some(c.see_through())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_shape_can_be_read() {
        let signs = [MOON, BOLT, ARMS, PIN, DROP, WARNING, BELL, CLOUD_LINE, THERMOMETER, SUNRISE, STAR];
        let moments = [SHADE, SHADE_WHITE, WAVES, CAR, HOUSES, WINDOWS, PINK, BLUE, HALF_SUN, HALF_SUN_IN, GLOW, GLOW_RAYS, STARS, SPARKLE, DAY_RAYS, SHELTER, HANDLE, LEAVES];
        for d in signs.into_iter().chain(moments) {
            assert!(shape(d).is_some_and(|p| p.len() >= 4), "{d}");
        }
        assert!(shape(TRUNK).is_some());
    }

    #[test]
    fn the_font_has_what_the_app_writes() {
        let font = Font::new().unwrap();
        assert!(font.has("Weather+ 28° 18:33, 56% São José – Ambrosía…"));
        assert!(!font.has("Округ Келли"));
        let [light, bold] = [Weight::Regular, Weight::Bold].map(|w| font.width("Vice-Dale County", 35.0, w));
        assert!(light > 200.0 && bold > light, "{light} {bold}");
    }

    #[test]
    fn a_text_gets_smaller_before_it_is_cut() {
        let font = Font::new().unwrap();
        let c = Canvas::new(&font, WIDTH, HEIGHT).unwrap();
        let text = "Clouds, some drizzle";
        let wide = font.width(text, 25.0, Weight::Medium);
        assert_eq!(c.fitting(text, wide + 1.0, 25.0, Weight::Medium), Some(25.0));
        assert!(c.fitting(text, wide * 0.9, 25.0, Weight::Medium).is_some_and(|s| (SMALLEST..25.0).contains(&s)));
        assert_eq!(c.fitting(text, wide * 0.5, 25.0, Weight::Medium), None);
    }

    #[test]
    fn as_much_of_the_moon_is_light_as_is_lit() {
        let font = Font::new().unwrap();
        // How many points are light, on the left half, on the right one and on the upper one.
        let light = |lit, side| {
            let mut c = Canvas::new(&font, 50, 50).unwrap();
            c.moon_face(0.0, 0.0, 50.0, lit, side);
            let rgba = c.bytes().as_chunks::<4>().0;
            let of = |on: &dyn Fn(usize) -> bool| (0..2_500).filter(|&i| on(i) && rgba[i][0] > 200).count() as f32;
            [of(&|i| i % 50 < 25), of(&|i| i % 50 >= 25), of(&|i| i < 1_250)]
        };
        let [left, right, _] = light(1.0, 0.0);
        let whole = left + right;
        for (lit, side) in [(0.1, 0.0), (0.25, 180.0), (0.5, 0.0), (0.75, 180.0), (0.9, 0.0), (0.5, 90.0), (0.5, -90.0), (0.3, -45.0)] {
            let [l, r, up] = light(lit, side);
            assert!(((l + r) / whole - lit).abs() < 0.05, "{lit}: {l} and {r} of {whole}");
            match side {
                0.0 => assert!(r > l),
                180.0 => assert!(l > r),
                90.0 => assert!(up > 0.9 * (l + r)),
                -90.0 => assert!(up < 0.1 * (l + r)),
                _ => assert!(r > l && up < 0.5 * (l + r)),
            }
        }
        assert!(light(0.0, 0.0) == [0.0; 3] && whole > 1_300.0);
    }

    #[test]
    fn the_tile_is_round() {
        let font = Font::new().unwrap();
        let rgba = tile(&font, 128).unwrap();
        assert_eq!(rgba.len(), 128 * 128 * 4);
        let alpha = |x: usize, y: usize| rgba[(y * 128 + x) * 4 + 3];
        assert_eq!((alpha(0, 0), alpha(127, 127), alpha(64, 2), alpha(64, 64)), (0, 0, 255, 255));
    }
}
