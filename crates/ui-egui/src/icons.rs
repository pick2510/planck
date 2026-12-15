//! planck's icons, drawn in code (no image files) on a 20-unit grid. Each icon is one recognisable object plus
//! one cue for the action: objects (folder, picture, bin, text field, thermometer) are filled in warm greys with a
//! dark outline; the action (export, add, reset, fit) is a cue in planck's orange: an arrow leaving, a "+" badge, a
//! circular arrow. Navigation (arrows, zoom, chevrons, theme) is plain line art in the text colour. Thermal
//! content is drawn as a camera posterises it, flat rainbow bands from cold blue to hot red over fine pixels; hot
//! is red and cold is blue. Three stroke weights only: outline, action and navigation. No gradients or text.
//!
//! The approach (object plus action cue, colour roles, three weights) follows SolidCraft's icon specification
//! (MIT OR Apache-2.0 at the time); no SolidCraft artwork or code is used.

use std::f32::consts::PI;

use eframe::egui::{Color32, Mesh, Painter, Pos2, Rect, Shape, Stroke, StrokeKind, Theme, Vec2, vec2};

/// Every icon planck draws.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Icon {
    Open,
    CloseFile,
    Previous,
    Next,
    StopSearch,
    ViewThermal,
    ViewOverlay,
    ViewVisible,
    Palette,
    Unit,
    RangeFit,
    RangeClimate,
    ZoomFit,
    ZoomIn,
    ZoomOut,
    Zoom100,
    Select,
    Hand,
    Zoom,
    Spot,
    Box,
    Ellipse,
    Polygon,
    Line,
    Polyline,
    Difference,
    Formula,
    Alarm,
    Wand,
    HotSpots,
    ColdSpots,
    Profile,
    Rename,
    Remove,
    Extremes,
    Params,
    ParamsReset,
    Edges,
    Parallax,
    AlignCheck,
    Shift,
    ShiftReset,
    ExportPicture,
    ExportTemperatures,
    Uncertainty,
    ExportUncertainty,
    ExportHumidity,
    ExportFrsi,
    ExportMeasurements,
    Report,
    Compare,
    Register,
    DifferenceMap,
    BlockTitle,
    BlockText,
    BlockNotes,
    BlockColourBar,
    BlockMeasurements,
    BlockDifferences,
    BlockFormulas,
    BlockHistogram,
    BlockParameters,
    BlockProvenance,
    SaveAnalysis,
    ApplyAnalysis,
    RevertAnalysis,
    ThemeLight,
    ThemeDark,
    ThemeSystem,
    Smooth,
    Inspector,
    ToolPane,
    Strip,
    Panorama,
    RibbonCollapse,
    RibbonExpand,
    Keyboard,
    About,
    MapPin,
    Quit,
}

impl Icon {
    /// All icons, for the gallery and the tests.
    pub const ALL: [Icon; 80] = [
        Icon::Open,
        Icon::CloseFile,
        Icon::Previous,
        Icon::Next,
        Icon::StopSearch,
        Icon::ViewThermal,
        Icon::ViewOverlay,
        Icon::ViewVisible,
        Icon::Palette,
        Icon::Unit,
        Icon::RangeFit,
        Icon::RangeClimate,
        Icon::ZoomFit,
        Icon::ZoomIn,
        Icon::ZoomOut,
        Icon::Zoom100,
        Icon::Select,
        Icon::Hand,
        Icon::Zoom,
        Icon::Spot,
        Icon::Box,
        Icon::Ellipse,
        Icon::Polygon,
        Icon::Line,
        Icon::Polyline,
        Icon::Difference,
        Icon::Formula,
        Icon::Alarm,
        Icon::Wand,
        Icon::HotSpots,
        Icon::ColdSpots,
        Icon::Profile,
        Icon::Rename,
        Icon::Remove,
        Icon::Extremes,
        Icon::Params,
        Icon::ParamsReset,
        Icon::Edges,
        Icon::Parallax,
        Icon::AlignCheck,
        Icon::Shift,
        Icon::ShiftReset,
        Icon::ExportPicture,
        Icon::ExportTemperatures,
        Icon::Uncertainty,
        Icon::ExportUncertainty,
        Icon::ExportHumidity,
        Icon::ExportFrsi,
        Icon::ExportMeasurements,
        Icon::Report,
        Icon::Compare,
        Icon::Register,
        Icon::DifferenceMap,
        Icon::BlockTitle,
        Icon::BlockText,
        Icon::BlockNotes,
        Icon::BlockColourBar,
        Icon::BlockMeasurements,
        Icon::BlockDifferences,
        Icon::BlockFormulas,
        Icon::BlockHistogram,
        Icon::BlockParameters,
        Icon::BlockProvenance,
        Icon::SaveAnalysis,
        Icon::ApplyAnalysis,
        Icon::RevertAnalysis,
        Icon::ThemeLight,
        Icon::ThemeDark,
        Icon::ThemeSystem,
        Icon::Smooth,
        Icon::Inspector,
        Icon::ToolPane,
        Icon::Strip,
        Icon::Panorama,
        Icon::RibbonCollapse,
        Icon::RibbonExpand,
        Icon::Keyboard,
        Icon::About,
        Icon::MapPin,
        Icon::Quit,
    ];
}

/// The icons' rainbow palette, `t` from cold (0) to hot (1).
pub fn heat(t: f32) -> Color32 {
    const STOPS: [(f32, [u8; 3]); 7] = [
        (0.0, [0x14, 0x14, 0x78]),
        (0.18, [0x1e, 0x5a, 0xe6]),
        (0.36, [0x14, 0xc0, 0xd2]),
        (0.52, [0x32, 0xcd, 0x46]),
        (0.68, [0xf5, 0xe1, 0x28]),
        (0.84, [0xeb, 0x2d, 0x23]),
        (1.0, [0xff, 0xd7, 0xdc]),
    ];
    let t = t.clamp(0.0, 1.0);
    let mut prev = STOPS[0];
    for s in STOPS {
        if t <= s.0 {
            let span = (s.0 - prev.0).max(f32::EPSILON);
            let f = (t - prev.0) / span;
            let mix = |a: u8, b: u8| {
                #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
                let v = (f32::from(a) + (f32::from(b) - f32::from(a)) * f).round() as u8;
                v
            };
            return Color32::from_rgb(mix(prev.1[0], s.1[0]), mix(prev.1[1], s.1[1]), mix(prev.1[2], s.1[2]));
        }
        prev = s;
    }
    Color32::from_rgb(0xff, 0xd7, 0xdc)
}

/// One heat source at (x, y) in the unit square: spreads `sx`, `sy`, turned by `angle`, adding `amp`. `shape` 2
/// gives elliptical isotherms, higher values squarer ones (a component, a radiator), so contours are not circles.
struct Source {
    x: f32,
    y: f32,
    sx: f32,
    sy: f32,
    angle: f32,
    amp: f32,
    shape: f32,
}

/// A made-up thermal scene over the unit square: a background (`base`, plus `slope` towards the bottom), heat
/// sources, and fine noise of strength `grain` so isotherm edges are ragged as in a real image. Values 0 to 1.
struct Field {
    base: f32,
    slope: f32,
    sources: &'static [Source],
    grain: f32,
    seed: u32,
}

impl Field {
    fn at(&self, u: f32, v: f32) -> f32 {
        let mut t = self.base + self.slope * v;
        for s in self.sources {
            let (dx, dy) = (u - s.x, v - s.y);
            let (c, si) = (s.angle.cos(), s.angle.sin());
            let (a, b) = (((dx * c + dy * si) / s.sx).abs(), ((-dx * si + dy * c) / s.sy).abs());
            let d = (a.powf(s.shape) + b.powf(s.shape)).powf(2.0 / s.shape);
            t += s.amp * (-d / 2.0).exp();
        }
        (t + self.grain * (noise(u * 9.0, v * 9.0, self.seed) - 0.5)).clamp(0.0, 1.0)
    }
}

/// A warm pipe running down the left, and a hot, squarish component right of centre with a hotter core.
const SCENE: Field = Field {
    base: 0.06,
    slope: 0.14,
    sources: &[
        Source { x: 0.16, y: 0.5, sx: 0.07, sy: 3.0, angle: 0.0, amp: 0.42, shape: 2.0 },
        Source { x: 0.62, y: 0.5, sx: 0.2, sy: 0.17, angle: 0.0, amp: 0.7, shape: 5.0 },
        Source { x: 0.6, y: 0.46, sx: 0.07, sy: 0.06, angle: 0.0, amp: 0.3, shape: 3.0 },
    ],
    grain: 0.16,
    seed: 11,
};

/// The posterised palette: five isotherm levels.
const LEVELS: [f32; 5] = [0.1, 0.3, 0.52, 0.7, 0.86];

