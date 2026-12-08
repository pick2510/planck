//! Moist air at a surface: the dew point of the inside air and the relative humidity the air has where it touches a
//! surface of a given temperature (`docs/building.md`).
//!
//! The saturation vapour pressure over water is the Magnus form with the coefficients of Alduchov and Eskridge
//! (1996), "Improved Magnus form approximation of saturation vapor pressure", Journal of Applied Meteorology 35(4),
//! 601–609 (their AERK): `e_s(t) = 6.1094 hPa · exp(17.625 · t / (t + 243.04 °C))`, recommended by them from −40 to
//! 50 °C, where it is within 0.4 % of the reference values. Every temperature here, given or worked out, is in that
//! range or there is no result: outside it the formula is not claimed to hold.
//!
//! Over water also below 0 °C (a surface's dew, not frost). EN ISO 13788 differs there: it takes the saturation
//! pressure over ice below 0 °C (its other Magnus branch), so below 0 °C these values are not that standard's.

/// The Magnus coefficients (Alduchov and Eskridge 1996, AERK).
const A: f64 = 17.625;
const B: f64 = 243.04;
const E0_HPA: f64 = 6.1094;

/// The range (°C) the coefficients are recommended for, ends included.
pub const LOWEST_C: f64 = -40.0;
pub const HIGHEST_C: f64 = 50.0;

/// The inside air, given by hand: its temperature and relative humidity.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Climate {
    /// °C, from [`LOWEST_C`] to [`HIGHEST_C`].
    pub air_c: f64,
    /// Per cent, above 0 and at most 100.
    pub humidity_pct: f64,
}

impl Climate {
    /// The climate, or why it can't be one.
    pub fn new(air_c: f64, humidity_pct: f64) -> Result<Climate, String> {
        if !in_range(air_c) {
            return Err(format!(
                "the inside air temperature must be from {LOWEST_C} to {HIGHEST_C} °C (the range of the dew point formula), not {air_c}"
            ));
        }
        if !(humidity_pct > 0.0 && humidity_pct <= 100.0) {
            return Err(format!("the inside relative humidity must be above 0 and at most 100 %, not {humidity_pct}"));
        }
        Ok(Climate { air_c, humidity_pct })
    }

    /// The air's vapour pressure, hPa.
    pub fn vapour_hpa(&self) -> f64 {
        self.humidity_pct / 100.0 * saturation_hpa(self.air_c)
    }

    /// The dew point (°C): the temperature at which this air is saturated, at most the air's own (rounding may
    /// otherwise put saturated air's a hair above it); `None` below [`LOWEST_C`], the only way out of the range.
    pub fn dew_point_c(&self) -> Option<f64> {
        let g = (self.humidity_pct / 100.0).ln() + A * self.air_c / (B + self.air_c);
        // Only a finite result is clamped (`min` would turn a NaN, from a humidity so small it rounds to 0, into the
        // air's temperature).
        let t = B * g / (A - g);
        let t = if t.is_finite() { t.min(self.air_c) } else { return None };
        in_range(t).then_some(t)
    }

    /// The surface temperature (°C) at which this air reaches `humidity_pct` relative humidity (above 0, at most
    /// 100): a surface at or below it has at least that humidity. At 100 % it is the dew point. Above the air's own
    /// temperature where the air is already more humid than that. Above the formula's range it is [`HIGHEST_C`]:
    /// every surface temperature the formula covers has that humidity. `None` where it would lie below the range, or
    /// for a humidity outside (0, 100].
    pub fn surface_at_humidity_c(&self, humidity_pct: f64) -> Option<f64> {
        if !(humidity_pct > 0.0 && humidity_pct <= 100.0) {
            return None;
        }
        // The saturation pressure there is the air's vapour pressure over the humidity: Magnus inverted.
        let g = (self.vapour_hpa() * 100.0 / humidity_pct / E0_HPA).ln();
        let t = B * g / (A - g);
        if !t.is_finite() || t < LOWEST_C {
            return None;
        }
        Some(t.min(HIGHEST_C))
    }

    /// The relative humidity (%) this air has at a surface of `surface_c`: its vapour pressure over the surface
    /// temperature's saturation pressure. Above 100 % where the surface is below the dew point (the air would
    /// condense there); `None` for a surface temperature outside the formula's range, or none.
    pub fn surface_humidity_pct(&self, surface_c: f64) -> Option<f64> {
        in_range(surface_c).then(|| 100.0 * self.vapour_hpa() / saturation_hpa(surface_c))
    }
}

/// The saturation vapour pressure over water at `t` °C, hPa.
pub fn saturation_hpa(t: f64) -> f64 {
    E0_HPA * (A * t / (t + B)).exp()
}

fn in_range(t: f64) -> bool {
    (LOWEST_C..=HIGHEST_C).contains(&t)
}
