//! Registration of two thermograms of the same object (one taken before, one after, say) and the difference of their
//! temperatures pixel by pixel.
//!
//! A place `a` in the first image (pixels, centres at `i + 0.5`) is the place in the second
//! `b = c₂ + K·s·R(θ)·(a − c₁) + t`: `c` are the images' middles and `K` scales each axis by the ratio of the
//! images' widths and of their heights, so with nothing found (`t = 0`, `θ = 0`, `s = 1`) a place is at the same
//! fraction of each image's width and height. The registration says how the object lies in the second image against
//! the first: moved by `t` (pixels of the second; right and down), turned by `θ` (clockwise on the screen) and scaled
//! by `s` (larger above 1), about the images' middles. [`register`] searches for the one where the images' edges agree
//! best: as the photo alignment does ([`crate::align`]), on the direction of the temperature's gradient without its
//! sign, so a surface warmer before and colder after still lines up. Coarse to fine: first every shift, turn and scale
//! on a small copy, then the best few refined on larger ones, each bounded.
//!
//! [`difference`] reads the second image at each pixel of the first through a registration (bilinear between its
//! four nearest pixels, none where one of them has no temperature) and subtracts: second minus first, kelvin.

use std::sync::atomic::{AtomicBool, Ordering};

use serde::Serialize;

use crate::align::{Integral, MAX_WORKING_PIXELS, Plane, field};
use crate::measure::Shape;
use crate::{Error, Result, Thermogram};

/// Least overlap, as a share of the first image, a registration may leave.
pub const MIN_OVERLAP: f32 = 0.3;
/// The search's range: shifts up to this share of the image each way, turns up to this many degrees, scales within.
pub const MAX_SHIFT: f32 = 0.35;
pub const MAX_TURN_DEG: f32 = 12.0;
pub const SCALES: (f32, f32) = (0.8, 1.25);
/// Least score a registration found must reach (1: the edges agree everywhere they overlap), and how much better than
/// none it must be, to be taken.
pub const MIN_SCORE: f32 = 0.15;
pub const MIN_GAIN: f32 = 0.02;
/// Longer sides of the copies searched, coarse to fine (each at most the image's own).
const LEVELS: [usize; 4] = [32, 64, 128, 256];
/// Candidates kept from the coarse search for refining.
const KEPT: usize = 4;

/// How the object lies in the second image against the first: moved right and down (pixels of the second), turned
/// (degrees, clockwise on the screen) and scaled, about the images' middles (see the module's notes).
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct Transform {
    pub dx: f32,
    pub dy: f32,
    pub angle_deg: f32,
    pub scale: f32,
}

impl Default for Transform {
    fn default() -> Self {
        Transform { dx: 0.0, dy: 0.0, angle_deg: 0.0, scale: 1.0 }
    }
}

impl Transform {
    /// Why it can't be used, if it can't: numbers only, a scale within ten times either way, a turn within 180°.
    pub fn problem(&self) -> Option<String> {
        if ![self.dx, self.dy, self.angle_deg, self.scale].iter().all(|v| v.is_finite()) {
            return Some("a registration takes numbers only".to_owned());
        }
        if !(0.1..=10.0).contains(&self.scale) {
            return Some(format!("scale {} is outside 0.1 to 10", self.scale));
        }
        if self.angle_deg.abs() > 180.0 {
            return Some(format!("turn {}° is outside −180° to 180°", self.angle_deg));
        }
        None
    }

    pub fn is_identity(&self) -> bool {
        *self == Transform::default()
    }
}

/// A registration between two images of given sizes: maps places either way.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Mapping {
    pub first: (usize, usize),
    pub second: (usize, usize),
    pub transform: Transform,
}

/// Points around an ellipse carried turned ([`Mapping::carry`]).
pub const ELLIPSE_CORNERS: usize = 72;

/// The first's middle, the second's, each axis's ratio, and the turn's sine and cosine.
type Parts = ((f64, f64), (f64, f64), (f64, f64), f64, f64);

