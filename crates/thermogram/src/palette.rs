//! Colour palettes and rendering temperatures to colour.
//!
//! The perceptual palettes come from the `colorous` crate (MIT OR Apache-2.0). "Hot metal" and the
//! gray ramps are defined here.

use serde::{Deserialize, Serialize};

use crate::{Error, Result, Thermogram};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum Palette {
    /// The palette stored in the file by the camera (falls back to hot metal when there is none).
    #[default]
    Camera,
    HotMetal,
    /// Navy through blue, green, yellow, orange and red to pale cream: the rainbow look thermal cameras use.
    Rainbow,
    Turbo,
    Inferno,
    Magma,
    Plasma,
    Viridis,
    Cividis,
    WhiteHot,
    BlackHot,
}

impl Palette {
    pub const ALL: [Palette; 11] = [
        Palette::Camera,
        Palette::HotMetal,
        Palette::Rainbow,
        Palette::Turbo,
        Palette::Inferno,
        Palette::Magma,
        Palette::Plasma,
        Palette::Viridis,
        Palette::Cividis,
        Palette::WhiteHot,
        Palette::BlackHot,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Palette::Camera => "Camera",
            Palette::HotMetal => "Hot metal",
            Palette::Rainbow => "Rainbow",
            Palette::Turbo => "Turbo",
            Palette::Inferno => "Inferno",
            Palette::Magma => "Magma",
            Palette::Plasma => "Plasma",
            Palette::Viridis => "Viridis",
            Palette::Cividis => "Cividis",
            Palette::WhiteHot => "White hot",
            Palette::BlackHot => "Black hot",
        }
    }

    /// Case-insensitive lookup by label, ignoring spaces, dashes and underscores (`hot-metal`, `whitehot`).
    pub fn parse(s: &str) -> Option<Palette> {
        let key = |s: &str| s.chars().filter(|c| c.is_alphanumeric()).collect::<String>().to_lowercase();
        let want = key(s);
        Palette::ALL.into_iter().find(|p| key(p.label()) == want)
    }

    /// Colour for `t` in 0..=1 (clamped; `NaN` gives 0).
    pub fn color(self, t: f32) -> [u8; 3] {
        let t = if t.is_finite() { t.clamp(0.0, 1.0) } else { 0.0 };
        let g = |grad: colorous::Gradient| {
            let c = grad.eval_continuous(f64::from(t));
            [c.r, c.g, c.b]
        };
        match self {
            Palette::Camera | Palette::HotMetal => hot_metal(t),
            Palette::Rainbow => rainbow(t),
            Palette::Turbo => g(colorous::TURBO),
            Palette::Inferno => g(colorous::INFERNO),
            Palette::Magma => g(colorous::MAGMA),
            Palette::Plasma => g(colorous::PLASMA),
            Palette::Viridis => g(colorous::VIRIDIS),
            Palette::Cividis => g(colorous::CIVIDIS),
            Palette::WhiteHot => gray(t),
            Palette::BlackHot => gray(1.0 - t),
        }
    }

    /// 256 colours from cold to hot for `t` (the camera palette needs the thermogram that carries it).
    pub fn lut_for(self, t: &Thermogram) -> Lut {
        match (self, t.metadata.camera_palette.as_ref()) {
            (Palette::Camera, Some(p)) => p.lut(),
            _ => self.lut(),
        }
    }

    /// 256 colours from cold to hot.
    pub fn lut(self) -> Lut {
        let mut lut = [[0u8; 3]; 256];
        for (i, c) in lut.iter_mut().enumerate() {
            #[allow(clippy::cast_precision_loss)] // i < 256
            {
                *c = self.color(i as f32 / 255.0);
            }
        }
        lut
    }
}

/// 256 colours from cold to hot.
pub type Lut = [[u8; 3]; 256];

/// A palette stored in the file by the camera.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct CameraPalette {
    pub name: Option<String>,
    /// Colours from cold to hot (at least two).
    pub colors: Vec<[u8; 3]>,
}

