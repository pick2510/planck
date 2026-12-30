//! Measurements: spots, boxes, ellipses, polygons, lines and polylines on the thermal image, from the file or added
//! by the user. A line or a polyline is a profile: it gives its temperatures along its length ([`profile`]). Which
//! pixels each shape reads: `docs/measurements.md`.
//!
//! The camera stores its measurement tools in the measurement record. Each tool has a type (spot, area,
//! ellipse, line), coordinates in thermal pixels and a label. Record layout and evidence: `docs/formats.md`.

use serde::Serialize;

use crate::bytes::{Order, Reader};
use crate::{Error, Radiometry, Result, Thermogram};

/// Where a measurement is, in thermal pixels.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub enum Shape {
    Spot {
        x: f32,
        y: f32,
    },
    /// Box with its top-left corner and size.
    Area {
        x: f32,
        y: f32,
        w: f32,
        h: f32,
    },
    /// Ellipse inside the box `x1..x2 × y1..y2`.
    Ellipse {
        x1: f32,
        y1: f32,
        x2: f32,
        y2: f32,
    },
    Line {
        x1: f32,
        y1: f32,
        x2: f32,
        y2: f32,
    },
    /// A path through three or more points (at most [`MAX_POINTS`]); two make a [`Shape::Line`].
    Polyline {
        points: Vec<(f32, f32)>,
    },
    /// A closed region with three or more corners (at most [`MAX_CORNERS`]), the last joined to the first.
    Polygon {
        points: Vec<(f32, f32)>,
    },
}

/// Most points a polyline or polygon has.
pub const MAX_POINTS: usize = 1000;
/// Most corners a polygon has (a region the magic wand traces may have many).
pub const MAX_CORNERS: usize = 20_000;
/// Most samples taken along a line or polyline (one per pixel step).
pub const MAX_SAMPLES: usize = 100_000;

/// One point along a line or polyline.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct Sample {
    /// Along the path from its first point, in thermal pixels.
    pub distance: f32,
    pub x: f32,
    pub y: f32,
    /// The temperature of the pixel under the point; `None` outside the image or where it has none.
    pub celsius: Option<f32>,
}

/// Temperatures along `path` (thermal pixels): a sample at the first point, then along each segment one per pixel
/// step (the larger of its horizontal and vertical extent), each the temperature of the pixel under it. Every column
/// (or row) a segment spans gets a sample; a pixel whose corner a diagonal only clips may get none. At most
/// [`MAX_SAMPLES`]; empty for an empty path or one with a coordinate that isn't a number.
pub fn profile(t: &Thermogram, path: &[(f32, f32)]) -> Vec<Sample> {
    let px = |v: f32| -> Option<usize> {
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)] // checked non-negative and finite
        (v.is_finite() && v >= 0.0).then(|| v.floor() as usize)
    };
    let sample = |distance: f32, x: f32, y: f32| Sample { distance, x, y, celsius: px(x).zip(px(y)).and_then(|(x, y)| t.at(x, y)) };
    if path.iter().any(|(x, y)| !x.is_finite() || !y.is_finite()) {
        return Vec::new();
    }
    let Some(&(x0, y0)) = path.first() else { return Vec::new() };
    let mut out = vec![sample(0.0, x0, y0)];
    let mut along = 0.0f32;
    for pair in path.windows(2) {
        let [(xa, ya), (xb, yb)] = pair else { continue };
        let (dx, dy) = (xb - xa, yb - ya);
        let len = dx.hypot(dy);
        let steps = dx.abs().max(dy.abs()).ceil().clamp(1.0, MAX_SAMPLES as f32);
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)] // clamped above
        let n = steps as usize;
        for i in 1..=n {
            if out.len() >= MAX_SAMPLES {
                return out;
            }
            let f = i as f32 / steps;
            out.push(sample(along + len * f, xa + dx * f, ya + dy * f));
        }
        along += len;
    }
    out
}

/// How many samples [`profile`] would take along `path` without the cap (saturating); a path needing more than
/// [`MAX_SAMPLES`] is sampled only from its start.
pub fn samples_needed(path: &[(f32, f32)]) -> usize {
    path.windows(2).fold(1usize, |n, w| {
        let steps = match w {
            #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)] // clamped to the cap's range first
            [(xa, ya), (xb, yb)] => (xb - xa).abs().max((yb - ya).abs()).ceil().clamp(1.0, MAX_SAMPLES as f32) as usize,
            _ => 1,
        };
        n.saturating_add(steps)
    })
}

/// Whether [`profile`] samples all of `path` (its samples stop short at [`MAX_SAMPLES`]).
pub fn profile_complete(path: &[(f32, f32)]) -> bool {
    samples_needed(path) <= MAX_SAMPLES
}

/// The length of `path` along its segments (thermal pixels).
pub fn path_length(path: &[(f32, f32)]) -> f32 {
    path.windows(2).map(|w| if let [(xa, ya), (xb, yb)] = w { (xb - xa).hypot(yb - ya) } else { 0.0 }).sum()
}

