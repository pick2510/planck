//! Alarm thresholds over the open file's measurements ([`Threshold`]): added, changed and removed by command, kept
//! with the measurements they check (a threshold whose only measurements are removed goes with them), saved in the
//! analysis and exported with the statistics (`docs/measurements.md`, Alarms; `docs/analysis.md`).

use planck_thermogram::difference::Stat;
use planck_thermogram::threshold::{MAX_THRESHOLDS, On, Threshold, Uncertainty, Verdict, When, check_limit, check_only};
use serde_json::{Map, Value, json};

use crate::Session;
use crate::analysis::short;

/// A threshold as a command gives it: whichever is given (the rest kept, or the default). `only`: `Some(None)` for
/// every measurement.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ThresholdChange {
    pub name: Option<String>,
    pub side: Option<(When, f64)>,
    pub of: Option<Stat>,
    pub only: Option<Option<Vec<usize>>>,
    pub on: Option<On>,
}

impl Session {
    /// The open file's thresholds, each with its verdict on every measurement (`None` where it does not check that
    /// one), from the readings the viewer shows and their uncertainties.
    pub fn alarms(&self) -> Vec<(Threshold, Vec<Option<Verdict>>)> {
        let Some(doc) = self.doc.as_ref() else { return Vec::new() };
        if doc.thresholds.is_empty() {
            return Vec::new();
        }
        let readings = self.readings();
        let building = self.building();
        // Uncertainties propagated, or given but refused for this file (its parameters moved them past their range):
        // a reading without them is unknown.
        let propagated = doc.propagation.is_some() || doc.uncertainty_problem.is_some();
        doc.thresholds
            .iter()
            .map(|t| {
                let verdicts = (0..doc.measurements.len())
                    .map(|i| {
                        t.applies_to(i).then(|| {
                            let (reading, budget) = readings.get(i).map(|(r, b)| (r.as_ref(), b.as_ref())).unwrap_or_default();
                            t.verdict(reading, uncertainty(budget, propagated), building.as_ref())
                        })
                    })
                    .collect();
                (t.clone(), verdicts)
            })
            .collect()
    }

    /// Adds a threshold. It needs a side (`above` or `below`) and its limit; the statistic is the maximum above and
    /// the minimum below unless given; it checks the temperature unless `on` is given (fRsi or the difference to the
    /// inside air, which need the inside climate, and fRsi the outside air); it checks every measurement unless a list
    /// is given; its name is the next free `T1`, `T2`, … unless given.
    pub fn add_threshold(&mut self, c: ThresholdChange) -> Result<String, String> {
        let on = c.on.unwrap_or_default();
        if let Some(need) = on.missing(self.building().as_ref()) {
            return Err(format!("An alarm on {} needs {need}", on_text(on)));
        }
        let doc = self.doc_mut()?;
        let n = doc.measurements.len();
        if n == 0 {
            return Err("there are no measurements".to_owned());
        }
        if doc.thresholds.len() >= MAX_THRESHOLDS {
            return Err(format!("at most {MAX_THRESHOLDS} thresholds"));
        }
        let (when, limit) = c.side.ok_or("above or below is required: the limit (°C, or fRsi or K with on) and which side of it raises the alarm")?;
        let name = match c.name {
            Some(name) => free_name(&doc.thresholds, &name, None)?,
            None => default_name(&doc.thresholds),
        };
        let only = match c.only.flatten() {
            Some(o) => Some(check_only(o, n)?),
            None => None,
        };
        let t = Threshold { name, when, limit: check_limit(limit)?, of: c.of.unwrap_or(when.default_stat()), only, on };
        let msg = format!("Added the alarm {} ({})", t.name, rule_text(&t));
        doc.thresholds.push(t);
        Ok(msg)
    }

