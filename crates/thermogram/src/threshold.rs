//! Alarm thresholds: a named limit that a measurement's maximum, minimum, mean or median is checked against, from
//! above or from below, for every measurement or a chosen few: on the temperature, or, with the inside climate, on
//! its temperature factor fRsi or its difference to the inside air (`docs/measurements.md`, Alarms).

use serde::Serialize;

use crate::building::Building;
use crate::difference::Stat;
use crate::measure::Reading;
use crate::uncertainty::ReadingBudget;

/// The most thresholds a file's analysis has.
pub const MAX_THRESHOLDS: usize = 100;

/// A limit's bound (exclusive), in its quantity's unit: the bound the analysis puts on every temperature it holds.
pub const MAX_LIMIT_C: f64 = 1e6;

/// The coverage factor of the uncertainty a verdict allows for: a limit within twice the standard uncertainty
/// (k = 2, about 95 % for a normal distribution) of the reading is undecided.
pub const COVERAGE: f64 = 2.0;

/// Which side of the limit raises the alarm.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum When {
    Above,
    Below,
}

impl When {
    /// As written and read: `"above"`, `"below"`.
    pub fn id(self) -> &'static str {
        match self {
            When::Above => "above",
            When::Below => "below",
        }
    }

    /// The statistic checked when none is given: the maximum above, the minimum below.
    pub fn default_stat(self) -> Stat {
        match self {
            When::Above => Stat::Max,
            When::Below => Stat::Min,
        }
    }
}

/// What a threshold checks of the statistic: the temperature, or what the inside climate makes of it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize)]
pub enum On {
    /// The temperature, °C.
    #[default]
    Temperature,
    /// Its temperature factor, `(θ − θe) / (θi − θe)` (`docs/building.md`), with the outside air.
    Frsi,
    /// Its difference to the inside air, `θ − θi`, K: below zero where the surface is colder.
    InsideDifference,
}

impl On {
    pub const ALL: [On; 3] = [On::Temperature, On::Frsi, On::InsideDifference];

    /// As written and read: `"temperature"`, `"frsi"`, `"insideDifference"`.
    pub fn id(self) -> &'static str {
        match self {
            On::Temperature => "temperature",
            On::Frsi => "frsi",
            On::InsideDifference => "insideDifference",
        }
    }

    /// From [`On::id`], ignoring case.
    pub fn parse(id: &str) -> Option<On> {
        On::ALL.into_iter().find(|o| o.id().eq_ignore_ascii_case(id))
    }

    /// Its unit as written after a limit in °C terms: `"°C"`, none for fRsi, `"K"`.
    pub fn symbol(self) -> &'static str {
        match self {
            On::Temperature => "°C",
            On::Frsi => "",
            On::InsideDifference => "K",
        }
    }

    /// What it needs, when `b` lacks it: the inside climate, and for fRsi the outside air.
    pub fn missing(self, b: Option<&Building>) -> Option<&'static str> {
        match (self, b) {
            (On::Temperature, _) => None,
            (_, None) => Some("the inside climate (climate.set)"),
            (On::Frsi, Some(b)) if b.outside_c.is_none() => Some("the outside air (climate.set's outside)"),
            _ => None,
        }
    }

    /// `(a, b)` with the quantity `(θ − a) / b` of a temperature `θ` (°C), `b` > 0; `None` without what it needs.
    fn affine(self, b: Option<&Building>) -> Option<(f64, f64)> {
        match self {
            On::Temperature => Some((0.0, 1.0)),
            On::Frsi => {
                let b = b?;
                let e = b.outside_c?;
                Some((e, b.climate.air_c - e)).filter(|&(_, d)| d > 0.0)
            }
            On::InsideDifference => Some((b?.climate.air_c, 1.0)),
        }
    }

    /// The quantity of a temperature `c` (°C), with what it needs from `b`.
    pub fn of_temperature(self, c: f64, b: Option<&Building>) -> Option<f64> {
        let (a, d) = self.affine(b)?;
        Some((c - a) / d)
    }

    /// The temperature (°C) at which the quantity is `v`: where a limit on it lies on the temperature scale.
    pub fn temperature_at(self, v: f64, b: Option<&Building>) -> Option<f64> {
        let (a, d) = self.affine(b)?;
        Some(a + v * d)
    }

    /// The limit on the quantity that lies at the temperature `c` (°C) as a verdict compares it (32-bit): to a
    /// billionth where that keeps it there, else the nearest value that does, so a limit moved from one quantity to
    /// another raises the same readings. Where none does (within a hair of 0 °C, finer than 64 bits step), the
    /// nearest above `c` for an alarm above and below it for one below, so a reading at `c` keeps its verdict (one
    /// between `c` and that hair may not).
    pub fn limit_at(self, c: f64, when: When, b: Option<&Building>) -> Option<f64> {
        let (a, d) = self.affine(b)?;
        #[allow(clippy::cast_possible_truncation)] // as the verdict reads a limit
        let target = c as f32;
        #[allow(clippy::cast_possible_truncation)]
        let lies = |v: f64| (a + v * d) as f32;
        let exact = (c - a) / d;
        let rounded = (exact * 1e9).round() / 1e9;
        if lies(rounded) == target {
            return Some(rounded);
        }
        if lies(exact) == target {
            return Some(exact);
        }
        // `d` > 0: the temperature grows with the quantity. A few steps of the last bit reach `c` from `exact`.
        let up = lies(exact) < target;
        let mut v = exact;
        for _ in 0..64 {
            let next = if up { v.next_up() } else { v.next_down() };
            let at = lies(next);
            if at == target {
                return Some(next);
            }
            if (at > target) == up {
                // Stepped over it: above `c` for an alarm above, below for one below.
                let higher = if up { next } else { v };
                let lower = if up { v } else { next };
                return Some(if when == When::Above { higher } else { lower });
            }
            v = next;
        }
        Some(exact)
    }
}