impl Shape {
    /// Label prefix for tools named only by number (as some cameras store them).
    pub fn prefix(&self) -> &'static str {
        match self {
            Shape::Spot { .. } => "Sp",
            Shape::Area { .. } => "Bx",
            Shape::Ellipse { .. } => "El",
            Shape::Line { .. } => "Li",
            Shape::Polyline { .. } => "Pl",
            Shape::Polygon { .. } => "Pg",
        }
    }

    /// The points a line, polyline or polygon is made of (thermal pixels); `None` for other shapes.
    pub fn points(&self) -> Option<Vec<(f32, f32)>> {
        match self {
            Shape::Polygon { points } => Some(points.clone()),
            other => other.path(),
        }
    }

    /// The same kind of shape (line, polyline or polygon) through other points; `None` for other shapes, or points
    /// that don't make one.
    pub fn with_points(&self, points: Vec<(f32, f32)>) -> Option<Shape> {
        match self {
            Shape::Polygon { .. } => polygon_shape(points).ok(),
            Shape::Line { .. } | Shape::Polyline { .. } => path_shape(points).ok(),
            _ => None,
        }
    }

    /// The path a line or polyline follows (thermal pixels); `None` for other shapes.
    pub fn path(&self) -> Option<Vec<(f32, f32)>> {
        match self {
            Shape::Line { x1, y1, x2, y2 } => Some(vec![(*x1, *y1), (*x2, *y2)]),
            Shape::Polyline { points } => Some(points.clone()),
            _ => None,
        }
    }

    /// Whether every coordinate is a finite number.
    pub fn is_finite(&self) -> bool {
        match self {
            Shape::Spot { x, y } => x.is_finite() && y.is_finite(),
            Shape::Area { x, y, w, h } => [x, y, w, h].iter().all(|v| v.is_finite()),
            Shape::Ellipse { x1, y1, x2, y2 } | Shape::Line { x1, y1, x2, y2 } => [x1, y1, x2, y2].iter().all(|v| v.is_finite()),
            Shape::Polyline { points } | Shape::Polygon { points } => points.iter().all(|(x, y)| x.is_finite() && y.is_finite()),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Measurement {
    pub label: String,
    pub shape: Shape,
    /// Parameters this measurement's temperatures are read with instead of the image's, for an object that differs
    /// from the rest of the scene (another emissivity, say); `None`: the image's. Only radiometric files can
    /// recompute temperatures, see [`Thermogram::with_parameters`].
    #[serde(skip_serializing_if = "Option::is_none")]
    pub parameters: Option<RegionParameters>,
}

/// A measurement's own parameters: each one given replaces the image's, the others follow the image's. Serialized as
/// the commands and a saved analysis name them: `emissivity`, `reflected` (°C), `distance` (m).
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize)]
pub struct RegionParameters {
    /// Object emissivity, 0.01..1.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub emissivity: Option<f64>,
    /// Reflected apparent temperature, °C.
    #[serde(rename = "reflected", skip_serializing_if = "Option::is_none")]
    pub reflected_c: Option<f64>,
    /// Distance to the object, metres (files with an atmosphere model only).
    #[serde(rename = "distance", skip_serializing_if = "Option::is_none")]
    pub distance_m: Option<f64>,
}

impl RegionParameters {
    /// Whether none is given (then the image's apply).
    pub fn is_empty(&self) -> bool {
        *self == Self::default()
    }

    /// The image's parameters `r` with these in their place.
    pub fn applied_to(&self, mut r: Radiometry) -> Radiometry {
        if let Some(e) = self.emissivity {
            r.emissivity = e;
        }
        if let Some(v) = self.reflected_c {
            r.reflected_c = v;
        }
        if let Some(d) = self.distance_m {
            r.distance_m = d;
        }
        r
    }

    /// What is wrong with these parameters for a file with parameters `r`, as `params.set` refuses it: a value out
    /// of its range, or a distance where the file has no atmosphere model.
    pub fn problem(&self, r: &Radiometry) -> Option<String> {
        self.range_problem().or_else(|| {
            (self.distance_m.is_some() && !r.models_atmosphere())
                .then(|| "this file has no atmosphere model: a distance would change nothing".to_owned())
        })
    }

    /// A value out of its range, whatever the file: what no file can take.
    pub fn range_problem(&self) -> Option<String> {
        if let Some(e) = self.emissivity.filter(|e| !(0.01..=1.0).contains(e)) {
            return Some(format!("emissivity {e} is outside 0.01..1"));
        }
        if let Some(v) = self.reflected_c.filter(|v| !(*v > -273.15 && v.is_finite())) {
            return Some(format!("{v} °C is not above absolute zero"));
        }
        self.distance_m.filter(|d| !(*d >= 0.0 && d.is_finite())).map(|d| format!("distance {d} is negative"))
    }
}

/// Temperatures inside a measurement, °C.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct Reading {
    pub min: f32,
    pub max: f32,
    pub mean: f32,
    /// How many temperatures were read: the pixels inside an area with one, a line's or polyline's samples along
    /// it (a pixel may be sampled more than once), 1 for a spot.
    pub pixels: usize,
    /// The median, and the 5th and 95th percentiles, °C: interpolated linearly between the sorted temperatures
    /// (the value at rank (n − 1)·p, counted from 0), as a spreadsheet's `PERCENTILE.INC` does.
    pub median: f32,
    pub p5: f32,
    pub p95: f32,
    /// The standard deviation of the temperatures read, kelvin, and its square, the variance (K²): of all of them
    /// (divided by n, not n − 1), since a region's pixels are all there are, not a sample of them.
    pub std_dev: f32,
    pub variance: f32,
}

