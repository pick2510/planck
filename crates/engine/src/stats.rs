//! The measurements' statistics as a table: one row per measurement, written as CSV (for a spreadsheet) or JSON
//! (for a program), with the image's name and the parameters they were read under.
//!
//! The numbers are the ones the viewer shows (from [`Measurement::read`]: minimum, maximum, mean, median and the 5th
//! and 95th percentiles in °C, the standard deviation in kelvin and the variance in K²), at full precision: each
//! written as the shortest text that reads back as the same 32-bit float. JSON adds each measurement's histogram
//! ([`DEFAULT_BINS`] bins). With the parameters'
//! uncertainties given, each reading's propagated standard uncertainty (k = 1, kelvin) is written beside it. JSON
//! also has the temperature differences between the measurements, and the formulas, when there are any (CSV keeps
//! one row per measurement, so it hasn't).

use std::path::Path;

use planck_thermogram::histogram::DEFAULT_BINS;
use planck_thermogram::measure::Measurement;
use planck_thermogram::plain::CsvSeparator;
use planck_thermogram::threshold::{Threshold, Verdict};
use serde_json::{Map, Value, json};

use crate::analysis::{self, num, params_json, shape_json};
use crate::{Session, file_name, kind};

/// What a JSON export says it is (`"planck": "measurements"`), and the version of its layout.
pub const JSON_KIND: &str = "measurements";
pub const JSON_VERSION: u64 = 1;

/// The largest existing file looked into before writing a JSON export over it (an export is far smaller: a large
/// one is written without spaces, about the size of the analysis, at most 16 MiB).
const MAX_PEEK: u64 = 64 << 20;

/// How the statistics are written.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StatsFormat {
    /// One row per measurement, separated so, with a header row.
    Csv(CsvSeparator),
    /// One object, its measurements in an array.
    Json,
}

impl StatsFormat {
    /// The format a path's extension names: `.csv` (comma) or `.json`.
    pub fn by_name(path: &Path) -> Option<Self> {
        match path.extension().and_then(|e| e.to_str()).map(str::to_ascii_lowercase).as_deref() {
            Some("csv") => Some(StatsFormat::Csv(CsvSeparator::Comma)),
            Some("json") => Some(StatsFormat::Json),
            _ => None,
        }
    }
}

/// One measurement's row.
struct Row<'a> {
    /// Its place in the list.
    index: usize,
    m: &'a Measurement,
    /// As the camera stored it (one moved or renamed here is one's own), as a saved analysis tells.
    camera: bool,
    reading: Option<planck_thermogram::measure::Reading>,
    /// The minimum's, maximum's and mean's standard uncertainties, kelvin.
    uncertainty: Option<[f64; 3]>,
    /// While a file is compared: its reading on it, through the registration (`None` where it reads no pixel there).
    compared: Option<Option<planck_thermogram::measure::Reading>>,
}