fn level(t: f32) -> f32 {
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let i = ((t * 5.0).floor().max(0.0) as usize).min(4);
    LEVELS.get(i).copied().unwrap_or(0.5)
}

fn noise(x: f32, y: f32, seed: u32) -> f32 {
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss, clippy::cast_precision_loss)]
    fn lattice(i: i32, j: i32, seed: u32) -> f32 {
        let mut h = i.cast_unsigned().wrapping_mul(374_761_393) ^ j.cast_unsigned().wrapping_mul(668_265_263) ^ seed.wrapping_mul(2_246_822_519);
        h = (h ^ (h >> 13)).wrapping_mul(1_274_126_177);
        (h ^ (h >> 16)) as f32 / u32::MAX as f32
    }
    let (fx, fy) = (x.floor(), y.floor());
    #[allow(clippy::cast_possible_truncation)]
    let (i, j) = (fx as i32, fy as i32);
    let (tx, ty) = (x - fx, y - fy);
    let (sx, sy) = (tx * tx * (3.0 - 2.0 * tx), ty * ty * (3.0 - 2.0 * ty));
    let top = lattice(i, j, seed) + (lattice(i + 1, j, seed) - lattice(i, j, seed)) * sx;
    let bottom = lattice(i, j + 1, seed) + (lattice(i + 1, j + 1, seed) - lattice(i, j + 1, seed)) * sx;
    top + (bottom - top) * sy
}
/// The colour roles of the icons for one theme.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct IconColors {
    /// Line art on the UI background (navigation icons).
    pub line: Color32,
    /// Outlines and details drawn over a filled object.
    pub ink: Color32,
    /// Object faces, lightest to darkest.
    pub passive: [Color32; 3],
    /// The action cue, palest to strongest.
    pub active: [Color32; 3],
    /// Whether heat is drawn in colour; `false` draws it in shades of `line` (disabled).
    pub heat: bool,
}

impl IconColors {
    /// The roles for a theme.
    pub fn of(theme: Theme) -> IconColors {
        let rgb = Color32::from_rgb;
        match theme {
            Theme::Light => IconColors {
                line: rgb(0x3a, 0x33, 0x2c),
                ink: rgb(0x3a, 0x33, 0x2c),
                passive: [rgb(0xee, 0xe9, 0xe3), rgb(0xcf, 0xc7, 0xbd), rgb(0xa3, 0x99, 0x8d)],
                active: [rgb(0xff, 0xd8, 0xb3), rgb(0xf0, 0x86, 0x2e), rgb(0xc2, 0x41, 0x0c)],
                heat: true,
            },
            Theme::Dark => IconColors {
                line: rgb(0xe6, 0xe0, 0xd9),
                ink: rgb(0x1c, 0x19, 0x16),
                passive: [rgb(0xc4, 0xbb, 0xb0), rgb(0x9c, 0x92, 0x86), rgb(0x76, 0x6c, 0x61)],
                active: [rgb(0xf9, 0xbe, 0x86), rgb(0xf0, 0x8a, 0x35), rgb(0xff, 0x9a, 0x3c)],
                heat: true,
            },
        }
    }
    /// The same icon drawn as disabled: everything faded towards the line colour.
    #[must_use]
    pub fn disabled(self) -> IconColors {
        let faded = |a: f32| self.line.gamma_multiply(a);
        IconColors {
            line: faded(0.4),
            ink: faded(0.5),
            passive: [faded(0.1), faded(0.16), faded(0.24)],
            active: [faded(0.15), faded(0.3), faded(0.4)],
            heat: false,
        }
    }
}

/// Stroke weights on the 20-unit grid: object outlines, action cues, navigation line art.
const OUTLINE: f32 = 0.65;
const ACTION: f32 = 1.0;
const NAV: f32 = 1.15;

/// The radius of the corners where segments meet, in grid units.
const CORNER: f32 = 0.6;

/// `pts` with each corner replaced by a short curve of radius about `r` (less where the segments are short).
/// The ends of an open line stay where they are.
fn rounded(pts: &[(f32, f32)], r: f32, closed: bool) -> Vec<(f32, f32)> {
    let n = pts.len();
    if n < 3 {
        return pts.to_vec();
    }
    let mut out = Vec::with_capacity(n * 5);
    for i in 0..n {
        let Some(&p) = pts.get(i) else { continue };
        let interior = closed || (i > 0 && i + 1 < n);
        let (Some(&a), Some(&b)) = (pts.get((i + n - 1) % n), pts.get((i + 1) % n)) else { continue };
        if !interior {
            out.push(p);
            continue;
        }
        let (da, db) = (((a.0 - p.0).powi(2) + (a.1 - p.1).powi(2)).sqrt(), ((b.0 - p.0).powi(2) + (b.1 - p.1).powi(2)).sqrt());
        let d = r.min(da / 2.0).min(db / 2.0);
        if d < 1e-3 {
            out.push(p);
            continue;
        }
        let s = (p.0 + (a.0 - p.0) / da * d, p.1 + (a.1 - p.1) / da * d);
        let e = (p.0 + (b.0 - p.0) / db * d, p.1 + (b.1 - p.1) / db * d);
        // A quadratic curve from s to e with the corner as its control point.
        for k in 0..=4 {
            #[allow(clippy::cast_precision_loss)]
            let t = k as f32 / 4.0;
            let (u, v, w) = ((1.0 - t) * (1.0 - t), 2.0 * (1.0 - t) * t, t * t);
            out.push((u * s.0 + v * p.0 + w * e.0, u * s.1 + v * p.1 + w * e.1));
        }
    }
    out
}

/// Maps the 20-unit grid onto a rectangle.
struct Grid {
    painter: Painter,
    origin: Pos2,
    unit: f32,
    c: IconColors,
}

