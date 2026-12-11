//! Pixel-by-pixel comparison of a thermogram's temperatures with a reference image of the same size, for checking
//! planck against other software (docs/validation.md).
//!
//! The reference is a raster of temperatures: a single-band TIFF or 16-bit PNG in planck's own formats
//! ([`crate::plain`]), or a CSV file as camera makers' programs export it ([`read_csv`]). Pixels without a
//! temperature in either are left out and counted; a comparison meets the targets only if there are none.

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
    pub only_in_reference: usize,
    /// Pixels with a temperature in the thermogram only.
    pub only_here: usize,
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
        let values = [self.mean_bias_k, self.mean_absolute_error_k, self.rms_error_k, self.largest_deviation_k];
        let mut out = [(TARGETS[0], 0.0, false); 4];
        for ((slot, target), value) in out.iter_mut().zip(TARGETS).zip(values) {
            *slot = (target, value, self.compared > 0 && value.abs() <= target.limit_k);
        }
        out
    }

    /// Whether every pixel with a temperature in either image has one in both, so all were compared.
    pub fn complete(&self) -> bool {
        self.compared > 0 && self.only_in_reference == 0 && self.only_here == 0
    }

    /// Whether every target is met and the comparison is [complete](Self::complete).
    pub fn meets_targets(&self) -> bool {
        self.complete() && self.against_targets().iter().all(|(_, _, ok)| *ok)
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
    for r in [t, reference] {
        if r.width.checked_mul(r.height) != Some(r.celsius.len()) {
            return Err(Error::Malformed(format!("{} temperatures for {}×{} pixels", r.celsius.len(), r.width, r.height)));
        }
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
        only_in_reference: missing,
        only_here: missing_ref,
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
/// - Separators: `;`, a tab, `,`, or spaces; the first data line decides. Fields may be quoted (not with spaces
///   separating them). A decimal comma is allowed, with `,` separating the fields only in quotes.
/// - Lines before the first one that is all numbers are a header and skipped; so are empty lines and lines of
///   separators only, and before the data lines of quoted empty fields (`"";""`). After that, every line has the
///   same number of values.
/// - An empty field, or `NaN`, is a pixel without a temperature. A line's last field, if empty and unquoted, is
///   taken as a trailing separator where that makes the line as long as the others (or in the first data line);
///   a missing last pixel there is written `NaN` or `""`.
pub fn read_csv(data: &[u8], unit: Unit) -> Result<Raster> {
    let text = std::str::from_utf8(data).map_err(|_| Error::Malformed("CSV is not UTF-8 text".to_owned()))?;
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    // All values in one buffer, counted against the cap as they come: a hostile line can't make it grow past it.
    let mut celsius: Vec<f32> = Vec::new();
    let mut width = 0usize;
    let mut sep: Option<Sep> = None;
    for (number, line) in text.lines().enumerate() {
        let line = line.trim_end_matches('\r');
        let s = sep.unwrap_or_else(|| Sep::of(line));
        // Empty, or separators only; before the data also quoted empty fields, a spacer some exports write.
        if s.fields(line).all(|f| f.trim().is_empty() || (sep.is_none() && unquote(f).is_empty())) {
            continue;
        }
        let start = celsius.len();
        let mut row_ok = true;
        for f in s.fields(line) {
            if celsius.len() >= MAX_PIXELS {
                return Err(Error::Unsupported(format!("CSV has more than {MAX_PIXELS} values")));
            }
            match value(f, unit) {
                Some(v) => celsius.push(v),
                None => {
                    row_ok = false;
                    break;
                }
            }
        }
        // A trailing separator ends some exports' lines (a quoted empty field `""` is a pixel).
        let mut n = celsius.len().saturating_sub(start);
        if row_ok && n > 1 && s.fields(line).last().is_some_and(|f| f.trim().is_empty()) && (width == 0 || n == width + 1) {
            celsius.pop();
            n -= 1;
        }
        if !row_ok {
            celsius.truncate(start);
            if sep.is_none() {
                continue; // a header line
            }
            return Err(Error::Malformed(format!("CSV line {} is not all numbers", number + 1)));
        }
        if sep.is_none() {
            sep = Some(s);
            width = n;
        } else if n != width {
            return Err(Error::Malformed(format!("CSV line {} has {n} values, the first data line {width}", number + 1)));
        }
    }
    if width == 0 {
        return Err(Error::Malformed("CSV holds no temperatures".to_owned()));
    }
    Ok(Raster { width, height: celsius.len() / width, celsius })
}

/// A field's value in °C: `NaN` for an empty field or `NaN`; `None` if it is not a number, or not finite once
/// converted.
fn value(f: &str, unit: Unit) -> Option<f32> {
    let f = unquote(f);
    if f.is_empty() || f.eq_ignore_ascii_case("nan") {
        return Some(f32::NAN);
    }
    // A comma inside a field (with `,` separating fields, only in quotes) is a decimal comma.
    let v: f32 = if f.contains(',') { f.replace(',', ".").parse().ok()? } else { f.parse().ok()? };
    Some(unit.to_celsius(v)).filter(|c| c.is_finite())
}

/// A field without surrounding spaces and quotes.
pub(crate) fn unquote(f: &str) -> &str {
    let f = f.trim();
    f.strip_prefix('"').and_then(|f| f.strip_suffix('"')).unwrap_or(f).trim()
}

#[derive(Clone, Copy, PartialEq)]
pub(crate) enum Sep {
    Semicolon,
    Tab,
    Comma,
    Space,
}

impl Sep {
    /// The separator a line uses: the first of `;`, tab and `,` that appears outside quotes, else spaces.
    pub(crate) fn of(line: &str) -> Sep {
        let outside = |c: char| {
            let mut quoted = false;
            line.chars().any(|ch| {
                if ch == '"' {
                    quoted = !quoted;
                }
                ch == c && !quoted
            })
        };
        if outside(';') {
            Sep::Semicolon
        } else if outside('\t') {
            Sep::Tab
        } else if outside(',') {
            Sep::Comma
        } else {
            Sep::Space
        }
    }

    pub(crate) fn char(self) -> Option<char> {
        match self {
            Sep::Semicolon => Some(';'),
            Sep::Tab => Some('\t'),
            Sep::Comma => Some(','),
            Sep::Space => None,
        }
    }

    /// The line's fields, lazily; a separator inside quotes belongs to the field.
    pub(crate) fn fields(self, line: &str) -> Box<dyn Iterator<Item = &str> + '_> {
        let Some(c) = self.char() else { return Box::new(line.split_whitespace()) };
        let mut quoted = false;
        Box::new(line.split(move |ch: char| {
            if ch == '"' {
                quoted = !quoted;
            }
            ch == c && !quoted
        }))
    }
}
