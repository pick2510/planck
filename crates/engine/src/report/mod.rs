//! The report page (`docs/report.md`): one picture of the open thermogram laid out on A4 or US Letter paper from
//! blocks placed freely (the thermal image with its measurements, the photo, the colour bar, the measurements' table,
//! profiles, histograms, the parameters, the provenance, notes, text). Drawn here in software, so the viewer,
//! `planck-cli` and the MCP server give the same page. The layout is kept in the analysis (`report`), and in template
//! files to use again; the notes in the analysis too (`notes`).

mod blocks;
pub mod draw;
pub mod pdf;
pub mod raster;

use std::path::Path;

use serde_json::{Map, Value, json};

use crate::analysis::short;
use crate::{Doc, Session};

/// The most blocks a page has.
pub const MAX_BLOCKS: usize = 100;
/// The most characters notes, or a block's text, have.
pub const MAX_TEXT: usize = 10_000;
/// The largest template file read.
const MAX_TEMPLATE: u64 = 1 << 20;
/// The largest default layout, bytes of JSON (the viewer's settings hold at most 64 KiB in all).
const MAX_DEFAULT: usize = 32 * 1024;
/// A template file's mark, and the version of its layout.
const TEMPLATE_MARK: &str = "planckReport";
pub const TEMPLATE_SUFFIX: &str = ".planck-report.json";

/// The paper a page is laid out on.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub enum Paper {
    #[default]
    A4,
    Letter,
    /// Any size, millimetres ([`MIN_PAPER`] to [`MAX_PAPER`] a side): as given upright, its sides swapped
    /// landscape.
    Custom {
        width: f32,
        height: f32,
    },
}

/// A custom paper's shortest and longest side, millimetres.
pub const MIN_PAPER: f32 = 10.0;
pub const MAX_PAPER: f32 = 1000.0;
/// The resolutions a page is saved at, dots per inch, and the default.
pub const MIN_DPI: u32 = 72;
pub const MAX_DPI: u32 = 600;
pub const DPI: u32 = 300;
/// The most pixels a saved page has (a page that large at its dpi is refused).
pub const MAX_PIXELS: f64 = 64e6;
/// A text size factor's range (the page's, a block's).
pub const MIN_TEXT_SCALE: f32 = 0.25;
pub const MAX_TEXT_SCALE: f32 = 4.0;

impl Paper {
    /// `a4`, `letter` or `custom`.
    pub fn id(self) -> &'static str {
        match self {
            Paper::A4 => "a4",
            Paper::Letter => "letter",
            Paper::Custom { .. } => "custom",
        }
    }

    /// A paper named (`a4`, `letter`).
    pub fn parse(s: &str) -> Option<Paper> {
        [Paper::A4, Paper::Letter].into_iter().find(|p| p.id().eq_ignore_ascii_case(s))
    }

    /// A custom paper, if both sides are within [`MIN_PAPER`] and [`MAX_PAPER`].
    pub fn custom(width: f32, height: f32) -> Result<Paper, String> {
        let ok = |v: f32| (MIN_PAPER..=MAX_PAPER).contains(&v);
        if ok(width) && ok(height) {
            Ok(Paper::Custom { width: (width * 10.0).round() / 10.0, height: (height * 10.0).round() / 10.0 })
        } else {
            Err(format!("a custom paper's sides are {MIN_PAPER} to {MAX_PAPER} mm, not {width} × {height}"))
        }
    }

    /// Its width and height upright, millimetres.
    pub fn portrait_mm(self) -> (f32, f32) {
        match self {
            Paper::A4 => (210.0, 297.0),
            Paper::Letter => (215.9, 279.4),
            Paper::Custom { width, height } => (width, height),
        }
    }

    /// As a layout saves it: its name, or `{width, height}`.
    fn to_json(self) -> Value {
        match self {
            Paper::Custom { width, height } => json!({ "width": crate::analysis::num(width), "height": crate::analysis::num(height) }),
            p => json!(p.id()),
        }
    }

    fn from_json(v: &Value) -> Result<Paper, String> {
        const WHAT: &str = "paper: a4, letter or {width, height} in millimetres";
        match v {
            Value::String(s) => Paper::parse(s).ok_or_else(|| format!("{WHAT}, not {}", short(s))),
            Value::Object(o) => {
                if let Some(k) = o.keys().find(|k| !matches!(k.as_str(), "width" | "height")) {
                    return Err(format!("{WHAT}, not with {}", short(format!("{k:?}"))));
                }
                #[allow(clippy::cast_possible_truncation)] // checked: at most 1000
                let side = |k: &str| o.get(k).and_then(Value::as_f64).filter(|v| v.is_finite()).map(|v| v as f32);
                match (side("width"), side("height")) {
                    (Some(w), Some(h)) => Paper::custom(w, h),
                    _ => Err(format!("{WHAT}, both given")),
                }
            }
            v => Err(format!("{WHAT}, not {}", short(v))),
        }
    }
}

/// Which way up the paper is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Orientation {
    #[default]
    Portrait,
    Landscape,
}

impl Orientation {
    pub fn id(self) -> &'static str {
        match self {
            Orientation::Portrait => "portrait",
            Orientation::Landscape => "landscape",
        }
    }

    pub fn parse(s: &str) -> Option<Orientation> {
        [Orientation::Portrait, Orientation::Landscape].into_iter().find(|o| o.id().eq_ignore_ascii_case(s))
    }
}

