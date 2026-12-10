//! Each kind of block drawn into its rectangle (`docs/report.md`). A block draws only inside its rectangle; what
//! does not fit is cut with a line saying how much more there is, never silently.

use planck_thermogram::compose::ThermalMap;
use planck_thermogram::measure::{Measurement, Shape};
use planck_thermogram::palette::Scale;
use planck_thermogram::threshold::Verdict;
use planck_thermogram::units::Unit;

use super::draw::{ALARM, BLACK, GREY, INK, LIGHT, Picture, Rect, Rgb, Surface, WHITE, fit, text_width, wrap};
use super::{Block, Kind, Target};
use crate::Session;

/// Text sizes, millimetres (the font's em).
const TITLE: f32 = 6.0;
const HEADING: f32 = 3.4;
const BODY: f32 = 2.8;
const SMALL: f32 = 2.3;
/// A line of body text, millimetres.
const LINE: f32 = 4.0;
/// A line of small text.
const SMALL_LINE: f32 = 3.3;
/// Rules and outlines, millimetres.
const HAIR: f32 = 0.2;

/// What several blocks of a page draw, made once for the page: the thermal picture and the photo.
#[derive(Default)]
pub(super) struct Pictures {
    /// The thermal picture and where its thermal pixels lie (edges blended in make it larger).
    thermal: Option<(Picture, Option<ThermalMap>)>,
    photo: Option<Option<Picture>>,
    /// The overlay and where its thermal pixels lie, or why there is none.
    overlay: Option<Result<(Picture, Option<ThermalMap>), String>>,
}

/// Draws block `b`, its text `page_scale` times the page's size (and its own factor).
pub(super) fn draw(s: &Session, c: &mut dyn Surface, b: &Block, page_scale: f32, pictures: &mut Pictures) -> Result<(), String> {
    let [x, y, w, h] = b.at;
    let r = Rect::new(x, y, w, h);
    // Nothing a block draws reaches past its rectangle.
    c.clip(Some(r));
    let k = (page_scale * b.text_scale).clamp(0.05, 20.0);
    let drawn = if (k - 1.0).abs() < 1e-6 {
        draw_kind(s, c, b, r, pictures)
    } else {
        // Drawn in a rectangle `k` times smaller, everything scaled by `k` about its corner: it fills the block, its
        // text, lines and gaps `k` times larger.
        let mut scaled = Scaled { to: c, x, y, k };
        draw_kind(s, &mut scaled, b, Rect::new(x, y, w / k, h / k), pictures)
    };
    c.clip(None);
    drawn
}

/// A surface whose drawing is scaled by `k` about `(x, y)` (a block's corner) onto another.
struct Scaled<'a> {
    to: &'a mut dyn Surface,
    x: f32,
    y: f32,
    k: f32,
}

impl Scaled<'_> {
    fn p(&self, (x, y): (f32, f32)) -> (f32, f32) {
        (self.x + (x - self.x) * self.k, self.y + (y - self.y) * self.k)
    }

    fn r(&self, r: Rect) -> Rect {
        let (x, y) = self.p((r.x, r.y));
        Rect::new(x, y, r.w * self.k, r.h * self.k)
    }
}

impl Surface for Scaled<'_> {
    fn clip(&mut self, r: Option<Rect>) {
        let r = r.map(|r| self.r(r));
        self.to.clip(r);
    }

    fn fill_rect(&mut self, r: Rect, c: Rgb) {
        let r = self.r(r);
        self.to.fill_rect(r, c);
    }

    fn stroke_rect(&mut self, r: Rect, c: Rgb, width: f32) {
        let r = self.r(r);
        self.to.stroke_rect(r, c, width * self.k);
    }

    fn polyline(&mut self, points: &[(f32, f32)], closed: bool, c: Rgb, width: f32) {
        let points: Vec<(f32, f32)> = points.iter().map(|&p| self.p(p)).collect();
        self.to.polyline(&points, closed, c, width * self.k);
    }

    fn ellipse(&mut self, r: Rect, c: Rgb, width: f32) {
        let r = self.r(r);
        self.to.ellipse(r, c, width * self.k);
    }

    fn dot(&mut self, x: f32, y: f32, r: f32, c: Rgb) {
        let (x, y) = self.p((x, y));
        self.to.dot(x, y, r * self.k, c);
    }

    fn picture(&mut self, picture: &Picture, r: Rect, smooth: bool) {
        let r = self.r(r);
        self.to.picture(picture, r, smooth);
    }

    fn text(&mut self, text: &str, x: f32, y: f32, size: f32, c: Rgb) -> f32 {
        let (x, y) = self.p((x, y));
        self.to.text(text, x, y, size * self.k, c) / self.k
    }
}

fn draw_kind(s: &Session, c: &mut dyn Surface, b: &Block, r: Rect, pictures: &mut Pictures) -> Result<(), String> {
    match b.kind {
        Kind::Title => title(s, c, r, b.text.as_deref()),
        Kind::Thermal => thermal(s, c, r, b.labels, pictures)?,
        Kind::Photo => photo(s, c, r, pictures),
        Kind::Overlay => overlay(s, c, r, b.labels, pictures),
        Kind::ColourBar => colour_bar(s, c, r),
        Kind::Measurements => measurements(s, c, r),
        Kind::Differences => differences(s, c, r),
        Kind::Formulas => formulas(s, c, r),
        Kind::Profile => profile(s, c, r, b.measurement.as_ref()),
        Kind::Histogram => histogram(s, c, r, b.measurement.as_ref()),
        Kind::Parameters => parameters(s, c, r),
        Kind::Provenance => provenance(s, c, r),
        Kind::Notes => {
            let notes = s.notes().unwrap_or_default().to_owned();
            let body = heading(c, r, "Notes");
            if notes.is_empty() {
                c.text("No notes", body.x, body.y + BODY, BODY, GREY);
            } else {
                paragraph(c, body, &notes);
            }
        }
        Kind::Text => paragraph(c, r, b.text.as_deref().unwrap_or_default()),
    }
    Ok(())
}

