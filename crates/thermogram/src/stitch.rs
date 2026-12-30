//! Radiometric panorama stitching: frames shot from one standpoint, turning the camera, joined into one image whose
//! pixels are still the temperatures the frames measured (`docs/stitching.md`).
//!
//! It needs nothing camera-specific: each frame's temperatures and its horizontal field of view (from the file, or
//! given). Each frame is a pinhole camera (no lens distortion) turned by its own rotation about the standpoint:
//!
//! 1. **Pairs.** Two frames are registered by the rotation between them that makes their temperature edges agree
//!    best (the edge-direction field of [`crate::align`], so a hot-on-cold edge in one matches it in the other even
//!    when their temperatures differ): a search over the whole range of turns that leaves them overlapping, on a
//!    coarse grid, then refined on finer ones, roll included. Each frame is paired with the next one given, frames
//!    still unconnected with every connected one, and, once placed, every two frames that overlap (which closes a
//!    full circle).
//! 2. **Rotations.** The accepted pairs' rotations are reconciled into one rotation per frame (rotation averaging,
//!    weighted by the pairs' agreement), then levelled so the frames' mean "up" is vertical.
//! 3. **Panorama.** The frames are resampled onto a grid of longitude and latitude (equirectangular) at the finest
//!    frame's angular resolution. Each pixel takes the temperature of the nearest pixel of the frame whose centre
//!    is nearest (the frame's middle being where its lens is best): no averaging or interpolation, so every value
//!    is one a frame measured. Where frames overlap, how much they disagree is reported.

use std::sync::atomic::{AtomicBool, Ordering};

use serde::Serialize;

use crate::align::{Integral, Plane, field};
use crate::{Error, Result, SourceFormat, Thermogram};

/// Most frames one panorama joins.
pub const MAX_FRAMES: usize = 64;
/// Largest panorama made, in pixels; a larger one is made coarser (and says so).
pub const MAX_PANORAMA_PIXELS: usize = 32 * 1024 * 1024;
/// The overlap two frames must share to be joined, as a share of the smaller one, unless given.
pub const DEFAULT_MIN_OVERLAP: f32 = 0.15;
/// The least edge agreement (normalised correlation, -1..1) at which two frames count as joined.
pub const MIN_SCORE: f32 = 0.4;
/// The field of view accepted, in degrees.
pub const FOV_RANGE: (f32, f32) = (1.0, 170.0);
/// The largest share of a match's score another, distinct match of the same two frames may reach for it to count.
pub const MAX_RUNNER_UP: f32 = 0.85;
/// The least lead, in agreement, a match must have over another, distinct match of the same two frames, the two
/// scored on the same level: a weak match is ambiguous with a runner-up a share allows.
pub const MIN_LEAD: f32 = 0.11;
/// A median disagreement above which two frames are not taken to match, in kelvin: the same surfaces measured
/// moments apart don't differ by that much, so edges that agree with such temperatures are a coincidence.
pub const MAX_DISAGREEMENT_K: f32 = 8.0;
/// A median disagreement above which a note flags a pair, in kelvin.
pub const DISAGREEMENT_NOTE_K: f32 = 1.0;
/// The ImageDescription that marks planck's panorama TIFF (followed by its record, [`Panorama::record`]).
pub const DESCRIPTION: &str = "planck panorama";
/// How a panorama's first note starts, as [`stitch`] makes it and as `plain::read_tiff` reads its TIFF back.
pub const PANORAMA_NOTE: &str = "panorama stitched by planck";
/// The most temperatures all the frames of one panorama hold together (each frame's pixels added up).
pub const MAX_TOTAL_PIXELS: usize = 32 * 1024 * 1024;
/// The most a frame may be wider than tall, or taller than wide.
pub const MAX_ASPECT: usize = 4;

/// Frame width, in cells, of the coarse search.
const COARSE_CELLS: f64 = 40.0;
/// Most cells across a frame at the finest level.
const FINE_CELLS: f64 = 192.0;
/// The most cells the frames' search levels hold together (some 32 bytes each): finer levels are left out beyond it.
const MAX_REGISTRATION_CELLS: usize = 8 * 1024 * 1024;
/// The most turns tried each way in a search from scratch (a coarser step beyond it): enough for a step of a cell
/// on the third level, whose cells are a 160th of the widest frame.
const MAX_SEARCH_STEPS: f64 = 160.0;
/// The smallest frame accepted, in pixels each way.
const MIN_SIDE: usize = 8;
/// How far a pair's rotation may differ from the solved ones before it counts as a wrong match, degrees (at least two
/// pixels).
const MAX_RESIDUAL_DEG: f64 = 1.0;
/// The largest lens distortion taken or estimated, as the share at a frame's corner ([`Options::distortion`]).
pub const MAX_DISTORTION: f64 = 0.15;
/// The finest step between distortions tried when estimating it, as a share at the corner (every other one first).
const DISTORTION_STEP: f64 = 0.025;
/// Most stitchings refining the field of view takes after the first ([`Options::refine_fov`]).
const MAX_FOV_ROUNDS: usize = 4;
/// How far the field of view refined may lie from the one started from, as a share of it: a circle's turns farther
/// from 360° are more likely a wrong match than a field of view so far off.
const FOV_REFINE_RANGE: (f64, f64) = (0.8, 1.25);
/// A change in the field of view refined below which it has settled, degrees (a small share of a pixel's angle).
const FOV_SETTLED: f64 = 0.02;
/// How much a loop of pairs may fail to close, as a share of its turning (a slightly wrong field of view or lens
/// distortion makes each pair's turn a little off, and the errors add up round a full circle).
const LOOP_DRIFT: f64 = 0.04;
/// How far above the least overlap a match must lie, as a share of the smaller frame.
const BOUNDARY: f32 = 0.02;
/// Most rounds of rotation averaging (a long chain closing a circle needs many; most stop far sooner).
const MAX_SOLVE_ROUNDS: usize = 20_000;
/// The largest roll between two frames searched for beyond what turning about a tilted vertical gives, radians
/// (5°): see [`rolled_too_far`].
const MAX_ROLL: f64 = 0.087;
/// The steepest a camera is taken to be pitched up or down, for the roll that gives between frames (45°).
const MAX_PITCH: f64 = std::f64::consts::FRAC_PI_4;

/// One frame given to [`stitch`].
#[derive(Clone, Copy)]
pub struct Frame<'a> {
    /// Its name, as reported (the file's name).
    pub name: &'a str,
    pub thermogram: &'a Thermogram,
}

/// How to stitch.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Options {
    /// The frames' horizontal field of view in degrees, for all of them; `None` takes each file's own.
    pub fov_deg: Option<f32>,
    /// The overlap two frames must share to be joined, as a share of the smaller one (0.02..0.9).
    pub min_overlap: f32,
    /// Refine the field of view from a full circle (`fov_deg`, or the one the files share, to start from): the frames'
    /// turns round it must add up to 360°.
    pub refine_fov: bool,
    /// The lenses' radial distortion, as the share by which a frame's corner lies farther from its centre than a
    /// pinhole camera's would put it (negative for barrel distortion, which draws the corners in); `None` for none,
    /// unless estimated.
    pub distortion: Option<f32>,
    /// Estimate the distortion from the frames' overlaps (starting from `distortion` or none).
    pub estimate_distortion: bool,
}

impl Default for Options {
    fn default() -> Self {
        Options { fov_deg: None, min_overlap: DEFAULT_MIN_OVERLAP, refine_fov: false, distortion: None, estimate_distortion: false }
    }
}

/// The lens distortion estimated from the frames' overlaps ([`Options::estimate_distortion`]).
#[derive(Debug, Clone, Copy, Serialize, PartialEq)]
pub struct DistortionFit {
    /// The share by which a frame's corner lies farther from its centre than a pinhole's would ([`Options::distortion`]).
    pub corner: f64,
    /// How well the frames' edges agree where they overlap (the pairs' mean score) without distortion, and with it.
    pub score_without: f64,
    pub score_with: f64,
}

/// The field of view refined from a full circle ([`Options::refine_fov`]).
#[derive(Debug, Clone, Copy, Serialize, PartialEq)]
pub struct FovRefined {
    /// The one started from, degrees.
    pub given_deg: f64,
    /// The one found, degrees: every frame's.
    pub found_deg: f64,
    /// What the frames' turns round the circle added up to with the one started from, degrees.
    pub turning_deg: f64,
}

/// Where a frame was placed: the direction of its centre and its roll, in degrees. Yaw is counted to the right from
/// the panorama's first column (0..360), pitch positive upwards, roll positive with the camera turned clockwise about its optical axis (as seen from
/// behind it). The frame's rotation in the panorama is `Ry(yaw) · Rx(pitch) · Rz(roll)` in camera coordinates (x
/// right, y down, z forward), each turning by its angle about that axis.
#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Placement {
    /// Its index among the frames given.
    pub frame: usize,
    pub name: String,
    pub yaw_deg: f64,
    pub pitch_deg: f64,
    pub roll_deg: f64,
    /// Its horizontal field of view used, degrees.
    pub fov_deg: f64,
}

/// How two frames' temperatures differ where both measured the same direction, in kelvin.
#[derive(Debug, Clone, Copy, Serialize, PartialEq)]
pub struct Disagreement {
    /// Median of |ΔT|.
    pub median_k: f32,
    /// 95th percentile of |ΔT|.
    pub p95_k: f32,
    /// Largest |ΔT|.
    pub max_k: f32,
    /// Directions compared.
    pub samples: usize,
}

/// Two frames registered against each other.
#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Pair {
    /// Indices among the frames given.
    pub a: usize,
    pub b: usize,
    /// Edge agreement at the found rotation, -1..1.
    pub score: f32,
    /// Their overlap, as a share of the smaller frame.
    pub overlap: f32,
    /// The next-best distinct match's score as a share of this one's, where they were searched from scratch: near 1,
    /// the frames match about as well in two places (repeating detail), so neither is trusted.
    pub runner_up: Option<f32>,
    /// How far ahead of that next-best match this one scored, where the two were compared (a coarser level than
    /// `score`'s): small, the frames match about as well elsewhere.
    pub lead: Option<f32>,
    /// Whether it joined them (score and overlap high enough).
    pub accepted: bool,
    /// How far the final rotations differ from this pair's own, in degrees (accepted pairs).
    pub residual_deg: Option<f64>,
    /// Their temperatures compared where they overlap (accepted pairs).
    pub disagreement: Option<Disagreement>,
}

/// What [`stitch`] made, besides the picture.
#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Report {
    /// Size of the panorama, pixels.
    pub width: usize,
    pub height: usize,
    /// Degrees per pixel down; across too, but for a full circle, whose columns are 360° over the width (a little
    /// wider).
    pub degrees_per_pixel: f64,
    /// Its span, degrees across and up.
    pub span_deg: [f64; 2],
    /// Its first column's longitude and its top row's latitude, degrees.
    pub origin_deg: [f64; 2],
    /// Whether the frames go all the way round.
    pub full_circle: bool,
    /// The frames placed, in the order given.
    pub frames: Vec<Placement>,
    /// The frames none of those placed could be joined to (indices and names): alone, or joined only among
    /// themselves (a smaller group than the one placed).
    pub left_out: Vec<(usize, String)>,
    pub pairs: Vec<Pair>,
    /// Pixels no frame covers.
    pub uncovered: usize,
    /// The field of view refined from a full circle, when asked to be.
    pub fov_refined: Option<FovRefined>,
    /// The lens distortion stitched with: the share by which frames' corners lie farther from their centres than a
    /// pinhole's (0 for none).
    pub distortion: f64,
    /// The lens distortion estimated, when asked to be.
    pub distortion_fit: Option<DistortionFit>,
    /// What the notes say.
    pub notes: Vec<String>,
}

/// A panorama.
#[derive(Debug, Clone)]
pub struct Panorama {
    pub thermogram: Thermogram,
    /// For each pixel, the index (among the frames given) of the frame its temperature came from; `u8::MAX` where
    /// none.
    pub source: Vec<u8>,
    pub report: Report,
}

/// Which frame of a panorama measured each of its pixels: kept with the panorama's temperatures (a second page of
/// its TIFF), so the seams between frames, and the frame a pixel came from, can be shown when it is opened again.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PanoramaFrames {
    pub(crate) names: Vec<String>,
    pub(crate) at: Vec<u8>,
    /// The panorama's width, pixels.
    pub(crate) width: usize,
}