    /// Changes threshold `index`: what is given of it. `on` changed without a limit keeps the limit where it lies on
    /// the temperature scale, with the inside climate (an alarm at 12.6 °C becomes one at fRsi 0.63 for 20 °C inside
    /// and 0 °C outside), so it raises the readings it raised (to a billionth where that keeps them).
    pub fn set_threshold(&mut self, index: usize, c: ThresholdChange) -> Result<String, String> {
        let building = self.building();
        if let Some(on) = c.on
            && let Some(need) = on.missing(building.as_ref())
        {
            return Err(format!("An alarm on {} needs {need}", on_text(on)));
        }
        let doc = self.doc_mut()?;
        let n = doc.measurements.len();
        let t = doc.thresholds.get(index).ok_or_else(|| format!("no alarm {}", index.saturating_add(1)))?;
        let mut new = t.clone();
        if let Some(name) = c.name {
            new.name = free_name(&doc.thresholds, &name, Some(index))?;
        }
        if let Some((when, limit)) = c.side {
            new.when = when;
            new.limit = check_limit(limit)?;
        }
        if let Some(of) = c.of {
            new.of = of;
        }
        if let Some(on) = c.on.filter(|&on| on != new.on) {
            if c.side.is_none() {
                let at = new.limit_temperature_c(building.as_ref()).and_then(|t| on.limit_at(t, new.when, building.as_ref()));
                let at = at.ok_or_else(|| format!("give the limit too: without the inside climate, {} has none on {}", new.name, on_text(on)))?;
                new.limit = check_limit(at)?;
            }
            new.on = on;
        }
        if let Some(only) = c.only {
            new.only = match only {
                Some(o) => Some(check_only(o, n)?),
                None => None,
            };
        }
        if let Some(t) = doc.thresholds.get_mut(index) {
            *t = new;
        }
        Ok(String::new())
    }

    pub fn remove_threshold(&mut self, index: usize) -> Result<String, String> {
        let doc = self.doc_mut()?;
        if index >= doc.thresholds.len() {
            return Err(format!("no alarm {}", index.saturating_add(1)));
        }
        let t = doc.thresholds.remove(index);
        Ok(format!("Removed the alarm {}", t.name))
    }
}

/// The uncertainty a verdict allows for: none where none is given, else the reading's budget, or unknown where the
/// uncertainties are given but the reading has none.
pub(crate) fn uncertainty(budget: Option<&planck_thermogram::uncertainty::ReadingBudget>, propagated: bool) -> Uncertainty<'_> {
    match budget {
        Some(b) => Uncertainty::Known(b),
        None if propagated => Uncertainty::Unknown,
        None => Uncertainty::None,
    }
}

/// The thresholds after measurement `index` is removed, and how the message says those that went with it.
pub(crate) fn after_removal(thresholds: &mut Vec<Threshold>, index: usize) -> String {
    let before = thresholds.len();
    *thresholds = std::mem::take(thresholds).into_iter().filter_map(|t| t.after_removal(index)).collect();
    match before - thresholds.len() {
        0 => String::new(),
        1 => " and the alarm that checked only it".to_owned(),
        n => format!(" and the {n} alarms that checked only it"),
    }
}

/// `name` checked as a measurement's is, and unique among the thresholds (ignoring case) but for `except`.
fn free_name(thresholds: &[Threshold], name: &str, except: Option<usize>) -> Result<String, String> {
    let name = planck_thermogram::measure::check_name(name)?;
    let lower = name.to_lowercase();
    if thresholds.iter().enumerate().any(|(i, t)| Some(i) != except && t.name.to_lowercase() == lower) {
        return Err(format!("there is already an alarm {}", short(format!("{name:?}"))));
    }
    Ok(name)
}

/// The next free `T1`, `T2`, ….
fn default_name(thresholds: &[Threshold]) -> String {
    (1..).map(|k| format!("T{k}")).find(|n| !thresholds.iter().any(|t| t.name.eq_ignore_ascii_case(n))).unwrap_or_default()
}

/// One threshold as an analysis saves it.
fn item_json(t: &Threshold) -> Map<String, Value> {
    let mut o = Map::new();
    o.insert("name".to_owned(), json!(t.name));
    o.insert(t.when.id().to_owned(), json!(t.limit));
    o.insert("of".to_owned(), json!(t.of.id()));
    // The temperature is not written, so an analysis without other alarms reads in planck 0.3.
    if t.on != On::Temperature {
        o.insert("on".to_owned(), json!(t.on.id()));
    }
    if let Some(only) = &t.only {
        o.insert("only".to_owned(), json!(only));
    }
    o
}