impl CameraPalette {
    /// Resamples the camera's colours to 256 entries, blending linearly between neighbours: cameras that store
    /// only a few colours draw smooth gradients between them (docs/formats.md, Testo BMT).
    pub fn lut(&self) -> Lut {
        let mut lut = [[0u8; 3]; 256];
        let last = self.colors.len().saturating_sub(1);
        for (i, c) in lut.iter_mut().enumerate() {
            #[allow(clippy::cast_precision_loss)] // small counts
            let pos = (i as f32 / 255.0) * last as f32;
            #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)] // 0..=last
            let j = (pos.floor() as usize).min(last);
            #[allow(clippy::cast_precision_loss)] // small counts
            let f = pos - j as f32;
            let a = self.colors.get(j).copied().unwrap_or([0, 0, 0]);
            let b = self.colors.get((j + 1).min(last)).copied().unwrap_or(a);
            *c = [0, 1, 2].map(|k| {
                let (x, y) = (f32::from(a.get(k).copied().unwrap_or(0)), f32::from(b.get(k).copied().unwrap_or(0)));
                to_u8((x + (y - x) * f) / 255.0)
            });
        }
        lut
    }
}

#[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)] // clamped to 0..=255
fn to_u8(v: f32) -> u8 {
    (v * 255.0).round().clamp(0.0, 255.0) as u8
}

fn gray(t: f32) -> [u8; 3] {
    let v = to_u8(t);
    [v, v, v]
}

/// Black → deep blue-violet → magenta-red → orange → yellow → white (our own stops).
fn hot_metal(t: f32) -> [u8; 3] {
    blend(
        t,
        &[
            (0.00, [0.00, 0.00, 0.00]),
            (0.18, [0.16, 0.02, 0.45]),
            (0.40, [0.70, 0.05, 0.55]),
            (0.62, [0.95, 0.35, 0.10]),
            (0.85, [1.00, 0.80, 0.10]),
            (1.00, [1.00, 1.00, 0.95]),
        ],
    )
}

/// planck's own rainbow (its stops chosen here, not taken from any camera): navy, blue, teal, green, yellow, orange,
/// red, pink, pale cream.
fn rainbow(t: f32) -> [u8; 3] {
    blend(
        t,
        &[
            (0.00, [0.06, 0.06, 0.30]),
            (0.22, [0.05, 0.40, 0.80]),
            (0.32, [0.08, 0.55, 0.70]),
            (0.40, [0.25, 0.64, 0.30]),
            (0.48, [0.58, 0.74, 0.10]),
            (0.56, [0.88, 0.79, 0.10]),
            (0.68, [0.93, 0.50, 0.15]),
            (0.77, [0.92, 0.20, 0.26]),
            (0.88, [0.92, 0.45, 0.47]),
            (1.00, [0.97, 0.91, 0.80]),
        ],
    )
}

/// The colour at `t` between colour stops (position 0..=1, RGB 0..=1), blended linearly; past the last stop, the last.
fn blend(t: f32, stops: &[(f32, [f32; 3])]) -> [u8; 3] {
    for (lower, upper) in stops.iter().zip(stops.iter().skip(1)) {
        if t <= upper.0 {
            let span = upper.0 - lower.0;
            let f = if span > 0.0 { ((t - lower.0) / span).clamp(0.0, 1.0) } else { 0.0 };
            let mix = |a: f32, b: f32| a + (b - a) * f;
            let ([r0, g0, b0], [r1, g1, b1]) = (lower.1, upper.1);
            return [to_u8(mix(r0, r1)), to_u8(mix(g0, g1)), to_u8(mix(b0, b1))];
        }
    }
    stops.last().map_or([0, 0, 0], |(_, [r, g, b])| [to_u8(*r), to_u8(*g), to_u8(*b)])
}