impl Measurement {
    /// Temperatures this measurement covers; `None` if it covers no pixel with a temperature.
    pub fn read(&self, t: &Thermogram) -> Option<Reading> {
        let mut acc = Acc::default();
        self.for_each_pixel(t, |x, y| acc.add(t.at(x, y)));
        acc.finish()
    }

    /// The share (per cent) of the temperatures this measurement reads that are at or below `c` °C, counted as
    /// [`Measurement::read`] counts them; `None` if it reads none.
    pub fn share_at_or_below(&self, t: &Thermogram, c: f32) -> Option<f64> {
        let (mut all, mut below) = (0usize, 0usize);
        self.for_each_pixel(t, |x, y| {
            if let Some(v) = t.at(x, y) {
                all += 1;
                below += usize::from(v <= c);
            }
        });
        (all > 0).then_some(100.0 * below as f64 / all as f64)
    }

    /// Calls `f` with each pixel the measurement reads, in order; a line's or polyline's pixels once per sample
    /// along it (so some more than once), and points outside the image as they are (`t.at` gives none there).
    /// A box or ellipse is clamped to the image; a box stored backwards is read the right way round. Nothing for a
    /// coordinate that isn't finite.
    pub fn for_each_pixel(&self, t: &Thermogram, mut f: impl FnMut(usize, usize)) {
        let px = |v: f32| -> Option<usize> {
            #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)] // checked non-negative and finite
            (v.is_finite() && v >= 0.0).then(|| v.floor() as usize)
        };
        match &self.shape {
            Shape::Spot { x, y } => {
                if let (Some(x), Some(y)) = (px(*x), px(*y)) {
                    f(x, y);
                }
            }
            Shape::Area { .. } => {
                // A box a camera stores backwards (negative width or height) is read the right way round.
                let Shape::Area { x, y, w, h } = self.shape.normalized() else { return };
                let (Some(x0), Some(y0)) = (px(x.max(0.0)), px(y.max(0.0))) else { return };
                let (Some(x1), Some(y1)) = (px((x + w).min(t.width() as f32)), px((y + h).min(t.height() as f32))) else { return };
                for yy in y0..y1 {
                    for xx in x0..x1 {
                        f(xx, yy);
                    }
                }
            }
            &Shape::Ellipse { x1, y1, x2, y2 } => {
                let (cx, cy) = ((x1 + x2) / 2.0, (y1 + y2) / 2.0);
                let (rx, ry) = (((x2 - x1) / 2.0).abs().max(0.5), ((y2 - y1) / 2.0).abs().max(0.5));
                // Rows and columns whose centre may lie inside: from ⌈lo − ½⌉ to ⌊hi − ½⌋, clamped to the image.
                let first = |lo: f32| px((lo - 0.5).ceil().max(0.0));
                let end = |hi: f32, n: usize| px(((hi - 0.5).floor() + 1.0).clamp(0.0, n as f32));
                let (Some(ya), Some(yb)) = (first(cy - ry), end(cy + ry, t.height())) else { return };
                let (Some(xa), Some(xb)) = (first(cx - rx), end(cx + rx, t.width())) else { return };
                for yy in ya..yb {
                    for xx in xa..xb {
                        let dx = (xx as f32 + 0.5 - cx) / rx;
                        let dy = (yy as f32 + 0.5 - cy) / ry;
                        if dx * dx + dy * dy <= 1.0 {
                            f(xx, yy);
                        }
                    }
                }
            }
            Shape::Polygon { points } => polygon_pixels(points, t.width(), t.height(), f),
            shape @ (Shape::Line { .. } | Shape::Polyline { .. }) => {
                for s in profile(t, &shape.path().unwrap_or_default()) {
                    if let (Some(x), Some(y)) = (px(s.x), px(s.y)) {
                        f(x, y);
                    }
                }
            }
        }
    }

    /// The label to show: as stored, or the tool's prefix if there is none. (A file's bare numbers get the prefix
    /// when the file is read, see [`file_label`]; a name typed by the user shows exactly as typed.)
    pub fn display_label(&self) -> String {
        let l = self.label.trim();
        if l.is_empty() { self.shape.prefix().to_owned() } else { l.to_owned() }
    }
}