impl Grid {
    fn p(&self, x: f32, y: f32) -> Pos2 {
        self.origin + vec2(x, y) * self.unit
    }
    fn pts(&self, pts: &[(f32, f32)]) -> Vec<Pos2> {
        pts.iter().map(|&(x, y)| self.p(x, y)).collect()
    }
    fn heat(&self, t: f32) -> Color32 {
        if self.c.heat { heat(t) } else { self.c.line.gamma_multiply(0.15 + 0.35 * t.clamp(0.0, 1.0)) }
    }
    fn hot(&self) -> Color32 {
        self.heat(0.86)
    }
    fn cold(&self) -> Color32 {
        self.heat(0.16)
    }
    fn stroke(&self, width: f32, color: Color32) -> Stroke {
        Stroke::new((width * self.unit).max(1.0), color)
    }
    /// An open line, its corners slightly rounded.
    fn line(&self, pts: &[(f32, f32)], width: f32, color: Color32) {
        let pts = rounded(pts, CORNER, false);
        self.painter.add(Shape::line(self.pts(&pts), self.stroke(width, color)));
    }
    /// A closed line, its corners slightly rounded.
    fn outline(&self, pts: &[(f32, f32)], width: f32, color: Color32) {
        let pts = rounded(pts, CORNER, true);
        self.painter.add(Shape::closed_line(self.pts(&pts), self.stroke(width, color)));
    }
    fn nav(&self, pts: &[(f32, f32)]) {
        self.line(pts, NAV, self.c.line);
    }
    fn action(&self, pts: &[(f32, f32)]) {
        self.line(pts, ACTION, self.c.active[2]);
    }
    /// A convex object face: filled, outlined.
    fn face(&self, pts: &[(f32, f32)], fill: Color32) {
        let pts = rounded(pts, CORNER, true);
        self.painter.add(Shape::convex_polygon(self.pts(&pts), fill, self.stroke(OUTLINE, self.c.ink)));
    }
    /// A filled convex shape without outline (arrowheads, hills), its corners a little rounded.
    fn fill(&self, pts: &[(f32, f32)], fill: Color32) {
        let pts = rounded(pts, CORNER / 2.0, true);
        self.painter.add(Shape::convex_polygon(self.pts(&pts), fill, Stroke::NONE));
    }
    /// A rounded box object: filled, outlined.
    fn block(&self, x0: f32, y0: f32, x1: f32, y1: f32, round: f32, fill: Color32) {
        let r = Rect::from_min_max(self.p(x0, y0), self.p(x1, y1));
        self.painter.rect(r, round * self.unit, fill, self.stroke(OUTLINE, self.c.ink), StrokeKind::Middle);
    }
    fn solid(&self, x0: f32, y0: f32, x1: f32, y1: f32, round: f32, fill: Color32) {
        let r = Rect::from_min_max(self.p(x0, y0), self.p(x1, y1));
        self.painter.rect_filled(r, round * self.unit, fill);
    }
    #[allow(clippy::too_many_arguments)] // a rectangle's corners, rounding and stroke
    fn frame(&self, x0: f32, y0: f32, x1: f32, y1: f32, round: f32, width: f32, color: Color32) {
        let r = Rect::from_min_max(self.p(x0, y0), self.p(x1, y1));
        self.painter.rect_stroke(r, round * self.unit, self.stroke(width, color), StrokeKind::Middle);
    }
    fn disc(&self, x: f32, y: f32, r: f32, fill: Color32, outline: bool) {
        let s = if outline { self.stroke(OUTLINE, self.c.ink) } else { Stroke::NONE };
        self.painter.circle(self.p(x, y), r * self.unit, fill, s);
    }
    fn ring(&self, x: f32, y: f32, r: f32, width: f32, color: Color32) {
        self.painter.circle_stroke(self.p(x, y), r * self.unit, self.stroke(width, color));
    }
    fn arc_points(x: f32, y: f32, r: f32, a0: f32, a1: f32) -> Vec<(f32, f32)> {
        (0..=24)
            .map(|i| {
                #[allow(clippy::cast_precision_loss)]
                let a = a0 + (a1 - a0) * i as f32 / 24.0;
                (x + r * a.cos(), y + r * a.sin())
            })
            .collect()
    }
    /// A filled arrowhead at `tip` pointing along (dx, dy), `size` long.
    fn head(&self, tip: (f32, f32), dx: f32, dy: f32, size: f32, color: Color32) {
        let len = (dx * dx + dy * dy).sqrt().max(f32::EPSILON);
        let (ux, uy) = (dx / len, dy / len);
        let (bx, by) = (tip.0 - ux * size, tip.1 - uy * size);
        let (nx, ny) = (-uy * size * 0.6, ux * size * 0.6);
        self.fill(&[tip, (bx + nx, by + ny), (bx - nx, by - ny)], color);
    }
    /// A straight action arrow from `a` to `b`.
    fn arrow(&self, a: (f32, f32), b: (f32, f32)) {
        let (dx, dy) = (b.0 - a.0, b.1 - a.1);
        let len = (dx * dx + dy * dy).sqrt().max(f32::EPSILON);
        let shaft_end = (b.0 - dx / len * 2.0, b.1 - dy / len * 2.0);
        self.action(&[a, shaft_end]);
        self.head(b, dx, dy, 2.6, self.c.active[2]);
    }
    /// A circular arrow turning back (reset) around (x, y).
    fn reset(&self, x: f32, y: f32, r: f32) {
        // Anticlockwise from lower left, round the bottom and right, ending at the top pointing left.
        let (a0, a1) = (PI * 0.85, -PI * 0.55);
        self.action(&Self::arc_points(x, y, r, a0, a1 + 0.35));
        let tip = (x + r * a1.cos(), y + r * a1.sin());
        self.head(tip, a1.sin(), -a1.cos(), 2.6, self.c.active[2]);
    }
    /// A round badge bottom right, in the strongest action colour, holding a glyph in the palest face colour.
    fn badge(&self) -> (f32, f32) {
        self.disc(15.3, 15.3, 4.3, self.c.active[2], false);
        (15.3, 15.3)
    }
    fn badge_plus(&self) {
        let (x, y) = self.badge();
        let w = self.c.passive[0];
        self.line(&[(x - 2.2, y), (x + 2.2, y)], ACTION, w);
        self.line(&[(x, y - 2.2), (x, y + 2.2)], ACTION, w);
    }
    fn badge_check(&self) {
        let (x, y) = self.badge();
        self.line(&[(x - 2.2, y + 0.1), (x - 0.6, y + 1.7), (x + 2.3, y - 1.4)], ACTION, self.c.passive[0]);
    }
    /// A thermal image: the scene posterised into isotherm bands over pixels of `cell` units.
    fn thermal(&self, x0: f32, y0: f32, x1: f32, y1: f32, cell: f32) {
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        let (nx, ny) = (((x1 - x0) / cell).round().max(1.0) as u32, ((y1 - y0) / cell).round().max(1.0) as u32);
        let mut mesh = Mesh::default();
        for j in 0..ny {
            for i in 0..nx {
                #[allow(clippy::cast_precision_loss)]
                let (u0, v0, u1, v1) = (i as f32 / nx as f32, j as f32 / ny as f32, (i + 1) as f32 / nx as f32, (j + 1) as f32 / ny as f32);
                let r = Rect::from_min_max(self.p(x0 + (x1 - x0) * u0, y0 + (y1 - y0) * v0), self.p(x0 + (x1 - x0) * u1, y0 + (y1 - y0) * v1));
                mesh.add_colored_rect(r, self.heat(level(SCENE.at((u0 + u1) / 2.0, (v0 + v1) / 2.0))));
            }
        }
        self.painter.add(Shape::mesh(mesh));
    }
    /// A thermal picture: the thermal image in an outlined frame.
    fn thermal_picture(&self, x0: f32, y0: f32, x1: f32, y1: f32) {
        self.thermal(x0, y0, x1, y1, 0.75);
        self.frame(x0, y0, x1, y1, 0.8, OUTLINE, self.c.ink);
    }
    /// A photo: a pale face with two grey hills and a sun.
    fn photo(&self, x0: f32, y0: f32, x1: f32, y1: f32) {
        self.block(x0, y0, x1, y1, 1.0, self.c.passive[0]);
        let (w, h) = (x1 - x0, y1 - y0);
        let at = |u: f32, v: f32| (x0 + w * u, y0 + h * v);
        self.fill(&[at(0.06, 0.94), at(0.38, 0.45), at(0.7, 0.94)], self.c.passive[2]);
        self.fill(&[at(0.45, 0.94), at(0.68, 0.62), at(0.94, 0.94)], self.c.passive[1]);
        self.disc(at(0.75, 0.27).0, at(0.75, 0.27).1, h * 0.1, self.c.passive[2], false);
        self.frame(x0, y0, x1, y1, 1.0, OUTLINE, self.c.ink);
    }
    /// Flat palette bands, bottom (cold) to top (hot), or left to right.
    fn bands(&self, x0: f32, y0: f32, x1: f32, y1: f32, vertical: bool) {
        for (k, &t) in LEVELS.iter().enumerate() {
            #[allow(clippy::cast_precision_loss)]
            let (f0, f1) = (k as f32 / 5.0, (k + 1) as f32 / 5.0);
            if vertical {
                self.solid(x0, y1 - (y1 - y0) * f1, x1, y1 - (y1 - y0) * f0, 0.0, self.heat(t));
            } else {
                self.solid(x0 + (x1 - x0) * f0, y0, x0 + (x1 - x0) * f1, y1, 0.0, self.heat(t));
            }
        }
    }
    /// The part of the disc (`c1`, `r1`) outside the disc (`c2`, `r2`), filled: a strip between the outer arc and
    /// the inner one, both running from one tip to the other.
    fn crescent(&self, c1: (f32, f32), r1: f32, c2: (f32, f32), r2: f32, color: Color32) {
        let (dx, dy) = (c2.0 - c1.0, c2.1 - c1.1);
        let d = (dx * dx + dy * dy).sqrt();
        if d <= f32::EPSILON || d >= r1 + r2 || d <= (r1 - r2).abs() {
            self.disc(c1.0, c1.1, r1, color, false);
            return;
        }
        let a = (r1 * r1 - r2 * r2 + d * d) / (2.0 * d);
        let h = (r1 * r1 - a * a).max(0.0).sqrt();
        let (ux, uy) = (dx / d, dy / d);
        let m = (c1.0 + a * ux, c1.1 + a * uy);
        let tips = [(m.0 - h * uy, m.1 + h * ux), (m.0 + h * uy, m.1 - h * ux)];
        let angle = |c: (f32, f32), p: (f32, f32)| (p.1 - c.1).atan2(p.0 - c.0);
        // The sweep from `from` to `to` that passes through `via`.
        let sweep = |from: f32, to: f32, via: f32| {
            let wrap = |x: f32| x.rem_euclid(2.0 * PI);
            let ccw = wrap(to - from);
            if wrap(via - from) < ccw { ccw } else { ccw - 2.0 * PI }
        };
        let [t0, t1] = tips;
        let (o0, i0) = (angle(c1, t0), angle(c2, t0));
        // Both arcs pass the side facing away from the second disc's centre.
        let away = (-dy).atan2(-dx);
        let so = sweep(o0, angle(c1, t1), away);
        let si = sweep(i0, angle(c2, t1), away);
        let n = 28u32;
        let mut mesh = Mesh::default();
        for k in 0..=n {
            #[allow(clippy::cast_precision_loss)]
            let f = k as f32 / n as f32;
            let (ao, ai) = (o0 + so * f, i0 + si * f);
            mesh.colored_vertex(self.p(c1.0 + r1 * ao.cos(), c1.1 + r1 * ao.sin()), color);
            mesh.colored_vertex(self.p(c2.0 + r2 * ai.cos(), c2.1 + r2 * ai.sin()), color);
        }
        for k in 0..n {
            let a = 2 * k;
            mesh.add_triangle(a, a + 1, a + 3);
            mesh.add_triangle(a, a + 3, a + 2);
        }
        // The outline in the same colour, a hairline, so the edge is anti-aliased like the other shapes
        let outer = mesh.vertices.iter().step_by(2).map(|v| v.pos);
        let inner: Vec<Pos2> = mesh.vertices.iter().skip(1).step_by(2).map(|v| v.pos).collect();
        let edge: Vec<Pos2> = outer.chain(inner.into_iter().rev()).collect();
        self.painter.add(Shape::mesh(mesh));
        // (Not for a translucent colour, which would show darker where the two overlap.)
        if color.a() == 255 {
            self.painter.add(Shape::closed_line(edge, Stroke::new(1.0, color)));
        }
    }
    /// A filled object of any simple outline (not only convex), outlined once around: filled by its triangles
    /// (cut off corner by corner), so no seams show inside it.
    fn silhouette(&self, pts: &[(f32, f32)], fill: Color32) {
        let mut mesh = Mesh::default();
        for &(x, y) in pts {
            mesh.colored_vertex(self.p(x, y), fill);
        }
        for t in triangles(pts) {
            let [a, b, c] = t;
            mesh.add_triangle(a, b, c);
        }
        self.painter.add(Shape::mesh(mesh));
        self.outline(pts, OUTLINE * 1.4, self.c.ink);
    }
    /// A magnifier in navigation line art.
    fn magnifier(&self) {
        self.ring(8.5, 8.5, 5.8, NAV, self.c.line);
        self.nav(&[(12.8, 12.8), (17.5, 17.5)]);
    }
    /// A page with its corner folded.
    fn page(&self, x0: f32, y0: f32, x1: f32, y1: f32) {
        let f = 3.5;
        self.face(&[(x0, y0), (x1 - f, y0), (x1, y0 + f), (x1, y1), (x0, y1)], self.c.passive[0]);
        self.face(&[(x1 - f, y0), (x1, y0 + f), (x1 - f, y0 + f)], self.c.passive[1]);
    }
}

