//! Hand-drawn ellipses and polygons: which pixels they read (docs/measurements.md), and how they are typed and moved.

use planck_thermogram::measure::{self, Measurement, Shape};
use planck_thermogram::{SourceFormat, Thermogram};

/// A `w × h` thermogram whose pixel (x, y) holds `x + 1000·y` °C, so a reading names its pixels.
fn numbered(w: usize, h: usize) -> Thermogram {
    #[allow(clippy::cast_precision_loss)]
    let c: Vec<f32> = (0..w * h).map(|i| (i % w) as f32 + 1000.0 * (i / w) as f32).collect();
    Thermogram::new(w, h, c, SourceFormat::Tiff).unwrap()
}

fn pixels(shape: Shape, t: &Thermogram) -> Vec<(usize, usize)> {
    let mut out = Vec::new();
    Measurement { label: String::new(), shape, parameters: None }.for_each_pixel(t, |x, y| out.push((x, y)));
    out
}

/// The even-odd test written plainly: a ray from the pixel's centre to the right crosses the edges an odd number of
/// times, an edge counting for centres in [its lower end, its upper end).
/// In double precision, as the coordinates are exact in it.
fn inside(points: &[(f32, f32)], cx: f64, cy: f64) -> bool {
    let mut odd = false;
    for i in 0..points.len() {
        let (xa, ya) = (f64::from(points[i].0), f64::from(points[i].1));
        let (xb, yb) = (f64::from(points[(i + 1) % points.len()].0), f64::from(points[(i + 1) % points.len()].1));
        if (ya > cy) != (yb > cy) && cx < xa + (cy - ya) / (yb - ya) * (xb - xa) {
            odd = !odd;
        }
    }
    odd
}

#[test]
fn a_polygon_reads_the_pixels_whose_centre_is_inside() {
    let t = numbered(40, 30);
    let mut seed = 0x9e37_79b9_7f4a_7c15u64;
    let mut next = |lo: f32, hi: f32| {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        #[allow(clippy::cast_precision_loss)]
        let u = (seed >> 40) as f32 / (1u64 << 24) as f32;
        lo + (hi - lo) * u
    };
    // Random polygons, convex or not, crossing themselves, partly off the image, and with corners on pixel centres.
    for case in 0..300 {
        let n = 3 + case % 9;
        let mut points: Vec<(f32, f32)> = (0..n).map(|_| (next(-8.0, 48.0), next(-6.0, 36.0))).collect();
        if case % 4 == 0 {
            for p in &mut points {
                *p = (p.0.floor() + 0.5, p.1.floor() + 0.5);
            }
        }
        let mut want = Vec::new();
        for y in 0..30 {
            for x in 0..40 {
                if inside(&points, x as f64 + 0.5, y as f64 + 0.5) {
                    want.push((x, y));
                }
            }
        }
        assert_eq!(pixels(Shape::Polygon { points: points.clone() }, &t), want, "{points:?}");
    }
}

#[test]
fn polygons_sharing_an_edge_share_no_pixel_and_cover_their_union() {
    let t = numbered(20, 20);
    // A square cut along its diagonal through pixel corners, and along a vertical through pixel centres.
    for (a, b, whole) in [
        (
            vec![(2.0, 2.0), (12.0, 2.0), (12.0, 12.0)],
            vec![(2.0, 2.0), (12.0, 12.0), (2.0, 12.0)],
            vec![(2.0, 2.0), (12.0, 2.0), (12.0, 12.0), (2.0, 12.0)],
        ),
        (
            vec![(2.0, 2.0), (6.5, 2.0), (6.5, 12.0), (2.0, 12.0)],
            vec![(6.5, 2.0), (12.0, 2.0), (12.0, 12.0), (6.5, 12.0)],
            vec![(2.0, 2.0), (12.0, 2.0), (12.0, 12.0), (2.0, 12.0)],
        ),
    ] {
        let (pa, pb) = (pixels(Shape::Polygon { points: a }, &t), pixels(Shape::Polygon { points: b }, &t));
        assert!(pa.iter().all(|p| !pb.contains(p)), "no pixel in both");
        let mut both: Vec<_> = pa.into_iter().chain(pb).collect();
        both.sort_by_key(|&(x, y)| (y, x));
        assert_eq!(both, pixels(Shape::Polygon { points: whole }, &t));
    }
    // An axis-aligned polygon on pixel edges reads what the box with those edges reads.
    let square = pixels(Shape::Polygon { points: vec![(3.0, 4.0), (9.0, 4.0), (9.0, 7.0), (3.0, 7.0)] }, &t);
    assert_eq!(square, pixels(Shape::Area { x: 3.0, y: 4.0, w: 6.0, h: 3.0 }, &t));
    // Its reading: the mean of those pixels.
    let r = Measurement {
        label: String::new(),
        shape: Shape::Polygon { points: vec![(3.0, 4.0), (9.0, 4.0), (9.0, 7.0), (3.0, 7.0)] },
        parameters: None,
    }
    .read(&t)
    .unwrap();
    assert_eq!((r.min, r.max, r.mean), (4003.0, 6008.0, 5005.5));
}

