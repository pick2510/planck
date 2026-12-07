//! Regions of pixels found by temperature: the magic wand (the connected pixels near a clicked one's temperature)
//! and hot and cold spots (the connected pixels beyond a threshold). A region becomes a [`Shape::Polygon`] that
//! reads exactly its pixels (`docs/measurements.md`).

use std::collections::HashMap;

use crate::Thermogram;
use crate::measure::{MAX_CORNERS, Shape};

/// A set of pixels of a `width × height` image, row by row.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Mask {
    pub width: usize,
    pub height: usize,
    pub on: Vec<bool>,
}

impl Mask {
    fn get(&self, x: i64, y: i64) -> bool {
        let (Ok(x), Ok(y)) = (usize::try_from(x), usize::try_from(y)) else { return false };
        x < self.width && y < self.height && self.on.get(y * self.width + x).copied().unwrap_or(false)
    }

    /// The pixels in it.
    pub fn count(&self) -> usize {
        self.on.iter().filter(|&&b| b).count()
    }
}

/// The pixels connected to `(x, y)` by sides (not corners) whose temperature lies within `tolerance` kelvin of
/// `(x, y)`'s, ends included. `None` where `(x, y)` has no temperature or lies off the image.
pub fn wand(t: &Thermogram, x: usize, y: usize, tolerance: f32) -> Option<Mask> {
    let seed = t.at(x, y)?;
    let tolerance = tolerance.abs();
    let (lo, hi) = (seed - tolerance, seed + tolerance);
    let (w, h) = (t.width(), t.height());
    let mut seen = vec![false; w * h];
    let pixels = grow(t, &mut seen, x, y, |c| (lo..=hi).contains(&c));
    Some(mask(w, h, &pixels))
}

fn mask(w: usize, h: usize, pixels: &[usize]) -> Mask {
    let mut on = vec![false; w * h];
    for &i in pixels {
        if let Some(b) = on.get_mut(i) {
            *b = true;
        }
    }
    Mask { width: w, height: h, on }
}

/// The pixels (as indices, row by row) connected to `(x, y)` by sides whose temperature passes `keep`, none of
/// them `seen` before; each is marked seen. Empty when `(x, y)` itself doesn't pass or was seen. Each pixel is put on
/// the stack once, so it holds at most the image's pixels.
fn grow(t: &Thermogram, seen: &mut [bool], x: usize, y: usize, keep: impl Fn(f32) -> bool) -> Vec<usize> {
    let w = t.width();
    let passes = |seen: &[bool], x: usize, y: usize| -> bool { !seen.get(y * w + x).copied().unwrap_or(true) && t.at(x, y).is_some_and(&keep) };
    if !passes(seen, x, y) {
        return Vec::new();
    }
    let mut found = Vec::new();
    let mut stack = vec![(x, y)];
    if let Some(b) = seen.get_mut(y * w + x) {
        *b = true;
    }
    while let Some((x, y)) = stack.pop() {
        found.push(y * w + x);
        let mut next = |x: usize, y: usize, seen: &mut [bool]| {
            if passes(seen, x, y) {
                if let Some(b) = seen.get_mut(y * w + x) {
                    *b = true;
                }
                stack.push((x, y));
            }
        };
        if x > 0 {
            next(x - 1, y, seen);
        }
        if x + 1 < w {
            next(x + 1, y, seen);
        }
        if y > 0 {
            next(x, y - 1, seen);
        }
        if y + 1 < t.height() {
            next(x, y + 1, seen);
        }
    }
    found
}

/// Hot (or cold) spots: the regions of pixels connected by sides whose temperature is at least `threshold` (hot) or
/// at most it (cold), with at least `min_pixels` pixels. Hottest (or coldest) first, by their extreme temperature;
/// at most `count`. Each pixel is looked at a few times, however many regions there are.
pub fn spots(t: &Thermogram, hot: bool, threshold: f32, min_pixels: usize, count: usize) -> Vec<Mask> {
    let (w, h) = (t.width(), t.height());
    let beyond = |c: f32| if hot { c >= threshold } else { c <= threshold };
    let mut seen = vec![false; w * h];
    let mut found: Vec<(f32, Vec<usize>)> = Vec::new();
    for y in 0..h {
        for x in 0..w {
            let pixels = grow(t, &mut seen, x, y, beyond);
            if pixels.len() < min_pixels.max(1) {
                continue;
            }
            let extreme = pixels.iter().filter_map(|&i| t.at(i % w, i / w)).reduce(|a, b| if hot { a.max(b) } else { a.min(b) });
            if let Some(e) = extreme {
                found.push((e, pixels));
            }
        }
    }
    found.sort_by(|a, b| if hot { b.0.total_cmp(&a.0) } else { a.0.total_cmp(&b.0) });
    found.into_iter().take(count).map(|(_, p)| mask(w, h, &p)).collect()
}