/// The triangles of a simple polygon (either direction), by cutting off one corner at a time that holds no other
/// corner (ear clipping): indices into `pts`.
fn triangles(pts: &[(f32, f32)]) -> Vec<[u32; 3]> {
    let cross = |o: (f32, f32), a: (f32, f32), b: (f32, f32)| (a.0 - o.0) * (b.1 - o.1) - (a.1 - o.1) * (b.0 - o.0);
    let at = |k: u32| pts.get(k as usize).copied().unwrap_or_default();
    // Twice the signed area: which way round the corners go.
    let area: f32 = pts.iter().zip(pts.iter().cycle().skip(1)).map(|(&a, &b)| cross((0.0, 0.0), a, b)).sum();
    let turn = area.signum();
    #[allow(clippy::cast_possible_truncation)] // an icon's few corners
    let mut left: Vec<u32> = (0..pts.len() as u32).collect();
    let mut out = Vec::new();
    // The corner at `i` with its neighbours, round the ring left.
    let corner = |left: &[u32], i: usize| {
        let n = left.len();
        let k = |j: usize| left.get(j % n).copied().unwrap_or_default();
        [k(i + n - 1), k(i), k(i + 1)]
    };
    while left.len() > 3 {
        let ear = (0..left.len()).find(|&i| {
            let [a, b, c] = corner(&left, i);
            let (pa, pb, pc) = (at(a), at(b), at(c));
            if cross(pa, pb, pc) * turn <= 0.0 {
                return false;
            }
            let inside = |p: (f32, f32)| cross(pa, pb, p) * turn > 0.0 && cross(pb, pc, p) * turn > 0.0 && cross(pc, pa, p) * turn > 0.0;
            !left.iter().any(|&k| k != a && k != b && k != c && inside(at(k)))
        });
        // A degenerate outline (no ear left): what is left is fanned, rather than looping.
        let i = ear.unwrap_or(0);
        out.push(corner(&left, i));
        left.remove(i);
    }
    if let [a, b, c] = left[..] {
        out.push([a, b, c]);
    }
    out
}