impl Mapping {
    /// The middles, each axis's ratio, and the turn's sine and cosine (in `f64`: pixel centres stay exact on any
    /// side planck reads).
    fn parts(&self) -> Parts {
        #[allow(clippy::cast_precision_loss)] // image sizes
        let ((w1, h1), (w2, h2)) = ((self.first.0 as f64, self.first.1 as f64), (self.second.0 as f64, self.second.1 as f64));
        let ratio = |a: f64, b: f64| if a > 0.0 && b > 0.0 { b / a } else { 1.0 };
        let (sin, cos) = f64::from(self.transform.angle_deg).to_radians().sin_cos();
        ((w1 / 2.0, h1 / 2.0), (w2 / 2.0, h2 / 2.0), (ratio(w1, w2), ratio(h1, h2)), sin, cos)
    }

    /// The place in the second image of a place in the first.
    #[allow(clippy::cast_possible_truncation)]
    pub fn forward(&self, x: f32, y: f32) -> (f32, f32) {
        let (x, y) = self.forward_f64(f64::from(x), f64::from(y));
        (x as f32, y as f32)
    }

    /// [`Mapping::forward`] in `f64`.
    pub fn forward_f64(&self, x: f64, y: f64) -> (f64, f64) {
        let (c1, c2, k, sin, cos) = self.parts();
        let t = &self.transform;
        let s = f64::from(t.scale);
        let (u, v) = (x - c1.0, y - c1.1);
        (c2.0 + k.0 * s * (cos * u - sin * v) + f64::from(t.dx), c2.1 + k.1 * s * (sin * u + cos * v) + f64::from(t.dy))
    }

    /// A measurement's shape in the first image laid onto the second: each point carried forward. Unturned, a box
    /// and an ellipse stay a box and an ellipse; turned, they become a polygon of their corners, or of
    /// [`ELLIPSE_CORNERS`] points around.
    pub fn carry(&self, shape: &Shape) -> Shape {
        let f = |(x, y): (f32, f32)| self.forward(x, y);
        let turned = self.transform.angle_deg != 0.0;
        match *shape {
            Shape::Spot { x, y } => {
                let (x, y) = f((x, y));
                Shape::Spot { x, y }
            }
            Shape::Line { x1, y1, x2, y2 } => {
                let ((x1, y1), (x2, y2)) = (f((x1, y1)), f((x2, y2)));
                Shape::Line { x1, y1, x2, y2 }
            }
            Shape::Area { x, y, w, h } if !turned => {
                let ((x1, y1), (x2, y2)) = (f((x, y)), f((x + w, y + h)));
                Shape::Area { x: x1, y: y1, w: x2 - x1, h: y2 - y1 }
            }
            Shape::Area { x, y, w, h } => Shape::Polygon { points: [(x, y), (x + w, y), (x + w, y + h), (x, y + h)].map(f).to_vec() },
            Shape::Ellipse { x1, y1, x2, y2 } if !turned => {
                let ((x1, y1), (x2, y2)) = (f((x1, y1)), f((x2, y2)));
                Shape::Ellipse { x1, y1, x2, y2 }
            }
            Shape::Ellipse { x1, y1, x2, y2 } => {
                let (cx, cy, rx, ry) = ((x1 + x2) / 2.0, (y1 + y2) / 2.0, (x2 - x1) / 2.0, (y2 - y1) / 2.0);
                #[allow(clippy::cast_precision_loss)]
                let points = (0..ELLIPSE_CORNERS)
                    .map(|i| (i as f32 / ELLIPSE_CORNERS as f32 * std::f32::consts::TAU).sin_cos())
                    .map(|(s, c)| f((cx + rx * c, cy + ry * s)))
                    .collect();
                Shape::Polygon { points }
            }
            Shape::Polyline { ref points } => Shape::Polyline { points: points.iter().copied().map(f).collect() },
            Shape::Polygon { ref points } => Shape::Polygon { points: points.iter().copied().map(f).collect() },
        }
    }

    /// The place in the first image of a place in the second.
    #[allow(clippy::cast_possible_truncation)]
    pub fn inverse(&self, x: f32, y: f32) -> (f32, f32) {
        let (c1, c2, k, sin, cos) = self.parts();
        let t = &self.transform;
        let s = if t.scale.abs() > f32::EPSILON { f64::from(t.scale) } else { f64::from(f32::EPSILON) };
        let (u, v) = ((f64::from(x) - c2.0 - f64::from(t.dx)) / k.0 / s, (f64::from(y) - c2.1 - f64::from(t.dy)) / k.1 / s);
        ((c1.0 + cos * u + sin * v) as f32, (c1.1 - sin * u + cos * v) as f32)
    }
}

