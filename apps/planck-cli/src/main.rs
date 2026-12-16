//! `planck-cli`: thermograms from the command line.
//!
//! Exit status: 0 success, 1 failure, 2 usage error. Results go to stdout, `error: …` to stderr, and
//! `--json` prints JSON alone on stdout.

#![deny(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::unimplemented, clippy::todo, clippy::unreachable)]

use planck_thermogram::plain::CsvSeparator;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use clap::{Args, Parser, Subcommand};

use planck_engine::differences::TermChange;
use planck_engine::{ParamsChange, Session};
use planck_thermogram::align::Geometry;
use planck_thermogram::compose::Mode;
use planck_thermogram::difference::Stat;
use planck_thermogram::histogram::{self, Histogram};
use planck_thermogram::measure;
use planck_thermogram::uncertainty::{Budget, ReadingBudget, Uncertainties};
use planck_thermogram::{Palette, Shape, Unit, palette};
use serde::Serialize;

#[derive(Parser)]
#[command(version, about = "Inspect, read, render and export thermograms")]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
#[allow(clippy::large_enum_variant, reason = "parsed once from the command line, never moved in a loop")]
enum Command {
    /// Format, size, temperature statistics and camera metadata.
    Inspect {
        file: PathBuf,
        #[command(flatten)]
        params: Params,
        #[command(flatten)]
        u: UncertaintyArgs,
        /// Also measure a spot at X,Y (thermal pixels from the top left; repeatable), named NAME if given. Named
        /// measurements get their names before unnamed ones are numbered.
        #[arg(long = "spot", value_name = "[NAME=]X,Y", value_parser = parse_spot, allow_hyphen_values = true)]
        spots: Vec<(Option<String>, Shape)>,
        /// Also measure the box X,Y,W,H: top-left corner, width and height in thermal pixels (repeatable), named
        /// NAME if given.
        #[arg(long = "box", value_name = "[NAME=]X,Y,W,H", value_parser = parse_box, allow_hyphen_values = true)]
        boxes: Vec<(Option<String>, Shape)>,
        /// Also measure the line X1,Y1;X2,Y2 (thermal pixels; repeatable), named NAME if given.
        #[arg(long = "line", value_name = "[NAME=]X,Y;X,Y", value_parser = parse_line, allow_hyphen_values = true)]
        lines: Vec<(Option<String>, Shape)>,
        /// Also measure the polyline through three or more points X,Y;X,Y;X,Y;… (repeatable), named NAME if given.
        #[arg(long = "polyline", value_name = "[NAME=]X,Y;X,Y;X,Y…", value_parser = parse_polyline, allow_hyphen_values = true)]
        polylines: Vec<(Option<String>, Shape)>,
        /// Also measure the ellipse inside the box X,Y,W,H (thermal pixels; repeatable), named NAME if given. It
        /// reads the pixels whose centre lies inside it.
        #[arg(long = "ellipse", value_name = "[NAME=]X,Y,W,H", value_parser = parse_ellipse, allow_hyphen_values = true)]
        ellipses: Vec<(Option<String>, Shape)>,
        /// Also measure the polygon with three or more corners X,Y;X,Y;X,Y;… (thermal pixels; repeatable), named NAME
        /// if given. It reads the pixels whose centre lies inside it.
        #[arg(long = "polygon", value_name = "[NAME=]X,Y;X,Y;X,Y…", value_parser = parse_polygon, allow_hyphen_values = true)]
        polygons: Vec<(Option<String>, Shape)>,
        /// Rename the measurement shown as OLD (ignoring case; OLD can't hold "=") to NEW. Applies after --spot,
        /// --box, --line, --polyline, --ellipse and --polygon, so it can rename the file's measurements or added ones; repeatable, in the order given.
        #[arg(long = "rename", value_name = "OLD=NEW", value_parser = parse_rename, allow_hyphen_values = true)]
        renames: Vec<(String, String)>,
        /// Also give the temperature difference "A - B" (spaces around the "-"): each side a measurement's name,
        /// optionally followed by max, min, mean or median (default max), as "Box1 max - Sp1"; after --rename, so
        /// added or renamed measurements can be named; repeatable.
        #[arg(long = "difference", value_name = "\"A [STAT] - B [STAT]\"", value_parser = parse_difference, allow_hyphen_values = true)]
        differences: Vec<String>,
        /// Also work out the formula EXPR, named NAME if given (else F1, F2, …), as "Index=(Sp1 - reflected) /
        /// (Bx1.max - reflected)": measurements' statistics, the parameters, functions and the formulas before it
        /// (docs/measurements.md, Formulas); after --rename and --difference; repeatable.
        #[arg(long = "formula", value_name = "[NAME=]EXPR", allow_hyphen_values = true)]
        formulas: Vec<String>,
        /// Also check the alarm threshold "[NAME=]above|below:LIMIT[:STAT][:ON][@A,B,…]": the limit and which side
        /// of it raises the alarm, the statistic checked (max, min, mean or median; default max above, min below),
        /// what of it (ON: temperature, °C, the default; frsi; or insideDifference, K, below 0 where colder; these
        /// two with the saved analysis's inside climate, frsi with its outside air), and the measurements checked by
        /// name (default all); named NAME if given (else T1, T2, …), as "Hot=above:60", "Cold=below:5:mean@Sp1,Bx1"
        /// or "Mould=below:0.7:min:frsi" (NAME can't hold "@" or "=", the measurements' names can't hold ",");
        /// after --rename; repeatable.
        #[arg(long = "alarm", value_name = "[NAME=]above|below:LIMIT[:STAT][:ON][@A,B,…]", value_parser = parse_alarm, allow_hyphen_values = true)]
        alarms: Vec<AlarmArg>,
        /// Give the lens's horizontal field of view (degrees) and the object distance (metres) by hand, for the
        /// measurements' length and area, as "fov=24,distance=1.5" (either may be left out): what the file lacks or
        /// gets wrong. The distance only where it is not one of the file's parameters (else --distance sets it).
        #[arg(long = "size", value_name = "fov=DEG,distance=M", value_parser = parse_size)]
        size: Option<SizeArg>,
        /// The unit temperatures count in within formulas: c, f or k. Nothing else changes with it.
        #[arg(long, default_value = "c", value_parser = parse_unit)]
        unit: Unit,
        /// Also give the histogram of the image's temperatures and of each measurement's: counts in BINS equal bins
        /// (default 32, at most 1000) from the lowest to the highest temperature.
        #[arg(long, value_name = "BINS", num_args = 0..=1, require_equals = true, default_missing_value = "32", value_parser = clap::value_parser!(u16).range(1..=histogram::MAX_BINS as i64))]
        histogram: Option<u16>,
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
        #[command(flatten)]
        u: UncertaintyArgs,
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
        /// Palette name: camera (the file's own), hot-metal, turbo, inferno, white-hot, … (default: the saved
        /// analysis's, else camera).
        #[arg(long, value_parser = parse_palette)]
        palette: Option<Palette>,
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
        /// Coldest temperature of the palette in °C (default: the saved analysis's fixed range or its climate's
        /// outside air, else the image minimum).
        #[arg(long, allow_negative_numbers = true, value_parser = parse_finite_f32)]
        min: Option<f32>,
        /// Hottest temperature of the palette in °C (default: the saved analysis's fixed range or its climate's
        /// inside air, else the image maximum).
        #[arg(long, allow_negative_numbers = true, value_parser = parse_finite_f32)]
        max: Option<f32>,
        /// The palette in this many flat colours (2–64), with even breaks over the range (default: smooth).
        #[arg(long, value_parser = clap::value_parser!(u8).range(2..=64), conflicts_with = "breaks")]
        steps: Option<u8>,
        /// The palette in flat colours with breaks at these temperatures, °C, ascending (e.g. 20,25,30,40: five
        /// colours).
        #[arg(long, allow_hyphen_values = true, value_delimiter = ',', value_parser = parse_finite_f32)]
        breaks: Vec<f32>,
        /// Leave temperatures below this (°C) without colour: transparent in a PNG; in a JPEG, black in thermal
        /// view and the photo in overlay.
        #[arg(long, allow_negative_numbers = true, value_parser = parse_finite_f32)]
        transparent_below: Option<f32>,
        /// Leave temperatures above this (°C) without colour (see --transparent-below).
        #[arg(long, allow_negative_numbers = true, value_parser = parse_finite_f32)]
        transparent_above: Option<f32>,
        /// Show the temperatures from FROM to TO °C (both included) in one colour, even past a transparency
        /// threshold; leave one out for all above or all below the other (40,60 or 40, or ,10).
        #[arg(long, value_name = "FROM,TO", allow_hyphen_values = true, value_parser = parse_band)]
        isotherm: Option<(Option<f32>, Option<f32>)>,
        /// The isotherm's colour, #rrggbb (default: a saved analysis's, else green #00ff00).
        #[arg(long, value_name = "#RRGGBB", value_parser = parse_hex_colour)]
        isotherm_colour: Option<[u8; 3]>,
        #[command(flatten)]
        params: Params,
    },
    /// The thumbnail the viewer's folder strip shows: the temperatures over the file's own range, shrunk to fit
    /// 256 × 192 pixels (never enlarged), as PNG or JPEG (chosen by the output extension).
    Thumbnail {
        file: PathBuf,
        /// Output image: .png, .jpg or .jpeg.
        #[arg(short, long, value_parser = parse_render_output)]
        output: PathBuf,
        /// Palette name: camera (the file's own, default), hot-metal, rainbow, turbo, …
        #[arg(long, default_value = "camera", value_parser = parse_palette)]
        palette: Palette,
    },
    /// Where the thermal image lies on the photo: the stored alignment (for testo 883 and 881 files, which store none,
    /// the one planck fitted for that camera) and the automatic parallax fit.
    Align {
        file: PathBuf,
        #[arg(long)]
        json: bool,
        #[command(flatten)]
        saved: Saved,
    },
    /// Temperatures along a line or polyline, as CSV (distance_px, x, y, celsius; one row per pixel step, the
    /// viewer's Save profile writes the same) or JSON.
    Profile {
        file: PathBuf,
        /// The path: X,Y;X,Y for a line, three or more points for a polyline (thermal pixels).
        #[arg(long, value_name = "X,Y;X,Y…", value_parser = parse_path, allow_hyphen_values = true, required_unless_present = "name", conflicts_with = "name")]
        path: Option<Shape>,
        /// One of the file's lines, by its name (ignoring case).
        #[arg(long)]
        name: Option<String>,
        /// Write the CSV here instead of printing it.
        #[arg(short, long)]
        output: Option<PathBuf>,
        #[command(flatten)]
        params: Params,
        /// Print the samples and their minimum, maximum and mean as JSON.
        #[arg(long, conflicts_with = "output")]
        json: bool,
    },
    /// Compare FILE's temperatures pixel by pixel with REFERENCE, an image of the same size from other software:
    /// mean bias (FILE − REFERENCE), mean absolute error, RMS error and largest deviation, each against the
    /// roadmap's software verification target (docs/validation.md).
    Compare {
        file: PathBuf,
        /// .tif/.tiff (32-bit float °C or 16-bit centikelvin), .png (16-bit centikelvin), or .csv/.txt (one image
        /// row per line).
        reference: PathBuf,
        /// Unit of a CSV reference's values (a TIFF or PNG is in its own unit).
        #[arg(long = "csv-unit", default_value = "c", value_parser = parse_unit)]
        csv_unit: Unit,
        #[command(flatten)]
        params: Params,
        /// Exit 1 unless every target is met and every pixel with a temperature in either image was compared.
        #[arg(long)]
        check: bool,
        #[arg(long)]
        json: bool,
    },
    /// Write the temperatures: .tif/.tiff as 32-bit float °C, .png as 16-bit centikelvin, .csv as text in °C (one
    /// image row per line, exact; NaN where a pixel has none). With --measurements, the measurements' statistics
    /// instead (the file's, or its saved analysis's): .csv or .json.
    Export {
        file: PathBuf,
        /// Output file: .tif, .tiff, .png or .csv (with --measurements: .csv or .json).
        #[arg(short, long, value_parser = parse_export_output)]
        output: PathBuf,
        /// A CSV's separator: comma (decimal point), semicolon (decimal comma, as Excel in German or French
        /// expects) or tab.
        #[arg(long, value_parser = parse_separator)]
        separator: Option<CsvSeparator>,
        /// Write each pixel's propagated standard uncertainty instead (32-bit float TIFF, kelvin); needs --u-….
        #[arg(long)]
        uncertainty: bool,
        /// Write the measurements' statistics instead: one row per measurement with its kind, pixel count, minimum,
        /// maximum and mean (°C), and with --u-… their standard uncertainties (kelvin).
        #[arg(long, conflicts_with = "uncertainty")]
        measurements: bool,
        #[command(flatten)]
        params: Params,
        #[command(flatten)]
        u: UncertaintyArgs,
    },
    /// Join thermograms shot from one standpoint, turning the camera, into one panorama whose pixels are still
    /// temperatures (docs/stitching.md): a 32-bit float TIFF in °C holding a record of its frames. Give the frames in
    /// the order they were shot; each needs its horizontal field of view, from its file or --fov. Prints what was
    /// joined, what was left out and where overlapping frames disagree.
    Stitch {
        /// The frames: 2 to 64 thermograms.
        #[arg(required = true, num_args = 2..)]
        files: Vec<PathBuf>,
        /// The panorama: .tif or .tiff.
        #[arg(short, long, value_parser = parse_tiff_output)]
        output: PathBuf,
        /// The frames' horizontal field of view in degrees (1 to 170), for files that don't hold it; overrides theirs.
        #[arg(long)]
        fov: Option<f32>,
        /// The overlap two frames must share to be joined, as a share of the smaller one (0.02 to 0.9).
        #[arg(long = "min-overlap", default_value_t = planck_thermogram::stitch::DEFAULT_MIN_OVERLAP)]
        min_overlap: f32,
        /// Refine the field of view from a full circle (the frames' turns round it must add up to 360°), starting from
        /// --fov or the one the files share.
        #[arg(long = "refine-fov")]
        refine_fov: bool,
        /// The lenses' radial distortion: the share by which a frame's corner lies farther from its centre than a
        /// pinhole camera's would put it (negative for barrel distortion; -0.15 to 0.15).
        #[arg(long, allow_hyphen_values = true)]
        distortion: Option<f32>,
        /// Estimate the lenses' radial distortion from the frames' overlaps (starting from --distortion or none).
        #[arg(long = "estimate-distortion")]
        estimate_distortion: bool,
        /// Print what the stitching found as JSON: the panorama's size and span, each frame's placement, each pair
        /// tried and the frames left out.
        #[arg(long)]
        json: bool,
    },
    /// Save FILE's report page as a picture or a PDF (docs/report.md): laid out by a template given, else as its
    /// saved analysis keeps it, else as built in; a picture at the layout's dpi (300 unless set).
    Report {
        file: PathBuf,
        /// Output: .png, .jpg or .jpeg (a picture), or .pdf (text as text, pictures at their own resolution).
        #[arg(short, long, value_parser = parse_report_output)]
        output: PathBuf,
        /// A report template to lay the page out with (….planck-report.json), instead of the analysis's.
        #[arg(long)]
        template: Option<PathBuf>,
        /// The paper: a4, letter or WIDTHxHEIGHT in millimetres, e.g. 120x90 (default: the layout's).
        #[arg(long, value_parser = parse_paper)]
        paper: Option<planck_engine::report::Paper>,
        /// Lay the page out across (default: the layout's way up).
        #[arg(long)]
        landscape: bool,
        /// Notes for the page, instead of the analysis's.
        #[arg(long)]
        notes: Option<String>,
        /// The picture's resolution, dots per inch: 72 to 600 (default: the layout's).
        #[arg(long)]
        dpi: Option<u32>,
        /// Every block's text this many times larger, 0.25 to 4 (default: the layout's).
        #[arg(long)]
        text_scale: Option<f32>,
        /// Shrink the page to its blocks, this many millimetres around them (after --paper, before --dpi): with a template of only
        /// the thermal image and its colour bar, a picture of just those.
        #[arg(long, value_name = "MARGIN_MM")]
        fit: Option<f32>,
        #[command(flatten)]
        params: Params,
        #[command(flatten)]
        u: UncertaintyArgs,
    },
    /// Open FILE and run commands on it by id, in the order given (the viewer runs the same ones); see `commands`.
    /// Each waits for the background work it starts. A failing command stops the run (exit 1) after printing what
    /// the earlier ones did; so does `file.next`/`file.previous` when no other thermogram is found.
    Run {
        file: PathBuf,
        /// A command and its parameters as a JSON object, e.g. --cmd view.mode='{"mode":"overlay"}' or
        /// --cmd range.fit (repeatable).
        #[arg(long = "cmd", value_name = "ID[=JSON]", value_parser = parse_cmd, required = true)]
        cmds: Vec<(String, serde_json::Value)>,
        /// Print each command's outcome as JSON.
        #[arg(long)]
        json: bool,
        #[command(flatten)]
        saved: Saved,
    },
    /// The commands `run` takes: id, what it does, where the viewer offers it, and its parameters.
    Commands {
        #[arg(long)]
        json: bool,
    },
    /// Serve planck to an AI agent over the Model Context Protocol, on standard input and output (docs/mcp.md).
    /// stdout carries only the protocol; messages go to stderr. Runs until the client closes the input.
    Mcp {
        /// The folder the agent may read thermograms and analyses from (nothing outside it). Without it, the
        /// folder the server is started in (an agent starts it in its project's folder), unless that is the home
        /// folder, holds it or is the file system's root.
        #[arg(long, value_name = "DIR")]
        read_root: Option<PathBuf>,
        /// The folder the agent may write exports and saved analyses to (nothing outside it). Without it, the
        /// folder the server is started in, as for --read-root.
        #[arg(long, value_name = "DIR")]
        write_root: Option<PathBuf>,
        /// Open this thermogram (inside the read root; a relative path is from the current folder) before the
        /// first message.
        #[arg(long, value_name = "FILE")]
        open: Option<PathBuf>,
        /// Serve over HTTP at this address (`127.0.0.1:8765`; port 0 picks one) instead of standard input and
        /// output: MCP's Streamable HTTP on /mcp. Needs the token in the environment variable PLANCK_MCP_TOKEN
        /// (at least 32 characters), sent as `Authorization: Bearer <token>`.
        #[arg(long, value_name = "ADDR:PORT")]
        listen: Option<std::net::SocketAddr>,
        /// With --listen: also accept connections from other machines (an address that isn't loopback). The token
        /// then crosses the network unencrypted: put TLS in front (a reverse proxy) or use an SSH tunnel.
        #[arg(long, requires = "listen")]
        allow_remote: bool,
    },
}

