//! Histograms of temperatures: how many of a measurement's (or the whole image's) temperatures fall into each of a
//! number of equal bins between the lowest and the highest of them (`docs/measurements.md`).

use serde::Serialize;

use crate::Thermogram;
use crate::measure::Measurement;

/// Bins unless asked otherwise.
pub const DEFAULT_BINS: usize = 32;
/// The most bins a histogram has.
pub const MAX_BINS: usize = 1000;

/// Counts of temperatures in equal bins from `lo` to `hi` (°C, the lowest and the highest temperature counted).
/// Bin `i` holds the temperatures from its lower edge up to, but not including, the next one; the last bin also
/// holds `hi`. Where all temperatures are the same (`lo == hi`), there is one bin.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Histogram {
    pub lo: f32,
    pub hi: f32,
    pub counts: Vec<usize>,
}

impl Histogram {
    /// The histogram of `values` in `bins` bins (1 to [`MAX_BINS`]; outside, the nearer end), leaving out values
    /// that aren't finite; `None` when none is.
    pub fn of(values: &[f32], bins: usize) -> Option<Histogram> {
        let bins = bins.clamp(1, MAX_BINS);
        let (mut lo, mut hi) = (f32::INFINITY, f32::NEG_INFINITY);
        for &v in values.iter().filter(|v| v.is_finite()) {
            lo = lo.min(v);
            hi = hi.max(v);
        }
        if lo > hi {
            return None;
        }
        let bins = if lo == hi { 1 } else { bins };
        let mut h = Histogram { lo, hi, counts: vec![0usize; bins] };
        // Each value into the last bin whose lower edge, as `edges` gives it, it reaches: exactly the bin whose edges
        // hold it, however the edges round (a few looks each, also where rounding makes some edges the same).
        let lower: Vec<f32> = (0..bins).map(|i| h.edges(i).0).collect();
        for &v in values.iter().filter(|v| v.is_finite()) {
            let i = lower.partition_point(|&e| e <= v).saturating_sub(1);
            if let Some(c) = h.counts.get_mut(i) {
                *c += 1;
            }
        }
        Some(h)
    }

    /// Bin `i`'s lower and upper edge, °C.
    pub fn edges(&self, i: usize) -> (f32, f32) {
        #[allow(clippy::cast_precision_loss)] // a few bins
        let n = self.counts.len().max(1) as f64;
        let at = |k: usize| {
            #[allow(clippy::cast_precision_loss, clippy::cast_possible_truncation)]
            let v = (f64::from(self.lo) + (f64::from(self.hi) - f64::from(self.lo)) * k as f64 / n) as f32;
            v
        };
        (at(i), if i + 1 >= self.counts.len() { self.hi } else { at(i + 1) })
    }

    /// The temperatures counted.
    pub fn total(&self) -> usize {
        self.counts.iter().sum()
    }
}

impl Measurement {
    /// The histogram of the temperatures this measurement reads (as [`Measurement::read`] reads them: a line's
    /// samples, a pixel sampled twice counted twice); `None` where it reads none.
    pub fn histogram(&self, t: &Thermogram, bins: usize) -> Option<Histogram> {
        let mut values = Vec::new();
        self.for_each_pixel(t, |x, y| values.extend(t.at(x, y)));
        Histogram::of(&values, bins)
    }
}

/// The histogram of all the image's temperatures; `None` for an image without any.
pub fn image(t: &Thermogram, bins: usize) -> Option<Histogram> {
    Histogram::of(t.celsius(), bins)
}