/// What a block shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Title,
    Thermal,
    Photo,
    /// The photo with the thermal image inset, as the Overlay view shows it.
    Overlay,
    ColourBar,
    Measurements,
    Differences,
    Formulas,
    Profile,
    Histogram,
    Parameters,
    Provenance,
    Notes,
    Text,
}

impl Kind {
    pub const ALL: [Kind; 14] = [
        Kind::Title,
        Kind::Thermal,
        Kind::Photo,
        Kind::Overlay,
        Kind::ColourBar,
        Kind::Measurements,
        Kind::Differences,
        Kind::Formulas,
        Kind::Profile,
        Kind::Histogram,
        Kind::Parameters,
        Kind::Provenance,
        Kind::Notes,
        Kind::Text,
    ];

    pub fn id(self) -> &'static str {
        match self {
            Kind::Title => "title",
            Kind::Thermal => "thermal",
            Kind::Photo => "photo",
            Kind::Overlay => "overlay",
            Kind::ColourBar => "colourBar",
            Kind::Measurements => "measurements",
            Kind::Differences => "differences",
            Kind::Formulas => "formulas",
            Kind::Profile => "profile",
            Kind::Histogram => "histogram",
            Kind::Parameters => "parameters",
            Kind::Provenance => "provenance",
            Kind::Notes => "notes",
            Kind::Text => "text",
        }
    }

    pub fn parse(s: &str) -> Option<Kind> {
        Kind::ALL.into_iter().find(|k| k.id().eq_ignore_ascii_case(s))
    }

    /// The options it takes besides `kind` and `at`.
    fn options(self) -> &'static [&'static str] {
        match self {
            Kind::Title => &["text"],
            Kind::Text => &["text"],
            Kind::Thermal | Kind::Overlay => &["labels"],
            Kind::Profile | Kind::Histogram => &["measurement"],
            _ => &[],
        }
    }
}

/// The measurement a profile or histogram shows: by its place (from 0) or its name.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Target {
    Index(usize),
    Name(String),
}

/// One block: what it shows and where, millimetres from the page's top left.
#[derive(Debug, Clone, PartialEq)]
pub struct Block {
    pub kind: Kind,
    /// `[x, y, w, h]`, millimetres.
    pub at: [f32; 4],
    /// A title's (instead of the file's name and date) or a text block's.
    pub text: Option<String>,
    /// A thermal block's measurements named beside them (default yes).
    pub labels: bool,
    /// A profile's or histogram's measurement; `None`: the first line (a profile), the whole image (a histogram).
    pub measurement: Option<Target>,
    /// Its text's size, as a factor of the page's (default 1): everything in it (text, lines, the gaps between)
    /// drawn that much larger, so it shows that much less.
    pub text_scale: f32,
}

impl Block {
    pub fn new(kind: Kind, at: [f32; 4]) -> Block {
        Block { kind, at, text: None, labels: true, measurement: None, text_scale: 1.0 }
    }
}

/// A page: its paper and its blocks, drawn in order (a later one over an earlier where they overlap).
#[derive(Debug, Clone, PartialEq)]
pub struct Layout {
    pub paper: Paper,
    pub orientation: Orientation,
    pub blocks: Vec<Block>,
    /// The saved page's resolution, dots per inch ([`MIN_DPI`] to [`MAX_DPI`]).
    pub dpi: u32,
    /// Every block's text size, as a factor (each block's own multiplies it).
    pub text_scale: f32,
}

impl Default for Layout {
    fn default() -> Layout {
        Layout { paper: Paper::A4, orientation: Orientation::Portrait, blocks: Vec::new(), dpi: DPI, text_scale: 1.0 }
    }
}

impl Layout {
    /// The page's width and height, millimetres.
    pub fn size_mm(&self) -> (f32, f32) {
        let (w, h) = self.paper.portrait_mm();
        match self.orientation {
            Orientation::Portrait => (w, h),
            Orientation::Landscape => (h, w),
        }
    }

