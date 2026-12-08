//! Alarm thresholds: a named temperature limit that a measurement's maximum, minimum, mean or median is checked
//! against, from above or from below, for every measurement or a chosen few (`docs/measurements.md`, Alarms).

use serde::Serialize;

use crate::difference::Stat;
use crate::measure::Reading;
use crate::uncertainty::ReadingBudget;

/// The most thresholds a file's analysis has.
pub const MAX_THRESHOLDS: usize = 100;

/// A limit's bound, °C (exclusive): the bound the analysis puts on every temperature it holds.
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
}

impl Verdict {
    /// As written in exports: `"crossed"`, `"clear"`, `"undecided"`, `"no reading"`.
    pub fn id(self) -> &'static str {
        match self {
            Verdict::Crossed => "crossed",
            Verdict::Clear => "clear",
            Verdict::Undecided => "undecided",
            Verdict::NoReading => "no reading",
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

/// A named limit, checked against measurement `only`'s (indices from 0; `None`: every measurement) `of`.
#[derive(Debug, Clone, PartialEq)]
pub struct Threshold {
    pub name: String,
    pub when: When,
    /// °C.
    pub limit_c: f64,
    pub of: Stat,
    pub only: Option<Vec<usize>>,
}

impl Threshold {
    /// Whether it checks measurement `index`.
    pub fn applies_to(&self, index: usize) -> bool {
        self.only.as_ref().is_none_or(|o| o.contains(&index))
    }

    /// Its verdict on a reading with uncertainty `u`. Only the maximum, minimum and mean have an uncertainty: the
    /// median's is not propagated, so it is checked as it is.
    pub fn verdict(&self, reading: Option<&Reading>, u: Uncertainty<'_>) -> Verdict {
        let Some(read) = reading.map(|r| self.of.of(r)).filter(|v| v.is_finite()) else { return Verdict::NoReading };
        // Compared as readings are kept (32-bit): a limit typed as a reading shows is that reading, not past it.
        #[allow(clippy::cast_possible_truncation)] // a limit is below 10⁶ °C
        let limit = self.limit_c as f32;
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

    /// How it reads, `"max above 60"`: its statistic, side and limit (°C, as given).
    pub fn rule(&self) -> String {
        format!("{} {} {}", self.of.id(), self.when.id(), self.limit_c)
    }
}

/// A limit as given (°C): finite and within the analysis's bound.
pub fn check_limit(limit_c: f64) -> Result<f64, String> {
    if limit_c.is_finite() && limit_c.abs() < MAX_LIMIT_C {
        Ok(limit_c)
    } else {
        Err(format!("a limit is a temperature (°C) below {MAX_LIMIT_C:e} in size"))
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
