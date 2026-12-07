//! Temperature differences between measurements: one measurement's maximum, minimum, mean or median less another's
//! (or less another of its own), in kelvin (`docs/measurements.md`).

use serde::Serialize;

use crate::measure::{Measurement, Reading, Shape};

/// Which of a measurement's temperatures a difference takes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Stat {
    Max,
    Min,
    Mean,
    Median,
}

impl Stat {
    pub const ALL: [Stat; 4] = [Stat::Max, Stat::Min, Stat::Mean, Stat::Median];

    /// As written and read: `"max"`, `"min"`, `"mean"`, `"median"`.
    pub fn id(self) -> &'static str {
        match self {
            Stat::Max => "max",
            Stat::Min => "min",
            Stat::Mean => "mean",
            Stat::Median => "median",
        }
    }

    /// The statistic `id` names (ignoring case).
    pub fn parse(id: &str) -> Option<Stat> {
        Stat::ALL.into_iter().find(|s| s.id().eq_ignore_ascii_case(id.trim()))
    }

    /// Its value in a reading, °C.
    pub fn of(self, r: &Reading) -> f32 {
        match self {
            Stat::Max => r.max,
            Stat::Min => r.min,
            Stat::Mean => r.mean,
            Stat::Median => r.median,
        }
    }
}

/// One side of a difference: measurement `index`'s (from 0) `stat`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Term {
    pub index: usize,
    pub stat: Stat,
}

/// `a` less `b`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Difference {
    pub a: Term,
    pub b: Term,
}

impl Difference {
    /// `a`'s temperature less `b`'s, kelvin; `None` where either reads none (or is no measurement in `readings`).
    pub fn value(&self, readings: &[Option<Reading>]) -> Option<f32> {
        let side = |t: Term| readings.get(t.index).copied().flatten().map(|r| t.stat.of(&r)).filter(|v| v.is_finite());
        Some(side(self.a)? - side(self.b)?).filter(|v| v.is_finite())
    }

    /// How it reads, `"Sp1 − Bx1 max"`: each side's name, and its statistic but for a spot's (a spot has one
    /// temperature).
    pub fn label(&self, measurements: &[Measurement]) -> String {
        format!("{} − {}", term_label(self.a, measurements), term_label(self.b, measurements))
    }

    /// The difference after measurement `removed` is taken out of the list: `None` when it is one of its sides,
    /// else with the measurements after it one place nearer.
    pub fn after_removal(self, removed: usize) -> Option<Difference> {
        let shift = |t: Term| match t.index.cmp(&removed) {
            std::cmp::Ordering::Less => Some(t),
            std::cmp::Ordering::Equal => None,
            std::cmp::Ordering::Greater => Some(Term { index: t.index - 1, ..t }),
        };
        Some(Difference { a: shift(self.a)?, b: shift(self.b)? })
    }
}

/// A side as it reads: `"Bx1 max"`, a spot's name alone, `"measurement 7"` for one that isn't there.
pub fn term_label(t: Term, measurements: &[Measurement]) -> String {
    match measurements.get(t.index) {
        None => format!("measurement {}", t.index.saturating_add(1)),
        Some(m) if matches!(m.shape, Shape::Spot { .. }) => m.display_label(),
        Some(m) => format!("{} {}", m.display_label(), t.stat.id()),
    }
}