    /// The built-in page for `paper` and `orientation`: a title; the thermal image and the photo side by side; the
    /// colour bar; the measurements' table; the differences and the formulas, a profile and a histogram, the
    /// parameters and the provenance, each two side by side; the notes.
    pub fn default_for(paper: Paper, orientation: Orientation) -> Layout {
        let mut l = Layout { paper, orientation, ..Layout::default() };
        let (w, h) = l.size_mm();
        let margin = 15.0;
        let (cw, ch) = (w - 2.0 * margin, h - 2.0 * margin);
        let gap = 4.0;
        match orientation {
            // One column, heights as parts of the page's.
            Orientation::Portrait => rows(
                &mut l.blocks,
                [margin, margin, cw, ch],
                gap,
                &[
                    (0.045, &[Kind::Title]),
                    (0.25, &[Kind::Thermal, Kind::Photo]),
                    (0.045, &[Kind::ColourBar]),
                    (0.15, &[Kind::Measurements]),
                    (0.08, &[Kind::Differences, Kind::Formulas]),
                    (0.16, &[Kind::Profile, Kind::Histogram]),
                    (0.17, &[Kind::Parameters, Kind::Provenance]),
                    (0.1, &[Kind::Notes]),
                ],
            ),
            // The title across, then two columns: the images and tables on the left, plots and the record on the
            // right (one column stretched flat leaves plots and lists too low to read).
            Orientation::Landscape => {
                let title = 12.0;
                l.blocks.push(Block::new(Kind::Title, [margin, margin, cw, title]));
                let (y, h) = (margin + title + gap, ch - title - gap);
                let half = (cw - gap) / 2.0;
                rows(
                    &mut l.blocks,
                    [margin, y, half, h],
                    gap,
                    &[
                        (0.3, &[Kind::Thermal, Kind::Photo]),
                        (0.07, &[Kind::ColourBar]),
                        (0.28, &[Kind::Measurements]),
                        (0.15, &[Kind::Differences, Kind::Formulas]),
                        (0.2, &[Kind::Notes]),
                    ],
                );
                rows(
                    &mut l.blocks,
                    [margin + half + gap, y, half, h],
                    gap,
                    &[(0.24, &[Kind::Profile]), (0.24, &[Kind::Histogram]), (0.23, &[Kind::Parameters]), (0.29, &[Kind::Provenance])],
                );
            }
        }
        for b in &mut l.blocks {
            b.at = b.at.map(|v| (v * 10.0).round() / 10.0);
        }
        l
    }

    /// The same blocks on other paper, each scaled with the page.
    pub fn on(&self, paper: Paper, orientation: Orientation) -> Layout {
        let (w0, h0) = self.size_mm();
        let mut l = Layout { paper, orientation, blocks: self.blocks.clone(), dpi: self.dpi, text_scale: self.text_scale };
        let (w1, h1) = l.size_mm();
        let (sx, sy) = (w1 / w0, h1 / h0);
        for b in &mut l.blocks {
            let [x, y, w, h] = b.at;
            let [x, y, w, h] = [x * sx, y * sy, w * sx, h * sy].map(|v| (v * 10.0).round() / 10.0);
            // Rounding never takes it off the page, nor leaves it without a size (at least 0.1 mm each way).
            let (x, y) = (x.clamp(0.0, w1 - 0.1), y.clamp(0.0, h1 - 0.1));
            b.at = [x, y, w.max(0.1).min(w1 - x), h.max(0.1).min(h1 - y)];
        }
        l
    }

    /// The page shrunk (or grown) to its blocks with `margin` millimetres around them: custom paper, upright, the
    /// blocks moved with it. A page of only the thermal image and its colour bar becomes a picture of just those.
    pub fn fitted(&self, margin: f32) -> Result<Layout, String> {
        let margin = if margin.is_finite() { margin.clamp(0.0, 50.0) } else { 0.0 };
        let left = self.blocks.iter().map(|b| b.at[0]).fold(f32::INFINITY, f32::min);
        let top = self.blocks.iter().map(|b| b.at[1]).fold(f32::INFINITY, f32::min);
        let right = self.blocks.iter().map(|b| b.at[0] + b.at[2]).fold(f32::NEG_INFINITY, f32::max);
        let bottom = self.blocks.iter().map(|b| b.at[1] + b.at[3]).fold(f32::NEG_INFINITY, f32::max);
        if !(left.is_finite() && top.is_finite()) {
            return Err("the page has no blocks to fit".to_owned());
        }
        let r = |v: f32| (v * 10.0).round() / 10.0;
        // A margin as given, less where the page would be over the largest paper.
        let margin = margin.min((MAX_PAPER - (right - left).max(bottom - top)) / 2.0).max(0.0);
        let (w, h) = (r(right - left + 2.0 * margin).max(MIN_PAPER), r(bottom - top + 2.0 * margin).max(MIN_PAPER));
        let paper = Paper::custom(w, h)?;
        let mut l = Layout { paper, orientation: Orientation::Portrait, blocks: self.blocks.clone(), dpi: self.dpi, text_scale: self.text_scale };
        let (pw, ph) = l.size_mm();
        for b in &mut l.blocks {
            let [x, y, bw, bh] = b.at;
            let (x, y) = (r(x - left + margin).clamp(0.0, pw - 0.1), r(y - top + margin).clamp(0.0, ph - 0.1));
            b.at = [x, y, bw.min(pw - x), bh.min(ph - y)];
        }
        l.check_pixels()?;
        Ok(l)
    }

    /// The saved page's size in pixels at its dpi.
    pub fn pixels(&self) -> (f32, f32) {
        let (w, h) = self.size_mm();
        #[allow(clippy::cast_precision_loss)] // at most 600
        let k = self.dpi as f32 / 25.4;
        ((w * k).round(), (h * k).round())
    }

    /// Refused when the saved page would have more than [`MAX_PIXELS`].
    fn check_pixels(&self) -> Result<(), String> {
        let (w, h) = self.pixels();
        if f64::from(w) * f64::from(h) > MAX_PIXELS {
            return Err(format!(
                "the page would be {w} × {h} pixels at {} dpi: at most {} million; a smaller page or fewer dpi",
                self.dpi,
                MAX_PIXELS / 1e6
            ));
        }
        Ok(())
    }