/// What [`register`] found.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct Registration {
    pub transform: Transform,
    /// How well the edges agree with it, −1 to 1 (1: everywhere they overlap).
    pub score: f32,
    /// How well they agree with none (the same fraction across).
    pub identity_score: f32,
    /// Share of the first image the second covers with it.
    pub overlap: f32,
    /// Good enough to take: at least [`MIN_SCORE`] and [`MIN_OVERLAP`] covered. A move is only kept when [`MIN_GAIN`]
    /// better than none; otherwise the registration is none.
    pub accepted: bool,
}

/// An image's temperatures ready to be averaged over cells of any size: as summed-area table, of a copy reduced by
/// `f` pixels a side when the image is larger than [`MAX_WORKING_PIXELS`] (so its memory stays bounded).
struct Source {
    sums: Integral,
    f: f32,
}

impl Source {
    /// Where there is no temperature, the image's mean (so no edge is made there).
    fn new(t: &Thermogram) -> Option<Source> {
        let mean = t.stats()?.mean;
        let (w, h) = (t.width(), t.height());
        let mut f = 1usize;
        while (w as u64 * h as u64) / (f as u64 * f as u64) > MAX_WORKING_PIXELS {
            f += 1;
        }
        let (rw, rh) = (w.div_ceil(f), h.div_ceil(f));
        let mut sums = vec![0.0f64; rw * rh];
        let mut counts = vec![0u32; rw * rh];
        for (n, &c) in t.celsius().iter().enumerate() {
            let at = (n / w / f) * rw + (n % w) / f;
            if let (Some(s), Some(k)) = (sums.get_mut(at), counts.get_mut(at)) {
                *s += f64::from(if c.is_finite() { c } else { mean });
                *k += 1;
            }
        }
        #[allow(clippy::cast_possible_truncation)] // means of temperatures
        let data = sums.iter().zip(&counts).map(|(&s, &k)| if k > 0 { (s / f64::from(k)) as f32 } else { mean }).collect();
        #[allow(clippy::cast_precision_loss)] // a small factor
        Some(Source { sums: Integral::new(&Plane { width: rw, height: rh, data }), f: f as f32 })
    }

    /// The edge direction field over cells `cx` × `cy` pixels of the image, `w` × `h` of them.
    fn edges(&self, cx: f32, cy: f32, w: usize, h: usize) -> (Plane, Plane) {
        let f = field(&self.sums.resample_xy(cx / self.f, cy / self.f, w, h));
        (Plane { width: w, height: h, data: f.re }, Plane { width: w, height: h, data: f.im })
    }
}

/// One copy searched: the edge direction field of each image, on cells as many as the first's at this level (`cell`
/// pixels of the first; the second's scaled by each axis's ratio, so a place is at the same cell in both).
struct Level {
    /// Pixels of the second per cell, across and down.
    cell2: (f32, f32),
    /// The images' middles, in cells.
    middle: (f32, f32),
    a: (Plane, Plane),
    b: (Plane, Plane),
}

#[allow(clippy::cast_precision_loss, clippy::cast_possible_truncation, clippy::cast_sign_loss)] // sizes, positive
fn level(a: &Source, b: &Source, first: (usize, usize), second: (usize, usize), side: usize) -> Option<Level> {
    let (w1, h1, w2, h2) = (first.0 as f32, first.1 as f32, second.0 as f32, second.1 as f32);
    let cell = (w1.max(h1) / side as f32).max(1.0);
    let cell2 = (cell * w2 / w1, cell * h2 / h1);
    let (w, h) = (((w1 / cell) as usize).max(1), ((h1 / cell) as usize).max(1));
    if w < 4 || h < 4 {
        return None;
    }
    Some(Level { cell2, middle: (w1 / cell / 2.0, h1 / cell / 2.0), a: a.edges(cell, cell, w, h), b: b.edges(cell2.0, cell2.1, w, h) })
}

