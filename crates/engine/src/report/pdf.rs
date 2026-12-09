//! The page as a PDF: the same blocks drawn through the same [`Surface`] as the picture, as vectors. Shapes stay
//! shapes, text stays text (searchable and copyable: each glyph mapped back to its character) in the bundled fonts,
//! embedded as subsets of the glyphs used, and every glyph placed where [`place`] puts it, so the PDF lays out as the
//! picture does. Each picture is embedded once, losslessly, at its own resolution; a thermal image's pixels are
//! drawn as sharp squares (`docs/report.md`, PDF).

use std::collections::{BTreeMap, HashMap};

use ab_glyph::{Font, GlyphId};
use miniz_oxide::deflate::compress_to_vec_zlib;
use pdf_writer::types::{CidFontType, FontFlags, SystemInfo};
use pdf_writer::{Content, Filter, Finish, Name, Pdf, Rect as PdfRect, Ref, Str, TextStr};

use super::draw::{Picture, Rect, Rgb, Surface, fonts, place};

/// Points a millimetre.
const PT: f32 = 72.0 / 25.4;
/// Pixels a millimetre a sharp picture is drawn with at least (300 dpi): the pixels of one coarser than
/// [`COARSE_PX_PER_MM`] are repeated to that, so a viewer that smooths what it enlarges still shows each one as a
/// square.
const SHARP_PX_PER_MM: f32 = 300.0 / 25.4;
/// A sharp picture with fewer pixels a millimetre than this (150 dpi) along a side has them repeated along it; a
/// finer one (a photo-sized overlay) is embedded as it is.
const COARSE_PX_PER_MM: f32 = 150.0 / 25.4;
/// The most a sharp picture's pixels are repeated, each way.
const MAX_REPEAT: usize = 16;
/// The most pixels a picture is repeated to (48 MB of RGB): past it, repeated fewer times.
const MAX_EMBEDDED: usize = 16_000_000;
/// zlib's level for the streams.
const LEVEL: u8 = 6;

/// A font's glyphs used, by their id in the font, with the character each draws (for copying the text).
#[derive(Default)]
struct Used {
    glyphs: BTreeMap<u16, char>,
}

/// A page drawn as PDF content, in millimetres from its top left like every [`Surface`].
pub struct Page {
    w_mm: f32,
    h_mm: f32,
    content: Content,
    clipped: bool,
    /// The clip in force, in millimetres: text wholly outside it is left out of the file (see [`Surface::text`]).
    clip_at: Option<Rect>,
    /// The two fonts' glyphs used: the text font's, then the fallback's.
    used: [Used; 2],
    /// The pictures embedded, by [`Picture::id`], how often its pixels are repeated across and down, and whether
    /// it is smoothed (once for each such way it is drawn): the name drawn with, and the picture (RGB, alpha) to
    /// embed.
    pictures: HashMap<(u64, usize, usize, bool), (String, Embedded)>,
}

/// A picture as it is embedded: its pixels, RGB, and its alpha where any pixel isn't opaque.
struct Embedded {
    width: usize,
    height: usize,
    rgb: Vec<u8>,
    alpha: Option<Vec<u8>>,
    smooth: bool,
}

fn rgb(c: Rgb) -> (f32, f32, f32) {
    (f32::from(c.0) / 255.0, f32::from(c.1) / 255.0, f32::from(c.2) / 255.0)
}

impl Page {
    /// A white page `w × h` millimetres.
    pub fn new(w_mm: f32, h_mm: f32) -> Result<Page, String> {
        fonts().ok_or("the bundled fonts could not be read")?;
        Ok(Page {
            w_mm,
            h_mm,
            content: Content::new(),
            clipped: false,
            clip_at: None,
            used: [Used::default(), Used::default()],
            pictures: HashMap::new(),
        })
    }

    /// A point on the page, millimetres from its top left, in PDF points from its bottom left.
    fn at(&self, x: f32, y: f32) -> (f32, f32) {
        (x * PT, (self.h_mm - y) * PT)
    }