    /// The layout as saved (in an analysis, or in a template after its mark).
    pub fn to_json(&self) -> Value {
        let blocks: Vec<Value> = self
            .blocks
            .iter()
            .map(|b| {
                let mut o = Map::new();
                o.insert("kind".to_owned(), json!(b.kind.id()));
                o.insert("at".to_owned(), Value::Array(b.at.iter().map(|&v| crate::analysis::num(v)).collect()));
                if let Some(t) = &b.text {
                    o.insert("text".to_owned(), json!(t));
                }
                if matches!(b.kind, Kind::Thermal | Kind::Overlay) && !b.labels {
                    o.insert("labels".to_owned(), json!(false));
                }
                match &b.measurement {
                    Some(Target::Index(i)) => {
                        o.insert("measurement".to_owned(), json!(i));
                    }
                    Some(Target::Name(n)) => {
                        o.insert("measurement".to_owned(), json!(n));
                    }
                    None => {}
                }
                if (b.text_scale - 1.0).abs() > f32::EPSILON {
                    o.insert("textScale".to_owned(), crate::analysis::num(b.text_scale));
                }
                Value::Object(o)
            })
            .collect();
        let mut o = Map::new();
        o.insert("paper".to_owned(), self.paper.to_json());
        o.insert("orientation".to_owned(), json!(self.orientation.id()));
        // Written only when not the defaults, so a layout of before reads and writes the same.
        if self.dpi != DPI {
            o.insert("dpi".to_owned(), json!(self.dpi));
        }
        if (self.text_scale - 1.0).abs() > f32::EPSILON {
            o.insert("textScale".to_owned(), crate::analysis::num(self.text_scale));
        }
        o.insert("blocks".to_owned(), Value::Array(blocks));
        Value::Object(o)
    }

    /// A layout as given, checked: known keys, a paper, every block on the page.
    pub fn from_json(v: &Value) -> Result<Layout, String> {
        let o = v.as_object().ok_or_else(|| format!("a layout is an object, not {}", short(v)))?;
        if let Some(k) = o.keys().find(|k| !crate::analysis::keys::REPORT.contains(&k.as_str())) {
            return Err(format!("{} is not one of {}", short(format!("{k:?}")), crate::analysis::keys::REPORT.join(", ")));
        }
        let paper = match o.get("paper") {
            None => Paper::A4,
            Some(v) => Paper::from_json(v)?,
        };
        let dpi = match o.get("dpi") {
            None => DPI,
            Some(v) => v
                .as_u64()
                .and_then(|d| u32::try_from(d).ok())
                .filter(|d| (MIN_DPI..=MAX_DPI).contains(d))
                .ok_or_else(|| format!("dpi: a whole number from {MIN_DPI} to {MAX_DPI}, not {}", short(v)))?,
        };
        let text_scale = parse_text_scale(o.get("textScale"), "textScale")?;
        let orientation = match o.get("orientation") {
            None => Orientation::Portrait,
            Some(Value::String(s)) => Orientation::parse(s).ok_or_else(|| format!("orientation: portrait or landscape, not {}", short(s)))?,
            Some(v) => return Err(format!("orientation: portrait or landscape, not {}", short(v))),
        };
        let items = o.get("blocks").and_then(Value::as_array).ok_or("blocks: a list is required")?;
        if items.len() > MAX_BLOCKS {
            return Err(format!("at most {MAX_BLOCKS} blocks, not {}", items.len()));
        }
        let mut l = Layout { paper, orientation, blocks: Vec::with_capacity(items.len()), dpi, text_scale };
        l.check_pixels()?;
        let (pw, ph) = l.size_mm();
        let mut text_left = MAX_TEXT;
        for (i, item) in items.iter().enumerate() {
            let n = i + 1;
            let b = item.as_object().ok_or_else(|| format!("block {n}: an object, not {}", short(item)))?;
            let kind = match b.get("kind") {
                Some(Value::String(s)) => {
                    Kind::parse(s).ok_or_else(|| format!("block {n}: {} is no kind ({})", short(s), Kind::ALL.map(Kind::id).join(", ")))?
                }
                _ => return Err(format!("block {n}: a kind is required ({})", Kind::ALL.map(Kind::id).join(", "))),
            };
            if let Some(k) = b.keys().find(|k| !matches!(k.as_str(), "kind" | "at" | "textScale") && !kind.options().contains(&k.as_str())) {
                let takes = if kind.options().is_empty() { "nothing else".to_owned() } else { kind.options().join(", ") };
                return Err(format!("block {n} ({}): {} is not one of its options (it takes {takes})", kind.id(), short(format!("{k:?}"))));
            }
            let at: Vec<f32> = match b.get("at") {
                Some(Value::Array(a)) if a.len() == 4 => a
                    .iter()
                    .map(|v| v.as_f64().filter(|v| v.is_finite()))
                    .collect::<Option<Vec<f64>>>()
                    .ok_or_else(|| format!("block {n}: at is [x, y, width, height] in millimetres"))?
                    .into_iter()
                    .map(|v| {
                        #[allow(clippy::cast_possible_truncation)] // checked against the page below
                        let v = v as f32;
                        v
                    })
                    .collect(),
                _ => return Err(format!("block {n}: at is [x, y, width, height] in millimetres")),
            };
            let [x, y, w, h] = at[..] else { return Err(format!("block {n}: at is [x, y, width, height] in millimetres")) };
            let at = [x, y, w, h];
            // A little over the edge (rounding) is still on the page.
            let slack = 0.05;
            if w <= 0.0 || h <= 0.0 {
                return Err(format!("block {n} ({}): its width and height are more than 0 mm", kind.id()));
            }
            if x < 0.0 || y < 0.0 || x + w > pw + slack || y + h > ph + slack {
                return Err(format!(
                    "block {n} ({}): [{x}, {y}, {w}, {h}] mm is not on the page ({pw} × {ph} mm, {} {})",
                    kind.id(),
                    paper.id(),
                    orientation.id()
                ));
            }
            let text = match b.get("text") {
                None | Some(Value::Null) => None,
                Some(Value::String(s)) => {
                    // All the blocks' texts together, so a layout stays small beside the rest of an analysis.
                    text_left = text_left
                        .checked_sub(s.chars().count())
                        .ok_or_else(|| format!("block {n}: the blocks' texts have at most {MAX_TEXT} characters together"))?;
                    Some(s.clone())
                }
                Some(v) => return Err(format!("block {n}: text is text, not {}", short(v))),
            };
            if kind == Kind::Text && text.is_none() {
                return Err(format!("block {n} (text): its text is required"));
            }
            let labels = match b.get("labels") {
                None => true,
                Some(Value::Bool(v)) => *v,
                Some(v) => return Err(format!("block {n}: labels is true or false, not {}", short(v))),
            };
            let measurement = match b.get("measurement") {
                None | Some(Value::Null) => None,
                Some(Value::String(s)) if s.chars().count() <= planck_thermogram::measure::MAX_LABEL => Some(Target::Name(s.clone())),
                Some(Value::String(_)) => {
                    return Err(format!("block {n}: a measurement's name has at most {} characters", planck_thermogram::measure::MAX_LABEL));
                }
                Some(v) => match v.as_u64().and_then(|i| usize::try_from(i).ok()) {
                    Some(i) => Some(Target::Index(i)),
                    None => return Err(format!("block {n}: measurement is its place (from 0) or its name, not {}", short(v))),
                },
            };
            let text_scale = parse_text_scale(b.get("textScale"), &format!("block {n}: textScale"))?;
            l.blocks.push(Block { kind, at, text, labels, measurement, text_scale });
        }
        Ok(l)
    }
}

