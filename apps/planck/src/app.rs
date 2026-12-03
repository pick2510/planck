//! The viewer window.

use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc;

use eframe::egui::{self, Align2, Color32, FontId, Pos2, Rect, Sense, Stroke, TextureHandle, Vec2, pos2, vec2};
use planck_thermogram::align::{self, Fit, Geometry, Plane};
use planck_thermogram::compose::{self, Composite, Mode};
use planck_thermogram::measure::{self, Measurement, Shape};
use planck_thermogram::{EXTENSIONS, Palette, Radiometry, Stats, Thermogram, Unit, palette, plain};

const BG: Color32 = Color32::from_rgb(0x16, 0x18, 0x1c);
const BAR: Color32 = Color32::from_rgb(0x1f, 0x22, 0x28);
const CARD: Color32 = Color32::from_rgb(0x24, 0x28, 0x2f);
const TEXT: Color32 = Color32::from_rgb(0xe6, 0xe8, 0xeb);
const MUTED: Color32 = Color32::from_rgb(0x9a, 0xa2, 0xad);
const ACCENT: Color32 = Color32::from_rgb(0xff, 0x9a, 0x3c);
const WARN: Color32 = Color32::from_rgb(0xff, 0xc8, 0x57);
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
/// Largest manual alignment shift, photo pixels.
const MAX_SHIFT: f32 = 400.0;

/// State of the automatic parallax correction for the open file.
enum FitState {
    NotNeeded,
    Running { cancel: Arc<AtomicBool>, rx: mpsc::Receiver<Result<Fit, String>> },
    Done(Fit),
    Failed(String),
}

/// An open thermogram and what is derived from it.
struct Doc {
    path: PathBuf,
    t: Thermogram,
    /// Parameters as read from the file, for "Reset".
    file_radiometry: Option<Radiometry>,
    stats: Option<Stats>,
    /// Pixels of the coldest and hottest temperature.
    extremes: Option<((usize, usize), (usize, usize))>,
    /// Working copy of the measurements (starts as the file's; never written back).
    measurements: Vec<Measurement>,
    stored_geometry: Option<Geometry>,
    fit: FitState,
    edge_plane: Option<Plane>,
    composite: Option<Composite>,
    /// The picture no longer matches the settings; it stays on screen until the new one replaces it (clearing
    /// it would show an empty frame, which flickered while dragging the edges slider).
    stale: bool,
    /// Width of the last composed picture, to keep the zoom when the resolution changes.
    previous_width: Option<usize>,
    texture: Option<TextureHandle>,
}

impl Doc {
    fn refresh_stats(&mut self) {
        self.stats = self.t.stats();
        let w = self.t.width().max(1);
        let mut cold: Option<(usize, f32)> = None;
        let mut hot: Option<(usize, f32)> = None;
        for (i, &c) in self.t.celsius().iter().enumerate().filter(|(_, c)| c.is_finite()) {
            if cold.is_none_or(|(_, v)| c < v) {
                cold = Some((i, c));
            }
            if hot.is_none_or(|(_, v)| c > v) {
                hot = Some((i, c));
            }
        }
        self.extremes = cold.zip(hot).map(|((ci, _), (hi, _))| ((ci % w, ci / w), (hi % w, hi / w)));
    }

    fn cancel_fit(&mut self) {
        if let FitState::Running { cancel, .. } = &self.fit {
            cancel.store(true, Ordering::Relaxed);
        }
    }
}

/// What a drag does to a measurement.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Handle {
    /// Moves it; the offset from the pointer to its position (thermal pixels).
    Move { dx: f32, dy: f32 },
    /// Resizes a box: the pointer (plus the offset to the grabbed corner pixel's centre) drags one corner, the
    /// anchor (the opposite corner pixel's centre, thermal coordinates) stays.
    Corner { anchor: (f32, f32), dx: f32, dy: f32 },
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
}

pub struct App {
    doc: Option<Doc>,
    /// Siblings of the open file that planck can open, sorted by name.
    folder: Vec<PathBuf>,
    /// Where an arrow-key search that hit its limit stops, and its direction; the next press in that direction
    /// continues from there.
    resume: Option<(PathBuf, isize)>,
    /// A running arrow-key search.
    search: Option<Search>,
    /// A text field or popup had the keyboard at the end of the last frame.
    keyboard_busy: bool,
    palette: Palette,
    unit: Unit,
    auto_range: bool,
    /// Displayed temperature span, °C.
    range: (f32, f32),
    mode: Mode,
    /// Edge strength 0..1.
    edges: f32,
    /// Use the automatic parallax correction when it is clearly better.
    auto_align: bool,
    /// Manual alignment shift, photo pixels.
    shift: (f32, f32),
    mark_extremes: bool,
    /// Smooth the picture between pixels (off: show the pixels).
    interpolate: bool,
    fit_view: bool,
    zoom: f32,
    pan: Vec2,
    gesture: Gesture,
    /// The measurement whose name is being edited in the side panel, and the text typed so far.
    renaming: Option<(usize, String)>,
    status: String,
    screenshot: Option<(PathBuf, u32)>,
    shot_done: Arc<AtomicBool>,
}

/// Options for the window from the command line.
pub struct Start {
    pub file: Option<PathBuf>,
    pub screenshot: Option<PathBuf>,
    pub mode: Mode,
    pub edges: f32,
    pub palette: Palette,
    pub interpolate: bool,
}

impl App {
    pub fn new(start: Start) -> Self {
        let mut app = Self {
            doc: None,
            folder: Vec::new(),
            resume: None,
            search: None,
            keyboard_busy: false,
            palette: start.palette,
            unit: Unit::default(),
            auto_range: true,
            range: (0.0, 40.0),
            mode: start.mode,
            edges: start.edges.clamp(0.0, 1.0),
            auto_align: true,
            shift: (0.0, 0.0),
            mark_extremes: false,
            interpolate: start.interpolate,
            fit_view: true,
            zoom: 1.0,
            pan: Vec2::ZERO,
            gesture: Gesture::None,
            renaming: None,
            status: "Open a thermogram (Ctrl+O) or drop one on the window".to_owned(),
            screenshot: start.screenshot.map(|p| (p, 0)),
            shot_done: Arc::new(AtomicBool::new(false)),
        };
        if let Some(file) = start.file {
            let _ = app.open(file);
        }
        app
    }

    pub fn with_context(self, ctx: &egui::Context) -> Self {
        apply_theme(ctx);
        self
    }

    /// Opens a file; on failure the current document stays and the status says why.
    fn open(&mut self, path: PathBuf) -> bool {
        // Absolute, so the folder listing and the open file compare equal.
        let path = std::path::absolute(&path).unwrap_or(path);
        match Thermogram::open(&path) {
            Ok(t) => {
                let folder = folder_of(&path);
                self.install(path, t, folder);
                true
            }
            Err(e) => {
                self.status = format!("error: {}: {e}", file_name(&path));
                false
            }
        }
    }

    /// Shows a loaded thermogram; `folder` is its folder's listing for the arrow keys.
    fn install(&mut self, path: PathBuf, t: Thermogram, folder: Vec<PathBuf>) {
        if let Some(old) = self.doc.as_mut() {
            old.cancel_fit();
        }
        // A file opened another way ends an arrow-key search.
        if let Some(search) = self.search.take() {
            search.cancel.store(true, Ordering::Relaxed);
        }
        let file_radiometry = t.metadata.radiometry;
        let stored_geometry = Geometry::stored(&t);
        let measurements = t.measurements.clone();
        let mut doc = Doc {
            path,
            t,
            file_radiometry,
            stats: None,
            extremes: None,
            measurements,
            stored_geometry,
            fit: FitState::NotNeeded,
            edge_plane: None,
            composite: None,
            stale: true,
            previous_width: None,
            texture: None,
        };
        doc.refresh_stats();
        self.folder = folder;
        self.resume = None;
        self.status = match &doc.stats {
            Some(_) => format!("Opened {}", file_name(&doc.path)),
            None => format!("Opened {}: no temperatures in this file", file_name(&doc.path)),
        };
        self.doc = Some(doc);
        self.renaming = None;
        self.gesture = match self.gesture {
            Gesture::Edit(..) => Gesture::Stale,
            g => g,
        };
        // Parallax differs from shot to shot: a manual shift belongs to one file.
        self.shift = (0.0, 0.0);
        if !self.mode_available(self.mode) {
            self.mode = Mode::Thermal;
        }
        if self.auto_range {
            self.auto_fit_range();
        }
        self.fit_view = true;
    }