/// How well the edges agree under `t` at this level, and the share of the first's cells the second covers.
#[allow(clippy::cast_precision_loss)] // cell counts
fn score(l: &Level, t: Transform) -> (f32, f32) {
    let (w, h) = (l.a.0.width, l.a.0.height);
    let c = l.middle;
    let (sin, cos) = t.angle_deg.to_radians().sin_cos();
    let (s, tx, ty) = (t.scale, t.dx / l.cell2.0, t.dy / l.cell2.1);
    let (mut num, mut na, mut nb, mut covered) = (0.0f64, 0.0f64, 0.0f64, 0usize);
    for j in 0..h {
        for i in 0..w {
            let (u, v) = (i as f32 + 0.5 - c.0, j as f32 + 0.5 - c.1);
            let (x, y) = (c.0 + s * (cos * u - sin * v) + tx, c.1 + s * (sin * u + cos * v) + ty);
            let (Some(rb), Some(ib)) = (l.b.0.sample(x, y), l.b.1.sample(x, y)) else { continue };
            covered += 1;
            let at = j * w + i;
            let (ra, ia) = (l.a.0.data.get(at).copied().unwrap_or(0.0), l.a.1.data.get(at).copied().unwrap_or(0.0));
            num += f64::from(ra * rb + ia * ib);
            na += f64::from(ra * ra + ia * ia);
            nb += f64::from(rb * rb + ib * ib);
        }
    }
    let overlap = covered as f32 / (w * h).max(1) as f32;
    let agreement = if na > 1e-12 && nb > 1e-12 { (num / (na * nb).sqrt()) as f32 } else { 0.0 };
    (agreement, overlap)
}

/// The score the search ranks by: none for too small an overlap.
fn ranked(l: &Level, t: Transform) -> f32 {
    let (s, overlap) = score(l, t);
    if overlap < MIN_OVERLAP { -2.0 } else { s }
}

/// Every shift (a cell or a few apart), turn and scale in range on the coarse copy: the best few, far enough apart.
#[allow(clippy::cast_precision_loss, clippy::cast_possible_truncation, clippy::cast_sign_loss)] // small counts
fn coarse(l: &Level, cancel: &AtomicBool) -> Result<Vec<(f32, Transform)>> {
    let (w, h) = (l.a.0.width, l.a.0.height);
    let (rx, ry) = ((w as f32 * MAX_SHIFT).round() as i32, (h as f32 * MAX_SHIFT).round() as i32);
    // At most about 25 shifts each way, whatever the copy's shape (refining finds the cells between).
    let step = (rx.max(ry) / 12).max(1);
    let turns = [-12.0, -8.0, -4.0, 0.0, 4.0, 8.0, 12.0];
    let scales = [0.8, 0.89, 1.0, 1.12, 1.25];
    let (wi, hi) = (w as isize, h as isize);
    let total = (w * h).max(1) as f32;
    let c = l.middle;
    let mut found: Vec<(f32, Transform)> = Vec::new();
    for &angle_deg in &turns {
        if cancel.load(Ordering::Relaxed) {
            return Err(Error::Unsupported("registration cancelled".to_owned()));
        }
        let (sin, cos) = f32::to_radians(angle_deg).sin_cos();
        for &scale in &scales {
            // Each cell's place in the second unshifted (the cell it falls in), once for every shift.
            let base: Vec<(isize, isize)> = (0..w * h)
                .map(|n| {
                    let (u, v) = ((n % w) as f32 + 0.5 - c.0, (n / w) as f32 + 0.5 - c.1);
                    let x = c.0 + scale * (cos * u - sin * v);
                    let y = c.1 + scale * (sin * u + cos * v);
                    (x.floor() as isize, y.floor() as isize)
                })
                .collect();
            for j in (-ry..=ry).step_by(step as usize) {
                for i in (-rx..=rx).step_by(step as usize) {
                    let (mut num, mut na, mut nb, mut covered) = (0.0f32, 0.0f32, 0.0f32, 0usize);
                    for (n, &(x, y)) in base.iter().enumerate() {
                        let (x, y) = (x + i as isize, y + j as isize);
                        if x < 0 || y < 0 || x >= wi || y >= hi {
                            continue;
                        }
                        let at = (y * wi + x) as usize;
                        let (rb, ib) = (l.b.0.data.get(at).copied().unwrap_or(0.0), l.b.1.data.get(at).copied().unwrap_or(0.0));
                        let (ra, ia) = (l.a.0.data.get(n).copied().unwrap_or(0.0), l.a.1.data.get(n).copied().unwrap_or(0.0));
                        num += ra * rb + ia * ib;
                        na += ra * ra + ia * ia;
                        nb += rb * rb + ib * ib;
                        covered += 1;
                    }
                    let agreement = if na > 1e-12 && nb > 1e-12 { num / (na * nb).sqrt() } else { 0.0 };
                    let s = if (covered as f32) / total < MIN_OVERLAP { -2.0 } else { agreement };
                    found.push((s, Transform { dx: i as f32 * l.cell2.0, dy: j as f32 * l.cell2.1, angle_deg, scale }));
                }
            }
        }
    }
    found.sort_by(|a, b| b.0.total_cmp(&a.0));
    // The best, then each next one not within two steps of shift, two of turn or scale, of one kept.
    let reach = 2.0 * step as f32;
    let mut kept: Vec<(f32, Transform)> = Vec::new();
    for (s, t) in found {
        let near = |k: &Transform| {
            (k.dx - t.dx).abs() <= reach * l.cell2.0
                && (k.dy - t.dy).abs() <= reach * l.cell2.1
                && (k.angle_deg - t.angle_deg).abs() <= 8.0
                && (k.scale / t.scale).ln().abs() <= 0.25
        };
        if s > -2.0 && !kept.iter().any(|(_, k)| near(k)) {
            kept.push((s, t));
            if kept.len() == KEPT {
                break;
            }
        }
    }
    // None at all: as is.
    if kept.is_empty() {
        kept.push((ranked(l, Transform::default()), Transform::default()));
    }
    Ok(kept)
}