/// A text size factor given (1 when not), [`MIN_TEXT_SCALE`] to [`MAX_TEXT_SCALE`].
fn parse_text_scale(v: Option<&Value>, what: &str) -> Result<f32, String> {
    match v {
        None => Ok(1.0),
        #[allow(clippy::cast_possible_truncation)] // checked: at most 4
        Some(v) => v
            .as_f64()
            .map(|f| f as f32)
            .filter(|f| (MIN_TEXT_SCALE..=MAX_TEXT_SCALE).contains(f))
            .ok_or_else(|| format!("{what}: a factor from {MIN_TEXT_SCALE} to {MAX_TEXT_SCALE}, not {}", short(v))),
    }
}

/// The notes as an analysis saves them: `None` when there are none.
pub(crate) fn notes_json(doc: &Doc) -> Option<Value> {
    (!doc.notes.is_empty()).then(|| json!(doc.notes))
}

/// The notes an analysis gives.
pub(crate) fn notes_from_json(v: Option<&Value>) -> Result<String, String> {
    match v {
        None | Some(Value::Null) => Ok(String::new()),
        Some(Value::String(s)) => check_notes(s).map(str::to_owned),
        Some(v) => Err(format!("notes: text, not {}", short(v))),
    }
}

fn check_notes(s: &str) -> Result<&str, String> {
    if s.chars().count() > MAX_TEXT { Err(format!("notes have at most {MAX_TEXT} characters")) } else { Ok(s) }
}

/// The layout an analysis gives: `None` for the built-in one.
pub(crate) fn layout_from_json(v: Option<&Value>) -> Result<Option<Layout>, String> {
    match v {
        None | Some(Value::Null) => Ok(None),
        Some(v) => Layout::from_json(v).map(Some).map_err(|e| format!("report: {e}")),
    }
}

impl Session {
    /// The open file's page: its analysis's layout, else the default one.
    pub fn report_layout(&self) -> Option<Layout> {
        self.doc.as_ref().map(|d| d.report.clone().unwrap_or_else(|| self.default_report()))
    }

    /// The page a file without a layout of its own gets: the one chosen ([`Session::set_default_report`]), else
    /// the built-in one (A4 upright).
    pub fn default_report(&self) -> Layout {
        self.default_report.clone().unwrap_or_else(|| Layout::default_for(Paper::A4, Orientation::Portrait))
    }

    /// Chooses the page a file without a layout of its own gets; `None`: the built-in one. A layout that can't be
    /// saved (as [`Session::set_report`] checks) is refused.
    pub fn set_default_report(&mut self, layout: Option<Layout>) -> Result<(), String> {
        let layout = layout.map(|l| Layout::from_json(&l.to_json())).transpose()?;
        self.default_report = layout.filter(|l| *l != Layout::default_for(Paper::A4, Orientation::Portrait));
        Ok(())
    }

    /// Whether a default page was chosen (not the built-in one).
    pub fn has_default_report(&self) -> bool {
        self.default_report.is_some()
    }

