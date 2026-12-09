//! The measurement tools' cursors, drawn in code over the picture (egui has only the system's cursors), as the
//! icons are. Each is a precise crosshair, open at its middle so the pixel under it stays visible, and a small
//! glyph of the tool at its lower right. Drawn in white over a dark halo, or over a light colour under the pointer
//! (the hottest of some palettes, white) in black over a light one, so they read on any palette, hot or cold.
//! The Zoom tool's cursor is a magnifier whose lens is on the point.

use eframe::egui::{Color32, Painter, Pos2, Shape, Stroke, Vec2, pos2, vec2};

/// A cursor over the picture.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Cursor {
    Spot,
    Box,
    Ellipse,
    Polygon,
    /// A polygon about to close: the pointer is on its first corner.
    PolygonClose,
    Line,
    Polyline,
    Wand,
    ZoomIn,
    ZoomOut,
}

impl Cursor {
    /// All cursors, for the gallery and the tests.
    pub const ALL: [Cursor; 10] = [
        Cursor::Spot,
        Cursor::Box,
        Cursor::Ellipse,
        Cursor::Polygon,
        Cursor::PolygonClose,
        Cursor::Line,
        Cursor::Polyline,
        Cursor::Wand,
        Cursor::ZoomIn,
        Cursor::ZoomOut,
    ];
}

/// The line colour, and the halo under it: over a dark colour, and over a light one.
const ON_DARK: (Color32, Color32) = (Color32::WHITE, Color32::from_rgba_premultiplied(0, 0, 0, 150));
const ON_LIGHT: (Color32, Color32) = (Color32::from_rgb(0x14, 0x12, 0x10), Color32::from_rgba_premultiplied(255, 255, 255, 170));

/// Whether a colour under the pointer is light enough to draw the cursor dark over it (its relative luminance).
#[must_use]
pub fn is_light(c: Color32) -> bool {
    let l = |v: u8| f32::from(v) / 255.0;
    0.2126 * l(c.r()) + 0.7152 * l(c.g()) + 0.0722 * l(c.b()) > 0.62
}
/// The line's width, and the halo's on each side of it.
const WIDTH: f32 = 1.5;
const HALO_WIDTH: f32 = 0.9;
/// The crosshair: its open middle, and the length of each arm past it.
const GAP: f32 = 3.0;
const ARM: f32 = 8.0;
/// Where the glyph's 13-point square begins, from the point.
const GLYPH: Vec2 = vec2(7.0, 7.0);
const GLYPH_SIZE: f32 = 13.0;
// A cursor stays near where it points: its glyph ends within 20 points of the point, its arms within 12.
const _: () = assert!(GLYPH.x + GLYPH_SIZE <= 20.0 && GLYPH.y + GLYPH_SIZE <= 20.0 && GAP + ARM <= 12.0);

/// Lines drawn twice: the halo, then the line over it.
struct Pen<'a> {
    painter: &'a Painter,
    lines: Vec<(Vec<Pos2>, bool)>,
    dots: Vec<(Pos2, f32)>,
    /// A convex face filled under the lines, translucent white.
    face: Option<Vec<Pos2>>,
    ink: Color32,
    halo: Color32,
}

impl Pen<'_> {
    fn line(&mut self, pts: impl IntoIterator<Item = Pos2>) {
        self.lines.push((pts.into_iter().collect(), false));
    }
    fn closed(&mut self, pts: impl IntoIterator<Item = Pos2>) {
        self.lines.push((pts.into_iter().collect(), true));
    }
    fn dot(&mut self, at: Pos2, r: f32) {
        self.dots.push((at, r));
    }
    fn draw(self) {
        if let Some(face) = &self.face {
            self.painter.add(Shape::convex_polygon(face.clone(), self.ink.gamma_multiply(0.55), Stroke::NONE));
        }
        let halo = Stroke::new(WIDTH + 2.0 * HALO_WIDTH, self.halo);
        let ink = Stroke::new(WIDTH, self.ink);
        for (stroke, grow) in [(halo, HALO_WIDTH), (ink, 0.0)] {
            for (pts, closed) in &self.lines {
                let shape = if *closed { Shape::closed_line(pts.clone(), stroke) } else { Shape::line(pts.clone(), stroke) };
                self.painter.add(shape);
            }
            let fill = if grow > 0.0 { self.halo } else { self.ink };
            for &(at, r) in &self.dots {
                self.painter.circle_filled(at, r + grow, fill);
            }
        }
    }
}

