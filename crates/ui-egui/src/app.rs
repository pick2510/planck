//! The viewer window. What it shows and changes lives in the engine's [`Session`]; the ribbon, keys and menus run
//! its commands by id. This file holds what is about the screen: zoom, pan, gestures, the texture, the status bar;
//! the ribbon and the inspector pane are in their own files.

mod compare_tab;
mod inspector;
mod profile;
mod report_page;
mod ribbon;
mod scale;
mod sensor_log;
mod stitch_window;
mod strip;
mod tools;
mod values;

use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use eframe::egui::{self, Align2, Color32, FontId, Pos2, Rect, Sense, Stroke, TextureHandle, ThemePreference, Vec2, pos2, vec2};
use planck_engine::cmd::mode_id;
use planck_engine::stats::StatsFormat;
use planck_engine::{FitStatus, Prefs, Session, TemperatureFormat, View};
use planck_thermogram::compose::{Composite, Mode};
use planck_thermogram::measure::{self, Measurement, Shape};
use planck_thermogram::palette::RenderFormat;
use planck_thermogram::plain::CsvSeparator;
use planck_thermogram::{Palette, Radiometry, Unit, palette};
use serde_json::{Value, json};

use crate::{cursors, hit, theme};

/// Colours drawn on the image itself, the same in both themes: light text on dark label backgrounds, the accent for
/// the measurement being edited, red and blue for the hottest and coldest pixel.
const ON_IMAGE_TEXT: Color32 = Color32::from_rgb(0xec, 0xe7, 0xe1);
const ON_IMAGE_MUTED: Color32 = Color32::from_rgb(0xa3, 0x9c, 0x93);
const MARK: Color32 = Color32::from_rgb(0xff, 0x9a, 0x3c);
/// The emissivity mask's outlines on the image.
const MASK_OUTLINE: Color32 = Color32::from_rgb(120, 220, 255);
const HOT: Color32 = Color32::from_rgb(0xff, 0x4d, 0x4d);
const COLD: Color32 = Color32::from_rgb(0x4d, 0xa6, 0xff);

/// Largest zoom (screen pixels per picture pixel), and smallest relative to fitting the window.
const MAX_ZOOM: f32 = 64.0;
const MIN_ZOOM_OF_FIT: f32 = 0.1;
/// Width of the name column in the measurement list.
const NAME_WIDTH: f32 = 76.0;
/// How close (screen pixels) the pointer must be to grab a spot or a box's corner.
const GRAB_RADIUS: f32 = 10.0;
/// Spot labels sit this far from the crosshair, 22.5° below the horizontal.
const LABEL_DISTANCE: f32 = 16.0;
const LABEL_ANGLE: f32 = std::f32::consts::PI / 8.0;
/// Largest manual alignment shift offered by the fields, photo pixels.
const MAX_SHIFT: f32 = 400.0;
/// Narrowest the inspector gets.
const INSPECTOR_MIN: f32 = 220.0;
/// Zoom in or out by this factor.
const ZOOM_STEP: f32 = 1.25;

/// The ribbon's tabs (File is a menu, not a tab of its own).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Tab {
    Home,
    Measure,
    Photo,
    Export,
    View,
    Help,
}

impl Tab {
    const ALL: [Tab; 6] = [Tab::Home, Tab::Measure, Tab::Photo, Tab::Export, Tab::View, Tab::Help];

    fn label(self) -> &'static str {
        match self {
            Tab::Home => "Home",
            Tab::Measure => "Measure",
            Tab::Photo => "Photo",
            Tab::Export => "Export",
            Tab::View => "View",
            Tab::Help => "Help",
        }
    }
}

/// What an export saves.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Export {
    /// The picture as shown (PNG or JPEG).
    Picture,
    /// The temperatures (TIFF in °C, 16-bit PNG in centikelvin, or CSV text in °C).
    Temperatures,
    /// Each pixel's propagated uncertainty (TIFF in kelvin).
    Uncertainty,
    /// Each pixel's surface humidity with the inside climate (TIFF or CSV, per cent).
    Humidity,
    /// Each pixel's temperature factor with the inside and outside air (TIFF or CSV).
    Frsi,
    /// The measurements' statistics (CSV or JSON).
    Measurements,
    /// The file compared less the file shown (TIFF or CSV, kelvin).
    Difference,
    /// The report page (PDF, PNG or JPEG).
    Report,
}

/// A zoom asked for from the ribbon, done by the canvas (which knows the window's size).
#[derive(Debug, Clone, Copy, PartialEq)]
enum ZoomBy {
    Factor(f32),
    /// One picture pixel per screen pixel.
    Actual,
}

/// What a drag does to a measurement.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Handle {
    /// Moves it; the offset from the pointer to its position (thermal pixels).
    Move { dx: f32, dy: f32 },
    /// Resizes a box: the pointer (plus the offset to the grabbed corner pixel's centre) drags one corner, the
    /// anchor (the opposite corner pixel's centre, thermal coordinates) stays.
    Corner { anchor: (f32, f32), dx: f32, dy: f32 },
    /// Moves point `k` of a line or polyline; the offset from the pointer to it.
    Vertex { k: usize, dx: f32, dy: f32 },
}

/// A gesture on the canvas.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Gesture {
    None,
    Pan,
    /// Editing the measurement with this index.
    Edit(usize, Handle),
    /// Began on a measurement that has since gone (e.g. another file loaded): ignore the rest of the drag.
    Stale,
    /// The Zoom tool's rectangle, from where it began (screen).
    Zoom(Pos2),
}

pub struct App {
    session: Session,
    /// The session's file generation the screen state below belongs to.
    generation: u64,
    /// The same for the measurements (also replaced by an analysis applied).
    measurements: u64,
    /// A text field or popup had the keyboard at the end of the last frame.
    keyboard_busy: bool,
    fit_view: bool,
    zoom: f32,
    pan: Vec2,
    gesture: Gesture,
    /// The measurement whose name is being edited in the side panel, and the text typed so far.
    renaming: Option<(usize, String)>,
    /// A formula's name or text being typed in the Measurements card.
    formula_edit: Vec<inspector::FormulaEdit>,
    /// The alarm whose name is being typed in the Measurements card: its place, its name when typing began, and the
    /// text so far.
    alarm_edit: Option<(usize, String, String)>,
    texture: Option<TextureHandle>,
    /// Width of the last picture shown, to keep the zoom when the resolution changes.
    previous_width: Option<usize>,
    screenshot: Option<(PathBuf, u32)>,
    shot_done: Arc<AtomicBool>,
    /// Light, dark or the system's.
    theme: ThemePreference,
    /// The themes' styles are set up (on the first frame, when there is a context).
    themed: bool,
    /// Where the settings are kept; `None` keeps nothing (tests, screenshots).
    store: Option<std::rc::Rc<dyn SettingsStore>>,
    /// Running in a browser: files come as bytes and leave as downloads, and the browser closes the tab.
    browser: bool,
    /// In a browser: Open was asked for; the page shows its file picker.
    open_requested: bool,
    /// In a browser: an emissivity image was asked for; the page shows its file picker for one.
    emissivity_requested: bool,
    /// In a browser: the file and analysis (the session's measurements generation) an emissivity image was asked for,
    /// so that one read after another file opened, or an analysis was applied or reverted, is not imported over it.
    emissivity_for: Option<u64>,
    /// In a browser: a sensor log was asked for; the page shows its file picker for one.
    sensor_log_requested: bool,
    /// A sensor log picked, while its columns are chosen.
    log_dialog: Option<sensor_log::LogDialog>,
    /// The panorama window's choices, while it is open (`ui.stitch`).
    stitch_window: Option<stitch_window::StitchWindow>,
    /// The seams between a panorama's frames are drawn on the picture (`ui.seams`).
    seams: bool,
    /// The seams of the panorama shown, with the generation of the file they belong to.
    seam_lines: Option<((u64, usize), Seams)>,
    /// In a browser: files saved, waiting for the page to hand them to the browser as downloads.
    downloads: Vec<Download>,
    /// The export whose format is being chosen, and what it is for: the file and analysis shown
    /// ([`App::report_shown`]), and for the difference the comparison too. Dropped when any of them changes.
    export_choice: Option<(Export, ExportOwner)>,
    /// The formats last picked for the picture and the temperatures, and the separator of a CSV, in this window.
    picture_format: ExportFormat,
    /// The report's format last chosen.
    report_format: ExportFormat,
    /// The Report tab (View › Report, `ui.report`).
    report_page: report_page::ReportPage,
    /// The Compare tab (View › Compare…, `compare.open`, `ui.compare`).
    compare: compare_tab::CompareTab,
    temperature_format: ExportFormat,
    measurements_format: ExportFormat,
    humidity_format: ExportFormat,
    frsi_format: ExportFormat,
    difference_format: ExportFormat,
    csv_separator: CsvSeparator,
    /// Leaving a file whose analysis has changes not saved: what was asked, held while the window asks what to do.
    leave: Option<Leave>,
    /// What was held is being done now (the changes were saved or let go).
    leaving: bool,
    /// The analysis had changes not saved when this frame began (shown in the header).
    unsaved_shown: bool,
    /// The ribbon's tab shown.
    tab: Tab,
    /// The ribbon shows only its tabs.
    ribbon_minimized: bool,
    /// Minimised, a tab was clicked: its ribbon shows until the next action.
    peek: bool,
    /// The inspector pane is shown (when a file is open).
    inspector: bool,
    /// The tool pane is shown (when a file is open).
    tools: bool,
    /// The folder strip is shown (when the open file has others beside it).
    strip: bool,
    /// The uncertainty tools are shown: the ribbon's Uncertainty groups and the Parameters card's ± column (also
    /// while uncertainties are given, whatever this says).
    uncertainty: bool,
    /// The window had room for the strip in the last frame.
    strip_room: bool,
    strip_state: strip::StripState,
    /// The measurement chosen on the image or in the inspector, for the ribbon's Rename and Remove.
    selected: Option<usize>,
    /// The inspector is to bring its parameters into view.
    focus_params: bool,
    show_shortcuts: bool,
    show_about: bool,
    zoom_by: Option<ZoomBy>,
    /// Where each of the header's, File menu's and ribbon's controls was in the last frame ("Home › Zoom"), with
    /// its command id (for tests).
    ribbon_ids: Vec<(String, &'static str)>,
    /// Where the ribbon is drawing now.
    place: String,
    logo: Option<TextureHandle>,
    /// The temperature under the pointer and where, for the status bar.
    cursor_reading: Option<String>,
    /// Quit was chosen: the window closes.
    quit: bool,
    /// What background work finished is left waiting (for tests: a file read stays "being read").
    background_held: bool,
    /// The inspector's cards hidden on the View tab.
    hidden_cards: Vec<Card>,
    /// Settings chosen in this window whose save failed, each with what the file held then (when it couldn't be
    /// read, what it held when last read or written here; `None`: never): saved with the next one, unless another
    /// window has saved that setting since.
    unsaved: Vec<(Pref, Option<String>)>,
    /// The settings file as this window last read or wrote it (`None` until it could be read).
    last_read: Option<Prefs>,
    /// Transparency thresholds changed and not yet saved (saved once the pointer is let go).
    transparent_to_save: bool,
    /// A threshold's field is being dragged: its changes are saved once the pointer is let go.
    threshold_drag: bool,
    /// Picture pixels per pixel of what is shown (edges enlarge the thermal image): the zoom shown and 1:1 count
    /// the image's own pixels.
    detail: f32,
    /// A line, polyline or polygon being drawn.
    drawing: Option<profile::Drawing>,
    /// When and where a click ended a drawing (input time, seconds; screen): a click there just after (that click's
    /// double-click) begins no other shape, nor adds a spot.
    drawing_ended_at: Option<(f64, Pos2)>,
    /// What clicks and drags on the picture do (the tool pane's choice); stays until another is chosen.
    tool: tools::Tool,
    /// What the tool pane's slots show: each group's tool, or action, last chosen.
    slots: tools::Slots,
    /// The magic wand's tolerance, kelvin.
    wand_tolerance: f32,
    /// The profile window, when open.
    profile: Option<profile::ProfileWindow>,
    /// The distance along the profile the pointer is at on the plot (marked on the image), and near the path on the
    /// image (marked on the plot).
    profile_mark: Option<f32>,
    image_mark: Option<f32>,
    /// A picture of the plot asked for, waiting for the window's.
    plot_shot: Option<profile::PlotShot>,
    /// What planck copied last, with what pasting it sets (the right-click menu pastes it), and text waiting to go
    /// to the clipboard.
    clipboard: Option<(String, Option<&'static str>)>,
    copy_out: Option<String>,
    /// Where the picture's right-click menu was opened, and in which file (by generation).
    menu_at: Option<(u64, values::Place)>,
}

/// A setting this window saves.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Pref {
    Theme,
    Ribbon,
    Inspector,
    Tools,
    Strip,
    Uncertainty,
    Palette,
    Unit,
    Colours,
    /// Both transparency thresholds.
    Transparent,
    Card(Card),
    /// The default report page.
    ReportTemplate,
}

/// A format to save in, chosen before the file's name.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ExportFormat {
    Render(RenderFormat),
    Temperatures(TemperatureFormat),
    Uncertainty,
    /// The surface humidity map: TIFF, or CSV with its separator.
    Humidity(Option<CsvSeparator>),
    /// The fRsi map: TIFF, or CSV with its separator.
    Frsi(Option<CsvSeparator>),
    /// The difference of the files compared: TIFF, or CSV with its separator.
    Difference(Option<CsvSeparator>),
    Measurements(StatsFormat),
    Report(RenderFormat),
    /// The report page as a PDF.
    ReportPdf,
}

impl ExportFormat {
    /// The name suggested for a file of `stem`, and the extensions of the format.
    fn name(self, stem: &str) -> (String, &'static [&'static str]) {
        match self {
            ExportFormat::Render(RenderFormat::Png) => (format!("{stem}-render.png"), &["png"]),
            ExportFormat::Render(RenderFormat::Jpeg) => (format!("{stem}-render.jpg"), &["jpg", "jpeg"]),
            ExportFormat::Temperatures(TemperatureFormat::Tiff) => (format!("{stem}.tiff"), &["tiff", "tif"]),
            ExportFormat::Temperatures(TemperatureFormat::Png16) => (format!("{stem}.png"), &["png"]),
            ExportFormat::Temperatures(TemperatureFormat::Csv(_)) => (format!("{stem}.csv"), &["csv"]),
            ExportFormat::Uncertainty => (format!("{stem}-uncertainty.tiff"), &["tiff", "tif"]),
            ExportFormat::Humidity(None) => (format!("{stem}-surface-humidity.tiff"), &["tiff", "tif"]),
            ExportFormat::Humidity(Some(_)) => (format!("{stem}-surface-humidity.csv"), &["csv"]),
            ExportFormat::Frsi(None) => (format!("{stem}-frsi.tiff"), &["tiff", "tif"]),
            ExportFormat::Frsi(Some(_)) => (format!("{stem}-frsi.csv"), &["csv"]),
            ExportFormat::Difference(None) => (format!("{stem}-difference.tiff"), &["tiff", "tif"]),
            ExportFormat::Difference(Some(_)) => (format!("{stem}-difference.csv"), &["csv"]),
            ExportFormat::Measurements(StatsFormat::Csv(_)) => (format!("{stem}-measurements.csv"), &["csv"]),
            ExportFormat::Measurements(StatsFormat::Json) => (format!("{stem}-measurements.json"), &["json"]),
            ExportFormat::Report(RenderFormat::Png) => (format!("{stem}-report.png"), &["png"]),
            ExportFormat::Report(RenderFormat::Jpeg) => (format!("{stem}-report.jpg"), &["jpg", "jpeg"]),
            ExportFormat::ReportPdf => (format!("{stem}-report.pdf"), &["pdf"]),
        }
    }

    /// What the format is for, under its label in the chooser.
    fn detail(self) -> &'static str {
        match self {
            ExportFormat::Render(RenderFormat::Png) => "Lossless; transparent parts stay transparent",
            ExportFormat::Render(RenderFormat::Jpeg) => "Smaller; transparent parts on the background colour",
            ExportFormat::Temperatures(TemperatureFormat::Tiff) => "Exact; for ImageJ, QGIS, Python",
            ExportFormat::Temperatures(TemperatureFormat::Png16) => "0.01 K steps, up to 382 °C; small files",
            ExportFormat::Temperatures(TemperatureFormat::Csv(_)) => "Exact; one image row per line, no header",
            ExportFormat::Uncertainty => "Each pixel's standard uncertainty (k = 1); never opened as temperatures",
            ExportFormat::Humidity(None) | ExportFormat::Frsi(None) | ExportFormat::Difference(None) => "Exact; never opened as temperatures",
            ExportFormat::Humidity(Some(_)) | ExportFormat::Frsi(Some(_)) | ExportFormat::Difference(Some(_)) => {
                "Exact; one image row per line, no header"
            }
            ExportFormat::Measurements(StatsFormat::Csv(_)) => "One row per measurement: pixels, min, max, mean",
            ExportFormat::Measurements(StatsFormat::Json) => "The same, with shapes and parameters; for programs",
            ExportFormat::Report(RenderFormat::Png) => "Lossless, at the page's dpi; sharp text",
            ExportFormat::Report(RenderFormat::Jpeg) => "Smaller, at the page's dpi",
            ExportFormat::ReportPdf => "Text as text, sharp at any size; pictures at their own resolution",
        }
    }

    /// A name the save dialog returned, if it ends in one of the format's extensions; else why not. The dialog
    /// doesn't enforce its filter, and the format is written whatever the name: without this a file of another
    /// kind (another thermogram, a saved analysis) could be picked and written over.
    #[cfg_attr(target_arch = "wasm32", allow(dead_code))] // the browser has no save dialog
    fn check_name(self, path: &Path) -> Result<(), String> {
        let (_, extensions) = self.name("");
        let ext = path.extension().map(|e| e.to_string_lossy().to_ascii_lowercase());
        if ext.as_deref().is_some_and(|e| extensions.contains(&e)) {
            Ok(())
        } else {
            let list: Vec<String> = extensions.iter().map(|e| format!(".{e}")).collect();
            Err(format!("for {}, the name must end in {}; nothing saved", self.label(), list.join(" or ")))
        }
    }

    /// The format's label, in the chooser and the save dialog's filter.
    fn label(self) -> &'static str {
        match self {
            ExportFormat::Render(RenderFormat::Png) => "PNG image",
            ExportFormat::Render(RenderFormat::Jpeg) => "JPEG image",
            ExportFormat::Temperatures(TemperatureFormat::Tiff) => "TIFF, °C (32-bit float)",
            ExportFormat::Temperatures(TemperatureFormat::Png16) => "PNG, centikelvin (16-bit)",
            ExportFormat::Temperatures(TemperatureFormat::Csv(_)) => "CSV, °C (text, for spreadsheets)",
            ExportFormat::Uncertainty => "TIFF, kelvin (32-bit float)",
            ExportFormat::Humidity(None) => "TIFF, per cent (32-bit float)",
            ExportFormat::Humidity(Some(_)) => "CSV, per cent (text, for spreadsheets)",
            ExportFormat::Frsi(None) => "TIFF, fRsi (32-bit float)",
            ExportFormat::Frsi(Some(_)) => "CSV, fRsi (text, for spreadsheets)",
            ExportFormat::Difference(None) => "TIFF, kelvin (32-bit float)",
            ExportFormat::Difference(Some(_)) => "CSV, kelvin (text, for spreadsheets)",
            ExportFormat::Measurements(StatsFormat::Csv(_)) => "CSV, °C (text, for spreadsheets)",
            ExportFormat::Measurements(StatsFormat::Json) => "JSON, °C",
            ExportFormat::Report(RenderFormat::Png) => "PNG image",
            ExportFormat::Report(RenderFormat::Jpeg) => "JPEG image",
            ExportFormat::ReportPdf => "PDF document",
        }
    }

    /// A CSV format, whose separator is chosen under it.
    fn is_csv(self) -> bool {
        matches!(
            self,
            ExportFormat::Temperatures(TemperatureFormat::Csv(_))
                | ExportFormat::Measurements(StatsFormat::Csv(_))
                | ExportFormat::Humidity(Some(_))
                | ExportFormat::Frsi(Some(_))
                | ExportFormat::Difference(Some(_))
        )
    }

    /// The format with this separator, if it is CSV.
    fn separated(self, sep: CsvSeparator) -> Self {
        match self {
            ExportFormat::Temperatures(TemperatureFormat::Csv(_)) => ExportFormat::Temperatures(TemperatureFormat::Csv(sep)),
            ExportFormat::Measurements(StatsFormat::Csv(_)) => ExportFormat::Measurements(StatsFormat::Csv(sep)),
            ExportFormat::Humidity(Some(_)) => ExportFormat::Humidity(Some(sep)),
            ExportFormat::Frsi(Some(_)) => ExportFormat::Frsi(Some(sep)),
            ExportFormat::Difference(Some(_)) => ExportFormat::Difference(Some(sep)),
            f => f,
        }
    }
}

