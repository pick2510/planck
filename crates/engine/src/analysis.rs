//! The analysis of a thermogram, saved beside it: its measurements, measurement parameters, colour scale and photo
//! alignment, as a sidecar file `<file>.planck.json` (e.g. `IR_0001.jpg.planck.json`). The thermogram is never
//! written. Format: `docs/analysis.md`.
//!
//! A sidecar is applied when its thermogram opens, all or nothing: one saved for another image (by the sensor
//! data's fingerprint), of an unknown version, or with anything planck can't take is reported and not applied.
//! Whether the analysis has changed since it was opened or saved is found by comparing it with what was saved or
//! opened (the *baseline*), so no setter needs to remember it.

use std::path::{Path, PathBuf};

use planck_thermogram::difference::Difference;
use planck_thermogram::formula::Formula;
use planck_thermogram::measure::{self, Measurement, Shape};
use planck_thermogram::palette::Isotherm;
use planck_thermogram::threshold::Threshold;
use planck_thermogram::{Palette, Radiometry, RegionParameters};
use serde_json::{Map, Value, json};

use crate::{MAX_MEASUREMENTS, ParamsChange, Session, View, file_name};

/// The ending of a sidecar's name, after the thermogram's whole name.
pub const SUFFIX: &str = ".planck.json";
/// The schema version this planck writes and reads.
pub const VERSION: u64 = 1;
/// A sidecar larger than this is refused unread (500 polylines of 1000 points stay well under it; it may hold some
/// hundred traced polygons of 20 000 corners, slow to read and draw but bounded).
pub const MAX_LEN: u64 = 16 << 20;

/// A name given with thermograms (a browser's pick or drop) that may be an analysis: `<file>.planck.json`, or any
/// `.json` (a browser renames a download whose name is taken: `a.jpg.planck (1).json`). What it holds decides.
pub fn may_be_sidecar(name: &str) -> bool {
    name.get(name.len().saturating_sub(5)..).is_some_and(|end| end.eq_ignore_ascii_case(".json"))
}

/// The sidecar's path for a thermogram: its whole name with [`SUFFIX`] after it, in the same folder.
pub fn sidecar_path(path: &Path) -> PathBuf {
    let mut name = path.file_name().map(std::ffi::OsStr::to_os_string).unwrap_or_default();
    name.push(SUFFIX);
    path.with_file_name(name)
}

/// What became of the open file's sidecar.
#[derive(Debug, Clone, PartialEq)]
pub enum SidecarState {
    /// There was none (or sidecars are not read).
    None,
    /// It was applied.
    Applied,
    /// It was there but not applied, for this reason. Saving doesn't write over it unless asked to.
    Refused(String),
}

/// What an analysis sets besides the view's other settings: kept to undo a refused sidecar, and to go back to the
/// file's own values.
#[derive(Clone)]
pub(crate) struct Snapshot {
    palette: Palette,
    auto_range: bool,
    climate_range: bool,
    range: (f32, f32),
    colours: u8,
    breaks: Option<Vec<f32>>,
    below: Option<f32>,
    above: Option<f32>,
    isotherm: Option<Isotherm>,
    auto_align: bool,
    shift: (f32, f32),
    measurements: Vec<Measurement>,
    radiometry: Option<Radiometry>,
    differences: Vec<Difference>,
    formulas: Vec<Formula>,
    thresholds: Vec<Threshold>,
    size: crate::size::SizeSet,
    climate: Option<crate::climate::Saved>,
    mask: Vec<Measurement>,
    notes: String,
    report: Option<crate::report::Layout>,
    emissivity: Option<std::sync::Arc<crate::emissivity::Emissivities>>,
    pair: Option<crate::pair::Pair>,
}

/// A number as JSON, as short as the f32 it is (0.1, not 0.10000000149011612); it reads back as the same f32.
pub(crate) fn num(v: f32) -> Value {
    format!("{v}").parse::<f64>().ok().filter(|v| v.is_finite()).map_or(Value::Null, Value::from)
}

fn point(x: f32, y: f32) -> Value {
    json!([num(x), num(y)])
}

/// A shape as saved: `[x, y]` a spot, `[x, y, w, h]` a box, `[[x, y], …]` a line (two points) or polyline,
/// `{"ellipse": [x1, y1, x2, y2]}` an ellipse, `{"polygon": [[x, y], …]}` a polygon. Exactly as held, so a camera's box drawn backwards stays so.
pub(crate) fn shape_json(shape: &Shape) -> Value {
    match shape {
        &Shape::Spot { x, y } => point(x, y),
        &Shape::Area { x, y, w, h } => json!([num(x), num(y), num(w), num(h)]),
        &Shape::Ellipse { x1, y1, x2, y2 } => json!({ "ellipse": [num(x1), num(y1), num(x2), num(y2)] }),
        &Shape::Line { x1, y1, x2, y2 } => json!([point(x1, y1), point(x2, y2)]),
        Shape::Polyline { points } => Value::Array(points.iter().map(|&(x, y)| point(x, y)).collect()),
        Shape::Polygon { points } => json!({ "polygon": points.iter().map(|&(x, y)| point(x, y)).collect::<Vec<_>>() }),
    }
}

/// The points a shape is saved with.
pub(crate) fn points_in(shape: &Shape) -> usize {
    match shape {
        Shape::Polygon { points } | Shape::Polyline { points } => points.len(),
        Shape::Spot { .. } => 1,
        _ => 2,
    }
}