impl PanoramaFrames {
    /// What [`PanoramaFrames::index`] holds for a pixel no frame measured.
    pub const NONE: u8 = u8::MAX;

    /// The frames' names, as the record lists the frames placed.
    pub fn names(&self) -> &[String] {
        &self.names
    }

    /// For each pixel, row by row, the index of its frame among [`PanoramaFrames::names`]; [`PanoramaFrames::NONE`]
    /// where none.
    pub fn index(&self) -> &[u8] {
        &self.at
    }

    /// The seams between frames: the edges between two neighbouring pixels that came from two different frames
    /// (none beside a pixel no frame measured), as straight runs along the pixels' edges, `[(x, y), (x, y)]` in
    /// pixels from the panorama's top left corner, each run as long as it goes on.
    pub fn seams(&self) -> Vec<[(usize, usize); 2]> {
        self.seams_every(1)
    }

    /// [`PanoramaFrames::seams`] as seen taking every `step`-th pixel each way (at least 1): as many runs as at a
    /// `step` times smaller size, for drawing a large panorama shown small. Positions are still the panorama's pixels.
    pub fn seams_every(&self, step: usize) -> Vec<[(usize, usize); 2]> {
        self.seams_at_most(step, usize::MAX).unwrap_or_default()
    }

    /// [`PanoramaFrames::seams_every`], unless there are more than `most` runs (`None`: stopped there, so a frames
    /// page drawn as a checkerboard costs no more than `most`).
    pub fn seams_at_most(&self, step: usize, most: usize) -> Option<Vec<[(usize, usize); 2]>> {
        let (w, step) = (self.width, step.max(1));
        if w == 0 {
            return Some(Vec::new());
        }
        let h = self.at.len() / w;
        let (sw, sh) = (w.div_ceil(step), h.div_ceil(step));
        let at = |x: usize, y: usize| self.at.get(y * step * w + x * step).copied().unwrap_or(Self::NONE);
        let seam = |a: u8, b: u8| a != b && a != Self::NONE && b != Self::NONE;
        let (px, py) = (|x: usize| (x * step).min(w), |y: usize| (y * step).min(h));
        let mut out = Vec::new();
        // Between columns x - 1 and x, run down; between rows y - 1 and y, run across.
        for x in 1..sw {
            let mut start = None;
            for y in 0..=sh {
                let on = y < sh && seam(at(x - 1, y), at(x, y));
                match (on, start) {
                    (true, None) => start = Some(y),
                    (false, Some(y0)) => {
                        if out.len() >= most {
                            return None;
                        }
                        out.push([(px(x), py(y0)), (px(x), py(y))]);
                        start = None;
                    }
                    _ => {}
                }
            }
        }
        for y in 1..sh {
            let mut start = None;
            for x in 0..=sw {
                let on = x < sw && seam(at(x, y - 1), at(x, y));
                match (on, start) {
                    (true, None) => start = Some(x),
                    (false, Some(x0)) => {
                        if out.len() >= most {
                            return None;
                        }
                        out.push([(px(x0), py(y)), (px(x), py(y))]);
                        start = None;
                    }
                    _ => {}
                }
            }
        }
        Some(out)
    }
}

/// Whether a match stands clear of the best other, distinct match of the same two frames ([`Pair::runner_up`], its
/// share of the match's score, and [`Pair::lead`], how far behind it is): at most [`MAX_RUNNER_UP`] of it, and behind
/// it by [`MIN_LEAD`] at least.
pub fn clear_of_runner_up(runner_up: Option<f32>, lead: Option<f32>) -> bool {
    runner_up.is_none_or(|r| r <= MAX_RUNNER_UP) && lead.is_none_or(|l| l >= MIN_LEAD)
}

/// Whether a thermogram is a panorama planck stitched (its pixels are angles of an equirectangular grid, not a
/// camera's): its first note says so.
pub fn is_panorama(t: &Thermogram) -> bool {
    t.metadata.notes.iter().any(|n| n.starts_with(PANORAMA_NOTE))
}

// ---------------------------------------------------------------------------------------------------------------
// Rotations.

#[derive(Debug, Clone, Copy, PartialEq)]
struct V3 {
    x: f64,
    y: f64,
    z: f64,
}

impl V3 {
    const fn new(x: f64, y: f64, z: f64) -> V3 {
        V3 { x, y, z }
    }
    fn dot(self, o: V3) -> f64 {
        self.x * o.x + self.y * o.y + self.z * o.z
    }
    fn cross(self, o: V3) -> V3 {
        V3::new(self.y * o.z - self.z * o.y, self.z * o.x - self.x * o.z, self.x * o.y - self.y * o.x)
    }
    fn norm(self) -> f64 {
        self.dot(self).sqrt()
    }
    fn scaled(self, s: f64) -> V3 {
        V3::new(self.x * s, self.y * s, self.z * s)
    }
    fn plus(self, o: V3) -> V3 {
        V3::new(self.x + o.x, self.y + o.y, self.z + o.z)
    }
    fn unit(self) -> Option<V3> {
        let n = self.norm();
        (n > 1e-12 && n.is_finite()).then(|| self.scaled(1.0 / n))
    }
}

/// A 3×3 matrix by rows.
#[derive(Debug, Clone, Copy, PartialEq)]
struct M3 {
    r0: V3,
    r1: V3,
    r2: V3,
}

impl M3 {
    const IDENTITY: M3 = M3 { r0: V3::new(1.0, 0.0, 0.0), r1: V3::new(0.0, 1.0, 0.0), r2: V3::new(0.0, 0.0, 1.0) };

    fn apply(&self, v: V3) -> V3 {
        V3::new(self.r0.dot(v), self.r1.dot(v), self.r2.dot(v))
    }
    fn t(&self) -> M3 {
        M3 {
            r0: V3::new(self.r0.x, self.r1.x, self.r2.x),
            r1: V3::new(self.r0.y, self.r1.y, self.r2.y),
            r2: V3::new(self.r0.z, self.r1.z, self.r2.z),
        }
    }
    fn mul(&self, b: &M3) -> M3 {
        let bt = b.t();
        M3 { r0: bt.apply(self.r0), r1: bt.apply(self.r1), r2: bt.apply(self.r2) }
    }
    /// Turning about the camera's y axis (down): positive turns the view to the right.
    fn yaw(a: f64) -> M3 {
        let (s, c) = a.sin_cos();
        M3 { r0: V3::new(c, 0.0, s), r1: V3::new(0.0, 1.0, 0.0), r2: V3::new(-s, 0.0, c) }
    }
    /// Turning about the x axis (right): positive turns the view up.
    fn pitch(b: f64) -> M3 {
        let (s, c) = b.sin_cos();
        M3 { r0: V3::new(1.0, 0.0, 0.0), r1: V3::new(0.0, c, -s), r2: V3::new(0.0, s, c) }
    }
    /// Turning about the optical axis.
    fn roll(r: f64) -> M3 {
        let (s, c) = r.sin_cos();
        M3 { r0: V3::new(c, -s, 0.0), r1: V3::new(s, c, 0.0), r2: V3::new(0.0, 0.0, 1.0) }
    }
    fn ypr(a: f64, b: f64, r: f64) -> M3 {
        M3::yaw(a).mul(&M3::pitch(b)).mul(&M3::roll(r))
    }
    /// The yaw, pitch and roll of [`M3::ypr`], radians.
    fn to_ypr(self) -> (f64, f64, f64) {
        let z = self.apply(V3::new(0.0, 0.0, 1.0));
        let b = (-z.y).clamp(-1.0, 1.0).asin();
        let a = z.x.atan2(z.z);
        let rest = M3::pitch(b).t().mul(&M3::yaw(a).t()).mul(&self);
        (a, b, rest.r1.x.atan2(rest.r0.x))
    }
    /// The angle this rotation turns by, radians.
    fn angle(&self) -> f64 {
        ((self.r0.x + self.r1.y + self.r2.z - 1.0) / 2.0).clamp(-1.0, 1.0).acos()
    }
}

/// A unit quaternion `(w, x, y, z)`.
#[derive(Debug, Clone, Copy)]
struct Quat([f64; 4]);

impl Quat {
    fn from_m3(m: &M3) -> Quat {
        let (m00, m11, m22) = (m.r0.x, m.r1.y, m.r2.z);
        let tr = m00 + m11 + m22;
        let q = if tr > 0.0 {
            let s = (tr + 1.0).sqrt() * 2.0;
            [0.25 * s, (m.r2.y - m.r1.z) / s, (m.r0.z - m.r2.x) / s, (m.r1.x - m.r0.y) / s]
        } else if m00 > m11 && m00 > m22 {
            let s = (1.0 + m00 - m11 - m22).max(0.0).sqrt() * 2.0;
            [(m.r2.y - m.r1.z) / s, 0.25 * s, (m.r0.y + m.r1.x) / s, (m.r0.z + m.r2.x) / s]
        } else if m11 > m22 {
            let s = (1.0 + m11 - m00 - m22).max(0.0).sqrt() * 2.0;
            [(m.r0.z - m.r2.x) / s, (m.r0.y + m.r1.x) / s, 0.25 * s, (m.r1.z + m.r2.y) / s]
        } else {
            let s = (1.0 + m22 - m00 - m11).max(0.0).sqrt() * 2.0;
            [(m.r1.x - m.r0.y) / s, (m.r0.z + m.r2.x) / s, (m.r1.z + m.r2.y) / s, 0.25 * s]
        };
        Quat(q).normalised().unwrap_or(Quat([1.0, 0.0, 0.0, 0.0]))
    }
    fn normalised(self) -> Option<Quat> {
        let [w, x, y, z] = self.0;
        let n = (w * w + x * x + y * y + z * z).sqrt();
        (n > 1e-12 && n.is_finite()).then_some(Quat([w / n, x / n, y / n, z / n]))
    }
    fn to_m3(self) -> M3 {
        let [w, x, y, z] = self.0;
        M3 {
            r0: V3::new(1.0 - 2.0 * (y * y + z * z), 2.0 * (x * y - w * z), 2.0 * (x * z + w * y)),
            r1: V3::new(2.0 * (x * y + w * z), 1.0 - 2.0 * (x * x + z * z), 2.0 * (y * z - w * x)),
            r2: V3::new(2.0 * (x * z - w * y), 2.0 * (y * z + w * x), 1.0 - 2.0 * (x * x + y * y)),
        }
    }
    fn dot(self, o: Quat) -> f64 {
        let ([a, b, c, d], [e, f, g, h]) = (self.0, o.0);
        a * e + b * f + c * g + d * h
    }
}

/// The rotation turning unit vector `from` onto unit vector `to`.
fn turning(from: V3, to: V3) -> M3 {
    let axis = from.cross(to);
    let s = axis.norm();
    let c = from.dot(to).clamp(-1.0, 1.0);
    let Some(axis) = axis.unit() else {
        return M3::IDENTITY;
    };
    let half = s.atan2(c) / 2.0;
    let (hs, hc) = half.sin_cos();
    Quat([hc, axis.x * hs, axis.y * hs, axis.z * hs]).normalised().map_or(M3::IDENTITY, Quat::to_m3)
}

// ---------------------------------------------------------------------------------------------------------------
// Frames.

/// A frame's pinhole camera: pixel `(u, v)` (with pixel `i` covering `i..i+1`) looks along
/// `(u − cx, v − cy, f)`.
#[derive(Debug, Clone, Copy)]
struct Camera {
    width: usize,
    height: usize,
    f: f64,
    hfov: f64,
    vfov: f64,
    /// Radial distortion (division model): a point `r` from the centre, in units of `f`, shows the direction
    /// `r / (1 + k1 · r²)` from the axis; 0 for a pinhole.
    k1: f64,
}

