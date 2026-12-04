//! The window's top: a header (name, quick access, the file, the ribbon's chevron), the tab strip and the ribbon
//! of the chosen tab. Every control runs a command by id; its hover text and the reason it is disabled come from
//! the command.

use eframe::egui::{self, Sense, ThemePreference, vec2};
use planck_engine::cmd::{self, palette_id, unit_id};
use planck_thermogram::compose::Mode;
use planck_thermogram::{Palette, Unit};
use serde_json::{Value, json};

use super::{App, Export, MAX_SHIFT, Tab, UI_COMMANDS, named};
use crate::icons::{self, Icon, IconColors};
use crate::theme;
use crate::widgets::{self, Look};

/// The size of a ribbon control.
#[derive(Clone, Copy)]
enum Size {
    Big,
    Small,
    Icon,
}

/// `Mod+O` → `Ctrl+O`, `ArrowLeft` → `←`.
pub(super) fn key_label(shortcut: &str) -> String {
    let mod_key = if cfg!(target_os = "macos") { "Cmd" } else { "Ctrl" };
    shortcut.replace("Mod", mod_key).replace("ArrowLeft", "←").replace("ArrowRight", "→").replace("Escape", "Esc")
}

impl App {
    /// The command's name and shortcut, for hover text.
    fn hint(id: &str, label: &str) -> String {
        let (name, shortcut) = match (cmd::find(id), UI_COMMANDS.iter().find(|c| c.id == id)) {
            (Some(c), _) => (c.label, c.shortcut),
            (None, Some(c)) => (c.label, c.shortcut),
            (None, None) => (label, None),
        };
        match shortcut {
            Some(s) => format!("{name} ({})", key_label(s)),
            None => name.to_owned(),
        }
    }