    /// The PDF: `title` names it, `producer` made it. Nothing in it depends on when or where it was made, so the
    /// same page gives the same bytes.
    pub fn finish(mut self, title: &str, producer: &str) -> Result<Vec<u8>, String> {
        let f = fonts().ok_or("the bundled fonts could not be read")?;
        if self.clipped {
            self.content.restore_state();
        }
        let mut next = 1;
        let mut id = || {
            let r = Ref::new(next);
            next += 1;
            r
        };
        let (catalog, tree, page, contents, info) = (id(), id(), id(), id(), id());
        // The file's identifier: a hash of what it holds (the title, the page's size, the fonts, the pictures and
        // the drawing), so the same page is the same file and another page another one.
        let mut hash = {
            use sha2::Digest;
            let mut h = sha2::Sha256::new();
            h.update(title.as_bytes());
            h.update(self.w_mm.to_be_bytes());
            h.update(self.h_mm.to_be_bytes());
            h
        };
        let mut pdf = Pdf::new();
        pdf.catalog(catalog).pages(tree);
        pdf.pages(tree).kids([page]).count(1);
        pdf.document_info(info).title(TextStr(title)).producer(TextStr(producer));

        // The fonts used, each as a Type 0 font over its subset (glyph ids as they are in the subset).
        let mut font_refs = Vec::new();
        for (which, used) in self.used.iter().enumerate() {
            if used.glyphs.is_empty() {
                continue;
            }
            let fallback = which == 1;
            let font = f.font(fallback);
            let data = super::draw::font_data(fallback);
            let old: Vec<u16> = std::iter::once(0).chain(used.glyphs.keys().copied()).collect();
            let mapper = subsetter::GlyphRemapper::new_from_glyphs(&old);
            let subset = subsetter::subset(data, 0, &mapper).map_err(|e| format!("embedding the font: {e:?}"))?;
            let (type0, cid, descriptor, file, cmap) = (id(), id(), id(), id(), id());
            let base = format!("{}+{}", subset_tag(fallback, &old), if fallback { "Hack-Regular" } else { "Ubuntu-Light" });
            let base = Name(base.as_bytes());
            let system = SystemInfo { registry: Str(b"Adobe"), ordering: Str(b"Identity"), supplement: 0 };
            pdf.type0_font(type0).base_font(base).encoding_predefined(Name(b"Identity-H")).descendant_font(cid).to_unicode(cmap);
            let upem = font.units_per_em().unwrap_or(1000.0);
            let per_mille = |v: f32| v * 1000.0 / upem;
            let mut c = pdf.cid_font(cid);
            c.subtype(CidFontType::Type2).base_font(base).system_info(system).font_descriptor(descriptor);
            // The content names each glyph by its id in the whole font (its CID); this map gives its id in the subset.
            let to_gid = id();
            c.cid_to_gid_map_stream(to_gid);
            {
                let mut w = c.widths();
                for &old in used.glyphs.keys() {
                    w.consecutive(old, [per_mille(font.h_advance_unscaled(GlyphId(old)))]);
                }
            }
            c.finish();
            let last = used.glyphs.keys().next_back().copied().unwrap_or(0);
            let map: Vec<u8> = (0..=last).flat_map(|old| mapper.get(old).unwrap_or(0).to_be_bytes()).collect();
            pdf.stream(to_gid, &compress_to_vec_zlib(&map, LEVEL)).filter(Filter::FlateDecode);
            let (ascent, descent) = (per_mille(font.ascent_unscaled()), per_mille(font.descent_unscaled()));
            let mut flags = FontFlags::NON_SYMBOLIC;
            if fallback {
                flags |= FontFlags::FIXED_PITCH;
            }
            pdf.font_descriptor(descriptor)
                .name(base)
                .flags(flags)
                .bbox(PdfRect::new(-1000.0, descent, 2000.0, ascent))
                .italic_angle(0.0)
                .ascent(ascent)
                .descent(descent)
                .cap_height(ascent * 0.7)
                .stem_v(80.0)
                .font_file2(file);
            sha2::Digest::update(&mut hash, &subset);
            let packed = compress_to_vec_zlib(&subset, LEVEL);
            pdf.stream(file, &packed).filter(Filter::FlateDecode).pair(Name(b"Length1"), i32::try_from(subset.len()).unwrap_or(i32::MAX));
            let mut map = pdf_writer::types::UnicodeCmap::new(Name(b"Custom"), system);
            // (Not the missing glyph's: every character neither font has draws it.)
            for (&old, &ch) in used.glyphs.iter().filter(|(g, _)| **g != 0) {
                map.pair(old, ch);
            }
            pdf.cmap(cmap, &map.finish());
            font_refs.push((font_name(fallback), type0));
        }

        // The pictures, each with its alpha as a soft mask.
        let mut picture_refs = Vec::new();
        let mut pictures: Vec<_> = self.pictures.into_values().collect();
        pictures.sort_by(|a, b| a.0.cmp(&b.0));
        for (name, p) in &pictures {
            let image = id();
            let mask = p.alpha.as_ref().map(|a| (id(), a));
            sha2::Digest::update(&mut hash, &p.rgb);
            sha2::Digest::update(&mut hash, p.alpha.as_deref().unwrap_or_default());
            let packed = compress_to_vec_zlib(&p.rgb, LEVEL);
            let (w, h) = (i32::try_from(p.width).unwrap_or(i32::MAX), i32::try_from(p.height).unwrap_or(i32::MAX));
            let mut x = pdf.image_xobject(image, &packed);
            x.filter(Filter::FlateDecode);
            x.width(w).height(h).bits_per_component(8).interpolate(p.smooth);
            x.color_space().device_rgb();
            if let Some((m, _)) = mask {
                x.s_mask(m);
            }
            x.finish();
            if let Some((m, alpha)) = mask {
                let packed = compress_to_vec_zlib(alpha, LEVEL);
                let mut x = pdf.image_xobject(m, &packed);
                x.filter(Filter::FlateDecode);
                x.width(w).height(h).bits_per_component(8).interpolate(p.smooth);
                x.color_space().device_gray();
                x.finish();
            }
            picture_refs.push((name.clone(), image));
        }

        let content = self.content.finish().into_vec();
        let packed = compress_to_vec_zlib(&content, LEVEL);
        pdf.stream(contents, &packed).filter(Filter::FlateDecode);

        let mut p = pdf.page(page);
        p.media_box(PdfRect::new(0.0, 0.0, self.w_mm * PT, self.h_mm * PT)).parent(tree).contents(contents);
        let mut resources = p.resources();
        {
            let mut fs = resources.fonts();
            for (name, r) in &font_refs {
                fs.pair(Name(name.as_bytes()), *r);
            }
        }
        {
            let mut xs = resources.x_objects();
            for (name, r) in &picture_refs {
                xs.pair(Name(name.as_bytes()), *r);
            }
        }
        resources.finish();
        p.finish();

        sha2::Digest::update(&mut hash, &content);
        let digest: Vec<u8> = sha2::Digest::finalize(hash).iter().take(16).copied().collect();
        pdf.set_file_id((digest.clone(), digest));
        Ok(pdf.finish())
    }
}

