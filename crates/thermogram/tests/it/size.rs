//! A measurement's physical size: the pixel's width on the object from the field of view and the distance, and each
//! shape's length or area.

use planck_thermogram::measure::Shape;
use planck_thermogram::size::{Size, check_distance, check_fov, format_area, format_length, pixel_size_m};

fn close(a: f64, b: f64) -> bool {
    (a - b).abs() <= 1e-12 * b.abs().max(1.0)
}

#[test]
fn a_pixel_covers_the_field_of_view_at_the_distance_shared_by_the_width() {
    // 90°: the image is twice the distance wide; 2 m away, 4 m over 100 pixels.
    assert!(close(pixel_size_m(90.0, 2.0, 100).unwrap(), 0.04));
    // Twice as far, twice as large; a narrower lens, smaller.
    assert!(close(pixel_size_m(90.0, 4.0, 100).unwrap(), 0.08));
    assert!(close(pixel_size_m(60.0, 2.0, 100).unwrap(), 2.0 * 2.0 * (30f64).to_radians().tan() / 100.0));
    // No size: a distance of 0, no width, a field of view out of its range.
    assert!(pixel_size_m(90.0, 0.0, 100).unwrap_err().contains("more than 0"));
    assert!(pixel_size_m(90.0, 2.0, 0).is_err());
    for bad in [0.0, -1.0, 180.0, f64::NAN, f64::INFINITY] {
        assert!(check_fov(bad).is_err(), "{bad}");
        assert!(pixel_size_m(bad, 2.0, 100).is_err(), "{bad}");
    }
    assert_eq!(check_fov(24.0), Ok(24.0));
    assert_eq!(check_distance(0.0), Ok(0.0));
    for bad in [-0.1, 1e6, f64::NAN] {
        assert!(check_distance(bad).is_err(), "{bad}");
    }
}

/// The image the shapes lie on.
const W: usize = 2000;
const H: usize = 2000;

#[test]
fn each_shape_has_its_length_or_area_from_its_geometry() {
    // A spot: one pixel. A line 30 across and 40 down: 50 long. A polyline: its segments' lengths.
    assert_eq!(Size::of(&Shape::Spot { x: 1.5, y: 1.5 }, W, H), Size::Pixel);
    assert_eq!(Size::of(&Shape::Line { x1: 0.0, y1: 0.0, x2: 30.0, y2: 40.0 }, W, H), Size::Length(50.0));
    assert_eq!(Size::of(&Shape::Polyline { points: vec![(0.0, 0.0), (3.0, 4.0), (3.0, 10.0)] }, W, H), Size::Length(11.0));
    // A box w × h, an ellipse π/4 of its box, a polygon by the shoelace formula, either way round.
    assert_eq!(Size::of(&Shape::Area { x: 1.0, y: 1.0, w: 10.0, h: 5.0 }, W, H), Size::Area(50.0));
    let Size::Area(e) = Size::of(&Shape::Ellipse { x1: 0.0, y1: 0.0, x2: 10.0, y2: 4.0 }, W, H) else { panic!() };
    assert!(close(e, std::f64::consts::PI * 10.0));
    let square = vec![(1000.0, 1000.0), (1004.0, 1000.0), (1004.0, 1003.0), (1000.0, 1003.0)];
    assert_eq!(Size::of(&Shape::Polygon { points: square.clone() }, W, H), Size::Area(12.0));
    let back: Vec<_> = square.into_iter().rev().collect();
    assert_eq!(Size::of(&Shape::Polygon { points: back }, W, H), Size::Area(12.0));
    // A triangle.
    assert_eq!(Size::of(&Shape::Polygon { points: vec![(0.0, 0.0), (4.0, 0.0), (0.0, 3.0)] }, W, H), Size::Area(6.0));
    // A polygon whose edges cross (a bow tie): its loops would cancel by the shoelace formula; it is sized by the
    // pixels it reads instead (even-odd), two triangles of 100 px² each.
    let bow = Size::of(&Shape::Polygon { points: vec![(10.0, 10.0), (30.0, 30.0), (30.0, 10.0), (10.0, 30.0)] }, W, H);
    let Size::Area(a) = bow else { panic!() };
    assert!((190.0..=210.0).contains(&a), "{a}");
    // Edges that only touch: likewise.
    let touch = vec![(0.0, 0.0), (20.0, 0.0), (10.0, 10.0), (20.0, 20.0), (0.0, 20.0), (10.0, 10.0)];
    let Size::Area(t) = Size::of(&Shape::Polygon { points: touch }, W, H) else { panic!() };
    assert!(t > 0.0, "{t}");
    // Edges that run along one another (two overlapping squares drawn as one path, sharing stretches of their top
    // and bottom edges): the shoelace formula would count the overlap twice (800 px²); the pixels read, even-odd,
    // leave it out (400 px²).
    let overlap =
        vec![(0.0, 0.0), (20.0, 0.0), (20.0, 20.0), (0.0, 20.0), (0.0, 0.0), (10.0, 0.0), (30.0, 0.0), (30.0, 20.0), (10.0, 20.0), (10.0, 0.0)];
    let Size::Area(o) = Size::of(&Shape::Polygon { points: overlap }, W, H) else { panic!() };
    assert!((380.0..=420.0).contains(&o), "{o}");
    // A corner given twice, or the path closed by its first corner again: no edges touch, the area is exact.
    let twice = vec![(0.2, 0.2), (10.7, 0.2), (10.7, 0.2), (0.2, 8.9)];
    let Size::Area(a) = Size::of(&Shape::Polygon { points: twice }, W, H) else { panic!() };
    assert!((a - 45.675).abs() < 1e-3, "{a}");
    let closed = vec![(0.0, 0.0), (10.0, 0.0), (10.0, 10.0), (0.0, 10.0), (0.0, 0.0)];
    assert_eq!(Size::of(&Shape::Polygon { points: closed }, W, H), Size::Area(100.0));
    // In metres: a pixel's width, a length in metres, an area in square metres.
    assert!(close(Size::Pixel.metres(0.04), 0.04));
    assert!(close(Size::Length(50.0).metres(0.04), 2.0));
    assert!(close(Size::Area(50.0).metres(0.04), 0.08));
}

#[test]
fn sizes_read_in_millimetres_centimetres_or_metres() {
    assert_eq!(format_length(0.000_62), "0.620 mm");
    assert_eq!(format_length(0.0074), "7.40 mm");
    assert_eq!(format_length(0.336), "33.6 cm");
    assert_eq!(format_length(2.0), "2.00 m");
    assert_eq!(format_length(1234.5), "1230 m");
    assert_eq!(format_area(0.000_037_1), "37.1 mm²");
    assert_eq!(format_area(0.08), "800 cm²");
    assert_eq!(format_area(12.0), "12.0 m²");
    // Rounded first, then the unit chosen: not "10.00 mm".
    assert_eq!(format_length(0.009_996), "1.00 cm");
    assert_eq!(format_length(9.996), "10.0 m");
}
