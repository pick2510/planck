//! Histograms: every temperature counted once, in the bin whose edges hold it.

use planck_thermogram::histogram::{self, DEFAULT_BINS, Histogram, MAX_BINS};
use planck_thermogram::measure::{Measurement, Shape};
use planck_thermogram::{SourceFormat, Thermogram};

fn rng(mut seed: u64) -> impl FnMut() -> f64 {
    move || {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        #[allow(clippy::cast_precision_loss)]
        let v = (seed >> 11) as f64 / (1u64 << 53) as f64;
        v
    }
}

#[test]
fn every_temperature_lies_in_its_bin_and_is_counted_once() {
    let mut next = rng(7);
    for case in 0..200 {
        let n = 1 + case * 7;
        #[allow(clippy::cast_possible_truncation)]
        let values: Vec<f32> = (0..n).map(|_| (next() * 80.0 - 20.0) as f32).collect();
        let bins = 1 + case % 50;
        let h = Histogram::of(&values, bins).unwrap();
        assert_eq!(h.total(), n);
        assert_eq!(h.lo, values.iter().copied().fold(f32::INFINITY, f32::min));
        assert_eq!(h.hi, values.iter().copied().fold(f32::NEG_INFINITY, f32::max));
        assert_eq!(h.counts.len(), bins);
        // Each bin holds exactly the values between its edges (the last one its upper edge too).
        for i in 0..bins {
            let (a, b) = h.edges(i);
            let last = i + 1 == bins;
            let inside = values.iter().filter(|&&v| v >= a && (v < b || (last && v <= b))).count();
            assert_eq!(inside, h.counts[i], "case {case} bin {i} [{a}, {b})");
        }
        assert_eq!(h.edges(0).0, h.lo);
        assert_eq!(h.edges(bins - 1).1, h.hi);
    }
}

#[test]
fn a_histogram_skips_what_has_no_temperature_and_has_one_bin_for_one_temperature() {
    let h = Histogram::of(&[f32::NAN, 21.5, f32::INFINITY, 21.5, 21.5], DEFAULT_BINS).unwrap();
    assert_eq!((h.lo, h.hi, h.counts.clone()), (21.5, 21.5, vec![3]));
    assert_eq!(h.edges(0), (21.5, 21.5));
    assert_eq!(Histogram::of(&[f32::NAN], DEFAULT_BINS), None);
    assert_eq!(Histogram::of(&[], DEFAULT_BINS), None);
    // A range so narrow that many edges round to the same 32-bit float: each value still in the bin whose edges, as
    // given, hold it.
    for values in [vec![1e6, 1e6 + 0.0625, 1e6 + 0.0625], vec![0.0, 1e-40, 1e-40, 0.0]] {
        let h = Histogram::of(&values, MAX_BINS).unwrap();
        assert_eq!(h.total(), values.len());
        for (i, &c) in h.counts.iter().enumerate() {
            let (a, b) = h.edges(i);
            let last = i + 1 == h.counts.len();
            assert_eq!(values.iter().filter(|&&v| v >= a && (v < b || (last && v <= b))).count(), c, "bin {i}");
        }
    }
    // Bins outside 1 to the most: the nearer end.
    assert_eq!(Histogram::of(&[1.0, 2.0], 0).unwrap().counts.len(), 1);
    assert_eq!(Histogram::of(&[1.0, 2.0], MAX_BINS + 1).unwrap().counts.len(), MAX_BINS);
}

#[test]
fn a_measurements_histogram_counts_what_it_reads() {
    // A gradient with one pixel without a temperature.
    #[allow(clippy::cast_precision_loss)]
    let mut celsius: Vec<f32> = (0..20 * 12).map(|i| 10.0 + (i % 20) as f32 * 0.7 + (i / 20) as f32 * 0.3).collect();
    celsius[3 * 20 + 4] = f32::NAN;
    let t = Thermogram::new(20, 12, celsius, SourceFormat::Tiff).unwrap();
    let shapes = [
        Shape::Area { x: 2.0, y: 2.0, w: 9.0, h: 6.0 },
        Shape::Ellipse { x1: 1.0, y1: 1.0, x2: 15.0, y2: 10.0 },
        Shape::Polygon { points: vec![(1.0, 1.0), (18.0, 2.0), (6.0, 11.0)] },
        Shape::Line { x1: 0.5, y1: 0.5, x2: 19.5, y2: 11.5 },
        Shape::Spot { x: 7.5, y: 5.5 },
    ];
    for shape in shapes {
        let m = Measurement { label: String::new(), shape, parameters: None };
        let (r, h) = (m.read(&t).unwrap(), m.histogram(&t, 16).unwrap());
        assert_eq!((h.total(), h.lo, h.hi), (r.pixels, r.min, r.max), "{:?}", m.shape);
    }
    // The image's: every pixel with a temperature.
    let s = t.stats().unwrap();
    let h = histogram::image(&t, DEFAULT_BINS).unwrap();
    assert_eq!((h.total(), h.lo, h.hi), (s.valid, s.min, s.max));
}
