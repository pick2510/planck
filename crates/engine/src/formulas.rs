//! Custom formulas over the open file's measurements ([`Formula`]): added, changed and removed by command, worked
//! out in the unit shown, kept with the measurements and formulas they use (removing one takes the formulas that use
//! it along), saved in the analysis and exported with the statistics (`docs/measurements.md`, "Formulas").

use planck_thermogram::formula::{self, Expr, Formula, Inputs, Scope};
use planck_thermogram::measure::Measurement;
use serde_json::{Map, Value, json};

use crate::analysis::short;
use crate::{Doc, MAX_MEASUREMENTS, Session};

/// The most formulas a file's analysis has.
pub const MAX_FORMULAS: usize = MAX_MEASUREMENTS;

/// A formula as the viewer and the exports show it.
#[derive(Debug, Clone, PartialEq)]
pub struct Shown {
    pub name: String,
    /// The formula with the current names.
    pub text: String,
    /// Its value, `None` where it has none.
    pub value: Option<f64>,
}

fn labels(measurements: &[Measurement]) -> Vec<String> {
    measurements.iter().map(Measurement::display_label).collect()
}

fn names(formulas: &[Formula]) -> Vec<String> {
    formulas.iter().map(|f| f.name.clone()).collect()
}

/// Every formula's text with the current names.
pub(crate) fn texts(measurements: &[Measurement], formulas: &[Formula]) -> Vec<String> {
    let all = formula::Names::new(&labels(measurements), &names(formulas));
    formulas.iter().enumerate().map(|(i, f)| f.expr.text_in(&all, i)).collect()
}

/// The formulas after measurement `measurement` or formula `formula` is taken out: those that use it (or a formula
/// that does) dropped, the places after it one nearer. Returns how many were dropped.
pub(crate) fn after_removal(formulas: &mut Vec<Formula>, measurement: Option<usize>, formula: Option<usize>) -> usize {
    let mut kept: Vec<Formula> = Vec::with_capacity(formulas.len());
    // Where each old formula went: `None` once dropped.
    let mut moved: Vec<Option<usize>> = Vec::with_capacity(formulas.len());
    let mut dropped = 0;
    for (i, f) in formulas.iter().enumerate() {
        if Some(i) == formula {
            moved.push(None);
            continue;
        }
        let expr = f.expr.after_removal(measurement, None).and_then(|e| e.renumbered(&moved));
        match expr {
            Some(expr) => {
                moved.push(Some(kept.len()));
                kept.push(Formula { name: f.name.clone(), expr });
            }
            None => {
                moved.push(None);
                dropped += 1;
            }
        }
    }
    *formulas = kept;
    dropped
}

impl Doc {
    fn scope_parts(&self) -> (Vec<String>, Vec<String>) {
        (labels(&self.measurements), names(&self.formulas))
    }
}

impl Session {
    /// The open file's formulas, with the current names and their values: temperatures in the unit shown, from the
    /// readings the viewer shows and the file's parameters.
    pub fn formulas(&self) -> Vec<Shown> {
        let Some(doc) = self.doc.as_ref() else { return Vec::new() };
        if doc.formulas.is_empty() {
            return Vec::new();
        }
        let readings: Vec<_> = self.readings().iter().map(|(r, _)| *r).collect();
        // Each measurement's size on the object, for `.length` and `.area` (metres, whatever the unit shown): only
        // when a formula reads one (a large polygon's size is not free).
        let sizes: Vec<_> = if doc.formulas.iter().any(|f| f.expr.uses_size()) {
            self.sizes().iter().map(|z| z.as_ref().ok().map(|z| (z.size, z.metres))).collect()
        } else {
            Vec::new()
        };
        let parameters = doc.t.metadata.radiometry.filter(|_| doc.t.is_radiometric());
        let building = self.building();
        // Each measurement's share at risk, for `.atRisk`: only when a formula reads one.
        let at_risk: std::sync::Arc<[Option<f64>]> =
            if doc.formulas.iter().any(|f| f.expr.uses_risk()) { self.risk_shares() } else { std::sync::Arc::from([]) };
        let x = Inputs {
            readings: &readings,
            sizes: &sizes,
            parameters: parameters.as_ref(),
            building: building.as_ref(),
            at_risk: &at_risk,
            unit: self.view.unit,
        };
        let values = formula::values(&doc.formulas, &x);
        let texts = texts(&doc.measurements, &doc.formulas);
        doc.formulas.iter().zip(texts).zip(values).map(|((f, text), value)| Shown { name: f.name.clone(), text, value }).collect()
    }

    /// Adds a formula: `text` with the names there are (any measurement, parameter, and the formulas so far), named
    /// `name` or the next free `F1`, `F2`, ….
    pub fn add_formula(&mut self, name: Option<&str>, text: &str) -> Result<String, String> {
        let doc = self.doc_mut()?;
        if doc.formulas.len() >= MAX_FORMULAS {
            return Err(format!("at most {MAX_FORMULAS} formulas"));
        }
        let (ms, fs) = doc.scope_parts();
        let name = match name {
            Some(n) => formula::check_formula_name(n, fs.len(), &fs, &ms)?,
            None => formula::next_name(&fs, &ms),
        };
        let expr = Expr::parse(text, &Scope { measurements: &ms, formulas: &fs, names: None })?;
        let added = Formula { name: name.clone(), expr };
        let after = saved_len(&doc.formulas).saturating_add(saved_len(std::slice::from_ref(&added)));
        self.check_room_with(&[], None, Some(after))?;
        self.doc_mut()?.formulas.push(added);
        Ok(format!("Added the formula {name}"))
    }

