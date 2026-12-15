//! Registration of two thermograms of the same object (one taken before, one after, say) and the difference of their
//! temperatures pixel by pixel.
//!
//! A place `a` in the first image (pixels, centres at `i + 0.5`) maps to the place in the second
//! `b = c₂ + k·s·R(θ)·(a − c₁) + t`: `c` are the images' middles, `k` the ratio of their widths (so with nothing
//! found, the same fraction across), and the registration is the shift `t` (pixels of the second), the turn `θ` and
//! the scale `s`. [`register`] searches for the one where the images' edges agree best: as the photo alignment does
//! ([`crate::align`]), on the direction of the temperature's gradient without its sign, so a surface warmer before and
//! colder after still lines up. Coarse to fine: first every shift, turn and scale on a small copy, then the best few
//! refined on larger ones, each bounded.
//!
//! [`difference`] reads the second image at each pixel of the first through a registration (bilinear between its
//! four nearest pixels, none where one of them has no temperature) and subtracts: second minus first, kelvin.

use std::sync::atomic::{AtomicBool, Ordering};

use serde::Serialize;

use crate::align::{Integral, Plane, field};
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

/// How the second image lies over the first: shift (pixels of the second), turn (degrees, clockwise on the screen)
/// and scale, about the images' middles.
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

impl Mapping {
    fn parts(&self) -> ((f32, f32), (f32, f32), f32, f32, f32) {
        #[allow(clippy::cast_precision_loss)] // image sizes
        let ((w1, h1), (w2, h2)) = ((self.first.0 as f32, self.first.1 as f32), (self.second.0 as f32, self.second.1 as f32));
        let k = if w1 > 0.0 { w2 / w1 } else { 1.0 };
        let (sin, cos) = self.transform.angle_deg.to_radians().sin_cos();
        let m = k * self.transform.scale;
        ((w1 / 2.0, h1 / 2.0), (w2 / 2.0, h2 / 2.0), m, sin, cos)
    }

    /// The place in the second image of a place in the first.
    pub fn forward(&self, x: f32, y: f32) -> (f32, f32) {
        let (c1, c2, m, sin, cos) = self.parts();
        let (u, v) = (x - c1.0, y - c1.1);
        (c2.0 + m * (cos * u - sin * v) + self.transform.dx, c2.1 + m * (sin * u + cos * v) + self.transform.dy)
    }

