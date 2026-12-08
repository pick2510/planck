//! The report page's drawing: a page of pixels at 300 dpi, measured in millimetres, with filled and stroked shapes,
//! pictures and text from glyph outlines (`docs/report.md`). Everything is drawn in software, the same on every
//! platform.

use ab_glyph::{Font, FontRef, GlyphId, OutlineCurve};
use tiny_skia::{FillRule, FilterQuality, Mask, Paint, PathBuilder, Pixmap, PixmapPaint, Stroke, Transform};

/// Pixels per millimetre: 300 dots per inch.
pub const PX_PER_MM: f32 = 300.0 / 25.4;

/// An sRGB colour, opaque.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Rgb(pub u8, pub u8, pub u8);

pub const BLACK: Rgb = Rgb(0, 0, 0);
pub const WHITE: Rgb = Rgb(255, 255, 255);
/// Secondary text and rules.
pub const GREY: Rgb = Rgb(96, 96, 96);
/// Light rules, a plot's grid.
pub const LIGHT: Rgb = Rgb(208, 208, 208);
/// A plot's line, a histogram's bars.
pub const INK: Rgb = Rgb(32, 72, 140);
/// An alarm crossed.
pub const ALARM: Rgb = Rgb(190, 30, 30);

/// The fonts: a proportional one for text, a fixed-width one where the first has no glyph.
struct Fonts {
    text: FontRef<'static>,
    fallback: FontRef<'static>,
}

/// The bundled fonts (`None` if they would not parse, which the published font crate's files do: then
/// [`Canvas::new`] refuses).
fn fonts() -> Option<&'static Fonts> {
    static FONTS: std::sync::OnceLock<Option<Fonts>> = std::sync::OnceLock::new();
    FONTS
        .get_or_init(|| {
            Some(Fonts {
                text: FontRef::try_from_slice(epaint_default_fonts::UBUNTU_LIGHT).ok()?,
                fallback: FontRef::try_from_slice(epaint_default_fonts::HACK_REGULAR).ok()?,
            })
        })
        .as_ref()
}

/// A page being drawn: what is drawn falls only within the clip, when there is one (a block's rectangle).
pub struct Canvas {
    pub pixmap: Pixmap,
    clip: Option<Mask>,
    clipped: bool,
}

/// A rectangle in millimetres: left, top, width, height.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl Rect {
    pub fn new(x: f32, y: f32, w: f32, h: f32) -> Rect {
        Rect { x, y, w, h }
    }

    pub fn right(&self) -> f32 {
        self.x + self.w
    }

    pub fn bottom(&self) -> f32 {
        self.y + self.h
    }

    /// Shrunk by `d` on every side (never below nothing).
    pub fn inset(&self, d: f32) -> Rect {
        Rect::new(self.x + d, self.y + d, (self.w - 2.0 * d).max(0.0), (self.h - 2.0 * d).max(0.0))
    }

    /// The part below `y`.
    pub fn below(&self, y: f32) -> Rect {
        let y = y.clamp(self.y, self.bottom());
        Rect::new(self.x, y, self.w, self.bottom() - y)
    }
}

fn paint(c: Rgb) -> Paint<'static> {
    let mut p = Paint::default();
    p.set_color_rgba8(c.0, c.1, c.2, 255);
    p.anti_alias = true;
    p
}

/// Millimetres to pixels.
fn px(mm: f32) -> f32 {
    mm * PX_PER_MM
}

