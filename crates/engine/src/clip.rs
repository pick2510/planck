//! Copying values as text, and pasting them back onto the open file.
//!
//! Parameters, measurements and the colour scale are copied as one line of JSON, the command that sets them again:
//! `{"cmd":"params.set","params":{…}}`, `{"cmd":"measure.add",…}` or `{"cmd":"scale.set",…}` (the range with its
//! colours, breaks and transparency; a `range.set` copied by an earlier planck still pastes). Pasting runs that
//! command on the open file, and only one of these. Readings and a temperature are copied as text for a
//! spreadsheet or a report: they have nothing to paste back.

use planck_thermogram::measure::{self, Measurement, Shape};
use serde_json::{Map, Value, json};

use std::collections::HashSet;

use crate::{MAX_MEASUREMENTS, Session, kind};

/// What to copy.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum CopyWhat {
    /// The measurement parameters (emissivity, reflected temperature, …).
    Parameters,
    /// One measurement, or all.
    Measurements(Option<usize>),
    /// The colour scale: its low and high, colours or breaks, and transparency.
    Range,
    /// One measurement's readings, or all, as tab-separated text with a header.
    Readings(Option<usize>),
    /// The temperature of the thermal pixel at `x`, `y`.
    Temperature(f32, f32),
}

/// What a copied text sets when pasted: `"parameters"`, `"measurements"` or `"range"`; `None` for anything else.
pub fn paste_kind(text: &str) -> Option<&'static str> {
    parse(text).ok().map(|(cmd, _)| what(cmd))
}

fn what(cmd: &str) -> &'static str {
    match cmd {
        "params.set" => "parameters",
        "measure.add" => "measurements",
        _ => "range",
    }
}

const PASTABLE: [&str; 4] = ["params.set", "measure.add", "range.set", "scale.set"];

/// The command a copied text holds, and its parameters.
fn parse(text: &str) -> Result<(&'static str, Map<String, Value>), String> {
    let nothing = || "the clipboard holds no planck parameters, measurements or range".to_owned();
    let Ok(Value::Object(mut o)) = serde_json::from_str::<Value>(text.trim()) else {
        return Err(nothing());
    };
    let cmd = o.get("cmd").and_then(Value::as_str).and_then(|c| PASTABLE.into_iter().find(|p| *p == c)).ok_or_else(nothing)?;
    let Some(Value::Object(params)) = o.remove("params") else {
        return Err(nothing());
    };
    if o.len() != 1 {
        return Err(nothing());
    }
    Ok((cmd, params))
}

/// A number as JSON, written as short as the f32 it is (0.1, not 0.10000000149011612).
fn num(v: f32) -> Value {
    format!("{v}").parse::<f64>().ok().filter(|v| v.is_finite()).map_or(Value::Null, Value::from)
}

/// A shape as `measure.add` takes it (a box or ellipse with its corner at the top left, as a camera's one drawn
/// backwards is shown).
fn shape_json(shape: &Shape) -> Value {
    let points = |ps: &[(f32, f32)]| Value::Array(ps.iter().map(|&(x, y)| json!([num(x), num(y)])).collect());
    match &shape.normalized() {
        &Shape::Spot { x, y } => json!([num(x), num(y)]),
        &Shape::Area { x, y, w, h } => json!([num(x), num(y), num(w), num(h)]),
        &Shape::Ellipse { x1, y1, x2, y2 } => json!({ "ellipse": [num(x1), num(y1), num(x2), num(y2)] }),
        &Shape::Line { x1, y1, x2, y2 } => points(&[(x1, y1), (x2, y2)]),
        Shape::Polyline { points: ps } => points(ps),
        Shape::Polygon { points: ps } => json!({ "polygon": points(ps) }),
    }
}