/// Calls `f` with each pixel of a `width × height` image whose centre lies inside the polygon through `points`
/// (even-odd rule: a pixel inside two overlapping loops of a self-crossing polygon is outside), row by row. A centre
/// exactly on a left edge is inside, on a right edge outside, so polygons sharing an edge share no pixel.
pub(crate) fn polygon_pixels(points: &[(f32, f32)], width: usize, height: usize, mut f: impl FnMut(usize, usize)) {
    if points.len() < 3 || points.iter().any(|(x, y)| !x.is_finite() || !y.is_finite()) {
        return;
    }
    // In double precision: the differences of the largest f32 coordinates stay finite.
    let points: Vec<(f64, f64)> = points.iter().map(|&(x, y)| (f64::from(x), f64::from(y))).collect();
    // All corners on one line: no area, so no pixel (rounding could otherwise let a crossing pair through).
    if on_one_line(&points) {
        return;
    }
    let (lo, hi) = points.iter().fold((f64::INFINITY, f64::NEG_INFINITY), |(lo, hi), &(_, y)| (lo.min(y), hi.max(y)));
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss, clippy::cast_precision_loss)] // clamped to the image
    let (y0, y1) = ((lo - 0.5).ceil().clamp(0.0, height as f64) as usize, ((hi - 0.5).floor() + 1.0).clamp(0.0, height as f64) as usize);
    let mut crossings: Vec<f64> = Vec::new();
    for y in y0..y1 {
        #[allow(clippy::cast_precision_loss)] // image rows are far below 2^52
        let cy = y as f64 + 0.5;
        crossings.clear();
        let edges = points.iter().zip(points.iter().cycle().skip(1));
        for (&a, &b) in edges {
            // Each edge counts for the rows whose centre lies in [lower end, upper end): a corner is counted once.
            // Taken from its upper end (smaller y) whichever way the polygon runs, so an edge two polygons share
            // gives both the same crossing.
            let ((xa, ya), (xb, yb)) = if a.1 <= b.1 { (a, b) } else { (b, a) };
            if ya <= cy && cy < yb {
                crossings.push(xa + (cy - ya) / (yb - ya) * (xb - xa));
            }
        }
        crossings.sort_by(f64::total_cmp);
        for [a, b] in crossings.as_chunks::<2>().0 {
            // Pixels whose centre x + 0.5 lies in [a, b).
            #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss, clippy::cast_precision_loss)] // clamped
            let (xa, xb) = ((a - 0.5).ceil().clamp(0.0, width as f64) as usize, (b - 0.5).ceil().clamp(0.0, width as f64) as usize);
            for x in xa..xb {
                f(x, y);
            }
        }
    }
}

/// Whether all `points` (f32 coordinates, held as f64) lie exactly on one line. The orientation of corners a, b, c,
/// (bx − ax)(cy − ay) − (by − ay)(cx − ax), is expanded into six products of coordinates. Each is exact in f64 (two
/// 24-bit significands, exponents well inside f64's range), and their sum is tested for zero exactly, so the answer
/// never depends on rounding or on which corner comes first.
fn on_one_line(points: &[(f64, f64)]) -> bool {
    let Some(&a) = points.first() else { return true };
    let Some(&b) = points.iter().find(|&&p| p != a) else { return true };
    points.iter().all(|&c| {
        let (ax, ay, bx, by, cx, cy) = (a.0, a.1, b.0, b.1, c.0, c.1);
        exactly_zero(&[bx * cy, -(bx * ay), -(ax * cy), -(by * cx), by * ax, ay * cx])
    })
}

/// Whether the exact sum of `terms` (each exact, finite) is zero. They are summed into parts that add up exactly to
/// the sum, each addition's rounding error kept as a part of its own (Shewchuk's growing expansion). The parts don't
/// overlap, so the largest nonzero one outweighs all smaller ones: the sum is zero exactly when every part is.
fn exactly_zero(terms: &[f64]) -> bool {
    let mut parts: Vec<f64> = Vec::with_capacity(terms.len());
    for &t in terms {
        let mut q = t;
        let mut kept = Vec::with_capacity(parts.len() + 1);
        for &e in &parts {
            // TwoSum: s + err == q + e exactly.
            let s = q + e;
            let bv = s - q;
            let err = (q - (s - bv)) + (e - bv);
            if err != 0.0 {
                kept.push(err);
            }
            q = s;
        }
        kept.push(q);
        parts = kept;
    }
    parts.iter().all(|&p| p == 0.0)
}

/// The temperatures a measurement reads, gathered for its statistics.
#[derive(Default)]
struct Acc {
    values: Vec<f32>,
}

impl Acc {
    fn add(&mut self, t: Option<f32>) {
        if let Some(t) = t {
            self.values.push(t);
        }
    }

    #[allow(clippy::cast_possible_truncation, clippy::cast_precision_loss)]
    fn finish(mut self) -> Option<Reading> {
        let v = &mut self.values;
        let n = v.len();
        if n == 0 {
            return None;
        }
        let (mut min, mut max, mut sum) = (f32::INFINITY, f32::NEG_INFINITY, 0.0f64);
        for &t in v.iter() {
            min = min.min(t);
            max = max.max(t);
            sum += f64::from(t);
        }
        let mean = sum / n as f64;
        // Two passes: the squared deviations from the mean, not the mean square less the squared mean, which
        // loses everything to cancellation at temperatures far from zero.
        let variance = v.iter().map(|&t| (f64::from(t) - mean).powi(2)).sum::<f64>() / n as f64;
        let (median, p5, p95) = (percentile(v, 0.5), percentile(v, 0.05), percentile(v, 0.95));
        Some(Reading { min, max, mean: mean as f32, pixels: n, median, p5, p95, std_dev: variance.sqrt() as f32, variance: variance as f32 })
    }
}

