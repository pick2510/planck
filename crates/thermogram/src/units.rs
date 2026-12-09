//! Temperature units for display.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum Unit {
    #[default]
    Celsius,
    Fahrenheit,
    Kelvin,
}

impl Unit {
    pub const ALL: [Unit; 3] = [Unit::Celsius, Unit::Fahrenheit, Unit::Kelvin];

    pub fn symbol(self) -> &'static str {
        match self {
            Unit::Celsius => "°C",
            Unit::Fahrenheit => "°F",
            Unit::Kelvin => "K",
        }
    }

    /// Converts a temperature from °C to this unit.
    pub fn from_celsius(self, c: f32) -> f32 {
        match self {
            Unit::Celsius => c,
            Unit::Fahrenheit => c * 9.0 / 5.0 + 32.0,
            Unit::Kelvin => c + 273.15,
        }
    }

    /// Converts a temperature in this unit to °C.
    pub fn to_celsius(self, v: f32) -> f32 {
        match self {
            Unit::Celsius => v,
            Unit::Fahrenheit => (v - 32.0) * 5.0 / 9.0,
            Unit::Kelvin => v - 273.15,
        }
    }

    /// [`Unit::from_celsius`] in double precision, for a value kept as typed (a parameter).
    pub fn from_celsius_f64(self, c: f64) -> f64 {
        match self {
            Unit::Celsius => c,
            Unit::Fahrenheit => c * 9.0 / 5.0 + 32.0,
            Unit::Kelvin => c + 273.15,
        }
    }

    /// [`Unit::to_celsius`] in double precision.
    pub fn to_celsius_f64(self, v: f64) -> f64 {
        match self {
            Unit::Celsius => v,
            Unit::Fahrenheit => (v - 32.0) * 5.0 / 9.0,
            Unit::Kelvin => v - 273.15,
        }
    }

    /// Converts a temperature difference (a span, not a point) from °C to this unit.
    pub fn span_from_celsius(self, c: f32) -> f32 {
        match self {
            Unit::Fahrenheit => c * 9.0 / 5.0,
            Unit::Celsius | Unit::Kelvin => c,
        }
    }

    /// [`Unit::span_from_celsius`] in double precision, for a span kept as typed (an alarm's limit).
    pub fn span_from_celsius_f64(self, c: f64) -> f64 {
        match self {
            Unit::Fahrenheit => c * 9.0 / 5.0,
            Unit::Celsius | Unit::Kelvin => c,
        }
    }

    /// A span in this unit back to kelvin, in double precision: `-18` °F is `-10` K exactly.
    pub fn span_to_celsius_f64(self, v: f64) -> f64 {
        match self {
            Unit::Fahrenheit => v * 5.0 / 9.0,
            Unit::Celsius | Unit::Kelvin => v,
        }
    }

    /// `"21.4 °C"`, or `"–"` for a missing value.
    pub fn format(self, c: Option<f32>) -> String {
        match c {
            Some(c) if c.is_finite() => {
                let v = self.from_celsius(c);
                // Values that round to zero print as "0.0", not "-0.0".
                let v = if (v * 10.0).round() == 0.0 { 0.0 } else { v };
                format!("{v:.1} {}", self.symbol())
            }
            _ => "–".to_owned(),
        }
    }

    pub fn parse(s: &str) -> Option<Unit> {
        match s.trim().to_ascii_lowercase().as_str() {
            "c" | "celsius" | "°c" => Some(Unit::Celsius),
            "f" | "fahrenheit" | "°f" => Some(Unit::Fahrenheit),
            "k" | "kelvin" => Some(Unit::Kelvin),
            _ => None,
        }
    }
}