/// `ID` or `ID=JSON`: a known command and a JSON object (or nothing).
fn parse_cmd(s: &str) -> Result<(String, serde_json::Value), String> {
    let (id, params) = match s.split_once('=') {
        Some((id, json)) => (id.trim(), serde_json::from_str(json).map_err(|e| format!("parameters are not JSON: {e}"))?),
        None => (s.trim(), serde_json::Value::Null),
    };
    if planck_engine::cmd::find(id).is_none() {
        return Err(format!("unknown command {id:?} (see planck-cli commands)"));
    }
    if !(params.is_object() || params.is_null()) {
        return Err("parameters are a JSON object".to_owned());
    }
    Ok((id.to_owned(), params))
}

/// Photo alignment for overlay and edges.
#[derive(Args, Default)]
struct Alignment {
    /// Use the stored alignment as is (testo 883 and 881: planck's for that camera; no automatic parallax correction).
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

fn parse_line(s: &str) -> Result<(Option<String>, Shape), String> {
    let (name, numbers) = named(s)?;
    match measure::parse_shape(numbers)? {
        line @ Shape::Line { .. } => Ok((name, line)),
        _ => Err("use [NAME=]X,Y;X,Y".to_owned()),
    }
}

fn parse_polyline(s: &str) -> Result<(Option<String>, Shape), String> {
    let (name, numbers) = named(s)?;
    match measure::parse_shape(numbers)? {
        poly @ Shape::Polyline { .. } => Ok((name, poly)),
        _ => Err("use [NAME=]X,Y;X,Y;X,Y… (three or more points)".to_owned()),
    }
}

fn parse_ellipse(s: &str) -> Result<(Option<String>, Shape), String> {
    let (name, numbers) = named(s)?;
    Ok((name, measure::parse_ellipse(numbers)?))
}

fn parse_polygon(s: &str) -> Result<(Option<String>, Shape), String> {
    let (name, numbers) = named(s)?;
    Ok((name, measure::parse_polygon(numbers)?))
}

fn parse_path(s: &str) -> Result<Shape, String> {
    match measure::parse_shape(s)? {
        path @ (Shape::Line { .. } | Shape::Polyline { .. }) => Ok(path),
        _ => Err("use X,Y;X,Y (a line) or three or more points (a polyline)".to_owned()),
    }
}

/// `NAME=EXPR` or `EXPR`: the name before the first "=" outside double quotes, when there is one (a formula has no
/// "=" but in a quoted name, as `"x=y" * 2`).
fn formula_parts(given: &str) -> (Option<&str>, &str) {
    let mut quoted = false;
    for (i, c) in given.char_indices() {
        match c {
            '"' => quoted = !quoted,
            '=' if !quoted => return (Some(&given[..i]), &given[i + 1..]),
            _ => {}
        }
    }
    (None, given)
}

/// An alarm as `--alarm` gives it, its measurements still by name: its form, name and limit checked here (a usage
/// error, exit 2), the measurements found once the file is open ([`alarm_change`]), as is a name another alarm has.
#[derive(Debug, Clone)]
struct AlarmArg {
    given: String,
    name: Option<String>,
    side: (planck_thermogram::threshold::When, f64),
    of: Option<Stat>,
    on: Option<planck_thermogram::threshold::On>,
    only: Option<Vec<String>>,
}

/// `[NAME=]above|below:LIMIT[:STAT][:ON][@A,B,…]` (STAT and ON in either order): the measurements after the first `@` (so their names may hold `=`), the
/// name before the first `=` of what is left.
fn parse_alarm(given: &str) -> Result<AlarmArg, String> {
    use planck_thermogram::threshold::{On, When, check_limit};
    const FORM: &str = "use [NAME=]above|below:LIMIT[:STAT][:ON][@A,B,…]";
    let (head, only) = match given.split_once('@') {
        Some((h, list)) => {
            let names: Vec<String> = list.split(',').map(|n| n.trim().to_owned()).collect();
            if names.iter().any(String::is_empty) {
                return Err("an empty measurement name after @ (leave out @ for every measurement)".to_owned());
            }
            (h, Some(names))
        }
        None => (given, None),
    };
    let (name, rule) = match head.split_once('=') {
        Some((n, r)) => (Some(measure::check_name(n)?), r),
        None => (None, head),
    };
    let mut parts = rule.split(':').map(str::trim);
    let when = match parts.next().map(str::to_ascii_lowercase).as_deref() {
        Some("above") => When::Above,
        Some("below") => When::Below,
        _ => return Err(format!("{FORM}, starting with above or below, as \"above:60\"")),
    };
    let limit: f64 = parts.next().and_then(|t| t.parse().ok()).ok_or("give the limit after the side, as \"above:60\"")?;
    let limit = check_limit(limit)?;
    let (mut of, mut on) = (None, None);
    for id in parts {
        match (Stat::parse(id), On::parse(id)) {
            (Some(s), _) if of.is_none() => of = Some(s),
            (_, Some(o)) if on.is_none() => on = Some(o),
            (Some(_), _) | (_, Some(_)) => return Err(format!("{FORM}: {id:?} twice")),
            _ => {
                return Err(format!(
                    "after the limit, the statistic (max, min, mean or median) and what of it (temperature, frsi or \
                     insideDifference), not {id:?}"
                ));
            }
        }
    }
    Ok(AlarmArg { given: given.to_owned(), name, side: (when, limit), of, on, only })
}

/// The alarm `a` gives, its measurements found in `s`.
fn alarm_change(s: &Session, a: &AlarmArg) -> Result<planck_engine::thresholds::ThresholdChange, String> {
    let only = match &a.only {
        Some(names) => Some(Some(names.iter().map(|n| s.find_measurement(n)).collect::<Result<Vec<_>, _>>()?)),
        None => None,
    };
    Ok(planck_engine::thresholds::ThresholdChange { name: a.name.clone(), side: Some(a.side), of: a.of, only, on: a.on })
}

/// `--size` as given: the field of view (°) and the distance (m), each checked; at least one.
#[derive(Debug, Clone, Copy)]
struct SizeArg {
    fov: Option<f64>,
    distance: Option<f64>,
}

fn parse_size(given: &str) -> Result<SizeArg, String> {
    let mut out = SizeArg { fov: None, distance: None };
    for part in given.split(',') {
        let (key, value) = part.split_once('=').ok_or("use fov=DEG,distance=M (either may be left out)")?;
        let v: f64 = value.trim().parse().map_err(|_| format!("{}: a number, not {:?}", key.trim(), value.trim()))?;
        let slot = match key.trim() {
            "fov" => (&mut out.fov, planck_thermogram::size::check_fov(v)?),
            "distance" => (&mut out.distance, planck_thermogram::size::check_distance(v)?),
            other => return Err(format!("{other:?}: use fov=DEG,distance=M")),
        };
        if slot.0.replace(slot.1).is_some() {
            return Err(format!("{} is given twice", key.trim()));
        }
    }
    Ok(out)
}

/// `A - B` as given: checked for its " - " here, split once the measurements are known ([`difference_sides`]).
fn parse_difference(s: &str) -> Result<String, String> {
    if !s.contains(" - ") {
        return Err("use \"A - B\", with spaces around the -".to_owned());
    }
    Ok(s.to_owned())
}

/// The sides of `A - B`: each a measurement's name, or a name followed by max, min, mean or median. Every way of
/// splitting it at a " - ", and of reading each side, is tried; exactly one must name measurements, so a name holding
/// " - " or ending in a statistic's word is found when it is meant, and refused when it could be meant two ways.
fn difference_sides(s: &Session, given: &str) -> Result<(TermChange, TermChange), String> {
    let readings = |side: &str| -> Vec<TermChange> {
        let side = side.trim();
        let mut found = Vec::new();
        // A statistic left out is the maximum, on either side (so "Box - Box" is 0 K).
        if let Ok(index) = s.find_measurement(side) {
            found.push(TermChange { index: Some(index), stat: Some(Stat::Max) });
        }
        if let Some((name, stat)) = side.rsplit_once(' ')
            && let Some(stat) = Stat::parse(stat)
            && let Ok(index) = s.find_measurement(name.trim())
        {
            found.push(TermChange { index: Some(index), stat: Some(stat) });
        }
        found
    };
    let mut meant = Vec::new();
    // Every place a " - " starts, also where two overlap ("Left - - Right" for a measurement named "Left -").
    for at in given.char_indices().map(|(i, _)| i).filter(|&i| given[i..].starts_with(" - ")) {
        let (a, b) = (&given[..at], &given[at + 3..]);
        for ra in readings(a) {
            for rb in readings(b) {
                meant.push((ra, rb));
            }
        }
    }
    match meant.as_slice() {
        [one] => Ok(*one),
        [] => Err("no measurement on one side or both (each side a measurement's name, optionally followed by max, min, mean or median)".to_owned()),
        _ => Err("it can be read more than one way (a name holding \" - \" or ending in max, min, mean or median); rename the measurement first"
            .to_owned()),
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
    #[command(flatten)]
    saved: Saved,
}

/// Which saved analysis applies when the file opens.
#[derive(Args, Default)]
struct Saved {
    /// Apply this saved analysis (a .planck.json saved for the same image) instead of the one next to the file.
    #[arg(long, value_name = "PATH", conflicts_with_all = ["no_analysis", "project"])]
    analysis: Option<PathBuf>,
    /// Apply the file's analysis from this project (a .planck-project.json listing the file) instead of the one
    /// next to the file; `run` saves into it.
    #[arg(long, value_name = "PATH", conflicts_with = "no_analysis")]
    project: Option<PathBuf>,
    /// Ignore the analysis saved next to the file (<file>.planck.json): measurements and settings as the file has
    /// them.
    #[arg(long)]
    no_analysis: bool,
}

/// The parameters' standard uncertainties as the user assumes them (radiometric files only).
#[derive(Args, Default)]
struct UncertaintyArgs {
    /// Standard uncertainty (k = 1) of the emissivity: with any --u-… option, temperatures come with their
    /// uncertainty propagated from the uncertainties given (none for the inputs left out).
    #[arg(long = "u-emissivity", value_parser = parse_uncertainty)]
    u_emissivity: Option<f64>,
    /// Standard uncertainty of the distance, metres.
    #[arg(long = "u-distance", value_parser = parse_uncertainty)]
    u_distance: Option<f64>,
    /// Standard uncertainty of the reflected temperature, kelvin.
    #[arg(long = "u-reflected", value_parser = parse_uncertainty)]
    u_reflected: Option<f64>,
    /// Standard uncertainty of the air temperature, kelvin.
    #[arg(long = "u-air", value_parser = parse_uncertainty)]
    u_air: Option<f64>,
    /// Standard uncertainty of the relative humidity, percentage points.
    #[arg(long = "u-humidity", value_parser = parse_uncertainty)]
    u_humidity: Option<f64>,
    /// Standard uncertainty of the window transmission.
    #[arg(long = "u-window", value_parser = parse_uncertainty)]
    u_window: Option<f64>,
    /// Standard uncertainty of the window temperature, kelvin.
    #[arg(long = "u-window-temperature", value_parser = parse_uncertainty)]
    u_window_temperature: Option<f64>,
}

impl UncertaintyArgs {
    /// The uncertainties given, if any.
    fn uncertainties(&self) -> Option<Uncertainties> {
        let u = Uncertainties {
            emissivity: self.u_emissivity.unwrap_or(0.0),
            reflected_k: self.u_reflected.unwrap_or(0.0),
            atmosphere_k: self.u_air.unwrap_or(0.0),
            distance_m: self.u_distance.unwrap_or(0.0),
            humidity: self.u_humidity.unwrap_or(0.0) / 100.0,
            window_k: self.u_window_temperature.unwrap_or(0.0),
            window_transmission: self.u_window.unwrap_or(0.0),
        };
        (!u.is_empty()).then_some(u)
    }

    /// Propagates the uncertainties given, if any, to the open file.
    fn apply(&self, s: &mut Session) -> Result<(), String> {
        match self.uncertainties() {
            Some(u) => s.set_uncertainties(u).map(|_| ()),
            None => Ok(()),
        }
    }
}

impl Params {
    fn is_empty(&self) -> bool {
        self.emissivity.is_none() && self.distance.is_none() && self.reflected.is_none() && self.air.is_none() && self.humidity.is_none()
    }

    fn apply(&self, s: &mut Session) -> Result<(), String> {
        if self.is_empty() {
            return Ok(());
        }
        let t = s.doc().map(|d| &d.t).ok_or("no file is open")?;
        let Some(r) = t.metadata.radiometry.filter(|_| t.is_radiometric()) else {
            return Err("measurement parameters need a radiometric file (this one holds temperatures already)".to_owned());
        };
        if !r.models_atmosphere() && (self.distance.is_some() || self.air.is_some() || self.humidity.is_some()) {
            return Err("this file has no atmosphere model: --distance, --air and --humidity would change nothing".to_owned());
        }
        // Values were range-checked when the arguments were parsed.
        let change = ParamsChange {
            emissivity: self.emissivity,
            distance: self.distance,
            reflected: self.reflected,
            air: self.air,
            humidity: self.humidity,
            window_transmission: None,
        };
        s.set_params(&change)?;
        match s.doc().and_then(|d| d.t.metadata.radiometry).and_then(|r| r.problem()) {
            Some(p) => Err(format!("no temperatures: {p}")),
            None => Ok(()),
        }
    }
}

fn parse_finite(s: &str) -> Result<f64, String> {
    s.trim().parse::<f64>().ok().filter(|v| v.is_finite()).ok_or_else(|| format!("{s:?} is not a number"))
}

#[allow(clippy::cast_possible_truncation)] // temperatures fit f32
fn parse_finite_f32(s: &str) -> Result<f32, String> {
    parse_finite(s).map(|v| v as f32).and_then(|v| if v.is_finite() { Ok(v) } else { Err(format!("{s:?} is out of range")) })
}

/// `FROM,TO` with either left out (not both).
fn parse_band(s: &str) -> Result<(Option<f32>, Option<f32>), String> {
    let (from, to) = s.split_once(',').ok_or_else(|| format!("{s:?}: FROM,TO (40,60; 40, for all from 40; ,10 for all up to 10)"))?;
    // Within ±10⁶ °C, as a saved analysis keeps temperatures.
    let end = |t: &str| match t.trim() {
        "" => Ok(None),
        t => parse_finite_f32(t).and_then(|v| if v.abs() < 1e6 { Ok(Some(v)) } else { Err(format!("isotherm {v} °C: within ±10⁶ °C")) }),
    };
    match (end(from)?, end(to)?) {
        (None, None) => Err("an isotherm needs FROM, TO or both".to_owned()),
        (Some(f), Some(t)) if f > t => Err(format!("isotherm from {f} to {t} °C is empty: FROM must not be above TO")),
        band => Ok(band),
    }
}

fn parse_hex_colour(s: &str) -> Result<[u8; 3], String> {
    let hex = s.strip_prefix('#').unwrap_or(s);
    let byte = |i: usize| hex.get(i..i + 2).and_then(|h| u8::from_str_radix(h, 16).ok());
    match (hex.len(), byte(0), byte(2), byte(4)) {
        (6, Some(r), Some(g), Some(b)) if hex.bytes().all(|c| c.is_ascii_hexdigit()) => Ok([r, g, b]),
        _ => Err(format!("{s:?}: a colour as #rrggbb (e.g. #00ff00)")),
    }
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

fn parse_uncertainty(s: &str) -> Result<f64, String> {
    parse_finite(s).and_then(|u| if u >= 0.0 { Ok(u) } else { Err(format!("{u}: an uncertainty is 0 or more")) })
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

fn parse_report_output(s: &str) -> Result<PathBuf, String> {
    let p = PathBuf::from(s);
    if p.extension().is_some_and(|e| e.eq_ignore_ascii_case("pdf")) {
        return Ok(p);
    }
    palette::RenderFormat::from_path(&p).map(|_| p).map_err(|_| format!("{s}: a report is saved as .png, .jpg, .jpeg or .pdf"))
}

fn parse_paper(s: &str) -> Result<planck_engine::report::Paper, String> {
    let bad = || format!("{s:?}: a4, letter or WIDTHxHEIGHT in millimetres (e.g. 120x90)");
    if let Some(p) = planck_engine::report::Paper::parse(s) {
        return Ok(p);
    }
    let (w, h) = s.split_once(['x', 'X', '×']).ok_or_else(bad)?;
    let (w, h) = (w.trim().parse::<f32>().map_err(|_| bad())?, h.trim().parse::<f32>().map_err(|_| bad())?);
    planck_engine::report::Paper::custom(w, h)
}

fn parse_tiff_output(s: &str) -> Result<PathBuf, String> {
    let p = PathBuf::from(s);
    match p.extension().and_then(|e| e.to_str()).map(str::to_ascii_lowercase).as_deref() {
        Some("tif" | "tiff") => Ok(p),
        _ => Err("a panorama is saved as .tif or .tiff".to_owned()),
    }
}

fn parse_export_output(s: &str) -> Result<PathBuf, String> {
    let p = PathBuf::from(s);
    match p.extension().and_then(|e| e.to_str()).map(str::to_ascii_lowercase).as_deref() {
        Some("tif" | "tiff" | "png" | "csv" | "json") => Ok(p),
        _ => Err("exported as .tif, .tiff, .png or .csv (measurements: .csv or .json)".to_owned()),
    }
}

fn parse_separator(s: &str) -> Result<CsvSeparator, String> {
    CsvSeparator::parse(s).ok_or_else(|| format!("unknown separator {s:?} (use comma, semicolon or tab)"))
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
    if let Command::Render { transparent_below: Some(b), transparent_above: Some(a), .. } = &cli.command
        && b >= a
    {
        eprintln!("error: --transparent-below {b} must be below --transparent-above {a}");
        return ExitCode::from(2);
    }
    if let Command::Render { breaks, .. } = &cli.command
        && !breaks.is_empty()
    {
        if breaks.len() >= palette::MAX_COLOURS {
            eprintln!("error: --breaks takes 1 to {} temperatures", palette::MAX_COLOURS - 1);
            return ExitCode::from(2);
        }
        if breaks.windows(2).any(|w| w.first() >= w.get(1)) {
            eprintln!("error: --breaks must be ascending, each above the one before");
            return ExitCode::from(2);
        }
    }
    if let Command::Export { output, uncertainty, measurements, u, separator, .. } = &cli.command {
        let ext = |want: &str| output.extension().and_then(|e| e.to_str()).is_some_and(|e| e.eq_ignore_ascii_case(want));
        if separator.is_some() && (*uncertainty || !ext("csv")) {
            eprintln!("error: --separator is for a .csv output (not with --uncertainty)");
            return ExitCode::from(2);
        }
        if *measurements && !ext("csv") && !ext("json") {
            eprintln!("error: --measurements writes .csv or .json");
            return ExitCode::from(2);
        }
        if !*measurements && ext("json") {
            eprintln!("error: a .json output is for --measurements (temperatures: .tif, .tiff, .png or .csv)");
            return ExitCode::from(2);
        }
        if *uncertainty && u.uncertainties().is_none() {
            eprintln!("error: --uncertainty needs the parameters' uncertainties (--u-emissivity, --u-reflected, …)");
            return ExitCode::from(2);
        }
        if *uncertainty
            && !output.extension().and_then(|e| e.to_str()).is_some_and(|e| e.eq_ignore_ascii_case("tif") || e.eq_ignore_ascii_case("tiff"))
        {
            eprintln!("error: --uncertainty writes a 32-bit float TIFF: give -o a .tif or .tiff name");
            return ExitCode::from(2);
        }
    }
    if let Command::Stitch { files, output, fov, min_overlap, .. } = &cli.command {
        let (lo, hi) = planck_thermogram::stitch::FOV_RANGE;
        if fov.is_some_and(|f| !(f.is_finite() && (lo..=hi).contains(&f))) {
            eprintln!("error: --fov is the horizontal field of view in degrees, {lo} to {hi}");
            return ExitCode::from(2);
        }
        if !(min_overlap.is_finite() && (0.02..=0.9).contains(min_overlap)) {
            eprintln!("error: --min-overlap is a share of the smaller frame, 0.02 to 0.9");
            return ExitCode::from(2);
        }
        if files.len() > planck_thermogram::stitch::MAX_FRAMES {
            eprintln!("error: a panorama joins at most {} frames", planck_thermogram::stitch::MAX_FRAMES);
            return ExitCode::from(2);
        }
        if files.iter().any(|f| planck_thermogram::same_file(f, output)) {
            eprintln!("error: refusing to overwrite an input file");
            return ExitCode::from(1);
        }
    }
    if let Command::Render { file, output, .. }
    | Command::Thumbnail { file, output, .. }
    | Command::Export { file, output, .. }
    | Command::Report { file, output, .. }
    | Command::Profile { file, output: Some(output), .. } = &cli.command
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
        // A usage error found only once the file was read (exit 2, as one found before).
        Err(e) => match e.strip_prefix(USAGE) {
            Some(e) => {
                eprintln!("error: {e}");
                ExitCode::from(2)
            }
            None => {
                eprintln!("error: {e}");
                ExitCode::from(1)
            }
        },
    }
}

/// The user's home folder (`HOME`, on Windows `USERPROFILE`), if set.
fn home() -> Option<PathBuf> {
    std::env::var_os(if cfg!(windows) { "USERPROFILE" } else { "HOME" }).filter(|h| !h.is_empty()).map(PathBuf::from)
}

/// `mcp`'s folders: those given, and for each not given the current folder `here`. An agent starts the server in
/// its project's folder, so one setup serves every project. A client that starts it elsewhere (often the home
/// folder or the file system's root) would open everything below: the current folder is refused when it is the
/// home folder, holds it (`/home`) or is the file system's root (`/`, `C:\`), and when it can't be told where
/// the home folder is (`HOME`, `USERPROFILE` on Windows, unset or empty). Only that variable says where it is: under
/// `sudo` it may be another user's. The folder taken is the one checked, resolved, so swapping the current folder's
/// path for a link after the check doesn't change it (someone able to change its parent folders still can, as
/// [`planck_mcp::access`] says of every path).
///
/// A folder taken so keeps `spelled` (the shell's `PWD`) as another spelling of it, when that leads to it: a path
/// the agent spells through it (a link elsewhere to the project) works as it would with the folder given.
fn mcp_roots(
    read: Option<PathBuf>,
    write: Option<PathBuf>,
    here: Option<&Path>,
    home: Option<&Path>,
    spelled: Option<&Path>,
) -> Result<planck_mcp::Access, String> {
    if let (Some(read), Some(write)) = (&read, &write) {
        return planck_mcp::Access::new(read, write);
    }
    let given = |f: &str| format!("{USAGE}give --read-root and --write-root, or start planck-cli mcp in the folder the agent may use ({f})");
    let here = here.ok_or_else(|| given("the current folder can't be read"))?;
    let home = home.ok_or_else(|| {
        given(&format!("{} isn't set, so it can't be told whether this is the home folder", if cfg!(windows) { "USERPROFILE" } else { "HOME" }))
    })?;
    let resolved = std::fs::canonicalize(here).map_err(|e| given(&format!("{}: {e}", here.display())))?;
    // Compared as given and as resolved, so one that doesn't resolve is still compared in the same spelling (on
    // Windows a resolved path is verbatim, `\\?\C:\…`, which a plain one never starts with). A home folder that is
    // missing is resolved as far as it exists (a link on its way followed), the rest added as it is.
    let holds_home = {
        let given = std::path::absolute(home).unwrap_or_else(|_| home.to_owned());
        let as_far = given.ancestors().find_map(|a| Some(std::fs::canonicalize(a).ok()?.join(given.strip_prefix(a).ok()?)));
        given.starts_with(here) || as_far.is_some_and(|c| c.starts_with(&resolved))
    };
    if resolved.parent().is_none() || here.parent().is_none() || holds_home {
        return Err(given(&format!("{} is the home folder, holds it or is the file system's root", here.display())));
    }
    let (implicit_read, implicit_write) = (read.is_none(), write.is_none());
    let mut access = planck_mcp::Access::new(&read.unwrap_or_else(|| resolved.clone()), &write.unwrap_or_else(|| resolved.clone()))?;
    for (implicit, kind) in [(implicit_read, planck_mcp::access::Kind::Read), (implicit_write, planck_mcp::access::Kind::Write)] {
        if let Some(alias) = spelled.filter(|_| implicit) {
            access.also_spelled(kind, alias);
        }
    }
    Ok(access)
}

/// `mcp`: one JSON-RPC message per line on stdin, each reply on its own line on stdout, until stdin ends.
fn mcp(access: &planck_mcp::Access, open: Option<&Path>) -> Result<(), String> {
    use std::io::{BufRead, Read, Write};
    let open = open.map(open_path).transpose()?;
    let mut server = mcp_server(access, open.as_deref())?;
    eprintln!("planck MCP server: reading from {}, writing to {}", server.access().read_root().display(), server.access().write_root().display());
    let stdin = std::io::stdin();
    let mut input = stdin.lock();
    let mut stdout = std::io::stdout().lock();
    let mut line = Vec::new();
    // The message, its line end (\r\n at most), and one byte more to tell a longer line.
    let limit = u64::try_from(planck_mcp::MAX_MESSAGE).unwrap_or(u64::MAX).saturating_add(3);
    loop {
        line.clear();
        let n = (&mut input).take(limit).read_until(b'\n', &mut line).map_err(|e| format!("reading input: {e}"))?;
        if n == 0 {
            return Ok(());
        }
        let ended = line.strip_suffix(b"\n").map_or(&line[..], |l| l.strip_suffix(b"\r").unwrap_or(l)).len();
        let reply = if ended > planck_mcp::MAX_MESSAGE {
            // Too long: the rest of the line is passed over, unread.
            while !line.ends_with(b"\n") {
                line.clear();
                if (&mut input).take(limit).read_until(b'\n', &mut line).map_err(|e| format!("reading input: {e}"))? == 0 {
                    break;
                }
            }
            Some(planck_mcp::too_long())
        } else {
            match std::str::from_utf8(&line) {
                Ok(text) if text.trim().is_empty() => None,
                Ok(text) => server.handle_line(text.trim_end()),
                Err(_) => Some(planck_mcp::not_utf8()),
            }
        };
        if let Some(reply) = reply {
            writeln!(stdout, "{reply}").and_then(|()| stdout.flush()).map_err(|e| format!("writing output: {e}"))?;
        }
    }
}

/// `--open`'s file, as the server is given it: from the current folder, as every other file argument (a path given
/// to the server is from its root), and as it is (a name that isn't UTF-8 can't go through JSON, and a lossy one
/// could name another file).
fn open_path(file: &Path) -> Result<String, String> {
    let file = std::path::absolute(file).map_err(|e| format!("{}: {e}", file.display()))?;
    Ok(file.to_str().ok_or_else(|| format!("{}: --open takes a path that is UTF-8", file.display()))?.to_owned())
}

/// A new MCP session within the roots, with `open` opened in it: as a tool call through the protocol, so it runs
/// under the same last-resort guard as the agent's calls.
fn mcp_server(access: &planck_mcp::Access, open: Option<&str>) -> Result<planck_mcp::Server, String> {
    let mut server = planck_mcp::Server::new(access.clone());
    if let Some(file) = open {
        let call = serde_json::json!({ "jsonrpc": "2.0", "id": 0, "method": "tools/call", "params": { "name": "run_command",
            "arguments": { "id": "file.open", "params": { "path": file } } } });
        let reply = server.handle(&call).unwrap_or_default();
        if let Some(e) = reply["error"]["message"].as_str() {
            return Err(e.to_owned());
        }
        if reply["result"]["isError"] == true {
            return Err(reply["result"]["content"][0]["text"].as_str().unwrap_or("--open failed").to_owned());
        }
        // The agent never sees that reply: its first one names the file.
        server.forget_told();
    }
    Ok(server)
}

/// `mcp --listen`: MCP's Streamable HTTP, one connection after another, each carrying one request
/// ([`planck_mcp::http`]). A client's `initialize` starts a new session, with `--open`'s file opened in it.
fn mcp_http(access: &planck_mcp::Access, open: Option<&Path>, addr: std::net::SocketAddr, allow_remote: bool) -> Result<(), String> {
    if !addr.ip().is_loopback() && !allow_remote {
        return Err(format!(
            "{USAGE}{addr} is reachable from other machines, and the token would cross the network unencrypted; listen on 127.0.0.1 (an SSH tunnel reaches it), or add --allow-remote with TLS in front"
        ));
    }
    let token = std::env::var("PLANCK_MCP_TOKEN").map_err(|_| {
        format!(
            "{USAGE}--listen needs a token in the environment variable PLANCK_MCP_TOKEN (at least {} characters: openssl rand -hex 32)",
            planck_mcp::http::MIN_TOKEN
        )
    })?;
    planck_mcp::http::check_token(&token).map_err(|e| format!("{USAGE}PLANCK_MCP_TOKEN: {e}"))?;
    let open = open.map(open_path).transpose()?;
    // Checked now, so a file that doesn't open stops the start, as without --listen.
    mcp_server(access, open.as_deref())?;
    let listener = std::net::TcpListener::bind(addr).map_err(|e| format!("listening on {addr}: {e}"))?;
    let bound = listener.local_addr().map_err(|e| format!("listening on {addr}: {e}"))?;
    // On a loopback address only this machine's names (a page can't reach the server through DNS rebinding).
    let hosts = planck_mcp::http::local_hosts(bound);
    let roots = access.clone();
    let new_server: planck_mcp::http::NewServer = Box::new(move || mcp_server(&roots, open.as_deref()));
    let mut http = planck_mcp::http::Http::new(token, hosts, new_server).map_err(|e| format!("{USAGE}PLANCK_MCP_TOKEN: {e}"))?;
    eprintln!(
        "planck MCP server: listening on http://{bound}{}, reading from {}, writing to {}",
        planck_mcp::http::PATH,
        access.read_root().display(),
        access.write_root().display()
    );
    // Each connection is read and written on a thread of its own, within deadlines, and the requests handled here,
    // one after another, as the session is one.
    let gate = http.gate();
    let (requests, handled) = std::sync::mpsc::channel::<Job>();
    std::thread::Builder::new()
        .name("mcp-accept".to_owned())
        .spawn(move || accept(&listener, &gate, &requests))
        .map_err(|e| format!("starting the server's thread: {e}"))?;
    for job in handled {
        match job {
            Job::Request(req, reply) => {
                let _ = reply.send(http.handle(&req));
            }
            Job::Undelivered(session) => http.undelivered(&session),
        }
    }
    Ok(())
}

/// A request read, and where its response goes.
/// What a connection's thread hands the session's: a request read, and where its response goes; or the session
/// whose reply never reached its client.
enum Job {
    Request(planck_mcp::http::Request, std::sync::mpsc::Sender<planck_mcp::http::Response>),
    Undelivered(String),
}

/// The most connections `mcp --listen` holds open at once. When all are taken, a new one closes the oldest that
/// hasn't shown the token yet, so a client without it can't keep one with it out; only when every one has, the new
/// one is refused (`503`).
const MAX_CONNECTIONS: usize = 16;

/// How long a client has to send a request's head; checked (`Host`, `Origin`, the token) before the body is read.
const HEAD_DEADLINE: std::time::Duration = std::time::Duration::from_secs(10);

/// How long a client with the token has to send the body, and then to read the answer.
const CONNECTION_DEADLINE: std::time::Duration = std::time::Duration::from_secs(30);

/// The connections: those live (not closed by a newcomer), the threads still running (live or closed and ending),
/// and those live that haven't shown the token (oldest first).
#[derive(Default)]
struct Connections {
    live: std::collections::HashSet<u64>,
    threads: usize,
    unproven: std::collections::VecDeque<(u64, std::net::TcpStream)>,
}

/// A connection's place among [`Connections`], given back however its thread ends.
struct Slot {
    id: u64,
    all: std::sync::Arc<Shared>,
}

/// [`Connections`], and word of a thread ending (for a newcomer waiting while every thread is taken).
#[derive(Default)]
struct Shared {
    connections: std::sync::Mutex<Connections>,
    ended: std::sync::Condvar,
}

impl Shared {
    /// Nothing under the lock can panic; were it poisoned, the counts in it are still whole.
    fn lock(&self) -> std::sync::MutexGuard<'_, Connections> {
        self.connections.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
    }
}

impl Slot {
    /// The connection showed the token: no newcomer closes it any more. `false` when one already has (it was
    /// still among those that hadn't), so the request isn't run with no one to answer.
    fn proven(&self) -> bool {
        let mut c = self.all.lock();
        let before = c.unproven.len();
        c.unproven.retain(|(id, _)| *id != self.id);
        c.unproven.len() < before
    }
}

impl Drop for Slot {
    fn drop(&mut self) {
        let mut c = self.all.lock();
        c.threads = c.threads.saturating_sub(1);
        c.live.remove(&self.id);
        c.unproven.retain(|(id, _)| *id != self.id);
        drop(c);
        self.all.ended.notify_all();
    }
}

/// `mcp --listen`'s connections, each on a thread of its own ([`connection`]), at most [`MAX_CONNECTIONS`].
fn accept(listener: &std::net::TcpListener, gate: &planck_mcp::http::Gate, requests: &std::sync::mpsc::Sender<Job>) {
    use std::time::{Duration, Instant};
    let all = std::sync::Arc::new(Shared::default());
    // The threads telling newcomers the server is busy, at most MAX_CONNECTIONS (more are closed unanswered).
    let refusing = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let mut next = 0u64;
    for stream in listener.incoming() {
        let stream = match stream {
            Ok(stream) => stream,
            Err(e) => {
                // An error that repeats (out of file handles) doesn't spin.
                eprintln!("planck MCP server: accepting a connection: {e}");
                std::thread::sleep(Duration::from_millis(100));
                continue;
            }
        };
        next = next.wrapping_add(1);
        let admitted = {
            let mut c = all.lock();
            // Every thread taken, most by connections closed just now (a burst of them) whose threads end at once:
            // waited for a moment, so a client isn't refused for a pause the burst caused.
            if c.threads >= MAX_CONNECTIONS.saturating_mul(2) {
                c = all
                    .ended
                    .wait_timeout_while(c, Duration::from_secs(1), |c| c.threads >= MAX_CONNECTIONS.saturating_mul(2))
                    .map_or_else(|e| e.into_inner().0, |(c, _)| c);
            }
            let room = if c.threads >= MAX_CONNECTIONS.saturating_mul(2) {
                // Still all taken (by clients with the token, or threads that didn't end): refused.
                false
            } else if c.live.len() < MAX_CONNECTIONS {
                true
            } else if let Some((oldest_id, oldest)) = c.unproven.pop_front() {
                // No longer live; its thread finds the connection closed and ends at once.
                let _ = oldest.shutdown(std::net::Shutdown::Both);
                c.live.remove(&oldest_id);
                true
            } else {
                false
            };
            match stream.try_clone() {
                Ok(clone) if room => {
                    c.threads = c.threads.saturating_add(1);
                    c.live.insert(next);
                    c.unproven.push_back((next, clone));
                    true
                }
                _ => false,
            }
        };
        if !admitted {
            use std::sync::atomic::Ordering;
            // On a thread of its own, as the refusal waits for what the client still sends.
            if refusing.fetch_add(1, Ordering::SeqCst) < MAX_CONNECTIONS {
                let mine = refusing.clone();
                let started = std::thread::Builder::new().name("mcp-busy".to_owned()).spawn(move || {
                    refuse(stream, &planck_mcp::http::Response::busy(), Instant::now() + Duration::from_secs(1));
                    mine.fetch_sub(1, Ordering::SeqCst);
                });
                if started.is_ok() {
                    continue;
                }
            }
            refusing.fetch_sub(1, Ordering::SeqCst);
            continue;
        }
        let slot = Slot { id: next, all: all.clone() };
        let (gate, requests) = (gate.clone(), requests.clone());
        // A thread that can't start drops its slot, and with it the connection.
        let _ = std::thread::Builder::new().name("mcp-connection".to_owned()).spawn(move || connection(stream, &slot, &gate, &requests));
    }
}

/// One connection of `mcp --listen`: its head read within [`HEAD_DEADLINE`] and checked, the body and the answer
/// each within [`CONNECTION_DEADLINE`], the request handled on the session's thread.
fn connection(stream: std::net::TcpStream, slot: &Slot, gate: &planck_mcp::http::Gate, requests: &std::sync::mpsc::Sender<Job>) {
    use std::time::Instant;
    let Ok(write) = stream.try_clone() else { return };
    let mut read = std::io::BufReader::new(Deadline { stream, until: Instant::now() + HEAD_DEADLINE });
    let request = match planck_mcp::http::read_head(&mut read) {
        Ok(None) => return,
        Ok(Some(req)) => gate.admit(&req).map(|()| req),
        Err(refused) => Err(refused),
    };
    let request = request.and_then(|mut req| {
        if !slot.proven() {
            // Closed by a newcomer just before: no one is there to answer.
            return Err(planck_mcp::http::Response::busy());
        }
        read.get_mut().until = Instant::now() + CONNECTION_DEADLINE;
        if req.expects_continue() {
            use std::io::Write;
            let sent = write.try_clone().and_then(|stream| {
                let mut out = Deadline { stream, until: Instant::now() + CONNECTION_DEADLINE };
                out.write_all(b"HTTP/1.1 100 Continue\r\n\r\n").and_then(|()| out.flush())
            });
            if sent.is_err() {
                return Err(planck_mcp::http::Response::busy());
            }
        }
        planck_mcp::http::read_body(&mut read, &mut req).map(|()| req)
    });
    let mut session = None;
    let (response, refused) = match request {
        Ok(req) => {
            session = req.header("Mcp-Session-Id").map(str::to_owned);
            let (reply, answer) = std::sync::mpsc::channel();
            if requests.send(Job::Request(req, reply)).is_err() {
                return;
            }
            let Ok(response) = answer.recv() else { return };
            (response, false)
        }
        Err(refused) => (refused, true),
    };
    if refused {
        refuse(write, &response, Instant::now() + std::time::Duration::from_secs(2));
        return;
    }
    // A client that has left (closed the connection, or ended its sending side: it no longer waits, as a server
    // in front such as nginx takes it) would never read the reply, though writing it would seem to work (into
    // the system's buffer): looked for first.
    let lost = if gone(&write) {
        true
    } else {
        let mut out = std::io::BufWriter::new(Deadline { stream: write, until: Instant::now() + CONNECTION_DEADLINE });
        response.write_to(&mut out).inspect_err(|e| eprintln!("planck MCP server: writing a response: {e}")).is_err()
    };
    // What the reply said (the open file it named) didn't reach the agent: the next one says it again.
    // Queued before it is said and before the connection closes, so no request sent after either overtakes it.
    if lost && let Some(session) = session {
        let _ = requests.send(Job::Undelivered(session));
        eprintln!("planck MCP server: a reply never reached its client; the next one names the open file again");
    }
}

/// The client has closed its side or reset the connection (its whole request has been read, so an end of input
/// now means it left), looked for without waiting.
fn gone(stream: &std::net::TcpStream) -> bool {
    if stream.set_nonblocking(true).is_err() {
        return false;
    }
    let mut byte = [0u8; 1];
    let gone = match stream.peek(&mut byte) {
        Ok(n) => n == 0,
        Err(e) => matches!(e.kind(), std::io::ErrorKind::ConnectionReset | std::io::ErrorKind::ConnectionAborted | std::io::ErrorKind::BrokenPipe),
    };
    // Left waiting without blocking, a larger reply would be cut off: counted as one that can't be delivered.
    gone || stream.set_nonblocking(false).is_err()
}

/// Writes a refusal, then reads and passes over what the client still sends until `until`, so closing doesn't
/// reset the connection before the client has read the refusal.
fn refuse(stream: std::net::TcpStream, response: &planck_mcp::http::Response, until: std::time::Instant) {
    use std::io::Read;
    let mut out = std::io::BufWriter::new(Deadline { stream, until });
    if response.write_to(&mut out).is_err() {
        return;
    }
    let Ok(out) = out.into_inner() else { return };
    let _ = out.stream.shutdown(std::net::Shutdown::Write);
    let mut rest = out;
    let _ = std::io::copy(&mut (&mut rest).take(u64::try_from(planck_mcp::MAX_MESSAGE).unwrap_or(u64::MAX).saturating_mul(2)), &mut std::io::sink());
}

/// A connection whose reads and writes all end by `until`: each waits at most for what time is left.
struct Deadline {
    stream: std::net::TcpStream,
    until: std::time::Instant,
}

impl Deadline {
    fn left(&self) -> std::io::Result<std::time::Duration> {
        let left = self.until.saturating_duration_since(std::time::Instant::now());
        if left.is_zero() { Err(std::io::Error::new(std::io::ErrorKind::TimedOut, "the connection's time is up")) } else { Ok(left) }
    }
}

impl std::io::Read for Deadline {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        self.stream.set_read_timeout(Some(self.left()?))?;
        self.stream.read(buf)
    }
}

impl std::io::Write for Deadline {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        self.stream.set_write_timeout(Some(self.left()?))?;
        self.stream.write(buf)
    }

