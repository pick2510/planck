//! The page drawn in pixels (PNG, JPEG, the viewer's preview), with tiny-skia: shapes antialiased, text from the
//! fonts' glyph outlines. One [`Surface`] among others (a PDF's, later).

use ab_glyph::{Font, GlyphId, OutlineCurve};
use tiny_skia::{FillRule, FilterQuality, Mask, Paint, PathBuilder, Pixmap, PixmapPaint, Stroke, Transform};

use super::draw::{Picture, Rect, Rgb, Surface, fonts, place};

/// Pixels per millimetre of a page at the most dots per inch.
#[allow(clippy::cast_precision_loss)] // 600
const MAX_PX_PER_MM: f32 = super::MAX_DPI as f32 / 25.4;

/// A page drawn in pixels: what is drawn falls only within the clip, when there is one (a block's rectangle).
pub struct Canvas {
    pixmap: Pixmap,
    clip: Option<Mask>,
    clipped: bool,
    /// Pixels a millimetre.
    k: f32,
    /// The pictures drawn so far as tiny-skia draws them (premultiplied), by [`Picture::id`]: made once a page.
    pixmaps: std::collections::HashMap<u64, Option<Pixmap>>,
}

fn paint(c: Rgb) -> Paint<'static> {
    let mut p = Paint::default();
    p.set_color_rgba8(c.0, c.1, c.2, 255);
    p.anti_alias = true;
    p
}

impl Canvas {
    /// Millimetres to this page's pixels.
    fn px(&self, mm: f32) -> f32 {
        mm * self.k
    }

    /// A white page `w × h` millimetres at `k` pixels a millimetre (a preview smaller than the page's 300 dpi).
    pub fn at(w_mm: f32, h_mm: f32, k: f32) -> Result<Canvas, String> {
        let k = if k.is_finite() { k.clamp(0.25, MAX_PX_PER_MM) } else { MAX_PX_PER_MM };
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)] // a page is a few thousand pixels
        let (w, h) = ((w_mm * k).round() as u32, (h_mm * k).round() as u32);
        fonts().ok_or("the bundled fonts could not be read")?;
        let mut pixmap = Pixmap::new(w, h).ok_or("the page is too large")?;
        pixmap.fill(tiny_skia::Color::WHITE);
        Ok(Canvas { pixmap, clip: None, clipped: false, k, pixmaps: std::collections::HashMap::new() })
    }

    /// The page's width and height, pixels.
    pub fn size(&self) -> (usize, usize) {
        (self.pixmap.width() as usize, self.pixmap.height() as usize)
    }

    /// The page's pixels, RGBA. The page starts white and everything is drawn over it, so every pixel is opaque:
    /// premultiplied and plain RGBA are the same.
    pub fn rgba(&self) -> Vec<u8> {
        self.pixmap.data().to_vec()
    }
}

impl Surface for Canvas {
    /// From now on, draw only inside `r` (`None`: anywhere on the page).
    fn clip(&mut self, r: Option<Rect>) {
        let Some(r) = r else {
            self.clipped = false;
            return;
        };
        // One page-sized mask, made once and cleared for each block.
        if self.clip.is_none() {
            self.clip = Mask::new(self.pixmap.width(), self.pixmap.height());
        }
        let rect = tiny_skia::Rect::from_xywh(self.px(r.x), self.px(r.y), self.px(r.w), self.px(r.h));
        if let Some(mask) = &mut self.clip {
            mask.data_mut().fill(0);
            if let Some(rect) = rect {
                mask.fill_path(&PathBuilder::from_rect(rect), FillRule::Winding, false, Transform::identity());
            }
        }
        self.clipped = true;
    }

    fn fill_rect(&mut self, r: Rect, c: Rgb) {
        // As a path: tiny-skia's own antialiased rectangle fill trips its checks on one under two pixels wide (a
        // tick on a small preview).
        if let Some(rect) = tiny_skia::Rect::from_xywh(self.px(r.x), self.px(r.y), self.px(r.w), self.px(r.h)) {
            let path = PathBuilder::from_rect(rect);
            self.pixmap.fill_path(&path, &paint(c), FillRule::Winding, Transform::identity(), self.clip.as_ref().filter(|_| self.clipped));
        }
    }

