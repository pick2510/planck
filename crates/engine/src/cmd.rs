//! Every action on a [`Session`] is a command with an id: the viewer's ribbon, its shortcuts and the command line
//! (`planck-cli run --cmd`) all run them by id, with parameters as a JSON object.
//!
//! A command never opens a dialog: a path, a name or a number comes in its parameters.

use std::path::PathBuf;

use planck_thermogram::compose::Mode;
use planck_thermogram::measure::{self, Shape};
use planck_thermogram::palette::Isotherm;
use planck_thermogram::uncertainty::Uncertainties;
use planck_thermogram::{Palette, Unit};
use serde_json::{Map, Value};

use crate::clip::CopyWhat;
use crate::{NOT_ON_THERMAL, ParamsChange, RegionChange, Session, Steps, TemperatureFormat, differences, formulas, thresholds};

/// A command: what it is called, where the viewer offers it, and what it does.
pub struct CommandSpec {
    /// Stable id, e.g. `view.mode`; never translated, never changed once released.
    pub id: &'static str,
    /// What the command does, as a button or menu says it.
    pub label: &'static str,
    /// Where the viewer offers it, e.g. `Home › View`.
    pub location: &'static str,
    /// Its default shortcut (`Mod` is Ctrl, or Cmd on macOS), if it has one.
    pub shortcut: Option<&'static str>,
    /// The parameters it takes, for people and scripts: `key: type`, `?` marks optional ones.
    pub params: &'static str,
    /// Parameter names it accepts; any other is refused.
    pub keys: &'static [&'static str],
    /// `None` when it can run now, else why not.
    pub enabled: fn(&Session) -> Option<&'static str>,
    run: fn(&mut Session, &Map<String, Value>) -> Result<String, String>,
}

/// All commands, in the order the viewer presents them.
pub fn commands() -> &'static [CommandSpec] {
    COMMANDS
}

/// The command with this id.
pub fn find(id: &str) -> Option<&'static CommandSpec> {
    COMMANDS.iter().find(|c| c.id == id)
}

pub(crate) fn run(s: &mut Session, id: &str, params: &Value) -> Result<String, String> {
    let spec = find(id).ok_or_else(|| format!("unknown command {id:?}"))?;
    let empty = Map::new();
    let p = match params {
        Value::Null => &empty,
        Value::Object(m) => m,
        _ => return Err(format!("{id}: parameters are a JSON object")),
    };
    if let Some(k) = p.keys().find(|k| !spec.keys.contains(&k.as_str())) {
        return Err(format!("{id}: unknown parameter {k:?} (takes {})", if spec.params.is_empty() { "none" } else { spec.params }));
    }
    if let Some(why) = (spec.enabled)(s) {
        return Err(why.to_owned());
    }
    (spec.run)(s, p)
}

// ---- Availability ----

fn always(_: &Session) -> Option<&'static str> {
    None
}

fn need_file(s: &Session) -> Option<&'static str> {
    s.doc().is_none().then_some("Open a thermogram first")
}

/// Why a command naming a file refuses in a browser, and where its files come from and go instead.
const IN_A_BROWSER: &str = "in a browser, files are opened with Open… or dropped on the page (an emissivity image with \
                            Import emissivity image…, a sensor log with Load sensor log…), and saved with Export";

fn need_project(s: &Session) -> Option<&'static str> {
    s.project().is_none().then_some("Open or start a project first (File › Open project…, New project…)")
}

/// A list of paths under `key` (each a text).
fn paths(p: &Map<String, Value>, key: &str) -> Result<Vec<PathBuf>, String> {
    if cfg!(all(target_arch = "wasm32", target_os = "unknown")) {
        return Err(IN_A_BROWSER.to_owned());
    }
    let list = p.get(key).and_then(Value::as_array).ok_or_else(|| format!("{key}: a list of paths is required"))?;
    list.iter().map(|v| v.as_str().filter(|s| !s.is_empty()).map(PathBuf::from).ok_or_else(|| format!("{key}: each a path (text)"))).collect()
}

fn need_thermal(s: &Session) -> Option<&'static str> {
    need_file(s).or_else(|| (s.view().mode == Mode::Visible).then_some(NOT_ON_THERMAL))
}

fn need_measurement(s: &Session) -> Option<&'static str> {
    need_file(s).or_else(|| s.doc().is_some_and(|d| d.measurements.is_empty()).then_some("There are no measurements"))
}

fn need_difference(s: &Session) -> Option<&'static str> {
    need_file(s).or_else(|| s.doc().is_some_and(|d| d.differences.is_empty()).then_some("There are no differences"))
}

fn need_threshold(s: &Session) -> Option<&'static str> {
    need_file(s).or_else(|| s.doc().is_some_and(|d| d.thresholds.is_empty()).then_some("There are no alarms"))
}

fn need_formula(s: &Session) -> Option<&'static str> {
    need_file(s).or_else(|| s.doc().is_some_and(|d| d.formulas.is_empty()).then_some("There are no formulas"))
}

fn need_radiometric(s: &Session) -> Option<&'static str> {
    need_file(s).or_else(|| {
        s.doc().is_some_and(|d| !d.t.is_radiometric()).then_some("This file holds temperatures, not raw sensor values: its parameters can't change")
    })
}

fn need_radiometric_measurement(s: &Session) -> Option<&'static str> {
    need_radiometric(s).or_else(|| need_measurement(s))
}

fn need_climate(s: &Session) -> Option<&'static str> {
    need_file(s).or_else(|| s.climate().is_none().then_some("No inside climate is given"))
}

fn need_log(s: &Session) -> Option<&'static str> {
    s.sensor_log_info().is_none().then_some("No sensor log is loaded")
}

/// A log loaded, or one the open project names that didn't load (removing it takes it out of the project).
fn need_log_or_named(s: &Session) -> Option<&'static str> {
    need_log(s).filter(|_| s.project_log_name().is_none())
}

fn need_compared(s: &Session) -> Option<&'static str> {
    need_file(s).or_else(|| s.compared().is_none().then_some("No file is compared"))
}

fn need_file_and_log(s: &Session) -> Option<&'static str> {
    need_file(s).or_else(|| need_log(s))
}

fn need_outside(s: &Session) -> Option<&'static str> {
    need_climate(s).or_else(|| s.building().and_then(|b| b.outside_c).is_none().then_some("No outside air temperature is given"))
}

fn need_emissivity_image(s: &Session) -> Option<&'static str> {
    need_radiometric(s).or_else(|| s.doc().is_some_and(|d| d.emissivity.is_none()).then_some("There is no emissivity image"))
}

fn need_mask(s: &Session) -> Option<&'static str> {
    need_radiometric(s).or_else(|| s.doc().is_some_and(|d| d.mask.is_empty()).then_some("The mask has no regions"))
}

/// The mask region a command's `index` (from 0) or `name` picks.
fn mask_target(s: &Session, p: &Map<String, Value>) -> Result<usize, String> {
    match (p.get("index"), text(p, "name")?) {
        (Some(v), None) => whole_index(v).ok_or_else(|| format!("index: a whole number from 0, not {}", crate::analysis::short(v))),
        (None, Some(name)) => s.find_mask(name),
        _ => Err("give the mask region's index or its name".to_owned()),
    }
}

/// The parameters a mask command gives (`emissivity`, `reflected`, `distance`; each null to follow the image's).
fn mask_change(p: &Map<String, Value>) -> Result<RegionChange, String> {
    let change = RegionChange {
        emissivity: number_or_null(p, "emissivity")?,
        reflected: number_or_null(p, "reflected")?,
        distance: number_or_null(p, "distance")?,
    };
    let given = planck_thermogram::RegionParameters {
        emissivity: change.emissivity.flatten(),
        reflected_c: change.reflected.flatten(),
        distance_m: change.distance.flatten(),
    };
    if let Some(problem) = given.range_problem() {
        return Err(problem);
    }
    Ok(change)
}

fn need_propagation(s: &Session) -> Option<&'static str> {
    need_radiometric(s).or_else(|| {
        s.doc().filter(|d| d.propagation.is_none()).map(|d| match d.uncertainty_problem {
            Some(_) => "The uncertainties given can't be propagated for this file (params.uncertainty says why)",
            None => "Give the parameters' uncertainties first (Measure › Parameters)",
        })
    })
}

fn need_photo(s: &Session) -> Option<&'static str> {
    need_file(s).or_else(|| s.doc().is_some_and(|d| d.stored_geometry.is_none()).then_some("This file has no photo alignment"))
}

fn need_search(s: &Session) -> Option<&'static str> {
    s.searching().is_none().then_some("No folder search is running")
}

// ---- Parameter reading ----

fn number(p: &Map<String, Value>, key: &str) -> Result<Option<f64>, String> {
    match p.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(v) => v.as_f64().filter(|v| v.is_finite()).map(Some).ok_or_else(|| format!("{key}: a number, not {v}")),
    }
}

/// A number that may be given as null: left out, `None`; null, `Some(None)`; else `Some(Some(v))`.
fn number_or_null(p: &Map<String, Value>, key: &str) -> Result<Option<Option<f64>>, String> {
    match p.get(key) {
        None => Ok(None),
        Some(Value::Null) => Ok(Some(None)),
        Some(_) => number(p, key).map(Some),
    }
}

