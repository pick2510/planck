//! What the viewer shows, as one image: the thermal render, the photo with the thermal inset, or the photo,
//! optionally with the photo's edges blended onto the thermal parts. "Save render" writes exactly this.

use serde::{Deserialize, Serialize};

use crate::align::{Geometry, Plane};
use crate::palette::{Lut, Scale};
use crate::{Error, MAX_PIXELS, Result, Thermogram, checked_pixels};

/// How the thermogram is shown.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum Mode {
    /// The thermal image.
    #[default]
    Thermal,
    /// The photo with the thermal image inset where the camera places it.
    Overlay,
    /// The visible-light photo.
    Visible,
}

impl Mode {
    pub const ALL: [Mode; 3] = [Mode::Thermal, Mode::Overlay, Mode::Visible];

    pub fn label(self) -> &'static str {
        match self {
            Mode::Thermal => "Thermal",
            Mode::Overlay => "Overlay",
            Mode::Visible => "Visible photo",
        }
    }

    pub fn parse(s: &str) -> Option<Mode> {
        match s.trim().to_ascii_lowercase().as_str() {
            "thermal" => Some(Mode::Thermal),
            "overlay" => Some(Mode::Overlay),
            "visible" | "photo" => Some(Mode::Visible),
            _ => None,
        }
    }
}

/// Largest upscaling of the thermal render when edges are blended in Thermal mode.
pub const MAX_EDGE_UPSCALE: usize = 4;
/// How strongly edges at 100 % brighten or darken (edge values are about -0.5..0.5).
const EDGE_GAIN: f32 = 2.0;

pub struct Options<'a> {
    pub mode: Mode,
    pub lut: &'a Lut,
    /// Temperature span of the palette, °C.
    pub lo: f32,
    pub hi: f32,
    /// Where the colours step, °C (none: smooth); see [`Scale`].
    pub breaks: &'a [f32],
    /// Temperatures below / above these (°C) are left transparent: the photo shows through in Overlay, nothing in
    /// Thermal mode. `None`: off.
    pub below: Option<f32>,
    pub above: Option<f32>,
    /// Temperatures in this band are shown in its colour ([`crate::palette::Isotherm`]). `None`: none.
    pub isotherm: Option<crate::palette::Isotherm>,
    /// Temperatures at or below this (°C) shown as at risk of mould or condensation ([`Scale::with_risk`]). `None`:
    /// not shown.
    pub risk: Option<f32>,
    /// Edge strength 0..1 (0 = off).
    pub edges: f32,
    /// Where the thermal image lies on the photo (stored or corrected).
    pub geometry: Option<Geometry>,
    /// The photo's edges ([`crate::align::edges`]); computed by the caller once per file.
    pub edge_plane: Option<&'a Plane>,
    /// Interpolate temperatures between pixel centres where the thermal image is shown larger than its pixels
    /// (Thermal mode with edges, Overlay); otherwise each thermal pixel shows as a block.
    pub interpolate: bool,
}

/// A composed picture and where the thermal pixels are in it.
pub struct Composite {
    pub width: usize,
    pub height: usize,
    pub rgba: Vec<u8>,
    /// Thermal pixel coordinates `(x, y)` lie at `origin + scale · (x, y)` in this picture.
    pub thermal: Option<ThermalMap>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ThermalMap {
    pub origin: (f32, f32),
    pub scale: f32,
    /// Thermal area shown, `x0, y0, x1, y1` in thermal coordinates (end excluded).
    pub area: [f32; 4],
}

impl ThermalMap {
    pub fn to_picture(&self, x: f32, y: f32) -> (f32, f32) {
        (self.origin.0 + self.scale * x, self.origin.1 + self.scale * y)
    }

    /// Thermal coordinates of a picture point, `None` outside the shown thermal area.
    pub fn to_thermal(&self, x: f32, y: f32) -> Option<(f32, f32)> {
        let (tx, ty) = ((x - self.origin.0) / self.scale, (y - self.origin.1) / self.scale);
        let [x0, y0, x1, y1] = self.area;
        (tx >= x0 && ty >= y0 && tx < x1 && ty < y1).then_some((tx, ty))
    }

    pub fn contains_thermal(&self, x: f32, y: f32) -> bool {
        let [x0, y0, x1, y1] = self.area;
        x >= x0 && y >= y0 && x < x1 && y < y1
    }
}

/// Temperature of the thermal pixel containing the point.
fn nearest(t: &Thermogram, x: f32, y: f32) -> Option<f32> {
    if !(x >= 0.0 && y >= 0.0) {
        return None;
    }
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)] // non-negative
    t.at(x as usize, y as usize)
}

/// Temperature at thermal coordinates: interpolated between pixel centres (nearest where a neighbour is missing),
/// or the containing pixel's.
fn temperature(t: &Thermogram, x: f32, y: f32, interpolate: bool) -> Option<f32> {
    if !interpolate || !(x >= 0.0 && y >= 0.0) {
        return nearest(t, x, y);
    }
    let (fx, fy) = ((x - 0.5).max(0.0), (y - 0.5).max(0.0));
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)] // non-negative
    let (x0, y0) = (fx.floor() as usize, fy.floor() as usize);
    let (x0, y0) = (x0.min(t.width().saturating_sub(1)), y0.min(t.height().saturating_sub(1)));
    let (x1, y1) = ((x0 + 1).min(t.width() - 1), (y0 + 1).min(t.height() - 1));
    let (ax, ay) = ((fx - x0 as f32).clamp(0.0, 1.0), (fy - y0 as f32).clamp(0.0, 1.0));
    match (t.at(x0, y0), t.at(x1, y0), t.at(x0, y1), t.at(x1, y1)) {
        (Some(a), Some(b), Some(c), Some(d)) => Some((a * (1.0 - ax) + b * ax) * (1.0 - ay) + (c * (1.0 - ax) + d * ax) * ay),
        _ => nearest(t, x.max(0.0), y.max(0.0)),
    }
}