/// Climbs from `t` on this level: each parameter a step either way while that is better, the steps halved when none
/// is, down to a quarter cell, a tenth of a degree and a fifth of a per cent.
fn refine(l: &Level, mut t: Transform, cancel: &AtomicBool) -> Result<(f32, Transform)> {
    let mut best = ranked(l, t);
    // Turns and scales first tried about a cell's worth at the copy's edge: finer on finer copies.
    #[allow(clippy::cast_precision_loss)]
    let reach = (l.a.0.width.max(l.a.0.height) as f32 / 2.0).max(1.0);
    // The shift in cells.
    let (mut shift, mut turn, mut scale) = (1.0f32, (1.0 / reach).to_degrees().clamp(0.1, 2.0), (1.0 / reach).clamp(0.002, 0.03));
    for _ in 0..200 {
        if cancel.load(Ordering::Relaxed) {
            return Err(Error::Unsupported("registration cancelled".to_owned()));
        }
        let mut moved = false;
        let (sx, sy) = (shift * l.cell2.0, shift * l.cell2.1);
        let tries = [
            Transform { dx: t.dx + sx, ..t },
            Transform { dx: t.dx - sx, ..t },
            Transform { dy: t.dy + sy, ..t },
            Transform { dy: t.dy - sy, ..t },
            Transform { angle_deg: t.angle_deg + turn, ..t },
            Transform { angle_deg: t.angle_deg - turn, ..t },
            Transform { scale: t.scale * (1.0 + scale), ..t },
            Transform { scale: t.scale / (1.0 + scale), ..t },
        ];
        for c in tries {
            let s = ranked(l, c);
            if s > best + 1e-6 {
                (best, t, moved) = (s, c, true);
            }
        }
        if !moved {
            if shift <= 0.25 && turn <= 0.1 && scale <= 0.002 {
                break;
            }
            (shift, turn, scale) = ((shift / 2.0).max(0.25), (turn / 2.0).max(0.1), (scale / 2.0).max(0.002));
        }
    }
    Ok((best, t))
}