/// A transparency threshold: left out, `unchanged`; null, off; else the temperature (°C).
fn threshold(p: &Map<String, Value>, key: &str, unchanged: Option<f32>) -> Result<Option<f32>, String> {
    match p.get(key) {
        None => Ok(unchanged),
        Some(Value::Null) => Ok(None),
        Some(_) => number32(p, key),
    }
}

/// The breaks in `p` (°C), as many as a scale can have at most.
fn breaks(p: &Map<String, Value>) -> Result<Vec<f32>, String> {
    let Some(Value::Array(list)) = p.get("breaks") else { return Err("breaks: a list of numbers is required".to_owned()) };
    if list.len() >= planck_thermogram::palette::MAX_COLOURS {
        return Err(format!("give 1 to {} breaks", planck_thermogram::palette::MAX_COLOURS - 1));
    }
    #[allow(clippy::cast_possible_truncation)] // temperatures fit f32; too large becomes infinite and is refused
    list.iter().map(|v| v.as_f64().map(|v| v as f32).ok_or_else(|| format!("breaks: numbers, not {v}"))).collect()
}

fn required(p: &Map<String, Value>, key: &str) -> Result<f64, String> {
    number(p, key)?.ok_or_else(|| format!("{key} is required"))
}

#[allow(clippy::cast_possible_truncation)] // view settings are f32; out of range becomes infinite and is refused
fn number32(p: &Map<String, Value>, key: &str) -> Result<Option<f32>, String> {
    Ok(number(p, key)?.map(|v| v as f32))
}

fn text<'a>(p: &'a Map<String, Value>, key: &str) -> Result<Option<&'a str>, String> {
    match p.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(s)) => Ok(Some(s)),
        Some(v) => Err(format!("{key}: a string, not {v}")),
    }
}

fn flag(p: &Map<String, Value>, key: &str) -> Result<Option<bool>, String> {
    match p.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::Bool(b)) => Ok(Some(*b)),
        Some(v) => Err(format!("{key}: true or false, not {v}")),
    }
}

fn path(p: &Map<String, Value>) -> Result<PathBuf, String> {
    // A browser's page has no files to name: it opens what the picker gives and saves by download.
    // (Not WASI, which reads the folders it is given.)
    if cfg!(all(target_arch = "wasm32", target_os = "unknown")) {
        return Err(IN_A_BROWSER.to_owned());
    }
    text(p, "path")?.filter(|s| !s.is_empty()).map(PathBuf::from).ok_or_else(|| "path is required".to_owned())
}

/// The shapes [`shape`] takes, for messages.
const SHAPES: &str = "a shape is \"X,Y\" (spot), \"X,Y,W,H\" (box), \"X,Y;X,Y\" (line), \"X,Y;X,Y;X,Y…\" (polyline), {\"ellipse\": [x1, y1, x2, y2]} or {\"polygon\": [[x, y], …]}";

/// A shape as `"X,Y"` / `"X,Y,W,H"` / `"X,Y;X,Y;…"`, `[x, y]` / `[x, y, w, h]` / `[[x, y], [x, y], …]`, or
/// `{"ellipse": [x1, y1, x2, y2]}` / `{"polygon": [[x, y], …]}` (thermal pixels): a spot, a box, a line (two points),
/// a polyline (three or more), an ellipse (by two opposite corners of its box) or a polygon (three corners or more).
pub(crate) fn shape(v: &Value) -> Result<Shape, String> {
    match v {
        Value::String(s) => measure::parse_shape(s),
        Value::Array(a) if a.first().is_some_and(Value::is_array) => {
            if a.len() > measure::MAX_POINTS {
                return Err(format!("a polyline has at most {} points", measure::MAX_POINTS));
            }
            let point = |p: &Value| -> Result<(f32, f32), String> {
                let n = |v: Option<&Value>| v.and_then(Value::as_f64).filter(|v| v.is_finite() && v.abs() < 1e9);
                match p.as_array().map(Vec::as_slice) {
                    #[allow(clippy::cast_possible_truncation)] // bounded above
                    Some([x, y]) => n(Some(x))
                        .zip(n(Some(y)))
                        .map(|(x, y)| (x as f32, y as f32))
                        .ok_or_else(|| format!("{} is not a point [x, y]", crate::analysis::short(p))),
                    _ => Err(format!("{} is not a point [x, y]", crate::analysis::short(p))),
                }
            };
            measure::path_shape(a.iter().map(point).collect::<Result<_, _>>()?)
        }
        Value::Array(a) => {
            let n: Vec<String> = a
                .iter()
                .map(|v| {
                    v.as_f64()
                        .filter(|v| v.is_finite())
                        .map(|v| v.to_string())
                        .ok_or_else(|| format!("{} is not a number", crate::analysis::short(v)))
                })
                .collect::<Result<_, _>>()?;
            measure::parse_shape(&n.join(","))
        }
        Value::Object(o) if o.len() == 1 => {
            #[allow(clippy::cast_possible_truncation)] // bounded
            let numbers = |v: &Value| -> Result<Vec<f32>, String> {
                v.as_array()
                    .ok_or_else(|| format!("{} is not a list", crate::analysis::short(v)))?
                    .iter()
                    .map(|n| {
                        n.as_f64()
                            .filter(|v| v.is_finite() && v.abs() < 1e9)
                            .map(|v| v as f32)
                            .ok_or_else(|| format!("{} is not a number", crate::analysis::short(n)))
                    })
                    .collect()
            };
            match (o.get("ellipse"), o.get("polygon")) {
                (Some(e), None) => match numbers(e)?.as_slice() {
                    &[x1, y1, x2, y2] => Ok(Shape::Ellipse { x1, y1, x2, y2 }),
                    _ => Err("an ellipse is {\"ellipse\": [x1, y1, x2, y2]}: two opposite corners of the box around it".to_owned()),
                },
                (None, Some(Value::Array(a))) => {
                    if a.len() > measure::MAX_CORNERS {
                        return Err(format!("a polygon has at most {} corners", measure::MAX_CORNERS));
                    }
                    let corners = a
                        .iter()
                        .map(|p| match numbers(p)?.as_slice() {
                            &[x, y] => Ok((x, y)),
                            _ => Err(format!("{} is not a point [x, y]", crate::analysis::short(p))),
                        })
                        .collect::<Result<Vec<_>, String>>()?;
                    measure::polygon_shape(corners)
                }
                _ => Err(format!("{} is not a shape", crate::analysis::short(v))),
            }
        }
        _ => Err(SHAPES.to_owned()),
    }
}

/// The measurement meant: `index` (from 0) or `name` (as shown, ignoring case).
/// The measurement a command's `index` or `name` picks, as `measure.remove` and `measure.rename` resolve it (for
/// a window that keeps its own hold on measurements, such as a selection).
pub fn measurement_target(s: &Session, params: &Value) -> Result<usize, String> {
    match params {
        Value::Object(p) => target(s, p),
        _ => Err("parameters are a JSON object".to_owned()),
    }
}

fn target(s: &Session, p: &Map<String, Value>) -> Result<usize, String> {
    match (p.get("index"), text(p, "name")?) {
        (Some(v), None) => whole_index(v).ok_or_else(|| format!("index: a whole number from 0, not {}", crate::analysis::short(v))),
        (None, Some(name)) => s.find_measurement(name),
        _ => Err("give the measurement's index or its name".to_owned()),
    }
}

/// A place in a list, from 0: a whole number, also written as a float (`1.0`).
pub(crate) fn whole_index(v: &Value) -> Option<usize> {
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)] // checked whole and in range
    v.as_u64().or_else(|| v.as_f64().filter(|f| f.fract() == 0.0 && (0.0..1e15).contains(f)).map(|f| f as u64)).and_then(|i| usize::try_from(i).ok())
}

/// The difference or formula a command's `index` (from 0) picks.
fn item_index(p: &Map<String, Value>) -> Result<usize, String> {
    let v = p.get("index").ok_or("index is required")?;
    whole_index(v).ok_or_else(|| format!("index: a whole number from 0, not {}", crate::analysis::short(v)))
}

/// A `measure.add` item's local `parameters`, checked (keys, numbers, ranges): `None` without any.
pub(crate) fn item_parameters(it: &Map<String, Value>) -> Result<Option<RegionChange>, String> {
    Ok(match it.get("parameters") {
        None | Some(Value::Null) => None,
        Some(Value::Object(p)) => {
            if let Some(k) = p.keys().find(|k| !matches!(k.as_str(), "emissivity" | "reflected" | "distance")) {
                return Err(format!("unknown parameter {k:?} (local parameters are emissivity, reflected and distance)"));
            }
            let change = RegionChange {
                emissivity: number(p, "emissivity")?.map(Some),
                reflected: number(p, "reflected")?.map(Some),
                distance: number(p, "distance")?.map(Some),
            };
            // Out of range is refused whatever the file; a file that can't take them only says so.
            let p = planck_thermogram::RegionParameters {
                emissivity: change.emissivity.flatten(),
                reflected_c: change.reflected.flatten(),
                distance_m: change.distance.flatten(),
            };
            if let Some(problem) = p.range_problem() {
                return Err(problem);
            }
            (!change.is_empty()).then_some(change)
        }
        Some(v) => return Err(format!("parameters: an object, not {v}")),
    })
}