/// The CSV separators offered, with their labels.
const CSV_SEPARATORS: [(CsvSeparator, &str); 3] = [
    (CsvSeparator::Comma, "Comma, decimal point"),
    (CsvSeparator::Semicolon, "Semicolon, decimal comma (Excel in German, French)"),
    (CsvSeparator::Tab, "Tab, decimal point"),
];

/// What an export chosen was for: the file and analysis shown, and the comparison (the difference's only).
type ExportOwner = ((u64, u64), Option<u64>);

/// The formats offered for an export (the CSV's separator is chosen beside it).
fn export_formats(what: Export) -> &'static [ExportFormat] {
    match what {
        Export::Picture => &[ExportFormat::Render(RenderFormat::Png), ExportFormat::Render(RenderFormat::Jpeg)],
        Export::Temperatures => &[
            ExportFormat::Temperatures(TemperatureFormat::Tiff),
            ExportFormat::Temperatures(TemperatureFormat::Png16),
            ExportFormat::Temperatures(TemperatureFormat::Csv(CsvSeparator::Comma)),
        ],
        Export::Uncertainty => &[ExportFormat::Uncertainty],
        Export::Humidity => &[ExportFormat::Humidity(None), ExportFormat::Humidity(Some(CsvSeparator::Comma))],
        Export::Frsi => &[ExportFormat::Frsi(None), ExportFormat::Frsi(Some(CsvSeparator::Comma))],
        Export::Difference => &[ExportFormat::Difference(None), ExportFormat::Difference(Some(CsvSeparator::Comma))],
        Export::Measurements => &[ExportFormat::Measurements(StatsFormat::Csv(CsvSeparator::Comma)), ExportFormat::Measurements(StatsFormat::Json)],
        // The PDF first and preselected: text and plots stay sharp in print.
        Export::Report => &[ExportFormat::ReportPdf, ExportFormat::Report(RenderFormat::Png), ExportFormat::Report(RenderFormat::Jpeg)],
    }
}

/// A card of the inspector that can be hidden.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Card {
    Image,
    Measurements,
    Histogram,
    Parameters,
    Climate,
    Camera,
    Notes,
}

impl Card {
    const ALL: [Card; 7] = [Card::Image, Card::Measurements, Card::Histogram, Card::Parameters, Card::Climate, Card::Camera, Card::Notes];

    fn label(self) -> &'static str {
        match self {
            Card::Image => "Image",
            Card::Measurements => "Measurements",
            Card::Histogram => "Histogram",
            Card::Parameters => "Parameters",
            Card::Climate => "Climate",
            Card::Camera => "Camera",
            Card::Notes => "Notes",
        }
    }

    fn parse(s: &str) -> Option<Card> {
        Card::ALL.into_iter().find(|c| c.label().eq_ignore_ascii_case(s))
    }
}

/// One of the viewer's own commands (about the window rather than the file).
#[derive(Debug, Clone, Copy)]
pub struct UiCommand {
    pub id: &'static str,
    pub label: &'static str,
    /// Its shortcut (`Mod` is Ctrl, or Cmd on macOS), if it has one.
    pub shortcut: Option<&'static str>,
    /// What it takes; empty for nothing.
    pub params: &'static str,
}

const fn ui_cmd(id: &'static str, label: &'static str, shortcut: Option<&'static str>, params: &'static str) -> UiCommand {
    UiCommand { id, label, shortcut, params }
}

/// The viewer's own commands, about the window rather than the file (the engine's are in
/// [`planck_engine::commands`]).
pub const UI_COMMANDS: &[UiCommand] = &[
    ui_cmd("ui.theme", "Theme", None, "mode: \"system\" | \"light\" | \"dark\" (saved for the next start)"),
    ui_cmd("ui.ribbon", "Minimise the ribbon", Some("Mod+F1"), "on?: bool (default: toggle; saved for the next start)"),
    ui_cmd("ui.inspector", "Show the inspector", None, "on?: bool (default: toggle; saved for the next start)"),
    ui_cmd("ui.tools", "Show the tool pane on the left", None, "on?: bool (default: toggle; saved for the next start)"),
    ui_cmd(
        "ui.tool",
        "Choose the tool clicks and drags on the picture do; it stays chosen until another is, or Esc (Select)",
        None,
        "tool: \"select\" | \"hand\" | \"zoom\" | \"spot\" | \"box\" | \"ellipse\" | \"polygon\" | \"line\" | \"polyline\" | \"wand\"",
    ),
    ui_cmd(
        "ui.strip",
        "Show the folder strip: thumbnails of the folder's files above the status bar (when it holds others and the window has room)",
        None,
        "on?: bool (default: toggle; saved for the next start)",
    ),
    ui_cmd(
        "ui.uncertainty",
        "Show the uncertainty tools: the Uncertainty groups on Measure and Export and the ± column of the parameters \
         (always while uncertainties are given)",
        None,
        "on?: bool (default: toggle; saved for the next start)",
    ),
    ui_cmd(
        "ui.card",
        "Show a card of the inspector",
        None,
        "card: \"image\" | \"measurements\" | \"histogram\" | \"parameters\" | \"climate\" | \"camera\" | \"notes\", on?: bool (default: toggle; saved)",
    ),
    ui_cmd("ui.fit", "Fit the picture (or the report's page, while its tab shows) to the window", Some("F"), ""),
    ui_cmd("ui.zoomIn", "Zoom in", Some("Plus"), ""),
    ui_cmd("ui.zoomOut", "Zoom out", Some("Minus"), ""),
    ui_cmd("ui.zoom100", "Actual size (1:1)", Some("1"), ""),
    ui_cmd("ui.rename", "Rename the selected measurement", Some("F2"), ""),
    ui_cmd("ui.drawLine", "The Line tool (as ui.tool): click a line's start and end on the image", None, ""),
    ui_cmd("ui.drawPolyline", "The Polyline tool (as ui.tool): click its points on the image, double-click or Enter ends it", None, ""),
    ui_cmd(
        "ui.drawPolygon",
        "The Polygon tool (as ui.tool): click its corners on the image; clicking the first again, a double-click or Enter closes it",
        None,
        "",
    ),
    ui_cmd(
        "ui.wand",
        "The Magic wand tool: a click on the image adds the pixels connected to it within the tolerance, as a polygon (off or Esc: the Select tool)",
        None,
        "on?: bool (default: toggle; left out with a tolerance: as it is), tolerance?: kelvin, 0 to 1000",
    ),
    ui_cmd("ui.profile", "Show the selected line's or polyline's temperature along it", None, ""),
    ui_cmd("ui.parameters", "Show the measurement parameters", None, ""),
    ui_cmd("ui.uncertainties", "Show the parameters' uncertainties, to give them (each temperature then shows ±)", None, ""),
    ui_cmd("ui.shortcuts", "Keyboard shortcuts", Some("F1"), ""),
    ui_cmd("ui.about", "About planck", None, ""),
    ui_cmd(
        "ui.report",
        "Report: show the report tab (opened if closed), to lay out the file's report page and save it; off: the thermal image's",
        None,
        "on?: bool (default: toggle)",
    ),
    ui_cmd("ui.closeReport", "Close the report tab", None, ""),
    ui_cmd(
        "ui.compare",
        "Compare: show the Compare tab, the file shown beside the file compared (compare.open); off: the thermal image's",
        None,
        "on?: bool (default: toggle)",
    ),
    ui_cmd(
        "ui.stitch",
        "Panorama: show the window stitching frames shot from one standpoint into one picture of temperatures",
        None,
        "on?: bool (default: toggle)",
    ),
    ui_cmd("ui.seams", "Seams: show where a panorama's frames meet on the picture (a panorama planck stitched)", None, "on?: bool (default: toggle)"),
    ui_cmd("ui.quit", "Quit", None, ""),
];

/// The magic wand's tolerance until one is chosen, kelvin.
pub const DEFAULT_TOLERANCE: f32 = 2.0;

/// Options for the window from the command line.
pub struct Start {
    pub file: Option<PathBuf>,
    pub screenshot: Option<PathBuf>,
    pub mode: Mode,
    pub edges: f32,
    /// A palette for this run; otherwise the last one chosen, or the camera's.
    pub palette: Option<Palette>,
    pub interpolate: bool,
    /// A theme for this run only; otherwise the saved one, or the system's.
    pub theme: Option<ThemePreference>,
    /// The settings file; `None` reads and writes none.
    pub prefs: Option<PathBuf>,
    /// Where the settings are kept when not in a file (a browser's storage); wins over `prefs`.
    pub store: Option<Box<dyn SettingsStore>>,
    /// Running in a browser: files come as bytes ([`App::open_files`]), saved files leave as downloads
    /// ([`App::take_downloads`]), and there is no Quit.
    pub browser: bool,
}

/// Where the viewer keeps its settings: a file on the desktop, the browser's storage on the web.
pub trait SettingsStore {
    /// The settings kept; the defaults when there are none.
    fn load(&self) -> Prefs;
    /// Keeps the settings.
    fn save(&self, prefs: &Prefs) -> Result<(), String>;
}

impl SettingsStore for PathBuf {
    fn load(&self) -> Prefs {
        Prefs::load(self)
    }

    fn save(&self, prefs: &Prefs) -> Result<(), String> {
        prefs.save(self)
    }
}

/// What the File menu's project dialog is for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Project {
    New,
    Open,
    Add,
}

/// Why something waits while the question whether to save is up.
const ANSWER_FIRST: &str = "Answer whether to save the analysis first";

/// What leaves the file shown, held until its unsaved analysis is saved or let go.
pub(crate) enum Leave {
    /// An engine command that opens another file.
    Run(String, Value),
    Open(PathBuf),
    Files(Vec<(String, Vec<u8>)>),
    /// A saved analysis applied to the file shown (it replaces the changes).
    Apply(PathBuf),
    Quit,
}

/// A file saved in a browser, to be handed to it as a download.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Download {
    pub name: String,
    pub bytes: Vec<u8>,
}

impl Default for Start {
    fn default() -> Self {
        Self {
            file: None,
            screenshot: None,
            mode: Mode::Thermal,
            edges: 0.0,
            palette: None,
            interpolate: false,
            theme: None,
            prefs: None,
            store: None,
            browser: cfg!(target_arch = "wasm32"),
        }
    }
}

impl App {
    pub fn new(start: Start) -> Self {
        let store: Option<std::rc::Rc<dyn SettingsStore>> =
            start.store.map(std::rc::Rc::from).or_else(|| start.prefs.clone().map(|p| std::rc::Rc::new(p) as std::rc::Rc<dyn SettingsStore>));
        let prefs = store.as_ref().map(|s| s.load()).unwrap_or_default();
        let last_read = (store.is_some() && prefs.unread().is_none()).then(|| prefs.clone());
        let palette = start.palette.or_else(|| prefs.palette.as_deref().and_then(Palette::parse)).unwrap_or(Palette::Camera);
        let unit = prefs.unit.as_deref().and_then(Unit::parse).unwrap_or(View::default().unit);
        let colours = prefs.colours.unwrap_or(0);
        // (A pair that would leave nothing was dropped when read.)
        let (below, above) = (prefs.transparent_below.flatten(), prefs.transparent_above.flatten());
        let view =
            View { mode: start.mode, edges: start.edges, palette, unit, interpolate: start.interpolate, colours, below, above, ..View::default() };
        let mut session = Session::new(view);
        // A default page that can't be used (it can't be saved with an analysis) leaves the built-in one.
        let _ = session.set_default_report(prefs.report_template.clone().flatten());
        session.status = "Open a thermogram (Ctrl+O) or drop one on the window".to_owned();
        let mut app = Self {
            session,
            generation: 0,
            measurements: 0,
            keyboard_busy: false,
            fit_view: true,
            zoom: 1.0,
            pan: Vec2::ZERO,
            gesture: Gesture::None,
            renaming: None,
            alarm_edit: None,
            formula_edit: Vec::new(),
            texture: None,
            previous_width: None,
            screenshot: start.screenshot.map(|p| (p, 0)),
            shot_done: Arc::new(AtomicBool::new(false)),
            theme: start.theme.or_else(|| prefs.theme.as_deref().and_then(theme::parse_choice)).unwrap_or(ThemePreference::System),
            themed: false,
            store,
            browser: start.browser,
            open_requested: false,
            emissivity_requested: false,
            emissivity_for: None,
            sensor_log_requested: false,
            stitch_window: None,
            seams: false,
            seam_lines: None,
            log_dialog: None,
            downloads: Vec::new(),
            export_choice: None,
            picture_format: ExportFormat::Render(RenderFormat::Png),
            report_format: ExportFormat::ReportPdf,
            report_page: report_page::ReportPage::default(),
            compare: compare_tab::CompareTab::default(),
            temperature_format: ExportFormat::Temperatures(TemperatureFormat::Tiff),
            measurements_format: ExportFormat::Measurements(StatsFormat::Csv(CsvSeparator::Comma)),
            humidity_format: ExportFormat::Humidity(None),
            frsi_format: ExportFormat::Frsi(None),
            difference_format: ExportFormat::Difference(None),
            csv_separator: CsvSeparator::default(),
            leave: None,
            leaving: false,
            unsaved_shown: false,
            tab: Tab::Home,
            ribbon_minimized: prefs.ribbon_minimized.unwrap_or(false),
            peek: false,
            inspector: prefs.inspector.unwrap_or(true),
            tools: prefs.tools.unwrap_or(true),
            strip: prefs.strip.unwrap_or(true),
            uncertainty: prefs.uncertainty.unwrap_or(false),
            strip_room: true,
            strip_state: strip::StripState::default(),
            selected: None,
            focus_params: false,
            clipboard: None,
            copy_out: None,
            menu_at: None,
            show_shortcuts: false,
            show_about: false,
            zoom_by: None,
            ribbon_ids: Vec::new(),
            place: String::new(),
            logo: None,
            cursor_reading: None,
            quit: false,
            background_held: false,
            unsaved: Vec::new(),
            last_read,
            transparent_to_save: false,
            threshold_drag: false,
            hidden_cards: prefs.hidden_cards.clone().unwrap_or_default().into_iter().filter_map(|c| Card::parse(&c)).collect(),
            detail: 1.0,
            drawing: None,
            drawing_ended_at: None,
            tool: tools::Tool::Select,
            slots: tools::Slots::default(),
            wand_tolerance: DEFAULT_TOLERANCE,
            profile: None,
            profile_mark: None,
            image_mark: None,
            plot_shot: None,
        };
        if let Some(file) = start.file {
            app.open(&file);
        }
        app
    }

    /// Runs a command by id, the engine's or the viewer's own (`ui.*`), as a button would; the outcome also goes
    /// to the status bar. For scripts and tests.
    pub fn command(&mut self, id: &str, params: &Value) -> Result<String, String> {
        if id.starts_with("ui.") {
            let r = self.ui_command(id, params);
            match &r {
                Ok(m) if m.is_empty() => {}
                Ok(m) => self.session.status = m.clone(),
                Err(e) => self.session.status = format!("error: {e}"),
            }
            return r;
        }
        let mode_before = self.view().mode;
        let r = self.run_engine(id, params);
        // A view chosen as the ribbon chooses it: the picture is fitted to the window again (when it changed).
        if id == "view.mode" && r.is_ok() && self.view().mode != mode_before {
            self.fit_view = true;
            // An earlier zoom not yet drawn would undo the fit (a later one still applies).
            self.zoom_by = None;
        }
        self.session.status = match &r {
            Ok(m) if m.is_empty() => std::mem::take(&mut self.session.status),
            Ok(m) => m.clone(),
            Err(e) => format!("error: {e}"),
        };
        self.follow_session();
        r
    }

    fn ui_command(&mut self, id: &str, params: &Value) -> Result<String, String> {
        let p = match params {
            Value::Null => serde_json::Map::new(),
            Value::Object(m) => m.clone(),
            _ => return Err("parameters are a JSON object".to_owned()),
        };
        if !UI_COMMANDS.iter().any(|c| c.id == id) {
            return Err(format!("unknown command {id:?}"));
        }
        let allowed: &[&str] = match id {
            "ui.theme" => &["mode"],
            "ui.ribbon" | "ui.inspector" | "ui.tools" | "ui.strip" | "ui.uncertainty" | "ui.report" | "ui.compare" | "ui.stitch" | "ui.seams" => {
                &["on"]
            }
            "ui.tool" => &["tool"],
            "ui.card" => &["card", "on"],
            "ui.wand" => &["on", "tolerance"],
            _ => &[],
        };
        if let Some(k) = p.keys().find(|k| !allowed.contains(&k.as_str())) {
            return Err(match allowed {
                [] => format!("unknown parameter {k:?} ({id} takes none)"),
                _ => format!("unknown parameter {k:?} ({id} takes {})", allowed.join(", ")),
            });
        }
        // `on`: a bool, or the opposite of now when left out.
        let on = |now: bool| match p.get("on") {
            None => Ok(!now),
            Some(Value::Bool(b)) => Ok(*b),
            Some(_) => Err("on: true or false".to_owned()),
        };
        // Turning the wand or the seams off always works (the wand may be on while the thermal image isn't shown, the
        // seams while another file is).
        let stopping = matches!(id, "ui.wand" | "ui.seams") && p.get("on") == Some(&Value::Bool(false));
        if let Some(why) = self.reason(id).filter(|_| !stopping) {
            return Err(why.to_owned());
        }
        match id {
            "ui.theme" => {
                let mode = p.get("mode").and_then(Value::as_str).ok_or("mode: system, light or dark")?;
                let choice = theme::parse_choice(mode).ok_or_else(|| format!("unknown theme {mode:?} (use system, light or dark)"))?;
                self.set_theme(choice)
            }
            "ui.ribbon" => {
                self.ribbon_minimized = on(self.ribbon_minimized)?;
                self.peek = false;
                self.save_pref(Pref::Ribbon)
            }
            "ui.inspector" => {
                self.inspector = on(self.inspector)?;
                self.save_pref(Pref::Inspector)
            }
            "ui.tools" => {
                self.tools = on(self.tools)?;
                self.save_pref(Pref::Tools)
            }
            "ui.strip" => {
                self.strip = on(self.strip)?;
                self.save_pref(Pref::Strip)
            }
            "ui.uncertainty" => {
                self.uncertainty = on(self.uncertainty)?;
                self.save_pref(Pref::Uncertainty)
            }
            "ui.card" => {
                let name =
                    p.get("card").and_then(Value::as_str).ok_or("card: image, measurements, histogram, parameters, climate, camera or notes")?;
                let card = Card::parse(name)
                    .ok_or_else(|| format!("unknown card {name:?} (image, measurements, histogram, parameters, climate, camera or notes)"))?;
                let on = on(!self.hidden_cards.contains(&card))?;
                self.set_card(card, on)
            }
            // While the Report tab shows, the page's zoom; else the picture's.
            "ui.fit" if self.report_page.open => {
                self.report_page.zoom_by = Some(None);
                Ok(String::new())
            }
            "ui.fit" if self.compare.open => {
                self.compare.zoom_by = Some(None);
                Ok(String::new())
            }
            "ui.fit" => {
                // The last request wins over a zoom not yet done.
                self.fit_view = true;
                self.zoom_by = None;
                Ok(String::new())
            }
            "ui.zoomIn" | "ui.zoomOut" | "ui.zoom100" => {
                let by = match id {
                    "ui.zoomIn" => ZoomBy::Factor(ZOOM_STEP),
                    "ui.zoomOut" => ZoomBy::Factor(1.0 / ZOOM_STEP),
                    _ => ZoomBy::Actual,
                };
                if self.report_page.open {
                    self.report_page.zoom_by = Some(Some(by));
                } else if self.compare.open {
                    self.compare.zoom_by = Some(Some(by));
                } else {
                    self.zoom_by = Some(by);
                }
                Ok(String::new())
            }
            "ui.rename" => {
                let i = self.selected.ok_or("no measurement is selected")?;
                let name = self.session.doc().and_then(|d| d.measurements.get(i)).map(Measurement::display_label).ok_or("no such measurement")?;
                self.renaming = Some((i, name));
                self.show_card(Card::Measurements)
            }
            "ui.tool" => {
                let name =
                    p.get("tool").and_then(Value::as_str).ok_or("tool: select, hand, zoom, spot, box, ellipse, polygon, line, polyline or wand")?;
                let tool = tools::Tool::parse(name)
                    .ok_or_else(|| format!("unknown tool {name:?} (select, hand, zoom, spot, box, ellipse, polygon, line, polyline or wand)"))?;
                if let Some(why) = self.tool_reason(tool) {
                    return Err(why.to_owned());
                }
                // Used on the thermal image: its tab shows.
                self.toggle_report(Some(false));
                self.show_compare(false);
                self.set_tool(tool);
                Ok(String::new())
            }
            "ui.drawLine" | "ui.drawPolyline" | "ui.drawPolygon" => {
                let tool = match id {
                    "ui.drawLine" => tools::Tool::Line,
                    "ui.drawPolyline" => tools::Tool::Polyline,
                    _ => tools::Tool::Polygon,
                };
                self.run_ui("ui.tool", &json!({ "tool": tool.id() }));
                Ok(String::new())
            }
            "ui.wand" => {
                // Both checked before either is taken: a bad one changes nothing.
                let tolerance = match p.get("tolerance").filter(|v| !v.is_null()) {
                    Some(v) => {
                        let t = v.as_f64().filter(|t| (0.0..=planck_engine::MAX_TOLERANCE).contains(t));
                        #[allow(clippy::cast_possible_truncation)] // at most 1000
                        let t = t.ok_or_else(|| format!("tolerance: 0 to {} K, not {v}", planck_engine::MAX_TOLERANCE))? as f32;
                        Some(t)
                    }
                    None => None,
                };
                let is = self.tool == tools::Tool::Wand;
                let on = match p.get("on") {
                    None | Some(Value::Null) => None,
                    Some(Value::Bool(b)) => Some(*b),
                    Some(v) => return Err(format!("on: true or false, not {v}")),
                };
                if let Some(t) = tolerance {
                    self.wand_tolerance = t;
                }
                let on = match on {
                    Some(b) => b,
                    // A tolerance alone leaves the tool, and the tab shown, as they are.
                    None if tolerance.is_some() => return Ok(String::new()),
                    None => !is,
                };
                if on {
                    self.toggle_report(Some(false));
                    self.show_compare(false);
                    self.set_tool(tools::Tool::Wand);
                } else if is {
                    self.set_tool(tools::Tool::Select);
                }
                Ok(String::new())
            }
            "ui.profile" => {
                let i = self.selected.ok_or("no measurement is selected")?;
                self.open_profile(i);
                Ok(String::new())
            }
            "ui.parameters" => {
                self.focus_params = true;
                self.show_card(Card::Parameters)
            }
            // Asked for: the uncertainty tools are turned on (and kept for next time) where they are hidden; shown
            // only while uncertainties are given, the setting stays as chosen.
            "ui.uncertainties" => {
                self.focus_params = true;
                let shown = self.show_card(Card::Parameters);
                // Hidden: turned on. Shown: left as chosen, a choice still to be saved retried as it is.
                if self.uncertainty_shown() {
                    if !self.pending(Pref::Uncertainty) {
                        return shown;
                    }
                } else {
                    self.uncertainty = true;
                }
                let saved = self.save_pref(Pref::Uncertainty);
                shown.and(saved)
            }
            "ui.quit" => {
                self.quit = true;
                Ok(String::new())
            }
            "ui.shortcuts" => {
                self.show_shortcuts = !self.show_shortcuts;
                Ok(String::new())
            }
            "ui.about" => {
                self.show_about = true;
                Ok(String::new())
            }
            "ui.closeReport" => {
                self.close_report();
                Ok(String::new())
            }
            "ui.report" => {
                let on = on(self.report_page.open)?;
                self.toggle_report(Some(on));
                Ok(String::new())
            }
            "ui.compare" => {
                let on = on(self.compare.open)?;
                self.show_compare(on);
                Ok(String::new())
            }
            "ui.stitch" => {
                let on = on(self.stitch_window_open())?;
                self.show_stitch_window(on);
                Ok(String::new())
            }
            "ui.seams" => {
                self.seams = on(self.seams)?;
                Ok(String::new())
            }
            _ => Err(format!("unknown command {id:?}")),
        }
    }

