//! From raw sensor values to object temperatures.
//!
//! A radiometric camera reports a raw value `S` that is linear in the radiation reaching the detector. The
//! camera's calibration maps a black-body temperature `T` (kelvin) to the raw value it would produce:
//!
//! ```text
//! W(T) = R1 / (R2 · (exp(B / T) − F)) − O          T(W) = B / ln(R1 / (R2 · (W + O)) + F)
//! ```
//!
//! (a fitted form of Planck's law; the constants `R1, R2, B, F, O` are stored per camera in the file).
//!
//! The detector sees the object through the atmosphere and, optionally, an external infrared window. With
//! emissivity `ε`, atmospheric transmission `τ` and window transmission `w`, the measurement equation is
//!
//! ```text
//! S = τ₂ · ( w · ( τ₁ · (ε·W_obj + (1−ε)·W_refl) + (1−τ₁)·W_atm ) + (1−w)·W_win ) + (1−τ₂)·W_atm
//! ```
//!
//! where `τ₁` is the path object→window and `τ₂` window→camera. Each is taken as `√τ(d)`, so `τ₁·τ₂ = τ(d)` and
//! with `w = 1` the equation is exactly the textbook one, `S = ε·τ·W_obj + (1−ε)·τ·W_refl + (1−τ)·W_atm`.
//! (Evaluating the model at `d/2` for each half would not do that: `τ(d/2)² ≠ τ(d)`.)
//! We solve it for `W_obj` and invert the calibration.
//!
//! Atmospheric transmission uses the two-band model whose coefficients (`X, α1, α2, β1, β2`) are stored in
//! the file: `τ(d) = X·exp(−√d·(α1 + β1·√h)) + (1−X)·exp(−√d·(α2 + β2·√h))`, with `h` the water-vapour content
//! from relative humidity and air temperature. Sources: `docs/formats.md`.

use serde::Serialize;

/// Calibration constants and measurement conditions of a radiometric thermogram.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct Radiometry {
    pub planck_r1: f64,
    pub planck_r2: f64,
    pub planck_b: f64,
    pub planck_f: f64,
    pub planck_o: f64,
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
    /// Raw value a black body at `celsius` would produce.
    pub fn raw_from_celsius(&self, celsius: f64) -> f64 {
        let t = celsius + KELVIN;
        self.planck_r1 / (self.planck_r2 * ((self.planck_b / t).exp() - self.planck_f)) - self.planck_o
    }

    /// Black-body temperature (°C) for a raw value; `NaN` where the calibration has no solution.
    pub fn celsius_from_raw(&self, raw: f64) -> f64 {
        let arg = self.planck_r1 / (self.planck_r2 * (raw + self.planck_o)) + self.planck_f;
        if arg.is_nan() || arg <= 0.0 {
            return f64::NAN;
        }
        let ln = arg.ln();
        if ln.is_nan() || ln <= 0.0 {
            return f64::NAN;
        }
        self.planck_b / ln - KELVIN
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
        let w = self.window_transmission;
        let w_refl = self.raw_from_celsius(self.reflected_c);
        let w_atm = self.raw_from_celsius(self.atmosphere_c);
        // S = gain·W_obj + offset.
        let (gain, offset) = if (w - 1.0).abs() < 1e-9 {
            // No window: one air path over the whole distance.
            let tau = self.transmission(self.distance_m);
            (tau * e, tau * (1.0 - e) * w_refl + (1.0 - tau) * w_atm)
        } else {
            // Window halfway: object→window and window→camera share the air path's transmission equally
            // (√τ each), so the result approaches the no-window case smoothly as w → 1.
            let tau = self.transmission(self.distance_m).sqrt();
            let w_win = self.raw_from_celsius(self.window_c);
            let offset = tau * (w * (tau * (1.0 - e) * w_refl + (1.0 - tau) * w_atm) + (1.0 - w) * w_win) + (1.0 - tau) * w_atm;
            (tau * w * tau * e, offset)
        };
        Converter { radiometry: *self, gain, offset }
    }

    /// Whether the constants can produce temperatures at all.
    pub fn is_usable(&self) -> bool {
        let finite = [self.planck_r1, self.planck_r2, self.planck_b, self.planck_f, self.planck_o, self.emissivity].iter().all(|v| v.is_finite());
        finite && self.planck_r1 != 0.0 && self.planck_r2 != 0.0 && self.planck_b > 0.0 && self.emissivity > 0.0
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
    /// Object temperature in °C for a raw sensor value; `NaN` where there is none.
    pub fn celsius(&self, raw: f64) -> f64 {
        if self.gain.is_nan() || self.gain.abs() <= f64::EPSILON {
            return f64::NAN;
        }
        self.radiometry.celsius_from_raw((raw - self.offset) / self.gain)
    }

    /// The raw value an object at `celsius` produces under these conditions (inverse of [`Self::celsius`]).
    pub fn raw(&self, celsius: f64) -> f64 {
        self.gain * self.radiometry.raw_from_celsius(celsius) + self.offset
    }
}