    fn flush(&mut self) -> std::io::Result<()> {
        self.stream.flush()
    }
}

/// Starts an error from [`run`] that is a usage error (exit 2), not a failure: options that make sense only with
/// what the file holds. Not shown.
const USAGE: &str = "\u{1}usage\u{1}";

/// The comparison as lines of text: the pixels compared, each target, and the pixel that differs most.
fn comparison_text(c: &planck_thermogram::compare::Comparison) -> String {
    let mut out = format!("compared  {} of {}×{} pixels", c.compared, c.width, c.height);
    if !c.complete() {
        out += &format!(" (NOT ALL: {} with a temperature in the reference only, {} here only)", c.only_in_reference, c.only_here);
    }
    for (t, v, ok) in c.against_targets() {
        let shown = if t.name == "mean bias" { format!("{v:+.4}") } else { format!("{v:.4}") };
        let limit = format!("{} K", t.limit_k);
        out += &format!("\n{:<24}{shown:>10} K   target ≤ {limit:<7} {}", t.name, if ok { "met" } else { "NOT MET" });
    }
    if let Some(w) = c.worst {
        out += &format!("\nlargest at ({}, {}): {:.3} °C here, {:.3} °C in the reference", w.x, w.y, w.celsius, w.reference_celsius);
    }
    out
}