/// The temperature below which `fraction` (0 to 1) of the image's pixels with a temperature lie (the nearest rank).
/// `None` for an image without temperatures.
pub fn percentile(t: &Thermogram, fraction: f64) -> Option<f32> {
    let mut c: Vec<f32> = t.celsius().iter().copied().filter(|c| c.is_finite()).collect();
    if c.is_empty() {
        return None;
    }
    c.sort_by(f32::total_cmp);
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss, clippy::cast_precision_loss)] // within the list
    let k = ((fraction.clamp(0.0, 1.0) * c.len() as f64).ceil() as usize).clamp(1, c.len()) - 1;
    c.get(k).copied()
}

/// The polygon that reads exactly `mask`'s pixels: the pixel edges between the mask and the rest, as rings (the
/// outline and those of any holes) with only their corners; rings after the first are reached from its first corner
/// and back again along the same line, which the even-odd rule cancels (both ways give the same crossings). `None`
/// for an empty mask, one whose outline would have more than [`MAX_CORNERS`] corners, or one more than 2^24 pixels
/// wide or high (beyond that, `f32` corners would no longer lie exactly on pixel edges).
pub fn outline(mask: &Mask) -> Option<Shape> {
    if mask.width.max(mask.height) > 1 << 24 {
        return None;
    }
    // Each boundary edge, directed so that the mask lies on its left (y grows downwards: on its right as seen on
    // screen); keyed by its start corner.
    let mut from: HashMap<(i64, i64), Vec<(i64, i64)>> = HashMap::new();
    let mut edges = 0usize;
    let (w, h) = (i64::try_from(mask.width).ok()?, i64::try_from(mask.height).ok()?);
    for y in 0..h {
        for x in 0..w {
            if !mask.get(x, y) {
                continue;
            }
            // Clockwise on screen around the pixel, keeping the sides that face out of the mask.
            for (out, a, b) in [
                (!mask.get(x, y - 1), (x, y), (x + 1, y)),
                (!mask.get(x + 1, y), (x + 1, y), (x + 1, y + 1)),
                (!mask.get(x, y + 1), (x + 1, y + 1), (x, y + 1)),
                (!mask.get(x - 1, y), (x, y + 1), (x, y)),
            ] {
                if out {
                    from.entry(a).or_default().push(b);
                    edges += 1;
                }
            }
        }
    }
    if edges == 0 {
        return None;
    }
    // Linked into closed rings (where two rings touch at a corner, either way of going on closes them).
    let mut starts: Vec<(i64, i64)> = from.keys().copied().collect();
    starts.sort_unstable_by_key(|&(x, y)| (y, x));
    let mut rings: Vec<Vec<(i64, i64)>> = Vec::new();
    for s in starts {
        while from.get(&s).is_some_and(|v| !v.is_empty()) {
            let mut ring = vec![s];
            let mut at = s;
            loop {
                let next = from.get_mut(&at).and_then(Vec::pop)?;
                if next == s {
                    break;
                }
                ring.push(next);
                at = next;
            }
            rings.push(corners(&ring));
        }
    }
    // As many as are emitted below: one ring alone, its corners; several, each closed and all but the first with the
    // way back.
    let total: usize = match rings.len() {
        1 => rings.iter().map(Vec::len).sum(),
        n => rings.iter().map(|r| r.len() + 1).sum::<usize>() + n - 1,
    };
    if total > MAX_CORNERS {
        return None;
    }
    let mut points: Vec<(f32, f32)> = Vec::with_capacity(total);
    #[allow(clippy::cast_precision_loss)] // image corners are far below 2^24
    let p = |(x, y): (i64, i64)| (x as f32, y as f32);
    let first = rings.first()?.first().copied()?;
    let several = rings.len() > 1;
    for (k, ring) in rings.iter().enumerate() {
        points.extend(ring.iter().copied().map(p));
        if several {
            // Each ring closed, then back to the first ring's start: from there the next is reached along the same
            // line, a bridge out and back.
            points.push(p(*ring.first()?));
            if k > 0 {
                points.push(p(first));
            }
        }
    }
    debug_assert_eq!(points.len(), total);
    (points.len() >= 3).then_some(Shape::Polygon { points })
}

/// A ring with the corners where it turns only (a straight run of pixel edges is one side).
fn corners(ring: &[(i64, i64)]) -> Vec<(i64, i64)> {
    let n = ring.len();
    let at = |i: usize| ring.get(i % n.max(1)).copied().unwrap_or_default();
    let kept: Vec<(i64, i64)> = (0..n)
        .filter(|&i| {
            let (a, b, c) = (at(i + n - 1), at(i), at(i + 1));
            (b.0 - a.0) * (c.1 - b.1) != (b.1 - a.1) * (c.0 - b.0)
        })
        .map(at)
        .collect();
    if kept.len() >= 3 { kept } else { ring.to_vec() }
}