    /// A rectangle's outline, `width` millimetres wide.
    fn stroke_rect(&mut self, r: Rect, c: Rgb, width: f32) {
        if let Some(rect) = tiny_skia::Rect::from_xywh(self.px(r.x), self.px(r.y), self.px(r.w), self.px(r.h)) {
            let path = PathBuilder::from_rect(rect);
            self.pixmap.stroke_path(&path, &paint(c), &stroke(self.px(width)), Transform::identity(), self.clip.as_ref().filter(|_| self.clipped));
        }
    }

    /// A path through `points` (millimetres), closed or not.
    fn polyline(&mut self, points: &[(f32, f32)], closed: bool, c: Rgb, width: f32) {
        let mut b = PathBuilder::new();
        for (i, &(x, y)) in points.iter().enumerate() {
            if i == 0 {
                b.move_to(self.px(x), self.px(y));
            } else {
                b.line_to(self.px(x), self.px(y));
            }
        }
        if closed {
            b.close();
        }
        if let Some(path) = b.finish() {
            self.pixmap.stroke_path(&path, &paint(c), &stroke(self.px(width)), Transform::identity(), self.clip.as_ref().filter(|_| self.clipped));
        }
    }

    /// An ellipse inside `r`, stroked.
    fn ellipse(&mut self, r: Rect, c: Rgb, width: f32) {
        if let Some(rect) = tiny_skia::Rect::from_xywh(self.px(r.x), self.px(r.y), self.px(r.w), self.px(r.h))
            && let Some(path) = PathBuilder::from_oval(rect)
        {
            self.pixmap.stroke_path(&path, &paint(c), &stroke(self.px(width)), Transform::identity(), self.clip.as_ref().filter(|_| self.clipped));
        }
    }

    /// A filled circle of radius `r` millimetres.
    fn dot(&mut self, x: f32, y: f32, r: f32, c: Rgb) {
        if let Some(path) = PathBuilder::from_circle(self.px(x), self.px(y), self.px(r)) {
            self.pixmap.fill_path(&path, &paint(c), FillRule::Winding, Transform::identity(), self.clip.as_ref().filter(|_| self.clipped));
        }
    }

    /// `image` drawn into `r`: `smooth` for a photo, else each pixel a sharp block (a thermal image: nothing
    /// smoothed between pixels, what is shown is what was measured).
    fn picture(&mut self, picture: &Picture, r: Rect, smooth: bool) {
        let k = self.k;
        let Some(image) = self.pixmaps.entry(picture.id()).or_insert_with(|| pixmap(picture)).as_ref() else { return };
        #[allow(clippy::cast_precision_loss)] // a picture is far smaller than 2²⁴ pixels across
        let (sx, sy) = (r.w * k / image.width() as f32, r.h * k / image.height() as f32);
        let quality = if smooth { FilterQuality::Bilinear } else { FilterQuality::Nearest };
        let paint = PixmapPaint { quality, ..PixmapPaint::default() };
        let at = Transform::from_row(sx, 0.0, 0.0, sy, r.x * k, r.y * k);
        self.pixmap.draw_pixmap(0, 0, image.as_ref(), &paint, at, self.clip.as_ref().filter(|_| self.clipped));
    }

    fn text(&mut self, text: &str, x: f32, y: f32, size: f32, c: Rgb) -> f32 {
        let Some(f) = fonts() else { return 0.0 };
        let (glyphs, width) = place(text, size);
        let base = self.px(y);
        let mut b = PathBuilder::new();
        for g in &glyphs {
            let font = f.font(g.fallback);
            let s = self.px(size) / font.units_per_em().unwrap_or(1000.0);
            let pen = self.px(x + g.x);
            let Some(outline) = font.outline(GlyphId(g.id)) else { continue };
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
        if let Some(path) = b.finish() {
            self.pixmap.fill_path(&path, &paint(c), FillRule::Winding, Transform::identity(), self.clip.as_ref().filter(|_| self.clipped));
        }
        width
    }
}

/// A picture as tiny-skia draws it (premultiplied); `None` for an empty one.
fn pixmap(picture: &Picture) -> Option<Pixmap> {
    let (rgba, w, h) = (picture.rgba(), picture.width(), picture.height());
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

/// A stroke `width` pixels wide, at least a little over one: tiny-skia draws thinner ones as hairlines, whose
/// antialiasing trips its own checks (a preview's lines are that thin; the saved page's never are).
fn stroke(width: f32) -> Stroke {
    Stroke { width: width.max(1.05), ..Stroke::default() }
}
