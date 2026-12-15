//! The window's top: a header (name, quick access, the file, the ribbon's chevron), the tab strip and the ribbon
//! of the chosen tab. Every control runs a command by id; its hover text and the reason it is disabled come from
//! the command.

use eframe::egui::{self, Sense, ThemePreference, vec2};
use planck_engine::cmd::{self, palette_id, unit_id};
use planck_thermogram::compose::Mode;
use planck_thermogram::{Palette, Unit};
use serde_json::{Value, json};

use super::{App, Card, Export, ExportFormat, MAX_SHIFT, Project, Tab, UI_COMMANDS, named};
use crate::icons::{self, Icon, IconColors};
use crate::theme;
use crate::widgets::{self, Look};

/// The size of a ribbon control.
#[derive(Clone, Copy)]
pub(super) enum Size {
    Big,
    Small,
    Icon,
}

/// `Mod+O` → `Ctrl+O`, `ArrowLeft` → `←`.
pub(super) fn key_label(shortcut: &str) -> String {
    let mod_key = if cfg!(target_os = "macos") { "Cmd" } else { "Ctrl" };
    shortcut
        .replace("Mod", mod_key)
        .replace("ArrowLeft", "←")
        .replace("ArrowRight", "→")
        .replace("Escape", "Esc")
        .replace("Plus", "+")
        .replace("Minus", "−")
}

impl App {
    /// A control's hover text: its label (a big button's two lines joined) and its command's shortcut.
    pub(super) fn hint(id: &str, label: &str) -> String {
        let shortcut = match (id, label) {
            // One command, three keys.
            ("view.mode", "Thermal") => Some("T"),
            ("view.mode", "Overlay") => Some("O"),
            ("view.mode", "Visible photo") => Some("V"),
            // The same command with a path, from a dialog.
            ("analysis.save", "Save analysis as…") => Some("Mod+Shift+S"),
            _ => cmd::find(id).map(|c| c.shortcut).or_else(|| UI_COMMANDS.iter().find(|c| c.id == id).map(|c| c.shortcut)).flatten(),
        };
        let name = label.replace('\n', " ");
        match shortcut {
            Some(s) => format!("{name} ({})", key_label(s)),
            None => name,
        }
    }

    /// Notes that a control for command `id` is shown where the ribbon is drawing now.
    pub(super) fn record(&mut self, id: &'static str) {
        self.ribbon_ids.push((self.place.clone(), id));
    }

    /// A captioned group of the current tab; its controls are recorded as "Tab › Caption".
    fn group(&mut self, ui: &mut egui::Ui, caption: &str, add: impl FnOnce(&mut Self, &mut egui::Ui)) {
        self.place = format!("{} › {caption}", self.tab.label());
        widgets::group(ui, caption, |ui| add(self, ui));
    }

