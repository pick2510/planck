//! A building's surfaces against its inside climate (`docs/building.md`): the temperature factor fRsi, and the
//! critical surface temperature at or below which a surface is at risk of mould or condensation.
//!
//! The temperature factor of the inside surface is EN ISO 13788's (and EN ISO 10211's)
//! `fRsi = (θsi − θe) / (θi − θe)`: θsi the surface temperature, θi the inside air's and θe the outside air's. It is 1
//! for a surface at the inside air's temperature, 0 for one at the outside's.
//!
//! A surface is at risk where its temperature is at or below the critical one: the highest of the temperature at
//! which the inside air reaches the surface humidity limit there (80 % for mould by default, EN ISO 13788's critical
//! surface humidity; 100 % is the dew point, condensation), and, with an fRsi limit and the outside temperature, the
//! one where fRsi falls to the limit. The humidity criterion is the same as comparing fRsi with the minimum fRsi
//! worked out as EN ISO 13788 does (the fRsi of the surface at the humidity limit); an fRsi limit given adds a fixed
//! one, as some national rules set.
//!
//! EN ISO 13788 applies these to monthly means in steady state, with a design inside humidity and the standard's
//! surface resistances. From one thermogram, with the air temperatures and humidity at that moment, they are an
//! indicator for screening the surfaces, not that standard's assessment.

use crate::humidity::{Climate, HIGHEST_C, LOWEST_C};

/// The surface humidity limit unless another is given, per cent: EN ISO 13788's critical surface humidity for mould
/// growth.
pub const HUMIDITY_LIMIT_PCT: f64 = 80.0;
/// The lowest surface humidity limit, per cent.
pub const LOWEST_HUMIDITY_LIMIT_PCT: f64 = 50.0;
/// The smallest difference between the inside and outside air temperatures (kelvin) fRsi is worked out for: nearer,
/// it divides by almost nothing.
pub const MIN_DIFFERENCE_K: f64 = 1.0;

/// When a surface is at risk.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Limits {
    /// The surface humidity at or above which it is (per cent, from [`LOWEST_HUMIDITY_LIMIT_PCT`] to 100).
    pub humidity_pct: f64,
    /// The fRsi at or below which it is (above 0, below 1); `None`: none.
    pub frsi: Option<f64>,
}

impl Default for Limits {
    fn default() -> Self {
        Limits { humidity_pct: HUMIDITY_LIMIT_PCT, frsi: None }
    }
}

impl Limits {
    /// The limits, or why they can't be.
    pub fn new(humidity_pct: f64, frsi: Option<f64>) -> Result<Limits, String> {
        if !(LOWEST_HUMIDITY_LIMIT_PCT..=100.0).contains(&humidity_pct) {
            return Err(format!(
                "the surface humidity limit must be from {LOWEST_HUMIDITY_LIMIT_PCT} to 100 % (100: the dew point), not {humidity_pct}"
            ));
        }
        if let Some(f) = frsi
            && !(f > 0.0 && f < 1.0)
        {
            return Err(format!("the fRsi limit must be above 0 and below 1, not {f}"));
        }
        Ok(Limits { humidity_pct, frsi })
    }
}

/// The inside climate, the outside air temperature where given, and the limits.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Building {
    pub climate: Climate,
    /// °C, at least [`MIN_DIFFERENCE_K`] below the inside air's.
    pub outside_c: Option<f64>,
    pub limits: Limits,
}

/// Whether `outside_c` can go with `climate`: a finite temperature in the humidity formula's range, at least
/// [`MIN_DIFFERENCE_K`] below the inside air's.
pub fn check_outside(climate: &Climate, outside_c: f64) -> Result<f64, String> {
    if !(LOWEST_C..=HIGHEST_C).contains(&outside_c) {
        return Err(format!("the outside air temperature must be from {LOWEST_C} to {HIGHEST_C} °C, not {outside_c}"));
    }
    if climate.air_c - outside_c < MIN_DIFFERENCE_K {
        return Err(format!(
            "the outside air must be at least {MIN_DIFFERENCE_K} K colder than the inside air ({} °C) for fRsi, not {outside_c} °C",
            climate.air_c
        ));
    }
    Ok(outside_c)
}

impl Building {
    /// The temperature factor of a surface at `surface_c`; `None` without the outside temperature, or for a surface
    /// temperature that isn't finite.
    pub fn frsi(&self, surface_c: f64) -> Option<f64> {
        let e = self.outside_c?;
        surface_c.is_finite().then_some((surface_c - e) / (self.climate.air_c - e))
    }

    /// The surface temperature at the humidity limit (the dew point at 100 %); `None` outside the formula's range.
    pub fn humidity_critical_c(&self) -> Option<f64> {
        self.climate.surface_at_humidity_c(self.limits.humidity_pct)
    }

    /// The surface temperature at the fRsi limit; `None` without the limit or the outside temperature.
    pub fn frsi_critical_c(&self) -> Option<f64> {
        let (e, f) = (self.outside_c?, self.limits.frsi?);
        Some(e + f * (self.climate.air_c - e))
    }

    /// The critical surface temperature: a surface at or below it is at risk. The higher of the two criteria's;
    /// `None` where neither gives one.
    pub fn critical_c(&self) -> Option<f64> {
        match (self.humidity_critical_c(), self.frsi_critical_c()) {
            (Some(a), Some(b)) => Some(a.max(b)),
            (a, b) => a.or(b),
        }
    }

    /// The minimum temperature factor, worked out as EN ISO 13788 does: the fRsi of a surface at the humidity limit,
    /// with these inside and outside temperatures (above 1 where the inside air is more humid than the limit); `None`
    /// without the outside temperature, or a temperature at the limit in the formula's range (one past its top is
    /// only known to be at least 50 °C).
    pub fn frsi_min(&self) -> Option<f64> {
        let t = self.humidity_critical_c().filter(|&t| t < HIGHEST_C)?;
        self.frsi(t)
    }
}