    fn mode_available(&self, mode: Mode) -> bool {
        let Some(doc) = self.doc.as_ref() else { return mode == Mode::Thermal };
        match mode {
            Mode::Thermal => true,
            Mode::Visible => doc.t.visible.is_some(),
            Mode::Overlay => doc.stored_geometry.is_some(),
        }
    }

    fn set_mode(&mut self, mode: Mode) {
        if self.mode_available(mode) && mode != self.mode {
            self.mode = mode;
            self.fit_view = true;
            self.invalidate();
        }
    }

    fn auto_fit_range(&mut self) {
        if let Some(s) = self.doc.as_ref().and_then(|d| d.stats) {
            self.range = if s.max > s.min { (s.min, s.max) } else { (s.min - 0.5, s.max + 0.5) };
        }
        self.invalidate();
    }

    fn invalidate(&mut self) {
        if let Some(d) = self.doc.as_mut() {
            d.stale = true;
        }
    }

    /// Starts a background search for the next (`delta` = 1) or previous (-1) thermogram in the folder; the result
    /// is picked up by [`App::drive_search`]. The window stays responsive however large the folder or its files.
    fn step(&mut self, delta: isize) {
        let Some(current) = self.doc.as_ref().map(|d| d.path.clone()) else { return };
        if let Some(search) = self.search.as_ref() {
            if search.delta == delta {
                return; // Already searching this way.
            }
            search.cancel.store(true, Ordering::Relaxed);
        }
        let resume = self.resume.clone().filter(|(_, d)| *d == delta).map(|(p, _)| p);
        let cancel = Arc::new(AtomicBool::new(false));
        let flag = Arc::clone(&cancel);
        let (tx, rx) = mpsc::channel();
        let spawned = std::thread::Builder::new().name("browse".to_owned()).spawn(move || {
            let found = catch_unwind(AssertUnwindSafe(|| search_folder(&current, resume.as_deref(), delta, &flag)))
                .unwrap_or_else(|_| Found::Failed("the folder search stopped unexpectedly".to_owned()));
            let _ = tx.send(found);
        });
        match spawned {
            Ok(_) => {
                self.search = Some(Search { delta, cancel, rx });
            }
            Err(e) => self.status = format!("error: cannot start the folder search: {e}"),
        }
    }

    /// Picks up the result of a running folder search.
    fn drive_search(&mut self, ctx: &egui::Context) {
        let Some(search) = self.search.as_ref() else { return };
        let found = match search.rx.try_recv() {
            Ok(found) => found,
            Err(mpsc::TryRecvError::Empty) => {
                ctx.request_repaint_after(std::time::Duration::from_millis(50));
                return;
            }
            Err(mpsc::TryRecvError::Disconnected) => Found::Failed("the folder search stopped unexpectedly".to_owned()),
        };
        let delta = search.delta;
        self.search = None;
        let note = |skipped: usize| {
            if skipped > 0 { format!(" (skipped {skipped} file{} planck cannot open)", if skipped == 1 { "" } else { "s" }) } else { String::new() }
        };
        match found {
            Found::Opened { path, t, folder, skipped } => {
                self.install(path, *t, folder);
                self.status.push_str(&note(skipped));
            }
            Found::Limit { last, folder, checked, skipped } => {
                self.folder = folder;
                self.resume = Some((last, delta));
                let way = if delta < 0 { "earlier" } else { "later" };
                self.status = format!("No {way} thermogram in the next {checked} files{}; press again to search further", note(skipped));
            }
            Found::End { folder, skipped } => {
                self.folder = folder;
                self.resume = None;
                let first = delta < 0;
                self.status = format!("{} thermogram in the folder{}", if first { "First" } else { "Last" }, note(skipped));
            }
            // The previous list and any search position stay, so another press can retry.
            Found::Failed(e) => self.status = format!("error: {e}"),
        }
    }

    /// Whether the photo alignment matters for what is shown.
    fn alignment_used(&self) -> bool {
        self.mode == Mode::Overlay || (self.edges > 0.0 && self.mode == Mode::Thermal)
    }

    /// The alignment in use: stored, replaced by the fit when clearly better, plus the manual shift.
    fn geometry(&self) -> Option<Geometry> {
        let doc = self.doc.as_ref()?;
        let mut g = doc.stored_geometry?;
        if self.auto_align
            && let FitState::Done(fit) = &doc.fit
            && fit.is_improvement()
        {
            g = fit.geometry;
        }
        Some(g.shifted(self.shift.0, self.shift.1))
    }

    /// Starts the automatic fit when its result is needed, and collects a finished one.
    fn drive_fit(&mut self, ctx: &egui::Context) {
        let wanted = self.auto_align && self.alignment_used();
        let Some(doc) = self.doc.as_mut() else { return };
        if let FitState::Running { rx, .. } = &doc.fit {
            match rx.try_recv() {
                Ok(Ok(fit)) => {
                    let improved = fit.is_improvement();
                    doc.fit = FitState::Done(fit);
                    if improved {
                        doc.stale = true;
                    }
                }
                Ok(Err(e)) => doc.fit = FitState::Failed(e),
                Err(mpsc::TryRecvError::Empty) => ctx.request_repaint_after(std::time::Duration::from_millis(100)),
                Err(mpsc::TryRecvError::Disconnected) => doc.fit = FitState::Failed("alignment stopped unexpectedly".to_owned()),
            }
            return;
        }
        if !wanted || !matches!(doc.fit, FitState::NotNeeded) {
            return;
        }
        let Some(start) = doc.stored_geometry else { return };
        let cancel = Arc::new(AtomicBool::new(false));
        let (tx, rx) = mpsc::channel();
        let t = doc.t.clone();
        let flag = Arc::clone(&cancel);
        let repaint = ctx.clone();
        let spawned = std::thread::Builder::new().name("align".to_owned()).spawn(move || {
            let result = catch_unwind(AssertUnwindSafe(|| align::fit(&t, start, &flag)))
                .map_err(|_| "internal error during alignment".to_owned())
                .and_then(|r| r.map_err(|e| e.to_string()));
            let _ = tx.send(result);
            repaint.request_repaint();
        });
        doc.fit = match spawned {
            Ok(_) => FitState::Running { cancel, rx },
            Err(e) => FitState::Failed(format!("cannot start alignment: {e}")),
        };
    }