    /// The open file's page becomes the default one (`on`), or the built-in one does. The file keeps its own
    /// layout, as its analysis has it: a saved analysis draws the same page wherever it is opened.
    pub fn use_report_as_default(&mut self, on: bool) -> Result<String, String> {
        if !on {
            self.default_report = None;
            return Ok("Reports of files without a layout of their own laid out as built in".to_owned());
        }
        let layout = self.report_layout().ok_or("no file is open")?;
        // Kept in the viewer's settings, which hold at most 64 KiB in all.
        let size = layout.to_json().to_string().len();
        if size > MAX_DEFAULT {
            return Err(format!("this layout is too large to keep as the default ({} KiB; at most {} KiB)", size.div_ceil(1024), MAX_DEFAULT / 1024));
        }
        self.set_default_report(Some(layout))?;
        Ok("This layout is the default for files without one of their own".to_owned())
    }

    /// Changes whenever the report page would: the file, its analysis (the layout, the notes, the measurements, the
    /// parameters, …), the view, the uncertainties assumed, the alignment, where the analysis comes from, whether it
    /// is saved, and the default layout. Cheap enough to ask every frame (as [`Session::unsaved`] is), so a preview is drawn again
    /// after any change, however it was made.
    pub fn report_fingerprint(&self) -> u64 {
        use std::hash::{Hash, Hasher};
        let mut h = std::collections::hash_map::DefaultHasher::new();
        // Saved or not (the provenance says so): a save changes nothing else when it goes where the last one went.
        (self.generation, self.replaced, self.unsaved()).hash(&mut h);
        format!("{:?}", self.analysis_state()).hash(&mut h);
        let doc = self.doc.as_ref().map(|d| (&d.analysis_from, &d.sidecar));
        let project = self.project.as_ref().map(|p| &p.path);
        format!("{:?} {:?} {:?} {:?} {:?} {:?}", self.view, self.uncertainties, self.fit_status(), self.default_report, doc, project).hash(&mut h);
        h.finish()
    }

    /// The page at `k` pixels a millimetre, for a preview (the saved page has its layout's dpi): width, height,
    /// RGBA.
    pub fn report_preview(&self, k: f32) -> Result<(usize, usize, Vec<u8>), String> {
        self.report_rgba_at(k)
    }

    /// The open file's notes.
    pub fn notes(&self) -> Option<&str> {
        self.doc.as_ref().map(|d| d.notes.as_str())
    }

    /// Sets the open file's notes (kept with its analysis).
    pub fn set_notes(&mut self, text: &str) -> Result<String, String> {
        let text = check_notes(text)?.to_owned();
        let doc = self.doc_mut()?;
        doc.notes = text;
        Ok(if doc.notes.is_empty() { "Notes removed".to_owned() } else { "Notes set".to_owned() })
    }

    /// Sets the open file's layout, `None` for the built-in one.
    pub fn set_report(&mut self, layout: Option<Layout>) -> Result<String, String> {
        self.doc_mut()?;
        let msg = match &layout {
            Some(l) => format!("Report laid out with {} blocks on {} {}", l.blocks.len(), l.paper.id(), l.orientation.id()),
            None => "Report laid out as built in".to_owned(),
        };
        // Checked as a layout read back is (an engine caller may build one by hand), so it saves and loads again.
        let layout = layout.map(|l| Layout::from_json(&l.to_json())).transpose()?;
        // The built-in layout of A4 upright, where it is the default, is the one an analysis without `report` has:
        // not written. Any other is written, even the default chosen here: another planck has another default.
        let builtin = self.default_report.is_none();
        let doc = self.doc_mut()?;
        doc.report = layout.filter(|l| !(builtin && *l == Layout::default_for(Paper::A4, Orientation::Portrait)));
        Ok(msg)
    }

    /// The page on other paper: the built-in layout for it, or the blocks laid out (the file's or the default's)
    /// scaled to it.
    pub fn set_report_paper(&mut self, paper: Paper, orientation: Orientation) -> Result<String, String> {
        let layout = match self.report_layout() {
            None => return Err("no file is open".to_owned()),
            // The built-in layout (as set, or as a paper change left it): the built-in one for the new paper (a custom
            // one gets the blocks scaled, as it may be too small for the built-in margins).
            // (Its blocks: the resolution and text size set are kept.)
            Some(l) if !matches!(paper, Paper::Custom { .. }) && l.blocks == Layout::default_for(l.paper, l.orientation).blocks => {
                Layout { dpi: l.dpi, text_scale: l.text_scale, ..Layout::default_for(paper, orientation) }
            }
            // Blocks laid out by hand: scaled, and checked as a layout read back is (so the analysis still saves).
            Some(l) => Layout::from_json(&l.on(paper, orientation).to_json())?,
        };
        self.set_report(Some(layout))?;
        Ok(format!("Report on {} {}", paper.id(), orientation.id()))
    }

    /// Shrinks (or grows) the page to its blocks, `margin` millimetres around them (custom paper, upright).
    pub fn fit_report_page(&mut self, margin: f32) -> Result<String, String> {
        let l = self.report_layout().ok_or("no file is open")?.fitted(margin)?;
        let (w, h) = l.size_mm();
        self.set_report(Some(l))?;
        Ok(format!("Report page fitted to its blocks: {w} × {h} mm"))
    }

