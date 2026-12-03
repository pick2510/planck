//! `planck-cli`: thermograms from the command line.
//!
//! Exit status: 0 success, 1 failure, 2 usage error. Results go to stdout, `error: …` to stderr, and
//! `--json` prints JSON alone on stdout.

#![deny(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::unimplemented, clippy::todo, clippy::unreachable)]

use std::path::{Path, PathBuf};
use std::process::ExitCode;

use clap::{Args, Parser, Subcommand};
use std::sync::atomic::AtomicBool;

use planck_thermogram::align::{self, Geometry};
use planck_thermogram::compose::{self, Mode};
use planck_thermogram::measure::{self, Measurement};
use planck_thermogram::{Palette, Shape, Thermogram, Unit, palette, plain};
use serde::Serialize;

#[derive(Parser)]
#[command(version, about = "Inspect, read, render and export thermograms")]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Format, size, temperature statistics and camera metadata.
    Inspect {
        file: PathBuf,
        #[command(flatten)]
        params: Params,
        /// Also measure a spot at X,Y (thermal pixels from the top left; repeatable), named NAME if given. Named
        /// measurements get their names before unnamed ones are numbered.
        #[arg(long = "spot", value_name = "[NAME=]X,Y", value_parser = parse_spot, allow_hyphen_values = true)]
        spots: Vec<(Option<String>, Shape)>,
        /// Also measure the box X,Y,W,H: top-left corner, width and height in thermal pixels (repeatable), named
        /// NAME if given.
        #[arg(long = "box", value_name = "[NAME=]X,Y,W,H", value_parser = parse_box, allow_hyphen_values = true)]
        boxes: Vec<(Option<String>, Shape)>,
        /// Rename the measurement shown as OLD (ignoring case; OLD can't hold "=") to NEW. Applies after --spot and
        /// --box, so it can rename the file's measurements or added ones; repeatable, in the order given.
        #[arg(long = "rename", value_name = "OLD=NEW", value_parser = parse_rename, allow_hyphen_values = true)]
        renames: Vec<(String, String)>,
        #[arg(long)]
        json: bool,
    },
    /// Temperature at one pixel (x from the left, y from the top, starting at 0).
    At {
        file: PathBuf,
        x: usize,
        y: usize,
        #[command(flatten)]
        params: Params,
        /// Unit for the output: c, f or k.
        #[arg(long, default_value = "c", value_parser = parse_unit)]
        unit: Unit,
        #[arg(long)]
        json: bool,
    },
    /// Render what the viewer shows to PNG or JPEG (chosen by the output extension).
    Render {
        file: PathBuf,
        /// Output image: .png, .jpg or .jpeg.
        #[arg(short, long, value_parser = parse_render_output)]
        output: PathBuf,
        /// Palette name: camera (the file's own, default), hot-metal, turbo, inferno, white-hot, …
        #[arg(long, default_value = "camera", value_parser = parse_palette)]
        palette: Palette,
        /// What to show: thermal, overlay (photo with the thermal inset) or visible.
        #[arg(long, default_value = "thermal", value_parser = parse_mode)]
        mode: Mode,
        /// Strength of the photo's edges blended onto the thermal image, 0–100 %.
        #[arg(long, default_value_t = 0.0, value_parser = parse_percent_f32)]
        edges: f32,
        /// Interpolate temperatures between thermal pixels where they are shown enlarged (overlay, edges);
        /// default: each thermal pixel is a block.
        #[arg(long)]
        smooth: bool,
        #[command(flatten)]
        alignment: Alignment,
        /// Coldest temperature of the palette in °C (default: image minimum).
        #[arg(long, allow_negative_numbers = true, value_parser = parse_finite_f32)]
        min: Option<f32>,
        /// Hottest temperature of the palette in °C (default: image maximum).
        #[arg(long, allow_negative_numbers = true, value_parser = parse_finite_f32)]
        max: Option<f32>,
        #[command(flatten)]
        params: Params,
    },
    /// Where the thermal image lies on the photo: the stored alignment and the automatic parallax fit.
    Align {
        file: PathBuf,
        #[arg(long)]
        json: bool,
    },
    /// Write the temperatures: .tif/.tiff as 32-bit float °C, .png as 16-bit centikelvin.
    Export {
        file: PathBuf,
        /// Output file: .tif, .tiff or .png.
        #[arg(short, long, value_parser = parse_export_output)]
        output: PathBuf,
        #[command(flatten)]
        params: Params,
    },
}