/// Colour for pixels without a temperature.
pub const NO_DATA: [u8; 4] = [0, 0, 0, 0];

/// Renders temperatures to RGBA with `lut`, mapping `lo..=hi` °C onto it (values outside clamp).
pub fn render_lut(t: &Thermogram, lut: &Lut, lo: f32, hi: f32) -> Vec<u8> {
    render_scale(t, &Scale::new(lut, lo, hi, &[]))
}

/// Renders temperatures to RGBA on `scale`.
pub fn render_scale(t: &Thermogram, scale: &Scale<'_>) -> Vec<u8> {
    let mut out = Vec::with_capacity(t.celsius().len().saturating_mul(4));
    for &c in t.celsius() {
        match scale.color(c) {
            Some([r, g, b]) => out.extend_from_slice(&[r, g, b, 255]),
            None => out.extend_from_slice(&NO_DATA),
        }
    }
    out
}

/// Renders temperatures to RGBA with `palette` (see [`render_lut`]).
pub fn render(t: &Thermogram, palette: Palette, lo: f32, hi: f32) -> Vec<u8> {
    render_lut(t, &palette.lut_for(t), lo, hi)
}

/// Colour of temperature `c` on `lut` spanning `lo..=hi`; `None` for a missing temperature.
pub fn color_of(lut: &Lut, c: f32, lo: f32, hi: f32) -> Option<[u8; 3]> {
    if !c.is_finite() {
        return None;
    }
    let span = hi - lo;
    let scale = if span.is_finite() && span.abs() > f32::EPSILON { 255.0 / span } else { 0.0 };
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)] // clamped to 0..=255
    let i = ((c - lo) * scale).round().clamp(0.0, 255.0) as usize;
    Some(lut.get(i).copied().unwrap_or([0, 0, 0]))
}

/// Most colours a stepped palette has (one more than its breaks).
pub const MAX_COLOURS: usize = 64;

/// Even breaks for `colours` colours over `lo..hi` °C (either order), ascending; none for fewer than two.
pub fn even_breaks(lo: f32, hi: f32, colours: usize) -> Vec<f32> {
    let (a, b) = (lo.min(hi), lo.max(hi));
    let n = colours.min(MAX_COLOURS);
    // Between the ends rather than from one by the span, which may not fit an f32 for extreme ranges.
    #[allow(clippy::cast_precision_loss)] // at most 64
    let mut breaks: Vec<f32> = (1..n)
        .map(|k| {
            let t = k as f32 / n as f32;
            a * (1.0 - t) + b * t
        })
        .collect();
    // A range a few floats wide rounds them back and forth: ascending all the same (some may then be equal).
    breaks.sort_by(f32::total_cmp);
    breaks
}

/// The colours of a picture: `lut` spanning `lo..=hi` °C, smooth, or in flat bands between `breaks`.
///
/// Each band takes the palette's colour at its middle (as far as it lies inside the range), so a stepped palette
/// looks like its smooth one.
#[derive(Debug, Clone)]
pub struct Scale<'a> {
    lut: &'a Lut,
    lo: f32,
    hi: f32,
    /// Ascending, finite.
    breaks: Vec<f32>,
    /// One per band: below the first break, between each two, above the last.
    bands: Vec<[u8; 3]>,
    /// Temperatures below `below` or above `above` (°C) get no colour: what lies behind shows through.
    below: Option<f32>,
    above: Option<f32>,
    isotherm: Option<Isotherm>,
    /// Temperatures at or below this (°C) are at risk of mould or condensation, shown in [`RISK_COLOUR`]
    /// (`crate::building`).
    risk: Option<f32>,
}

/// The colour of the surfaces at risk of mould or condensation: a pure cyan, which the iron, grey and hot palettes
/// don't have, nor the isotherm's green. Rainbow palettes have blues near it at their cold end, where the surfaces at
/// risk are: with those, it stands out less (`docs/building.md`).
pub const RISK_COLOUR: [u8; 3] = [0, 255, 255];

