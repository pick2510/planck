//! What the report's blocks draw with, whatever the page becomes: shapes, pictures and text in millimetres from the
//! page's top left, on a [`Surface`]. The pixels of a PNG, a JPEG or the viewer's preview come from
//! [`super::raster::Canvas`]; a PDF's vectors (text as text, pictures embedded) can come from another [`Surface`]
//! with the same fonts and the same glyphs placed ([`place`]), so it lays out exactly as the picture does.

use ab_glyph::{Font, FontRef, GlyphId};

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
pub(super) struct Fonts {
    text: FontRef<'static>,
    fallback: FontRef<'static>,
}

impl Fonts {
    pub(super) fn font(&self, fallback: bool) -> &FontRef<'static> {
        if fallback { &self.fallback } else { &self.text }
    }
}

/// The bundled fonts' files (to embed in a PDF): the text font's, or (`fallback`) the fixed-width one's.
pub fn font_data(fallback: bool) -> &'static [u8] {
    if fallback { epaint_default_fonts::HACK_REGULAR } else { epaint_default_fonts::UBUNTU_LIGHT }
}

/// The bundled fonts (`None` if they would not parse, which the published font crate's files do: then a page
/// refuses to start).
pub(super) fn fonts() -> Option<&'static Fonts> {
    static FONTS: std::sync::OnceLock<Option<Fonts>> = std::sync::OnceLock::new();
    FONTS
        .get_or_init(|| {
            Some(Fonts { text: FontRef::try_from_slice(font_data(false)).ok()?, fallback: FontRef::try_from_slice(font_data(true)).ok()? })
        })
        .as_ref()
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

/// A picture to draw: RGBA, not premultiplied, row by row.
#[derive(Debug, Clone)]
pub struct Picture {
    /// Tells pictures apart (copies share it), so a surface can keep what it made of one.
    id: u64,
    width: usize,
    height: usize,
    rgba: Vec<u8>,
}

impl Picture {
    /// `None` when `rgba` doesn't hold `width × height` pixels, or holds none.
    pub fn new(rgba: Vec<u8>, width: usize, height: usize) -> Option<Picture> {
        static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let ok = width > 0 && height > 0 && width.checked_mul(height)?.checked_mul(4)? == rgba.len();
        ok.then(|| Picture { id: NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed), width, height, rgba })
    }

    pub fn id(&self) -> u64 {
        self.id
    }

    pub fn width(&self) -> usize {
        self.width
    }

    pub fn height(&self) -> usize {
        self.height
    }

    pub fn rgba(&self) -> &[u8] {
        &self.rgba
    }
}

/// A page being drawn, in millimetres from its top left. Lines are `width` millimetres wide; text is `size`
/// millimetres high (the font's em), its baseline at `y`.
pub trait Surface {
    /// From now on, draw only inside `r` (`None`: anywhere on the page).
    fn clip(&mut self, r: Option<Rect>);
    fn fill_rect(&mut self, r: Rect, c: Rgb);
    /// A rectangle's outline.
    fn stroke_rect(&mut self, r: Rect, c: Rgb, width: f32);
    /// A path through `points`, closed or not.
    fn polyline(&mut self, points: &[(f32, f32)], closed: bool, c: Rgb, width: f32);
    /// An ellipse inside `r`, stroked.
    fn ellipse(&mut self, r: Rect, c: Rgb, width: f32);
    /// A filled circle of radius `r`.
    fn dot(&mut self, x: f32, y: f32, r: f32, c: Rgb);
    /// `picture` stretched over `r`: `smooth` for a photo, else each pixel a sharp block (a thermal image: nothing
    /// smoothed between pixels, what is shown is what was measured).
    fn picture(&mut self, picture: &Picture, r: Rect, smooth: bool);
    /// `text` on one line from `x`, its glyphs where [`place`] puts them. Returns its width.
    fn text(&mut self, text: &str, x: f32, y: f32, size: f32, c: Rgb) -> f32;

    /// `text` cut to fit `width`, with "…" where it was cut.
    fn text_fit(&mut self, text: &str, x: f32, y: f32, size: f32, width: f32, c: Rgb) {
        self.text(&fit(text, size, width), x, y, size, c);
    }

    /// `text` ending at `right`.
    fn text_right(&mut self, text: &str, right: f32, y: f32, size: f32, c: Rgb) {
        self.text(text, right - text_width(text, size), y, size, c);
    }
}

/// A glyph of a line of text: from the fallback font or the text font, its id there, and where it starts
/// (millimetres from the line's start).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Placed {
    pub fallback: bool,
    pub id: u16,
    pub x: f32,
}

/// The glyphs of `text` at `size`, placed along its line (kerning included), and the line's width. Every surface
/// places text so, so a page lays out the same in pixels and in a PDF.
pub fn place(text: &str, size: f32) -> (Vec<Placed>, f32) {
    let Some(f) = fonts() else { return (Vec::new(), 0.0) };
    let mut out = Vec::with_capacity(text.len());
    let mut pen = 0.0;
    let mut last: Option<(bool, GlyphId)> = None;
    for ch in text.chars() {
        let (fallback, id) = glyph(f, ch);
        let font = f.font(fallback);
        let s = size / font.units_per_em().unwrap_or(1000.0);
        if let Some((was, prev)) = last
            && was == fallback
        {
            pen += font.kern_unscaled(prev, id) * s;
        }
        out.push(Placed { fallback, id: id.0, x: pen });
        pen += font.h_advance_unscaled(id) * s;
        last = Some((fallback, id));
    }
    (out, pen)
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
        let font = f.font(fallback);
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