/// The block's heading at its top, with a rule under it; the rest of the block.
fn heading(c: &mut dyn Surface, r: Rect, text: &str) -> Rect {
    if r.h < HEADING + 1.0 {
        return r;
    }
    c.text_fit(text, r.x, r.y + HEADING, HEADING, r.w, BLACK);
    let rule = r.y + HEADING + 1.2;
    c.fill_rect(Rect::new(r.x, rule, r.w, HAIR), GREY);
    r.below(rule + 1.5)
}

/// Lines of text in `r`, wrapped; cut with the number of lines left out when they do not fit.
fn paragraph(c: &mut dyn Surface, r: Rect, text: &str) {
    let lines = wrap(text, BODY, r.w);
    lines_in(c, r, &lines, "lines");
}

/// `lines`, one under another in `r`; those that do not fit left out, said in a last line ("… 3 more lines").
fn lines_in(c: &mut dyn Surface, r: Rect, lines: &[String], what: &str) {
    lines_sized(c, r, lines, what, BODY, LINE);
}

/// [`lines_in`] in text `size` high, `line` apart.
fn lines_sized(c: &mut dyn Surface, r: Rect, lines: &[String], what: &str, size: f32, line: f32) {
    let fits = fitting(r.h, lines.len(), size, line);
    for (i, text) in lines.iter().take(fits).enumerate() {
        c.text_fit(text, r.x, r.y + size + line * i as f32, size, r.w, BLACK);
    }
    if fits < lines.len() {
        notice(c, r, r.y + size + line * fits as f32, &format!("… {} more {what}", lines.len() - fits), size);
    }
}

/// A line saying what was left out, its baseline at `y`, or at the bottom of `r` (over what is there) when `r` is
/// too low to have it there: what does not fit is always said, in a block at least a line high.
fn notice(c: &mut dyn Surface, r: Rect, y: f32, text: &str, size: f32) {
    let low = r.bottom() - size * 0.25;
    let y = if y > low {
        c.fill_rect(Rect::new(r.x, low - size, r.w, size * 1.25), WHITE);
        low
    } else {
        y
    };
    c.text_fit(text, r.x, y, size, r.w, GREY);
}

/// How many of `n` lines, text `size` high and `line` apart, fit in `h` millimetres, a line kept for "… more" when
/// not all do.
fn fitting(h: f32, n: usize, size: f32, line: f32) -> usize {
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)] // a few hundred lines at most
    let room = ((h - size + line) / line).floor().max(0.0) as usize;
    if n <= room { n } else { room.saturating_sub(1) }
}

/// The "… N more" line at line `at`.
fn more(c: &mut dyn Surface, r: Rect, at: usize, n: usize, what: &str) {
    notice(c, r, r.y + BODY + LINE * at as f32, &format!("… {n} more {what}"), BODY);
}

fn title(s: &Session, c: &mut dyn Surface, r: Rect, text: Option<&str>) {
    let Some(doc) = s.doc() else { return };
    let name = doc.path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let main = text.map_or(name.clone(), str::to_owned);
    c.text_fit(&main, r.x, r.y + TITLE, TITLE, r.w, BLACK);
    let mut sub = Vec::new();
    if text.is_some() {
        sub.push(name);
    }
    if let Some(t) = doc.t.metadata.captured {
        sub.push(t.format("%Y-%m-%d %H:%M:%S").to_string());
    }
    if let Some(m) = &doc.t.metadata.camera_model {
        sub.push(m.clone());
    }
    if r.h >= TITLE + 2.0 + BODY {
        c.text_fit(&sub.join("  ·  "), r.x, r.y + TITLE + 2.0 + BODY, BODY, r.w, GREY);
    }
}

/// `w × h` (any unit) fitted into `r`, centred, its aspect kept.
fn fit_into(w: f32, h: f32, r: Rect) -> Rect {
    if w <= 0.0 || h <= 0.0 || r.w <= 0.0 || r.h <= 0.0 {
        return Rect::new(r.x, r.y, 0.0, 0.0);
    }
    let k = (r.w / w).min(r.h / h);
    let (fw, fh) = (w * k, h * k);
    Rect::new(r.x + (r.w - fw) / 2.0, r.y + (r.h - fh) / 2.0, fw, fh)
}

fn thermal(s: &Session, c: &mut dyn Surface, r: Rect, labels: bool, pictures: &mut Pictures) -> Result<(), String> {
    let Some(doc) = s.doc() else { return Ok(()) };
    if pictures.thermal.is_none() {
        let pic = s.thermal_composite()?;
        let map = pic.thermal;
        pictures.thermal = Some((Picture::new(pic.rgba, pic.width, pic.height).ok_or("the thermal picture is empty")?, map));
    }
    let Some((image, map)) = &pictures.thermal else { return Ok(()) };
    let (width, height) = (image.width(), image.height());
    #[allow(clippy::cast_precision_loss)] // a picture is far smaller than 2²⁴ pixels across
    let at = fit_into(width as f32, height as f32, r);
    // What is transparent shows the page's white through a light chequer, as on screen.
    checker(c, at);
    // Each thermal pixel a sharp square, unless the view smooths them.
    c.picture(image, at, s.view().interpolate);
    c.stroke_rect(at, GREY, HAIR);
    #[allow(clippy::cast_precision_loss)]
    let k = at.w / width as f32;
    let (origin, scale) = map.map_or(((0.0, 0.0), 1.0), |m| (m.origin, m.scale));
    let to = |(x, y): (f32, f32)| (at.x + (origin.0 + x * scale) * k, at.y + (origin.1 + y * scale) * k);
    for m in &doc.measurements {
        outline(c, &m.shape, &to, k * scale);
    }
    if labels {
        for m in &doc.measurements {
            label(c, m, &to, at);
        }
    }
    Ok(())
}

/// A light chequer under what may be transparent.
fn checker(c: &mut dyn Surface, r: Rect) {
    // 2 mm squares, larger on a large picture (at most 200 a side, however small its text is scaled).
    let cell = 2.0_f32.max(r.w.max(r.h) / 200.0);
    let mut y = r.y;
    let mut row = 0;
    while y < r.bottom() {
        let mut x = r.x;
        let mut col = row % 2;
        while x < r.right() {
            let cw = cell.min(r.right() - x);
            let ch = cell.min(r.bottom() - y);
            c.fill_rect(Rect::new(x, y, cw, ch), if col % 2 == 0 { Rgb(236, 236, 236) } else { WHITE });
            x += cell;
            col += 1;
        }
        y += cell;
        row += 1;
    }
}