/// A session with `path` open (its folder is not listed), its analysis applied (the one saved next to it, or
/// `--analysis`), then the parameters given. A saved analysis that can't be applied is an error: the numbers would
/// not be the ones saved.
fn load(path: &Path, params: &Params) -> Result<Session, String> {
    load_with(path, params, true)
}

/// `strict` false (`run`): a saved analysis that can't be applied is said on stderr and the file opens without it,
/// so a script can write over it (`analysis.save` with replace).
fn load_with(path: &Path, params: &Params, strict: bool) -> Result<Session, String> {
    let mut s = Session::default();
    s.set_read_sidecars(!params.saved.no_analysis && params.saved.analysis.is_none());
    if let Some(p) = &params.saved.project {
        // A sensor log the project names that doesn't load: said, and the files open without it.
        let note = s.use_project(p)?;
        if let Some(why) = note.strip_prefix("; ").filter(|n| n.starts_with("the project's sensor log not loaded: ")) {
            eprintln!("warning: {why}");
        }
    }
    s.open(path, false).map_err(|e| e.to_string())?;
    kept_pair_warning(&s);
    if let Some(p) = &params.saved.project
        && s.project().is_none()
    {
        return Err(format!("{} is not in {}", planck_engine::file_name(path), planck_engine::file_name(p)));
    }
    if let planck_engine::analysis::SidecarState::Refused(why) = s.sidecar_state() {
        let (side, retry) = match s.project() {
            Some(p) => (format!("the analysis in {}", planck_engine::file_name(p)), "--no-analysis instead of --project opens the file without it"),
            None => (planck_engine::file_name(&planck_engine::analysis::sidecar_path(path)), "--no-analysis opens the file without it"),
        };
        if strict {
            return Err(format!("{side} not applied: {why} ({retry})"));
        }
        eprintln!("warning: {side} not applied: {why}");
    }
    // --analysis stands for this file's own only: a pair it keeps opens with the file compared's own analysis.
    s.set_read_sidecars(!params.saved.no_analysis);
    if let Some(a) = &params.saved.analysis {
        match s.apply_analysis_file(a) {
            Ok(_) => kept_pair_warning(&s),
            Err(e) if !strict => eprintln!("warning: {e}"),
            Err(e) => return Err(e),
        }
    }
    params.apply(&mut s)?;
    Ok(s)
}