    /// Shows or hides an inspector card, and saves the choice. Names in the settings file this planck doesn't know
    /// (a newer one's cards) are kept.
    fn set_card(&mut self, card: Card, on: bool) -> Result<String, String> {
        if on {
            self.hidden_cards.retain(|c| *c != card);
        } else if !self.hidden_cards.contains(&card) {
            self.hidden_cards.push(card);
        }
        self.save_pref(Pref::Card(card))
    }

    /// Shows the inspector and one of its cards when something in it is asked for (both kept for next time). Both
    /// show even when the choice can't be saved.
    /// Only what this window had hidden is saved, so a choice another window saved stays when both are shown here.
    fn show_card(&mut self, card: Card) -> Result<String, String> {
        // A failed choice another window has since replaced doesn't make this one save over it.
        if let Some(store) = &self.store {
            let now = store.load();
            if now.unread().is_none() {
                self.last_read = Some(now.clone());
            }
            self.drop_superseded(&now, &[]);
        }
        let mut save = Vec::new();
        if self.hidden_cards.contains(&card) || self.pending(Pref::Card(card)) {
            self.hidden_cards.retain(|c| *c != card);
            save.push(Pref::Card(card));
        }
        if !self.inspector || self.pending(Pref::Inspector) {
            self.inspector = true;
            save.push(Pref::Inspector);
        }
        // One write for both, so a restart never finds only one of them saved.
        self.save_prefs(&save)
    }

    /// A save of this setting failed and is still to be made.
    fn pending(&self, pref: Pref) -> bool {
        self.unsaved.iter().any(|(p, _)| *p == pref)
    }

    fn save_pref(&mut self, what: Pref) -> Result<String, String> {
        self.save_prefs(&[what])
    }

    /// Changes settings in the settings file, in one write (read again first, so another planck's choices are kept).
    /// The file is written only when a setting changes there; a file that can't be read is reported, not taken as
    /// holding the choice. A choice that failed to save goes with the next write, unless another window has saved
    /// that setting since; if the two together can't be saved, the new choice is tried alone.
    fn save_prefs(&mut self, what: &[Pref]) -> Result<String, String> {
        // Shared, not taken out: a panic caught mid-save leaves the store in place.
        let Some(store) = self.store.clone() else { return Ok(String::new()) };
        self.save_prefs_in(store.as_ref(), what)
    }

    fn save_prefs_in(&mut self, store: &dyn SettingsStore, what: &[Pref]) -> Result<String, String> {
        if what.is_empty() && self.unsaved.is_empty() {
            return Ok(String::new());
        }
        let before = store.load();
        if before.unread().is_none() {
            self.last_read = Some(before.clone());
        }
        self.drop_superseded(&before, what);
        let pending: Vec<Pref> = self.unsaved.iter().map(|(p, _)| *p).collect();
        let write = |this: &Self, prefs: &[Pref]| -> Result<Prefs, String> {
            let mut p = before.clone();
            for &pref in prefs {
                this.write_pref(&mut p, pref);
            }
            if p != before || before.unread().is_some() {
                store.save(&p).map_err(|e| format!("setting not saved: {e}"))?;
            }
            Ok(p)
        };
        let all: Vec<Pref> = what.iter().copied().chain(pending.iter().copied()).collect();
        let result = match write(self, &all) {
            Ok(p) => {
                self.unsaved.clear();
                Ok(p)
            }
            Err(e) if !pending.is_empty() && !what.is_empty() => write(self, what).map_err(|_| e),
            Err(e) => Err(e),
        };
        match result {
            Ok(p) => {
                self.last_read = Some(p);
                Ok(String::new())
            }
            Err(e) => {
                // What the file held: as read now, else as last read or written here.
                let held = if before.unread().is_none() { Some(&before) } else { self.last_read.as_ref() };
                let was: Vec<_> = what.iter().map(|&p| (p, held.map(|h| Self::saved_value(h, p)))).collect();
                self.unsaved.extend(was);
                Err(e)
            }
        }
    }

    /// Forgets failed choices another window has saved over since (theirs is newer), and those about to be made
    /// again (`what`). A file that can't be read shows no change, so nothing else is forgotten then; once it can,
    /// a choice whose file value was never known is forgotten too (it may be older than what is there now).
    fn drop_superseded(&mut self, now: &Prefs, what: &[Pref]) {
        let readable = now.unread().is_none();
        self.unsaved.retain(|(p, was)| !what.contains(p) && (!readable || was.as_ref().is_some_and(|was| Self::saved_value(now, *p) == *was)));
    }

    /// What the settings file holds for one setting, to tell whether another window has changed it.
    fn saved_value(p: &Prefs, pref: Pref) -> String {
        match pref {
            Pref::Theme => format!("{:?}", p.theme),
            Pref::Ribbon => format!("{:?}", p.ribbon_minimized),
            Pref::Inspector => format!("{:?}", p.inspector),
            Pref::Tools => format!("{:?}", p.tools),
            Pref::Strip => format!("{:?}", p.strip),
            Pref::Uncertainty => format!("{:?}", p.uncertainty),
            Pref::Palette => format!("{:?}", p.palette),
            Pref::Unit => format!("{:?}", p.unit),
            Pref::Colours => format!("{:?}", p.colours),
            Pref::Transparent => format!("{:?} {:?}", p.transparent_below, p.transparent_above),
            // Hidden or not: another card's change, or a list written for the first time, doesn't count.
            Pref::Card(card) => p.hidden_cards.as_ref().is_some_and(|h| h.iter().any(|c| Card::parse(c) == Some(card))).to_string(),
            Pref::ReportTemplate => format!("{:?}", p.report_template),
        }
    }

    /// Puts this window's value of one setting into `p`.
    fn write_pref(&self, p: &mut Prefs, pref: Pref) {
        let view = self.session.view();
        match pref {
            Pref::Theme => p.theme = Some(theme::choice_id(self.theme).to_owned()),
            Pref::Ribbon => p.ribbon_minimized = Some(self.ribbon_minimized),
            Pref::Inspector => p.inspector = Some(self.inspector),
            Pref::Tools => p.tools = Some(self.tools),
            Pref::Strip => p.strip = Some(self.strip),
            Pref::Uncertainty => p.uncertainty = Some(self.uncertainty),
            Pref::Palette => p.palette = Some(planck_engine::cmd::palette_id(view.palette)),
            Pref::Unit => p.unit = Some(planck_engine::cmd::unit_id(view.unit).to_owned()),
            Pref::Colours => p.colours = Some(view.colours),
            Pref::Transparent => (p.transparent_below, p.transparent_above) = (Some(view.below), Some(view.above)),
            Pref::ReportTemplate => p.report_template = Some(self.session.has_default_report().then(|| self.session.default_report())),
            // Only this card changes in the file: another window's choices stay as it saved them.
            Pref::Card(card) => {
                let hide = self.hidden_cards.contains(&card);
                let saved = p.hidden_cards.as_ref().is_some_and(|h| h.iter().any(|c| Card::parse(c) == Some(card)));
                if saved != hide {
                    let mut hidden: Vec<String> = p.hidden_cards.take().unwrap_or_default();
                    hidden.retain(|c| Card::parse(c) != Some(card));
                    if hide {
                        hidden.push(card.label().to_owned());
                    }
                    p.hidden_cards = Some(hidden);
                }
            }
        }
    }

    /// Removes a measurement.
    fn remove_measurement(&mut self, i: usize) {
        self.run("measure.remove", &json!({ "index": i }));
    }

    /// After measurement `i` is removed: the selection, a name being typed and a drag stay on the measurements they
    /// were on (or end with the removed one).
    fn removed(&mut self, i: usize) {
        let shift = |s: usize| match s.cmp(&i) {
            std::cmp::Ordering::Less => Some(s),
            std::cmp::Ordering::Equal => None,
            std::cmp::Ordering::Greater => Some(s - 1),
        };
        self.selected = self.selected.and_then(shift);
        self.profile = self.profile.and_then(|w| shift(w.index).map(|index| profile::ProfileWindow { index, ..w }));
        self.renaming = self.renaming.take().and_then(|(r, text)| shift(r).map(|r| (r, text)));
        // A drag on another measurement goes on; one on the removed measurement ends.
        self.gesture = match self.gesture {
            Gesture::Edit(e, handle) => shift(e).map_or(Gesture::Stale, |e| Gesture::Edit(e, handle)),
            g => g,
        };
    }

    /// Runs an engine command, keeping the window's hold on measurements right when one is removed.
    fn run_engine(&mut self, id: &str, params: &Value) -> Result<String, String> {
        if self.waits_for_answer(id) {
            return Err(ANSWER_FIRST.to_owned());
        }
        // At either end of the folder ← or → stays on the file, as a click on it in the strip does: nothing to ask.
        let at_end = match (id, self.session.position()) {
            ("file.previous", Some((i, _))) => i == 0,
            ("file.next", Some((i, n))) => i + 1 >= n,
            ("file.openAt", Some((i, _))) => params.get("index").and_then(Value::as_u64) == Some(i as u64),
            _ => false,
        };
        if matches!(
            id,
            "file.previous" | "file.next" | "file.openAt" | "file.open" | "file.close" | "analysis.apply" | "analysis.revert" | "project.open"
        ) && !at_end
            && self.hold(Leave::Run(id.to_owned(), params.clone()))
        {
            return Ok(String::new());
        }
        // In a browser there is no folder to write to: the analysis is downloaded.
        if id == "analysis.save" && self.browser && params.get("path").is_none_or(Value::is_null) {
            return self.download_analysis().map(|()| String::new());
        }
        // Which one goes, resolved as the engine resolves it (a measurement made a mask region goes too, unless kept).
        let goes = id == "measure.remove" || (id == "mask.fromMeasurement" && params.get("keep").and_then(Value::as_bool) != Some(true));
        let removing = goes.then(|| planck_engine::cmd::measurement_target(&self.session, params).ok()).flatten();
        let colours_before = self.session.view().colours;
        let transparent_before = (self.session.view().below, self.session.view().above);
        let r = self.session.run(id, params);
        // Copied text goes to the clipboard, not the status bar.
        if id == "edit.copy" {
            return r.map(|text| {
                self.copy_out = Some(text.clone());
                let kind = planck_engine::clip::paste_kind(&text);
                self.clipboard = Some((text, kind));
                "Copied".to_owned()
            });
        }
        if let Some(i) = removing.filter(|_| r.is_ok()) {
            self.removed(i);
        }
        // The palette, unit and colours chosen are kept for the next start (breaks placed by hand are not); a failed
        // save is the command's error (the window shows the choice all the same).
        // The number of colours and the thresholds whatever changed them (a paste of a colour scale too). Breaks moved
        // (each frame of a drag) change no setting; one removed changes the number of colours.
        // A saved analysis applied or gone back from (also by opening a file) brings its file's scale: not a choice
        // to keep for the next start.
        let analysis = id.starts_with("analysis.") || id.starts_with("file.");
        let pref = match id {
            _ if analysis => None,
            "view.palette" => Some(Pref::Palette),
            "view.unit" => Some(Pref::Unit),
            "report.setDefault" => Some(Pref::ReportTemplate),
            _ if self.session.view().colours != colours_before => Some(Pref::Colours),
            _ => None,
        };
        let transparent_changed = !analysis && (self.session.view().below, self.session.view().above) != transparent_before;
        // Thresholds come every frame of a field's drag: then saved once the pointer is let go (see `frame`).
        let transparent_now = transparent_changed && r.is_ok() && !self.threshold_drag;
        if transparent_changed && self.threshold_drag {
            self.transparent_to_save = true;
        }
        let out = match (pref, transparent_now) {
            (Some(p), true) => r.and_then(|msg| self.save_prefs(&[p, Pref::Transparent]).map(|_| msg).map_err(|e| format!("shown, but {e}"))),
            (None, true) => r.and_then(|msg| self.save_pref(Pref::Transparent).map(|_| msg).map_err(|e| format!("shown, but {e}"))),
            (p, false) => self.save_after(id, params, r, p),
        };
        // Saved now: a save put off from an earlier drag has nothing left to do (and would write the same).
        if transparent_now && out.is_ok() {
            self.transparent_to_save = false;
        }
        out
    }

    /// The save after a command that changed `pref` (if any), or the retry of one that failed before.
    fn save_after(&mut self, id: &str, params: &Value, r: Result<String, String>, pref: Option<Pref>) -> Result<String, String> {
        match (r, pref) {
            (Ok(msg), Some(pref)) => self.save_pref(pref).map(|_| msg).map_err(|e| format!("shown, but {e}")),
            // The same number chosen again while its save failed: tried again, unless another window has saved one
            // since (as with the next save). Not for breaks moved, which come every frame of a drag.
            // Likewise the same thresholds, or the same colour scale pasted again.
            (Ok(msg), None)
                if !self.threshold_drag
                    && ((id == "scale.steps" && self.pending(Pref::Colours))
                        || ((matches!(id, "scale.transparent" | "scale.set") || (id == "edit.paste" && pasted_scale(params)))
                            && (self.pending(Pref::Colours) || self.pending(Pref::Transparent)))) =>
            {
                self.save_prefs(&[]).map(|_| msg).map_err(|e| format!("shown, but {e}"))
            }
            (r, _) => r,
        }
    }

    /// Before the window closes: thresholds still to be saved, and any save that failed (tried once more; the window
    /// closes all the same, as asked). A front end that closes the window itself calls this first.
    pub fn save_before_closing(&mut self) {
        if std::mem::take(&mut self.transparent_to_save) {
            let _ = self.save_pref(Pref::Transparent);
        } else if !self.unsaved.is_empty() {
            let _ = self.save_prefs(&[]);
        }
    }

    /// Saves the transparency thresholds changed by [`App::run_engine`] once no pointer button is held (not on every
    /// frame of a drag); a failed save shows in the status bar.
    fn save_transparent_when_let_go(&mut self, ctx: &egui::Context) {
        if self.transparent_to_save && !ctx.input(|i| i.pointer.any_down()) {
            self.transparent_to_save = false;
            if let Err(e) = self.save_pref(Pref::Transparent) {
                self.session.status = format!("error: transparency shown, but {e}");
            }
        }
    }

    /// planck's icon for the header, loaded once.
    fn logo(&mut self, ctx: &egui::Context) -> Option<TextureHandle> {
        if self.logo.is_none() {
            let img = image::load_from_memory(include_bytes!("../../../assets/icon/planck-256.png")).ok()?.into_rgba8();
            let size = [img.width() as usize, img.height() as usize];
            let image = egui::ColorImage::from_rgba_unmultiplied(size, img.as_raw());
            self.logo = Some(ctx.load_texture("planck-logo", image, egui::TextureOptions::LINEAR));
        }
        self.logo.clone()
    }

    /// The controls of the header, the File menu (when open) and the ribbon as last drawn: where each is
    /// ("Header", "File", "Home › Zoom") and its command id.
    pub fn ribbon_controls(&self) -> &[(String, &'static str)] {
        &self.ribbon_ids
    }

    /// Opens a ribbon tab by its label (for scripts and tests); false if there is none.
    pub fn show_tab(&mut self, label: &str) -> bool {
        match Tab::ALL.into_iter().find(|t| t.label().eq_ignore_ascii_case(label)) {
            Some(t) => {
                self.tab = t;
                true
            }
            None => false,
        }
    }

    /// The measurement selected for the ribbon's Rename and Remove.
    pub fn selected(&self) -> Option<usize> {
        self.selected
    }

    /// The ribbon is minimised to its tabs.
    pub fn ribbon_minimized(&self) -> bool {
        self.ribbon_minimized
    }

    /// The keyboard shortcuts window is open.
    pub fn shortcuts_shown(&self) -> bool {
        self.show_shortcuts
    }

    /// The magic wand is on: a click on the image adds a region.
    pub fn wand_on(&self) -> bool {
        self.wand_active()
    }

    /// The chosen tool acts on a click now (a measurement tool waits while a folder search looks).
    pub fn tool_ready(&self) -> bool {
        self.tool_acts()
    }

    /// The temperature the status bar shows under the pointer, if it is over the picture.
    pub fn cursor_reading(&self) -> Option<&str> {
        self.cursor_reading.as_deref()
    }

    /// The tool chosen (`ui.tool`'s name for it).
    pub fn tool(&self) -> &'static str {
        self.tool.id()
    }

    /// Shows and saves a theme choice.
    fn set_theme(&mut self, choice: ThemePreference) -> Result<String, String> {
        self.theme = choice;
        self.themed = false;
        self.save_pref(Pref::Theme).map_err(|e| e.replace("setting", "theme"))
    }

    /// Opens a file as the Open dialog does (the folder is listed for ← and →).
    pub fn open_path(&mut self, path: &Path) {
        self.open(path);
    }

    /// Opens files given as bytes with their names (a browser's picked or dropped files): the first by name that
    /// reads is shown; ← and → go through the others.
    pub fn open_files(&mut self, files: Vec<(String, Vec<u8>)>) {
        // Held without a copy: the files may be large (asked only when there is something to save). A saved
        // analysis given alone is applied to the file shown: that too replaces the changes.
        if self.must_ask() {
            if self.leave.is_some() {
                self.session.status = ANSWER_FIRST.to_owned();
            } else {
                self.leave = Some(Leave::Files(files));
            }
            return;
        }
        // A file or an analysis given now replaces what an emissivity pick still being read was asked for.
        self.emissivity_for = None;
        match self.session.open_files(files) {
            Ok(msg) => self.session.status = msg,
            Err(e) => self.session.status = format!("error: {e}"),
        }
        self.follow_session();
    }

    /// In a browser: Open was asked for since the last call (the page then shows its file picker).
    pub fn take_open_request(&mut self) -> bool {
        std::mem::take(&mut self.open_requested)
    }

    /// Shows a message in the status bar (the browser's page reports a file it couldn't read or save).
    pub fn report(&mut self, message: impl Into<String>) {
        self.session.status = message.into();
    }

    /// In a browser: the files saved since the last call, to hand to the browser as downloads.
    pub fn take_downloads(&mut self) -> Vec<Download> {
        std::mem::take(&mut self.downloads)
    }

