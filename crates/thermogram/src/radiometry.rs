//! From raw sensor values to object temperatures.
//!
//! A radiometric camera reports a raw value `S`. The camera's calibration ([`Calibration`]) relates it to a
//! *signal* that is linear in the radiation reaching the detector, and maps a black-body temperature `T`
//! (kelvin) to the signal it would produce, `W(T)`:
//!
//! - **Fitted Planck curve** (FLIR): the signal is the raw value itself, and
//!   `W(T) = R1 / (R2 · (exp(B / T) − F)) − O`, inverted as `T(W) = B / ln(R1 / (R2 · (W + O)) + F)`
//!   (the constants `R1, R2, B, F, O` are stored per camera in the file).
//! - **Calibration table** (InfraTec): the file lists raw values for a few black-body temperatures. The
//!   signal is spectral radiance at one wavelength `λ`, `W(T) = 1 / (exp(c₂ / (λ·T)) − 1)` (Planck's law
//!   without its constant factor), and raw values are linear in it between neighbouring table points.
//!
//! The detector sees the object through the atmosphere and, optionally, an external infrared window. With
//! emissivity `ε`, atmospheric transmission `τ` and window transmission `w`, the measurement equation is
//!
//! ```text
//! S = τ₂ · ( w · ( τ₁ · (ε·W_obj + (1−ε)·W_refl) + (1−τ₁)·W_atm ) + (1−w)·W_win ) + (1−τ₂)·W_atm
//! ```
//!
//! in signal units, where `τ₁` is the path object→window and `τ₂` window→camera. Each is taken as `√τ(d)`, so
//! `τ₁·τ₂ = τ(d)` and with `w = 1` the equation is exactly the textbook one,
//! `S = ε·τ·W_obj + (1−ε)·τ·W_refl + (1−τ)·W_atm`. (Evaluating the model at `d/2` for each half would not do
//! that: `τ(d/2)² ≠ τ(d)`.) We solve it for `W_obj` and invert the calibration.
//!
//! Atmospheric transmission uses the two-band model whose coefficients (`X, α1, α2, β1, β2`) are stored in
//! FLIR files: `τ(d) = X·exp(−√d·(α1 + β1·√h)) + (1−X)·exp(−√d·(α2 + β2·√h))`, with `h` the water-vapour
//! content from relative humidity and air temperature. Files without these coefficients have all of them zero,
//! which makes `τ = 1` at every distance ([`Radiometry::models_atmosphere`]). Equations, sources, bounds
//! and verification: `docs/radiometry.md`.

use serde::Serialize;

/// Most points a calibration table holds.
pub const TABLE_LEN: usize = 5;

/// Second radiation constant `c₂ = h·c/k`, in µm·K.
const C2_UM_K: f64 = 14_387.77;

/// One calibration point: the raw value a black body at `kelvin` produces.
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize)]
pub struct TablePoint {
    pub raw: f64,
    pub kelvin: f64,
}

/// How raw sensor values relate to black-body temperatures (see the module documentation).
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Calibration {
    /// Fitted Planck curve, `raw = R1 / (R2 · (exp(B / T) − F)) − O`.
    Planck { r1: f64, r2: f64, b: f64, f: f64, o: f64 },
    /// Raw values at a few black-body temperatures, linear in spectral radiance at `wavelength_um` between
    /// them; raw values outside the points have no temperature. Only the first `len` points are used; they
    /// rise in both raw value and temperature.
    Table {
        #[serde(serialize_with = "used_points")]
        points: [TablePoint; TABLE_LEN],
        #[serde(skip)]
        len: usize,
        wavelength_um: f64,
    },
}

/// Serializes only the table points in use.
fn used_points<S: serde::Serializer>(points: &[TablePoint; TABLE_LEN], s: S) -> std::result::Result<S::Ok, S::Error> {
    // `len` is not available here, so unused points are recognised as the zero padding the readers write.
    let used: Vec<&TablePoint> = points.iter().take_while(|p| p.raw > 0.0 || p.kelvin > 0.0).collect();
    serde::Serialize::serialize(&used, s)
}

impl Calibration {
    /// Raw values the calibration covers (the table's ends); `None` for curves valid everywhere.
    pub fn raw_range(&self) -> Option<(f64, f64)> {
        let p = self.points();
        Some((p.first()?.raw, p.last()?.raw))
    }

    /// Whether the calibration says anything about a raw value: always for a fitted curve, inside the points
    /// (with the same hair of slack the conversion allows) for a table.
    pub fn covers(&self, raw: f64) -> bool {
        match self {
            Self::Planck { .. } => true,
            Self::Table { .. } => !self.signal(raw).is_nan(),
        }
    }