/// Photo alignment for overlay and edges.
#[derive(Args, Default)]
struct Alignment {
    /// Use the camera's stored alignment as is (no automatic parallax correction).
    #[arg(long)]
    stored_alignment: bool,
    /// Extra shift of the photo alignment in photo pixels, as X,Y (e.g. 4,-2).
    #[arg(long, value_parser = parse_shift, allow_hyphen_values = true)]
    shift: Option<(f32, f32)>,
}

fn parse_shift(s: &str) -> Result<(f32, f32), String> {
    let (x, y) = s.split_once(',').ok_or("use X,Y")?;
    let n = |v: &str| v.trim().parse::<f32>().ok().filter(|v| v.is_finite()).ok_or(format!("{v:?} is not a number"));
    Ok((n(x)?, n(y)?))
}

/// `NAME=` in front of a shape's numbers, if there (numbers never hold `=`, so a name may), checked on its own.
fn named(s: &str) -> Result<(Option<String>, &str), String> {
    match s.rsplit_once('=') {
        Some((name, numbers)) => Ok((Some(measure::check_name(name)?), numbers)),
        None => Ok((None, s)),
    }
}

fn parse_spot(s: &str) -> Result<(Option<String>, Shape), String> {
    let (name, numbers) = named(s)?;
    match measure::parse_shape(numbers)? {
        spot @ Shape::Spot { .. } => Ok((name, spot)),
        _ => Err("use [NAME=]X,Y".to_owned()),
    }
}

fn parse_box(s: &str) -> Result<(Option<String>, Shape), String> {
    let (name, numbers) = named(s)?;
    match measure::parse_shape(numbers)? {
        area @ Shape::Area { .. } => Ok((name, area)),
        _ => Err("use [NAME=]X,Y,W,H".to_owned()),
    }
}

/// `OLD=NEW`, split at the first `=`: OLD can't hold one, NEW can.
fn parse_rename(s: &str) -> Result<(String, String), String> {
    let (old, new) = s.split_once('=').ok_or("use OLD=NEW")?;
    let old = old.trim();
    if old.is_empty() {
        return Err("use OLD=NEW, with the name to change before the =".to_owned());
    }
    Ok((old.to_owned(), measure::check_name(new)?))
}

fn parse_mode(s: &str) -> Result<Mode, String> {
    Mode::parse(s).ok_or_else(|| format!("unknown mode {s:?} (use thermal, overlay or visible)"))
}

/// Alignment used for a render: stored, improved by the fit when clearly better, plus a manual shift.
fn geometry(t: &Thermogram, a: &Alignment) -> Option<Geometry> {
    let stored = Geometry::stored(t)?;
    let mut g = stored;
    if !a.stored_alignment
        && let Ok(fit) = align::fit(t, stored, &AtomicBool::new(false))
        && fit.is_improvement()
    {
        g = fit.geometry;
    }
    let (dx, dy) = a.shift.unwrap_or((0.0, 0.0));
    Some(g.shifted(dx, dy))
}

/// Measurement parameters that replace the file's values (radiometric files only).
#[derive(Args, Default)]
struct Params {
    /// Object emissivity, 0.01 to 1.
    #[arg(long, value_parser = parse_emissivity)]
    emissivity: Option<f64>,
    /// Object distance in metres.
    #[arg(long, value_parser = parse_distance)]
    distance: Option<f64>,
    /// Reflected apparent temperature in °C.
    #[arg(long, allow_negative_numbers = true, value_parser = parse_temperature)]
    reflected: Option<f64>,
    /// Air temperature in °C.
    #[arg(long, allow_negative_numbers = true, value_parser = parse_temperature)]
    air: Option<f64>,
    /// Relative humidity in percent.
    #[arg(long, value_parser = parse_percent)]
    humidity: Option<f64>,
}