/// A formula's `index`, checked against `of` (its name, ignoring case) when given.
fn formula_index(s: &Session, p: &Map<String, Value>) -> Result<usize, String> {
    let i = item_index(p)?;
    if let Some(of) = formulas::given(p, "of")? {
        let at = s.doc().and_then(|d| d.formulas.get(i)).map(|f| f.name.as_str());
        if !at.is_some_and(|n| n.to_lowercase() == of.trim().to_lowercase()) {
            return Err(match at {
                Some(n) => format!("the formula at index {i} is {n}, not {}: the list has changed; look again", crate::analysis::short(of)),
                None => format!("there is no formula at index {i} (looking for {}): the list has changed; look again", crate::analysis::short(of)),
            });
        }
    }
    Ok(i)
}

/// The alarm `index` names, checked against `alarm` (its name now, ignoring case) when given.
fn threshold_index(s: &Session, p: &Map<String, Value>) -> Result<usize, String> {
    let i = item_index(p)?;
    if let Some(name) = formulas::given(p, "alarm")? {
        let at = s.doc().and_then(|d| d.thresholds.get(i)).map(|t| t.name.as_str());
        if !at.is_some_and(|n| n.to_lowercase() == name.trim().to_lowercase()) {
            return Err(match at {
                Some(n) => format!("the alarm at index {i} is {n}, not {}: the list has changed; look again", crate::analysis::short(name)),
                None => format!("there is no alarm at index {i} (looking for {}): the list has changed; look again", crate::analysis::short(name)),
            });
        }
    }
    Ok(i)
}

fn toggle(p: &Map<String, Value>, current: bool) -> Result<bool, String> {
    Ok(flag(p, "on")?.unwrap_or(!current))
}

// ---- The commands ----

const fn spec(
    id: &'static str,
    label: &'static str,
    location: &'static str,
    params: &'static str,
    keys: &'static [&'static str],
    enabled: fn(&Session) -> Option<&'static str>,
    run: fn(&mut Session, &Map<String, Value>) -> Result<String, String>,
) -> CommandSpec {
    CommandSpec { id, label, location, shortcut: None, params, keys, enabled, run }
}

const fn key(mut c: CommandSpec, shortcut: &'static str) -> CommandSpec {
    c.shortcut = Some(shortcut);
    c
}