    /// Whether the constants can produce temperatures at all.
    pub fn is_usable(&self) -> bool {
        match *self {
            Self::Planck { r1, r2, b, f, o } => [r1, r2, b, f, o].iter().all(|v| v.is_finite()) && r1 != 0.0 && r2 != 0.0 && b > 0.0,
            Self::Table { points, len, wavelength_um } => {
                let Some(p) = points.get(..len) else { return false };
                wavelength_um.is_finite()
                    && wavelength_um > 0.0
                    && p.len() >= 2
                    && p.iter().all(|q| q.raw.is_finite() && q.kelvin.is_finite() && q.kelvin > 0.0)
                    && p.windows(2).all(|w| matches!(w, [a, b] if b.raw > a.raw && b.kelvin > a.kelvin))
            }
        }
    }

    /// The table's points in use (empty for other calibrations or a bad `len`).
    fn points(&self) -> &[TablePoint] {
        match self {
            Self::Table { points, len, .. } => points.get(..*len).unwrap_or_default(),
            Self::Planck { .. } => &[],
        }
    }

    /// Signal a black body at `kelvin` produces.
    fn signal_of_kelvin(&self, t: f64) -> f64 {
        match *self {
            Self::Planck { r1, r2, b, f, o } => r1 / (r2 * ((b / t).exp() - f)) - o,
            Self::Table { wavelength_um, .. } => radiance(wavelength_um, t),
        }
    }

    /// Black-body temperature (kelvin) for a signal; `NaN` where there is none.
    fn kelvin_of_signal(&self, s: f64) -> f64 {
        match *self {
            Self::Planck { r1, r2, b, f, o } => {
                // On the curve `exp(B/T) − F = R1 / (R2·(s + O))` is positive, whatever the sign of R1/R2. Past the
                // curve's zero it is not: no temperature there (with F > 1 the formula would otherwise give one
                // from the branch beyond the curve's pole).
                let q = r1 / (r2 * (s + o));
                if q.is_nan() || q <= 0.0 {
                    return f64::NAN;
                }
                let arg = q + f;
                let ln = arg.ln();
                if !ln.is_finite() || ln <= 0.0 {
                    return f64::NAN;
                }
                above_zero(b / ln)
            }
            Self::Table { wavelength_um, .. } => {
                if s.is_nan() || s <= 0.0 {
                    return f64::NAN;
                }
                let ln = (1.0 / s).ln_1p();
                if !ln.is_finite() || ln <= 0.0 {
                    return f64::NAN;
                }
                above_zero(C2_UM_K / (wavelength_um * ln))
            }
        }
    }

    /// Signal for a raw value.
    fn signal(&self, raw: f64) -> f64 {
        match self {
            Self::Planck { .. } => raw,
            Self::Table { wavelength_um, .. } => {
                let l = |p: &TablePoint| radiance(*wavelength_um, p.kelvin);
                piecewise(self.points(), raw, |p| p.raw, l)
            }
        }
    }

    /// Raw value for a signal (inverse of [`Self::signal`]).
    fn raw(&self, s: f64) -> f64 {
        match self {
            Self::Planck { .. } => s,
            Self::Table { wavelength_um, .. } => {
                let l = |p: &TablePoint| radiance(*wavelength_um, p.kelvin);
                piecewise(self.points(), s, l, |p| p.raw)
            }
        }
    }
}

/// A temperature in kelvin if it is one: finite and above absolute zero (hostile constants can give neither).
fn above_zero(k: f64) -> f64 {
    if k.is_finite() && k > 0.0 { k } else { f64::NAN }
}

/// Spectral radiance of a black body at `kelvin` and `wavelength_um`, without Planck's constant factor.
fn radiance(wavelength_um: f64, kelvin: f64) -> f64 {
    1.0 / (C2_UM_K / (wavelength_um * kelvin)).exp_m1()
}

/// Linear interpolation of `to` over `from` through rising points; `NaN` outside the points (the
/// calibration says nothing there) and with fewer than two points.
fn piecewise(points: &[TablePoint], v: f64, from: impl Fn(&TablePoint) -> f64, to: impl Fn(&TablePoint) -> f64) -> f64 {
    let n = points.len();
    let (Some(first), Some(last)) = (points.first(), points.last()) else { return f64::NAN };
    // A hair of slack at the ends, so values computed at a table point (rounding included) stay inside.
    let slack = (from(last) - from(first)).abs() * 1e-9;
    if n < 2 || v.is_nan() || v < from(first) - slack || v > from(last) + slack {
        return f64::NAN;
    }
    // The segment holding `v`: the first whose upper end reaches it, else the last.
    let i = points.iter().skip(1).position(|p| v <= from(p)).unwrap_or(n - 2);
    let (Some(a), Some(b)) = (points.get(i), points.get(i + 1)) else { return f64::NAN };
    let (x0, x1) = (from(a), from(b));
    if x1 == x0 || !x0.is_finite() || !x1.is_finite() {
        return f64::NAN;
    }
    to(a) + (to(b) - to(a)) * (v - x0) / (x1 - x0)
}

