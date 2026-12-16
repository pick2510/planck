//! Where the thermal image lies on the visible-light photo, the photo's fine detail ("edges"), and an
//! automatic correction of the stored alignment for parallax.
//!
//! The camera stores the alignment it uses for its own picture-in-picture view (the PiP record): the ratio of
//! the photo's field of view to the thermal one, an offset of the thermal image from the photo's centre and the
//! part of the thermal image shown as an inset. That alignment is right at the camera's calibration distance;
//! for close subjects the two lenses see the scene from slightly different places (parallax) and the photo is
//! shifted. [`fit`] searches for the shift and scale where the edges of the two images agree best.

use std::sync::atomic::{AtomicBool, Ordering};

use serde::Serialize;

use crate::{Error, Result, Thermogram};

/// The camera's stored picture-in-picture alignment (for testo 883 and 881 BMT files, which store none, planck's own
/// for that camera, `testo.rs` and `testo881.rs`).
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct Pip {
    /// Photo field of view divided by thermal field of view.
    pub real_to_ir: f32,
    /// Offset of the thermal image's centre from the photo's centre, in photo pixels.
    pub offset_x: i16,
    pub offset_y: i16,
    /// Part of the thermal image shown as the inset; the end column/row is included. An empty crop (end before
    /// start, as planck's testo 883 and 881 alignments have) shows the whole image.
    pub crop_x1: i16,
    pub crop_x2: i16,
    pub crop_y1: i16,
    pub crop_y2: i16,
}

/// Maps thermal coordinates to photo coordinates: `photo = offset + scale · thermal` (both in pixels, with
/// pixel `i` covering `i..i+1`).
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct Geometry {
    pub scale: f32,
    pub offset_x: f32,
    pub offset_y: f32,
    /// Thermal area shown in the overlay, `x0..x1 × y0..y1` (end excluded).
    pub crop: [f32; 4],
}

impl Geometry {
    /// Geometry from the stored PiP record for a thermal image of `ir` and a photo of `photo` pixels.
    pub fn from_pip(pip: &Pip, ir: (usize, usize), photo: (u32, u32)) -> Option<Geometry> {
        let (iw, ih) = (ir.0 as f32, ir.1 as f32);
        let (pw, ph) = (photo.0 as f32, photo.1 as f32);
        let scale = pw / (iw * pip.real_to_ir);
        if !(scale.is_finite() && scale > 0.0) {
            return None;
        }
        let cx = pw / 2.0 + f32::from(pip.offset_x);
        let cy = ph / 2.0 + f32::from(pip.offset_y);
        let x0 = f32::from(pip.crop_x1).clamp(0.0, iw);
        let y0 = f32::from(pip.crop_y1).clamp(0.0, ih);
        let x1 = (f32::from(pip.crop_x2) + 1.0).clamp(0.0, iw);
        let y1 = (f32::from(pip.crop_y2) + 1.0).clamp(0.0, ih);
        let crop = if x1 > x0 && y1 > y0 { [x0, y0, x1, y1] } else { [0.0, 0.0, iw, ih] };
        Some(Geometry { scale, offset_x: cx - scale * iw / 2.0, offset_y: cy - scale * ih / 2.0, crop })
    }

    /// Geometry for a thermogram from its stored PiP record.
    pub fn stored(t: &Thermogram) -> Option<Geometry> {
        let photo = t.visible.as_ref()?;
        Geometry::from_pip(t.metadata.pip.as_ref()?, (t.width(), t.height()), photo.dimensions())
    }

    pub fn to_photo(&self, x: f32, y: f32) -> (f32, f32) {
        (self.offset_x + self.scale * x, self.offset_y + self.scale * y)
    }

    pub fn to_thermal(&self, x: f32, y: f32) -> (f32, f32) {
        ((x - self.offset_x) / self.scale, (y - self.offset_y) / self.scale)
    }

    /// The same geometry moved by `(dx, dy)` photo pixels.
    pub fn shifted(&self, dx: f32, dy: f32) -> Geometry {
        Geometry { offset_x: self.offset_x + dx, offset_y: self.offset_y + dy, ..*self }
    }
}

/// Grayscale image as `f32`, row-major.
#[derive(Debug, Clone)]
pub struct Plane {
    pub width: usize,
    pub height: usize,
    pub data: Vec<f32>,
}

impl Plane {
    fn get(&self, x: usize, y: usize) -> f32 {
        if x >= self.width || y >= self.height {
            return 0.0;
        }
        self.data.get(y * self.width + x).copied().unwrap_or(0.0)
    }

