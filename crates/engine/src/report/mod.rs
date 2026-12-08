//! The report page (`docs/report.md`): one picture of the open thermogram laid out on A4 or US Letter paper from
//! blocks placed freely (the thermal image with its measurements, the photo, the colour bar, the measurements' table,
//! profiles, histograms, the parameters, the provenance, notes, text). Drawn here in software, so the viewer,
//! `planck-cli` and the MCP server give the same page. The layout is kept in the analysis (`report`), and in template
//! files to use again; the notes in the analysis too (`notes`).

mod blocks;
pub mod draw;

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
/// A template file's mark, and the version of its layout.
const TEMPLATE_MARK: &str = "planckReport";
pub const TEMPLATE_SUFFIX: &str = ".planck-report.json";

/// The paper a page is laid out on.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Paper {
    #[default]
    A4,
    Letter,
}

impl Paper {
    pub fn id(self) -> &'static str {
        match self {
            Paper::A4 => "a4",
            Paper::Letter => "letter",
        }
    }

    pub fn parse(s: &str) -> Option<Paper> {
        [Paper::A4, Paper::Letter].into_iter().find(|p| p.id().eq_ignore_ascii_case(s))
    }

    /// Its width and height upright, millimetres.
    pub fn portrait_mm(self) -> (f32, f32) {
        match self {
            Paper::A4 => (210.0, 297.0),
            Paper::Letter => (215.9, 279.4),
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
    pub const ALL: [Kind; 13] = [
        Kind::Title,
        Kind::Thermal,
        Kind::Photo,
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
            Kind::Thermal => &["labels"],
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
}

impl Block {
    pub fn new(kind: Kind, at: [f32; 4]) -> Block {
        Block { kind, at, text: None, labels: true, measurement: None }
    }
}

/// A page: its paper and its blocks, drawn in order (a later one over an earlier where they overlap).
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Layout {
    pub paper: Paper,
    pub orientation: Orientation,
    pub blocks: Vec<Block>,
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
        let mut l = Layout { paper, orientation, blocks: Vec::new() };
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
        let mut l = Layout { paper, orientation, blocks: self.blocks.clone() };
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
                if b.kind == Kind::Thermal && !b.labels {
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
                Value::Object(o)
            })
            .collect();
        json!({ "paper": self.paper.id(), "orientation": self.orientation.id(), "blocks": blocks })
    }

    /// A layout as given, checked: known keys, a paper, every block on the page.
    pub fn from_json(v: &Value) -> Result<Layout, String> {
        let o = v.as_object().ok_or_else(|| format!("a layout is an object, not {}", short(v)))?;
        if let Some(k) = o.keys().find(|k| !crate::analysis::keys::REPORT.contains(&k.as_str())) {
            return Err(format!("{} is not one of {}", short(format!("{k:?}")), crate::analysis::keys::REPORT.join(", ")));
        }
        let paper = match o.get("paper") {
            None => Paper::A4,
            Some(Value::String(s)) => Paper::parse(s).ok_or_else(|| format!("paper: a4 or letter, not {}", short(s)))?,
            Some(v) => return Err(format!("paper: a4 or letter, not {}", short(v))),
        };
        let orientation = match o.get("orientation") {
            None => Orientation::Portrait,
            Some(Value::String(s)) => Orientation::parse(s).ok_or_else(|| format!("orientation: portrait or landscape, not {}", short(s)))?,
            Some(v) => return Err(format!("orientation: portrait or landscape, not {}", short(v))),
        };
        let items = o.get("blocks").and_then(Value::as_array).ok_or("blocks: a list is required")?;
        if items.len() > MAX_BLOCKS {
            return Err(format!("at most {MAX_BLOCKS} blocks, not {}", items.len()));
        }
        let mut l = Layout { paper, orientation, blocks: Vec::with_capacity(items.len()) };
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
            if let Some(k) = b.keys().find(|k| !matches!(k.as_str(), "kind" | "at") && !kind.options().contains(&k.as_str())) {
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
            l.blocks.push(Block { kind, at, text, labels, measurement });
        }
        Ok(l)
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
    /// The open file's page: its analysis's layout, else the built-in one.
    pub fn report_layout(&self) -> Option<Layout> {
        self.doc.as_ref().map(|d| d.report.clone().unwrap_or_default_layout())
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
        let doc = self.doc_mut()?;
        // The built-in layout of A4 upright is the one an analysis without `report` has: not written.
        doc.report = layout.filter(|l| *l != Layout::default_for(Paper::A4, Orientation::Portrait));
        Ok(msg)
    }

    /// The page on other paper: the built-in layout for it, or the analysis's blocks scaled to it.
    pub fn set_report_paper(&mut self, paper: Paper, orientation: Orientation) -> Result<String, String> {
        let doc = self.doc_mut()?;
        let layout = match &doc.report {
            // The built-in layout (as set, or as a paper change left it): the built-in one for the new paper.
            None => Layout::default_for(paper, orientation),
            Some(l) if *l == Layout::default_for(l.paper, l.orientation) => Layout::default_for(paper, orientation),
            // Blocks laid out by hand: scaled, and checked as a layout read back is (so the analysis still saves).
            Some(l) => Layout::from_json(&l.on(paper, orientation).to_json())?,
        };
        self.set_report(Some(layout))?;
        Ok(format!("Report on {} {}", paper.id(), orientation.id()))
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
        let mut v = layout.to_json();
        if let Value::Object(o) = &mut v {
            o.insert(TEMPLATE_MARK.to_owned(), json!(1));
        }
        let text = serde_json::to_string_pretty(&v).map_err(|e| e.to_string())?;
        // Through a temporary file renamed over it once whole: a failed write leaves the template as it was.
        crate::analysis::write_replacing(path, (text + "\n").as_bytes()).map_err(|e| format!("{}: {e}", path.display()))?;
        Ok(format!("Saved {}", path.display()))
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

    /// The page as `format` (PNG or JPEG).
    pub fn report_bytes(&self, format: planck_thermogram::palette::RenderFormat) -> Result<Vec<u8>, String> {
        let (w, h, rgba) = self.report_rgba()?;
        planck_thermogram::palette::encode_rgba_on(w, h, rgba, format, [255, 255, 255]).map_err(|e| e.to_string())
    }

    /// Saves the page as PNG or JPEG, by extension.
    pub fn export_report(&self, path: &Path) -> Result<String, String> {
        self.refuse_input(path)?;
        let format = planck_thermogram::palette::RenderFormat::from_path(path)
            .map_err(|_| format!("{}: a report is saved as .png, .jpg or .jpeg", path.display()))?;
        let bytes = self.report_bytes(format)?;
        std::fs::write(path, bytes).map_err(|e| format!("{}: {e}", path.display()))?;
        Ok(format!("Saved {}", path.display()))
    }

    /// The page's pixels: width, height, RGBA.
    pub fn report_rgba(&self) -> Result<(usize, usize, Vec<u8>), String> {
        let layout = self.report_layout().ok_or("no file is open")?;
        let (w, h) = layout.size_mm();
        let mut canvas = draw::Canvas::new(w, h)?;
        let mut pictures = blocks::Pictures::default();
        for b in &layout.blocks {
            blocks::draw(self, &mut canvas, b, &mut pictures)?;
        }
        let (pw, ph) = (canvas.pixmap.width() as usize, canvas.pixmap.height() as usize);
        Ok((pw, ph, canvas.rgba()))
    }
}

trait OrDefault {
    fn unwrap_or_default_layout(self) -> Layout;
}

impl OrDefault for Option<Layout> {
    fn unwrap_or_default_layout(self) -> Layout {
        self.unwrap_or_else(|| Layout::default_for(Paper::A4, Orientation::Portrait))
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
    let mut v: Value = serde_json::from_slice(&bytes).map_err(|e| format!("{}: not JSON: {e}", path.display()))?;
    let o = v.as_object_mut().ok_or_else(|| format!("{}: not a report template", path.display()))?;
    match o.remove(TEMPLATE_MARK) {
        Some(Value::Number(n)) if n.as_u64() == Some(1) => {}
        Some(_) => return Err(format!("{}: a report template of a version this planck does not read", path.display())),
        None => return Err(format!("{}: not a report template (no {TEMPLATE_MARK:?} mark)", path.display())),
    }
    Layout::from_json(&v).map_err(|e| format!("{}: {e}", path.display()))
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