/// The thresholds as an analysis saves them: each one's name, side and limit (°C, or in `on`'s unit), statistic,
/// what it checks of it (`on`, left out for the temperature), and the measurements it checks by their place in the
/// list (from 0; left out for all).
pub(crate) fn to_json(thresholds: &[Threshold]) -> Value {
    Value::Array(thresholds.iter().map(|t| Value::Object(item_json(t))).collect())
}

/// The thresholds and their verdicts as the statistics export writes them (and MCP's `inspect` shows them): each as
/// saved, and `verdicts`, one per measurement (`null` where it does not check that one).
pub fn export_json(alarms: &[(Threshold, Vec<Option<Verdict>>)]) -> Value {
    Value::Array(
        alarms
            .iter()
            .map(|(t, verdicts)| {
                let mut o = item_json(t);
                o.insert("verdicts".to_owned(), Value::Array(verdicts.iter().map(|v| v.map_or(Value::Null, |v| json!(v.id()))).collect()));
                Value::Object(o)
            })
            .collect(),
    )
}

/// The thresholds an analysis holds, over its `n` measurements (none when it has none).
pub(crate) fn from_json(v: Option<&Value>, n: usize) -> Result<Vec<Threshold>, String> {
    let Some(v) = v else { return Ok(Vec::new()) };
    let items = v.as_array().ok_or("thresholds: a list is required")?;
    // With no measurements (all removed after it was added), an alarm for every measurement checks none: kept.
    if items.len() > MAX_THRESHOLDS {
        return Err(format!("at most {MAX_THRESHOLDS} thresholds"));
    }
    let mut out: Vec<Threshold> = Vec::with_capacity(items.len());
    for item in items {
        let o = item.as_object().ok_or_else(|| format!("thresholds: objects, not {}", short(item)))?;
        if let Some(k) = o.keys().find(|k| !crate::analysis::keys::THRESHOLD.contains(&k.as_str())) {
            return Err(format!("thresholds: unknown key {}", short(format!("{k:?}"))));
        }
        let name = o.get("name").and_then(Value::as_str).ok_or("thresholds: name is required")?;
        let name = free_name(&out, name, None).map_err(|e| format!("thresholds: {e}"))?;
        let side = side(o).map_err(|e| format!("thresholds: {e}"))?.ok_or("thresholds: above or below is required")?;
        let of = match o.get("of") {
            None => side.0.default_stat(),
            Some(v) => v.as_str().and_then(Stat::parse).ok_or("thresholds: of is max, min, mean or median")?,
        };
        let only = match o.get("only") {
            None | Some(Value::Null) => None,
            Some(v) => Some(check_only(indices(v, n, "thresholds: only")?, n).map_err(|e| format!("thresholds: {e}"))?),
        };
        let on = match o.get("on") {
            None => On::Temperature,
            Some(v) => v.as_str().and_then(On::parse).ok_or_else(|| format!("thresholds: on is {}, not {}", ON_IDS, short(v)))?,
        };
        out.push(Threshold { name, when: side.0, limit: side.1, of, only, on });
    }
    Ok(out)
}

/// The side and limit in `o`: `above` or `below` (°C), one of them at most.
fn side(o: &Map<String, Value>) -> Result<Option<(When, f64)>, String> {
    let get = |k: &str, w: When| -> Result<Option<(When, f64)>, String> {
        match o.get(k) {
            None | Some(Value::Null) => Ok(None),
            Some(v) => {
                let c = v.as_f64().ok_or_else(|| format!("{k}: a number (the limit), not {}", short(v)))?;
                Ok(Some((w, check_limit(c)?)))
            }
        }
    };
    match (get("above", When::Above)?, get("below", When::Below)?) {
        (Some(_), Some(_)) => Err("give above or below, not both".to_owned()),
        (a, b) => Ok(a.or(b)),
    }
}

/// A list of measurement places (from 0) below `n`.
fn indices(v: &Value, n: usize, what: &str) -> Result<Vec<usize>, String> {
    let items = v.as_array().ok_or_else(|| format!("{what}: a list of measurements, not {}", short(v)))?;
    if items.len() > crate::MAX_MEASUREMENTS {
        return Err(format!("{what}: at most {} measurements", crate::MAX_MEASUREMENTS));
    }
    items
        .iter()
        .map(|i| {
            crate::cmd::whole_index(i)
                .filter(|&i| i < n)
                .ok_or_else(|| format!("{what}: a measurement's place in the list, from 0 to {}, not {}", n.saturating_sub(1), short(i)))
        })
        .collect()
}