    fn ensure_picture(&mut self, ctx: &egui::Context) {
        let geometry = self.geometry();
        let mode = self.mode;
        let (edges, palette, range, fit_view, interpolate) = (self.edges, self.palette, self.range, self.fit_view, self.interpolate);
        let mut zoom_factor = 1.0f32;
        let Some(doc) = self.doc.as_mut() else { return };
        if !doc.stale && doc.texture.is_some() {
            return;
        }
        doc.stale = false;
        if edges > 0.0 && doc.edge_plane.is_none() {
            doc.edge_plane = doc.t.visible.as_deref().map(align::edges);
        }
        let lut = palette.lut_for(&doc.t);
        let opts = compose::Options {
            mode,
            lut: &lut,
            lo: range.0,
            hi: range.1,
            edges: if mode == Mode::Visible { 0.0 } else { edges },
            geometry,
            edge_plane: doc.edge_plane.as_ref(),
            interpolate,
        };
        match compose::compose(&doc.t, &opts) {
            Ok(c) => {
                // Keep the on-screen size when the picture's resolution changes (edges upscale it).
                if let Some(old) = doc.previous_width.filter(|&w| w > 0 && w != c.width)
                    && c.width > 0
                    && !fit_view
                {
                    zoom_factor = old as f32 / c.width as f32;
                }
                doc.previous_width = Some(c.width);
                // The GPU limits texture sides (often 8192): show larger pictures reduced. The picture itself,
                // its thermal map and "Save render" keep full resolution.
                let max_side = ctx.input(|i| i.max_texture_side).max(1);
                let image = texture_image(&c, max_side);
                // Magnified on screen: blocks of pixels unless smoothing is chosen.
                let filter = if interpolate { egui::TextureOptions::LINEAR } else { egui::TextureOptions::NEAREST };
                match doc.texture.as_mut() {
                    // Replacing the image in place keeps the old one on screen until the new one is uploaded.
                    Some(tex) => tex.set(image, filter),
                    None => doc.texture = Some(ctx.load_texture("picture", image, filter)),
                }
                doc.composite = Some(c);
            }
            Err(e) => {
                self.status = format!("error: {e}");
                // Fall back to the plain thermal picture, rebuilt next frame (once: Thermal without edges cannot
                // fail the same way).
                if mode != Mode::Thermal || edges > 0.0 {
                    doc.stale = true;
                }
                self.mode = Mode::Thermal;
                if edges > 0.0 && mode == Mode::Thermal {
                    self.edges = 0.0;
                }
                self.fit_view = true;
            }
        }
        self.zoom *= zoom_factor;
    }

    fn frame(&mut self, root: &mut egui::Ui) {
        let ctx = root.ctx().clone();
        self.handle_input(&ctx);
        self.drive_fit(&ctx);
        self.drive_search(&ctx);
        self.ensure_picture(&ctx);
        self.top_bar(root);
        self.status_bar(root);
        if self.doc.is_some() {
            egui::Panel::right("side")
                .resizable(true)
                .default_size(320.0)
                .frame(egui::Frame::new().fill(BAR).inner_margin(egui::Margin::symmetric(12, 10)))
                .show(root, |ui| {
                    egui::ScrollArea::vertical().show(ui, |ui| self.side_panel(ui));
                });
        }
        egui::CentralPanel::default().frame(egui::Frame::new().fill(BG)).show(root, |ui| self.canvas(ui));
        // egui drops focus when Esc is pressed before the next frame's input handling sees it; remember whether a
        // field or popup had the keyboard, so that Esc only leaves the field and does not also stop a search.
        self.keyboard_busy = ctx.memory(|m| m.focused().is_some()) || egui::Popup::is_any_open(&ctx);
    }