/// Searches for the registration of `second` over `first` (see the module's notes). Refused for images without
/// temperatures or too small to have edges (under 8 pixels a side). The work is bounded whatever the images' sizes:
/// at most 256 cells a side are searched, and an image larger than [`MAX_WORKING_PIXELS`] is reduced first.
pub fn register(first: &Thermogram, second: &Thermogram, cancel: &AtomicBool) -> Result<Registration> {
    let small = |t: &Thermogram| t.width() < 8 || t.height() < 8;
    if small(first) || small(second) {
        return Err(Error::Unsupported("images under 8 pixels a side have too little to register by".to_owned()));
    }
    let (Some(a), Some(b)) = (Source::new(first), Source::new(second)) else {
        return Err(Error::Unsupported("an image without temperatures can't be registered".to_owned()));
    };
    let sizes = ((first.width(), first.height()), (second.width(), second.height()));
    // Each at most the image's own, each once.
    let longest = first.width().max(first.height());
    let mut sides: Vec<usize> = LEVELS.iter().map(|&w| w.min(longest)).collect();
    sides.dedup();
    let levels: Vec<Level> = sides.into_iter().filter_map(|w| level(&a, &b, sizes.0, sizes.1, w)).collect();
    let (Some(first_level), Some(finest)) = (levels.first(), levels.last()) else {
        return Err(Error::Unsupported("the images are too small to register".to_owned()));
    };
    // The few candidates refined on the two coarsest copies, then only the best on the finer ones.
    let mut candidates = coarse(first_level, cancel)?;
    for (n, l) in levels.iter().enumerate() {
        if n == 2 {
            candidates.sort_by(|a, b| b.0.total_cmp(&a.0));
            candidates.truncate(1);
        }
        candidates = candidates.into_iter().map(|(_, t)| refine(l, t, cancel)).collect::<Result<_>>()?;
    }
    let (_, found) = candidates.into_iter().max_by(|a, b| a.0.total_cmp(&b.0)).unwrap_or((0.0, Transform::default()));
    let (found_score, found_overlap) = self::score(finest, found);
    let (identity_score, identity_overlap) = self::score(finest, Transform::default());
    // Not clearly better than none: none (nothing clearly better was found).
    let (transform, score, overlap) = if found_score >= identity_score + MIN_GAIN {
        (found, found_score, found_overlap)
    } else {
        (Transform::default(), identity_score, identity_overlap)
    };
    let accepted = score >= MIN_SCORE && overlap >= MIN_OVERLAP;
    Ok(Registration { transform, score, identity_score, overlap, accepted })
}

/// The difference of two images through a registration: second minus first at each pixel of the first, kelvin.
#[derive(Debug, Clone, PartialEq)]
pub struct Difference {
    pub width: usize,
    pub height: usize,
    /// Row by row; `NaN` where either has no temperature or the second doesn't reach.
    pub kelvin: Vec<f32>,
    pub stats: Option<DifferenceStats>,
}

/// The difference's statistics over the pixels both measure.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct DifferenceStats {
    pub pixels: usize,
    pub mean: f32,
    /// Standard deviation.
    pub sd: f32,
    pub min: f32,
    pub max: f32,
    pub median: f32,
    /// 5th and 95th percentiles.
    pub p5: f32,
    pub p95: f32,
}

/// The second image's temperature at a place (pixels, centres at `i + 0.5`): bilinear between its four nearest
/// pixels, `None` outside or where one of them that counts (a weight above zero) has none.
pub fn sample(t: &Thermogram, x: f32, y: f32) -> Option<f32> {
    sample_f64(t, f64::from(x), f64::from(y))
}

/// [`sample`] at a place given in `f64`.
#[allow(clippy::cast_possible_truncation)]
pub fn sample_f64(t: &Thermogram, x: f64, y: f64) -> Option<f32> {
    // A place within roundoff of a pixel's centre is on it (mapped centres land a hair off): its neighbours have no
    // weight then, and need no value.
    let snap = |f: f64| if (f - f.round()).abs() < 1e-9 { f.round() } else { f };
    let (fx, fy) = (snap(x - 0.5), snap(y - 0.5));
    #[allow(clippy::cast_precision_loss)]
    let (w, h) = (t.width() as f64, t.height() as f64);
    if !(fx >= 0.0 && fy >= 0.0 && fx <= w - 1.0 && fy <= h - 1.0) {
        return None;
    }
    #[allow(clippy::cast_sign_loss)] // checked non-negative, inside
    let (x0, y0) = (fx.floor() as usize, fy.floor() as usize);
    let (x1, y1) = ((x0 + 1).min(t.width() - 1), (y0 + 1).min(t.height() - 1));
    #[allow(clippy::cast_precision_loss)]
    let (ax, ay) = (fx - x0 as f64, fy - y0 as f64);
    // A neighbour with no weight needs no value.
    let at = |x: usize, y: usize, weight: f64| if weight > 0.0 { t.at(x, y).map(|v| f64::from(v) * weight) } else { Some(0.0) };
    let v = at(x0, y0, (1.0 - ax) * (1.0 - ay))? + at(x1, y0, ax * (1.0 - ay))? + at(x0, y1, (1.0 - ax) * ay)? + at(x1, y1, ax * ay)?;
    let v = v as f32;
    v.is_finite().then_some(v)
}