    /// The place in the first image of a place in the second.
    pub fn inverse(&self, x: f32, y: f32) -> (f32, f32) {
        let (c1, c2, m, sin, cos) = self.parts();
        let (u, v) = (x - c2.0 - self.transform.dx, y - c2.1 - self.transform.dy);
        let m = if m.abs() > f32::EPSILON { m } else { f32::EPSILON };
        (c1.0 + (cos * u + sin * v) / m, c1.1 + (-sin * u + cos * v) / m)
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

/// One copy searched: the edge direction field of each image, at cells of `cell` pixels of the first (and
/// `cell · k` of the second, so both have the same scale).
struct Level {
    /// Pixels of the second per cell.
    cell2: f32,
    a: (Plane, Plane),
    b: (Plane, Plane),
}

/// Temperatures as a plane: where there is none, the image's mean (so no edge is made there).
fn plane(t: &Thermogram) -> Option<Plane> {
    let mean = t.stats()?.mean;
    Some(Plane { width: t.width(), height: t.height(), data: t.celsius().iter().map(|&c| if c.is_finite() { c } else { mean }).collect() })
}

fn edges(src: &Integral, cell: f32, w: usize, h: usize) -> (Plane, Plane) {
    let p = src.resample(cell, w, h);
    let f = field(&p);
    (Plane { width: w, height: h, data: f.re }, Plane { width: w, height: h, data: f.im })
}

#[allow(clippy::cast_precision_loss, clippy::cast_possible_truncation, clippy::cast_sign_loss)] // sizes, positive
fn level(a: &Integral, b: &Integral, first: (usize, usize), second: (usize, usize), side: usize) -> Option<Level> {
    let k = second.0 as f32 / first.0 as f32;
    let cell = (first.0.max(first.1) as f32 / side as f32).max(1.0);
    let cell2 = cell * k;
    let size = |(w, h): (usize, usize), c: f32| (((w as f32 / c) as usize).max(1), ((h as f32 / c) as usize).max(1));
    let (aw, ah) = size(first, cell);
    let (bw, bh) = size(second, cell2);
    if aw < 4 || ah < 4 || bw < 4 || bh < 4 {
        return None;
    }
    Some(Level { cell2, a: edges(a, cell, aw, ah), b: edges(b, cell2, bw, bh) })
}

/// How well the edges agree under `t` at this level, and the share of the first's cells the second covers.
#[allow(clippy::cast_precision_loss)] // cell counts
fn score(l: &Level, t: Transform) -> (f32, f32) {
    let (aw, ah) = (l.a.0.width, l.a.0.height);
    let (c1, c2) = ((aw as f32 / 2.0, ah as f32 / 2.0), (l.b.0.width as f32 / 2.0, l.b.0.height as f32 / 2.0));
    let (sin, cos) = t.angle_deg.to_radians().sin_cos();
    let (s, tx, ty) = (t.scale, t.dx / l.cell2, t.dy / l.cell2);
    let (mut num, mut na, mut nb, mut covered) = (0.0f64, 0.0f64, 0.0f64, 0usize);
    for j in 0..ah {
        for i in 0..aw {
            let (u, v) = (i as f32 + 0.5 - c1.0, j as f32 + 0.5 - c1.1);
            let (x, y) = (c2.0 + s * (cos * u - sin * v) + tx, c2.1 + s * (sin * u + cos * v) + ty);
            let (Some(rb), Some(ib)) = (l.b.0.sample(x, y), l.b.1.sample(x, y)) else { continue };
            covered += 1;
            let at = j * aw + i;
            let (ra, ia) = (l.a.0.data.get(at).copied().unwrap_or(0.0), l.a.1.data.get(at).copied().unwrap_or(0.0));
            num += f64::from(ra * rb + ia * ib);
            na += f64::from(ra * ra + ia * ia);
            nb += f64::from(rb * rb + ib * ib);
        }
    }
    let overlap = covered as f32 / (aw * ah).max(1) as f32;
    let agreement = if na > 1e-12 && nb > 1e-12 { (num / (na * nb).sqrt()) as f32 } else { 0.0 };
    (agreement, overlap)
}

/// The score the search ranks by: none for too small an overlap.
fn ranked(l: &Level, t: Transform) -> f32 {
    let (s, overlap) = score(l, t);
    if overlap < MIN_OVERLAP { -2.0 } else { s }
}

/// Every shift (a cell apart), turn and scale in range on the coarse copy: the best few, far enough apart.
#[allow(clippy::cast_precision_loss, clippy::cast_possible_truncation)] // small counts
fn coarse(l: &Level, cancel: &AtomicBool) -> Result<Vec<(f32, Transform)>> {
    let (bw, bh) = (l.b.0.width as f32, l.b.0.height as f32);
    let (rx, ry) = ((bw * MAX_SHIFT).round() as i32, (bh * MAX_SHIFT).round() as i32);
    // At most about 25 shifts each way, whatever the copy's shape (refining finds the cells between).
    let step = (rx.max(ry) / 12).max(1);
    let turns = [-12.0, -8.0, -4.0, 0.0, 4.0, 8.0, 12.0];
    let scales = [0.8, 0.89, 1.0, 1.12, 1.25];
    let (aw, ah) = (l.a.0.width, l.a.0.height);
    let (bw_cells, bh_cells) = (l.b.0.width as isize, l.b.0.height as isize);
    let total = (aw * ah).max(1) as f32;
    let mut found: Vec<(f32, Transform)> = Vec::new();
    for &angle_deg in &turns {
        if cancel.load(Ordering::Relaxed) {
            return Err(Error::Unsupported("registration cancelled".to_owned()));
        }
        let (sin, cos) = f32::to_radians(angle_deg).sin_cos();
        for &scale in &scales {
            // Each cell's place in the second unshifted (its nearest cell), once for every shift.
            let base: Vec<(isize, isize)> = (0..aw * ah)
                .map(|n| {
                    let (u, v) = ((n % aw) as f32 + 0.5 - aw as f32 / 2.0, (n / aw) as f32 + 0.5 - ah as f32 / 2.0);
                    let x = bw / 2.0 + scale * (cos * u - sin * v);
                    let y = bh / 2.0 + scale * (sin * u + cos * v);
                    (x.floor() as isize, y.floor() as isize)
                })
                .collect();
            for j in (-ry..=ry).step_by(step as usize) {
                for i in (-rx..=rx).step_by(step as usize) {
                    let (mut num, mut na, mut nb, mut covered) = (0.0f32, 0.0f32, 0.0f32, 0usize);
                    for (n, &(x, y)) in base.iter().enumerate() {
                        let (x, y) = (x + i as isize, y + j as isize);
                        if x < 0 || y < 0 || x >= bw_cells || y >= bh_cells {
                            continue;
                        }
                        let at = (y * bw_cells + x) as usize;
                        let (rb, ib) = (l.b.0.data.get(at).copied().unwrap_or(0.0), l.b.1.data.get(at).copied().unwrap_or(0.0));
                        let (ra, ia) = (l.a.0.data.get(n).copied().unwrap_or(0.0), l.a.1.data.get(n).copied().unwrap_or(0.0));
                        num += ra * rb + ia * ib;
                        na += ra * ra + ia * ia;
                        nb += rb * rb + ib * ib;
                        covered += 1;
                    }
                    let agreement = if na > 1e-12 && nb > 1e-12 { num / (na * nb).sqrt() } else { 0.0 };
                    let s = if (covered as f32) / total < MIN_OVERLAP { -2.0 } else { agreement };
                    found.push((s, Transform { dx: i as f32 * l.cell2, dy: j as f32 * l.cell2, angle_deg, scale }));
                }
            }
        }
    }
    found.sort_by(|a, b| b.0.total_cmp(&a.0));
    // The best, then each next one not within two cells, two steps of turn or scale of one kept.
    let mut kept: Vec<(f32, Transform)> = Vec::new();
    for (s, t) in found {
        let near = |k: &Transform| {
            (k.dx - t.dx).abs() <= 2.0 * step as f32 * l.cell2
                && (k.dy - t.dy).abs() <= 2.0 * step as f32 * l.cell2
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
    let (mut shift, mut turn, mut scale) = (l.cell2, (1.0 / reach).to_degrees().clamp(0.1, 2.0), (1.0 / reach).clamp(0.002, 0.03));
    for _ in 0..200 {
        if cancel.load(Ordering::Relaxed) {
            return Err(Error::Unsupported("registration cancelled".to_owned()));
        }
        let mut moved = false;
        let tries = [
            Transform { dx: t.dx + shift, ..t },
            Transform { dx: t.dx - shift, ..t },
            Transform { dy: t.dy + shift, ..t },
            Transform { dy: t.dy - shift, ..t },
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
            if shift <= l.cell2 / 4.0 && turn <= 0.1 && scale <= 0.002 {
                break;
            }
            (shift, turn, scale) = ((shift / 2.0).max(l.cell2 / 4.0), (turn / 2.0).max(0.1), (scale / 2.0).max(0.002));
        }
    }
    Ok((best, t))
}

/// Searches for the registration of `second` over `first` (see the module's notes). Refused for images without
/// temperatures or too small to have edges (under 8 pixels a side).
pub fn register(first: &Thermogram, second: &Thermogram, cancel: &AtomicBool) -> Result<Registration> {
    let small = |t: &Thermogram| t.width() < 8 || t.height() < 8;
    if small(first) || small(second) {
        return Err(Error::Unsupported("images under 8 pixels a side have too little to register by".to_owned()));
    }
    let (Some(pa), Some(pb)) = (plane(first), plane(second)) else {
        return Err(Error::Unsupported("an image without temperatures can't be registered".to_owned()));
    };
    let (ia, ib) = (Integral::new(&pa), Integral::new(&pb));
    let sizes = ((first.width(), first.height()), (second.width(), second.height()));
    // Each at most the image's own, each once.
    let longest = first.width().max(first.height());
    let mut sides: Vec<usize> = LEVELS.iter().map(|&w| w.min(longest)).collect();
    sides.dedup();
    let levels: Vec<Level> = sides.into_iter().filter_map(|w| level(&ia, &ib, sizes.0, sizes.1, w)).collect();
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
    // Not clearly better than none: none (the images already line up, or nothing better was found).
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
/// pixels, `None` outside or where one of them has none.
pub fn sample(t: &Thermogram, x: f32, y: f32) -> Option<f32> {
    let (fx, fy) = (x - 0.5, y - 0.5);
    #[allow(clippy::cast_precision_loss)]
    let (w, h) = (t.width() as f32, t.height() as f32);
    if !(fx >= 0.0 && fy >= 0.0 && fx <= w - 1.0 && fy <= h - 1.0) {
        return None;
    }
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)] // checked non-negative, inside
    let (x0, y0) = (fx.floor() as usize, fy.floor() as usize);
    let (x1, y1) = ((x0 + 1).min(t.width() - 1), (y0 + 1).min(t.height() - 1));
    #[allow(clippy::cast_precision_loss)]
    let (ax, ay) = (fx - x0 as f32, fy - y0 as f32);
    let (a, b, c, d) = (t.at(x0, y0)?, t.at(x1, y0)?, t.at(x0, y1)?, t.at(x1, y1)?);
    let v = (a * (1.0 - ax) + b * ax) * (1.0 - ay) + (c * (1.0 - ax) + d * ax) * ay;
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
            let (bx, by) = m.forward(x as f32 + 0.5, y as f32 + 0.5);
            let d = first.at(x, y).zip(sample(second, bx, by)).map_or(f32::NAN, |(a, b)| b - a);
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
    let at = |q: f64| v.get(((q * (n - 1) as f64).round() as usize).min(n - 1)).copied().unwrap_or(f32::NAN);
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
    /// A span symmetric about no change that holds most of the difference: the larger of its 1st and 99th
    /// percentiles' sizes, at least 0.1 K (kelvin, `-span..=span`).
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