/// A measurement's outline: black under white, so it shows on any colour.
fn outline(c: &mut dyn Surface, shape: &Shape, to: &impl Fn((f32, f32)) -> (f32, f32), k: f32) {
    for (colour, width) in [(BLACK, 0.7), (WHITE, 0.3)] {
        match shape {
            Shape::Spot { x, y } => {
                let (px, py) = to((*x, *y));
                let arm = 2.2;
                c.polyline(&[(px - arm, py), (px + arm, py)], false, colour, width);
                c.polyline(&[(px, py - arm), (px, py + arm)], false, colour, width);
            }
            Shape::Area { x, y, w, h } => {
                let (x0, y0) = to((x.min(x + w), y.min(y + h)));
                c.stroke_rect(Rect::new(x0, y0, w.abs() * k, h.abs() * k), colour, width);
            }
            Shape::Ellipse { x1, y1, x2, y2 } => {
                let (x0, y0) = to((x1.min(*x2), y1.min(*y2)));
                c.ellipse(Rect::new(x0, y0, (x2 - x1).abs() * k, (y2 - y1).abs() * k), colour, width);
            }
            Shape::Line { .. } | Shape::Polyline { .. } => {
                let points: Vec<(f32, f32)> = shape.path().unwrap_or_default().into_iter().map(to).collect();
                c.polyline(&points, false, colour, width);
            }
            Shape::Polygon { points } => {
                let points: Vec<(f32, f32)> = points.iter().copied().map(to).collect();
                c.polyline(&points, true, colour, width);
            }
        }
    }
}

/// A measurement's name on a white tag beside it, kept within the picture.
fn label(c: &mut dyn Surface, m: &Measurement, to: &impl Fn((f32, f32)) -> (f32, f32), at: Rect) {
    let anchor = match &m.shape {
        Shape::Spot { x, y } => {
            let (px, py) = to((*x, *y));
            (px + 2.6, py - 1.0)
        }
        Shape::Area { x, y, w, h } => to((x.min(x + w), y.min(y + h))),
        Shape::Ellipse { x1, y1, x2, y2 } => to((x1.min(*x2), y1.min(*y2))),
        Shape::Line { .. } | Shape::Polyline { .. } | Shape::Polygon { .. } => {
            let points = match &m.shape {
                Shape::Polygon { points } => points.clone(),
                other => other.path().unwrap_or_default(),
            };
            to(points.first().copied().unwrap_or_default())
        }
    };
    let name = fit(&m.display_label(), SMALL, at.w.min(30.0));
    let (tw, th) = (text_width(&name, SMALL) + 1.2, SMALL + 1.0);
    let x = anchor.0.clamp(at.x, (at.right() - tw).max(at.x));
    let y = (anchor.1 - th).clamp(at.y, (at.bottom() - th).max(at.y));
    c.fill_rect(Rect::new(x, y, tw, th), WHITE);
    c.text(&name, x + 0.6, y + SMALL * 0.85 + 0.3, SMALL, BLACK);
}

/// The overlay, its measurements outlined (and named) where the alignment places them; a line saying why when the
/// file has no photo or no alignment.
fn overlay(s: &Session, c: &mut dyn Surface, r: Rect, labels: bool, pictures: &mut Pictures) {
    let Some(doc) = s.doc() else { return };
    let made = pictures.overlay.get_or_insert_with(|| {
        let pic = s.overlay_composite()?;
        let map = pic.thermal;
        Ok((Picture::new(pic.rgba, pic.width, pic.height).ok_or("the overlay is empty")?, map))
    });
    let (image, map) = match made {
        Ok((image, map)) => (image, *map),
        Err(why) => {
            let body = heading(c, r, "Overlay");
            let why = fit(why, BODY, body.w);
            c.text(&why, body.x, body.y + BODY, BODY, GREY);
            return;
        }
    };
    #[allow(clippy::cast_precision_loss)] // a picture is far smaller than 2²⁴ pixels across
    let at = fit_into(image.width() as f32, image.height() as f32, r);
    // The thermal pixels sharp, unless the view smooths them (as the viewer draws it).
    c.picture(image, at, s.view().interpolate);
    c.stroke_rect(at, GREY, HAIR);
    let Some(map) = map else { return };
    // Thermal pixels to the picture's, to millimetres.
    #[allow(clippy::cast_precision_loss)]
    let k = at.w / image.width() as f32;
    let to = |(x, y): (f32, f32)| {
        let (px, py) = map.to_picture(x, y);
        (at.x + px * k, at.y + py * k)
    };
    // A spot off the thermal image shown (cropped, shifted off the photo) is not drawn, as in the viewer.
    let shown = |m: &&Measurement| !matches!(m.shape, Shape::Spot { x, y } if !map.contains_thermal(x, y));
    for m in doc.measurements.iter().filter(shown) {
        outline(c, &m.shape, &to, k * map.scale);
    }
    if labels {
        for m in doc.measurements.iter().filter(shown) {
            label(c, m, &to, at);
        }
    }
}

fn photo(s: &Session, c: &mut dyn Surface, r: Rect, pictures: &mut Pictures) {
    let Some(doc) = s.doc() else { return };
    let made = pictures.photo.get_or_insert_with(|| {
        let photo = doc.t.visible.as_deref()?;
        let rgba: Vec<u8> = photo.pixels().flat_map(|p| [p.0[0], p.0[1], p.0[2], 255]).collect();
        Picture::new(rgba, photo.width() as usize, photo.height() as usize)
    });
    let Some(image) = made else {
        let body = heading(c, r, "Photo");
        c.text("This file holds no photo", body.x, body.y + BODY, BODY, GREY);
        return;
    };
    #[allow(clippy::cast_precision_loss)]
    let at = fit_into(image.width() as f32, image.height() as f32, r);
    c.picture(image, at, true);
    c.stroke_rect(at, GREY, HAIR);
}