/// The bytes [`shape_json`] takes written without spaces, exactly; counted only up to a little past `limit`, where
/// it stops (no more work than that room allows, and no text kept).
pub(crate) fn saved_len(shape: &Shape, limit: u64) -> u64 {
    // Bytes written, not kept.
    struct Count(u64);
    impl std::io::Write for Count {
        fn write(&mut self, b: &[u8]) -> std::io::Result<usize> {
            self.0 += b.len() as u64;
            Ok(b.len())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }
    let mut c = Count(0);
    match shape {
        Shape::Polygon { points } | Shape::Polyline { points } => {
            // `{"polygon":[` … `]}`, or `[` … `]`; then `[x,y]` for each point, with a comma between them.
            c.0 = if matches!(shape, Shape::Polygon { .. }) { 14 } else { 2 } + points.len().saturating_sub(1) as u64;
            for &(x, y) in points {
                c.0 += 3;
                let _ = serde_json::to_writer(&mut c, &num(x));
                let _ = serde_json::to_writer(&mut c, &num(y));
                if c.0 > limit {
                    break;
                }
            }
        }
        _ => {
            let _ = serde_json::to_writer(&mut c, &shape_json(shape));
        }
    }
    c.0
}

/// Part of a sidecar quoted in a message: at most 40 characters (a hostile sidecar may hold megabytes in one).
pub(crate) fn short(v: impl std::fmt::Display) -> String {
    let text = v.to_string();
    match text.char_indices().nth(planck_thermogram::formula::QUOTED) {
        Some((at, _)) => format!("{}…", text.get(..at).unwrap_or_default()),
        None => text,
    }
}

/// A temperature as saved: a finite number of sensible size (°C).
fn temperature(v: &Value) -> Option<f32> {
    #[allow(clippy::cast_possible_truncation)] // bounded
    v.as_f64().filter(|v| v.is_finite() && v.abs() < 1e6).map(|v| v as f32)
}

/// A coordinate as saved: a finite number of sensible size.
fn coord(v: &Value) -> Result<f32, String> {
    #[allow(clippy::cast_possible_truncation)] // bounded below
    v.as_f64().filter(|v| v.is_finite() && v.abs() < 1e9).map(|v| v as f32).ok_or_else(|| format!("{} is not a coordinate", short(v)))
}

pub(crate) fn parse_shape(v: &Value) -> Result<Shape, String> {
    match v {
        Value::Array(a) if a.first().is_some_and(Value::is_array) => {
            if a.len() > measure::MAX_POINTS {
                return Err(format!("a polyline has at most {} points", measure::MAX_POINTS));
            }
            let points = a
                .iter()
                .map(|p| match p.as_array().map(Vec::as_slice) {
                    Some([x, y]) => Ok((coord(x)?, coord(y)?)),
                    _ => Err(format!("{} is not a point [x, y]", short(p))),
                })
                .collect::<Result<Vec<_>, String>>()?;
            measure::path_shape(points)
        }
        Value::Array(a) => match a.as_slice() {
            [x, y] => Ok(Shape::Spot { x: coord(x)?, y: coord(y)? }),
            [x, y, w, h] => Ok(Shape::Area { x: coord(x)?, y: coord(y)?, w: coord(w)?, h: coord(h)? }),
            _ => Err(format!("{} is not a shape", short(v))),
        },
        Value::Object(o) if o.len() == 1 && o.keys().all(|k| keys::SHAPE.contains(&k.as_str())) => {
            match (o.get("ellipse").and_then(Value::as_array).map(Vec::as_slice), o.get("polygon").and_then(Value::as_array)) {
                (Some([x1, y1, x2, y2]), None) => Ok(Shape::Ellipse { x1: coord(x1)?, y1: coord(y1)?, x2: coord(x2)?, y2: coord(y2)? }),
                (None, Some(a)) => {
                    if a.len() > measure::MAX_CORNERS {
                        return Err(format!("a polygon has at most {} corners", measure::MAX_CORNERS));
                    }
                    let corners = a
                        .iter()
                        .map(|p| match p.as_array().map(Vec::as_slice) {
                            Some([x, y]) => Ok((coord(x)?, coord(y)?)),
                            _ => Err(format!("{} is not a point [x, y]", short(p))),
                        })
                        .collect::<Result<Vec<_>, String>>()?;
                    measure::polygon_shape(corners)
                }
                _ => Err(format!("{} is not a shape", short(v))),
            }
        }
        _ => Err(format!("{} is not a shape", short(v))),
    }
}

/// Whether some of a shape lies on a `w × h` image (a camera's box may be larger than the image, and stays so when
/// moved; a shape wholly off the image is refused).
fn touches(shape: &Shape, w: f32, h: f32) -> bool {
    let on = |x: f32, y: f32| (0.0..w).contains(&x) && (0.0..h).contains(&y);
    match *shape {
        Shape::Spot { x, y } => on(x, y),
        Shape::Area { .. } | Shape::Ellipse { .. } => {
            let (x0, y0, x1, y1) = match shape.normalized() {
                Shape::Area { x, y, w, h } => (x, y, x + w, y + h),
                Shape::Ellipse { x1, y1, x2, y2 } => (x1.min(x2), y1.min(y2), x1.max(x2), y1.max(y2)),
                _ => return false,
            };
            x0 < w && y0 < h && x1 > 0.0 && y1 > 0.0
        }
        Shape::Line { x1, y1, x2, y2 } => on(x1, y1) || on(x2, y2),
        Shape::Polyline { ref points } => points.iter().any(|&(x, y)| on(x, y)),
        // Some of its corners' box on the image (a polygon around the image touches it too).
        Shape::Polygon { ref points } => {
            let (lx, ly, hx, hy) =
                points.iter().fold((f32::INFINITY, f32::INFINITY, f32::NEG_INFINITY, f32::NEG_INFINITY), |(a, b, c, d), &(x, y)| {
                    (a.min(x), b.min(y), c.max(x), d.max(y))
                });
            lx < w && ly < h && hx > 0.0 && hy > 0.0
        }
    }
}

/// A measurement's own parameters as an analysis holds them: only those it gives.
pub(crate) fn region_params_json(p: &RegionParameters) -> Map<String, Value> {
    let mut o = Map::new();
    if let Some(e) = p.emissivity {
        o.insert("emissivity".to_owned(), json!(e));
    }
    if let Some(v) = p.reflected_c {
        o.insert("reflected".to_owned(), json!(v));
    }
    if let Some(d) = p.distance_m {
        o.insert("distance".to_owned(), json!(d));
    }
    o
}

/// The parameters as saved (radiometric files only): as `params.set` takes them, humidity in percent.
pub(crate) fn params_json(r: &Radiometry) -> Map<String, Value> {
    let mut p = Map::new();
    p.insert("emissivity".to_owned(), json!(r.emissivity));
    if r.models_atmosphere() {
        p.insert("distance".to_owned(), json!(r.distance_m));
        p.insert("air".to_owned(), json!(r.atmosphere_c));
        p.insert("humidity".to_owned(), json!(percent(r.humidity)));
    }
    p.insert("reflected".to_owned(), json!(r.reflected_c));
    p.insert("window".to_owned(), json!(r.window_transmission));
    p
}

/// A fraction as the percentage that gives it back exactly when divided by 100 (as `params.set` does), and the
/// shortest such: 0.37 → 37, not 37.00000000000001. A humidity set in percent always has one near `f × 100`; for
/// the rare fraction with none, `f × 100`.
pub(crate) fn percent(f: f64) -> f64 {
    let p = f * 100.0;
    let (mut up, mut down) = (p, p);
    let mut near = vec![p];
    for _ in 0..8 {
        up = up.next_up();
        down = down.next_down();
        near.extend([up, down]);
    }
    near.into_iter().filter(|c| (c / 100.0).to_bits() == f.to_bits()).min_by_key(|c| format!("{c}").len()).unwrap_or(p)
}

/// Refuses keys other than `keys` in `o` (`what` names the object).
fn only(o: &Map<String, Value>, what: &str, keys: &[&str]) -> Result<(), String> {
    match o.keys().find(|k| !keys.contains(&k.as_str())) {
        Some(k) => Err(format!("{what}: unknown key {}", short(format!("{k:?}")))),
        None => Ok(()),
    }
}

fn object<'a>(v: &'a Value, what: &str) -> Result<&'a Map<String, Value>, String> {
    v.as_object().ok_or_else(|| format!("{what} is an object"))
}

fn f32_of(o: &Map<String, Value>, key: &str) -> Result<Option<f32>, String> {
    match o.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(v) => temperature(v).map(Some).ok_or_else(|| format!("{key}: a temperature in °C, not {}", short(v))),
    }
}

fn bool_of(o: &Map<String, Value>, key: &str) -> Result<Option<bool>, String> {
    match o.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::Bool(b)) => Ok(Some(*b)),
        Some(v) => Err(format!("{key}: true or false, not {}", short(v))),
    }
}