/// What a threshold says of one measurement.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Verdict {
    /// Past the limit, beyond the reading's expanded uncertainty when there is one.
    Crossed,
    /// On the safe side of the limit (the limit itself included), beyond the expanded uncertainty.
    Clear,
    /// The limit lies within the reading's expanded uncertainty, or that uncertainty is unknown.
    Undecided,
    /// The measurement reads no temperature.
    #[serde(rename = "no reading")]
    NoReading,
    /// What the threshold checks needs the inside climate (and for fRsi the outside air), and it is not given.
    #[serde(rename = "no climate")]
    NoClimate,
}

impl Verdict {
    /// As written in exports: `"crossed"`, `"clear"`, `"undecided"`, `"no reading"`, `"no climate"`.
    pub fn id(self) -> &'static str {
        match self {
            Verdict::Crossed => "crossed",
            Verdict::Clear => "clear",
            Verdict::Undecided => "undecided",
            Verdict::NoReading => "no reading",
            Verdict::NoClimate => "no climate",
        }
    }
}

/// The uncertainty a reading has, as far as a verdict is concerned.
#[derive(Debug, Clone, Copy)]
pub enum Uncertainty<'a> {
    /// None was given: the reading is taken as it is.
    None,
    /// Given and propagated.
    Known(&'a ReadingBudget),
    /// Given, but not known for this reading.
    Unknown,
}

/// A named limit, checked against measurement `only`'s (indices from 0; `None`: every measurement) `of`, as `on`
/// takes it.
#[derive(Debug, Clone, PartialEq)]
pub struct Threshold {
    pub name: String,
    pub when: When,
    /// In `on`'s unit: °C, fRsi, or K.
    pub limit: f64,
    pub of: Stat,
    pub only: Option<Vec<usize>>,
    pub on: On,
}

impl Threshold {
    /// Whether it checks measurement `index`.
    pub fn applies_to(&self, index: usize) -> bool {
        self.only.as_ref().is_none_or(|o| o.contains(&index))
    }