/// Draws `icon` into `rect` (the grid is the largest square centred in it) in the colour roles `c`.
#[allow(clippy::too_many_lines)]
pub fn paint(painter: &Painter, rect: Rect, icon: Icon, c: IconColors) {
    let side = rect.width().min(rect.height());
    let unit = side / 20.0;
    let origin = rect.center() - Vec2::splat(side / 2.0);
    let g = Grid { painter: painter.clone(), origin, unit, c };
    let [p1, p2, _p3] = c.passive;
    let [a1, a2, a3] = c.active;
    match icon {
        Icon::Open => {
            // An open folder.
            g.face(&[(2.0, 3.5), (7.5, 3.5), (9.0, 5.3), (2.0, 5.3)], p2);
            g.block(2.0, 5.3, 16.5, 16.0, 0.6, p2);
            g.face(&[(2.0, 16.0), (4.8, 8.5), (18.5, 8.5), (16.0, 16.0)], p1);
        }
        Icon::CloseFile => {
            // The thermal picture, and a badge with an × on it.
            g.thermal_picture(1.5, 2.5, 15.5, 14.0);
            let (x, y) = g.badge();
            let w = c.passive[0];
            g.line(&[(x - 1.8, y - 1.8), (x + 1.8, y + 1.8)], ACTION, w);
            g.line(&[(x - 1.8, y + 1.8), (x + 1.8, y - 1.8)], ACTION, w);
        }
        Icon::Previous => {
            g.nav(&[(16.5, 10.0), (4.5, 10.0)]);
            g.nav(&[(9.5, 5.0), (4.5, 10.0), (9.5, 15.0)]);
        }
        Icon::Next => {
            g.nav(&[(3.5, 10.0), (15.5, 10.0)]);
            g.nav(&[(10.5, 5.0), (15.5, 10.0), (10.5, 15.0)]);
        }
        Icon::StopSearch => {
            g.magnifier();
            g.solid(12.0, 12.0, 18.5, 18.5, 1.2, a3);
        }
        Icon::ViewThermal => g.thermal_picture(2.0, 3.5, 18.0, 16.5),
        Icon::ViewOverlay => {
            // The photo with the thermal image placed in it.
            g.photo(1.5, 2.5, 18.5, 17.5);
            g.thermal_picture(5.0, 5.5, 13.5, 12.5);
        }
        Icon::ViewVisible => g.photo(2.0, 3.5, 18.0, 16.5),
        Icon::Palette => {
            // A painter's palette with heat-coloured paint.
            g.disc(10.0, 10.0, 8.0, p1, true);
            g.disc(13.0, 13.8, 1.9, p2, true);
            for (x, y, t) in [(5.5, 11.5, 0.1), (5.6, 7.0, 0.3), (9.5, 4.8, 0.52), (13.8, 6.2, 0.7), (14.8, 9.9, 0.86)] {
                g.disc(x, y, 1.6, g.heat(t), false);
            }
        }
        Icon::Unit => {
            // A thermometer with two scales.
            g.block(7.3, 1.5, 12.7, 13.0, 2.7, p1);
            g.disc(10.0, 15.2, 3.4, g.hot(), true);
            g.solid(9.0, 5.5, 11.0, 13.5, 0.0, g.hot());
            for y in [4.0, 7.0, 10.0] {
                g.line(&[(4.5, y), (6.5, y)], OUTLINE * 1.3, c.line);
            }
            for y in [5.5, 9.5] {
                g.line(&[(13.5, y), (15.5, y)], OUTLINE * 1.3, c.line);
            }
        }
        Icon::RangeFit => {
            // The colour bar, its ends brought in to the image's temperatures.
            g.bands(3.0, 5.5, 9.5, 14.5, true);
            g.frame(3.0, 5.5, 9.5, 14.5, 0.6, OUTLINE, c.ink);
            g.arrow((14.5, 0.8), (14.5, 5.0));
            g.arrow((14.5, 19.2), (14.5, 15.0));
            g.action(&[(11.5, 5.5), (17.5, 5.5)]);
            g.action(&[(11.5, 14.5), (17.5, 14.5)]);
        }
        Icon::RangeClimate => {
            // The colour bar, its ends set by the building's climate (a house, the accent).
            g.bands(3.0, 5.5, 9.5, 14.5, true);
            g.frame(3.0, 5.5, 9.5, 14.5, 0.6, OUTLINE, c.ink);
            g.action(&[(11.0, 9.5), (14.5, 6.0), (18.0, 9.5)]);
            g.action(&[(12.0, 8.5), (12.0, 14.5), (17.0, 14.5), (17.0, 8.5)]);
        }
        Icon::ZoomFit => {
            g.nav(&[(2.0, 6.5), (2.0, 2.0), (6.5, 2.0)]);
            g.nav(&[(13.5, 2.0), (18.0, 2.0), (18.0, 6.5)]);
            g.nav(&[(18.0, 13.5), (18.0, 18.0), (13.5, 18.0)]);
            g.nav(&[(6.5, 18.0), (2.0, 18.0), (2.0, 13.5)]);
            g.solid(7.0, 7.0, 13.0, 13.0, 1.0, c.line);
        }
        Icon::ZoomIn => {
            g.magnifier();
            g.nav(&[(6.0, 8.5), (11.0, 8.5)]);
            g.nav(&[(8.5, 6.0), (8.5, 11.0)]);
        }
        Icon::ZoomOut => {
            g.magnifier();
            g.nav(&[(6.0, 8.5), (11.0, 8.5)]);
        }
        Icon::Zoom100 => {
            g.nav(&[(3.0, 6.5), (5.5, 4.5), (5.5, 15.5)]);
            g.nav(&[(12.5, 6.5), (15.0, 4.5), (15.0, 15.5)]);
            g.disc(9.8, 8.0, 1.2, c.line, false);
            g.disc(9.8, 13.0, 1.2, c.line, false);
        }
        Icon::Select => {
            // The pointer: its tip, wing and tail as one outlined silhouette.
            g.silhouette(&[(5.0, 1.8), (15.2, 11.9), (10.6, 12.1), (13.3, 17.6), (11.0, 18.6), (8.4, 13.1), (5.0, 16.4)], p1);
        }
        Icon::Hand => {
            // An open hand, as grabbing the picture: four fingers with round tips, the thumb out to the left and a
            // rounded palm, one outlined silhouette.
            let mut pts = vec![(4.6, 12.6)];
            // Each finger straight-sided, its tip round, a narrow gap down to the palm before the next.
            // As a hand's: the middle finger longest, the ring finger a little shorter, the index a little shorter
            // still, the little finger shortest, its root a little lower.
            let fingers = [(5.8, 5.2, 1.2), (8.6, 4.2, 1.2), (11.4, 4.7, 1.2), (14.1, 6.3, 1.1)];
            for (k, &(x, y, r)) in fingers.iter().enumerate() {
                pts.extend(Grid::arc_points(x, y, r, PI, 2.0 * PI));
                if let Some(&(nx, _, nr)) = fingers.get(k + 1) {
                    let (a, b) = (x + r, nx - nr);
                    let root = if k == 2 { 10.4 } else { 10.0 };
                    pts.extend([(a, root - 0.3), ((a + b) / 2.0, root), (b, root - 0.3)]);
                }
            }
            pts.extend(Grid::arc_points(12.7, 15.2, 2.5, 0.0, 0.5 * PI));
            pts.extend(Grid::arc_points(7.6, 15.2, 2.5, 0.5 * PI, 0.8 * PI));
            // The thumb's round tip, from its outer side over to its inner one.
            let (tx, ty) = (2.9, 10.9);
            let d = (-4.6f32).atan2(-2.3);
            pts.extend(Grid::arc_points(tx, ty, 1.2, d - PI / 2.0, d + PI / 2.0));
            g.silhouette(&pts, p1);
        }
        Icon::Zoom => g.magnifier(),
        Icon::Spot => {
            // A spot measurement as planck draws it, and "+".
            g.ring(8.0, 8.0, 3.6, ACTION, c.line);
            for (a, b) in [((8.0, 1.0), (8.0, 4.4)), ((8.0, 11.6), (8.0, 15.0)), ((1.0, 8.0), (4.4, 8.0)), ((11.6, 8.0), (15.0, 8.0))] {
                g.line(&[a, b], ACTION, c.line);
            }
            g.disc(8.0, 8.0, 1.4, g.hot(), false);
            g.badge_plus();
        }
        Icon::Box => {
            // A box measurement with its handles, and "+".
            g.frame(2.5, 3.0, 14.0, 13.0, 0.6, ACTION, c.line);
            for (x, y) in [(2.5, 3.0), (14.0, 3.0), (2.5, 13.0)] {
                g.block(x - 1.6, y - 1.6, x + 1.6, y + 1.6, 0.3, p1);
            }
            g.badge_plus();
        }
        Icon::Ellipse => {
            // An ellipse measurement, the handles of the box around it, and "+".
            let pts: Vec<(f32, f32)> = (0..48)
                .map(|i| {
                    #[allow(clippy::cast_precision_loss)]
                    let a = i as f32 / 48.0 * std::f32::consts::TAU;
                    (8.5 + 6.5 * a.cos(), 8.5 + 5.0 * a.sin())
                })
                .collect();
            g.outline(&pts, ACTION, c.line);
            for (x, y) in [(2.0, 3.5), (15.0, 3.5), (2.0, 13.5)] {
                g.block(x - 1.5, y - 1.5, x + 1.5, y + 1.5, 0.3, p1);
            }
            g.badge_plus();
        }
        Icon::Polygon => {
            // A closed region through five corners, its corners as handles, and "+".
            let pts = [(2.0, 6.0), (8.5, 1.8), (16.0, 4.5), (13.0, 14.0), (4.5, 14.5)];
            g.outline(&pts, ACTION, c.line);
            for (x, y) in pts {
                g.block(x - 1.5, y - 1.5, x + 1.5, y + 1.5, 0.3, p1);
            }
            g.badge_plus();
        }
        Icon::Line => {
            // A straight line measurement with its end handles, and "+".
            g.line(&[(2.5, 13.5), (13.5, 3.0)], ACTION, c.line);
            for (x, y) in [(2.5, 13.5), (13.5, 3.0)] {
                g.block(x - 1.6, y - 1.6, x + 1.6, y + 1.6, 0.3, p1);
            }
            g.badge_plus();
        }
        Icon::Polyline => {
            // A polyline through four points, its corners as handles, and "+".
            let pts = [(1.8, 12.5), (6.0, 4.0), (10.5, 10.0), (15.5, 3.0)];
            g.line(&pts, ACTION, c.line);
            for (x, y) in pts {
                g.block(x - 1.5, y - 1.5, x + 1.5, y + 1.5, 0.3, p1);
            }
            g.badge_plus();
        }
        Icon::Difference => {
            // Two spots, a warm and a cool one, the step between them, and "+".
            for (x, y, fill) in [(4.0, 4.5, g.hot()), (12.5, 9.0, g.cold())] {
                g.ring(x, y, 2.8, ACTION, c.line);
                g.disc(x, y, 1.2, fill, false);
            }
            g.line(&[(4.0, 7.3), (4.0, 13.0), (9.7, 13.0)], ACTION, c.line);
            g.line(&[(7.5, 11.2), (9.7, 13.0), (7.5, 14.8)], ACTION, c.line);
            g.badge_plus();
        }
        Icon::Formula => {
            // An italic ƒ with its crossbar, a warm dot (a value worked out), and "+".
            g.line(&[(13.4, 3.6), (11.6, 2.4), (9.8, 3.2), (8.8, 7.0), (7.4, 14.4), (6.2, 16.4), (4.2, 16.0)], ACTION, c.line);
            g.line(&[(5.6, 7.6), (11.8, 7.6)], ACTION, c.line);
            g.disc(15.6, 6.4, 1.8, g.hot(), false);
            g.badge_plus();
        }
        Icon::Alarm => {
            // A temperature bar rising past a limit line: cool below it, hot above it; and "+".
            g.block(7.0, 8.0, 11.0, 17.5, 0.8, g.heat(0.35));
            g.block(7.0, 3.0, 11.0, 8.0, 0.8, g.hot());
            g.outline(&[(7.0, 3.0), (11.0, 3.0), (11.0, 17.5), (7.0, 17.5)], OUTLINE, c.ink);
            g.line(&[(2.0, 8.0), (16.0, 8.0)], ACTION, c.line);
            g.badge_plus();
        }
        Icon::Wand => {
            // A wand whose sparkling tip has found a region: an irregular warm blob, outlined.
            let blob: Vec<(f32, f32)> = (0..36)
                .map(|i| {
                    #[allow(clippy::cast_precision_loss)]
                    let a = i as f32 / 36.0 * std::f32::consts::TAU;
                    let r = 4.6 + 0.9 * (3.0 * a).sin() + 0.5 * (5.0 * a + 1.0).cos();
                    (13.2 + r * a.cos(), 13.2 + r * 0.9 * a.sin())
                })
                .collect();
            for (&a, &b) in blob.iter().zip(blob.iter().cycle().skip(1)) {
                g.painter.add(Shape::convex_polygon(g.pts(&[(13.2, 13.2), a, b]), g.heat(0.8), Stroke::NONE));
            }
            g.outline(&blob, OUTLINE, c.ink);
            // The wand: a dark shaft with a light tip.
            g.line(&[(1.8, 18.2), (7.6, 7.6)], 2.6, c.ink);
            g.line(&[(6.3, 10.0), (7.6, 7.6)], 2.6, c.line);
            // The spark: four rays and a hot centre.
            for (dx, dy) in [(0.0, -1.0), (1.0, 0.0), (0.0, 1.0), (-1.0, 0.0)] {
                g.line(&[(8.6 + dx * 1.6, 5.6 + dy * 1.6), (8.6 + dx * 3.6, 5.6 + dy * 3.6)], ACTION, g.hot());
            }
            g.disc(8.6, 5.6, 1.3, g.hot(), false);
        }
        Icon::HotSpots | Icon::ColdSpots => {
            // A plain picture with two regions found in it, outlined, hot (red, up) or cold (blue, down).
            let hot = icon == Icon::HotSpots;
            let tone = if hot { g.hot() } else { g.cold() };
            g.block(1.5, 3.0, 18.5, 17.0, 1.2, p1);
            for (x, y, r) in [(6.8, 10.8, 3.0), (13.6, 12.4, 2.4)] {
                let pts: Vec<(f32, f32)> = (0..24)
                    .map(|i| {
                        #[allow(clippy::cast_precision_loss)]
                        let a = i as f32 / 24.0 * std::f32::consts::TAU;
                        (x + r * a.cos(), y + r * 0.82 * a.sin())
                    })
                    .collect();
                g.fill(&pts, tone);
                g.outline(&pts, OUTLINE, c.ink);
            }
            // An arrow, up for hot, down for cold, as on "Hottest and coldest".
            if hot {
                g.face(&[(14.6, 4.6), (17.4, 8.6), (11.8, 8.6)], tone);
            } else {
                g.face(&[(14.6, 8.6), (11.8, 4.6), (17.4, 4.6)], tone);
            }
        }
        Icon::Profile => {
            // A chart card: axes and a temperature curve rising to a hot peak.
            g.block(1.5, 2.5, 18.5, 17.5, 1.2, p1);
            g.line(&[(4.0, 5.0), (4.0, 15.0), (16.5, 15.0)], OUTLINE, c.ink);
            g.line(&[(4.8, 12.8), (7.5, 11.5), (9.5, 12.2), (12.0, 6.2), (14.0, 9.5), (16.0, 8.8)], ACTION, g.heat(0.7));
            g.disc(12.0, 6.2, 1.3, g.hot(), false);
        }
        Icon::Rename => {
            // A text field with a cursor.
            g.block(1.5, 6.0, 16.0, 14.0, 1.2, p1);
            g.solid(4.0, 9.2, 10.0, 10.8, 0.4, a2);
            g.line(&[(13.0, 3.5), (13.0, 16.5)], ACTION, c.line);
            g.line(&[(11.2, 3.5), (14.8, 3.5)], ACTION, c.line);
            g.line(&[(11.2, 16.5), (14.8, 16.5)], ACTION, c.line);
        }
        Icon::Remove => {
            // A bin.
            g.face(&[(4.5, 6.0), (15.5, 6.0), (14.5, 17.5), (5.5, 17.5)], p1);
            g.block(3.0, 4.0, 17.0, 6.0, 0.5, p2);
            g.block(8.0, 2.0, 12.0, 4.0, 0.4, p2);
            g.line(&[(8.3, 8.5), (8.6, 15.0)], OUTLINE, c.ink);
            g.line(&[(11.7, 8.5), (11.4, 15.0)], OUTLINE, c.ink);
        }
        Icon::Extremes => {
            // The thermal image with its hottest point (red, up) and coldest (blue, down) marked.
            g.thermal_picture(2.0, 3.5, 18.0, 16.5);
            g.face(&[(12.0, 5.8), (14.8, 10.4), (9.2, 10.4)], g.hot());
            g.face(&[(5.5, 9.8), (2.9 + 0.3, 5.6), (8.1 - 0.3, 5.6)], g.cold());
        }
        Icon::Params => {
            // A settings card with two sliders.
            g.block(2.0, 3.0, 18.0, 17.0, 1.2, p1);
            g.line(&[(4.5, 7.5), (15.5, 7.5)], OUTLINE, c.ink);
            g.line(&[(4.5, 12.5), (15.5, 12.5)], OUTLINE, c.ink);
            g.disc(12.0, 7.5, 1.8, a2, true);
            g.disc(7.0, 12.5, 1.8, a2, true);
        }
        Icon::ParamsReset => {
            g.block(1.5, 2.0, 14.0, 12.5, 1.0, p1);
            g.line(&[(3.5, 5.5), (12.0, 5.5)], OUTLINE, c.ink);
            g.line(&[(3.5, 9.0), (12.0, 9.0)], OUTLINE, c.ink);
            g.disc(9.5, 5.5, 1.4, a2, true);
            g.disc(6.0, 9.0, 1.4, a2, true);
            g.reset(14.0, 14.0, 4.0);
        }
        Icon::Edges => {
            // The thermal picture with the hot object's outline from the photo traced over it.
            g.thermal_picture(2.0, 3.5, 18.0, 16.5);
            let outline = [(8.4, 6.9), (15.2, 6.9), (15.2, 12.9), (8.4, 12.9)];
            let ring = rounded(&outline, 1.0, true);
            let pts = g.pts(&ring);
            g.painter.add(Shape::closed_line(pts.clone(), g.stroke(ACTION * 1.6, c.ink)));
            g.painter.add(Shape::closed_line(pts, g.stroke(ACTION * 0.8, c.passive[0])));
            g.line(&[(2.0, 14.4), (18.0, 14.4)], ACTION * 1.6, c.ink);
            g.line(&[(2.0, 14.4), (18.0, 14.4)], ACTION * 0.8, c.passive[0]);
        }
        Icon::Parallax => {
            // The photo's frame, the thermal picture offset from it, and the move that aligns them.
            g.frame(1.5, 1.5, 13.0, 11.0, 1.0, ACTION, c.line);
            g.thermal_picture(7.0, 8.5, 18.5, 18.0);
            g.arrow((6.4, 7.9), (3.0, 4.5));
        }
        Icon::AlignCheck => {
            g.photo(1.5, 2.0, 16.0, 14.5);
            g.thermal_picture(4.5, 5.0, 12.5, 11.5);
            g.badge_check();
        }
        Icon::Shift => {
            // The thermal image and the four directions it can be moved in.
            g.thermal_picture(5.0, 5.5, 15.0, 14.5);
            g.head((10.0, 1.0), 0.0, -1.0, 3.0, a3);
            g.head((10.0, 19.0), 0.0, 1.0, 3.0, a3);
            g.head((1.0, 10.0), -1.0, 0.0, 3.0, a3);
            g.head((19.0, 10.0), 1.0, 0.0, 3.0, a3);
        }
        Icon::ShiftReset => {
            g.thermal_picture(1.5, 2.5, 13.5, 12.0);
            g.reset(14.0, 14.0, 4.0);
        }
        Icon::ExportPicture => {
            // The picture as shown, leaving.
            g.thermal_picture(1.5, 6.0, 13.5, 17.5);
            g.arrow((9.0, 10.5), (18.0, 1.5));
        }
        Icon::ExportTemperatures => {
            // The temperatures, leaving: a sheet of values with a thermometer in front.
            g.page(5.0, 3.5, 16.0, 18.0);
            for y in [8.5, 11.0, 13.5, 16.0] {
                g.line(&[(9.5, y), (13.5, y)], OUTLINE, c.ink);
            }
            g.block(1.8, 4.5, 5.6, 14.5, 1.9, p1);
            g.disc(3.7, 15.6, 2.6, g.hot(), true);
            g.solid(3.0, 8.0, 4.4, 14.8, 0.0, g.hot());
            g.arrow((12.5, 7.0), (18.8, 0.8));
        }
        Icon::Uncertainty => {
            // The thermal picture with a ± over it: how sure each temperature is.
            g.thermal_picture(2.0, 3.5, 18.0, 16.5);
            for seg in [[(6.5, 8.0), (13.5, 8.0)], [(10.0, 4.8), (10.0, 11.2)], [(6.5, 13.5), (13.5, 13.5)]] {
                let pts = g.pts(&seg);
                g.painter.add(Shape::line(pts.clone(), g.stroke(ACTION * 2.6, c.ink)));
                g.painter.add(Shape::line(pts, g.stroke(ACTION * 1.2, c.passive[0])));
            }
        }
        Icon::ExportUncertainty => {
            // The uncertainties, leaving: a sheet with a ± on it.
            g.page(5.0, 3.5, 16.0, 18.0);
            g.line(&[(7.5, 9.5), (13.0, 9.5)], ACTION, c.ink);
            g.line(&[(10.25, 6.75), (10.25, 12.25)], ACTION, c.ink);
            g.line(&[(7.5, 15.0), (13.0, 15.0)], ACTION, c.ink);
            g.disc(4.0, 15.0, 1.6, a2, true);
            g.arrow((12.5, 7.0), (18.8, 0.8));
        }
        Icon::ExportHumidity => {
            // The surface humidity, leaving: a sheet with a % on it, and a drop of water in front.
            g.page(5.0, 3.5, 16.0, 18.0);
            g.line(&[(8.0, 15.5), (13.0, 7.5)], OUTLINE * 1.4, c.ink);
            g.ring(8.6, 8.6, 1.2, OUTLINE, c.ink);
            g.ring(12.4, 14.4, 1.2, OUTLINE, c.ink);
            // The drop: a point above a round bottom.
            let mut drop = vec![(3.8, 8.2)];
            drop.extend(Grid::arc_points(3.8, 15.0, 2.8, -0.3, PI + 0.3));
            drop.reverse();
            g.face(&drop, g.cold());
            g.arrow((12.5, 7.0), (18.8, 0.8));
        }
        Icon::ExportFrsi => {
            // The temperature factor, leaving: a wall in front of a sheet, cold on its outside and warm inside, and
            // on the sheet the temperature rising from the outside's to the inside's.
            g.page(5.0, 3.5, 16.0, 18.0);
            g.line(&[(8.0, 15.0), (10.0, 15.0), (12.5, 9.0), (13.5, 9.0)], OUTLINE * 1.4, c.ink);
            g.block(2.2, 5.5, 5.4, 17.5, 0.4, p1);
            g.disc(1.6, 15.5, 1.3, g.cold(), true);
            g.disc(6.2, 8.0, 1.3, g.hot(), true);
            g.arrow((12.5, 7.0), (18.8, 0.8));
        }
        Icon::ExportMeasurements => {
            // The measurements' readings, leaving: a sheet with a row per measurement (a spot, a box), each with
            // its values.
            g.page(4.0, 3.5, 16.0, 18.0);
            g.disc(7.4, 9.0, 1.4, g.hot(), true);
            g.frame(6.0, 12.6, 8.8, 15.4, 0.4, OUTLINE, c.ink);
            for y in [9.0, 14.0] {
                g.line(&[(10.5, y), (13.5, y)], OUTLINE, c.ink);
            }
            g.arrow((12.5, 7.0), (18.8, 0.8));
        }
        Icon::Report => {
            // The report, leaving: a sheet with the thermal picture, its colour bar under it and a line of text,
            // and the arrow the other exports have.
            g.page(4.0, 3.5, 16.0, 18.0);
            g.thermal_picture(6.0, 7.5, 11.8, 12.0);
            g.bands(6.0, 13.0, 11.8, 14.3, false);
            g.line(&[(6.0, 16.0), (11.0, 16.0)], OUTLINE, c.ink);
            g.arrow((12.5, 7.0), (18.8, 0.8));
        }
        Icon::Compare => {
            // Two thermal pictures side by side, and under them the action arrow pointing both ways: one compared
            // with the other.
            g.thermal_picture(1.0, 3.0, 9.3, 12.5);
            g.thermal_picture(10.7, 3.0, 19.0, 12.5);
            g.action(&[(5.2, 16.5), (14.8, 16.5)]);
            g.head((3.0, 16.5), -1.0, 0.0, 2.6, c.active[2]);
            g.head((17.0, 16.5), 1.0, 0.0, 2.6, c.active[2]);
        }
        Icon::Register => {
            // A thermal picture, the outline of another lying turned and moved over it, and the action arrow turning
            // it onto the first: one laid over the other.
            g.thermal_picture(1.5, 7.5, 12.5, 17.5);
            let (sin, cos) = 0.3f32.sin_cos();
            let corner = |u: f32, v: f32| (11.5 + cos * u - sin * v, 7.5 + sin * u + cos * v);
            g.outline(&[corner(-4.8, -4.2), corner(4.8, -4.2), corner(4.8, 4.2), corner(-4.8, 4.2)], ACTION, c.active[2]);
            let (a0, a1) = (0.15f32, 1.35f32);
            g.action(&Grid::arc_points(12.5, 12.0, 5.5, a0, a1 - 0.3));
            g.head((12.5 + 5.5 * a1.cos(), 12.0 + 5.5 * a1.sin()), -a1.sin(), a1.cos(), 2.4, c.active[2]);
        }
        Icon::DifferenceMap => {
            // The difference map: blue where colder, white where no change, red where warmer, framed; a minus
            // badge, one image less the other.
            // Disabled: in shades of line, as the thermal pictures are.
            let shade = |rgb: Color32, t: f32| if c.heat { rgb } else { c.line.gamma_multiply(t) };
            let blue = shade(Color32::from_rgb(0x43, 0x93, 0xc3), 0.5);
            let red = shade(Color32::from_rgb(0xd6, 0x60, 0x4d), 0.35);
            g.solid(1.5, 3.0, 18.5, 15.0, 0.8, shade(Color32::from_rgb(0xf7, 0xf7, 0xf7), 0.1));
            g.disc(6.0, 8.5, 3.2, blue, false);
            g.disc(12.5, 7.5, 3.0, red, false);
            g.frame(1.5, 3.0, 18.5, 15.0, 0.8, OUTLINE, c.ink);
            let (x, y) = g.badge();
            g.line(&[(x - 2.2, y), (x + 2.2, y)], ACTION, c.passive[0]);
        }
        Icon::BlockTitle => {
            // A page with its title: a dark heading band at the top, underlined, the rest of the page left blank.
            g.face(&[(4.0, 2.0), (16.0, 2.0), (16.0, 18.0), (4.0, 18.0)], p1);
            g.solid(6.0, 4.3, 14.0, 7.7, 0.5, c.ink);
            g.line(&[(6.0, 10.0), (11.0, 10.0)], ACTION, a3);
        }
        Icon::BlockText => {
            // Bare lines of text, ragged at the right, with the text cursor after the last.
            for (y, x1) in [(4.0, 18.0), (8.0, 16.0), (12.0, 18.0), (16.0, 9.0)] {
                g.line(&[(2.0, y), (x1, y)], OUTLINE * 1.8, c.line);
            }
            g.line(&[(12.0, 13.5), (12.0, 18.5)], ACTION, a3);
            g.line(&[(10.8, 13.5), (13.2, 13.5)], ACTION, a3);
            g.line(&[(10.8, 18.5), (13.2, 18.5)], ACTION, a3);
        }
        Icon::BlockNotes => {
            // A note with its corner turned up, written on.
            g.face(&[(3.0, 3.0), (17.0, 3.0), (17.0, 13.0), (13.0, 17.0), (3.0, 17.0)], a1);
            g.face(&[(17.0, 13.0), (13.0, 17.0), (13.0, 13.0)], a2);
            for (x1, y) in [(14.0, 7.0), (14.0, 10.0), (10.5, 13.0)] {
                g.line(&[(6.0, y), (x1, y)], OUTLINE * 1.3, c.ink);
            }
        }
        Icon::BlockColourBar => {
            // The palette's bands, cold to hot, with ticks and their labels under it.
            g.bands(2.0, 5.5, 18.0, 10.5, false);
            g.frame(2.0, 5.5, 18.0, 10.5, 0.5, OUTLINE, c.ink);
            for (x, l0, l1) in [(2.5, 1.5, 4.5), (10.0, 8.0, 12.0), (17.5, 15.5, 18.5)] {
                g.line(&[(x, 10.5), (x, 12.8)], OUTLINE, c.ink);
                g.line(&[(l0, 15.0), (l1, 15.0)], OUTLINE * 1.3, c.ink);
            }
        }
        Icon::BlockMeasurements => {
            // A table: a header row, then a row per measurement, its shape in the first column.
            g.block(1.5, 3.0, 18.5, 17.0, 0.8, p1);
            g.solid(1.8, 3.3, 18.2, 6.5, 0.5, p2);
            g.line(&[(7.0, 3.0), (7.0, 17.0)], OUTLINE, c.ink);
            for y in [6.5, 10.0, 13.5] {
                g.line(&[(1.5, y), (18.5, y)], OUTLINE, c.ink);
            }
            g.disc(4.25, 8.25, 1.2, g.hot(), false);
            g.frame(3.2, 10.8, 5.3, 12.7, 0.2, OUTLINE, c.ink);
            g.disc(4.25, 15.25, 1.2, g.cold(), false);
        }
        Icon::BlockDifferences => {
            // Δ, the difference, between a hot and a cold spot at its foot.
            g.outline(&[(10.0, 2.5), (17.0, 15.5), (3.0, 15.5)], OUTLINE * 1.8, c.line);
            g.disc(3.5, 15.5, 2.3, g.hot(), true);
            g.disc(16.5, 15.5, 2.3, g.cold(), true);
        }
        Icon::BlockFormulas => {
            // A large italic ƒ, and the value it works out.
            g.line(&[(15.0, 3.6), (13.0, 2.5), (11.0, 3.2), (10.0, 6.2), (8.2, 14.6), (7.0, 17.2), (4.5, 17.0)], ACTION * 1.3, c.line);
            g.line(&[(6.5, 7.5), (13.5, 7.5)], ACTION * 1.3, c.line);
            g.disc(15.5, 14.5, 1.9, g.hot(), true);
        }
        Icon::BlockHistogram => {
            // Bars of how many pixels each temperature has, coloured as the palette, on their axes.
            for (k, (h, t)) in [(4.0, 0.1), (9.0, 0.3), (13.0, 0.52), (9.5, 0.7), (5.0, 0.86)].into_iter().enumerate() {
                #[allow(clippy::cast_precision_loss)]
                let x = 4.0 + k as f32 * 2.9;
                g.solid(x, 16.5 - h, x + 2.3, 16.5, 0.3, g.heat(t));
            }
            g.line(&[(2.5, 2.5), (2.5, 16.5), (18.5, 16.5)], OUTLINE * 1.3, c.line);
        }
        Icon::BlockParameters => {
            // The settings the picture was read with: three sliders, each at its value.
            for (x, y) in [(4.5, 12.0), (10.0, 6.0), (15.5, 10.0)] {
                g.line(&[(x, 2.5), (x, 17.5)], OUTLINE * 1.3, c.line);
                g.block(x - 2.2, y - 1.4, x + 2.2, y + 1.4, 0.6, a2);
            }
        }
        Icon::BlockProvenance => {
            // Where the picture came from: the camera that took it.
            g.face(&[(6.5, 6.0), (8.0, 3.5), (12.0, 3.5), (13.5, 6.0)], p2);
            g.block(1.5, 6.0, 18.5, 16.5, 1.5, p1);
            g.disc(10.0, 11.2, 3.6, p2, true);
            g.disc(10.0, 11.2, 1.7, c.ink, false);
            g.disc(15.6, 8.3, 0.9, a3, false);
        }
        Icon::SaveAnalysis => {
            // The analysis, kept: a sheet with a spot and a box on it, and an arrow going into it.
            g.page(6.0, 1.5, 18.0, 18.5);
            g.frame(8.5, 9.5, 15.5, 15.5, 0.6, OUTLINE, c.ink);
            g.disc(11.0, 6.0, 1.4, g.hot(), true);
            g.arrow((1.5, 1.5), (8.0, 8.0));
        }
        Icon::ApplyAnalysis => {
            // A saved sheet laid over the picture.
            g.thermal_picture(6.0, 7.0, 18.5, 17.5);
            g.page(1.5, 1.5, 10.5, 13.0);
            g.frame(3.5, 6.5, 8.5, 10.5, 0.6, OUTLINE, c.ink);
            g.disc(5.0, 4.2, 1.1, g.hot(), true);
        }
        Icon::RevertAnalysis => {
            // The sheet, and the turn back to the file's own.
            g.page(1.5, 1.5, 13.0, 15.5);
            g.frame(4.0, 8.0, 10.5, 13.0, 0.6, OUTLINE, c.ink);
            g.disc(6.5, 5.0, 1.3, g.hot(), true);
            g.reset(14.0, 14.0, 4.0);
        }
        Icon::ThemeLight => {
            g.disc(10.0, 10.0, 3.6, c.line, false);
            for i in 0..8 {
                #[allow(clippy::cast_precision_loss)]
                let a = i as f32 * PI / 4.0;
                g.line(&[(10.0 + 6.0 * a.cos(), 10.0 + 6.0 * a.sin()), (10.0 + 8.2 * a.cos(), 10.0 + 8.2 * a.sin())], ACTION, c.line);
            }
        }
        Icon::ThemeDark => {
            // A crescent: the part of one disc not covered by another, opening to the upper right, and a star.
            g.crescent((9.5, 10.5), 7.6, (13.6, 6.6), 6.9, c.line);
            // A four-point sparkle in the opening.
            let (x, y) = (15.6, 4.2);
            g.fill(&[(x, y - 2.4), (x + 0.6, y), (x, y + 2.4), (x - 0.6, y)], c.line);
            g.fill(&[(x - 2.4, y), (x, y - 0.6), (x + 2.4, y), (x, y + 0.6)], c.line);
        }
        Icon::ThemeSystem => {
            g.frame(2.0, 3.0, 18.0, 14.0, 1.5, ACTION, c.line);
            #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
            let left = (1.5 * unit).round().clamp(0.0, 255.0) as u8;
            let half = Rect::from_min_max(g.p(2.0, 3.0), g.p(10.0, 14.0));
            g.painter.rect_filled(half, eframe::egui::CornerRadius { nw: left, sw: left, ne: 0, se: 0 }, c.line);
            g.line(&[(10.0, 14.0), (10.0, 17.5)], ACTION, c.line);
            g.line(&[(6.0, 17.5), (14.0, 17.5)], ACTION, c.line);
        }
        Icon::Smooth => {
            // One thermal picture: blocky pixels on the left, smoothed on the right.
            g.thermal(2.0, 3.5, 10.0, 16.5, 2.7);
            g.thermal(10.0, 3.5, 18.0, 16.5, 0.5);
            g.line(&[(10.0, 3.5), (10.0, 16.5)], OUTLINE, c.ink);
            g.frame(2.0, 3.5, 18.0, 16.5, 0.8, OUTLINE, c.ink);
        }
        Icon::Inspector => {
            // A window with its side pane.
            g.block(2.0, 3.0, 18.0, 17.0, 1.2, p1);
            g.block(12.0, 3.0, 18.0, 17.0, 1.2, a1);
            for y in [6.5, 9.5, 12.5] {
                g.line(&[(13.8, y), (16.2, y)], OUTLINE, c.ink);
            }
        }
        Icon::ToolPane => {
            // A window with its tool column on the left: a pointer and two tools in it.
            g.block(2.0, 3.0, 18.0, 17.0, 1.2, p1);
            g.block(2.0, 3.0, 7.5, 17.0, 1.2, a1);
            g.fill(&[(3.8, 5.0), (6.2, 7.4), (4.9, 7.5), (3.8, 8.8)], c.ink);
            g.frame(3.7, 10.2, 5.9, 12.2, 0.2, OUTLINE, c.ink);
            g.ring(4.8, 14.6, 1.1, OUTLINE, c.ink);
        }
        Icon::Strip => {
            // A row of thermal pictures, the middle one marked.
            for x in [1.0, 7.25, 13.5] {
                g.thermal_picture(x, 6.0, x + 5.5, 13.0);
            }
            g.frame(6.5, 5.2, 13.5, 13.8, 0.8, ACTION, a1);
            g.line(&[(2.0, 16.2), (18.0, 16.2)], OUTLINE, c.ink);
        }
        Icon::Panorama => {
            // A wide thermal picture joined from three frames, under the camera's turn.
            g.thermal(1.5, 9.0, 18.5, 16.5, 0.75);
            for x in [7.2, 12.8] {
                g.line(&[(x, 9.0), (x, 16.5)], OUTLINE, c.ink);
            }
            g.frame(1.5, 9.0, 18.5, 16.5, 0.8, OUTLINE, c.ink);
            let (a0, a1) = (-PI * 0.66, -PI * 0.36);
            g.action(&Grid::arc_points(10.0, 21.0, 17.0, a0, a1 - 0.04));
            let tip = (10.0 + 17.0 * a1.cos(), 21.0 + 17.0 * a1.sin());
            g.head(tip, -a1.sin(), a1.cos(), 2.6, c.active[2]);
        }
        Icon::RibbonCollapse => g.nav(&[(4.5, 12.5), (10.0, 7.0), (15.5, 12.5)]),
        Icon::RibbonExpand => g.nav(&[(4.5, 7.5), (10.0, 13.0), (15.5, 7.5)]),
        Icon::Keyboard => {
            g.frame(1.5, 4.5, 18.5, 15.5, 1.8, ACTION, c.line);
            for y in [7.7, 10.3] {
                for x in [5.0, 8.3, 11.7, 15.0] {
                    g.disc(x, y, 0.9, c.line, false);
                }
            }
            g.line(&[(6.5, 12.9), (13.5, 12.9)], ACTION, c.line);
        }
        Icon::About => {
            g.ring(10.0, 10.0, 8.0, ACTION, c.line);
            g.line(&[(10.0, 9.0), (10.0, 14.5)], NAV, c.line);
            g.disc(10.0, 5.8, 1.2, c.line, false);
        }
        Icon::Quit => {
            // A door ajar, the way out to the right.
            g.block(2.5, 2.5, 12.0, 17.5, 0.6, p2);
            g.face(&[(2.5, 2.5), (8.5, 4.5), (8.5, 18.8), (2.5, 17.5)], p1);
            g.disc(7.0, 11.0, 0.7, c.ink, false);
            g.arrow((10.5, 10.0), (18.5, 10.0));
        }
        Icon::MapPin => {
            let mut pts = Grid::arc_points(10.0, 8.0, 6.0, PI * 0.8, PI * 2.2);
            pts.push((10.0, 18.5));
            g.face(&pts, p1);
            g.disc(10.0, 8.0, 2.3, a2, true);
        }
    }
}