/// The keys an analysis may hold, at each of its levels; the reader refuses any other. A key added here is a new kind
/// of saved data, which agents must see too: the MCP server's tests fail until its `inspect` shows it (AGENTS.md,
/// rule 5). A new level is added to [`keys::ALL`] as well.
pub mod keys {
    /// Every level, by name.
    pub const ALL: &[(&str, &[&str])] = &[
        ("analysis", ANALYSIS),
        ("file", FILE),
        ("measurement", MEASUREMENT),
        ("shape", SHAPE),
        ("parameters", PARAMETERS),
        ("measurement parameters", MEASUREMENT_PARAMETERS),
        ("scale", SCALE),
        ("alignment", ALIGNMENT),
        ("isotherm", ISOTHERM),
        ("difference", DIFFERENCE),
        ("formula", FORMULA),
        ("threshold", THRESHOLD),
        ("size", SIZE),
        ("climate", CLIMATE),
        ("risk", RISK),
        ("mask region", MASK),
        ("report", REPORT),
        ("report block", REPORT_BLOCK),
        ("emissivity image", EMISSIVITY_IMAGE),
        ("compare", COMPARE),
        ("compare registration", COMPARE_REGISTRATION),
    ];
    /// `compare`: the comparison kept with it ([`crate::pair`]), and its registration.
    pub const COMPARE: &[&str] = crate::pair::KEYS;
    pub const COMPARE_REGISTRATION: &[&str] = crate::pair::REGISTRATION_KEYS;
    /// The analysis itself.
    pub const ANALYSIS: &[&str] = &[
        "planck",
        "version",
        "savedBy",
        "file",
        "measurements",
        "parameters",
        "scale",
        "alignment",
        "differences",
        "formulas",
        "thresholds",
        "size",
        "climate",
        "risk",
        "mask",
        "notes",
        "report",
        "emissivityImage",
        "compare",
    ];
    /// `file`: the thermogram it was made on.
    pub const FILE: &[&str] = &["name", "width", "height", "fingerprint"];
    /// Each of `measurements`.
    pub const MEASUREMENT: &[&str] = &["name", "shape", "camera", "parameters"];
    /// A measurement's own `parameters`, read with instead of the image's.
    pub const MEASUREMENT_PARAMETERS: &[&str] = &["emissivity", "reflected", "distance"];
    /// A measurement's `shape` given as an object (one key: its kind); a spot, a box or a polyline is a list.
    pub const SHAPE: &[&str] = &["ellipse", "polygon"];
    /// `parameters`: the radiometry.
    pub const PARAMETERS: &[&str] = &["emissivity", "distance", "reflected", "air", "humidity", "window"];
    /// `scale`: the colour scale.
    pub const SCALE: &[&str] = &["palette", "auto", "climate", "low", "high", "colours", "breaks", "below", "above", "isotherm"];
    /// `alignment`: the visible photo's.
    pub const ALIGNMENT: &[&str] = &["auto", "shift"];
    /// Each of `differences`.
    pub const DIFFERENCE: &[&str] = &["a", "ofA", "b", "ofB"];
    /// Each of `formulas`.
    pub const FORMULA: &[&str] = &["name", "formula"];
    /// Each of `thresholds`.
    pub const THRESHOLD: &[&str] = &["name", "above", "below", "of", "only", "on"];
    /// `size`: the field of view (°) and the object distance (m) given by hand for the measurements' size.
    pub const SIZE: &[&str] = &["fov", "distance"];
    /// `climate`: the inside air given by hand, its temperature (°C) and relative humidity (%), and the outside air's
    /// temperature (°C) for fRsi.
    pub const CLIMATE: &[&str] = &["air", "humidity", "outside", "from"];
    /// `risk`: when a surface is at risk of mould or condensation (the surface humidity limit, %, and an fRsi limit),
    /// and whether those at risk are shown.
    pub const RISK: &[&str] = &["humidity", "frsi", "show"];
    /// Each of `mask` (its `parameters` as a measurement's).
    pub const MASK: &[&str] = &["name", "shape", "parameters"];
    /// `report`: the report page's layout (`docs/report.md`).
    pub const REPORT: &[&str] = &["paper", "orientation", "dpi", "textScale", "blocks"];
    /// Each of `report.blocks`: `kind` and `at`, and the options its kind takes.
    pub const REPORT_BLOCK: &[&str] = &["kind", "at", "text", "labels", "measurement", "textScale"];
    /// `emissivityImage`: one emissivity per pixel, compressed (`docs/analysis.md`).
    pub const EMISSIVITY_IMAGE: &[&str] = &["name", "width", "height", "values"];
    /// `scale.isotherm`.
    pub const ISOTHERM: &[&str] = &["from", "to", "colour"];
}

/// An analysis read from a sidecar and checked against the open file, ready to apply.
struct Parsed {
    measurements: Vec<Measurement>,
    params: Option<Map<String, Value>>,
    palette: Palette,
    /// `None`: the range follows the image.
    range: Option<(f32, f32)>,
    /// The range follows the climate (`range` its span when saved).
    climate_range: bool,
    colours: u8,
    breaks: Option<Vec<f32>>,
    below: Option<f32>,
    above: Option<f32>,
    isotherm: Option<Isotherm>,
    alignment: Option<(bool, (f32, f32))>,
    differences: Vec<Difference>,
    formulas: Vec<Formula>,
    thresholds: Vec<Threshold>,
    size: crate::size::SizeSet,
    climate: Option<crate::climate::Saved>,
    mask: Vec<Measurement>,
    notes: String,
    report: Option<crate::report::Layout>,
    emissivity: Option<std::sync::Arc<crate::emissivity::Emissivities>>,
    pair: Option<crate::pair::Pair>,
}

impl Session {
    /// The open file's analysis as saved, without the `file` part.
    pub(crate) fn analysis_core(&self) -> Result<Map<String, Value>, String> {
        let doc = self.doc.as_ref().ok_or("no file is open")?;
        let t = &doc.t;
        let measurements: Vec<Value> = doc
            .measurements
            .iter()
            .map(|m| {
                let mut o = Map::new();
                o.insert("name".to_owned(), Value::String(m.display_label()));
                o.insert("shape".to_owned(), shape_json(&m.shape));
                // As the camera stored it (a camera's measurement moved or renamed here is one's own).
                if t.measurements.iter().any(|f| f.shape == m.shape && f.display_label() == m.display_label()) {
                    o.insert("camera".to_owned(), Value::Bool(true));
                }
                // Only when it has some: an analysis without stays as an older planck reads it.
                if let Some(p) = &m.parameters {
                    o.insert("parameters".to_owned(), Value::Object(region_params_json(p)));
                }
                Value::Object(o)
            })
            .collect();
        let mut core = Map::new();
        core.insert("measurements".to_owned(), Value::Array(measurements));
        core.extend(self.analysis_rest(true)?);
        // Only when there are any: an analysis without stays as an older planck reads it.
        if !doc.formulas.is_empty() {
            core.insert("formulas".to_owned(), crate::formulas::to_json(&doc.formulas));
        }
        Ok(core)
    }

    /// What tells whether the analysis has changed, cheaply (asked every frame): the measurements and formulas as
    /// they are, and the rest as saved.
    pub(crate) fn analysis_state(&self) -> Option<Seen> {
        let doc = self.doc.as_ref()?;
        Some((doc.measurements.clone(), doc.formulas.clone(), self.analysis_rest(false).ok()?))
    }

    /// The analysis as saved, but for its measurements and formulas. Not `whole`, to tell a change (asked every frame): the
    /// emissivity image by its name and its values' fingerprint, not its values compressed.
    fn analysis_rest(&self, whole: bool) -> Result<Map<String, Value>, String> {
        let doc = self.doc.as_ref().ok_or("no file is open")?;
        let t = &doc.t;
        let v = &self.view;
        let mut scale = Map::new();
        scale.insert("palette".to_owned(), Value::String(crate::cmd::palette_id(v.palette)));
        scale.insert("auto".to_owned(), Value::Bool(v.auto_range));
        if !v.auto_range {
            scale.insert("low".to_owned(), num(v.range.0));
            scale.insert("high".to_owned(), num(v.range.1));
        }
        // Only when on: a file without it stays as earlier versions of planck read it.
        if v.climate_range {
            scale.insert("climate".to_owned(), Value::Bool(true));
        }
        if self.breaks_placed() {
            scale.insert("breaks".to_owned(), Value::Array(self.breaks().into_iter().map(num).collect()));
        } else {
            scale.insert("colours".to_owned(), json!(v.colours));
        }
        scale.insert("below".to_owned(), v.below.map_or(Value::Null, num));
        scale.insert("above".to_owned(), v.above.map_or(Value::Null, num));
        // Only when on: a file without one stays as earlier versions of planck read it.
        if let Some(i) = v.isotherm {
            scale.insert("isotherm".to_owned(), isotherm_json(i));
        }
        let mut core = Map::new();
        core.insert(
            "parameters".to_owned(),
            t.metadata.radiometry.filter(|_| t.is_radiometric()).map_or(Value::Null, |r| Value::Object(params_json(&r))),
        );
        core.insert("scale".to_owned(), Value::Object(scale));
        // Only when there are any: an analysis without stays as an older planck reads it.
        if !doc.differences.is_empty() {
            core.insert("differences".to_owned(), crate::differences::to_json(&doc.differences));
        }
        if !doc.thresholds.is_empty() {
            core.insert("thresholds".to_owned(), crate::thresholds::to_json(&doc.thresholds));
        }
        if let Some(size) = crate::size::to_json(&doc.size) {
            core.insert("size".to_owned(), size);
        }
        if let Some(c) = &doc.climate {
            core.insert("climate".to_owned(), crate::climate::to_json(c, doc.outside_c, doc.climate_from.as_deref()));
            if let Some(risk) = crate::climate::risk_to_json(&doc.limits, doc.show_risk) {
                core.insert("risk".to_owned(), risk);
            }
        }
        if !doc.mask.is_empty() {
            core.insert("mask".to_owned(), crate::masks::to_json(&doc.mask));
        }
        if let Some(notes) = crate::report::notes_json(doc) {
            core.insert("notes".to_owned(), notes);
        }
        if let Some(layout) = &doc.report {
            core.insert("report".to_owned(), layout.to_json());
        }
        if let Some(e) = &doc.emissivity {
            let image = if whole { crate::emissivity::to_json(e) } else { json!({ "name": e.name, "id": e.id.to_string() }) };
            core.insert("emissivityImage".to_owned(), image);
        }
        // Only when one is kept: an analysis without stays as an older planck reads it.
        if let Some(p) = self.kept_pair() {
            core.insert("compare".to_owned(), crate::pair::to_json(&p));
        }
        core.insert(
            "alignment".to_owned(),
            if doc.stored_geometry.is_some() { json!({ "auto": v.auto_align, "shift": point(v.shift.0, v.shift.1) }) } else { Value::Null },
        );
        Ok(core)
    }