/// A threshold as a command gives it (`name`, `above` or `below`, `of`, `only`: measurements by index or name, or
/// null for all).
pub(crate) fn change(s: &Session, p: &Map<String, Value>) -> Result<ThresholdChange, String> {
    let name = match p.get("name") {
        None | Some(Value::Null) => None,
        Some(Value::String(n)) => Some(n.clone()),
        Some(v) => return Err(format!("name: text, not {}", short(v))),
    };
    let of = match p.get("of") {
        None | Some(Value::Null) => None,
        Some(Value::String(id)) => Some(Stat::parse(id).ok_or_else(|| format!("of: max, min, mean or median, not {}", short(format!("{id:?}"))))?),
        Some(v) => return Err(format!("of: max, min, mean or median, not {}", short(v))),
    };
    let only = match p.get("only") {
        None => None,
        Some(Value::Null) => Some(None),
        Some(Value::Array(items)) => {
            if items.len() > crate::MAX_MEASUREMENTS {
                return Err(format!("only: at most {} measurements", crate::MAX_MEASUREMENTS));
            }
            let list = items
                .iter()
                .map(|i| match i {
                    Value::String(name) => s.find_measurement(name),
                    v => crate::cmd::whole_index(v)
                        .ok_or_else(|| format!("only: a measurement's index (a whole number from 0) or its name, not {}", short(v))),
                })
                .collect::<Result<Vec<_>, _>>()?;
            Some(Some(list))
        }
        Some(v) => return Err(format!("only: a list of measurements (index or name), or null for all, not {}", short(v))),
    };
    let on = match p.get("on") {
        None | Some(Value::Null) => None,
        Some(v) => Some(v.as_str().and_then(On::parse).ok_or_else(|| format!("on: {ON_IDS}, not {}", short(v)))?),
    };
    Ok(ThresholdChange { name, side: side(p)?, of, only, on })
}

/// What `on` may be, as messages give it.
const ON_IDS: &str = "\"temperature\", \"frsi\" or \"insideDifference\"";

/// What an alarm on `on` checks, as messages say it: "the temperature", "fRsi", "the difference to the inside air".
pub fn on_text(on: On) -> &'static str {
    match on {
        On::Temperature => "the temperature",
        On::Frsi => "fRsi",
        On::InsideDifference => "the difference to the inside air",
    }
}

/// Its limit in the unit shown: a temperature as the viewer shows it ("21.4 °C"), fRsi to its digits ("0.7"), a
/// difference as a span ("-5.0 K", "-9.0 °F").
pub fn limit_text(t: &Threshold, unit: planck_thermogram::Unit) -> String {
    #[allow(clippy::cast_possible_truncation)] // a limit is below 10⁶
    match t.on {
        On::Temperature => unit.format(Some(t.limit as f32)),
        On::Frsi => format!("{}", (t.limit * 1e6).round() / 1e6),
        On::InsideDifference => {
            // A span: kelvin, or degrees Fahrenheit with °F shown.
            let symbol = if unit == planck_thermogram::Unit::Fahrenheit { "°F" } else { "K" };
            format!("{:.1} {symbol}", unit.span_from_celsius(t.limit as f32))
        }
    }
}

/// How alarm `t` reads, its limit in the unit shown: "max above 60.0 °C", "fRsi of min below 0.7", "min − inside air
/// below -5.0 K".
pub fn rule_shown(t: &Threshold, unit: planck_thermogram::Unit) -> String {
    let (of, when, limit) = (t.of.id(), t.when.id(), limit_text(t, unit));
    match t.on {
        On::Temperature => format!("{of} {when} {limit}"),
        On::Frsi => format!("fRsi of {of} {when} {limit}"),
        On::InsideDifference => format!("{of} − inside air {when} {limit}"),
    }
}

/// How it reads in messages, its limit as given in °C terms: "max above 60 °C", "fRsi of min below
/// 0.7", "min − inside air below -5 K".
pub fn rule_text(t: &Threshold) -> String {
    match t.on.symbol() {
        "" => t.rule(),
        s => format!("{} {s}", t.rule()),
    }
}