/// An isotherm: the temperatures in a band, `from` to `to` °C (both included; `None`: open on that side), shown in
/// one colour instead of the palette's. It comes before the transparency thresholds: a temperature in the band is
/// shown even past one.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct Isotherm {
    pub from: Option<f32>,
    pub to: Option<f32>,
    pub colour: [u8; 3],
}

impl Isotherm {
    /// The colour an isotherm gets unless another is chosen: a pure green, which the iron, grey and hot palettes
    /// don't have.
    pub const COLOUR: [u8; 3] = [0, 255, 0];

    /// Whether temperature `c` lies in the band (a missing one never does).
    pub fn contains(&self, c: f32) -> bool {
        c.is_finite() && self.from.is_none_or(|f| c >= f) && self.to.is_none_or(|t| c <= t)
    }

    /// Whether the band makes sense: at least one bound, each finite, `from` not above `to`.
    pub fn is_valid(&self) -> bool {
        (self.from.is_some() || self.to.is_some())
            && self.from.is_none_or(f32::is_finite)
            && self.to.is_none_or(f32::is_finite)
            && !matches!((self.from, self.to), (Some(f), Some(t)) if f > t)
    }
}

impl<'a> Scale<'a> {
    /// The scale for `lut` over `lo..=hi`; `breaks` (°C) make it stepped. Breaks that aren't finite are left out,
    /// the rest sorted, and at most [`MAX_COLOURS`]` - 1` kept.
    pub fn new(lut: &'a Lut, lo: f32, hi: f32, breaks: &[f32]) -> Self {
        let mut breaks: Vec<f32> = breaks.iter().copied().filter(|b| b.is_finite()).take(MAX_COLOURS - 1).collect();
        breaks.sort_by(f32::total_cmp);
        let (a, b) = (lo.min(hi), lo.max(hi));
        let bands = if breaks.is_empty() {
            Vec::new()
        } else {
            let inside = |v: f32| if a <= b { v.clamp(a, b) } else { v };
            let edges: Vec<f32> = std::iter::once(a).chain(breaks.iter().copied()).chain(std::iter::once(b)).map(inside).collect();
            // The middle in f64: the sum of two large temperatures overflows an f32.
            #[allow(clippy::cast_possible_truncation)] // between two f32
            let middle = |x: f32, y: f32| ((f64::from(x) + f64::from(y)) / 2.0) as f32;
            edges
                .windows(2)
                .map(|w| color_of(lut, middle(w.first().copied().unwrap_or(a), w.get(1).copied().unwrap_or(b)), lo, hi).unwrap_or([0, 0, 0]))
                .collect()
        };
        Scale { lut, lo, hi, breaks, bands, below: None, above: None, isotherm: None, risk: None }
    }

    /// The same scale with temperatures below `below` or above `above` °C transparent (each `None`: off; not
    /// finite: off).
    #[must_use]
    pub fn with_transparent(mut self, below: Option<f32>, above: Option<f32>) -> Self {
        self.below = below.filter(|v| v.is_finite());
        self.above = above.filter(|v| v.is_finite());
        self
    }

    /// The same scale with temperatures in `isotherm`'s band shown in its colour (`None`, or a band that doesn't
    /// make sense: none).
    #[must_use]
    pub fn with_isotherm(mut self, isotherm: Option<Isotherm>) -> Self {
        self.isotherm = isotherm.filter(Isotherm::is_valid);
        self
    }

    /// The same scale with temperatures at or below `critical` °C shown in [`RISK_COLOUR`], over the isotherm and the
    /// transparency (`None`, or not finite: none).
    #[must_use]
    pub fn with_risk(mut self, critical: Option<f32>) -> Self {
        self.risk = critical.filter(|v| v.is_finite());
        self
    }