    /// Why a command can't run now, if it can't.
    pub(super) fn reason(&self, id: &str) -> Option<&'static str> {
        const NO_FILE: &str = "Open a thermogram first";
        const SELECT: &str = "Select a measurement first: click it on the image or in the inspector";
        let file = self.session.doc().is_none().then_some(NO_FILE);
        match id {
            "ui.zoomIn" | "ui.zoomOut" | "ui.zoom100" => file,
            "ui.rename" => file.or_else(|| self.session.disabled_reason("measure.remove")).or_else(|| self.selected.is_none().then_some(SELECT)),
            "ui.parameters" => self.session.disabled_reason("params.set"),
            "measure.remove" => self.session.disabled_reason(id).or_else(|| self.selected.is_none().then_some(SELECT)),
            "params.reset" => self.session.disabled_reason(id).or_else(|| {
                let doc = self.session.doc()?;
                (doc.file_radiometry == doc.t.metadata.radiometry).then_some("The parameters are the file's")
            }),
            "align.resetShift" => self.session.disabled_reason(id).or_else(|| (self.view().shift == (0.0, 0.0)).then_some("There is no shift")),
            _ if id.starts_with("ui.") => None,
            _ => self.session.disabled_reason(id),
        }
    }

    /// A control for command `id`; true when clicked. The id is recorded, so tests can check every control's
    /// command exists.
    #[allow(clippy::too_many_arguments)] // what a control shows, each plainly named at the call
    fn control(&mut self, ui: &mut egui::Ui, size: Size, id: &'static str, icon: Icon, label: &str, selected: bool, disabled: Option<&str>) -> bool {
        self.ribbon_ids.push(id);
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
        if !self.ribbon_minimized || self.peek {
            let body = egui::Panel::top("ribbon")
                .frame(egui::Frame::new().fill(t.panel).inner_margin(egui::Margin { left: 8, right: 8, top: 6, bottom: 2 }))
                .show(root, |ui| {
                    // Too narrow a window: the groups scroll sideways (the wheel does it too), with a bar that
                    // always shows there is more.
                    ui.spacing_mut().scroll = egui::style::ScrollStyle::solid();
                    ui.style_mut().always_scroll_the_only_direction = true;
                    egui::ScrollArea::horizontal().scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::VisibleWhenNeeded).show(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing = vec2(2.0, 0.0);
                            self.ribbon_body(ui);
                        });
                    });
                })
                .response
                .rect;
            covered = covered.union(body);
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
            if let (Some(doc), Some((i, count))) = (self.session.doc(), self.session.position()) {
                // A long name is cut (whole on hover), leaving room for the position and the chevron.
                let name = planck_engine::file_name(&doc.path);
                let room = (ui.available_width() - 110.0).max(40.0);
                ui.allocate_ui(vec2(room, 24.0), |ui| ui.add(egui::Label::new(egui::RichText::new(&name).strong()).truncate()).on_hover_text(&name));
                ui.label(egui::RichText::new(format!("{} / {count}", i.saturating_add(1))).color(t.muted))
                    .on_hover_text("Position among the folder's files with thermogram extensions; ←/→ skip ordinary images");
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
        ui.set_min_width(200.0);
        let has_doc = self.session.doc().is_some();
        if ui.button("Open…").clicked() {
            self.open_dialog();
        }
        if ui.add_enabled(has_doc, egui::Button::new("Previous file")).clicked() {
            self.run("file.previous", &Value::Null);
        }
        if ui.add_enabled(has_doc, egui::Button::new("Next file")).clicked() {
            self.run("file.next", &Value::Null);
        }
        ui.separator();
        if ui.add_enabled(has_doc, egui::Button::new("Export picture…")).clicked() {
            self.export_dialog(Export::Picture);
        }
        if ui.add_enabled(has_doc, egui::Button::new("Export temperatures…")).clicked() {
            self.export_dialog(Export::Temperatures);
        }
        ui.separator();
        if ui.button("Quit").clicked() {
            ui.ctx().send_viewport_cmd(egui::ViewportCommand::Close);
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
        widgets::group(ui, "File", |ui| {
            if self.button(ui, Size::Big, "file.open", Icon::Open, "Open…") {
                self.open_dialog();
            }
            widgets::stack(ui, |ui| {
                if self.button(ui, Size::Small, "file.previous", Icon::Previous, "Previous") {
                    self.run("file.previous", &Value::Null);
                }
                if self.button(ui, Size::Small, "file.next", Icon::Next, "Next") {
                    self.run("file.next", &Value::Null);
                }
                if self.button(ui, Size::Small, "file.stopSearch", Icon::StopSearch, "Stop search") {
                    self.run("file.stopSearch", &Value::Null);
                }
            });
        });
        widgets::group(ui, "View", |ui| {
            for (mode, icon) in [(Mode::Thermal, Icon::ViewThermal), (Mode::Overlay, Icon::ViewOverlay), (Mode::Visible, Icon::ViewVisible)] {
                let why = self.session.doc().is_none().then_some("Open a thermogram first").or(self.session.mode_available(mode).err());
                let on = self.session.doc().is_some() && self.view().mode == mode;
                if self.control(ui, Size::Big, "view.mode", icon, mode.label(), on, why) {
                    self.set_mode(mode);
                }
            }
        });
        widgets::group(ui, "Colours", |ui| {
            widgets::stack(ui, |ui| {
                ui.horizontal(|ui| {
                    Self::field_icon(ui, Icon::Palette, true);
                    self.palette_choice(ui);
                });
                ui.horizontal(|ui| {
                    Self::field_icon(ui, Icon::Unit, true);
                    let mut unit = self.view().unit;
                    let r = egui::ComboBox::from_id_salt("unit").selected_text(unit.symbol()).width(64.0).show_ui(ui, |ui| {
                        for u in Unit::ALL {
                            ui.selectable_value(&mut unit, u, u.symbol());
                        }
                    });
                    named(r.response, "Unit");
                    if unit != self.view().unit {
                        self.run("view.unit", &json!({ "unit": unit_id(unit) }));
                    }
                });
            });
        });
        widgets::group(ui, "Range", |ui| {
            let view = self.view();
            if self.toggle(ui, Size::Big, "range.fit", Icon::RangeFit, "Fit to image", view.auto_range) && !view.auto_range {
                self.run("range.fit", &Value::Null);
            }
            self.ribbon_ids.push("range.set");
            let unit = view.unit;
            let (mut lo, mut hi) = (unit.from_celsius(view.range.0), unit.from_celsius(view.range.1));
            let suffix = format!(" {}", unit.symbol());
            let changed = widgets::stack(ui, |ui| {
                ui.add_space(4.0);
                let field = |ui: &mut egui::Ui, name: &str, v: &mut f32| {
                    ui.horizontal(|ui| {
                        let l = ui.add_sized(vec2(34.0, 20.0), egui::Label::new(name));
                        ui.add(egui::DragValue::new(v).speed(0.1).fixed_decimals(1).suffix(suffix.clone())).labelled_by(l.id).changed()
                    })
                    .inner
                };
                let a = field(ui, "High", &mut hi);
                let b = field(ui, "Low", &mut lo);
                a || b
            });
            // An empty range (one field dragged onto the other) is passed over; the drag goes on past it.
            if changed && (hi - lo).abs() > f32::EPSILON {
                self.run("range.set", &json!({ "low": unit.to_celsius(lo), "high": unit.to_celsius(hi) }));
            }
        });
        widgets::group(ui, "Zoom", |ui| {
            if self.button(ui, Size::Big, "ui.fit", Icon::ZoomFit, "Fit") {
                self.run_ui("ui.fit", &Value::Null);
            }
            widgets::stack(ui, |ui| {
                for (id, icon, label) in
                    [("ui.zoomIn", Icon::ZoomIn, "Zoom in"), ("ui.zoomOut", Icon::ZoomOut, "Zoom out"), ("ui.zoom100", Icon::Zoom100, "1:1")]
                {
                    if self.button(ui, Size::Small, id, icon, label) {
                        self.run_ui(id, &Value::Null);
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
            self.run("view.palette", &json!({ "palette": palette_id(chosen) }));
        }
    }

    fn measure(&mut self, ui: &mut egui::Ui) {
        widgets::group(ui, "Add", |ui| {
            if self.button(ui, Size::Big, "measure.addSpot", Icon::Spot, "Spot") {
                self.run("measure.addSpot", &Value::Null);
            }
            if self.button(ui, Size::Big, "measure.addBox", Icon::Box, "Box") {
                self.run("measure.addBox", &Value::Null);
            }
        });
        widgets::group(ui, "Selected", |ui| {
            widgets::stack(ui, |ui| {
                if self.button(ui, Size::Small, "ui.rename", Icon::Rename, "Rename") {
                    self.run_ui("ui.rename", &Value::Null);
                }
                if self.button(ui, Size::Small, "measure.remove", Icon::Remove, "Remove")
                    && let Some(i) = self.selected
                {
                    self.remove_measurement(i);
                }
            });
        });
        widgets::group(ui, "Show", |ui| {
            let on = self.view().mark_extremes;
            if self.toggle(ui, Size::Big, "view.markExtremes", Icon::Extremes, "Hottest and\ncoldest", on) {
                self.run("view.markExtremes", &json!({ "on": !on }));
            }
        });
        widgets::group(ui, "Parameters", |ui| {
            if self.button(ui, Size::Big, "ui.parameters", Icon::Params, "Parameters") {
                self.run_ui("ui.parameters", &Value::Null);
            }
            widgets::stack(ui, |ui| {
                if self.button(ui, Size::Small, "params.reset", Icon::ParamsReset, "Reset to the file's") {
                    self.run("params.reset", &Value::Null);
                }
            });
        });
    }

    fn photo(&mut self, ui: &mut egui::Ui) {
        let view = self.view();
        let no_photo = self.session.disabled_reason("align.auto");
        widgets::group(ui, "Edges", |ui| {
            self.ribbon_ids.push("view.edges");
            let why = no_photo.or((view.mode == Mode::Visible).then_some("Edges are drawn on the thermal image: switch to Thermal or Overlay"));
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
                    self.run("view.edges", &json!({ "percent": pct }));
                }
            });
        });
        widgets::group(ui, "Alignment", |ui| {
            if self.toggle(ui, Size::Big, "align.auto", Icon::Parallax, "Auto parallax", view.auto_align) {
                self.run("align.auto", &json!({ "on": !view.auto_align }));
            }
            if self.button(ui, Size::Big, "align.check", Icon::AlignCheck, "Check now") {
                self.run("align.check", &Value::Null);
            }
        });
        widgets::group(ui, "Shift", |ui| {
            self.ribbon_ids.push("align.shift");
            let mut shift = view.shift;
            let changed = widgets::stack(ui, |ui| {
                let r = ui.add_enabled_ui(no_photo.is_none(), |ui| {
                    let field = |ui: &mut egui::Ui, axis: &str, v: &mut f32| {
                        ui.horizontal(|ui| {
                            Self::field_icon(ui, Icon::Shift, no_photo.is_none());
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
                if let Some(why) = no_photo {
                    r.response.on_disabled_hover_text(why);
                }
                let reset = self.button(ui, Size::Small, "align.resetShift", Icon::ShiftReset, "Reset shift");
                (r.inner, reset)
            });
            if changed.1 {
                self.run("align.resetShift", &Value::Null);
            } else if changed.0 {
                self.run("align.shift", &json!({ "x": shift.0, "y": shift.1 }));
            }
        });
    }

    fn export_tab(&mut self, ui: &mut egui::Ui) {
        widgets::group(ui, "Picture", |ui| {
            if self.button(ui, Size::Big, "export.render", Icon::ExportPicture, "Picture…") {
                self.export_dialog(Export::Picture);
            }
        });
        widgets::group(ui, "Temperatures", |ui| {
            if self.button(ui, Size::Big, "export.temperatures", Icon::ExportTemperatures, "Temperatures…") {
                self.export_dialog(Export::Temperatures);
            }
        });
    }

    fn view_tab(&mut self, ui: &mut egui::Ui) {
        widgets::group(ui, "Theme", |ui| {
            for (choice, icon, label) in [
                (ThemePreference::Light, Icon::ThemeLight, "Light"),
                (ThemePreference::Dark, Icon::ThemeDark, "Dark"),
                (ThemePreference::System, Icon::ThemeSystem, "Follow system"),
            ] {
                if self.toggle(ui, Size::Big, "ui.theme", icon, label, self.theme == choice) {
                    self.run_ui("ui.theme", &json!({ "mode": theme::choice_id(choice) }));
                }
            }
        });
        widgets::group(ui, "Picture", |ui| {
            let on = self.view().interpolate;
            if self.toggle(ui, Size::Big, "view.smooth", Icon::Smooth, "Smooth pixels", on) {
                self.run("view.smooth", &json!({ "on": !on }));
            }
        });
        widgets::group(ui, "Window", |ui| {
            if self.toggle(ui, Size::Big, "ui.inspector", Icon::Inspector, "Inspector", self.inspector) {
                self.run_ui("ui.inspector", &Value::Null);
            }
            if self.toggle(ui, Size::Big, "ui.ribbon", Icon::RibbonCollapse, "Minimise ribbon", self.ribbon_minimized) {
                self.run_ui("ui.ribbon", &Value::Null);
            }
        });
    }

    fn help(&mut self, ui: &mut egui::Ui) {
        widgets::group(ui, "Help", |ui| {
            if self.button(ui, Size::Big, "ui.shortcuts", Icon::Keyboard, "Shortcuts") {
                self.run_ui("ui.shortcuts", &Value::Null);
            }
            if self.button(ui, Size::Big, "ui.about", Icon::About, "About") {
                self.run_ui("ui.about", &Value::Null);
            }
        });
    }

    /// The keyboard shortcuts and About windows, when open.
    pub(super) fn windows(&mut self, ctx: &egui::Context) {
        let t = theme::tokens(ctx);
        let mut open = self.show_shortcuts;
        egui::Window::new("Keyboard shortcuts").open(&mut open).collapsible(false).resizable(false).show(ctx, |ui| {
            egui::Grid::new("keys").num_columns(2).spacing([18.0, 4.0]).show(ui, |ui| {
                let mut row = |key: String, what: &str| {
                    ui.label(egui::RichText::new(key).strong());
                    ui.label(what);
                    ui.end_row();
                };
                for c in cmd::commands() {
                    if let Some(s) = c.shortcut {
                        row(key_label(s), c.label);
                    }
                }
                for c in UI_COMMANDS {
                    if let Some(s) = c.shortcut {
                        row(key_label(s), c.label);
                    }
                }
                for (key, what) in [
                    ("T / O / V", "Thermal, Overlay, Visible photo"),
                    ("F", "Fit the picture to the window"),
                    ("Scroll", "Zoom about the pointer"),
                    ("Drag", "Pan, or move a measurement"),
                    ("Shift+drag", "Draw a box"),
                    ("Double-click", "Add a spot"),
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
            ui.label(egui::RichText::new("MIT OR Apache-2.0").color(t.muted));
            ui.label(
                egui::RichText::new(
                    "Feature set after Blackbody; ribbon layout after RustGIS; icon approach after SolidCraft. No code from them is used.",
                )
                .color(t.muted),
            );
            ui.hyperlink_to("github.com/pick2510/planck", "https://github.com/pick2510/planck");
        });
        self.show_about = open;
    }
}