    /// The open file's analysis as a sidecar holds it.
    pub fn analysis_json(&self) -> Result<Value, String> {
        let doc = self.doc.as_ref().ok_or("no file is open")?;
        let mut o = Map::new();
        o.insert("planck".to_owned(), Value::String("analysis".to_owned()));
        o.insert("version".to_owned(), json!(VERSION));
        o.insert("savedBy".to_owned(), Value::String(format!("planck {}", env!("CARGO_PKG_VERSION"))));
        o.insert(
            "file".to_owned(),
            json!({
                "name": file_name(&doc.path),
                "width": doc.t.width(),
                "height": doc.t.height(),
                "fingerprint": format!("fnv1a64:{:016x}", doc.fingerprint),
            }),
        );
        o.extend(self.analysis_core()?);
        Ok(Value::Object(o))
    }

    /// The sidecar's text for the open file (pretty JSON, ending in a line break; without spaces when that is
    /// too large). Refused when it would still be larger than a sidecar may be ([`MAX_LEN`]).
    pub fn analysis_text(&self) -> Result<String, String> {
        let v = self.analysis_json()?;
        let mut text = serde_json::to_string_pretty(&v).map_err(|e| e.to_string())?;
        if text.len() as u64 >= MAX_LEN {
            text = serde_json::to_string(&v).map_err(|e| e.to_string())?;
        }
        if text.len() as u64 >= MAX_LEN {
            let image = v.get("emissivityImage").and_then(|e| e.get("values")).and_then(Value::as_str).map_or(0, str::len);
            let mib = MAX_LEN >> 20;
            return Err(if image as u64 * 2 >= MAX_LEN {
                format!(
                    "the analysis is too large to save (over {mib} MiB): its emissivity image alone takes {:.1} MiB; \
                     import one with fewer distinct values, or remove it",
                    image as f64 / f64::from(1u32 << 20)
                )
            } else {
                format!("the analysis is too large to save (over {mib} MiB): remove some measurements or formulas")
            });
        }
        // Saved only as it would be read back: a value the reader refuses (a range end past its bounds, a shape off
        // the image) or parameters that give no temperatures would make the whole sidecar refused.
        self.parse_analysis(&text).map_err(|e| format!("planck couldn't read this analysis back ({e}); change that before saving"))?;
        if let Some(doc) = self.doc.as_ref()
            && let Some(r) = doc.t.metadata.radiometry.filter(|_| doc.t.is_radiometric())
            && doc.file_state.as_ref().is_some_and(|s| !Radiometry::same_or_none(s.radiometry.as_ref(), Some(&r)))
            && let Some(p) = r.problem()
        {
            return Err(format!("the parameters give no temperatures ({p}); change them before saving"));
        }
        Ok(text + "\n")
    }

    /// The analysis has changed since the file was opened, its sidecar applied, or the analysis saved.
    pub fn unsaved(&self) -> bool {
        let Some(doc) = self.doc.as_ref() else { return false };
        let Some((measurements, formulas, rest)) = &doc.baseline else { return false };
        // The live measurements and formulas compared in place (asked every frame: nothing copied); the rest as saved.
        if *measurements != doc.measurements || *formulas != doc.formulas {
            return true;
        }
        self.analysis_rest(false).is_ok_and(|now| *rest != now)
    }

    /// What became of the open file's sidecar.
    pub fn sidecar_state(&self) -> SidecarState {
        self.doc.as_ref().map_or(SidecarState::None, |d| d.sidecar.clone())
    }

    /// The analysis as it is now counts as saved.
    pub(crate) fn mark_saved(&mut self) {
        let state = self.analysis_state();
        if let Some(doc) = self.doc.as_mut() {
            doc.baseline = state;
        }
    }

    /// The changes not saved are let go of (the window closes without them): [`Session::unsaved`] is false until the
    /// next change. Nothing is written.
    pub fn let_go_of_changes(&mut self) {
        self.mark_saved();
    }

    /// Saves the analysis to `path` (Save analysis as…: one saved elsewhere is applied with
    /// [`Session::apply_analysis_file`], it isn't found when the file opens), or next to the thermogram
    /// (`<file>.planck.json`). A sidecar there that couldn't
    /// be applied when the file opened (another image's, a newer planck's) is kept unless `replace`. Written to a
    /// temporary file first, then renamed over the old one, so a failed save leaves the old one whole.
    pub fn save_analysis(&mut self, path: Option<&Path>, replace: bool) -> Result<String, String> {
        // In a project: into it. Saved as the project's own file (Save analysis as… to its name): into it too,
        // replacing an analysis it held that couldn't be applied.
        let into = match path {
            None => Some(replace),
            Some(p) if self.is_open_project(p) => Some(true),
            Some(_) => None,
        };
        if let Some(replace) = into
            && let Some(r) = self.save_into_project(replace)
        {
            return r;
        }

        let doc = self.doc.as_ref().ok_or("no file is open")?;
        if matches!(self.files, crate::folder::Files::Memory(..)) && path.is_none() {
            return Err("these files were given without a folder: save the analysis as a download".to_owned());
        }

        let target = match path {
            Some(p) => p.to_path_buf(),
            None => sidecar_path(&doc.path),
        };
        if path.is_none()
            && !replace
            && let SidecarState::Refused(why) = &doc.sidecar
        {
            return Err(format!(
                "{} was not applied ({why}); planck keeps it: Save analysis as… to that name, or analysis.save with replace, writes over it",
                file_name(&target)
            ));
        }
        // A sidecar there that this session never read (opened without sidecars, or written by another program
        // since): kept unless asked to replace it.
        if path.is_none() && !replace && doc.sidecar == SidecarState::None && std::fs::symlink_metadata(&target).is_ok() {
            return Err(format!(
                "{} is there, and this file was opened without it; planck keeps it: Save analysis as… to that name, or analysis.save with replace, writes over it",
                file_name(&target)
            ));
        }
        if planck_thermogram::same_file(&target, &doc.path) {
            return Err("refusing to write the analysis over the thermogram".to_owned());
        }
        // Never over a project (its analyses would be lost), nor over a file too large or unreadable to tell.
        if let Some(why) = crate::project::not_for_an_analysis(&target) {
            return Err(format!("refusing to write the analysis over {}: {why}", file_name(&target)));
        }
        // Nor over another one: a name with a thermogram's extension is refused.
        let ext = target.extension().and_then(|e| e.to_str()).map(str::to_ascii_lowercase).unwrap_or_default();
        if planck_thermogram::EXTENSIONS.contains(&ext.as_str()) {
            return Err(format!("refusing to write the analysis to {}: that is a thermogram's name", file_name(&target)));
        }
        // A file already there is replaced only when it is a sidecar (JSON): never a thermogram under any name.
        if let Some(why) = not_a_sidecar(&target) {
            return Err(format!("refusing to write the analysis over {}: {why}", file_name(&target)));
        }
        let text = self.analysis_text()?;
        write_replacing(&target, text.as_bytes()).map_err(|e| format!("cannot save {}: {e}", file_name(&target)))?;
        // Written where it is read from (also when that place was chosen by name): what the folder holds now.
        let beside = path.is_none_or(|p| p == sidecar_path(&doc.path) || planck_thermogram::same_file(p, &sidecar_path(&doc.path)));
        if let Some(doc) = self.doc.as_mut() {
            if beside {
                doc.sidecar = SidecarState::Applied;
                doc.analysis_from = None;
            } else {
                doc.analysis_from = Some(file_name(&target));
            }
        }
        self.mark_saved();
        Ok(format!("Saved the analysis to {}", file_name(&target)))
    }