/// "Nice" values (1, 2 or 5 × 10ⁿ apart) from `lo` to `hi`, at most about `n` of them.
pub(crate) fn ticks(lo: f64, hi: f64, n: usize) -> Vec<f64> {
    let (lo, hi) = if lo <= hi { (lo, hi) } else { (hi, lo) };
    let span = hi - lo;
    if !(span.is_finite() && span > 0.0) || n == 0 {
        return vec![lo];
    }
    #[allow(clippy::cast_precision_loss)]
    let raw = span / n as f64;
    let mag = 10f64.powf(raw.log10().floor());
    // The 1-2-5 steps from about a tenth of `raw` up: the first at least `raw`, or a finer one when that gives fewer
    // than two ticks.
    let steps: Vec<f64> = [0.1, 0.2, 0.5, 1.0, 2.0, 5.0, 10.0].into_iter().map(|m| m * mag).collect();
    let start = steps.iter().position(|s| *s >= raw).unwrap_or(steps.len() - 1);
    let on = |step: f64| {
        let mut out = Vec::new();
        let mut v = (lo / step).ceil() * step;
        while v <= hi + step * 1e-9 && out.len() < 1000 {
            out.push(if v.abs() < step * 1e-9 { 0.0 } else { v });
            v += step;
        }
        out
    };
    let mut out = steps.get(start).map_or_else(Vec::new, |s| on(*s));
    for step in steps.iter().take(start).rev() {
        if out.len() >= 2 {
            break;
        }
        out = on(*step);
    }
    out
}

/// `v` with at most three decimals, trailing zeros dropped (a distance stored as `f32` prints as 1.2, not
/// 1.2000000476837158).
fn short_number(v: f64) -> String {
    let s = format!("{v:.3}");
    s.trim_end_matches('0').trim_end_matches('.').to_owned()
}

/// The step between ticks (1 for fewer than two).
fn step_of(ticks: &[f64]) -> f64 {
    match ticks {
        [a, b, ..] => b - a,
        _ => 1.0,
    }
}

/// A tick's text with as many decimals as its step needs.
fn tick_text(v: f64, step: f64) -> String {
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)] // a few decimals
    let d = if step >= 1.0 { 0 } else { (-step.log10().floor()) as usize };
    format!("{v:.d$}")
}

fn colour_bar(s: &Session, c: &mut dyn Surface, r: Rect) {
    let Some(doc) = s.doc() else { return };
    let v = *s.view();
    let unit = v.unit;
    let lut = v.palette.lut_for(&doc.t);
    let (lo, hi) = v.range;
    let breaks = s.breaks();
    let scale = Scale::new(&lut, lo, hi, &breaks).with_transparent(v.below, v.above).with_isotherm(v.isotherm).with_risk(s.shown_risk());
    // Placed coldest to hottest (left to right, bottom to top) even for a range set high to low: the colours then
    // run the other way, as the reversed palette gives them.
    let (lo, hi) = (lo.min(hi), lo.max(hi));
    let horizontal = r.w >= r.h;
    // The bar, and room for the ticks' text beside it.
    let (bar, label_room) = if horizontal {
        let bh = (r.h - BODY - 2.5).clamp(1.5, 6.0);
        (Rect::new(r.x + 1.0, r.y, r.w - 2.0, bh), Rect::new(r.x, r.y + bh, r.w, r.h - bh))
    } else {
        let bw = (r.w * 0.3).clamp(2.0, 6.0);
        (Rect::new(r.x, r.y + 1.5, bw, r.h - 3.0), Rect::new(r.x + bw, r.y, r.w - bw, r.h))
    };
    // The colours as a picture a pixel thick, one pixel per step, hottest at the top (or the right): one picture
    // on any page, however large, and not hundreds of slivers.
    let steps = 512;
    let rgba: Vec<u8> = (0..steps)
        .flat_map(|i| {
            #[allow(clippy::cast_precision_loss)]
            let t = (i as f32 + 0.5) / steps as f32;
            let t = if horizontal { t } else { 1.0 - t };
            let [r, g, b] = scale.color(lo + (hi - lo) * t).unwrap_or([236, 236, 236]);
            [r, g, b, 255]
        })
        .collect();
    let strip = if horizontal { Picture::new(rgba, steps, 1) } else { Picture::new(rgba, 1, steps) };
    if let Some(strip) = strip {
        c.picture(&strip, bar, false);
    }
    c.stroke_rect(bar, GREY, HAIR);
    // Ticks in the unit shown; the place along the bar is the same in any unit (each is linear in °C).
    let (ulo, uhi) = (f64::from(unit.from_celsius(lo)), f64::from(unit.from_celsius(hi)));
    let length = if horizontal { bar.w } else { bar.h };
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let n = ((length / 14.0).floor() as usize).clamp(2, 12);
    let marks = ticks(ulo, uhi, n);
    let step = step_of(&marks).abs();
    let place = |u: f64| -> f32 {
        #[allow(clippy::cast_possible_truncation)]
        let t = ((u - ulo) / (uhi - ulo)) as f32;
        if horizontal { bar.x + bar.w * t } else { bar.bottom() - bar.h * t }
    };
    for (i, u) in marks.iter().enumerate() {
        let p = place(*u);
        let text = if i + 1 == marks.len() { format!("{} {}", tick_text(*u, step), unit.symbol()) } else { tick_text(*u, step) };
        if horizontal {
            c.fill_rect(Rect::new(p - HAIR / 2.0, bar.bottom(), HAIR, 1.2), BLACK);
            let tw = text_width(&text, SMALL);
            let x = (p - tw / 2.0).clamp(label_room.x, (label_room.right() - tw).max(label_room.x));
            c.text(&text, x, bar.bottom() + 1.4 + SMALL, SMALL, BLACK);
        } else {
            c.fill_rect(Rect::new(bar.right(), p - HAIR / 2.0, 1.2, HAIR), BLACK);
            c.text_fit(&text, bar.right() + 1.8, p + SMALL * 0.35, SMALL, label_room.w - 2.0, BLACK);
        }
    }
    // The alarms' limits, marked in red.
    // An alarm on fRsi or the difference to the inside air, where its limit lies with the inside climate.
    let building = s.building();
    for (t, _) in s.alarms() {
        let Some(at) = t.limit_temperature_c(building.as_ref()) else { continue };
        #[allow(clippy::cast_possible_truncation)]
        let u = f64::from(unit.from_celsius(at as f32));
        let within = (u - ulo.min(uhi)) >= 0.0 && (ulo.max(uhi) - u) >= 0.0;
        if !within {
            continue;
        }
        let p = place(u);
        if horizontal {
            c.fill_rect(Rect::new(p - 0.25, bar.y - 0.8, 0.5, bar.h + 0.8), ALARM);
        } else {
            c.fill_rect(Rect::new(bar.x - 0.8, p - 0.25, bar.w + 0.8, 0.5), ALARM);
        }
    }
}