impl Session {
    fn stats_rows(&self) -> Result<Vec<Row<'_>>, String> {
        let doc = self.doc.as_ref().ok_or("no file is open")?;
        if doc.measurements.is_empty() {
            return Err("there are no measurements".to_owned());
        }
        let t = &doc.t;
        let readings = self.readings();
        let compared = self.compared_readings();
        Ok(doc
            .measurements
            .iter()
            .zip(readings.iter())
            .enumerate()
            .map(|(index, (m, (reading, budget)))| Row {
                index,
                m,
                camera: t.measurements.iter().any(|f| f.shape == m.shape && f.display_label() == m.display_label()),
                reading: *reading,
                uncertainty: reading.and(budget.as_ref()).map(|b| [b.min.combined_k, b.max.combined_k, b.mean.combined_k]),
                compared: compared.as_ref().map(|c| c.get(index).copied().flatten()),
            })
            .collect())
    }

    /// The measurements' statistics encoded as `format`: the bytes [`Session::export_measurements`] writes.
    pub fn measurements_bytes(&self, format: StatsFormat) -> Result<Vec<u8>, String> {
        let rows = self.stats_rows()?;
        // The image's propagated, or a measurement's own (its local parameters may allow it where the image's don't).
        let uncertain = self.doc.as_ref().is_some_and(|d| d.propagation.is_some()) || rows.iter().any(|r| r.uncertainty.is_some());
        Ok(match format {
            StatsFormat::Csv(sep) => csv(&rows, sep, uncertain, &self.alarms(), &self.sizes()).into_bytes(),
            StatsFormat::Json => {
                let v = self.stats_json(&rows, uncertain)?;
                // Without spaces when large (traced regions' corners each take a line of their own otherwise, six
                // times the room), so an export stays about as small as the analysis and can be written over again.
                let mut out = serde_json::to_vec_pretty(&v).map_err(|e| e.to_string())?;
                if out.len() as u64 >= crate::analysis::MAX_LEN {
                    out = serde_json::to_vec(&v).map_err(|e| e.to_string())?;
                }
                out.push(b'\n');
                out
            }
        })
    }

    fn stats_json(&self, rows: &[Row<'_>], uncertain: bool) -> Result<Value, String> {
        let doc = self.doc.as_ref().ok_or("no file is open")?;
        let t = &doc.t;
        let sizes = self.sizes();
        let sized = sizes.iter().any(Result::is_ok);
        let provenances = self.provenances();
        // As short as the 32-bit float it rounds to: an uncertainty needs no more digits than a temperature.
        #[allow(clippy::cast_possible_truncation)]
        let k = |v: f64| num(v as f32);
        let measurements: Vec<Value> = rows
            .iter()
            .map(|r| {
                let mut o = Map::new();
                o.insert("name".to_owned(), Value::String(r.m.display_label()));
                o.insert("kind".to_owned(), Value::String(kind(&r.m.shape).to_owned()));
                o.insert("camera".to_owned(), Value::Bool(r.camera));
                o.insert("shape".to_owned(), shape_json(&r.m.shape));
                o.insert("pixels".to_owned(), json!(r.reading.map_or(0, |r| r.pixels)));
                o.insert("min".to_owned(), r.reading.map_or(Value::Null, |r| num(r.min)));
                o.insert("max".to_owned(), r.reading.map_or(Value::Null, |r| num(r.max)));
                o.insert("mean".to_owned(), r.reading.map_or(Value::Null, |r| num(r.mean)));
                o.insert("median".to_owned(), r.reading.map_or(Value::Null, |r| num(r.median)));
                o.insert("p5".to_owned(), r.reading.map_or(Value::Null, |r| num(r.p5)));
                o.insert("p95".to_owned(), r.reading.map_or(Value::Null, |r| num(r.p95)));
                o.insert("stdDev".to_owned(), r.reading.map_or(Value::Null, |r| num(r.std_dev)));
                o.insert("variance".to_owned(), r.reading.map_or(Value::Null, |r| num(r.variance)));
                // How the temperatures read are spread: counts in equal bins from the lowest to the highest.
                let histogram = self.read_by(r.m).and_then(|t| r.m.histogram(&t, DEFAULT_BINS));
                o.insert("histogram".to_owned(), histogram.map_or(Value::Null, |h| json!({ "lo": num(h.lo), "hi": num(h.hi), "counts": h.counts })));
                // Its own parameters, which it was read with instead of the image's (only when it has any).
                if let Some(p) = &r.m.parameters {
                    o.insert("parameters".to_owned(), Value::Object(crate::analysis::region_params_json(p)));
                }
                if sized {
                    o.insert("size".to_owned(), sizes.get(r.index).map_or(Value::Null, crate::size::size_json));
                }
                // The parameters it was read with, each with where it comes from (not for finished temperatures).
                if let Some(p) = provenances.get(r.index).and_then(Option::as_ref) {
                    let mut w = Map::new();
                    w.insert("parameters".to_owned(), serde_json::to_value(&p.parameters).unwrap_or(Value::Null));
                    if !p.partly_local.is_empty() {
                        w.insert("partlyLocal".to_owned(), json!(p.partly_local));
                    }
                    if !p.partly_masked.is_empty() {
                        w.insert("partlyMasked".to_owned(), json!(p.partly_masked));
                    }
                    if p.partly_emissivity_image {
                        w.insert("partlyEmissivityImage".to_owned(), json!(true));
                    }
                    o.insert("readWith".to_owned(), Value::Object(w));
                }
                // While a file is compared: read on it, and the change (it less this file, kelvin).
                if let Some(c) = r.compared {
                    let v = c.map_or(Value::Null, |c| {
                        let mut v = Map::new();
                        v.insert("pixels".to_owned(), json!(c.pixels));
                        for (k, x) in [("min", c.min), ("max", c.max), ("mean", c.mean), ("median", c.median), ("p5", c.p5), ("p95", c.p95)] {
                            v.insert(k.to_owned(), num(x));
                        }
                        v.insert("stdDev".to_owned(), num(c.std_dev));
                        let change = r.reading.map_or(Value::Null, |b| Value::Object(crate::pair::change(&b, &c)));
                        v.insert("change".to_owned(), change);
                        Value::Object(v)
                    });
                    o.insert("compared".to_owned(), v);
                }
                if uncertain {
                    o.insert(
                        "uncertainty".to_owned(),
                        r.uncertainty.map_or(Value::Null, |[min, max, mean]| json!({ "min": k(min), "max": k(max), "mean": k(mean) })),
                    );
                }
                Value::Object(o)
            })
            .collect();
        let mut o = Map::new();
        o.insert("planck".to_owned(), Value::String(JSON_KIND.to_owned()));
        o.insert("version".to_owned(), json!(JSON_VERSION));
        o.insert("savedBy".to_owned(), Value::String(format!("planck {}", env!("CARGO_PKG_VERSION"))));
        o.insert("file".to_owned(), json!({ "name": file_name(&doc.path), "width": t.width(), "height": t.height() }));
        o.insert(
            "unit".to_owned(),
            json!({ "temperature": "celsius", "stdDev": "kelvin", "variance": "kelvin squared", "uncertainty": "kelvin, standard (k = 1)" }),
        );
        o.insert(
            "parameters".to_owned(),
            t.metadata.radiometry.filter(|_| t.is_radiometric()).map_or(Value::Null, |r| Value::Object(params_json(&r))),
        );
        o.insert("measurements".to_owned(), Value::Array(measurements));
        // The file compared, which each measurement was also read on, and how it lay over this one.
        if let Some(c) = self.compared().and_then(Session::doc) {
            o.insert(
                "compared".to_owned(),
                json!({ "file": file_name(&c.path), "registration": self.registration().map_or(Value::Null, |r| json!(r.transform)) }),
            );
            if let Some(Value::Object(unit)) = o.get_mut("unit") {
                unit.insert("change".to_owned(), Value::String("kelvin".to_owned()));
            }
        }
        // The scale the sizes were worked out with (a measurement with its own distance has its own), when any has one.
        if sized {
            o.insert("size".to_owned(), self.scale().map_or(Value::Null, |s| crate::size::scale_json(&s, &doc.size)));
            if let Some(Value::Object(unit)) = o.get_mut("unit") {
                unit.insert("size".to_owned(), Value::String("metres (area: square metres; field of view: degrees)".to_owned()));
            }
        }
        // The differences between them, when there are any: each side by its measurement's name and statistic, and
        // the value in kelvin (null where a side has no temperature).
        let differences = self.differences();
        if !differences.is_empty() {
            let side = |t: planck_thermogram::difference::Term| doc.measurements.get(t.index).map(Measurement::display_label);
            let items = differences
                .iter()
                .map(|(d, v)| json!({ "a": side(d.a), "ofA": d.a.stat.id(), "b": side(d.b), "ofB": d.b.stat.id(), "difference": v.map_or(Value::Null, num) }))
                .collect();
            o.insert("differences".to_owned(), Value::Array(items));
            if let Some(Value::Object(unit)) = o.get_mut("unit") {
                unit.insert("difference".to_owned(), Value::String("kelvin".to_owned()));
            }
        }
        // The formulas, when there are any: each name, its text with the current names, and its value (null where it
        // has none), worked out with temperatures in the unit shown.
        let formulas = self.formulas();
        if !formulas.is_empty() {
            let items =
                formulas.iter().map(|f| json!({ "name": f.name, "formula": f.text, "value": f.value.map_or(Value::Null, Value::from) })).collect();
            o.insert("formulas".to_owned(), Value::Array(items));
            if let Some(Value::Object(unit)) = o.get_mut("unit") {
                unit.insert("formula".to_owned(), Value::String(unit_name(self.view.unit).to_owned()));
            }
        }
        // The alarms, when there are any: each threshold as saved, and its verdict on every measurement (null where
        // it does not check that one).
        let alarms = self.alarms();
        if !alarms.is_empty() {
            o.insert("thresholds".to_owned(), crate::thresholds::export_json(&alarms));
            if let Some(Value::Object(unit)) = o.get_mut("unit") {
                unit.insert("threshold".to_owned(), Value::String("celsius".to_owned()));
            }
        }
        Ok(Value::Object(o))
    }

    /// Writes the measurements' statistics to `path`, as `format` or by its extension (`.csv`, `.json`).
    pub fn export_measurements(&self, path: &Path, format: Option<StatsFormat>) -> Result<String, String> {
        let format = format.or_else(|| StatsFormat::by_name(path)).ok_or("measurements are exported as .csv or .json")?;
        if format == StatsFormat::Json {
            self.refuse_for_json(path)?;
        } else {
            self.refuse_input(path)?;
        }
        let bytes = self.measurements_bytes(format)?;
        std::fs::write(path, bytes).map_err(|e| format!("{}: {e}", path.display()))?;
        Ok(format!("Saved {}", path.display()))
    }

    /// [`Session::refuse_input`] for a JSON export, which may be named `.json`: still never the open thermogram or
    /// its saved analysis, nor any `….planck.json`; an existing `.json` file only if it is such an export already
    /// (another JSON file may be a saved analysis under another name, or anything else).
    pub fn refuse_for_json(&self, path: &Path) -> Result<(), String> {
        let names = crate::destination_names(path);
        let lower = |p: &std::path::PathBuf| p.file_name().map(|n| n.to_string_lossy().to_ascii_lowercase());
        if names.iter().filter_map(lower).any(|n| n.ends_with(analysis::SUFFIX)) {
            return Err("refusing to write over a saved analysis (….planck.json); choose another name".to_owned());
        }
        // A thermogram's name, given or through a link (another thermogram; one not there yet would be made, holding
        // JSON).
        let thermogram = |n: &String| n.rsplit_once('.').is_some_and(|(_, e)| planck_thermogram::EXTENSIONS.contains(&e));
        if names.iter().filter_map(lower).any(|n| thermogram(&n)) {
            return Err("refusing to write a JSON export under a thermogram's name; choose another name".to_owned());
        }
        if !names.iter().filter_map(lower).any(|n| n.ends_with(".json")) {
            return self.refuse_input(path);
        }
        if let Some(doc) = self.doc.as_ref() {
            if planck_thermogram::same_file(path, &doc.path) {
                return Err("refusing to overwrite the open thermogram; choose another name".to_owned());
            }
            if planck_thermogram::same_file(path, &analysis::sidecar_path(&doc.path)) {
                return Err("refusing to write over a .json file (a saved analysis); choose another name".to_owned());
            }
        }
        let not_export = || "refusing to write over a .json file that is not a planck measurements export; choose another name".to_owned();
        match crate::peek(path, MAX_PEEK) {
            crate::Peek::Missing => Ok(()),
            crate::Peek::Bytes(b) if is_export(&b) => Ok(()),
            crate::Peek::Unreadable(e) => Err(e),
            crate::Peek::NotFile => Err(format!("{} is not a file", path.display())),
            crate::Peek::TooLarge | crate::Peek::Bytes(_) => Err(not_export()),
        }
    }
}

