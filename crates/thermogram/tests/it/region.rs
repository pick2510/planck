//! The magic wand and hot/cold spots: regions of pixels, and the polygons that read exactly them.

use planck_thermogram::measure::{self, Measurement, Shape};
use planck_thermogram::region::{self, Mask};
use planck_thermogram::{SourceFormat, Thermogram};

fn thermogram(w: usize, h: usize, c: impl Fn(usize, usize) -> f32) -> Thermogram {
    let v: Vec<f32> = (0..w * h).map(|i| c(i % w, i / w)).collect();
    Thermogram::new(w, h, v, SourceFormat::Tiff).unwrap()
}

/// The pixels a shape reads, as a mask.
fn read(shape: Shape, w: usize, h: usize) -> Vec<bool> {
    let t = thermogram(w, h, |_, _| 20.0);
    let mut on = vec![false; w * h];
    Measurement { label: String::new(), shape, parameters: None }.for_each_pixel(&t, |x, y| {
        assert!(!on[y * w + x], "pixel {x},{y} read twice");
        on[y * w + x] = true;
    });
    on
}

fn rng(mut seed: u64) -> impl FnMut() -> f64 {
    move || {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        (seed >> 11) as f64 / (1u64 << 53) as f64
    }
}

#[test]
fn a_traced_outline_reads_exactly_its_pixels() {
    let mut next = rng(0x1234_5678_9abc_def1);
    for case in 0..400 {
        let (w, h) = (1 + case % 17, 1 + (case / 3) % 13);
        // Random masks, sparse to dense: holes, pixels touching only at corners, the image's edges.
        let density = 0.15 + 0.7 * next();
        let mask = Mask { width: w, height: h, on: (0..w * h).map(|_| next() < density).collect() };
        match region::outline(&mask) {
            Some(shape) => assert_eq!(read(shape, w, h), mask.on, "case {case}: {w}×{h}"),
            None => assert_eq!(mask.count(), 0, "case {case}"),
        }
    }
    // A ring with a hole, a checkerboard, a single pixel, the whole image.
    let ring = Mask { width: 5, height: 5, on: (0..25).map(|i| !(i % 5 == 2 && i / 5 == 2)).collect() };
    let checker = Mask { width: 6, height: 4, on: (0..24).map(|i| (i % 6 + i / 6) % 2 == 0).collect() };
    let one = Mask { width: 3, height: 3, on: (0..9).map(|i| i == 4).collect() };
    let all = Mask { width: 4, height: 3, on: vec![true; 12] };
    for m in [ring, checker, one, all] {
        assert_eq!(read(region::outline(&m).unwrap(), m.width, m.height), m.on);
    }
    // Drawn, the outline is the mask's border: as long as its pixel sides facing out, the bridges to holes left out.
    for case in 0..200 {
        let (w, h) = (2 + case % 11, 2 + (case / 2) % 9);
        let density = 0.2 + 0.6 * next();
        let mask = Mask { width: w, height: h, on: (0..w * h).map(|_| next() < density).collect() };
        let Some(Shape::Polygon { points }) = region::outline(&mask) else { continue };
        let on = |x: i64, y: i64| x >= 0 && y >= 0 && (x as usize) < w && (y as usize) < h && mask.on[y as usize * w + x as usize];
        let mut border = 0.0;
        for y in 0..h as i64 {
            for x in 0..w as i64 {
                if on(x, y) {
                    border += [(1, 0), (-1, 0), (0, 1), (0, -1)].iter().filter(|(dx, dy)| !on(x + dx, y + dy)).count() as f32;
                }
            }
        }
        let drawn: f32 = measure::drawn_sides(&points)
            .iter()
            .flat_map(|run| run.windows(2).map(|w| (points[w[0]], points[w[1]])))
            .map(|(a, b)| (a.0 - b.0).abs() + (a.1 - b.1).abs())
            .sum();
        assert_eq!(drawn, border, "case {case}");
    }
    // A side passed more often one way than back: the extra passes stay drawn (A→B twice, B→A once: one A→B shown).
    let (a, b, c) = ((1.0, 1.0), (5.0, 1.0), (1.0, 5.0));
    let runs = measure::drawn_sides(&[a, b, a, b, c]);
    let pts = [a, b, a, b, c];
    let mut drawn: Vec<((f32, f32), (f32, f32))> =
        runs.iter().flat_map(|r| r.windows(2).map(|w| (pts[w[0]], pts[w[1]])).collect::<Vec<_>>()).collect();
    drawn.sort_by(|p, q| p.partial_cmp(q).unwrap());
    assert_eq!(drawn, [(a, b), (c, a), (b, c)], "{runs:?}");
    // Exactly the most corners an outline may have: taken. A 9999×2 mask, its bottom row whole and every other pixel
    // of its top row, has 20 000.
    let (w, h) = (9999, 2);
    let comb = Mask { width: w, height: h, on: (0..w * h).map(|i| i >= w || i % 2 == 0).collect() };
    let Some(Shape::Polygon { points }) = region::outline(&comb) else { panic!("refused") };
    assert_eq!(points.len(), measure::MAX_CORNERS);
    let longer = Mask { width: w + 2, height: h, on: (0..(w + 2) * h).map(|i| i >= w + 2 || i % 2 == 0).collect() };
    assert!(region::outline(&longer).is_none());
    // A polygon drawn by hand is drawn whole, as one closed run.
    assert_eq!(measure::drawn_sides(&[(0.0, 0.0), (4.0, 0.0), (2.0, 3.0)]), [vec![0, 1, 2, 0]]);
    // A plain rectangle is its four corners.
    let rect = Mask { width: 6, height: 5, on: (0..30).map(|i| (1..5).contains(&(i % 6)) && (1..4).contains(&(i / 6))).collect() };
    let Some(Shape::Polygon { points }) = region::outline(&rect) else { panic!() };
    assert_eq!(points.len(), 4, "{points:?}");
}