    /// Shown as the web page does (files given as bytes, choosers and downloads instead of the system's dialogs).
    pub fn is_browser(&self) -> bool {
        self.browser
    }

    /// The analysis shown had changes not saved in the last frame (cheaper than asking the session).
    pub fn unsaved(&self) -> bool {
        self.unsaved_shown
    }

    /// The session behind the window.
    pub fn session(&self) -> &Session {
        &self.session
    }

    /// The theme choice: light, dark or the system's.
    pub fn theme(&self) -> ThemePreference {
        self.theme
    }

    /// Background work is running (a folder search, the parallax fit).
    /// The folder strip, or the panorama window, is still waiting for thumbnails of files it shows (or for the times
    /// of the files a burst needs).
    pub fn strip_loading(&self) -> bool {
        self.strip_waiting() || self.stitch_window_waiting()
    }

    /// How far the report's page is enlarged beyond fitting its tab (1: fitted), and its middle moved from the tab's,
    /// points (for tests).
    #[doc(hidden)]
    pub fn report_zoom(&self) -> (f32, egui::Vec2) {
        (self.report_page.zoom.max(1.0), self.report_page.pan)
    }

    /// The folder strip shows a picture of the file named `name` (for tests).
    pub fn strip_texture(&self, name: &str) -> bool {
        self.strip_has(name)
    }