    /// Why a command can't run now, if it can't.
    pub(super) fn reason(&self, id: &str) -> Option<&'static str> {
        const NO_FILE: &str = "Open a thermogram first";
        const SELECT: &str = "Select a measurement first: click it on the image or in the inspector";
        let file = self.session.doc().is_none().then_some(NO_FILE);
        match id {
            _ if self.waits_for_answer(id) => Some(super::ANSWER_FIRST),
            // As Ctrl+W: not behind the shortcuts, About or export window (the macOS menu's Close).
            "file.close" if self.show_shortcuts || self.show_about || self.export_choice.is_some() => Some("Close the window over it first"),
            "ui.quit" if self.browser => Some("In a browser, close the tab to leave planck"),
            "ui.zoomIn" | "ui.zoomOut" | "ui.zoom100" | "ui.report" => file,
            "ui.compare" => file.or_else(|| self.session.compared().is_none().then_some("Compare a file first: View › Compare…")),
            "ui.rename" => file.or_else(|| self.session.disabled_reason("measure.remove")).or_else(|| self.selected.is_none().then_some(SELECT)),
            "ui.parameters" | "ui.uncertainties" => self.session.disabled_reason("params.set"),
            "ui.uncertainty" => {
                (!self.session.uncertainties().is_empty()).then_some("Shown while uncertainties are given: clear them to hide the tools")
            }
            "params.uncertaintyClear" => {
                self.session.disabled_reason(id).or_else(|| self.session.uncertainties().is_empty().then_some("No uncertainties are given"))
            }
            // Drawn on the thermal image, as spots are added.
            // Any tool needs a file; a measurement tool the thermal image too (`ui.tool` checks the tool asked for).
            "ui.tool" => file,
            "ui.drawLine" | "ui.drawPolyline" | "ui.drawPolygon" => self.session.disabled_reason("measure.addSpot"),
            "ui.wand" => self.session.disabled_reason("measure.wand"),
            "ui.seams" => file.or_else(|| match self.session.doc() {
                Some(d) if d.t.panorama_frames().is_some() => None,
                Some(d) if planck_thermogram::stitch::is_panorama(&d.t) => {
                    Some("This panorama doesn't record which frame measured each pixel: stitch it again to see its seams")
                }
                _ => Some("Open a panorama planck stitched first"),
            }),
            "ui.profile" => file.or_else(|| {
                let path = self.selected.and_then(|i| self.session.doc()?.measurements.get(i)).is_some_and(|m| super::profile::is_path(&m.shape));
                (!path).then_some("Select a line or polyline first: click it on the image or in the inspector")
            }),
            "measure.remove" => self.session.disabled_reason(id).or_else(|| self.selected.is_none().then_some(SELECT)),
            "params.reset" => self.session.disabled_reason(id).or_else(|| {
                let doc = self.session.doc()?;
                planck_thermogram::Radiometry::same_or_none(doc.file_radiometry.as_ref(), doc.t.metadata.radiometry.as_ref())
                    .then_some("The parameters are the file's")
            }),
            // The engine takes a formula of numbers or parameters alone; the viewer's starts from a measurement.
            "measure.addFormula" => self
                .session
                .disabled_reason(id)
                .or_else(|| self.session.doc().is_some_and(|d| d.measurements.is_empty()).then_some("Add a measurement first")),
            "measure.addThreshold" => {
                self.session.disabled_reason(id).map(|r| if r == "There are no measurements" { "Add a measurement first" } else { r })
            }
            "align.resetShift" => self.session.disabled_reason(id).or_else(|| (self.view().shift == (0.0, 0.0)).then_some("There is no shift")),
            _ if id.starts_with("ui.") => None,
            _ => self.session.disabled_reason(id),
        }
    }

    /// A control for command `id`; true when clicked. The id is recorded, so tests can check every control's
    /// command exists.
    #[allow(clippy::too_many_arguments)] // what a control shows, each plainly named at the call
    pub(super) fn control(
        &mut self,
        ui: &mut egui::Ui,
        size: Size,
        id: &'static str,
        icon: Icon,
        label: &str,
        selected: bool,
        disabled: Option<&str>,
    ) -> bool {
        self.record(id);
        let look = Look { icon, label, hint: Self::hint(id, label), disabled: disabled.or_else(|| self.reason(id)), selected };
        let clicked = match size {
            Size::Big => widgets::big(ui, look),
            Size::Small => widgets::small(ui, look),
            Size::Icon => widgets::icon_button(ui, look),
        }
        .clicked();
        if clicked {
            self.peek = false;
        }
        clicked
    }

    fn button(&mut self, ui: &mut egui::Ui, size: Size, id: &'static str, icon: Icon, label: &str) -> bool {
        self.control(ui, size, id, icon, label, false, None)
    }

    fn toggle(&mut self, ui: &mut egui::Ui, size: Size, id: &'static str, icon: Icon, label: &str, on: bool) -> bool {
        self.control(ui, size, id, icon, label, on, None)
    }

    /// An icon in front of a field, as a small button's would be.
    fn field_icon(ui: &mut egui::Ui, icon: Icon, enabled: bool) {
        let (rect, _) = ui.allocate_exact_size(vec2(22.0, widgets::SMALL_HEIGHT), Sense::hover());
        let theme = if ui.visuals().dark_mode { egui::Theme::Dark } else { egui::Theme::Light };
        let c = IconColors::of(theme);
        icons::paint(ui.painter(), egui::Rect::from_center_size(rect.center(), vec2(18.0, 18.0)), icon, if enabled { c } else { c.disabled() });
    }

    /// Shows the header, the tabs and (unless minimised) the ribbon.
    pub(super) fn top(&mut self, root: &mut egui::Ui) {
        self.ribbon_ids.clear();
        self.place = "Header".to_owned();
        let t = theme::tokens(root.ctx());
        egui::Panel::top("header")
            .frame(egui::Frame::new().fill(t.bar).inner_margin(egui::Margin { left: 10, right: 8, top: 4, bottom: 2 }))
            .show(root, |ui| self.header(ui));
        let tabs = egui::Panel::top("tabs")
            .frame(egui::Frame::new().fill(t.bar).inner_margin(egui::Margin { left: 6, right: 8, top: 0, bottom: 0 }))
            .show(root, |ui| self.tab_strip(ui))
            .response
            .rect;
        let mut covered = tabs;
        let frame = egui::Frame::new().fill(t.panel).inner_margin(egui::Margin { left: 8, right: 8, top: 6, bottom: 2 });
        // Too narrow a window: the groups scroll sideways (the wheel does it too), with a bar that always shows
        // there is more.
        let body = |this: &mut Self, ui: &mut egui::Ui| {
            ui.spacing_mut().scroll = egui::style::ScrollStyle::solid();
            ui.style_mut().always_scroll_the_only_direction = true;
            egui::ScrollArea::horizontal().scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::VisibleWhenNeeded).show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing = vec2(2.0, 0.0);
                    this.ribbon_body(ui);
                });
            });
        };
        if !self.ribbon_minimized {
            let rect = egui::Panel::top("ribbon").frame(frame).show(root, |ui| body(self, ui)).response.rect;
            covered = covered.union(rect);
        } else if self.peek {
            // A peek opens over the picture, which stays where it is.
            let rect = egui::Area::new(egui::Id::unique("ribbon-peek"))
                .order(egui::Order::Foreground)
                .fixed_pos(tabs.left_bottom())
                .show(root.ctx(), |ui| {
                    ui.set_width(tabs.width());
                    frame.shadow(root.visuals().popup_shadow).show(ui, |ui| {
                        ui.set_width(tabs.width() - 16.0);
                        body(self, ui);
                    });
                })
                .response
                .rect;
            covered = covered.union(rect);
        }
        if !self.ribbon_minimized || self.peek {
            // A peek closes when the pointer goes down anywhere else.
            let elsewhere = root.ctx().input(|i| i.pointer.any_pressed() && i.pointer.interact_pos().is_some_and(|p| !covered.contains(p)));
            if self.peek && elsewhere && !egui::Popup::is_any_open(root.ctx()) {
                self.peek = false;
            }
        }
    }

    fn header(&mut self, ui: &mut egui::Ui) {
        let t = theme::tokens(ui.ctx());
        ui.horizontal(|ui| {
            ui.set_min_height(28.0);
            if let Some(logo) = self.logo(ui.ctx()) {
                ui.add(egui::Image::new((logo.id(), vec2(20.0, 20.0))))
                    .widget_info(|| egui::WidgetInfo::labeled(egui::accesskit::Role::Image, true, "planck"));
            }
            ui.label(egui::RichText::new("planck").strong().size(15.0).color(t.text));
            ui.add_space(12.0);
            if self.button(ui, Size::Icon, "file.open", Icon::Open, "Open…") {
                self.open_dialog();
            }
            if self.button(ui, Size::Icon, "file.previous", Icon::Previous, "Previous file") {
                self.run("file.previous", &Value::Null);
            }
            if self.button(ui, Size::Icon, "file.next", Icon::Next, "Next file") {
                self.run("file.next", &Value::Null);
            }
            if self.button(ui, Size::Icon, "export.render", Icon::ExportPicture, "Export picture…") {
                self.export_dialog(Export::Picture);
            }
            let dark = ui.visuals().dark_mode;
            let (icon, other, name) = if dark { (Icon::ThemeLight, "light", "Light theme") } else { (Icon::ThemeDark, "dark", "Dark theme") };
            if self.button(ui, Size::Icon, "ui.theme", icon, name) {
                self.run_ui("ui.theme", &json!({ "mode": other }));
            }
            ui.add_space(16.0);
            if let Some(project) = self.session.project() {
                let full = planck_engine::file_name(project);
                let name = full.strip_suffix(planck_engine::project::SUFFIX).unwrap_or(&full);
                let short: String = if name.chars().count() > 24 { name.chars().take(23).chain(['…']).collect() } else { name.to_owned() };
                ui.label(egui::RichText::new(format!("{short} ›")).color(t.muted))
                    .on_hover_text(format!("Project {full}: its files are listed, and saving writes into it (File › Close the project ends it)"));
            }
            if let (Some(doc), Some((i, count))) = (self.session.doc(), self.session.position()) {
                // A long name is cut (whole on hover), leaving room for the position and the chevron.
                let name = planck_engine::file_name(&doc.path);
                let room = (ui.available_width() - 110.0).max(40.0);
                ui.allocate_ui(vec2(room, 24.0), |ui| ui.add(egui::Label::new(egui::RichText::new(&name).strong()).truncate()).on_hover_text(&name));
                ui.label(egui::RichText::new(format!("{} / {count}", i.saturating_add(1))).color(t.muted)).on_hover_text(
                    if self.session.project().is_some() {
                        "Position among the project's files"
                    } else {
                        "Position among the folder's files with thermogram extensions; ←/→ skip ordinary images"
                    },
                );
                if self.unsaved_shown {
                    ui.label(egui::RichText::new("● unsaved").color(t.muted)).on_hover_text(format!(
                        "The measurements, parameters or colour scale differ from the analysis saved ({} saves it)",
                        key_label("Mod+S")
                    ));
                }
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let (icon, label) =
                    if self.ribbon_minimized { (Icon::RibbonExpand, "Expand the ribbon") } else { (Icon::RibbonCollapse, "Minimise the ribbon") };
                if self.toggle(ui, Size::Icon, "ui.ribbon", icon, label, false) {
                    self.run_ui("ui.ribbon", &Value::Null);
                }
            });
        });
    }

    fn tab_strip(&mut self, ui: &mut egui::Ui) {
        let t = theme::tokens(ui.ctx());
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing = vec2(2.0, 0.0);
            let file = widgets::tab(ui, "File", false, t.panel);
            egui::Popup::menu(&file).show(|ui| self.file_menu(ui));
            for tab in Tab::ALL {
                let active = self.tab == tab && (!self.ribbon_minimized || self.peek);
                let r = widgets::tab(ui, tab.label(), active, t.panel);
                if r.double_clicked() {
                    self.peek = false;
                    self.run_ui("ui.ribbon", &Value::Null);
                } else if r.clicked() {
                    // Minimised, a click shows the ribbon until the next action (a peek).
                    self.peek = self.ribbon_minimized && !(self.peek && self.tab == tab);
                    self.tab = tab;
                }
            }
        });
    }

    fn file_menu(&mut self, ui: &mut egui::Ui) {
        self.place = "File".to_owned();
        ui.spacing_mut().item_spacing = vec2(0.0, 1.0);
        if self.button(ui, Size::Small, "file.open", Icon::Open, "Open…") {
            ui.close();
            self.open_dialog();
        }
        if self.button(ui, Size::Small, "file.close", Icon::CloseFile, "Close") {
            ui.close();
            self.run("file.close", &Value::Null);
        }
        if self.button(ui, Size::Small, "file.previous", Icon::Previous, "Previous file") {
            self.run("file.previous", &Value::Null);
        }
        if self.button(ui, Size::Small, "file.next", Icon::Next, "Next file") {
            self.run("file.next", &Value::Null);
        }
        ui.separator();
        if self.button(ui, Size::Small, "analysis.save", Icon::SaveAnalysis, "Save analysis") {
            ui.close();
            self.run("analysis.save", &Value::Null);
        }
        if self.button(ui, Size::Small, "analysis.save", Icon::SaveAnalysis, "Save analysis as…") {
            ui.close();
            self.save_analysis_as();
        }
        if self.button(ui, Size::Small, "analysis.apply", Icon::ApplyAnalysis, "Apply analysis…") {
            ui.close();
            self.apply_analysis_dialog();
        }
        if self.button(ui, Size::Small, "analysis.revert", Icon::RevertAnalysis, "Back to the file's own") {
            self.run("analysis.revert", &Value::Null);
        }
        // A project names files in folders: not in a browser, which has none.
        if !self.browser {
            ui.separator();
            if self.button(ui, Size::Small, "project.new", Icon::SaveAnalysis, "New project…") {
                ui.close();
                self.project_dialog(Project::New);
            }
            if self.button(ui, Size::Small, "project.open", Icon::Open, "Open project…") {
                ui.close();
                self.project_dialog(Project::Open);
            }
            if self.button(ui, Size::Small, "project.add", Icon::ApplyAnalysis, "Add files to the project…") {
                ui.close();
                self.project_dialog(Project::Add);
            }
            if self.button(ui, Size::Small, "project.close", Icon::RevertAnalysis, "Close the project") {
                self.run("project.close", &Value::Null);
            }
        }
        ui.separator();
        if self.button(ui, Size::Small, "export.render", Icon::ExportPicture, "Export picture…") {
            ui.close();
            self.export_dialog(Export::Picture);
        }
        if self.button(ui, Size::Small, "export.temperatures", Icon::ExportTemperatures, "Export temperatures…") {
            ui.close();
            self.export_dialog(Export::Temperatures);
        }
        if self.button(ui, Size::Small, "export.measurements", Icon::ExportMeasurements, "Export measurements…") {
            ui.close();
            self.export_dialog(Export::Measurements);
        }
        if self.toggle(ui, Size::Small, "ui.stitch", Icon::Panorama, "Panorama…", self.stitch_window_open()) {
            ui.close();
            self.run_ui("ui.stitch", &Value::Null);
        }
        ui.separator();
        if self.button(ui, Size::Small, "ui.quit", Icon::Quit, "Quit") {
            self.run_ui("ui.quit", &Value::Null);
        }
    }

    fn ribbon_body(&mut self, ui: &mut egui::Ui) {
        match self.tab {
            Tab::Home => self.home(ui),
            Tab::Measure => self.measure(ui),
            Tab::Photo => self.photo(ui),
            Tab::Export => self.export_tab(ui),
            Tab::View => self.view_tab(ui),
            Tab::Help => self.help(ui),
        }
    }

    fn home(&mut self, ui: &mut egui::Ui) {
        self.group(ui, "File", |this, ui| {
            if this.button(ui, Size::Big, "file.open", Icon::Open, "Open…") {
                this.open_dialog();
            }
            widgets::stack(ui, |ui| {
                if this.button(ui, Size::Small, "file.previous", Icon::Previous, "Previous") {
                    this.run("file.previous", &Value::Null);
                }
                if this.button(ui, Size::Small, "file.next", Icon::Next, "Next") {
                    this.run("file.next", &Value::Null);
                }
                if this.button(ui, Size::Small, "file.stopSearch", Icon::StopSearch, "Stop search") {
                    this.run("file.stopSearch", &Value::Null);
                }
            });
            widgets::stack(ui, |ui| {
                if this.button(ui, Size::Small, "analysis.save", Icon::SaveAnalysis, "Save analysis") {
                    this.run("analysis.save", &Value::Null);
                }
                if this.button(ui, Size::Small, "analysis.apply", Icon::ApplyAnalysis, "Apply analysis…") {
                    this.apply_analysis_dialog();
                }
                if this.button(ui, Size::Small, "analysis.revert", Icon::RevertAnalysis, "File's own") {
                    this.run("analysis.revert", &Value::Null);
                }
            });
        });
        self.group(ui, "View", |this, ui| {
            for (mode, icon) in [(Mode::Thermal, Icon::ViewThermal), (Mode::Overlay, Icon::ViewOverlay), (Mode::Visible, Icon::ViewVisible)] {
                let why = this.session.doc().is_none().then_some("Open a thermogram first").or(this.session.mode_available(mode).err());
                let on = this.session.doc().is_some() && this.view().mode == mode;
                if this.control(ui, Size::Big, "view.mode", icon, mode.label(), on, why) {
                    this.set_mode(mode);
                }
            }
        });
        self.group(ui, "Colours", |this, ui| {
            widgets::stack(ui, |ui| {
                ui.horizontal(|ui| {
                    Self::field_icon(ui, Icon::Palette, true);
                    this.record("view.palette");
                    this.palette_choice(ui);
                });
                ui.horizontal(|ui| {
                    Self::field_icon(ui, Icon::Unit, true);
                    this.record("view.unit");
                    let mut unit = this.view().unit;
                    let r = egui::ComboBox::from_id_salt("unit").selected_text(unit.symbol()).width(64.0).show_ui(ui, |ui| {
                        for u in Unit::ALL {
                            ui.selectable_value(&mut unit, u, u.symbol());
                        }
                    });
                    named(r.response, "Unit");
                    if unit != this.view().unit {
                        // A choice made from a peeked ribbon ends the peek, as a button does.
                        this.peek = false;
                        this.run("view.unit", &json!({ "unit": unit_id(unit) }));
                    }
                    // Smooth or stepped; any number on the inspector's colour scale, a few common ones here.
                    this.record("scale.steps");
                    let now = usize::from(this.view().colours);
                    let label = |n: usize| if n == 0 { "Smooth".to_owned() } else { format!("{n} colours") };
                    let mut n = now;
                    let r = egui::ComboBox::from_id_salt("colours").selected_text(label(now)).width(96.0).show_ui(ui, |ui| {
                        for k in [0, 4, 6, 8, 10, 12, 16, 24, 32] {
                            ui.selectable_value(&mut n, k, label(k));
                        }
                        if ![0, 4, 6, 8, 10, 12, 16, 24, 32].contains(&now) {
                            ui.selectable_value(&mut n, now, label(now));
                        }
                    });
                    named(r.response, "Colours")
                        .on_hover_text("Smooth, or the palette in flat bands (set any number and the breaks on the inspector's colour scale)");
                    if n != now {
                        this.peek = false;
                        this.run("scale.steps", &json!({ "n": n }));
                    }
                });
            });
        });
        self.group(ui, "Range", |this, ui| {
            let view = this.view();
            // On: fitted to each image (range.fit). Off again: the range stays where it is (range.set).
            let id = if view.auto_range { "range.set" } else { "range.fit" };
            if this.toggle(ui, Size::Big, id, Icon::RangeFit, "Fit to image", view.auto_range) {
                if view.auto_range {
                    this.run(id, &json!({ "low": view.range.0, "high": view.range.1 }));
                } else {
                    this.run(id, &Value::Null);
                }
            }
            if view.auto_range {
                this.record("range.set");
            }
            // On: from the outside air to the inside air, as the climate changes (range.climate). Off again: stays.
            let id = if view.climate_range { "range.set" } else { "range.climate" };
            let fit = this.toggle(ui, Size::Big, id, Icon::RangeClimate, "Fit to climate", view.climate_range);
            if fit {
                if view.climate_range {
                    this.run(id, &json!({ "low": view.range.0, "high": view.range.1 }));
                } else {
                    this.run(id, &Value::Null);
                }
            }
            if view.climate_range {
                this.record("range.climate");
            }
            let unit = view.unit;
            let (mut lo, mut hi) = (unit.from_celsius(view.range.0), unit.from_celsius(view.range.1));
            let suffix = format!(" {}", unit.symbol());
            let changed = widgets::stack(ui, |ui| {
                ui.add_space(4.0);
                let field = |ui: &mut egui::Ui, name: &str, v: &mut f32| {
                    ui.horizontal(|ui| {
                        ui.add_sized(vec2(34.0, 20.0), egui::Label::new(name));
                        let field = ui.add(egui::DragValue::new(v).speed(0.1).fixed_decimals(1).suffix(suffix.clone()));
                        named(field, &format!("Range {}", name.to_lowercase())).changed()
                    })
                    .inner
                };
                let a = field(ui, "High", &mut hi);
                let b = field(ui, "Low", &mut lo);
                a || b
            });
            // An empty range (one field dragged onto the other) is passed over; the drag goes on past it.
            if changed && (hi - lo).abs() > f32::EPSILON {
                this.run("range.set", &json!({ "low": unit.to_celsius(lo), "high": unit.to_celsius(hi) }));
            }
        });
        self.group(ui, "Zoom", |this, ui| {
            if this.button(ui, Size::Big, "ui.fit", Icon::ZoomFit, "Fit") {
                this.run_ui("ui.fit", &Value::Null);
            }
            widgets::stack(ui, |ui| {
                for (id, icon, label) in
                    [("ui.zoomIn", Icon::ZoomIn, "Zoom in"), ("ui.zoomOut", Icon::ZoomOut, "Zoom out"), ("ui.zoom100", Icon::Zoom100, "1:1")]
                {
                    if this.button(ui, Size::Small, id, icon, label) {
                        this.run_ui(id, &Value::Null);
                    }
                }
            });
        });
    }

    /// The palette drop-down: each palette with its colours.
    fn palette_choice(&mut self, ui: &mut egui::Ui) {
        let mut chosen = self.view().palette;
        let camera = self.session.doc().and_then(|d| d.t.metadata.camera_palette.clone());
        let label = |p: Palette| match (p, camera.as_ref().and_then(|c| c.name.clone())) {
            (Palette::Camera, Some(n)) => format!("Camera ({n})"),
            _ => p.label().to_owned(),
        };
        let lut = |p: Palette| match (p, &camera) {
            (Palette::Camera, Some(c)) => c.lut(),
            _ => p.lut(),
        };
        let r = egui::ComboBox::from_id_salt("palette").selected_text(label(chosen)).width(150.0).height(400.0).show_ui(ui, |ui| {
            for p in Palette::ALL {
                ui.horizontal(|ui| {
                    super::strip(ui, &lut(p), vec2(48.0, 12.0));
                    ui.selectable_value(&mut chosen, p, label(p));
                });
            }
        });
        named(r.response, "Palette");
        if chosen != self.view().palette {
            self.peek = false;
            self.run("view.palette", &json!({ "palette": palette_id(chosen) }));
        }
    }

    fn measure(&mut self, ui: &mut egui::Ui) {
        // (Spot, Box, Ellipse, Polygon, Line, Polyline and the magic wand are tools, in the tool pane.)
        self.group(ui, "Add", |this, ui| {
            if this.button(ui, Size::Big, "measure.addDifference", Icon::Difference, "Difference") {
                // From the selected measurement, if one is.
                let from = this.selected.map_or(Value::Null, |i| json!({ "a": i }));
                this.run("measure.addDifference", &from);
            }
            // Of the selected measurement (else the first), to be typed into in the Measurements card.
            if this.button(ui, Size::Big, "measure.addFormula", Icon::Formula, "Formula") {
                this.run("measure.addFormula", &json!({ "formula": format!("m[{}]", this.selected.unwrap_or(0)) }));
            }
            // Checking every measurement, above the image's hottest temperature to start with: set in the card.
            if this.button(ui, Size::Big, "measure.addThreshold", Icon::Alarm, "Alarm") {
                this.add_alarm();
            }
        });
        self.group(ui, "Find", |this, ui| {
            let why = this.reason("ui.wand");
            widgets::stack(ui, |ui| {
                if this.button(ui, Size::Small, "measure.spots", Icon::HotSpots, "Hot spots") {
                    this.run("measure.spots", &json!({ "kind": "hot" }));
                }
                if this.button(ui, Size::Small, "measure.spots", Icon::ColdSpots, "Cold spots") {
                    this.run("measure.spots", &json!({ "kind": "cold" }));
                }
                let mut tol = this.wand_tolerance;
                let r = ui.add_enabled_ui(why.is_none(), |ui| {
                    ui.horizontal(|ui| {
                        ui.add_space(4.0);
                        let l = ui.label("±");
                        named(
                            ui.add(egui::DragValue::new(&mut tol).range(0.0..=1000.0).speed(0.05).fixed_decimals(1).suffix(" K")).labelled_by(l.id),
                            "Wand tolerance",
                        )
                        .on_hover_text("The magic wand takes the connected pixels this close to the clicked one's temperature")
                    })
                    .inner
                });
                if let Some(why) = why {
                    r.response.on_disabled_hover_text(why);
                }
                if r.inner.changed() {
                    this.run_ui("ui.wand", &json!({ "tolerance": tol }));
                }
            });
        });
        self.group(ui, "Selected", |this, ui| {
            widgets::stack(ui, |ui| {
                if this.button(ui, Size::Small, "ui.rename", Icon::Rename, "Rename") {
                    this.run_ui("ui.rename", &Value::Null);
                }
                if this.button(ui, Size::Small, "measure.remove", Icon::Remove, "Remove")
                    && let Some(i) = this.selected
                {
                    this.remove_measurement(i);
                }
                if this.button(ui, Size::Small, "ui.profile", Icon::Profile, "Profile") {
                    this.run_ui("ui.profile", &Value::Null);
                }
            });
        });
        self.group(ui, "Show", |this, ui| {
            let on = this.view().mark_extremes;
            if this.toggle(ui, Size::Big, "view.markExtremes", Icon::Extremes, "Hottest and\ncoldest", on) {
                this.run("view.markExtremes", &json!({ "on": !on }));
            }
        });
        self.group(ui, "Parameters", |this, ui| {
            if this.button(ui, Size::Big, "ui.parameters", Icon::Params, "Parameters") {
                this.run_ui("ui.parameters", &Value::Null);
            }
            widgets::stack(ui, |ui| {
                if this.button(ui, Size::Small, "params.reset", Icon::ParamsReset, "Reset to the file's") {
                    this.run("params.reset", &Value::Null);
                }
            });
        });
        if !self.uncertainty_shown() {
            return;
        }
        self.group(ui, "Uncertainty", |this, ui| {
            let on = this.view().uncertainty_map;
            if this.toggle(ui, Size::Big, "view.uncertaintyMap", Icon::Uncertainty, "Uncertainty\nmap", on) {
                this.run("view.uncertaintyMap", &json!({ "on": !on }));
            }
            widgets::stack(ui, |ui| {
                if this.button(ui, Size::Small, "ui.uncertainties", Icon::Params, "Uncertainties…") {
                    this.run_ui("ui.uncertainties", &Value::Null);
                }
                if this.button(ui, Size::Small, "params.uncertaintyClear", Icon::Remove, "No uncertainties") {
                    this.run("params.uncertaintyClear", &Value::Null);
                }
            });
        });
    }

    fn photo(&mut self, ui: &mut egui::Ui) {
        let view = self.view();
        // Each field's reason from its own command, then what the field itself needs.
        let no_shift = self.session.disabled_reason("align.shift");
        let edges_why = self
            .session
            .disabled_reason("view.edges")
            // Edges come from the photo where the camera placed it, as the overlay does.
            .or_else(|| self.session.mode_available(Mode::Overlay).err())
            .or((view.mode == Mode::Visible).then_some("Edges are drawn on the thermal image: switch to Thermal or Overlay"));
        self.group(ui, "Edges", |this, ui| {
            this.record("view.edges");
            let why = edges_why;
            widgets::stack(ui, |ui| {
                ui.add_space(6.0);
                let mut pct = view.edges * 100.0;
                let r = ui.add_enabled_ui(why.is_none(), |ui| {
                    ui.horizontal(|ui| {
                        Self::field_icon(ui, Icon::Edges, why.is_none());
                        ui.add_space(2.0);
                        let l = ui.label("Strength");
                        ui.add_space(4.0);
                        let a = ui.add(egui::Slider::new(&mut pct, 0.0..=100.0).show_value(false)).labelled_by(l.id);
                        let b = named(ui.add(egui::DragValue::new(&mut pct).range(0.0..=100.0).suffix(" %").fixed_decimals(0)), "Edges %");
                        a.changed() || b.changed()
                    })
                    .inner
                });
                if let Some(why) = why {
                    r.response.on_disabled_hover_text(why);
                }
                if r.inner {
                    this.run("view.edges", &json!({ "percent": pct }));
                }
            });
        });
        self.group(ui, "Alignment", |this, ui| {
            if this.toggle(ui, Size::Big, "align.auto", Icon::Parallax, "Auto parallax", view.auto_align) {
                this.run("align.auto", &json!({ "on": !view.auto_align }));
            }
            if this.button(ui, Size::Big, "align.check", Icon::AlignCheck, "Check now") {
                this.run("align.check", &Value::Null);
            }
        });
        self.group(ui, "Shift", |this, ui| {
            this.record("align.shift");
            let mut shift = view.shift;
            let changed = widgets::stack(ui, |ui| {
                let r = ui.add_enabled_ui(no_shift.is_none(), |ui| {
                    let field = |ui: &mut egui::Ui, axis: &str, v: &mut f32| {
                        ui.horizontal(|ui| {
                            Self::field_icon(ui, Icon::Shift, no_shift.is_none());
                            named(
                                ui.add(
                                    egui::DragValue::new(v)
                                        .speed(0.5)
                                        .range(-MAX_SHIFT..=MAX_SHIFT)
                                        .clamp_existing_to_range(false)
                                        .prefix(format!("{axis} "))
                                        .suffix(" px"),
                                ),
                                &format!("Shift {axis}"),
                            )
                            .changed()
                        })
                        .inner
                    };
                    let a = field(ui, "X", &mut shift.0);
                    let b = field(ui, "Y", &mut shift.1);
                    a || b
                });
                if let Some(why) = no_shift {
                    r.response.on_disabled_hover_text(why);
                }
                let reset = this.button(ui, Size::Small, "align.resetShift", Icon::ShiftReset, "Reset shift");
                (r.inner, reset)
            });
            if changed.1 {
                this.run("align.resetShift", &Value::Null);
            } else if changed.0 {
                this.run("align.shift", &json!({ "x": shift.0, "y": shift.1 }));
            }
        });
    }

    fn export_tab(&mut self, ui: &mut egui::Ui) {
        self.group(ui, "Picture", |this, ui| {
            if this.button(ui, Size::Big, "export.render", Icon::ExportPicture, "Picture…") {
                this.export_dialog(Export::Picture);
            }
        });
        self.group(ui, "Temperatures", |this, ui| {
            if this.button(ui, Size::Big, "export.temperatures", Icon::ExportTemperatures, "Temperatures…") {
                this.export_dialog(Export::Temperatures);
            }
        });
        if self.uncertainty_shown() {
            self.group(ui, "Uncertainty", |this, ui| {
                if this.button(ui, Size::Big, "export.uncertainty", Icon::ExportUncertainty, "Uncertainty\nmap…") {
                    this.export_dialog(Export::Uncertainty);
                }
            });
        }
        if self.session.climate().is_some() {
            self.group(ui, "Surface humidity", |this, ui| {
                if this.button(ui, Size::Big, "export.surfaceHumidity", Icon::ExportHumidity, "Surface\nhumidity…") {
                    this.export_dialog(Export::Humidity);
                }
            });
        }
        if self.session.building().is_some_and(|b| b.outside_c.is_some()) {
            self.group(ui, "fRsi", |this, ui| {
                if this.button(
                    ui,
                    Size::Big,
                    "export.frsi",
                    Icon::ExportFrsi,
                    "fRsi
map…",
                ) {
                    this.export_dialog(Export::Frsi);
                }
            });
        }
        // While a file is compared: its difference from the file shown.
        if self.session.compared().is_some() {
            self.group(ui, "Difference", |this, ui| {
                if this.button(ui, Size::Big, "export.difference", Icon::DifferenceMap, "Difference\nmap…") {
                    this.export_dialog(Export::Difference);
                }
            });
        }
        self.group(ui, "Measurements", |this, ui| {
            if this.button(ui, Size::Big, "export.measurements", Icon::ExportMeasurements, "Measure-\nments…") {
                this.export_dialog(Export::Measurements);
            }
        });
        self.group(ui, "Panorama", |this, ui| {
            if this.toggle(ui, Size::Big, "ui.stitch", Icon::Panorama, "Panorama…", this.stitch_window_open()) {
                this.run_ui("ui.stitch", &Value::Null);
            }
        });
    }

    fn view_tab(&mut self, ui: &mut egui::Ui) {
        self.group(ui, "Theme", |this, ui| {
            for (choice, icon, label) in [
                (ThemePreference::Light, Icon::ThemeLight, "Light"),
                (ThemePreference::Dark, Icon::ThemeDark, "Dark"),
                (ThemePreference::System, Icon::ThemeSystem, "Follow system"),
            ] {
                if this.toggle(ui, Size::Big, "ui.theme", icon, label, this.theme == choice) {
                    this.run_ui("ui.theme", &json!({ "mode": theme::choice_id(choice) }));
                }
            }
        });
        self.group(ui, "Picture", |this, ui| {
            let on = this.view().interpolate;
            if this.toggle(ui, Size::Big, "view.smooth", Icon::Smooth, "Smooth pixels", on) {
                this.run("view.smooth", &json!({ "on": !on }));
            }
        });
        self.group(ui, "Window", |this, ui| {
            if this.toggle(ui, Size::Big, "ui.tools", Icon::ToolPane, "Tools", this.tools) {
                this.run_ui("ui.tools", &Value::Null);
            }
            if this.toggle(ui, Size::Big, "ui.inspector", Icon::Inspector, "Inspector", this.inspector) {
                this.run_ui("ui.inspector", &Value::Null);
            }
            if this.toggle(ui, Size::Big, "ui.strip", Icon::Strip, "Folder strip", this.strip) {
                this.run_ui("ui.strip", &Value::Null);
            }
            if this.toggle(ui, Size::Big, "ui.uncertainty", Icon::Uncertainty, "Uncertainty", this.uncertainty_shown()) {
                this.run_ui("ui.uncertainty", &Value::Null);
            }
            if this.toggle(ui, Size::Big, "ui.ribbon", Icon::RibbonCollapse, "Minimise ribbon", this.ribbon_minimized) {
                this.run_ui("ui.ribbon", &Value::Null);
            }
        });
        self.group(ui, "Report", |this, ui| {
            if this.toggle(ui, Size::Big, "ui.report", Icon::Report, "Report", this.report_page.open) {
                this.run_ui("ui.report", &Value::Null);
            }
        });
        self.group(ui, "Compare", |this, ui| {
            // A menu: the folder's other files, another file, and closing the comparison.
            this.record("compare.open");
            let look = Look {
                icon: Icon::Compare,
                label: "Compare…",
                hint: Self::hint("compare.open", "Compare…"),
                disabled: this.reason("compare.open"),
                selected: this.compare.open,
            };
            let r = widgets::big(ui, look);
            egui::Popup::menu(&r).show(|ui| this.compare_menu(ui));
            // While a file is compared: lining it up, and their difference.
            if this.session.compared().is_none() {
                return;
            }
            widgets::stack(ui, |ui| {
                if this.button(ui, Size::Small, "compare.register", Icon::Register, "Register") {
                    this.run("compare.register", &Value::Null);
                }
                // A menu: the registration by hand, or none.
                this.record("compare.registration");
                let look = Look {
                    icon: Icon::Shift,
                    label: "Adjust…",
                    hint: Self::hint("compare.registration", "Adjust the registration"),
                    disabled: this.reason("compare.registration"),
                    selected: this.session.registration().is_some(),
                };
                let r = widgets::small(ui, look);
                egui::Popup::menu(&r).close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside).show(|ui| this.registration_menu(ui));
                let on = this.session.showing_difference();
                if this.toggle(ui, Size::Small, "compare.difference", Icon::DifferenceMap, "Difference", on) {
                    this.run("compare.difference", &json!({ "on": !on }));
                    this.show_compare(true);
                }
            });
        });
        self.group(ui, "Inspector cards", |this, ui| {
            this.record("ui.card");
            // Two columns of checkboxes, three to a column.
            // Always enabled, as the command is: a card chosen while the inspector is hidden shows when it opens.
            let mut toggled = None;
            let hint = Self::hint("ui.card", "Show this card in the inspector");
            for column in Card::ALL.chunks(3) {
                widgets::stack(ui, |ui| {
                    // Rows as high as the ribbon's small buttons, so three fit in a group.
                    ui.spacing_mut().interact_size.y = widgets::SMALL_HEIGHT;
                    for &card in column {
                        let mut shown = !this.hidden_cards.contains(&card);
                        if ui.checkbox(&mut shown, card.label()).on_hover_text(&hint).changed() {
                            toggled = Some((card, shown));
                        }
                    }
                });
            }
            if let Some((card, on)) = toggled {
                this.peek = false;
                this.run_ui("ui.card", &json!({ "card": card.label(), "on": on }));
            }
        });
    }

    fn help(&mut self, ui: &mut egui::Ui) {
        self.group(ui, "Help", |this, ui| {
            if this.button(ui, Size::Big, "ui.shortcuts", Icon::Keyboard, "Shortcuts") {
                this.run_ui("ui.shortcuts", &Value::Null);
            }
            if this.button(ui, Size::Big, "ui.about", Icon::About, "About") {
                this.run_ui("ui.about", &Value::Null);
            }
        });
    }

    /// The format of an export: a list to pick from (with the CSV's separator under it), then Save… asks where
    /// (a browser downloads it).
    fn export_window(&mut self, ctx: &egui::Context, what: Export) {
        let t = theme::tokens(ctx);
        let (title, mut picked) = match what {
            Export::Picture => ("Save the picture", self.picture_format),
            Export::Temperatures => ("Save the temperatures", self.temperature_format),
            Export::Uncertainty => ("Save the uncertainty map", ExportFormat::Uncertainty),
            Export::Humidity => ("Save the surface humidity map", self.humidity_format),
            Export::Frsi => ("Save the fRsi map", self.frsi_format),
            Export::Difference => ("Save the difference", self.difference_format),
            Export::Measurements => ("Save the measurements' statistics", self.measurements_format),
            Export::Report => ("Save the report", self.report_format),
        };
        let csv = ExportFormat::is_csv;
        let mut save = false;
        let mut cancel = false;
        let modal = egui::Modal::new(egui::Id::unique(("export format", title))).show(ctx, |ui| {
            ui.set_width(400.0);
            ui.label(egui::RichText::new(title).strong().size(15.0));
            ui.add_space(8.0);
            ui.label(egui::RichText::new("Format").color(t.muted));
            ui.add_space(2.0);
            for &format in super::export_formats(what) {
                // Each format's lines together, the formats apart.
                ui.spacing_mut().item_spacing.y = 2.0;
                ui.radio_value(&mut picked, format, format.label());
                ui.horizontal(|ui| {
                    ui.add_space(24.0);
                    ui.label(egui::RichText::new(format.detail()).color(t.muted).size(12.0));
                });
                if csv(format) {
                    ui.add_enabled_ui(csv(picked), |ui| {
                        ui.horizontal(|ui| {
                            ui.add_space(24.0);
                            let id = ui.label("Separator").id;
                            let shown = super::CSV_SEPARATORS.iter().find(|(s, _)| *s == self.csv_separator).map_or("", |(_, l)| l);
                            egui::ComboBox::from_id_salt("csv-separator")
                                .selected_text(shown)
                                .width(280.0)
                                .show_ui(ui, |ui| {
                                    for (s, l) in super::CSV_SEPARATORS {
                                        ui.selectable_value(&mut self.csv_separator, s, l);
                                    }
                                })
                                .response
                                .labelled_by(id);
                        });
                    });
                }
                ui.add_space(8.0);
            }
            ui.spacing_mut().item_spacing.y = 6.0;
            ui.separator();
            ui.allocate_ui_with_layout(vec2(ui.available_width(), 0.0), egui::Layout::right_to_left(egui::Align::Center), |ui| {
                save = ui.button(if self.browser { "Download" } else { "Save…" }).clicked();
                cancel = ui.button("Cancel").clicked();
            });
        });
        match what {
            Export::Picture => self.picture_format = picked,
            Export::Temperatures => self.temperature_format = picked,
            Export::Measurements => self.measurements_format = picked,
            Export::Report => self.report_format = picked,
            Export::Humidity => self.humidity_format = picked,
            Export::Frsi => self.frsi_format = picked,
            Export::Difference => self.difference_format = picked,
            Export::Uncertainty => {}
        }
        if save {
            let format = picked.separated(self.csv_separator);
            // The chooser goes with the next frame; the desktop's save dialog blocks until answered, with this
            // frame's chooser still drawn behind it.
            self.export_choice = None;
            self.save_export(format);
        } else if cancel || modal.should_close() {
            self.export_choice = None;
        }
    }

    /// Asks what to do with an analysis not saved before leaving its file: save it, let it go, or stay.
    fn leave_window(&mut self, ctx: &egui::Context) {
        if self.leave.is_none() {
            return;
        }
        let name = self.session.doc().map(|d| planck_engine::file_name(&d.path)).unwrap_or_default();
        let (save, discard, cancel) = (if self.browser { "Download" } else { "Save" }, "Don't save", "Cancel");
        // Elsewhere, when the file's folder can't be written (a browser downloads it anyway).
        let save_as = (!self.browser).then_some("Save as…");
        // Applying the file's own sidecar (back to what was saved): Save would first write over it.
        let own = match (self.pending_analysis(), self.session.doc()) {
            (Some(p), Some(d)) => p == planck_engine::analysis::sidecar_path(&d.path),
            _ => false,
        };
        let mut chosen = None;
        let modal = egui::Modal::new(egui::Id::unique("unsaved analysis")).show(ctx, |ui| {
            ui.set_max_width(360.0);
            ui.label(egui::RichText::new("Save the analysis?").strong().size(15.0));
            ui.add_space(4.0);
            let suffix = planck_engine::analysis::SUFFIX;
            ui.label(if self.browser {
                format!("The measurements, parameters or colour scale of {name} have changes not saved. Download them as {name}{suffix} to keep them.")
            } else {
                format!(
                    "The measurements, parameters or colour scale of {name} have changes not saved. They are kept beside it in {name}{suffix}, never in the file itself."
                )
            });
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                for (which, label) in [(0, (!own).then_some(save)), (3, save_as), (1, Some(discard)), (2, Some(cancel))] {
                    if let Some(label) = label
                        && ui.button(label).clicked()
                    {
                        chosen = Some(which);
                    }
                }
            });
        });
        let chosen = chosen.or_else(|| modal.should_close().then_some(2));
        match chosen {
            Some(0) => {
                if self.save_then()
                    && let Some(leave) = self.leave.take()
                {
                    self.go(leave);
                }
            }
            Some(3) => {
                if self.save_analysis_as()
                    && let Some(leave) = self.leave.take()
                {
                    self.go(leave);
                }
            }
            Some(1) => {
                if let Some(leave) = self.leave.take() {
                    self.go(leave);
                }
            }
            Some(_) => self.leave = None,
            None => {}
        }
    }

    /// The keyboard shortcuts and About windows, when open.
    pub(super) fn windows(&mut self, ctx: &egui::Context) {
        let t = theme::tokens(ctx);
        self.leave_window(ctx);
        // The format is chosen here; then a browser downloads it, and the desktop asks where to save it.
        // Another file, or another analysis applied to it (a saved one dropped), or for the difference another file
        // compared: not what was chosen for.
        if self.export_choice.is_some_and(|(what, owner)| owner != self.export_owner(what)) {
            self.export_choice = None;
        }
        if let Some((what, _)) = self.export_choice {
            self.export_window(ctx, what);
        }
        let mut open = self.show_shortcuts;
        egui::Window::new("Keyboard shortcuts").open(&mut open).collapsible(false).resizable(false).show(ctx, |ui| {
            egui::Grid::new("keys").num_columns(2).spacing([18.0, 4.0]).show(ui, |ui| {
                let mut row = |key: String, what: &str| {
                    ui.label(egui::RichText::new(key).strong());
                    ui.label(what);
                    ui.end_row();
                };
                let browser = self.browser;
                for c in cmd::commands() {
                    if let Some(s) = c.shortcut {
                        // A browser keeps Ctrl+W for its own tab: the page never sees it.
                        if browser && c.id == "file.close" {
                            row(key_label(s), "Closes the browser's tab here: File › Close or the × on the Thermal image tab close the file");
                        } else {
                            row(key_label(s), c.label);
                        }
                    }
                }
                for c in UI_COMMANDS {
                    if let Some(s) = c.shortcut {
                        row(key_label(s), c.label);
                    }
                }
                for (key, what) in [
                    ("T / O / V", "Thermal, Overlay, Visible photo"),
                    ("PgUp / PgDn", "Previous or next file"),
                    (if cfg!(target_os = "macos") { "Cmd+Shift+S" } else { "Ctrl+Shift+S" }, "Save analysis as…"),
                    ("=", "Zoom in"),
                    ("Scroll", "Zoom about the pointer"),
                    ("A / H / Z", "Select, Hand, Zoom tool"),
                    ("S / B / E / G", "Spot, Box, Ellipse, Polygon tool"),
                    ("L / P / W", "Line, Polyline, Magic wand tool"),
                    ("Space (held)", "Hand: drag to pan"),
                    ("Esc", "Let go of a shape begun, or back to Select"),
                    ("Drag (Select)", "Pan, or move a measurement"),
                    ("Shift+drag", "Draw a box"),
                    (if cfg!(target_os = "macos") { "Cmd+Shift+drag" } else { "Ctrl+Shift+drag" }, "Draw an ellipse"),
                    ("Double-click (Select)", "Add a spot"),
                    ("Right-click", "Copy values, paste them"),
                    ("Double-click a tab", "Minimise or expand the ribbon"),
                ] {
                    row(key.to_owned(), what);
                }
            });
        });
        self.show_shortcuts = open;
        let mut open = self.show_about;
        egui::Window::new("About planck").open(&mut open).collapsible(false).resizable(false).show(ctx, |ui| {
            ui.label(egui::RichText::new(format!("planck {}", env!("CARGO_PKG_VERSION"))).strong().size(16.0));
            ui.label("A viewer for thermograms.");
            ui.add_space(6.0);
            ui.label("© 2026 Dominik Strebel and planck contributors");
            ui.label(egui::RichText::new("MIT OR Apache-2.0").color(t.muted));
            ui.label(egui::RichText::new("Credits and licences of everything used: ATTRIBUTION.md").color(t.muted));
            ui.hyperlink_to("github.com/pick2510/planck", "https://github.com/pick2510/planck");
        });
        self.show_about = open;
    }
}