    /// Whether temperature `c` is past a transparency threshold (a temperature on one is not).
    pub fn transparent(&self, c: f32) -> bool {
        self.below.is_some_and(|b| c < b) || self.above.is_some_and(|a| c > a)
    }

    /// The colour of temperature `c`: the risk colour at or below the critical temperature, the isotherm's in its band, else `None` for a missing temperature or one past
    /// a transparency threshold, else the palette's.
    pub fn color(&self, c: f32) -> Option<[u8; 3]> {
        // A missing temperature (NaN, or an infinity a file holds) is never at risk.
        if c.is_finite() && self.risk.is_some_and(|r| c <= r) {
            return Some(RISK_COLOUR);
        }
        if let Some(i) = self.isotherm.filter(|i| i.contains(c)) {
            return Some(i.colour);
        }
        if self.transparent(c) {
            return None;
        }
        if self.bands.is_empty() {
            return color_of(self.lut, c, self.lo, self.hi);
        }
        if !c.is_finite() {
            return None;
        }
        // A temperature on a break belongs to the band above it.
        let band = self.breaks.partition_point(|&b| b <= c);
        self.bands.get(band).copied()
    }

    /// The breaks, ascending (none: smooth).
    pub fn breaks(&self) -> &[f32] {
        &self.breaks
    }
}

/// Image formats a render can be saved as.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RenderFormat {
    Png,
    Jpeg,
}

impl RenderFormat {
    pub fn from_path(path: &std::path::Path) -> Result<Self> {
        let ext = path.extension().and_then(|e| e.to_str()).unwrap_or("").to_ascii_lowercase();
        match ext.as_str() {
            "png" => Ok(Self::Png),
            "jpg" | "jpeg" => Ok(Self::Jpeg),
            _ => Err(Error::Unsupported(format!("render format \".{ext}\" (use .png, .jpg or .jpeg)"))),
        }
    }
}

/// Saves RGBA pixels as PNG (with transparency) or JPEG (transparent pixels black), by file extension.
pub fn save_rgba(width: usize, height: usize, rgba: Vec<u8>, path: &std::path::Path) -> Result<()> {
    save_rgba_on(width, height, rgba, path, [0, 0, 0])
}

/// As [`save_rgba`], with transparent pixels in a JPEG `background` instead of black.
pub fn save_rgba_on(width: usize, height: usize, rgba: Vec<u8>, path: &std::path::Path, background: [u8; 3]) -> Result<()> {
    let bytes = encode_rgba_on(width, height, rgba, RenderFormat::from_path(path)?, background)?;
    std::fs::write(path, bytes).map_err(|e| Error::Image(format!("cannot write {}: {e}", path.display())))
}

/// RGBA pixels encoded as PNG (with transparency) or JPEG (transparent pixels black): the bytes [`save_rgba`]
/// writes.
pub fn encode_rgba(width: usize, height: usize, rgba: Vec<u8>, format: RenderFormat) -> Result<Vec<u8>> {
    encode_rgba_on(width, height, rgba, format, [0, 0, 0])
}

/// As [`encode_rgba`], with a JPEG's transparent pixels (and the transparent share of others) in `background`.
pub fn encode_rgba_on(width: usize, height: usize, mut rgba: Vec<u8>, format: RenderFormat, background: [u8; 3]) -> Result<Vec<u8>> {
    if format == RenderFormat::Jpeg {
        for [r, g, b, a] in rgba.as_chunks_mut::<4>().0 {
            {
                let mix = |c: u8, under: u8| {
                    let (c, under, a) = (u32::from(c), u32::from(under), u32::from(*a));
                    #[allow(clippy::cast_possible_truncation)] // at most 255
                    let v = ((c * a + under * (255 - a) + 127) / 255) as u8;
                    v
                };
                let [br, bg, bb] = background;
                (*r, *g, *b, *a) = (mix(*r, br), mix(*g, bg), mix(*b, bb), 255);
            }
        }
    }
    let w = u32::try_from(width).map_err(|_| Error::Unsupported("image too wide".to_owned()))?;
    let h = u32::try_from(height).map_err(|_| Error::Unsupported("image too tall".to_owned()))?;
    let img = image::RgbaImage::from_raw(w, h, rgba).ok_or_else(|| Error::Malformed("pixel count does not match size".to_owned()))?;
    let err = |e: image::ImageError| Error::Image(format!("cannot encode the picture: {e}"));
    let mut out = std::io::Cursor::new(Vec::new());
    match format {
        RenderFormat::Png => img.write_to(&mut out, image::ImageFormat::Png).map_err(err)?,
        RenderFormat::Jpeg => image::DynamicImage::ImageRgba8(img).to_rgb8().write_to(&mut out, image::ImageFormat::Jpeg).map_err(err)?,
    }
    Ok(out.into_inner())
}

