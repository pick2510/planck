//! Pixel-by-pixel comparison of a thermogram's temperatures with a reference image of the same size, for checking
//! planck against other software (docs/validation.md).
//!
//! The reference is a raster of temperatures: a single-band TIFF or 16-bit PNG in planck's own formats
//! ([`crate::plain`]), or a CSV file as camera makers' programs export it ([`read_csv`]). Pixels without a
//! temperature in either are left out and counted.

use serde::Serialize;

use crate::{Error, MAX_PIXELS, Result, Thermogram, Unit};

/// Temperatures in °C, row by row from the top left; `NaN` where there is none.
#[derive(Debug, Clone, PartialEq)]
pub struct Raster {
    pub width: usize,
    pub height: usize,
    pub celsius: Vec<f32>,
}

impl From<&Thermogram> for Raster {
    fn from(t: &Thermogram) -> Self {
        Raster { width: t.width(), height: t.height(), celsius: t.celsius().to_vec() }
    }
}

/// A target the comparison is held to: the roadmap's provisional software verification targets (P0). They are
/// for checking software against software, not a camera's accuracy.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct Target {
    pub name: &'static str,
    /// The largest value that meets it, in kelvin.
    pub limit_k: f64,
}

/// Mean bias, mean absolute error, root mean square error and largest deviation.
pub const TARGETS: [Target; 4] = [
    Target { name: "mean bias", limit_k: 0.05 },
    Target { name: "mean absolute error", limit_k: 0.1 },
    Target { name: "root mean square error", limit_k: 0.15 },
    Target { name: "largest deviation", limit_k: 0.5 },
];

/// The pixel that differs most.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct Worst {
    pub x: usize,
    pub y: usize,
    pub celsius: f64,
    pub reference_celsius: f64,
}

/// How the thermogram's temperatures differ from the reference's (thermogram − reference), in kelvin.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Comparison {
    pub width: usize,
    pub height: usize,
    /// Pixels with a temperature in both.
    pub compared: usize,
    /// Pixels with a temperature in the reference only.
    pub missing: usize,
    /// Pixels with a temperature in the thermogram only.
    pub missing_in_reference: usize,
    pub mean_bias_k: f64,
    pub mean_absolute_error_k: f64,
    pub rms_error_k: f64,
    pub largest_deviation_k: f64,
    /// `None` when no pixel was compared.
    pub worst: Option<Worst>,
}

impl Comparison {
    /// Each target with this comparison's value and whether it is met (the bias by its size). With no pixel
    /// compared, none is met.
    pub fn against_targets(&self) -> [(Target, f64, bool); 4] {
        let values = [self.mean_bias_k.abs(), self.mean_absolute_error_k, self.rms_error_k, self.largest_deviation_k];
        let mut out = [(TARGETS[0], 0.0, false); 4];
        for ((slot, target), value) in out.iter_mut().zip(TARGETS).zip(values) {
            *slot = (target, value, self.compared > 0 && value <= target.limit_k);
        }
        out
    }

    /// Whether every target is met.
    pub fn meets_targets(&self) -> bool {
        self.against_targets().iter().all(|(_, _, ok)| *ok)
    }
}

/// Compares `t` with `reference`, pixel by pixel; refuses images of different sizes.
pub fn compare(t: &Raster, reference: &Raster) -> Result<Comparison> {
    if (t.width, t.height) != (reference.width, reference.height) {
        return Err(Error::Unsupported(format!(
            "the reference is {}×{} pixels, the thermogram {}×{}",
            reference.width, reference.height, t.width, t.height
        )));
    }
    let (mut n, mut missing, mut missing_ref) = (0usize, 0usize, 0usize);
    let (mut sum, mut sum_abs, mut sum_sq) = (0.0f64, 0.0f64, 0.0f64);
    let mut worst: Option<(usize, f64, f64, f64)> = None;
    for (i, (&a, &b)) in t.celsius.iter().zip(&reference.celsius).enumerate() {
        match (a.is_finite(), b.is_finite()) {
            (true, true) => {
                let (a, b) = (f64::from(a), f64::from(b));
                let d = a - b;
                n += 1;
                sum += d;
                sum_abs += d.abs();
                sum_sq += d * d;
                if worst.is_none_or(|(_, w, _, _)| d.abs() > w) {
                    worst = Some((i, d.abs(), a, b));
                }
            }
            (false, true) => missing += 1,
            (true, false) => missing_ref += 1,
            (false, false) => {}
        }
    }
    #[allow(clippy::cast_precision_loss)] // pixel counts are far below 2^52
    let count = n as f64;
    let mean = |s: f64| if n == 0 { 0.0 } else { s / count };
    let width = t.width.max(1);
    Ok(Comparison {
        width: t.width,
        height: t.height,
        compared: n,
        missing,
        missing_in_reference: missing_ref,
        mean_bias_k: mean(sum),
        mean_absolute_error_k: mean(sum_abs),
        rms_error_k: mean(sum_sq).sqrt(),
        largest_deviation_k: worst.map_or(0.0, |w| w.1),
        worst: worst.map(|(i, _, a, b)| Worst { x: i % width, y: i / width, celsius: a, reference_celsius: b }),
    })
}

