//! Registration of two thermograms of one object, and their difference through it: on scenes drawn here, the second
//! drawn from the first's places through a known registration.

use std::sync::atomic::AtomicBool;

use planck_thermogram::register::{Mapping, Transform, difference, register, sample};
use planck_thermogram::{SourceFormat, Thermogram};

/// Temperature of the scene at a place of the first image (pixels): a gentle slope, warm and cold patches with sharp
/// edges, a line.
fn scene(x: f32, y: f32) -> f32 {
    let mut c = 15.0 + 0.02 * x - 0.01 * y;
    for (cx, cy, r, d) in [(40.0, 30.0, 12.0, 8.0), (110.0, 50.0, 9.0, -6.0), (75.0, 90.0, 15.0, 5.0), (130.0, 100.0, 7.0, 10.0)] {
        if (x - cx).hypot(y - cy) < r {
            c += d;
        }
    }
    if (60.0..64.0).contains(&x) && (10.0..70.0).contains(&y) {
        c += 4.0;
    }
    if (20.0..60.0).contains(&x) && (100.0..106.0).contains(&y) {
        c -= 3.0;
    }
    c
}

#[allow(clippy::cast_precision_loss)]
fn first(w: usize, h: usize) -> Thermogram {
    let c = (0..w * h).map(|i| scene((i % w) as f32 + 0.5, (i / w) as f32 + 0.5)).collect();
    Thermogram::new(w, h, c, SourceFormat::Tiff).unwrap()
}

/// The second image, `size`, lying over a first of `first` through `t`, `offset` kelvin warmer.
#[allow(clippy::cast_precision_loss)]
fn second(first: (usize, usize), size: (usize, usize), t: Transform, offset: f32) -> Thermogram {
    let m = Mapping { first, second: size, transform: t };
    let c = (0..size.0 * size.1)
        .map(|i| {
            let (x, y) = m.inverse((i % size.0) as f32 + 0.5, (i / size.0) as f32 + 0.5);
            scene(x, y) + offset
        })
        .collect();
    Thermogram::new(size.0, size.1, c, SourceFormat::Tiff).unwrap()
}

fn go() -> AtomicBool {
    AtomicBool::new(false)
}

#[test]
fn places_map_there_and_back() {
    let m = Mapping { first: (160, 120), second: (320, 240), transform: Transform { dx: 7.0, dy: -4.0, angle_deg: 9.0, scale: 1.1 } };
    let (x, y) = m.forward(31.0, 77.0);
    let (bx, by) = m.inverse(x, y);
    assert!((bx - 31.0).abs() < 1e-3 && (by - 77.0).abs() < 1e-3);
    // None: the same fraction of each width and height, whatever the sizes and shapes.
    let n = Mapping { transform: Transform::default(), ..m };
    assert_eq!(n.forward(40.0, 30.0), (80.0, 60.0));
    let tall = Mapping { first: (160, 120), second: (100, 300), transform: Transform::default() };
    assert_eq!(tall.forward(40.0, 30.0), (25.0, 75.0));
    // The object moved right and turned clockwise on the screen: a place right of the middle is lower in the second.
    let turned = Mapping { first: (100, 100), second: (100, 100), transform: Transform { dx: 5.0, dy: 0.0, angle_deg: 10.0, scale: 1.0 } };
    let (x, y) = turned.forward(80.0, 50.0);
    assert!(x > 70.0 && y > 50.0, "{x}, {y}");
    let (bx, by) = turned.inverse(x, y);
    assert!((bx - 80.0).abs() < 1e-3 && (by - 50.0).abs() < 1e-3);
}

#[test]
fn a_shift_a_turn_and_a_scale_are_found() {
    let a = first(160, 120);
    for t in [
        Transform { dx: 9.0, dy: -6.0, ..Transform::default() },
        Transform { dx: -5.0, dy: 4.0, angle_deg: 5.0, scale: 1.0 },
        Transform { dx: 3.0, dy: 2.0, angle_deg: -3.0, scale: 1.08 },
    ] {
        let b = second((160, 120), (160, 120), t, 0.0);
        let r = register(&a, &b, &go()).unwrap();
        assert!(r.accepted, "{r:?} for {t:?}");
        let f = r.transform;
        assert!((f.dx - t.dx).abs() < 1.0 && (f.dy - t.dy).abs() < 1.0, "{f:?} for {t:?}");
        assert!((f.angle_deg - t.angle_deg).abs() < 0.5 && (f.scale / t.scale - 1.0).abs() < 0.01, "{f:?} for {t:?}");
        assert!(r.score > r.identity_score);
    }
}