/// Calibration constants and measurement conditions of a radiometric thermogram.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct Radiometry {
    pub calibration: Calibration,
    /// Object emissivity, 0..1.
    pub emissivity: f64,
    /// Distance to the object, metres.
    pub distance_m: f64,
    /// Reflected apparent temperature, °C.
    pub reflected_c: f64,
    /// Air temperature, °C.
    pub atmosphere_c: f64,
    /// Relative humidity, 0..1.
    pub humidity: f64,
    /// External IR window temperature, °C.
    pub window_c: f64,
    /// External IR window transmission, 0..1 (1 = no window).
    pub window_transmission: f64,
    pub atm_alpha1: f64,
    pub atm_alpha2: f64,
    pub atm_beta1: f64,
    pub atm_beta2: f64,
    pub atm_x: f64,
}

const KELVIN: f64 = 273.15;

impl Radiometry {
    /// The parameters as text that is the same exactly when every number is (bit for bit, as written), so a cache
    /// can be keyed on them: unlike comparing the numbers, it finds parameters equal to themselves where a field the
    /// file doesn't use holds `NaN`.
    pub fn key(&self) -> String {
        format!("{self:?}")
    }

    /// The same parameters, number for number: as [`Radiometry::key`] tells, so parameters with a `NaN` in a field
    /// the file doesn't use are the same as themselves (`==` never finds them so).
    pub fn same(&self, other: &Radiometry) -> bool {
        self == other || self.key() == other.key()
    }

    /// [`Radiometry::same`] for parameters that may be missing: both missing, or both there and the same.
    pub fn same_or_none(a: Option<&Radiometry>, b: Option<&Radiometry>) -> bool {
        match (a, b) {
            (Some(a), Some(b)) => a.same(b),
            (a, b) => a.is_none() && b.is_none(),
        }
    }

    /// Raw value a black body at `celsius` would produce.
    pub fn raw_from_celsius(&self, celsius: f64) -> f64 {
        self.calibration.raw(self.calibration.signal_of_kelvin(celsius + KELVIN))
    }

    /// Black-body temperature (°C) for a raw value; `NaN` where the calibration has no solution.
    pub fn celsius_from_raw(&self, raw: f64) -> f64 {
        self.calibration.kelvin_of_signal(self.calibration.signal(raw)) - KELVIN
    }

    /// Whether the file describes the atmosphere, so distance, air temperature and humidity change anything.
    pub fn models_atmosphere(&self) -> bool {
        [self.atm_alpha1, self.atm_alpha2, self.atm_beta1, self.atm_beta2].iter().any(|v| *v != 0.0 && v.is_finite())
    }

    /// Atmospheric transmission over `distance` metres.
    pub fn transmission(&self, distance: f64) -> f64 {
        let t = self.atmosphere_c;
        let h = self.humidity.clamp(0.0, 1.0) * (1.5587 + 0.06939 * t - 0.00027816 * t * t + 0.00000068455 * t * t * t).exp();
        let sd = distance.max(0.0).sqrt();
        let sh = h.max(0.0).sqrt();
        let x = self.atm_x;
        let tau = x * (-sd * (self.atm_alpha1 + self.atm_beta1 * sh)).exp() + (1.0 - x) * (-sd * (self.atm_alpha2 + self.atm_beta2 * sh)).exp();
        if tau.is_finite() { tau.clamp(0.0, 1.0) } else { 1.0 }
    }

    /// Prepares the per-image terms so converting a pixel is one multiply-add and a logarithm.
    pub fn converter(&self) -> Converter {
        let e = self.emissivity;
        let window = self.window_transmission;
        let w = |c: f64| self.calibration.signal_of_kelvin(c + KELVIN);
        let w_refl = w(self.reflected_c);
        let w_atm = w(self.atmosphere_c);
        // The air's own radiation over a path of transmission `tau`; nothing (not even a NaN air temperature)
        // where the air lets everything through.
        let air = |tau: f64| if tau >= 1.0 { 0.0 } else { (1.0 - tau) * w_atm };
        // S = gain·W_obj + offset.
        let (gain, offset) = if (window - 1.0).abs() < 1e-9 {
            // No window: one air path over the whole distance.
            let tau = self.transmission(self.distance_m);
            (tau * e, tau * (1.0 - e) * w_refl + air(tau))
        } else {
            // Window halfway: object→window and window→camera share the air path's transmission equally
            // (√τ each), so the result approaches the no-window case smoothly as w → 1.
            let tau = self.transmission(self.distance_m).sqrt();
            let w_win = w(self.window_c);
            let offset = tau * (window * (tau * (1.0 - e) * w_refl + air(tau)) + (1.0 - window) * w_win) + air(tau);
            (tau * window * tau * e, offset)
        };
        Converter { radiometry: *self, gain, offset }
    }

