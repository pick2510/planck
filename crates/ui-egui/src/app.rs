//! The viewer window. What it shows and changes lives in the engine's [`Session`]; buttons, keys and menus run
//! its commands by id. This file holds only what is about the screen: zoom, pan, gestures, the texture.

use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use eframe::egui::{self, Align2, Color32, FontId, Pos2, Rect, Sense, Stroke, TextureHandle, ThemePreference, Vec2, pos2, vec2};
use planck_engine::cmd::{mode_id, palette_id, unit_id};
use planck_engine::{FitStatus, Prefs, Session, TemperatureFormat, View};
use planck_thermogram::compose::{Composite, Mode};
use planck_thermogram::measure::{self, Measurement, Shape};
use planck_thermogram::{EXTENSIONS, Palette, Radiometry, Unit, palette};
use serde_json::{Value, json};

use crate::theme;

/// Colours drawn on the image itself, the same in both themes: light text on dark label backgrounds, the accent for
/// the measurement being edited, red and blue for the hottest and coldest pixel.
const ON_IMAGE_TEXT: Color32 = Color32::from_rgb(0xec, 0xe7, 0xe1);
const ON_IMAGE_MUTED: Color32 = Color32::from_rgb(0xa3, 0x9c, 0x93);
const MARK: Color32 = Color32::from_rgb(0xff, 0x9a, 0x3c);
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
    session: Session,
    /// The session's file generation the screen state below belongs to.
    generation: u64,
    /// A text field or popup had the keyboard at the end of the last frame.
    keyboard_busy: bool,
    fit_view: bool,
    zoom: f32,
    pan: Vec2,
    gesture: Gesture,
    /// The measurement whose name is being edited in the side panel, and the text typed so far.
    renaming: Option<(usize, String)>,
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
    prefs_path: Option<PathBuf>,
}

/// The viewer's own commands, about the window rather than the file (the engine's are in
/// [`planck_engine::commands`]): id and parameters.
pub const UI_COMMANDS: &[(&str, &str)] = &[("ui.theme", "mode: \"system\" | \"light\" | \"dark\" (saved for the next start)")];

/// Options for the window from the command line.
pub struct Start {
    pub file: Option<PathBuf>,
    pub screenshot: Option<PathBuf>,
    pub mode: Mode,
    pub edges: f32,
    pub palette: Palette,
    pub interpolate: bool,
    /// A theme for this run only; otherwise the saved one, or the system's.
    pub theme: Option<ThemePreference>,
    /// The settings file; `None` reads and writes none.
    pub prefs: Option<PathBuf>,
}

impl Default for Start {
    fn default() -> Self {
        Self { file: None, screenshot: None, mode: Mode::Thermal, edges: 0.0, palette: Palette::Camera, interpolate: false, theme: None, prefs: None }
    }
}