impl Canvas {
    /// A white page `w × h` millimetres.
    pub fn new(w_mm: f32, h_mm: f32) -> Result<Canvas, String> {
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)] // a page is a few thousand pixels
        let (w, h) = (px(w_mm).round() as u32, px(h_mm).round() as u32);
        fonts().ok_or("the bundled fonts could not be read")?;
        let mut pixmap = Pixmap::new(w, h).ok_or("the page is too large")?;
        pixmap.fill(tiny_skia::Color::WHITE);
        Ok(Canvas { pixmap, clip: None, clipped: false })
    }

    /// From now on, draw only inside `r` (`None`: anywhere on the page).
    pub fn clip(&mut self, r: Option<Rect>) {
        let Some(r) = r else {
            self.clipped = false;
            return;
        };
        // One page-sized mask, made once and cleared for each block.
        if self.clip.is_none() {
            self.clip = Mask::new(self.pixmap.width(), self.pixmap.height());
        }
        let rect = tiny_skia::Rect::from_xywh(px(r.x), px(r.y), px(r.w), px(r.h));
        if let Some(mask) = &mut self.clip {
            mask.data_mut().fill(0);
            if let Some(rect) = rect {
                mask.fill_path(&PathBuilder::from_rect(rect), FillRule::Winding, false, Transform::identity());
            }
        }
        self.clipped = true;
    }

    /// The page's pixels, RGBA. The page starts white and everything is drawn over it, so every pixel is opaque:
    /// premultiplied and plain RGBA are the same.
    pub fn rgba(&self) -> Vec<u8> {
        self.pixmap.data().to_vec()
    }

    pub fn fill_rect(&mut self, r: Rect, c: Rgb) {
        if let Some(rect) = tiny_skia::Rect::from_xywh(px(r.x), px(r.y), px(r.w), px(r.h)) {
            self.pixmap.fill_rect(rect, &paint(c), Transform::identity(), self.clip.as_ref().filter(|_| self.clipped));
        }
    }

    /// A rectangle's outline, `width` millimetres wide.
    pub fn stroke_rect(&mut self, r: Rect, c: Rgb, width: f32) {
        if let Some(rect) = tiny_skia::Rect::from_xywh(px(r.x), px(r.y), px(r.w), px(r.h)) {
            let path = PathBuilder::from_rect(rect);
            self.pixmap.stroke_path(&path, &paint(c), &stroke(width), Transform::identity(), self.clip.as_ref().filter(|_| self.clipped));
        }
    }

    /// A path through `points` (millimetres), closed or not.
    pub fn polyline(&mut self, points: &[(f32, f32)], closed: bool, c: Rgb, width: f32) {
        let mut b = PathBuilder::new();
        for (i, &(x, y)) in points.iter().enumerate() {
            if i == 0 {
                b.move_to(px(x), px(y));
            } else {
                b.line_to(px(x), px(y));
            }
        }
        if closed {
            b.close();
        }
        if let Some(path) = b.finish() {
            self.pixmap.stroke_path(&path, &paint(c), &stroke(width), Transform::identity(), self.clip.as_ref().filter(|_| self.clipped));
        }
    }

    /// An ellipse inside `r`, stroked.
    pub fn ellipse(&mut self, r: Rect, c: Rgb, width: f32) {
        if let Some(rect) = tiny_skia::Rect::from_xywh(px(r.x), px(r.y), px(r.w), px(r.h))
            && let Some(path) = PathBuilder::from_oval(rect)
        {
            self.pixmap.stroke_path(&path, &paint(c), &stroke(width), Transform::identity(), self.clip.as_ref().filter(|_| self.clipped));
        }
    }

    /// A filled circle of radius `r` millimetres.
    pub fn dot(&mut self, x: f32, y: f32, r: f32, c: Rgb) {
        if let Some(path) = PathBuilder::from_circle(px(x), px(y), px(r)) {
            self.pixmap.fill_path(&path, &paint(c), FillRule::Winding, Transform::identity(), self.clip.as_ref().filter(|_| self.clipped));
        }
    }

    /// `image` drawn into `r`: `smooth` for a photo, else each pixel a sharp block (a thermal image: nothing
    /// smoothed between pixels, what is shown is what was measured).
    pub fn picture(&mut self, image: &Pixmap, r: Rect, smooth: bool) {
        #[allow(clippy::cast_precision_loss)] // a picture is far smaller than 2²⁴ pixels across
        let (sx, sy) = (px(r.w) / image.width() as f32, px(r.h) / image.height() as f32);
        let quality = if smooth { FilterQuality::Bilinear } else { FilterQuality::Nearest };
        let paint = PixmapPaint { quality, ..PixmapPaint::default() };
        let at = Transform::from_row(sx, 0.0, 0.0, sy, px(r.x), px(r.y));
        self.pixmap.draw_pixmap(0, 0, image.as_ref(), &paint, at, self.clip.as_ref().filter(|_| self.clipped));
    }

    /// `text` on one line, its baseline at `y`, starting at `x` (millimetres), `size` millimetres high (the font's
    /// em). Returns its width.
    pub fn text(&mut self, text: &str, x: f32, y: f32, size: f32, c: Rgb) -> f32 {
        let Some(f) = fonts() else { return 0.0 };
        let scale = |font: &FontRef<'_>| px(size) / font.units_per_em().unwrap_or(1000.0);
        let mut pen = px(x);
        let base = px(y);
        let mut b = PathBuilder::new();
        let mut last: Option<(bool, GlyphId)> = None;
        for ch in text.chars() {
            let (fallback, id) = glyph(f, ch);
            let font = if fallback { &f.fallback } else { &f.text };
            let s = scale(font);
            if let Some((was, prev)) = last
                && was == fallback
            {
                pen += font.kern_unscaled(prev, id) * s;
            }
            if let Some(outline) = font.outline(id) {
                let at = |p: ab_glyph::Point| (pen + p.x * s, base - p.y * s);
                let mut end: Option<(f32, f32)> = None;
                for curve in &outline.curves {
                    let (start, stop) = match curve {
                        OutlineCurve::Line(a, z) | OutlineCurve::Quad(a, _, z) | OutlineCurve::Cubic(a, _, _, z) => (at(*a), at(*z)),
                    };
                    if end != Some(start) {
                        if end.is_some() {
                            b.close();
                        }
                        b.move_to(start.0, start.1);
                    }
                    match curve {
                        OutlineCurve::Line(_, _) => b.line_to(stop.0, stop.1),
                        OutlineCurve::Quad(_, q, _) => {
                            let q = at(*q);
                            b.quad_to(q.0, q.1, stop.0, stop.1);
                        }
                        OutlineCurve::Cubic(_, c1, c2, _) => {
                            let (c1, c2) = (at(*c1), at(*c2));
                            b.cubic_to(c1.0, c1.1, c2.0, c2.1, stop.0, stop.1);
                        }
                    }
                    end = Some(stop);
                }
                if end.is_some() {
                    b.close();
                }
            }
            pen += font.h_advance_unscaled(id) * s;
            last = Some((fallback, id));
        }
        if let Some(path) = b.finish() {
            self.pixmap.fill_path(&path, &paint(c), FillRule::Winding, Transform::identity(), self.clip.as_ref().filter(|_| self.clipped));
        }
        pen / PX_PER_MM - x
    }

    /// `text` cut to fit `width` millimetres, with "…" where it was cut.
    pub fn text_fit(&mut self, text: &str, x: f32, y: f32, size: f32, width: f32, c: Rgb) {
        self.text(&fit(text, size, width), x, y, size, c);
    }

    /// `text` on the right of `right`.
    pub fn text_right(&mut self, text: &str, right: f32, y: f32, size: f32, c: Rgb) {
        self.text(text, right - text_width(text, size), y, size, c);
    }
}