    /// The sidecar's name and bytes for a download (a browser saves it so), counting the analysis as saved.
    pub fn analysis_download(&mut self) -> Result<(String, Vec<u8>), String> {
        let doc = self.doc.as_ref().ok_or("no file is open")?;
        let name = file_name(&sidecar_path(&doc.path));
        // Saved by download, under the sidecar's name: what the report names as its source.
        let from = name.clone();
        let text = self.analysis_text()?;
        if let Some(doc) = self.doc.as_mut() {
            doc.analysis_from = Some(from);
        }
        self.mark_saved();
        Ok((name, text.into_bytes()))
    }

    /// Applies a sidecar's text to the open file, all or nothing, and counts it as saved.
    pub fn apply_analysis(&mut self, text: &str) -> Result<String, String> {
        let parsed = self.parse_analysis(text)?;
        let before = self.snapshot().ok_or("no file is open")?;
        let map = self.view.uncertainty_map;
        if let Err(e) = self.apply_parsed(parsed) {
            self.restore(before);
            // All or nothing: parameters that left no temperatures on the way turned the uncertainty map off.
            if map && self.doc.as_ref().is_some_and(|d| d.propagation.is_some()) && self.view.mode == planck_thermogram::compose::Mode::Thermal {
                self.view.uncertainty_map = true;
                self.invalidate();
            }
            return Err(e);
        }
        // A pair it keeps, compared now (what became of it goes to the status), before the analysis is taken as
        // saved: as kept, it is part of it.
        let pair = self.open_kept_pair();
        let after = self.snapshot();
        if let Some(doc) = self.doc.as_mut()
            && let Some(after) = after
        {
            let first = doc.applied.take().map_or(before, |(first, _)| first);
            doc.applied = Some((first, after));
            doc.range_by_hand = false;
        }
        self.replaced = self.replaced.wrapping_add(1);
        // Its source is named by the callers that know it (a file applied, a file given); a sidecar or project
        // applied on opening is told by the sidecar state and the project.
        if let Some(doc) = self.doc.as_mut() {
            doc.analysis_from = None;
        }
        self.mark_saved();
        Ok(pair)
    }

    /// Reads a sidecar file and applies it ([`Session::apply_analysis`]).
    pub fn apply_analysis_file(&mut self, path: &Path) -> Result<String, String> {
        let text = read_capped(path)?.ok_or_else(|| format!("{} does not exist", file_name(path)))?;
        let pair = self.apply_analysis(&text).map_err(|e| format!("{}: {e}", file_name(path)))?;
        // The file's own sidecar, applied by hand: read now, so a plain save may write over it.
        if let Some(doc) = self.doc.as_mut() {
            if planck_thermogram::same_file(path, &sidecar_path(&doc.path)) {
                doc.sidecar = SidecarState::Applied;
                doc.analysis_from = None;
            } else {
                doc.analysis_from = Some(file_name(path));
            }
        }
        Ok(format!("Applied the analysis from {}{}{pair}", file_name(path), self.uncertainty_note()))
    }

    /// Back to the file's own measurements, parameters, colour scale and alignment, as they were before its
    /// sidecar was applied. The sidecar stays until the analysis is saved again.
    pub fn revert_analysis(&mut self) -> Result<String, String> {
        let s = self.doc.as_ref().ok_or("no file is open")?.file_state.clone().ok_or("no file is open")?;
        self.restore(s);
        if let Some(doc) = self.doc.as_mut() {
            doc.applied = None;
            doc.range_by_hand = false;
            doc.analysis_from = None;
        }
        // Its own has no climate: the sensor log's, as on opening it.
        let from_log = self.climate_from_log_on_open();
        self.follow_picture();
        self.replaced = self.replaced.wrapping_add(1);
        Ok(format!("Back to the file's own measurements and settings{from_log}{}", self.uncertainty_note()))
    }

    /// Before another file is shown: each setting of the colour scale and alignment that an applied analysis set,
    /// and that wasn't changed since, goes back to what it was before (so it doesn't go on to the next file). One
    /// chosen after the analysis was applied stays, as any choice goes on with the folder's next file.
    pub(crate) fn leave_analysis(&mut self) {
        let Some(doc) = self.doc.as_ref() else { return };
        let Some((before, after)) = doc.applied.clone() else { return };
        let by_hand = doc.range_by_hand;
        let v = self.view;
        if v.palette == after.palette {
            self.set_palette(before.palette);
        }
        // A range following the image moves with it (new parameters): only whether it follows counts then.
        // So does one following the climate (another climate).
        let range_kept = match (after.auto_range, after.climate_range) {
            (true, _) => v.auto_range,
            (_, true) => v.climate_range,
            _ => (v.auto_range, v.climate_range, v.range) == (false, false, after.range),
        };
        // A mode chosen by hand stays while it is on: a range typed in afterwards goes back like any other.
        if range_kept && !(by_hand && (v.auto_range || v.climate_range)) {
            self.view.auto_range = before.auto_range;
            self.view.climate_range = before.climate_range;
            self.view.range = before.range;
        }
        if (v.colours, &self.breaks) == (after.colours, &after.breaks) {
            self.view.colours = before.colours;
            self.breaks = before.breaks;
        }
        // The thresholds go back only as a pair that makes sense (below under above); else they stay as chosen.
        let below = if v.below == after.below { before.below } else { v.below };
        let above = if v.above == after.above { before.above } else { v.above };
        if !matches!((below, above), (Some(b), Some(a)) if b >= a) {
            self.view.below = below;
            self.view.above = above;
        }
        if v.isotherm == after.isotherm {
            self.view.isotherm = before.isotherm;
        }
        if v.auto_align == after.auto_align {
            self.view.auto_align = before.auto_align;
        }
    }

    /// A range mode chosen by hand (follow the image, follow the climate) goes on with the next files as it is then,
    /// even when it is the one an applied analysis set: by the view alone, [`Session::leave_analysis`] can't tell
    /// them apart.
    pub(crate) fn range_mode_chosen(&mut self) {
        if let Some(doc) = self.doc.as_mut() {
            doc.range_by_hand = doc.applied.is_some();
        }
    }

    pub(crate) fn snapshot(&self) -> Option<Snapshot> {
        let doc = self.doc.as_ref()?;
        let v = &self.view;
        Some(Snapshot {
            palette: v.palette,
            auto_range: v.auto_range,
            climate_range: v.climate_range,
            range: v.range,
            colours: v.colours,
            breaks: self.breaks.clone(),
            below: v.below,
            above: v.above,
            isotherm: v.isotherm,
            auto_align: v.auto_align,
            shift: v.shift,
            measurements: doc.measurements.clone(),
            radiometry: doc.t.metadata.radiometry,
            differences: doc.differences.clone(),
            formulas: doc.formulas.clone(),
            thresholds: doc.thresholds.clone(),
            size: doc.size,
            climate: crate::climate::Saved::of(doc),
            mask: doc.mask.clone(),
            notes: doc.notes.clone(),
            report: doc.report.clone(),
            emissivity: doc.emissivity.clone(),
            pair: self.kept_pair(),
        })
    }

    fn restore(&mut self, s: Snapshot) {
        self.set_palette(s.palette);
        let View { mode, unit, edges, mark_extremes, interpolate, uncertainty_map, .. } = self.view;
        self.view = View {
            palette: s.palette,
            unit,
            auto_range: s.auto_range,
            climate_range: s.climate_range,
            range: s.range,
            mode,
            edges,
            auto_align: s.auto_align,
            shift: s.shift,
            mark_extremes,
            interpolate,
            colours: s.colours,
            below: s.below,
            above: s.above,
            isotherm: s.isotherm,
            uncertainty_map,
        };
        self.breaks = s.breaks;
        let recompute = self
            .doc
            .as_ref()
            .is_some_and(|d| d.t.is_radiometric() && !Radiometry::same_or_none(d.t.metadata.radiometry.as_ref(), s.radiometry.as_ref()));
        if let Some(doc) = self.doc.as_mut() {
            doc.measurements = s.measurements;
            doc.differences = s.differences;
            doc.formulas = s.formulas;
            doc.thresholds = s.thresholds;
            doc.size = s.size;
            crate::climate::Saved::put(s.climate, doc);
            doc.mask = s.mask;
            doc.notes = s.notes;
            doc.report = s.report;
            doc.emissivity = s.emissivity;
            doc.pair = s.pair;
        }
        // The pair as restored: whether the comparison open is it, with its registration.
        self.take_up_kept_pair();
        if recompute && let Some(r) = s.radiometry {
            let (auto, climate) = (self.view.auto_range, self.view.climate_range);
            self.apply_radiometry(r);
            // The range restored stays (apply_radiometry fits a following one, which is the same image's fit).
            (self.view.auto_range, self.view.climate_range) = (auto, climate);
            if !auto {
                self.view.range = s.range;
            }
        }
        self.invalidate();
    }

