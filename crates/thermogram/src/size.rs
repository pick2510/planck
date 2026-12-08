//! A measurement's physical size: how long a line is and how large a region is on the object, in metres, from the
//! lens's field of view and the distance to the object (`docs/measurements.md`, Size).
//!
//! The camera is taken as a pinhole looking straight at a flat object, its lens without distortion and its pixels
//! square: one pixel then covers `2·d·tan(fov/2) / width` metres of the object, the same across the image.

use crate::measure::{Shape, path_length};

/// The most a distance may be, metres (exclusive): the bound the analysis puts on the numbers it holds.
pub const MAX_DISTANCE_M: f64 = 1e6;

/// The width on the object, metres, that one pixel of an image `width_px` wide covers with a horizontal field of
/// view of `fov_deg` degrees at `distance_m` metres.
pub fn pixel_size_m(fov_deg: f64, distance_m: f64, width_px: usize) -> Result<f64, String> {
    check_fov(fov_deg)?;
    if !(distance_m.is_finite() && distance_m > 0.0) {
        return Err(format!("a distance of {distance_m} m gives no size: it must be more than 0"));
    }
    check_distance(distance_m)?;
    if width_px == 0 {
        return Err("the image has no width".to_owned());
    }
    #[allow(clippy::cast_precision_loss)] // an image is far narrower than 2⁵² pixels
    let width = width_px as f64;
    Ok(tidy(2.0 * distance_m * (fov_deg.to_radians() / 2.0).tan() / width))
}

/// `v` to 12 significant digits: far finer than any size is known to, and without the trace of binary arithmetic
/// (0.04, not 0.039999999999999994) in what is shown and exported.
pub fn tidy(v: f64) -> f64 {
    if v == 0.0 || !v.is_finite() {
        return v;
    }
    #[allow(clippy::cast_possible_truncation)] // a few hundred at most
    let shift = 11 - v.abs().log10().floor() as i32;
    let scale = 10f64.powi(shift.clamp(-300, 300));
    (v * scale).round() / scale
}

/// A field of view as given, degrees: more than 0 and less than 180.
pub fn check_fov(fov_deg: f64) -> Result<f64, String> {
    if fov_deg.is_finite() && fov_deg > 0.0 && fov_deg < 180.0 {
        Ok(fov_deg)
    } else {
        Err(format!("a field of view is more than 0° and less than 180°, not {fov_deg}°"))
    }
}

/// A distance as given, metres: 0 or more, below [`MAX_DISTANCE_M`].
pub fn check_distance(distance_m: f64) -> Result<f64, String> {
    if distance_m.is_finite() && (0.0..MAX_DISTANCE_M).contains(&distance_m) {
        Ok(distance_m)
    } else {
        Err(format!("a distance is 0 m or more and below {MAX_DISTANCE_M:e} m, not {distance_m} m"))
    }
}

/// A shape's size in thermal pixels, from its geometry (not from which pixels it reads).
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Size {
    /// A spot: the one pixel under it.
    Pixel,
    /// A line's or polyline's length along it, pixels.
    Length(f64),
    /// A region's area, square pixels.
    Area(f64),
}

/// Polygons with more corners than this are sized by the pixels they read, not checked for crossing edges (a check
/// that takes the square of the corners' number); the regions traced from the image, along pixel edges, have exactly
/// that area.
pub const MAX_CHECKED_CORNERS: usize = 500;

impl Size {
    /// The size of `shape` on an image `width × height` pixels.
    pub fn of(shape: &Shape, width: usize, height: usize) -> Size {
        match shape {
            Shape::Spot { .. } => Size::Pixel,
            Shape::Line { .. } | Shape::Polyline { .. } => Size::Length(shape.path().map_or(0.0, |p| f64::from(path_length(&p)))),
            Shape::Area { w, h, .. } => Size::Area(f64::from(w.abs()) * f64::from(h.abs())),
            Shape::Ellipse { x1, y1, x2, y2 } => Size::Area(std::f64::consts::PI / 4.0 * f64::from((x2 - x1).abs()) * f64::from((y2 - y1).abs())),
            Shape::Polygon { points } => {
                // A corner given twice in a row (or the first again at the end) adds no edge: left out, so it is not
                // taken for edges that touch.
                let mut corners: Vec<(f32, f32)> = points.clone();
                corners.dedup();
                while corners.len() > 1 && corners.first() == corners.last() {
                    corners.pop();
                }
                if corners.len() <= MAX_CHECKED_CORNERS && !crosses_itself(&corners) {
                    Size::Area(shoelace(&corners))
                } else {
                    // Even-odd, as its temperatures are read: the pixels whose centre is inside.
                    let mut n = 0usize;
                    crate::measure::polygon_pixels(points, width, height, |_, _| n += 1);
                    #[allow(clippy::cast_precision_loss)] // far fewer than 2⁵² pixels
                    Size::Area(n as f64)
                }
            }
        }
    }