/// The `p`-th quantile (0 ≤ p ≤ 1) of `values` (not empty), interpolated linearly between the two values around
/// rank (n − 1)·p of the sorted values; reorders `values`, in linear time rather than by sorting them all.
fn percentile(values: &mut [f32], p: f64) -> f32 {
    #[allow(clippy::cast_precision_loss, clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let (lo, frac) = {
        let rank = (values.len() - 1) as f64 * p;
        (rank.floor() as usize, rank - rank.floor())
    };
    let (_, &mut at, above) = values.select_nth_unstable_by(lo, f32::total_cmp);
    let next = above.iter().copied().min_by(f32::total_cmp).unwrap_or(at);
    #[allow(clippy::cast_possible_truncation)]
    let v = (f64::from(at) + frac * (f64::from(next) - f64::from(at))) as f32;
    v
}

/// A label as a file stores it, as planck shows it: bare numbers with the tool's prefix ("1" → "Sp1", also with
/// control or invisible characters around them), an empty one as the prefix alone; otherwise control and invisible
/// characters show as `?`, as other metadata does.
pub fn file_label(label: &str, shape: &Shape) -> String {
    let odd = |c: char| c.is_control() || is_hidden(c);
    // Odd characters as spaces for the number check, so "1<tab>2" is not the number 12.
    let spaced: String = label.chars().map(|c| if odd(c) { ' ' } else { c }).collect();
    let l = spaced.trim();
    if l.is_empty() || l.chars().all(|c| c.is_ascii_digit()) {
        return format!("{}{l}", shape.prefix());
    }
    label.chars().map(|c| if odd(c) { '?' } else { c }).collect::<String>().trim_matches(' ').to_owned()
}

/// Longest name a measurement can be given, in characters.
pub const MAX_LABEL: usize = 64;

/// Characters that don't show but change how text around them shows (direction overrides, zero-width marks,
/// tags: Unicode's format characters), and line breaks and spacing other than the plain space.
fn is_hidden(c: char) -> bool {
    (c.is_whitespace() && c != ' ')
        || matches!(c, '\u{AD}' | '\u{600}'..='\u{605}' | '\u{61C}' | '\u{6DD}' | '\u{70F}' | '\u{890}'..='\u{891}'
            | '\u{8E2}' | '\u{180E}' | '\u{200B}'..='\u{200F}' | '\u{202A}'..='\u{202E}' | '\u{2060}'..='\u{206F}'
            | '\u{FEFF}' | '\u{FFF9}'..='\u{FFFB}' | '\u{110BD}' | '\u{110CD}' | '\u{13430}'..='\u{1343F}'
            | '\u{1BCA0}'..='\u{1BCA3}' | '\u{1D173}'..='\u{1D17A}' | '\u{E0001}' | '\u{E0020}'..='\u{E007F}')
}

/// Checks a name on its own and returns it trimmed: not empty, at most [`MAX_LABEL`] characters, and without
/// control characters, invisible formatting characters or line breaks.
pub fn check_name(name: &str) -> std::result::Result<String, String> {
    let label = name.trim();
    if label.is_empty() {
        return Err("a name can't be empty".to_owned());
    }
    if label.chars().count() > MAX_LABEL {
        return Err(format!("a name can have at most {MAX_LABEL} characters"));
    }
    if label.chars().any(|c| c.is_control() || is_hidden(c)) {
        return Err("a name can't hold control characters, invisible formatting characters or line breaks".to_owned());
    }
    Ok(label.to_owned())
}

/// Checks `name` as the new name of measurement `index` and returns the label to store: [`check_name`], and it
/// must not be another measurement's shown name (ignoring case). It shows exactly as given, a bare number too.
pub fn rename(existing: &[Measurement], index: usize, name: &str) -> std::result::Result<String, String> {
    let shape = existing.get(index).ok_or("no such measurement")?.shape.clone();
    let label = check_name(name)?;
    let shown = Measurement { label: label.clone(), shape, parameters: None }.display_label();
    let taken = existing.iter().enumerate().any(|(i, m)| i != index && m.display_label().to_lowercase() == shown.to_lowercase());
    if taken {
        return Err(format!("{shown} is already in use"));
    }
    Ok(label)
}

/// The one measurement shown as `name` (ignoring case). A file may show two alike; picking one of them would be a
/// guess, so that is an error too.
pub fn find(existing: &[Measurement], name: &str) -> std::result::Result<usize, String> {
    let name = name.trim();
    let key = name.to_lowercase();
    let mut alike = existing.iter().enumerate().filter(|(_, m)| m.display_label().to_lowercase() == key).map(|(i, _)| i);
    match (alike.next(), alike.count()) {
        (Some(i), 0) => Ok(i),
        (Some(_), more) => Err(format!("{} measurements are named {name:?}; can't tell which one is meant", more.saturating_add(1))),
        (None, _) => Err(format!("no measurement {name:?}")),
    }
}

/// Name for a new measurement: the first of `{prefix}1`, `{prefix}2`, … not used by any measurement (as
/// displayed, ignoring case). Use [`Shape::prefix`] for the kind's usual prefix.
pub fn next_label(existing: &[Measurement], prefix: &str) -> String {
    let used: Vec<String> = existing.iter().map(|m| m.display_label().to_ascii_lowercase()).collect();
    (1..).map(|n: u32| format!("{prefix}{n}")).find(|l| !used.contains(&l.to_ascii_lowercase())).unwrap_or_else(|| prefix.to_owned())
}