/// The Alarms column for a measurement, from the verdicts of the alarms that check it: those crossed (▲), else
/// those undecided within its uncertainty (?), else "not checked" (no alarm checks it), "clear" (every one is),
/// "no reading" (an alarm had no temperature to check), or "no climate" (an alarm needs the inside climate, or the
/// outside air, and it is not given).
fn alarm_cell(checked: &[(&str, Verdict)]) -> (String, Rgb) {
    let named = |want: Verdict| checked.iter().filter(|(_, v)| *v == want).map(|(n, _)| *n).collect::<Vec<_>>();
    let (crossed, undecided) = (named(Verdict::Crossed), named(Verdict::Undecided));
    if !crossed.is_empty() {
        (format!("▲ {}", crossed.join(", ")), ALARM)
    } else if !undecided.is_empty() {
        (format!("? {}", undecided.join(", ")), BLACK)
    } else if checked.is_empty() {
        ("not checked".to_owned(), GREY)
    } else if checked.iter().all(|(_, v)| *v == Verdict::Clear) {
        ("clear".to_owned(), GREY)
    } else if checked.iter().any(|(_, v)| *v == Verdict::NoReading) {
        ("no reading".to_owned(), GREY)
    } else {
        ("no climate".to_owned(), GREY)
    }
}

/// A temperature in the unit shown, with its uncertainty when there is one, and "± ?" when uncertainties were `asked` for but this
/// one could not be worked out.
fn temperature(unit: Unit, c: f32, u_k: Option<f64>, asked: bool) -> String {
    let v = unit.format(Some(c));
    match u_k {
        Some(k) => {
            #[allow(clippy::cast_possible_truncation)]
            let span = unit.span_from_celsius(k as f32);
            let d = planck_thermogram::uncertainty::decimals(f64::from(span));
            format!("{v} ±{span:.d$}")
        }
        None if asked => format!("{v} ± ?"),
        None => v,
    }
}

/// Columns of text: each column's x and width.
fn table(c: &mut dyn Surface, r: Rect, header: &[&str], widths: &[f32], rows: &[Vec<(String, Rgb)>], what: &str) {
    let total: f32 = widths.iter().sum();
    let k = if total > 0.0 { r.w / total } else { 1.0 };
    let xs: Vec<f32> = widths
        .iter()
        .scan(r.x, |x, w| {
            let at = *x;
            *x += w * k;
            Some(at)
        })
        .collect();
    for ((h, x), w) in header.iter().zip(&xs).zip(widths) {
        c.text_fit(h, *x, r.y + BODY, BODY, w * k - 1.0, GREY);
    }
    c.fill_rect(Rect::new(r.x, r.y + BODY + 1.2, r.w, HAIR), LIGHT);
    let body = r.below(r.y + LINE + 0.6);
    let fits = fitting(body.h, rows.len(), BODY, LINE);
    for (i, row) in rows.iter().take(fits).enumerate() {
        for (((text, colour), x), w) in row.iter().zip(&xs).zip(widths) {
            c.text_fit(text, *x, body.y + BODY + LINE * i as f32, BODY, w * k - 1.0, *colour);
        }
    }
    if fits < rows.len() {
        // In the block: the rows' part of it, or the whole block when that has no room for a line.
        more(c, if body.h >= BODY * 1.25 { body } else { r }, fits, rows.len() - fits, what);
    }
}

fn measurements(s: &Session, c: &mut dyn Surface, r: Rect) {
    let Some(doc) = s.doc() else { return };
    let body = heading(c, r, "Measurements");
    if doc.measurements.is_empty() {
        c.text("No measurements", body.x, body.y + BODY, BODY, GREY);
        return;
    }
    let unit = s.view().unit;
    let readings = s.readings();
    let asked = !s.uncertainties().is_empty();
    let sizes = s.sizes();
    let alarms = s.alarms();
    let sized = sizes.iter().any(Result::is_ok);
    let mut header = vec!["Name", "Kind", "Min", "Max", "Mean"];
    let mut widths = vec![26.0, 14.0, 22.0, 22.0, 22.0];
    if sized {
        header.push("Size");
        widths.push(44.0);
    }
    if !alarms.is_empty() {
        header.push("Alarms");
        widths.push(30.0);
    }
    let rows: Vec<Vec<(String, Rgb)>> = doc
        .measurements
        .iter()
        .enumerate()
        .map(|(i, m)| {
            let (reading, budget) = readings.get(i).cloned().unwrap_or_default();
            let mut row = vec![(m.display_label(), BLACK), (crate::kind(&m.shape).to_owned(), GREY)];
            let spot = matches!(m.shape, Shape::Spot { .. });
            match reading {
                Some(rd) => {
                    let b = budget.as_ref();
                    let dash = ("–".to_owned(), GREY);
                    let t = |c: f32, k: Option<f64>| (temperature(unit, c, k, asked), BLACK);
                    row.push(if spot { dash.clone() } else { t(rd.min, b.map(|b| b.min.combined_k)) });
                    row.push(if spot { dash } else { t(rd.max, b.map(|b| b.max.combined_k)) });
                    row.push(t(rd.mean, b.map(|b| b.mean.combined_k)));
                }
                None => {
                    for _ in 0..3 {
                        row.push(("no temperature".to_owned(), GREY));
                    }
                }
            }
            if sized {
                let text = match sizes.get(i) {
                    Some(Ok(z)) => crate::size::describe(z, &m.shape),
                    _ => "–".to_owned(),
                };
                row.push((text, BLACK));
            }
            if !alarms.is_empty() {
                // The alarms that check this measurement, with their verdicts (`None`: one that doesn't check it).
                let checked: Vec<(&str, Verdict)> =
                    alarms.iter().filter_map(|(t, v)| v.get(i).copied().flatten().map(|v| (t.name.as_str(), v))).collect();
                row.push(alarm_cell(&checked));
            }
            row
        })
        .collect();
    table(c, body, &header, &widths, &rows, "measurements (see the measurements export)");
}