    /// Changes formula `index`: its name, its text (read with the formulas above it), or both.
    pub fn set_formula(&mut self, index: usize, name: Option<&str>, text: Option<&str>) -> Result<String, String> {
        let doc = self.doc_mut()?;
        let (ms, fs) = doc.scope_parts();
        if index >= fs.len() {
            return Err(format!("no formula {}", index.saturating_add(1)));
        }
        let name = name.map(|n| formula::check_formula_name(n, index, &fs, &ms)).transpose()?;
        let expr =
            text.map(|t| Expr::parse(t, &Scope { measurements: &ms, formulas: fs.get(..index).unwrap_or_default(), names: None })).transpose()?;
        let mut changed = doc.formulas.clone();
        let f = changed.get_mut(index).ok_or_else(|| format!("no formula {}", index.saturating_add(1)))?;
        if let Some(n) = name {
            f.name = n;
        }
        if let Some(e) = expr {
            f.expr = e;
        }
        // An edit that makes the saved analysis no larger is always taken (one that makes room among them).
        let (before, after) = (saved_len(&doc.formulas), saved_len(&changed));
        if after > before {
            self.check_room_with(&[], None, Some(after))?;
        }
        self.doc_mut()?.formulas = changed;
        Ok(String::new())
    }

    /// Removes formula `index`, and the formulas below that use it.
    pub fn remove_formula(&mut self, index: usize) -> Result<String, String> {
        let doc = self.doc_mut()?;
        let name = doc.formulas.get(index).map(|f| f.name.clone()).ok_or_else(|| format!("no formula {}", index.saturating_add(1)))?;
        let dropped = after_removal(&mut doc.formulas, None, Some(index));
        Ok(format!("Removed the formula {name}{}", with(dropped)))
    }
}

/// `" and the formula that uses it"`, `" and the 3 formulas that use it"`, or nothing.
pub(crate) fn with(dropped: usize) -> String {
    match dropped {
        0 => String::new(),
        1 => " and the formula that uses it".to_owned(),
        n => format!(" and the {n} formulas that use it"),
    }
}

/// About how many bytes the formulas take in a saved analysis (at least as many): each text by place, its name with
/// room for escapes, and the keys around them.
pub(crate) fn saved_len(formulas: &[Formula]) -> u64 {
    formulas.iter().map(|f| (f.expr.stored().len() + f.name.len() * 6 + 32) as u64).fold(0, u64::saturating_add)
}

/// The formulas as an analysis saves them: each name, and the text by places (`m[i]`, `f[i]`).
pub(crate) fn to_json(formulas: &[Formula]) -> Value {
    Value::Array(formulas.iter().map(|f| json!({ "name": f.name, "formula": f.expr.stored() })).collect())
}

/// The formulas an analysis holds, over its `measurements` (none when it has none).
pub(crate) fn from_json(v: Option<&Value>, measurements: &[Measurement]) -> Result<Vec<Formula>, String> {
    let Some(v) = v else { return Ok(Vec::new()) };
    let items = v.as_array().ok_or("formulas: a list is required")?;
    if items.len() > MAX_FORMULAS {
        return Err(format!("at most {MAX_FORMULAS} formulas"));
    }
    let ms = labels(measurements);
    // The names indexed once, each formula's joining as it is read: a sidecar written by hand may use names.
    let mut index = formula::Names::new(&ms, &[]);
    let mut out: Vec<Formula> = Vec::with_capacity(items.len());
    for item in items {
        let o = item.as_object().ok_or_else(|| format!("formulas: objects, not {}", short(item)))?;
        if let Some(k) = o.keys().find(|k| !crate::analysis::keys::FORMULA.contains(&k.as_str())) {
            return Err(format!("formulas: unknown key {}", short(format!("{k:?}"))));
        }
        let fs = names(&out);
        let name = o.get("name").and_then(Value::as_str).ok_or("formulas: each has a name")?;
        // A measurement added since may share the name: the formula is shown by place then, not refused.
        // A parameter's name is kept: one saved before it became a parameter's (as `dewPoint`) still opens.
        let name = formula::check_saved_formula_name(name, fs.len(), &fs, &[]).map_err(|e| format!("formulas: {e}"))?;
        let text = o.get("formula").and_then(Value::as_str).ok_or_else(|| format!("formulas: {} has no formula", short(&name)))?;
        // Saved by places (`m[i]`, `f[i]`), which outlast renames; names are read too, for an analysis written by hand.
        let places = Scope { measurements: &ms, formulas: &fs, names: Some(&index) };
        let expr = Expr::parse(text, &places).map_err(|e| format!("formulas: {}: {e}", short(&name)))?;
        index.push_formula(&name);
        out.push(Formula { name, expr });
    }
    Ok(out)
}

/// A command's `name` and `formula`, as given.
pub(crate) fn given<'a>(p: &'a Map<String, Value>, key: &str) -> Result<Option<&'a str>, String> {
    match p.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(s)) => Ok(Some(s)),
        Some(v) => Err(format!("{key}: text, not {}", short(v))),
    }
}