#[test]
fn the_wand_takes_connected_pixels_within_the_tolerance() {
    // A warm square (30 °C) with a hot pixel in it (40 °C), on a 20 °C background, and a second warm square apart.
    let t = thermogram(12, 8, |x, y| match (x, y) {
        (3, 3) => 40.0,
        (1..=5, 1..=5) => 30.0 + (x as f32) * 0.1,
        (8..=10, 2..=4) => 30.0,
        _ => 20.0,
    });
    let m = region::wand(&t, 2, 2, 1.0).unwrap();
    assert_eq!(m.count(), 24, "the square without its hot pixel, and not the square apart");
    assert!(!m.on[3 * 12 + 3] && m.on[12 + 1] && !m.on[3 * 12 + 9]);
    // Tight: only those within 0.05 K of 30.2 °C (column 2).
    assert_eq!(region::wand(&t, 2, 2, 0.05).unwrap().count(), 5);
    // Wide enough for everything.
    assert_eq!(region::wand(&t, 0, 0, 100.0).unwrap().count(), 96);
    assert!(region::wand(&t, 12, 0, 1.0).is_none());
    // Its outline reads it: the hole of the hot pixel is left out.
    let r = Measurement { label: String::new(), shape: region::outline(&m).unwrap(), parameters: None }.read(&t).unwrap();
    assert!(r.max < 31.0 && r.min >= 30.0, "{r:?}");
}

#[test]
fn spots_are_the_regions_beyond_a_threshold_hottest_first() {
    let t = thermogram(20, 10, |x, y| match (x, y) {
        (2..=3, 2..=3) => 50.0,   // 4 pixels, hottest
        (10..=14, 5..=7) => 45.0, // 15 pixels
        (17, 1) => 60.0,          // one pixel: below the minimum size
        (0..=1, 8..=9) => -5.0,   // cold
        _ => 20.0,
    });
    let hot = region::spots(&t, true, 40.0, 2, 5);
    assert_eq!(hot.iter().map(Mask::count).collect::<Vec<_>>(), [4, 15]);
    assert_eq!(region::spots(&t, true, 40.0, 1, 5).iter().map(Mask::count).collect::<Vec<_>>(), [1, 4, 15]);
    assert_eq!(region::spots(&t, true, 40.0, 1, 2).len(), 2);
    assert_eq!(region::spots(&t, false, 0.0, 1, 5).iter().map(Mask::count).collect::<Vec<_>>(), [4]);
    assert!(region::spots(&t, true, 100.0, 1, 5).is_empty());
    // Percentiles by the nearest rank.
    let ramp = thermogram(10, 10, |x, y| (y * 10 + x) as f32);
    assert_eq!(region::percentile(&ramp, 0.95), Some(94.0));
    assert_eq!(region::percentile(&ramp, 0.05), Some(4.0));
    assert_eq!(region::percentile(&ramp, 0.0), Some(0.0));
    assert_eq!(region::percentile(&ramp, 1.0), Some(99.0));
}

#[test]
fn an_outline_is_traced_only_where_its_corners_are_exact() {
    // One pixel at the far end of a row: at 2^24 pixels its corners are still whole f32 numbers; one more, and the
    // far corner (2^24 + 1) is not, so no outline is given rather than one through other pixels.
    let row = |w: usize| {
        let mut on = vec![false; w];
        on[w - 1] = true;
        Mask { width: w, height: 1, on }
    };
    let fits = region::outline(&row(1 << 24)).expect("traced");
    assert!(matches!(fits, Shape::Polygon { ref points } if points.iter().all(|&(x, _)| x == ((1 << 24) - 1) as f32 || x == (1 << 24) as f32)));
    assert_eq!(region::outline(&row((1 << 24) + 1)), None);
}