/// A subset's tag: six capital letters naming the glyphs it holds (the same glyphs, the same tag), as PDF asks of
/// an embedded subset's name.
fn subset_tag(fallback: bool, glyphs: &[u16]) -> String {
    use sha2::Digest;
    let mut h = sha2::Sha256::new();
    h.update([u8::from(fallback)]);
    for g in glyphs {
        h.update(g.to_be_bytes());
    }
    h.finalize().iter().take(6).map(|b| char::from(b'A' + b % 26)).collect()
}

/// The name a font is drawn with in the content.
fn font_name(fallback: bool) -> String {
    if fallback { "F2".to_owned() } else { "F1".to_owned() }
}

impl Surface for Page {
    fn clip(&mut self, r: Option<Rect>) {
        if self.clipped {
            self.content.restore_state();
            self.clipped = false;
        }
        self.clip_at = r;
        if let Some(r) = r {
            let (x, y) = self.at(r.x, r.bottom());
            self.content.save_state();
            self.content.rect(x, y, r.w * PT, r.h * PT).clip_nonzero().end_path();
            self.clipped = true;
        }
    }

    fn fill_rect(&mut self, r: Rect, c: Rgb) {
        let (x, y) = self.at(r.x, r.bottom());
        let (cr, cg, cb) = rgb(c);
        self.content.set_fill_rgb(cr, cg, cb).rect(x, y, r.w * PT, r.h * PT).fill_nonzero();
    }