/// The bytes are a JSON measurements export: `"planck": "measurements"`, a version, and its measurements.
/// Read without building what it holds (as [`crate::marker`]).
fn is_export(bytes: &[u8]) -> bool {
    use serde::de::IgnoredAny;
    #[derive(serde::Deserialize)]
    #[allow(dead_code)] // `version` and `measurements` are only required to be there, of their kind
    struct Export {
        planck: String,
        version: u64,
        measurements: Vec<IgnoredAny>,
    }
    // An object (serde would take an array, `["measurements", 1, []]`, for the struct too).
    bytes.iter().find(|b| !b.is_ascii_whitespace()) == Some(&b'{') && serde_json::from_slice::<Export>(bytes).is_ok_and(|e| e.planck == JSON_KIND)
}

/// The table as CSV: a header row, then one row per measurement. Temperatures in °C and uncertainties in kelvin, each
/// as the shortest text that reads back as the same float (a decimal comma with `;`); empty where there is none.
fn csv(
    rows: &[Row<'_>],
    sep: CsvSeparator,
    uncertain: bool,
    alarms: &[(Threshold, Vec<Option<Verdict>>)],
    sizes: &[Result<crate::size::MeasuredSize, String>],
) -> String {
    let s = match sep {
        CsvSeparator::Comma => ',',
        CsvSeparator::Semicolon => ';',
        CsvSeparator::Tab => '\t',
    };
    let decimal = |v: String| if sep == CsvSeparator::Semicolon { v.replace('.', ",") } else { v };
    let f32_cell = |v: Option<f32>| v.filter(|v| v.is_finite()).map(|v| decimal(format!("{v}"))).unwrap_or_default();
    #[allow(clippy::cast_possible_truncation)]
    let f64_cell = |v: Option<f64>| f32_cell(v.map(|v| v as f32));
    let mut header = vec![
        "name",
        "kind",
        "camera",
        "pixels",
        "min_celsius",
        "max_celsius",
        "mean_celsius",
        "median_celsius",
        "p5_celsius",
        "p95_celsius",
        "std_dev_k",
        "variance_k2",
    ];
    if uncertain {
        header.extend(["u_min_k", "u_max_k", "u_mean_k"]);
    }
    // A measurement's own parameters, when any has some: empty where it follows the image's.
    let own = rows.iter().any(|r| r.m.parameters.is_some());
    if own {
        header.extend(["local_emissivity", "local_reflected_celsius", "local_distance_m"]);
    }
    if !alarms.is_empty() {
        header.push("alarms");
    }
    // The physical size, when any measurement has one: the pixel's width on the object, and a line's length or a
    // region's area; empty where it has none (or the measurement no such size).
    let sized = sizes.iter().any(Result::is_ok);
    if sized {
        header.extend(["pixel_m", "length_m", "area_m2"]);
    }
    // While a file is compared: each read on it, and the change (it less this file, kelvin).
    let compared = rows.iter().any(|r| r.compared.is_some());
    if compared {
        header.extend([
            "compared_pixels",
            "compared_min_celsius",
            "compared_max_celsius",
            "compared_mean_celsius",
            "compared_median_celsius",
            "change_min_k",
            "change_max_k",
            "change_mean_k",
            "change_median_k",
        ]);
    }
    let f64_exact = |v: Option<f64>| v.map(|v| decimal(format!("{v}"))).unwrap_or_default();
    let mut out = header.join(&s.to_string());
    out.push_str("\r\n");
    for r in rows {
        let mut cells = vec![
            text_cell(&r.m.display_label(), s),
            kind(&r.m.shape).to_owned(),
            r.camera.to_string(),
            r.reading.map_or(0, |r| r.pixels).to_string(),
            f32_cell(r.reading.map(|r| r.min)),
            f32_cell(r.reading.map(|r| r.max)),
            f32_cell(r.reading.map(|r| r.mean)),
            f32_cell(r.reading.map(|r| r.median)),
            f32_cell(r.reading.map(|r| r.p5)),
            f32_cell(r.reading.map(|r| r.p95)),
            f32_cell(r.reading.map(|r| r.std_dev)),
            f32_cell(r.reading.map(|r| r.variance)),
        ];
        if uncertain {
            let [min, max, mean] = r.uncertainty.map_or([None; 3], |u| u.map(Some));
            cells.extend([min, max, mean].map(f64_cell));
        }
        if own {
            let p = r.m.parameters.unwrap_or_default();
            cells.extend([p.emissivity, p.reflected_c, p.distance_m].map(f64_exact));
        }
        if !alarms.is_empty() {
            cells.push(text_cell(&alarm_cell(alarms, r.index), s));
        }
        if sized {
            let m = sizes.get(r.index).and_then(|m| m.as_ref().ok());
            let of = |want: &str| m.filter(|m| m.size.id() == want).map(|m| m.metres);
            cells.extend([m.map(|m| m.scale.pixel_m), of("length"), of("area")].map(f64_exact));
        }
        if compared {
            let c = r.compared.flatten();
            cells.push(c.map_or(0, |c| c.pixels).to_string());
            cells.extend([c.map(|c| c.min), c.map(|c| c.max), c.map(|c| c.mean), c.map(|c| c.median)].map(f32_cell));
            let d = |f: fn(&planck_thermogram::measure::Reading) -> f32| r.reading.zip(c).map(|(b, a)| f(&a) - f(&b));
            cells.extend([d(|x| x.min), d(|x| x.max), d(|x| x.mean), d(|x| x.median)].map(f32_cell));
        }
        out.push_str(&cells.join(&s.to_string()));
        out.push_str("\r\n");
    }
    out
}

/// Measurement `i`'s alarms as a CSV cell: the names of the thresholds it crosses, then those undecided marked `?`,
/// joined with `; `.
fn alarm_cell(alarms: &[(Threshold, Vec<Option<Verdict>>)], i: usize) -> String {
    let with = |want: Verdict, mark: &'static str| {
        alarms.iter().filter(move |(_, v)| v.get(i).copied().flatten() == Some(want)).map(move |(t, _)| format!("{mark}{}", t.name))
    };
    with(Verdict::Crossed, "").chain(with(Verdict::Undecided, "?")).collect::<Vec<_>>().join("; ")
}

/// A name as a CSV cell: one starting like a formula (a file's name can be anything) gets an apostrophe first, so a
/// spreadsheet takes it as text; one holding the separator, a quote or a line break is quoted, its quotes doubled.
fn text_cell(name: &str, sep: char) -> String {
    let name = if name.starts_with(['=', '+', '-', '@', '\t', '\r']) { format!("'{name}") } else { name.to_owned() };
    if name.contains([sep, '"', '\n', '\r']) { format!("\"{}\"", name.replace('"', "\"\"")) } else { name }
}

/// How the export names the unit formulas take temperatures in.
pub fn unit_name(unit: planck_thermogram::units::Unit) -> &'static str {
    match unit {
        planck_thermogram::units::Unit::Celsius => "celsius",
        planck_thermogram::units::Unit::Fahrenheit => "fahrenheit",
        planck_thermogram::units::Unit::Kelvin => "kelvin",
    }
}