    fn handle_input(&mut self, ctx: &egui::Context) {
        let dropped = ctx.input(|i| {
            i.raw.dropped_files.iter().find_map(|f| {
                let p = f.path();
                (!p.as_os_str().is_empty()).then(|| p.to_path_buf())
            })
        });
        if let Some(path) = dropped {
            let _ = self.open(path);
        }
        if ctx.egui_wants_keyboard_input() {
            return;
        }
        let keys = ctx.input(|i| {
            let k = |key| i.key_pressed(key);
            [
                i.modifiers.command && k(egui::Key::O),
                k(egui::Key::ArrowLeft) || k(egui::Key::PageUp),
                k(egui::Key::ArrowRight) || k(egui::Key::PageDown),
                k(egui::Key::F),
                k(egui::Key::T),
                k(egui::Key::O) && !i.modifiers.command,
                k(egui::Key::V),
                k(egui::Key::I),
                k(egui::Key::Escape),
            ]
        });
        let [open, prev, next, fit, thermal, overlay, visible, smooth, escape] = keys;
        if escape
            && !self.keyboard_busy
            && let Some(search) = self.search.take()
        {
            search.cancel.store(true, Ordering::Relaxed);
            self.status = "Folder search stopped".to_owned();
        }
        if smooth {
            self.interpolate = !self.interpolate;
            self.invalidate();
        }
        if open {
            self.open_dialog();
        }
        if prev {
            self.step(-1);
        }
        if next {
            self.step(1);
        }
        if fit {
            self.fit_view = true;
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
        // File-chooser filters can be case-sensitive (the Linux portal is): offer `jpg` and `JPG` alike.
        let extensions: Vec<String> = EXTENSIONS
            .iter()
            .flat_map(|e| {
                let mut cap = e.to_string();
                if let Some(first) = cap.get_mut(..1) {
                    first.make_ascii_uppercase();
                }
                [e.to_string(), e.to_ascii_uppercase(), cap]
            })
            .collect();
        let mut dialog = rfd::FileDialog::new().add_filter("Thermograms", &extensions);
        // macOS merges all filters into one list, where a catch-all would disable the thermogram filter.
        if !cfg!(target_os = "macos") {
            dialog = dialog.add_filter("All files", &["*"]);
        }
        if let Some(dir) = self.doc.as_ref().and_then(|d| d.path.parent()) {
            dialog = dialog.set_directory(dir);
        }
        if let Some(path) = dialog.pick_file() {
            let _ = self.open(path);
        }
    }

    fn top_bar(&mut self, root: &mut egui::Ui) {
        egui::Panel::top("top").frame(egui::Frame::new().fill(BAR).inner_margin(egui::Margin::symmetric(12, 8))).show(root, |ui| {
            ui.horizontal(|ui| {
                ui.label(egui::RichText::new("planck").strong().size(16.0).color(ACCENT));
                ui.add_space(10.0);
                if ui.button("Open…").on_hover_text("Ctrl+O").clicked() {
                    self.open_dialog();
                }
                let position = self.doc.as_ref().and_then(|d| self.folder.iter().position(|p| p == &d.path));
                let count = self.folder.len();
                // Always enabled with a file open: the press lists the folder again, so new files are found.
                let has_doc = self.doc.is_some();
                if ui.add_enabled(has_doc, egui::Button::new("◀")).on_hover_text("Previous file (←)").clicked() {
                    self.step(-1);
                }
                if ui.add_enabled(has_doc, egui::Button::new("▶")).on_hover_text("Next file (→)").clicked() {
                    self.step(1);
                }
                if let (Some(doc), Some(i)) = (self.doc.as_ref(), position) {
                    ui.label(egui::RichText::new(file_name(&doc.path)).strong());
                    ui.label(egui::RichText::new(format!("{} / {count}", i.saturating_add(1))).color(MUTED))
                        .on_hover_text("Position among the folder's files with thermogram extensions; ←/→ skip ordinary images");
                }
                ui.separator();

                for (mode, key, missing) in [
                    (Mode::Thermal, "T", ""),
                    (Mode::Overlay, "O", "This file has no photo alignment"),
                    (Mode::Visible, "V", "This file has no visible-light photo"),
                ] {
                    let enabled = self.mode_available(mode);
                    let r = ui
                        .add_enabled(enabled, egui::Button::selectable(self.mode == mode, mode.label()))
                        .on_hover_text(key)
                        .on_disabled_hover_text(missing);
                    if r.clicked() {
                        self.set_mode(mode);
                    }
                }
                ui.separator();

                let before = self.palette;
                let camera_name = self.doc.as_ref().and_then(|d| d.t.metadata.camera_palette.as_ref().and_then(|p| p.name.clone()));
                let label = |p: Palette| match (p, &camera_name) {
                    (Palette::Camera, Some(n)) => format!("Camera ({n})"),
                    _ => p.label().to_owned(),
                };
                egui::ComboBox::from_id_salt("palette").selected_text(label(self.palette)).width(130.0).show_ui(ui, |ui| {
                    for p in Palette::ALL {
                        ui.selectable_value(&mut self.palette, p, label(p));
                    }
                });
                if self.palette != before {
                    self.invalidate();
                }
                egui::ComboBox::from_id_salt("unit").selected_text(self.unit.symbol()).width(52.0).show_ui(ui, |ui| {
                    for u in Unit::ALL {
                        ui.selectable_value(&mut self.unit, u, u.symbol());
                    }
                });
                ui.separator();
                if ui.button("Fit").on_hover_text("Fit the image to the window (F)").clicked() {
                    self.fit_view = true;
                }
                ui.add_enabled_ui(self.doc.is_some(), |ui| {
                    ui.menu_button("Export", |ui| self.export_menu(ui));
                });
            });
        });
    }

    fn export_menu(&mut self, ui: &mut egui::Ui) {
        let Some(doc) = self.doc.as_ref() else { return };
        let stem = doc.path.file_stem().and_then(|s| s.to_str()).unwrap_or("thermogram").to_owned();
        let dir = doc.path.parent().map(Path::to_path_buf);
        let refused = std::cell::Cell::new(false);
        let ask = |name: String, label: &str, ext: &[&str]| {
            let mut d = rfd::FileDialog::new().set_file_name(name).add_filter(label, ext);
            if let Some(dir) = &dir {
                d = d.set_directory(dir);
            }
            // Never write over the thermogram being viewed.
            let p = d.save_file()?;
            if planck_thermogram::same_file(&p, &doc.path) {
                refused.set(true);
                return None;
            }
            Some(p)
        };
        let mut result: Option<(PathBuf, planck_thermogram::Result<()>)> = None;
        let shown = doc.composite.as_ref().map(|c| (c.width, c.height, c.rgba.clone()));
        for (label, ext, kind) in [("Save render as PNG…", "png", "PNG image"), ("Save render as JPEG…", "jpg", "JPEG image")] {
            if ui.add_enabled(shown.is_some(), egui::Button::new(label)).on_hover_text("Saves what the view shows").clicked() {
                ui.close();
                if let (Some(p), Some((w, h, rgba))) = (ask(format!("{stem}-render.{ext}"), kind, &[ext]), shown.clone()) {
                    let r = palette::save_rgba(w, h, rgba, &p);
                    result = Some((p, r));
                }
            }
        }
        ui.separator();
        if ui.button("Temperatures as TIFF (°C)…").clicked() {
            ui.close();
            if let Some(p) = ask(format!("{stem}.tiff"), "TIFF image", &["tif", "tiff"]) {
                let r = plain::write_tiff(&doc.t, &p);
                result = Some((p, r));
            }
        }
        if ui.button("Temperatures as 16-bit PNG (centikelvin)…").clicked() {
            ui.close();
            if let Some(p) = ask(format!("{stem}-ck.png"), "PNG image", &["png"]) {
                let r = plain::write_png16(&doc.t, &p);
                result = Some((p, r));
            }
        }
        if refused.get() {
            self.status = "error: refusing to overwrite the open thermogram; choose another name".to_owned();
        }
        if let Some((p, r)) = result {
            self.status = match r {
                Ok(()) => format!("Saved {}", p.display()),
                Err(e) => format!("error: {e}"),
            };
        }
    }

    fn status_bar(&mut self, root: &mut egui::Ui) {
        egui::Panel::bottom("status").frame(egui::Frame::new().fill(BAR).inner_margin(egui::Margin::symmetric(12, 4))).show(root, |ui| {
            ui.horizontal(|ui| {
                // Key hints first, from the right, so the status (cut off if long) never runs under them.
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.label(
                        egui::RichText::new(
                            "Scroll: zoom · Drag: pan or move · Shift+drag: draw a box · Double-click: add spot · F: fit · ←/→: files · I: smooth",
                        )
                        .color(MUTED)
                        .size(12.0),
                    );
                    ui.add_space(16.0);
                    ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                        if self.search.is_some() {
                            ui.spinner();
                            ui.label(egui::RichText::new("Searching the folder… (Esc: stop)").color(MUTED));
                            ui.separator();
                        }
                        let color = if self.status.starts_with("error") { HOT } else { MUTED };
                        ui.add(egui::Label::new(egui::RichText::new(&self.status).color(color)).truncate()).on_hover_text(&self.status);
                    });
                });
            });
        });
    }

    fn canvas(&mut self, ui: &mut egui::Ui) {
        let area = ui.max_rect();
        let response = ui.allocate_rect(area, Sense::click_and_drag());
        let painter = ui.painter_at(area);
        let unit = self.unit;
        // Before any early return, so a drag that ends while no picture is shown does not stay active.
        if response.drag_stopped() {
            self.gesture = Gesture::None;
        }
        let Some(doc) = self.doc.as_ref() else {
            painter.text(area.center(), Align2::CENTER_CENTER, "Open a thermogram (Ctrl+O) or drop one here", FontId::proportional(18.0), MUTED);
            return;
        };
        let (Some(tex), Some(comp)) = (doc.texture.as_ref(), doc.composite.as_ref()) else { return };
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

        // Zoom about the cursor.
        if let Some(cursor) = response.hover_pos() {
            let (scroll, pinch) = ui.input(|i| (i.smooth_scroll_delta.y, i.zoom_delta()));
            let factor = (scroll * 0.002).exp() * pinch;
            if (factor - 1.0).abs() > 1e-4 {
                let new_zoom = (self.zoom * factor).clamp(fit_zoom * MIN_ZOOM_OF_FIT, MAX_ZOOM.max(fit_zoom));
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
        let readings: Vec<_> = doc.measurements.iter().map(|m| m.read(t_ref)).collect();

        // Which measurement the pointer would grab, and how; the last drawn (on top) first.
        let hover = response.hover_pos();
        let grab_at = |p: Pos2| -> Option<(usize, Handle)> {
            // Offsets from the unclamped point, as dragging uses it: a label above the image doesn't jump.
            let (tx, ty) = to_thermal_free(p)?;
            doc.measurements.iter().enumerate().rev().find_map(|(i, m)| match m.shape.normalized() {
                Shape::Spot { x, y } if shown(x, y) => {
                    to_screen(x, y).filter(|s| s.distance(p) <= GRAB_RADIUS).map(|_| (i, Handle::Move { dx: x - tx, dy: y - ty }))
                }
                Shape::Area { x, y, w, h } => {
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
                    let on_border = r.expand(GRAB_RADIUS / 2.0).contains(p) && !r.shrink(GRAB_RADIUS / 2.0).contains(p);
                    let on_label =
                        box_label_rect(&painter, r, &m.display_label(), &box_value(readings.get(i).copied().flatten(), unit), area).contains(p);
                    (on_border || on_label).then_some((i, Handle::Move { dx: x - tx, dy: y - ty }))
                }
                _ => None,
            })
        };

        // Gestures: Shift+drag draws a box, a drag that starts on a measurement edits it, any other drag pans.
        let mut edited: Option<(usize, Shape)> = None;
        let mut new_box: Option<(f32, f32)> = None;
        if response.drag_started() {
            let origin = ui.input(|i| i.pointer.press_origin()).or(hover);
            let shift = ui.input(|i| i.modifiers.shift);
            self.gesture = match (origin.and_then(grab_at), origin.filter(|_| shift).and_then(to_thermal)) {
                (_, Some(p)) => {
                    new_box = Some(p);
                    Gesture::None
                }
                (Some((i, handle)), None) => Gesture::Edit(i, handle),
                (None, None) => Gesture::Pan,
            };
        }
        if response.dragged() {
            match self.gesture {
                Gesture::Pan => {
                    self.pan += response.drag_delta();
                    self.fit_view = false;
                }
                Gesture::Edit(i, handle) => {
                    let pointer = response.interact_pointer_pos();
                    edited = doc.measurements.get(i).and_then(|m| match (m.shape, handle) {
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
                        _ => None,
                    });
                }
                Gesture::None | Gesture::Stale => {}
            }
        }
        let mut added: Option<(f32, f32)> = None;
        if response.double_clicked()
            && let Some(p) = response.interact_pointer_pos().and_then(to_thermal)
        {
            added = Some(p);
        }
        // What the pointer is on: highlighted, with a matching cursor.
        let active = match self.gesture {
            Gesture::Edit(i, handle) => Some((i, handle)),
            _ => hover.filter(|_| self.gesture == Gesture::None).and_then(grab_at),
        };

        painter.image(tex_id, rect, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), Color32::WHITE);

        // Measurements.
        let t = &doc.t;
        for (i, m) in doc.measurements.iter().enumerate() {
            let reading = readings.get(i).copied().flatten();
            draw_measurement(&painter, m, reading, unit, &to_screen, &shown, area, active.is_some_and(|(a, _)| a == i));
        }
        if self.mark_extremes
            && let Some((cold, hot)) = doc.extremes
        {
            for ((x, y), color) in [(cold, COLD), (hot, HOT)] {
                let (fx, fy) = (x as f32 + 0.5, y as f32 + 0.5);
                if shown(fx, fy)
                    && let Some(s) = to_screen(fx, fy)
                {
                    painter.circle(s, 5.0, Color32::TRANSPARENT, Stroke::new(2.0, color));
                    tag(&painter, s + vec2(9.0, -9.0), &unit.format(t.at(x, y)), color, area);
                }
            }
        }

        // Cursor readout.
        if let Some(pos) = hover {
            if let Some((i, handle)) = active {
                let icon = match (handle, doc.measurements.get(i).map(|m| m.shape.normalized())) {
                    // The pointer is at the corner opposite the anchor: its direction picks the diagonal.
                    (Handle::Corner { anchor, .. }, Some(Shape::Area { x, y, .. })) => {
                        let left = anchor.0 > x + 0.5;
                        let top = anchor.1 > y + 0.5;
                        if left == top { egui::CursorIcon::ResizeNwSe } else { egui::CursorIcon::ResizeNeSw }
                    }
                    _ => egui::CursorIcon::Move,
                };
                ui.ctx().set_cursor_icon(icon);
            } else if let Some((x, y)) = to_thermal(pos) {
                #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)] // inside the thermal area
                let label = unit.format(t.at(x as usize, y as usize));
                tag(&painter, pos + vec2(16.0, -12.0), &label, TEXT, area);
                ui.ctx().set_cursor_icon(egui::CursorIcon::Crosshair);
            }
        }

        // Apply edits after drawing (the document was borrowed).
        if let Some(doc) = self.doc.as_mut() {
            if let Some((i, shape)) = edited
                && let Some(m) = doc.measurements.get_mut(i)
            {
                m.shape = shape;
            }
            if let Some((x, y)) = added {
                let label = measure::next_label(&doc.measurements, "Sp");
                self.status = format!("Added {label}");
                doc.measurements.push(Measurement { label, shape: Shape::Spot { x, y } });
            }
            if let Some(p) = new_box
                && let Some(shape) = measure::box_between(p, p, doc.t.width(), doc.t.height())
            {
                let label = measure::next_label(&doc.measurements, "Bx");
                self.status = format!("Added {label}");
                // The pointer drags the far corner; the pixel where the drag began stays.
                let anchor = (p.0.floor() + 0.5, p.1.floor() + 0.5);
                self.gesture = Gesture::Edit(doc.measurements.len(), Handle::Corner { anchor, dx: 0.0, dy: 0.0 });
                doc.measurements.push(Measurement { label, shape });
            }
        }
    }

    fn side_panel(&mut self, ui: &mut egui::Ui) {
        let unit = self.unit;
        let Some(doc) = self.doc.as_ref() else { return };
        let t = &doc.t;

        section(ui, "Image");
        egui::Grid::new("image").num_columns(2).spacing([12.0, 4.0]).show(ui, |ui| {
            row(ui, "Format", t.format.label());
            row(ui, "Size", &format!("{} × {} px", t.width(), t.height()));
            if let Some(s) = doc.stats {
                row(ui, "Minimum", &unit.format(Some(s.min)));
                row(ui, "Maximum", &unit.format(Some(s.max)));
                row(ui, "Mean", &unit.format(Some(s.mean)));
            }
        });
        let mut mark = self.mark_extremes;
        ui.checkbox(&mut mark, "Mark hottest and coldest pixel");
        let mut smooth = self.interpolate;
        ui.checkbox(&mut smooth, "Smooth between pixels").on_hover_text("Off: every thermal pixel shows as a block (I)");

        section(ui, "Temperature range");
        let mut auto = self.auto_range;
        let mut range = self.range;
        ui.checkbox(&mut auto, "Fit to image");
        ui.horizontal(|ui| {
            let mut lo = unit.from_celsius(range.0);
            let mut hi = unit.from_celsius(range.1);
            let suffix = format!(" {}", unit.symbol());
            let a = ui.add(egui::DragValue::new(&mut lo).speed(0.1).fixed_decimals(1).suffix(suffix.clone()));
            ui.label("to");
            let b = ui.add(egui::DragValue::new(&mut hi).speed(0.1).fixed_decimals(1).suffix(suffix));
            if a.changed() || b.changed() {
                range = (unit.to_celsius(lo), unit.to_celsius(hi));
                auto = false;
            }
        });
        colorbar(ui, &self.palette.lut_for(t), unit.format(Some(range.0)), unit.format(Some(range.1)));

        // Measurements (working copy).
        section(ui, "Measurements");
        let mut remove: Option<usize> = None;
        // A name typed and confirmed (Enter or clicking elsewhere), or `None` text for Esc (keep the name).
        let mut renamed: Option<(usize, Option<String>)> = None;
        let mut start_rename: Option<(usize, String)> = None;
        let mut add_spot = false;
        let mut add_box = false;
        // One row per measurement at the panel's width: long values are cut (whole on hover) rather than
        // widening the panel, which would re-fit the picture under the pointer while a box is dragged.
        for (i, m) in doc.measurements.iter().enumerate() {
            let reading = m.read(t);
            let (short, full) = match (m.shape, reading) {
                (_, None) => ("–".to_owned(), "no temperature".to_owned()),
                (Shape::Spot { .. }, Some(r)) => (unit.format(Some(r.mean)), unit.format(Some(r.mean))),
                (shape, Some(r)) => {
                    let bare = |c: f32| unit.format(Some(c)).trim_end_matches(unit.symbol()).trim_end().to_owned();
                    let short = format!("max {}  min {}  mean {} {}", bare(r.max), bare(r.min), bare(r.mean), unit.symbol());
                    let full = format!("max {}  min {}  mean {}", unit.format(Some(r.max)), unit.format(Some(r.min)), unit.format(Some(r.mean)));
                    let full = match shape {
                        Shape::Area { w, h, .. } => format!("{full}\n{w} × {h} px"),
                        _ => full,
                    };
                    (short, full)
                }
            };
            let one_value = matches!(m.shape, Shape::Spot { .. }) || reading.is_none();
            let editing = self.renaming.as_mut().filter(|(r, _)| *r == i);
            ui.horizontal(|ui| {
                let name = m.display_label();
                if let Some((_, text)) = editing {
                    // The name field takes the row; the value waits until it is done.
                    let mut out = egui::TextEdit::singleline(text)
                        .char_limit(measure::MAX_LABEL)
                        .desired_width((ui.available_width() - 8.0).max(NAME_WIDTH))
                        .hint_text(name.as_str())
                        .id_salt(("rename", i))
                        .show(ui);
                    let field = out.response;
                    // Just opened: take the keyboard with the whole name selected, so typing replaces it.
                    if !field.has_focus() && !field.lost_focus() {
                        field.request_focus();
                        let all = egui::text::CCursorRange::two(egui::text::CCursor::new(0), egui::text::CCursor::new(text.chars().count()));
                        out.state.cursor.set_char_range(Some(all));
                        out.state.store(ui.ctx(), field.id);
                    }
                    if field.lost_focus() {
                        let escaped = ui.input(|i| i.key_pressed(egui::Key::Escape));
                        renamed = Some((i, (!escaped).then(|| text.clone())));
                    }
                    return;
                }
                let used = ui
                    .allocate_ui_with_layout(vec2(NAME_WIDTH, 18.0), egui::Layout::left_to_right(egui::Align::Center), |ui| {
                        let label = ui
                            .add(egui::Label::new(egui::RichText::new(&name).strong()).truncate().sense(Sense::click()))
                            .on_hover_text(format!("{name}\nClick to rename"));
                        if label.hovered() {
                            ui.ctx().set_cursor_icon(egui::CursorIcon::Text);
                        }
                        if label.clicked() {
                            start_rename = Some((i, name.clone()));
                        }
                    })
                    .response
                    .rect
                    .width();
                ui.add_space((NAME_WIDTH - used).max(0.0));
                // ✕ at the right edge, a spot's value in what is left.
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.small_button("✕").on_hover_text("Remove").clicked() {
                        remove = Some(i);
                    }
                    if one_value {
                        ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                            ui.add(egui::Label::new(&short).truncate()).on_hover_text(&full);
                        });
                    }
                });
            });
            // Statistics get the panel's whole width on a line of their own.
            if !one_value {
                ui.horizontal(|ui| {
                    ui.add_space(8.0);
                    ui.add(egui::Label::new(egui::RichText::new(&short).size(13.0)).truncate()).on_hover_text(&full);
                });
            }
        }
        if doc.measurements.is_empty() {
            ui.label(egui::RichText::new("No measurements").color(MUTED));
        }
        let can_add = doc.composite.as_ref().is_some_and(|c| c.thermal.is_some());
        ui.horizontal(|ui| {
            let off = "Measurements are placed on the thermal image: switch to Thermal or Overlay";
            add_spot = ui
                .add_enabled(can_add, egui::Button::new("+ Spot"))
                .on_hover_text("Add a spot in the middle (or double-click the image)")
                .on_disabled_hover_text(off)
                .clicked();
            add_box = ui
                .add_enabled(can_add, egui::Button::new("+ Box"))
                .on_hover_text("Add a box in the middle (or Shift+drag on the image); drag its border to move it, a corner to resize it")
                .on_disabled_hover_text(off)
                .clicked();
        });

        // Photo: edges and alignment.
        let mut edges = self.edges;
        let mut auto_align = self.auto_align;
        let mut shift = self.shift;
        if doc.stored_geometry.is_some() {
            section(ui, "Photo");
            ui.add_enabled_ui(self.mode != Mode::Visible, |ui| {
                ui.horizontal(|ui| {
                    ui.label("Edges");
                    let mut pct = edges * 100.0;
                    if ui.add(egui::Slider::new(&mut pct, 0.0..=100.0).suffix(" %").fixed_decimals(0)).changed() {
                        edges = pct / 100.0;
                    }
                });
            });
            ui.checkbox(&mut auto_align, "Correct parallax automatically");
            let status = match &doc.fit {
                FitState::NotNeeded => "Alignment is checked when Overlay or edges are used".to_owned(),
                FitState::Running { .. } => "Checking alignment…".to_owned(),
                FitState::Done(f) if f.is_improvement() => {
                    format!("Corrected for parallax (edge agreement {:.2} → {:.2})", f.stored_score, f.score)
                }
                FitState::Done(_) => "Camera alignment kept (no clearly better fit)".to_owned(),
                FitState::Failed(e) => format!("Alignment check failed: {e}"),
            };
            ui.label(egui::RichText::new(status).color(MUTED).size(12.0));
            ui.horizontal(|ui| {
                ui.label("Shift");
                ui.add(
                    egui::DragValue::new(&mut shift.0)
                        .speed(0.5)
                        .range(-MAX_SHIFT..=MAX_SHIFT)
                        .clamp_existing_to_range(false)
                        .prefix("X ")
                        .suffix(" px"),
                );
                ui.add(
                    egui::DragValue::new(&mut shift.1)
                        .speed(0.5)
                        .range(-MAX_SHIFT..=MAX_SHIFT)
                        .clamp_existing_to_range(false)
                        .prefix("Y ")
                        .suffix(" px"),
                );
                if ui.add_enabled(shift != (0.0, 0.0), egui::Button::new("Reset")).clicked() {
                    shift = (0.0, 0.0);
                }
            });
        }

        // Measurement parameters.
        let mut edited: Option<Radiometry> = None;
        let mut reset = false;
        if let Some(r) = t.metadata.radiometry.filter(|_| t.is_radiometric()) {
            section(ui, "Measurement parameters");
            let mut e = r;
            egui::Grid::new("params").num_columns(2).spacing([12.0, 4.0]).show(ui, |ui| {
                ui.label("Emissivity");
                ui.add(egui::DragValue::new(&mut e.emissivity).speed(0.005).range(0.01..=1.0).clamp_existing_to_range(false).fixed_decimals(3));
                ui.end_row();
                // Distance, air and humidity only matter where the file describes the atmosphere.
                let atmosphere = r.models_atmosphere();
                if atmosphere {
                    ui.label("Distance");
                    ui.add(
                        egui::DragValue::new(&mut e.distance_m)
                            .speed(0.05)
                            .range(0.0..=10_000.0)
                            .clamp_existing_to_range(false)
                            .fixed_decimals(2)
                            .suffix(" m"),
                    );
                    ui.end_row();
                }
                temperature_field(ui, "Reflected temperature", &mut e.reflected_c, unit);
                if atmosphere {
                    temperature_field(ui, "Air temperature", &mut e.atmosphere_c, unit);
                    ui.label("Relative humidity");
                    let mut rh = e.humidity * 100.0;
                    if ui
                        .add(
                            egui::DragValue::new(&mut rh).speed(0.5).range(0.0..=100.0).clamp_existing_to_range(false).fixed_decimals(0).suffix(" %"),
                        )
                        .changed()
                    {
                        e.humidity = rh / 100.0;
                    }
                    ui.end_row();
                }
                ui.label("Window transmission");
                ui.add(
                    egui::DragValue::new(&mut e.window_transmission).speed(0.005).range(0.01..=1.0).clamp_existing_to_range(false).fixed_decimals(3),
                );
                ui.end_row();
            });
            if e != r {
                edited = Some(e);
            }
            if doc.file_radiometry.is_some_and(|f| f != r) && ui.button("Reset to the file's values").clicked() {
                reset = true;
            }
        }

        // Camera and file.
        let m = &t.metadata;
        let fields: Vec<(&str, String)> = [
            ("Camera", m.camera_model.clone()),
            ("Serial number", m.camera_serial.clone()),
            ("Part number", m.camera_part_number.clone()),
            ("Software", m.camera_software.clone()),
            ("Lens", m.lens_model.clone()),
            ("Field of view", m.field_of_view_deg.map(|v| format!("{v:.1}°"))),
            ("Captured", m.captured.map(|d| d.format("%Y-%m-%d %H:%M:%S %:z").to_string())),
            ("Camera range", m.camera_range_celsius.map(|(lo, hi)| format!("{} to {}", unit.format(Some(lo)), unit.format(Some(hi))))),
            ("Visible photo", t.visible.as_ref().map(|p| format!("{} × {} px", p.width(), p.height()))),
            ("Camera palette", m.camera_palette.as_ref().map(|p| p.name.clone().unwrap_or_else(|| "unnamed".to_owned()))),
        ]
        .into_iter()
        .filter_map(|(k, v)| v.map(|v| (k, v)))
        .collect();
        if !fields.is_empty() || m.gps.is_some() {
            section(ui, "Camera");
            egui::Grid::new("camera").num_columns(2).spacing([12.0, 4.0]).show(ui, |ui| {
                for (k, v) in &fields {
                    row(ui, k, v);
                }
                if let Some(g) = m.gps {
                    ui.label(egui::RichText::new("Location").color(MUTED));
                    ui.vertical(|ui| {
                        ui.label(format!("{:.5}°, {:.5}°", g.latitude, g.longitude));
                        if let Some(a) = g.altitude_m {
                            ui.label(format!("{a:.0} m above sea level"));
                        }
                        ui.hyperlink_to("Open in map", g.map_url());
                    });
                    ui.end_row();
                }
            });
        }
        if !m.notes.is_empty() {
            section(ui, "Notes");
            for n in &m.notes {
                ui.label(egui::RichText::new(n).color(WARN));
            }
        }
        ui.add_space(8.0);
        ui.label(egui::RichText::new(doc.path.display().to_string()).color(MUTED).size(11.0));

        // Apply changes after drawing (the panel borrowed the document).
        let shown_area = doc.composite.as_ref().and_then(|c| c.thermal).map(|m| m.area);
        let centre = shown_area.map(|[x0, y0, x1, y1]| ((x0 + x1) / 2.0, (y0 + y1) / 2.0));
        let new_radiometry = if reset { doc.file_radiometry } else { edited };
        let mut dirty = false;
        if let Some(doc) = self.doc.as_mut() {
            // Before a removal, while the index still points at the renamed measurement.
            if let Some((i, text)) = renamed {
                self.renaming = None;
                let old = doc.measurements.get(i).map(Measurement::display_label).unwrap_or_default();
                // Esc, an emptied field (its hint shows the old name) or the name as it was changes nothing (a
                // file's names needn't pass the checks).
                if let Some(text) = text.filter(|t| !t.trim().is_empty() && t.trim() != old) {
                    match (measure::rename(&doc.measurements, i, &text), doc.measurements.get_mut(i)) {
                        // "1" typed for Sp1 shows the same: not a rename either.
                        (Ok(label), Some(m)) if (Measurement { label: label.clone(), shape: m.shape }).display_label() != old => {
                            m.label = label;
                            self.status = format!("Renamed {old} to {}", m.display_label());
                        }
                        (Ok(_), _) => {}
                        (Err(e), _) => self.status = format!("Not renamed: {e}"),
                    }
                }
            }
            if let Some(start) = start_rename {
                self.renaming = Some(start);
            }
            if let Some(i) = remove
                && i < doc.measurements.len()
            {
                self.renaming = None;
                let m = doc.measurements.remove(i);
                self.status = format!("Removed {}", m.display_label());
                if matches!(self.gesture, Gesture::Edit(..)) {
                    self.gesture = Gesture::Stale;
                }
            }
            if add_spot && let Some((x, y)) = centre {
                let label = measure::next_label(&doc.measurements, "Sp");
                self.status = format!("Added {label}");
                doc.measurements.push(Measurement { label, shape: Shape::Spot { x, y } });
            }
            // A box half the shown thermal area's width and height, in its middle.
            if add_box
                && let Some([x0, y0, x1, y1]) = shown_area
                && let Some(shape) = measure::box_between(
                    ((3.0 * x0 + x1) / 4.0, (3.0 * y0 + y1) / 4.0),
                    ((x0 + 3.0 * x1) / 4.0 - 1.0, (y0 + 3.0 * y1) / 4.0 - 1.0),
                    doc.t.width(),
                    doc.t.height(),
                )
            {
                let label = measure::next_label(&doc.measurements, "Bx");
                self.status = format!("Added {label}");
                doc.measurements.push(Measurement { label, shape });
            }
            if let Some(r) = new_radiometry {
                doc.t.set_radiometry(r);
                doc.refresh_stats();
                self.status = match r.problem() {
                    None => "Temperatures recomputed".to_owned(),
                    Some(p) => format!("No temperatures: {p}"),
                };
                dirty = true;
            }
        }
        if new_radiometry.is_some() && auto {
            self.auto_range = true;
            self.auto_fit_range();
        }
        self.mark_extremes = mark;
        if smooth != self.interpolate {
            self.interpolate = smooth;
            self.invalidate();
        }
        if auto != self.auto_range || range != self.range {
            self.auto_range = auto;
            self.range = range;
            if auto {
                self.auto_fit_range();
            }
            dirty = true;
        }
        if edges != self.edges || auto_align != self.auto_align || shift != self.shift {
            self.edges = edges;
            self.auto_align = auto_align;
            self.shift = shift;
            dirty = true;
        }
        if dirty {
            self.invalidate();
        }
    }

    fn handle_screenshot(&mut self, ctx: &egui::Context) {
        let Some((path, frames)) = self.screenshot.as_mut() else { return };
        // Wait for a running alignment so the picture is final.
        let busy = self.doc.as_ref().is_some_and(|d| matches!(d.fit, FitState::Running { .. }));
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

impl eframe::App for App {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        // Last-resort guard: a panic while drawing becomes an error message and the window stays open.
        if catch_unwind(AssertUnwindSafe(|| self.frame(ui))).is_err() {
            self.status = "error: internal error while drawing; please report it with the file that caused it".to_owned();
        }
        let ctx = ui.ctx().clone();
        self.handle_screenshot(&ctx);
    }
}