    /// Why the command `id` (the engine's or a `ui.*` one) with `params` can't run now, as its control says; `None`
    /// if it can. For controls outside the window, such as the macOS menu bar.
    pub fn disabled_reason(&self, id: &str, params: &Value) -> Option<&'static str> {
        match (id, params.get("mode").and_then(Value::as_str).and_then(Mode::parse)) {
            // As the ribbon's view buttons: each mode by what the file holds.
            ("view.mode", Some(mode)) => {
                self.session.doc().is_none().then_some("Open a thermogram first").or(self.session.mode_available(mode).err())
            }
            _ => self.reason(id),
        }
    }

    /// For tests: leaves what background work finishes waiting until let go of, so "while a file is still being read"
    /// lasts as long as a test needs, however fast the read.
    #[doc(hidden)]
    pub fn hold_background(&mut self, held: bool) {
        self.background_held = held;
    }

    /// Takes in what the background work finished (another file found in the folder, the alignment, …) without a
    /// frame, as when the window is minimised; `true` while some is still running.
    pub fn poll_background(&mut self) -> bool {
        let running = !self.background_held && self.session.poll();
        self.follow_session();
        running
    }

    /// Shows the file dialog to open a thermogram, as the ribbon's Open… does (a dialog is no command: commands
    /// take the path).
    pub fn show_open_dialog(&mut self) {
        if self.waits_for_answer("file.open") {
            self.session.status = ANSWER_FIRST.to_owned();
            return;
        }
        self.open_dialog();
    }

    /// Asks where to save the analysis and saves it there, as the File menu's Save analysis as… does.
    pub fn show_save_analysis_dialog(&mut self) {
        if self.waits_for_answer("analysis.save") {
            self.session.status = ANSWER_FIRST.to_owned();
            return;
        }
        self.save_analysis_as();
    }

    /// Background work runs: a folder search (or an open), the parallax fit or stitching.
    pub fn busy(&self) -> bool {
        self.session.searching().is_some() || self.session.fit_status() == FitStatus::Running || self.session.stitching()
    }

    /// The uncertainty tools are shown: chosen on the View tab, or uncertainties are given (their ± shows, so the
    /// tools to change or clear them do too).
    pub fn uncertainty_shown(&self) -> bool {
        self.uncertainty || !self.session.uncertainties().is_empty()
    }

    fn view(&self) -> View {
        *self.session.view()
    }

    /// Runs one of the viewer's own commands from a control; an error goes to the status bar.
    fn run_ui(&mut self, id: &str, params: &Value) {
        if let Err(e) = self.ui_command(id, params) {
            self.session.status = format!("error: {e}");
        }
    }

    /// Runs a command on a file a dialog chose, the path as `params`' `path`: refused in the status bar when the
    /// path is not text a command can take (a name not in UTF-8). (The system's dialogs only: not in a browser.)
    #[cfg(not(target_arch = "wasm32"))]
    fn run_on_path(&mut self, id: &str, path: &std::path::Path, mut params: Value) -> bool {
        let Some(text) = path.to_str() else {
            self.session.status = format!("error: {} cannot be used: its name is not UTF-8 text; rename it", path.display());
            return false;
        };
        if let Some(o) = params.as_object_mut() {
            o.insert("path".to_owned(), Value::String(text.to_owned()));
        }
        self.run(id, &params)
    }

    /// Runs a command by id; its outcome goes to the status bar.
    fn run(&mut self, id: &str, params: &Value) -> bool {
        let ok = match self.run_engine(id, params) {
            Ok(m) => {
                if !m.is_empty() {
                    self.session.status = m;
                }
                true
            }
            Err(e) => {
                self.session.status = format!("error: {e}");
                false
            }
        };
        self.follow_session();
        ok
    }

    /// Opens a file. Paths go to the engine directly, not through a command's JSON: a file name need not be valid
    /// UTF-8.
    fn open(&mut self, path: &Path) {
        if self.hold(Leave::Open(path.to_path_buf())) {
            return;
        }
        if let Err(e) = self.session.open(path, true).map(|msg| self.session.status = msg) {
            self.session.status = format!("error: {}: {e}", planck_engine::file_name(path));
        }
        self.follow_session();
    }

    /// Holds `leave` while the analysis shown has changes not saved (the window then asks); true when held.
    fn hold(&mut self, leave: Leave) -> bool {
        if !self.must_ask() {
            return false;
        }
        // A question already asked is answered first: what it holds isn't swapped for this (quitting aside).
        if self.leave.is_some() && !matches!(leave, Leave::Quit) {
            self.session.status = ANSWER_FIRST.to_owned();
            return true;
        }
        self.leave = Some(leave);
        true
    }

    /// The question whether to save is up: what would leave the file, save it or change it waits for its answer.
    fn waits_for_answer(&self, id: &str) -> bool {
        self.leave.is_some()
            && !self.leaving
            && matches!(
                id,
                "file.previous"
                    | "file.next"
                    | "file.openAt"
                    | "file.open"
                    | "file.close"
                    | "analysis.save"
                    | "analysis.apply"
                    | "analysis.revert"
                    | "project.open"
                    | "edit.paste"
            )
    }

    /// Leaving the file shown now would lose changes to its analysis.
    fn must_ask(&self) -> bool {
        !self.leaving && self.session.unsaved()
    }

    /// Does what was held, now that the changes were saved or let go.
    pub(super) fn go(&mut self, leave: Leave) {
        self.leaving = true;
        match leave {
            Leave::Run(id, params) => {
                self.run(&id, &params);
            }
            Leave::Open(path) => self.open(&path),
            Leave::Files(files) => self.open_files(files),
            Leave::Apply(path) => self.apply_analysis_path(&path),
            // Closed in this frame; the changes let go of, the close that follows asks nothing.
            Leave::Quit => {
                self.session.let_go_of_changes();
                self.quit = true;
            }
        }
        self.leaving = false;
    }

    /// The analysis as a browser download, `<file>.planck.json`.
    fn download_analysis(&mut self) -> Result<(), String> {
        let (name, bytes) = self.session.analysis_download()?;
        // The page can't tell whether the browser's own dialog was cancelled: counted as saved, and said so.
        self.session.status = format!("Downloading {name}; counted as saved (cancelled in the browser? save again)");
        self.downloads.push(Download { name, bytes });
        Ok(())
    }

    /// Asks which project file to make or open, or which thermograms to add to the open one, and runs the command.
    pub(super) fn project_dialog(&mut self, what: Project) {
        // A path is passed to the engine as text: one that isn't (UTF-8) is said, not sent.
        #[cfg(not(target_arch = "wasm32"))]
        let text = |this: &mut Self, p: &Path| -> Option<String> {
            let t = p.to_str().map(str::to_owned);
            if t.is_none() {
                this.session.status = format!("error: {} has a name that isn't text (UTF-8); a project can't name it", p.display());
            }
            t
        };
        #[cfg(not(target_arch = "wasm32"))]
        {
            let dir = self.session.project().or_else(|| self.session.doc().map(|d| d.path.as_path())).and_then(Path::parent).map(Path::to_path_buf);
            let projects = |d: rfd::FileDialog| d.add_filter("planck project", &["json", "JSON"]);
            let mut dialog = rfd::FileDialog::new();
            if let Some(dir) = dir {
                dialog = dialog.set_directory(dir);
            }
            match what {
                Project::New => {
                    let folder = self
                        .session
                        .doc()
                        .and_then(|d| d.path.parent())
                        .and_then(|p| p.file_name())
                        .map_or("analysis".into(), |n| n.to_string_lossy().into_owned());
                    if let Some(path) = projects(dialog).set_file_name(format!("{folder}{}", planck_engine::project::SUFFIX)).save_file()
                        && let Some(path) = text(self, &path)
                    {
                        // The dialog has asked before replacing a file.
                        self.run("project.new", &serde_json::json!({ "path": path, "replace": true }));
                    }
                }
                Project::Open => {
                    if let Some(path) = projects(dialog).pick_file()
                        && let Some(path) = text(self, &path)
                    {
                        self.run("project.open", &serde_json::json!({ "path": path }));
                    }
                }
                Project::Add => {
                    if let Some(paths) = dialog.add_filter("Thermograms", &thermogram_extensions()).pick_files() {
                        let paths: Option<Vec<String>> = paths.iter().map(|p| text(self, p)).collect();
                        if let Some(paths) = paths {
                            self.run("project.add", &serde_json::json!({ "paths": paths }));
                        }
                    }
                }
            }
        }
        #[cfg(target_arch = "wasm32")]
        let _ = what;
    }

    /// Asks for an analysis saved for this image and applies it: a file dialog, or in a browser the page's picker
    /// (a `.planck.json` picked alone applies to the file shown).
    pub(super) fn apply_analysis_dialog(&mut self) {
        if self.browser {
            self.open_requested = true;
        } else {
            #[cfg(not(target_arch = "wasm32"))]
            self.apply_analysis_dialog_native();
        }
    }

    /// Asks for an emissivity image for the open file and imports it: a file dialog (`mask.importEmissivity`), or in
    /// a browser the page's picker ([`App::take_emissivity_request`], then [`App::import_emissivity`]).
    pub(super) fn import_emissivity_dialog(&mut self) {
        if self.browser {
            self.emissivity_requested = true;
            self.emissivity_for = Some(self.session.measurements_generation());
        } else {
            #[cfg(not(target_arch = "wasm32"))]
            self.import_emissivity_dialog_native();
        }
    }

    /// In a browser: an emissivity image was asked for since the last call (the page then shows its file picker).
    pub fn take_emissivity_request(&mut self) -> bool {
        std::mem::take(&mut self.emissivity_requested)
    }

    /// In a browser: imports the emissivity image the page's picker read, as `mask.importEmissivity` imports a file.
    pub fn import_emissivity(&mut self, name: &str, bytes: &[u8]) {
        // Asked before another file opened or an analysis was applied or reverted (while the page read it): not for
        // what is shown now.
        if self.emissivity_for.take() != Some(self.session.measurements_generation()) {
            self.session.status = format!("error: {name} was picked before another file or analysis replaced the one shown; import it again");
            return;
        }
        self.session.status = match self.session.import_emissivity_bytes(name, bytes) {
            Ok(msg) => msg,
            Err(e) => format!("error: {e}"),
        };
        self.follow_session();
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn import_emissivity_dialog_native(&mut self) {
        let mut dialog =
            rfd::FileDialog::new().add_filter("Emissivity image", &["tif", "tiff", "png", "csv", "txt", "TIF", "TIFF", "PNG", "CSV", "TXT"]);
        if let Some(dir) = self.session.doc().and_then(|d| d.path.parent()) {
            dialog = dialog.set_directory(dir);
        }
        if let Some(path) = dialog.pick_file() {
            self.run_on_path("mask.importEmissivity", &path, serde_json::json!({}));
        }
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn apply_analysis_dialog_native(&mut self) {
        let mut dialog = rfd::FileDialog::new().add_filter("planck analysis", &["json", "JSON"]);
        if let Some(dir) = self.session.doc().and_then(|d| d.path.parent()) {
            dialog = dialog.set_directory(dir);
        }
        if let Some(path) = dialog.pick_file()
            && !self.hold(Leave::Apply(path.clone()))
        {
            self.apply_analysis_path(&path);
        }
    }

    /// The saved analysis a held action would apply (Apply analysis…, a drop, the `analysis.apply` command).
    pub(super) fn pending_analysis(&self) -> Option<PathBuf> {
        match self.leave.as_ref()? {
            Leave::Apply(p) => Some(p.clone()),
            Leave::Run(id, params) if id == "analysis.apply" => params.get("path").and_then(Value::as_str).map(PathBuf::from),
            _ => None,
        }
    }

    /// Applies the saved analysis at `path` to the file shown.
    fn apply_analysis_path(&mut self, path: &Path) {
        let r = self.session.apply_analysis_file(path);
        self.session.status = r.unwrap_or_else(|e| format!("error: {e}"));
        self.follow_session();
    }

    /// Asks where to save the analysis (a folder that can't be written, say), and saves it there; true when saved.
    /// In a browser it is downloaded, as Save analysis does.
    pub(super) fn save_analysis_as(&mut self) -> bool {
        if self.browser {
            self.save_then()
        } else {
            #[cfg(not(target_arch = "wasm32"))]
            let saved = self.save_analysis_as_native();
            #[cfg(target_arch = "wasm32")]
            let saved = false;
            saved
        }
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn save_analysis_as_native(&mut self) -> bool {
        let Some(doc) = self.session.doc() else { return false };
        let side = planck_engine::analysis::sidecar_path(&doc.path);
        let mut dialog = rfd::FileDialog::new().add_filter("planck analysis", &["json"]).set_file_name(planck_engine::file_name(&side));
        if let Some(dir) = doc.path.parent() {
            dialog = dialog.set_directory(dir);
        }
        let Some(path) = dialog.save_file() else { return false };
        // Not over the analysis about to be applied (it would be lost before it is read).
        if self.pending_analysis().is_some_and(|p| p == path || planck_thermogram::same_file(&p, &path)) {
            self.session.status = format!("error: {} is the analysis about to be applied: save elsewhere", planck_engine::file_name(&path));
            return false;
        }
        // The dialog has asked before replacing a file.
        let r = self.session.save_analysis(Some(&path), true);
        self.session.status = match &r {
            Ok(m) => m.clone(),
            Err(e) => format!("error: {e}"),
        };
        r.is_ok()
    }

    /// Saves the analysis (or downloads it), then does what was held; true when it was saved.
    pub(super) fn save_then(&mut self) -> bool {
        let r = if self.browser { self.download_analysis() } else { self.session.save_analysis(None, false).map(|m| self.session.status = m) };
        match r {
            Ok(()) => true,
            Err(e) => {
                self.session.status = format!("error: {e}");
                false
            }
        }
    }

    /// Saves the picture (by the name's extension) or the temperatures (in `format`), with the outcome in the
    /// status bar.
    #[cfg(not(target_arch = "wasm32"))]
    fn export(&mut self, path: &Path, format: ExportFormat) {
        let r = match format {
            ExportFormat::Render(_) => self.session.export_render(path),
            ExportFormat::Temperatures(f) => self.session.export_temperatures(path, Some(f)),
            ExportFormat::Uncertainty => self.session.export_uncertainty(path),
            ExportFormat::Humidity(sep) => self.session.export_surface_humidity(path, sep),
            ExportFormat::Frsi(sep) => self.session.export_frsi(path, sep),
            ExportFormat::Difference(sep) => self.session.export_difference(path, sep),
            ExportFormat::Measurements(f) => self.session.export_measurements(path, Some(f)),
            ExportFormat::Report(_) | ExportFormat::ReportPdf => self.session.export_report(path),
        };
        self.session.status = r.unwrap_or_else(|e| format!("error: {e}"));
    }

    /// Screen state that belonged to the previous file is dropped when another one opens.
    fn follow_session(&mut self) {
        self.follow_formulas();
        self.follow_comparison();
        // A name being typed for an alarm follows it to its place now, by the name it had; gone with it, it goes.
        if let Some((i, of, _)) = &mut self.alarm_edit {
            let of = of.to_lowercase();
            let at = self.session.doc().and_then(|d| d.thresholds.iter().position(|t| t.name.to_lowercase() == of));
            match at {
                Some(k) => *i = k,
                None => self.alarm_edit = None,
            }
        }
        // A measurement tool goes back to Select when it can't add measurements (the visible photo is shown, say), as
        // its button is off then. (Not while no file is open: the next one opened takes it.)
        if self.tool.measures() && self.session.doc().is_some() && self.tool_reason(self.tool).is_some() {
            // What the status bar says (the command's outcome that caused this) stays, unless it is how to use the
            // tool left.
            let hint = self.tool_status(self.tool);
            let status = std::mem::take(&mut self.session.status);
            self.set_tool(tools::Tool::Select);
            if status != hint {
                self.session.status = status;
            }
        }
        // The measurements replaced (an analysis applied): what was held for one of them goes.
        if self.session.measurements_generation() != self.measurements {
            self.measurements = self.session.measurements_generation();
            self.renaming = None;
            self.formula_edit.clear();
            self.alarm_edit = None;
            self.selected = None;
            // The tool stays; a shape half drawn goes (quietly: the status bar says what replaced them).
            self.drop_drawing();
            self.gesture = match self.gesture {
                Gesture::Edit(..) => Gesture::Stale,
                g => g,
            };
        }
        if self.session.generation() != self.generation {
            self.generation = self.session.generation();
            // A question about leaving the file before (a browse begun earlier opened another under it) is no
            // longer asked of it. What it held about that file (the next one, closing it, an analysis for it) goes
            // with it; what names its own way (quitting, a path or files to open) is done now, or asked again if
            // this file has changes too.
            if let Some(leave) = self.leave.take() {
                let anywhere = match &leave {
                    Leave::Quit | Leave::Open(_) => true,
                    // Files with a thermogram name their own way; an analysis alone was for the file before.
                    Leave::Files(files) => files.iter().any(|(name, _)| {
                        let ext = Path::new(name).extension().and_then(|e| e.to_str()).map(str::to_ascii_lowercase).unwrap_or_default();
                        planck_thermogram::EXTENSIONS.contains(&ext.as_str())
                    }),
                    Leave::Run(id, _) => matches!(id.as_str(), "file.open" | "project.open"),
                    Leave::Apply(_) => false,
                };
                if anywhere && self.must_ask() {
                    self.leave = Some(leave);
                } else if anywhere {
                    self.go(leave);
                }
            }
            self.renaming = None;
            self.formula_edit.clear();
            self.alarm_edit = None;
            self.selected = None;
            self.drop_drawing();
            // A save of the old file's plot still waiting for the window's picture is dropped.
            self.plot_shot = None;
            self.gesture = match self.gesture {
                // (A Zoom rectangle begun on the file before isn't zoomed to on this one either.)
                Gesture::Edit(..) | Gesture::Zoom(_) => Gesture::Stale,
                g => g,
            };
            self.fit_view = true;
            // A zoom chosen for the old file and not yet drawn is not taken to the new one.
            self.zoom_by = None;
            // The file closed: its report and profile go with it (the next file opens on its thermal image).
            if self.session.doc().is_none() {
                self.close_report();
                self.profile = None;
                // (Its picture and the strip's thumbnails are let go of on the graphics card too.)
                self.texture = None;
                self.strip_state = strip::StripState::default();
            }
        }
    }

    fn set_mode(&mut self, mode: Mode) {
        if self.session.mode_available(mode).is_ok() && mode != self.view().mode && self.run("view.mode", &json!({ "mode": mode_id(mode) })) {
            self.fit_view = true;
            self.zoom_by = None;
        }
    }

    fn ensure_picture(&mut self, ctx: &egui::Context) {
        let fresh = match self.session.update_picture() {
            Ok(fresh) => fresh,
            Err(e) => {
                self.session.status = format!("error: {e}");
                self.fit_view = true;
                self.detail = 1.0;
                return;
            }
        };
        let Some(c) = self.session.doc().and_then(|d| d.composite()) else { return };
        if !fresh && self.texture.is_some() {
            return;
        }
        // Keep the on-screen size when the picture's resolution changes (edges upscale it).
        if let Some(old) = self.previous_width.filter(|&w| w > 0 && w != c.width)
            && c.width > 0
            && !self.fit_view
        {
            self.zoom *= old as f32 / c.width as f32;
        }
        self.previous_width = Some(c.width);
        // Only the thermal view is enlarged for edges; its map's scale says by how much.
        self.detail = match (self.view().mode, c.thermal) {
            (Mode::Thermal, Some(m)) if m.scale >= 1.0 => m.scale,
            _ => 1.0,
        };
        // The GPU limits texture sides (often 8192): show larger pictures reduced. The picture itself, its thermal
        // map and "Save render" keep full resolution.
        let max_side = ctx.input(|i| i.max_texture_side).max(1);
        let image = texture_image(c, max_side);
        // Magnified on screen: blocks of pixels unless smoothing is chosen.
        let filter = if self.view().interpolate { egui::TextureOptions::LINEAR } else { egui::TextureOptions::NEAREST };
        match self.texture.as_mut() {
            // Replacing the image in place keeps the old one on screen until the new one is uploaded.
            Some(tex) => tex.set(image, filter),
            None => self.texture = Some(ctx.load_texture("picture", image, filter)),
        }
    }

    fn frame(&mut self, root: &mut egui::Ui) {
        let ctx = root.ctx().clone();
        if !self.themed {
            theme::install(&ctx, self.theme);
            self.themed = true;
        }
        let t = theme::tokens(&ctx);
        // A saved JPEG has no transparency: the transparent parts show the canvas, as on screen.
        self.session.set_background([t.canvas.r(), t.canvas.g(), t.canvas.b()]);
        // (Before anything is drawn: a menu open now is closed by a press in this frame; a finger taken back lets
        // go of the block it moves.)
        self.report_frame_begins(&ctx);
        self.handle_input(&ctx);
        self.save_transparent_when_let_go(&ctx);
        if !self.background_held && self.session.poll() {
            ctx.request_repaint_after(std::time::Duration::from_millis(50));
        }
        self.follow_session();
        // A measurement removed some other way (a script) takes the selection with it.
        let count = self.session.doc().map_or(0, |d| d.measurements.len());
        self.selected = self.selected.filter(|&i| i < count);
        self.ensure_picture(&ctx);
        self.ensure_compared_picture(&ctx);
        // Found once a frame (it compares the whole analysis, which may be large).
        self.unsaved_shown = self.session.unsaved();
        self.top(root);
        self.status_bar(root);
        // Above the status bar, the window's full width.
        self.strip(root);
        self.report_follow();
        if self.session.doc().is_some() && self.inspector {
            // At most half the window, so the picture keeps room however narrow it gets.
            let width = root.available_width();
            let max = (width * 0.5).max(INSPECTOR_MIN);
            egui::Panel::right("inspector")
                .resizable(true)
                .default_size(320.0_f32.min(width * 0.4).max(INSPECTOR_MIN))
                .size_range(INSPECTOR_MIN..=max)
                .frame(egui::Frame::new().fill(t.panel).inner_margin(egui::Margin::symmetric(12, 8)))
                .show(root, |ui| {
                    egui::ScrollArea::vertical().show(ui, |ui| self.inspector(ui));
                });
        }
        if self.session.doc().is_some() && self.tools {
            egui::Panel::left("tools")
                .resizable(false)
                .exact_size(tools::PANE_WIDTH)
                .frame(egui::Frame::new().fill(t.panel).inner_margin(egui::Margin::symmetric(0, 8)))
                .show(root, |ui| {
                    egui::ScrollArea::vertical().show(ui, |ui| self.tool_pane(ui));
                });
        }
        self.windows(&ctx);
        self.profile_window(&ctx);
        self.sensor_log_window(&ctx);
        self.stitch_window(&ctx);
        // Closed by the window's close button or the system: what is still to be saved goes first.
        if ctx.input(|i| i.viewport().close_requested()) {
            if self.hold(Leave::Quit) {
                ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            } else {
                self.save_before_closing();
            }
        }
        if std::mem::take(&mut self.quit) && !self.hold(Leave::Quit) {
            self.save_before_closing();
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        }
        // The thermal image, and the report when open, as tabs over it.
        if self.session.doc().is_some() {
            egui::Panel::top("view tabs")
                .frame(egui::Frame::new().fill(t.panel).inner_margin(egui::Margin { left: 6, right: 8, top: 4, bottom: 0 }))
                .show(root, |ui| self.view_tabs(ui));
        }
        egui::CentralPanel::default().frame(egui::Frame::new().fill(t.canvas)).show(root, |ui| {
            if self.report_page.open && self.session.doc().is_some() {
                self.report_tab(ui);
            } else if self.compare.open && self.session.compared().is_some() {
                self.compare_tab(ui);
            } else {
                self.canvas(ui);
            }
        });
        self.report_sketch_end(&ctx);
        // egui drops focus when Esc is pressed before the next frame's input handling sees it; remember whether a
        // field or popup had the keyboard, so that Esc only leaves the field and does not also stop a search.
        self.keyboard_busy = ctx.memory(|m| m.focused().is_some()) || egui::Popup::is_any_open(&ctx);
    }

    /// The tabs over the picture: the thermal image, and its report page while open (`ui.report`). The thermal
    /// image's × closes the file (`file.close`), its report with it; the report's closes the report.
    fn view_tabs(&mut self, ui: &mut egui::Ui) {
        let t = theme::tokens(ui.ctx());
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing = vec2(2.0, 0.0);
            let thermal = !self.report_page.open && !self.compare.open;
            let (r, closed) = crate::widgets::closable_tab(ui, "Thermal image", thermal, t.canvas, "Close the file");
            if closed {
                self.run("file.close", &Value::Null);
            } else if r.on_hover_text("The thermogram").clicked() && !thermal {
                if self.report_page.open {
                    self.run_ui("ui.report", &json!({ "on": false }));
                }
                self.show_compare(false);
            }
            if self.report_page.tab {
                let (r, closed) = crate::widgets::closable_tab(ui, "Report", self.report_page.open, t.canvas, "Close the report");
                if closed {
                    self.run_ui("ui.closeReport", &Value::Null);
                } else if r.clicked() && !self.report_page.open {
                    self.run_ui("ui.report", &json!({ "on": true }));
                }
            }
            if self.session.compared().is_some() {
                let (r, closed) = crate::widgets::closable_tab(ui, "Compare", self.compare.open, t.canvas, "Close the comparison");
                if closed {
                    self.run("compare.close", &Value::Null);
                } else if r.on_hover_text("The file shown beside the file compared").clicked() && !self.compare.open {
                    self.run_ui("ui.compare", &json!({ "on": true }));
                }
            }
        });
    }

    fn handle_input(&mut self, ctx: &egui::Context) {
        // A file dropped on the desktop is a path (its folder is listed). In a browser it is only a name, read by
        // the page and handed over through `open_files`.
        // Of several, a thermogram before an analysis (its own sidecar then comes with it).
        let dropped = ctx.input(|i| {
            let paths: Vec<PathBuf> = i.raw.dropped_files.iter().map(|f| f.path().to_path_buf()).filter(|p| !p.as_os_str().is_empty()).collect();
            let thermogram = |p: &&PathBuf| {
                let ext = p.extension().and_then(|e| e.to_str()).map(str::to_ascii_lowercase).unwrap_or_default();
                planck_thermogram::EXTENSIONS.contains(&ext.as_str())
            };
            paths.iter().find(thermogram).or_else(|| paths.first()).cloned()
        });
        if let Some(path) = dropped.filter(|_| !self.browser) {
            // A saved analysis dropped is applied to the file shown, which stays.
            if planck_engine::analysis::may_be_sidecar(&path.to_string_lossy()) && self.session.doc().is_some() {
                if !self.hold(Leave::Apply(path.clone())) {
                    self.apply_analysis_path(&path);
                }
            } else {
                self.open(&path);
            }
        }
        // Ctrl+F1 and F1 work wherever the keyboard is.
        // A held key repeats: these toggle once per press.
        let (ribbon, shortcuts) = ctx.input(|i| {
            let f1 = |command: bool| {
                i.events.iter().any(|e| {
                    matches!(e, egui::Event::Key { key: egui::Key::F1, pressed: true, repeat: false, modifiers, .. } if modifiers.command == command)
                })
            };
            (f1(true), f1(false))
        });
        if ribbon {
            self.run_ui("ui.ribbon", &Value::Null);
        }
        if shortcuts {
            self.run_ui("ui.shortcuts", &Value::Null);
        }
        // Esc while a block is drawn on the report's page lets go of it, nothing else (a field keeps its focus while
        // the pointer drags, as a drag isn't a click: before the field's keys).
        if ctx.input(|i| i.key_pressed(egui::Key::Escape)) && self.report_cancel_sketch() {
            ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape));
            return;
        }
        if ctx.egui_wants_keyboard_input() {
            return;
        }
        // Ctrl+V: parameters, measurements or a range copied in planck (this window or another).
        let pasted = ctx.input(|i| i.events.iter().find_map(|e| if let egui::Event::Paste(text) = e { Some(text.clone()) } else { None }));
        if let Some(text) = pasted {
            self.paste_from_clipboard(&text);
        }
        let zoom = ctx.input(|i| {
            let k = |key| i.key_pressed(key) && !i.modifiers.command;
            if k(egui::Key::Plus) || k(egui::Key::Equals) {
                Some("ui.zoomIn")
            } else if k(egui::Key::Minus) {
                Some("ui.zoomOut")
            } else if k(egui::Key::Num1) {
                Some("ui.zoom100")
            } else if k(egui::Key::F2) {
                Some("ui.rename")
            } else {
                None
            }
        });
        if let Some(id) = zoom
            && self.reason(id).is_none()
        {
            self.run_ui(id, &Value::Null);
        }
        // On the Report tab with a block chosen, the arrows move it (`report_keys`), not through the folder.
        let arrows_taken = self.report_has_arrows(ctx);
        let keys = ctx.input(|i| {
            let k = |key| i.key_pressed(key);
            [
                i.modifiers.command && k(egui::Key::O),
                i.modifiers.command && !i.modifiers.shift && k(egui::Key::S),
                i.modifiers.command && i.modifiers.shift && k(egui::Key::S),
                i.modifiers.command && !i.modifiers.shift && !i.modifiers.alt && k(egui::Key::W),
                (k(egui::Key::ArrowLeft) && !arrows_taken) || k(egui::Key::PageUp),
                (k(egui::Key::ArrowRight) && !arrows_taken) || k(egui::Key::PageDown),
                k(egui::Key::F),
                k(egui::Key::T),
                k(egui::Key::O) && !i.modifiers.command,
                k(egui::Key::V) && !i.modifiers.command,
                k(egui::Key::I),
                k(egui::Key::Escape),
                k(egui::Key::Enter),
                k(egui::Key::Backspace),
            ]
        });
        let [open, save, save_as, close, prev, next, fit, thermal, overlay, visible, smooth, escape, enter, backspace] = keys;
        // While drawing: Enter ends it, Backspace takes back a point, Esc cancels it (before anything else), unless a
        // window over the picture (shortcuts, About, export) has the keys.
        // (Asked to save the analysis before leaving a file, the question has the keys too.)
        let window_open = self.show_shortcuts || self.show_about || self.export_choice.is_some() || self.leave.is_some();
        // The tools' keys act on the thermal image (not under the Report tab).
        let free = !self.keyboard_busy && !window_open && !self.report_page.open && !self.compare.open && self.session.doc().is_some();
        // A tool's letter works on the Report tab too: it shows the thermal image, to use the tool on.
        // (Not while a block is moved on the page or drawn on it.)
        let letters = !self.keyboard_busy && !window_open && self.session.doc().is_some() && !self.report_pointer_busy();
        let drawing = free && self.drawing_begun();
        // (Not while a folder search looks: the shape would go to the file being left. Esc still lets it go.)
        if drawing && enter && self.tool_acts() {
            self.finish_drawing();
        }
        if drawing && backspace {
            self.drawing_undo();
        }
        // A tool's letter, alone, chooses it.
        let letter = ctx.input(|i| if i.modifiers.any() { None } else { tools::Tool::ALL.into_iter().find(|t| i.key_pressed(t.key())) });
        if letters && let Some(tool) = letter {
            self.run_ui("ui.tool", &json!({ "tool": tool.id() }));
        }
        // Esc lets go of a shape half drawn; then closes the shortcuts, About, format or profile window; then lets a
        // report block go; then stops a search; then goes back to the Select tool.
        if escape && drawing {
            self.cancel_drawing();
        } else if escape && egui::Popup::is_any_open(ctx) {
            // The popup (a list opened in a window) closes, not the window under it.
        } else if escape && self.leave.is_some() {
            // The question whether to save the analysis closes (as Cancel), nothing under it.
        } else if escape && (self.show_shortcuts || self.show_about || self.export_choice.is_some()) {
            self.show_shortcuts = false;
            self.show_about = false;
            self.export_choice = None;
        } else if escape && !self.keyboard_busy && self.profile.is_some() {
            self.profile = None;
        } else if escape && !self.keyboard_busy && self.report_page.open && self.report_tool_off() {
            // A block tool on the Report tab: back to Select.
        } else if escape && !self.keyboard_busy && self.report_page.open && self.report_page_selected() {
            self.report_deselect();
        } else if escape && !self.keyboard_busy && self.session.searching().is_some() {
            self.run("file.stopSearch", &Value::Null);
        } else if escape && free && self.tool != tools::Tool::Select {
            self.set_tool(tools::Tool::Select);
        }
        if smooth {
            self.run("view.smooth", &Value::Null);
        }
        // While the question whether to save is up, the keys that open, save or browse wait for its answer.
        let asking = self.leave.is_some();
        let (open, save, save_as, prev, next) = (open && !asking, save && !asking, save_as && !asking, prev && !asking, next && !asking);
        if open {
            self.open_dialog();
        }
        if save && self.session.doc().is_some() {
            self.run("analysis.save", &Value::Null);
        }
        // (Not while typing: a field takes Ctrl+W to delete a word. Not while a window asks.)
        if close && !self.keyboard_busy && !window_open && self.session.doc().is_some() {
            self.run("file.close", &Value::Null);
        }
        if save_as && self.session.doc().is_some() {
            self.save_analysis_as();
        }
        if prev && self.session.doc().is_some() {
            self.run("file.previous", &Value::Null);
        }
        if next && self.session.doc().is_some() {
            self.run("file.next", &Value::Null);
        }
        if fit {
            // As the ribbon's Fit: the report's page while its tab shows.
            self.run_ui("ui.fit", &Value::Null);
        }
        if thermal {
            self.set_mode(Mode::Thermal);
        }
        if overlay {
            self.set_mode(Mode::Overlay);
        }
        if visible {
            self.set_mode(Mode::Visible);
        }
    }

    fn open_dialog(&mut self) {
        // In a browser the page shows its picker; the files come back through `open_files`.
        if self.browser {
            self.open_requested = true;
        } else {
            #[cfg(not(target_arch = "wasm32"))]
            self.open_dialog_native();
        }
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn open_dialog_native(&mut self) {
        let extensions = thermogram_extensions();
        let mut dialog = rfd::FileDialog::new().add_filter("Thermograms", &extensions);
        // macOS merges all filters into one list, where a catch-all would disable the thermogram filter.
        if !cfg!(target_os = "macos") {
            dialog = dialog.add_filter("All files", &["*"]);
        }
        if let Some(dir) = self.session.doc().and_then(|d| d.path.parent()) {
            dialog = dialog.set_directory(dir);
        }
        if let Some(path) = dialog.pick_file() {
            self.open(&path);
        }
    }

    /// What an export of `what` chosen now is for.
    fn export_owner(&self, what: Export) -> ExportOwner {
        (self.report_shown(), matches!(what, Export::Difference).then(|| self.session.compared_generation()))
    }

    /// Asks in which format to save the picture or the temperatures (and, for CSV, with which separator); then
    /// [`App::save_export`] asks where.
    fn export_dialog(&mut self, what: Export) {
        if self.session.doc().is_none() {
            return;
        }
        // One format only (the uncertainty map): the desktop asks where right away, as before.
        if let [only] = export_formats(what)
            && !self.browser
        {
            self.save_export(*only);
        } else {
            self.export_choice = Some((what, self.export_owner(what)));
        }
    }

    /// Saves in the chosen format: in a browser as a download, on the desktop where the system's dialog says.
    fn save_export(&mut self, format: ExportFormat) {
        if self.browser {
            self.download(format);
        } else {
            #[cfg(not(target_arch = "wasm32"))]
            self.export_dialog_native(format);
        }
    }

    /// Saves as a browser download: the same bytes the desktop writes, under the name its dialog suggests.
    fn download(&mut self, format: ExportFormat) {
        let Some(doc) = self.session.doc() else { return };
        let stem = doc.path.file_stem().and_then(|s| s.to_str()).unwrap_or("thermogram").to_owned();
        let (name, _) = format.name(&stem);
        let bytes = match format {
            ExportFormat::Render(f) => self.session.render_bytes(f),
            ExportFormat::Temperatures(f) => self.session.temperatures_bytes(f),
            ExportFormat::Uncertainty => self.session.uncertainty_bytes(),
            ExportFormat::Humidity(sep) => self.session.surface_humidity_bytes(sep),
            ExportFormat::Frsi(sep) => self.session.frsi_bytes(sep),
            ExportFormat::Difference(sep) => self.session.difference_bytes(sep),
            ExportFormat::Measurements(f) => self.session.measurements_bytes(f),
            ExportFormat::Report(f) => self.session.report_bytes(f),
            ExportFormat::ReportPdf => self.session.report_pdf(),
        };
        match bytes {
            Ok(bytes) => {
                // Handed to the browser, which saves it (or asks first).
                self.session.status = format!("Downloading {name}");
                self.downloads.push(Download { name, bytes });
            }
            Err(e) => self.session.status = format!("error: {e}"),
        }
    }

    /// Asks where to save, suggesting a name in the chosen format. A name not ending in one of the format's
    /// extensions is refused with a message, nothing written ([`ExportFormat::check_name`]).
    #[cfg(not(target_arch = "wasm32"))]
    fn export_dialog_native(&mut self, format: ExportFormat) {
        let Some(doc) = self.session.doc() else { return };
        let stem = doc.path.file_stem().and_then(|s| s.to_str()).unwrap_or("thermogram").to_owned();
        let (name, extensions) = format.name(&stem);
        let mut d = rfd::FileDialog::new().set_file_name(name).add_filter(format.label(), extensions);
        if let Some(dir) = doc.path.parent() {
            d = d.set_directory(dir);
        }
        let Some(path) = d.save_file() else { return };
        if let Err(e) = format.check_name(&path) {
            self.session.status = format!("error: {e}");
            return;
        }
        // The engine refuses to write over the thermogram being viewed, or a saved analysis.
        self.export(&path, format);
    }

    fn status_bar(&mut self, root: &mut egui::Ui) {
        let t = theme::tokens(root.ctx());
        let muted = |text: String| egui::RichText::new(text).color(t.muted).size(12.0);
        egui::Panel::bottom("status").frame(egui::Frame::new().fill(t.bar).inner_margin(egui::Margin::symmetric(12, 4))).show(root, |ui| {
            ui.horizontal(|ui| {
                // The fixed parts first, from the right, so the status (cut off if long) never runs under them.
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.label(muted("F1: shortcuts".to_owned()));
                    if self.session.doc().is_some() {
                        ui.separator();
                        let ppp = ui.ctx().pixels_per_point();
                        if self.compare.open {
                            ui.label(muted(format!("{:.0} %", self.compare.shown_scale * ppp * 100.0)))
                                .on_hover_text("Zoom: screen pixels per pixel of the image shown");
                        } else if self.report_page.open {
                            // The page against the paper's own size (96 points an inch).
                            ui.label(muted(format!("{:.0} %", self.report_page.shown_scale / (96.0 / 25.4) * 100.0)))
                                .on_hover_text("Zoom: the page against the paper's own size");
                        } else {
                            ui.label(muted(format!("{:.0} %", self.zoom * ppp * self.detail * 100.0)))
                                .on_hover_text("Zoom: screen pixels per pixel of the image");
                        }
                        let fit = match self.session.fit_status() {
                            FitStatus::NotNeeded => None,
                            FitStatus::Running => Some("Checking alignment…".to_owned()),
                            FitStatus::Done(f) if f.is_improvement() => Some(format!("Parallax corrected ({:.2} → {:.2})", f.stored_score, f.score)),
                            FitStatus::Done(_) => Some("Alignment kept".to_owned()),
                            FitStatus::Failed(e) => Some(format!("Alignment check failed: {e}")),
                        };
                        if let Some(fit) = fit {
                            ui.separator();
                            if self.session.fit_status() == FitStatus::Running {
                                ui.spinner();
                            }
                            ui.label(muted(fit)).on_hover_text("Edge agreement between the thermal image and the photo, before → after");
                        }
                        if let Some(reading) = &self.cursor_reading {
                            ui.separator();
                            ui.label(egui::RichText::new(reading).color(t.text).size(12.0)).on_hover_text("Under the pointer");
                        }
                    }
                    ui.add_space(8.0);
                    ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                        if let Some(delta) = self.session.searching() {
                            ui.spinner();
                            let what = if delta == 0 { "Opening… (Esc: stop)" } else { "Searching the folder… (Esc: stop)" };
                            ui.label(egui::RichText::new(what).color(t.muted));
                            ui.separator();
                        }
                        let status = &self.session.status;
                        let color = if status.starts_with("error") { t.error } else { t.muted };
                        ui.add(egui::Label::new(egui::RichText::new(status).color(color)).truncate()).on_hover_text(status);
                    });
                });
            });
        });
    }

    fn canvas(&mut self, ui: &mut egui::Ui) {
        let area = ui.max_rect();
        // The inspector's resize handle reaches into the canvas: the canvas leaves it that strip, or a press there
        // would pan instead of resizing the pane.
        let grab = ui.style().interaction.resize_grab_radius_side;
        let handle = if self.inspector && self.session.doc().is_some() { grab } else { 0.0 };
        // So does the strip's, along the canvas's bottom edge.
        let below = if self.strip_shown() && self.strip_room { grab } else { 0.0 };
        let response = ui.allocate_rect(area.with_max_x(area.max.x - handle).with_max_y(area.max.y - below), Sense::click_and_drag());
        let painter = ui.painter_at(area);
        let view = *self.session.view();
        // The status bar was drawn before the canvas: a change shows on the next frame, asked for here.
        let before = self.cursor_reading.take();
        let zoom_before = self.zoom;
        self.canvas_inner(ui, &response, &painter, area, view);
        // The right-click menu, for where it was opened.
        let mut chosen = None;
        // Only for the file it was opened on: another one opened while it was open closes it.
        if let Some(place) = self.menu_at.filter(|(g, _)| *g == self.session.generation()).map(|(_, p)| p) {
            response.context_menu(|ui| chosen = values::show(ui, &self.values_menu(place)));
        }
        if let Some(c) = chosen {
            self.values_chosen(c);
        }
        if self.cursor_reading != before || self.zoom != zoom_before {
            ui.ctx().request_repaint();
        }
    }

    fn canvas_inner(&mut self, ui: &mut egui::Ui, response: &egui::Response, painter: &egui::Painter, area: Rect, view: View) {
        let unit = view.unit;
        // The Zoom tool's rectangle, let go: zoomed to below (with the picture's place known).
        let zoom_to = match (self.gesture, response.drag_stopped()) {
            (Gesture::Zoom(a), true) => response.interact_pointer_pos().map(|b| Rect::from_two_pos(a, b)),
            _ => None,
        };
        // Before any early return, so a drag that ends while no picture is shown does not stay active.
        if response.drag_stopped() {
            self.gesture = Gesture::None;
        }
        let Some(doc) = self.session.doc() else {
            painter.text(
                area.center(),
                Align2::CENTER_CENTER,
                "Open a thermogram (Ctrl+O) or drop one here",
                FontId::proportional(18.0),
                theme::tokens(ui.ctx()).muted,
            );
            return;
        };
        let (Some(tex), Some(comp)) = (self.texture.as_ref(), doc.composite()) else { return };
        let size = vec2(comp.width as f32, comp.height as f32);
        let map = comp.thermal;
        let tex_id = tex.id();
        if size.x < 1.0 || size.y < 1.0 {
            return;
        }
        let inner = area.shrink(12.0);
        let fit_zoom = (inner.width() / size.x).min(inner.height() / size.y).max(f32::MIN_POSITIVE);
        if self.fit_view {
            self.zoom = fit_zoom;
            self.pan = Vec2::ZERO;
        }
        // From the ribbon or the keys: about the middle of the window.
        if let Some(by) = self.zoom_by.take() {
            let new_zoom = match by {
                ZoomBy::Factor(f) => stepped_zoom(self.zoom, f, fit_zoom),
                // 1:1 is 1:1, even below the smallest zoom a step reaches.
                ZoomBy::Actual => 1.0 / (ui.ctx().pixels_per_point() * self.detail),
            };
            self.pan *= new_zoom / self.zoom;
            self.zoom = new_zoom;
            self.fit_view = false;
        }

        let tool = self.tool_now(ui.ctx());
        let alt = ui.input(|i| i.modifiers.alt);
        // The Zoom tool: a click zooms in about it (Alt: out); a rectangle dragged fills the window (one barely
        // dragged is a click).
        let zoom_click = (tool == tools::Tool::Zoom && response.clicked())
            .then(|| response.interact_pointer_pos())
            .flatten()
            // A press held still long enough to count as a drag: as a click.
            .or_else(|| zoom_to.filter(|r| r.width().max(r.height()) < 6.0).map(|r| r.max));
        if let Some(cursor) = zoom_click {
            let new_zoom = stepped_zoom(self.zoom, if alt { 0.5 } else { 2.0 }, fit_zoom);
            let center = area.center() + self.pan;
            self.pan = cursor + (center - cursor) * (new_zoom / self.zoom) - area.center();
            self.zoom = new_zoom;
            self.fit_view = false;
        }
        if let Some(r) = zoom_to.filter(|r| r.width().max(r.height()) >= 6.0) {
            let factor = (area.width() / r.width().max(1.0)).min(area.height() / r.height().max(1.0));
            let new_zoom = stepped_zoom(self.zoom, factor, fit_zoom);
            // The rectangle's middle, as an offset from the picture's middle in picture pixels, to the window's.
            let v = (r.center() - area.center() - self.pan) / self.zoom;
            self.pan = -v * new_zoom;
            self.zoom = new_zoom;
            self.fit_view = false;
        }

        // Zoom about the cursor.
        if let Some(cursor) = response.hover_pos() {
            let (scroll, pinch) = ui.input(|i| (i.smooth_scroll_delta.y, i.zoom_delta()));
            let factor = (scroll * 0.002).exp() * pinch;
            if (factor - 1.0).abs() > 1e-4 {
                let new_zoom = stepped_zoom(self.zoom, factor, fit_zoom);
                let applied = new_zoom / self.zoom;
                let center = area.center() + self.pan;
                self.pan = cursor + (center - cursor) * applied - area.center();
                self.zoom = new_zoom;
                self.fit_view = false;
            }
        }
        let rect = Rect::from_center_size(area.center() + self.pan, size * self.zoom);
        let zoom = self.zoom;
        // Thermal coordinates ↔ screen, through the picture's thermal map.
        let to_screen = move |x: f32, y: f32| -> Option<Pos2> {
            let (px, py) = map?.to_picture(x, y);
            Some(rect.min + vec2(px, py) * zoom)
        };
        let to_thermal = move |p: Pos2| -> Option<(f32, f32)> {
            let q = (p - rect.min) / zoom;
            map?.to_thermal(q.x, q.y)
        };
        let shown = move |x: f32, y: f32| map.is_some_and(|m| m.contains_thermal(x, y));

        // Thermal coordinates of any screen point, kept inside the shown thermal area (for dragging boxes).
        let to_thermal_free = move |p: Pos2| -> Option<(f32, f32)> {
            let m = map?;
            let q = (p - rect.min) / zoom;
            Some(((q.x - m.origin.0) / m.scale, (q.y - m.origin.1) / m.scale))
        };
        // A thermal point moved into the shown area (end excluded: just inside it, so the last pixel is the edge's).
        let into_shown = move |(x, y): (f32, f32)| -> Option<(f32, f32)> {
            let [x0, y0, x1, y1] = map?.area;
            let inside = |v: f32, lo: f32, hi: f32| v.clamp(lo, (hi - 0.01).max(lo));
            Some((inside(x, x0, x1), inside(y, y0, y1)))
        };
        let t_ref = &doc.t;
        let (width, height) = (t_ref.width(), t_ref.height());
        // The shown thermal area within the image: where a moved box may go.
        let shown_area = map.map(|m| {
            let [x0, y0, x1, y1] = m.area;
            [x0.max(0.0), y0.max(0.0), x1.min(width as f32), y1.min(height as f32)]
        });
        // Each measurement read once per frame (a box walks its pixels), for the labels, hit-testing and drawing.
        let readings = self.session.readings();
        // Each measurement's name as labelled on the image: marked when it crosses an alarm.
        let names: Vec<String> = alarm_names(&doc.measurements, &self.session.alarms());

        // Which measurement the pointer would grab, and how; the last drawn (on top) first.
        let hover = response.hover_pos();
        let grab_at = |p: Pos2| -> Option<(usize, Handle)> {
            // Offsets from the unclamped point, as dragging uses it: a label above the image doesn't jump.
            let (tx, ty) = to_thermal_free(p)?;
            doc.measurements.iter().enumerate().rev().find_map(|(i, m)| match m.shape.normalized() {
                Shape::Spot { x, y } if shown(x, y) => {
                    to_screen(x, y).filter(|s| s.distance(p) <= GRAB_RADIUS).map(|_| (i, Handle::Move { dx: x - tx, dy: y - ty }))
                }
                // A box or an ellipse, by the box around it.
                ref shape @ (Shape::Area { .. } | Shape::Ellipse { .. }) => {
                    let (x, y, w, h) = match *shape {
                        Shape::Area { x, y, w, h } => (x, y, w, h),
                        Shape::Ellipse { x1, y1, x2, y2 } => (x1, y1, x2 - x1, y2 - y1),
                        _ => return None,
                    };
                    let r = Rect::from_two_pos(to_screen(x, y)?, to_screen(x + w, y + h)?);
                    if !r.intersects(area) {
                        return None;
                    }
                    // Corners resize (the opposite corner's pixel stays), the border and the label move. Each
                    // corner with the centres of its own pixel and of the opposite one.
                    let (left, top, right, bottom) = (x + 0.5, y + 0.5, x + w - 0.5, y + h - 0.5);
                    let corners = [
                        (r.left_top(), (left, top), (right, bottom)),
                        (r.right_top(), (right, top), (left, bottom)),
                        (r.left_bottom(), (left, bottom), (right, top)),
                        (r.right_bottom(), (right, bottom), (left, top)),
                    ];
                    if let Some((_, own, anchor)) = corners.iter().find(|(c, ..)| c.distance(p) <= GRAB_RADIUS) {
                        return Some((i, Handle::Corner { anchor: *anchor, dx: own.0 - tx, dy: own.1 - ty }));
                    }
                    let on_border = if matches!(shape, Shape::Ellipse { .. }) {
                        hit::ellipse_distance(p, r) <= GRAB_RADIUS / 2.0 + 2.0
                    } else {
                        r.expand(GRAB_RADIUS / 2.0).contains(p) && !r.shrink(GRAB_RADIUS / 2.0).contains(p)
                    };
                    let on_label =
                        box_label_rect(painter, r, &label_of(&names, i, m), &box_value(readings.get(i).and_then(|r| r.0), unit), area).contains(p);
                    (on_border || on_label).then_some((i, Handle::Move { dx: x - tx, dy: y - ty }))
                }
                // A line, polyline or polygon: by a point (moves it), or along it or by a polygon's label (moves all
                // of it).
                ref shape @ (Shape::Line { .. } | Shape::Polyline { .. } | Shape::Polygon { .. }) => {
                    let path = shape.points()?;
                    let screen: Vec<Pos2> = path.iter().map(|&(x, y)| to_screen(x, y)).collect::<Option<_>>()?;
                    let nearest = screen.iter().enumerate().min_by(|(_, a), (_, b)| a.distance(p).total_cmp(&b.distance(p)));
                    if let Some((k, _)) = nearest.filter(|(_, s)| s.distance(p) <= GRAB_RADIUS * 0.8) {
                        let (x, y) = path.get(k).copied()?;
                        return Some((i, Handle::Vertex { k, dx: x - tx, dy: y - ty }));
                    }
                    // Along a side as drawn (a polygon's: not the lines out to a hole and back, which aren't drawn).
                    let near_side = |a: Pos2, b: Pos2| hit::segment_distance(p, a, b) <= GRAB_RADIUS / 2.0 + 2.0;
                    let near = if matches!(shape, Shape::Polygon { .. }) {
                        measure::drawn_sides(&path).iter().any(|run| {
                            run.windows(2).any(|w| matches!(w, [a, b] if screen.get(*a).zip(screen.get(*b)).is_some_and(|(a, b)| near_side(*a, *b))))
                        })
                    } else {
                        screen.windows(2).any(|w| matches!(w, [a, b] if near_side(*a, *b)))
                    };
                    // Only where the label is drawn: a polygon off the canvas has none to grab.
                    let on_label = matches!(shape, Shape::Polygon { .. })
                        && Rect::from_points(&screen).intersects(area)
                        && box_label_rect(
                            painter,
                            Rect::from_points(&screen),
                            &label_of(&names, i, m),
                            &box_value(readings.get(i).and_then(|r| r.0), unit),
                            area,
                        )
                        .contains(p);
                    let near = near || on_label;
                    let (x, y) = path.first().copied()?;
                    near.then_some((i, Handle::Move { dx: x - tx, dy: y - ty }))
                }
                _ => None,
            })
        };
        // While the magic wand is on, clicks add regions (as clicks add points while drawing): handled alike.
        let wand = tool == tools::Tool::Wand && self.wand_active();
        // While a folder search looks for another file, a measurement tool waits (as the wand does): a click would add
        // to the file being left.
        let waiting = tool.measures() && !self.tool_acts();
        let path = tool.path().is_some() && self.drawing.is_some() && !waiting;
        let drawing = path || wand;
        let select_tool = tool == tools::Tool::Select;

        // Gestures: under Select, Shift+drag draws a box and a drag that starts on a measurement edits it; the Box
        // and Ellipse tools draw theirs; the Zoom tool drags a rectangle; any other drag pans.
        let mut edited: Option<(usize, Shape)> = None;
        let mut new_box: Option<(f32, f32)> = None;
        // Ctrl+Shift+drag (Cmd on a Mac), or the Ellipse tool, draws an ellipse instead of a box.
        let mut new_ellipse = false;
        if response.drag_started() {
            let origin = ui.input(|i| i.pointer.press_origin()).or(hover);
            let shift = ui.input(|i| i.modifiers.shift);
            let shaped = matches!(tool, tools::Tool::Box | tools::Tool::Ellipse) && !waiting;
            new_ellipse = tool == tools::Tool::Ellipse || (select_tool && shift && ui.input(|i| i.modifiers.command));
            let grab = origin.filter(|_| select_tool).and_then(grab_at);
            self.gesture = match (grab, origin.filter(|_| (shift && select_tool) || shaped).and_then(to_thermal)) {
                (_, Some(p)) => {
                    new_box = Some(p);
                    Gesture::None
                }
                (Some((i, handle)), None) => Gesture::Edit(i, handle),
                (None, None) if tool == tools::Tool::Zoom => origin.map_or(Gesture::None, Gesture::Zoom),
                (None, None) => Gesture::Pan,
            };
        }
        // A box or ellipse a measurement tool is drawing stops following the pointer while a folder search looks (as
        // the tool waits to begin one): a change would go to the file being left.
        // (The tool chosen, not the Hand that Space held gives for a moment: a drag begun under Box stays its own.)
        if !self.tool_acts() && matches!(self.gesture, Gesture::Edit(..)) {
            self.gesture = Gesture::Stale;
        }
        if response.dragged() {
            match self.gesture {
                Gesture::Pan => {
                    self.pan += response.drag_delta();
                    self.fit_view = false;
                }
                Gesture::Edit(i, handle) => {
                    let pointer = response.interact_pointer_pos();
                    edited = doc.measurements.get(i).and_then(|m| match (m.shape.clone(), handle) {
                        // A spot stays on the shown thermal image.
                        // The grab offset is added before clamping, so every edge pixel can be reached.
                        (Shape::Spot { .. }, Handle::Move { dx, dy }) => {
                            pointer.and_then(to_thermal_free).and_then(|(x, y)| into_shown((x + dx, y + dy))).map(|(x, y)| (i, Shape::Spot { x, y }))
                        }
                        (shape @ Shape::Area { .. }, Handle::Move { dx, dy }) => {
                            // Kept on the shown area, as spots and corners are.
                            pointer.and_then(to_thermal_free).zip(shown_area).map(|((x, y), within)| (i, shape.moved_to(x + dx, y + dy, within)))
                        }
                        (Shape::Area { .. }, Handle::Corner { anchor, dx, dy }) => pointer
                            .and_then(to_thermal_free)
                            .and_then(|(x, y)| into_shown((x + dx, y + dy)))
                            .and_then(|p| measure::box_between(anchor, p, width, height))
                            .map(|b| (i, b)),
                        (Shape::Ellipse { .. }, Handle::Corner { anchor, dx, dy }) => pointer
                            .and_then(to_thermal_free)
                            .and_then(|(x, y)| into_shown((x + dx, y + dy)))
                            .and_then(|p| measure::ellipse_between(anchor, p, width, height))
                            .map(|e| (i, e)),
                        (
                            shape @ (Shape::Ellipse { .. } | Shape::Line { .. } | Shape::Polyline { .. } | Shape::Polygon { .. }),
                            Handle::Move { dx, dy },
                        ) => {
                            pointer.and_then(to_thermal_free).zip(shown_area).map(|((x, y), within)| (i, shape.moved_within(x + dx, y + dy, within)))
                        }
                        (shape @ (Shape::Line { .. } | Shape::Polyline { .. } | Shape::Polygon { .. }), Handle::Vertex { k, dx, dy }) => {
                            let p = pointer.and_then(to_thermal_free).and_then(|(x, y)| into_shown((x + dx, y + dy)))?;
                            let mut points = shape.points()?;
                            let was = *points.get(k)?;
                            if matches!(shape, Shape::Polygon { .. }) {
                                // Every corner at that place moves with it: a traced region passes some corners more
                                // than once (out to a hole and back), and those passes stay together.
                                let same = |q: &(f32, f32)| q.0.to_bits() == was.0.to_bits() && q.1.to_bits() == was.1.to_bits();
                                points.iter_mut().filter(|q| same(q)).for_each(|q| *q = p);
                            } else {
                                *points.get_mut(k)? = p;
                            }
                            shape.with_points(points).map(|s| (i, s))
                        }
                        _ => None,
                    });
                }
                Gesture::None | Gesture::Stale | Gesture::Zoom(_) => {}
            }
        }
        // A click selects the measurement under it, or none.
        let mut select: Option<Option<usize>> = None;
        // While drawing, a click adds a point (on the thermal image), a double-click ends a polyline.
        let mut draw_click: Option<((f32, f32), bool, bool)> = None;
        let mut draw_done = false;
        let mut wand_at: Option<(f32, f32)> = None;
        // The second click of a double-click whose first ended a drawing (a line's end, a polygon's first corner).
        let now = ui.input(|i| i.time);
        let ended_by_it = self
            .drawing_ended_at
            .is_some_and(|(t, at)| now - t < 0.5 && response.interact_pointer_pos().is_some_and(|p| p.distance(at) <= profile::SAME_POINT));
        // The Spot tool: a click places one (a double-click's second click no other).
        let mut spot_at: Option<(f32, f32)> = None;
        if tool == tools::Tool::Spot && !waiting && response.clicked() && !response.double_clicked() {
            spot_at = response.interact_pointer_pos().and_then(to_thermal).filter(|&(x, y)| shown(x, y));
        }
        if wand {
            // A double-click's second click adds nothing more (its first added the region).
            if response.clicked() && !response.double_clicked() {
                wand_at = response.interact_pointer_pos().and_then(to_thermal).filter(|&(x, y)| shown(x, y));
            }
        } else if drawing {
            // (Not the second click of a double-click that ended the last shape, there at once: the tool stays, but
            // that click begins no other.)
            if response.clicked()
                && !ended_by_it
                && let Some(pos) = response.interact_pointer_pos()
                && let Some(p) = to_thermal(pos)
            {
                let last = self.drawing.as_ref().and_then(|d| d.points.last().copied()).and_then(|(x, y)| to_screen(x, y));
                let first = self.drawing.as_ref().and_then(|d| d.points.first().copied()).and_then(|(x, y)| to_screen(x, y));
                draw_click =
                    Some((p, last.is_some_and(|l| l.distance(pos) <= profile::SAME_POINT), first.is_some_and(|f| f.distance(pos) <= GRAB_RADIUS)));
            }
            draw_done = response.double_clicked();
        }
        // Measurements where they are grabbed, or a line a little further from it.
        let outline_at = |p: Pos2| -> Option<usize> {
            doc.measurements.iter().enumerate().rev().find_map(|(i, m)| {
                let near = match m.shape {
                    Shape::Line { x1, y1, x2, y2 } => hit::segment_distance(p, to_screen(x1, y1)?, to_screen(x2, y2)?) <= GRAB_RADIUS,
                    _ => false,
                };
                near.then_some(i)
            })
        };
        let measurement_at = |p: Pos2| grab_at(p).map(|(i, _)| i).or_else(|| outline_at(p));
        if select_tool && response.clicked() {
            select = Some(response.interact_pointer_pos().and_then(measurement_at));
        }
        // A right-click opens the menu for what is under it (and selects the measurement there).
        let mut menu_at = None;
        if response.secondary_clicked()
            && let Some(p) = response.interact_pointer_pos()
        {
            let measurement = measurement_at(p);
            // As a click does (not while drawing a line, where clicks add points).
            if measurement.is_some() && !drawing {
                select = Some(measurement);
            }
            menu_at = Some(values::Place::Image { measurement, pixel: to_thermal(p).filter(|&(x, y)| shown(x, y)) });
        }
        if let Gesture::Edit(i, _) = self.gesture
            && response.drag_started()
        {
            select = Some(Some(i));
        }
        let mut added: Option<(f32, f32)> = None;
        if response.clicked() || response.double_clicked() {
            self.drawing_ended_at = None;
        }
        if select_tool
            && !ended_by_it
            && response.double_clicked()
            && let Some(p) = response.interact_pointer_pos().and_then(to_thermal)
        {
            added = Some(p);
        }
        // What the pointer is on: highlighted, with a matching cursor.
        let active = match self.gesture {
            Gesture::Edit(i, handle) => Some((i, handle)),
            _ => hover.filter(|_| self.gesture == Gesture::None && select_tool).and_then(grab_at),
        };
        // The profile shown: where along it the pointer is, when near it (marked on the plot).
        let profiled = self.profiled();
        let image_mark = profiled.and_then(|i| doc.measurements.get(i)).and_then(|m| m.shape.path()).and_then(|path| {
            let p = hover?;
            let mut along = 0.0;
            let mut best: Option<(f32, f32)> = None;
            for w in path.windows(2) {
                let [(xa, ya), (xb, yb)] = w else { continue };
                let (a, b) = (to_screen(*xa, *ya)?, to_screen(*xb, *yb)?);
                let ab = b - a;
                let f = ((p - a).dot(ab) / ab.length_sq().max(f32::EPSILON)).clamp(0.0, 1.0);
                let d = (a + ab * f).distance(p);
                let len = (xb - xa).hypot(yb - ya);
                if best.is_none_or(|(bd, _)| d < bd) {
                    best = Some((d, along + len * f));
                }
                along += len;
            }
            best.filter(|(d, _)| *d <= GRAB_RADIUS).map(|(_, at)| at)
        });

        painter.image(tex_id, rect, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), Color32::WHITE);

        // A panorama's seams, where its frames meet: only those in view.
        if self.seams
            && let Some(lines) = seam_lines(&mut self.seam_lines, &doc.t, self.session.generation(), seam_step(zoom))
            && let (Some(a), Some(b)) = (to_thermal_free(area.min), to_thermal_free(area.max))
        {
            let (x0, x1, y0, y1) = (a.0.min(b.0) - 1.0, a.0.max(b.0) + 1.0, a.1.min(b.1) - 1.0, a.1.max(b.1) + 1.0);
            #[allow(clippy::cast_precision_loss)] // pixel positions
            let seen: Vec<[Pos2; 2]> = lines
                .iter()
                .map(|[(ax, ay), (bx, by)]| [(*ax as f32, *ay as f32), (*bx as f32, *by as f32)])
                .filter(|[(ax, ay), (bx, by)]| ax.max(*bx) >= x0 && ax.min(*bx) <= x1 && ay.max(*by) >= y0 && ay.min(*by) <= y1)
                .filter_map(|[(ax, ay), (bx, by)]| Some([to_screen(ax, ay)?, to_screen(bx, by)?]))
                .collect();
            for (width, colour) in [(3.0, Color32::from_black_alpha(150)), (1.2, Color32::from_white_alpha(230))] {
                for s in &seen {
                    painter.line_segment(*s, Stroke::new(width, colour));
                }
            }
        }

        // The emissivity mask's regions, under the measurements: dashed, with their emissivity.
        for m in &doc.mask {
            draw_mask_region(painter, m, &to_screen, area);
        }
        // Measurements.
        for (i, m) in doc.measurements.iter().enumerate() {
            let reading = readings.get(i).and_then(|r| r.0);
            let lit = active.is_some_and(|(a, _)| a == i) || self.selected == Some(i);
            draw_measurement(painter, m, &label_of(&names, i, m), reading, unit, &to_screen, &shown, area, lit);
        }
        // Where the plot's pointer is, on the profile.
        if let Some(i) = profiled
            && let Some(d) = self.profile_mark
            && let Some(s) = self.session.profile(i).ok().as_deref().and_then(|s| profile::sample_at(s, d).copied())
            && let Some(c) = to_screen(s.x, s.y)
        {
            painter.circle(c, 5.0, MARK, Stroke::new(2.0, Color32::BLACK));
            tag(painter, c + vec2(9.0, -9.0), &unit.format(s.celsius), ON_IMAGE_TEXT, area);
        }
        // The line or polyline being drawn, and its next segment to the pointer.
        if let Some(d) = &self.drawing {
            let mut pts: Vec<Pos2> = d.points.iter().filter_map(|&(x, y)| to_screen(x, y)).collect();
            if let Some(p) = hover.and_then(to_thermal_free).and_then(into_shown).and_then(|(x, y)| to_screen(x, y)) {
                pts.push(p);
            }
            let polygon = d.kind == profile::PathKind::Polygon;
            if pts.len() >= 2 {
                painter.add(egui::Shape::line(pts.clone(), Stroke::new(3.5, Color32::from_black_alpha(140))));
                painter.add(egui::Shape::line(pts.clone(), Stroke::new(1.5, MARK)));
            }
            // A polygon's closing edge, faint: where it closes.
            if polygon
                && pts.len() >= 3
                && let (Some(a), Some(b)) = (pts.last(), pts.first())
            {
                painter.line_segment([*a, *b], Stroke::new(1.0, MARK.gamma_multiply(0.5)));
            }
            for p in pts.iter().take(d.points.len()) {
                painter.rect_filled(Rect::from_center_size(*p, vec2(6.0, 6.0)), 1.0, MARK);
            }
            // The first corner, ringed when a click there closes the polygon.
            if polygon
                && d.points.len() >= 3
                && let (Some(f), Some(h)) = (pts.first(), hover)
                && f.distance(h) <= GRAB_RADIUS
            {
                painter.circle_stroke(*f, 7.0, Stroke::new(2.0, MARK));
            }
        }
        if view.mark_extremes
            && let Some((cold, hot)) = self.session.picture_extremes()
        {
            for ((x, y), color) in [(cold, COLD), (hot, HOT)] {
                let (fx, fy) = (x as f32 + 0.5, y as f32 + 0.5);
                if shown(fx, fy)
                    && let Some(s) = to_screen(fx, fy)
                {
                    painter.circle(s, 5.0, Color32::TRANSPARENT, Stroke::new(2.0, color));
                    tag(painter, s + vec2(9.0, -9.0), &unit.format(self.session.temperature_at(x, y)), color, area);
                }
            }
        }

        // Cursor readout.
        if let Some(pos) = hover {
            if let Some((i, handle)) = active {
                let icon = match (handle, doc.measurements.get(i).map(|m| m.shape.normalized())) {
                    // The pointer is at the corner opposite the anchor: its direction picks the diagonal.
                    (Handle::Corner { anchor, .. }, Some(Shape::Area { x, y, .. } | Shape::Ellipse { x1: x, y1: y, .. })) => {
                        let left = anchor.0 > x + 0.5;
                        let top = anchor.1 > y + 0.5;
                        if left == top { egui::CursorIcon::ResizeNwSe } else { egui::CursorIcon::ResizeNeSw }
                    }
                    _ => egui::CursorIcon::Move,
                };
                ui.ctx().set_cursor_icon(icon);
            } else if let Some((x, y)) = to_thermal(pos) {
                #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)] // inside the thermal area
                let (px, py) = (x as usize, y as usize);
                // What is shown there: read with a measurement's local parameters inside it.
                let c = self.session.temperature_at(px, py);
                let temperature = unit.format(c);
                // With uncertainties: the temperature ± its uncertainty; on the uncertainty map, that first.
                let budget = c.and_then(|_| self.session.uncertainty_at(px, py));
                let label = match (budget, doc.propagation.is_some() && c.is_some()) {
                    (Some(b), _) if view.uncertainty_map => format!("{} ({temperature})", plus_minus(b.combined_k, unit)),
                    (Some(b), _) => format!("{temperature} {}", plus_minus(b.combined_k, unit)),
                    // A moved input leaves this pixel without a temperature both ways.
                    (None, true) => format!("{temperature} ± unknown"),
                    (None, false) => temperature,
                };
                tag(painter, pos + vec2(16.0, -12.0), &label, ON_IMAGE_TEXT, area);
                // Where local parameters read this pixel, whose.
                let local = match (self.session.local_parameters_at(px, py), self.session.mask_at(px, py)) {
                    (Some(n), _) => format!(" · local parameters of {n}"),
                    (None, Some(n)) => format!(" · mask {n}"),
                    (None, None) => self.session.emissivity_image_at(px, py).map(|e| format!(" · emissivity image {e:.3}")).unwrap_or_default(),
                };
                // The inside air's humidity at this surface, with a climate given.
                let humidity = self.session.surface_humidity_at(px, py).map(|h| format!(" · surface RH {h:.0} %")).unwrap_or_default();
                let humidity = match self.session.frsi_at(px, py) {
                    Some(f) => format!("{humidity} · fRsi {f:.2}"),
                    None => humidity,
                };
                // In a panorama, the frame that measured it.
                let frame = doc.t.panorama_frame_at(px, py).map(|n| format!(" · frame {n}")).unwrap_or_default();
                self.cursor_reading = Some(format!("{label} at {px}, {py}{local}{humidity}{frame}"));
                ui.ctx().set_cursor_icon(egui::CursorIcon::Crosshair);
            }
            // The tool's cursor: the system's hand to pan; a measurement tool's or the Zoom's drawn by planck, dark over
            // a light colour of the picture and light over a dark one.
            if tool == tools::Tool::Hand {
                let held = matches!(self.gesture, Gesture::Pan) && response.dragged();
                ui.ctx().set_cursor_icon(if held { egui::CursorIcon::Grabbing } else { egui::CursorIcon::Grab });
            } else if let Some(mut c) = tool.cursor(alt).filter(|_| tool != tools::Tool::Wand || wand) {
                if c == cursors::Cursor::Polygon
                    && let Some(d) = self.drawing.as_ref().filter(|d| d.points.len() >= 3)
                    && d.points.first().and_then(|&(x, y)| to_screen(x, y)).is_some_and(|f| f.distance(pos) <= GRAB_RADIUS)
                {
                    c = cursors::Cursor::PolygonClose;
                }
                ui.ctx().set_cursor_icon(egui::CursorIcon::None);
                let q = (pos - rect.min) / zoom;
                #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)] // checked to lie on the picture
                let under = (q.x >= 0.0 && q.y >= 0.0 && (q.x as usize) < comp.width && (q.y as usize) < comp.height)
                    .then(|| {
                        let k = 4 * ((q.y as usize) * comp.width + q.x as usize);
                        comp.rgba
                            .get(k..k + 4)
                            .and_then(|p| <[u8; 4]>::try_from(p).ok())
                            .map(|[r, g, b, a]| Color32::from_rgba_unmultiplied(r, g, b, a))
                    })
                    .flatten()
                    // Transparent, or off the picture: the canvas shows there.
                    .filter(|c| c.a() > 127)
                    .unwrap_or(theme::tokens(ui.ctx()).canvas);
                let layer = egui::LayerId::new(egui::Order::Foreground, egui::Id::unique("tool cursor"));
                cursors::paint(&ui.ctx().layer_painter(layer), pos, c, cursors::is_light(under));
            }
        }
        // The Zoom tool's rectangle, while dragged.
        if let (Gesture::Zoom(a), Some(b)) = (self.gesture, hover) {
            let r = Rect::from_two_pos(a, b);
            painter.rect_stroke(r, 0.0, Stroke::new(3.0, Color32::from_black_alpha(140)), egui::StrokeKind::Middle);
            painter.rect_stroke(r, 0.0, Stroke::new(1.0, Color32::WHITE), egui::StrokeKind::Middle);
        }
        // A box or ellipse being drawn, or resized by a corner: its size in thermal pixels, beside the pointer.
        if let (Gesture::Edit(i, Handle::Corner { .. }), Some(at)) = (self.gesture, hover)
            && let Some(m) = self.session.doc().and_then(|d| d.measurements.get(i))
        {
            let size = match m.shape {
                Shape::Area { w, h, .. } => Some((w, h)),
                Shape::Ellipse { x1, y1, x2, y2 } => Some((x2 - x1, y2 - y1)),
                _ => None,
            };
            if let Some((w, h)) = size {
                let t = theme::tokens(ui.ctx());
                let text = format!("{} × {} px", fmt_px(w), fmt_px(h));
                let galley = painter.layout_no_wrap(text, egui::FontId::proportional(12.0), t.text);
                let r = Rect::from_min_size(at + vec2(18.0, 22.0), galley.size() + vec2(10.0, 4.0));
                painter.rect_filled(r, 4.0, t.panel);
                painter.rect_stroke(r, 4.0, Stroke::new(1.0, t.border), egui::StrokeKind::Inside);
                painter.galley(r.min + vec2(5.0, 2.0), galley, t.text);
            }
        }

        // Apply edits after drawing (the document was borrowed). A drag moves the shape directly; adding runs the
        // command.
        if let Some((i, shape)) = edited {
            // Refused (an ellipse or polygon that would hold no pixel's centre there): it stays, and says why.
            if let Err(e) = self.session.drag_shape(i, shape) {
                self.session.status = format!("error: {e}");
            }
        }
        if let Some(place) = menu_at {
            self.menu_at = Some((self.session.generation(), place));
        }
        if let Some(sel) = select {
            self.selected = sel;
            // A line's or polyline's profile shows when it is picked.
            if let Some(i) = sel {
                self.open_profile(i);
            }
        }
        self.image_mark = image_mark;
        if let Some((p, same, first)) = draw_click
            && self.drawing_click(p, same, first)
        {
            self.drawing_ended_at = response.interact_pointer_pos().map(|at| (now, at));
        }
        if let Some((x, y)) = spot_at {
            self.run("measure.add", &json!({ "items": [{ "shape": [x, y] }] }));
        }
        if let Some((x, y)) = wand_at {
            // As shown in the field (f32 carries float noise into JSON).
            let tolerance = (f64::from(self.wand_tolerance) * 1000.0).round() / 1000.0;
            self.run("measure.wand", &json!({ "x": x, "y": y, "tolerance": tolerance }));
        }
        // (Not a double-click whose first click ended the shape, closing a polygon on its first corner: nothing is
        // left to end.)
        if draw_done && self.drawing_begun() && self.drawing.as_ref().is_some_and(|d| d.kind != profile::PathKind::Line) {
            self.finish_drawing();
        }
        if let Some((x, y)) = added {
            self.run("measure.add", &json!({ "items": [{ "shape": [x, y] }] }));
        }
        if let Some(p) = new_box
            && let Some(Shape::Area { x, y, w, h }) = self.session.doc().and_then(|d| measure::box_between(p, p, d.t.width(), d.t.height()))
            && self.run(
                "measure.add",
                &json!({ "items": [{ "shape": if new_ellipse { json!({ "ellipse": [x, y, x + w, y + h] }) } else { json!([x, y, w, h]) } }] }),
            )
        {
            // The pointer drags the far corner; the pixel where the drag began stays.
            let anchor = (p.0.floor() + 0.5, p.1.floor() + 0.5);
            let last = self.session.doc().map_or(0, |d| d.measurements.len().saturating_sub(1));
            self.gesture = Gesture::Edit(last, Handle::Corner { anchor, dx: 0.0, dy: 0.0 });
        }
    }

    fn handle_screenshot(&mut self, ctx: &egui::Context) {
        let Some((path, frames)) = self.screenshot.as_mut() else { return };
        // Wait for a running alignment so the picture is final.
        let busy = self.session.fit_status() == FitStatus::Running;
        if !busy {
            *frames = frames.saturating_add(1);
        }
        if *frames == 4 {
            let path = path.clone();
            let done = Arc::clone(&self.shot_done);
            ctx.request_screenshot(move |image| {
                if let Err(e) = write_screenshot(&path, &image) {
                    eprintln!("error: screenshot: {e}");
                }
                done.store(true, Ordering::SeqCst);
            });
        }
        if self.shot_done.load(Ordering::SeqCst) {
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        }
        ctx.request_repaint();
    }
}