fn differences(s: &Session, c: &mut dyn Surface, r: Rect) {
    let Some(doc) = s.doc() else { return };
    let body = heading(c, r, "Differences");
    let list = s.differences();
    if list.is_empty() {
        c.text("No differences", body.x, body.y + BODY, BODY, GREY);
        return;
    }
    let unit = s.view().unit;
    let lines: Vec<String> = list
        .iter()
        .map(|(d, v)| {
            let value = v.map_or("no value".to_owned(), |k| format!("{:.2} {}", unit.span_from_celsius(k), span_symbol(unit)));
            format!("{}: {value}", d.label(&doc.measurements))
        })
        .collect();
    lines_in(c, body, &lines, "differences");
}

/// A temperature difference's unit: K, or °F for Fahrenheit.
fn span_symbol(unit: Unit) -> &'static str {
    if unit == Unit::Fahrenheit { "°F" } else { "K" }
}

fn formulas(s: &Session, c: &mut dyn Surface, r: Rect) {
    let body = heading(c, r, "Formulas");
    let list = s.formulas();
    if list.is_empty() {
        c.text("No formulas", body.x, body.y + BODY, BODY, GREY);
        return;
    }
    let lines: Vec<String> = list
        .iter()
        .map(|f| {
            let value = f.value.map_or("no value".to_owned(), |v| format!("{v:.4}"));
            format!("{} = {value}   ({})", f.name, f.text)
        })
        .collect();
    lines_in(c, body, &lines, "formulas");
}

/// The measurement a block names: its place, `None` with the reason when there is none such.
fn target(s: &Session, t: &Target) -> Result<usize, String> {
    let doc = s.doc().ok_or("no file is open")?;
    match t {
        Target::Index(i) if *i < doc.measurements.len() => Ok(*i),
        Target::Index(i) => Err(format!("no measurement {i} (from 0)")),
        // As commands find one: case ignored, refused when two have the name.
        Target::Name(n) => s.find_measurement(n),
    }
}

/// A plot's frame, with ticks along both axes; returns where the data go.
fn axes(c: &mut dyn Surface, r: Rect, x: (f64, f64), y: (f64, f64), x_name: &str, y_name: &str) -> Rect {
    let left = 11.0;
    let bottom = BODY + SMALL + 2.5;
    // The vertical axis's unit over it, the horizontal's under its right end.
    let top = SMALL + 1.5;
    c.text_fit(y_name, r.x, r.y + SMALL, SMALL, left + 20.0, GREY);
    let plot = Rect::new(r.x + left, r.y + top, (r.w - left - 1.0).max(1.0), (r.h - bottom - top).max(1.0));
    c.stroke_rect(plot, GREY, HAIR);
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let (nx, ny) = (((plot.w / 18.0) as usize).clamp(2, 10), ((plot.h / 9.0) as usize).clamp(2, 8));
    let xt = ticks(x.0, x.1, nx);
    let xstep = step_of(&xt);
    for v in &xt {
        #[allow(clippy::cast_possible_truncation)]
        let px = plot.x + plot.w * ((v - x.0) / (x.1 - x.0)) as f32;
        c.fill_rect(Rect::new(px, plot.y, HAIR, plot.h), LIGHT);
        let t = tick_text(*v, xstep);
        c.text(&t, px - text_width(&t, SMALL) / 2.0, plot.bottom() + 1.0 + SMALL, SMALL, BLACK);
    }
    let yt = ticks(y.0, y.1, ny);
    let ystep = step_of(&yt);
    for v in &yt {
        #[allow(clippy::cast_possible_truncation)]
        let py = plot.bottom() - plot.h * ((v - y.0) / (y.1 - y.0)) as f32;
        c.fill_rect(Rect::new(plot.x, py, plot.w, HAIR), LIGHT);
        let t = tick_text(*v, ystep);
        c.text_right(&t, plot.x - 1.0, py + SMALL * 0.35, SMALL, BLACK);
    }
    // Its baseline above the bottom by the letters' descent.
    c.text_right(x_name, plot.right(), r.bottom() - SMALL * 0.25, SMALL, GREY);
    plot
}