static COMMANDS: &[CommandSpec] = &[
    key(
        spec(
            "file.open",
            "Open…",
            "Home › File",
            "path: string, folder?: bool (list the folder for browsing; default true)",
            &["path", "folder"],
            always,
            |s, p| {
                let path = path(p)?;
                let list = flag(p, "folder")?.unwrap_or(true);
                s.open(&path, list).map_err(|e| format!("{}: {e}", crate::file_name(&path)))
            },
        ),
        "Mod+O",
    ),
    key(
        spec(
            "analysis.save",
            "Save analysis",
            "Home › File",
            "path?: string (default: next to the thermogram, as <file>.planck.json), replace?: bool (write over a sidecar \
             that was not applied when the file opened)",
            &["path", "replace"],
            need_file,
            |s, p| {
                let to = if p.get("path").is_some_and(|v| !v.is_null()) { Some(path(p)?) } else { None };
                s.save_analysis(to.as_deref(), flag(p, "replace")?.unwrap_or(false))
            },
        ),
        "Mod+S",
    ),
    spec(
        "analysis.apply",
        "Apply a saved analysis",
        "Home › File",
        "path: string (a .planck.json saved for this image)",
        &["path"],
        need_file,
        |s, p| s.apply_analysis_file(&path(p)?),
    ),
    spec("analysis.revert", "Back to the file's own", "Home › File", "", &[], need_file, |s, _| s.revert_analysis()),
    spec(
        "project.new",
        "New project…",
        "File › New project…",
        "path: string (NAME.planck-project.json), files?: [string] (with the open file; left out: the open file's folder, as listed), replace?: bool (over a project there)",
        &["path", "files", "replace"],
        need_file,
        |s, p| {
            let files = if p.get("files").is_some_and(|f| !f.is_null()) { Some(paths(p, "files")?) } else { None };
            let replace = match p.get("replace") {
                None | Some(Value::Null) => false,
                Some(Value::Bool(b)) => *b,
                Some(_) => return Err("replace: true or false".to_owned()),
            };
            s.new_project(&path(p)?, files, replace)
        },
    ),
    spec("project.open", "Open project…", "File › Open project…", "path: string (a .planck-project.json)", &["path"], always, |s, p| {
        s.open_project(&path(p)?)
    }),
    spec(
        "project.add",
        "Add files to the project…",
        "File › Add to project…",
        "paths: [string] (thermograms; each with its sidecar, if any)",
        &["paths"],
        need_project,
        |s, p| s.add_to_project(paths(p, "paths")?),
    ),
    spec(
        "project.remove",
        "Take a file out of the project",
        "planck-cli › run (no control in the viewer yet)",
        "path: string (one of the project's files, not the open one; the file and its sidecar stay)",
        &["path"],
        need_project,
        |s, p| s.remove_from_project(&path(p)?),
    ),
    spec("project.close", "Close the project", "File › Close project", "", &[], need_project, |s, _| s.close_project()),
    key(spec("file.previous", "Previous", "Home › File", "", &[], need_file, |s, _| s.step(-1)), "ArrowLeft"),
    key(spec("file.next", "Next", "Home › File", "", &[], need_file, |s, _| s.step(1)), "ArrowRight"),
    spec(
        "file.openAt",
        "Open from the folder",
        "Folder strip › Thumbnail",
        "index: number (the file's place in the folder, from 0, as the strip and `position` count)",
        &["index"],
        need_file,
        |s, p| {
            let i = required(p, "index")?;
            if i.fract() != 0.0 || i < 0.0 {
                return Err(format!("index: a whole number from 0, not {i}"));
            }
            #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)] // whole and not negative; too large is refused by open_at
            s.open_at(i.min(usize::MAX as f64) as usize)
        },
    ),
    key(spec("file.close", "Close the file", "File › Close", "", &[], need_file, |s, _| s.close_file()), "Mod+W"),
    spec(
        "compare.open",
        "Compare with…",
        "View › Compare",
        "path?: string, or index?: number (the folder's file at this place, from 0, as the strip counts); one of them",
        &["path", "index"],
        need_file,
        |s, p| match (p.get("path").filter(|v| !v.is_null()), p.get("index").filter(|v| !v.is_null())) {
            (Some(_), None) => s.compare_with(&path(p)?),
            (None, Some(_)) => {
                let i = required(p, "index")?;
                if i.fract() != 0.0 || i < 0.0 {
                    return Err(format!("index: a whole number from 0, not {i}"));
                }
                #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)] // whole and not negative; too large is refused
                s.compare_with_at(i.min(usize::MAX as f64) as usize)
            }
            _ => Err("path or index is required (one of them)".to_owned()),
        },
    ),
    spec("compare.close", "Close the comparison", "View › Compare", "", &[], need_compared, |s, _| s.close_comparison()),
    spec("compare.register", "Register", "View › Compare", "", &[], need_compared, |s, _| {
        s.register_compared(&std::sync::atomic::AtomicBool::new(false))
    }),
    spec(
        "compare.registration",
        "Registration",
        "View › Compare",
        "how the object lies in the file compared against the file shown: dx?, dy?: number (moved right and down, \
         pixels of the file compared), angle?: number (turned, degrees clockwise), scale?: number (larger above 1); \
         none of them: none (the same fraction of each image across). Those not given are as now",
        &["dx", "dy", "angle", "scale"],
        need_compared,
        |s, p| {
            let given = ["dx", "dy", "angle", "scale"].iter().any(|k| p.get(*k).is_some_and(|v| !v.is_null()));
            if !given {
                return s.set_registration(None);
            }
            let now = s.registration().map_or_else(planck_thermogram::register::Transform::default, |r| r.transform);
            s.set_registration(Some(planck_thermogram::register::Transform {
                dx: number32(p, "dx")?.unwrap_or(now.dx),
                dy: number32(p, "dy")?.unwrap_or(now.dy),
                angle_deg: number32(p, "angle")?.unwrap_or(now.angle_deg),
                scale: number32(p, "scale")?.unwrap_or(now.scale),
            }))
        },
    ),
    spec("compare.difference", "Show the difference", "View › Compare", "on: boolean", &["on"], need_compared, |s, p| {
        s.show_difference(flag(p, "on")?.ok_or("on is required")?)
    }),
    spec(
        "compare.keep",
        "Keep with the analysis",
        "View › Compare",
        "on: boolean (true: the comparison open is saved with the analysis, with its registration and difference, and \
         compared again when the file opens; false: none is kept)",
        &["on"],
        need_file,
        |s, p| s.keep_comparison(flag(p, "on")?.ok_or("on is required")?),
    ),
    key(spec("file.stopSearch", "Stop searching", "Home › File", "", &[], need_search, |s, _| Ok(s.stop_search().unwrap_or_default())), "Escape"),
    spec("view.mode", "Show", "Home › View", "mode: \"thermal\" | \"overlay\" | \"visible\"", &["mode"], always, |s, p| {
        let m = text(p, "mode")?.ok_or("mode is required")?;
        let mode = Mode::parse(m).ok_or_else(|| format!("unknown mode {m:?} (use thermal, overlay or visible)"))?;
        s.set_mode(mode)
    }),
    spec("view.palette", "Palette", "Home › Colours", "palette: string (camera, hot-metal, turbo, inferno, …)", &["palette"], always, |s, p| {
        let name = text(p, "palette")?.ok_or("palette is required")?;
        s.set_palette(Palette::parse(name).ok_or_else(|| format!("unknown palette {name:?}"))?);
        Ok(String::new())
    }),
    spec("view.unit", "Unit", "Home › Colours", "unit: \"c\" | \"f\" | \"k\"", &["unit"], always, |s, p| {
        let u = text(p, "unit")?.ok_or("unit is required")?;
        s.set_unit(Unit::parse(u).ok_or_else(|| format!("unknown unit {u:?} (use c, f or k)"))?);
        Ok(String::new())
    }),
    key(
        spec("view.smooth", "Smooth pixels", "View › Picture", "on?: bool (default: toggle)", &["on"], always, |s, p| {
            let on = toggle(p, s.view().interpolate)?;
            s.set_interpolate(on);
            Ok(String::new())
        }),
        "I",
    ),
    spec("view.markExtremes", "Mark hottest and coldest", "Measure › Show", "on?: bool (default: toggle)", &["on"], always, |s, p| {
        let on = toggle(p, s.view().mark_extremes)?;
        s.set_mark_extremes(on);
        Ok(String::new())
    }),
    spec("view.edges", "Edges", "Photo › Edges", "percent: number (0–100)", &["percent"], always, |s, p| {
        let pct = number32(p, "percent")?.ok_or("percent is required")?;
        s.set_edges(pct / 100.0)
    }),
    spec("range.fit", "Fit to image", "Home › Range", "", &[], always, |s, _| {
        s.fit_range();
        s.range_mode_chosen();
        Ok(String::new())
    }),
    spec("range.climate", "Fit to climate", "Home › Range", "", &[], need_outside, |s, _| {
        let r = s.fit_range_to_climate()?;
        s.range_mode_chosen();
        Ok(r)
    }),
    spec("range.set", "Set range", "Home › Range", "low: number, high: number (°C)", &["low", "high"], always, |s, p| {
        #[allow(clippy::cast_possible_truncation)] // temperatures fit f32
        let (lo, hi) = (required(p, "low")? as f32, required(p, "high")? as f32);
        s.set_range(lo, hi)
    }),
    spec("scale.steps", "Colours", "Home › Colours", "n: number (0 smooth, else 2 to 64 colours)", &["n"], always, |s, p| {
        let n = required(p, "n")?;
        if n.fract() != 0.0 || !(0.0..=1000.0).contains(&n) {
            return Err(format!("n: a whole number of colours, not {n}"));
        }
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)] // whole, 0..=1000
        s.set_colours(n as usize)
    }),
    spec(
        "scale.breaks",
        "Set breaks",
        "Inspector › Image › Breaks",
        "breaks: [number] (°C, ascending; 1 to 63: the colours are one more)",
        &["breaks"],
        always,
        |s, p| s.set_breaks(&breaks(p)?),
    ),
    spec("scale.even", "Even breaks", "Inspector › Image › Breaks", "", &[], always, |s, _| {
        s.even_breaks();
        Ok(String::new())
    }),
    spec(
        "scale.transparent",
        "Transparent",
        "Inspector › Image › Transparent",
        "below?: number | null, above?: number | null (°C; null: off; left out: unchanged)",
        &["below", "above"],
        always,
        |s, p| {
            let v = s.view();
            let (below, above) = (threshold(p, "below", v.below)?, threshold(p, "above", v.above)?);
            s.set_transparent(below, above)
        },
    ),
    spec(
        "scale.isotherm",
        "Isotherm",
        "Inspector › Image › Isotherm",
        "on?: bool (false: off; left out: on), from?: number | null, to?: number | null (°C; null: open on that side; left out: unchanged, or switched on without either: 60 % to 80 % of the range), colour?: \"#rrggbb\" (left out: unchanged, at first green)",
        &["on", "from", "to", "colour"],
        always,
        |s, p| {
            if p.get("on").and_then(Value::as_bool) == Some(false) {
                if p.keys().any(|k| k != "on") {
                    return Err("an isotherm switched off takes no temperatures or colour".to_owned());
                }
                return s.set_isotherm(None);
            }
            if p.get("on").is_some_and(|v| !v.is_boolean()) {
                return Err("on: true or false".to_owned());
            }
            let was = s.view().isotherm;
            let colour = match p.get("colour") {
                None => was.map_or(Isotherm::COLOUR, |i| i.colour),
                Some(c) => c.as_str().and_then(crate::analysis::parse_colour).ok_or("colour: #rrggbb, as #00ff00")?,
            };
            // Switched on without a band: 60 % to 80 % up the range shown (as the inspector's switch does the first time).
            let (lo, hi) = (s.view().range.0.min(s.view().range.1), s.view().range.0.max(s.view().range.1));
            let first = match was {
                Some(i) => (i.from, i.to),
                None if !p.contains_key("from") && !p.contains_key("to") => (Some(lo + (hi - lo) * 0.6), Some(lo + (hi - lo) * 0.8)),
                None => (None, None),
            };
            let from = threshold(p, "from", first.0)?;
            let to = threshold(p, "to", first.1)?;
            s.set_isotherm(Some(Isotherm { from, to, colour }))
        },
    ),
    spec(
        "scale.set",
        "Set colour scale",
        "Inspector › Image",
        "low: number, high: number (°C), colours?: number (0 smooth, else 2 to 64, even; left out: smooth) | breaks?: [number], below?: number | null, above?: number | null, isotherm?: {from?: number | null, to?: number | null, colour?: \"#rrggbb\"} | null (left out or null: off)",
        &["low", "high", "colours", "breaks", "below", "above", "isotherm"],
        always,
        |s, p| {
            #[allow(clippy::cast_possible_truncation)] // temperatures fit f32
            let range = (required(p, "low")? as f32, required(p, "high")? as f32);
            let steps = match (p.get("breaks").filter(|b| !b.is_null()), number(p, "colours")?) {
                (Some(_), Some(_)) => return Err("give colours or breaks, not both".to_owned()),
                (Some(_), None) => Steps::Placed(breaks(p)?),
                (None, n) => {
                    let n = n.unwrap_or(0.0);
                    if n.fract() != 0.0 || !(0.0..=1000.0).contains(&n) {
                        return Err(format!("colours: a whole number, not {n}"));
                    }
                    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)] // whole, 0..=1000
                    Steps::Even(n as usize)
                }
            };
            // Left out: off (a copied scale says what it has).
            let isotherm = p.get("isotherm").map(crate::analysis::parse_isotherm).transpose()?.flatten();
            s.set_scale(range, steps, threshold(p, "below", None)?, threshold(p, "above", None)?, isotherm)
        },
    ),
    spec(
        "measure.add",
        "Add measurements",
        "Measure › Add",
        "items: [{shape: \"X,Y\" | \"X,Y,W,H\" | \"X,Y;X,Y\" (line) | \"X,Y;X,Y;X,Y…\" (polyline) | [x, y] | [x, y, w, h] | [[x, y], …] | {ellipse: [x1, y1, x2, y2]} | {polygon: [[x, y], …]}, name?: string, parameters?: {emissivity?, reflected?, distance?} (local ones, as measure.setParameters)}]",
        &["items"],
        need_file,
        |s, p| {
            let items = p.get("items").and_then(Value::as_array).ok_or("items is required: a list")?;
            let added = items
                .iter()
                .map(|it| {
                    let it = it.as_object().ok_or("each item is an object: {shape, name?, parameters?}")?;
                    if let Some(k) = it.keys().find(|k| !matches!(k.as_str(), "shape" | "name" | "parameters")) {
                        return Err(format!("unknown item key {k:?} (an item takes shape, name and parameters)"));
                    }
                    let own = item_parameters(it)?;
                    let shape = shape(it.get("shape").ok_or("each item needs a shape")?)?;
                    let name = match it.get("name") {
                        None | Some(Value::Null) => None,
                        Some(Value::String(n)) => Some(measure::check_name(n)?),
                        Some(v) => return Err(format!("name: a string, not {v}")),
                    };
                    Ok(((name, shape), own))
                })
                .collect::<Result<Vec<_>, String>>()?;
            let (added, own): (Vec<_>, Vec<_>) = added.into_iter().unzip();
            s.check_room(&added.iter().map(|(_, s)| s).collect::<Vec<_>>(), None)?;
            let before = s.doc().map_or(0, |d| d.measurements.len());
            let mut msg = s.add_measurements(&added)?;
            // Their own parameters, where given: the new ones are last, in the order given. A file that can't take
            // them keeps the measurement, read with the image's, and says why.
            let n = s.doc().map_or(0, |d| d.measurements.len());
            if n == before + added.len() {
                for (k, change) in own.iter().enumerate() {
                    let Some(change) = change else { continue };
                    match s.set_region_params(before + k, change) {
                        // Taken, but they leave it no temperatures: said as when set alone.
                        Ok(set) => {
                            if s.local_unusable(before + k).is_some() {
                                msg += &format!("; {set}");
                            }
                        }
                        Err(e) => {
                            let name = s
                                .doc()
                                .and_then(|d| d.measurements.get(before + k))
                                .map(planck_thermogram::Measurement::display_label)
                                .unwrap_or_default();
                            msg += &format!("; {name} is read with the image's parameters ({e})");
                        }
                    }
                }
            }
            Ok(msg)
        },
    ),
    spec("measure.addSpot", "Spot", "Inspector › Measurements", "", &[], need_thermal, |s, _| s.add_spot_in_view()),
    spec("measure.addBox", "Box", "Inspector › Measurements", "", &[], need_thermal, |s, _| s.add_box_in_view()),
    spec("measure.addEllipse", "Ellipse", "Inspector › Measurements", "", &[], need_thermal, |s, _| s.add_ellipse_in_view()),
    spec(
        "measure.wand",
        "Magic wand",
        "Measure › Find",
        "x, y: a thermal pixel, tolerance?: kelvin (default 2), name?: string",
        &["x", "y", "tolerance", "name"],
        need_thermal,
        |s, p| {
            let name = match p.get("name") {
                None | Some(Value::Null) => None,
                Some(Value::String(n)) => Some(measure::check_name(n)?),
                Some(v) => return Err(format!("name: a string, not {}", crate::analysis::short(v))),
            };
            s.add_wand(required(p, "x")?, required(p, "y")?, number(p, "tolerance")?.unwrap_or(2.0), name)
        },
    ),
    spec(
        "measure.spots",
        "Hot or cold spots",
        "Measure › Find",
        "kind: \"hot\" | \"cold\", threshold?: °C (default: the image's 95th or 5th percentile), count?: 1 to 20 (default 3), \
         min?: pixels (default 4)",
        &["kind", "threshold", "count", "min"],
        need_thermal,
        |s, p| {
            let hot = match text(p, "kind")? {
                Some("hot") => true,
                Some("cold") => false,
                _ => return Err("kind: \"hot\" or \"cold\"".to_owned()),
            };
            let whole = |key: &str, default: usize| -> Result<usize, String> {
                match number(p, key)? {
                    None => Ok(default),
                    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)] // checked whole and bounded
                    Some(v) if v.fract() == 0.0 && (0.0..=1e9).contains(&v) => Ok(v as usize),
                    Some(v) => Err(format!("{key}: a whole number, not {v}")),
                }
            };
            s.add_spots(hot, number32(p, "threshold")?, whole("count", 3)?, whole("min", 4)?)
        },
    ),
    spec(
        "measure.setShape",
        "Move or resize",
        "Measure › Selected",
        "index?: number | name?: string, shape: as measure.add's (the same kind)",
        &["index", "name", "shape"],
        need_measurement,
        |s, p| {
            let i = target(s, p)?;
            let shape = shape(p.get("shape").ok_or("shape is required")?)?;
            s.set_shape(i, shape)
        },
    ),
    spec(
        "measure.rename",
        "Rename",
        "Measure › Selected",
        "index?: number | name?: string, to: string",
        &["index", "name", "to"],
        need_measurement,
        |s, p| {
            let i = target(s, p)?;
            s.rename_measurement(i, text(p, "to")?.ok_or("to is required")?)
        },
    ),
    spec(
        "measure.saveProfile",
        "Save profile…",
        "Measure › Profile window",
        "index?: number | name?: string (a line or polyline), path: string (CSV: distance_px, x, y, celsius)",
        &["index", "name", "path"],
        need_measurement,
        |s, p| {
            let i = target(s, p)?;
            s.export_profile(i, &path(p)?)
        },
    ),
    spec("measure.remove", "Remove", "Measure › Selected", "index?: number | name?: string", &["index", "name"], need_measurement, |s, p| {
        let i = target(s, p)?;
        s.remove_measurement(i)
    }),
    spec(
        "measure.setParameters",
        "Local parameters",
        "Inspector › Parameters",
        "index?: number | name?: string, emissivity?, reflected? (°C), distance? (m): numbers, each null to follow the \
         image's again (what is left out stays)",
        &["index", "name", "emissivity", "reflected", "distance"],
        need_radiometric_measurement,
        |s, p| {
            let i = target(s, p)?;
            let change = RegionChange {
                emissivity: number_or_null(p, "emissivity")?,
                reflected: number_or_null(p, "reflected")?,
                distance: number_or_null(p, "distance")?,
            };
            if change.is_empty() {
                return Err("give emissivity, reflected or distance".to_owned());
            }
            s.set_region_params(i, &change)
        },
    ),
    spec(
        "measure.clearParameters",
        "Image's parameters",
        "Inspector › Parameters",
        "index?: number | name?: string",
        &["index", "name"],
        need_radiometric_measurement,
        |s, p| {
            let i = target(s, p)?;
            s.set_region_params(i, &RegionChange::IMAGE)
        },
    ),
    spec(
        "mask.add",
        "Add mask regions",
        "Inspector › Parameters › Mask",
        "items: [{shape: a box, ellipse or polygon as measure.add's, name?: string (default M1, M2, …), parameters: \
         {emissivity?, reflected? (°C), distance? (m)} (at least one that changes something)}]",
        &["items"],
        need_radiometric,
        |s, p| {
            let items = p.get("items").and_then(Value::as_array).ok_or("items is required: a list")?;
            let items = items
                .iter()
                .map(|it| {
                    let it = it.as_object().ok_or("each item is an object: {shape, name?, parameters}")?;
                    if let Some(k) = it.keys().find(|k| !matches!(k.as_str(), "shape" | "name" | "parameters")) {
                        return Err(format!("unknown item key {k:?} (an item takes shape, name and parameters)"));
                    }
                    let change = item_parameters(it)?.ok_or("each mask region needs its parameters: emissivity, reflected or distance")?;
                    let name = match it.get("name") {
                        None | Some(Value::Null) => None,
                        Some(Value::String(n)) => Some(n.clone()),
                        Some(v) => return Err(format!("name: a string, not {v}")),
                    };
                    Ok(crate::masks::MaskItem { name, shape: shape(it.get("shape").ok_or("each item needs a shape")?)?, change })
                })
                .collect::<Result<Vec<_>, String>>()?;
            s.add_mask(items)
        },
    ),
    spec(
        "mask.fromMeasurement",
        "Make mask",
        "Inspector › Parameters › Mask",
        "index?: number | name?: string (a box, ellipse or polygon measurement), emissivity?, reflected? (°C), distance? \
         (m) (over its local parameters; without any, the image's emissivity), keep?: boolean (default false: the \
         measurement becomes the mask region)",
        &["index", "name", "emissivity", "reflected", "distance", "keep"],
        need_radiometric_measurement,
        |s, p| {
            let i = target(s, p)?;
            let change = mask_change(p)?;
            s.mask_from_measurement(i, &change, flag(p, "keep")?.unwrap_or(false))
        },
    ),
    spec(
        "mask.set",
        "Change mask region",
        "Inspector › Parameters › Mask",
        "index?: number | name?: string, to?: string (a new name), shape?: as mask.add's, emissivity?, reflected? (°C), \
         distance? (m): numbers, each null to follow the image's again (what is left out stays)",
        &["index", "name", "to", "shape", "emissivity", "reflected", "distance"],
        need_mask,
        |s, p| {
            let i = mask_target(s, p)?;
            let shape = p.get("shape").map(shape).transpose()?;
            let change = mask_change(p)?;
            let to = text(p, "to")?;
            if to.is_none() && shape.is_none() && change.is_empty() {
                return Err("give to, shape, emissivity, reflected or distance".to_owned());
            }
            s.set_mask(i, to, shape, &change)
        },
    ),
    spec(
        "mask.remove",
        "Remove mask region",
        "Inspector › Parameters › Mask",
        "index?: number | name?: string",
        &["index", "name"],
        need_mask,
        |s, p| {
            let i = mask_target(s, p)?;
            s.remove_mask(i)
        },
    ),
    spec(
        "mask.importEmissivity",
        "Import emissivity image…",
        "Inspector › Parameters › Mask",
        "path: string (a single-band TIFF, a grayscale PNG or a CSV file of the image's size: one emissivity per pixel, \
         0.01 to 1; 0, NaN or empty for the image's)",
        &["path"],
        need_radiometric,
        |s, p| s.import_emissivity(&path(p)?),
    ),
    spec("mask.removeEmissivity", "Remove emissivity image", "Inspector › Parameters › Mask", "", &[], need_emissivity_image, |s, _| {
        s.remove_emissivity()
    }),
    spec(
        "measure.addDifference",
        "Difference",
        "Measure › Add",
        "a?: measurement (index from 0, or name; default the first), ofA?: \"max\" | \"min\" | \"mean\" | \"median\" (default max), \
         b?: measurement (default the first other; with one, the same), ofB? (default max; for the same measurement min, or max where ofA is min)",
        &["a", "ofA", "b", "ofB"],
        need_measurement,
        |s, p| {
            let a = differences::term_change(s, p, "a", "ofA")?;
            let b = differences::term_change(s, p, "b", "ofB")?;
            s.add_difference(a, b)
        },
    ),
    spec(
        "measure.setDifference",
        "Change difference",
        "Inspector › Measurements",
        "index: number (from 0), a?, ofA?, b?, ofB? (as measure.addDifference; what is left out stays)",
        &["index", "a", "ofA", "b", "ofB"],
        need_difference,
        |s, p| {
            let i = item_index(p)?;
            let a = differences::term_change(s, p, "a", "ofA")?;
            let b = differences::term_change(s, p, "b", "ofB")?;
            s.set_difference(i, a, b)
        },
    ),
    spec(
        "measure.removeDifference",
        "Remove difference",
        "Inspector › Measurements",
        "index: number (from 0)",
        &["index"],
        need_difference,
        |s, p| {
            let i = item_index(p)?;
            s.remove_difference(i)
        },
    ),
    spec(
        "measure.addFormula",
        "Formula",
        "Measure › Add",
        "formula: string (e.g. \"(Sp1 - reflected) / (Bx1.max - reflected)\"; docs/measurements.md, Formulas: \
         numbers, + - * / ^, brackets; measurements by name, \"quoted name\" or m[i], with .max .min .mean .median .p5 \
         .p95 .std .var .pixels, .length (m) .area (m²) on the object (bare: .max); formulas above by name or f[i]; emissivity distance reflected air \
         humidity window windowTemperature; abs sqrt pow min max avg), \
         name?: string (default F1, F2, …)",
        &["name", "formula"],
        need_file,
        |s, p| {
            let text = formulas::given(p, "formula")?.ok_or("formula is required, as \"(Sp1 - reflected) / (Bx1.max - reflected)\"")?;
            let name = formulas::given(p, "name")?;
            s.add_formula(name, text)
        },
    ),
    spec(
        "measure.setFormula",
        "Change formula",
        "Inspector › Measurements",
        "index: number (from 0), of?: string (its name now, ignoring case: refused unless formula index has it, so a call repeated \
         after the list changed can't reach another), name?: string, formula?: string (what is left out stays)",
        &["index", "of", "name", "formula"],
        need_formula,
        |s, p| {
            let i = formula_index(s, p)?;
            s.set_formula(i, formulas::given(p, "name")?, formulas::given(p, "formula")?)
        },
    ),
    spec(
        "measure.removeFormula",
        "Remove formula",
        "Inspector › Measurements",
        "index: number (from 0), of?: string (its name now, ignoring case: refused unless formula index has it, so a call repeated \
         after the list changed can't reach another); the formulas below that use it go too",
        &["index", "of"],
        need_formula,
        |s, p| {
            let i = formula_index(s, p)?;
            s.remove_formula(i)
        },
    ),
    spec(
        "measure.addThreshold",
        "Alarm",
        "Measure › Add",
        "above: number | below: number (one of them: the limit, and which side of it raises the alarm; °C, or in on's \
         unit), of?: \"max\" | \"min\" | \"mean\" | \"median\" (default max above, min below), \
         on?: \"temperature\" (default) | \"frsi\" (its temperature factor, with the inside climate and the outside air) \
         | \"insideDifference\" (its difference to the inside air, K, below 0 where colder; with the inside climate), \
         only?: [measurement (index from 0, or name)] (default: every measurement), name?: string (default T1, T2, …)",
        &["name", "above", "below", "of", "on", "only"],
        need_measurement,
        |s, p| {
            let c = thresholds::change(s, p)?;
            s.add_threshold(c)
        },
    ),
    spec(
        "measure.setThreshold",
        "Change alarm",
        "Inspector › Measurements",
        "index: number (from 0), alarm?: string (its name now, ignoring case: refused unless alarm index has it, so a call \
         repeated after the list changed can't reach another), name?, above? | below?, of?, on?, only? (as \
         measure.addThreshold; only: null for every measurement; what is left out stays; on changed without a limit \
         keeps the limit where it lies on the temperature scale, with the inside climate)",
        &["index", "alarm", "name", "above", "below", "of", "on", "only"],
        need_threshold,
        |s, p| {
            let i = threshold_index(s, p)?;
            let c = thresholds::change(s, p)?;
            s.set_threshold(i, c)
        },
    ),
    spec(
        "measure.removeThreshold",
        "Remove alarm",
        "Inspector › Measurements",
        "index: number (from 0), alarm?: string (its name now, as for measure.setThreshold)",
        &["index", "alarm"],
        need_threshold,
        |s, p| {
            let i = threshold_index(s, p)?;
            s.remove_threshold(i)
        },
    ),
    spec(
        "size.set",
        "Size",
        "Inspector › Measurements",
        "fov?: number (the lens's horizontal field of view, degrees, more than 0 and less than 180), distance?: number \
         (the object distance, metres; only where it is not one of the file's parameters, which params.set sets): \
         each given by hand for the measurements' length and area, null for the file's again; what is left out stays",
        &["fov", "distance"],
        need_file,
        |s, p| {
            let fov = number_or_null(p, "fov")?;
            let distance = number_or_null(p, "distance")?;
            s.set_size(fov, distance)
        },
    ),
    spec(
        "climate.set",
        "Inside climate",
        "Inspector › Climate",
        "air: number (the inside air temperature, °C, from -40 to 50), humidity: number (its relative humidity, %, above 0 \
         and at most 100), outside?: number | null (the outside air temperature, °C, at least 1 K below the inside air's, \
         for fRsi; left out: kept; null: none): given by hand for the dew point, each pixel's surface humidity and fRsi",
        &["air", "humidity", "outside"],
        need_file,
        |s, p| {
            let air = p.get("air").and_then(Value::as_f64).ok_or("air is required: the inside air temperature (°C)")?;
            let humidity = p.get("humidity").and_then(Value::as_f64).ok_or("humidity is required: the inside relative humidity (%)")?;
            s.set_climate(air, humidity, number_or_null(p, "outside")?)
        },
    ),
    spec("climate.clear", "Remove inside climate", "Inspector › Climate", "", &[], need_climate, |s, _| s.clear_climate()),
    spec(
        "climate.loadLog",
        "Load sensor log…",
        "Inspector › Climate",
        "path: string (a data logger's CSV: one reading per line, fields separated by ; , or a tab), time, air, humidity: \
         the columns of the time, the inside air temperature (°C) and its relative humidity (%), each the text of its \
         header or its number from 1, outside?: the column of the outside air temperature (°C), maxGap?: number (how far \
         apart, minutes, the readings around a capture time may be; default 30), offset?: number (minutes added to the \
         log's times to bring its clock to the camera's; default 0), header?: string (the log's first line as the \
         columns were chosen from it: refused if the file's is another, its columns moved): each file opened without a \
         climate takes the log's at its capture time, between the readings around it",
        &["path", "time", "air", "humidity", "outside", "maxGap", "offset", "header"],
        always,
        |s, p| {
            let settings = crate::sensors::settings_from(p)?;
            match p.get("header") {
                None | Some(Value::Null) => s.load_sensor_log(&path(p)?, settings),
                Some(Value::String(h)) => s.load_sensor_log_with_header(&path(p)?, settings, h),
                Some(_) => Err("header: the log's first line, as text".to_owned()),
            }
        },
    ),
    spec("climate.fromLog", "Take climate from sensor log", "Inspector › Climate", "", &[], need_file_and_log, |s, _| s.climate_from_log()),
    spec("climate.removeLog", "Remove sensor log", "Inspector › Climate", "", &[], need_log_or_named, |s, _| s.remove_sensor_log()),
    spec(
        "risk.set",
        "Mould and condensation risk",
        "Inspector › Climate",
        "humidity?: number (the surface humidity limit, %, from 50 to 100; 100: the dew point; default 80), frsi?: number | \
         null (an fRsi limit, above 0 and below 1, with the outside temperature; null: none), show?: bool (the surfaces at \
         risk shown on the picture): a surface at or below the critical temperature these give is at risk",
        &["humidity", "frsi", "show"],
        need_climate,
        |s, p| s.set_risk(crate::climate::RiskChange { humidity: number(p, "humidity")?, frsi: number_or_null(p, "frsi")?, show: flag(p, "show")? }),
    ),
    spec(
        "notes.set",
        "Notes",
        "View › Report",
        "text: string (notes about the image, for its report; at most 10000 characters; empty removes them)",
        &["text"],
        need_file,
        |s, p| s.set_notes(text(p, "text")?.ok_or("text is required")?),
    ),
    spec(
        "report.set",
        "Report layout",
        "View › Report",
        "layout: object or null (docs/report.md: {paper?: \"a4\" | \"letter\" | {width, height} mm, orientation?: \
         \"portrait\" | \"landscape\", dpi?: 72 to 600, textScale?: 0.25 to 4, blocks: [{kind, at: [x, y, width, height] \
         mm, text?, labels?, measurement?, textScale?}]}; kinds title thermal photo overlay \
         colourBar measurements differences formulas profile histogram parameters provenance notes text; null: the \
         default layout, report.setDefault)",
        &["layout"],
        need_file,
        |s, p| match p.get("layout") {
            None => Err("layout is required (null for the built-in one)".to_owned()),
            Some(Value::Null) => s.set_report(None),
            Some(v) => s.set_report(Some(crate::report::Layout::from_json(v)?)),
        },
    ),
    spec(
        "report.paper",
        "Report paper",
        "View › Report",
        "paper: \"a4\" | \"letter\" | \"custom\" (with width and height, millimetres, 10 to 1000), orientation?: \
         \"portrait\" | \"landscape\" (default: as it is): the built-in layout for A4 or Letter, or the blocks laid out \
         so far scaled to it",
        &["paper", "width", "height", "orientation"],
        need_file,
        |s, p| {
            let name = text(p, "paper")?.ok_or("paper is required (a4, letter or custom)")?;
            #[allow(clippy::cast_possible_truncation)] // checked: 10 to 1000
            let paper = match (name, number(p, "width")?, number(p, "height")?) {
                ("custom", Some(w), Some(h)) => crate::report::Paper::custom(w as f32, h as f32)?,
                ("custom", _, _) => return Err("a custom paper takes width and height, millimetres".to_owned()),
                (_, None, None) => crate::report::Paper::parse(name).ok_or_else(|| format!("paper: a4, letter or custom, not {name:?}"))?,
                _ => return Err("width and height are for a custom paper".to_owned()),
            };
            let orientation = match text(p, "orientation")? {
                None => s.report_layout().map_or(crate::report::Orientation::Portrait, |l| l.orientation),
                Some(o) => crate::report::Orientation::parse(o).ok_or_else(|| format!("orientation: portrait or landscape, not {o:?}"))?,
            };
            s.set_report_paper(paper, orientation)
        },
    ),
    spec(
        "report.fitPage",
        "Fit page to blocks",
        "View › Report",
        "margin?: millimetres around the blocks (default 5, 0 to 50): the page shrunk or grown to its blocks, on custom \
         paper (a page of only the thermal image and the colour bar becomes a picture of just those)",
        &["margin"],
        need_file,
        |s, p| {
            #[allow(clippy::cast_possible_truncation)] // clamped to 0 to 50
            let margin = number(p, "margin")?.unwrap_or(5.0) as f32;
            s.fit_report_page(margin)
        },
    ),
    spec(
        "report.dpi",
        "Report resolution",
        "View › Report",
        "dpi: the saved page's dots per inch, 72 to 600 (default 300)",
        &["dpi"],
        need_file,
        |s, p| {
            let dpi = required(p, "dpi")?;
            if dpi.fract() != 0.0 {
                return Err(format!("dpi: a whole number, not {dpi}"));
            }
            #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)] // checked in the layout
            s.set_report_dpi(dpi.clamp(0.0, 100_000.0) as u32)
        },
    ),
    spec(
        "report.textScale",
        "Report text size",
        "View › Report",
        "scale: a factor, 0.25 to 4 (1 as designed); block?: a block's place in the layout (from 0): that block's own \
         (multiplying the page's), else the whole page's",
        &["scale", "block"],
        need_file,
        |s, p| {
            #[allow(clippy::cast_possible_truncation)] // checked in the layout
            let scale = required(p, "scale")? as f32;
            let block = match number(p, "block")? {
                None => None,
                #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
                Some(b) if b >= 0.0 && b.fract() == 0.0 => Some(b as usize),
                Some(b) => return Err(format!("block: a block's place from 0, not {b}")),
            };
            s.set_report_text_scale(scale, block)
        },
    ),
    spec(
        "report.loadTemplate",
        "Use report template…",
        "View › Report",
        "path: string (a report template, ….planck-report.json)",
        &["path"],
        need_file,
        |s, p| s.load_report_template(&path(p)?),
    ),
    spec(
        "report.saveTemplate",
        "Save report template…",
        "View › Report",
        "path: string (ending in .planck-report.json; only over another template)",
        &["path"],
        need_file,
        |s, p| s.save_report_template(&path(p)?),
    ),
    spec(
        "report.setDefault",
        "Use as default layout",
        "View › Report",
        "on?: bool (default: true): this file's layout for every file without one of its own (the viewer keeps it for \
         the next start), or (false) the built-in one",
        &["on"],
        need_file,
        |s, p| s.use_report_as_default(flag(p, "on")?.unwrap_or(true)),
    ),
    spec("export.report", "Save report…", "View › Report", "path: string (.png, .jpg, .jpeg or .pdf)", &["path"], need_file, |s, p| {
        s.export_report(&path(p)?)
    }),
    spec(
        "params.set",
        "Measurement parameters",
        "Measure › Parameters",
        "emissivity?, distance? (m), reflected? (°C), air? (°C), humidity? (%), window? (transmission): numbers",
        &["emissivity", "distance", "reflected", "air", "humidity", "window"],
        need_radiometric,
        |s, p| {
            let change = ParamsChange {
                emissivity: number(p, "emissivity")?,
                distance: number(p, "distance")?,
                reflected: number(p, "reflected")?,
                air: number(p, "air")?,
                humidity: number(p, "humidity")?,
                window_transmission: number(p, "window")?,
            };
            s.set_params(&change)
        },
    ),
    spec("params.reset", "Reset to the file's values", "Measure › Parameters", "", &[], need_radiometric, |s, _| s.reset_params()),
    spec(
        "params.uncertainty",
        "Uncertainties of the parameters",
        "Measure › Uncertainty",
        "standard uncertainties (k = 1), each 0 or more, 0 for none; those left out stay: emissivity?, distance? (m), \
         reflected? (K), air? (K), humidity? (% points), window? (transmission), windowTemperature? (K): numbers",
        &["emissivity", "distance", "reflected", "air", "humidity", "window", "windowTemperature"],
        need_radiometric,
        |s, p| {
            let mut u = *s.uncertainties();
            let set = |key: &str, slot: &mut f64, scale: f64| -> Result<(), String> {
                if let Some(v) = number(p, key)? {
                    *slot = v * scale;
                }
                Ok(())
            };
            set("emissivity", &mut u.emissivity, 1.0)?;
            set("distance", &mut u.distance_m, 1.0)?;
            set("reflected", &mut u.reflected_k, 1.0)?;
            set("air", &mut u.atmosphere_k, 1.0)?;
            set("humidity", &mut u.humidity, 0.01)?;
            set("window", &mut u.window_transmission, 1.0)?;
            set("windowTemperature", &mut u.window_k, 1.0)?;
            s.set_uncertainties(u)
        },
    ),
    spec("params.uncertaintyClear", "No uncertainties", "Measure › Uncertainty", "", &[], need_file, |s, _| {
        s.set_uncertainties(Uncertainties::default())
    }),
    spec("view.uncertaintyMap", "Uncertainty map", "Measure › Uncertainty", "on?: bool (default: toggle)", &["on"], need_propagation, |s, p| {
        let on = toggle(p, s.view().uncertainty_map)?;
        s.set_uncertainty_map(on)
    }),
    spec("align.auto", "Correct parallax automatically", "Photo › Alignment", "on?: bool (default: toggle)", &["on"], need_photo, |s, p| {
        let on = toggle(p, s.view().auto_align)?;
        s.set_auto_align(on);
        Ok(String::new())
    }),
    spec("align.shift", "Shift", "Photo › Shift", "x: number, y: number (photo pixels)", &["x", "y"], need_photo, |s, p| {
        #[allow(clippy::cast_possible_truncation)] // photo pixels fit f32
        let (x, y) = (required(p, "x")? as f32, required(p, "y")? as f32);
        s.set_shift(x, y)
    }),
    spec("align.resetShift", "Reset shift", "Photo › Shift", "", &[], need_photo, |s, _| s.set_shift(0.0, 0.0)),
    spec("align.check", "Check alignment now", "Photo › Alignment", "", &[], need_photo, |s, _| {
        let fit = s.fit_now()?;
        Ok(if fit.is_improvement() {
            format!("Corrected for parallax (edge agreement {:.2} → {:.2})", fit.stored_score, fit.score)
        } else {
            "Alignment kept (no clearly better fit)".to_owned()
        })
    }),
    spec(
        "edit.copy",
        "Copy",
        "Right-click › Copy",
        "what: \"parameters\" | \"measurements\" | \"range\" | \"readings\" | \"temperature\", index?: number | name?: string \
         (measurements, readings: one; default all), x, y: numbers \
         (temperature: a thermal pixel)",
        &["what", "index", "name", "x", "y"],
        need_file,
        |s, p| {
            let what = text(p, "what")?.ok_or("what is required: parameters, measurements, range, readings or temperature")?;
            let one = p.contains_key("index") || p.contains_key("name");
            let point = p.contains_key("x") || p.contains_key("y");
            let copy = match what {
                "measurements" | "readings" if !point => {
                    let index = if one { Some(target(s, p)?) } else { None };
                    if what == "readings" { CopyWhat::Readings(index) } else { CopyWhat::Measurements(index) }
                }
                "temperature" if !one => {
                    #[allow(clippy::cast_possible_truncation)] // pixels fit f32
                    let (x, y) = (required(p, "x")? as f32, required(p, "y")? as f32);
                    CopyWhat::Temperature(x, y)
                }
                "parameters" if !one && !point => CopyWhat::Parameters,
                "range" if !one && !point => CopyWhat::Range,
                "parameters" | "range" | "measurements" | "readings" | "temperature" => {
                    return Err(format!(
                        "{what} takes {}",
                        match what {
                            "measurements" | "readings" => "index or name (or neither, for all)",
                            "temperature" => "x and y",
                            _ => "nothing more",
                        }
                    ));
                }
                w => return Err(format!("unknown what {w:?} (use parameters, measurements, range, readings or temperature)")),
            };
            s.copy_text(copy)
        },
    ),
    key(
        spec(
            "edit.paste",
            "Paste copied parameters, measurements or range",
            "Right-click › Paste",
            "text: string (parameters, measurements or a range, as edit.copy gives them)",
            &["text"],
            need_file,
            |s, p| s.paste_text(text(p, "text")?.ok_or("text is required")?),
        ),
        "Mod+V",
    ),
    spec("export.render", "Save render…", "Export › Picture", "path: string (.png, .jpg or .jpeg)", &["path"], need_file, |s, p| {
        s.export_render(&path(p)?)
    }),
    spec(
        "measure.compare",
        "Compare with reference",
        "Measure › Compare",
        "path: string (.tif/.tiff/.png in planck's formats, or .csv/.txt), unit?: \"c\" | \"f\" | \"k\" (a CSV's values; default c)",
        &["path", "unit"],
        need_file,
        |s, p| {
            let unit = match text(p, "unit")? {
                None => Unit::Celsius,
                Some(u) => Unit::parse(u).ok_or_else(|| format!("unknown unit {u:?} (use c, f or k)"))?,
            };
            let c = s.compare(&path(p)?, unit)?;
            let uncompared = if c.only_in_reference > 0 || c.only_here > 0 {
                format!(" ({} with a temperature in the reference only, {} here only)", c.only_in_reference, c.only_here)
            } else {
                String::new()
            };
            Ok(format!(
                "Compared {} pixels{uncompared}: mean bias {:+.4} K, mean absolute error {:.4} K, RMS error {:.4} K, largest deviation {:.4} K{} ({})",
                c.compared,
                c.mean_bias_k,
                c.mean_absolute_error_k,
                c.rms_error_k,
                c.largest_deviation_k,
                c.worst.map_or(String::new(), |w| format!(" at ({}, {})", w.x, w.y)),
                if c.meets_targets() { "all targets met" } else { "not all targets met" }
            ))
        },
    ),
    spec(
        "export.uncertainty",
        "Save uncertainty map…",
        "Export › Uncertainty",
        "path: string (.tif or .tiff; 32-bit float, kelvin)",
        &["path"],
        need_propagation,
        |s, p| s.export_uncertainty(&path(p)?),
    ),
    spec(
        "export.surfaceHumidity",
        "Save surface humidity map…",
        "Export › Surface humidity",
        "path: string (.tif or .tiff: 32-bit float, per cent, marked as planck's surface humidity map; .csv: text, per \
         cent), separator?: \"comma\" (decimal point, default) | \"semicolon\" (decimal comma) | \"tab\" (CSV only)",
        &["path", "separator"],
        need_climate,
        |s, p| {
            let separator = csv_separator(p)?;
            s.export_surface_humidity(&path(p)?, separator)
        },
    ),
    spec(
        "export.difference",
        "Save the difference…",
        "Export › Difference",
        "path: string (.tif or .tiff: 32-bit float, kelvin, marked as planck's temperature difference map; .csv: text, \
         kelvin), separator?: \"comma\" (decimal point, default) | \"semicolon\" (decimal comma) | \"tab\" (CSV only)",
        &["path", "separator"],
        need_compared,
        |s, p| {
            let separator = csv_separator(p)?;
            s.export_difference(&path(p)?, separator)
        },
    ),
    spec(
        "export.frsi",
        "Save fRsi map…",
        "Export › fRsi",
        "path: string (.tif or .tiff: 32-bit float, marked as planck's fRsi map; .csv: text), separator?: \"comma\" \
         (decimal point, default) | \"semicolon\" (decimal comma) | \"tab\" (CSV only)",
        &["path", "separator"],
        need_outside,
        |s, p| {
            let separator = csv_separator(p)?;
            s.export_frsi(&path(p)?, separator)
        },
    ),
    spec(
        "export.measurements",
        "Save measurement statistics…",
        "Export › Measurements",
        "path: string, format?: \"csv\" | \"json\" (default: by extension, .csv or .json), separator?: \"comma\" (decimal point, default) | \"semicolon\" (decimal comma) | \"tab\" (CSV only)",
        &["path", "format", "separator"],
        need_measurement,
        |s, p| {
            use crate::stats::StatsFormat;
            let separator = csv_separator(p)?;
            let format = match text(p, "format")? {
                Some("csv") => Some(StatsFormat::Csv(separator.unwrap_or_default())),
                Some("json") => Some(StatsFormat::Json),
                Some(f) => return Err(format!("unknown format {f:?} (use csv or json)")),
                None => StatsFormat::by_name(&path(p)?).map(|f| match f {
                    StatsFormat::Csv(_) => StatsFormat::Csv(separator.unwrap_or_default()),
                    json => json,
                }),
            };
            if separator.is_some() && !matches!(format, Some(StatsFormat::Csv(_))) {
                return Err("separator: only for CSV (format \"csv\" or a .csv path)".to_owned());
            }
            s.export_measurements(&path(p)?, format)
        },
    ),
    spec(
        "export.temperatures",
        "Save temperatures…",
        "Export › Temperatures",
        "path: string, format?: \"tiff\" (32-bit float °C) | \"png16\" (16-bit centikelvin) | \"csv\" (text, °C) (default: by extension), separator?: \"comma\" (decimal point, default) | \"semicolon\" (decimal comma) | \"tab\" (CSV only: format csv or a .csv path)",
        &["path", "format", "separator"],
        need_file,
        |s, p| {
            let separator = csv_separator(p)?;
            let csv = |sep: Option<_>| TemperatureFormat::Csv(sep.unwrap_or_default());
            let format = match text(p, "format")? {
                Some("tiff") => Some(TemperatureFormat::Tiff),
                Some("png16") => Some(TemperatureFormat::Png16),
                Some("csv") => Some(csv(separator)),
                Some(f) => return Err(format!("unknown format {f:?} (use tiff, png16 or csv)")),
                // A separator says CSV, for a .csv name (as `planck-cli export --separator`).
                None => {
                    let named_csv = path(p)?.extension().and_then(|e| e.to_str()).is_some_and(|e| e.eq_ignore_ascii_case("csv"));
                    separator.filter(|_| named_csv).map(|s| csv(Some(s)))
                }
            };
            if separator.is_some() && !matches!(format, Some(TemperatureFormat::Csv(_))) {
                return Err("separator: only for CSV (format \"csv\" or a .csv path)".to_owned());
            }
            s.export_temperatures(&path(p)?, format)
        },
    ),
    spec(
        "stitch.run",
        "Stitch panorama…",
        "Export › Panorama",
        "paths: [string] (2 to 64 thermograms shot from one standpoint, best in the order shot), path: string (the panorama, .tif or .tiff), fov?: number (the frames' horizontal field of view in degrees, when their files don't hold it), minOverlap?: number (the overlap frames must share to be joined, 0.02 to 0.9 of the smaller one; default 0.15), refineFov?: bool (refine the field of view from a full circle, starting from fov or the one the files share; default false), distortion?: number (the lenses' radial distortion: the share by which a frame's corner lies farther from its centre than a pinhole camera's would put it, negative for barrel distortion, -0.15 to 0.15; default none), estimateDistortion?: bool (estimate it from the frames' overlaps, starting from distortion; default false)",
        &["paths", "path", "fov", "minOverlap", "refineFov", "distortion", "estimateDistortion"],
        need_no_stitch,
        |s, p| {
            #[allow(clippy::cast_possible_truncation)]
            let opts = planck_thermogram::stitch::Options {
                fov_deg: number(p, "fov")?.map(|v| v as f32),
                min_overlap: number(p, "minOverlap")?.map_or(planck_thermogram::stitch::DEFAULT_MIN_OVERLAP, |v| v as f32),
                refine_fov: flag(p, "refineFov")?.unwrap_or(false),
                distortion: number32(p, "distortion")?,
                estimate_distortion: flag(p, "estimateDistortion")?.unwrap_or(false),
            };
            s.stitch(&paths(p, "paths")?, &path(p)?, opts)
        },
    ),
    spec("stitch.stop", "Stop stitching", "Export › Panorama", "", &[], need_stitch, |s, _| Ok(s.stop_stitch().unwrap_or_default())),
];

fn need_no_stitch(s: &Session) -> Option<&'static str> {
    s.stitching().then_some("A panorama is being stitched")
}

fn need_stitch(s: &Session) -> Option<&'static str> {
    (!s.stitching()).then_some("No panorama is being stitched")
}

/// The `separator` parameter, if given.
fn csv_separator(p: &Map<String, Value>) -> Result<Option<planck_thermogram::plain::CsvSeparator>, String> {
    text(p, "separator")?
        .map(|id| planck_thermogram::plain::CsvSeparator::parse(id).ok_or_else(|| format!("unknown separator {id:?} (use comma, semicolon or tab)")))
        .transpose()
}

/// A palette's id in commands (`hot-metal`).
pub fn palette_id(p: Palette) -> String {
    p.label().to_lowercase().replace(' ', "-")
}

/// A view mode's id in commands.
pub fn mode_id(m: Mode) -> &'static str {
    match m {
        Mode::Thermal => "thermal",
        Mode::Overlay => "overlay",
        Mode::Visible => "visible",
    }
}

/// A unit's id in commands.
pub fn unit_id(u: Unit) -> &'static str {
    match u {
        Unit::Celsius => "c",
        Unit::Fahrenheit => "f",
        Unit::Kelvin => "k",
    }
}