impl Camera {
    fn new(width: usize, height: usize, hfov_deg: f64) -> Camera {
        let hfov = hfov_deg.to_radians();
        let f = width as f64 / 2.0 / (hfov / 2.0).tan();
        let vfov = 2.0 * (height as f64 / 2.0 / f).atan();
        Camera { width, height, f, hfov, vfov, k1: 0.0 }
    }
    /// The picture's corner from its centre, in units of `f`.
    fn corner_radius(&self) -> f64 {
        (self.width as f64 / 2.0).hypot(self.height as f64 / 2.0) / self.f
    }
    /// This camera with radial distortion `corner` at its corners: the share by which the corner's distance from the
    /// centre differs from a pinhole's (negative for barrel distortion, which draws the corners in).
    fn with_distortion(self, corner: f64) -> Camera {
        let rc = self.corner_radius();
        Camera { k1: if rc > 0.0 { corner / (rc * rc) } else { 0.0 }, ..self }
    }
    fn ray(&self, u: f64, v: f64) -> V3 {
        let (x, y) = ((u - self.width as f64 / 2.0) / self.f, (v - self.height as f64 / 2.0) / self.f);
        let k = 1.0 / (1.0 + self.k1 * (x * x + y * y)).max(0.1);
        V3::new(x * k, y * k, 1.0).unit().unwrap_or(V3::new(0.0, 0.0, 1.0))
    }
    /// Where a direction in camera coordinates falls, in pixels; `None` behind the camera, or beyond where the
    /// distortion reaches.
    fn project(&self, d: V3) -> Option<(f64, f64)> {
        if d.z <= 1e-9 {
            return None;
        }
        let (x, y) = (d.x / d.z, d.y / d.z);
        // The distance `r` in the picture showing a direction `ru` from the axis: `ru = r / (1 + k1 r²)`.
        let ru2 = x * x + y * y;
        let disc = 1.0 - 4.0 * self.k1 * ru2;
        if disc < 0.0 {
            return None;
        }
        let k = 2.0 / (1.0 + disc.sqrt());
        Some((self.width as f64 / 2.0 + self.f * x * k, self.height as f64 / 2.0 + self.f * y * k))
    }
    /// Whether a point (in pixels) lies in the picture.
    fn holds(&self, u: f64, v: f64) -> bool {
        u >= 0.0 && v >= 0.0 && u < self.width as f64 && v < self.height as f64
    }
    /// The pixel a direction falls on, if inside.
    fn pixel(&self, d: V3) -> Option<(usize, usize)> {
        let (u, v) = self.project(d)?;
        if !self.holds(u, v) {
            return None;
        }
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)] // checked inside
        Some((u as usize, v as usize))
    }
    /// The angle from the picture's centre to its corner, radians.
    fn corner_angle(&self) -> f64 {
        self.ray(0.0, 0.0).z.clamp(-1.0, 1.0).acos()
    }
    /// The angle one pixel at the centre spans, radians.
    fn pixel_angle(&self) -> f64 {
        (1.0 / self.f).atan()
    }
}

/// An edge-direction field ([`crate::align`]'s): both components of each cell, row by row.
struct Edges {
    width: usize,
    height: usize,
    data: Vec<[f32; 2]>,
}

impl Edges {
    /// Bilinear sample with cell centres at `i + 0.5`; `None` outside.
    fn sample(&self, x: f32, y: f32) -> Option<[f32; 2]> {
        let (fx, fy) = (x - 0.5, y - 0.5);
        if self.width < 2 || self.height < 2 || !(fx >= 0.0 && fy >= 0.0 && fx <= (self.width - 1) as f32 && fy <= (self.height - 1) as f32) {
            return None;
        }
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)] // checked non-negative, inside
        let (x0, y0) = ((fx as usize).min(self.width - 2), (fy as usize).min(self.height - 2));
        let (ax, ay) = (fx - x0 as f32, fy - y0 as f32);
        let i = y0 * self.width + x0;
        let (Some([a, b]), Some([c, d])) = (self.data.get(i..i + 2), self.data.get(i + self.width..i + self.width + 2)) else {
            return None;
        };
        let mix = |k: usize| {
            let top = a.get(k).copied().unwrap_or(0.0) * (1.0 - ax) + b.get(k).copied().unwrap_or(0.0) * ax;
            let bottom = c.get(k).copied().unwrap_or(0.0) * (1.0 - ax) + d.get(k).copied().unwrap_or(0.0) * ax;
            top * (1.0 - ay) + bottom * ay
        };
        Some([mix(0), mix(1)])
    }
}

/// One level of a frame's edge pyramid: cells of `cell` pixels.
struct Level {
    cell: f64,
    edges: Edges,
    /// Each cell's direction, row by row.
    rays: Vec<V3>,
}

/// Edge-direction planes of a frame at cells of `cell` pixels. Cells next to a pixel without a temperature carry no
/// edge.
fn level(t: &Thermogram, cam: &Camera, cell: f64) -> Option<Level> {
    let (w, h) = level_size(cam, cell)?;
    let mean = t.stats()?.mean;
    let temps: Vec<f32> = t.celsius().iter().map(|c| if c.is_finite() { *c } else { mean }).collect();
    let invalid: Vec<f32> = t.celsius().iter().map(|c| if c.is_finite() { 0.0 } else { 1.0 }).collect();
    let plane = |data| Plane { width: t.width(), height: t.height(), data };
    #[allow(clippy::cast_possible_truncation)]
    let c32 = cell as f32;
    let temps = Integral::new(&plane(temps)).resample(c32, w, h);
    let invalid = Integral::new(&plane(invalid)).resample(c32, w, h);
    let mut f = field(&temps);
    // No edge where a cell or a neighbour lacks temperatures.
    for y in 0..h {
        for x in 0..w {
            let bad = (y.saturating_sub(1)..=(y + 1).min(h - 1))
                .any(|yy| (x.saturating_sub(1)..=(x + 1).min(w - 1)).any(|xx| invalid.data.get(yy * w + xx).is_some_and(|v| *v > 0.0)));
            if bad {
                if let Some(r) = f.re.get_mut(y * w + x) {
                    *r = 0.0;
                }
                if let Some(i) = f.im.get_mut(y * w + x) {
                    *i = 0.0;
                }
            }
        }
    }
    let mut rays = Vec::with_capacity(w * h);
    for y in 0..h {
        for x in 0..w {
            rays.push(cam.ray((x as f64 + 0.5) * cell, (y as f64 + 0.5) * cell));
        }
    }
    let data = f.re.iter().zip(&f.im).map(|(r, i)| [*r, *i]).collect();
    Some(Level { cell, edges: Edges { width: w, height: h, data }, rays })
}

/// A level's cells of `alpha` radians: `alpha · f` pixels (at least one).
fn cell_of(alpha: f64, cam: &Camera) -> f64 {
    (alpha * cam.f).max(1.0)
}

/// How many cells of `cell` pixels a frame's level has across and down; `None` for fewer than four each way.
fn level_size(cam: &Camera, cell: f64) -> Option<(usize, usize)> {
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)] // positive, bounded by the frame's size
    let (w, h) = ((cam.width as f64 / cell).floor() as usize, (cam.height as f64 / cell).floor() as usize);
    (w >= 4 && h >= 4).then_some((w, h))
}

/// A frame ready for stitching.
struct Prepared<'a> {
    frame: Frame<'a>,
    cam: Camera,
    /// Edge levels, coarsest first (one per search level; `None` where the frame is too small for it).
    levels: Vec<Option<Level>>,
}

/// Edge agreement of frame `b` turned by `q` into frame `a`'s camera (`d_a = q · d_b`), on level `k`, and their
/// overlap as a share of the smaller frame.
fn agreement(a: &Prepared, b: &Prepared, k: usize, q: &M3) -> (f32, f32) {
    let (Some(Some(la)), Some(Some(lb))) = (a.levels.get(k), b.levels.get(k)) else {
        return (0.0, 0.0);
    };
    let (mut num, mut na, mut nb) = (0.0f64, 0.0f64, 0.0f64);
    let mut inside = 0usize;
    for (i, d) in lb.rays.iter().enumerate() {
        let Some((u, v)) = a.cam.project(q.apply(*d)) else { continue };
        #[allow(clippy::cast_possible_truncation)]
        let (x, y) = ((u / la.cell) as f32, (v / la.cell) as f32);
        let Some([ar, ai]) = la.edges.sample(x, y) else { continue };
        inside += 1;
        let [br, bi] = lb.edges.data.get(i).copied().unwrap_or([0.0; 2]);
        num += f64::from(ar * br + ai * bi);
        na += f64::from(ar * ar + ai * ai);
        nb += f64::from(br * br + bi * bi);
    }
    // Compared as angles (as solid angles at the frames' centres): a small frame's cells may be coarser than the
    // level's (a cell is at least a pixel), so counting cells would compare unlike things.
    let cell_area = |l: &Level, cam: &Camera| (l.cell / cam.f).powi(2);
    let area = |l: &Level, cam: &Camera| l.rays.len() as f64 * cell_area(l, cam);
    let smaller = area(la, &a.cam).min(area(lb, &b.cam));
    // Measured from both frames (b's cells within a's, a's within b's) and the two taken together: the same either
    // way round, however unlike their cells.
    let back = q.t();
    #[allow(clippy::cast_possible_truncation)]
    let inside_b = la
        .rays
        .iter()
        .filter(|d| b.cam.project(back.apply(**d)).is_some_and(|(u, v)| lb.edges.sample((u / lb.cell) as f32, (v / lb.cell) as f32).is_some()))
        .count();
    let shared = (inside as f64 * cell_area(lb, &b.cam) + inside_b as f64 * cell_area(la, &a.cam)) / 2.0;
    #[allow(clippy::cast_possible_truncation)]
    let overlap = if smaller > 0.0 { (shared / smaller).min(1.0) as f32 } else { 0.0 };
    let d = (na * nb).sqrt();
    #[allow(clippy::cast_possible_truncation)]
    let score = if d > 1e-12 { (num / d) as f32 } else { 0.0 };
    (score, overlap)
}

/// A registration: `d_a = q · d_b`.
#[derive(Debug, Clone, Copy)]
struct Found {
    q: M3,
    score: f32,
    overlap: f32,
    /// The next-best distinct match's score, as a share of this one's (searches from scratch).
    runner_up: Option<f32>,
    /// How far ahead of it this one scored, on the level where they were compared.
    lead: Option<f32>,
}

/// The search levels' cell angles, coarsest first (radians per cell).
fn level_angles(cams: &[Camera]) -> Vec<f64> {
    let widest = cams.iter().map(|c| c.hfov.max(c.vfov)).fold(0.0f64, f64::max);
    let finest = cams.iter().map(|c| c.hfov / c.width as f64).fold(0.0f64, f64::max).max(widest / FINE_CELLS);
    let mut angles = vec![widest / COARSE_CELLS];
    while let Some(&last) = angles.last() {
        if last <= finest * 1.01 || angles.len() >= 8 {
            break;
        }
        angles.push((last / 2.0).max(finest));
    }
    angles
}

/// Refines `start` (`d_a = q · d_b`) on levels `levels` by turning frame `b` while the agreement improves: right and
/// left, up and down, and about the middle of the overlap (so a roll doesn't move the overlap, which a roll about
/// `b`'s centre would, and the three stay apart). The step halves after each level and twice more on the last one
/// there is.
fn refine(
    a: &Prepared,
    b: &Prepared,
    angles: &[f64],
    levels: std::ops::Range<usize>,
    start: M3,
    min_overlap: f32,
    cancel: &AtomicBool,
) -> Option<Found> {
    let mut q = start;
    let mut best = (f32::MIN, 0.0f32);
    let last = angles.len().saturating_sub(1);
    let forward = V3::new(0.0, 0.0, 1.0);
    for (k, &alpha) in angles.iter().enumerate().take(levels.end).skip(levels.start) {
        if cancel.load(Ordering::Relaxed) {
            return None;
        }
        let rounds = if k == last { 3 } else { 1 };
        let eval = |q: &M3| {
            if rolled_too_far(q) {
                return (f32::MIN, 0.0);
            }
            let (s, o) = agreement(a, b, k, q);
            if o < min_overlap { (f32::MIN, o) } else { (s, o) }
        };
        best = eval(&q);
        let mut step = alpha;
        for _ in 0..rounds {
            for _ in 0..24 {
                // The overlap's middle, between the two optical axes (in `a`'s camera), and how far from it the
                // frames' far edges lie: a roll by this step moves them by about one step.
                let middle = forward.plus(q.apply(forward)).unit().unwrap_or(forward);
                let reach = (a.cam.hfov.max(b.cam.hfov) / 2.0).max(1e-3);
                let roll_step = step / reach;
                // The best of the moves from here (whatever order they are tried in).
                let mut next: Option<((f32, f32), M3)> = None;
                for (i, j, l) in moves() {
                    let turn = M3::yaw(i * step).mul(&M3::pitch(j * step)).mul(&about(middle, l * roll_step));
                    let candidate = turn.mul(&q);
                    let s = eval(&candidate);
                    if s.0 > next.map_or(best.0, |(n, _)| n.0) {
                        next = Some((s, candidate));
                    }
                }
                let Some((s, candidate)) = next else { break };
                best = s;
                q = candidate;
            }
            step /= 2.0;
        }
    }
    (best.0 > f32::MIN).then_some(Found { q, score: best.0, overlap: best.1, runner_up: None, lead: None })
}