fn profile(s: &Session, c: &mut dyn Surface, r: Rect, t: Option<&Target>) {
    let Some(doc) = s.doc() else { return };
    let index = match t {
        Some(t) => target(s, t),
        None => doc
            .measurements
            .iter()
            .position(|m| matches!(m.shape, Shape::Line { .. } | Shape::Polyline { .. }))
            .ok_or_else(|| "no line or polyline to show".to_owned()),
    };
    let m = index.as_ref().ok().and_then(|i| doc.measurements.get(*i));
    // A path too long for the samples taken (planck_thermogram::measure::MAX_SAMPLES) is shown as far as they reach.
    let cut = m.and_then(|m| m.shape.path()).is_some_and(|p| !planck_thermogram::measure::profile_complete(&p));
    let title = match m.map(Measurement::display_label) {
        // First, so a long name cut to fit never hides it.
        Some(n) if cut => format!("Profile, its start only (too long to sample whole): {n}"),
        Some(n) => format!("Profile: {n}"),
        None => "Profile".to_owned(),
    };
    let body = heading(c, r, &title);
    let samples = match index.and_then(|i| s.profile(i)) {
        Ok(v) => v,
        Err(e) => {
            c.text_fit(&e, body.x, body.y + BODY, BODY, body.w, GREY);
            return;
        }
    };
    let unit = s.view().unit;
    let points: Vec<(f64, Option<f64>)> =
        samples.iter().map(|p| (f64::from(p.distance), p.celsius.map(|v| f64::from(unit.from_celsius(v))))).collect();
    let values: Vec<f64> = points.iter().filter_map(|p| p.1).collect();
    let (Some(lo), Some(hi)) = (values.iter().copied().reduce(f64::min), values.iter().copied().reduce(f64::max)) else {
        c.text("No temperatures along it", body.x, body.y + BODY, BODY, GREY);
        return;
    };
    let pad = ((hi - lo) * 0.05).max(0.1);
    let (ylo, yhi) = (lo - pad, hi + pad);
    let xmax = points.last().map_or(1.0, |p| p.0).max(1e-6);
    let plot = axes(c, body, (0.0, xmax), (ylo, yhi), "px along it", unit.symbol());
    #[allow(clippy::cast_possible_truncation)]
    let at = |(d, v): (f64, f64)| (plot.x + plot.w * (d / xmax) as f32, plot.bottom() - plot.h * ((v - ylo) / (yhi - ylo)) as f32);
    // Runs with temperatures, broken where there are none.
    let mut run: Vec<(f32, f32)> = Vec::new();
    for (d, v) in &points {
        match v {
            Some(v) => run.push(at((*d, *v))),
            None => {
                c.polyline(&run, false, INK, 0.35);
                run.clear();
            }
        }
    }
    c.polyline(&run, false, INK, 0.35);
}

fn histogram(s: &Session, c: &mut dyn Surface, r: Rect, t: Option<&Target>) {
    let Some(doc) = s.doc() else { return };
    let index = match t {
        Some(t) => match target(s, t) {
            Ok(i) => Some(i),
            Err(e) => {
                let body = heading(c, r, "Histogram");
                c.text_fit(&e, body.x, body.y + BODY, BODY, body.w, GREY);
                return;
            }
        },
        None => None,
    };
    let name = index.and_then(|i| doc.measurements.get(i)).map_or("the image".to_owned(), Measurement::display_label);
    let body = heading(c, r, &format!("Histogram: {name}"));
    let Some(h) = s.histogram(index, planck_thermogram::histogram::DEFAULT_BINS) else {
        c.text("No temperatures to count", body.x, body.y + BODY, BODY, GREY);
        return;
    };
    let unit = s.view().unit;
    let (lo, hi) = (f64::from(unit.from_celsius(h.lo)), f64::from(unit.from_celsius(h.hi)));
    let (lo, hi) = if hi > lo { (lo, hi) } else { (lo - 0.5, lo + 0.5) };
    let top = h.counts.iter().copied().max().unwrap_or(1).max(1);
    #[allow(clippy::cast_precision_loss)]
    let plot = axes(c, body, (lo, hi), (0.0, top as f64 * 1.05), unit.symbol(), "pixels");
    let n = h.counts.len().max(1);
    for (i, &count) in h.counts.iter().enumerate() {
        #[allow(clippy::cast_precision_loss)]
        let (x0, bh) = (plot.x + plot.w * i as f32 / n as f32, plot.h * (count as f32 / (top as f32 * 1.05)));
        #[allow(clippy::cast_precision_loss)]
        let bw = plot.w / n as f32;
        c.fill_rect(Rect::new(x0 + bw * 0.08, plot.bottom() - bh, bw * 0.84, bh), INK);
    }
}

fn parameters(s: &Session, c: &mut dyn Surface, r: Rect) {
    let Some(doc) = s.doc() else { return };
    let body = heading(c, r, "Parameters");
    let unit = s.view().unit;
    let mut lines = Vec::new();
    match doc.t.metadata.radiometry.filter(|_| doc.t.is_radiometric()) {
        None => lines.push("Finished temperatures: the file stores no parameters to change".to_owned()),
        Some(p) => {
            let file = doc.file_radiometry;
            let source = |now: f64, was: Option<f64>, show: &dyn Fn(f64) -> String| match was {
                Some(w) if (w - now).abs() > 1e-9 => format!("set here (the file's: {})", show(w)),
                _ => "the file's".to_owned(),
            };
            #[allow(clippy::cast_possible_truncation)]
            let t = |v: f64| unit.format(Some(v as f32));
            let mut row = |name: &str, now: f64, was: Option<f64>, show: &dyn Fn(f64) -> String| {
                lines.push(format!("{name}: {}  ({})", show(now), source(now, was, show)));
            };
            row("Emissivity", p.emissivity, file.map(|f| f.emissivity), &|v| format!("{v:.3}"));
            row("Reflected temperature", p.reflected_c, file.map(|f| f.reflected_c), &t);
            if p.models_atmosphere() {
                row("Distance", p.distance_m, file.map(|f| f.distance_m), &|v| format!("{} m", short_number(v)));
                row("Air temperature", p.atmosphere_c, file.map(|f| f.atmosphere_c), &t);
                row("Relative humidity", p.humidity, file.map(|f| f.humidity), &|v| format!("{:.0} %", v * 100.0));
            }
            if p.window_transmission < 1.0 || file.is_some_and(|f| f.window_transmission < 1.0) {
                row("Window transmission", p.window_transmission, file.map(|f| f.window_transmission), &|v| format!("{v:.3}"));
                row("Window temperature", p.window_c, file.map(|f| f.window_c), &t);
            }
        }
    }
    for m in &doc.measurements {
        if let Some(p) = &m.parameters {
            lines.push(format!("{}: its own {}", m.display_label(), crate::region_params_text(p)));
        }
    }
    if let Some(e) = &doc.emissivity {
        let range = e.image.range().map_or(String::new(), |(lo, hi)| format!(", {} to {}", short_number(lo.into()), short_number(hi.into())));
        lines.push(format!("Emissivity image: {} ({} pixels{range})", e.name, e.image.given()));
    }
    if !doc.mask.is_empty() {
        lines.push(format!("Emissivity mask: {} regions", doc.mask.len()));
    }
    if let Some(c) = s.climate() {
        lines.push(crate::climate::report_text(&c, unit, s.climate_from()));
    }
    if let Some(b) = s.building() {
        lines.extend(crate::climate::report_risk_lines(&b, s.risk_shown(), unit, s.climate_from()));
    }
    if let Some(Ok(scale)) = s.scale() {
        lines.push(format!(
            "Size: field of view {}° ({}), distance {} m ({}), 1 px = {}",
            short_number(scale.fov_deg),
            scale.fov_from.id(),
            short_number(scale.distance_m),
            scale.distance_from.id(),
            planck_thermogram::size::format_length(scale.pixel_m)
        ));
    }
    let wrapped: Vec<String> = lines.iter().flat_map(|l| wrap(l, SMALL, body.w)).collect();
    lines_sized(c, body, &wrapped, "lines", SMALL, SMALL_LINE);
}