impl Params {
    fn is_empty(&self) -> bool {
        self.emissivity.is_none() && self.distance.is_none() && self.reflected.is_none() && self.air.is_none() && self.humidity.is_none()
    }

    fn apply(&self, t: &mut Thermogram) -> Result<(), String> {
        if self.is_empty() {
            return Ok(());
        }
        let Some(mut r) = t.metadata.radiometry.filter(|_| t.is_radiometric()) else {
            return Err("measurement parameters need a radiometric file (this one holds temperatures already)".to_owned());
        };
        if !r.models_atmosphere() && (self.distance.is_some() || self.air.is_some() || self.humidity.is_some()) {
            return Err("this file has no atmosphere model: --distance, --air and --humidity would change nothing".to_owned());
        }
        // Values were range-checked when the arguments were parsed.
        if let Some(e) = self.emissivity {
            r.emissivity = e;
        }
        if let Some(d) = self.distance {
            r.distance_m = d;
        }
        if let Some(v) = self.reflected {
            r.reflected_c = v;
        }
        if let Some(v) = self.air {
            r.atmosphere_c = v;
        }
        if let Some(h) = self.humidity {
            r.humidity = h / 100.0;
        }
        if let Some(p) = r.problem() {
            return Err(format!("no temperatures: {p}"));
        }
        t.set_radiometry(r);
        Ok(())
    }
}

fn parse_finite(s: &str) -> Result<f64, String> {
    s.trim().parse::<f64>().ok().filter(|v| v.is_finite()).ok_or_else(|| format!("{s:?} is not a number"))
}

#[allow(clippy::cast_possible_truncation)] // temperatures fit f32
fn parse_finite_f32(s: &str) -> Result<f32, String> {
    parse_finite(s).map(|v| v as f32).and_then(|v| if v.is_finite() { Ok(v) } else { Err(format!("{s:?} is out of range")) })
}

fn parse_emissivity(s: &str) -> Result<f64, String> {
    parse_finite(s).and_then(|e| if (0.01..=1.0).contains(&e) { Ok(e) } else { Err(format!("emissivity {e} is outside 0.01..1")) })
}

fn parse_temperature(s: &str) -> Result<f64, String> {
    parse_finite(s).and_then(|c| if c > -273.15 { Ok(c) } else { Err(format!("{c} °C is not above absolute zero")) })
}

fn parse_distance(s: &str) -> Result<f64, String> {
    parse_finite(s).and_then(|d| if d >= 0.0 { Ok(d) } else { Err(format!("distance {d} is negative")) })
}

fn parse_percent(s: &str) -> Result<f64, String> {
    parse_finite(s).and_then(|p| if (0.0..=100.0).contains(&p) { Ok(p) } else { Err(format!("{p} is outside 0..100 %")) })
}

#[allow(clippy::cast_possible_truncation)] // 0..=100
fn parse_percent_f32(s: &str) -> Result<f32, String> {
    parse_percent(s).map(|p| p as f32)
}

fn parse_render_output(s: &str) -> Result<PathBuf, String> {
    let p = PathBuf::from(s);
    palette::RenderFormat::from_path(&p).map(|_| p).map_err(|e| e.to_string())
}

fn parse_export_output(s: &str) -> Result<PathBuf, String> {
    let p = PathBuf::from(s);
    match p.extension().and_then(|e| e.to_str()).map(str::to_ascii_lowercase).as_deref() {
        Some("tif" | "tiff" | "png") => Ok(p),
        _ => Err("temperatures are exported as .tif, .tiff or .png".to_owned()),
    }
}

fn parse_unit(s: &str) -> Result<Unit, String> {
    Unit::parse(s).ok_or_else(|| format!("unknown unit {s:?} (use c, f or k)"))
}