    fn parse_analysis(&self, text: &str) -> Result<Parsed, String> {
        let doc = self.doc.as_ref().ok_or("no file is open")?;
        let t = &doc.t;
        let v: Value = serde_json::from_str(text).map_err(|e| format!("not a planck analysis ({e})"))?;
        let o = object(&v, "an analysis")?;
        if o.get("planck").and_then(Value::as_str) != Some("analysis") {
            return Err("not a planck analysis".to_owned());
        }
        let version = o.get("version").and_then(Value::as_u64).ok_or("the analysis has no version")?;
        if version != VERSION {
            return Err(format!("analysis version {version}: this planck reads version {VERSION} (a newer planck saved it?)"));
        }
        only(o, "analysis", keys::ANALYSIS)?;
        // The image.
        let f = object(o.get("file").ok_or("the analysis names no file")?, "file")?;
        only(f, "file", keys::FILE)?;
        // Kept only to be read by people, but of the type the format gives them.
        if [o.get("savedBy"), f.get("name")].into_iter().flatten().any(|v| !v.is_string()) {
            return Err("savedBy and file.name are text".to_owned());
        }
        let fingerprint = format!("fnv1a64:{:016x}", doc.fingerprint);
        if f.get("fingerprint").and_then(Value::as_str) != Some(fingerprint.as_str())
            || f.get("width").and_then(Value::as_u64) != Some(t.width() as u64)
            || f.get("height").and_then(Value::as_u64) != Some(t.height() as u64)
        {
            let name = f.get("name").and_then(Value::as_str).unwrap_or("another file");
            return Err(format!("it was saved for another image ({}), or the image has changed since", short(name)));
        }
        // Measurements.
        let items = o.get("measurements").and_then(Value::as_array).ok_or("measurements: a list is required")?;
        if items.len() > MAX_MEASUREMENTS {
            return Err(format!("at most {MAX_MEASUREMENTS} measurements"));
        }
        let (w, h) = (t.width() as f32, t.height() as f32);
        let mut measurements: Vec<Measurement> = Vec::with_capacity(items.len());
        // A name the file itself shows more than once (a camera may name two alike) may be used as often; any
        // other only once.
        let alike = |lower: &str| t.measurements.iter().filter(|f| f.display_label().to_lowercase() == lower).count().max(1);
        for item in items {
            let it = object(item, "a measurement")?;
            only(it, "a measurement", keys::MEASUREMENT)?;
            let name = it.get("name").and_then(Value::as_str).ok_or("each measurement needs a name")?;
            if bool_of(it, "camera")? == Some(false) {
                return Err("camera: true, or left out".to_owned());
            }
            let shape = parse_shape(it.get("shape").ok_or("each measurement needs a shape")?)?;
            // An ellipse without width or height (unless the file holds one: a camera's, moved, stays so), and an
            // ellipse or polygon that holds no pixel's centre (unless it is the file's own): as measure.add refuses
            // them.
            let flat = |s: &Shape| matches!(*s, Shape::Ellipse { x1, y1, x2, y2 } if x1 == x2 || y1 == y2);
            if flat(&shape) && !t.measurements.iter().any(|m| flat(&m.shape)) {
                return Err(format!("{} is an ellipse without width or height", short(name)));
            }
            if matches!(shape, Shape::Ellipse { .. } | Shape::Polygon { .. }) && !t.measurements.iter().any(|m| m.shape == shape) {
                let mut any = false;
                Measurement { label: String::new(), shape: shape.clone(), parameters: None }.for_each_pixel(t, |_, _| any = true);
                if !any {
                    return Err(format!("{} holds no pixel's centre", short(name)));
                }
            }
            if !t.measurements.iter().any(|m| m.shape == shape) && !touches(&shape, w, h) {
                return Err(format!("{} lies outside the {}×{} image", short(name), t.width(), t.height()));
            }
            // A name the file itself shows is taken as the file has it (a camera's label may be longer than one
            // typed may be).
            let label =
                match t.measurements.iter().find(|f| f.display_label() == name && std::mem::discriminant(&f.shape) == std::mem::discriminant(&shape))
                {
                    Some(f) => f.label.clone(),
                    None => measure::check_name(name)?,
                };
            let parameters = match it.get("parameters") {
                None | Some(Value::Null) => None,
                Some(v) => {
                    let p = object(v, "a measurement's parameters")?;
                    only(p, "a measurement's parameters", keys::MEASUREMENT_PARAMETERS)?;
                    let Some(r) = t.metadata.radiometry.filter(|_| t.is_radiometric()) else {
                        return Err(format!("{} has local parameters, but this file holds finished temperatures", short(name)));
                    };
                    let number = |key: &str| match p.get(key) {
                        None | Some(Value::Null) => Ok(None),
                        Some(v) => {
                            v.as_f64().filter(|v| v.is_finite()).map(Some).ok_or_else(|| format!("{}'s parameters: numbers only", short(name)))
                        }
                    };
                    let own =
                        RegionParameters { emissivity: number("emissivity")?, reflected_c: number("reflected")?, distance_m: number("distance")? };
                    if let Some(problem) = own.problem(&r) {
                        return Err(format!("{}: {problem}", short(name)));
                    }
                    (!own.is_empty()).then_some(own)
                }
            };
            let m = Measurement { label, shape, parameters };
            let shown = m.display_label();
            let lower = shown.to_lowercase();
            if measurements.iter().filter(|o| o.display_label().to_lowercase() == lower).count() >= alike(&lower) {
                return Err(format!("two measurements are named {}", short(format!("{name:?}"))));
            }
            measurements.push(m);
        }
        // Parameters: as `params.set` takes them, for radiometric files; none for the others.
        let params = match o.get("parameters") {
            None | Some(Value::Null) => None,
            Some(p) => {
                let p = object(p, "parameters")?;
                only(p, "parameters", keys::PARAMETERS)?;
                if !t.is_radiometric() {
                    return Err("it sets measurement parameters, but this file holds finished temperatures".to_owned());
                }
                Some(p.clone())
            }
        };
        // Colour scale.
        let s = object(o.get("scale").ok_or("the analysis has no colour scale")?, "scale")?;
        only(s, "scale", keys::SCALE)?;
        let palette = s.get("palette").and_then(Value::as_str).ok_or("scale: a palette is required")?;
        let palette = Palette::parse(palette).ok_or_else(|| format!("unknown palette {}", short(format!("{palette:?}"))))?;
        let auto = bool_of(s, "auto")?.ok_or("scale: auto (true or false) is required")?;
        let range = match (auto, f32_of(s, "low")?, f32_of(s, "high")?) {
            (true, None, None) => None,
            (false, Some(lo), Some(hi)) if (hi - lo).abs() > f32::EPSILON => Some((lo, hi)),
            (false, Some(lo), Some(hi)) => return Err(format!("range {lo} to {hi} °C is empty")),
            _ => return Err("scale: low and high exactly when auto is false".to_owned()),
        };
        let climate_range = bool_of(s, "climate")?.unwrap_or(false);
        if climate_range && auto {
            return Err("scale: a range following the climate has auto false".to_owned());
        }
        let (colours, breaks) = match (s.get("breaks").filter(|b| !b.is_null()), s.get("colours").filter(|c| !c.is_null())) {
            (Some(_), Some(_)) => return Err("scale: colours or breaks, not both".to_owned()),
            (Some(b), None) => {
                let b = b.as_array().ok_or("breaks: a list of numbers")?;
                if b.is_empty() || b.len() >= planck_thermogram::palette::MAX_COLOURS {
                    return Err(format!("give 1 to {} breaks", planck_thermogram::palette::MAX_COLOURS - 1));
                }
                let b: Vec<f32> = b
                    .iter()
                    .map(|v| temperature(v).ok_or_else(|| format!("breaks: temperatures in °C, not {}", short(v))))
                    .collect::<Result<_, _>>()?;
                if b.windows(2).any(|w| w.first() >= w.get(1)) {
                    return Err("each break needs to be above the one before".to_owned());
                }
                #[allow(clippy::cast_possible_truncation)] // below 64
                (b.len() as u8 + 1, Some(b))
            }
            (None, c) => {
                let n = c.map_or(Some(0), Value::as_u64).ok_or("colours: a whole number")?;
                let n = usize::try_from(n).map_err(|_| "colours: too many".to_owned())?;
                crate::check_colours(n)?;
                #[allow(clippy::cast_possible_truncation)] // at most 64
                (n as u8, None)
            }
        };
        let (below, above) = (f32_of(s, "below")?, f32_of(s, "above")?);
        if let (Some(b), Some(a)) = (below, above)
            && b >= a
        {
            return Err("transparent below must be under transparent above".to_owned());
        }
        let isotherm = s.get("isotherm").map(parse_isotherm).transpose()?.flatten();
        // Photo alignment, for files with a photo.
        let alignment = match o.get("alignment") {
            None | Some(Value::Null) => None,
            Some(a) => {
                let a = object(a, "alignment")?;
                only(a, "alignment", keys::ALIGNMENT)?;
                let auto = bool_of(a, "auto")?.ok_or("alignment: auto (true or false) is required")?;
                let shift = match a.get("shift").and_then(Value::as_array).map(Vec::as_slice) {
                    Some([x, y]) => (coord(x)?, coord(y)?),
                    _ => return Err("alignment: shift [x, y] is required".to_owned()),
                };
                if doc.stored_geometry.is_none() {
                    return Err("it sets a photo alignment, but this file has no photo alignment".to_owned());
                }
                Some((auto, shift))
            }
        };
        let differences = crate::differences::from_json(o.get("differences"), measurements.len())?;
        let formulas = crate::formulas::from_json(o.get("formulas"), &measurements)?;
        let thresholds = crate::thresholds::from_json(o.get("thresholds"), measurements.len())?;
        let size = crate::size::from_json(o.get("size"), doc)?;
        let climate = crate::climate::Saved::from_json(o.get("climate"), o.get("risk"))?;
        let mask = crate::masks::from_json(self, o.get("mask"))?;
        let notes = crate::report::notes_from_json(o.get("notes"))?;
        let report = crate::report::layout_from_json(o.get("report"))?;
        let emissivity = crate::emissivity::from_json(self, o.get("emissivityImage"))?;
        let pair = crate::pair::from_json(o.get("compare"))?;
        Ok(Parsed {
            measurements,
            params,
            palette,
            range,
            climate_range,
            colours,
            breaks,
            below,
            above,
            isotherm,
            alignment,
            differences,
            formulas,
            thresholds,
            size,
            climate,
            mask,
            notes,
            report,
            emissivity,
            pair,
        })
    }