fn provenance(s: &Session, c: &mut dyn Surface, r: Rect) {
    let Some(doc) = s.doc() else { return };
    let body = heading(c, r, "Source");
    let md = &doc.t.metadata;
    let mut lines = Vec::new();
    let name = doc.path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    lines.push(format!("File: {name} ({:?})", doc.t.format));
    if let Some(h) = doc.t.source_sha256() {
        lines.push(format!("SHA-256: {h}"));
    }
    lines.push(format!("Thermal image: {} × {} px", doc.t.width(), doc.t.height()));
    let camera: Vec<&str> = [&md.camera_model, &md.camera_serial, &md.lens_model].into_iter().filter_map(|v| v.as_deref()).collect();
    if !camera.is_empty() {
        lines.push(format!("Camera: {}", camera.join(", ")));
    }
    if let Some(t) = md.captured {
        lines.push(format!("Taken: {}", t.to_rfc3339()));
    }
    if let Some(g) = md.gps {
        lines.push(format!("Position: {:.6}, {:.6}", g.latitude, g.longitude));
    }
    let v = s.view();
    lines.push(format!("Palette: {}, range {} to {}", v.palette.label(), v.unit.format(Some(v.range.0)), v.unit.format(Some(v.range.1))));
    let changed = if s.unsaved() { ", with changes not saved" } else { "" };
    lines.push(match (s.project(), s.sidecar_state()) {
        (Some(p), _) => format!("Analysis: in the project {}{changed}", crate::file_name(p)),
        (None, _) if doc.analysis_from.is_some() => format!("Analysis: from {}{changed}", doc.analysis_from.as_deref().unwrap_or_default()),
        (None, crate::analysis::SidecarState::Applied) => format!("Analysis: saved beside the file{changed}"),
        (None, _) if s.unsaved() => "Analysis: not saved".to_owned(),
        (None, _) => "Analysis: none (the file's own)".to_owned(),
    });
    lines.push(format!("planck {}", env!("CARGO_PKG_VERSION")));
    let wrapped: Vec<String> = lines.iter().flat_map(|l| wrap(l, SMALL, body.w)).collect();
    lines_sized(c, body, &wrapped, "lines", SMALL, SMALL_LINE);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ticks_are_one_two_or_five_apart_within_the_range() {
        assert_eq!(ticks(0.0, 10.0, 5), vec![0.0, 2.0, 4.0, 6.0, 8.0, 10.0]);
        assert_eq!(ticks(-9.4, 50.3, 12), vec![-5.0, 0.0, 5.0, 10.0, 15.0, 20.0, 25.0, 30.0, 35.0, 40.0, 45.0, 50.0]);
        assert_eq!(ticks(46.05, 47.9, 3), vec![46.5, 47.0, 47.5]);
        // Either way round; a range of one value has that value.
        assert_eq!(ticks(10.0, 0.0, 2), vec![0.0, 5.0, 10.0]);
        assert_eq!(ticks(3.0, 3.0, 5), vec![3.0]);
        assert_eq!(tick_text(0.5, 0.5), "0.5");
        assert_eq!(tick_text(20.0, 5.0), "20");
    }

    #[test]
    fn the_alarm_column_says_crossed_undecided_clear_unread_or_unchecked() {
        use Verdict::{Clear, Crossed, NoClimate, NoReading, Undecided};
        let cell = |v: &[(&str, Verdict)]| alarm_cell(v).0;
        assert_eq!(cell(&[("Hot", Crossed), ("Warm", Undecided), ("Cold", Clear)]), "▲ Hot");
        assert_eq!(cell(&[("Hot", Clear), ("Warm", Undecided)]), "? Warm");
        assert_eq!(cell(&[]), "not checked");
        assert_eq!(cell(&[("Hot", Clear), ("Cold", Clear)]), "clear");
        assert_eq!(cell(&[("Hot", NoReading)]), "no reading");
        assert_eq!(cell(&[("Hot", Clear), ("Cold", NoReading)]), "no reading");
        assert_eq!(cell(&[("Hot", Clear), ("Mould", NoClimate)]), "no climate");
        assert_eq!(cell(&[("Mould", NoClimate), ("Cold", NoReading)]), "no reading", "the reading first");
        assert_eq!(cell(&[("Mould", NoClimate), ("Hot", Crossed)]), "▲ Hot");
    }

    #[test]
    fn a_temperature_says_when_its_uncertainty_could_not_be_worked_out() {
        assert_eq!(temperature(Unit::Celsius, 20.0, None, false), "20.0 °C");
        assert_eq!(temperature(Unit::Celsius, 20.0, None, true), "20.0 °C ± ?");
        assert!(temperature(Unit::Celsius, 20.0, Some(0.5), true).starts_with("20.0 °C ±0.5"));
    }

    #[test]
    fn lines_that_do_not_fit_leave_one_for_saying_how_many_more() {
        // 10 mm holds the first line (2.8 mm) and two more 4 mm apart: three lines.
        assert_eq!(fitting(10.8, 3, BODY, LINE), 3);
        // Four do not fit: two are shown, and the third line says "… 2 more".
        assert_eq!(fitting(10.8, 4, BODY, LINE), 2);
        assert_eq!(fitting(1.0, 4, BODY, LINE), 0);
        assert_eq!(fitting(100.0, 0, BODY, LINE), 0);
    }
}