/// `rgba` (`w × h`, not premultiplied) as a picture to draw; `None` for an empty one.
pub fn image(rgba: &[u8], w: usize, h: usize) -> Option<Pixmap> {
    let size = tiny_skia::IntSize::from_wh(u32::try_from(w).ok()?, u32::try_from(h).ok()?)?;
    let premultiplied: Vec<u8> = rgba
        .as_chunks::<4>()
        .0
        .iter()
        .flat_map(|&[r, g, b, a]| {
            #[allow(clippy::cast_possible_truncation)] // at most 255
            let m = |v: u8| ((u16::from(v) * u16::from(a) + 127) / 255) as u8;
            [m(r), m(g), m(b), a]
        })
        .collect();
    Pixmap::from_vec(premultiplied, size)
}

fn stroke(width: f32) -> Stroke {
    Stroke { width: px(width), ..Stroke::default() }
}

/// The font and glyph that draw `ch`: the text font's, else the fallback's, else the text font's missing glyph.
fn glyph(f: &Fonts, ch: char) -> (bool, GlyphId) {
    let id = f.text.glyph_id(ch);
    if id.0 != 0 {
        return (false, id);
    }
    let fb = f.fallback.glyph_id(ch);
    if fb.0 != 0 { (true, fb) } else { (false, id) }
}

/// Each character of `text` with its advance at `size`, millimetres, the kerning with the character before it
/// included.
fn advances(text: &str, size: f32) -> impl Iterator<Item = (char, f32)> + '_ {
    let f = fonts();
    let mut last: Option<(bool, GlyphId)> = None;
    text.chars().map(move |ch| {
        let Some(f) = f else { return (ch, 0.0) };
        let (fallback, id) = glyph(f, ch);
        let font = if fallback { &f.fallback } else { &f.text };
        let s = size / font.units_per_em().unwrap_or(1000.0);
        let mut w = font.h_advance_unscaled(id) * s;
        if let Some((was, prev)) = last
            && was == fallback
        {
            w += font.kern_unscaled(prev, id) * s;
        }
        last = Some((fallback, id));
        (ch, w)
    })
}

/// How wide `text` is, millimetres, at `size`.
pub fn text_width(text: &str, size: f32) -> f32 {
    advances(text, size).map(|(_, w)| w).sum()
}