/// Whole pixel containing a coordinate, clamped to `0..len`; `None` for an empty image or a non-finite value.
fn pixel(v: f32, len: usize) -> Option<f32> {
    let last = len.checked_sub(1)? as f32;
    v.is_finite().then(|| v.floor().clamp(0.0, last))
}

/// The ellipse inside the box `x, y, w, h` (thermal pixels), as typed: `X,Y,W,H` with a width and height above 0.
pub fn parse_ellipse(s: &str) -> std::result::Result<Shape, String> {
    const HOW: &str = "an ellipse is X,Y,W,H: the top-left corner, and a width and height above 0, of the box around it";
    let n: Vec<&str> = s.split(',').collect();
    if n.len() != 4 {
        return Err(HOW.to_owned());
    }
    match parse_shape(s) {
        Ok(Shape::Area { x, y, w, h }) => Ok(Shape::Ellipse { x1: x, y1: y, x2: x + w, y2: y + h }),
        _ => Err(HOW.to_owned()),
    }
}

/// The polygon through `X,Y;X,Y;X,Y;…` (three or more corners), as typed.
pub fn parse_polygon(s: &str) -> std::result::Result<Shape, String> {
    let points = s
        .split(';')
        .map(|p| match parse_shape(p)? {
            Shape::Spot { x, y } => Ok((x, y)),
            _ => Err(format!("{:?} is not a point X,Y", p.trim())),
        })
        .collect::<std::result::Result<Vec<_>, String>>()?;
    polygon_shape(points)
}

/// A polygon's sides as they are drawn: runs of corner indices (each run a path through them, the last wrapping to
/// the start where it closes the polygon), leaving out each side that the polygon also runs along the other way. Such
/// a pair (the line that joins a hole to the outline and back, as [`crate::region::outline`] makes) adds nothing to
/// what the polygon reads (the even-odd rule counts it twice), so it isn't part of its outline.
pub fn drawn_sides(points: &[(f32, f32)]) -> Vec<Vec<usize>> {
    let n = points.len();
    let key = |i: usize| points.get(i % n.max(1)).map(|&(x, y)| (x.to_bits(), y.to_bits()));
    let mut sides: std::collections::HashMap<_, usize> = std::collections::HashMap::new();
    for i in 0..n {
        *sides.entry((key(i), key(i + 1))).or_default() += 1;
    }
    // Each way, as many passes are hidden as the other way has (a pass along it more often than back stays drawn);
    // a side of no length is no line.
    let mut used: std::collections::HashMap<_, usize> = std::collections::HashMap::new();
    let hidden: Vec<bool> = (0..n)
        .map(|i| {
            let (a, b) = (key(i), key(i + 1));
            if a == b {
                return true;
            }
            let pairs = sides.get(&(a, b)).copied().unwrap_or(0).min(sides.get(&(b, a)).copied().unwrap_or(0));
            let u = used.entry((a, b)).or_default();
            *u += 1;
            *u <= pairs
        })
        .collect();
    let shown = |i: usize| !hidden.get(i % n.max(1)).copied().unwrap_or(true);
    // Start after a hidden side, so a run doesn't break at the wrap.
    let start = (0..n).find(|&i| !shown(i)).map_or(0, |i| i + 1);
    let mut runs: Vec<Vec<usize>> = Vec::new();
    let mut run: Vec<usize> = Vec::new();
    for k in 0..n {
        let i = (start + k) % n;
        if shown(i) {
            if run.is_empty() {
                run.push(i);
            }
            run.push((i + 1) % n);
        } else if !run.is_empty() {
            runs.push(std::mem::take(&mut run));
        }
    }
    if !run.is_empty() {
        runs.push(run);
    }
    runs
}

/// The polygon through `points` (three or more, at most [`MAX_CORNERS`], all finite).
pub fn polygon_shape(points: Vec<(f32, f32)>) -> std::result::Result<Shape, String> {
    if points.iter().any(|(x, y)| !x.is_finite() || !y.is_finite()) {
        return Err("a polygon's corners are numbers".to_owned());
    }
    if points.len() < 3 {
        return Err("a polygon needs three corners or more".to_owned());
    }
    if points.len() > MAX_CORNERS {
        return Err(format!("a polygon has at most {MAX_CORNERS} corners"));
    }
    Ok(Shape::Polygon { points })
}

/// The ellipse in the box [`box_between`] gives for two points.
pub fn ellipse_between(a: (f32, f32), b: (f32, f32), width: usize, height: usize) -> Option<Shape> {
    match box_between(a, b, width, height)? {
        Shape::Area { x, y, w, h } => Some(Shape::Ellipse { x1: x, y1: y, x2: x + w, y2: y + h }),
        _ => None,
    }
}

/// The box covering the pixels under two points (thermal coordinates) and every pixel between them, clamped to a
/// `width × height` image. `None` if the image is empty or a coordinate is not a number.
pub fn box_between(a: (f32, f32), b: (f32, f32), width: usize, height: usize) -> Option<Shape> {
    let (ax, bx) = (pixel(a.0, width)?, pixel(b.0, width)?);
    let (ay, by) = (pixel(a.1, height)?, pixel(b.1, height)?);
    Some(Shape::Area { x: ax.min(bx), y: ay.min(by), w: (ax - bx).abs() + 1.0, h: (ay - by).abs() + 1.0 })
}