/// The steps tried from a rotation: every combination of a turn right or left, up or down and about the overlap's
/// middle (diagonal ones too: the agreement often rises along a diagonal only).
fn moves() -> impl Iterator<Item = (f64, f64, f64)> {
    let unit = [-1.0, 0.0, 1.0];
    unit.into_iter()
        .flat_map(move |i| unit.into_iter().flat_map(move |j| unit.into_iter().map(move |l| (i, j, l))))
        .filter(|&(i, j, l)| (i, j, l) != (0.0, 0.0, 0.0))
}

/// Whether rotation `q` between two frames rolls one against the other more than a camera turned about the vertical
/// does. Turning by Δ about a vertical that a camera pitched by p sees tilted by p is a rotation about its (0, cos p,
/// sin p): its roll part (about the optical axis) is the turn part times tan p. So the roll part may be up to the
/// turn part times tan(45°), and 5° more for a hand that rolls the camera (a pitch between frames, about x, adds
/// nothing).
fn rolled_too_far(q: &M3) -> bool {
    let Quat([w, x, y, z]) = Quat::from_m3(q);
    let half = (x * x + y * y + z * z).sqrt();
    if half < 1e-12 {
        return false;
    }
    let angle = 2.0 * half.atan2(w.abs());
    let sign = if w < 0.0 { -1.0 } else { 1.0 };
    let (turn, roll) = (sign * y / half * angle, sign * z / half * angle);
    roll.abs() > MAX_ROLL + turn.abs() * MAX_PITCH.tan()
}

/// Turning by `angle` radians about unit `axis`.
fn about(axis: V3, angle: f64) -> M3 {
    let (s, c) = (angle / 2.0).sin_cos();
    Quat([c, axis.x * s, axis.y * s, axis.z * s]).normalised().map_or(M3::IDENTITY, Quat::to_m3)
}

/// Registers frame `b` against frame `a` from scratch: every turn on the coarsest level both have that leaves them
/// overlapping, then the three best distinct ones refined.
fn register(a: &Prepared, b: &Prepared, angles: &[f64], min_overlap: f32, cancel: &AtomicBool) -> Option<Found> {
    // The coarsest level both frames have (a narrow frame has none of the coarsest cells).
    let base = (0..angles.len()).find(|&k| matches!((a.levels.get(k), b.levels.get(k)), (Some(Some(_)), Some(Some(_)))))?;
    let yaw_range = (a.cam.hfov + b.cam.hfov) / 2.0;
    let pitch_range = (a.cam.vfov + b.cam.vfov) / 2.0;
    // Turns a cell apart, or farther apart where that would be too many to try.
    let alpha = angles.get(base)?.max(yaw_range.max(pitch_range) / MAX_SEARCH_STEPS);
    #[allow(clippy::cast_possible_truncation)]
    let (ny, np) = ((yaw_range / alpha).ceil() as i64, (pitch_range / alpha).ceil() as i64);
    let mut found: Vec<(f32, f64, f64)> = Vec::new();
    for j in -np..=np {
        if cancel.load(Ordering::Relaxed) {
            return None;
        }
        for i in -ny..=ny {
            let (y, p) = (i as f64 * alpha, j as f64 * alpha);
            let (s, o) = agreement(a, b, base, &M3::ypr(y, p, 0.0));
            if o >= min_overlap {
                found.push((s, y, p));
            }
        }
    }
    found.sort_by(|x, y| y.0.total_cmp(&x.0));
    let mut starts: Vec<(f64, f64)> = Vec::new();
    for &(_, y, p) in &found {
        if starts.iter().all(|&(sy, sp)| (sy - y).abs() > 2.5 * alpha || (sp - p).abs() > 2.5 * alpha) {
            starts.push((y, p));
        }
        if starts.len() == 3 {
            break;
        }
    }
    // The starts compared after the next level (or the only one); the best refined on the rest, the best other one
    // kept as the runner-up.
    let split = base + (angles.len() - base).saturating_sub(1).clamp(1, 2);
    let rest = if split >= angles.len() { base } else { split };
    let mut tried: Vec<Found> =
        starts.into_iter().filter_map(|(y, p)| refine(a, b, angles, base..split, M3::ypr(y, p, 0.0), min_overlap, cancel)).collect();
    tried.sort_by(|x, y| y.score.total_cmp(&x.score));
    let best = *tried.first()?;
    let apart = 2.5 * angles.get(base + 1).copied().unwrap_or(alpha);
    let centre = |q: &M3| q.apply(V3::new(0.0, 0.0, 1.0));
    let second = tried.iter().skip(1).find(|f| centre(&f.q).dot(centre(&best.q)).clamp(-1.0, 1.0).acos() > apart);
    let (runner_up, lead) = (second.map(|f| f.score / best.score.max(1e-6)), second.map(|f| best.score - f.score));
    refine(a, b, angles, rest..angles.len(), best.q, min_overlap, cancel).map(|f| Found { runner_up, lead, ..f })
}

/// Re-registers two frames from a predicted rotation (`d_a = q · d_b`).
fn confirm(a: &Prepared, b: &Prepared, angles: &[f64], q: &M3, min_overlap: f32, cancel: &AtomicBool) -> Option<Found> {
    refine(a, b, angles, 0..angles.len(), *q, min_overlap, cancel)
}

/// An accepted registration between frames `a` and `b` (indices among the prepared frames).
#[derive(Debug, Clone, Copy)]
struct Edge {
    a: usize,
    b: usize,
    found: Found,
}

/// The frames connected to `root` by `edges`.
fn component(n: usize, root: usize, edges: &[Edge]) -> Vec<bool> {
    let mut seen = vec![false; n];
    if let Some(s) = seen.get_mut(root) {
        *s = true;
    }
    let mut changed = true;
    while changed {
        changed = false;
        for e in edges {
            let (sa, sb) = (seen.get(e.a).copied().unwrap_or(false), seen.get(e.b).copied().unwrap_or(false));
            if sa != sb {
                for i in [e.a, e.b] {
                    if let Some(s) = seen.get_mut(i) {
                        *s = true;
                    }
                }
                changed = true;
            }
        }
    }
    seen
}

/// The pairs that agree with each other: consecutive ones first (the order the frames were shot), then the others
/// by score. A pair that closes a loop of pairs already kept is kept only if its rotation agrees with theirs around
/// the loop, within `limit` plus a share of the turning along it (for drift). Returns the kept pairs and the dropped
/// ones with how far they disagree, radians.
fn select(n: usize, edges: &[Edge], limit: f64) -> (Vec<Edge>, Vec<(Edge, f64)>) {
    let mut order: Vec<&Edge> = edges.iter().collect();
    order.sort_by(|x, y| {
        let (cx, cy) = (x.a.abs_diff(x.b) == 1, y.a.abs_diff(y.b) == 1);
        cy.cmp(&cx).then(y.found.score.total_cmp(&x.found.score))
    });
    let (mut kept, mut dropped): (Vec<Edge>, Vec<(Edge, f64)>) = (Vec::new(), Vec::new());
    for e in order {
        match path_rotation(n, &kept, e.a, e.b) {
            Some((q, turn)) => {
                let err = q.t().mul(&e.found.q).angle();
                if err <= limit + LOOP_DRIFT * turn {
                    kept.push(*e);
                } else {
                    dropped.push((*e, err));
                }
            }
            None => kept.push(*e),
        }
    }
    (kept, dropped)
}

/// The rotation from frame `a` to frame `b` (`d_a = q · d_b`) along `edges`, and the turning along the way, radians;
/// `None` when they aren't connected.
fn path_rotation(n: usize, edges: &[Edge], a: usize, b: usize) -> Option<(M3, f64)> {
    let mut at: Vec<Option<(M3, f64)>> = vec![None; n];
    *at.get_mut(a)? = Some((M3::IDENTITY, 0.0));
    let mut grew = true;
    while grew && at.get(b).is_some_and(Option::is_none) {
        grew = false;
        for e in edges {
            let (ra, rb) = (at.get(e.a).copied().flatten(), at.get(e.b).copied().flatten());
            let turn = e.found.q.angle();
            let next = match (ra, rb) {
                (Some((r, t)), None) => Some((e.b, (r.mul(&e.found.q), t + turn))),
                (None, Some((r, t))) => Some((e.a, (r.mul(&e.found.q.t()), t + turn))),
                _ => None,
            };
            if let Some((i, v)) = next
                && let Some(slot) = at.get_mut(i)
            {
                *slot = Some(v);
                grew = true;
            }
        }
    }
    at.get(b).copied().flatten()
}

/// One rotation per frame (camera to world) from the accepted pairs: a spanning tree from `root`, then rotation
/// averaging. Frames outside `root`'s component keep the identity.
fn solve(n: usize, root: usize, edges: &[Edge], cancel: &AtomicBool) -> Vec<M3> {
    let mut r = vec![M3::IDENTITY; n];
    let mut placed = vec![false; n];
    if let Some(p) = placed.get_mut(root) {
        *p = true;
    }
    // Spanning tree, best pairs first.
    let mut order: Vec<&Edge> = edges.iter().collect();
    order.sort_by(|x, y| y.found.score.total_cmp(&x.found.score));
    let mut grew = true;
    while grew {
        grew = false;
        for e in &order {
            let (pa, pb) = (placed.get(e.a).copied().unwrap_or(false), placed.get(e.b).copied().unwrap_or(false));
            if pa == pb {
                continue;
            }
            let (ra, rb) = (r.get(e.a).copied().unwrap_or(M3::IDENTITY), r.get(e.b).copied().unwrap_or(M3::IDENTITY));
            // R_b = R_a · Q, R_a = R_b · Qᵀ.
            let (to, value) = if pa { (e.b, ra.mul(&e.found.q)) } else { (e.a, rb.mul(&e.found.q.t())) };
            if let (Some(slot), Some(p)) = (r.get_mut(to), placed.get_mut(to)) {
                *slot = value;
                *p = true;
            }
            grew = true;
            break;
        }
    }
    // Averaging: each frame moves to the weighted mean of what its pairs say.
    for _ in 0..MAX_SOLVE_ROUNDS {
        if cancel.load(Ordering::Relaxed) {
            break;
        }
        let mut largest = 0.0f64;
        for i in 0..n {
            if i == root || !placed.get(i).copied().unwrap_or(false) {
                continue;
            }
            let Some(current) = r.get(i).copied() else { continue };
            let cq = Quat::from_m3(&current);
            let mut sum = [0.0f64; 4];
            for e in edges {
                let estimate = if e.a == i {
                    r.get(e.b).map(|rb| rb.mul(&e.found.q.t()))
                } else if e.b == i {
                    r.get(e.a).map(|ra| ra.mul(&e.found.q))
                } else {
                    None
                };
                let Some(m) = estimate else { continue };
                let q = Quat::from_m3(&m);
                let w = f64::from(e.found.score.max(0.01)) * if q.dot(cq) < 0.0 { -1.0 } else { 1.0 };
                for (s, v) in sum.iter_mut().zip(q.0) {
                    *s += w * v;
                }
            }
            if let Some(mean) = Quat(sum).normalised() {
                let m = mean.to_m3();
                largest = largest.max(current.t().mul(&m).angle());
                if let Some(slot) = r.get_mut(i) {
                    *slot = m;
                }
            }
        }
        if largest < 1e-7 {
            break;
        }
    }
    r
}

/// A full circle the frames close: how far their turns round it add up, radians (about 2π: off by as much as the
/// field of view is), and whether the pair closing it was kept (it agrees with the way round).
#[derive(Debug, Clone, Copy)]
struct Circle {
    turning: f64,
    kept: bool,
}