    fn stroke_rect(&mut self, r: Rect, c: Rgb, width: f32) {
        let (x, y) = self.at(r.x, r.bottom());
        let (cr, cg, cb) = rgb(c);
        self.content.set_stroke_rgb(cr, cg, cb).set_line_width(width * PT).rect(x, y, r.w * PT, r.h * PT).stroke();
    }

    fn polyline(&mut self, points: &[(f32, f32)], closed: bool, c: Rgb, width: f32) {
        if points.is_empty() {
            return;
        }
        let (cr, cg, cb) = rgb(c);
        self.content.set_stroke_rgb(cr, cg, cb).set_line_width(width * PT);
        for (i, &(x, y)) in points.iter().enumerate() {
            let (x, y) = self.at(x, y);
            if i == 0 {
                self.content.move_to(x, y);
            } else {
                self.content.line_to(x, y);
            }
        }
        if closed {
            self.content.close_path();
        }
        self.content.stroke();
    }

    fn ellipse(&mut self, r: Rect, c: Rgb, width: f32) {
        let (cr, cg, cb) = rgb(c);
        self.content.set_stroke_rgb(cr, cg, cb).set_line_width(width * PT);
        self.oval(r);
        self.content.stroke();
    }

    fn dot(&mut self, x: f32, y: f32, r: f32, c: Rgb) {
        let (cr, cg, cb) = rgb(c);
        self.content.set_fill_rgb(cr, cg, cb);
        self.oval(Rect::new(x - r, y - r, 2.0 * r, 2.0 * r));
        self.content.fill_nonzero();
    }

    fn picture(&mut self, picture: &Picture, r: Rect, smooth: bool) {
        let count = self.pictures.len();
        let (rx, ry) = if smooth { (1, 1) } else { repeats(picture, r) };
        let name = self
            .pictures
            .entry((picture.id(), rx, ry, smooth))
            .or_insert_with(|| (format!("Im{}", count + 1), embedded(picture, rx, ry, smooth)))
            .0
            .clone();
        let (x, y) = self.at(r.x, r.bottom());
        self.content.save_state();
        self.content.transform([r.w * PT, 0.0, 0.0, r.h * PT, x, y]);
        self.content.x_object(Name(name.as_bytes()));
        self.content.restore_state();
    }