/// Reads temperatures from a CSV file, in `unit`: one row of the image per line, as camera makers' programs
/// export them.
///
/// - Separators: `;` (then a decimal comma is allowed), a tab, `,`, or spaces; the first data line decides.
/// - Lines before the first one that is all numbers are a header and skipped; so are empty lines. After that,
///   every line has the same number of values.
/// - An empty field is a pixel without a temperature.
pub fn read_csv(data: &[u8], unit: Unit) -> Result<Raster> {
    let text = std::str::from_utf8(data).map_err(|_| Error::Malformed("CSV is not UTF-8 text".to_owned()))?;
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    let mut rows: Vec<Vec<f32>> = Vec::new();
    let mut sep: Option<Sep> = None;
    let mut cells = 0usize;
    for (number, line) in text.lines().enumerate() {
        let line = line.trim();
        if line.is_empty() {
            continue;
        }
        let s = sep.unwrap_or_else(|| Sep::of(line));
        match s.parse(line, unit) {
            Some(row) => {
                if let Some(first) = rows.first()
                    && row.len() != first.len()
                {
                    return Err(Error::Malformed(format!("CSV line {} has {} values, the first data line {}", number + 1, row.len(), first.len())));
                }
                cells = cells.saturating_add(row.len());
                if cells > MAX_PIXELS {
                    return Err(Error::Unsupported(format!("CSV has more than {MAX_PIXELS} values")));
                }
                sep = Some(s);
                rows.push(row);
            }
            None if rows.is_empty() => {} // a header line
            None => return Err(Error::Malformed(format!("CSV line {} is not all numbers", number + 1))),
        }
    }
    let width = rows.first().map_or(0, Vec::len);
    if width == 0 {
        return Err(Error::Malformed("CSV holds no temperatures".to_owned()));
    }
    let height = rows.len();
    Ok(Raster { width, height, celsius: rows.into_iter().flatten().collect() })
}

#[derive(Clone, Copy, PartialEq)]
enum Sep {
    Semicolon,
    Tab,
    Comma,
    Space,
}

impl Sep {
    fn of(line: &str) -> Sep {
        if line.contains(';') {
            Sep::Semicolon
        } else if line.contains('\t') {
            Sep::Tab
        } else if line.contains(',') {
            Sep::Comma
        } else {
            Sep::Space
        }
    }

    /// The line's values in °C; `None` if a field is not a number.
    fn parse(self, line: &str, unit: Unit) -> Option<Vec<f32>> {
        let fields: Vec<&str> = match self {
            Sep::Semicolon => line.split(';').collect(),
            Sep::Tab => line.split('\t').collect(),
            Sep::Comma => line.split(',').collect(),
            Sep::Space => line.split_whitespace().collect(),
        };
        // A trailing separator ends some exports' lines.
        let fields = match fields.split_last() {
            Some((last, rest)) if last.trim().is_empty() && !rest.is_empty() => rest,
            _ => fields.as_slice(),
        };
        let mut out = Vec::with_capacity(fields.len());
        for f in fields {
            let f = f.trim().trim_matches('"').trim();
            if f.is_empty() {
                out.push(f32::NAN);
                continue;
            }
            let f = if self == Sep::Semicolon { f.replace(',', ".") } else { f.to_owned() };
            let v: f32 = f.parse().ok().filter(|v: &f32| v.is_finite())?;
            out.push(unit.to_celsius(v));
        }
        Some(out)
    }
}