#[allow(clippy::too_many_arguments)] // the view's mapping and clip, passed through from the canvas
fn draw_measurement(
    painter: &egui::Painter,
    m: &Measurement,
    reading: Option<measure::Reading>,
    unit: Unit,
    to_screen: &impl Fn(f32, f32) -> Option<Pos2>,
    shown: &impl Fn(f32, f32) -> bool,
    clip: Rect,
    highlight: bool,
) {
    let white = Stroke::new(1.5, if highlight { ACCENT } else { Color32::WHITE });
    let shadow = Stroke::new(3.5, Color32::from_black_alpha(140));
    let name = m.display_label();
    match m.shape {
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
                    painter.rect_filled(Rect::from_center_size(c, vec2(6.0, 6.0)), 1.0, ACCENT);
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
            painter.add(egui::Shape::line(pts.clone(), shadow));
            painter.add(egui::Shape::line(pts, white));
            tag(painter, r.left_top(), &format!("{name}  max {}", unit.format(reading.map(|r| r.max))), TEXT, clip);
        }
        Shape::Line { x1, y1, x2, y2 } => {
            let (Some(a), Some(b)) = (to_screen(x1, y1), to_screen(x2, y2)) else { return };
            painter.line_segment([a, b], shadow);
            painter.line_segment([a, b], white);
            tag(painter, b + vec2(6.0, 0.0), &format!("{name}  max {}", unit.format(reading.map(|r| r.max))), TEXT, clip);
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
    let g1 = painter.layout_no_wrap(name.to_owned(), FontId::proportional(12.0), MUTED);
    let g2 = painter.layout_no_wrap(value.to_owned(), FontId::proportional(13.0), TEXT);
    vec2(g1.size().x.max(g2.size().x), g1.size().y + g2.size().y) + vec2(10.0, 6.0)
}

/// Name (small, muted) above a value, on a dark background, with its top-left corner at `min`.
fn two_line_label(painter: &egui::Painter, min: Pos2, name: &str, value: &str) {
    let g1 = painter.layout_no_wrap(name.to_owned(), FontId::proportional(12.0), MUTED);
    let g2 = painter.layout_no_wrap(value.to_owned(), FontId::proportional(13.0), TEXT);
    let size = vec2(g1.size().x.max(g2.size().x), g1.size().y + g2.size().y) + vec2(10.0, 6.0);
    painter.rect_filled(Rect::from_min_size(min, size), 4.0, Color32::from_black_alpha(190));
    let h1 = g1.size().y;
    painter.galley(min + vec2(5.0, 3.0), g1, MUTED);
    painter.galley(min + vec2(5.0, 3.0 + h1), g2, TEXT);
}

fn section(ui: &mut egui::Ui, title: &str) {
    ui.add_space(10.0);
    ui.label(egui::RichText::new(title).strong().color(ACCENT));
    ui.add_space(2.0);
}

fn row(ui: &mut egui::Ui, key: &str, value: &str) {
    ui.label(egui::RichText::new(key).color(MUTED));
    ui.label(value);
    ui.end_row();
}

fn temperature_field(ui: &mut egui::Ui, label: &str, celsius: &mut f64, unit: Unit) {
    ui.label(label);
    #[allow(clippy::cast_possible_truncation)] // display precision
    let mut v = f64::from(unit.from_celsius(*celsius as f32));
    if ui.add(egui::DragValue::new(&mut v).speed(0.1).fixed_decimals(1).suffix(format!(" {}", unit.symbol()))).changed() {
        #[allow(clippy::cast_possible_truncation)]
        let c = f64::from(unit.to_celsius(v as f32));
        *celsius = c;
    }
    ui.end_row();
}

fn colorbar(ui: &mut egui::Ui, lut: &palette::Lut, lo: String, hi: String) {
    ui.add_space(4.0);
    let width = ui.available_width().max(40.0);
    let (rect, _) = ui.allocate_exact_size(vec2(width, 14.0), Sense::hover());
    let steps = 128usize;
    for i in 0..steps {
        let t0 = i as f32 / steps as f32;
        let t1 = (i + 1) as f32 / steps as f32;
        let [r, g, b] = lut.get(i * 256 / steps).copied().unwrap_or([0, 0, 0]);
        let seg = Rect::from_min_max(pos2(rect.left() + rect.width() * t0, rect.top()), pos2(rect.left() + rect.width() * t1 + 0.5, rect.bottom()));
        ui.painter().rect_filled(seg, 0.0, Color32::from_rgb(r, g, b));
    }
    ui.horizontal(|ui| {
        ui.label(egui::RichText::new(lo).color(MUTED).size(12.0));
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| ui.label(egui::RichText::new(hi).color(MUTED).size(12.0)));
    });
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

fn file_name(path: &Path) -> String {
    path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| path.display().to_string())
}