/// A small picture of `t` for browsing: its temperatures in `palette` over its own range (coldest to hottest),
/// shrunk to fit `max_w × max_h` (never enlarged; each pixel shows the mean temperature of those it covers, and has
/// no colour where none of them has a temperature). `None` without temperatures. Returns width, height and RGBA
/// bytes. Needs memory for the result only, not for a full-size picture.
pub fn thumbnail(t: &Thermogram, palette: Palette, max_w: usize, max_h: usize) -> Option<(usize, usize, Vec<u8>)> {
    let stats = t.stats()?;
    let (w, h) = (t.width(), t.height());
    if w == 0 || h == 0 || max_w == 0 || max_h == 0 {
        return None;
    }
    // In u64: sizes multiplied here overflow a 32-bit usize (a browser's) for very long images.
    let (w64, h64) = (w as u64, h as u64);
    // The largest size within the box that keeps the image's shape: the smaller of the two scales, at most 1.
    let (ow, oh) = if w64.saturating_mul(max_h as u64) <= h64.saturating_mul(max_w as u64) {
        let oh = h.min(max_h) as u64;
        ((w64.saturating_mul(oh) / h64).max(1), oh)
    } else {
        let ow = w.min(max_w) as u64;
        (ow, (h64.saturating_mul(ow) / w64).max(1))
    };
    // A block's source range along one axis: rows or columns `i * n / out` up to the next block's start.
    let span = |i: u64, n: u64, out: u64| {
        let a = i.saturating_mul(n) / out;
        let b = (i + 1).saturating_mul(n) / out;
        (a, b.max(a + 1).min(n))
    };
    let lut = palette.lut_for(t);
    let celsius = t.celsius();
    #[allow(clippy::cast_possible_truncation)] // ow, oh ≤ max_w, max_h, which are usize
    let (ow, oh) = (ow as usize, oh as usize);
    let mut out = Vec::with_capacity(ow.saturating_mul(oh).saturating_mul(4));
    for y in 0..oh as u64 {
        let (y0, y1) = span(y, h64, oh as u64);
        for x in 0..ow as u64 {
            let (x0, x1) = span(x, w64, ow as u64);
            let (mut sum, mut n) = (0.0f64, 0u64);
            for sy in y0..y1 {
                for sx in x0..x1 {
                    #[allow(clippy::cast_possible_truncation)] // below w * h, a usize
                    let c = celsius.get((sy * w64 + sx) as usize).copied().unwrap_or(f32::NAN);
                    if c.is_finite() {
                        sum += f64::from(c);
                        n += 1;
                    }
                }
            }
            #[allow(clippy::cast_possible_truncation, clippy::cast_precision_loss)] // a mean of f32 values
            let mean = if n > 0 { (sum / n as f64) as f32 } else { f32::NAN };
            match color_of(&lut, mean, stats.min, stats.max) {
                Some([r, g, b]) => out.extend_from_slice(&[r, g, b, 255]),
                None => out.extend_from_slice(&NO_DATA),
            }
        }
    }
    Some((ow, oh, out))
}