    fn text(&mut self, text: &str, x: f32, y: f32, size: f32, c: Rgb) -> f32 {
        let Some(f) = fonts() else { return 0.0 };
        let (glyphs, width) = place(text, size);
        if glyphs.is_empty() {
            return width;
        }
        // A glyph whose ink lies wholly outside the clip is left out: the picture doesn't show it, so neither does
        // the file's text (a title cut by its block can't be read back from the PDF). One cut through stays whole,
        // as text. A glyph without ink (a space) counts by its advance, so the spaces between words shown stay.
        // Whether a glyph has ink, and whether it shows.
        let shown = |g: &super::draw::Placed| {
            let font = f.font(g.fallback);
            let ink = font.outline(GlyphId(g.id)).is_some();
            let shows = self.clip_at.is_none_or(|c| {
                let scale = size / font.units_per_em().unwrap_or(1000.0);
                let (left, right, top, bottom) = match font.outline(GlyphId(g.id)) {
                    // Font units, y up from the baseline (ab_glyph keeps the top as `min.y`: either way round here).
                    Some(o) => {
                        let (a, b) = (o.bounds.min, o.bounds.max);
                        (a.x.min(b.x), a.x.max(b.x), a.y.max(b.y), a.y.min(b.y))
                    }
                    None => (0.0, font.h_advance_unscaled(GlyphId(g.id)).max(0.0), font.ascent_unscaled(), font.descent_unscaled()),
                };
                let (left, right) = (x + g.x + left * scale, x + g.x + right * scale);
                let (top, bottom) = (y - top * scale, y - bottom * scale);
                left < c.right() && right > c.x && top < c.bottom() && bottom > c.y
            });
            (ink, shows)
        };
        // A glyph without ink between two shown is kept too, so the words shown keep the spaces between them.
        let judged: Vec<(bool, bool)> = glyphs.iter().map(shown).collect();
        let first = judged.iter().position(|&(ink, shows)| ink && shows);
        let last = judged.iter().rposition(|&(ink, shows)| ink && shows);
        let between = |n: usize| first.is_some_and(|a| a < n) && last.is_some_and(|b| n < b);
        let placed: Vec<(super::draw::Placed, char)> = glyphs
            .into_iter()
            .zip(text.chars())
            .zip(judged)
            .enumerate()
            .filter(|&(n, (_, (ink, shows)))| shows || (!ink && between(n)))
            .map(|(_, (placed, _))| placed)
            .collect();
        if placed.is_empty() {
            return width;
        }
        let (cr, cg, cb) = rgb(c);
        let (px, py) = self.at(x, y);
        let pt = size * PT;
        self.content.set_fill_rgb(cr, cg, cb);
        self.content.begin_text();
        // Runs of one font, each from where its first glyph is placed; within a run each glyph moved by what
        // separates where it is placed from where the previous one's advance ends (the kerning). One glyph a
        // character ([`place`]), so each glyph's character is known (for copying).
        for run in placed.chunk_by(|a, b| a.0.fallback == b.0.fallback) {
            let Some(&(first, _)) = run.first() else { continue };
            let fallback = first.fallback;
            let font = f.font(fallback);
            let upem = font.units_per_em().unwrap_or(1000.0);
            self.content.set_font(Name(font_name(fallback).as_bytes()), pt);
            self.content.set_text_matrix([1.0, 0.0, 0.0, 1.0, px + first.x * PT, py]);
            let mut shown = Vec::new();
            let mut items: Vec<(Vec<u8>, f32)> = Vec::new();
            let mut pen = first.x;
            let [text_font, fallback_font] = &mut self.used;
            let used = if fallback { fallback_font } else { text_font };
            for &(g, ch) in run {
                used.glyphs.entry(g.id).or_insert(ch);
                // In thousandths of the em, against the text's direction.
                let adjust = -(g.x - pen) / size * 1000.0;
                if adjust.abs() > 0.01 && !shown.is_empty() {
                    items.push((std::mem::take(&mut shown), adjust));
                }
                // Two bytes a glyph (Identity-H): its id in the whole font.
                shown.extend(g.id.to_be_bytes());
                pen = g.x + font.h_advance_unscaled(GlyphId(g.id)) / upem * size;
            }
            items.push((shown, 0.0));
            let mut tj = self.content.show_positioned();
            let mut list = tj.items();
            for (glyphs, adjust) in &items {
                list.show(Str(glyphs));
                if *adjust != 0.0 {
                    list.adjust(*adjust);
                }
            }
        }
        self.content.end_text();
        width
    }
}