fn parse_palette(s: &str) -> Result<Palette, String> {
    Palette::parse(s).ok_or_else(|| {
        let names: Vec<String> = Palette::ALL.iter().map(|p| p.label().to_lowercase().replace(' ', "-")).collect();
        format!("unknown palette {s:?} (one of: {})", names.join(", "))
    })
}

fn main() -> ExitCode {
    let cli = Cli::parse();
    if let Command::Render { min: Some(lo), max: Some(hi), .. } = &cli.command
        && lo.partial_cmp(hi) != Some(std::cmp::Ordering::Less)
    {
        eprintln!("error: --min {lo} must be below --max {hi}");
        return ExitCode::from(2);
    }
    if let Command::Render { file, output, .. } | Command::Export { file, output, .. } = &cli.command
        && planck_thermogram::same_file(file, output)
    {
        eprintln!("error: refusing to overwrite the input file");
        return ExitCode::from(1);
    }
    match run(cli.command) {
        Ok(out) => {
            if !out.is_empty() {
                println!("{out}");
            }
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("error: {e}");
            ExitCode::from(1)
        }
    }
}

fn load(path: &Path, params: &Params) -> Result<Thermogram, String> {
    let mut t = Thermogram::open(path).map_err(|e| e.to_string())?;
    params.apply(&mut t)?;
    Ok(t)
}

fn json<T: Serialize>(v: &T) -> Result<String, String> {
    serde_json::to_string_pretty(v).map_err(|e| e.to_string())
}

#[derive(Serialize)]
struct Inspect<'a> {
    format: planck_thermogram::SourceFormat,
    width: usize,
    height: usize,
    radiometric: bool,
    stats_celsius: Option<planck_thermogram::Stats>,
    visible_photo: Option<(u32, u32)>,
    metadata: &'a planck_thermogram::Metadata,
    measurements: Vec<MeasurementReport>,
}

#[derive(Serialize)]
struct MeasurementReport {
    label: String,
    shape: planck_thermogram::Shape,
    celsius: Option<planck_thermogram::measure::Reading>,
}