/// Files checked at most per arrow-key search, so a folder full of other images ends a search in bounded time.
const MAX_CHECKS: usize = 1000;
/// Files that look like thermograms but fail to open, at most per search (each costs a full read).
const MAX_FAILED_OPENS: usize = 20;

/// A running arrow-key search (see [`search_folder`]).
struct Search {
    delta: isize,
    cancel: Arc<AtomicBool>,
    rx: mpsc::Receiver<Found>,
}

/// Outcome of a folder search.
enum Found {
    /// A thermogram, already loaded.
    Opened { path: PathBuf, t: Box<Thermogram>, folder: Vec<PathBuf>, skipped: usize },
    /// The search stopped at its limit after `last`; the next press continues there.
    Limit { last: PathBuf, folder: Vec<PathBuf>, checked: usize, skipped: usize },
    /// No further thermogram in that direction.
    End { folder: Vec<PathBuf>, skipped: usize },
    /// The folder could not be listed, or the search was cancelled or stopped.
    Failed(String),
}

/// Lists the folder of `current` and looks for the next thermogram in direction `delta`, continuing after `resume`
/// (the last file a limited search checked) if given. Runs off the UI thread.
fn search_folder(current: &Path, resume: Option<&Path>, delta: isize, cancel: &AtomicBool) -> Found {
    let folder = match list_folder(current) {
        Ok(f) => f,
        Err(e) => return Found::Failed(format!("cannot read the folder: {e}")),
    };
    let start = match resume {
        // Files before `at` sort before `last`; `last` itself is at `at` if it still exists.
        Some(last) => {
            let at = folder.partition_point(|p| p.as_path() < last);
            if delta < 0 || folder.get(at).map(PathBuf::as_path) != Some(last) { at } else { at.saturating_add(1) }
        }
        None => match folder.iter().position(|p| p == current) {
            Some(i) if delta < 0 => i,
            Some(i) => i.saturating_add(1),
            None => return Found::End { folder, skipped: 0 },
        },
    };
    let candidates: Vec<PathBuf> = if delta < 0 {
        folder.get(..start).unwrap_or_default().iter().rev().cloned().collect()
    } else {
        folder.get(start..).unwrap_or_default().to_vec()
    };
    let total = candidates.len();
    let mut skipped = 0usize;
    for (i, path) in candidates.into_iter().enumerate() {
        if cancel.load(Ordering::Relaxed) {
            return Found::Failed("folder search cancelled".to_owned());
        }
        // Ordinary images (and files gone since listing) are passed over quietly.
        if planck_thermogram::probe(&path) {
            match Thermogram::open(&path) {
                Ok(t) => return Found::Opened { path, t: Box::new(t), folder, skipped },
                Err(_) => skipped += 1,
            }
        }
        let checked = i + 1;
        if (checked == MAX_CHECKS || skipped == MAX_FAILED_OPENS) && checked < total {
            return Found::Limit { last: path, folder, checked, skipped };
        }
    }
    Found::End { folder, skipped }
}