impl Page {
    /// An ellipse's path inside `r`: four Bézier quarters.
    fn oval(&mut self, r: Rect) {
        const K: f32 = 0.552_284_8;
        let (cx, cy) = (r.x + r.w / 2.0, r.y + r.h / 2.0);
        let (rx, ry) = (r.w / 2.0, r.h / 2.0);
        let p = |s: &Page, x: f32, y: f32| s.at(x, y);
        let (x0, y0) = p(self, cx + rx, cy);
        self.content.move_to(x0, y0);
        for (a, b, c) in [
            ((cx + rx, cy + K * ry), (cx + K * rx, cy + ry), (cx, cy + ry)),
            ((cx - K * rx, cy + ry), (cx - rx, cy + K * ry), (cx - rx, cy)),
            ((cx - rx, cy - K * ry), (cx - K * rx, cy - ry), (cx, cy - ry)),
            ((cx + K * rx, cy - ry), (cx + rx, cy - K * ry), (cx + rx, cy)),
        ] {
            let (a, b, c) = (p(self, a.0, a.1), p(self, b.0, b.1), p(self, c.0, c.1));
            self.content.cubic_to(a.0, a.1, b.0, b.1, c.0, c.1);
        }
        self.content.close_path();
    }
}

/// How often a sharp picture's pixels are repeated across and down, drawn over `r`: along a side coarser than
/// [`COARSE_PX_PER_MM`], to [`SHARP_PX_PER_MM`] (at most [`MAX_REPEAT`] times); and never past [`MAX_EMBEDDED`]
/// pixels in all.
fn repeats(picture: &Picture, r: Rect) -> (usize, usize) {
    #[allow(clippy::cast_precision_loss, clippy::cast_possible_truncation, clippy::cast_sign_loss)] // small, clamped
    let along = |pixels: usize, mm: f32| {
        let k = pixels as f32 / mm;
        if !k.is_finite() || k >= COARSE_PX_PER_MM { 1 } else { ((SHARP_PX_PER_MM / k).ceil() as usize).clamp(1, MAX_REPEAT) }
    };
    let (w, h) = (picture.width(), picture.height());
    let (mut rx, mut ry) = (along(w, r.w), along(h, r.h));
    while (rx > 1 || ry > 1) && w.saturating_mul(rx).saturating_mul(h).saturating_mul(ry) > MAX_EMBEDDED {
        if rx >= ry { rx -= 1 } else { ry -= 1 }
    }
    (rx, ry)
}

