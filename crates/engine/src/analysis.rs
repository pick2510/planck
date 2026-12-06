//! The analysis of a thermogram, saved beside it: its measurements, measurement parameters, colour scale and photo
//! alignment, as a sidecar file `<file>.planck.json` (e.g. `IR_0001.jpg.planck.json`). The thermogram is never
//! written. Format: `docs/analysis.md`.
//!
//! A sidecar is applied when its thermogram opens, all or nothing: one saved for another image (by the sensor
//! data's fingerprint), of an unknown version, or with anything planck can't take is reported and not applied.
//! Whether the analysis has changed since it was opened or saved is found by comparing it with what was saved or
//! opened (the *baseline*), so no setter needs to remember it.

use std::path::{Path, PathBuf};

use planck_thermogram::measure::{self, Measurement, Shape};
use planck_thermogram::{Palette, Radiometry};
use serde_json::{Map, Value, json};

use crate::{MAX_MEASUREMENTS, ParamsChange, Session, View, file_name};

/// The ending of a sidecar's name, after the thermogram's whole name.
pub const SUFFIX: &str = ".planck.json";
/// The schema version this planck writes and reads.
pub const VERSION: u64 = 1;
/// A sidecar larger than this is refused unread (500 polylines of 1000 points stay well under it).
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
    range: (f32, f32),
    colours: u8,
    breaks: Option<Vec<f32>>,
    below: Option<f32>,
    above: Option<f32>,
    auto_align: bool,
    shift: (f32, f32),
    measurements: Vec<Measurement>,
    radiometry: Option<Radiometry>,
}

/// A number as JSON, as short as the f32 it is (0.1, not 0.10000000149011612); it reads back as the same f32.
fn num(v: f32) -> Value {
    format!("{v}").parse::<f64>().ok().filter(|v| v.is_finite()).map_or(Value::Null, Value::from)
}

fn point(x: f32, y: f32) -> Value {
    json!([num(x), num(y)])
}

/// A shape as saved: `[x, y]` a spot, `[x, y, w, h]` a box, `[[x, y], …]` a line (two points) or polyline,
/// `{"ellipse": [x1, y1, x2, y2]}` an ellipse. Exactly as held, so a camera's box drawn backwards stays so.
fn shape_json(shape: &Shape) -> Value {
    match shape {
        &Shape::Spot { x, y } => point(x, y),
        &Shape::Area { x, y, w, h } => json!([num(x), num(y), num(w), num(h)]),
        &Shape::Ellipse { x1, y1, x2, y2 } => json!({ "ellipse": [num(x1), num(y1), num(x2), num(y2)] }),
        &Shape::Line { x1, y1, x2, y2 } => json!([point(x1, y1), point(x2, y2)]),
        Shape::Polyline { points } => Value::Array(points.iter().map(|&(x, y)| point(x, y)).collect()),
    }
}

/// A coordinate as saved: a finite number of sensible size.
fn coord(v: &Value) -> Result<f32, String> {
    #[allow(clippy::cast_possible_truncation)] // bounded below
    v.as_f64().filter(|v| v.is_finite() && v.abs() < 1e9).map(|v| v as f32).ok_or_else(|| format!("{v} is not a coordinate"))
}

fn parse_shape(v: &Value) -> Result<Shape, String> {
    match v {
        Value::Array(a) if a.first().is_some_and(Value::is_array) => {
            if a.len() > measure::MAX_POINTS {
                return Err(format!("a polyline has at most {} points", measure::MAX_POINTS));
            }
            let points = a
                .iter()
                .map(|p| match p.as_array().map(Vec::as_slice) {
                    Some([x, y]) => Ok((coord(x)?, coord(y)?)),
                    _ => Err(format!("{p} is not a point [x, y]")),
                })
                .collect::<Result<Vec<_>, String>>()?;
            measure::path_shape(points)
        }
        Value::Array(a) => match a.as_slice() {
            [x, y] => Ok(Shape::Spot { x: coord(x)?, y: coord(y)? }),
            [x, y, w, h] => Ok(Shape::Area { x: coord(x)?, y: coord(y)?, w: coord(w)?, h: coord(h)? }),
            _ => Err(format!("{v} is not a shape")),
        },
        Value::Object(o) if o.len() == 1 => match o.get("ellipse").and_then(Value::as_array).map(Vec::as_slice) {
            Some([x1, y1, x2, y2]) => Ok(Shape::Ellipse { x1: coord(x1)?, y1: coord(y1)?, x2: coord(x2)?, y2: coord(y2)? }),
            _ => Err(format!("{v} is not a shape")),
        },
        _ => Err(format!("{v} is not a shape")),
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
    }
}