    /// Bilinear sample with pixel centres at `i + 0.5`; `None` outside.
    pub fn sample(&self, x: f32, y: f32) -> Option<f32> {
        let (fx, fy) = (x - 0.5, y - 0.5);
        if self.width == 0 || self.height == 0 {
            return None;
        }
        if !(fx >= 0.0 && fy >= 0.0 && fx <= (self.width - 1) as f32 && fy <= (self.height - 1) as f32) {
            return None;
        }
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)] // checked non-negative, inside
        let (x0, y0) = (fx.floor() as usize, fy.floor() as usize);
        let (ax, ay) = (fx - x0 as f32, fy - y0 as f32);
        let (x1, y1) = ((x0 + 1).min(self.width - 1), (y0 + 1).min(self.height - 1));
        let top = self.get(x0, y0) * (1.0 - ax) + self.get(x1, y0) * ax;
        let bottom = self.get(x0, y1) * (1.0 - ax) + self.get(x1, y1) * ax;
        Some(top * (1.0 - ay) + bottom * ay)
    }
}

/// Photo luminance (0..1).
pub fn luminance(photo: &image::RgbImage) -> Plane {
    let data = photo.pixels().map(|p| (0.299 * f32::from(p[0]) + 0.587 * f32::from(p[1]) + 0.114 * f32::from(p[2])) / 255.0).collect();
    Plane { width: photo.width() as usize, height: photo.height() as usize, data }
}

/// Fine detail of the photo: luminance minus its local average (a high-pass filter), about -1..1.
pub fn edges(photo: &image::RgbImage) -> Plane {
    let l = luminance(photo);
    let radius = (l.width.max(l.height) / 600).clamp(1, 8);
    let blurred = box_blur(&l, radius);
    let data = l.data.iter().zip(&blurred.data).map(|(a, b)| a - b).collect();
    Plane { width: l.width, height: l.height, data }
}

/// Box blur of radius `r` (separable, edges clamped).
fn box_blur(p: &Plane, r: usize) -> Plane {
    if p.width == 0 || p.height == 0 {
        return p.clone();
    }
    let pass = |src: &[f32], w: usize, h: usize, horizontal: bool| -> Vec<f32> {
        let mut out = vec![0.0; src.len()];
        let (lines, len) = if horizontal { (h, w) } else { (w, h) };
        let idx = |line: usize, i: usize| if horizontal { line * w + i } else { i * w + line };
        for line in 0..lines {
            let mut acc = 0.0f32;
            let at = |i: isize| -> f32 {
                let i = i.clamp(0, len as isize - 1) as usize;
                src.get(idx(line, i)).copied().unwrap_or(0.0)
            };
            let r = r as isize;
            for i in -r..=r {
                acc += at(i);
            }
            let n = (2 * r + 1) as f32;
            for i in 0..len {
                if let Some(o) = out.get_mut(idx(line, i)) {
                    *o = acc / n;
                }
                acc += at(i as isize + r + 1) - at(i as isize - r);
            }
        }
        out
    };
    let h = pass(&p.data, p.width, p.height, true);
    Plane { width: p.width, height: p.height, data: pass(&h, p.width, p.height, false) }
}

/// Largest working grid of the alignment search, in cells (bounds time and memory for odd geometries).
pub const MAX_GRID: usize = 4 * 1024 * 1024;
/// Largest reduced photo the alignment works on, in pixels (about 100 MB with its summed-area table).
pub const MAX_WORKING_PIXELS: u64 = 8 * 1024 * 1024;

/// Most cell comparisons one search level may make (a 480×640 camera needs about 2·10⁸ on the coarse level).
pub const MAX_WORK: u64 = 600_000_000;

/// Result of an alignment fit.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct Fit {
    pub geometry: Geometry,
    /// Edge agreement of the found geometry, -1..1.
    pub score: f32,
    /// Edge agreement of the stored geometry.
    pub stored_score: f32,
}

impl Fit {
    /// Whether the found geometry is clearly better than the stored one (at least 30 % higher score).
    pub fn is_improvement(&self) -> bool {
        self.score > 0.05 && self.score >= self.stored_score.max(0.0) * 1.3
    }
}

/// Edge-direction field: for each cell the gradient's doubled angle `(gx² − gy², 2·gx·gy) / |g|`, so edges
/// that are bright-on-dark in one image and dark-on-bright in the other still agree.
pub(crate) struct Field {
    width: usize,
    height: usize,
    pub(crate) re: Vec<f32>,
    pub(crate) im: Vec<f32>,
}