/// A zoom step by `factor` from `zoom` within the bounds relative to fitting (`fit`). A step never goes the other
/// way: from beyond a bound (1:1 can be), zooming further out (or in) stays where it is.
fn stepped_zoom(zoom: f32, factor: f32, fit: f32) -> f32 {
    let (lo, hi) = (fit * MIN_ZOOM_OF_FIT, MAX_ZOOM.max(fit));
    let next = zoom * factor;
    if factor < 1.0 {
        if zoom <= lo { zoom } else { next.max(lo) }
    } else if zoom >= hi {
        zoom
    } else {
        next.min(hi)
    }
}

/// Whether `edit.paste`'s `params` paste a colour scale (or a range), not parameters or measurements.
fn pasted_scale(params: &Value) -> bool {
    params.get("text").and_then(Value::as_str).and_then(planck_engine::clip::paste_kind) == Some("range")
}

/// The parameters that differ between two sets, as `params.set` takes them.
fn params_change(old: &Radiometry, new: &Radiometry) -> Value {
    let mut p = serde_json::Map::new();
    let mut put = |key: &str, a: f64, b: f64| {
        if a != b {
            p.insert(key.to_owned(), json!(b));
        }
    };
    put("emissivity", old.emissivity, new.emissivity);
    put("distance", old.distance_m, new.distance_m);
    put("reflected", old.reflected_c, new.reflected_c);
    put("air", old.atmosphere_c, new.atmosphere_c);
    put("humidity", old.humidity * 100.0, new.humidity * 100.0);
    put("window", old.window_transmission, new.window_transmission);
    Value::Object(p)
}