    /// Sets the saved page's resolution, dots per inch.
    pub fn set_report_dpi(&mut self, dpi: u32) -> Result<String, String> {
        let mut l = self.report_layout().ok_or("no file is open")?;
        l.dpi = dpi;
        // Checked (the range, the page's pixels) as a layout read back is.
        self.set_report(Some(l))?;
        Ok(format!("Report saved at {dpi} dpi"))
    }

    /// Sets the text size of the page, or (`block`) of one block, as a factor.
    pub fn set_report_text_scale(&mut self, scale: f32, block: Option<usize>) -> Result<String, String> {
        let mut l = self.report_layout().ok_or("no file is open")?;
        match block {
            None => l.text_scale = scale,
            Some(i) => {
                let n = l.blocks.len();
                l.blocks.get_mut(i).ok_or_else(|| format!("block: the layout has {n} blocks (0 to {})", n.saturating_sub(1)))?.text_scale = scale;
            }
        }
        self.set_report(Some(l))?;
        Ok(format!("Report text at {:.0} %", scale * 100.0))
    }

    /// Reads a template file into the open file's layout.
    pub fn load_report_template(&mut self, path: &Path) -> Result<String, String> {
        let layout = read_template(path)?;
        self.set_report(Some(layout))?;
        Ok(format!("Report laid out from {}", path.display()))
    }

    /// Saves the open file's layout as a template file (`….planck-report.json`).
    pub fn save_report_template(&self, path: &Path) -> Result<String, String> {
        let layout = self.report_layout().ok_or("no file is open")?;
        self.refuse_for_template(path)?;
        let text = template_text(&layout)?;
        // Through a temporary file renamed over it once whole: a failed write leaves the template as it was.
        crate::analysis::write_replacing(path, text.as_bytes()).map_err(|e| format!("{}: {e}", path.display()))?;
        Ok(format!("Saved {}", path.display()))
    }

    /// Reads a template given as bytes (a browser's pick) into the open file's layout.
    pub fn load_report_template_bytes(&mut self, name: &str, bytes: &[u8]) -> Result<String, String> {
        let layout = parse_template(bytes).map_err(|e| format!("{name}: {e}"))?;
        self.set_report(Some(layout))?;
        Ok(format!("Report laid out from {name}"))
    }

    /// The open file's layout as a template file, for a browser download: its name (`<file>.planck-report.json`)
    /// and bytes.
    pub fn report_template_download(&self) -> Result<(String, Vec<u8>), String> {
        let doc = self.doc.as_ref().ok_or("no file is open")?;
        let layout = self.report_layout().ok_or("no file is open")?;
        let stem = doc.path.file_stem().and_then(|s| s.to_str()).unwrap_or("report");
        Ok((format!("{stem}{TEMPLATE_SUFFIX}"), template_text(&layout)?.into_bytes()))
    }

    /// A template is saved only under a name ending in `.planck-report.json`, and only over another template.
    fn refuse_for_template(&self, path: &Path) -> Result<(), String> {
        let names = crate::destination_names(path);
        let lower = |p: &std::path::PathBuf| p.file_name().map(|n| n.to_string_lossy().to_ascii_lowercase());
        if !names.iter().filter_map(lower).all(|n| n.ends_with(TEMPLATE_SUFFIX)) {
            return Err(format!("a report template's name ends in {TEMPLATE_SUFFIX}"));
        }
        if let Some(doc) = self.doc.as_ref()
            && (planck_thermogram::same_file(path, &doc.path) || planck_thermogram::same_file(path, &crate::analysis::sidecar_path(&doc.path)))
        {
            return Err("refusing to write over the open thermogram or its analysis; choose another name".to_owned());
        }
        match crate::peek(path, MAX_TEMPLATE) {
            crate::Peek::Missing => Ok(()),
            crate::Peek::Bytes(b) if is_template(&b) => Ok(()),
            _ => Err("refusing to write over a file that is not a planck report template; choose another name".to_owned()),
        }
    }

    /// Whether the page shows the photo alignment: an overlay, or the thermal image with edges.
    pub(crate) fn report_uses_alignment(&self) -> bool {
        let edges = self.view().edges > 0.0;
        self.report_layout().is_some_and(|l| l.blocks.iter().any(|b| b.kind == Kind::Overlay || (b.kind == Kind::Thermal && edges)))
    }

    /// The page as `format` (PNG or JPEG). With automatic alignment on and the alignment shown, the fit is waited
    /// for first: every saved page (the viewer's, `planck-cli`'s, MCP's) places the thermal image the same.
    pub fn report_bytes(&mut self, format: planck_thermogram::palette::RenderFormat) -> Result<Vec<u8>, String> {
        if self.report_uses_alignment() {
            self.settle_fit();
        }
        let (w, h, rgba) = self.report_rgba()?;
        planck_thermogram::palette::encode_rgba_on(w, h, rgba, format, [255, 255, 255]).map_err(|e| e.to_string())
    }