pub(crate) fn field(p: &Plane) -> Field {
    let (w, h) = (p.width, p.height);
    let mut re = vec![0.0; w * h];
    let mut im = vec![0.0; w * h];
    for y in 1..h.saturating_sub(1) {
        for x in 1..w.saturating_sub(1) {
            let g = |dx: usize, dy: usize| p.get(x + dx - 1, y + dy - 1);
            let gx = (g(2, 0) + 2.0 * g(2, 1) + g(2, 2)) - (g(0, 0) + 2.0 * g(0, 1) + g(0, 2));
            let gy = (g(0, 2) + 2.0 * g(1, 2) + g(2, 2)) - (g(0, 0) + 2.0 * g(1, 0) + g(2, 0));
            let m = (gx * gx + gy * gy).sqrt();
            if m > 1e-9 && m.is_finite() {
                let i = y * w + x;
                if let (Some(r), Some(j)) = (re.get_mut(i), im.get_mut(i)) {
                    *r = (gx * gx - gy * gy) / m;
                    *j = 2.0 * gx * gy / m;
                }
            }
        }
    }
    Field { width: w, height: h, re, im }
}

/// Summed-area table of a plane, for O(1) box averages at any cell size.
pub(crate) struct Integral {
    width: usize,
    height: usize,
    data: Vec<f64>,
}

impl Integral {
    pub(crate) fn new(src: &Plane) -> Integral {
        let (sw, sh) = (src.width, src.height);
        let mut data = vec![0.0f64; (sw + 1) * (sh + 1)];
        for y in 0..sh {
            let mut row = 0.0f64;
            for x in 0..sw {
                row += f64::from(src.get(x, y));
                let above = data.get(y * (sw + 1) + x + 1).copied().unwrap_or(0.0);
                if let Some(v) = data.get_mut((y + 1) * (sw + 1) + x + 1) {
                    *v = above + row;
                }
            }
        }
        Integral { width: sw, height: sh, data }
    }

    fn at(&self, x: usize, y: usize) -> f64 {
        self.data.get(y.min(self.height) * (self.width + 1) + x.min(self.width)).copied().unwrap_or(0.0)
    }

    /// Averages over cells of `cell` pixels (non-integer allowed) starting at the origin.
    pub(crate) fn resample(&self, cell: f32, width: usize, height: usize) -> Plane {
        self.resample_xy(cell, cell, width, height)
    }

    /// Averages over cells `cx` pixels wide and `cy` high (non-integer allowed) starting at the origin.
    pub(crate) fn resample_xy(&self, cx: f32, cy: f32, width: usize, height: usize) -> Plane {
        let mut data = Vec::with_capacity(width * height);
        for j in 0..height {
            for i in 0..width {
                #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)] // non-negative, clamped by `at`
                let (x0, x1, y0, y1) = (
                    (i as f32 * cx) as usize,
                    (((i + 1) as f32 * cx) as usize).max((i as f32 * cx) as usize + 1),
                    (j as f32 * cy) as usize,
                    (((j + 1) as f32 * cy) as usize).max((j as f32 * cy) as usize + 1),
                );
                let (x1, y1) = (x1.min(self.width), y1.min(self.height));
                let area = (x1.saturating_sub(x0) * y1.saturating_sub(y0)) as f64;
                let sum = self.at(x1, y1) - self.at(x0, y1) - self.at(x1, y0) + self.at(x0, y0);
                #[allow(clippy::cast_possible_truncation)]
                data.push(if area > 0.0 { (sum / area) as f32 } else { 0.0 });
            }
        }
        Plane { width, height, data }
    }
}

/// Photo luminance averaged over `k`×`k` blocks, computed without a full-resolution plane.
fn reduced_luminance(photo: &image::RgbImage, k: usize) -> Plane {
    let k = k.max(1);
    let (w, h) = (photo.width() as usize / k, photo.height() as usize / k);
    let mut sums = vec![0.0f32; w * h];
    for (x, y, p) in photo.enumerate_pixels() {
        let (i, j) = (x as usize / k, y as usize / k);
        if i < w
            && j < h
            && let Some(s) = sums.get_mut(j * w + i)
        {
            *s += (0.299 * f32::from(p[0]) + 0.587 * f32::from(p[1]) + 0.114 * f32::from(p[2])) / 255.0;
        }
    }
    let n = (k * k) as f32;
    Plane { width: w, height: h, data: sums.into_iter().map(|s| s / n).collect() }
}