impl eframe::App for App {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        // Last-resort guard: a panic while drawing becomes an error message and the window stays open.
        if catch_unwind(AssertUnwindSafe(|| self.frame(ui))).is_err() {
            self.session.status = "error: internal error while drawing; please report it with the file that caused it".to_owned();
        }
        let ctx = ui.ctx().clone();
        if let Some(text) = self.copy_out.take() {
            ctx.copy_text(text);
        }
        self.handle_screenshot(&ctx);
    }
}

/// The measurements' names as labelled on the image: with ▲ before one that crosses an alarm above, ▼ below, ? one
/// undecided.
fn alarm_names(
    measurements: &[Measurement],
    alarms: &[(planck_thermogram::threshold::Threshold, Vec<Option<planck_thermogram::threshold::Verdict>>)],
) -> Vec<String> {
    use planck_thermogram::threshold::{Verdict, When};
    measurements
        .iter()
        .enumerate()
        .map(|(i, m)| {
            let says = |v: Verdict, w: Option<When>| {
                alarms.iter().any(|(t, verdicts)| verdicts.get(i).copied().flatten() == Some(v) && w.is_none_or(|w| t.when == w))
            };
            let mut mark = String::new();
            if says(Verdict::Crossed, Some(When::Above)) {
                mark.push('▲');
            }
            if says(Verdict::Crossed, Some(When::Below)) {
                mark.push('▼');
            }
            if mark.is_empty() && says(Verdict::Undecided, None) {
                mark.push('?');
            }
            if mark.is_empty() { m.display_label() } else { format!("{mark} {}", m.display_label()) }
        })
        .collect()
}

/// Measurement `i`'s label on the image.
fn label_of(names: &[String], i: usize, m: &Measurement) -> String {
    names.get(i).cloned().unwrap_or_else(|| m.display_label())
}

/// A region of the emissivity mask: its outline dashed, and its name and emissivity beside it.
fn draw_mask_region(painter: &egui::Painter, m: &Measurement, to_screen: &impl Fn(f32, f32) -> Option<Pos2>, clip: Rect) {
    let outline: Vec<(f32, f32)> = match m.shape.normalized() {
        Shape::Area { x, y, w, h } => vec![(x, y), (x + w, y), (x + w, y + h), (x, y + h)],
        Shape::Ellipse { x1, y1, x2, y2 } => {
            let (cx, cy, rx, ry) = ((x1 + x2) / 2.0, (y1 + y2) / 2.0, (x2 - x1) / 2.0, (y2 - y1) / 2.0);
            (0..48)
                .map(|k| {
                    #[allow(clippy::cast_precision_loss)] // k < 48
                    let a = k as f32 / 48.0 * std::f32::consts::TAU;
                    (cx + rx * a.cos(), cy + ry * a.sin())
                })
                .collect()
        }
        Shape::Polygon { ref points } => points.clone(),
        _ => return,
    };
    let pts: Vec<Pos2> = outline.iter().filter_map(|&(x, y)| to_screen(x, y)).collect();
    if pts.len() < 3 || pts.len() != outline.len() {
        return;
    }
    let r = Rect::from_points(&pts);
    if !r.intersects(clip) {
        return;
    }
    // The sides as drawn: a traced region's lines out to its holes and back are left out.
    let runs: Vec<Vec<usize>> = match &m.shape {
        Shape::Polygon { points } => measure::drawn_sides(points),
        _ => vec![(0..=pts.len()).map(|k| k % pts.len()).collect()],
    };
    for stroke in [Stroke::new(3.0, Color32::from_black_alpha(140)), Stroke::new(1.5, MASK_OUTLINE)] {
        for run in &runs {
            let line: Vec<Pos2> = run.iter().filter_map(|&k| pts.get(k).copied()).collect();
            painter.extend(egui::Shape::dashed_line(&line, stroke, 6.0, 4.0));
        }
    }
    let e = m.parameters.and_then(|p| p.emissivity).map(|e| format!("  ε {e:.2}")).unwrap_or_default();
    tag(painter, r.left_bottom() + vec2(0.0, 2.0), &format!("{}{e}", m.label), ON_IMAGE_TEXT, clip);
}

