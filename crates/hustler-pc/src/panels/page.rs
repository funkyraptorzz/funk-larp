//! What a panel says and where: words, boxes, pills, polygons, strokes, meters and graphs, measured in the height of its text. Nothing of texels or of Windows.

/// Red, green, blue.
pub(super) type Colour = [u8; 3];

pub(super) const DEEP: Colour = [0x0b, 0x10, 0x15];
pub(super) const GROUND: Colour = [0x10, 0x17, 0x1d];
pub(super) const HEAD: Colour = [0x14, 0x1c, 0x24];
pub(super) const RAISED: Colour = [0x18, 0x23, 0x2d];
pub(super) const CHOSEN: Colour = [0x1a, 0x2d, 0x35];
pub(super) const ACTIVE: Colour = [0x12, 0x3c, 0x36];
pub(super) const LINE: Colour = [0x22, 0x30, 0x3c];
pub(super) const EDGE: Colour = [0x26, 0x32, 0x3e];
pub(super) const TRACK: Colour = [0x24, 0x33, 0x3e];
pub(super) const GRID: Colour = [0x30, 0x43, 0x4e];
pub(super) const TEXT: Colour = [0xed, 0xf4, 0xf7];
pub(super) const SECONDARY: Colour = [0xbd, 0xcb, 0xd5];
pub(super) const QUIET: Colour = [0x8f, 0xa3, 0xb3];
pub(super) const ACCENT: Colour = [0x14, 0xc2, 0xa3];
pub(super) const VALUE: Colour = [0x19, 0xd6, 0xb4];
pub(super) const GOOD: Colour = [0x19, 0xd6, 0xb4];
pub(super) const WARN: Colour = [0xe0, 0xb4, 0x5c];
pub(super) const WARN_BG: Colour = [0x35, 0x2c, 0x1d];
pub(super) const BAD: Colour = [0xf1, 0x8a, 0x98];

/// Outer silhouette of a panel.
#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub(super) enum Shape {
    #[default]
    Rounded,
    #[allow(dead_code)]
    Pill,
    /// Square corners with a 45-degree chamfer cut (`cut` in em) on the top-right corner.
    Chamfer { cut: f32 },
}

/// Where words stand in the room they have.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Side {
    Left,
    Middle,
    Right,
}

/// How words look.
#[derive(Clone, Copy, PartialEq, Debug)]
pub(super) struct How {
    pub(super) colour: Colour,
    /// How much larger than the panel's text.
    pub(super) em: f32,
    pub(super) bold: bool,
    pub(super) side: Side,
    /// They go on in the next line. (Otherwise they are one line in the middle of their room, cut off where it ends.)
    pub(super) wrap: bool,
}

impl How {
    pub(super) const fn of(colour: Colour) -> How {
        How { colour, em: 1.0, bold: false, side: Side::Left, wrap: false }
    }

    pub(super) const fn em(self, em: f32) -> How {
        How { em, ..self }
    }

    pub(super) const fn bold(self) -> How {
        How { bold: true, ..self }
    }

    pub(super) const fn at(self, side: Side) -> How {
        How { side, ..self }
    }

    pub(super) const fn wrap(self) -> How {
        How { wrap: true, ..self }
    }
}

#[derive(Clone, Debug)]
pub(super) enum Mark {
    Box { at: [f32; 2], size: [f32; 2], colour: Colour },
    RoundBox { at: [f32; 2], size: [f32; 2], radius: f32, colour: Colour, edge: Option<Colour> },
    Polygon { points: Vec<[f32; 2]>, colour: Colour },
    Stroke { from: [f32; 2], to: [f32; 2], pixels: u8, colour: Colour },
    Words { at: [f32; 2], size: [f32; 2], text: String, how: How },
    /// Numbers side by side, each as a column as high as it is large: one of `top` fills the room, and nought has none. Each of `lines` is a line
    /// across.
    #[allow(dead_code)]
    Columns { at: [f32; 2], size: [f32; 2], numbers: Vec<f32>, top: f32, lines: Vec<f32>, colour: fn(f32) -> Colour },
    /// Area-filled frametime curve with spike colouring and horizontal reference lines.
    Graph { at: [f32; 2], size: [f32; 2], numbers: Vec<f32>, top: f32, lines: Vec<f32>, colour: fn(f32) -> Colour },
    /// Rounded progress meter bar.
    Meter { at: [f32; 2], size: [f32; 2], part: f32, track: Colour, colour: Colour },
}

/// How much a panel covers of the picture under it.
pub(super) const COVERS: f32 = 0.94;