fn run(command: Command) -> Result<String, String> {
    match command {
        Command::Inspect { file, params, spots, boxes, renames, json: as_json } => {
            let mut t = load(&file, &params)?;
            // Added after the file's own, named as given or like the viewer names them.
            let added: Vec<(Option<String>, Shape)> = spots.into_iter().chain(boxes).collect();
            for &(_, shape) in &added {
                let (w, h) = (t.width() as f32, t.height() as f32);
                let inside = match shape {
                    Shape::Spot { x, y } => (0.0..w).contains(&x) && (0.0..h).contains(&y),
                    // The origin on a pixel too: a tiny width can round `x + bw` back to `w`.
                    Shape::Area { x, y, w: bw, h: bh } => (0.0..w).contains(&x) && (0.0..h).contains(&y) && x + bw <= w && y + bh <= h,
                    _ => true,
                };
                if !inside {
                    let what = match shape {
                        Shape::Spot { x, y } => format!("spot {x},{y}"),
                        Shape::Area { x, y, w, h } => format!("box {x},{y},{w},{h}"),
                        _ => "measurement".to_owned(),
                    };
                    return Err(format!("{what} is not inside the {}×{} image", t.width(), t.height()));
                }
                // A box reads the pixels from floor(x) to floor(x + w): one inside a single pixel reads none.
                if let Shape::Area { x, y, w: bw, h: bh } = shape
                    && ((x + bw).floor() <= x.floor() || (y + bh).floor() <= y.floor())
                {
                    return Err(format!("box {x},{y},{bw},{bh} covers no whole pixel"));
                }
            }
            // Given names first, checked against the file's and each other; then numbers for the rest (so an
            // unnamed spot can't take the "Sp1" a later --box Sp1=… asks for).
            let mut named: Vec<Measurement> = t.measurements.clone();
            for (name, shape) in &added {
                if let Some(name) = name {
                    named.push(Measurement { label: String::new(), shape: *shape });
                    let i = named.len().saturating_sub(1);
                    let label = measure::rename(&named, i, name).map_err(|e| format!("can't name a measurement {name:?}: {e}"))?;
                    if let Some(m) = named.last_mut() {
                        m.label = label;
                    }
                }
            }
            let mut given = named.split_off(t.measurements.len()).into_iter();
            let mut all = named;
            all.extend(given.clone());
            for (name, shape) in added {
                let m = match name {
                    Some(_) => given.next(),
                    None => {
                        let m = Measurement { label: measure::next_label(&all, shape.prefix()), shape };
                        all.push(m.clone());
                        Some(m)
                    }
                };
                t.measurements.extend(m);
            }
            // Then renames, of the file's measurements or added ones, in the order given.
            for (old, new) in renames {
                let i = t
                    .measurements
                    .iter()
                    // As shown, so a bare number finds it too ("1" → Sp1), as NEW is read.
                    .position(|m| {
                        let as_shown = Measurement { label: old.clone(), shape: m.shape }.display_label();
                        m.display_label().to_lowercase() == as_shown.to_lowercase()
                    })
                    .ok_or_else(|| format!("no measurement {old:?}"))?;
                let label = measure::rename(&t.measurements, i, &new).map_err(|e| format!("can't rename {old:?}: {e}"))?;
                if let Some(m) = t.measurements.get_mut(i) {
                    m.label = label;
                }
            }
            let report = Inspect {
                format: t.format,
                width: t.width(),
                height: t.height(),
                radiometric: t.is_radiometric(),
                stats_celsius: t.stats(),
                visible_photo: t.visible.as_ref().map(|p| (p.width(), p.height())),
                metadata: &t.metadata,
                measurements: t
                    .measurements
                    .iter()
                    .map(|m| MeasurementReport { label: m.display_label(), shape: m.shape, celsius: m.read(&t) })
                    .collect(),
            };
            if as_json { json(&report) } else { Ok(inspect_text(&t)) }
        }
        Command::At { file, x, y, params, unit, json: as_json } => {
            let t = load(&file, &params)?;
            if x >= t.width() || y >= t.height() {
                return Err(format!("pixel ({x}, {y}) is outside the {}×{} image", t.width(), t.height()));
            }
            let c = t.at(x, y).ok_or_else(|| format!("no temperature at ({x}, {y})"))?;
            if as_json {
                #[derive(Serialize)]
                struct At {
                    x: usize,
                    y: usize,
                    celsius: f32,
                    value: f32,
                    unit: Unit,
                    raw: Option<u16>,
                }
                json(&At { x, y, celsius: c, value: unit.from_celsius(c), unit, raw: t.raw_at(x, y) })
            } else {
                Ok(unit.format(Some(c)))
            }
        }
        Command::Render { file, output, palette: pal, mode, edges, smooth, alignment, min, max, params } => {
            let t = load(&file, &params)?;
            let (lo, hi) = match (mode, t.stats()) {
                (Mode::Visible, _) => (0.0, 1.0),
                (_, Some(stats)) => (min.unwrap_or(stats.min), max.unwrap_or(stats.max)),
                (_, None) => return Err("the file has no temperatures to render".to_owned()),
            };
            if !(lo.is_finite() && hi.is_finite() && lo < hi) {
                return Err(format!("range {lo} to {hi} °C is empty"));
            }
            let needs_photo = mode == Mode::Overlay || edges > 0.0;
            let geometry = if needs_photo { geometry(&t, &alignment) } else { None };
            if needs_photo && geometry.is_none() {
                return Err("overlay and edges need a visible photo with alignment data".to_owned());
            }
            let plane = if edges > 0.0 { t.visible.as_deref().map(align::edges) } else { None };
            let lut = pal.lut_for(&t);
            let opts = compose::Options { mode, lut: &lut, lo, hi, edges: edges / 100.0, geometry, edge_plane: plane.as_ref(), interpolate: smooth };
            let c = compose::compose(&t, &opts).map_err(|e| e.to_string())?;
            palette::save_rgba(c.width, c.height, c.rgba, &output).map_err(|e| e.to_string())?;
            Ok(String::new())
        }
        Command::Align { file, json: as_json } => {
            let t = load(&file, &Params::default())?;
            let stored = Geometry::stored(&t).ok_or("the file has no visible photo with alignment data")?;
            let fit = align::fit(&t, stored, &AtomicBool::new(false)).map_err(|e| e.to_string())?;
            #[derive(Serialize)]
            struct Report {
                stored: Geometry,
                fitted: Geometry,
                stored_score: f32,
                fitted_score: f32,
                used: &'static str,
            }
            let used = if fit.is_improvement() { "fitted" } else { "stored" };
            let r = Report { stored, fitted: fit.geometry, stored_score: fit.stored_score, fitted_score: fit.score, used };
            if as_json {
                json(&r)
            } else {
                let g = |g: &Geometry| format!("scale {:.3}, offset ({:.1}, {:.1}) px", g.scale, g.offset_x, g.offset_y);
                Ok(format!(
                    "stored: {} (edge agreement {:.3})\nfitted: {} (edge agreement {:.3})\nused: {used}",
                    g(&stored),
                    fit.stored_score,
                    g(&fit.geometry),
                    fit.score
                ))
            }
        }
        Command::Export { file, output, params } => {
            let t = load(&file, &params)?;
            let ext = output.extension().and_then(|e| e.to_str()).unwrap_or("").to_ascii_lowercase();
            if ext == "png" { plain::write_png16(&t, &output) } else { plain::write_tiff(&t, &output) }.map_err(|e| e.to_string())?;
            Ok(String::new())
        }
    }
}