/// What became of the pair an analysis keeps (`compare.keep`), said on stderr when it wasn't compared as kept or
/// opening it said more: an export without the comparison's columns is then told apart from one with them.
fn kept_pair_warning(s: &Session) {
    if let Some(note) = s.kept_pair_note() {
        eprintln!("warning: {note}");
    }
}

/// The open thermogram and its working measurements.
fn doc(s: &Session) -> Result<&planck_engine::Doc, String> {
    s.doc().ok_or_else(|| "no file is open".to_owned())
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
    /// With --histogram: the histogram of all the image's temperatures (`null` for none).
    #[serde(skip_serializing_if = "Option::is_none")]
    histogram_celsius: Option<Option<Histogram>>,
    /// The temperature differences (with --difference, or from the file's saved analysis).
    #[serde(skip_serializing_if = "Vec::is_empty")]
    differences: Vec<DifferenceReport>,
    /// The formulas (with --formula, or from the file's saved analysis).
    #[serde(skip_serializing_if = "Vec::is_empty")]
    formulas: Vec<FormulaReport>,
    /// The unit their temperatures count in (with --unit): "celsius", "fahrenheit" or "kelvin".
    #[serde(skip_serializing_if = "Option::is_none")]
    formula_unit: Option<&'static str>,
    /// The alarm thresholds (with --alarm, or from the file's saved analysis), as the JSON export writes them:
    /// limits in °C, or in `on`'s unit (fRsi, or K for `insideDifference`), and each measurement's verdict (`null` where the threshold does not check it).
    #[serde(skip_serializing_if = "Option::is_none")]
    thresholds: Option<serde_json::Value>,
    /// The emissivity mask (from the file's saved analysis): each region's name, shape and parameters.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    mask: Vec<MaskReport>,
    /// The emissivity image (from the file's saved analysis): the file it came from, its size, how many pixels it
    /// gives an emissivity and their range.
    #[serde(skip_serializing_if = "Option::is_none")]
    emissivity_image: Option<EmissivityImageReport>,
    /// The inside climate (from the file's saved analysis): air °C, humidity %, its dew point °C (null below the
    /// formula's range), the outside air °C, the minimum fRsi and when a surface is at risk (each measurement's share
    /// at risk is its `at_risk`).
    #[serde(skip_serializing_if = "Option::is_none")]
    climate: Option<serde_json::Value>,
    /// The standard uncertainties assumed for the parameters, with --u-….
    #[serde(skip_serializing_if = "Option::is_none")]
    uncertainties: Option<Uncertainties>,
    /// The measurements' scale, as the JSON export writes it: the field of view, the object distance and the
    /// pixel's width on the object (m), each from the file, a parameter or --size; or why there is none (only when
    /// there is one, or --size or the saved analysis gives one by hand).
    #[serde(skip_serializing_if = "Option::is_none")]
    size: Option<serde_json::Value>,
}