/// The colours a panel's ground can have, each in its corners: upper left, upper right, lower left, lower right. The first is a panel's own; the others are
/// Fidelity's, a little lighter in one corner.
pub(super) const GROUNDS: [[Colour; 4]; 11] = [
    [GROUND; 4],
    [[0, 0, 0], [22, 22, 26], [0, 0, 0], [8, 8, 10]],
    [[90, 46, 99], [146, 77, 138], [69, 36, 86], [91, 37, 101]],
    [[38, 40, 44], [62, 65, 70], [30, 32, 35], [44, 46, 50]],
    [[14, 24, 58], [32, 52, 104], [10, 18, 44], [18, 30, 70]],
    [[8, 50, 60], [18, 88, 100], [6, 38, 46], [10, 58, 68]],
    [[16, 52, 30], [34, 90, 52], [12, 40, 22], [20, 58, 34]],
    [[76, 14, 30], [124, 30, 52], [58, 10, 22], [86, 18, 34]],
    [[52, 26, 96], [90, 52, 150], [40, 18, 76], [60, 30, 106]],
    [[64, 40, 22], [104, 70, 42], [50, 30, 16], [72, 46, 26]],
    [[10, 12, 30], [26, 30, 64], [6, 8, 22], [14, 16, 38]],
];

/// A panel. (Shapes lie in the order they were put there; words lie over all of them.)
#[derive(Clone, Debug, Default)]
pub(super) struct Page {
    pub(super) size: [f32; 2],
    /// How much its ground covers. (Words and what is not of the ground's colour cover as ever.)
    pub(super) covers: f32,
    pub(super) ground: [Colour; 4],
    pub(super) shape: Shape,
    pub(super) marks: Vec<Mark>,
}

impl Page {
    pub(super) fn wide(width: f32) -> Page {
        Page { size: [width, 0.0], covers: COVERS, ground: [GROUND; 4], shape: Shape::Rounded, marks: Vec::new() }
    }

    /// Room as high as this below what there is: where it begins.
    pub(super) fn more(&mut self, height: f32) -> f32 {
        let y = self.size[1];
        self.size[1] += height;
        y
    }

    pub(super) fn fill(&mut self, at: [f32; 2], size: [f32; 2], colour: Colour) {
        self.marks.push(Mark::Box { at, size, colour });
    }

    pub(super) fn round_box(&mut self, at: [f32; 2], size: [f32; 2], radius: f32, colour: Colour, edge: Option<Colour>) {
        self.marks.push(Mark::RoundBox { at, size, radius, colour, edge });
    }

    pub(super) fn stroke(&mut self, from: [f32; 2], to: [f32; 2], pixels: u8, colour: Colour) {
        self.marks.push(Mark::Stroke { from, to, pixels, colour });
    }

    pub(super) fn hairline(&mut self, x: f32, y: f32, width: f32) {
        self.stroke([x, y], [x + width, y], 1, EDGE);
    }

    pub(super) fn meter(&mut self, at: [f32; 2], size: [f32; 2], part: f32, colour: Colour) {
        self.marks.push(Mark::Meter {
            at,
            size,
            part: if part.is_finite() { part.clamp(0.0, 1.0) } else { 0.0 },
            track: TRACK,
            colour,
        });
    }

    /// Signature slanted three-bar FUNK mark in `ACCENT`.
    pub(super) fn funk(&mut self, x: f32, y: f32, h: f32) {
        let bar = 0.235 * h;
        let gap = 0.125 * h;
        let lean = 0.36 * h;
        for i in 0..3 {
            let left = x + i as f32 * (bar + gap);
            self.marks.push(Mark::Polygon {
                points: vec![[left + lean, y], [left + lean + bar, y], [left + bar, y + h], [left, y + h]],
                colour: ACCENT,
            });
        }
    }

    pub(super) fn words(&mut self, at: [f32; 2], size: [f32; 2], text: impl Into<String>, how: How) {
        self.marks.push(Mark::Words { at, size, text: text.into(), how });
    }

    /// A thin line across, `margin` from both sides.
    #[allow(dead_code)]
    pub(super) fn rule(&mut self, margin: f32) {
        let y = self.more(0.06);
        self.fill([margin, y], [self.size[0] - 2.0 * margin, 0.06], LINE);
    }

    /// All words on it, for tests.
    #[cfg(test)]
    pub(super) fn text(&self) -> Vec<&str> {
        let words = |m| if let &Mark::Words { ref text, .. } = m { Some(text.as_str()) } else { None };
        self.marks.iter().filter_map(words).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn helpers_record_expected_marks_and_defaults() {
        let mut p = Page::wide(20.0);
        assert_eq!(p.shape, Shape::Rounded);
        p.funk(1.0, 1.0, 1.0);
        assert_eq!(p.marks.iter().filter(|m| matches!(m, Mark::Polygon { colour, .. } if *colour == ACCENT)).count(), 3);
        p.meter([1.0, 3.0], [10.0, 0.25], f32::NAN, ACCENT);
        p.meter([1.0, 4.0], [10.0, 0.25], 1.5, BAD);
        let parts: Vec<f32> = p.marks.iter().filter_map(|m| if let Mark::Meter { part, .. } = *m { Some(part) } else { None }).collect();
        assert_eq!(parts, [0.0, 1.0]);
        p.hairline(0.0, 2.0, 20.0);
        assert!(matches!(p.marks.last(), Some(Mark::Stroke { pixels: 1, colour: EDGE, .. })));
    }
}