#[test]
fn degenerate_or_broken_polygons_read_nothing() {
    let t = numbered(10, 10);
    for points in [
        vec![(1.0, 1.0), (8.0, 1.0), (4.0, 1.0)],             // no area
        vec![(1.0, 1.0), (f32::NAN, 5.0), (5.0, 5.0)],        // not a number
        vec![(-50.0, -50.0), (-40.0, -50.0), (-45.0, -40.0)], // off the image
        vec![(1e30, 1e30), (-1e30, 1e30), (0.0, -1e30)],      // vast: the whole image
    ] {
        let n = pixels(Shape::Polygon { points: points.clone() }, &t).len();
        assert!(n == 0 || (points[0].0 == 1e30 && n == 100), "{points:?}: {n}");
    }
}

#[test]
fn ellipses_and_polygons_are_typed_and_checked() {
    assert_eq!(measure::parse_ellipse("2,3,10,6"), Ok(Shape::Ellipse { x1: 2.0, y1: 3.0, x2: 12.0, y2: 9.0 }));
    assert!(measure::parse_ellipse("2,3").is_err());
    assert!(measure::parse_ellipse("2,3,0,6").unwrap_err().contains("an ellipse is"));
    assert_eq!(measure::parse_polygon("1,1; 9,1; 5,8"), Ok(Shape::Polygon { points: vec![(1.0, 1.0), (9.0, 1.0), (5.0, 8.0)] }));
    assert!(measure::parse_polygon("1,1;9,1").unwrap_err().contains("three corners"));
    assert!(measure::parse_polygon("1,1;9,1;x,2").is_err());
    let many = vec!["1,1"; measure::MAX_CORNERS + 1].join(";");
    assert!(measure::parse_polygon(&many).unwrap_err().contains("at most"));
    assert!(measure::polygon_shape(vec![(1.0, 1.0), (2.0, f32::INFINITY), (3.0, 3.0)]).is_err());
    assert_eq!(Shape::Polygon { points: vec![(0.0, 0.0); 3] }.prefix(), "Pg");
    // Drawn between two points: the box's pixels, as an ellipse.
    assert_eq!(measure::ellipse_between((7.6, 2.2), (2.1, 5.9), 10, 10), Some(Shape::Ellipse { x1: 2.0, y1: 2.0, x2: 8.0, y2: 6.0 }));
}

#[test]
fn ellipses_and_polygons_move_and_stay_on_the_image() {
    let within = [0.0, 0.0, 20.0, 10.0];
    let tri = Shape::Polygon { points: vec![(1.0, 1.0), (5.0, 1.0), (3.0, 4.0)] };
    assert_eq!(tri.moved_to(10.0, 2.0, within), Shape::Polygon { points: vec![(10.0, 2.0), (14.0, 2.0), (12.0, 5.0)] });
    // Pushed past the right edge: kept just inside it, its shape unchanged.
    let Shape::Polygon { points } = tri.moved_within(18.0, 2.0, within) else { panic!() };
    assert!((points[1].0 - 19.99).abs() < 1e-4 && points[0].0 - points[1].0 == -4.0, "{points:?}");
    // An ellipse moves as its box does: on whole pixels, within the image.
    let e = Shape::Ellipse { x1: 8.0, y1: 6.0, x2: 2.0, y2: 2.0 };
    assert_eq!(e.normalized(), Shape::Ellipse { x1: 2.0, y1: 2.0, x2: 8.0, y2: 6.0 });
    assert_eq!(e.moved_within(17.3, 8.6, within), Shape::Ellipse { x1: 14.0, y1: 6.0, x2: 20.0, y2: 10.0 });
    assert_eq!(e.moved_within(5.4, 1.2, within), Shape::Ellipse { x1: 5.0, y1: 1.0, x2: 11.0, y2: 5.0 });
}