/// Points around an ellipse.
fn ellipse(c: Pos2, rx: f32, ry: f32, n: usize) -> Vec<Pos2> {
    (0..n)
        .map(|i| {
            #[allow(clippy::cast_precision_loss)]
            let a = i as f32 / n as f32 * std::f32::consts::TAU;
            c + vec2(rx * a.cos(), ry * a.sin())
        })
        .collect()
}

/// Draws `cursor` with its point at `at`, over a light colour there ([`is_light`]) or a dark one.
pub fn paint(painter: &Painter, at: Pos2, cursor: Cursor, light: bool) {
    let (ink, halo) = if light { ON_LIGHT } else { ON_DARK };
    let mut pen = Pen { painter, lines: Vec::new(), dots: Vec::new(), face: None, ink, halo };
    if let Cursor::ZoomIn | Cursor::ZoomOut = cursor {
        // A magnifier: the lens round the point, the handle down to the right; + or − in the lens.
        let r = 6.5;
        pen.closed(ellipse(at, r, r, 40));
        let d = vec2(1.0, 1.0).normalized();
        pen.line([at + d * r, at + d * (r + 7.0)]);
        pen.line([at - vec2(3.0, 0.0), at + vec2(3.0, 0.0)]);
        if cursor == Cursor::ZoomIn {
            pen.line([at - vec2(0.0, 3.0), at + vec2(0.0, 3.0)]);
        }
        pen.draw();
        return;
    }
    for d in [vec2(1.0, 0.0), vec2(-1.0, 0.0), vec2(0.0, 1.0), vec2(0.0, -1.0)] {
        pen.line([at + d * GAP, at + d * (GAP + ARM)]);
    }
    // The glyph's square: o its corner, s its side.
    let o = at + GLYPH;
    let s = GLYPH_SIZE;
    let p = |x: f32, y: f32| o + vec2(x * s, y * s);
    match cursor {
        Cursor::Spot => {
            pen.closed(ellipse(p(0.5, 0.5), s * 0.3, s * 0.3, 24));
            pen.dot(p(0.5, 0.5), 1.2);
        }
        Cursor::Box => pen.closed([p(0.1, 0.15), p(0.9, 0.15), p(0.9, 0.85), p(0.1, 0.85)]),
        Cursor::Ellipse => pen.closed(ellipse(p(0.5, 0.5), s * 0.42, s * 0.3, 32)),
        Cursor::Polygon | Cursor::PolygonClose => {
            let pts = [p(0.15, 0.4), p(0.55, 0.08), p(0.92, 0.38), p(0.78, 0.9), p(0.22, 0.88)];
            pen.closed(pts);
            if cursor == Cursor::PolygonClose {
                // Filled: a click here closes the polygon into a region.
                pen.face = Some(pts.to_vec());
            }
        }
        Cursor::Line => {
            pen.line([p(0.1, 0.9), p(0.9, 0.1)]);
            pen.dot(p(0.1, 0.9), 1.4);
            pen.dot(p(0.9, 0.1), 1.4);
        }
        Cursor::Polyline => pen.line([p(0.05, 0.85), p(0.35, 0.25), p(0.62, 0.7), p(0.95, 0.15)]),
        Cursor::Wand => {
            // A wand from the lower right, sparkling at its tip.
            pen.line([p(0.95, 0.95), p(0.4, 0.4)]);
            let tip = p(0.3, 0.3);
            for (dx, dy) in [(0.0, -1.0), (1.0, 0.0), (0.0, 1.0), (-1.0, 0.0)] {
                pen.line([tip + vec2(dx, dy) * 1.5, tip + vec2(dx, dy) * 3.8]);
            }
        }
        Cursor::ZoomIn | Cursor::ZoomOut => {}
    }
    pen.draw();
}

/// The gallery's sample: a cursor's point placed in a cell of `size` at `min`.
#[must_use]
pub fn point_in(min: Pos2, size: Vec2) -> Pos2 {
    pos2(min.x + size.x * 0.4, min.y + size.y * 0.4)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_cursor_turns_dark_over_light_colours() {
        assert!(is_light(Color32::WHITE) && is_light(Color32::from_rgb(0xff, 0xf4, 0xc4)));
        assert!(!is_light(Color32::BLACK) && !is_light(Color32::from_rgb(0xf0, 0x6a, 0x1a)) && !is_light(Color32::from_rgb(0x1b, 0x2a, 0x8c)));
    }
}