    /// Whether the constants can produce temperatures at all.
    pub fn is_usable(&self) -> bool {
        self.problem().is_none()
    }

    /// Why these values cannot give temperatures (for the user), or `None` if they can: an unusable
    /// calibration, an emissivity outside 0 < ε ≤ 1, a temperature that takes part at or below absolute zero, or
    /// so little of the object's radiation reaching the camera that it cannot be told apart from rounding.
    pub fn problem(&self) -> Option<String> {
        let possible = |c: f64| c.is_finite() && c > -KELVIN;
        if !self.calibration.is_usable() {
            Some("calibration is unusable".to_owned())
        } else if !(self.emissivity > 0.0 && self.emissivity <= 1.0) {
            Some(format!("emissivity {} is not above 0 and at most 1", self.emissivity))
        } else if !possible(self.reflected_c) {
            Some(format!("reflected temperature {:.1} °C is not above absolute zero", self.reflected_c))
        } else if self.models_atmosphere() && !possible(self.atmosphere_c) {
            Some(format!("air temperature {:.1} °C is not above absolute zero", self.atmosphere_c))
        } else if !(self.window_transmission > 0.0 && self.window_transmission <= 1.0) {
            Some(format!("window transmission {} is not above 0 and at most 1", self.window_transmission))
        } else if (self.window_transmission - 1.0).abs() >= 1e-9 && !possible(self.window_c) {
            Some(format!("window temperature {:.1} °C is not above absolute zero", self.window_c))
        } else if !self.converter().reaches_camera() {
            Some(format!(
                "hardly any of the object's radiation reaches the camera (emissivity × air transmission × window \
                 transmission = {:.1e}; air transmission {:.3} at {} m)",
                self.converter().gain,
                self.transmission(self.distance_m),
                self.distance_m
            ))
        } else {
            None
        }
    }
}

/// Converters for one image under any emissivity, its other parameters as they are
/// ([`Radiometry::emissivity_converters`]): an emissivity image gives each pixel its own.
#[derive(Debug, Clone, Copy)]
pub struct EmissivityConverters {
    at0: Converter,
    at1: Converter,
}

impl Radiometry {
    /// Converters for these parameters under any emissivity ([`EmissivityConverters::at`]); `None` where they give
    /// no temperatures whatever the emissivity (an unusable calibration, a temperature at or below absolute zero).
    /// The gain and the offset are linear in the emissivity, so each is worked out from those at 0 and at 1 with a
    /// multiply and an add, not the air's transmission again.
    pub fn emissivity_converters(&self) -> Option<EmissivityConverters> {
        let (mut zero, mut one) = (*self, *self);
        zero.emissivity = 0.0;
        one.emissivity = 1.0;
        one.is_usable().then(|| EmissivityConverters { at0: zero.converter(), at1: one.converter() })
    }
}

impl EmissivityConverters {
    /// The converter for emissivity `e` (0 < `e` ≤ 1), as [`Radiometry::converter`] gives it with that emissivity, up
    /// to rounding.
    pub fn at(&self, e: f64) -> Converter {
        let mut radiometry = self.at1.radiometry;
        radiometry.emissivity = e;
        Converter { radiometry, gain: self.at1.gain * e, offset: self.at0.offset + (self.at1.offset - self.at0.offset) * e }
    }
}

/// Raw-to-temperature conversion for one image (see [`Radiometry::converter`]).
#[derive(Debug, Clone, Copy)]
pub struct Converter {
    radiometry: Radiometry,
    gain: f64,
    offset: f64,
}

impl Converter {
    /// Whether enough of the object's radiation reaches the camera to solve for it: the share `ε·τ·w` is above
    /// the rounding of a double (`f64::EPSILON`).
    fn reaches_camera(&self) -> bool {
        self.gain > f64::EPSILON
    }

    /// Object temperature in °C for a raw sensor value; `NaN` where there is none.
    pub fn celsius(&self, raw: f64) -> f64 {
        if !self.reaches_camera() {
            return f64::NAN;
        }
        let cal = &self.radiometry.calibration;
        cal.kelvin_of_signal((cal.signal(raw) - self.offset) / self.gain) - KELVIN
    }

    /// The raw value an object at `celsius` produces under these conditions (inverse of [`Self::celsius`]).
    pub fn raw(&self, celsius: f64) -> f64 {
        let cal = &self.radiometry.calibration;
        cal.raw(self.gain * cal.signal_of_kelvin(celsius + KELVIN) + self.offset)
    }
}