#[test]
fn an_ellipse_reads_the_pixels_whose_centre_is_inside() {
    let t = numbered(30, 20);
    let mut seed = 0x2545_f491_4f6c_dd1du64;
    let mut next = |lo: f32, hi: f32| {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        #[allow(clippy::cast_precision_loss)]
        let u = (seed >> 40) as f32 / (1u64 << 24) as f32;
        lo + (hi - lo) * u
    };
    let mut cases = vec![(0.0, 0.0, 10.0, 10.6), (2.0, 2.0, 9.7, 9.7), (0.2, 0.2, 4.8, 4.8), (1.0, 1.0, 1.9, 1.9), (28.4, 18.3, 31.0, 22.0)];
    cases.extend((0..300).map(|_| (next(-4.0, 34.0), next(-4.0, 24.0), next(-4.0, 34.0), next(-4.0, 24.0))));
    for (x1, y1, x2, y2) in cases {
        let (cx, cy) = ((x1 + x2) / 2.0, (y1 + y2) / 2.0);
        let (rx, ry) = (((x2 - x1) / 2.0f32).abs().max(0.5), ((y2 - y1) / 2.0f32).abs().max(0.5));
        let mut want = Vec::new();
        for y in 0..20 {
            for x in 0..30 {
                let (dx, dy) = ((x as f32 + 0.5 - cx) / rx, (y as f32 + 0.5 - cy) / ry);
                if dx * dx + dy * dy <= 1.0 {
                    want.push((x, y));
                }
            }
        }
        assert_eq!(pixels(Shape::Ellipse { x1, y1, x2, y2 }, &t), want, "{x1},{y1} {x2},{y2}");
    }
}

#[test]
fn a_polygon_with_the_largest_coordinates_still_reads_its_rows() {
    let t = numbered(10, 10);
    let huge = Shape::Polygon { points: vec![(3e38, 0.0), (-3e38, 5.0), (0.0, -3e38)] };
    let rows: std::collections::BTreeSet<usize> = pixels(huge, &t).into_iter().map(|(_, y)| y).collect();
    assert!(!rows.is_empty(), "the rows it covers");
}

#[test]
fn a_shared_edge_is_read_once_whichever_way_the_corners_run() {
    let t = numbered(12, 12);
    let a = vec![(0.0, 0.0), (11.0, 11.0), (11.0, 0.0)];
    let b = vec![(11.0, 11.0), (0.0, 0.0), (0.0, 11.0)];
    let rev = |mut p: Vec<(f32, f32)>| {
        p.reverse();
        p
    };
    let whole = pixels(Shape::Polygon { points: vec![(0.0, 0.0), (11.0, 0.0), (11.0, 11.0), (0.0, 11.0)] }, &t);
    for (pa, pb) in [(a.clone(), b.clone()), (rev(a.clone()), rev(b.clone())), (a.clone(), rev(b.clone())), (rev(a), b)] {
        let (ra, rb) = (pixels(Shape::Polygon { points: pa }, &t), pixels(Shape::Polygon { points: pb }, &t));
        assert!(ra.iter().all(|p| !rb.contains(p)), "no pixel in both");
        let mut both: Vec<_> = ra.into_iter().chain(rb).collect();
        both.sort_by_key(|&(x, y)| (y, x));
        assert_eq!(both, whole);
    }
}

#[test]
fn corners_on_one_line_read_nothing_and_a_backwards_box_reads_as_drawn_forwards() {
    let t = numbered(20, 10);
    for points in [vec![(5.0, 6.0), (10.625, 2.625), (14.375, 0.375)], vec![(2.0, 2.0); 3], vec![(1.0, 1.0), (9.0, 1.0), (4.0, 1.0), (1.0, 1.0)]] {
        assert!(pixels(Shape::Polygon { points: points.clone() }, &t).is_empty(), "{points:?}");
    }
    let forwards = pixels(Shape::Area { x: 2.0, y: 1.0, w: 5.0, h: 3.0 }, &t);
    assert_eq!(pixels(Shape::Area { x: 7.0, y: 4.0, w: -5.0, h: -3.0 }, &t), forwards);
    assert_eq!(forwards.len(), 15);
}