#[test]
fn images_of_other_sizes_register_and_the_difference_is_the_change() {
    let a = first(160, 120);
    // Twice as many pixels, a little turned and moved, 2.5 K warmer.
    let t = Transform { dx: 8.0, dy: -5.0, angle_deg: 2.0, scale: 1.0 };
    let b = second((160, 120), (320, 240), t, 2.5);
    let r = register(&a, &b, &go()).unwrap();
    assert!(r.accepted, "{r:?}");
    let d = difference(&a, &b, r.transform);
    let s = d.stats.unwrap();
    assert!((s.median - 2.5).abs() < 0.05, "{s:?}");
    // Unregistered, the patches' edges disagree.
    let none = difference(&a, &b, Transform::default()).stats.unwrap();
    assert!(none.sd > 4.0 * s.sd.max(0.05), "{none:?} vs {s:?}");
}

#[test]
fn images_of_other_shapes_register() {
    // The second taller for its width (another camera's sensor): moved and slightly turned.
    let a = first(160, 120);
    let t = Transform { dx: 6.0, dy: -8.0, angle_deg: 2.0, scale: 1.0 };
    let b = second((160, 120), (160, 150), t, 0.0);
    let r = register(&a, &b, &go()).unwrap();
    assert!(r.accepted, "{r:?}");
    assert!((r.transform.dx - t.dx).abs() < 1.0 && (r.transform.dy - t.dy).abs() < 1.5 && (r.transform.angle_deg - 2.0).abs() < 0.6, "{r:?}");
}

#[test]
fn a_warmer_surface_still_lines_up() {
    // The same edges, the patches' temperatures turned over: the direction of the edges without their sign agrees.
    let a = first(160, 120);
    let t = Transform { dx: 6.0, dy: 3.0, ..Transform::default() };
    let b = second((160, 120), (160, 120), t, 0.0);
    let flipped = Thermogram::new(160, 120, b.celsius().iter().map(|c| 40.0 - c).collect(), SourceFormat::Tiff).unwrap();
    let r = register(&a, &flipped, &go()).unwrap();
    assert!(r.accepted && (r.transform.dx - 6.0).abs() < 1.0 && (r.transform.dy - 3.0).abs() < 1.0, "{r:?}");
}

#[test]
fn unrelated_or_featureless_images_are_not_taken() {
    let a = first(160, 120);
    let flat = Thermogram::new(160, 120, vec![20.0; 160 * 120], SourceFormat::Tiff).unwrap();
    let r = register(&a, &flat, &go()).unwrap();
    assert!(!r.accepted, "{r:?}");
    // Stripes have nothing in common with the scene.
    #[allow(clippy::cast_precision_loss)]
    let stripes = Thermogram::new(
        160,
        120,
        (0..160 * 120).map(|i| if (i / 160 / 7 + i % 160 / 11) % 2 == 0 { 10.0 } else { 30.0 }).collect(),
        SourceFormat::Tiff,
    )
    .unwrap();
    let r = register(&a, &stripes, &go()).unwrap();
    assert!(!r.accepted, "{r:?}");
}

#[test]
fn hostile_images_are_refused_or_registered_without_panics() {
    let a = first(160, 120);
    let tiny = Thermogram::new(4, 4, vec![1.0; 16], SourceFormat::Tiff).unwrap();
    assert!(register(&a, &tiny, &go()).is_err());
    let nan = Thermogram::new(32, 32, vec![f32::NAN; 1024], SourceFormat::Tiff).unwrap();
    assert!(register(&a, &nan, &go()).is_err());
    // Long and thin, and partly without temperatures: refused or answered, never a panic.
    let mut c: Vec<f32> = (0..400 * 8).map(|i| (i % 400) as f32).collect();
    c[5] = f32::NAN;
    let thin = Thermogram::new(400, 8, c, SourceFormat::Tiff).unwrap();
    let _ = register(&a, &thin, &go());
    let _ = register(&thin, &a, &go());
    // A second of an extreme shape, or far larger: bounded work, an answer or a refusal, never a panic.
    let needle = Thermogram::new(8, 200_000, (0..8 * 200_000).map(|i| (i % 97) as f32).collect(), SourceFormat::Tiff).unwrap();
    let started = std::time::Instant::now();
    let _ = register(&a, &needle, &go());
    let _ = register(&needle, &a, &go());
    let big = Thermogram::new(4000, 3000, vec![20.0; 12_000_000], SourceFormat::Tiff).unwrap();
    assert!(!register(&a, &big, &go()).unwrap().accepted);
    assert!(started.elapsed().as_secs() < 120, "{:?}", started.elapsed());
    // Cancelled: stops.
    assert!(register(&a, &a, &AtomicBool::new(true)).is_err());
    // A registration that can't be used says why.
    assert!(Transform { scale: 0.0, ..Transform::default() }.problem().is_some());
    assert!(Transform { dx: f32::NAN, ..Transform::default() }.problem().is_some());
    assert!(Transform::default().problem().is_none());
}

