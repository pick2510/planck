//! Hit testing on the canvas: how far a point is from what is drawn, in screen points.

use eframe::egui::{Pos2, Rect, vec2};

/// Segments an ellipse's outline is measured in.
const OUTLINE_STEPS: usize = 72;

/// Distance from `p` to the segment `a`–`b`.
pub fn segment_distance(p: Pos2, a: Pos2, b: Pos2) -> f32 {
    let ab = b - a;
    let t = ((p - a).dot(ab) / ab.length_sq().max(f32::EPSILON)).clamp(0.0, 1.0);
    (a + ab * t).distance(p)
}

/// Distance from `p` to the outline of the ellipse inscribed in `r` (drawn as short segments).
pub fn ellipse_distance(p: Pos2, r: Rect) -> f32 {
    #[allow(clippy::cast_precision_loss)] // a few dozen steps
    let at = |k: usize| {
        let a = k as f32 / OUTLINE_STEPS as f32 * std::f32::consts::TAU;
        r.center() + vec2(a.cos() * r.width() / 2.0, a.sin() * r.height() / 2.0)
    };
    (0..OUTLINE_STEPS).map(|k| segment_distance(p, at(k), at(k + 1))).fold(f32::INFINITY, f32::min)
}