impl Shape {
    /// A box with a negative width or height (a file may store one) as the same box with positive ones, an ellipse
    /// with its corners top-left first; other shapes unchanged.
    pub fn normalized(&self) -> Shape {
        match *self {
            Shape::Area { x, y, w, h } => Shape::Area { x: x.min(x + w), y: y.min(y + h), w: w.abs(), h: h.abs() },
            Shape::Ellipse { x1, y1, x2, y2 } => Shape::Ellipse { x1: x1.min(x2), y1: y1.min(y2), x2: x1.max(x2), y2: y1.max(y2) },
            ref other => other.clone(),
        }
    }

    /// The same shape with its top-left corner (a spot: its centre; a line or polyline: its first point) at `x, y`.
    /// A box snaps to whole pixels and stays on the pixels touching `within` (`x0, y0, x1, y1`, end excluded; e.g.
    /// `[0, 0, width, height]` for the whole image) where it fits; other shapes move freely (see
    /// [`Shape::moved_within`] for lines and polylines kept within it).
    pub fn moved_to(&self, x: f32, y: f32, within: [f32; 4]) -> Shape {
        let [x0, y0, x1, y1] = within;
        let place = |v: f32, size: f32, lo: f32, hi: f32| {
            let lo = if lo.is_finite() { lo.floor() } else { 0.0 };
            // The last pixel a corner or spot can reach too (they stop 0.01 before the end).
            let hi = if hi.is_finite() { (hi - 0.01).ceil() } else { lo };
            // Never below `lo`, and never NaN (a NaN size leaves no room), so the clamp's bounds are ordered.
            let room = (hi - size).max(lo);
            if v.is_finite() { v.round().clamp(lo, room) } else { lo }
        };
        match self.normalized() {
            Shape::Polyline { points } => {
                let (fx, fy) = points.first().copied().unwrap_or((x, y));
                Shape::Polyline { points: points.iter().map(|(px, py)| (px - fx + x, py - fy + y)).collect() }
            }
            Shape::Polygon { points } => {
                let (fx, fy) = points.first().copied().unwrap_or((x, y));
                Shape::Polygon { points: points.iter().map(|(px, py)| (px - fx + x, py - fy + y)).collect() }
            }
            Shape::Spot { .. } => Shape::Spot { x, y },
            Shape::Area { w, h, .. } => Shape::Area { x: place(x, w, x0, x1), y: place(y, h, y0, y1), w, h },
            Shape::Ellipse { x1, y1, x2, y2 } => Shape::Ellipse { x1: x, y1: y, x2: x + (x2 - x1), y2: y + (y2 - y1) },
            Shape::Line { x1, y1, x2, y2 } => Shape::Line { x1: x, y1: y, x2: x + (x2 - x1), y2: y + (y2 - y1) },
        }
    }

    /// As [`Shape::moved_to`], but a line, polyline or polygon keeps its shape and stays within `within` (end
    /// excluded) where it fits, as a dragged one does; where it doesn't, its top-left stays at its start. An ellipse
    /// stays within it as a box does.
    pub fn moved_within(&self, x: f32, y: f32, within: [f32; 4]) -> Shape {
        if let Shape::Ellipse { .. } = self {
            return match self.normalized() {
                Shape::Ellipse { x1, y1, x2, y2 } => match (Shape::Area { x: x1, y: y1, w: x2 - x1, h: y2 - y1 }).moved_to(x, y, within) {
                    Shape::Area { x, y, w, h } => Shape::Ellipse { x1: x, y1: y, x2: x + w, y2: y + h },
                    _ => self.clone(),
                },
                _ => self.clone(),
            };
        }
        let Some(points) = self.points() else { return self.moved_to(x, y, within) };
        let (fx, fy) = points.first().copied().unwrap_or((x, y));
        self.with_points(shift_within(&points, x - fx, y - fy, within)).unwrap_or_else(|| self.clone())
    }
}

/// `points` moved by `dx, dy`, then back as far as needed to lie within `within` (end excluded: up to 0.01 before
/// it) where they fit; where they don't, their top-left stays at its start. Non-finite moves or bounds move nothing.
fn shift_within(points: &[(f32, f32)], dx: f32, dy: f32, within: [f32; 4]) -> Vec<(f32, f32)> {
    let [x0, y0, x1, y1] = within;
    let fit = |d: f32, lo_pt: f32, hi_pt: f32, lo: f32, hi: f32| -> f32 {
        if !(d.is_finite() && lo.is_finite() && hi.is_finite()) {
            return 0.0;
        }
        let hi = hi - 0.01;
        // Room for the moved points between lo and hi: how far they may go each way.
        let (min_d, max_d) = (lo - lo_pt, hi - hi_pt);
        if min_d > max_d { min_d } else { d.clamp(min_d, max_d) }
    };
    let (mut lx, mut ly, mut hx, mut hy) = (f32::INFINITY, f32::INFINITY, f32::NEG_INFINITY, f32::NEG_INFINITY);
    for &(x, y) in points {
        (lx, ly, hx, hy) = (lx.min(x), ly.min(y), hx.max(x), hy.max(y));
    }
    if !(lx.is_finite() && ly.is_finite() && hx.is_finite() && hy.is_finite()) {
        return points.to_vec();
    }
    let (dx, dy) = (fit(dx, lx, hx, x0, x1), fit(dy, ly, hy, y0, y1));
    points.iter().map(|&(x, y)| (x + dx, y + dy)).collect()
}