/// How far `w` turns about the unit vector `up`, radians (counter-clockwise looking down `up`, signed).
fn turn_about(w: &M3, up: V3) -> f64 {
    let side = up.cross(V3::new(1.0, 0.0, 0.0)).unit().or_else(|| up.cross(V3::new(0.0, 0.0, 1.0)).unit());
    let Some(h) = side else { return 0.0 };
    let t = w.apply(h);
    let t = t.plus(up.scaled(-t.dot(up)));
    h.cross(t).dot(up).atan2(h.dot(t))
}

/// The full circle the frames close, if they close one: going along the chain of pairs of frames given one after
/// the other (`kept` ones, as shot), then back by a pair across the chain's ends (`closing`, kept or not: a field of
/// view off makes it disagree with the way round), each pair's turn taken about the vertical `up` (with the frames'
/// rotations `rot`: a camera pitched up or down turns about the vertical, not about its own up). A way round adds up
/// to about 2π; a loop that doesn't go round to about 0. Only pairs between frames placed (`joined`) count; a kept
/// closing pair before one dropped, then the best-scored.
fn circle_turning(n: usize, kept: &[Edge], closing: &[Edge], rot: &[M3], up: V3, joined: &[bool]) -> Option<Circle> {
    let placed = |e: &&Edge| joined.get(e.a).copied().unwrap_or(false) && joined.get(e.b).copied().unwrap_or(false);
    // A pair's turn from `a` to `b` about the vertical, as it measured it.
    let turn = |e: &Edge| -> Option<f64> {
        let ra = rot.get(e.a)?;
        Some(turn_about(&ra.mul(&e.found.q).mul(&ra.t()), up))
    };
    let chain: Vec<&Edge> = kept.iter().filter(placed).filter(|e| e.a.abs_diff(e.b) == 1).collect();
    let mut found: Option<(bool, f32, Circle)> = None;
    for c in closing.iter().filter(placed).filter(|e| e.a.abs_diff(e.b) > 1) {
        let (lo, hi) = (c.a.min(c.b), c.a.max(c.b));
        // Along the chain from `lo` to `hi`, every link there.
        let mut along = 0.0;
        let mut whole = true;
        for i in lo..hi {
            match chain.iter().find(|e| e.a.min(e.b) == i && e.a.max(e.b) == i + 1).and_then(|e| Some((e, turn(e)?))) {
                Some((e, t)) => along += if e.a == i { t } else { -t },
                None => {
                    whole = false;
                    break;
                }
            }
        }
        let Some(back) = turn(c).filter(|_| whole && hi < n) else { continue };
        // Back from `hi` to `lo` by the pair itself.
        let round = (along - if c.a == lo { back } else { -back }).abs();
        let kept = kept.iter().any(|e| (e.a, e.b) == (c.a, c.b));
        // Round once, as far off 360° as a field of view may be refined by (a pair across the chain elsewhere goes round
        // by as much as lies between its frames, or by none).
        let share = round / std::f64::consts::TAU;
        if share >= 1.0 / FOV_REFINE_RANGE.1
            && share <= 1.0 / FOV_REFINE_RANGE.0
            && found.is_none_or(|(k, score, _)| (kept, c.found.score) > (k, score))
        {
            found = Some((kept, c.found.score, Circle { turning: round, kept }));
        }
    }
    found.map(|(_, _, c)| c)
}

// ---------------------------------------------------------------------------------------------------------------
// The panorama.

fn lon_lat(w: V3) -> (f64, f64) {
    (w.x.atan2(w.z), (-w.y).atan2((w.x * w.x + w.z * w.z).sqrt()))
}

fn direction(lon: f64, lat: f64) -> V3 {
    let (sl, cl) = lon.sin_cos();
    let (sb, cb) = lat.sin_cos();
    V3::new(cb * sl, -sb, cb * cl)
}

fn wrap(a: f64) -> f64 {
    let t = std::f64::consts::TAU;
    let r = a.rem_euclid(t);
    if r > std::f64::consts::PI { r - t } else { r }
}

/// A frame's footprint: its centre's longitude, how far its edges reach left and right of it, and its latitudes,
/// radians.
struct Footprint {
    lon: f64,
    left: f64,
    right: f64,
    lat: (f64, f64),
}

fn footprint(cam: &Camera, r: &M3) -> Footprint {
    let (lon, _) = lon_lat(r.apply(V3::new(0.0, 0.0, 1.0)));
    let (w, h) = (cam.width as f64, cam.height as f64);
    let mut fp = Footprint { lon, left: 0.0, right: 0.0, lat: (f64::MAX, f64::MIN) };
    let n = 16;
    for i in 0..=n {
        let t = f64::from(i) / f64::from(n);
        for (u, v) in [(t * w, 0.0), (t * w, h), (0.0, t * h), (w, t * h)] {
            let (lo, la) = lon_lat(r.apply(cam.ray(u, v)));
            let d = wrap(lo - lon);
            fp.left = fp.left.min(d);
            fp.right = fp.right.max(d);
            fp.lat = (fp.lat.0.min(la), fp.lat.1.max(la));
        }
    }
    // A frame looking at a pole covers every longitude.
    let up = r.apply(V3::new(0.0, 0.0, 1.0));
    if (-up.y).asin().abs() + cam.vfov / 2.0 >= std::f64::consts::FRAC_PI_2 {
        fp.left = -std::f64::consts::PI;
        fp.right = std::f64::consts::PI;
    }
    fp
}

/// The longitudes the footprints cover: the first one's start and the span, and whether they go all the way round.
fn coverage(fps: &[&Footprint], start_at: f64) -> (f64, f64, bool) {
    const BINS: usize = 3600;
    let bin = std::f64::consts::TAU / BINS as f64;
    let mut covered = vec![false; BINS];
    for fp in fps {
        let mut a = fp.lon + fp.left;
        while a <= fp.lon + fp.right {
            #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)] // rem_euclid is non-negative
            let i = ((a.rem_euclid(std::f64::consts::TAU) / bin) as usize).min(BINS - 1);
            if let Some(c) = covered.get_mut(i) {
                *c = true;
            }
            a += bin / 2.0;
        }
    }
    if covered.iter().all(|c| *c) {
        return (start_at, std::f64::consts::TAU, true);
    }
    // The largest gap, going round; the panorama starts where it ends.
    let (mut best_len, mut best_end, mut run) = (0usize, 0usize, 0usize);
    for k in 0..2 * BINS {
        if covered.get(k % BINS).copied().unwrap_or(false) {
            run = 0;
        } else {
            run += 1;
            if run > best_len && run <= BINS {
                best_len = run;
                best_end = (k + 1) % BINS;
            }
        }
    }
    let start = best_end as f64 * bin;
    (start, std::f64::consts::TAU - best_len as f64 * bin, false)
}

fn percentile(sorted: &[f32], p: f64) -> f32 {
    if sorted.is_empty() {
        return f32::NAN;
    }
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)] // 0..len
    let i = (((sorted.len() - 1) as f64) * p).round() as usize;
    sorted.get(i).copied().unwrap_or(f32::NAN)
}

/// How the temperatures of frames `a` and `b` differ where both measured, given `d_a = q · d_b`.
fn disagreement(a: &Prepared, b: &Prepared, q: &M3) -> Option<Disagreement> {
    let tb = b.frame.thermogram;
    let ta = a.frame.thermogram;
    let stride = ((tb.width() * tb.height()) as f64 / 40_000.0).sqrt().ceil().max(1.0);
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let step = stride as usize;
    let mut diffs = Vec::new();
    for y in (0..tb.height()).step_by(step) {
        for x in (0..tb.width()).step_by(step) {
            let Some(vb) = tb.at(x, y) else { continue };
            let Some((u, v)) = a.cam.pixel(q.apply(b.cam.ray(x as f64 + 0.5, y as f64 + 0.5))) else { continue };
            if let Some(va) = ta.at(u, v) {
                diffs.push((va - vb).abs());
            }
        }
    }
    if diffs.is_empty() {
        return None;
    }
    diffs.sort_by(f32::total_cmp);
    Some(Disagreement {
        median_k: percentile(&diffs, 0.5),
        p95_k: percentile(&diffs, 0.95),
        max_k: diffs.last().copied().unwrap_or(f32::NAN),
        samples: diffs.len(),
    })
}

/// Notes a registration of frames `a` and `b`: tried, reported, and joined when good enough.
#[allow(clippy::too_many_arguments)]
fn record(
    prepared: &[Prepared],
    tried: &mut [bool],
    min_overlap: f32,
    (a, b): (usize, usize),
    found: Option<Found>,
    pairs: &mut Vec<Pair>,
    edges: &mut Vec<Edge>,
) {
    let n = prepared.len();
    for k in [a * n + b, b * n + a] {
        if let Some(t) = tried.get_mut(k) {
            *t = true;
        }
    }
    let (score, overlap, runner_up, lead) = found.map_or((0.0, 0.0, None, None), |f| (f.score, f.overlap, f.runner_up, f.lead));
    let disagreement = match (found, prepared.get(a), prepared.get(b)) {
        (Some(f), Some(pa), Some(pb)) => disagreement(pa, pb, &f.q),
        _ => None,
    };
    // A match pressed against the least overlap allowed is what chance agreement looks like: the search shrank the
    // overlap as far as it could.
    let accepted = found.is_some_and(|f| f.score >= MIN_SCORE && f.overlap >= min_overlap + BOUNDARY)
        && clear_of_runner_up(runner_up, lead)
        && disagreement.is_some_and(|d| d.median_k <= MAX_DISAGREEMENT_K);
    pairs.push(Pair { a, b, score, overlap, runner_up, lead, accepted, residual_deg: None, disagreement });
    if let (true, Some(found)) = (accepted, found) {
        edges.push(Edge { a, b, found });
    }
}

fn fov_of(f: &Frame, opts: &Options) -> Result<f64> {
    let fov = opts
        .fov_deg
        .or(f.thermogram.metadata.field_of_view_deg)
        .ok_or_else(|| Error::Unsupported(format!("{} doesn't say its field of view: give it (fov, in degrees)", f.name)))?;
    if !(fov.is_finite() && fov >= FOV_RANGE.0 && fov <= FOV_RANGE.1) {
        return Err(Error::Unsupported(format!("a field of view of {fov}° (for {}) is outside {}–{}°", f.name, FOV_RANGE.0, FOV_RANGE.1)));
    }
    Ok(f64::from(fov))
}

/// Which way is up, for frames turned by `rot`: the axis the frames' horizontal (their x axis) is most nearly
/// perpendicular to, as a camera turned about the vertical keeps its x axis level however it is pitched. That axis is
/// the one where the x axes' spread is least, found when they spread wide enough (a sweep of some 40° or more); for a
/// narrower one, the frames' mean "up". Either way on the side of the frames' mean "up".
fn vertical(rot: &[M3]) -> V3 {
    let camera_up = V3::new(0.0, -1.0, 0.0);
    let mean_up = rot.iter().fold(V3::new(0.0, 0.0, 0.0), |s, r| s.plus(r.apply(camera_up))).unit().unwrap_or(camera_up);
    let xs: Vec<V3> = rot.iter().map(|r| r.apply(V3::new(1.0, 0.0, 0.0))).collect();
    if xs.len() < 2 {
        return mean_up;
    }
    // S = Σ x xᵀ; its eigenvalues add up to n. The largest one's axis by power iteration, then the smallest's as
    // the largest of (n·I − S) restricted to the plane across the first.
    let n = xs.len() as f64;
    let s_mul = |v: V3| xs.iter().fold(V3::new(0.0, 0.0, 0.0), |acc, x| acc.plus(x.scaled(x.dot(v))));
    let power = |start: V3, step: &dyn Fn(V3) -> V3| {
        let mut v = start;
        for _ in 0..200 {
            match step(v).unit() {
                Some(next) => v = next,
                None => break,
            }
        }
        v
    };
    let along = xs.iter().fold(V3::new(0.0, 0.0, 0.0), |acc, x| acc.plus(*x)).unit().unwrap_or(V3::new(1.0, 0.0, 0.0));
    let big = power(along, &|v| s_mul(v));
    let across = |v: V3| v.plus(big.scaled(-big.dot(v)));
    let small = power(across(mean_up).unit().unwrap_or(mean_up), &|v| across(v.scaled(n).plus(s_mul(v).scaled(-1.0))));
    let (l_big, l_small) = (big.dot(s_mul(big)), small.dot(s_mul(small)));
    let l_mid = n - l_big - l_small;
    if l_mid / n < 0.1 {
        return mean_up;
    }
    if small.dot(mean_up) < 0.0 { small.scaled(-1.0) } else { small }
}