fn add_edge(c: [u8; 3], e: f32) -> [u8; 3] {
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)] // clamped to 0..=255
    let f = |v: u8| (f32::from(v) + e * 255.0).round().clamp(0.0, 255.0) as u8;
    [f(c[0]), f(c[1]), f(c[2])]
}

/// Composes the picture for `opts`.
pub fn compose(t: &Thermogram, opts: &Options<'_>) -> Result<Composite> {
    let edges = if opts.edges > 0.0 { opts.geometry.zip(opts.edge_plane) } else { None };
    let strength = opts.edges.clamp(0.0, 1.0) * EDGE_GAIN;
    let full = [0.0, 0.0, t.width() as f32, t.height() as f32];
    let scale = Scale::new(opts.lut, opts.lo, opts.hi, opts.breaks)
        .with_transparent(opts.below, opts.above)
        .with_isotherm(opts.isotherm)
        .with_risk(opts.risk);
    match opts.mode {
        Mode::Thermal => {
            let Some((g, plane)) = edges else {
                let rgba = crate::palette::render_scale(t, &scale);
                let thermal = Some(ThermalMap { origin: (0.0, 0.0), scale: 1.0, area: full });
                return Ok(Composite { width: t.width(), height: t.height(), rgba, thermal });
            };
            // Upscale towards the photo's resolution so edges stay sharp.
            #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
            let f = (g.scale.ceil().max(1.0) as usize).min(MAX_EDGE_UPSCALE);
            let (w, h) = (t.width().saturating_mul(f), t.height().saturating_mul(f));
            checked_pixels(w, h)?;
            let ff = f as f32;
            let mut rgba = Vec::with_capacity(w * h * 4);
            for y in 0..h {
                for x in 0..w {
                    let (tx, ty) = ((x as f32 + 0.5) / ff, (y as f32 + 0.5) / ff);
                    let Some(c) = temperature(t, tx, ty, opts.interpolate).and_then(|c| scale.color(c)) else {
                        rgba.extend_from_slice(&crate::palette::NO_DATA);
                        continue;
                    };
                    let (px, py) = g.to_photo(tx, ty);
                    let c = plane.sample(px, py).map_or(c, |e| add_edge(c, e * strength));
                    rgba.extend_from_slice(&[c[0], c[1], c[2], 255]);
                }
            }
            Ok(Composite { width: w, height: h, rgba, thermal: Some(ThermalMap { origin: (0.0, 0.0), scale: ff, area: full }) })
        }
        Mode::Visible | Mode::Overlay => {
            let photo = t.visible.as_ref().ok_or_else(|| Error::Unsupported("this file has no visible photo".to_owned()))?;
            let (w, h) = (photo.width() as usize, photo.height() as usize);
            if w.saturating_mul(h) > MAX_PIXELS {
                return Err(Error::Unsupported("photo too large".to_owned()));
            }
            let mut rgba: Vec<u8> = photo.pixels().flat_map(|p| [p[0], p[1], p[2], 255]).collect();
            if opts.mode == Mode::Visible {
                return Ok(Composite { width: w, height: h, rgba, thermal: None });
            }
            let g = opts.geometry.ok_or_else(|| Error::Unsupported("this file has no photo alignment".to_owned()))?;
            // The inset: the crop, limited to what lies on the photo.
            let (px0, py0) = g.to_thermal(0.0, 0.0);
            let (px1, py1) = g.to_thermal(w as f32, h as f32);
            let area = [g.crop[0].max(px0), g.crop[1].max(py0), g.crop[2].min(px1), g.crop[3].min(py1)];
            if !(area[2] > area[0] && area[3] > area[1]) {
                return Err(Error::Unsupported("the thermal image lies outside the photo".to_owned()));
            }
            let (ox0, oy0) = g.to_photo(area[0], area[1]);
            let (ox1, oy1) = g.to_photo(area[2], area[3]);
            #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)] // clamped to the photo
            let (x0, y0, x1, y1) = (
                ox0.round().clamp(0.0, w as f32) as usize,
                oy0.round().clamp(0.0, h as f32) as usize,
                ox1.round().clamp(0.0, w as f32) as usize,
                oy1.round().clamp(0.0, h as f32) as usize,
            );
            for y in y0..y1 {
                for x in x0..x1 {
                    let (tx, ty) = g.to_thermal(x as f32 + 0.5, y as f32 + 0.5);
                    let Some(c) = temperature(t, tx, ty, opts.interpolate).and_then(|c| scale.color(c)) else { continue };
                    let c = match edges {
                        Some((_, plane)) => plane.sample(x as f32 + 0.5, y as f32 + 0.5).map_or(c, |e| add_edge(c, e * strength)),
                        None => c,
                    };
                    if let Some(px) = rgba.get_mut((y * w + x) * 4..(y * w + x) * 4 + 3) {
                        px.copy_from_slice(&c);
                    }
                }
            }
            let thermal = Some(ThermalMap { origin: (g.offset_x, g.offset_y), scale: g.scale, area });
            Ok(Composite { width: w, height: h, rgba, thermal })
        }
    }
}
