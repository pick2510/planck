//! How uncertain inputs make a temperature uncertain: first-order propagation of the measurement parameters'
//! standard uncertainties to the object temperature (docs/radiometry.md, section 8).
//!
//! The inputs are taken as uncorrelated, so the combined standard uncertainty is the root sum of squares of each
//! input's contribution (JCGM 100:2008, the GUM, eq. 10). Each contribution is found by moving that input by its
//! uncertainty and converting again (Kragten 1994): `(T(x + u) − T(x − u)) / 2`, or one-sided where one direction
//! leaves the input's range. The result is *propagated from assumed input uncertainties*: it is not the camera's
//! accuracy, and it leaves out what the user gives no uncertainty for, the calibration among them.

use serde::Serialize;

use crate::measure::Measurement;
use crate::radiometry::{Converter, Radiometry};
use crate::{Error, Result, Thermogram};

/// Standard uncertainties of the measurement parameters (k = 1); 0 where none is given.
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize)]
pub struct Uncertainties {
    pub emissivity: f64,
    /// Kelvin.
    pub reflected_k: f64,
    /// Kelvin.
    pub atmosphere_k: f64,
    /// Metres.
    pub distance_m: f64,
    /// Relative humidity, as a fraction (0.05 is 5 percentage points).
    pub humidity: f64,
    /// Window temperature, kelvin.
    pub window_k: f64,
    pub window_transmission: f64,
}

/// A measurement parameter that can be uncertain.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Input {
    Emissivity,
    Reflected,
    Atmosphere,
    Distance,
    Humidity,
    Window,
    WindowTransmission,
}

impl Input {
    pub const ALL: [Input; 7] =
        [Input::Emissivity, Input::Reflected, Input::Atmosphere, Input::Distance, Input::Humidity, Input::Window, Input::WindowTransmission];

    pub fn label(self) -> &'static str {
        match self {
            Input::Emissivity => "emissivity",
            Input::Reflected => "reflected temperature",
            Input::Atmosphere => "air temperature",
            Input::Distance => "distance",
            Input::Humidity => "relative humidity",
            Input::Window => "window temperature",
            Input::WindowTransmission => "window transmission",
        }
    }

    /// An uncertainty of this input as text, in the input's unit: "±0.02", "±2 K", "±5 % points".
    pub fn format(self, u: f64) -> String {
        // Up to four decimals, or two significant digits where that would read as none.
        let n = |v: f64| {
            let d = if v != 0.0 && v.abs() < 1e-3 { decimals(v) } else { 4 };
            let s = format!("{v:.d$}");
            s.trim_end_matches('0').trim_end_matches('.').to_owned()
        };
        match self {
            Input::Emissivity | Input::WindowTransmission => format!("±{}", n(u)),
            Input::Reflected | Input::Atmosphere | Input::Window => format!("±{} K", n(u)),
            Input::Distance => format!("±{} m", n(u)),
            Input::Humidity => format!("±{} % points", n(u * 100.0)),
        }
    }

    /// This input's standard uncertainty in `u`.
    pub fn of(self, u: &Uncertainties) -> f64 {
        match self {
            Input::Emissivity => u.emissivity,
            Input::Reflected => u.reflected_k,
            Input::Atmosphere => u.atmosphere_k,
            Input::Distance => u.distance_m,
            Input::Humidity => u.humidity,
            Input::Window => u.window_k,
            Input::WindowTransmission => u.window_transmission,
        }
    }

    fn slot(self, r: &mut Radiometry) -> &mut f64 {
        match self {
            Input::Emissivity => &mut r.emissivity,
            Input::Reflected => &mut r.reflected_c,
            Input::Atmosphere => &mut r.atmosphere_c,
            Input::Distance => &mut r.distance_m,
            Input::Humidity => &mut r.humidity,
            Input::Window => &mut r.window_c,
            Input::WindowTransmission => &mut r.window_transmission,
        }
    }

    /// Whether the input changes anything for this file: the atmosphere's only where the file models it, the
    /// window temperature only behind a window.
    pub fn matters(self, r: &Radiometry) -> bool {
        match self {
            Input::Atmosphere | Input::Distance | Input::Humidity => r.models_atmosphere(),
            Input::Window => (r.window_transmission - 1.0).abs() >= 1e-9,
            _ => true,
        }
    }

    /// `r` with this input moved by `delta`, if that stays within the input's range and gives temperatures.
    fn moved(self, r: &Radiometry, delta: f64) -> Option<Radiometry> {
        let mut m = *r;
        let v = self.slot(&mut m);
        *v += delta;
        let inside = match self {
            Input::Distance => *v >= 0.0,
            Input::Humidity => (0.0..=1.0).contains(v),
            _ => true, // the rest is what `problem` checks
        };
        (inside && m.problem().is_none()).then_some(m)
    }
}