    /// Its verdict on a reading with uncertainty `u`, and the inside climate `b` where it checks what that makes of
    /// the temperature. Only the maximum, minimum and mean have an uncertainty: the median's is not propagated, so it
    /// is checked as it is. fRsi and the difference are the temperature scaled, and the climate is given by hand,
    /// without an uncertainty: so a limit on them is checked where it lies on the temperature scale, against the
    /// reading and its uncertainty there, and says what the same limit on the temperature says.
    pub fn verdict(&self, reading: Option<&Reading>, u: Uncertainty<'_>, b: Option<&Building>) -> Verdict {
        let Some(read) = reading.map(|r| self.of.of(r)).filter(|v| v.is_finite()) else { return Verdict::NoReading };
        let Some((at, per)) = self.on.affine(b) else { return Verdict::NoClimate };
        // Compared as readings are kept (32-bit): a limit typed as a reading shows is that reading, not past it.
        #[allow(clippy::cast_possible_truncation)] // a limit is below 10⁶ °C, and fRsi's θi − θe at most 90 K
        let limit = (at + self.limit * per) as f32;
        let past = match self.when {
            When::Above => read > limit,
            When::Below => read < limit,
        };
        let (v, limit) = (f64::from(read), f64::from(limit));
        let standard = match u {
            Uncertainty::None => Some(0.0),
            Uncertainty::Unknown if self.of == Stat::Median => Some(0.0),
            Uncertainty::Unknown => None,
            Uncertainty::Known(b) => match self.of {
                Stat::Max => Some(b.max.combined_k),
                Stat::Min => Some(b.min.combined_k),
                Stat::Mean => Some(b.mean.combined_k),
                Stat::Median => Some(0.0),
            },
        };
        match standard {
            Some(s) if s.is_finite() && (s == 0.0 || (v - limit).abs() > COVERAGE * s) => {
                if past {
                    Verdict::Crossed
                } else {
                    Verdict::Clear
                }
            }
            _ => Verdict::Undecided,
        }
    }

    /// The threshold after measurement `removed` is taken out of the list: the measurements after it one place
    /// nearer; `None` when it checked only measurements that are now gone.
    pub fn after_removal(mut self, removed: usize) -> Option<Threshold> {
        if let Some(only) = self.only.as_mut() {
            only.retain(|&i| i != removed);
            for i in only.iter_mut() {
                if *i > removed {
                    *i -= 1;
                }
            }
            if only.is_empty() {
                return None;
            }
        }
        Some(self)
    }

    /// How it reads, `"max above 60"`, `"fRsi of min below 0.7"`, `"min − inside air below -5"`: its statistic,
    /// side and limit (in [`On::symbol`]'s unit, as given).
    pub fn rule(&self) -> String {
        let (of, when, limit) = (self.of.id(), self.when.id(), self.limit);
        match self.on {
            On::Temperature => format!("{of} {when} {limit}"),
            On::Frsi => format!("fRsi of {of} {when} {limit}"),
            On::InsideDifference => format!("{of} − inside air {when} {limit}"),
        }
    }

    /// Where its limit lies on the temperature scale (°C), with the climate `b` where it needs one.
    pub fn limit_temperature_c(&self, b: Option<&Building>) -> Option<f64> {
        self.on.temperature_at(self.limit, b)
    }
}

/// A limit as given: finite and within the analysis's bound.
pub fn check_limit(limit: f64) -> Result<f64, String> {
    if limit.is_finite() && limit.abs() < MAX_LIMIT_C {
        Ok(limit)
    } else {
        Err(format!("a limit is a number (°C, fRsi or K) below {MAX_LIMIT_C:e} in size"))
    }
}

/// The measurements a threshold checks, as given: indices of the `n` there are, each once, in order.
pub fn check_only(mut only: Vec<usize>, n: usize) -> Result<Vec<usize>, String> {
    if only.is_empty() {
        return Err("a threshold checks at least one measurement (leave the list out for all)".to_owned());
    }
    if let Some(i) = only.iter().find(|&&i| i >= n) {
        return Err(format!("no measurement {}", i.saturating_add(1)));
    }
    only.sort_unstable();
    only.dedup();
    Ok(only)
}