    /// The page as a PDF: text as text, shapes as shapes, pictures embedded at their own resolution
    /// (`docs/report.md`, PDF). The fit is waited for as for [`Session::report_bytes`].
    pub fn report_pdf(&mut self) -> Result<Vec<u8>, String> {
        if self.report_uses_alignment() {
            self.settle_fit();
        }
        let layout = self.report_layout().ok_or("no file is open")?;
        let (w, h) = layout.size_mm();
        let mut page = pdf::Page::new(w, h)?;
        self.draw_report(&mut page, &layout)?;
        let title = self.doc().and_then(|d| d.path.file_name()).map(|n| format!("planck report: {}", n.to_string_lossy())).unwrap_or_default();
        page.finish(&title, &format!("planck {}", env!("CARGO_PKG_VERSION")))
    }

    /// Saves the page as PNG, JPEG or PDF, by extension.
    pub fn export_report(&mut self, path: &Path) -> Result<String, String> {
        self.refuse_input(path)?;
        let pdf = path.extension().is_some_and(|e| e.eq_ignore_ascii_case("pdf"));
        let bytes = if pdf {
            self.report_pdf()?
        } else {
            let format = planck_thermogram::palette::RenderFormat::from_path(path)
                .map_err(|_| format!("{}: a report is saved as .png, .jpg, .jpeg or .pdf", path.display()))?;
            self.report_bytes(format)?
        };
        std::fs::write(path, bytes).map_err(|e| format!("{}: {e}", path.display()))?;
        Ok(format!("Saved {}", path.display()))
    }

    /// The page's pixels: width, height, RGBA.
    pub fn report_rgba(&self) -> Result<(usize, usize, Vec<u8>), String> {
        let layout = self.report_layout().ok_or("no file is open")?;
        #[allow(clippy::cast_precision_loss)] // at most 600
        self.report_rgba_at(layout.dpi as f32 / 25.4)
    }

    fn report_rgba_at(&self, k: f32) -> Result<(usize, usize, Vec<u8>), String> {
        let layout = self.report_layout().ok_or("no file is open")?;
        let (w, h) = layout.size_mm();
        let mut canvas = raster::Canvas::at(w, h, k)?;
        self.draw_report(&mut canvas, &layout)?;
        let (pw, ph) = canvas.size();
        Ok((pw, ph, canvas.rgba()))
    }

    /// Every block of `layout` drawn on `surface`, in order.
    fn draw_report(&self, surface: &mut dyn draw::Surface, layout: &Layout) -> Result<(), String> {
        let mut pictures = blocks::Pictures::default();
        for b in &layout.blocks {
            blocks::draw(self, surface, b, layout.text_scale, &mut pictures)?;
        }
        Ok(())
    }
}

fn is_template(bytes: &[u8]) -> bool {
    serde_json::from_slice::<Value>(bytes).ok().is_some_and(|v| v.get(TEMPLATE_MARK) == Some(&json!(1)))
}

/// A template file's layout.
fn read_template(path: &Path) -> Result<Layout, String> {
    let bytes = match crate::peek(path, MAX_TEMPLATE) {
        crate::Peek::Bytes(b) => b,
        crate::Peek::Missing => return Err(format!("{}: no such file", path.display())),
        _ => return Err(format!("{}: not a report template (unreadable, or larger than {MAX_TEMPLATE} bytes)", path.display())),
    };
    parse_template(&bytes).map_err(|e| format!("{}: {e}", path.display()))
}

/// A template's layout, from its bytes.
fn parse_template(bytes: &[u8]) -> Result<Layout, String> {
    if bytes.len() as u64 > MAX_TEMPLATE {
        return Err(format!("not a report template (larger than {MAX_TEMPLATE} bytes)"));
    }
    let mut v: Value = serde_json::from_slice(bytes).map_err(|e| format!("not JSON: {e}"))?;
    let o = v.as_object_mut().ok_or("not a report template")?;
    match o.remove(TEMPLATE_MARK) {
        Some(Value::Number(n)) if n.as_u64() == Some(1) => {}
        Some(_) => return Err("a report template of a version this planck does not read".to_owned()),
        None => return Err(format!("not a report template (no {TEMPLATE_MARK:?} mark)")),
    }
    Layout::from_json(&v)
}

/// A layout as a template file's text.
fn template_text(layout: &Layout) -> Result<String, String> {
    let mut v = layout.to_json();
    if let Value::Object(o) = &mut v {
        o.insert(TEMPLATE_MARK.to_owned(), json!(1));
    }
    Ok(serde_json::to_string_pretty(&v).map_err(|e| e.to_string())? + "\n")
}

/// Rows down `[x, y, w, h]`, `gap` apart, each a part of the height (the parts sum to 1), of one block across or two
/// side by side.
fn rows(blocks: &mut Vec<Block>, [x, y, w, h]: [f32; 4], gap: f32, rows: &[(f32, &[Kind])]) {
    #[allow(clippy::cast_precision_loss)] // a handful of rows
    let free = h - gap * rows.len().saturating_sub(1) as f32;
    let half = (w - gap) / 2.0;
    let mut y = y;
    for (part, kinds) in rows {
        let rh = free * part;
        match kinds {
            [k] => blocks.push(Block::new(*k, [x, y, w, rh])),
            [a, b] => {
                blocks.push(Block::new(*a, [x, y, half, rh]));
                blocks.push(Block::new(*b, [x + half + gap, y, half, rh]));
            }
            _ => {}
        }
        y += rh + gap;
    }
}