/// Thermal temperatures averaged over `f`×`f` blocks; missing temperatures take the image mean.
fn thermal_plane(t: &Thermogram, f: usize) -> Option<Plane> {
    let mean = t.stats()?.mean;
    let (w, h) = (t.width() / f, t.height() / f);
    if w < 4 || h < 4 {
        return None;
    }
    let mut data = Vec::with_capacity(w * h);
    for j in 0..h {
        for i in 0..w {
            let mut s = 0.0;
            for y in j * f..(j + 1) * f {
                for x in i * f..(i + 1) * f {
                    s += t.at(x, y).unwrap_or(mean);
                }
            }
            data.push(s / (f * f) as f32);
        }
    }
    Some(Plane { width: w, height: h, data })
}

/// Edge agreement of the thermal field placed at cell `(dx, dy)` of the photo field, inside `area`
/// (thermal cells `x0..x1 × y0..y1`).
fn score(t: &Field, p: &Field, dx: isize, dy: isize, area: [usize; 4]) -> f32 {
    let (mut num, mut nt, mut np) = (0.0f64, 0.0f64, 0.0f64);
    for y in area[1]..area[3] {
        let py = y as isize + dy;
        if py < 0 || py as usize >= p.height {
            continue;
        }
        for x in area[0]..area[2] {
            let px = x as isize + dx;
            if px < 0 || px as usize >= p.width {
                continue;
            }
            let ti = y * t.width + x;
            let pi = py as usize * p.width + px as usize;
            let (tr, tim) = (t.re.get(ti).copied().unwrap_or(0.0), t.im.get(ti).copied().unwrap_or(0.0));
            let (pr, pim) = (p.re.get(pi).copied().unwrap_or(0.0), p.im.get(pi).copied().unwrap_or(0.0));
            num += f64::from(tr * pr + tim * pim);
            nt += f64::from(tr * tr + tim * tim);
            np += f64::from(pr * pr + pim * pim);
        }
    }
    let d = (nt * np).sqrt();
    #[allow(clippy::cast_possible_truncation)]
    if d > 1e-12 { (num / d) as f32 } else { 0.0 }
}

/// One level of the search: thermal blocks of `f` pixels, photo cells of `scale · f` photo pixels.
struct Level {
    f: usize,
    thermal: Field,
    area: [usize; 4],
}

fn level(t: &Thermogram, f: usize, crop: [f32; 4]) -> Option<Level> {
    let plane = thermal_plane(t, f)?;
    let ff = f as f32;
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)] // crop is clamped to the image
    let area = [
        ((crop[0] / ff).ceil() as usize).max(1),
        ((crop[1] / ff).ceil() as usize).max(1),
        ((crop[2] / ff).floor() as usize).min(plane.width - 1),
        ((crop[3] / ff).floor() as usize).min(plane.height - 1),
    ];
    if area[2] <= area[0] || area[3] <= area[1] {
        return None;
    }
    Some(Level { f, thermal: field(&plane), area })
}

/// Photo edge field in cells of `cell` (working-resolution) photo pixels.
fn photo_field(lum: &Integral, cell: f32) -> Result<Field> {
    if cell.is_nan() || cell <= 0.0 {
        return Err(Error::Unsupported("invalid alignment scale".to_owned()));
    }
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)] // positive
    let (w, h) = ((lum.width as f32 / cell).floor() as usize, (lum.height as f32 / cell).floor() as usize);
    if w < 4 || h < 4 {
        return Err(Error::Unsupported("photo too small for alignment".to_owned()));
    }
    if w.saturating_mul(h) > MAX_GRID {
        return Err(Error::Unsupported("alignment grid too large (unusual geometry)".to_owned()));
    }
    Ok(field(&lum.resample(cell, w, h)))
}