    fn apply_parsed(&mut self, p: Parsed) -> Result<(), String> {
        // Parameters first: a range following the image fits the temperatures they give.
        if let Some(params) = &p.params {
            let doc = self.doc.as_ref().ok_or("no file is open")?;
            let current = doc.t.metadata.radiometry.map(|r| params_json(&r)).unwrap_or_default();
            // Only what differs: equal parameters leave the temperatures exactly as they are.
            let changed = |key: &str| params.get(key).filter(|v| current.get(key) != Some(*v)).and_then(Value::as_f64);
            let change = ParamsChange {
                emissivity: changed("emissivity"),
                distance: changed("distance"),
                reflected: changed("reflected"),
                air: changed("air"),
                humidity: changed("humidity"),
                window_transmission: changed("window"),
            };
            if params.values().any(|v| !v.as_f64().is_some_and(f64::is_finite)) {
                return Err("parameters: numbers only".to_owned());
            }
            if !change.is_empty() {
                let msg = self.set_params(&change)?;
                if msg.starts_with("No temperatures") {
                    return Err(format!("its parameters give {}", msg.to_lowercase()));
                }
            }
        }
        self.set_palette(p.palette);
        match p.range {
            None => self.fit_range(),
            Some((lo, hi)) => {
                self.set_range(lo, hi)?;
                // Its climate, applied with the rest, gives the span again.
                self.view.climate_range = p.climate_range;
            }
        }
        match p.breaks {
            Some(b) => {
                self.set_breaks(&b)?;
            }
            None => {
                self.breaks = None;
                self.view.colours = p.colours;
            }
        }
        self.set_transparent(p.below, p.above)?;
        self.set_isotherm(p.isotherm)?;
        if let Some((auto, (x, y))) = p.alignment {
            self.set_auto_align(auto);
            self.set_shift(x, y)?;
        }
        if let Some(doc) = self.doc.as_mut() {
            doc.measurements = p.measurements;
            doc.differences = p.differences;
            doc.formulas = p.formulas;
            doc.thresholds = p.thresholds;
            doc.size = p.size;
            crate::climate::Saved::put(p.climate, doc);
            doc.mask = p.mask;
            doc.notes = p.notes;
            doc.report = p.report;
            doc.emissivity = p.emissivity;
            doc.pair = p.pair;
        }
        // Whether the comparison open is the pair it keeps is told again as it opens (open_kept_pair).
        self.kept_for = None;
        self.invalidate();
        // Its measurements' local parameters make the picture: a range following the image follows that.
        self.follow_picture();
        Ok(())
    }

    /// The open file's sidecar applied as it opens (when there is one and sidecars are read): what to add to the
    /// status.
    pub(crate) fn apply_sidecar_on_open(&mut self) -> String {
        self.kept_note = None;
        let Some(path) = self.doc.as_ref().map(|d| d.path.clone()) else { return String::new() };
        self.project_refused = None;
        // In a project: its analysis for the file, not the sidecar beside it.
        if let Some((project, analysis)) = self.project_analysis(&path) {
            let (state, msg) = match analysis.map(|a| a.to_string()) {
                None => (SidecarState::None, String::new()),
                Some(text) => match self.apply_analysis(&text) {
                    Ok(pair) => (SidecarState::Applied, format!("; analysis from the project {project}{pair}")),
                    Err(e) => {
                        self.project_refused = Some((path.clone(), e.clone()));
                        (SidecarState::Refused(e.clone()), format!("; the project's analysis not applied: {e}"))
                    }
                },
            };
            if let Some(doc) = self.doc.as_mut() {
                doc.sidecar = state;
            }
            return msg;
        }
        let mut side = sidecar_path(&path);
        let text = if !self.read_sidecars {
            Ok(None)
        } else {
            match &self.files {
                // Refused by the guard: never read, and refused whenever the name is there, a link to a target outside
                // whether or not that exists (following it would tell).
                crate::folder::Files::Disk(guard) if !crate::folder::admitted(guard, &side) => {
                    if std::fs::symlink_metadata(&side).is_ok() {
                        Err(crate::folder::refused(&side))
                    } else {
                        Ok(None)
                    }
                }
                crate::folder::Files::Disk(_) => read_capped(&side),
                crate::folder::Files::Memory(_, given) => {
                    let image = self.doc.as_ref().map(|d| (d.fingerprint, d.t.width(), d.t.height()));
                    match image.and_then(|image| given.find(&side, image)) {
                        Some((p, data)) if data.len() as u64 > MAX_LEN => Err(format!("{} is too large", file_name(p))),
                        Some((p, data)) => {
                            side = p.clone();
                            String::from_utf8(data.to_vec()).map(Some).map_err(|_| format!("{} is not text", file_name(&side)))
                        }
                        None => Ok(None),
                    }
                }
            }
        };
        let (state, msg) = match text {
            Ok(None) => (SidecarState::None, String::new()),
            Ok(Some(text)) => match self.apply_analysis(&text) {
                Ok(pair) => (SidecarState::Applied, format!("; analysis from {}{pair}", file_name(&side))),
                Err(e) => (SidecarState::Refused(e.clone()), format!("; {} not applied: {e}", file_name(&side))),
            },
            Err(e) => (SidecarState::Refused(e.clone()), format!("; {e}")),
        };
        if let Some(doc) = self.doc.as_mut() {
            doc.sidecar = state;
        }
        msg
    }
}