impl App {
    pub fn new(start: Start) -> Self {
        let view = View { mode: start.mode, edges: start.edges, palette: start.palette, interpolate: start.interpolate, ..View::default() };
        let mut session = Session::new(view);
        session.status = "Open a thermogram (Ctrl+O) or drop one on the window".to_owned();
        let mut app = Self {
            session,
            generation: 0,
            keyboard_busy: false,
            fit_view: true,
            zoom: 1.0,
            pan: Vec2::ZERO,
            gesture: Gesture::None,
            renaming: None,
            texture: None,
            previous_width: None,
            screenshot: start.screenshot.map(|p| (p, 0)),
            shot_done: Arc::new(AtomicBool::new(false)),
            theme: start
                .theme
                .or_else(|| start.prefs.as_deref().and_then(|p| Prefs::load(p).theme).and_then(|t| theme::parse_choice(&t)))
                .unwrap_or(ThemePreference::System),
            themed: false,
            prefs_path: start.prefs,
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
        let r = self.session.run(id, params);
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
        match id {
            "ui.theme" => {
                if let Some(k) = p.keys().find(|k| k.as_str() != "mode") {
                    return Err(format!("unknown parameter {k:?} (ui.theme takes mode)"));
                }
                let mode = p.get("mode").and_then(Value::as_str).ok_or("mode: system, light or dark")?;
                let choice = theme::parse_choice(mode).ok_or_else(|| format!("unknown theme {mode:?} (use system, light or dark)"))?;
                self.set_theme(choice)
            }
            _ => Err(format!("unknown command {id:?}")),
        }
    }

    /// Shows and saves a theme choice.
    fn set_theme(&mut self, choice: ThemePreference) -> Result<String, String> {
        self.theme = choice;
        self.themed = false;
        if let Some(path) = &self.prefs_path {
            let mut prefs = Prefs::load(path);
            prefs.theme = Some(theme::choice_id(choice).to_owned());
            prefs.save(path).map_err(|e| format!("theme not saved: {e}"))?;
        }
        Ok(String::new())
    }

    /// Opens a file as the Open dialog does (the folder is listed for ← and →).
    pub fn open_path(&mut self, path: &Path) {
        self.open(path);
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
    pub fn busy(&self) -> bool {
        self.session.searching().is_some() || self.session.fit_status() == FitStatus::Running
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

    /// Runs a command by id; its outcome goes to the status bar.
    fn run(&mut self, id: &str, params: &Value) -> bool {
        let ok = self.session.run_reported(id, params);
        self.follow_session();
        ok
    }

    /// Opens a file. Paths go to the engine directly, not through a command's JSON: a file name need not be valid
    /// UTF-8.
    fn open(&mut self, path: &Path) {
        if let Err(e) = self.session.open(path, true).map(|msg| self.session.status = msg) {
            self.session.status = format!("error: {}: {e}", planck_engine::file_name(path));
        }
        self.follow_session();
    }

    /// Saves the picture or the temperatures (`format`), with the outcome in the status bar.
    fn export(&mut self, path: &Path, temperatures: Option<TemperatureFormat>) {
        let r = match temperatures {
            None => self.session.export_render(path),
            Some(f) => self.session.export_temperatures(path, Some(f)),
        };
        self.session.status = r.unwrap_or_else(|e| format!("error: {e}"));
    }

    /// Screen state that belonged to the previous file is dropped when another one opens.
    fn follow_session(&mut self) {
        if self.session.generation() != self.generation {
            self.generation = self.session.generation();
            self.renaming = None;
            self.gesture = match self.gesture {
                Gesture::Edit(..) => Gesture::Stale,
                g => g,
            };
            self.fit_view = true;
        }
    }

    fn set_mode(&mut self, mode: Mode) {
        if self.session.mode_available(mode).is_ok() && mode != self.view().mode && self.run("view.mode", &json!({ "mode": mode_id(mode) })) {
            self.fit_view = true;
        }
    }

    fn ensure_picture(&mut self, ctx: &egui::Context) {
        let fresh = match self.session.update_picture() {
            Ok(fresh) => fresh,
            Err(e) => {
                self.session.status = format!("error: {e}");
                self.fit_view = true;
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
        self.handle_input(&ctx);
        if self.session.poll() {
            ctx.request_repaint_after(std::time::Duration::from_millis(50));
        }
        self.follow_session();
        self.ensure_picture(&ctx);
        self.top_bar(root);
        self.status_bar(root);
        if self.session.doc().is_some() {
            egui::Panel::right("side")
                .resizable(true)
                .default_size(320.0)
                .frame(egui::Frame::new().fill(t.panel).inner_margin(egui::Margin::symmetric(12, 10)))
                .show(root, |ui| {
                    egui::ScrollArea::vertical().show(ui, |ui| self.side_panel(ui));
                });
        }
        egui::CentralPanel::default().frame(egui::Frame::new().fill(t.canvas)).show(root, |ui| self.canvas(ui));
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
            self.open(&path);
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
        if escape && !self.keyboard_busy && self.session.searching().is_some() {
            self.run("file.stopSearch", &Value::Null);
        }
        if smooth {
            self.run("view.smooth", &Value::Null);
        }
        if open {
            self.open_dialog();
        }
        if prev && self.session.doc().is_some() {
            self.run("file.previous", &Value::Null);
        }
        if next && self.session.doc().is_some() {
            self.run("file.next", &Value::Null);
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
        if let Some(dir) = self.session.doc().and_then(|d| d.path.parent()) {
            dialog = dialog.set_directory(dir);
        }
        if let Some(path) = dialog.pick_file() {
            self.open(&path);
        }
    }

    fn top_bar(&mut self, root: &mut egui::Ui) {
        let t = theme::tokens(root.ctx());
        egui::Panel::top("top").frame(egui::Frame::new().fill(t.bar).inner_margin(egui::Margin::symmetric(12, 8))).show(root, |ui| {
            ui.horizontal(|ui| {
                ui.label(egui::RichText::new("planck").strong().size(16.0).color(t.accent));
                ui.add_space(10.0);
                if ui.button("Open…").on_hover_text("Ctrl+O").clicked() {
                    self.open_dialog();
                }
                // Always enabled with a file open: the press lists the folder again, so new files are found.
                let has_doc = self.session.doc().is_some();
                if ui.add_enabled(has_doc, egui::Button::new("◀")).on_hover_text("Previous file (←)").clicked() {
                    self.run("file.previous", &Value::Null);
                }
                if ui.add_enabled(has_doc, egui::Button::new("▶")).on_hover_text("Next file (→)").clicked() {
                    self.run("file.next", &Value::Null);
                }
                if let (Some(doc), Some((i, count))) = (self.session.doc(), self.session.position()) {
                    ui.label(egui::RichText::new(planck_engine::file_name(&doc.path)).strong());
                    ui.label(egui::RichText::new(format!("{} / {count}", i.saturating_add(1))).color(t.muted))
                        .on_hover_text("Position among the folder's files with thermogram extensions; ←/→ skip ordinary images");
                }
                ui.separator();

                for (mode, key) in [(Mode::Thermal, "T"), (Mode::Overlay, "O"), (Mode::Visible, "V")] {
                    let available = self.session.mode_available(mode);
                    let r = ui
                        .add_enabled(available.is_ok(), egui::Button::selectable(self.view().mode == mode, mode.label()))
                        .on_hover_text(key)
                        .on_disabled_hover_text(available.err().unwrap_or_default());
                    if r.clicked() {
                        self.set_mode(mode);
                    }
                }
                ui.separator();

                let mut chosen = self.view().palette;
                let camera_name = self.session.doc().and_then(|d| d.t.metadata.camera_palette.as_ref().and_then(|p| p.name.clone()));
                let label = |p: Palette| match (p, &camera_name) {
                    (Palette::Camera, Some(n)) => format!("Camera ({n})"),
                    _ => p.label().to_owned(),
                };
                let r = egui::ComboBox::from_id_salt("palette").selected_text(label(chosen)).width(130.0).show_ui(ui, |ui| {
                    for p in Palette::ALL {
                        ui.selectable_value(&mut chosen, p, label(p));
                    }
                });
                named(r.response, "Palette");
                if chosen != self.view().palette {
                    self.run("view.palette", &json!({ "palette": palette_id(chosen) }));
                }
                let mut unit = self.view().unit;
                let r = egui::ComboBox::from_id_salt("unit").selected_text(unit.symbol()).width(52.0).show_ui(ui, |ui| {
                    for u in Unit::ALL {
                        ui.selectable_value(&mut unit, u, u.symbol());
                    }
                });
                named(r.response, "Unit");
                if unit != self.view().unit {
                    self.run("view.unit", &json!({ "unit": unit_id(unit) }));
                }
                ui.separator();
                if ui.button("Fit").on_hover_text("Fit the image to the window (F)").clicked() {
                    self.fit_view = true;
                }
                ui.add_enabled_ui(self.session.doc().is_some(), |ui| {
                    ui.menu_button("Export", |ui| self.export_menu(ui));
                });
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let mut choice = self.theme;
                    let name = |p: ThemePreference| match p {
                        ThemePreference::System => "System theme",
                        ThemePreference::Light => "Light",
                        ThemePreference::Dark => "Dark",
                    };
                    let r = egui::ComboBox::from_id_salt("theme").selected_text(name(choice)).width(110.0).show_ui(ui, |ui| {
                        for p in [ThemePreference::System, ThemePreference::Light, ThemePreference::Dark] {
                            ui.selectable_value(&mut choice, p, name(p));
                        }
                    });
                    named(r.response, "Theme");
                    if choice != self.theme {
                        self.run_ui("ui.theme", &json!({ "mode": theme::choice_id(choice) }));
                    }
                });
            });
        });
    }

    fn export_menu(&mut self, ui: &mut egui::Ui) {
        let Some(doc) = self.session.doc() else { return };
        let stem = doc.path.file_stem().and_then(|s| s.to_str()).unwrap_or("thermogram").to_owned();
        let dir = doc.path.parent().map(Path::to_path_buf);
        let ask = |name: String, label: &str, ext: &[&str]| {
            let mut d = rfd::FileDialog::new().set_file_name(name).add_filter(label, ext);
            if let Some(dir) = &dir {
                d = d.set_directory(dir);
            }
            d.save_file()
        };
        let mut chosen: Option<(Option<TemperatureFormat>, PathBuf)> = None;
        let shown = doc.composite().is_some();
        for (label, ext, kind) in [("Save render as PNG…", "png", "PNG image"), ("Save render as JPEG…", "jpg", "JPEG image")] {
            if ui.add_enabled(shown, egui::Button::new(label)).on_hover_text("Saves what the view shows").clicked() {
                ui.close();
                chosen = ask(format!("{stem}-render.{ext}"), kind, &[ext]).map(|p| (None, p));
            }
        }
        ui.separator();
        if ui.button("Temperatures as TIFF (°C)…").clicked() {
            ui.close();
            chosen = ask(format!("{stem}.tiff"), "TIFF image", &["tif", "tiff"]).map(|p| (Some(TemperatureFormat::Tiff), p));
        }
        if ui.button("Temperatures as 16-bit PNG (centikelvin)…").clicked() {
            ui.close();
            chosen = ask(format!("{stem}-ck.png"), "PNG image", &["png"]).map(|p| (Some(TemperatureFormat::Png16), p));
        }
        // The engine refuses to write over the thermogram being viewed. The format is the menu item's, whatever
        // the name typed.
        if let Some((format, path)) = chosen {
            self.export(&path, format);
        }
    }

    fn status_bar(&mut self, root: &mut egui::Ui) {
        let t = theme::tokens(root.ctx());
        egui::Panel::bottom("status").frame(egui::Frame::new().fill(t.bar).inner_margin(egui::Margin::symmetric(12, 4))).show(root, |ui| {
            ui.horizontal(|ui| {
                // Key hints first, from the right, so the status (cut off if long) never runs under them.
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.label(
                        egui::RichText::new(
                            "Scroll: zoom · Drag: pan or move · Shift+drag: draw a box · Double-click: add spot · F: fit · ←/→: files · I: smooth",
                        )
                        .color(t.muted)
                        .size(12.0),
                    );
                    ui.add_space(16.0);
                    ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                        if self.session.searching().is_some() {
                            ui.spinner();
                            ui.label(egui::RichText::new("Searching the folder… (Esc: stop)").color(t.muted));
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
        let response = ui.allocate_rect(area, Sense::click_and_drag());
        let painter = ui.painter_at(area);
        let view = *self.session.view();
        let unit = view.unit;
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
        if view.mark_extremes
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
                tag(&painter, pos + vec2(16.0, -12.0), &label, ON_IMAGE_TEXT, area);
                ui.ctx().set_cursor_icon(egui::CursorIcon::Crosshair);
            }
        }

        // Apply edits after drawing (the document was borrowed). A drag moves the shape directly; adding runs the
        // command.
        if let Some((i, shape)) = edited {
            let _ = self.session.drag_shape(i, shape);
        }
        if let Some((x, y)) = added {
            self.run("measure.add", &json!({ "items": [{ "shape": [x, y] }] }));
        }
        if let Some(p) = new_box
            && let Some(Shape::Area { x, y, w, h }) = self.session.doc().and_then(|d| measure::box_between(p, p, d.t.width(), d.t.height()))
            && self.run("measure.add", &json!({ "items": [{ "shape": [x, y, w, h] }] }))
        {
            // The pointer drags the far corner; the pixel where the drag began stays.
            let anchor = (p.0.floor() + 0.5, p.1.floor() + 0.5);
            let last = self.session.doc().map_or(0, |d| d.measurements.len().saturating_sub(1));
            self.gesture = Gesture::Edit(last, Handle::Corner { anchor, dx: 0.0, dy: 0.0 });
        }
    }

    fn side_panel(&mut self, ui: &mut egui::Ui) {
        let tk = theme::tokens(ui.ctx());
        let view = *self.session.view();
        let unit = view.unit;
        let fit_status = self.session.fit_status();
        let can_add = self.session.disabled_reason("measure.addSpot").is_none();
        let Some(doc) = self.session.doc() else { return };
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
        let mut mark = view.mark_extremes;
        ui.checkbox(&mut mark, "Mark hottest and coldest pixel");
        let mut smooth = view.interpolate;
        ui.checkbox(&mut smooth, "Smooth between pixels").on_hover_text("Off: every thermal pixel shows as a block (I)");

        section(ui, "Temperature range");
        let mut auto = view.auto_range;
        let mut range = view.range;
        ui.checkbox(&mut auto, "Fit to image");
        ui.horizontal(|ui| {
            let mut lo = unit.from_celsius(range.0);
            let mut hi = unit.from_celsius(range.1);
            let suffix = format!(" {}", unit.symbol());
            let a = named(ui.add(egui::DragValue::new(&mut lo).speed(0.1).fixed_decimals(1).suffix(suffix.clone())), "Range low");
            ui.label("to");
            let b = named(ui.add(egui::DragValue::new(&mut hi).speed(0.1).fixed_decimals(1).suffix(suffix)), "Range high");
            if a.changed() || b.changed() {
                range = (unit.to_celsius(lo), unit.to_celsius(hi));
                auto = false;
            }
        });
        colorbar(ui, &view.palette.lut_for(t), unit.format(Some(range.0)), unit.format(Some(range.1)));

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
            ui.label(egui::RichText::new("No measurements").color(tk.muted));
        }
        ui.horizontal(|ui| {
            let off = planck_engine::NOT_ON_THERMAL;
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
        let mut edges = view.edges;
        let mut auto_align = view.auto_align;
        let mut shift = view.shift;
        if doc.stored_geometry.is_some() {
            section(ui, "Photo");
            ui.add_enabled_ui(view.mode != Mode::Visible, |ui| {
                ui.horizontal(|ui| {
                    let l = ui.label("Edges");
                    let mut pct = edges * 100.0;
                    // The value field beside the slider is its own, so that it can be named too.
                    let a = ui.add(egui::Slider::new(&mut pct, 0.0..=100.0).show_value(false)).labelled_by(l.id);
                    let b = named(ui.add(egui::DragValue::new(&mut pct).range(0.0..=100.0).suffix(" %").fixed_decimals(0)), "Edges %");
                    if a.changed() || b.changed() {
                        edges = pct / 100.0;
                    }
                });
            });
            ui.checkbox(&mut auto_align, "Correct parallax automatically");
            let status = match &fit_status {
                FitStatus::NotNeeded => "Alignment is checked when Overlay or edges are used".to_owned(),
                FitStatus::Running => "Checking alignment…".to_owned(),
                FitStatus::Done(f) if f.is_improvement() => {
                    format!("Corrected for parallax (edge agreement {:.2} → {:.2})", f.stored_score, f.score)
                }
                FitStatus::Done(_) => "Camera alignment kept (no clearly better fit)".to_owned(),
                FitStatus::Failed(e) => format!("Alignment check failed: {e}"),
            };
            ui.label(egui::RichText::new(status).color(tk.muted).size(12.0));
            ui.horizontal(|ui| {
                ui.label("Shift");
                named(
                    ui.add(
                        egui::DragValue::new(&mut shift.0)
                            .speed(0.5)
                            .range(-MAX_SHIFT..=MAX_SHIFT)
                            .clamp_existing_to_range(false)
                            .prefix("X ")
                            .suffix(" px"),
                    ),
                    "Shift X",
                );
                named(
                    ui.add(
                        egui::DragValue::new(&mut shift.1)
                            .speed(0.5)
                            .range(-MAX_SHIFT..=MAX_SHIFT)
                            .clamp_existing_to_range(false)
                            .prefix("Y ")
                            .suffix(" px"),
                    ),
                    "Shift Y",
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
                let l = ui.label("Emissivity");
                ui.add(egui::DragValue::new(&mut e.emissivity).speed(0.005).range(0.01..=1.0).clamp_existing_to_range(false).fixed_decimals(3))
                    .labelled_by(l.id);
                ui.end_row();
                // Distance, air and humidity only matter where the file describes the atmosphere.
                let atmosphere = r.models_atmosphere();
                if atmosphere {
                    let l = ui.label("Distance");
                    ui.add(
                        egui::DragValue::new(&mut e.distance_m)
                            .speed(0.05)
                            .range(0.0..=10_000.0)
                            .clamp_existing_to_range(false)
                            .fixed_decimals(2)
                            .suffix(" m"),
                    )
                    .labelled_by(l.id);
                    ui.end_row();
                }
                temperature_field(ui, "Reflected temperature", &mut e.reflected_c, unit);
                if atmosphere {
                    temperature_field(ui, "Air temperature", &mut e.atmosphere_c, unit);
                    let l = ui.label("Relative humidity");
                    let mut rh = e.humidity * 100.0;
                    if ui
                        .add(
                            egui::DragValue::new(&mut rh).speed(0.5).range(0.0..=100.0).clamp_existing_to_range(false).fixed_decimals(0).suffix(" %"),
                        )
                        .labelled_by(l.id)
                        .changed()
                    {
                        e.humidity = rh / 100.0;
                    }
                    ui.end_row();
                }
                let l = ui.label("Window transmission");
                ui.add(
                    egui::DragValue::new(&mut e.window_transmission).speed(0.005).range(0.01..=1.0).clamp_existing_to_range(false).fixed_decimals(3),
                )
                .labelled_by(l.id);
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
                    ui.label(egui::RichText::new("Location").color(tk.muted));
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
                ui.label(egui::RichText::new(n).color(tk.warn));
            }
        }
        ui.add_space(8.0);
        ui.label(egui::RichText::new(doc.path.display().to_string()).color(tk.muted).size(11.0));

        // Apply changes after drawing (the panel borrowed the document), as commands.
        // Before a removal, while the index still points at the renamed measurement.
        if let Some((i, text)) = renamed {
            self.renaming = None;
            let old = self.session.doc().and_then(|d| d.measurements.get(i)).map(Measurement::display_label).unwrap_or_default();
            // Esc, an emptied field (its hint shows the old name) or the name as it was changes nothing (a file's
            // names needn't pass the checks).
            if let Some(text) = text.filter(|t| !t.trim().is_empty() && t.trim() != old) {
                self.session.status = match self.session.run("measure.rename", &json!({ "index": i, "to": text })) {
                    Ok(msg) => msg,
                    Err(e) => format!("Not renamed: {e}"),
                };
            }
        }
        if let Some(start) = start_rename {
            self.renaming = Some(start);
        }
        if let Some(i) = remove
            && self.run("measure.remove", &json!({ "index": i }))
        {
            self.renaming = None;
            if matches!(self.gesture, Gesture::Edit(..)) {
                self.gesture = Gesture::Stale;
            }
        }
        if add_spot {
            self.run("measure.addSpot", &Value::Null);
        }
        if add_box {
            self.run("measure.addBox", &Value::Null);
        }
        if reset {
            self.run("params.reset", &Value::Null);
        } else if let (Some(new), Some(old)) = (edited, self.session.doc().and_then(|d| d.t.metadata.radiometry)) {
            self.run("params.set", &params_change(&old, &new));
        }
        if mark != view.mark_extremes {
            self.run("view.markExtremes", &json!({ "on": mark }));
        }
        if smooth != view.interpolate {
            self.run("view.smooth", &json!({ "on": smooth }));
        }
        if auto && !view.auto_range {
            self.run("range.fit", &Value::Null);
        } else if (range != view.range || (!auto && view.auto_range)) && (range.1 - range.0).abs() > f32::EPSILON {
            // An empty range (one field dragged onto the other) is passed over; the drag goes on past it.
            self.run("range.set", &json!({ "low": range.0, "high": range.1 }));
        }
        if edges != view.edges {
            self.run("view.edges", &json!({ "percent": edges * 100.0 }));
        }
        if auto_align != view.auto_align {
            self.run("align.auto", &json!({ "on": auto_align }));
        }
        if shift != view.shift {
            self.run("align.shift", &json!({ "x": shift.0, "y": shift.1 }));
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
    let white = Stroke::new(1.5, if highlight { MARK } else { Color32::WHITE });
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
            painter.add(egui::Shape::line(pts.clone(), shadow));
            painter.add(egui::Shape::line(pts, white));
            tag(painter, r.left_top(), &format!("{name}  max {}", unit.format(reading.map(|r| r.max))), ON_IMAGE_TEXT, clip);
        }
        Shape::Line { x1, y1, x2, y2 } => {
            let (Some(a), Some(b)) = (to_screen(x1, y1), to_screen(x2, y2)) else { return };
            painter.line_segment([a, b], shadow);
            painter.line_segment([a, b], white);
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

fn section(ui: &mut egui::Ui, title: &str) {
    ui.add_space(10.0);
    ui.label(egui::RichText::new(title).strong().color(theme::tokens(ui.ctx()).accent));
    ui.add_space(2.0);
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

fn temperature_field(ui: &mut egui::Ui, label: &str, celsius: &mut f64, unit: Unit) {
    let l = ui.label(label);
    #[allow(clippy::cast_possible_truncation)] // display precision
    let mut v = f64::from(unit.from_celsius(*celsius as f32));
    if ui.add(egui::DragValue::new(&mut v).speed(0.1).fixed_decimals(1).suffix(format!(" {}", unit.symbol()))).labelled_by(l.id).changed() {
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
    // An outline, so a palette's pale end stays visible on a light panel.
    ui.painter().rect_stroke(rect, 0.0, Stroke::new(1.0, theme::tokens(ui.ctx()).border), egui::StrokeKind::Outside);
    ui.horizontal(|ui| {
        ui.label(egui::RichText::new(lo).color(theme::tokens(ui.ctx()).muted).size(12.0));
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            ui.label(egui::RichText::new(hi).color(theme::tokens(ui.ctx()).muted).size(12.0))
        });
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