fn inspect_text(t: &Thermogram) -> String {
    let mut lines = vec![format!("format: {}", t.format.label()), format!("size: {} × {} px", t.width(), t.height())];
    let c = |v: f32| Unit::Celsius.format(Some(v));
    match t.stats() {
        Some(s) => lines.push(format!("temperature: min {}, max {}, mean {}", c(s.min), c(s.max), c(s.mean))),
        None => lines.push("temperature: none".to_owned()),
    }
    if let Some(p) = &t.visible {
        lines.push(format!("visible photo: {} × {} px", p.width(), p.height()));
    }
    let m = &t.metadata;
    let mut field = |k: &str, v: Option<String>| {
        if let Some(v) = v {
            lines.push(format!("{k}: {v}"));
        }
    };
    field("camera", m.camera_model.clone());
    field("serial", m.camera_serial.clone());
    field("lens", m.lens_model.clone());
    field("captured", m.captured.map(|d| d.to_rfc3339()));
    if let Some(r) = m.radiometry {
        field("emissivity", Some(format!("{:.3}", r.emissivity)));
        #[allow(clippy::cast_possible_truncation)] // temperatures fit f32
        let deg = |v: f64| Unit::Celsius.format(Some(v as f32));
        if r.models_atmosphere() {
            field("distance", Some(format!("{:.2} m", r.distance_m)));
        }
        field("reflected temperature", Some(deg(r.reflected_c)));
        if r.models_atmosphere() {
            field("air temperature", Some(deg(r.atmosphere_c)));
            field("relative humidity", Some(format!("{:.0} %", r.humidity * 100.0)));
        }
    }
    if let Some(g) = m.gps {
        lines.push(format!("location: {:.6}, {:.6} ({})", g.latitude, g.longitude, g.map_url()));
    }
    if let Some(p) = &m.camera_palette {
        lines.push(format!("camera palette: {} ({} colours)", p.name.as_deref().unwrap_or("unnamed"), p.colors.len()));
    }
    for meas in &t.measurements {
        let r = meas.read(t);
        let v = match (meas.shape, r) {
            (_, None) => "no temperature".to_owned(),
            (planck_thermogram::Shape::Spot { .. }, Some(r)) => c(r.mean),
            (_, Some(r)) => format!("min {}, max {}, mean {}", c(r.min), c(r.max), c(r.mean)),
        };
        lines.push(format!("measurement {}: {v}", meas.display_label()));
    }
    for n in &m.notes {
        lines.push(format!("note: {n}"));
    }
    lines.join("\n")
}