/// Searches for the geometry where thermal and photo edges agree best, starting from `start` (scale ±10 %,
/// shift ±12 % of the image). Returns `Err` if cancelled or impossible.
///
/// Coarse to fine: the first level averages the thermal image in blocks sized so the search window stays about
/// 15 cells whatever the camera's resolution; each further level halves the block and refines around the best
/// result. Very detailed photos are first reduced to at least four working pixels per thermal pixel.
pub fn fit(t: &Thermogram, start: Geometry, cancel: &AtomicBool) -> Result<Fit> {
    let photo = t.visible.as_ref().ok_or_else(|| Error::Unsupported("no visible photo".to_owned()))?;
    if !(start.scale.is_finite() && start.scale > 0.0) {
        return Err(Error::Unsupported("invalid alignment scale".to_owned()));
    }
    // The reference grid at full thermal resolution must stay bounded.
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let ref_cells = ((photo.width() as f32 / start.scale) * (photo.height() as f32 / start.scale)) as usize;
    if ref_cells > MAX_GRID || t.width().saturating_mul(t.height()) > MAX_GRID {
        return Err(Error::Unsupported("alignment grid too large (unusual geometry)".to_owned()));
    }
    let cancelled = || cancel.load(Ordering::Relaxed);
    let stop = || Error::Unsupported("alignment cancelled".to_owned());

    // Work in a reduced photo: `k` photo pixels per working pixel, normally keeping at least 4 working pixels per
    // thermal pixel (cell edges fall on whole working pixels; coarser reduction measurably costs accuracy). Photos
    // above MAX_WORKING_PIXELS are reduced further, trading a little accuracy for bounded memory.
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)] // positive, small
    let mut k = ((start.scale / 4.0).floor() as usize).clamp(1, 256);
    // Bound the working plane (and its summed-area table, 12 bytes per pixel) for very large photos.
    let photo_px = u64::from(photo.width()).saturating_mul(u64::from(photo.height()));
    while k < 256 && photo_px / (k as u64 * k as u64) > MAX_WORKING_PIXELS {
        k += 1;
    }
    let kf = k as f32;
    let lum = Integral::new(&reduced_luminance(photo, k));
    if cancelled() {
        return Err(stop());
    }
    let to_work = |g: &Geometry| Geometry { scale: g.scale / kf, offset_x: g.offset_x / kf, offset_y: g.offset_y / kf, crop: g.crop };
    let from_work = |g: &Geometry| Geometry { scale: g.scale * kf, offset_x: g.offset_x * kf, offset_y: g.offset_y * kf, crop: g.crop };
    let start_w = to_work(&start);

    let eval = |lv: &Level, g: &Geometry, pf: &Field| -> f32 {
        let cell = g.scale * lv.f as f32;
        #[allow(clippy::cast_possible_truncation)]
        let (dx, dy) = ((g.offset_x / cell).round() as isize, (g.offset_y / cell).round() as isize);
        score(&lv.thermal, pf, dx, dy, lv.area)
    };

    // Levels: (block size, scale steps each side, scale step, shift radius in cells).
    let width = t.width() as f32;
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let coarse = ((width / 120.0).round() as usize).max(4);
    #[allow(clippy::cast_possible_truncation)]
    let coarse_radius = ((width * 0.12) / coarse as f32).ceil() as isize;
    let mut plan: Vec<(usize, i32, f32, isize)> = vec![(coarse, 5, 0.02, coarse_radius)];
    let mut f = coarse;
    let mut step = 0.02f32;
    while f > 1 {
        f = (f / 2).max(1);
        step /= 2.0;
        plan.push((f, 1, step, if f == 1 { 2 } else { 3 }));
    }

    let mut best = start_w;
    for &(f, steps, step, radius) in &plan {
        if cancelled() {
            return Err(stop());
        }
        let Some(lv) = level(t, f, start.crop) else { continue };
        let side = u64::try_from(radius.saturating_mul(2).saturating_add(1)).unwrap_or(u64::MAX);
        let cells = u64::try_from((lv.area[2] - lv.area[0]).saturating_mul(lv.area[3] - lv.area[1])).unwrap_or(u64::MAX);
        let work = side.saturating_mul(side).saturating_mul(cells).saturating_mul(u64::try_from(2 * steps + 1).unwrap_or(1));
        if work > MAX_WORK {
            return Err(Error::Unsupported("alignment search too large for this image".to_owned()));
        }
        let centre = best;
        let mut level_best = f32::MIN;
        for s in -steps..=steps {
            if cancelled() {
                return Err(stop());
            }
            let scale = centre.scale * (1.0 + step * s as f32);
            let cell = scale * f as f32;
            let pf = photo_field(&lum, cell)?;
            #[allow(clippy::cast_possible_truncation)]
            let (cx, cy) = ((centre.offset_x / cell).round() as isize, (centre.offset_y / cell).round() as isize);
            for dy in -radius..=radius {
                if cancelled() {
                    return Err(stop());
                }
                for dx in -radius..=radius {
                    let sc = score(&lv.thermal, &pf, cx + dx, cy + dy, lv.area);
                    if sc > level_best {
                        level_best = sc;
                        best = Geometry { scale, offset_x: (cx + dx) as f32 * cell, offset_y: (cy + dy) as f32 * cell, crop: start.crop };
                    }
                }
            }
        }
    }
    let lv = level(t, 1, start.crop).ok_or_else(|| Error::Unsupported("thermal image too small for alignment".to_owned()))?;
    let stored_score = eval(&lv, &start_w, &photo_field(&lum, start_w.scale)?);
    let score = eval(&lv, &best, &photo_field(&lum, best.scale)?);
    Ok(Fit { geometry: from_work(&best), score, stored_score })
}