#[test]
fn a_polygon_reads_the_same_whichever_corner_comes_first() {
    let t = numbered(20, 10);
    let mut points = vec![(1e30, 1e30), (0.0, 0.0), (10.0, 0.0), (0.0, 10.0)];
    let first = pixels(Shape::Polygon { points: points.clone() }, &t);
    assert!(!first.is_empty(), "coordinates of very different size are no proof of a line");
    for _ in 0..points.len() {
        points.rotate_left(1);
        assert_eq!(pixels(Shape::Polygon { points: points.clone() }, &t), first, "{points:?}");
        let mut back = points.clone();
        back.reverse();
        assert_eq!(pixels(Shape::Polygon { points: back }, &t), first);
    }
}

#[test]
fn fractional_corners_on_one_line_read_nothing_in_any_order() {
    let t = numbered(64, 64);
    let mut seed = 0xdead_beef_cafe_f00du64;
    let mut next = || {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        #[allow(clippy::cast_precision_loss)]
        let u = (seed >> 40) as f32 / (1u64 << 24) as f32;
        u * 60.0
    };
    let mut cases = vec![
        vec![(34.192093, 34.192093), (1.1558818, 1.1558818), (10.987377, 10.987377)],
        vec![(0.0, 0.0), (10.0, 10.0), (2f32.powi(-29), 2f32.powi(-29))],
    ];
    for k in 0..20_000 {
        let x: [f32; 3] = [next(), next(), next()];
        // y = x or y = x / 2: exactly on one line in f32.
        cases.push(x.iter().map(|&x| if k % 2 == 0 { (x, x) } else { (x, x / 2.0) }).collect());
    }
    for mut points in cases {
        for _ in 0..3 {
            points.rotate_left(1);
            assert!(pixels(Shape::Polygon { points: points.clone() }, &t).is_empty(), "{points:?}");
        }
    }
}

#[test]
fn a_reading_gives_the_median_percentiles_and_spread_of_its_temperatures() {
    // A 4 × 1 box over 10, 20, 30 and 40 °C (given out of order).
    let t = Thermogram::new(4, 1, vec![30.0, 10.0, 40.0, 20.0], SourceFormat::Tiff).unwrap();
    let r = Measurement { label: String::new(), shape: Shape::Area { x: 0.0, y: 0.0, w: 4.0, h: 1.0 }, parameters: None }.read(&t).unwrap();
    assert_eq!((r.min, r.max, r.mean, r.pixels), (10.0, 40.0, 25.0, 4));
    // Linear between ranks: (n − 1)·p = 1.5, 0.15 and 2.85, as PERCENTILE.INC gives.
    assert_eq!(r.median, 25.0);
    assert!((r.p5 - 11.5).abs() < 1e-4 && (r.p95 - 38.5).abs() < 1e-4, "{r:?}");
    // Over all four (n, not n − 1): mean square deviation 125.
    assert_eq!(r.variance, 125.0);
    assert!((r.std_dev - 125f32.sqrt()).abs() < 1e-5);
    // Far from zero, no cancellation: 1000.1 and 1000.3 spread by 0.1.
    let t = Thermogram::new(2, 1, vec![1000.1, 1000.3], SourceFormat::Tiff).unwrap();
    let r = Measurement { label: String::new(), shape: Shape::Area { x: 0.0, y: 0.0, w: 2.0, h: 1.0 }, parameters: None }.read(&t).unwrap();
    assert!((r.std_dev - 0.1).abs() < 1e-3, "{r:?}");
    // One temperature: no spread; its median and percentiles are it.
    let r = Measurement { label: String::new(), shape: Shape::Spot { x: 0.5, y: 0.5 }, parameters: None }.read(&t).unwrap();
    assert_eq!((r.median, r.p5, r.p95, r.std_dev, r.variance), (r.mean, r.mean, r.mean, 0.0, 0.0));
}