/// Second minus first at each pixel of the first, through `mapping` (its sizes are the images').
pub fn difference(first: &Thermogram, second: &Thermogram, transform: Transform) -> Difference {
    let m = Mapping { first: (first.width(), first.height()), second: (second.width(), second.height()), transform };
    let (w, h) = (first.width(), first.height());
    let mut kelvin = Vec::with_capacity(w * h);
    for y in 0..h {
        for x in 0..w {
            #[allow(clippy::cast_precision_loss)]
            let (bx, by) = m.forward_f64(x as f64 + 0.5, y as f64 + 0.5);
            let d = first.at(x, y).zip(sample_f64(second, bx, by)).map_or(f32::NAN, |(a, b)| b - a);
            kelvin.push(d);
        }
    }
    let stats = stats(&kelvin);
    Difference { width: w, height: h, kelvin, stats }
}

#[allow(clippy::cast_precision_loss, clippy::cast_possible_truncation, clippy::cast_sign_loss)] // counts
fn stats(values: &[f32]) -> Option<DifferenceStats> {
    let mut v: Vec<f32> = values.iter().copied().filter(|d| d.is_finite()).collect();
    if v.is_empty() {
        return None;
    }
    v.sort_by(f32::total_cmp);
    let n = v.len();
    let mean = (v.iter().map(|&d| f64::from(d)).sum::<f64>() / n as f64) as f32;
    let var = v.iter().map(|&d| (f64::from(d) - f64::from(mean)).powi(2)).sum::<f64>() / n as f64;
    // Interpolated between the two values around rank (n − 1)·q, as the measurements' statistics are.
    let at = |q: f64| {
        let rank = q * (n - 1) as f64;
        let lo = (rank.floor() as usize).min(n - 1);
        let hi = (lo + 1).min(n - 1);
        let (Some(&a), Some(&b)) = (v.get(lo), v.get(hi)) else { return f32::NAN };
        (f64::from(a) + (rank - rank.floor()) * (f64::from(b) - f64::from(a))) as f32
    };
    Some(DifferenceStats {
        pixels: n,
        mean,
        sd: var.sqrt() as f32,
        min: v.first().copied().unwrap_or(f32::NAN),
        max: v.last().copied().unwrap_or(f32::NAN),
        median: at(0.5),
        p5: at(0.05),
        p95: at(0.95),
    })
}

/// The difference's colours: blue where the second is colder, white where they agree, red where it is warmer.
pub fn difference_lut() -> crate::palette::Lut {
    let mut lut = [[0u8; 3]; 256];
    for (i, c) in lut.iter_mut().enumerate() {
        // colorous's red–blue runs red to blue: the other way round, blue (colder) first.
        let g = colorous::RED_BLUE.eval_continuous(1.0 - i as f64 / 255.0);
        *c = [g.r, g.g, g.b];
    }
    lut
}

impl Difference {
    /// A span symmetric about no change that holds most of the difference: the 99th percentile of its size, at least
    /// 0.1 K (kelvin, `-span..=span`).
    pub fn span(&self) -> f32 {
        let mut v: Vec<f32> = self.kelvin.iter().map(|d| d.abs()).filter(|d| d.is_finite()).collect();
        if v.is_empty() {
            return 1.0;
        }
        v.sort_by(f32::total_cmp);
        #[allow(clippy::cast_precision_loss, clippy::cast_possible_truncation, clippy::cast_sign_loss)] // counts
        let at = ((0.99 * (v.len() - 1) as f64).round() as usize).min(v.len() - 1);
        v.get(at).copied().unwrap_or(1.0).max(0.1)
    }

    /// The difference as RGBA on [`difference_lut`] over `-span..=span` kelvin; clear where there is none.
    pub fn rgba(&self, span: f32) -> Vec<u8> {
        let lut = difference_lut();
        let mut out = Vec::with_capacity(self.kelvin.len() * 4);
        for &d in &self.kelvin {
            match crate::palette::color_of(&lut, d, -span, span) {
                Some([r, g, b]) => out.extend_from_slice(&[r, g, b, 255]),
                None => out.extend_from_slice(&crate::palette::NO_DATA),
            }
        }
        out
    }
}