/// The parameters as saved (radiometric files only): as `params.set` takes them, humidity in percent.
fn params_json(r: &Radiometry) -> Map<String, Value> {
    let mut p = Map::new();
    p.insert("emissivity".to_owned(), json!(r.emissivity));
    if r.models_atmosphere() {
        p.insert("distance".to_owned(), json!(r.distance_m));
        p.insert("air".to_owned(), json!(r.atmosphere_c));
        // Without the float noise of the scaling (0.37 → 37, not 37.00000000000001).
        p.insert("humidity".to_owned(), json!((r.humidity * 100.0 * 1e6).round() / 1e6));
    }
    p.insert("reflected".to_owned(), json!(r.reflected_c));
    p.insert("window".to_owned(), json!(r.window_transmission));
    p
}

/// Refuses keys other than `keys` in `o` (`what` names the object).
fn only(o: &Map<String, Value>, what: &str, keys: &[&str]) -> Result<(), String> {
    match o.keys().find(|k| !keys.contains(&k.as_str())) {
        Some(k) => Err(format!("{what}: unknown key {k:?}")),
        None => Ok(()),
    }
}

fn object<'a>(v: &'a Value, what: &str) -> Result<&'a Map<String, Value>, String> {
    v.as_object().ok_or_else(|| format!("{what} is an object"))
}

fn f32_of(o: &Map<String, Value>, key: &str) -> Result<Option<f32>, String> {
    match o.get(key) {
        None | Some(Value::Null) => Ok(None),
        #[allow(clippy::cast_possible_truncation)] // temperatures fit f32; too large becomes infinite and is refused
        Some(v) => v.as_f64().filter(|v| v.is_finite()).map(|v| Some(v as f32)).ok_or_else(|| format!("{key}: a number, not {v}")),
    }
}

fn bool_of(o: &Map<String, Value>, key: &str) -> Result<Option<bool>, String> {
    match o.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::Bool(b)) => Ok(Some(*b)),
        Some(v) => Err(format!("{key}: true or false, not {v}")),
    }
}

/// An analysis read from a sidecar and checked against the open file, ready to apply.
struct Parsed {
    measurements: Vec<Measurement>,
    params: Option<Map<String, Value>>,
    palette: Palette,
    /// `None`: the range follows the image.
    range: Option<(f32, f32)>,
    colours: u8,
    breaks: Option<Vec<f32>>,
    below: Option<f32>,
    above: Option<f32>,
    alignment: Option<(bool, (f32, f32))>,
}