impl Session {
    /// The text to put on the clipboard for `what`.
    pub fn copy_text(&self, what: CopyWhat) -> Result<String, String> {
        let doc = self.doc.as_ref().ok_or("no file is open")?;
        let t = &doc.t;
        let unit = self.view.unit;
        let pick = |index: Option<usize>| -> Result<Vec<(usize, &Measurement)>, String> {
            match index {
                None => Ok(doc.measurements.iter().enumerate().collect()),
                Some(i) => doc.measurements.get(i).map(|m| vec![(i, m)]).ok_or_else(|| format!("no measurement {}", i.saturating_add(1))),
            }
        };
        match what {
            CopyWhat::Parameters => {
                let r = t
                    .metadata
                    .radiometry
                    .filter(|_| t.is_radiometric())
                    .ok_or("this file holds temperatures, not raw sensor values: it has no parameters")?;
                let mut p = Map::new();
                p.insert("emissivity".to_owned(), json!(r.emissivity));
                if r.models_atmosphere() {
                    p.insert("distance".to_owned(), json!(r.distance_m));
                    p.insert("air".to_owned(), json!(r.atmosphere_c));
                    // As a percentage, without the float noise of the scaling (0.37 → 37, not 37.00000000000001).
                    p.insert("humidity".to_owned(), json!(crate::analysis::percent(r.humidity)));
                }
                p.insert("reflected".to_owned(), json!(r.reflected_c));
                p.insert("window".to_owned(), json!(r.window_transmission));
                Ok(json!({ "cmd": "params.set", "params": p }).to_string())
            }
            CopyWhat::Measurements(index) => {
                let ms = pick(index)?;
                if ms.is_empty() {
                    return Err("there are no measurements".to_owned());
                }
                let items: Vec<Value> = ms
                    .iter()
                    .map(|(_, m)| {
                        let mut item = json!({ "shape": shape_json(&m.shape), "name": m.display_label() });
                        // Its own parameters go with it (a paste onto a file that can't take them says so).
                        if let (Some(p), Value::Object(o)) = (&m.parameters, &mut item) {
                            o.insert("parameters".to_owned(), Value::Object(crate::analysis::region_params_json(p)));
                        }
                        item
                    })
                    .collect();
                Ok(json!({ "cmd": "measure.add", "params": { "items": items } }).to_string())
            }
            CopyWhat::Range => {
                let v = self.view;
                let mut p = Map::new();
                p.insert("low".to_owned(), num(v.range.0));
                p.insert("high".to_owned(), num(v.range.1));
                if self.breaks_placed() {
                    p.insert("breaks".to_owned(), Value::Array(self.breaks().into_iter().map(num).collect()));
                } else {
                    p.insert("colours".to_owned(), json!(v.colours));
                }
                p.insert("below".to_owned(), v.below.map_or(Value::Null, num));
                p.insert("above".to_owned(), v.above.map_or(Value::Null, num));
                if let Some(i) = v.isotherm {
                    p.insert("isotherm".to_owned(), crate::analysis::isotherm_json(i));
                }
                Ok(json!({ "cmd": "scale.set", "params": p }).to_string())
            }
            CopyWhat::Readings(index) => {
                let ms = pick(index)?;
                if ms.is_empty() {
                    return Err("there are no measurements".to_owned());
                }
                let s = unit.symbol();
                // A number as a spreadsheet reads it: no unit (it is in the header), "-0.0" as "0.0", empty if none.
                let cell = |c: Option<f32>| match c.filter(|c| c.is_finite()).map(|c| unit.from_celsius(c)) {
                    Some(v) => format!("{:.1}", if (v * 10.0).round() == 0.0 { 0.0 } else { v }),
                    None => String::new(),
                };
                // A spread, not a temperature: no offset (°F and K differ from °C by one).
                let spread = |c: Option<f32>| match c.filter(|c| c.is_finite()).map(|c| unit.span_from_celsius(c)) {
                    Some(v) => format!("{v:.2}"),
                    None => String::new(),
                };
                let mut out = format!("Name\tKind\tMin ({s})\tMax ({s})\tMean ({s})\tMedian ({s})\tStd dev ({s})\n");
                // As shown: a measurement with its own parameters read with those.
                let readings = self.readings();
                for (i, m) in ms {
                    let r = readings.get(i).and_then(|r| r.0);
                    // Tabs and line breaks in a name would split its row; one starting like a formula (a file's name
                    // can be anything) gets an apostrophe first, so a spreadsheet takes it as text, not a formula.
                    let name: String = m.display_label().chars().map(|c| if c.is_control() { ' ' } else { c }).collect();
                    let name = if name.starts_with(['=', '+', '-', '@']) { format!("'{name}") } else { name };
                    out += &format!(
                        "{name}\t{}\t{}\t{}\t{}\t{}\t{}\n",
                        kind(&m.shape),
                        cell(r.map(|r| r.min)),
                        cell(r.map(|r| r.max)),
                        cell(r.map(|r| r.mean)),
                        cell(r.map(|r| r.median)),
                        spread(r.map(|r| r.std_dev))
                    );
                }
                Ok(out)
            }
            CopyWhat::Temperature(x, y) => {
                let px = |v: f32, n: usize| {
                    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)] // checked inside 0..n
                    (v.is_finite() && v >= 0.0 && v < n as f32).then(|| v.floor() as usize)
                };
                let (Some(px), Some(py)) = (px(x, t.width()), px(y, t.height())) else {
                    return Err("that point is not on the thermal image".to_owned());
                };
                // What is shown there (the picture).
                let c = self.temperature_at(px, py).filter(|c| c.is_finite()).ok_or("that pixel has no temperature")?;
                Ok(unit.format(Some(c)))
            }
        }
    }

    /// Sets what a copied text holds (parameters, measurements or a range) on the open file.
    ///
    /// Parameters the file can't take (distance, air temperature and humidity where it has no atmosphere model) are
    /// left out; a pasted measurement whose name is taken gets a number after it ("Pipe 2"), and one in the very place
    /// of one already here, or of one before it in the same paste, is left out.
    pub fn paste_text(&mut self, text: &str) -> Result<String, String> {
        let (cmd, mut params) = parse(text)?;
        let mut note = "";
        let mut skipped = 0;
        match cmd {
            "params.set" => {
                let doc = self.doc.as_ref().ok_or("no file is open")?;
                let atmosphere = doc.t.metadata.radiometry.is_some_and(|r| r.models_atmosphere());
                let had = params.len();
                if !atmosphere {
                    params.retain(|k, _| !matches!(k.as_str(), "distance" | "air" | "humidity"));
                }
                if params.len() < had {
                    note = " (without distance, air temperature and humidity: this file has no atmosphere model)";
                }
            }
            "measure.add" => {
                let doc = self.doc.as_ref().ok_or("no file is open")?;
                if let Some(Value::Array(items)) = params.get_mut("items") {
                    // Refused before any work on them: a long text from the clipboard must not hold up the window.
                    // (Whether those left fit in the file is checked when they are added.)
                    if items.is_empty() {
                        return Err("there are no measurements to paste".to_owned());
                    }
                    if items.len() > MAX_MEASUREMENTS {
                        return Err(format!("at most {MAX_MEASUREMENTS} measurements"));
                    }
                    // One in the very place of one already here (a camera puts its own in each of its files, and
                    // the same may be pasted twice), or of one pasted before it, is not added again.
                    let mut places: Vec<Shape> = doc.measurements.iter().map(|m| m.shape.normalized()).collect();
                    let before = items.len();
                    // Only items measure.add would take: any other is refused with its reason when added.
                    let well_formed = |item: &Value| {
                        item.as_object().is_some_and(|o| {
                            o.keys().all(|k| k == "shape" || k == "name" || k == "parameters")
                                && o.get("name").is_none_or(|n| n.as_str().is_some_and(|n| measure::check_name(n).is_ok()))
                                // Its local parameters too: one in the place of another but with bad parameters is
                                // refused, not left out as a repeat.
                                && crate::cmd::item_parameters(o).is_ok()
                        })
                    };
                    items.retain(|item| {
                        match item.get("shape").filter(|_| well_formed(item)).and_then(|v| crate::cmd::shape(v).ok()).map(|s| s.normalized()) {
                            Some(s) if places.contains(&s) => false,
                            Some(s) => {
                                places.push(s);
                                true
                            }
                            // Refused with its reason when added.
                            None => true,
                        }
                    });
                    skipped = before - items.len();
                    if items.is_empty() {
                        let what = if skipped == 1 { "measurement is" } else { "measurements are" };
                        return Ok(format!("Nothing pasted: the {what} already here"));
                    }
                    // The names shown, ignoring case: a pasted name already among them gets a number after it.
                    let mut taken: HashSet<String> = doc.measurements.iter().map(|m| m.display_label().to_lowercase()).collect();
                    for item in items.iter_mut() {
                        let Some(Value::String(name)) = item.get("name").cloned() else { continue };
                        let new = std::iter::once(name.clone())
                            .chain((2..100).map(|k| format!("{name} {k}")))
                            .find(|n| !taken.contains(&n.trim().to_lowercase()) && measure::check_name(n).is_ok());
                        if let Some(obj) = item.as_object_mut() {
                            match &new {
                                Some(n) => {
                                    obj.insert("name".to_owned(), Value::String(n.clone()));
                                }
                                // No free name near it: numbered like a new one.
                                None => {
                                    obj.remove("name");
                                }
                            }
                        }
                        if let Some(n) = new {
                            taken.insert(n.trim().to_lowercase());
                        }
                    }
                }
            }
            _ => {}
        }
        let msg = crate::cmd::run(self, cmd, &Value::Object(params))?;
        Ok(match cmd {
            "measure.add" => {
                let also = match skipped {
                    0 => String::new(),
                    1 => " (one left out: in the place of another)".to_owned(),
                    n => format!(" ({n} left out: each in the place of another)"),
                };
                format!("Pasted {}{also}", msg.strip_prefix("Added ").unwrap_or(&msg))
            }
            _ if msg.is_empty() || msg == "Temperatures recomputed" => format!("Pasted {}{note}", what(cmd)),
            _ => format!("Pasted {}{note}. {msg}", what(cmd)),
        })
    }
}