/// Joins `frames`, shot from one standpoint, into a panorama (see the module's description). The frames are paired
/// in the order given first, so a burst is best given in the order it was shot. Returns `Err` when fewer than two
/// frames can be joined, a frame's field of view is unknown or out of range, or `cancel` is set.
pub fn stitch(frames: &[Frame], opts: &Options, cancel: &AtomicBool) -> Result<Panorama> {
    let mut opts = *opts;
    let mut fit = None;
    if opts.estimate_distortion {
        let found = estimate_distortion(frames, &opts, cancel)?;
        opts.distortion = Some(found.corner as f32);
        fit = Some(found);
    }
    let mut p = stitch_refined(frames, &opts, cancel)?;
    p.report.distortion_fit = fit;
    Ok(p)
}

/// The lens distortion that makes the frames' edges agree best where they overlap: the pairs kept stitching with the
/// one started from (`opts.distortion`, or none) matched again from where they were found at the two finest levels,
/// with each distortion tried, every [`DISTORTION_STEP`] up to [`MAX_DISTORTION`] either way, then about the best.
fn estimate_distortion(frames: &[Frame], opts: &Options, cancel: &AtomicBool) -> Result<DistortionFit> {
    let (_, _, kept) = stitch_kept(frames, opts, cancel)?;
    // Only the finest levels: a distortion of a few hundredths shows in the frames' last pixels, not in coarse cells.
    let fine = kept.angles.len().saturating_sub(2)..kept.angles.len();
    let stopped = || Error::Unsupported("stitching stopped".to_owned());
    let score = |corner: f64| -> Result<f64> {
        let mut prepared = Vec::with_capacity(frames.len());
        for (f, c) in frames.iter().zip(&kept.cams) {
            if cancel.load(Ordering::Relaxed) {
                return Err(stopped());
            }
            let cam = c.with_distortion(corner);
            let levels = kept
                .angles
                .iter()
                .enumerate()
                .map(|(i, a)| if fine.contains(&i) { level(f.thermogram, &cam, cell_of(*a, &cam)) } else { None })
                .collect();
            prepared.push(Prepared { frame: *f, cam, levels });
        }
        let mut total = 0.0;
        for e in &kept.edges {
            let (Some(pa), Some(pb)) = (prepared.get(e.a), prepared.get(e.b)) else { continue };
            let found = refine(pa, pb, &kept.angles, fine.clone(), e.found.q, opts.min_overlap, cancel);
            if cancel.load(Ordering::Relaxed) {
                return Err(stopped());
            }
            total += found.map_or(0.0, |f| f64::from(f.score));
        }
        Ok(total / kept.edges.len().max(1) as f64)
    };
    // Every other step first, then the steps either side of the best, then the top of the parabola through the best
    // and its neighbours.
    let mut tried: Vec<(f64, f64)> = Vec::new();
    let score_at = |corner: f64, tried: &mut Vec<(f64, f64)>| -> Result<f64> {
        if let Some(t) = tried.iter().find(|t| (t.0 - corner).abs() < 1e-9) {
            return Ok(t.1);
        }
        let s = score(corner)?;
        tried.push((corner, s));
        Ok(s)
    };
    #[allow(clippy::cast_possible_truncation)] // a few steps
    let steps = (MAX_DISTORTION / DISTORTION_STEP).round() as i32;
    for k in (-steps..=steps).filter(|k| k % 2 == 0) {
        score_at(f64::from(k) * DISTORTION_STEP, &mut tried)?;
    }
    // The best agreement; of those agreeing alike, the least distortion (frames that agree as well however their
    // lens is taken need none).
    let best = |tried: &[(f64, f64)]| {
        tried.iter().copied().fold((0.0f64, f64::MIN), |b, t| if t.1 > b.1 || (t.1 == b.1 && t.0.abs() < b.0.abs()) { t } else { b })
    };
    let coarse = best(&tried);
    for c in [coarse.0 - DISTORTION_STEP, coarse.0 + DISTORTION_STEP] {
        if c.abs() <= MAX_DISTORTION + 1e-9 {
            score_at(c, &mut tried)?;
        }
    }
    let mut found = best(&tried);
    let at = |tried: &[(f64, f64)], c: f64| tried.iter().find(|t| (t.0 - c).abs() < 1e-9).map(|t| t.1);
    if let (Some(lo), Some(hi)) = (at(&tried, found.0 - DISTORTION_STEP), at(&tried, found.0 + DISTORTION_STEP)) {
        let curve = lo - 2.0 * found.1 + hi;
        if curve < 0.0 {
            let c = (found.0 - DISTORTION_STEP / 2.0 * (hi - lo) / curve).clamp(found.0 - DISTORTION_STEP, found.0 + DISTORTION_STEP);
            let s = score_at(c, &mut tried)?;
            if s > found.1 {
                found = (c, s);
            }
        }
    }
    let without = at(&tried, 0.0).unwrap_or(f64::NAN);
    Ok(DistortionFit { corner: found.0, score_without: without, score_with: found.1 })
}

/// [`stitch`] with the distortion settled: refining the field of view when asked to.
fn stitch_refined(frames: &[Frame], opts: &Options, cancel: &AtomicBool) -> Result<Panorama> {
    if !opts.refine_fov {
        return stitch_once(frames, opts, cancel).map(|(p, _)| p);
    }
    // Started from the field of view given, else the one the files share.
    let shared = frames
        .first()
        .and_then(|f| f.thermogram.metadata.field_of_view_deg)
        .filter(|first| frames.iter().all(|f| f.thermogram.metadata.field_of_view_deg.is_some_and(|v| (v - first).abs() < 1e-3)));
    let given = opts.fov_deg.or(shared).ok_or_else(|| {
        Error::Unsupported("refining the field of view starts from one: give it (fov, in degrees), as the frames' files don't share one".to_owned())
    })?;
    let at = |fov: f64| Options { fov_deg: Some(fov as f32), ..*opts };
    let given = f64::from(given);
    let (first, circle) = stitch_once(frames, &at(given), cancel)?;
    let Some(circle) = circle else {
        return Ok(not_refined(
            first,
            "the frames placed don't close a full circle (frames given in the order shot, the last overlapping the first)",
        ));
    };
    refine_rounds(given, first, circle, |fov| stitch_once(frames, &at(fov), cancel), cancel)
}

/// Refining the field of view from the first stitching (at `given`, closing `circle`), each further one made by
/// `once` at the field of view proposed.
fn refine_rounds(
    given: f64,
    first: Panorama,
    circle: Circle,
    mut once: impl FnMut(f64) -> Result<(Panorama, Option<Circle>)>,
    cancel: &AtomicBool,
) -> Result<Panorama> {
    let started = circle.turning;
    // The last stitching whose circle closed with its closing pair kept (it agrees with the way round), at its field
    // of view and which stitching it was; else the first, at the one started from.
    let (mut good, fallback): (Option<(Panorama, f64, usize)>, Option<Panorama>) =
        if circle.kept { (Some((first, given, 1)), None) } else { (None, Some(first)) };
    let (mut fov, mut turned, mut settled, mut done) = (given, started, false, 1usize);
    let mut why = None;
    while done <= MAX_FOV_ROUNDS {
        let next = fov * std::f64::consts::TAU / turned;
        if (next - fov).abs() < FOV_SETTLED {
            settled = true;
            break;
        }
        let ratio = next / given;
        if !(next.is_finite() && (FOV_REFINE_RANGE.0..=FOV_REFINE_RANGE.1).contains(&ratio))
            || next < f64::from(FOV_RANGE.0)
            || next > f64::from(FOV_RANGE.1)
        {
            why = Some(format!(
                "the frames' turns round the circle add up to {:.1}° at {fov:.2}°, too far from 360° for a field of view near the {given}° given",
                turned.to_degrees()
            ));
            break;
        }
        fov = next;
        let (p, c) = match once(fov) {
            Ok(r) => r,
            // Stopped: an error, as always; refused at this field of view (one too wide up and down for the frames'
            // shape): the one found so far stays.
            Err(e) if cancel.load(Ordering::Relaxed) => return Err(e),
            Err(e) => {
                why = Some(format!("stitching at {fov:.2}° was refused: {e}"));
                break;
            }
        };
        done += 1;
        let Some(c) = c else {
            why = Some(format!("the circle no longer closed at {fov:.2}°"));
            break;
        };
        turned = c.turning;
        if c.kept {
            good = Some((p, fov, done));
        }
    }
    let Some((mut best, found, at_round)) = good else {
        let why = why.unwrap_or_else(|| "the pair closing the circle never agreed with the way round".to_owned());
        // Without a good one the first wasn't one: it is the fallback.
        return match fallback {
            Some(p) => Ok(not_refined(p, &why)),
            None => Err(Error::Unsupported(why)),
        };
    };
    let mut note = format!(
        "field of view refined from the full circle: {found:.2}° across, from the {given}° given (with which the frames' turns round it added up to {:.1}°)",
        started.to_degrees()
    );
    if at_round < done {
        note.push_str(&format!("; as stitching {at_round} of {done} found it, the last whose closing pair agreed with the way round"));
    }
    match (&why, settled) {
        (Some(w), _) => note.push_str(&format!("; refining stopped: {w}")),
        (None, false) => note.push_str(&format!("; it had not settled after {done} stitchings")),
        (None, true) => {}
    }
    best.report.notes.push(note);
    best.report.fov_refined = Some(FovRefined { given_deg: given, found_deg: found, turning_deg: started.to_degrees() });
    Ok(best)
}

/// `p`, stitched at the field of view started from, with a note saying why it wasn't refined.
fn not_refined(mut p: Panorama, why: &str) -> Panorama {
    p.report.notes.push(format!("the field of view was not refined: {why}"));
    p
}

/// [`stitch`] at one field of view, with how far the frames' turns go round a full circle they close, radians (about
/// 2π: off by as much as the field of view is), if they close one.
fn stitch_once(frames: &[Frame], opts: &Options, cancel: &AtomicBool) -> Result<(Panorama, Option<Circle>)> {
    stitch_kept(frames, opts, cancel).map(|(p, c, _)| (p, c))
}

/// What the pairs kept need to be scored again with another distortion ([`estimate_distortion`]): the frames'
/// cameras, the levels' angles and the pairs.
struct Kept {
    cams: Vec<Camera>,
    angles: Vec<f64>,
    edges: Vec<Edge>,
}