/// Files next to `path` with an extension planck opens, sorted by name, always including `path`. Reads only the
/// directory; whether a file is a thermogram is checked when the arrow keys reach it.
fn list_folder(path: &Path) -> std::io::Result<Vec<PathBuf>> {
    let dir = match path.parent() {
        Some(d) if !d.as_os_str().is_empty() => d,
        _ => Path::new("."),
    };
    let mut files: Vec<PathBuf> = std::fs::read_dir(dir)?
        .filter_map(Result::ok)
        .filter(|e| e.file_type().is_ok_and(|t| !t.is_dir()))
        .map(|e| e.path())
        .filter(|p| p.extension().and_then(|e| e.to_str()).is_some_and(|e| EXTENSIONS.contains(&e.to_ascii_lowercase().as_str())))
        .map(|p| if p.file_name() == path.file_name() { path.to_path_buf() } else { p })
        .collect();
    if !files.iter().any(|p| p == path) {
        files.push(path.to_path_buf());
    }
    files.sort();
    Ok(files)
}

/// [`list_folder`], or just `path` if the folder cannot be read.
fn folder_of(path: &Path) -> Vec<PathBuf> {
    list_folder(path).unwrap_or_else(|_| vec![path.to_path_buf()])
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

fn apply_theme(ctx: &egui::Context) {
    ctx.all_styles_mut(|style| {
        style.spacing.item_spacing = vec2(8.0, 6.0);
        style.spacing.button_padding = vec2(10.0, 4.0);
        style.spacing.interact_size.y = 24.0;
        let v = &mut style.visuals;
        v.dark_mode = true;
        v.panel_fill = BG;
        v.window_fill = CARD;
        v.extreme_bg_color = Color32::from_rgb(0x11, 0x13, 0x16);
        v.faint_bg_color = CARD;
        v.selection.bg_fill = ACCENT.gamma_multiply(0.35);
        v.selection.stroke = Stroke::new(1.0, ACCENT);
        v.hyperlink_color = ACCENT;
        v.override_text_color = Some(TEXT);
        for w in [&mut v.widgets.inactive, &mut v.widgets.hovered, &mut v.widgets.active, &mut v.widgets.open] {
            w.corner_radius = egui::CornerRadius::same(6);
        }
    });
}