/// `picture` as it is embedded: RGB, its alpha where any pixel isn't opaque, each pixel repeated `rx` times across
/// and `ry` times down.
fn embedded(picture: &Picture, rx: usize, ry: usize, smooth: bool) -> Embedded {
    let (w, h) = (picture.width(), picture.height());
    let (width, height) = (w * rx, h * ry);
    let px = picture.rgba().as_chunks::<4>().0;
    let opaque = px.iter().all(|p| p[3] == 255);
    let mut rgb = Vec::with_capacity(width * height * 3);
    let mut alpha = (!opaque).then(|| Vec::with_capacity(width * height));
    for row in px.chunks(w) {
        let start = rgb.len();
        let a_start = alpha.as_ref().map_or(0, Vec::len);
        for p in row {
            for _ in 0..rx {
                rgb.extend_from_slice(&p[..3]);
                if let Some(a) = &mut alpha {
                    a.push(p[3]);
                }
            }
        }
        for _ in 1..ry {
            rgb.extend_from_within(start..start + width * 3);
            if let Some(a) = &mut alpha {
                a.extend_from_within(a_start..a_start + width);
            }
        }
    }
    Embedded { width, height, rgb, alpha, smooth }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    fn picture(w: usize, h: usize) -> Picture {
        Picture::new(vec![255; w * h * 4], w, h).unwrap()
    }

    #[test]
    fn a_coarse_picture_over_a_large_rectangle_is_repeated_to_at_most_the_cap() {
        // 640 × 480 over a metre: 16 times each way would be 78.6 million pixels.
        let p = picture(640, 480);
        let (rx, ry) = repeats(&p, Rect::new(0.0, 0.0, 1000.0, 750.0));
        assert!(rx > 1 || ry > 1, "still repeated where it can be: {rx} × {ry}");
        assert!(640 * rx * 480 * ry <= MAX_EMBEDDED, "{rx} × {ry}");
        // A finer one isn't repeated at all.
        assert_eq!(repeats(&p, Rect::new(0.0, 0.0, 80.0, 60.0)), (1, 1));
    }

    #[test]
    fn a_picture_drawn_at_two_sizes_is_embedded_for_each_and_once_at_the_same() {
        let mut page = Page::new(200.0, 200.0).unwrap();
        let p = picture(80, 60);
        page.picture(&p, Rect::new(0.0, 0.0, 10.0, 7.5), false);
        page.picture(&p, Rect::new(0.0, 10.0, 160.0, 120.0), false);
        page.picture(&p, Rect::new(0.0, 150.0, 160.0, 120.0), false);
        let mut sizes: Vec<_> = page.pictures.values().map(|(_, e)| (e.width, e.height)).collect();
        sizes.sort_unstable();
        // Small enough to be fine as it is, and repeated where it is large.
        assert_eq!(sizes.len(), 2, "{sizes:?}");
        assert_eq!(sizes.first(), Some(&(80, 60)));
        assert!(sizes.last().is_some_and(|&(w, _)| w > 80), "{sizes:?}");
    }

    #[test]
    fn text_wholly_outside_the_clip_is_left_out_of_the_file() {
        let mut page = Page::new(200.0, 100.0).unwrap();
        page.clip(Some(Rect::new(0.0, 0.0, 20.0, 50.0)));
        page.text("ABCDEFGHIJKLMNOPQRSTUVWXYZ", 2.0, 10.0, 5.0, Rgb(0, 0, 0));
        let [used, _] = &page.used;
        // A few letters fit in 20 mm at 5 mm; the rest are cut away and not kept.
        assert!(used.glyphs.values().any(|&c| c == 'A'));
        assert!(!used.glyphs.values().any(|&c| c == 'Z'), "{:?}", used.glyphs.values().collect::<String>());
        // Below the clip: nothing at all, even just below it, where the em's box would still reach into it.
        page.text("hidden", 2.0, 90.0, 5.0, Rgb(0, 0, 0));
        page.clip(Some(Rect::new(0.0, 15.0, 180.0, 1.0)));
        page.text("TEST", 2.0, 21.0, 6.0, Rgb(0, 0, 0));
        assert!(!page.used.iter().any(|u| u.glyphs.values().any(|&c| c == 'T')), "below the clip's 1 mm");
        // A thin band above the text font's ascent (0.932 em) through the tops of Hack's full blocks (0.952 em): both
        // blocks kept, and the space between them, whose own box lies below the band.
        page.clip(Some(Rect::new(0.0, 40.5, 180.0, 0.1)));
        page.text("\u{2588} \u{2588}", 2.0, 50.0, 10.0, Rgb(0, 0, 0));
        let [text_font, fallback_font] = &page.used;
        assert!(fallback_font.glyphs.values().any(|&c| c == '\u{2588}'), "the blocks kept");
        assert!(text_font.glyphs.values().any(|&c| c == ' '), "the space between them kept");
        // Cut through by the 1 mm band: kept whole.
        page.clip(Some(Rect::new(0.0, 15.0, 180.0, 1.0)));
        page.text("TEST", 2.0, 17.0, 6.0, Rgb(0, 0, 0));
        assert!(page.used.iter().any(|u| u.glyphs.values().any(|&c| c == 'T')), "cut through");
        assert!(!page.used.iter().any(|u| u.glyphs.values().any(|&c| c == 'h')));
        // Without a clip, all of it.
        page.clip(None);
        page.text("Z", 2.0, 90.0, 5.0, Rgb(0, 0, 0));
        assert!(page.used.iter().any(|u| u.glyphs.values().any(|&c| c == 'Z')));
    }
}