impl Uncertainties {
    /// The inputs with an uncertainty given, in [`Input::ALL`]'s order.
    pub fn given(&self) -> Vec<(Input, f64)> {
        Input::ALL.iter().map(|&i| (i, i.of(self))).filter(|(_, u)| *u != 0.0).collect()
    }

    pub fn is_empty(&self) -> bool {
        self.given().is_empty()
    }

    /// Why these can't be used, or `None`: each must be finite and not negative.
    pub fn problem(&self) -> Option<String> {
        Input::ALL.iter().find_map(|&i| {
            let u = i.of(self);
            (!(u.is_finite() && u >= 0.0)).then(|| format!("the uncertainty of the {} ({u}) is not a number of 0 or more", i.label()))
        })
    }
}

/// One input moved by its uncertainty, each way that stays within its range: the contribution is
/// `(T(x+u) − T(x−u)) / 2` with both, else `T(x+u) − T(x)` or `T(x) − T(x−u)`.
#[derive(Debug, Clone, Copy)]
struct Step {
    up: Option<Converter>,
    down: Option<Converter>,
}

/// One input's share of a combined uncertainty.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct Contribution {
    pub input: Input,
    /// The input's standard uncertainty, in its own unit.
    pub uncertainty: f64,
    /// The temperature's uncertainty from this input alone, kelvin (its size).
    pub kelvin: f64,
}

/// A temperature's combined standard uncertainty (k = 1) and where it comes from.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Budget {
    pub combined_k: f64,
    pub contributions: Vec<Contribution>,
}

/// The uncertainties of a measurement's minimum, maximum and mean.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ReadingBudget {
    pub min: Budget,
    pub max: Budget,
    pub mean: Budget,
}

/// The propagated uncertainties of one thermogram under one set of parameters and uncertainties. The contributions
/// depend on a pixel's raw value alone, so they are kept per raw value (at most 65 536, whatever the image's size).
#[derive(Debug, Clone)]
pub struct Propagation {
    /// The inputs given that act on this file, with their uncertainties.
    inputs: Vec<(Input, f64)>,
    /// Per input, the signed contribution in kelvin of each raw value 0..=65535; `NaN` where it is unknown or the
    /// raw value has no temperature.
    tables: Vec<Vec<f32>>,
    /// Each raw value's combined standard uncertainty in kelvin; `NaN` as above.
    combined: Vec<f32>,
}