/// The image a sidecar was saved for: fingerprint (as written), width, height.
type Image = (String, u64, u64);

/// The analysis in a form that is cheap to compare: the measurements and formulas, and the rest as saved.
pub(crate) type Seen = (Vec<Measurement>, Vec<Formula>, Map<String, Value>);

/// Analyses given as bytes with thermograms (a browser's pick or drop): by name, and those whose name fits none
/// of the files (a browser renames a download whose name is taken: `a.jpg.planck (1).json`) by the image they
/// say they were saved for, read once when given.
pub(crate) struct Given {
    by_name: std::collections::HashMap<PathBuf, std::sync::Arc<Vec<u8>>>,
    strays: Vec<(PathBuf, Image, std::sync::Arc<Vec<u8>>)>,
}

impl Given {
    /// `sidecars` given with the files named `files` (the last of a name given twice counts).
    pub(crate) fn new(sidecars: Vec<(PathBuf, Vec<u8>)>, files: &[PathBuf]) -> Given {
        let mut by_name = std::collections::HashMap::new();
        let mut strays = Vec::new();
        for (path, data) in sidecars {
            if files.iter().any(|f| sidecar_path(f) == path) {
                by_name.insert(path, std::sync::Arc::new(data));
            } else if let Some(image) = recorded(&data) {
                strays.push((path, image, std::sync::Arc::new(data)));
            }
        }
        strays.sort_by(|a, b| a.0.cmp(&b.0));
        Given { by_name, strays }
    }

    /// The analysis for the file whose sidecar is named `side`, showing this image (fingerprint, width, height).
    fn find(&self, side: &Path, (fingerprint, width, height): (u64, usize, usize)) -> Option<(&PathBuf, &std::sync::Arc<Vec<u8>>)> {
        let image = (format!("fnv1a64:{fingerprint:016x}"), width as u64, height as u64);
        self.by_name.get_key_value(side).or_else(|| self.strays.iter().find(|(_, i, _)| *i == image).map(|(p, _, d)| (p, d)))
    }
}

/// The image a sidecar says it was saved for (fingerprint, width, height); `None` for anything else (another
/// `.json`, one too large).
fn recorded(data: &[u8]) -> Option<Image> {
    if data.len() as u64 > MAX_LEN {
        return None;
    }
    let v = serde_json::from_slice::<Value>(data).ok()?;
    let f = v.get("file")?;
    Some((f.get("fingerprint")?.as_str()?.to_owned(), f.get("width")?.as_u64()?, f.get("height")?.as_u64()?))
}

/// Writes `data` to `target` through a temporary file beside it, renamed over it once whole, so a failed write
/// leaves the old one as it was. The temporary file is new (never one that is there already, such as a
/// thermogram of that name): created only where nothing has the name, else the next name is tried.
pub(crate) fn write_replacing(target: &Path, data: &[u8]) -> std::io::Result<()> {
    use std::io::Write;
    // Not the process id: WASI has none.
    let stamp = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.subsec_nanos());
    let mut last = None;
    for n in 0..100u32 {
        let mut name = target.file_name().map(std::ffi::OsStr::to_os_string).unwrap_or_default();
        name.push(format!(".{stamp:08x}-{n}.planck-tmp"));
        let tmp = target.with_file_name(name);
        let written = match std::fs::OpenOptions::new().write(true).create_new(true).open(&tmp) {
            // Closed at the end of this arm, before the rename.
            Ok(mut file) => file.write_all(data).and_then(|()| file.sync_all()),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {
                last = Some(e);
                continue;
            }
            Err(e) => return Err(e),
        };
        let r = written.and_then(|()| std::fs::rename(&tmp, target));
        if r.is_err() {
            let _ = std::fs::remove_file(&tmp);
        }
        return r;
    }
    Err(last.unwrap_or_else(|| std::io::Error::other("no free temporary name")))
}

/// Why the file at `path`, when there is one, must not be replaced by an analysis: it isn't a plain file, or it
/// begins as a thermogram or an image does, whatever its name. `None` when there is none, or it may be replaced
/// (a sidecar, a damaged one, other text).
fn not_a_sidecar(path: &Path) -> Option<String> {
    use std::io::Read;
    let meta = std::fs::symlink_metadata(path).ok()?;
    let meta = if meta.file_type().is_symlink() { std::fs::metadata(path).ok()? } else { meta };
    if !meta.is_file() {
        return Some("it is not a file".to_owned());
    }
    let mut start = Vec::new();
    let read = std::fs::File::open(path).and_then(|f| f.take(4096).read_to_end(&mut start));
    match read {
        Err(e) => Some(format!("it can't be read ({e})")),
        Ok(_) if planck_thermogram::Thermogram::looks_like_one(&start) => Some("it is a thermogram or an image".to_owned()),
        Ok(_) => None,
    }
}

/// A sidecar's text: `None` when there is no such file; refused when larger than [`MAX_LEN`] or not text.
fn read_capped(path: &Path) -> Result<Option<String>, String> {
    use std::io::Read;
    // A pipe or a device would block the open, or never end: only a plain file is read.
    match std::fs::metadata(path) {
        Ok(m) if !m.is_file() => return Err(format!("{} is not a file", file_name(path))),
        Ok(_) => {}
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(format!("cannot read {}: {e}", file_name(path))),
    }
    // Opened without waiting (a pipe put there since the check would block an open), then checked again.
    let mut options = std::fs::OpenOptions::new();
    options.read(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.custom_flags(libc::O_NONBLOCK | libc::O_NOCTTY);
    }
    let file = match options.open(path) {
        Ok(f) => f,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(format!("cannot read {}: {e}", file_name(path))),
    };
    if !file.metadata().is_ok_and(|m| m.is_file()) {
        return Err(format!("{} is not a file", file_name(path)));
    }
    let mut bytes = Vec::new();
    file.take(MAX_LEN + 1).read_to_end(&mut bytes).map_err(|e| format!("cannot read {}: {e}", file_name(path)))?;
    if bytes.len() as u64 > MAX_LEN {
        return Err(format!("{} is too large", file_name(path)));
    }
    String::from_utf8(bytes).map(Some).map_err(|_| format!("{} is not text", file_name(path)))
}

/// An isotherm as a saved analysis and a copied scale hold it: `{"from": °C | null, "to": °C | null, "colour":
/// "#rrggbb"}`.
pub(crate) fn isotherm_json(i: Isotherm) -> Value {
    let [r, g, b] = i.colour;
    json!({ "from": i.from.map_or(Value::Null, num), "to": i.to.map_or(Value::Null, num), "colour": format!("#{r:02x}{g:02x}{b:02x}") })
}

/// [`isotherm_json`] read back (`null`: none). Checked as [`Session::set_isotherm`] checks it.
pub(crate) fn parse_isotherm(v: &Value) -> Result<Option<Isotherm>, String> {
    if v.is_null() {
        return Ok(None);
    }
    let o = object(v, "isotherm")?;
    only(o, "isotherm", keys::ISOTHERM)?;
    let colour = match o.get("colour") {
        None | Some(Value::Null) => Isotherm::COLOUR,
        Some(c) => c.as_str().and_then(parse_colour).ok_or_else(|| format!("isotherm: a colour as #rrggbb, not {}", short(c)))?,
    };
    let i = Isotherm { from: f32_of(o, "from")?, to: f32_of(o, "to")?, colour };
    if !i.is_valid() {
        return Err("isotherm: from and/or to, from not above to".to_owned());
    }
    Ok(Some(i))
}

/// A colour written `#rrggbb` (either case).
pub(crate) fn parse_colour(text: &str) -> Option<[u8; 3]> {
    let hex = text.strip_prefix('#').filter(|h| h.len() == 6 && h.bytes().all(|b| b.is_ascii_hexdigit()))?;
    let byte = |i: usize| hex.get(i..i + 2).and_then(|h| u8::from_str_radix(h, 16).ok());
    Some([byte(0)?, byte(2)?, byte(4)?])
}