/// [`stitch_once`], with the pairs kept.
fn stitch_kept(frames: &[Frame], opts: &Options, cancel: &AtomicBool) -> Result<(Panorama, Option<Circle>, Kept)> {
    let corner = f64::from(opts.distortion.unwrap_or(0.0));
    // The limit as an f32 gives it (0.15 widens to a little more).
    if !(corner.is_finite() && corner.abs() <= MAX_DISTORTION + 1e-6) {
        return Err(Error::Unsupported(format!("a distortion of {corner} is outside ±{MAX_DISTORTION}")));
    }
    if frames.len() < 2 {
        return Err(Error::Unsupported("a panorama needs at least two frames".to_owned()));
    }
    if frames.len() > MAX_FRAMES {
        return Err(Error::Unsupported(format!("a panorama joins at most {MAX_FRAMES} frames, not {}", frames.len())));
    }
    if !(opts.min_overlap.is_finite() && (0.02..=0.9).contains(&opts.min_overlap)) {
        return Err(Error::Unsupported(format!("a least overlap of {} is outside 0.02–0.9", opts.min_overlap)));
    }
    let stopped = || Error::Unsupported("stitching stopped".to_owned());
    let mut cams = Vec::with_capacity(frames.len());
    for f in frames {
        let t = f.thermogram;
        if t.width() < MIN_SIDE || t.height() < MIN_SIDE {
            return Err(Error::Unsupported(format!("{} is too small to stitch ({}×{} pixels)", f.name, t.width(), t.height())));
        }
        if t.width() > MAX_ASPECT * t.height() || t.height() > MAX_ASPECT * t.width() {
            return Err(Error::Unsupported(format!(
                "{} is {}×{} pixels: frames more than {MAX_ASPECT} times as wide as tall, or as tall as wide, aren't stitched",
                f.name,
                t.width(),
                t.height()
            )));
        }
        if is_panorama(t) {
            return Err(Error::Unsupported(format!("{} is a panorama already: stitch the frames it was made from", f.name)));
        }
        if t.stats().is_none() {
            return Err(Error::Unsupported(format!("{} has no temperatures", f.name)));
        }
        let cam = Camera::new(t.width(), t.height(), fov_of(f, opts)?).with_distortion(corner);
        if cam.vfov.to_degrees() > f64::from(FOV_RANGE.1) {
            return Err(Error::Unsupported(format!(
                "{} would be {:.0}° tall, over {}°: its field of view is too wide for its shape",
                f.name,
                cam.vfov.to_degrees(),
                FOV_RANGE.1
            )));
        }
        cams.push(cam);
    }
    let total = frames.iter().fold(0usize, |n, f| n.saturating_add(f.thermogram.width().saturating_mul(f.thermogram.height())));
    if total > MAX_TOTAL_PIXELS {
        return Err(Error::Unsupported(format!(
            "the frames hold {:.2} million pixels together, over the {:.2} million one panorama takes: give fewer",
            total as f64 / 1e6,
            MAX_TOTAL_PIXELS as f64 / 1e6
        )));
    }
    let mut angles = level_angles(&cams);
    // A frame with none of these levels is too narrow beside the widest to be matched: at the widest frame's
    // finest detail it spans too few cells to be told from anywhere else (a level of its own, finer than the wide
    // frame's pixels, matches by chance).
    for (f, c) in frames.iter().zip(&cams) {
        if !angles.iter().any(|a| level_size(c, cell_of(*a, c)).is_some()) {
            let widest = cams.iter().map(|c| c.hfov.max(c.vfov)).fold(0.0f64, f64::max);
            return Err(Error::Unsupported(format!(
                "{} is too narrow beside the others to be matched ({:.1}° × {:.1}°, the widest frame {:.0}°): stitch it with frames nearer its own field of view",
                f.name,
                c.hfov.to_degrees(),
                c.vfov.to_degrees(),
                widest.to_degrees()
            )));
        }
    }
    // The finest levels left out while the levels would hold too many cells together (very wide frames, whose
    // cells are finest at the centre, have many).
    let cells = |angles: &[f64]| -> usize {
        cams.iter().map(|c| angles.iter().map(|a| level_size(c, cell_of(*a, c)).map_or(0, |(w, h)| w * h)).sum::<usize>()).sum()
    };
    let mut notes = Vec::new();
    // Each frame keeps a level (a narrow one has none of the coarsest).
    let every_frame_has_one = |angles: &[f64]| cams.iter().all(|c| angles.iter().any(|a| level_size(c, cell_of(*a, c)).is_some()));
    if cells(&angles) > MAX_REGISTRATION_CELLS {
        while angles.len() > 1 && cells(&angles) > MAX_REGISTRATION_CELLS && every_frame_has_one(angles.get(..angles.len() - 1).unwrap_or_default()) {
            angles.pop();
        }
        if cells(&angles) > MAX_REGISTRATION_CELLS {
            return Err(Error::Unsupported("the frames are too many and too large to match: give fewer".to_owned()));
        }
        notes.push(format!(
            "matched to {:.3}°, coarser than the frames' pixels, to bound the memory matching takes",
            angles.last().copied().unwrap_or(0.0).to_degrees()
        ));
    }
    let mut prepared = Vec::with_capacity(frames.len());
    for (f, cam) in frames.iter().zip(&cams) {
        if cancel.load(Ordering::Relaxed) {
            return Err(stopped());
        }
        let levels = angles.iter().map(|a| level(f.thermogram, cam, cell_of(*a, cam))).collect();
        prepared.push(Prepared { frame: *f, cam: *cam, levels });
    }
    let n = prepared.len();
    let min_overlap = opts.min_overlap;
    let mut pairs: Vec<Pair> = Vec::new();
    let mut edges: Vec<Edge> = Vec::new();
    let mut tried = vec![false; n * n];
    // 1. Each frame with the next.
    for a in 0..n - 1 {
        let (Some(pa), Some(pb)) = (prepared.get(a), prepared.get(a + 1)) else { continue };
        let found = register(pa, pb, &angles, min_overlap, cancel);
        if cancel.load(Ordering::Relaxed) {
            return Err(stopped());
        }
        record(&prepared, &mut tried, min_overlap, (a, a + 1), found, &mut pairs, &mut edges);
    }
    // 2. Frames not yet joined to the largest group, against each frame in it, nearest in the order given first;
    // within a budget of searches, so frames that match nothing don't cost a search against every other.
    let mut budget = n + 4;
    let largest = |edges: &[Edge]| (0..n).map(|r| component(n, r, edges)).max_by_key(|c| c.iter().filter(|s| **s).count()).unwrap_or_default();
    loop {
        let joined = largest(&edges);
        let mut grew = false;
        'outside: for b in 0..n {
            if joined.get(b).copied().unwrap_or(true) {
                continue;
            }
            let mut others: Vec<usize> = (0..n).collect();
            others.sort_by_key(|a| a.abs_diff(b));
            for a in others {
                if !joined.get(a).copied().unwrap_or(false) || tried.get(a * n + b).copied().unwrap_or(true) {
                    continue;
                }
                if budget == 0 {
                    break 'outside;
                }
                budget -= 1;
                let (Some(pa), Some(pb)) = (prepared.get(a), prepared.get(b)) else { continue };
                let found = register(pa, pb, &angles, min_overlap, cancel);
                if cancel.load(Ordering::Relaxed) {
                    return Err(stopped());
                }
                record(&prepared, &mut tried, min_overlap, (a, b), found, &mut pairs, &mut edges);
                if edges.last().is_some_and(|e| e.a == a && e.b == b) {
                    grew = true;
                    break 'outside;
                }
            }
        }
        if !grew {
            break;
        }
    }
    let group = |edges: &[Edge]| -> Result<(Vec<bool>, usize)> {
        let joined = largest(edges);
        match joined.iter().position(|s| *s) {
            Some(root) if joined.iter().filter(|s| **s).count() >= 2 => Ok((joined, root)),
            _ => Err(Error::Unsupported("no two frames could be joined: they don't overlap enough, or show too little detail to match".to_owned())),
        }
    };
    // Refining the field of view: the last frame against the first, from scratch, as a field of view off makes the
    // chain's ends land too far apart (or too near) to be predicted to overlap.
    if opts.refine_fov
        && n > 2
        && !tried.get(n - 1).copied().unwrap_or(true)
        && let (Some(pa), Some(pb)) = (prepared.first(), prepared.get(n - 1))
    {
        let found = register(pa, pb, &angles, min_overlap, cancel);
        if cancel.load(Ordering::Relaxed) {
            return Err(stopped());
        }
        record(&prepared, &mut tried, min_overlap, (0, n - 1), found, &mut pairs, &mut edges);
    }
    let limit = MAX_RESIDUAL_DEG.to_radians().max(2.0 * cams.iter().map(Camera::pixel_angle).fold(0.0, f64::max));
    let (kept, _) = select(n, &edges, limit);
    let (joined, root) = group(&kept)?;
    let rot = solve(n, root, &kept, cancel);
    // 3. Every two placed frames that overlap and weren't tried yet (closes a full circle). With a budget of its own
    // for searches from scratch: frames that match nothing must not use up what closing a loop needs.
    let mut budget = n + 4;
    for a in 0..n {
        for b in a + 1..n {
            if !(joined.get(a).copied().unwrap_or(false) && joined.get(b).copied().unwrap_or(false)) || tried.get(a * n + b).copied().unwrap_or(true)
            {
                continue;
            }
            let (Some(pa), Some(pb), Some(ra), Some(rb)) = (prepared.get(a), prepared.get(b), rot.get(a), rot.get(b)) else { continue };
            let axis_angle = ra.apply(V3::new(0.0, 0.0, 1.0)).dot(rb.apply(V3::new(0.0, 0.0, 1.0))).clamp(-1.0, 1.0).acos();
            // Frames whose pictures can overlap at all, side by side, one above the other or corner to corner: their
            // centres closer than the angles from centre to corner together.
            if axis_angle >= pa.cam.corner_angle() + pb.cam.corner_angle() {
                continue;
            }
            let q = ra.t().mul(rb);
            // And predicted to overlap by half the least overlap at least (frames that only touch would only match
            // somewhere wrong, and cost a search).
            let common = (0..angles.len()).find(|&k| matches!((pa.levels.get(k), pb.levels.get(k)), (Some(Some(_)), Some(Some(_)))));
            if common.is_none_or(|k| agreement(pa, pb, k, &q).1 < min_overlap / 2.0) {
                continue;
            }
            let mut found = confirm(pa, pb, &angles, &q, min_overlap, cancel);
            if !found.is_some_and(|f| f.score >= MIN_SCORE) && budget > 0 {
                budget -= 1;
                // Drift along a long chain can put the prediction far off: search from scratch.
                found = register(pa, pb, &angles, min_overlap, cancel);
            }
            if cancel.load(Ordering::Relaxed) {
                return Err(stopped());
            }
            record(&prepared, &mut tried, min_overlap, (a, b), found, &mut pairs, &mut edges);
        }
    }
    // Pairs that contradict the others (a wrong match) are dropped.
    let recorded = edges.clone();
    let (edges, dropped) = select(n, &edges, limit);
    for (e, err) in &dropped {
        if let Some(p) = pairs.iter_mut().find(|p| p.a == e.a && p.b == e.b) {
            p.accepted = false;
            p.residual_deg = Some(err.to_degrees());
        }
    }
    let (joined, root) = group(&edges)?;
    let mut rot = solve(n, root, &edges, cancel);
    if cancel.load(Ordering::Relaxed) {
        return Err(stopped());
    }
    // Pairs joined to each other but not to the frames placed are left out with them.
    for p in pairs.iter_mut() {
        if p.accepted && !(joined.get(p.a).copied().unwrap_or(false) && joined.get(p.b).copied().unwrap_or(false)) {
            p.accepted = false;
        }
    }
    // Level, then frame `root`'s centre turned to longitude 0.
    let placed: Vec<M3> = rot.iter().enumerate().filter(|(i, _)| joined.get(*i).copied().unwrap_or(false)).map(|(_, r)| *r).collect();
    let up = vertical(&placed);
    // How far the turns go round a full circle the pairs close (its closing pair dropped counts too: a field of view
    // off makes it disagree).
    let circle = circle_turning(n, &edges, &recorded, &rot, up, &joined);
    let level_turn = turning(up, V3::new(0.0, -1.0, 0.0));
    rot = rot.iter().map(|r| level_turn.mul(r)).collect();
    let (root_lon, _) = lon_lat(rot.get(root).map_or(V3::new(0.0, 0.0, 1.0), |r| r.apply(V3::new(0.0, 0.0, 1.0))));
    let unturn = M3::yaw(-root_lon);
    rot = rot.iter().map(|r| unturn.mul(r)).collect();

    // Pairs: residuals and disagreements.
    for p in pairs.iter_mut().filter(|p| p.accepted) {
        let (Some(pa), Some(pb), Some(ra), Some(rb)) = (prepared.get(p.a), prepared.get(p.b), rot.get(p.a), rot.get(p.b)) else { continue };
        let q = ra.t().mul(rb);
        if let Some(e) = edges.iter().find(|e| e.a == p.a && e.b == p.b) {
            p.residual_deg = Some(q.t().mul(&e.found.q).angle().to_degrees());
        }
        p.disagreement = disagreement(pa, pb, &q);
    }

    // The grid.
    let used: Vec<usize> = (0..n).filter(|i| joined.get(*i).copied().unwrap_or(false)).collect();
    let fps: Vec<(usize, Footprint)> = used.iter().filter_map(|&i| Some((i, footprint(&prepared.get(i)?.cam, rot.get(i)?)))).collect();
    let root_fp = fps.iter().find(|(i, _)| *i == root).map(|(_, f)| f.lon + f.left).unwrap_or(0.0);
    let (lon0, span, full) = coverage(&fps.iter().map(|(_, f)| f).collect::<Vec<_>>(), root_fp);
    let lat_top = fps.iter().map(|(_, f)| f.lat.1).fold(f64::MIN, f64::max).min(1.55);
    let lat_bottom = fps.iter().map(|(_, f)| f.lat.0).fold(f64::MAX, f64::min).max(-1.55);
    let mut step = used.iter().filter_map(|&i| prepared.get(i)).map(|p| p.cam.pixel_angle()).fold(f64::MAX, f64::min);
    let size = |step: f64| {
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)] // positive, bounded below
        ((span / step).round().max(1.0) as usize, ((lat_top - lat_bottom) / step).ceil().max(1.0) as usize)
    };
    let fine = step;
    while {
        let (w, h) = size(step);
        w.saturating_mul(h) > MAX_PANORAMA_PIXELS
    } {
        step *= 1.25;
    }
    if step > fine * 1.001 {
        notes.push(format!(
            "made at {:.4}° per pixel, coarser than the frames' {:.4}°, to stay within {} million pixels",
            step.to_degrees(),
            fine.to_degrees(),
            MAX_PANORAMA_PIXELS >> 20
        ));
    }
    let (width, height) = size(step);
    // A full circle fits its width exactly.
    let step_x = if full { std::f64::consts::TAU / width as f64 } else { step };
    let mut celsius = vec![f32::NAN; width * height];
    let mut source = vec![u8::MAX; width * height];
    // For each column, the frames that may cover it.
    let columns: Vec<Vec<usize>> = (0..width)
        .map(|x| {
            let lon = lon0 + (x as f64 + 0.5) * step_x;
            fps.iter()
                .filter(|(_, f)| {
                    let d = wrap(lon - f.lon);
                    d >= f.left - step_x && d <= f.right + step_x
                })
                .map(|(i, _)| *i)
                .collect()
        })
        .collect();
    for y in 0..height {
        if cancel.load(Ordering::Relaxed) {
            return Err(stopped());
        }
        let lat = lat_top - (y as f64 + 0.5) * step;
        for (x, candidates) in columns.iter().enumerate() {
            let w = direction(lon0 + (x as f64 + 0.5) * step_x, lat);
            let mut best: Option<(f64, f32, usize)> = None;
            for &i in candidates {
                let (Some(p), Some(r)) = (prepared.get(i), rot.get(i)) else { continue };
                let d = r.t().apply(w);
                if best.is_some_and(|(z, _, _)| d.z <= z) {
                    continue;
                }
                let Some((u, v)) = p.cam.pixel(d) else { continue };
                if let Some(t) = p.frame.thermogram.at(u, v) {
                    best = Some((d.z, t, i));
                }
            }
            if let Some((_, t, i)) = best {
                if let Some(c) = celsius.get_mut(y * width + x) {
                    *c = t;
                }
                if let Some(s) = source.get_mut(y * width + x) {
                    *s = u8::try_from(i).unwrap_or(u8::MAX);
                }
            }
        }
    }
    let uncovered = celsius.iter().filter(|c| c.is_nan()).count();
    let mut t = Thermogram::new(width, height, celsius, SourceFormat::Tiff)?;

    // Report and notes.
    let frames_placed: Vec<Placement> = used
        .iter()
        .filter_map(|&i| {
            let (p, r) = (prepared.get(i)?, rot.get(i)?);
            let (a, b, c) = r.to_ypr();
            Some(Placement {
                frame: i,
                name: p.frame.name.to_owned(),
                yaw_deg: wrap(a - lon0).to_degrees().rem_euclid(360.0),
                pitch_deg: b.to_degrees(),
                roll_deg: c.to_degrees(),
                fov_deg: p.cam.hfov.to_degrees(),
            })
        })
        .collect();
    // Each pixel's frame among those placed, as the record lists them (kept with the panorama's TIFF).
    if frames_placed.len() < usize::from(PanoramaFrames::NONE) {
        let place: Vec<u8> = (0..n)
            .map(|i| frames_placed.iter().position(|p| p.frame == i).and_then(|k| u8::try_from(k).ok()).unwrap_or(PanoramaFrames::NONE))
            .collect();
        let at = source.iter().map(|&s| place.get(usize::from(s)).copied().unwrap_or(PanoramaFrames::NONE)).collect();
        t.panorama_frames = Some(std::sync::Arc::new(PanoramaFrames { names: frames_placed.iter().map(|p| p.name.clone()).collect(), at, width }));
    }
    let left_out: Vec<(usize, String)> =
        (0..n).filter(|i| !joined.get(*i).copied().unwrap_or(false)).filter_map(|i| Some((i, prepared.get(i)?.frame.name.to_owned()))).collect();
    notes.insert(
        0,
        format!(
            "{PANORAMA_NOTE} from {} frames shot from one standpoint, spanning {:.0}° × {:.0}°: each pixel holds the temperature its nearest frame (by centre) measured, as that frame's camera computed it",
            used.len(),
            (step_x * width as f64).to_degrees(),
            (step * height as f64).to_degrees()
        ),
    );
    if !left_out.is_empty() {
        notes.push(format!(
            "left out, as none of the frames placed could be joined to {}: {}",
            if left_out.len() == 1 { "it" } else { "them" },
            left_out.iter().map(|(_, n)| n.as_str()).collect::<Vec<_>>().join(", ")
        ));
    }
    let name = |i: usize| prepared.get(i).map_or("?", |p| p.frame.name);
    for p in pairs.iter().filter(|p| p.accepted) {
        if let Some(d) = p.disagreement
            && d.median_k > DISAGREEMENT_NOTE_K
        {
            notes.push(format!(
                "{} and {} disagree by a median of {:.1} K where they overlap: the scene changed between them, or the camera's readings drifted (uncooled cameras drift between shots and towards a frame's edges)",
                name(p.a),
                name(p.b),
                d.median_k
            ));
        }
    }
    let params: Vec<(f64, f64)> =
        used.iter().filter_map(|&i| prepared.get(i)?.frame.thermogram.metadata.radiometry.as_ref().map(|r| (r.emissivity, r.reflected_c))).collect();
    if params.windows(2).any(|w| matches!(w, [a, b] if (a.0 - b.0).abs() > 1e-6 || (a.1 - b.1).abs() > 1e-6)) {
        notes.push("the frames were taken with different emissivities or reflected temperatures".to_owned());
    }
    if corner == 0.0 {
        notes.push("lens distortion is not corrected: seams may show small steps towards the frames' corners".to_owned());
    } else {
        notes.push(format!(
            "lens distortion corrected ({}): the frames' corners lie {:.1} % {} their centres than a pinhole camera would put them",
            if opts.estimate_distortion { "estimated from the overlaps" } else { "as given" },
            corner.abs() * 100.0,
            if corner < 0.0 { "nearer" } else { "farther from" }
        ));
    }

    let models: Vec<Option<&String>> =
        used.iter().filter_map(|&i| prepared.get(i)).map(|p| p.frame.thermogram.metadata.camera_model.as_ref()).collect();
    if let Some(Some(first)) = models.first()
        && models.iter().all(|m| *m == Some(*first))
    {
        t.metadata.camera_model = Some((*first).clone());
    }
    t.metadata.captured = used.iter().filter_map(|&i| prepared.get(i)?.frame.thermogram.metadata.captured).min();
    // No field of view: its pixels are angles of an equirectangular grid, not a lens's (sizes on it would be wrong).
    t.metadata.notes = notes.clone();
    let report = Report {
        width,
        height,
        degrees_per_pixel: step.to_degrees(),
        span_deg: [(step_x * width as f64).to_degrees(), (step * height as f64).to_degrees()],
        origin_deg: [wrap(lon0).to_degrees(), lat_top.to_degrees()],
        full_circle: full,
        frames: frames_placed,
        left_out,
        pairs,
        uncovered,
        fov_refined: None,
        distortion: corner,
        distortion_fit: None,
        notes,
    };
    let kept = Kept { cams, angles, edges };
    Ok((Panorama { thermogram: t, source, report }, circle, kept))
}