impl Session {
    /// The open file's analysis as saved, without the `file` part (what tells whether it has changed).
    fn analysis_core(&self) -> Result<Map<String, Value>, String> {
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
                Value::Object(o)
            })
            .collect();
        let v = &self.view;
        let mut scale = Map::new();
        scale.insert("palette".to_owned(), Value::String(crate::cmd::palette_id(v.palette)));
        scale.insert("auto".to_owned(), Value::Bool(v.auto_range));
        if !v.auto_range {
            scale.insert("low".to_owned(), num(v.range.0));
            scale.insert("high".to_owned(), num(v.range.1));
        }
        if self.breaks_placed() {
            scale.insert("breaks".to_owned(), Value::Array(self.breaks().into_iter().map(num).collect()));
        } else {
            scale.insert("colours".to_owned(), json!(v.colours));
        }
        scale.insert("below".to_owned(), v.below.map_or(Value::Null, num));
        scale.insert("above".to_owned(), v.above.map_or(Value::Null, num));
        let mut core = Map::new();
        core.insert("measurements".to_owned(), Value::Array(measurements));
        core.insert(
            "parameters".to_owned(),
            t.metadata.radiometry.filter(|_| t.is_radiometric()).map_or(Value::Null, |r| Value::Object(params_json(&r))),
        );
        core.insert("scale".to_owned(), Value::Object(scale));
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

    /// The sidecar's text for the open file (pretty JSON, ending in a line break).
    pub fn analysis_text(&self) -> Result<String, String> {
        let v = self.analysis_json()?;
        serde_json::to_string_pretty(&v).map(|s| s + "\n").map_err(|e| e.to_string())
    }

    /// The analysis has changed since the file was opened, its sidecar applied, or the analysis saved.
    pub fn unsaved(&self) -> bool {
        let Some(doc) = self.doc.as_ref() else { return false };
        match (&doc.baseline, self.analysis_core()) {
            (Some(base), Ok(now)) => *base != now,
            _ => false,
        }
    }

    /// What became of the open file's sidecar.
    pub fn sidecar_state(&self) -> SidecarState {
        self.doc.as_ref().map_or(SidecarState::None, |d| d.sidecar.clone())
    }

    /// The analysis as it is now counts as saved.
    pub(crate) fn mark_saved(&mut self) {
        let core = self.analysis_core().ok();
        if let Some(doc) = self.doc.as_mut() {
            doc.baseline = core;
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
            return Err(format!("{} was not applied ({why}); planck keeps it: save with replace to write over it", file_name(&target)));
        }
        if planck_thermogram::same_file(&target, &doc.path) {
            return Err("refusing to write the analysis over the thermogram".to_owned());
        }
        let text = self.analysis_text()?;
        let mut tmp = target.clone().into_os_string();
        tmp.push(".tmp");
        let tmp = PathBuf::from(tmp);
        std::fs::write(&tmp, text.as_bytes()).and_then(|()| std::fs::rename(&tmp, &target)).map_err(|e| {
            let _ = std::fs::remove_file(&tmp);
            format!("cannot save {}: {e}", file_name(&target))
        })?;
        // Written where it is read from (also when that place was chosen by name): what the folder holds now.
        let beside = path.is_none_or(|p| p == sidecar_path(&doc.path) || planck_thermogram::same_file(p, &sidecar_path(&doc.path)));
        if beside && let Some(doc) = self.doc.as_mut() {
            doc.sidecar = SidecarState::Applied;
        }
        self.mark_saved();
        Ok(format!("Saved the analysis to {}", file_name(&target)))
    }

    /// The sidecar's name and bytes for a download (a browser saves it so), counting the analysis as saved.
    pub fn analysis_download(&mut self) -> Result<(String, Vec<u8>), String> {
        let doc = self.doc.as_ref().ok_or("no file is open")?;
        let name = file_name(&sidecar_path(&doc.path));
        let text = self.analysis_text()?;
        self.mark_saved();
        Ok((name, text.into_bytes()))
    }

    /// Applies a sidecar's text to the open file, all or nothing, and counts it as saved.
    pub fn apply_analysis(&mut self, text: &str) -> Result<String, String> {
        let parsed = self.parse_analysis(text)?;
        let before = self.snapshot().ok_or("no file is open")?;
        if let Err(e) = self.apply_parsed(parsed) {
            self.restore(before);
            return Err(e);
        }
        self.mark_saved();
        Ok(String::new())
    }

    /// Reads a sidecar file and applies it ([`Session::apply_analysis`]).
    pub fn apply_analysis_file(&mut self, path: &Path) -> Result<String, String> {
        let text = read_capped(path)?.ok_or_else(|| format!("{} does not exist", file_name(path)))?;
        self.apply_analysis(&text).map_err(|e| format!("{}: {e}", file_name(path)))?;
        Ok(format!("Applied the analysis from {}", file_name(path)))
    }

    /// Back to the file's own measurements, parameters, colour scale and alignment, as they were before its
    /// sidecar was applied. The sidecar stays until the analysis is saved again.
    pub fn revert_analysis(&mut self) -> Result<String, String> {
        let s = self.doc.as_ref().ok_or("no file is open")?.file_state.clone().ok_or("no file is open")?;
        self.restore(s);
        Ok("Back to the file's own measurements and settings".to_owned())
    }

    pub(crate) fn snapshot(&self) -> Option<Snapshot> {
        let doc = self.doc.as_ref()?;
        let v = &self.view;
        Some(Snapshot {
            palette: v.palette,
            auto_range: v.auto_range,
            range: v.range,
            colours: v.colours,
            breaks: self.breaks.clone(),
            below: v.below,
            above: v.above,
            auto_align: v.auto_align,
            shift: v.shift,
            measurements: doc.measurements.clone(),
            radiometry: doc.t.metadata.radiometry,
        })
    }

    fn restore(&mut self, s: Snapshot) {
        self.set_palette(s.palette);
        let View { mode, unit, edges, mark_extremes, interpolate, .. } = self.view;
        self.view = View {
            palette: s.palette,
            unit,
            auto_range: s.auto_range,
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
        };
        self.breaks = s.breaks;
        let recompute = self.doc.as_ref().is_some_and(|d| d.t.is_radiometric() && d.t.metadata.radiometry != s.radiometry);
        if let Some(doc) = self.doc.as_mut() {
            doc.measurements = s.measurements;
        }
        if recompute && let Some(r) = s.radiometry {
            let auto = self.view.auto_range;
            self.apply_radiometry(r);
            // The range restored stays (apply_radiometry fits a following one, which is the same image's fit).
            self.view.auto_range = auto;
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
        only(o, "analysis", &["planck", "version", "savedBy", "file", "measurements", "parameters", "scale", "alignment"])?;
        // The image.
        let f = object(o.get("file").ok_or("the analysis names no file")?, "file")?;
        only(f, "file", &["name", "width", "height", "fingerprint"])?;
        let fingerprint = format!("fnv1a64:{:016x}", doc.fingerprint);
        if f.get("fingerprint").and_then(Value::as_str) != Some(fingerprint.as_str())
            || f.get("width").and_then(Value::as_u64) != Some(t.width() as u64)
            || f.get("height").and_then(Value::as_u64) != Some(t.height() as u64)
        {
            let name = f.get("name").and_then(Value::as_str).unwrap_or("another file");
            return Err(format!("it was saved for another image ({name}), or the image has changed since"));
        }
        // Measurements.
        let items = o.get("measurements").and_then(Value::as_array).ok_or("measurements: a list is required")?;
        if items.len() > MAX_MEASUREMENTS {
            return Err(format!("at most {MAX_MEASUREMENTS} measurements"));
        }
        let (w, h) = (t.width() as f32, t.height() as f32);
        let mut measurements: Vec<Measurement> = Vec::with_capacity(items.len());
        for item in items {
            let it = object(item, "a measurement")?;
            only(it, "a measurement", &["name", "shape", "camera"])?;
            let name = it.get("name").and_then(Value::as_str).ok_or("each measurement needs a name")?;
            let shape = parse_shape(it.get("shape").ok_or("each measurement needs a shape")?)?;
            // The camera's ellipses come from the file; one can't be drawn in planck.
            if matches!(shape, Shape::Ellipse { .. }) && !t.measurements.iter().any(|m| m.shape == shape) {
                return Err("an ellipse that isn't one of the camera's".to_owned());
            }
            if !t.measurements.iter().any(|m| m.shape == shape) && !touches(&shape, w, h) {
                return Err(format!("{name} lies outside the {}×{} image", t.width(), t.height()));
            }
            let label = measure::check_name(name)?;
            let shown = Measurement { label: label.clone(), shape: shape.clone() }.display_label().to_lowercase();
            if measurements.iter().any(|m| m.display_label().to_lowercase() == shown) {
                return Err(format!("two measurements are named {name:?}"));
            }
            measurements.push(Measurement { label, shape });
        }
        // Parameters: as `params.set` takes them, for radiometric files; none for the others.
        let params = match o.get("parameters") {
            None | Some(Value::Null) => None,
            Some(p) => {
                let p = object(p, "parameters")?;
                only(p, "parameters", &["emissivity", "distance", "reflected", "air", "humidity", "window"])?;
                if !t.is_radiometric() {
                    return Err("it sets measurement parameters, but this file holds finished temperatures".to_owned());
                }
                Some(p.clone())
            }
        };
        // Colour scale.
        let s = object(o.get("scale").ok_or("the analysis has no colour scale")?, "scale")?;
        only(s, "scale", &["palette", "auto", "low", "high", "colours", "breaks", "below", "above"])?;
        let palette = s.get("palette").and_then(Value::as_str).ok_or("scale: a palette is required")?;
        let palette = Palette::parse(palette).ok_or_else(|| format!("unknown palette {palette:?}"))?;
        let auto = bool_of(s, "auto")?.ok_or("scale: auto (true or false) is required")?;
        let range = match (auto, f32_of(s, "low")?, f32_of(s, "high")?) {
            (true, None, None) => None,
            (false, Some(lo), Some(hi)) if (hi - lo).abs() > f32::EPSILON => Some((lo, hi)),
            (false, Some(lo), Some(hi)) => return Err(format!("range {lo} to {hi} °C is empty")),
            _ => return Err("scale: low and high exactly when auto is false".to_owned()),
        };
        let (colours, breaks) = match (s.get("breaks").filter(|b| !b.is_null()), s.get("colours").filter(|c| !c.is_null())) {
            (Some(_), Some(_)) => return Err("scale: colours or breaks, not both".to_owned()),
            (Some(b), None) => {
                let b = b.as_array().ok_or("breaks: a list of numbers")?;
                if b.is_empty() || b.len() >= planck_thermogram::palette::MAX_COLOURS {
                    return Err(format!("give 1 to {} breaks", planck_thermogram::palette::MAX_COLOURS - 1));
                }
                #[allow(clippy::cast_possible_truncation)] // temperatures fit f32
                let b: Vec<f32> = b
                    .iter()
                    .map(|v| v.as_f64().filter(|v| v.is_finite()).map(|v| v as f32).ok_or_else(|| format!("breaks: numbers, not {v}")))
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
        // Photo alignment, for files with a photo.
        let alignment = match o.get("alignment") {
            None | Some(Value::Null) => None,
            Some(a) => {
                let a = object(a, "alignment")?;
                only(a, "alignment", &["auto", "shift"])?;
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
        Ok(Parsed { measurements, params, palette, range, colours, breaks, below, above, alignment })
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
        if let Some((auto, (x, y))) = p.alignment {
            self.set_auto_align(auto);
            self.set_shift(x, y)?;
        }
        if let Some(doc) = self.doc.as_mut() {
            doc.measurements = p.measurements;
        }
        self.invalidate();
        Ok(())
    }

    /// The open file's sidecar applied as it opens (when there is one and sidecars are read): what to add to the
    /// status.
    pub(crate) fn apply_sidecar_on_open(&mut self) -> String {
        let Some(path) = self.doc.as_ref().map(|d| d.path.clone()) else { return String::new() };
        let mut side = sidecar_path(&path);
        let text = if !self.read_sidecars {
            Ok(None)
        } else {
            match &self.files {
                crate::folder::Files::Disk => read_capped(&side),
                crate::folder::Files::Memory(files, sidecars) => {
                    // By name; else one whose name fits none of the files given (a browser renames a download
                    // whose name is taken: `a.jpg.planck (1).json`) and that names this image.
                    let given = sidecars.get_key_value(&side).or_else(|| {
                        let claimed = |p: &PathBuf| files.iter().any(|(f, _)| &sidecar_path(f) == p);
                        let fingerprint = self.doc.as_ref().map(|d| (d.fingerprint, d.t.width(), d.t.height()));
                        let mut strays: Vec<_> = sidecars.iter().filter(|(p, _)| !claimed(p)).collect();
                        strays.sort_by(|a, b| a.0.cmp(b.0));
                        strays.into_iter().take(MAX_STRAYS).find(|(_, d)| fingerprint.is_some_and(|f| recorded_for(d, f)))
                    });
                    match given {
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
                Ok(_) => (SidecarState::Applied, format!("; analysis from {}", file_name(&side))),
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

/// Sidecars given without their file's name that are looked into for the file opened (each is read whole).
const MAX_STRAYS: usize = 16;

/// The sidecar `data` says it was saved for the image with this fingerprint, width and height (it may still be
/// refused when applied).
fn recorded_for(data: &[u8], (fingerprint, width, height): (u64, usize, usize)) -> bool {
    if data.len() as u64 > MAX_LEN {
        return false;
    }
    let Ok(v) = serde_json::from_slice::<Value>(data) else { return false };
    let f = v.get("file");
    let field = |k: &str| f.and_then(|f| f.get(k));
    field("fingerprint").and_then(Value::as_str) == Some(format!("fnv1a64:{fingerprint:016x}").as_str())
        && field("width").and_then(Value::as_u64) == Some(width as u64)
        && field("height").and_then(Value::as_u64) == Some(height as u64)
}

/// A sidecar's text: `None` when there is no such file; refused when larger than [`MAX_LEN`] or not text.
fn read_capped(path: &Path) -> Result<Option<String>, String> {
    use std::io::Read;
    let file = match std::fs::File::open(path) {
        Ok(f) => f,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(format!("cannot read {}: {e}", file_name(path))),
    };
    let mut bytes = Vec::new();
    file.take(MAX_LEN + 1).read_to_end(&mut bytes).map_err(|e| format!("cannot read {}: {e}", file_name(path)))?;
    if bytes.len() as u64 > MAX_LEN {
        return Err(format!("{} is too large", file_name(path)));
    }
    String::from_utf8(bytes).map(Some).map_err(|_| format!("{} is not text", file_name(path)))
}