/// `text`, cut with "…" so it is at most `width` millimetres wide at `size`. One pass over the text.
pub fn fit(text: &str, size: f32, width: f32) -> String {
    let room = width - text_width("…", size);
    let mut out = String::new();
    let (mut w, mut cut_at) = (0.0, None);
    for (ch, a) in advances(text, size) {
        w += a;
        if cut_at.is_none() && w > room {
            cut_at = Some(out.len());
        }
        if w > width {
            out.truncate(cut_at.unwrap_or(0));
            out.push('…');
            return out;
        }
        out.push(ch);
    }
    out
}

/// `text` broken into lines at most `width` millimetres wide at `size`: at spaces where it can, within a word where
/// one alone is too wide; its own line breaks kept. One pass over the text.
pub fn wrap(text: &str, size: f32, width: f32) -> Vec<String> {
    let mut lines = Vec::new();
    for para in text.split('\n') {
        let mut line = String::new();
        let mut w = 0.0;
        // The last space on the line: where the text after it starts, and the width up to there.
        let mut space: Option<(usize, f32)> = None;
        for (ch, mut a) in advances(para, size) {
            if ch == ' ' {
                line.push(ch);
                w += a;
                space = Some((line.len(), w));
                continue;
            }
            if w + a > width && !line.is_empty() {
                // Broken at the last space: what follows it starts the next line.
                if let Some((after, upto)) = space.take() {
                    let rest = line.split_off(after);
                    // Nothing but spaces before it (a paragraph starting with them): no line of its own.
                    if !line.trim_end().is_empty() {
                        lines.push(line.trim_end().to_owned());
                    }
                    line = rest;
                    w -= upto;
                }
                // A word that, with this character, is still wider than the line: cut where it reaches the edge.
                if w + a > width && !line.is_empty() {
                    lines.push(std::mem::take(&mut line));
                    w = 0.0;
                    // Starting the line, it has no kerning with the character before it.
                    a = text_width(&ch.to_string(), size);
                }
            }
            line.push(ch);
            w += a;
        }
        lines.push(line.trim_end().to_owned());
    }
    lines
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn text_is_measured_cut_and_wrapped_within_its_width() {
        let w = text_width("Socket", 2.8);
        assert!(w > 5.0 && w < 15.0, "{w}");
        assert!(text_width("Socket max", 2.8) > w);
        // Cut with "…" to fit.
        let cut = fit("A rather long measurement name", 2.8, 20.0);
        assert!(cut.ends_with('…') && text_width(&cut, 2.8) <= 20.0, "{cut}");
        assert_eq!(fit("Short", 2.8, 50.0), "Short");
        // Wrapped at spaces, its own breaks kept; a word too long for a line cut within it.
        let lines = wrap("one two three four five six\nseven", 2.8, 20.0);
        assert!(lines.len() >= 3 && lines.last().is_some_and(|l| l == "seven"), "{lines:?}");
        assert!(lines.iter().all(|l| text_width(l, 2.8) <= 20.0), "{lines:?}");
        let long = wrap(&"x".repeat(200), 2.8, 20.0);
        assert!(long.len() > 3 && long.iter().all(|l| text_width(l, 2.8) <= 20.0));
        // Words kept whole where they fit, the spaces between lines dropped.
        assert_eq!(wrap("aa bb", 2.8, text_width("aa b", 2.8)), ["aa", "bb"]);
        // A word kept from a line broken at a space is cut again when it is still too wide.
        let lines = wrap("i MMM", 2.8, 4.0);
        assert!(lines.iter().all(|l| text_width(l, 2.8) <= 4.0), "{lines:?}");
        // Kerned pairs cut across lines, and leading spaces, still keep every line within its width and none empty.
        for text in ["AVAVAVAVAVAVAVAVAVAV", "   MMMMMMMM", "To Ty Te Wa Yo LT AV"] {
            let lines = wrap(text, 2.8, 4.0);
            assert!(lines.iter().all(|l| !l.is_empty() && text_width(l, 2.8) <= 4.0 + 1e-4), "{text}: {lines:?}");
        }
        // Long text in a narrow block is quick: one pass, not a pass per line.
        let start = std::time::Instant::now();
        assert!(wrap(&"x".repeat(10_000), 2.8, 1.0).len() > 1000);
        assert!(fit(&"x".repeat(10_000), 2.8, 1.0).chars().count() < 10);
        assert!(start.elapsed() < std::time::Duration::from_secs(2), "{:?}", start.elapsed());
        // A character neither font has still advances (the missing-glyph box).
        assert!(text_width("\u{10FFFD}", 2.8) > 0.0);
    }
}