    /// In metres with pixels `pixel_m` metres across: the pixel's width (m), the length (m) or the area (m²).
    pub fn metres(self, pixel_m: f64) -> f64 {
        tidy(match self {
            Size::Pixel => pixel_m,
            Size::Length(px) => px * pixel_m,
            Size::Area(px2) => px2 * pixel_m * pixel_m,
        })
    }

    /// As written in exports: `"pixel"`, `"length"`, `"area"`.
    pub fn id(self) -> &'static str {
        match self {
            Size::Pixel => "pixel",
            Size::Length(_) => "length",
            Size::Area(_) => "area",
        }
    }
}

/// Whether two edges of the closed path through `points` that do not follow one another meet (cross or touch).
fn crosses_itself(points: &[(f32, f32)]) -> bool {
    let p: Vec<(f64, f64)> = points.iter().map(|&(x, y)| (f64::from(x), f64::from(y))).collect();
    let n = p.len();
    let edge = |i: usize| (p.get(i).copied().unwrap_or_default(), p.get((i + 1) % n).copied().unwrap_or_default());
    // Which side of `a`→`b` `c` lies on: -1, 0 on the line, 1 (`signum` alone gives 1 for 0, losing that case).
    let turn = |a: (f64, f64), b: (f64, f64), c: (f64, f64)| {
        let d = (b.0 - a.0) * (c.1 - a.1) - (b.1 - a.1) * (c.0 - a.0);
        if d == 0.0 { 0.0 } else { d.signum() }
    };
    // `c`, on the line through `a` and `b`, lies between them.
    let within =
        |a: (f64, f64), b: (f64, f64), c: (f64, f64)| (a.0.min(b.0)..=a.0.max(b.0)).contains(&c.0) && (a.1.min(b.1)..=a.1.max(b.1)).contains(&c.1);
    let meet = |(a, b): ((f64, f64), (f64, f64)), (c, d): ((f64, f64), (f64, f64))| {
        let (d1, d2, d3, d4) = (turn(c, d, a), turn(c, d, b), turn(a, b, c), turn(a, b, d));
        (d1 * d2 < 0.0 && d3 * d4 < 0.0)
            || (d1 == 0.0 && within(c, d, a))
            || (d2 == 0.0 && within(c, d, b))
            || (d3 == 0.0 && within(a, b, c))
            || (d4 == 0.0 && within(a, b, d))
    };
    (0..n).any(|i| ((i + 2)..n).filter(|&j| !(i == 0 && j == n - 1)).any(|j| meet(edge(i), edge(j))))
}

/// The area inside a closed path through `points` (the last joined to the first), square pixels: the shoelace
/// formula, its sign dropped, so a path drawn either way round has the same area.
fn shoelace(points: &[(f32, f32)]) -> f64 {
    let Some(&(x0, y0)) = points.first().filter(|_| points.len() >= 3) else { return 0.0 };
    // About the first point, so large coordinates lose no precision.
    let (x0, y0) = (f64::from(x0), f64::from(y0));
    let at = |(x, y): (f32, f32)| (f64::from(x) - x0, f64::from(y) - y0);
    let twice: f64 = points
        .iter()
        .zip(points.iter().cycle().skip(1))
        .map(|(&a, &b)| {
            let ((xa, ya), (xb, yb)) = (at(a), at(b));
            xa * yb - xb * ya
        })
        .sum();
    twice.abs() / 2.0
}

/// `v` rounded to three significant digits.
fn three(v: f64) -> f64 {
    if v == 0.0 || !v.is_finite() {
        return v;
    }
    #[allow(clippy::cast_possible_truncation)] // a few hundred at most
    let shift = 2 - v.abs().log10().floor() as i32;
    let scale = 10f64.powi(shift.clamp(-300, 300));
    (v * scale).round() / scale
}

/// A length in metres as read: in mm, cm or m, to three significant digits.
pub fn format_length(m: f64) -> String {
    let m = three(m);
    let (v, unit) = if m.abs() < 0.01 {
        (m * 1e3, "mm")
    } else if m.abs() < 1.0 {
        (m * 1e2, "cm")
    } else {
        (m, "m")
    };
    format!("{} {unit}", significant(v))
}

/// An area in square metres as read: in mm², cm² or m², to three significant digits.
pub fn format_area(m2: f64) -> String {
    let m2 = three(m2);
    let (v, unit) = if m2.abs() < 1e-4 {
        (m2 * 1e6, "mm²")
    } else if m2.abs() < 1.0 {
        (m2 * 1e4, "cm²")
    } else {
        (m2, "m²")
    };
    format!("{} {unit}", significant(v))
}

/// `v`, already rounded to three significant digits, written with as many decimals as that needs.
fn significant(v: f64) -> String {
    if v == 0.0 || !v.is_finite() {
        return format!("{v}");
    }
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)] // a few digits
    let decimals = (2 - three(v).abs().log10().floor() as i32).max(0) as usize;
    format!("{v:.decimals$}")
}