impl Panorama {
    /// The record kept in the panorama's TIFF after [`DESCRIPTION`]: one line per fact, read back by
    /// [`crate::plain::read_tiff`].
    pub fn record(&self, sha256: &[Option<String>]) -> String {
        let r = &self.report;
        let mut s = format!(
            "{DESCRIPTION}\nframes: {}\ndegrees per pixel: {}\nspan: {} x {} degrees\nfull circle: {}\n",
            r.frames.len(),
            r.degrees_per_pixel,
            r.span_deg[0],
            r.span_deg[1],
            if r.full_circle { "yes" } else { "no" }
        );
        for p in &r.frames {
            s.push_str(&format!(
                "frame: {}\tsha256 {}\tyaw {:.4}\tpitch {:.4}\troll {:.4}\tfov {:.4}\n",
                encode_name(&p.name),
                sha256.get(p.frame).cloned().flatten().unwrap_or_else(|| "unknown".to_owned()),
                p.yaw_deg,
                p.pitch_deg,
                p.roll_deg,
                p.fov_deg
            ));
        }
        for (_, name) in &r.left_out {
            s.push_str(&format!("left out: {}\n", encode_name(name)));
        }
        s
    }
}

/// A name as the record holds it: ASCII (as a TIFF's text must be), with `%`, control characters and anything not
/// ASCII written as `%XX` for each of its UTF-8 bytes.
fn encode_name(name: &str) -> String {
    let mut out = String::with_capacity(name.len());
    for c in name.chars() {
        if c.is_ascii() && !c.is_ascii_control() && c != '%' {
            out.push(c);
        } else {
            let mut buf = [0u8; 4];
            for b in c.encode_utf8(&mut buf).bytes() {
                out.push_str(&format!("%{b:02X}"));
            }
        }
    }
    out
}

/// A name the record holds, as [`encode_name`] wrote it (a `%` not followed by two hex digits kept as it is).
pub fn decode_name(name: &str) -> String {
    let bytes = name.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while let Some(&b) = bytes.get(i) {
        let hex = bytes.get(i + 1..i + 3).and_then(|h| std::str::from_utf8(h).ok()).and_then(|h| u8::from_str_radix(h, 16).ok());
        match (b, hex) {
            (b'%', Some(v)) => {
                out.push(v);
                i += 3;
            }
            _ => {
                out.push(b);
                i += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn panorama(fov: f64) -> Panorama {
        let thermogram = Thermogram::new(2, 1, vec![20.0, 21.0], crate::SourceFormat::Tiff).unwrap();
        let placed = Placement { frame: 0, name: "a".into(), yaw_deg: 0.0, pitch_deg: 0.0, roll_deg: 0.0, fov_deg: fov };
        let report = Report {
            width: 2,
            height: 1,
            degrees_per_pixel: 1.0,
            span_deg: [360.0, 1.0],
            origin_deg: [0.0, 0.0],
            full_circle: true,
            frames: vec![placed],
            left_out: Vec::new(),
            pairs: Vec::new(),
            uncovered: 0,
            fov_refined: None,
            distortion: 0.0,
            distortion_fit: None,
            notes: Vec::new(),
        };
        Panorama { thermogram, source: vec![0, 0], report }
    }

    #[test]
    fn a_round_refused_keeps_the_panorama_found_and_a_stop_stays_an_error() {
        // Turns adding up to 350° at 30°: a wider one proposed, which is refused.
        let circle = Circle { turning: 350f64.to_radians(), kept: true };
        let refused = |_: f64| -> Result<(Panorama, Option<Circle>)> { Err(Error::Unsupported("too wide up and down".into())) };
        let keep = AtomicBool::new(false);
        let p = refine_rounds(30.0, panorama(30.0), circle, refused, &keep).unwrap();
        assert!(p.report.frames.iter().all(|f| (f.fov_deg - 30.0).abs() < 1e-9));
        assert!(p.report.notes.iter().any(|n| n.contains("was refused: ") && n.contains("too wide up and down")), "{:?}", p.report.notes);
        // Its closing pair not kept: the one started from, not refined, saying why.
        let p = refine_rounds(30.0, panorama(30.0), Circle { kept: false, ..circle }, refused, &keep).unwrap();
        assert!(p.report.fov_refined.is_none());
        assert!(p.report.notes.iter().any(|n| n.contains("was refused")), "{:?}", p.report.notes);
        // Stopped: an error.
        let stop = AtomicBool::new(true);
        assert!(refine_rounds(30.0, panorama(30.0), circle, refused, &stop).is_err());
    }
}