/// A temperature difference: measurement `a`'s `of_a` less `b`'s `of_b`, kelvin (`null` where a side has none).
#[derive(Serialize)]
struct DifferenceReport {
    a: String,
    of_a: Stat,
    b: String,
    of_b: Stat,
    kelvin: Option<f32>,
}

/// A formula: its name, its text with the measurements' names, and its value (`null` where it has none).
#[derive(Serialize)]
struct FormulaReport {
    name: String,
    formula: String,
    value: Option<f64>,
}

/// The emissivity image, as `inspect --json` reports it (its values are in the saved analysis).
#[derive(Serialize)]
struct EmissivityImageReport {
    name: String,
    width: usize,
    height: usize,
    pixels: usize,
    min: Option<f32>,
    max: Option<f32>,
}

/// A region of the emissivity mask, as `inspect --json` reports it.
#[derive(Serialize)]
struct MaskReport {
    name: String,
    shape: planck_thermogram::Shape,
    parameters: Option<planck_thermogram::RegionParameters>,
}

#[derive(Serialize)]
struct MeasurementReport {
    label: String,
    shape: planck_thermogram::Shape,
    celsius: Option<planck_thermogram::measure::Reading>,
    /// Its own parameters, which it is read with instead of the image's (only when it has any).
    #[serde(skip_serializing_if = "Option::is_none")]
    parameters: Option<planck_thermogram::RegionParameters>,
    /// The parameters its reading is worked out with and where each comes from (the file's, changed, or local),
    /// and the measurements whose local parameters part of it is read with; none where the file holds finished
    /// temperatures.
    #[serde(skip_serializing_if = "Option::is_none")]
    read_with: Option<planck_engine::provenance::Provenance>,
    /// With --u-…: the reading's standard uncertainties (k = 1), propagated from the uncertainties given; `null`
    /// where unknown (a moved parameter leaves a pixel it reads without a temperature both ways).
    #[serde(skip_serializing_if = "Option::is_none")]
    uncertainty: Option<Option<ReadingBudget>>,
    /// With --histogram: the histogram of the temperatures it reads (`null` for none).
    #[serde(skip_serializing_if = "Option::is_none")]
    histogram: Option<Option<Histogram>>,
    /// Its length (m) or area (m²) on the object, or a spot's pixel width, with the distance it is worked out at
    /// (only where there is a scale).
    #[serde(skip_serializing_if = "Option::is_none")]
    size: Option<serde_json::Value>,
    /// Its share at risk of mould or condensation, % (only with the saved analysis's inside climate).
    #[serde(skip_serializing_if = "Option::is_none")]
    at_risk: Option<f64>,
}

