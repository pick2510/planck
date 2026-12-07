//! Temperature differences between the open file's measurements ([`Difference`]): added, changed and removed by
//! command, kept with the measurements they refer to (a measurement removed takes its differences with it), saved
//! in the analysis and exported with the statistics (`docs/measurements.md`, `docs/analysis.md`).

use planck_thermogram::difference::{Difference, Stat, Term};
use serde_json::{Map, Value, json};

use crate::analysis::short;
use crate::{MAX_MEASUREMENTS, Session};

/// The most differences a file's analysis has.
pub const MAX_DIFFERENCES: usize = MAX_MEASUREMENTS;

/// A side of a difference as a command or a saved analysis gives it: whichever is given of the measurement and its
/// statistic (the rest kept, or the default).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct TermChange {
    pub index: Option<usize>,
    pub stat: Option<Stat>,
}

impl Session {
    /// The open file's differences and their values (kelvin; `None` where a side reads no temperature), from the
    /// readings the viewer shows.
    pub fn differences(&self) -> Vec<(Difference, Option<f32>)> {
        let Some(doc) = self.doc.as_ref() else { return Vec::new() };
        if doc.differences.is_empty() {
            return Vec::new();
        }
        let readings: Vec<_> = self.readings().iter().map(|(r, _)| *r).collect();
        doc.differences.iter().map(|d| (*d, d.value(&readings))).collect()
    }

    /// Adds a difference: measurement `a`'s statistic less `b`'s. Left out, `a` is the first measurement and `b`
    /// the first other one (with one measurement, the same); `ofA` is the maximum, and `ofB` the maximum, or where
    /// `b` is the same measurement as `a` its other end: the minimum (its maximum less its minimum), the maximum when
    /// `ofA` is the minimum.
    pub fn add_difference(&mut self, a: TermChange, b: TermChange) -> Result<String, String> {
        let doc = self.doc_mut()?;
        let n = doc.measurements.len();
        if n == 0 {
            return Err("there are no measurements".to_owned());
        }
        if doc.differences.len() >= MAX_DIFFERENCES {
            return Err(format!("at most {MAX_DIFFERENCES} differences"));
        }
        let ai = a.index.unwrap_or(0);
        let bi = b.index.unwrap_or_else(|| (0..n).find(|&i| i != ai).unwrap_or(ai));
        // A measurement less itself: less its other end, unless told otherwise.
        let b_default = if bi == ai && a.stat != Some(Stat::Min) { Stat::Min } else { Stat::Max };
        let d = Difference { a: Term { index: ai, stat: a.stat.unwrap_or(Stat::Max) }, b: Term { index: bi, stat: b.stat.unwrap_or(b_default) } };
        check(&d, n)?;
        let label = d.label(&doc.measurements);
        doc.differences.push(d);
        Ok(format!("Added the difference {label}"))
    }

    /// Changes difference `index`'s sides: what is given of each.
    pub fn set_difference(&mut self, index: usize, a: TermChange, b: TermChange) -> Result<String, String> {
        let doc = self.doc_mut()?;
        let n = doc.measurements.len();
        let d = doc.differences.get(index).ok_or_else(|| format!("no difference {}", index.saturating_add(1)))?;
        let side = |t: Term, c: TermChange| Term { index: c.index.unwrap_or(t.index), stat: c.stat.unwrap_or(t.stat) };
        let new = Difference { a: side(d.a, a), b: side(d.b, b) };
        check(&new, n)?;
        if let Some(d) = doc.differences.get_mut(index) {
            *d = new;
        }
        Ok(String::new())
    }

    pub fn remove_difference(&mut self, index: usize) -> Result<String, String> {
        let doc = self.doc_mut()?;
        if index >= doc.differences.len() {
            return Err(format!("no difference {}", index.saturating_add(1)));
        }
        let d = doc.differences.remove(index);
        Ok(format!("Removed the difference {}", d.label(&doc.measurements)))
    }
}

/// Both sides are measurements of the `n` there are.
fn check(d: &Difference, n: usize) -> Result<(), String> {
    for t in [d.a, d.b] {
        if t.index >= n {
            return Err(format!("no measurement {}", t.index.saturating_add(1)));
        }
    }
    Ok(())
}

/// The differences as an analysis saves them: each side's measurement by its place in the list (from 0) and its
/// statistic.
pub(crate) fn to_json(differences: &[Difference]) -> Value {
    Value::Array(differences.iter().map(|d| json!({ "a": d.a.index, "ofA": d.a.stat.id(), "b": d.b.index, "ofB": d.b.stat.id() })).collect())
}

/// The differences an analysis holds, of its `n` measurements (none when it has none).
pub(crate) fn from_json(v: Option<&Value>, n: usize) -> Result<Vec<Difference>, String> {
    let Some(v) = v else { return Ok(Vec::new()) };
    let items = v.as_array().ok_or("differences: a list is required")?;
    if n == 0 && !items.is_empty() {
        return Err("differences: there are no measurements to take them of".to_owned());
    }
    if items.len() > MAX_DIFFERENCES {
        return Err(format!("at most {MAX_DIFFERENCES} differences"));
    }
    items
        .iter()
        .map(|item| {
            let o = item.as_object().ok_or_else(|| format!("differences: objects, not {}", short(item)))?;
            if let Some(k) = o.keys().find(|k| !crate::analysis::keys::DIFFERENCE.contains(&k.as_str())) {
                return Err(format!("differences: unknown key {}", short(format!("{k:?}"))));
            }
            let side = |at: &str, of: &str| -> Result<Term, String> {
                let index = o
                    .get(at)
                    .and_then(Value::as_u64)
                    .and_then(|i| usize::try_from(i).ok())
                    .filter(|&i| i < n)
                    .ok_or_else(|| format!("differences: {at} is a measurement's place in the list, from 0 to {}", n.saturating_sub(1)))?;
                let stat = o
                    .get(of)
                    .and_then(Value::as_str)
                    .and_then(Stat::parse)
                    .ok_or_else(|| format!("differences: {of} is max, min, mean or median"))?;
                Ok(Term { index, stat })
            };
            Ok(Difference { a: side("a", "ofA")?, b: side("b", "ofB")? })
        })
        .collect()
}

/// A side as a command gives it: `key` a measurement's index (from 0) or name, `of` its statistic.
pub(crate) fn term_change(s: &Session, p: &Map<String, Value>, key: &str, of: &str) -> Result<TermChange, String> {
    let index = match p.get(key) {
        None | Some(Value::Null) => None,
        Some(Value::String(name)) => Some(s.find_measurement(name)?),
        Some(v) => Some(
            crate::cmd::whole_index(v)
                .ok_or_else(|| format!("{key}: a measurement's index (a whole number from 0) or its name, not {}", short(v)))?,
        ),
    };
    let stat = match p.get(of) {
        None | Some(Value::Null) => None,
        Some(Value::String(id)) => Some(Stat::parse(id).ok_or_else(|| format!("{of}: max, min, mean or median, not {}", short(format!("{id:?}"))))?),
        Some(v) => return Err(format!("{of}: max, min, mean or median, not {}", short(v))),
    };
    Ok(TermChange { index, stat })
}