/// Reads `X,Y` (a spot), `X,Y,W,H` (a box), `X,Y;X,Y` (a line) or `X,Y;X,Y;X,Y;…` (a polyline through three or more
/// points) in thermal pixels, as typed on the command line.
pub fn parse_shape(s: &str) -> std::result::Result<Shape, String> {
    if s.contains(';') {
        let points = s
            .split(';')
            .map(|p| match parse_shape(p)? {
                Shape::Spot { x, y } => Ok((x, y)),
                _ => Err(format!("{:?} is not a point X,Y", p.trim())),
            })
            .collect::<std::result::Result<Vec<_>, String>>()?;
        return path_shape(points);
    }
    let n: Vec<f32> = s
        .split(',')
        .map(|v| v.trim().parse::<f32>().ok().filter(|v| v.is_finite()).ok_or(format!("{:?} is not a number", v.trim())))
        .collect::<std::result::Result<_, _>>()?;
    match n.as_slice() {
        [x, y] => Ok(Shape::Spot { x: *x, y: *y }),
        [x, y, w, h] if *w > 0.0 && *h > 0.0 => Ok(Shape::Area { x: *x, y: *y, w: *w, h: *h }),
        [_, _, _, _] => Err("a box needs a width and height above 0".to_owned()),
        _ => Err("use X,Y for a spot or X,Y,W,H for a box".to_owned()),
    }
}

/// The line (two points) or polyline (three or more, at most [`MAX_POINTS`]) through `points`, all finite.
pub fn path_shape(points: Vec<(f32, f32)>) -> std::result::Result<Shape, String> {
    if points.iter().any(|(x, y)| !x.is_finite() || !y.is_finite()) {
        return Err("a line's or polyline's points are numbers".to_owned());
    }
    match points.as_slice() {
        [] | [_] => Err("a line needs two points, a polyline three or more".to_owned()),
        &[(x1, y1), (x2, y2)] => Ok(Shape::Line { x1, y1, x2, y2 }),
        _ if points.len() > MAX_POINTS => Err(format!("a polyline has at most {MAX_POINTS} points")),
        _ => Ok(Shape::Polyline { points }),
    }
}

/// Most tools read from one record.
const MAX_TOOLS: usize = 256;
/// Bytes from the start of a tool to its coordinates.
const TOOL_HEADER_LEN: usize = 36;

/// Offsets inside one tool entry.
mod tool {
    /// Non-zero when the tool is shown.
    pub const SHOWN: usize = 0;
    pub const PARAMS_LEN: usize = 4;
    pub const LABEL_LEN: usize = 6;
    pub const KIND: usize = 12;
}

/// Reads the measurement record.
pub(crate) fn read_record(record: &[u8]) -> Result<Vec<Measurement>> {
    let order = {
        let le = Reader::new(record, Order::Little, "measurement record").u16(0)?;
        if (1..=0xff).contains(&le) { Order::Little } else { Order::Big }
    };
    let r = Reader::new(record, order, "measurement record");
    let header_len = usize::from(r.u16(2)?);
    let mut at = header_len;
    let mut out = Vec::new();
    while at.saturating_add(TOOL_HEADER_LEN) <= r.len() && out.len() < MAX_TOOLS {
        let params_len = usize::from(r.u16(at + tool::PARAMS_LEN)?);
        let label_len = usize::from(r.u16(at + tool::LABEL_LEN)?);
        let len = TOOL_HEADER_LEN.saturating_add(params_len).saturating_add(label_len);
        if at.saturating_add(len) > r.len() {
            return Err(Error::Malformed("measurement tool is truncated".to_owned()));
        }
        let shown = r.u16(at + tool::SHOWN)? != 0;
        let kind = r.u16(at + tool::KIND)?;
        let params_at = at + TOOL_HEADER_LEN;
        let n = params_len / 2;
        let mut p = Vec::with_capacity(n);
        for i in 0..n {
            p.push(f32::from(r.i16(params_at + 2 * i)?));
        }
        let label = r.name(params_at + params_len, label_len).unwrap_or_default();
        let shape = match (kind, p.as_slice()) {
            (1, [x, y, ..]) => Some(Shape::Spot { x: x + 0.5, y: y + 0.5 }),
            (2, [x, y, w, h, ..]) => Some(Shape::Area { x: *x, y: *y, w: *w, h: *h }),
            (3, [_, _, x1, y1, x2, y2, ..]) => Some(Shape::Ellipse { x1: *x1, y1: *y1, x2: *x2, y2: *y2 }),
            (4, [x1, y1, x2, y2, ..]) => Some(Shape::Line { x1: x1 + 0.5, y1: y1 + 0.5, x2: x2 + 0.5, y2: y2 + 0.5 }),
            _ => None,
        };
        if shown && let Some(shape) = shape {
            out.push(Measurement { label: file_label(&label, &shape), shape, parameters: None });
        }
        at = at.saturating_add(len);
    }
    Ok(out)
}