fn run(command: Command) -> Result<String, String> {
    match command {
        Command::Inspect {
            file,
            params,
            u,
            spots,
            boxes,
            lines,
            polylines,
            ellipses,
            polygons,
            renames,
            differences,
            formulas,
            alarms,
            size,
            unit,
            histogram,
            json: as_json,
        } => {
            let bins = histogram.map(usize::from);
            let mut s = load(&file, &params)?;
            u.apply(&mut s)?;
            if let Some(z) = size {
                s.set_size(z.fov.map(Some), z.distance.map(Some)).map_err(|e| format!("can't take the size: {e}"))?;
            }
            // Added after the file's own, named as given or like the viewer names them.
            let added: Vec<(Option<String>, Shape)> =
                spots.into_iter().chain(boxes).chain(lines).chain(polylines).chain(ellipses).chain(polygons).collect();
            s.add_measurements(&added)?;
            // Then renames, of the file's measurements or added ones, in the order given.
            for (old, new) in renames {
                let i = s.find_measurement(&old)?;
                s.rename_measurement(i, &new).map_err(|e| format!("can't rename {old:?}: {e}"))?;
            }
            for given in differences {
                difference_sides(&s, &given)
                    .and_then(|(a, b)| s.add_difference(a, b))
                    .map_err(|e| format!("can't take the difference {given:?}: {e}"))?;
            }
            s.set_unit(unit);
            for given in formulas {
                let (name, text) = formula_parts(&given);
                s.add_formula(name, text).map_err(|e| format!("can't work out the formula {given:?}: {e}"))?;
            }
            for a in alarms {
                alarm_change(&s, &a).and_then(|c| s.add_threshold(c)).map_err(|e| format!("can't check the alarm {:?}: {e}", a.given))?;
            }
            // Only what is printed is worked out (histograms read every pixel).
            if !as_json {
                return Ok(inspect_text(&s, bins));
            }
            let d = doc(&s)?;
            let t = &d.t;
            let readings = s.readings();
            let provenances = s.provenances();
            let uncertain = d.propagation.is_some() || readings.iter().any(|r| r.1.is_some());
            let sizes = s.sizes();
            let at_risk = s.risk_shares();
            let scale = s.scale().ok_or("no file is open")?;
            // As the measurements export: each measurement's (null where it has none) and the scale, when any has one.
            let sized = sizes.iter().any(Result::is_ok);
            let report = Inspect {
                format: t.format,
                width: t.width(),
                height: t.height(),
                radiometric: t.is_radiometric(),
                // The picture's: local parameters where measurements have them.
                stats_celsius: s.picture_stats(),
                visible_photo: t.visible.as_ref().map(|p| (p.width(), p.height())),
                metadata: &t.metadata,
                measurements: d
                    .measurements
                    .iter()
                    .zip(readings.iter())
                    .zip(sizes.iter())
                    .enumerate()
                    .map(|(i, ((m, (celsius, budget)), size))| MeasurementReport {
                        label: m.display_label(),
                        shape: m.shape.clone(),
                        celsius: *celsius,
                        parameters: m.parameters,
                        read_with: provenances.get(i).cloned().flatten(),
                        // Where uncertainties are propagated (the image's, or this measurement's own): its budget,
                        // `null` where it has none.
                        uncertainty: (uncertain && celsius.is_some()).then(|| budget.clone()),
                        histogram: bins.map(|b| s.read_by(m).and_then(|t| m.histogram(&t, b))),
                        size: sized.then(|| planck_engine::size::size_json(size)),
                        at_risk: at_risk.get(i).copied().flatten(),
                    })
                    .collect(),
                histogram_celsius: bins.map(|b| s.histogram(None, b).map(|h| (*h).clone())),
                differences: s
                    .differences()
                    .into_iter()
                    .map(|(diff, v)| {
                        let name = |i: usize| d.measurements.get(i).map(planck_thermogram::measure::Measurement::display_label).unwrap_or_default();
                        DifferenceReport { a: name(diff.a.index), of_a: diff.a.stat, b: name(diff.b.index), of_b: diff.b.stat, kelvin: v }
                    })
                    .collect(),
                formulas: s.formulas().into_iter().map(|f| FormulaReport { name: f.name, formula: f.text, value: f.value }).collect(),
                formula_unit: s.doc().is_some_and(|d| !d.formulas.is_empty()).then(|| planck_engine::stats::unit_name(unit)),
                thresholds: Some(s.alarms()).filter(|a| !a.is_empty()).map(|a| planck_engine::thresholds::export_json(&a)),
                mask: d.mask.iter().map(|m| MaskReport { name: m.label.clone(), shape: m.shape.clone(), parameters: m.parameters }).collect(),
                emissivity_image: d.emissivity.as_ref().map(|e| {
                    let range = e.image.range();
                    EmissivityImageReport {
                        name: e.name.clone(),
                        width: e.image.width,
                        height: e.image.height,
                        pixels: e.image.given(),
                        min: range.map(|r| r.0),
                        max: range.map(|r| r.1),
                    }
                }),
                climate: s.building().map(|b| planck_engine::climate::inspect_json(&b, s.risk_shown(), s.climate_from())),
                uncertainties: u.uncertainties(),
                size: (sized || scale.is_ok() || !d.size.is_empty()).then(|| planck_engine::size::scale_json(&scale, &d.size)),
            };
            json(&report)
        }
        Command::At { file, x, y, params, u, unit, json: as_json } => {
            let mut s = load(&file, &params)?;
            u.apply(&mut s)?;
            let t = &doc(&s)?.t;
            if x >= t.width() || y >= t.height() {
                return Err(format!("pixel ({x}, {y}) is outside the {}×{} image", t.width(), t.height()));
            }
            // What is shown there: read with a measurement's local parameters inside it.
            let c = s.temperature_at(x, y).ok_or_else(|| format!("no temperature at ({x}, {y})"))?;
            // With --u-…: the budget, or `None` where a moved input leaves the pixel without a temperature both ways.
            let budget = match (s.uncertainty_at(x, y), doc(&s)?.propagation.is_some()) {
                (Some(b), _) => Some(Some(b)),
                (None, true) => Some(None),
                (None, false) => None,
            };
            if as_json {
                #[derive(Serialize)]
                struct At {
                    x: usize,
                    y: usize,
                    celsius: f32,
                    value: f32,
                    unit: Unit,
                    raw: Option<u16>,
                    /// The standard uncertainty (k = 1) and its budget, kelvin, with --u-…; `null` where unknown.
                    #[serde(skip_serializing_if = "Option::is_none")]
                    uncertainty: Option<Option<Budget>>,
                    /// The measurement whose local parameters read this pixel (the one listed last where several
                    /// cover it); absent where the image's parameters read it.
                    #[serde(skip_serializing_if = "Option::is_none")]
                    local_parameters_of: Option<String>,
                    /// The emissivity mask's region that reads this pixel; absent where none does.
                    #[serde(skip_serializing_if = "Option::is_none")]
                    mask: Option<String>,
                    /// The emissivity the emissivity image gives this pixel, where that reads it; absent elsewhere.
                    #[serde(skip_serializing_if = "Option::is_none")]
                    emissivity_image: Option<f32>,
                    /// The inside air's relative humidity (%) at this pixel's surface, with the saved analysis's
                    /// climate; absent without one.
                    #[serde(skip_serializing_if = "Option::is_none")]
                    surface_humidity: Option<f64>,
                    /// This pixel's temperature factor, with the saved analysis's outside temperature; absent without
                    /// one.
                    #[serde(skip_serializing_if = "Option::is_none")]
                    frsi: Option<f64>,
                    /// For a panorama planck stitched, the frame that measured this pixel; absent elsewhere.
                    #[serde(skip_serializing_if = "Option::is_none")]
                    panorama_frame: Option<String>,
                }
                let (local_parameters_of, mask) = (s.local_parameters_at(x, y), s.mask_at(x, y));
                let emissivity_image = s.emissivity_image_at(x, y);
                let surface_humidity = s.surface_humidity_at(x, y);
                json(&At {
                    x,
                    y,
                    celsius: c,
                    value: unit.from_celsius(c),
                    unit,
                    raw: t.raw_at(x, y),
                    uncertainty: budget,
                    local_parameters_of,
                    mask,
                    emissivity_image,
                    surface_humidity,
                    frsi: s.frsi_at(x, y),
                    panorama_frame: t.panorama_frame_at(x, y).map(str::to_owned),
                })
            } else {
                let text = match budget {
                    Some(Some(b)) => format!("{} {}\n{}", unit.format(Some(c)), plus_minus(b.combined_k, unit), budget_text(&b, unit)),
                    Some(None) => format!("{} ± unknown (a moved parameter leaves this pixel without a temperature)", unit.format(Some(c))),
                    None => unit.format(Some(c)),
                };
                let text = match (s.local_parameters_at(x, y), s.mask_at(x, y)) {
                    (Some(n), _) => format!("{text}\nread with the local parameters of {n}"),
                    (None, Some(n)) => format!("{text}\nread with the mask's region {n}"),
                    (None, None) => match s.emissivity_image_at(x, y) {
                        Some(e) => format!("{text}\nread with the emissivity image's {e:.3}"),
                        None => text,
                    },
                };
                let text = match s.surface_humidity_at(x, y) {
                    Some(h) => format!("{text}\nsurface humidity {h:.0} % with the inside climate"),
                    None => text,
                };
                let text = match s.frsi_at(x, y) {
                    Some(f) => format!("{text}\nfRsi {f:.2} with the outside temperature"),
                    None => text,
                };
                Ok(match t.panorama_frame_at(x, y) {
                    Some(f) => format!("{text}\nmeasured by frame {f}"),
                    None => text,
                })
            }
        }
        Command::Thumbnail { file, output, palette: pal } => {
            // As the folder strip shows it: the file as read, without a saved analysis.
            let s = load(&file, &Params { saved: Saved { no_analysis: true, analysis: None, project: None }, ..Params::default() })?;
            let (w, h, rgba) = planck_engine::thumbs::render(&doc(&s)?.t, pal).ok_or("the file has no temperatures to show")?;
            // As every export: never over a saved analysis or a camera's thermogram, whatever its name.
            s.refuse_input(&output)?;
            planck_thermogram::palette::save_rgba(w, h, rgba, &output).map_err(|e| e.to_string())?;
            Ok(String::new())
        }
        Command::Render {
            file,
            output,
            palette: pal,
            mode,
            edges,
            smooth,
            alignment,
            min,
            max,
            steps,
            breaks,
            transparent_below,
            transparent_above,
            isotherm,
            isotherm_colour,
            params,
        } => {
            let mut s = load(&file, &params)?;
            // A saved analysis applied: what it set stays where no option says otherwise.
            let analysed = s.sidecar_state() == planck_engine::analysis::SidecarState::Applied || params.saved.analysis.is_some();
            let saved = *s.view();
            let saved_range = (analysed && !saved.auto_range).then_some(saved.range);
            let d = doc(&s)?;
            // The range of the temperatures shown (local parameters where measurements have them).
            let (lo, hi) = match (mode, s.picture_stats(), saved_range) {
                (Mode::Visible, ..) => (0.0, 1.0),
                (_, _, Some((l, h))) => (min.unwrap_or(l), max.unwrap_or(h)),
                (_, Some(stats), None) => (min.unwrap_or(stats.min), max.unwrap_or(stats.max)),
                (_, None, None) => return Err("the file has no temperatures to render".to_owned()),
            };
            // A saved range may run downwards (as the viewer allows); one given by options rises.
            let fine = if saved_range.is_some() && min.is_none() && max.is_none() { (hi - lo).abs() > f32::EPSILON } else { lo < hi };
            if !(lo.is_finite() && hi.is_finite() && fine) {
                return Err(format!("range {lo} to {hi} °C is empty"));
            }
            let needs_photo = mode == Mode::Overlay || edges > 0.0;
            if needs_photo && d.stored_geometry.is_none() {
                return Err("overlay and edges need a visible photo with alignment data".to_owned());
            }
            if mode == Mode::Visible && d.t.visible.is_none() {
                return Err(planck_thermogram::Error::Unsupported("this file has no visible photo".to_owned()).to_string());
            }
            if let Some(pal) = pal.or((!analysed).then_some(Palette::Camera)) {
                s.set_palette(pal);
            }
            s.set_mode(mode)?;
            s.set_edges(edges / 100.0)?;
            s.set_interpolate(smooth);
            s.set_range(lo, hi)?;
            if let Some(n) = steps {
                // Even bands, as the option says: breaks a saved analysis placed go first.
                s.set_colours(0)?;
                s.set_colours(usize::from(n))?;
            }
            if !breaks.is_empty() {
                s.set_breaks(&breaks)?;
            }
            // Either threshold given: the pair is the options' (half of it saved could leave nothing).
            let (below, above) = if analysed && transparent_below.is_none() && transparent_above.is_none() {
                (saved.below, saved.above)
            } else {
                (transparent_below, transparent_above)
            };
            s.set_transparent(below, above)?;
            // Given: the options' band, in the colour given, else a saved one's, else green; not given: a saved one,
            // in the colour given.
            let saved_iso = saved.isotherm.filter(|_| analysed);
            let colour = isotherm_colour.or(saved_iso.map(|i| i.colour)).unwrap_or(planck_thermogram::palette::Isotherm::COLOUR);
            let band = isotherm.or(saved_iso.map(|i| (i.from, i.to)));
            if isotherm_colour.is_some() && band.is_none() {
                return Err(format!("{USAGE}--isotherm-colour needs --isotherm (or a saved analysis with an isotherm)"));
            }
            s.set_isotherm(band.map(|(from, to)| planck_thermogram::palette::Isotherm { from, to, colour }))?;
            s.set_auto_align(!alignment.stored_alignment && (!analysed || saved.auto_align));
            let (dx, dy) = alignment.shift.unwrap_or(if analysed { saved.shift } else { (0.0, 0.0) });
            s.set_shift(dx, dy)?;
            // The automatic fit, when the photo is used; without a clearly better fit the stored alignment stays.
            if needs_photo && s.view().auto_align {
                let _ = s.fit_now();
            }
            s.export_render(&output)?;
            Ok(String::new())
        }
        Command::Align { file, json: as_json, saved } => {
            let mut s = load(&file, &Params { saved, ..Params::default() })?;
            let stored = doc(&s)?.stored_geometry.ok_or("the file has no visible photo with alignment data")?;
            let fit = s.fit_now()?;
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
        Command::Profile { file, path, name, output, params, json: as_json } => {
            let mut s = load(&file, &params)?;
            let i = match (path, name) {
                (Some(path), _) => {
                    s.add_measurements(&[(None, path)])?;
                    doc(&s)?.measurements.len().saturating_sub(1)
                }
                (None, Some(name)) => s.find_measurement(&name)?,
                (None, None) => return Err("give --path or --name".to_owned()),
            };
            if let Some(output) = output {
                return s.export_profile(i, &output).map(|_| String::new());
            }
            if as_json {
                #[derive(Serialize)]
                struct Profile {
                    label: String,
                    celsius: Option<planck_thermogram::measure::Reading>,
                    samples: Vec<planck_thermogram::measure::Sample>,
                }
                let d = doc(&s)?;
                let m = d.measurements.get(i).ok_or("no such measurement")?;
                json(&Profile { label: m.display_label(), celsius: s.readings().get(i).and_then(|r| r.0), samples: s.profile(i)? })
            } else {
                let csv = String::from_utf8(s.profile_csv(i)?).map_err(|e| e.to_string())?;
                Ok(csv.trim_end().to_owned())
            }
        }
        Command::Stitch { files, output, fov, min_overlap, refine_fov, distortion, estimate_distortion, json: as_json } => {
            let mut s = Session::default();
            s.stitch(&files, &output, planck_thermogram::stitch::Options { fov_deg: fov, min_overlap, refine_fov, distortion, estimate_distortion })?;
            while s.poll() {
                std::thread::sleep(std::time::Duration::from_millis(5));
            }
            if let Some(e) = s.status.strip_prefix("error: ") {
                return Err(e.to_owned());
            }
            let report = s.stitch_report().ok_or("stitching gave no result")?;
            if as_json {
                return json(report);
            }
            let mut out = vec![s.status.clone()];
            out.push(format!(
                "{:.4}° per pixel; {}",
                report.degrees_per_pixel,
                if report.full_circle { "all the way round" } else { "not all the way round" }
            ));
            for f in &report.frames {
                out.push(format!(
                    "frame {}: yaw {:.2}°, pitch {:.2}°, roll {:.2}° (field of view {:.1}°)",
                    f.name, f.yaw_deg, f.pitch_deg, f.roll_deg, f.fov_deg
                ));
            }
            let name = |i: usize| files.get(i).map(|p| planck_engine::file_name(p)).unwrap_or_default();
            for p in report.pairs.iter().filter(|p| p.accepted) {
                let d = p.disagreement.map(|d| format!(", differ by {:.2} K (median), {:.2} K (95 %)", d.median_k, d.p95_k)).unwrap_or_default();
                out.push(format!("joined {} and {}: agreement {:.2}, overlap {:.0} %{d}", name(p.a), name(p.b), p.score, p.overlap * 100.0));
            }
            let tried = report.pairs.iter().filter(|p| !p.accepted).count();
            if tried > 0 {
                out.push(format!("{tried} other pairs tried and not joined (--json lists them)"));
            }
            out.extend(report.notes.iter().map(|n| format!("note: {n}")));
            Ok(out.join("\n"))
        }
        Command::Compare { file, reference, csv_unit, params, check, json: as_json } => {
            let s = load(&file, &params)?;
            let c = s.compare(&reference, csv_unit)?;
            let out = if as_json {
                #[derive(Serialize)]
                struct Target {
                    name: &'static str,
                    value_k: f64,
                    limit_k: f64,
                    met: bool,
                }
                #[derive(Serialize)]
                struct Out<'a> {
                    #[serde(flatten)]
                    comparison: &'a planck_thermogram::compare::Comparison,
                    targets: Vec<Target>,
                    complete: bool,
                    all_met: bool,
                }
                let targets =
                    c.against_targets().iter().map(|(t, v, ok)| Target { name: t.name, value_k: *v, limit_k: t.limit_k, met: *ok }).collect();
                json(&Out { comparison: &c, targets, complete: c.complete(), all_met: c.meets_targets() })?
            } else {
                comparison_text(&c)
            };
            if check && !c.meets_targets() {
                println!("{out}");
                return Err("not every target is met".to_owned());
            }
            Ok(out)
        }
        Command::Export { file, output, separator, uncertainty, measurements, params, u } => {
            let mut s = load(&file, &params)?;
            u.apply(&mut s)?;
            if measurements {
                let format = planck_engine::stats::StatsFormat::by_name(&output).map(|f| match (f, separator) {
                    (planck_engine::stats::StatsFormat::Csv(_), Some(sep)) => planck_engine::stats::StatsFormat::Csv(sep),
                    (f, _) => f,
                });
                s.export_measurements(&output, format)?;
            } else if uncertainty {
                s.export_uncertainty(&output)?;
            } else {
                s.export_temperatures(&output, separator.map(planck_engine::TemperatureFormat::Csv))?;
            }
            Ok(String::new())
        }
        Command::Report { file, output, template, paper, landscape, notes, dpi, text_scale, fit, params, u } => {
            let mut s = load(&file, &params)?;
            u.apply(&mut s)?;
            if let Some(t) = template {
                s.load_report_template(&t)?;
            }
            // The paper, the fit and the resolution checked together: the page changed at the fewest dpi (any page is
            // small enough there), then the resolution asked for, else the layout's, checked for the page it ends as.
            let resize = paper.is_some() || landscape || fit.is_some();
            let dpi = dpi.or_else(|| resize.then(|| s.report_layout().map(|l| l.dpi)).flatten());
            if resize {
                s.set_report_dpi(planck_engine::report::MIN_DPI)?;
            }
            if paper.is_some() || landscape {
                let layout = s.report_layout().ok_or("no file is open")?;
                let orientation = if landscape { planck_engine::report::Orientation::Landscape } else { layout.orientation };
                s.set_report_paper(paper.unwrap_or(layout.paper), orientation)?;
            }
            if let Some(m) = fit {
                s.fit_report_page(m)?;
            }
            if let Some(d) = dpi {
                s.set_report_dpi(d)?;
            }
            if let Some(n) = notes {
                s.set_notes(&n)?;
            }
            if let Some(t) = text_scale {
                s.set_report_text_scale(t, None)?;
            }
            s.export_report(&output)?;
            Ok(String::new())
        }
        Command::Run { file, cmds, json: as_json, saved } => {
            let mut s = load_with(&file, &Params { saved, ..Params::default() }, false)?;
            #[derive(Serialize)]
            struct Outcome {
                id: String,
                message: String,
            }
            let mut done = Vec::new();
            let report = |done: &[Outcome]| -> Result<String, String> {
                if as_json {
                    json(&done)
                } else {
                    Ok(done.iter().map(|o| o.message.as_str()).filter(|m| !m.is_empty()).collect::<Vec<_>>().join("\n"))
                }
            };
            let mut cmds = cmds.into_iter().peekable();
            while let Some((id, params)) = cmds.next() {
                s.status.clear();
                let generation = s.generation();
                let browse = matches!(id.as_str(), "file.next" | "file.previous");
                let outcome = s.run(&id, &params).and_then(|mut message| {
                    // Background work a command starts (browsing the folder, the parallax fit) finishes before the
                    // next command, unless that one stops the search.
                    let stopping = cmds.peek().is_some_and(|(next, _)| next == "file.stopSearch");
                    let settle = |s: &mut Session| {
                        while s.poll() {
                            std::thread::sleep(std::time::Duration::from_millis(5));
                        }
                    };
                    if !stopping {
                        settle(&mut s);
                    }
                    // A search that paused at its limit (many other files) goes on, as pressing again would; one that
                    // failed (the folder became unreadable) keeps its place for a retry, so it ends the loop.
                    let delta = if id == "file.previous" { -1 } else { 1 };
                    while browse && !stopping && s.generation() == generation && s.search_paused(delta) && !s.status.starts_with("error: ") {
                        s.step(delta)?;
                        settle(&mut s);
                    }
                    if let Some(e) = s.status.strip_prefix("error: ") {
                        return Err(e.to_owned());
                    }
                    // Taken whatever the message, so it is never told again by a later command.
                    let stitched = s.take_stitch_news().is_some();
                    if message.is_empty() {
                        message = std::mem::take(&mut s.status);
                    } else if stitched && !s.status.is_empty() {
                        // Stitching started ("Stitching 12 frames…") and, waited for, ended: how is said too (the
                        // panorama written, and opened or why not).
                        message = format!("{message}\n{}", std::mem::take(&mut s.status));
                    }
                    // Browsing that found no other file fails: later commands would act on the wrong file.
                    if browse && !stopping && s.generation() == generation {
                        return Err(message);
                    }
                    Ok(message)
                });
                match outcome {
                    Ok(message) => done.push(Outcome { id, message }),
                    // What ran before (files written) is reported, then the failure.
                    Err(e) => {
                        if !done.is_empty() {
                            println!("{}", report(&done)?);
                        }
                        return Err(format!("{id}: {e}"));
                    }
                }
            }
            report(&done)
        }
        Command::Mcp { read_root, write_root, open, listen, allow_remote } => {
            let here = std::env::current_dir().ok();
            let spelled = std::env::var_os("PWD").map(PathBuf::from);
            let access = mcp_roots(read_root, write_root, here.as_deref(), home().as_deref(), spelled.as_deref())?;
            match listen {
                None => mcp(&access, open.as_deref()),
                Some(addr) => mcp_http(&access, open.as_deref(), addr, allow_remote),
            }
            .map(|()| String::new())
        }
        Command::Commands { json: as_json } => {
            #[derive(Serialize)]
            struct Spec {
                id: &'static str,
                label: &'static str,
                location: &'static str,
                shortcut: Option<&'static str>,
                params: &'static str,
            }
            let specs: Vec<Spec> = planck_engine::commands()
                .iter()
                .map(|c| Spec { id: c.id, label: c.label, location: c.location, shortcut: c.shortcut, params: c.params })
                .collect();
            if as_json {
                json(&specs)
            } else {
                Ok(specs
                    .iter()
                    .map(|c| if c.params.is_empty() { format!("{}  {}", c.id, c.label) } else { format!("{}  {}  ({})", c.id, c.label, c.params) })
                    .collect::<Vec<_>>()
                    .join("\n"))
            }
        }
    }
}