/// Propagates `u` to the temperatures of `t`, under the parameters `t` was converted with. `Ok(None)` when no
/// uncertainty is given. Inputs the file does not use (the atmosphere's without an atmosphere model, the window's
/// temperature without a window) are left out: they change nothing.
pub fn propagate(t: &Thermogram, u: &Uncertainties) -> Result<Option<Propagation>> {
    if let Some(p) = u.problem() {
        return Err(Error::Unsupported(p));
    }
    if u.is_empty() {
        return Ok(None);
    }
    let (Some(r), Some(raw)) = (t.metadata.radiometry, t.raw.as_deref()) else {
        return Err(Error::Unsupported("uncertainties need a radiometric file (this one holds temperatures already)".to_owned()));
    };
    if let Some(p) = r.problem() {
        return Err(Error::Unsupported(format!("no temperatures to propagate to: {p}")));
    }
    let given = u.given();
    let inputs: Vec<(Input, f64)> = given.iter().copied().filter(|(i, _)| i.matters(&r)).collect();
    if inputs.is_empty() {
        let names: Vec<&str> = given.iter().map(|(i, _)| i.label()).collect();
        let (verb, names) = match names.split_last() {
            Some((last, rest)) if !rest.is_empty() => ("change", format!("{} and {last}", rest.join(", "))),
            _ => ("changes", names.join(", ")),
        };
        let window = given.iter().any(|(i, _)| *i == Input::Window);
        let air = given.iter().any(|(i, _)| *i != Input::Window);
        let why = match (air, window) {
            (true, true) => "this file has no atmosphere model and no window",
            (true, false) => "this file has no atmosphere model",
            _ => "this file has no window (its transmission is 1)",
        };
        return Err(Error::Unsupported(format!("the {names} {verb} nothing: {why}")));
    }
    let base = r.converter();
    let mut steps = Vec::with_capacity(inputs.len());
    for &(input, ui) in &inputs {
        let up = input.moved(&r, ui).map(|m| m.converter());
        let down = input.moved(&r, -ui).map(|m| m.converter());
        if up.is_none() && down.is_none() {
            let mut c = r;
            return Err(Error::Unsupported(format!(
                "the uncertainty of the {} ({ui}) reaches past its range both ways from {}, or leaves no temperatures",
                input.label(),
                *input.slot(&mut c)
            )));
        }
        steps.push(Step { up, down });
    }
    // Only the raw values the image holds.
    let mut present = vec![false; 1 << 16];
    for &v in raw {
        if let Some(p) = present.get_mut(usize::from(v)) {
            *p = true;
        }
    }
    let mut tables = vec![vec![f32::NAN; 1 << 16]; steps.len()];
    let mut combined = vec![f32::NAN; 1 << 16];
    #[allow(clippy::cast_possible_truncation)] // uncertainties fit f32
    for (v, _) in present.iter().enumerate().filter(|(_, p)| **p) {
        #[allow(clippy::cast_precision_loss)] // raw values are 16-bit
        let s = v as f64;
        let t0 = base.celsius(s);
        // Pixels whose temperature is none, as `set_radiometry` stores it.
        if !(t0 as f32).is_finite() {
            continue;
        }
        let mut sum = 0.0f64;
        for (table, step) in tables.iter_mut().zip(&steps) {
            let at = |c: &Option<Converter>| c.map(|c| c.celsius(s)).filter(|t| t.is_finite());
            // Both ways where both give a temperature, else the way that does.
            let c = match (at(&step.up), at(&step.down)) {
                (Some(a), Some(b)) => (a - b) / 2.0,
                (Some(a), None) => a - t0,
                (None, Some(b)) => t0 - b,
                (None, None) => f64::NAN,
            };
            // Beyond f32 (hostile calibrations) counts as unknown.
            let c = if (c as f32).is_finite() { c } else { f64::NAN };
            sum += c * c;
            if let Some(slot) = table.get_mut(v) {
                *slot = c as f32;
            }
        }
        if let Some(slot) = combined.get_mut(v) {
            *slot = if (sum.sqrt() as f32).is_finite() { sum.sqrt() as f32 } else { f32::NAN };
        }
    }
    Ok(Some(Propagation { inputs, tables, combined }))
}

impl Propagation {
    /// The inputs propagated (those given that act on this file), with their uncertainties.
    pub fn inputs(&self) -> &[(Input, f64)] {
        &self.inputs
    }

    /// The largest combined uncertainty of any pixel, kelvin; 0 if none is known.
    pub fn max(&self) -> f32 {
        self.combined.iter().copied().filter(|v| v.is_finite()).fold(0.0, f32::max)
    }

    /// The raw value of a pixel with a temperature.
    fn raw(t: &Thermogram, x: usize, y: usize) -> Option<usize> {
        t.at(x, y)?;
        t.raw_at(x, y).map(usize::from)
    }

    fn signed(&self, raw: usize) -> Vec<f64> {
        self.tables.iter().map(|f| f.get(raw).map_or(f64::NAN, |&c| f64::from(c))).collect()
    }

    /// Each pixel's combined standard uncertainty in kelvin, row by row; `NaN` where it has no temperature or
    /// its uncertainty is unknown.
    pub fn map(&self, t: &Thermogram) -> Vec<f32> {
        let n = t.celsius().len();
        let mut out = Vec::with_capacity(n);
        for y in 0..t.height() {
            for x in 0..t.width() {
                out.push(Self::raw(t, x, y).and_then(|r| self.combined.get(r).copied()).unwrap_or(f32::NAN));
            }
        }
        out
    }

    /// The combined standard uncertainty of one pixel of `t` (the thermogram this was propagated for), kelvin;
    /// `None` outside the image, where it has no temperature, or where its uncertainty is unknown.
    pub fn combined_at(&self, t: &Thermogram, x: usize, y: usize) -> Option<f32> {
        self.combined.get(Self::raw(t, x, y)?).copied().filter(|v| v.is_finite())
    }