#[allow(clippy::too_many_arguments)] // the view's mapping and clip, passed through from the canvas
fn draw_measurement(
    painter: &egui::Painter,
    m: &Measurement,
    name: &str,
    reading: Option<measure::Reading>,
    unit: Unit,
    to_screen: &impl Fn(f32, f32) -> Option<Pos2>,
    shown: &impl Fn(f32, f32) -> bool,
    clip: Rect,
    highlight: bool,
) {
    let white = Stroke::new(1.5, if highlight { MARK } else { Color32::WHITE });
    let shadow = Stroke::new(3.5, Color32::from_black_alpha(140));
    let name = name.to_owned();
    match m.shape {
        Shape::Polyline { ref points } => {
            let pts: Vec<Pos2> = points.iter().filter_map(|&(x, y)| to_screen(x, y)).collect();
            painter.add(egui::Shape::line(pts.clone(), shadow));
            painter.add(egui::Shape::line(pts.clone(), white));
            if highlight {
                for c in &pts {
                    painter.rect_filled(Rect::from_center_size(*c, vec2(6.0, 6.0)), 1.0, MARK);
                }
            }
            if let Some(b) = pts.last() {
                tag(painter, *b + vec2(6.0, 0.0), &format!("{name}  max {}", unit.format(reading.map(|r| r.max))), ON_IMAGE_TEXT, clip);
            }
        }
        Shape::Polygon { ref points } => {
            let pts: Vec<Pos2> = points.iter().filter_map(|&(x, y)| to_screen(x, y)).collect();
            if pts.len() < 3 {
                return;
            }
            // The sides as drawn: a traced region's lines out to its holes and back are left out.
            let runs = measure::drawn_sides(points);
            for s in [shadow, white] {
                for run in &runs {
                    let line: Vec<Pos2> = run.iter().filter_map(|&k| pts.get(k).copied()).collect();
                    if line.len() == pts.len() + 1 {
                        painter.add(egui::Shape::closed_line(pts.clone(), s));
                    } else {
                        painter.add(egui::Shape::line(line, s));
                    }
                }
            }
            if highlight {
                for c in &pts {
                    painter.rect_filled(Rect::from_center_size(*c, vec2(6.0, 6.0)), 1.0, MARK);
                }
            }
            let r = Rect::from_points(&pts);
            if !r.intersects(clip) {
                return;
            }
            let value = box_value(reading, unit);
            let bg = box_label_rect(painter, r, &name, &value, clip);
            two_line_label(painter, bg.min, &name, &value);
        }
        Shape::Spot { x, y } => {
            if !shown(x, y) {
                return;
            }
            let Some(c) = to_screen(x, y) else { return };
            for s in [shadow, white] {
                painter.circle_stroke(c, 5.0, s);
                for (a, b) in [
                    (vec2(-12.0, 0.0), vec2(-6.0, 0.0)),
                    (vec2(6.0, 0.0), vec2(12.0, 0.0)),
                    (vec2(0.0, -12.0), vec2(0.0, -6.0)),
                    (vec2(0.0, 6.0), vec2(0.0, 12.0)),
                ] {
                    painter.line_segment([c + a, c + b], s);
                }
            }
            spot_label(painter, c, &name, &unit.format(reading.map(|r| r.mean)), clip);
        }
        Shape::Area { x, y, w, h } => {
            let (Some(a), Some(b)) = (to_screen(x, y), to_screen(x + w, y + h)) else { return };
            let r = Rect::from_two_pos(a, b);
            if !r.intersects(clip) {
                return;
            }
            painter.rect_stroke(r, 0.0, shadow, egui::StrokeKind::Middle);
            painter.rect_stroke(r, 0.0, white, egui::StrokeKind::Middle);
            if highlight {
                for c in [r.left_top(), r.right_top(), r.left_bottom(), r.right_bottom()] {
                    painter.rect_filled(Rect::from_center_size(c, vec2(6.0, 6.0)), 1.0, MARK);
                }
            }
            let value = box_value(reading, unit);
            let bg = box_label_rect(painter, r, &name, &value, clip);
            two_line_label(painter, bg.min, &name, &value);
        }
        Shape::Ellipse { x1, y1, x2, y2 } => {
            let (Some(a), Some(b)) = (to_screen(x1, y1), to_screen(x2, y2)) else { return };
            let r = Rect::from_two_pos(a, b);
            let pts: Vec<Pos2> = (0..=48)
                .map(|i| {
                    let ang = i as f32 / 48.0 * std::f32::consts::TAU;
                    r.center() + vec2(ang.cos() * r.width() / 2.0, ang.sin() * r.height() / 2.0)
                })
                .collect();
            if !r.intersects(clip) {
                return;
            }
            painter.add(egui::Shape::line(pts.clone(), shadow));
            painter.add(egui::Shape::line(pts, white));
            if highlight {
                for c in [r.left_top(), r.right_top(), r.left_bottom(), r.right_bottom()] {
                    painter.rect_filled(Rect::from_center_size(c, vec2(6.0, 6.0)), 1.0, MARK);
                }
            }
            let value = box_value(reading, unit);
            let bg = box_label_rect(painter, r, &name, &value, clip);
            two_line_label(painter, bg.min, &name, &value);
        }
        Shape::Line { x1, y1, x2, y2 } => {
            let (Some(a), Some(b)) = (to_screen(x1, y1), to_screen(x2, y2)) else { return };
            painter.line_segment([a, b], shadow);
            painter.line_segment([a, b], white);
            if highlight {
                for c in [a, b] {
                    painter.rect_filled(Rect::from_center_size(c, vec2(6.0, 6.0)), 1.0, MARK);
                }
            }
            tag(painter, b + vec2(6.0, 0.0), &format!("{name}  max {}", unit.format(reading.map(|r| r.max))), ON_IMAGE_TEXT, clip);
        }
    }
}

/// Two-line spot label (name, then temperature) 22.5° below the right of the crosshair, mirrored at the
/// view's right and bottom edges so it stays visible.
fn spot_label(painter: &egui::Painter, at: Pos2, name: &str, value: &str, clip: Rect) {
    let size = two_line_size(painter, name, value);
    let d = vec2(LABEL_ANGLE.cos(), LABEL_ANGLE.sin()) * LABEL_DISTANCE;
    let mut min = at + d;
    if min.x + size.x > clip.right() {
        min.x = at.x - d.x - size.x;
    }
    if min.y + size.y > clip.bottom() {
        min.y = at.y - d.y - size.y;
    }
    two_line_label(painter, min, name, value);
}

/// A box's statistics as shown in its label.
fn box_value(reading: Option<measure::Reading>, unit: Unit) -> String {
    match reading {
        Some(r) => format!("max {}  min {}  mean {}", unit.format(Some(r.max)), unit.format(Some(r.min)), unit.format(Some(r.mean))),
        None => unit.format(None),
    }
}

/// Where a box's label goes: above its top-left corner, inside the box where there is no room above, and
/// kept within the view horizontally.
fn box_label_rect(painter: &egui::Painter, r: Rect, name: &str, value: &str, clip: Rect) -> Rect {
    let size = two_line_size(painter, name, value);
    let mut min = r.left_top() - vec2(0.0, size.y + 3.0);
    if min.y < clip.top() {
        min.y = r.top() + 3.0;
    }
    min.x = min.x.min(clip.right() - size.x).max(clip.left());
    Rect::from_min_size(min, size)
}

fn two_line_size(painter: &egui::Painter, name: &str, value: &str) -> Vec2 {
    let g1 = painter.layout_no_wrap(name.to_owned(), FontId::proportional(12.0), ON_IMAGE_MUTED);
    let g2 = painter.layout_no_wrap(value.to_owned(), FontId::proportional(13.0), ON_IMAGE_TEXT);
    vec2(g1.size().x.max(g2.size().x), g1.size().y + g2.size().y) + vec2(10.0, 6.0)
}

/// Name (small, muted) above a value, on a dark background, with its top-left corner at `min`.
fn two_line_label(painter: &egui::Painter, min: Pos2, name: &str, value: &str) {
    let g1 = painter.layout_no_wrap(name.to_owned(), FontId::proportional(12.0), ON_IMAGE_MUTED);
    let g2 = painter.layout_no_wrap(value.to_owned(), FontId::proportional(13.0), ON_IMAGE_TEXT);
    let size = vec2(g1.size().x.max(g2.size().x), g1.size().y + g2.size().y) + vec2(10.0, 6.0);
    painter.rect_filled(Rect::from_min_size(min, size), 4.0, Color32::from_black_alpha(190));
    let h1 = g1.size().y;
    painter.galley(min + vec2(5.0, 3.0), g1, ON_IMAGE_MUTED);
    painter.galley(min + vec2(5.0, 3.0 + h1), g2, ON_IMAGE_TEXT);
}

/// A palette's colours in a strip of `size`, outlined so a pale end stays visible.
fn strip(ui: &mut egui::Ui, lut: &palette::Lut, size: Vec2) {
    let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
    let steps = 64usize;
    for i in 0..steps {
        let [r, g, b] = lut.get(i * 256 / steps).copied().unwrap_or([0, 0, 0]);
        let x0 = rect.left() + rect.width() * i as f32 / steps as f32;
        let x1 = rect.left() + rect.width() * (i + 1) as f32 / steps as f32 + 0.5;
        ui.painter().rect_filled(Rect::from_x_y_ranges(x0..=x1.min(rect.right()), rect.y_range()), 0.0, Color32::from_rgb(r, g, b));
    }
    ui.painter().rect_stroke(rect, 0.0, Stroke::new(1.0, theme::tokens(ui.ctx()).border), egui::StrokeKind::Outside);
}

fn row(ui: &mut egui::Ui, key: &str, value: &str) {
    ui.label(egui::RichText::new(key).color(theme::tokens(ui.ctx()).muted));
    ui.label(value);
    ui.end_row();
}

/// Gives a control without a label of its own a name for screen readers (and the headless tests).
fn named(r: egui::Response, name: &str) -> egui::Response {
    r.ctx.accesskit_node_builder(r.id, |node| node.set_label(name));
    r
}

/// A temperature parameter's label and field (the row is left open, for its uncertainty).
fn temperature_field(ui: &mut egui::Ui, label: &str, celsius: &mut f64, unit: Unit) {
    let l = ui.label(label);
    #[allow(clippy::cast_possible_truncation)] // display precision
    let mut v = f64::from(unit.from_celsius(*celsius as f32));
    if ui.add(egui::DragValue::new(&mut v).speed(0.1).fixed_decimals(1).suffix(format!(" {}", unit.symbol()))).labelled_by(l.id).changed() {
        #[allow(clippy::cast_possible_truncation)]
        let c = f64::from(unit.to_celsius(v as f32));
        *celsius = c;
    }
}

/// The degrees a temperature difference is shown in: kelvin, or °F in Fahrenheit.
fn span_symbol(unit: Unit) -> &'static str {
    if unit == Unit::Fahrenheit { "°F" } else { "K" }
}

/// A standard uncertainty in kelvin, as shown: "± 0.21 K" (in °F where temperatures are).
fn plus_minus(kelvin: f64, unit: Unit) -> String {
    #[allow(clippy::cast_possible_truncation)] // uncertainties fit f32
    let v = unit.span_from_celsius(kelvin as f32);
    let d = planck_thermogram::uncertainty::decimals(f64::from(v));
    format!("± {v:.d$} {}", span_symbol(unit))
}

/// A standard uncertainty's field, `value · scale` shown, 0 shown as "–" (none given). The new value when changed.
fn uncertainty_field(ui: &mut egui::Ui, name: &str, value: f64, scale: f64, speed: f64, decimals: usize, suffix: &str) -> Option<f64> {
    let mut v = value * scale;
    let field = egui::DragValue::new(&mut v)
        .speed(speed)
        .range(0.0..=f64::MAX)
        .min_decimals(decimals)
        .max_decimals(decimals + 2)
        .suffix(suffix)
        .custom_formatter(move |v, _| plus_minus_text(v, decimals))
        .custom_parser(|t| {
            let t = t.trim().trim_start_matches('±').trim();
            if t.is_empty() || t == "–" || t == "-" { Some(0.0) } else { t.parse().ok() }
        });
    let r = named(ui.add(field), &format!("Uncertainty of {name}"))
        .on_hover_text(format!("Standard uncertainty of {name} (k = 1), as you assume it; – for none"));
    (r.changed() && v.is_finite()).then_some(v / scale)
}

/// An uncertainty field's text: – for none; a value too small for `decimals` with two significant digits, so it
/// doesn't read as none.
fn plus_minus_text(v: f64, decimals: usize) -> String {
    let shown = format!("{v:.decimals$}");
    if v == 0.0 {
        "–".to_owned()
    } else if shown.trim_start_matches(['0', '.']).is_empty() {
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)] // v is small and positive here
        let d = (1.0 - v.abs().log10().floor()).max(0.0) as usize;
        format!("±{v:.d$}")
    } else {
        format!("±{shown}")
    }
}

/// Text on a dark rounded background, kept inside `clip`.
fn tag(painter: &egui::Painter, at: Pos2, text: &str, color: Color32, clip: Rect) {
    let galley = painter.layout_no_wrap(text.to_owned(), FontId::proportional(13.0), color);
    let size = galley.size() + vec2(10.0, 6.0);
    let mut min = pos2(at.x, at.y - size.y);
    if min.x + size.x > clip.right() {
        min.x = at.x - size.x - 28.0;
    }
    if min.y < clip.top() {
        min.y = at.y + 18.0;
    }
    let bg = Rect::from_min_size(min, size);
    painter.rect_filled(bg, 4.0, Color32::from_black_alpha(190));
    painter.galley(min + vec2(5.0, 3.0), galley, color);
}

/// The picture as a texture image, box-reduced by a whole factor if a side exceeds `max_side`.
fn texture_image(c: &Composite, max_side: usize) -> egui::ColorImage {
    let k = c.width.max(c.height).div_ceil(max_side).max(1);
    if k == 1 {
        let pixels = c.rgba.as_chunks::<4>().0.iter().map(|&[r, g, b, a]| Color32::from_rgba_unmultiplied(r, g, b, a)).collect();
        return egui::ColorImage::new([c.width, c.height], pixels);
    }
    // Ceiling division keeps the right and bottom edges (their blocks are partial), so the texture covers
    // exactly the picture's rectangle.
    let (w, h) = (c.width.div_ceil(k).max(1), c.height.div_ceil(k).max(1));
    let mut pixels = Vec::with_capacity(w * h);
    for y in 0..h {
        for x in 0..w {
            let mut sum = [0u32; 4];
            let mut n = 0u32;
            for yy in y * k..(y * k + k).min(c.height) {
                for xx in x * k..(x * k + k).min(c.width) {
                    let i = (yy * c.width + xx) * 4;
                    if let Some(&[r, g, b, a]) = c.rgba.get(i..i + 4).and_then(|p| <&[u8; 4]>::try_from(p).ok()) {
                        for (s, v) in sum.iter_mut().zip([r, g, b, a]) {
                            *s += u32::from(v);
                        }
                        n += 1;
                    }
                }
            }
            #[allow(clippy::cast_possible_truncation)] // averages of u8
            let [r, g, b, a] = sum.map(|s| (s / n.max(1)) as u8);
            pixels.push(Color32::from_rgba_unmultiplied(r, g, b, a));
        }
    }
    egui::ColorImage::new([w, h], pixels)
}

fn write_screenshot(path: &Path, image: &egui::ColorImage) -> Result<(), String> {
    let [w, h] = image.size;
    let (w, h) = (u32::try_from(w).map_err(|e| e.to_string())?, u32::try_from(h).map_err(|e| e.to_string())?);
    let data: Vec<u8> = image.pixels.iter().flat_map(|c| c.to_array()).collect();
    let img = image::RgbaImage::from_raw(w, h, data).ok_or("screenshot size mismatch")?;
    img.save_with_format(path, image::ImageFormat::Png).map_err(|e| format!("{}: {e}", path.display()))
}

/// The thermogram extensions for a file chooser's filter. Filters can be case-sensitive (the Linux portal is):
/// `jpg`, `JPG` and `Jpg` alike.
#[cfg(not(target_arch = "wasm32"))]
fn thermogram_extensions() -> Vec<String> {
    planck_thermogram::EXTENSIONS
        .iter()
        .flat_map(|e| {
            let mut cap = e.to_string();
            if let Some(first) = cap.get_mut(..1) {
                first.make_ascii_uppercase();
            }
            [e.to_string(), e.to_ascii_uppercase(), cap]
        })
        .collect()
}

/// A size in thermal pixels: whole, as boxes snap to pixels, else to a tenth.
fn fmt_px(v: f32) -> String {
    if (v - v.round()).abs() < 0.05 { format!("{}", v.round()) } else { format!("{v:.1}") }
}

/// A panorama's seams ([`planck_thermogram::stitch::PanoramaFrames::seams`]), shared between frames.
type Seams = Arc<Vec<[(usize, usize); 2]>>;

/// Every how many pixels seams are taken at a zoom of `zoom` screen points per pixel: as many runs as the screen
/// shows, however large the panorama (a power of two, so few sets are made while zooming).
fn seam_step(zoom: f32) -> usize {
    let mut step = 1usize;
    #[allow(clippy::cast_precision_loss)] // small powers of two
    while (step * 2) as f32 * zoom <= 1.0 && step < 1 << 12 {
        step *= 2;
    }
    step
}

/// Most seam runs drawn: beyond that (a frames page cut up finely) they are taken every few more pixels.
const MAX_SEAM_RUNS: usize = 1 << 16;

/// The seams of panorama `t` (`None` for another image) taken every `step` pixels (more, up to [`MAX_SEAM_RUNS`]),
/// made once for the file shown (`generation`) and that step, and kept in `kept`.
fn seam_lines(kept: &mut Option<((u64, usize), Seams)>, t: &planck_thermogram::Thermogram, generation: u64, step: usize) -> Option<Seams> {
    let frames = t.panorama_frames()?;
    if let Some((key, lines)) = kept.as_ref()
        && *key == (generation, step)
    {
        return Some(Arc::clone(lines));
    }
    let mut every = step.max(1);
    let lines = loop {
        match frames.seams_at_most(every, MAX_SEAM_RUNS) {
            Some(l) => break l,
            None if every < 1 << 16 => every *= 2,
            None => break Vec::new(),
        }
    };
    let lines = Arc::new(lines);
    *kept = Some(((generation, step), Arc::clone(&lines)));
    Some(lines)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_save_dialog_name_must_end_in_the_formats_extension() {
        let csv = ExportFormat::Temperatures(TemperatureFormat::Csv(CsvSeparator::Semicolon));
        let tiff = ExportFormat::Temperatures(TemperatureFormat::Tiff);
        let jpeg = ExportFormat::Render(RenderFormat::Jpeg);
        for (f, ok) in [(csv, "t.csv"), (csv, "T.CSV"), (tiff, "t.tif"), (tiff, "t.tiff"), (jpeg, "r.jpeg"), (jpeg, "r.JPG")] {
            assert!(f.check_name(Path::new(ok)).is_ok(), "{ok}");
        }
        // Another thermogram, a saved analysis, another format, no extension: refused, saying what fits.
        for (f, bad) in [(csv, "IR_0002.bmt"), (csv, "notes.txt"), (csv, "site.json"), (tiff, "t.png"), (jpeg, "r"), (tiff, "a.irb")] {
            assert!(f.check_name(Path::new(bad)).is_err(), "{bad}");
        }
        // The measurements as JSON: a .json name (the engine then refuses a saved analysis), nothing else.
        let json = ExportFormat::Measurements(StatsFormat::Json);
        assert!(json.check_name(Path::new("stats.JSON")).is_ok());
        assert!(json.check_name(Path::new("stats.csv")).is_err());
        // The CSV's separator, chosen beside it, goes to whichever CSV is picked, and to no other format.
        let stats_csv = ExportFormat::Measurements(StatsFormat::Csv(CsvSeparator::Comma));
        assert_eq!(stats_csv.separated(CsvSeparator::Tab), ExportFormat::Measurements(StatsFormat::Csv(CsvSeparator::Tab)));
        assert_eq!(json.separated(CsvSeparator::Tab), json);
        assert!(csv.is_csv() && stats_csv.is_csv() && !json.is_csv() && !tiff.is_csv());
        let e = tiff.check_name(Path::new("x.bmt")).unwrap_err();
        assert!(tiff.name("").1.iter().all(|x| e.contains(&format!(".{x}"))), "names what fits: {e}");
    }

    #[test]
    fn small_uncertainties_do_not_read_as_none() {
        assert_eq!(plus_minus_text(0.0, 0), "–");
        assert_eq!(plus_minus_text(5.0, 0), "±5");
        assert_eq!(plus_minus_text(0.4, 0), "±0.40");
        assert_eq!(plus_minus_text(0.0004, 3), "±0.00040");
        assert_eq!(plus_minus_text(0.02, 3), "±0.020");
    }
}