/// A temperature's standard uncertainty in `unit`'s degrees (kelvin for °C and K).
fn plus_minus(kelvin: f64, unit: Unit) -> String {
    #[allow(clippy::cast_possible_truncation)] // uncertainties fit f32
    let v = unit.span_from_celsius(kelvin as f32);
    let d = planck_thermogram::uncertainty::decimals(f64::from(v));
    format!("± {v:.d$} {}", if unit == Unit::Fahrenheit { "°F" } else { "K" })
}

/// Where an uncertainty comes from, on one line.
fn budget_text(b: &Budget, unit: Unit) -> String {
    let parts: Vec<String> =
        b.contributions.iter().map(|c| format!("{} {} → {}", c.input.label(), c.input.format(c.uncertainty), plus_minus(c.kelvin, unit))).collect();
    format!("standard uncertainty (k = 1), propagated from the assumed: {}", parts.join(", "))
}

/// A histogram on one line: its range, then the count in each bin from the lowest.
fn histogram_text(h: &Histogram) -> String {
    let counts: Vec<String> = h.counts.iter().map(usize::to_string).collect();
    let c = |v: f32| Unit::Celsius.format(Some(v));
    let bins = if h.counts.len() == 1 { "bin" } else { "bins" };
    format!("histogram {} – {} in {} {bins}: {}", c(h.lo), c(h.hi), h.counts.len(), counts.join(" "))
}

// `--histogram` alone gives the bins everything else uses (its default above is written out, as clap needs text).
const _: () = assert!(histogram::DEFAULT_BINS == 32);

fn inspect_text(s: &Session, bins: Option<usize>) -> String {
    let Some(d) = s.doc() else { return String::new() };
    let (t, measurements) = (&d.t, &d.measurements);
    let provenances = s.provenances();
    let mut lines = vec![format!("format: {}", t.format.label()), format!("size: {} × {} px", t.width(), t.height())];
    let c = |v: f32| Unit::Celsius.format(Some(v));
    match s.picture_stats() {
        Some(s) => lines.push(format!("temperature: min {}, max {}, mean {}", c(s.min), c(s.max), c(s.mean))),
        None => lines.push("temperature: none".to_owned()),
    }
    if let Some(h) = bins.and_then(|b| s.histogram(None, b)) {
        lines.push(format!("temperature {}", histogram_text(&h)));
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
    if let Some(p) = &d.propagation {
        let given: Vec<String> = p.inputs().iter().map(|(i, u)| format!("{} {}", i.label(), i.format(*u))).collect();
        lines.push(format!("uncertainties assumed (k = 1): {}", given.join(", ")));
    }
    // The scale, where there is one (or something was given by hand), and where each value comes from.
    match s.scale() {
        Some(Ok(sc)) => lines.push(format!(
            "scale: one pixel {} across at {} m ({}), field of view {}° ({})",
            planck_thermogram::size::format_length(sc.pixel_m),
            sc.distance_m,
            sc.distance_from.id(),
            sc.fov_deg,
            sc.fov_from.id()
        )),
        Some(Err(e)) if !d.size.is_empty() => lines.push(format!("scale: none ({e})")),
        _ => {}
    }
    let sizes = s.sizes();
    let readings = s.readings();
    for (i, meas) in measurements.iter().enumerate() {
        let r = readings.get(i).and_then(|r| r.0);
        let u = readings.get(i).and_then(|r| r.1.clone());
        let unknown = u.is_none() && d.propagation.is_some();
        let pm = |b: Option<&Budget>| match b {
            Some(b) => format!(" {}", plus_minus(b.combined_k, Unit::Celsius)),
            None if unknown => " ± unknown".to_owned(),
            None => String::new(),
        };
        let v = match (&meas.shape, r) {
            (_, None) => "no temperature".to_owned(),
            (planck_thermogram::Shape::Spot { .. }, Some(r)) => format!("{}{}", c(r.mean), pm(u.as_ref().map(|u| &u.mean))),
            (_, Some(r)) => format!(
                "min {}{}, max {}{}, mean {}{}",
                c(r.min),
                pm(u.as_ref().map(|u| &u.min)),
                c(r.max),
                pm(u.as_ref().map(|u| &u.max)),
                c(r.mean),
                pm(u.as_ref().map(|u| &u.mean))
            ),
        };
        lines.push(format!("measurement {}: {v}", meas.display_label()));
        // Where its parameters come from, where any isn't the file's.
        if let Some(p) = provenances.get(i).and_then(Option::as_ref).filter(|p| {
            !p.partly_local.is_empty()
                || !p.partly_masked.is_empty()
                || p.partly_emissivity_image
                || p.parameters.iter().any(|q| q.source != planck_engine::provenance::Source::File)
        }) {
            lines.push(format!("  {}", planck_engine::provenance::text(p, Unit::Celsius)));
        }
        // Where the mean's uncertainty comes from (the shares of the minimum and maximum are in --json).
        if let (Some(u), Some(_)) = (&u, r) {
            lines.push(format!("  mean's {}", budget_text(&u.mean, Unit::Celsius)));
        }
        if let (false, Some(r)) = (matches!(meas.shape, planck_thermogram::Shape::Spot { .. }), r) {
            lines.push(format!("  median {}, 5th–95th percentile {} – {}, standard deviation {:.2} K", c(r.median), c(r.p5), c(r.p95), r.std_dev));
        }
        if let Some(h) = bins.and_then(|b| s.read_by(meas).and_then(|t| meas.histogram(&t, b))) {
            lines.push(format!("  {}", histogram_text(&h)));
        }
        if let Some(Ok(z)) = sizes.get(i) {
            let at = if z.scale.distance_from == planck_engine::size::Source::Measurement {
                format!(" (at its own {} m)", z.scale.distance_m)
            } else {
                String::new()
            };
            lines.push(format!("  size {}{at}", planck_engine::size::describe(z, &meas.shape)));
        }
    }
    for (diff, v) in s.differences() {
        let v = v.map_or_else(|| "no temperature".to_owned(), |v| format!("{v:+.2} K"));
        lines.push(format!("difference {}: {v}", diff.label(measurements)));
    }
    let formulas = s.formulas();
    if !formulas.is_empty() {
        lines.push(format!("formulas: temperatures in {}", s.view().unit.symbol()));
    }
    for f in formulas {
        let v = f.value.map_or_else(|| "no value".to_owned(), planck_thermogram::formula::format_value);
        lines.push(format!("formula {} = {}: {v}", f.name, f.text));
    }
    for m in &d.mask {
        let p = m.parameters.map(|p| planck_engine::region_params_text(&p)).unwrap_or_default();
        lines.push(format!("mask region {}: {p}", m.label));
    }
    if let Some(e) = &d.emissivity {
        lines.push(planck_engine::emissivity::describe(e).replacen("Emissivity image", "emissivity image", 1));
    }
    if let Some(b) = s.building() {
        let c = &b.climate;
        let mut line = format!("inside climate: {} °C, {} %, {}", c.air_c, c.humidity_pct, planck_engine::climate::dew_point_text(c));
        if let Some(e) = b.outside_c {
            line += &format!("; outside air {e} °C");
            if let Some(f) = b.frsi_min() {
                line += &format!(", minimum fRsi {f:.2}");
            }
        }
        lines.push(line);
        if let Some(t) = b.critical_c() {
            let shares = s.risk_shares();
            let each: Vec<String> =
                measurements.iter().zip(shares.iter()).filter_map(|(m, p)| p.map(|p| format!("{} {p:.0} %", m.display_label()))).collect();
            let mut line = format!("at risk at or below {t:.1} °C ({})", planck_engine::climate::criteria_text(&b));
            if !each.is_empty() {
                line += &format!(": {}", each.join(", "));
            }
            lines.push(line);
        }
    }
    for (t, verdicts) in s.alarms() {
        let each: Vec<String> =
            verdicts.iter().zip(measurements).filter_map(|(v, m)| v.map(|v| format!("{} {}", m.display_label(), v.id()))).collect();
        lines.push(format!("alarm {} ({}): {}", t.name, planck_engine::thresholds::rule_text(&t), each.join(", ")));
    }
    for n in &m.notes {
        lines.push(format!("note: {n}"));
    }
    lines.join("\n")
}

#[cfg(test)]
mod tests {
    use std::io::Write;
    use std::net::{Shutdown, TcpListener, TcpStream};

    /// A connected pair: the client's end and the server's.
    fn pair() -> (TcpStream, TcpStream) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let client = TcpStream::connect(listener.local_addr().unwrap()).unwrap();
        let (server, _) = listener.accept().unwrap();
        (client, server)
    }

    /// Waits (blocking) until the client's end of input reaches the server, without reading it.
    fn until_ended(server: &TcpStream) {
        let mut byte = [0u8; 1];
        while server.peek(&mut byte).unwrap() != 0 {}
    }

    #[test]
    fn a_client_is_gone_once_it_has_closed_or_ended_its_sending_side() {
        // Still there: nothing sent, or bytes sent and not yet read.
        let (mut client, server) = pair();
        assert!(!super::gone(&server));
        client.write_all(b"more").unwrap();
        let mut byte = [0u8; 1];
        server.peek(&mut byte).unwrap();
        assert!(!super::gone(&server));
        // The server's end is blocking again afterwards: a read waits rather than failing at once.
        server.set_read_timeout(Some(std::time::Duration::from_millis(50))).unwrap();
        let mut four = [0u8; 4];
        std::io::Read::read_exact(&mut &server, &mut four).unwrap();
        // (A socket left non-blocking would fail at once, not after the timeout.)
        let asked = std::time::Instant::now();
        let waited = std::io::Read::read(&mut &server, &mut byte).unwrap_err();
        assert!(matches!(waited.kind(), std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut), "{waited}");
        assert!(asked.elapsed() >= std::time::Duration::from_millis(25), "{:?}", asked.elapsed());
        server.set_read_timeout(None).unwrap();
        // Closed, or only its sending side ended.
        drop(client);
        until_ended(&server);
        assert!(super::gone(&server));
        let (client, server) = pair();
        client.shutdown(Shutdown::Write).unwrap();
        until_ended(&server);
        assert!(super::gone(&server));
    }
}