    /// The budget of one pixel of `t` (the thermogram this was propagated for); `None` outside the image, where
    /// it has no temperature, or where its uncertainty is unknown (a moved input leaves it without a temperature
    /// both ways).
    pub fn at(&self, t: &Thermogram, x: usize, y: usize) -> Option<Budget> {
        self.budget(&self.signed(Self::raw(t, x, y)?))
    }

    fn budget(&self, signed: &[f64]) -> Option<Budget> {
        if signed.iter().any(|c| !c.is_finite()) {
            return None;
        }
        let contributions: Vec<Contribution> =
            self.inputs.iter().zip(signed).map(|(&(input, uncertainty), c)| Contribution { input, uncertainty, kelvin: c.abs() }).collect();
        let combined_k = contributions.iter().map(|c| c.kelvin * c.kelvin).sum::<f64>().sqrt();
        Some(Budget { combined_k, contributions })
    }

    /// The uncertainties of a measurement's reading on `t` (the thermogram this was propagated for). The
    /// inputs move every pixel together, so the mean's contribution from each input is the mean of the pixels'
    /// (signed) contributions; the minimum's and maximum's are those of the coldest and hottest pixel. `None`
    /// where the measurement reads no temperature, or a pixel it reads has no known uncertainty.
    pub fn reading(&self, m: &Measurement, t: &Thermogram) -> Option<ReadingBudget> {
        layered_reading(m, t, |_, _| Some((self, t)))
    }
}

/// The uncertainties of a measurement's reading on `t`, a picture made of several thermograms of one file (the image
/// with other parameters in places): each pixel's contributions from the propagation `layer` gives for it, with the
/// thermogram that was propagated for. As [`Propagation::reading`] otherwise; `None` also where `layer` gives none
/// for a pixel read, or the propagations don't have the same inputs.
pub fn layered_reading<'a>(
    m: &Measurement,
    t: &Thermogram,
    layer: impl Fn(usize, usize) -> Option<(&'a Propagation, &'a Thermogram)>,
) -> Option<ReadingBudget> {
    let mut first: Option<&Propagation> = None;
    let mut sum: Vec<f64> = Vec::new();
    let mut n = 0usize;
    // The coldest and hottest pixel: its temperature, raw value and the propagation it takes its contributions from.
    let mut coldest: Option<(f32, usize, &Propagation)> = None;
    let mut hottest: Option<(f32, usize, &Propagation)> = None;
    let mut unknown = false;
    m.for_each_pixel(t, |x, y| {
        let Some(c) = t.at(x, y) else { return };
        let Some((p, of)) = layer(x, y) else {
            unknown = true;
            return;
        };
        match first {
            None => {
                first = Some(p);
                sum = vec![0.0; p.tables.len()];
            }
            Some(f) if f.inputs != p.inputs => {
                unknown = true;
                return;
            }
            Some(_) => {}
        }
        // A pixel without a raw value is left out, as it has no uncertainty to give.
        let Some(raw) = Propagation::raw(of, x, y) else { return };
        for (s, f) in sum.iter_mut().zip(&p.tables) {
            let v = f.get(raw).map_or(f64::NAN, |&v| f64::from(v));
            unknown |= !v.is_finite();
            *s += v;
        }
        n += 1;
        if coldest.is_none_or(|(t, ..)| c < t) {
            coldest = Some((c, raw, p));
        }
        if hottest.is_none_or(|(t, ..)| c > t) {
            hottest = Some((c, raw, p));
        }
    });
    let p = first?;
    if n == 0 || unknown {
        return None;
    }
    #[allow(clippy::cast_precision_loss)] // pixel counts are far below 2^52
    let mean: Vec<f64> = sum.iter().map(|s| s / n as f64).collect();
    let (_, cold_raw, cold_p) = coldest?;
    let (_, hot_raw, hot_p) = hottest?;
    Some(ReadingBudget { min: p.budget(&cold_p.signed(cold_raw))?, max: p.budget(&hot_p.signed(hot_raw))?, mean: p.budget(&mean)? })
}

/// Decimals to show an uncertainty `v` with: two, or as many as give it two significant digits when it is smaller
/// (so a small uncertainty doesn't read as none).
pub fn decimals(v: f64) -> usize {
    if v == 0.0 || !v.is_finite() || v.abs() >= 0.005 {
        return 2;
    }
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)] // small, positive
    let d = (1.0 - v.abs().log10().floor()).clamp(2.0, 12.0) as usize;
    d
}