#[test]
fn the_difference_leaves_out_what_either_doesnt_measure() {
    let a = first(40, 30);
    let mut c = a.celsius().to_vec();
    c[0] = f32::NAN;
    let b = Thermogram::new(40, 30, c.iter().map(|v| v + 1.0).collect(), SourceFormat::Tiff).unwrap();
    // Moved a whole image away: nothing overlaps.
    let gone = difference(&a, &b, Transform { dx: 100.0, ..Transform::default() });
    assert!(gone.stats.is_none() && gone.kelvin.iter().all(|d| d.is_nan()));
    let d = difference(&a, &b, Transform::default());
    let s = d.stats.unwrap();
    assert!(d.kelvin[0].is_nan() && s.pixels == 40 * 30 - 1 && (s.mean - 1.0).abs() < 1e-4 && (s.max - s.min).abs() < 1e-4, "{s:?}");
}

#[test]
fn a_neighbour_without_weight_needs_no_value() {
    // On a pixel's centre only that pixel counts: a neighbour with none leaves it read.
    let t = Thermogram::new(2, 1, vec![20.0, f32::NAN], SourceFormat::Tiff).unwrap();
    assert_eq!(sample(&t, 0.5, 0.5), Some(20.0));
    assert_eq!(sample(&t, 1.0, 0.5), None, "between them both count");
    let a = Thermogram::new(2, 1, vec![20.0, 20.0], SourceFormat::Tiff).unwrap();
    let d = difference(&a, &t, Transform::default());
    assert_eq!(d.kelvin[0], 0.0);
    assert!(d.kelvin[1].is_nan());
}

#[test]
fn the_median_of_an_even_count_lies_between_the_middle_two() {
    let a = Thermogram::new(2, 1, vec![10.0, 10.0], SourceFormat::Tiff).unwrap();
    let b = Thermogram::new(2, 1, vec![10.0, 20.0], SourceFormat::Tiff).unwrap();
    let s = difference(&a, &b, Transform::default()).stats.unwrap();
    assert!((s.median - 5.0).abs() < 1e-5, "{s:?}");
}

#[test]
fn places_stay_on_their_pixel_on_the_widest_images() {
    // 2^24 pixels across: in f32 a centre past 2^23 would round onto its neighbour's edge.
    let w = 1usize << 24;
    let m = Mapping { first: (w, 1), second: (w, 1), transform: Transform::default() };
    for x in [8_388_608usize, 8_388_609, w - 1] {
        #[allow(clippy::cast_precision_loss)]
        let c = x as f64 + 0.5;
        assert_eq!(m.forward_f64(c, 0.5), (c, 0.5));
    }
}

#[test]
fn a_centre_mapped_a_hair_off_is_still_that_pixel() {
    // 14 across onto 58: pixel 3's centre maps to 14.5 less roundoff; pixel 13 beside it has no value.
    let a = Thermogram::new(14, 1, vec![20.0; 14], SourceFormat::Tiff).unwrap();
    let mut c = vec![20.0; 58];
    c[13] = f32::NAN;
    let b = Thermogram::new(58, 1, c, SourceFormat::Tiff).unwrap();
    let d = difference(&a, &b, Transform::default());
    assert_eq!(d.kelvin[3], 0.0, "{:?}", &d.kelvin[..6]);
}

#[test]
fn shapes_are_carried_onto_the_second_image() {
    use planck_thermogram::measure::Shape;
    let moved = Mapping { first: (100, 80), second: (200, 160), transform: Transform { dx: 4.0, dy: -2.0, ..Transform::default() } };
    // Unturned: a box stays a box, an ellipse an ellipse, each point carried (twice the size, then moved).
    assert_eq!(moved.carry(&Shape::Area { x: 10.0, y: 20.0, w: 5.0, h: 6.0 }), Shape::Area { x: 24.0, y: 38.0, w: 10.0, h: 12.0 });
    assert_eq!(moved.carry(&Shape::Spot { x: 50.0, y: 40.0 }), Shape::Spot { x: 104.0, y: 78.0 });
    assert!(matches!(moved.carry(&Shape::Ellipse { x1: 0.0, y1: 0.0, x2: 4.0, y2: 4.0 }), Shape::Ellipse { .. }));
    // Turned: a box becomes its four corners, an ellipse 72 points around; each comes back where it was.
    let turned = Mapping { first: (100, 80), second: (100, 80), transform: Transform { angle_deg: 10.0, ..Transform::default() } };
    let corners = [(10.0, 20.0), (15.0, 20.0), (15.0, 26.0), (10.0, 26.0)];
    let Shape::Polygon { points } = turned.carry(&Shape::Area { x: 10.0, y: 20.0, w: 5.0, h: 6.0 }) else { panic!("a polygon") };
    assert_eq!(points.len(), 4);
    for (&(x, y), &(cx, cy)) in points.iter().zip(&corners) {
        let back = turned.inverse(x, y);
        assert!((back.0 - cx).abs() < 1e-3 && (back.1 - cy).abs() < 1e-3, "{back:?} vs {cx}, {cy}");
    }
    let Shape::Polygon { points } = turned.carry(&Shape::Ellipse { x1: 0.0, y1: 0.0, x2: 4.0, y2: 4.0 }) else { panic!("a polygon") };
    assert_eq!(points.len(), planck_thermogram::register::ELLIPSE_CORNERS);
}
